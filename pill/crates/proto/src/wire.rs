//! The frames between a node and a hub.
//!
//! A node dials out to a hub and keeps one connection. Each frame is one JSON
//! object in one WebSocket text message, tagged by `frame`.
//!
//! Frames only ever gain fields. Every field added after the first version has
//! a default, and a frame whose tag is not known reads as `Unknown` and is
//! ignored, so an older node and a newer hub (or the reverse) keep working.
//!
//! What must not be lost travels in the per-thread list: [`EntryFrame`]s carry
//! a sequence number, the node keeps each one on disk until the hub sends an
//! [`Ack`] for it, and after a disconnect the node sends again everything not
//! yet acknowledged. Delivery is at least once; the hub drops a repeat by
//! `(thread, seq)`. Everything else a node sends says how things are now and
//! is sent again after a reconnect.
//!
//! Nothing here names a harness, a provider or a kind of work: a
//! harness's name and its settings are data the hub sends.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::{AskId, AttachmentId, JobId, Millis, NodeId, ProjectId, RoutineId, RunId, ThreadId, TurnId};
use crate::routine_script::{GateEvaluation, GateMode, RoutineScript, RoutineWatchReport};
use crate::transcript::{EntryBody, MessageFrom};

mod git_handoff;
mod hub_frame;
mod node_frame;
mod past;
mod readers;
mod routine_script;

pub use git_handoff::*;
pub use hub_frame::*;
pub use node_frame::*;
pub use past::*;
pub use readers::*;
pub use routine_script::*;

/// The newest version of these frames a node or hub speaks. It goes up only
/// when an old reader could no longer make sense of a new writer.
pub const WIRE_VERSION: u32 = 1;

/// The oldest version of these frames this side still speaks. A hello says
/// both ends ([`Hello::min_version`], [`Hello::max_version`]); the hub picks
/// the highest both speak and says it in [`Welcome::wire`].
pub const WIRE_MIN_VERSION: u32 = 1;

/// How long a node keeps a bulk frame (a piece of a file, a page of a
/// folder, a past session or changes) waiting for its line before it lets
/// it go unsent. Shared by both ends: the node drops frames past it, and
/// every wait of the hub for a bulk answer (a file read, a look on every
/// machine, a page of a past session) is held to it at compile time, so a
/// wait raised past it can never leave the hub waiting for a frame the
/// node already dropped. Across mixed versions, lowering it is safe only
/// when hubs upgrade before nodes: a node that drops sooner under a hub
/// still holding the old wait leaves that hub waiting out a frame already
/// dropped. A hub wait raised above 30 s must wait until no supported node
/// still enforces the old 30 s `BULK_TTL`.
pub const BULK_TTL: std::time::Duration = std::time::Duration::from_secs(30);

/// How long a node keeps a branch handoff's bundle, or a piece of one,
/// waiting for its line before it lets it go unsent: as long as the hub
/// waits for it, far longer than for the rest of what answers a read
/// ([`BULK_TTL`]). Shared by both ends, and the hub's wait held to it at
/// compile time, for the same reason. A hub wait raised above 300 s must
/// wait until no supported node still enforces this one.
pub const GIT_BUNDLE_TTL: std::time::Duration = std::time::Duration::from_secs(300);

/// What this side of the node line can do beyond the frames of its version,
/// said in [`Hello::features`]; the hub answers with those both have.
/// `microvm`: the node runs a turn's commands in an Isolated VM when the
/// turn names one ([`StartTurn::isolated`]), takes [`Settings::vm`] and
/// [`HubFrame::VmStop`], and says what its VM can do ([`NodeFrame::Vm`]).
/// `microvm_network`: the node gives its VMs the network as
/// [`crate::vm::VmNetwork`] says, from [`crate::vm::VmSettings::network`]
/// narrowed by a turn's [`crate::vm::Isolation::network`]. The hub sends
/// `Isolation::network` only to a node that has it, and never sends a turn
/// whose VM must be narrower than the default (off, or without the LAN) to
/// one that does not.
/// `harness_ask_bare`: the node runs a system job (Memory's answer, a thread's
/// name, a dictation's cleanup) as one turn of a harness in an empty,
/// ephemeral chat with no tools ([`HubFrame::AskHarness`]), and answers with
/// [`NodeFrame::HarnessAnswer`]. The hub sends `AskHarness` only to a node
/// that has it. (Named `_bare` since its jobs run bare, with no tool of any
/// kind: a node from before that never says it, so it is never sent one.)
/// `gateway_tunnel`: a cloud thread sandbox (`pill-node sandbox-server`)
/// carries its harnesses' model requests to the hub's gateway over this
/// connection ([`crate::sandbox_tunnel`]): [`NodeFrame::GatewayHttpReq`] and
/// the frames after it, answered with [`HubFrame::GatewayHttpHead`],
/// [`HubFrame::GatewayHttpChunk`] and [`HubFrame::GatewayHttpEnd`]. A
/// sandbox sends them only to a hub whose welcome says it.
/// `tool_catalog_hash`: the hub sends a list of tools once per connection as
/// a [`HubFrame::ToolCatalog`] under its [`tool_catalog_hash`], and gives each
/// thread its list by that hash ([`HubFrame::ToolsRef`]) in place of a whole
/// [`HubFrame::Tools`]. The node keeps each list once, by its hash. A node
/// without it is sent [`HubFrame::Tools`] as before.
/// `durable_steer`: the node reads [`Steer::ephemeral`]. What the hub sends
/// of itself goes only into a turn that runs there, never starting one; one
/// that misses its turn is dropped when ephemeral, and else refused, so the
/// hub carries it into the thread's next turn. A node from before drops
/// every steer of the hub's own when its turn is stopped or cut, so the hub
/// never sends it a durable one (an ask's answer, a wake): it queues it on
/// the thread instead.
/// `connection_check`: the node checks a connection's CLI, MCP server or
/// reader on its machine when asked ([`HubFrame::CheckConnection`]) and
/// answers with [`NodeFrame::ConnectionChecked`] under the same id. A node
/// without it is never asked, and its connections wait for one that has it.
/// `stage_attachments`: a turn's files kept on the hub travel with it as
/// [`TurnMessage::staged`]; the node copies each onto its own machine with
/// [`NodeFrame::ReadAttachment`], answered by [`HubFrame::AttachmentPiece`],
/// and names its own copy in place of the hub's path. A node without it
/// passes `staged` over and the turn goes as before.
/// `computer_use`: the node runs the bundled `cua-driver` and offers its
/// tools to every harness as `pill_cua` ([`crate::cua`]). It says how its
/// driver stands ([`NodeFrame::Cua`], [`Hello::computer_use`]), sends each
/// thread's live frames ([`NodeFrame::CuaPip`]) and writes each thread's
/// computer-use actions and lease into its list
/// ([`crate::transcript::EntryBody::CuaAction`]); the hub sends its
/// settings ([`Settings::computer_use`]) and the member's stops and
/// restarts ([`HubFrame::Cua`]). A node offers no computer use at all to a
/// hub without it, and a hub sends none of it to a node without it.
/// `cua_takeover`: a person may take over the desktop a thread of the node's
/// holds ([`crate::cua::CuaControl::Takeover`]) and drive it from the app
/// ([`HubFrame::CuaInput`]), its agent held back meanwhile.
/// `cancel_tool_call`: a call of the hub's tools the node no longer waits
/// for (its harness cancelled it with `notifications/cancelled`, its relay
/// ended, its time ran out, or its turn was stopped) is said to the hub
/// ([`NodeFrame::CancelToolCall`]): the hub stops a read, or a call that
/// has not started its work, and a Memory answer it was waiting on is
/// stopped on its node too ([`HubFrame::CancelAsk`]); a command that
/// started is let finish, and its answer may still come
/// ([`HubFrame::ToolResult`]), for the node to let go. The node sends it only
/// to a hub whose welcome says it.
/// `attachment_notes`: a turn's file descriptors travel apart from its
/// words ([`TurnMessage::attachment_notes`]); the node gives them to the
/// agent and keeps its transcript to the words alone. A node without it is
/// sent them folded into `text`, as before.
/// `thread_entry`: the node takes [`HubFrame::ThreadEntry`], an entry of a
/// thread's transcript said by the hub (a question put to another model,
/// or one between threads) under a stable key, and writes it into that
/// thread's transcript in place, idle or running. A node without it is
/// never sent one: the entry is left out, and nothing waits on it.
/// `read_only_consult`: the node runs a consult that reads its asking
/// thread's folder ([`AskHarness::read_only_thread`]) in a home of the
/// job's own, held to reading on Claude Code and Codex alone. A node
/// without it is never asked one.
/// `block_retract`: a piece may take back the text or thinking of a block
/// already sent ([`EntryFrame::retract`]): the words a harness's abandoned
/// model request streamed before it sent the request again. A piece that
/// says it carries nothing else, so a hub without it keeps it as an empty
/// piece and draws nothing of it: the block stays as it was closed.
/// `system_message`: the node reads a message the hub or the record wrote
/// (or a routine sent) as [`MessageFrom::System`]
/// ([`SYSTEM_MESSAGE_FEATURE`]). A node from before could not read a frame
/// that held one, so it is told such a message as from the thread itself,
/// as it was before.
/// `project_mentions`: the node reads [`crate::mention::TurnMention::Project`]
/// in a message's `mentions` ([`PROJECT_MENTIONS_FEATURE`]). A node from
/// before reads `mentions` as a closed list and would refuse the whole
/// frame, so it is sent none: the turn is still told what was tagged in
/// the message's `context`.
/// `harness_sign_in`: the node takes [`HubFrame::HarnessSignIn`] (a
/// harness's own account on the node's machine: how it stands, a
/// device-code sign-in started or called off, a sign-out) and answers with
/// [`NodeFrame::HarnessSignInState`] under its id. A node without it is
/// never sent one: the hub says to update that machine's pill.dev.
/// `harness_updates.v1`: the node takes [`HubFrame::HarnessUpdates`] (how
/// an installed harness's CLI stands against its newest release, a check
/// for one, an update applied or called off) and answers with
/// [`NodeFrame::HarnessUpdatesState`] under its id. A node without it is
/// never sent one: the hub says to update that machine's pill.dev.
/// `steer_only_running`: the node reads [`Steer::only_running`]. A steer so
/// marked (a durable one the hub sends again, after a reconnect, into a
/// turn the node may no longer have) never starts a turn: with none
/// running there it is refused (`Applied { ok: false }`), so the hub folds
/// it into the thread's next message. With one running it goes into that
/// turn, and is held for it, as any steer is, while the turn's action or
/// a message before it waits (so, held when that turn ends, it goes
/// where held messages go). One the node already did is answered from
/// its note of that frame, never given twice. A node without it is never sent
/// a member's or an agent's steer again once it went out
/// ([`STEER_ONLY_RUNNING_FEATURE`]).
/// `harness_models`: the node lists the models a harness signed in on its
/// own machine serves
/// ([`crate::api::NODE_MODEL_DISCOVERY_HARNESSES`]: Muse Code, Codex and
/// Claude Code) and sends them as [`NodeFrame::HarnessModels`]
/// ([`HARNESS_MODELS_FEATURE`]). A hub without it is never sent one.
/// `integration_exec`: the node runs an integration it keeps for a thread
/// elsewhere, or a live step of an extension's setup, as the hub orders
/// ([`HubFrame::Integration`]), and answers with
/// [`NodeFrame::IntegrationAnswer`] under its id
/// ([`crate::integrations_exec::INTEGRATION_EXEC_FEATURE`]). A node without
/// it is never sent one.
/// `integration_profiles_v2`: the node runs what a profile adds to a run
/// (seed files, folders, file secrets, bound arguments), a probe's cleanup
/// and site check, an integration's install and its kept secrets set,
/// cleared and told present, on any system
/// ([`crate::integrations_exec::INTEGRATION_PROFILES_V2_FEATURE`]). A node
/// without it is never sent one.
/// `integration_mcp_probe`: the node checks a stdio MCP server's sign-in
/// itself, its handshake and its manifest's read-only test tool
/// ([`crate::integrations_exec::INTEGRATION_MCP_PROBE_FEATURE`]). A node
/// without it is never sent such a probe.
/// `integration_mcp_json_probe`: the node holds that test tool's answer to
/// the manifest's `test_json_match`, failing closed
/// ([`crate::integrations_exec::INTEGRATION_MCP_JSON_PROBE_FEATURE`]). A
/// node without it is never sent such a probe.
/// `integration_custom_plugins`: the node reads one of its owner's own
/// plugin files for the hub, held to its folder and size
/// ([`crate::integrations_exec::INTEGRATION_CUSTOM_PLUGINS_FEATURE`]). A
/// node without it is never sent one.
/// `integration_runtime_v3`: the node checks a probe's JSON, points a
/// profile's file variables, scrubs an integration's own output redaction
/// and runs the owner's sign-out step
/// ([`crate::integrations_exec::INTEGRATION_RUNTIME_V3_FEATURE`]). A node
/// without it is never sent one.
/// `integration_aws_sso`: the node signs a profile in to AWS IAM Identity
/// Center itself and mints its role credentials before each run
/// ([`crate::integrations_exec::INTEGRATION_AWS_SSO_FEATURE`]). A node
/// without it is never sent a run that carries one.
/// `session_rotation`: the node rotates a thread's harness session in
/// place for a turn marked [`StartTurn::fresh_session`], prepends the
/// turn's [`StartTurn::rotation_brief`] only when it did, and says so in
/// [`Applied::rotated`] ([`SESSION_ROTATION_FEATURE`]). A node without it is
/// never sent either, and the thread's rotation stays pending.
/// `integration_secret_config_file`: the node writes a run's own config
/// file from the profile's kept secrets and points the manifest's flag at
/// it ([`crate::integrations_exec::INTEGRATION_SECRET_CONFIG_FILE_FEATURE`]).
/// A node without it is never sent one: an older node would drop the file
/// and the tool would read its owner's own config instead.
/// `integration_pinned_config_file`: the node writes a run's own config file
/// from the manifest's fixed text and points the manifest's flag at it
/// ([`crate::integrations_exec::INTEGRATION_PINNED_CONFIG_FILE_FEATURE`]).
/// A node without it is never sent one: an older node would drop the file
/// and the tool would read the config of the folder it runs in instead.
/// `integration_isolate_home`: the node points `HOME` at the profile's own
/// folder on macOS too where a run asks for it
/// ([`crate::integrations_exec::INTEGRATION_ISOLATE_HOME_FEATURE`]). A node
/// without it is never sent one: an older node would drop the ask and, on
/// macOS, run the tool in its owner's own home. A Telegram sign-out alone
/// still goes to an older Mac: it only removes the kept session and runs
/// nothing in any `HOME`
/// ([`crate::integrations_exec::IntegrationOp::needs_isolate_home_feature`]).
/// `integration_run_folder`: the node starts a run in the folder it names,
/// the calling thread's own or one its profile keeps
/// ([`crate::integrations_exec::INTEGRATION_RUN_FOLDER_FEATURE`]). A node
/// without it is never sent one: an older node would run the tool in its
/// throwaway folder.
/// `integration_home_secret_files`: the node writes a profile's kept secret
/// to a file under the profile's own `HOME` where a run asks for it
/// ([`crate::integrations_exec::INTEGRATION_HOME_SECRET_FILES_FEATURE`]). A
/// node without it is never handed one.
/// `integration_oauth_device`: the node signs a profile in, and out, with
/// OAuth's device grant itself and keeps the token there
/// ([`crate::integrations_exec::INTEGRATION_OAUTH_DEVICE_FEATURE`]). A node
/// without it is never sent either step.
/// `integration_exec_stdin`: the node pipes a run's own standard input
/// ([`crate::integrations_exec::IntegrationOp::Exec`]'s `stdin`) to the
/// program, then closes it
/// ([`crate::integrations_exec::INTEGRATION_EXEC_STDIN_FEATURE`]). A node
/// without it is never sent one: an older node would drop the input and run
/// the program on an empty one.
/// `integration_exec_output_file`: the node gives back a run's standard
/// output as bytes, scrubbed byte for byte
/// ([`crate::integrations_exec::IntegrationOp::Exec`]'s `raw_stdout`), for
/// the hub to write to the thread's `output_file`
/// ([`crate::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE`]). A
/// node without it is never sent one: an older node would give back lossy
/// text.
/// `integration_exec_output_file_stream`: the node gives back up to 64 MiB
/// of it, keeping what is past 8 MiB in a private file the hub reads a
/// piece at a time
/// ([`crate::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE`]).
/// A node without it is asked for 8 MiB at most, and never for a piece.
/// `integration_exec_input_files`: the node puts files of the calling
/// thread's in a run's own folder before its program starts, those past
/// 4 MiB staged a piece at a time first
/// ([`crate::integrations_exec::INTEGRATION_EXEC_INPUT_FILES_FEATURE`]). A
/// node without it is never sent any: an older node would drop them and run
/// the program in an empty folder.
/// `integration_appdrop`: the node reads an AppDrop build offline and
/// uploads it with a one-time token on its driver's stdin alone, to
/// `https://appdrop.app` alone
/// ([`crate::integrations_exec::INTEGRATION_APPDROP_FEATURE`]). A node
/// without it is never sent either.
/// `integration_git_token`: the node hands the hub a forge profile's own
/// Git token, from its kept secrets or its CLI in the profile's folder
/// ([`crate::integrations_exec::INTEGRATION_GIT_TOKEN_FEATURE`]). A node
/// without it is never asked for one.
/// `integration_local_secret_import`: the node reads a built-in way's one
/// secret itself, read-only, from an app signed in on that machine
/// (Flighty for macOS) and keeps it sealed there
/// ([`crate::integrations_exec::INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE`]).
/// Said on every system: one the source is not for refuses it in words.
/// `integration_local_signin_adopt`: the node looks for a sign-in a
/// built-in's own CLI or app keeps on that machine, and copies it into a
/// profile on the owner's click once its live check passes
/// ([`crate::integrations_exec::INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE`]).
/// `integration_profile_secret_copy`: the node copies kept secrets from one
/// of its profiles to another by itself, so their values never cross the
/// wire ([`crate::integrations_exec::INTEGRATION_PROFILE_SECRET_COPY_FEATURE`]).
/// A node without it is never sent one.
/// `integration_telegram_auth`: the node signs a profile in to Telegram
/// itself, by a QR or a phone number and code, and takes the owner's
/// answers to a live session's prompts
/// ([`crate::integrations_exec::INTEGRATION_TELEGRAM_AUTH_FEATURE`]). A
/// node without it is never sent either.
/// `integration_local_permission_native`: the node has macOS ask for what a
/// built-in needs, as Pill Node, and opens a pane of Privacy & Security
/// ([`crate::integrations_exec::INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE`]).
/// Said on every system: one that is no Mac asks nothing and opens none.
/// `helper_in_vm`: the node says whether the thread that asks for a run is
/// in one of its Isolated VMs ([`HELPER_IN_VM_FEATURE`]).
/// `held_return`: the node hands back to the hub, in [`HeldFrame::returned`],
/// a durable message of the hub's own it holds whose frame it answered
/// already, once no turn runs to take it, and lets it go when the hub says
/// it took it ([`HubFrame::HeldReturned`]) ([`HELD_RETURN_FEATURE`]). A
/// node without it keeps such a message for the hub's next turn, as before;
/// a hub without it is never handed one, nor sent the frame.
/// `asker_check`: the node asks whether a thread is still its to ask for,
/// before a run in one whose token it holds, or an answer to or stop of one
/// ([`ASKER_CHECK_FEATURE`]).
/// `integration_sandbox` and `integration_egress_confinement` are not
/// among them: a node says them only where it can hold a call from
/// elsewhere in the OS's own sandbox, its network included
/// ([`crate::integrations_exec::INTEGRATION_SANDBOX_FEATURE`],
/// [`crate::integrations_exec::INTEGRATION_EGRESS_CONFINEMENT_FEATURE`]).
pub const WIRE_FEATURES: &[&str] = &[
    "sends_bodies",
    "usage_import",
    "microvm",
    "microvm_network",
    "harness_ask_bare",
    "gateway_tunnel",
    TOOL_CATALOG_FEATURE,
    CONNECTION_CHECK_FEATURE,
    READER_RUN_FEATURE,
    "durable_steer",
    STAGE_ATTACHMENTS_FEATURE,
    CANCEL_TOOL_CALL_FEATURE,
    ATTACHMENT_NOTES_FEATURE,
    NATIVE_PDF_FEATURE,
    STAGED_BY_PATH_FEATURE,
    PREVIEWS_MADE_FEATURE,
    THREAD_ENTRY_FEATURE,
    INTEGRATION_SUGGEST_ENTRY_FEATURE,
    THREAD_BASES_FEATURE,
    CAP_ROUTINE_SCRIPTS,
    CAP_PAGE_ACTIONS,
    READ_ONLY_CONSULT_FEATURE,
    CONSULT_DETACH_FEATURE,
    CONSULT_WARM_SESSION_FEATURE,
    JOB_WAIT_FEATURE,
    crate::cua::CUA_FEATURE,
    crate::remote_cua::REMOTE_CUA_FEATURE,
    crate::cua::CUA_TAKEOVER_FEATURE,
    FILES_V2_FEATURE,
    HOLDS_BACKGROUND_FEATURE,
    BLOCK_RETRACT_FEATURE,
    SYSTEM_MESSAGE_FEATURE,
    PROJECT_MENTIONS_FEATURE,
    HARNESS_SIGN_IN_FEATURE,
    STEER_ONLY_RUNNING_FEATURE,
    HARNESS_MODELS_FEATURE,
    FILE_WRITE_FEATURE,
    HARNESS_UPDATES_FEATURE,
    crate::integrations_exec::INTEGRATION_EXEC_FEATURE,
    INTEGRATION_TRIGGERS_FEATURE,
    INTEGRATION_TRIGGER_V2_FEATURE,
    INTEGRATION_TRIGGER_V3_FEATURE,
    INTEGRATION_TRIGGER_SHARED_FEATURE,
    INTEGRATION_MCP_TRIGGERS_FEATURE,
    JOB_ENV_FEATURE,
    HARNESS_WARM_FEATURE,
    CREATE_BASE_FEATURE,
    crate::integrations_exec::INTEGRATION_PROFILES_V2_FEATURE,
    HUB_SKILLS_FEATURE,
    SKILL_BUNDLES_FEATURE,
    HUB_MCP_PROXY_FEATURE,
    GIT_HANDOFF_FEATURE,
    GIT_FETCH_REFS_FEATURE,
    GIT_CHECKPOINT_BRANCHES_FEATURE,
    GIT_BRIDGE_MULTIPACK_FEATURE,
    GIT_BUNDLE_DISCARD_FEATURE,
    GIT_ORDER_REPLAY_FEATURE,
    CROSS_HARNESS_HANDOFF_FEATURE,
    DRAINING_SLOTS_FEATURE,
    crate::integrations_exec::INTEGRATION_MCP_PROBE_FEATURE,
    crate::integrations_exec::INTEGRATION_CUSTOM_PLUGINS_FEATURE,
    crate::integrations_exec::INTEGRATION_RUNTIME_V3_FEATURE,
    crate::integrations_exec::INTEGRATION_OWNER_STEP_STREAM_FEATURE,
    crate::integrations_exec::INTEGRATION_OWNER_STEP_INPUT_FEATURE,
    crate::integrations_exec::INTEGRATION_MCP_JSON_PROBE_FEATURE,
    crate::integrations_exec::INTEGRATION_AWS_SSO_FEATURE,
    crate::integrations_exec::INTEGRATION_RETENTION_PURGE_FEATURE,
    CODEX_SECURITY_SCAN_FEATURE,
    TOOL_RUN_SHAPES_FEATURE,
    TOOL_RUN_TEXT_ARGS_FEATURE,
    TOOL_RUN_INPUT_ARGS_FEATURE,
    TOOL_RUN_TOOL_KEY_FEATURE,
    SESSION_ROTATION_FEATURE,
    FILES_AGENT_READS_FEATURE,
    FILES_AGENT_WRITES_FEATURE,
    FILES_FOLDER_POLICY_FEATURE,
    crate::integrations_exec::INTEGRATION_SECRET_CONFIG_FILE_FEATURE,
    crate::integrations_exec::INTEGRATION_PINNED_CONFIG_FILE_FEATURE,
    OS_PERMISSION_ALERT_FEATURE,
    crate::integrations_exec::INTEGRATION_EXEC_STDIN_FEATURE,
    crate::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE,
    crate::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE,
    crate::integrations_exec::INTEGRATION_EXEC_INPUT_FILES_FEATURE,
    HUB_COMPACT_FEATURE,
    crate::integrations_exec::INTEGRATION_APPDROP_FEATURE,
    REMOTE_JOB_FEATURE,
    crate::integrations_exec::INTEGRATION_GIT_TOKEN_FEATURE,
    crate::integrations_exec::INTEGRATION_VAULT_LEASE_FEATURE,
    crate::terminal::TERMINAL_PTY_FEATURE,
    crate::terminal::TERMINAL_CLIPBOARD_FEATURE,
    TOOL_RESULT_IMAGES_FEATURE,
    crate::integrations_exec::INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE,
    crate::integrations_exec::INTEGRATION_PROFILE_SECRET_COPY_FEATURE,
    crate::integrations_exec::INTEGRATION_TELEGRAM_AUTH_FEATURE,
    crate::storage::NODE_STORAGE_GC_FEATURE,
    crate::spotlight::NODE_SPOTLIGHT_EXCLUSIONS_FEATURE,
    crate::integrations_exec::INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE,
    crate::integrations_exec::INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE,
    OAUTH_CALLBACK_DELIVER_FEATURE,
    OAUTH_CALLBACK_ACK_FEATURE,
    crate::integrations_exec::INTEGRATION_ISOLATE_HOME_FEATURE,
    crate::integrations_exec::INTEGRATION_RUN_FOLDER_FEATURE,
    crate::integrations_exec::INTEGRATION_HOME_SECRET_FILES_FEATURE,
    crate::integrations_exec::INTEGRATION_OAUTH_DEVICE_FEATURE,
    crate::verification::VERIFICATION_REQUIRED_FEATURE,
    HELPER_IN_VM_FEATURE,
    HELD_RETURN_FEATURE,
    ASKER_CHECK_FEATURE,
    NODE_DIAGNOSTICS_FEATURE,
    HOST_END_FEATURE,
];

/// `helper_in_vm`: the node says in [`HelperFrame::in_vm`] whether the thread
/// that asks for a run is in one of its Isolated VMs, and the hub reads it. A
/// node says it only to a hub whose welcome names this. A hub takes a node
/// without it to have said nothing, and goes by what it knows itself.
pub const HELPER_IN_VM_FEATURE: &str = "helper_in_vm";

/// `asker_check`: a node that holds the token of the thread a run is asked for
/// in, so has no leave to ask for ([`HelperFrame`]), asks the hub all the same
/// whether the thread that asks still runs on it ([`AskerCheck`]), and starts
/// nothing unless the hub says so ([`AskerChecked`]). It asks the same before
/// one thread's agent answers what another asks, or stops its turn. A node asks
/// it only of a hub whose welcome names this; with one from before, the token is
/// enough for a run, and an answer or a stop is refused.
pub const ASKER_CHECK_FEATURE: &str = "asker_check";

/// `node_diagnostics`: the node sends its own look at its disk, logs and
/// stores ([`NodeFrame::Diagnostics`]), and the hub keeps the last one for
/// `node.diagnostics`. A node never sends one to a hub without it.
pub const NODE_DIAGNOSTICS_FEATURE: &str = "node_diagnostics";

/// `host_end`: the node reads an end of what a thread left on the machine
/// alone ([`host_end_id`]) and leaves the thread's Isolated VM, and what runs
/// in it, as they are; and as a turn takes a thread into its VM, it ends by
/// itself what the thread left on the machine. A node without it ends the
/// thread there whole, its VM too.
pub const HOST_END_FEATURE: &str = "host_end";

/// The id of a [`HubFrame::EndThread`] that ends what `thread` left on the
/// machine alone: a contact's, that may run there no more. `at`: the record's
/// revision as it is sent.
pub fn host_end_id(thread: &ThreadId, at: impl std::fmt::Display) -> String {
    format!("end:{thread}:host:{at}")
}

/// Whether an [`HubFrame::EndThread`]'s id is one of [`host_end_id`]'s.
pub fn is_host_end(id: &str) -> bool {
    id.starts_with("end:") && id.split(':').nth(2) == Some("host")
}

/// `tool_result_images`: the node reads [`ToolResult::images`] and gives
/// each to the harness as an MCP image content block
/// (`{"type":"image","data":…,"mimeType":…}`) beside the text. A hub
/// moves a picture's bytes out of a tool's JSON into `images` only for a
/// node that says it; one without it gets the JSON as ever, its
/// `bytes_b64` in the text.
pub const TOOL_RESULT_IMAGES_FEATURE: &str = "tool_result_images";

/// `remote_job`: the node runs [`RunJob::folder`] and [`RunJob::remote`]
/// (a remote command from a thread at another place, in the folder asked
/// or the machine's home), and refuses a remote one while its settings say
/// remote commands are off ([`Settings::remote_commands`]). A node without
/// it is never sent a remote job, nor one naming a folder: the job fails at
/// once, saying to update that machine's Pill.
pub const REMOTE_JOB_FEATURE: &str = "remote_job";

/// `machine_telemetry`: the node answers [`HubFrame::ReadMachineTelemetry`]
/// with [`NodeFrame::MachineTelemetry`] under its id: its own machine's
/// CPU, memory, GPU, disk, network and battery, and the apps holding its
/// memory and spending its power (`crate::telemetry`), sampled only while
/// someone reads it. Never in [`WIRE_FEATURES`]: a node says it only on a
/// machine of the owner's, never in a cloud sandbox, which refuses the read
/// too ([`HOST_FEATURES`]). A node without it is never sent one:
/// `node.telemetry` says the machine cannot say it yet.
pub const MACHINE_TELEMETRY_FEATURE: &str = "machine_telemetry";

/// `create_base`: the node keeps [`CreateThread::base`] before it makes the
/// thread, and numbers what it says of it after that. A hub never makes a
/// fork (`thread.fork`, its conversation copied in) on a node without it:
/// one from before numbers the fork from 1, and what its first turn says
/// would land on the pieces the copy holds.
pub const CREATE_BASE_FEATURE: &str = "create_base";

/// `harness_warm`: the node takes [`HubFrame::WarmHarness`] and may open a
/// bare standby of that harness (its process started, nothing sent to its
/// model) for the matching [`HubFrame::AskHarness`] that follows. A node
/// without it is never sent one; an older node reads one as
/// [`HubFrame::Unknown`] and passes it over.
pub const HARNESS_WARM_FEATURE: &str = "harness_warm";

/// `file_write`: the node saves files back crash-safe for the hub
/// (`pill_files::write`): [`HubFrame::FileStat`], [`HubFrame::FileStage`],
/// [`HubFrame::FileCommit`], [`HubFrame::FileHistory`],
/// [`HubFrame::FileRestore`] and [`HubFrame::FileAbortStages`], each
/// answered under its id ([`NodeFrame::FileStatResult`] and the rest). A
/// node without it is never sent one: the hub says to update that machine.
pub const FILE_WRITE_FEATURE: &str = "file_write";

/// `job_env`: the node adds [`RunJob::env`] (kept secrets the hub resolved
/// for a job, by their variables' names) to the job's environment, and
/// nowhere else. A node without it is never sent a job that names secrets:
/// the job fails at once, saying to update that machine's pill.dev, never
/// runs without them.
pub const JOB_ENV_FEATURE: &str = "job_env";

/// `tool_run_shapes`: the node reads a `tool_run` call in every shape the
/// hub runs it in ([`crate::tool_run::unwrap`]: `arguments` for `args`,
/// prefixed or dotted names, `tool_run` of `tool_run`, a call written into
/// `name`) but `args` sent as JSON text or under `input`, and a tool named
/// by `tool`, which [`TOOL_RUN_TEXT_ARGS_FEATURE`],
/// [`TOOL_RUN_INPUT_ARGS_FEATURE`] and [`TOOL_RUN_TOOL_KEY_FEATURE`] say it
/// reads, so it waits for, sends
/// again and tells a late answer of the tool the hub runs. A hub holds back,
/// for a node without it, the shapes that node reads as another call (the
/// hub's `tools::held_back`).
pub const TOOL_RUN_SHAPES_FEATURE: &str = "tool_run_shapes";

/// `tool_run_text_args`: the node reads a `tool_run`'s `args` sent as the
/// JSON text of an object as that object
/// ([`crate::tool_run::args_text`]), as the hub does. A node without it
/// takes such a call for a refused one, so the hub runs one for it only
/// where that does no harm: a read that does not wait long.
pub const TOOL_RUN_TEXT_ARGS_FEATURE: &str = "tool_run_text_args";

/// `tool_run_input_args`: the node reads a `tool_run`'s `input` as its
/// `args` where it has none, as the hub does. A node without it passes
/// `input` over and takes the tool for one run with no arguments, so the
/// hub runs such a call for it only where it does not wait long (that node
/// would give a long one up early), never for `consult_model` given as
/// `input`, and, nested in another `tool_run`, only for a read (that node
/// could not say a late command may still be done).
pub const TOOL_RUN_INPUT_ARGS_FEATURE: &str = "tool_run_input_args";

/// `tool_run_tool_key`: the node reads a `tool_run`'s `tool` as its `name`
/// where it has none ([`crate::tool_run::name_key_in`]), as the hub does. A
/// node without it takes such a call for a refused one, so the hub runs one
/// for it only where that does no harm: a read that does not wait long.
pub const TOOL_RUN_TOOL_KEY_FEATURE: &str = "tool_run_tool_key";

/// The feature that says a node reads [`Steer::only_running`]: see
/// [`WIRE_FEATURES`].
pub const STEER_ONLY_RUNNING_FEATURE: &str = "steer_only_running";

/// `hub_skills`: the node takes the skills a turn is given by the hub
/// (`StartTurn.skills`), fetches the files it lacks
/// ([`crate::ReadSkillBlob`]) and lays out only those for the turn
/// (`architecture/centralized-skills-and-mcp`, Slice 2); it answers
/// [`HubFrame::DetectLocalSkills`] too.
pub const HUB_SKILLS_FEATURE: &str = "hub_skills";

/// `skill_bundles` (with [`HUB_SKILLS_FEATURE`]): a skill whose files a node
/// lacks is sent whole, packed in one archive
/// ([`NodeFrame::ReadSkillBundle`]). A node asks for one only of a hub whose
/// welcome names this: an older hub would pass the frame over and never
/// answer, so it is asked for the files one by one, as before.
pub const SKILL_BUNDLES_FEATURE: &str = "skill_bundles";

/// `cross_harness_handoff`: the node takes [`StartTurn::handoff`] (a
/// thread handed from one harness to another between turns, its earlier
/// conversation compiled by the hub alone, [`HandoffPayload`]), keeps each
/// harness's session of a thread apart (`thread_harness_sessions`, by
/// [`StartTurn::slot_id`]), and never lets its engine replay its own copy of
/// the conversation into a turn the hub manages ([`StartTurn::generation`]
/// said). A node without it is sent no handoff: a harness switched under it
/// goes on as it always did, the engine replaying what it kept.
pub const CROSS_HARNESS_HANDOFF_FEATURE: &str = "cross_harness_handoff";

/// `draining_slots` (NH-3, with [`CROSS_HARNESS_HANDOFF_FEATURE`]): the node
/// keeps a slot a handoff left still finishing background work draining in
/// its own engine chat ([`HandoffPayload::drains`]) while the thread's
/// foreground runs in another, at most [`MAX_DRAINING_SLOTS`] at once, its
/// stale wake turns cut off and its tool calls refused; tells the hub once
/// one is done ([`NodeFrame::SlotDrained`]); and takes a gated native resume
/// of a slot it left ([`HandoffPayload::delta`]). A node without it is never
/// told a handoff drains: it refuses one over live background work, as
/// before.
pub const DRAINING_SLOTS_FEATURE: &str = "draining_slots";

/// How many slots of one thread may drain background work at once beside
/// its foreground ([`DRAINING_SLOTS_FEATURE`]); a handoff past it waits.
pub const MAX_DRAINING_SLOTS: usize = 2;

/// What a node's refusal of a handoff says when the thread already has
/// [`MAX_DRAINING_SLOTS`] slots draining (NH-3): the hub tries the turn
/// again once one of them is done ([`NodeFrame::SlotDrained`]).
pub const DRAIN_CAP_REFUSED: &str = "earlier harnesses still finish theirs";

/// What a harness's slot can be left draining (NH-3): background commands
/// (`bash`) and agents of its own (`subagents`), finishing while the
/// thread's foreground runs in another harness. Only where its runtime
/// tracks that work and wakes its agent as it ends, so the node can tell
/// when it is done and cut off the stale wake ([`drain_caps`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrainCaps {
    pub bash: bool,
    pub subagents: bool,
}

impl DrainCaps {
    /// Whether a slot of the harness may be left draining at all.
    pub fn can_drain(self) -> bool {
        self.bash || self.subagents
    }
}

/// [`DrainCaps`] of `harness` (any name of it), one source of truth for hub
/// and node: Claude Code and Muse track their background work and wake as it
/// ends; every other harness (Codex, Pi, OpenCode, Antigravity, Codex
/// Security, one not known) fails closed, so a handoff over its live work
/// waits for it or its cancellation.
pub fn drain_caps(harness: &str) -> DrainCaps {
    match crate::api::harness_id(harness).as_str() {
        "claude-code" | "muse" => DrainCaps { bash: true, subagents: true },
        // The engine's stand-in agent tracks its background work as Claude
        // Code does: what the node's tests drain. Never a member's harness.
        "mock" => DrainCaps { bash: true, subagents: true },
        _ => DrainCaps::default(),
    }
}

/// What a slot's native session ran under, as one string (NH-3): its
/// harness, model, how it was signed in, and its posture. A slot is resumed
/// natively only under the very same ([`DeltaResume::expected_fingerprint`]);
/// anything else starts the target afresh from the hub's history.
pub fn execution_fingerprint(harness: &str, model: Option<&str>, route_mode: &str, reads_only: bool, isolated: bool, host_access: bool, ask_before: Option<&str>) -> String {
    format!(
        "v1|{}|{}|{route_mode}|ro={}|iso={}|host={}|ask={}",
        crate::api::harness_id(harness),
        model.map(str::trim).unwrap_or_default(),
        u8::from(reads_only),
        u8::from(isolated),
        u8::from(host_access),
        ask_before.unwrap_or_default()
    )
}

/// [`execution_fingerprint`] of a turn as its frame says it: what hub and
/// node both read off the one [`StartTurn`], so they never differ.
pub fn turn_fingerprint(order: &StartTurn) -> String {
    let ask_before = order.ask_before.and_then(|ask| serde_json::to_value(ask).ok()).and_then(|value| value.as_str().map(str::to_owned));
    execution_fingerprint(
        order.harness.as_deref().unwrap_or_default(),
        order.model.as_deref(),
        route_mode_of(order.auth.as_ref()),
        order.reads_only.unwrap_or(false),
        order.isolated.is_some(),
        order.host_access,
        ask_before.as_deref(),
    )
}

/// How a turn is signed in, as [`execution_fingerprint`] reads it.
pub fn route_mode_of(auth: Option<&TurnAuth>) -> &'static str {
    match auth {
        Some(TurnAuth::Api) => "api",
        Some(TurnAuth::Account { .. }) => "account",
        None => "none",
    }
}

/// `hub_mcp_proxy`: the node hosts the MCP servers the hub keeps for it
/// ([`crate::McpHostCatalog`]) and reaches others through the hub
/// ([`crate::McpProxyReq`]) (Slice 3), and is given the ones a turn may
/// use (`StartTurn.mcp_servers`). A node without it is never sent a
/// catalog, a proxied call or a test, and its turns are given none.
pub const HUB_MCP_PROXY_FEATURE: &str = "hub_mcp_proxy";

/// The feature that says a node reads [`MessageFrom::System`]: see
/// [`WIRE_FEATURES`].
pub const SYSTEM_MESSAGE_FEATURE: &str = "system_message";

/// The feature that says a node hands back what it held for a turn that no
/// longer runs ([`HeldFrame::returned`], [`HubFrame::HeldReturned`]): see
/// [`WIRE_FEATURES`].
pub const HELD_RETURN_FEATURE: &str = "held_return";

/// The feature that says a node rotates a thread's harness session in place
/// ([`StartTurn::fresh_session`], [`StartTurn::rotation_brief`],
/// [`Applied::rotated`]): see [`WIRE_FEATURES`].
pub const SESSION_ROTATION_FEATURE: &str = "session_rotation";

/// The feature that says a node reads a project tag in a message's
/// `mentions`: see [`WIRE_FEATURES`].
pub const PROJECT_MENTIONS_FEATURE: &str = "project_mentions";

/// The feature that says a node runs a turn the hub sends to compact a
/// thread's context ([`StartTurn::compact`]): its harness's own
/// `/compact`, its message kept out of the transcript. A node without it
/// is never sent one; its threads are compacted only by their harness.
pub const HUB_COMPACT_FEATURE: &str = "hub_compact";

/// WebSocket `Ping` payload sent by the hub while its reader is temporarily
/// behind taking a slow frame (`STALLED_PING`), distinct from an empty
/// `SilentWatch` liveness probe ping. RFC 6455 compliant endpoints echo it in
/// `Pong` automatically, so older nodes/hubs remain 100% compatible.
pub const BUSY_PING_PAYLOAD: &[u8] = b"pill:busy";

/// Why a hub closes the line of a node it no longer has, or turns its hello
/// away: its member removed it just now, it was removed while it was away,
/// or the hub knows no such node.
pub const NODE_REMOVED: &str = "this node is no longer paired";
pub const NODE_ACCESS_REMOVED: &str = "this node's access was removed";
pub const NODE_NOT_PAIRED: &str = "this node is not paired";

/// Whether a hub that ended a node's line for `reason` said by it that the
/// node is no longer its own. No other end says so: a hub that restarts, a
/// key it does not know, one that could not look.
pub fn says_node_removed(reason: &str) -> bool {
    [NODE_REMOVED, NODE_ACCESS_REMOVED, NODE_NOT_PAIRED].contains(&reason)
}

/// The feature that says a node takes [`HubFrame::HarnessSignIn`] and
/// answers with [`NodeFrame::HarnessSignInState`].
pub const HARNESS_SIGN_IN_FEATURE: &str = "harness_sign_in";

/// The feature that says the node sends, and the hub takes,
/// [`NodeFrame::HarnessModels`]: see [`WIRE_FEATURES`].
pub const HARNESS_MODELS_FEATURE: &str = "harness_models";

/// The feature that says a node takes [`HubFrame::HarnessUpdates`] and
/// answers with [`NodeFrame::HarnessUpdatesState`].
pub const HARNESS_UPDATES_FEATURE: &str = "harness_updates.v1";

/// The feature that says a hub takes a piece that takes a block back
/// ([`EntryFrame::retract`]).
pub const BLOCK_RETRACT_FEATURE: &str = "block_retract";

/// The feature that says a node takes a turn's file descriptors apart from
/// its words ([`TurnMessage::attachment_notes`]).
pub const ATTACHMENT_NOTES_FEATURE: &str = "attachment_notes";

/// The feature that says a node's engine sends a turn's PDFs to a model
/// natively where its harness takes them (MM-2: Claude Code's `document`
/// blocks). A node without it is never routed a PDF natively: its engine
/// would leave it out while the descriptor says it was shown.
pub const NATIVE_PDF_FEATURE: &str = "native_pdf";

/// The feature that says a node copies only a file's preview where the hub
/// keeps the file itself by its path ([`StagedAttachment::original_by_path`]).
/// A node without it is never asked to: such a file goes by its path alone.
pub const STAGED_BY_PATH_FEATURE: &str = "staged_original_by_path";

/// The feature that says a node tells what it made of the files a frame
/// asked it to make a smaller copy of ([`NodeFrame::PreviewsMade`]), and a
/// hub reads it. A node never says so to a hub without it; a hub never told
/// goes on counting the most each might have been.
pub const PREVIEWS_MADE_FEATURE: &str = "previews_made";
/// `files_v2`: the node answers [`HubFrame::ListVolumes`],
/// [`HubFrame::FindFiles`] and [`HubFrame::RecentFiles`]. A node without it
/// is never sent one: the hub says to update that machine's pill.dev at once.
pub const FILES_V2_FEATURE: &str = "files_v2";

/// `files_agent_reads`: the node answers an agent's reads the way a local
/// one is made: a [`ReadFile`] by lines (`start_line`, `end_line`,
/// `tail_lines`, `line_numbers`, answered with the [`FilePiece`]'s line
/// fields), a [`ListFolder`] a few levels deep (`depth`, `glob`,
/// `include_hidden`, `include_ignored`), and a [`SearchFiles`] made as an
/// agent's `unrestricted` read held to sealed compartments' walls
/// (`allowed_threads`), with `glob` and `context_lines`. A node without it
/// is never sent a search for an agent (the hub says to update it), nor a
/// listing more than one level deep; its reads by lines are cut by the hub
/// from plain pieces of bytes.
pub const FILES_AGENT_READS_FEATURE: &str = "files_agent_reads";

/// `files_agent_writes`: the node writes for an agent anywhere its user
/// may ([`WriteAuthority::Agent`]), but never a path that holds keys,
/// logins or Pill's own state, nor through a link, and keeps what it
/// replaces or deletes first; and takes [`HubFrame::FileEdit`],
/// [`HubFrame::FileMkdir`], [`HubFrame::FileMove`] and
/// [`HubFrame::FileDelete`], each answered under its id. A node without it
/// is never sent one (an older node reads [`WriteAuthority::Agent`] as
/// [`WriteAuthority::None`], and writes nothing): the hub says to update
/// that machine. Never taken from a cloud sandbox's link.
pub const FILES_AGENT_WRITES_FEATURE: &str = "files_agent_writes";

/// `files.folder_policy`: the node holds an agent under
/// [`crate::FolderAccessMode::FineGrained`] to the folders it is allowed,
/// links followed, beside every wall it holds one to without: a write
/// ([`WriteAuthority::Agent`]'s `roots`), a [`ReadFile`] and a
/// [`SearchFiles`] sent `within` and `allowed_threads` with no
/// `unrestricted`, and a [`ListFolder`] that is `folders_only` (folders
/// alone outside `within`). A node without it is never sent such a write,
/// read or search (it would drop the folders, or the walls): the hub says
/// to update that machine. Its listings are cut to folders by the hub.
pub const FILES_FOLDER_POLICY_FEATURE: &str = "files.folder_policy";

/// `files_reveal`: the node shows a path in its desktop's file manager
/// (Finder, Explorer, the Linux desktop's) for [`HubFrame::RevealFile`],
/// answered by [`NodeFrame::FileRevealed`]. Never in [`WIRE_FEATURES`]: a
/// node says it only when its machine has a desktop to show it on (a
/// headless Linux server does not), and a hub takes it from a node that
/// says it ([`HOST_FEATURES`]). A node without it is never sent one.
pub const FILES_REVEAL_FEATURE: &str = "files_reveal";

/// `oauth_capture`: the node catches a sign-in's return on its machine's
/// loopback for [`HubFrame::OauthCapture`], and says how that goes
/// ([`NodeFrame::OauthCaptureState`], [`NodeFrame::OauthCaptureCaught`]).
/// Never in [`WIRE_FEATURES`]: a node says it only where a person browses
/// (a desktop, never a headless server or a cloud sandbox), as no browser
/// comes back to any other ([`HOST_FEATURES`]). A node without it is never
/// sent one, and the member pastes the address instead.
pub const OAUTH_CAPTURE_FEATURE: &str = "oauth_capture";

/// `oauth_callback_deliver`: the node hands the one return caught for a
/// live sign-in it runs ([`HubFrame::OauthCaptureDeliver`]) to the port that
/// sign-in's own program listens on. Every node does, a server or a cloud
/// sandbox with no browser of its own above all. A node without it is never
/// sent one, and nothing is caught for its sign-ins.
pub const OAUTH_CALLBACK_DELIVER_FEATURE: &str = "oauth_callback_deliver";

/// `oauth_callback_ack`: the node says what came of each return it was given
/// to hand on ([`NodeFrame::OauthCaptureDelivered`]). Every node does. From
/// one without it the hub hears nothing, and takes a return sent for one
/// handed on.
pub const OAUTH_CALLBACK_ACK_FEATURE: &str = "oauth_callback_ack";

/// Features a node says only when its machine can ([`FILES_REVEAL_FEATURE`],
/// [`OAUTH_CAPTURE_FEATURE`],
/// and [`crate::integrations_exec::INTEGRATION_SANDBOX_FEATURE`] with
/// [`crate::integrations_exec::INTEGRATION_EGRESS_CONFINEMENT_FEATURE`]
/// where it can hold a call from elsewhere in the OS's own sandbox and to
/// its manifest's network, there too
/// [`crate::integrations_exec::INTEGRATION_EXEC_HELPERS_FEATURE`],
/// [`crate::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE`],
/// [`crate::integrations_exec::INTEGRATION_EGRESS_PORTS_FEATURE`],
/// [`crate::integrations_exec::INTEGRATION_UNIX_SOCKETS_FEATURE`] (macOS
/// alone) and the one confinement tier it holds the network in
/// ([`crate::integrations_exec::INTEGRATION_EGRESS_TIER_FEATURES`]; on
/// Windows that tier alone until its administrator setup is made, then
/// [`crate::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE`]
/// with the rest, and in either state
/// [`crate::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_MCP_FEATURE`]), and
/// [`crate::integrations_exec::INTEGRATION_REMOTE_BROWSER_FEATURE`] where it can
/// hold a browser for such a call, and
/// [`crate::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_FEATURE`] and
/// [`crate::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE`]
/// where it can open a terminal for an owner's sign-in, and
/// [`crate::integrations_exec::INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE`]
/// where it holds Pill's own Telegram app, and
/// [`crate::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE`]
/// where `pill-printenv` is beside it, and
/// [`crate::vault::VAULT_CARD_FILL_FEATURE`],
/// [`crate::vault::VAULT_LOGIN_FILL_FEATURE`],
/// [`crate::vault::VAULT_LOGIN_ANYWHERE_FEATURE`] and
/// [`crate::vault::VAULT_FILL_FRAME_HOST_FEATURE`] where a person may browse, and
/// [`crate::vault::VAULT_SYNC_FEATURE`] and [`MACHINE_TELEMETRY_FEATURE`] on
/// a machine of the owner's, never in a cloud sandbox), beside [`WIRE_FEATURES`], which it always says. A
/// hub knows both: it takes
/// either from a node's hello ([`known_features`]); one left out here is
/// dropped from every hello, and the hub tells a machine that says it to
/// update.
pub const HOST_FEATURES: &[&str] = &[
    FILES_REVEAL_FEATURE,
    OAUTH_CAPTURE_FEATURE,
    crate::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_FEATURE,
    crate::integrations_exec::INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE,
    crate::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE,
    crate::integrations_exec::INTEGRATION_SANDBOX_FEATURE,
    crate::integrations_exec::INTEGRATION_EGRESS_CONFINEMENT_FEATURE,
    crate::integrations_exec::INTEGRATION_EXEC_HELPERS_FEATURE,
    crate::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE,
    crate::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE,
    crate::integrations_exec::INTEGRATION_EGRESS_PORTS_FEATURE,
    crate::integrations_exec::INTEGRATION_UNIX_SOCKETS_FEATURE,
    crate::integrations_exec::INTEGRATION_EGRESS_USER_NETNS_FEATURE,
    crate::integrations_exec::INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE,
    crate::integrations_exec::INTEGRATION_EGRESS_SEATBELT_FEATURE,
    crate::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_FEATURE,
    crate::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE,
    crate::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_MCP_FEATURE,
    crate::integrations_exec::INTEGRATION_REMOTE_BROWSER_FEATURE,
    crate::vault::VAULT_CARD_FILL_FEATURE,
    crate::vault::VAULT_SYNC_FEATURE,
    crate::vault::VAULT_LOGIN_FILL_FEATURE,
    crate::vault::VAULT_LOGIN_ANYWHERE_FEATURE,
    crate::vault::VAULT_FILL_FRAME_HOST_FEATURE,
    crate::vault::VAULT_SYNC_JIT_FEATURE,
    MACHINE_TELEMETRY_FEATURE,
];

/// Every feature a hub takes from a node's hello: [`WIRE_FEATURES`] and
/// [`HOST_FEATURES`].
pub fn known_features() -> Vec<&'static str> {
    WIRE_FEATURES.iter().chain(HOST_FEATURES).copied().collect()
}

/// The capability that says a node runs routines' scripts: supervised
/// watchers ([`HubFrame::RoutineWatchSync`]) and one-shot gates and script
/// actions ([`HubFrame::RoutineScriptRun`], [`HubFrame::RoutineScriptCancel`]).
/// A node without it is never sent one, and never placed a routine's script.
pub const CAP_ROUTINE_SCRIPTS: &str = "routine_scripts";

/// The feature that says a node runs integrations' triggers for routines:
/// a [`RoutineWatchSpec`] carrying [`RoutineWatchSpec::integration`] is
/// run as its integration's `stream` or `poll` ([`IntegrationTriggerRun`]),
/// never as its placeholder script. A node without it is never sent one.
pub const INTEGRATION_TRIGGERS_FEATURE: &str = "integration_triggers";

/// The feature that says a node fills a trigger's parameters
/// ([`IntegrationTriggerRun::params`]), passes on only the events its
/// filter matches ([`IntegrationTriggerRun::match_filter`]), polls for a
/// change of state ([`IntegrationTriggerRun::diff_fields`]) and knows an
/// event by several fields together ([`crate::dedupe_id`]). A node without
/// it would pass each of them over without a word, so it is never sent a trigger
/// that uses one ([`IntegrationTriggerRun::needs_trigger_v2_feature`]): the
/// routine waits, saying to update that machine.
pub const INTEGRATION_TRIGGER_V2_FEATURE: &str = "integration_trigger_v2";

/// The feature that says a node reads a trigger's answer as its manifest says
/// it is to be read ([`crate::integrations_exec::TriggerHow`]: the fields that
/// may be kept, the codes and words that are no failure, how long what is kept
/// stays) and fills a value within a query or a JSON argument
/// ([`crate::integrations_exec::fills_structured`]). A node without it would
/// pass each over, and keep or run what it may not, so it is never sent a
/// trigger that uses one ([`IntegrationTriggerRun::needs_trigger_v3_feature`]).
pub const INTEGRATION_TRIGGER_V3_FEATURE: &str = "integration_trigger_v3";

/// The feature that says a node runs one trigger for several who listen to
/// it ([`IntegrationTriggerRun::shared`]): every event goes to the hub, none
/// dropped for how many come at once, with what the hub needs to read each
/// one's own filter; a WhatsApp message whose sender could not be looked up
/// is read again where the hub says so
/// ([`IntegrationTriggerRun::require_jid_resolve`]); and what one watcher
/// kept goes on under another ([`IntegrationTriggerRun::adopt`]). A node
/// without it would lose events without a word, so each routine's trigger
/// runs there by itself, and no thread's subscription does.
pub const INTEGRATION_TRIGGER_SHARED_FEATURE: &str = "integration_trigger_shared";

/// The feature that says a node runs an integration's `mcp_poll` trigger: a
/// tool that only reads, called every interval on the integration's own
/// `stdio_mcp` server ([`IntegrationTriggerRun::mcp`]). A node without it
/// could not read the frame at all (its `kind` names nothing it knows), so
/// it is never sent one: the trigger waits, saying to update that machine.
///
/// A hub says it too, as the product feature `feat:integration_mcp_triggers`
/// ([`crate::features`]): whether it runs any, on a node or (a `remote_mcp`
/// server's) by itself.
pub const INTEGRATION_MCP_TRIGGERS_FEATURE: &str = "integration_mcp_triggers";

/// The capability that says a node runs Sidebar Pages' actions
/// ([`HubFrame::PageActionRun`], answered by [`NodeFrame::PageActionResult`]).
/// A node without it is never sent one: a page's refresh waits for it.
pub const CAP_PAGE_ACTIONS: &str = "page_actions";

/// The feature that says a node takes [`HubFrame::ThreadEntry`].
pub const THREAD_ENTRY_FEATURE: &str = "thread_entry";

/// The feature that says a node reads an
/// [`crate::transcript::EntryBody::IntegrationSuggest`] in a
/// [`HubFrame::ThreadEntry`]. A node that predates the entry would not read
/// the frame at all, so one without it is never sent one; its thread's
/// suggestion is in the call's answer alone.
pub const INTEGRATION_SUGGEST_ENTRY_FEATURE: &str = "integration_suggest_entry";

/// The feature that says a node honours the sequence bases of its welcome
/// ([`Welcome::have`]) for a thread it does not hold yet: it keeps each in
/// `thread_bases`, and numbers what it says of that thread after it. A
/// thread carried over to a fresh sandbox (its earlier one gone) then goes
/// on from where the hub has it, never saying a number twice. A hub refuses
/// a fresh sandbox without it for a thread that already said something.
pub const THREAD_BASES_FEATURE: &str = "thread_bases";

/// The feature that says a node runs a read-only consult of a thread's
/// folder ([`AskHarness::read_only_thread`]).
pub const READ_ONLY_CONSULT_FEATURE: &str = "read_only_consult";

/// The feature that says a node waits on a blocking `consult_model` for its
/// `wait_ms` (falling back to `timeout_ms`; 300 s when neither, at most
/// 600 s) and on `op_wait` for its `wait_ms`, each plus its grace: a hub
/// may hold such a call that long before it answers `still_running`. A
/// node without it waits on `timeout_ms` alone (120 s when not said, at
/// most 300 s) and on `op_wait` no longer than any call, so the hub answers
/// it well before then.
pub const CONSULT_DETACH_FEATURE: &str = "consult_detach";

/// The feature that says a node waits on a `job_start` that asks to wait
/// for its job's end (`wait_ms`, 5 s to 600 s) that long, plus its grace
/// (Detachable Ops Phase 3a). A node without it waits on any call no longer
/// than its default, so the hub holds such a call no longer than it may
/// hold a call of a node older than detaching consults.
pub const JOB_WAIT_FEATURE: &str = "job_wait";

/// The feature that says a node keeps a consult's session warm between its
/// turns (Detachable Ops Phase 2): it takes [`AskHarness::keep_session`]
/// and [`AskHarness::session_id`], pauses a turn on
/// [`CancelAsk::keep_session`] (its chat and home kept, what was said so far
/// answered as [`HarnessAnswer::partial_text`]), closes a session on
/// [`HubFrame::CloseAskSession`], and waits a consult's turn in a lane of its
/// own ([`AskLane::Consult`]). A hub sends none of these to a node without
/// it: there every consult runs as one turn, as before, and a follow-up is
/// answered `warm_session_expired`.
pub const CONSULT_WARM_SESSION_FEATURE: &str = "consult_warm_session";

/// What a node answers ([`HarnessAnswer::error`]) of a turn asked of a warm
/// session it no longer keeps (its time up, evicted for room, closed, or the
/// node started again since), or keeps for another thread or harness: the
/// hub says the session expired, and never runs the question afresh.
pub const WARM_SESSION_GONE: &str = "warm_session_expired";

/// Whether a failed warm turn's error says the harness session it resumed
/// is gone (its transcript, rollout or thread no longer there): Claude
/// Code's "No conversation found", the harness's own "holds no conversation
/// to resume", Codex's "no rollout found" or "thread not found".
/// Deliberately narrow: an error that also names a passing failure (a
/// timeout, a connection error, a refused permission or a lock) never
/// counts, whatever else it says, so a turn that could not reach its
/// session this time keeps it. A node reads its harness's errors so (and
/// answers [`WARM_SESSION_GONE`]); a hub reads a pre-fix node's the same way.
pub fn is_lost_warm_resume(error: &str) -> bool {
    const GONE: &[&str] = &[
        "no conversation found",
        "conversation not found",
        "holds no conversation to resume",
        "no rollout found",
        "thread not found",
        "session not found",
        "no such session",
        "session does not exist",
        "session doesn't exist",
        "no such thread",
        "thread does not exist",
    ];
    const PASSING: &[&str] = &["timeout", "timed out", "connection", "econn", "etimedout", "permission denied", "eacces", "locked"];
    let error = error.to_ascii_lowercase();
    GONE.iter().any(|phrase| error.contains(phrase)) && !PASSING.iter().any(|phrase| error.contains(phrase))
}

/// What a node answers ([`HarnessAnswer::error`]) of a turn it paused
/// ([`CancelAsk::keep_session`]): its session kept, what it had said so far
/// in [`HarnessAnswer::partial_text`].
pub const ASK_PAUSED: &str = "the turn was paused: its session is kept";

/// The feature that says a node's [`StateFrame::holds_background`] is its
/// word on a thread's background work of any kind. A hub takes a node
/// without it to hold background work for every thread with a process there
/// (warm or running), so none of them is auto-settled until it is updated.
pub const HOLDS_BACKGROUND_FEATURE: &str = "holds_background";

/// The feature that says a node tells the hub of a tool call it no longer
/// waits for ([`NodeFrame::CancelToolCall`]).
pub const CANCEL_TOOL_CALL_FEATURE: &str = "cancel_tool_call";

/// The feature that says a node stages a turn's files from the hub
/// ([`TurnMessage::staged`], [`NodeFrame::ReadAttachment`]).
pub const STAGE_ATTACHMENTS_FEATURE: &str = "stage_attachments";

/// The feature that says a node takes [`HubFrame::ToolCatalog`] and
/// [`HubFrame::ToolsRef`].
pub const TOOL_CATALOG_FEATURE: &str = "tool_catalog_hash";

/// The feature that says a node takes [`HubFrame::CheckConnection`] and
/// answers with [`NodeFrame::ConnectionChecked`].
pub const CONNECTION_CHECK_FEATURE: &str = "connection_check";

/// The feature that says a node runs a reader's text when asked
/// ([`HubFrame::RunReader`]) and answers with [`NodeFrame::ReaderRunResult`]
/// under the same id. A node without it is never sent a reader, and a
/// reader that runs only there waits.
pub const READER_RUN_FEATURE: &str = "reader_run";

/// How a node's [`Applied::error`] for a [`ToolsRef`] begins when it holds no
/// list under that hash, followed by the hash: the hub sends the list again.
pub const TOOL_CATALOG_MISSING: &str = "tool catalog missing: ";

/// The most lists of tools a [`Hello`] names as held
/// ([`Hello::tool_catalogs`]).
pub const HELD_CATALOGS_MAX: usize = 256;

/// Whether `name` is a safe Git branch or ref name to hand to Git: never an
/// option (`-`), a range (`..`), a reflog (`@{`), `HEAD`, or one with a
/// space, a control or NUL character, or `~^:?*[\`; no empty, `.`-led or
/// `.lock` component, no leading, trailing or doubled `/`.
pub fn check_git_ref_name(name: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("`{}` is not a branch name Pill hands to Git: it {why}", name.chars().take(80).collect::<String>()));
    if name.is_empty() {
        return bad("is empty");
    }
    if name.len() > 255 {
        return bad("is longer than 255 bytes");
    }
    if name.starts_with('-') {
        return bad("starts with `-`");
    }
    if name.contains("..") {
        return bad("names a range (`..`)");
    }
    if name.contains("@{") || name == "@" {
        return bad("names a reflog (`@{`)");
    }
    if name.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\' | '\0')) {
        return bad("holds a space, a control character or one of `~^:?*[\\`");
    }
    if name == "HEAD" || name.ends_with("/HEAD") {
        return bad("is HEAD");
    }
    if name.starts_with('/') || name.ends_with('/') || name.contains("//") || name.ends_with('.') {
        return bad("has an empty part or ends with `.`");
    }
    if name.split('/').any(|part| part.starts_with('.') || part.ends_with(".lock")) {
        return bad("has a part that starts with `.` or ends with `.lock`");
    }
    Ok(())
}

/// Whether `prefix` names a commit by its id: 7 to 40 hex (any case).
pub fn check_commit_prefix(prefix: &str) -> Result<(), String> {
    if (7..=40).contains(&prefix.len()) && prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(format!("`{}` is not a commit id: give 7 to 40 hex", prefix.chars().take(64).collect::<String>()))
    }
}

#[cfg(test)]
mod job_shutdown_reason_tests;

#[cfg(test)]
mod git_handoff_wire_tests;

#[cfg(test)]
mod tests;
