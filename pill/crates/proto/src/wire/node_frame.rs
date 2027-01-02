//! What a node says to its hub: [`NodeFrame`] and the frames about turns, asks and helpers.

use super::*;

// ---------------------------------------------------------------------------
// Node to hub
// ---------------------------------------------------------------------------

/// What a node sends.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case")]
pub enum NodeFrame {
    /// First frame on every connection.
    Hello(Hello),
    /// One numbered piece of a thread's list.
    Entry(EntryFrame),
    /// What a thread is doing now.
    State(StateFrame),
    /// A thread an agent wants to start, with the thread that asks: a
    /// question the hub answers.
    Helper(HelperFrame),
    /// Whether a thread may still ask, from this node, for a run in one whose
    /// token the node holds, or answer or stop one: a question the hub answers. Sent only to a hub
    /// whose welcome names [`ASKER_CHECK_FEATURE`].
    AskerCheck(AskerCheck),
    /// A turn that has stopped making progress.
    Quiet(QuietFrame),
    /// The node is alive, how much it is carrying, how often it beats, and
    /// how each system job's run stands ([`JobProgress`]).
    Heartbeat(Heartbeat),
    /// What became of a frame the hub sent.
    Applied(Applied),
    /// What came of the smaller copies a frame's files were to be made
    /// ([`PreviewsMade`]), said before that frame's [`NodeFrame::Applied`].
    PreviewsMade(PreviewsMade),
    /// What the node carries, sent again when it changes.
    Carries(Carries),
    /// How much of its context a thread has used.
    Context(ContextFrame),
    /// The messages the node is holding for a thread until the action in
    /// progress has returned.
    Held(HeldFrame),
    /// What the node ended after a turn was stopped.
    Ended(EndedFrame),
    /// A question about a helper is asked no longer.
    HelperWithdrawn(HelperWithdrawn),
    /// A thread's harness calls one of the hub's tools: a question the hub
    /// answers.
    ToolCall(ToolCallFrame),
    /// How a folder of past sessions stands: whether it is read, and how
    /// many sessions it holds.
    SourceState(SourceStateFrame),
    /// Rows of a source's index of past sessions that are new or changed.
    Sessions(SessionsFrame),
    /// The answer to [`ReadSession`]: one page of a past session.
    SessionPage(SessionPage),
    /// The answer to [`ListFolder`]: one page of a folder.
    FolderPage(FolderPage),
    /// The answer to [`ReadFile`]: part of a file.
    FilePiece(FilePiece),
    /// Matches of a [`SearchFiles`], as they are found; the last says how
    /// the search ended.
    SearchFound(SearchFound),
    /// The answer to [`LookAround`]: the harnesses on the node's
    /// machine and their folders of sessions.
    Found(FoundFrame),
    /// How the install of a harness goes, line by line, and how it
    /// ended.
    Installing(InstallingFrame),
    /// The address a harness's own sign-in asks to be opened, for a
    /// [`SignInOrder`].
    SignInLink(SignInLinkFrame),
    /// How a harness's own sign-in ended, for a [`SignInOrder`].
    SignInEnded(SignInEndedFrame),
    /// What a thread's turn changed in its folder, for a [`ReadChanges`].
    Changes(ChangesFrame),
    /// What rewinding a thread does (or did) to its folder's files, for a
    /// [`ReadRewind`] or a [`RewindOrder`].
    Rewind(RewindFrame),
    /// What a forge's command said, for a [`ForgeOrder`].
    Forge(ForgeFrame),
    /// How a connection's check on the node went, for a
    /// [`ConnectionCheckOrder`]. Sent only when both have
    /// `connection_check`.
    ConnectionChecked(ConnectionCheckFrame),
    /// The answer to a [`HubFrame::VaultCardFill`], under its id: whether
    /// the field was typed in. Sent only by a node that says
    /// [`crate::vault::VAULT_CARD_FILL_FEATURE`].
    VaultCardFilled(VaultCardFilled),
    /// The answer to a [`HubFrame::VaultLoginFill`], under its id: never
    /// the value. Sent only by a node that says
    /// [`crate::vault::VAULT_LOGIN_FILL_FEATURE`].
    VaultLoginFilled(VaultLoginFilled),
    /// The answer to a [`HubFrame::VaultSyncProbe`], under its id. Sent
    /// only by a node that says [`crate::vault::VAULT_SYNC_FEATURE`].
    VaultSyncProbed(VaultSyncProbed),
    /// The answer to a [`HubFrame::VaultSyncPull`], under its id: the
    /// items, values wiped once read. Sent only by a node that says
    /// [`crate::vault::VAULT_SYNC_FEATURE`].
    VaultSyncBatch(VaultSyncBatch),
    /// The answer to a [`HubFrame::VaultSyncPush`], under its id. Sent
    /// only by a node that says [`crate::vault::VAULT_SYNC_FEATURE`].
    VaultSyncPushed(VaultSyncPushed),
    /// The answer to a [`HubFrame::VaultSyncJitFetch`], under its id. Sent
    /// only by a node that says [`crate::vault::VAULT_SYNC_JIT_FEATURE`].
    VaultSyncJitFetched(VaultSyncJitFetched),
    /// What a reader's run on the node found, for a [`ReaderRunOrder`].
    /// Sent only when both have `reader_run`.
    ReaderRunResult(ReaderRunFrame),
    /// Usage read from harnesses' own transcripts on the node, numbered:
    /// the hub keeps them once ([`crate::usage::dedupe_key`]) and says the
    /// last number it holds with [`HubFrame::UsageAck`] and in
    /// [`Welcome::usage`]. Sent only when both have `usage_import`.
    Usage(UsageFrame),
    /// What the node's Isolated VM can do and the VMs it has, sent again
    /// whenever that changes. Sent only when both have `microvm`.
    Vm(crate::vm::VmReport),
    /// What a job printed, that it started, or that it ended, for a
    /// [`RunJob`].
    JobOut(JobOut),
    /// How an update the hub ordered goes ([`HubFrame::Update`]). Sent only
    /// by a node that says [`crate::fleet::CAP_SELF_UPDATE`].
    UpdateState(crate::fleet::UpdateReport),
    /// The answer to a [`HubFrame::AskHarness`], under its id. Sent only
    /// when both have `harness_ask_bare`.
    HarnessAnswer(HarnessAnswer),
    /// A harness's HTTP request to the gateway, from a sandbox's loopback
    /// proxy ([`crate::sandbox_tunnel`]). Sent only when both have
    /// `gateway_tunnel`.
    GatewayHttpReq(crate::sandbox_tunnel::GatewayHttpReq),
    /// One piece of a chunked request body.
    GatewayHttpReqChunk(crate::sandbox_tunnel::GatewayHttpReqChunk),
    /// A chunked request body is whole.
    GatewayHttpReqEnd(crate::sandbox_tunnel::GatewayHttpReqEnd),
    /// The harness went away: the hub stops the gateway request.
    GatewayHttpCancel(crate::sandbox_tunnel::GatewayHttpCancel),
    /// A piece of a file a turn names that the hub keeps
    /// ([`TurnMessage::staged`]), for the node to copy onto its machine.
    /// Answered by [`HubFrame::AttachmentPiece`] under the same id. Sent
    /// only for a file a turn's `staged` names: an older hub fills none, so
    /// it is never asked; an older node passes `staged` over and never asks.
    ReadAttachment(ReadAttachment),
    /// A [`ToolCallFrame`] the node no longer waits for: the hub stops doing
    /// it and sends no [`ToolResult`]. Sent only when both have
    /// `cancel_tool_call`.
    CancelToolCall(CancelToolCall),
    /// What a routine's supervised watcher printed: one or more lines, its
    /// debounce and coalescing done on the node. Sent only by a node that
    /// says [`CAP_ROUTINE_SCRIPTS`].
    RoutineWatchEvent(RoutineWatchEventFrame),
    /// How a routine's supervised watcher stands on the node.
    RoutineWatchState(RoutineWatchStateFrame),
    /// How a one-shot gate or script action ended, for a
    /// [`HubFrame::RoutineScriptRun`] under its run.
    RoutineScriptResult(RoutineScriptResultFrame),
    /// How a Sidebar Page's action ran (or its preflight), for a
    /// [`HubFrame::PageActionRun`] under its id. Sent only by a node that
    /// says [`CAP_PAGE_ACTIONS`].
    PageActionResult(PageActionResult),
    /// How the node's computer use stands, sent again whenever that
    /// changes. Sent only when both have `computer_use`.
    Cua(crate::cua::ComputerUseStatus),
    /// One live picture-in-picture frame of the desktop a thread drives:
    /// the hub sends it only to the screens that have that thread open,
    /// and keeps it nowhere. Sent only when both have `computer_use`.
    CuaPip(crate::cua::CuaPipFrameEvent),
    /// A thread's turn fails on an account its person must verify, with the
    /// one-time address to do it at: said only of an account of their own,
    /// told on only to the screens that have the thread open, and written
    /// nowhere. Sent only to a hub that says
    /// [`crate::verification::VERIFICATION_REQUIRED_FEATURE`].
    VerificationRequired(crate::verification::VerificationRequiredFrame),
    /// A thread here asks another machine's computer use through the hub
    /// ([`crate::remote_cua`]). Answered with [`HubFrame::CuaRpcReply`].
    /// Sent only when both say [`crate::remote_cua::REMOTE_CUA_FEATURE`].
    CuaRpcReq(crate::remote_cua::CuaRpcReq),
    /// A remote call no longer waited for.
    CuaRpcCancel(crate::remote_cua::CuaRpcCancel),
    /// This machine's answer to a [`HubFrame::CuaRpcReq`].
    CuaRpcReply(crate::remote_cua::CuaRpcReply),
    /// An entry of a thread that drives this machine from elsewhere, for
    /// the hub to pass to the place that runs it.
    CuaEntry(crate::remote_cua::CuaEntryFrame),
    /// The answer to [`HubFrame::ListVolumes`]: the node's volumes.
    VolumesPage(VolumesPage),
    /// The answer to [`HubFrame::FindFiles`]: Quick Go-To's hits.
    FilesFound(FilesFound),
    /// The answer to [`HubFrame::RecentFiles`]: what changed lately.
    RecentFilesPage(RecentFilesPage),
    /// How a harness's own account on the node's machine stands, for a
    /// [`HarnessSignInOrder`] under its id. Sent only when both have
    /// [`HARNESS_SIGN_IN_FEATURE`].
    HarnessSignInState(HarnessSignInStateFrame),
    /// The models a harness signed in on the node's own machine serves, as
    /// that harness lists them
    /// ([`crate::api::NODE_MODEL_DISCOVERY_HARNESSES`]: Muse Code, Codex
    /// and Claude Code). Never empty, and never from a sandbox. Sent only
    /// when both have [`HARNESS_MODELS_FEATURE`].
    HarnessModels(HarnessModelsFrame),
    /// How an installed harness's CLI stands against its newest release,
    /// for a [`HarnessUpdatesOrder`] under its id. Sent only when both have
    /// [`HARNESS_UPDATES_FEATURE`].
    HarnessUpdatesState(HarnessUpdatesState),
    /// How the listener of a [`HubFrame::OauthCapture`] stands, under its
    /// id. Sent only when both have [`OAUTH_CAPTURE_FEATURE`].
    OauthCaptureState(OauthCaptureStateFrame),
    /// The one return a [`HubFrame::OauthCapture`] waited for, under its
    /// id: the listener is closed already.
    OauthCaptureCaught(OauthCaptureCaughtFrame),
    /// What came of a [`HubFrame::OauthCaptureDeliver`], once, under its
    /// session's id. A node says it where it says
    /// [`OAUTH_CALLBACK_ACK_FEATURE`]; a hub from before passes it over.
    OauthCaptureDelivered(OauthCaptureDeliveredFrame),
    /// The answer to [`HubFrame::RevealFile`]: the path shown, or why not.
    FileRevealed(FileRevealed),
    /// The answer to [`HubFrame::FileStat`].
    FileStatResult(FileStatResult),
    /// The answer to [`HubFrame::FileStage`].
    FileStageResult(FileStageResult),
    /// The answer to [`HubFrame::FileCommit`].
    FileCommitResult(FileCommitResult),
    /// The answer to [`HubFrame::FileHistory`].
    FileHistoryResult(FileHistoryResult),
    /// The answer to [`HubFrame::FileRestore`].
    FileRestoreResult(FileRestoreResult),
    /// The answer to [`HubFrame::FileAbortStages`].
    FileStagesAborted(FileStagesAborted),
    /// The answer to [`HubFrame::FileEdit`].
    FileEditResult(FileEditResult),
    /// The answer to [`HubFrame::FileMkdir`].
    FileMkdirResult(FileMkdirResult),
    /// The answer to [`HubFrame::FileMove`].
    FileMoveResult(FileMoveResult),
    /// The answer to [`HubFrame::FileDelete`].
    FileDeleteResult(FileDeleteResult),
    /// The answer to [`HubFrame::Integration`], under its id. Sent only
    /// when both have [`crate::integrations_exec::INTEGRATION_EXEC_FEATURE`].
    IntegrationAnswer(crate::integrations_exec::IntegrationAnswer),
    /// Part of a file of a skill the hub gave one of this node's turns
    /// (`StartTurn::skills`), answered by [`HubFrame::SkillBlobPiece`] under
    /// its id. Sent only by a node that says [`HUB_SKILLS_FEATURE`].
    ReadSkillBlob(crate::ReadSkillBlob),
    /// Part of the archive of a whole skill the hub gave one of this node's
    /// turns, answered by [`HubFrame::SkillBundlePiece`] under its id. Sent
    /// only to a hub that says [`SKILL_BUNDLES_FEATURE`].
    ReadSkillBundle(crate::ReadSkillBundle),
    /// The answer to [`HubFrame::DetectLocalSkills`], under its id.
    LocalSkillsDetected(crate::LocalSkillsDetected),
    /// The answer to [`HubFrame::ReadMachineTelemetry`], under its id.
    /// Sent only by a node that says [`MACHINE_TELEMETRY_FEATURE`].
    MachineTelemetry(MachineTelemetryFrame),
    /// One message of a thread's harness to a hub MCP server hosted
    /// elsewhere, from the calling node (`StartTurn.mcp_servers`, `local`
    /// false); from a host, never. Answered by [`HubFrame::McpProxyReply`]
    /// under its call id. Sent only when both say [`HUB_MCP_PROXY_FEATURE`],
    /// as every `McpProxy*` and `McpTest*` frame.
    McpProxyReq(crate::McpProxyReq),
    /// From a host: what its server answered a [`HubFrame::McpProxyReq`].
    McpProxyReply(crate::McpProxyReply),
    /// From a calling node: a call no longer waited for.
    McpProxyCancel(crate::McpProxyCancel),
    /// From a calling node: a session of a thread's harness ended.
    McpProxyClose(crate::McpProxyClose),
    /// From a host: a message its server sent of its own for a session.
    McpProxyServerNotice(crate::McpProxyServerNotice),
    /// From a host: the answer to [`HubFrame::McpTest`], under its id.
    McpTestResult(crate::McpTestResult),
    /// The answer to [`HubFrame::GitBundleExport`]. Sent only when both
    /// have [`GIT_HANDOFF_FEATURE`], as every `GitBundle*` answer below.
    GitBundleExported(GitBundleExported),
    /// The answer to [`HubFrame::GitBundleReadPiece`].
    GitBundlePiece(GitBundlePiece),
    /// The answer to [`HubFrame::GitBundleCheckBase`].
    GitBundleBaseChecked(GitBundleBaseChecked),
    /// The answer to [`HubFrame::GitBundleStagePiece`].
    GitBundleStaged(GitBundleStaged),
    /// The answer to [`HubFrame::GitBundleApply`].
    GitBundleApplied(GitBundleApplied),
    /// The answer to [`HubFrame::GitCheckpointBranches`].
    GitCheckpointBranchesResult(GitCheckpointBranchesResult),
    /// A Codex Security hosted scan a turn of the thread's sealed: its
    /// run's folder and files, for the hub to register as the thread's
    /// Deliverables. Sent only to a hub that says
    /// [`CODEX_SECURITY_SCAN_FEATURE`]; an older one reads it as
    /// [`NodeFrame::Unknown`].
    CodexSecurityScan(CodexSecurityScanFrame),
    /// A thread's draining slot is done (NH-3): the background work its
    /// harness still finished after a handoff ended (or was lost with the
    /// node's restart or a move of place), its process is ended, and the
    /// hub revokes that slot's draining lease at once. Sent only for a
    /// handoff the hub said drains ([`HandoffPayload::drains`]); an older
    /// hub, which says none, is never sent one.
    SlotDrained(SlotDrained),
    /// The slots the node still has draining ([`DrainingSlots`]), said after
    /// every welcome to a hub its drains were told by.
    DrainingSlots(DrainingSlots),
    /// An OS permission (macOS privacy/TCC) the node lacks or waits on: a
    /// folder whose read macOS holds behind an unanswered prompt, or a
    /// computer-use grant missing after an update ([`OsPermissionAlert`]).
    /// `active: false` says the same `key` is resolved. Sent only to a hub
    /// that says [`OS_PERMISSION_ALERT_FEATURE`]; an older one reads it as
    /// [`NodeFrame::Unknown`].
    PermissionBlocked(OsPermissionAlert),
    /// A standalone terminal's answer or live event
    /// ([`crate::terminal::NodeTerminalFrame`]). Sent only to a hub that
    /// sent a [`HubFrame::Terminal`], and its events only while the hub has
    /// a viewer of that terminal. Never kept.
    Terminal(crate::terminal::NodeTerminalFrame),
    /// What the node's folder holds ([`crate::storage::NodeStorageReport`]):
    /// as it connects, after each sweep on its schedule, and after a
    /// [`HubFrame::StorageRefresh`] or [`HubFrame::RunGc`]. Sent only to a
    /// hub that says [`crate::storage::NODE_STORAGE_GC_FEATURE`].
    Storage(crate::storage::NodeStorageReport),
    /// How a Mac's Spotlight exclusions stand
    /// ([`crate::spotlight::NodeSpotlightReport`]): as it connects, as its
    /// settings change, after a [`HubFrame::SpotlightRefresh`] and every so
    /// often while it is on. Sent only to a hub that says
    /// [`crate::spotlight::NODE_SPOTLIGHT_EXCLUSIONS_FEATURE`].
    Spotlight(crate::spotlight::NodeSpotlightReport),
    /// The node's own look at its disk, logs and stores: sizes and counts
    /// alone ([`crate::node_diag`]), after every welcome, every few
    /// minutes while connected, and as a retention sweep ends or its
    /// settings change. Sent only to a hub that says
    /// [`NODE_DIAGNOSTICS_FEATURE`], never from a sandbox.
    Diagnostics(crate::node_diag::NodeDiagnostics),
    /// A frame from a newer node.
    #[serde(other)]
    Unknown,
}

/// `os_permission_alert`: the hub takes [`NodeFrame::PermissionBlocked`]
/// and puts a blocked OS permission to the owner as an Inbox ask, withdrawn
/// once the node says it is resolved. A hub without it is never sent one.
pub const OS_PERMISSION_ALERT_FEATURE: &str = "os_permission_alert";

/// An OS permission the node lacks, or waits on ([`NodeFrame::PermissionBlocked`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsPermissionAlert {
    /// Stable per node and issue (`folder:/Volumes/Disk`, `post_update_cua`,
    /// `cua:accessibility`): what an ask is kept once for, and withdrawn by.
    pub key: String,
    /// True: blocked, missing or waiting. False: resolved, granted.
    #[serde(default)]
    pub active: bool,
    /// True: a read timed out waiting on an unanswered macOS prompt. False:
    /// denied, or missing.
    #[serde(default)]
    pub waiting: bool,
    /// Found by the check a node runs after it updated itself.
    #[serde(default)]
    pub post_update: bool,
    /// Canonical names: `full_disk_access`, `accessibility`,
    /// `screen_recording`, `automation`, `removable_volumes`, `folder_access`.
    #[serde(default)]
    pub permissions: Vec<String>,
    /// The folders affected, if any.
    #[serde(default)]
    pub paths: Vec<String>,
    /// The app macOS asks about (`Pill Node`).
    #[serde(default)]
    pub host_app: Option<String>,
    /// Why, in a few words.
    #[serde(default)]
    pub reason: String,
    /// When, in milliseconds since the epoch.
    #[serde(default)]
    pub at: i64,
}

/// A thread's draining slot is done ([`NodeFrame::SlotDrained`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlotDrained {
    pub thread: ThreadId,
    /// The slot that drained ([`foreground_slot`] of the harness it ran).
    pub slot_id: String,
    pub harness: String,
    /// What it still ran when it was left, and how each ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<DrainedTask>,
    /// Its work was lost, not finished: the node restarted, or the thread
    /// moved to another place, while it drained.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lost: bool,
    /// It never drained: the node refused the handoff that was to leave it
    /// (a harness that cannot drain, [`MAX_DRAINING_SLOTS`] already, or any
    /// other refusal before the slot was left), so it runs on as the
    /// thread's foreground, and the hub keeps its lease as that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
    /// The handoff generation that left the slot (Review 1 P2-2): the hub
    /// revokes only a draining lease of it no newer, and takes a `kept` slot
    /// back as the foreground only while its fence is still that handoff's,
    /// so a late frame never revokes or overturns what came after it. 0 from
    /// a node that does not say: revoked as draining alone.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub generation: u64,
}

/// The thread slots a node still has draining (NH-3, Review 1 P2-5a), said
/// on every connection after its welcome: a hub started again since puts
/// back each one's draining lease, for what is left of its time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrainingSlots {
    pub slots: Vec<DrainingSlot>,
}

/// One slot still draining ([`DrainingSlots`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrainingSlot {
    pub thread: ThreadId,
    pub slot_id: String,
    pub harness: String,
    pub generation: u64,
    /// How long it may still drain, in milliseconds.
    pub left_ms: u64,
}

/// One piece of background work a draining slot finished, or lost
/// ([`SlotDrained::tasks`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrainedTask {
    /// The harness's own id for it.
    pub id: String,
    /// What it ran (a command, an agent's label).
    #[serde(default)]
    pub label: String,
}

/// `codex_security_scan`: the hub takes [`NodeFrame::CodexSecurityScan`]
/// and registers a sealed scan's artifacts as its thread's Deliverables. A
/// hub without it is never sent one.
pub const CODEX_SECURITY_SCAN_FEATURE: &str = "codex_security_scan";

/// A file a sealed Codex Security scan left, relative to its run's folder
/// (`/` between parts), with its SHA-256 (lowercase hex) and size where the
/// node read them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexSecurityScanFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

/// How many findings of each severity a sealed scan's `findings.json`
/// holds ([`CodexSecurityCounts::of_findings`]): all the hub is told of
/// them, never the findings themselves, so a frame stays small.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexSecurityCounts {
    #[serde(default)]
    pub critical: u32,
    #[serde(default)]
    pub high: u32,
    #[serde(default)]
    pub medium: u32,
    #[serde(default)]
    pub low: u32,
    #[serde(default)]
    pub info: u32,
}

impl CodexSecurityCounts {
    /// Read from `findings.json`: a list of findings, or an object holding
    /// one under `findings`, each with its `severity` (any case). One of no
    /// severity known is counted as information.
    pub fn of_findings(findings: &serde_json::Value) -> CodexSecurityCounts {
        let list = findings.as_array().or_else(|| findings.get("findings").and_then(serde_json::Value::as_array));
        let mut counts = CodexSecurityCounts::default();
        for finding in list.into_iter().flatten() {
            let severity = finding.get("severity").and_then(serde_json::Value::as_str).unwrap_or_default().trim().to_ascii_lowercase();
            let slot = match severity.as_str() {
                "critical" => &mut counts.critical,
                "high" => &mut counts.high,
                "medium" | "moderate" => &mut counts.medium,
                "low" => &mut counts.low,
                _ => &mut counts.info,
            };
            *slot = slot.saturating_add(1);
        }
        counts
    }
}

/// A Codex Security hosted scan sealed by a turn of `thread`
/// ([`NodeFrame::CodexSecurityScan`]): its run id, its run's folder on the
/// node (the thread's `…/threads/<thread>/codex-security-out/<run_id>`, or
/// Codex Security's home's `…/out/<thread>/<run_id>`), how it ended
/// (`completed`, `failed`, `canceled`, `acceptance_unknown`), the files in
/// it, and its findings' counts where it has a `findings.json`. Whether a
/// routine started it is the hub's to know, never the node's to say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CodexSecurityScanFrame {
    pub thread: ThreadId,
    pub run_id: String,
    pub dir: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<CodexSecurityScanFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<CodexSecurityCounts>,
}

/// Who the node is and what it can do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    /// [`WIRE_VERSION`] of the sender: the newest it speaks. A node from
    /// before ranges speaks only this one.
    pub wire: u32,
    /// The oldest version of the frames the node speaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_version: Option<u32>,
    /// The newest version of the frames the node speaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_version: Option<u32>,
    /// What the node can do beyond its version's frames ([`WIRE_FEATURES`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    pub node: NodeId,
    /// The key the node was given when it was paired.
    pub key: String,
    /// The version of the thread engine the node runs.
    pub engine: String,
    /// The version of the node itself.
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub carries: Carries,
    /// The turns the node has not ended, on every (re)connect: so the hub
    /// can settle a turn it thinks is running and the node does not list
    /// (cut) before it sends what it held for it. `None` from a node older
    /// than this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<Vec<LiveTurn>>,
    /// The node sends each past session's entries with its row
    /// ([`SessionsFrame::bodies`]). A hub holding sessions a node from
    /// before sent alone asks for them again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sends_bodies: bool,
    /// A join token, from a machine that is not paired yet: the hub pairs
    /// it with the id and key of this hello if the token lets it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<String>,
    /// Its machine's name, as the machine gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Its system and version (`macOS 27`, `Ubuntu 24.04`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    /// What its Isolated VM can do and the VMs it has, from a node with
    /// `microvm`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microvm: Option<crate::vm::VmReport>,
    /// How its computer use stands, from a node with `computer_use`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer_use: Option<crate::cua::ComputerUseStatus>,
    /// Its machine's memory and CPUs: the caps of its Isolated VM are held
    /// to them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<crate::vm::HostCapacity>,
    /// The sandbox provider whose sandbox it runs in
    /// (`PILL_SANDBOX_PROVIDER`), for a node a provider started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<String>,
    /// The jobs it runs now: the hub ends those it thinks run that are not
    /// here, and stops those here it thinks ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<JobId>,
    /// The handshake every node says from Slice D2 on, beside the fields
    /// above that older nodes say: the version of its binary (the same as
    /// `version`), the newest node-line frames it speaks (the same as
    /// `wire`), and what it can do (`features` and the update
    /// capabilities, [`crate::fleet::CAP_SELF_UPDATE`],
    /// [`crate::fleet::CAP_SHIM`]). A hub reads the older fields when
    /// these are not there: every node from before keeps working.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    /// Its CPU, as release artifacts name it (`x86_64`, `aarch64`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    /// How its last update ended, said once on the first connection after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<crate::fleet::UpdateOutcome>,
    /// The lists of tools it holds, by [`tool_catalog_hash`], from a node
    /// that says `tool_catalog_hash`: the hub sends none of them again on
    /// this connection before the first [`HubFrame::ToolsRef`] naming it.
    /// At most [`HELD_CATALOGS_MAX`]; a hub reads no more. Empty from a node
    /// from before, which is sent each list once per connection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_catalogs: Vec<String>,
    /// The folder it keeps its threads' own folders in
    /// (`<node data>/threads`), links followed. The hub takes it only as
    /// [`crate::node_files::threads_dir_ok`] does. None from a node from
    /// before, or one with no such folder to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads_dir: Option<String>,
    /// A random id made once as this node's process started: the same on
    /// every connection it makes, another after a restart (an update, a
    /// crash, its supervisor's). The hub then knows that no order sent to
    /// the process before will be answered. None from a node from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
    /// The person's home folder on its machine, which `~/` is in every path
    /// it reads or says. The hub takes it only as
    /// [`crate::home_folder::home_ok`] does. None from a node from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
}

impl Hello {
    /// The binary's version: `binary_version`, else what a node from
    /// before said in `version`.
    pub fn binary_version(&self) -> &str {
        self.binary_version.as_deref().filter(|v| !v.is_empty()).unwrap_or(&self.version)
    }

    /// The newest frames it speaks: `protocol_version`, else `max_version`,
    /// else `wire`.
    pub fn protocol_version(&self) -> u32 {
        self.protocol_version.or(self.max_version).unwrap_or(self.wire)
    }

    /// What it can do: `capabilities` and `features` together.
    pub fn capabilities(&self) -> Vec<String> {
        let mut all: Vec<String> = self.capabilities.iter().chain(&self.features).cloned().collect();
        all.sort();
        all.dedup();
        all
    }

    pub fn can(&self, capability: &str) -> bool {
        self.capabilities.iter().chain(&self.features).any(|c| c == capability)
    }
}

/// A turn a node has not ended. Read also from a bare thread id, which
/// says the thread's turn is live and names no turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "LiveTurnSaid")]
pub struct LiveTurn {
    pub thread: ThreadId,
    /// The turn, by the id of the message that started it
    /// ([`TurnMessage::id`]). `None` when only the thread was said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    /// Running in the engine now; otherwise taken by the node and not begun
    /// yet.
    pub running: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LiveTurnSaid {
    Thread(ThreadId),
    Turn {
        thread: ThreadId,
        #[serde(default)]
        turn: Option<String>,
        #[serde(default = "running_when_not_said")]
        running: bool,
    },
}

fn running_when_not_said() -> bool {
    true
}

impl From<LiveTurnSaid> for LiveTurn {
    fn from(said: LiveTurnSaid) -> Self {
        match said {
            LiveTurnSaid::Thread(thread) => LiveTurn { thread, turn: None, running: true },
            LiveTurnSaid::Turn { thread, turn, running } => LiveTurn { thread, turn, running },
        }
    }
}

/// What a node carries: its own skills and tool servers, and the agent
/// harnesses installed on it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Carries {
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub tool_servers: Vec<String>,
    #[serde(default)]
    pub harnesses: Vec<HarnessState>,
}

/// One harness as the node has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HarnessState {
    pub name: String,
    #[serde(default)]
    pub installed: bool,
    /// As the harness reports it, when the node could read it.
    #[serde(default)]
    pub version: Option<String>,
}

/// One numbered piece of a thread's list.
///
/// A piece carries a transcript entry (`entry`) or a mark on the turn
/// (`turn`). Pieces with the same `block` belong to one entry of the
/// transcript: `text` and `thinking` pieces join in order of `seq` while
/// their block is open, and a piece of any other kind replaces the earlier
/// piece of its block (an action that was running and is now done). Text
/// and thinking never replace a piece of another kind, nor are replaced by
/// one: under an id said again they start an entry of their own, beside
/// it (the hub's `handoff::fold`). A piece that says `retract` takes back
/// the text and thinking of its block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntryFrame {
    pub thread: ThreadId,
    /// The piece's number within its thread, starting at 1, with no gap.
    pub seq: u64,
    /// When the node first had it.
    pub at: Millis,
    /// The block this piece belongs to, numbered within the thread.
    #[serde(default)]
    pub block: u64,
    /// More pieces of this block may follow.
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub entry: Option<EntryBody>,
    /// For an action: what was asked of the tool and what it gave back, to be
    /// kept beside the transcript.
    #[serde(default)]
    pub detail: Option<ActionDetail>,
    #[serde(default)]
    pub turn: Option<TurnMark>,
    /// For an ask: what the harness asked and what it was answered, to be
    /// kept beside the transcript.
    #[serde(default)]
    pub ask: Option<AskDetail>,
    /// The text and thinking of `block` are taken back: what a harness's
    /// model request streamed before it was abandoned and sent again. Such
    /// a piece carries nothing else. Every text and thinking piece of the
    /// block numbered below it is no longer drawn; a piece of any other
    /// kind in it (an action, a message, an ask) stays. Said again, it
    /// takes nothing more. A hub or client from before reads it as a piece
    /// with nothing in it ([`BLOCK_RETRACT_FEATURE`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub retract: bool,
}

pub(super) fn is_false(value: &bool) -> bool {
    !*value
}

/// What a harness asked in the middle of a turn, and its answer.
///
/// The first piece of an ask's block is `open`. A later piece of the same
/// block closes it: `answered`, with the answers the harness was given, or
/// `withdrawn` when the harness stopped waiting or its turn ended first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AskDetail {
    #[serde(default)]
    pub kind: AskKind,
    #[serde(default)]
    pub state: AskState,
    #[serde(default)]
    pub questions: Vec<AskQuestion>,
    #[serde(default)]
    pub answers: Vec<AskAnswer>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskKind {
    /// The harness wants something answered: a choice, or words.
    #[default]
    Input,
    /// The harness wants to do something and asks first: run a command,
    /// change a file, call a tool. Only the answer that is the first of the
    /// question's options lets it go ahead, whatever the options' words.
    Approve,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskState {
    #[default]
    Open,
    Answered,
    Withdrawn,
}

/// One question of an ask.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AskQuestion {
    /// The answer names the question by this.
    pub id: String,
    /// A few words that say what kind of question it is.
    #[serde(default)]
    pub header: String,
    pub text: String,
    /// The answers offered. With none, the answer is in words.
    #[serde(default)]
    pub options: Vec<String>,
    /// More than one option may be chosen.
    #[serde(default)]
    pub many: bool,
    /// The answer in words may run over several lines.
    #[serde(default)]
    pub multiline: bool,
    #[serde(default)]
    pub prefill: Option<String>,
}

/// The answer to one question: the options chosen, or the words.
///
/// In an answer the hub sends, a question that offers options is answered
/// by option, and each label names one: `#` and the option's place among
/// the question's options, counted from 1 (`#1` is the first). The node
/// gives the harness its own word for that option. A label that names none
/// of the options never reaches the harness: the answer is refused with the
/// reason and the ask stays open. A question that offers no options is
/// answered in words, which go to the harness as they are.
///
/// In the piece that closes an ask, the labels are what the harness was
/// given: its own words.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AskAnswer {
    pub question: String,
    #[serde(default)]
    pub labels: Vec<String>,
}

/// The whole of what an action was given and what it returned.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ActionDetail {
    /// The engine's name for the kind of tool.
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub input: Option<serde_json::Value>,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// The node closed it: the turn ended, or the helper it waited on ended,
    /// with no return ever shown by the engine.
    #[serde(default)]
    pub closed_by_node: bool,
    /// What a subagent of the harness's own did under this call since its
    /// call's piece before: each piece carries only what is new, and the hub
    /// puts a block's pieces together, oldest first, when the action is read
    /// whole. Kept beside the transcript only, never on its entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subagent_trace: Vec<SubagentTraceItem>,
    /// The subagent did more than is kept of it: its trace stops short.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subagent_trace_truncated: bool,
    /// A Code Mode call's ([`crate::transcript::is_code_mode_tool`]) steps,
    /// whole: each tool its script called, what it was given and what it
    /// returned, oldest first, at most
    /// [`crate::transcript::CODE_MODE_STEPS_KEPT`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code_mode_calls: Vec<CodeModeCallDetail>,
}

/// One step of a Code Mode call, whole ([`ActionDetail::code_mode_calls`]):
/// its compact summary's fields, and what the call was given and returned.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeModeCallDetail {
    #[serde(default)]
    pub id: String,
    /// The tool called, by its canonical name
    /// ([`crate::transcript::normalize_inner_tool_id`]).
    #[serde(default)]
    pub tool_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<crate::transcript::ActionCategory>,
    /// Whether it went well; None while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The integration it used, by its catalog id, for its icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<String>,
    /// What it was given, cut to a bounded size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<serde_json::Value>,
    /// What it returned, cut to a bounded size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// What went wrong, when it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One step of what a harness subagent did: what it was asked, thought,
/// called and was given back, said, and how it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentTraceItem {
    /// The id of the call that started the subagent this step is of, when
    /// it is one nested under the call's own (`None`: the call's own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<String>,
    #[serde(default)]
    pub at: Millis,
    pub kind: SubagentTraceKind,
    /// The subagent's id for a call: a result names the call it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    /// A call's label as a member reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The engine's name for the kind of tool called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Its words: what it was asked, thought or said, what a call returned,
    /// what went wrong, how it ended. Cut to a bounded size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// What a call was given, cut to a bounded size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_error: bool,
    /// How it ended (`completed`, `interrupted`, `errored`), on `done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// What kind of thing the call did, for an icon and a summary of the
    /// run. Left out by an older node, and on a step that is not a call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<crate::transcript::ActionCategory>,
    /// Whether the call is harness plumbing to tuck away. Left out by an
    /// older node, and when it is a step a member reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<crate::transcript::ActionVisibility>,
    /// The integration a call used (`cloudflare`, `com.example.desk`), for
    /// its icon. Left out by an older node, and when it used none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<String>,
}

/// What kind of step of a subagent a [`SubagentTraceItem`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentTraceKind {
    /// What it was asked, or a message given it while it ran.
    Prompt,
    Thinking,
    ToolCall,
    ToolResult,
    /// What it said.
    Reply,
    Error,
    Done,
    /// A kind a newer node says that this one does not know: read, never
    /// shown, so a newer node never breaks an older hub or client.
    #[serde(other)]
    Other,
}

/// The account a grant broker's lease names on a node: `pill-router:<id>`.
/// Every leased account carries it; a sign-in the hub keeps never does.
pub const LEASED_ACCOUNT_PREFIX: &str = "pill-router:";

/// Whether `account`, as a grant names it, is leased from a grant broker
/// ([`LEASED_ACCOUNT_PREFIX`]).
pub fn is_leased_account(account: &str) -> bool {
    account.starts_with(LEASED_ACCOUNT_PREFIX)
}

/// Non-secret identity of the grant a harness process ran a turn on (a
/// lease of pill-router's, or the key the hub minted for Muse Code): the
/// account as the grant names it, and a digest of the access token or key
/// the process read when it started, or for Muse Code as the turn began
/// ([`TurnGrant::token_digest_of`]). Never holds a raw token or key. Said by the node beside a turn's
/// start and end, so the hub blames a failure on what the process really
/// ran on, never on what it meant to hand the thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnGrant {
    pub account: String,
    pub token_digest: String,
    /// On a turn's end: its provider refused the key the grant gave it
    /// (Muse Code's `authRequired`, on the key the hub minted), and the hub
    /// mints a new one once. Absent (false) on a turn's start, on any other
    /// end, and from a node older than this field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auth_rejected: bool,
}

impl TurnGrant {
    /// The digest a [`TurnGrant`] names an access token by: SHA-256 of the
    /// token's bytes, without the white space around it, lowercase hex. The
    /// node and the hub both take it from here, so the two never drift
    /// apart, whatever either reads around the token.
    pub fn token_digest_of(access_token: &str) -> String {
        use sha2::Digest;
        let sum = sha2::Sha256::digest(access_token.trim().as_bytes());
        let mut hex = String::with_capacity(sum.len() * 2);
        for byte in sum.iter() {
            use std::fmt::Write;
            let _ = write!(hex, "{byte:02x}");
        }
        hex
    }
}

/// A turn began or ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mark", rename_all = "snake_case")]
pub enum TurnMark {
    Started {
        #[serde(default)]
        harness: Option<String>,
        #[serde(default)]
        model: Option<String>,
        /// The turn opens with a member's message the node gave it itself
        /// (a steer held past the turn before, or one a harness takes only at
        /// a turn's end), already in the list above that turn's end: a
        /// person waits on it. Absent from a node older than this field.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        member: bool,
        /// The leased grant the harness process running the turn was
        /// started on. Absent for a turn on no lease, and from a node older
        /// than this field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grant: Option<TurnGrant>,
        /// The record's turn the hub started it for ([`StartTurn::turn_id`]):
        /// a mark sent again after another turn began is known for its own
        /// turn's. Absent for a turn the node began by itself, and from a
        /// node older than this field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<TurnId>,
    },
    Ended {
        outcome: TurnOutcome,
        /// Why, in the words of whoever ended it, when it did not complete.
        #[serde(default)]
        error: Option<String>,
        /// How it ended. Absent from a node older than this field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        how: Option<TurnEnd>,
        /// The leased grant the turn ran on, as at its start: what a failure
        /// of it is blamed on. Absent for a turn on no lease, and from a
        /// node older than this field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grant: Option<TurnGrant>,
        /// The harness wrote the turn's prompt into its own session before
        /// the turn ended (it said so: `promptPersisted`), so its session
        /// has the message even with no output shown. A retry in that same
        /// session carries on and never sends the message again. False, and
        /// absent, otherwise and from a node older than this field.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        prompt_persisted: bool,
        /// The record's turn it ends, as at its start. Absent for a turn the
        /// node began by itself, and from a node older than this field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<TurnId>,
    },
}

/// How a turn ended, beside its [`TurnOutcome`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnEnd {
    /// It ran to its end and completed.
    Done,
    /// It failed of itself (the harness or the model gave up): the reason
    /// is beside it.
    Failed,
    /// The hub asked for it to stop: an interrupt, the end of the thread's
    /// processes, or a stop of the node.
    Stopped,
    /// The engine or the node went down under it, or its process ended
    /// without a result. Nobody asked.
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOutcome {
    Completed,
    Interrupted,
    Failed,
}

/// What a thread on a node is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveState {
    /// A turn is running.
    Running,
    /// Its processes are alive and idle.
    Warm,
    /// It has no process.
    Asleep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateFrame {
    pub thread: ThreadId,
    pub state: LiveState,
    pub at: Millis,
    /// The last sequence number the node has given in this thread.
    #[serde(default)]
    pub last_seq: u64,
    /// Its harness holds work in the background with no turn running:
    /// commands left running, or agents of its own, whose model requests
    /// still need the thread's token. Only ever true while its processes
    /// live (`Running` or `Warm`). Left out when false; a node from before
    /// it is taken to hold none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds_work: bool,
    /// Its harness holds background work of any kind: commands, shells or
    /// tool calls left running, or agents of its own, model work or not.
    /// What auto-settle waits on ([`HOLDS_BACKGROUND_FEATURE`]); never what
    /// keeps the token served (`holds_work`). Left out when false; a node
    /// from before it is taken to hold none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds_background: bool,
}

/// A helper is a thread an agent wants to start from another thread on this
/// node. It is a thread like any other, so the hub decides whether it may
/// start: the node holds the helper's first run, sends this, and waits for
/// [`HelperGrant`] or [`HelperRefusal`]. While it waits the node sends the
/// question again after every reconnect. With no answer in the time the
/// settings give, the helper does not start and the thread that asked is
/// told why. A new helper with no room is refused. A later run with no
/// room is answered with [`HelperQueued`]: the node does not wait for room
/// while the turn that asked holds its own, so it drops the question and
/// says so with [`HelperWithdrawn`]. If the turn that asked ends first, the
/// node drops the question the same way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HelperFrame {
    /// The id the node proposes for the helper. It names the question; the
    /// hub's grant says the id the helper is known by from then on.
    pub thread: ThreadId,
    pub parent: ThreadId,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub harness: String,
    #[serde(default)]
    pub model: Option<String>,
    pub at: Millis,
    /// The role asked for, when the tool that started the helper gave one.
    #[serde(default)]
    pub role: Option<String>,
    /// Whether `parent` is in one of this node's Isolated VMs, itself or by a
    /// thread above it, as the node found it when it asked. Left out by a node
    /// from before it, by one in a cloud sandbox, and to a hub that does not
    /// read it ([`HELPER_IN_VM_FEATURE`]). Which machine that is is never said
    /// here: it is the one whose connection this came on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_vm: Option<bool>,
}

/// `parent`'s agent asks for a run in `thread`, which the node holds the token
/// of: it is at work, or was a moment ago. The run needs no leave of its own
/// ([`HelperFrame`]), and its turn, begun by the node, would not say who asked.
/// So the node asks first whether `parent` is still its to ask for: a thread
/// that moved to another machine leaves work behind that asks for nothing in
/// its name. It waits for [`AskerChecked`], asks again after every reconnect,
/// and starts nothing with no answer in the time the settings give. `parent`'s
/// answer to what `thread` asks, and its stop of `thread`'s turn, wait the same
/// way; for a stop, `thread` may hold no token.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AskerCheck {
    /// The node's own name for the question. Several may stand for one thread.
    pub id: String,
    pub thread: ThreadId,
    pub parent: ThreadId,
    pub at: Millis,
    /// As [`HelperFrame::in_vm`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_vm: Option<bool>,
}

/// The hub's answer to an [`AskerCheck`]. It gives no leave, no token and no
/// room, and nothing is written of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AskerChecked {
    /// The question's.
    pub id: String,
    /// What was asked about may go ahead. Left out, it may not.
    #[serde(default)]
    pub ok: bool,
    /// Why it may not, for the thread that asked.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// A helper's question is asked no longer: the hub queued it, or the turn
/// that asked ended before the hub allowed or refused it. Nothing was
/// started.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HelperWithdrawn {
    /// The id the node proposed in its [`HelperFrame`].
    pub helper: ThreadId,
    pub parent: ThreadId,
    #[serde(default)]
    pub reason: String,
    pub at: Millis,
}

/// The messages the node is holding for a thread.
///
/// A message sent into a running turn is not allowed to stop what the turn
/// is doing. A harness that reads only between steps is given it when
/// the action in progress has returned, and until then the node holds it.
/// This frame names every message held for the thread now, by the id the hub
/// gave each. It is sent when that changes, with no message when none is
/// held any more, and whole again after every reconnect. A held message is
/// never dropped: if the turn ends first it starts the next one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeldFrame {
    pub thread: ThreadId,
    #[serde(default)]
    pub messages: Vec<String>,
    pub at: Millis,
    /// Of `messages`, the durable messages of the hub's own whose frames the
    /// node answered already (given into a turn that was then cut, or ended
    /// before the agent took them), which no turn runs to take now: the node
    /// hands them back, never giving them itself, for the hub to carry into
    /// the thread's queue as it does any steer that missed its turn. Said
    /// again in every frame for the thread (and after every reconnect) until
    /// the hub says it took them ([`HubFrame::HeldReturned`]). Only to a hub
    /// that says [`HELD_RETURN_FEATURE`]; left out when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub returned: Vec<ReturnedMessage>,
}

/// A held message the node hands back to the hub ([`HeldFrame::returned`]):
/// the id the hub gave it, and its words as the hub sent them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnedMessage {
    pub id: String,
    pub text: String,
}

/// The hub took the messages a node handed back for a thread
/// ([`HeldFrame::returned`]): carried into its queue, or let go with an
/// archived thread. The node holds them no longer. Sent each time the node
/// hands them back, so one that is lost is sent again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldReturned {
    pub thread: ThreadId,
    #[serde(default)]
    pub messages: Vec<String>,
}

/// What the node ended after a turn was stopped. A stopped turn takes with
/// it everything it started: whatever of that was still alive a short while
/// after the stop was ended by the node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EndedFrame {
    pub thread: ThreadId,
    /// What was ended, each as the command it was started with or, where
    /// that is not known, its name.
    #[serde(default)]
    pub what: Vec<String>,
    /// The node could not tell what the turn started from the harness
    /// itself, so it ended the thread's processes. The thread stays and can
    /// take another turn.
    #[serde(default)]
    pub processes: bool,
    pub at: Millis,
}

/// A thread's harness calls one of the tools the hub gave the thread. The
/// hub answers with [`ToolResult`] under the same `call`. Until it does the
/// node sends this again after every reconnect, so the hub may see a call
/// twice and must do it once. With no answer in the time the settings give,
/// the harness is told the hub did not answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolCallFrame {
    /// Chosen by the node, and never used twice.
    pub call: String,
    pub thread: ThreadId,
    pub tool: String,
    #[serde(default)]
    pub arguments: serde_json::Value,
    pub at: Millis,
}

/// A call of one of the hub's tools ([`ToolCallFrame`]) that nobody waits
/// for any longer: its harness cancelled it, its relay ended, its time ran
/// out, or its thread's turn was stopped. The node has forgotten it and
/// never sends it again. The hub stops a read that changes nothing, and any
/// call that has not started its work, where it stands (and anything it
/// waits on, a Memory answer included), and answers nothing. A command that
/// started is let finish, so none is left half done and unrecorded: the hub
/// keeps its answer and still sends it ([`HubFrame::ToolResult`]). A node
/// must expect that late answer and let it go, harmless: nothing waits for
/// it any more. One for a call the hub has answered already, or never had,
/// changes nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CancelToolCall {
    /// The [`ToolCallFrame::call`] given up on.
    pub call: String,
    pub thread: ThreadId,
}

/// How much of its context a thread has used, as the engine or the agent
/// harness last said. Either number may be unknown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextFrame {
    pub thread: ThreadId,
    #[serde(default)]
    pub used: Option<u64>,
    #[serde(default)]
    pub limit: Option<u64>,
    pub at: Millis,
}

/// A running turn has shown nothing new for longer than it is allowed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuietFrame {
    pub thread: ThreadId,
    /// When it last made progress.
    pub since: Millis,
    /// How long it has been quiet.
    pub quiet_ms: u64,
    #[serde(default)]
    pub last_seq: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Heartbeat {
    pub at: Millis,
    #[serde(default)]
    pub running: u32,
    #[serde(default)]
    pub warm: u32,
    /// Pieces kept on the node and not yet acknowledged.
    #[serde(default)]
    pub unacknowledged: u64,
    /// The time from the node first having a piece to the piece leaving, over
    /// the pieces sent since the last heartbeat: median and longest.
    #[serde(default)]
    pub delay_ms_median: Option<u32>,
    #[serde(default)]
    pub delay_ms_max: Option<u32>,
    /// How often this node beats, in milliseconds: the hub scales how long
    /// it lets the node say nothing by it. None from an older node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_ms: Option<u64>,
    /// Each system job ([`HubFrame::AskHarness`]) whose run has begun on
    /// this node, with how long since anything came from its harness. A job
    /// still waiting its turn is not listed. Empty from an older node.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<JobProgress>,
}

/// How one system job's run on a node stands, as of its node's heartbeat.
/// Ages, not times: the node's clock and the hub's need not agree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobProgress {
    /// The hub's id for the job ([`AskHarness::id`]).
    pub id: String,
    /// How long its run has been going.
    pub running_ms: u64,
    /// How long since the last event of its run (its harness's output of
    /// any kind), or since it began where none came yet.
    pub quiet_ms: u64,
    /// Whether anything at all came from its run yet.
    #[serde(default)]
    pub heard: bool,
}

/// What became of a frame the hub sent, by that frame's `id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Applied {
    pub id: String,
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    /// Not done because its thread was stopped (or archived) while it
    /// waited to begin: a turn's start whose files were still being
    /// copied ([`STOPPED_BEFORE_BEGAN`]). What becomes of its message is
    /// the hub's to say, by who stopped it: a member's or an agent's stop,
    /// or the thread archived, drops it (a member's stays in the thread as
    /// it was sent, to send again or edit); a stop the hub sent itself, for
    /// something else of the thread's, lets it run again cleanly, with no
    /// notice that it could not start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// A turn's start that rotated its thread's harness session in place
    /// ([`StartTurn::fresh_session`]): the old session's process ended, the
    /// next run on a fresh one, the brief told. False for any other frame,
    /// a turn that failed, and one whose harness held live work, which
    /// kept the old session. Said again the same way for the same frame.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rotated: bool,
}

/// What a node made of the files a turn's start or a steer let it make a
/// smaller copy of and give natively
/// ([`StagedAttachment::native_preview_max_bytes`]). The hub kept the most
/// each might take of what the thread's session holds; this says what each
/// took. Said once, as the files were copied: not again for a frame sent
/// again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreviewsMade {
    /// The id of the turn's start or the steer.
    pub id: String,
    pub thread: ThreadId,
    /// One for each such file, in the order it was named.
    pub made: Vec<PreviewMade>,
}

/// One file of a [`PreviewsMade`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewMade {
    pub attachment: AttachmentId,
    /// The bytes of the copy given natively; 0 where none was made, or
    /// none that goes natively.
    #[serde(default)]
    pub size: u64,
}

/// Why a turn's start was not done when its thread was stopped while its
/// files were copied ([`Applied::stopped`]).
pub const STOPPED_BEFORE_BEGAN: &str = "the turn was stopped before it began, while its files were copied";
