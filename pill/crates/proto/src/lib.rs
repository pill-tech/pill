//! The types every part of pill.dev shares.
//!
//! - [`ids`]: ULIDs with a prefix for each kind of row, as distinct types.
//! - [`places`]: the hub's machine, its connection, join and pairing
//!   tokens, and sandbox providers.
//! - [`capability`]: whether one OS-level part of Pill (private files,
//!   process trees, sealed folders, terminals, VMs …) can be used on a
//!   machine, and if not, why.
//! - [`vm`]: a node's Isolated VM: its settings, what the node says of it,
//!   and the frames a command run inside one travels in.
//! - [`targets`]: where a run starts: a sandbox provider, a node's Isolated
//!   VM or a node, read from Places.
//! - [`tier`]: a plugin's plan with its provider and what it allows.
//! - [`tool_run`]: how a `tool_run` call is read, by the hub that runs it
//!   and the node that waits for it, in every shape a model sends.
//! - [`rank`]: sort keys kept as strings.
//! - [`rows`]: every row of the record.
//! - [`board`]: a project's agent board: channels, messages, labels, tasks
//!   with fenced leases, schedules, watches and handles.
//! - [`wiki`]: a project's wiki: topic pages in versions, their
//!   freshness, the turn-start index and Hive Review.
//! - [`sidebar_page`]: pages agents make for a project's sidebar or
//!   Home's: their manifests, versions, store and datasets.
//! - [`outward`]: outward actions a thread recorded (a charge, an email,
//!   a booking) with the ids a reply may carry.
//! - [`deliverable`]: deliverables humans and agents co-author, their
//!   revisions, notes anchored on them, and what notices and asks pin.
//! - [`attach`]: what a message carries besides its words (comments on
//!   what an agent brought, references, view events) and the blocks a reply
//!   may carry to be drawn natively.
//! - [`ask`]: asks, their parts and answers, and the checks made when one is
//!   raised.
//! - [`command`]: every command as data, the envelope it travels in, and the
//!   list the MCP tools, the TypeScript client and the command line are made
//!   from.
//! - [`dictation`]: hub-routed dictation: the transcription and cleanup
//!   models, the vocabulary, and the verified local models.
//! - [`reads`]: the queries offered beside the commands, which change
//!   nothing.
//! - [`registry`]: what each thread says it is doing, its history and its
//!   lineage, and who may see it.
//! - [`resets`]: the hub planner's view of the saved resets.
//! - [`event`]: what a command appends, the revision it returns, and why a
//!   command is refused.
//! - [`mention`]: the roles and models a message tags.
//! - [`transcript`]: the kinds of transcript entry.
//! - [`usage`]: canonical token counts and the usage dashboard's shapes.
//! - [`userinfo`]: a user name, token or password written into an address:
//!   found, to refuse it, and cut from what quotes it.
//! - [`link_tokens`]: the keys Pill's own links carry (a sandbox's preview,
//!   a file's download), cut from what quotes them.
//! - [`wire`]: the frames between a node and a hub.
//! - [`oauth_page`]: the page a browser is left on once a sign-in's return
//!   came back, whichever part of Pill answered it.
//! - [`link_queue`]: the node's queues for its line to the hub (jobs'
//!   output, routines' frames, bulk frames), driven with a clock handed in.
//! - [`integrations_exec`]: an integration run on the machine that keeps
//!   it, for a thread elsewhere: the orders, the answers and their checks.
//! - [`client`]: the frames between a client and a hub.
//! - [`version`]: how each line agrees on a version and on features.
//! - [`features`]: the parts of the app a hub offers its screens, and how
//!   far each is rolled out.
//! - [`fleet`]: updates of the hub and the nodes: a rollout in waves, its
//!   circuit breaker, and the update frames of the node line.
//! - [`notifications`]: what reaches a member's devices, and his choices
//!   of what may (categories, quiet hours, per device and per project).
//! - [`ui_prefs`]: a member's own UI preferences, synced to every device
//!   of his: Search's and the sidebar's order and folding, starred models.
//!
//! Nothing here is specific to one person, one kind of work or one tool.

pub mod agent_browser;
pub mod api;
pub mod catalog;
pub mod cards;
pub mod ask;
pub mod assistant;
pub mod attach;
pub mod blocks;
pub mod board;
pub mod capability;
pub mod client;
pub mod client_hello;
pub mod command;
pub mod composer;
pub mod cua;
pub mod currency;
pub mod deliverable;
pub mod dictation;
pub mod tts;
mod echo;
pub mod event;
pub mod features;
pub mod fleet;
pub mod handoff;
pub mod home_folder;
pub mod ids;
pub mod integrations;
pub mod integrations_exec;
pub mod integration_sessions;
pub mod integration_subscriptions;
mod invisible;
pub mod json_line;
pub mod jsonc;
pub mod link_queue;
pub mod link_tokens;
pub mod media_render;
pub mod mention;
pub mod node_diag;
pub mod node_files;
pub mod oauth_page;
pub mod outward;
pub mod page_icon;
pub mod parity;
pub mod decision;
pub mod session_format;
pub mod sidebar_page;
pub mod places;
pub mod plain_markdown;
pub mod rank;
pub mod reads;
pub mod repo;
pub mod remote_cua;
pub mod registry;
pub mod release_version;
pub mod resets;
pub mod routine_script;
pub mod rotation;
pub mod rows;
pub mod sandbox_jobs;
pub mod sandbox_tunnel;
pub mod sealed_args;
pub mod settings;
pub mod skills_mcp;
pub mod status;
pub mod spotlight;
pub mod storage;
pub mod targets;
pub mod telemetry;
pub mod terminal;
pub mod tier;
pub mod tool_run;
pub mod transcript;
pub mod ui_prefs;
pub mod notifications;
pub mod when;
pub mod usage;
pub mod vault;
pub mod userinfo;
pub mod verification;
pub mod version;
pub mod view_contracts;
pub mod view_offers;
pub mod visual;
pub mod vm;
pub mod wire;
pub mod wiki;

pub use catalog::{Catalog, CatalogModel, Discovery, FoundModel, GatewayModelCaps, ModelCaps, ModelCapsPatch, ModelSource, ModelTier, AutoModel, AutoSource, AutoUse};
pub use api::{ApiPreset, ApiProvider, ApiTested, ApiWire, AuthMode, EffectiveAuth, HarnessAuth, PillRouter, PillRouterInput, PillRouterInputLimits, PillRouterInputTier, PillRouterModel, PillRouterSound, PillRouterStatus, PillRouterWire};
pub use ask::*;
pub use assistant::*;
pub use blocks::*;
pub use when::*;
pub use board::*;
pub use capability::PlatformCapability;
pub use dictation::{Dictation, DictationCleanup, DictationMode, DictationTranscription, SttWireFormat, VocabEntry, DICTATION_KEY};
pub use tts::{Tts, TtsConfig, TtsMode, TtsWireFormat, TTS_KEY};
pub use command::{registry, Caller, Command, CommandSpec, Core, Envelope, Expect, ReadArgs, Shown, COMMAND_NAMES};
pub use event::*;
pub use node_files::is_or_holds_folder;
pub use home_folder::{home_ok, same_folder};
pub use ids::*;
pub use session_format::{ImportFile, ImportedFile, MemoryDetectArgs, MemoryImportArgs, OPEN_SESSION_EXAMPLE, OPEN_SESSION_SCHEMA, OPEN_SESSION_SUFFIX, OPEN_SESSION_VERSION};
pub use node_files::{cloud_sandbox_ephemeral_path, folder_sent_only_when_asked, folders_granted_on, normal_path, too_broad, EntryKind, FileDeleteArgs, FileDeleteReply, FileEditArgs, FileEditReply, FileMkdirArgs, FileMkdirReply, FileMoveArgs, FileMoveReply, NODE_EDIT_MOST, NODE_WRITE_MOST, sandbox_workspace_ok, sent_folder_paths, sent_folder_paths_on_node, sent_folders_kept, sent_folders_ok, own_thread_workspace_path, threads_dir_ok, own_thread_workspace_root_under, own_thread_workspace_path_under, anothers_thread_folder, path_is_secret, path_within, secret_as_read, secret_inside, paths_covered, paths_on_node, task_paths_kept, task_paths_kept_for, task_paths_kept_of, task_paths_ok, task_paths_ok_for, task_paths_ok_of, thread_workspace_named, thread_workspace_of, thread_workspace_root, DeniedFolder, FindHit, FindKind, GrepWhat, HitKind, HitVia, JumpStatus, NodeFindArgs, NodeGrepArgs, NodeListArgs, NodePath, NodeReadArgs, NodeRecentArgs, NodeRevealArgs, NodeVolumesArgs, PathJump, PermissionKind, RecentEntry, RecentFile, RecentScope, RecentThread, ThreadAllowPaths, Volume, VolumeIndexState, VolumeKind, VolumeStatus, DENIED_MOST, FIND_LIMIT, FIND_LIMIT_MOST, GLOB_CHARS_MOST, GREP_LIMIT, GREP_LIMIT_MOST, GREP_QUERY_CHARS_MOST, NODE_FILES_BRIEF, NODE_LIST_MOST, NODE_READ_MOST, NODE_TREE_DEPTH_MOST, NODE_TREE_LIMIT, RECENT_FILES, RECENT_FILES_MOST, RECENT_PER_THREAD, RECENT_PER_THREAD_MOST, RECENT_THREADS, RECENT_THREADS_MOST, SCORE_MOST, TASK_PATHS_MOST, CLOUD_SANDBOX_EPHEMERAL};
pub use mention::{dedupe_mentions, TurnMention, MAX_MENTIONS, MAX_MENTION_LABEL};
pub use places::*;
pub use rank::Rank;
pub use reads::{read_names, reads, ReadSpec};
pub use repo::repo_key;
pub use registry::*;
pub use rows::*;
pub use rotation::{EffectiveRotation, PendingSessionRotation, RotationBy, RotationKind, SessionRotation, SessionRotationPolicy, SessionRotationSettings};
pub use routine_script::*;
pub use sandbox_jobs::{JobSandbox, SandboxOs};
pub use status::{asks_member, thread_status, ThreadStatus};
pub use tier::{PluginTier, TierRestriction};
pub use targets::{ExecTarget, PlaceTarget, PlaceTargets, SandboxJobs, TargetGroup, TargetKind};
pub use cua::{ComputerUseSettings, ComputerUseStatus, CuaActionEvent, CuaActionKind, CuaActionStatus, CuaControl, CuaController, CuaCursor, CuaHumanInput, CuaInputOrder, CuaLeaseEvent, CuaLeaseState, CuaLeaseSummary, CuaPermission, CuaPermissionState, CuaPermissions, CuaPipFrameEvent, CuaTargetKind, CUA_FEATURE, CUA_SERVER, CUA_TAKEOVER_COMMAND, CUA_TAKEOVER_FEATURE};
pub use vm::{ActiveVm, HostCapacity, Isolation, MicroVm, VmDriverKind, VmNetwork, VmReport, VmSettings, VmState};
pub use wiki::*;
pub use ui_prefs::{AppearancePrefs, AppearancePrefsPatch, CodeFont, CustomSyntaxPalette, CustomTheme, CustomThemePalette, FavoriteModel, MemberSetUiPrefs, MemberUiPrefs, ReadingFont, SearchCategory, SidebarSection, UiFont, UiLocale, DEFAULT_SEARCH_ORDER, DEFAULT_SIDEBAR_ORDER, CUSTOM_THEMES_MAX, FAVORITE_HARNESS_MAX, FAVORITE_MODELS_MAX, FAVORITE_MODEL_MAX};
pub use outward::*;
pub use deliverable::*;
pub use media_render::{CostFigure, MediaCostEstimate, MediaEstimateArgs, MediaProvider, MediaRenderJob, MediaRenderProgress, MediaRenderState, MediaRendersListArgs};
pub use decision::*;
pub use composer::*;
pub use skills_mcp::*;
pub use page_icon::*;
pub use sidebar_page::*;
pub use integrations::*;
pub use agent_browser::*;
pub use integration_sessions::*;
pub use settings::{
    is_setting, offered_to_threads, settings, settings_json, thread_may_send, Setting,
    SettingScope, MEMBERS_HANDS, NOT_COMMANDS, SECRET_FIELDS, HUMAN_ONLY_COMMANDS, OWNER_ASSISTANT_COMMANDS, owner_assistant_command, members_own_change, tts_moves_where_words_or_a_key_go, SENT_THROUGH_HUB_TOOLS, human_only, sent_through_hub_tool, hub_acts_first, hard_floor_always_asked, hub_finishes, hub_filled, mints_once, changes_skills_or_mcp, changes_integration_setup, hub_runs_integration_setup, INTEGRATION_SETUP_ASKED, member_answers_alone, sets_standing_rule, opens_or_moves_hub, turn_applies_at_workspace, TURN_APPLIES_AT_WORKSPACE,
};
