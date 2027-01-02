//! Integrations run through the hub (`architecture/integrations` §2.1.4,
//! §5, §7; Wave A3): a thread on any machine, in a cloud sandbox or in an
//! Isolated VM uses an integration another machine keeps, and the owner
//! walks an extension's live setup on the machine whose browser it is.
//!
//! - **Layer-2 tools** ([`TOOLS`]), lazy: found with `tool_find`, never in a
//!   tier's core list; `integration_catalog` and `integration_exec` are
//!   listed beside it to a thread that may run a command-line one
//!   ([`has_usable_cli`], `tools::CLI_INTEGRATIONS_LISTED`).
//!   `integration_catalog` lists what the catalog has and what this thread
//!   may use from where it runs; `integration_suggest` names the ones a
//!   task fits; `integration_exec` runs one; `integration_request_access`
//!   asks the owner for one its place lacks
//!   (`hub.integration_request_access`), and says, rather than asks, when
//!   no grant could let it reach one.
//! - **Held to the thread's access first** ([`exec`]): a runtime the record
//!   knows ([`RUNTIME_UNKNOWN`] otherwise), the record's answer for the
//!   thread where it runs (`pill_record::resolve_integration_access_for_thread`
//!   with `access_policy::runtime_of`: its place's grant within its runtime
//!   scope, or an Allow once), a profile it may use (no other is ever
//!   named to it), its capability tier (the manifest's
//!   `runtime.tier_subcommands`, read strictly:
//!   [`pill_proto::integrations_exec::tier_allows`]), the manifest's
//!   blocked subcommands (the plugin runner's own matcher) and blocked
//!   flags, and whether it may be reached from another machine at all
//!   ([`hosting_node`]: only when the owner opted its connection in
//!   (`proxy_allowed`, Rulings 36 and 42), or, the owner saying nothing, a
//!   manifest that says `"proxy_allowed": true` outright, which only those
//!   audited for it do (the pure-SaaS CLIs of `#14665`).
//! - **Then sent to the machine that keeps it** over its line
//!   ([`crate::files::Files::integration`]), as one argument vector and the
//!   names of the variables its secrets go in: no credential leaves that
//!   machine, and what comes back is scrubbed there. A caller elsewhere is
//!   marked `proxied`: the host holds its run in an empty folder of its own
//!   and refuses any word naming a path out of it. So is every run given
//!   files (`input_files`), one from the host itself too: what a program
//!   reads there can be code it runs.
//! - **Extension setup** ([`extension_pair_step`]): the owner's alone.
//!   Making a pairing link and opening a store page also need a screen on
//!   the machine the profile names ([`pair_gate`], Ruling 44), which the
//!   hub works out itself, never from a flag a client sends: the screen
//!   shows the hosting node's own host proof (a token only a process on
//!   that machine can read; the node never serves that file through a
//!   remote file read, by path or link), and the node checks it. The node
//!   puts the one-time pairing link on its own clipboard; only when it
//!   cannot does the link come back, to that screen and nowhere else: never
//!   kept, never logged. A store page is the manifest's own (`stores[]`),
//!   never an address a client sends. A screen sends each step as the
//!   owner's `integration.extension_pair` command ([`pair_command`],
//!   through the feed's held-aside lane), and reads the checklist with the
//!   member read of that name ([`client_extension_pair`], `poll` alone).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use pill_plugin::integration::{AuthField, ExecutionLocality, FieldType, IntegrationManifest, IntegrationTier, ProfileIsolationStrategy, ProfileSpec, RunFolderRule, RuntimeMode, TierPins};
use pill_plugin::integration::ConfigDirScope;
use pill_proto::integrations_exec::{
    arg_id_check, blocked_arg_prefix, blocked_arg_prefix_reason, blocked_subcommand_reason, starts_with_flag, blocked_arg_substring, blocked_arg_substring_reason, allowed_above_reason, blocked_flag, blocked_flag_value_substring, blocked_flag_value_substring_reason, blocked_flag_value_suffix, blocked_flag_value_suffix_reason, flag_value_off_hosts, flag_value_off_hosts_reason, normalized_blocked_flag, argparse_blocked_flag, argparse_blocked_flag_reason, argparse_tail_reason, dotted_flag, dotted_flag_reason, empty_env_ref_reason, escape_reason, proxied_empty_env_ref, proxied_escaping_word_with, spec_empty_env_vars, EscapeOptions, INVALID_ARG, blocked_flag_reason, check_argv, env_name_ok, env_reserved, program_check, read_only_unlisted, tier_allows_offered, BlockedFlagRule, ExtensionPairSpec, HostProof, IntegrationOp, IntegrationResult, IntegrationRunSpec, RunFolder,
    IntegrationTierRules, DEFAULT_PROFILE, EXEC_OUTPUT_ASKED_MOST, EXEC_OUTPUT_DEFAULT, EXEC_OUTPUT_FILE_DEFAULT, EXEC_OUTPUT_FILE_INLINE_MOST, EXEC_OUTPUT_FILE_MOST, EXEC_OUTPUT_MOST, EXEC_OUTPUT_PIECE_MOST, OutputSpool, ExecInputFile, ExecInputPaths, exec_input_allowed, exec_input_rel_path_check, input_spool_token_check, EXEC_INPUT_DEPTH_MOST, EXEC_INPUT_ENTRIES_MOST, EXEC_INPUT_INLINE_MOST, EXEC_INPUT_PIECE_MOST, EXEC_INPUT_STAGE_MOST_MS, EXEC_INPUT_TOTAL_MOST, output_spool_token_check, refused_after_start, refused_for_restart, EXEC_STDIN_MOST, EXEC_TIMEOUT_DEFAULT_MS, EXEC_TIMEOUT_MOST_MS, ISOLATED_ENV, ISOLATED_HOME, LINK_PATTERN_MOST, PAIR_STEP_MS,
    PROFILE_DIR, SHARED_DIR, TELEMETRY_BASELINE, baseline_equivalent, exec_helper_check, expect_json_check, host_matches_allowlist, http_probe_check, http_probe_url_check, owner_step_code_check, owner_step_code_slot, SecretString, mcp_probe_tool_check, network_cidr_check, network_host_check, NETWORK_CIDRS_MOST, output_redaction_check, profile_file_check, profile_subdir_check, ArgBinding, HttpProbe, HttpProbeAlsoOk, HttpProbeHeader, HttpProbeMethod, InstallOrder, InstallStep, McpProbe, ReleaseAsset, SecretMap,
    INSTALL_DIR, normalize_github_api_endpoint, is_interpreter, is_shell, pinned_len, pins_script, config_flag_override, config_flag_override_normalized, config_flag_override_argparse, oauth_device_run_check, OauthDeviceRun, AWS_SSO_CREDENTIAL_ENVS, AwsSsoRun, aws_sso_run_check,
    TelegramAuthRun, TELEGRAM_API_HASH_ENV, TELEGRAM_API_ID_ENV, TELEGRAM_SESSION_STRING_ENV,
};
pub use pill_proto::integrations_exec::OwnerStep;
use pill_proto::wire::ToolSpec;
use pill_proto::{
    clamp_to_offered, format_offered_tiers, highest_offered_tier, offered_tiers_normalize, tier_offered, Actor, CapabilityTier, Command, EffectiveIntegrationAccess, EffectiveRuntime, IntegrationAccessOutcome, IntegrationAccessRequestRow,
    IntegrationConnectionRow, IntegrationProfileRow, IntegrationRequestAccess, IntegrationRequestState, IntegrationUnavailableReason, Member, MemberRole, NodeId, Rejected, Thread, ThreadId,
};
use pill_record::SqliteStore;
use serde_json::{json, Value};

use crate::jobs::{check_feature_or_away, FeatureGate};
use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
use crate::reads::built_on_heap;
use crate::way_in::WayIn;

pub mod appdrop;
pub mod git_forge;
pub mod health;
pub mod oauth_broker;
pub mod oauth_pkce;
pub mod media_render;
pub mod local_signin;
mod owner_step;
pub mod profile_import;
pub mod reconcile;
pub mod outward_email_cal;
pub mod run_cloud_guard;
pub mod stripe_link;
pub mod web_deploy;
pub mod sessions;
pub mod subscriptions;
pub(crate) mod used_places;
pub mod vault_lease;
pub mod preflight;
pub mod docusign_envelopes;
mod catalog;
mod custom_plugins;
mod extension_pair;
mod mcp_bridge;
mod owner_setup;
mod planning;
mod routine_triggers;
mod suggest;
mod tier_choices;
mod tools;
pub(crate) use owner_step::Lost;
pub use owner_step::{OwnerStepRegistry, OWNER_STEP_POLL_WAIT_DEFAULT_MS, OWNER_STEP_REGISTRY_MOST};
pub use stripe_link::WALLET_LIST_READ;
pub use planning::{
    app_named, effective_tier, hosting_node, mcp_probe, owner_step, owner_step_args, pair_checked,
    plan_owner_step, plan_owner_step_for, plan_probe, plan_probe_with_provider, plan_profile,
    plan_profile_with_provider, plan_run, plan_run_for_tier, plan_setup, probe, proxy_granted, site_probe,
};
pub(crate) use planning::{
    bound_args, git_token_checked_at, github_git_blocked_stderr, proxied_github_git_check,
    proxied_path_check, proxied_path_check_for_os, runs_offline, site_bills_2xx, GITHUB_GIT_BLOCKED_HINT,
};
use planning::{
    flags_pass_at, forge_token_hosts, manifest_cidrs, manifest_hosts, pin_level, pinned_split, plan_run_held, plugin_tier,
    profiles_add_no_host, proto_tier, reaches_no_network, proxy_clamp_said, signing_way, PASTED_CODE_IS_THE_OWNERS,
    PASTED_CODE_NEEDS_A_NEWER_SCREEN,
};
#[cfg(test)]
use planning::git_token_checked;
pub use suggest::{
    agent_managed_node, agent_managed_node_marker, catalog_note, fit, fit_words, guidance, matches_query,
    rank, rank_offered, raw_words, stem, task_words, Asked, CATEGORY_WEIGHT, FIT_LEAST, Fit, IDENTITY_BOOST,
    NAME_WEIGHT, SHORT_NAME_MOST, TAG_WEIGHT, TEXT_WEIGHT,
};
use suggest::{
    is_task_word, law_places, numbered, same_number, says, stemmed_veto, stop_word, NUMBERED_UNITS,
    PROGRAM_WORDS, STEMMED_VETO_LEAST,
};
pub use tools::{
    call, catalog_drift, default_request_tier, described, effective_runtime_for_opening, exec, exec_folder,
    exec_input_files, exec_max_output_bytes, exec_output_file, exec_output_file_bytes, exec_plan, exec_stdin,
    has_usable_cli, has_usable_events, hosts_of, migrate_proxy_default, migrate_proxy_default_lazy,
    open_reach_ask, opening_integrations, proxy_changed_at, proxy_default_notice, proxy_default_turned_on,
    reachable_from, refused_reach, sync_catalog, sync_catalog_lazy, usable_clis, CatalogSync,
    InputEntry, MIGRATE_PROXY_DEFAULT_ID, OpeningIntegrations, PROXY_DEFAULT_NOTICE_KEY, ProxyDefaultMove,
    RUNTIME_UNKNOWN, SYNC_CATALOG_ID, UsableCli,
};
pub(crate) use tools::{
    exec_claiming, exec_for_media_render, held_browser_gate, run_folder_update, run_profile,
};
// `integration_exec`'s own, in `tools.rs`; elsewhere in the crate only tests
// (`mcp_proxy.rs`) use `spend_when_ready`. All kept at the paths they had.
#[allow(unused_imports)]
pub(crate) use tools::{
    spend_when_ready, AGENT_BROWSER_CLOUD_ELSEWHERE_HINT, AGENT_BROWSER_ELSEWHERE_HINT,
    AGENT_BROWSER_HERE_ALONE_HINT,
};
use tools::{
    asked_for, catalog_rank, described_for, display_name, fit_rows, granted, index_row, is_named, kind, live,
    outage_said, pick, record_tier, rows_of, subscribe_again_said, text_arg, unavailable_said, usable_now, FitRow,
    Granted, Unavailable, ACCESS_UNREADABLE,
};
pub use catalog::{
    built_in_folders, catalog, catalog_id, catalog_kept, fits_when, is_hidden_built_in, is_withheld_built_in, not_for,
    AgentsCatalog, Catalog, Entry, Identity, RawManifest, ToldOf, Words,
};
pub(crate) use catalog::{bounded_built_ins, built_in};
use catalog::{built_ins_passing, id_as_kept, names_built_in, not_connected};
#[cfg(test)]
use catalog::{embedded, held_back, plugins_dir, without_kind_notes};
pub use custom_plugins::{
    check_profile_values, check_profile_values_of, moved_unchecked, plan_secret_import, shown_account_label,
    spawn_wipe_profiles, starts_unchecked, wipe_target, Planned, SecretImportOrder, WipeTarget,
};
pub(crate) use custom_plugins::{
    leaving_with_git_account, profile_still_on, renamed, renaming, reserve_wipes, signed_in_by_slug,
    spawn_git_account_wipes, spawn_renamed_wipes, spawn_reserved_wipes, tell_left, wipe_targets,
    wipes_node_back, Errand, LeftAlert, Renaming, ReservedWipe,
};
use custom_plugins::git_token_kept;
// What [`renamed`] answers with, named nowhere else; kept at the path it had.
#[allow(unused_imports)]
pub(crate) use custom_plugins::RenamedWipes;
use custom_plugins::{
    checked, checked_as, checked_ok, chosen_way, connection_for, node_id_or_node, not_added_yet,
    on_git_account, open_privacy_pane, orphaned, plugin_checked, plugin_command, plugin_named, plugin_pin, plugin_read,
    plugin_said, profile_signed_in_again, setup_command, signed_in_again, PLUGIN_FROM_MOST,
};
#[cfg(test)]
use custom_plugins::{
    assistant_sees_integration, kept_under, tell_not_wiped, told_why, wipe_of, wipe_one, wipe_profiles,
    Removal, Wipe, WIPE_REASON_MOST,
};
pub use extension_pair::{
    client_extension_pair, extension_pair, extension_pair_step, is_owner, pair_command, pair_gate, pair_node,
    pair_spec_of, shared_on_node, PAIR_COMMAND, PairStep,
};
use extension_pair::pair_section;
#[cfg(test)]
use extension_pair::{pair_row, proof_given};
pub use mcp_bridge::{
    is_mcp, mcp_confined, mcp_held_by_hub, mcp_needs_egress_cidrs, mcp_needs_isolate_home, mcp_needs_network, mcp_proxy_allowed,
    mcp_tier_pins, plan_mcp_run, plan_mcp_run_for_tier, reach_allowed, remote_mcp_auth, unconfined,
    RemoteMcpAuth,
};
pub use owner_setup::{
    before_connected_redirect, before_in_app_login, bin_collision, bin_collision_unnamed, catalog_entry,
    catalog_for_thread, check_thread_setup_step, client_catalog, client_secrets_status,
    drop_ended_staged_secrets, drop_ended_staged_secrets_in, os_refusal, plan_install, run_setup_step,
    secret_names, secret_ref_reachable, secrets_status_for_thread, setup_thread_owner, unrecorded,
    way_offered, BIN_COLLISION_FIX, CATALOG_ONLY_CAPABILITIES, CODE_SIGN_IN, DESTRUCTIVE_SETUP_REFUSED,
    IN_APP_LOGIN, INSTALL_WAIT, PLUGIN_ADD_COMMAND, PLUGIN_APPROVE_COMMAND, PLUGIN_REMOVE_COMMAND,
    PLUGIN_UPDATE_COMMAND, SETUP_CONTAINED_REFUSED, SETUP_REFUSED, SETUP_VM_REFUSED,
    TELEGRAM_LOGIN_NOT_OFFERED,
};
pub(crate) use owner_setup::{opt_text, owner_only, setup_asker_holds};
use owner_setup::{
    broken_seen, default_kept, named_secrets, naming_default, node_for_thread, node_os_refusal,
    owner_target_in, plan_install_in, setup_tool, slug_of, target_for, target_of, Target,
};
#[cfg(test)]
use owner_setup::{
    install_program, machines_for, node_visible_to_thread, on_the_wire, on_weighed_machine, os_support_of,
    unrecorded_step,
    MACHINES_BYTES_MOST, PLANNED_DIR, TELEGRAM_SESSION_COMMAND,
};
pub use routine_triggers::{
    check_routine_command, check_routine_in, hub_trigger_host, plan_routine_poll, plan_subscription_trigger,
    plan_trigger, polls_a_tool, routine_place, routine_poll_tier, routine_use, runs_in_hub, trigger_confined,
    HUB_TRIGGER_HOST, MCP_TRIGGERS_NOT_OFFERED, ROUTINE_NOT_GIVEN, RoutineUse,
};
pub(crate) use routine_triggers::polled_server;
use routine_triggers::subscribable_at;
pub use tier_choices::{
    account_fields, account_fields_by_way, check_member_command, connect_tiers_in, fill_default_tiers,
    fill_default_tiers_in, grant_ok, tier_ok_in,
};
#[cfg(test)]
use tier_choices::grants_to_fill;

/// What the catalog and this thread's use of it are.
pub const CATALOG_TOOL: &str = "integration_catalog";
/// Runs one, on the machine that keeps it.
pub const EXEC_TOOL: &str = "integration_exec";
/// The ones a task fits.
pub const SUGGEST_TOOL: &str = "integration_suggest";
/// Asks the owner for one this thread's place lacks.
pub const REQUEST_ACCESS_TOOL: &str = "integration_request_access";
/// Reads one of the owner's plugin files on a machine: what it would add.
pub const PLUGIN_CHECK_TOOL: &str = "integration_plugin_check";
/// The host's check of a profile's sign-in.
pub const PROFILE_TEST_TOOL: &str = "integration_profile_test";
/// One of the manifest's own setup commands (`login`, `probe`, `logout`).
pub const OWNER_STEP_TOOL: &str = "integration_owner_step";
/// A live sign-in session started on the profile's machine.
pub const OWNER_STEP_START_TOOL: &str = "integration_owner_step_start";
/// What a live sign-in session printed since, and how it stands.
pub const OWNER_STEP_POLL_TOOL: &str = "integration_owner_step_poll";
/// A live sign-in session called off.
pub const OWNER_STEP_CANCEL_TOOL: &str = "integration_owner_step_cancel";
/// What a live sign-in session asked for, answered ([`owner_step`]).
pub const OWNER_STEP_INPUT_TOOL: &str = "integration_owner_step_input";
/// A step of an extension's setup, or its checklist.
pub const EXTENSION_PAIR_TOOL: &str = "integration_extension_pair";
/// A hosted MCP server's sign-in, or a program's own the hub runs
/// ([`oauth_pkce`]), started for the owner: its address to hand on, and a
/// `flow_id` to poll (TP-4).
pub const REMOTE_MCP_OAUTH_START_TOOL: &str = "integration_remote_mcp_oauth_start";
/// How a sign-in this thread started stands; ends it once the owner's
/// browser came back to the hub.
pub const REMOTE_MCP_OAUTH_POLL_TOOL: &str = "integration_remote_mcp_oauth_poll";
/// A sign-in this thread started, called off.
pub const REMOTE_MCP_OAUTH_CANCEL_TOOL: &str = "integration_remote_mcp_oauth_cancel";
/// The owner's setup steps a thread runs for him unasked
/// (`architecture/mcp-tool-parity` Wave 1): probes, checks and interactive
/// sign-ins that change nothing a thread could not undo, each run as the
/// owner on the machine it names, only for a thread that writes, outside
/// any sealed compartment, never a contact's nor in an Isolated VM
/// ([`setup_thread_owner`]). Those
/// that change what runs or what is kept (an install, a profile's secrets,
/// his plugins) are typed commands the record asks him about instead
/// (`pill_proto::INTEGRATION_SETUP_ASKED`).
/// A sign-in the hub runs itself (TP-4: a hosted MCP server's, a program's
/// `oauth_pkce`) is three of them: started, polled and called off, never
/// finished from a thread (its return carries the vendor's code:
/// `crate::remote_mcp_oauth::THREAD_FINISH_REFUSED`).
pub const SETUP_TOOLS: [&str; 11] = [
    PLUGIN_CHECK_TOOL,
    PROFILE_TEST_TOOL,
    OWNER_STEP_TOOL,
    OWNER_STEP_START_TOOL,
    OWNER_STEP_POLL_TOOL,
    OWNER_STEP_CANCEL_TOOL,
    OWNER_STEP_INPUT_TOOL,
    EXTENSION_PAIR_TOOL,
    REMOTE_MCP_OAUTH_START_TOOL,
    REMOTE_MCP_OAUTH_POLL_TOOL,
    REMOTE_MCP_OAUTH_CANCEL_TOOL,
];
/// The hub's Layer-2 integration tools, metered renders' among them
/// ([`media_render::TOOLS`], NI-W7).
pub const TOOLS: [&str; 29] = [
    CATALOG_TOOL,
    EXEC_TOOL,
    SUGGEST_TOOL,
    REQUEST_ACCESS_TOOL,
    SETUP_TOOLS[0],
    SETUP_TOOLS[1],
    SETUP_TOOLS[2],
    SETUP_TOOLS[3],
    SETUP_TOOLS[4],
    SETUP_TOOLS[5],
    SETUP_TOOLS[6],
    SETUP_TOOLS[7],
    SETUP_TOOLS[8],
    SETUP_TOOLS[9],
    SETUP_TOOLS[10],
    appdrop::TOOLS[0],
    appdrop::TOOLS[1],
    appdrop::TOOLS[2],
    media_render::TOOLS[0],
    media_render::TOOLS[1],
    media_render::TOOLS[2],
    media_render::TOOLS[3],
    media_render::TOOLS[4],
    git_forge::TOOLS[0],
    git_forge::TOOLS[1],
    // NI-W5: an email or invite the member approved in Inbox, sent once.
    outward_email_cal::OUTWARD_SEND_TOOL,
    subscriptions::TOOLS[0],
    subscriptions::TOOLS[1],
    subscriptions::TOOLS[2],
];
/// What the catalog lists at most in one answer.
pub const CATALOG_MOST: usize = 40;
/// The most integrations a query may match and still be told how to use each
/// (`usage_hints`): past it, or with no query, the listing stays compact.
pub const CATALOG_NARROW_MOST: usize = 3;
/// What a suggestion names at most.
pub const SUGGEST_MOST: usize = 5;
/// How long past a run's own timeout the hub waits for its machine.
pub const ANSWER_GRACE: Duration = Duration::from_secs(15);
/// How long a machine has to wipe a removed profile
/// ([`IntegrationOp::ProfileWipe`]). Before anything is deleted it may wait
/// 20 s for WhatsApp's sync to stop, 3 s more for what else runs of the
/// profile, and first for a run of it still being prepared (10 s): one that
/// takes all of them is not said to have failed while it goes on.
pub(crate) const WIPE_WAIT: Duration = Duration::from_millis(PAIR_STEP_MS).saturating_add(ANSWER_GRACE);
/// How long a machine has to give back one piece of a large output.
const PIECE_WAIT: Duration = Duration::from_secs(30);
/// How long a machine has to keep one piece of a run's files.
const INPUT_PIECE_WAIT: Duration = Duration::from_secs(30);
/// The most folders gone into for one call's `input_files`: far more than
/// [`EXEC_INPUT_FILES_MOST`] files need, and an end to a tree of empty ones.
const INPUT_FOLDERS_MOST: usize = 1_024;
/// How long a machine that went away part way through one has to come back
/// before the output is given up on: as long as one there has to answer.
const PIECE_RECONNECT_WAIT: Duration = PIECE_WAIT;
/// How long it has to let go of one given up on, which it does by itself in
/// a few minutes.
const RELEASE_WAIT: Duration = Duration::from_secs(5);
const _: () = assert!(EXEC_OUTPUT_FILE_MOST as u64 <= crate::file_save::SAVE_FILE_MOST, "an output file is at most what the hub saves");
const _: () = assert!(EXEC_OUTPUT_PIECE_MOST <= pill_proto::node_files::STAGE_CHUNK_MOST, "a piece read is staged as one chunk");
/// How much longer a run's answer is waited for where its machine looks up a
/// cloud browser's live view after it: 3 s for the session's daemon to say
/// its browser, 4 s for Browser Use to list them, and 1 s over.
const LIVE_VIEW_GRACE: Duration = Duration::from_secs(8);
/// The folder of the built-in integrations, under the plugins folder.
pub const FOLDER: &str = "integrations";

// ------------------------------------------------------------------ catalog

/// The built-in integrations held back until their sign-in is ready (or, as
/// Microsoft Sentinel, until their server starts in the OS's sandbox), by
/// catalog id, sorted: left out of what a member or an agent is offered
/// ([`client_catalog`], `integration_catalog`, `integration_suggest`, a
/// View's integrations to connect) and refused a new connection
/// ([`check_member_command`]). Their manifests stay in the catalog, so one
/// connected before stays callable, and runs where its server or CLI does
/// (Microsoft Sentinel's does not start in the sandbox), and
/// `integration_catalog` lists it while its connection is on. To offer one
/// again, take its line out here and in the client's `HIDDEN_CATALOG_IDS`
/// (`client/app/src/settings/integrations/catalog.ts`), held 1:1 by
/// `the_hidden_built_ins_are_the_clients`.
pub const HIDDEN_BUILT_IN_INTEGRATIONS: &[&str] = &[
    "drata",
    "microsoft-sentinel",
    "quickbooks",
];

/// The variable that offers built-ins held back on this hub alone, by
/// catalog id, comma separated: for a review or test hub kept apart. The app
/// still draws none of them.
pub const REVIEW_INTEGRATIONS_ENV: &str = "PILL_HUB_REVIEW_INTEGRATIONS";

/// The product feature a hub offers the hosting CLIs signed in through the
/// browser by (`pill_proto::features`, [`WayIn::offers_feature`]).
pub const DEV_CLIS_SIGN_IN: &str = "integration_dev_clis_native_login";

/// The product feature a hub offers Calendar & Contacts by, as above.
pub const VDIRSYNCER_SIGN_IN: &str = "integration_vdirsyncer";

/// The built-ins offered only where the hub says each one's own feature, by
/// catalog id, sorted: anywhere else held back as the
/// [`HIDDEN_BUILT_IN_INTEGRATIONS`] are, one connected before still running.
/// The app holds back the same ones by the same features
/// (`STAGED_BUILT_INS`, held 1:1 by `the_hidden_built_ins_are_the_clients`).
pub const STAGED_BUILT_IN_INTEGRATIONS: &[(&str, &str)] = &[
    ("flyctl", DEV_CLIS_SIGN_IN),
    ("heroku", DEV_CLIS_SIGN_IN),
    ("netlify", DEV_CLIS_SIGN_IN),
    ("planetscale", DEV_CLIS_SIGN_IN),
    ("railway", DEV_CLIS_SIGN_IN),
    ("vdirsyncer", VDIRSYNCER_SIGN_IN),
];

// ------------------------------------------------------------------- tools

/// The Layer-2 tools, as a thread is offered them.
pub fn specs() -> Vec<ToolSpec> {
    let mut all = base_specs();
    all.extend(appdrop::specs());
    all.extend(media_render::specs());
    all.extend(git_forge::specs());
    all.push(outward_email_cal::spec());
    all.extend(subscriptions::specs());
    all
}

fn base_specs() -> Vec<ToolSpec> {
    let text = |description: &str| json!({ "type": "string", "description": description });
    let args = json!({ "type": "array", "items": { "type": "string" }, "description": "Arguments, one word each; no shell." });
    let core = vec![
        ToolSpec {
            name: CATALOG_TOOL.to_owned(),
            description: "Integrations, connected or not, with the profiles this thread may use. Check before saying what is available or working around one; never claim one not listed.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "query": text("Filter words."),
                    "usable_only": { "type": "boolean", "description": "Usable now only." },
                    "setup": { "type": "boolean", "description": "Settings' whole catalog." },
                },
            })),
            label: Some("Listed integrations".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: EXEC_TOOL.to_owned(),
            description: "Run a connected integration's CLI on its host as one of its profiles; credentials stay there.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "integration": text("Id, e.g. `github`."),
                    "profile": text("Slug or name; optional with one."),
                    "args": args,
                    "timeout_s": { "type": "integer", "description": "1 to 600, default 120." },
                    "output_kb": { "type": "integer", "description": "Per stream: 1 to 1024, default 64; stdout: up to and by default 65536 with output_file." },
                    "stdin": text("UTF-8 stdin, up to 512 KiB (`--body-file -`)."),
                    "output_file": text("Write raw stdout (up to 64 MiB) to this file in the thread's folder; its parent must exist."),
                    "folder": text("Start in this folder of the thread's, for tools that work there (Bruno, Pandoc); others get an empty one, deleted after: use full paths."),
                    // Its entries are checked as they are read ([`exec_input_files`]).
                    "input_files": { "type": "array", "items": { "type": ["string", "object"] }, "description": "Thread files or folders put in its cwd: `dist` or `{from, to?}`." },
                    // As short as `job_start`'s: every thread is sent it. Its
                    // fields are checked as it is read (`vault_lease::lease_ask`).
                    "secret_lease": { "type": "object", "description": "Approved, once: `{ask, lease_id, env?}`." },
                },
                "required": ["integration", "args"],
            })),
            label: Some("Ran an integration".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: SUGGEST_TOOL.to_owned(),
            description: "Built-in integrations that fit a task, best first, with when to use and how to get each. Call it before a workaround (media, 3D, documents, data, research, cloud, payments, messaging) or offering one. Do what the match's `next` says, no setup questions. Never guess an unnamed vendor; if nothing general or named fits, offer nothing.".to_owned(),
            input: crate::tools::compact_schema(json!({ "type": "object", "properties": { "task": text("The user's task, in plain words.") }, "required": ["task"] })),
            label: Some("Suggested integrations".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: REQUEST_ACCESS_TOOL.to_owned(),
            description: "Ask the owner to grant this project a connected integration, or one profile of it, that its threads lack (`integration_catalog` lists it). Never one not connected yet: suggest connecting it. Say why in plain words.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "integration": text("Its id."),
                    "profile": text("A profile's slug or name; none: the whole integration."),
                    "tier": { "type": "string", "enum": ["read_only", "standard", "admin"] },
                    "reason": text("Why, for the owner."),
                },
                "required": ["integration", "reason"],
            })),
            label: Some("Asked for an integration".to_owned()),
            reads: false,
        },
    ];
    let integration = text("Its catalog id, e.g. `github`.");
    let profile = text("A profile's id or slug.");
    let node = text("A machine's node id; optional: the profile's or the connection's.");
    let tool = |name: &str, description: &str, properties: Value, required: &[&str], label: &str, reads: bool| ToolSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        input: crate::tools::compact_schema(json!({ "type": "object", "properties": properties, "required": required })),
        label: Some(label.to_owned()),
        reads,
    };
    let mut setup = vec![
        tool(
            PLUGIN_CHECK_TOOL,
            "Check one of the owner's plugin files (`pill-plugin.json`) on one of his machines: what it would add, and the `manifest_sha256` to pass to `integration_plugin_add`. Changes nothing.",
            json!({ "file": text("The file's path on that machine."), "node": text("The machine's node id.") }),
            &["file", "node"],
            "Checked a plugin",
            true,
        ),
        tool(
            PROFILE_TEST_TOOL,
            "Check a profile's sign-in on the machine that keeps it, and keep what it found.",
            json!({ "integration_id": integration, "profile_id": profile, "node_id": node }),
            &["integration_id", "profile_id"],
            "Tested a profile",
            // It keeps what it found (`hub.integration_profile_checked`).
            false,
        ),
        tool(
            OWNER_STEP_TOOL,
            "Run one of an integration's own setup steps once on its machine for the owner (`login` or `probe`) and give back what it said when it ends. For a sign-in that shows a code or a link as it runs, use `integration_owner_step_start`. `open_privacy_pane` opens `pane` of Privacy & Security on its Mac. Signing out is the owner's, from Settings.",
            json!({ "integration_id": integration, "profile_id": profile, "node_id": node, "step": { "type": "string", "enum": ["login", "probe", "open_privacy_pane"] }, "provider": text("The way in, for an integration with several."), "pane": { "type": "string", "enum": ["calendars", "reminders", "full_disk_access", "automation"] } }),
            &["integration_id", "step"],
            "Ran a setup step",
            false,
        ),
        tool(
            OWNER_STEP_START_TOOL,
            "Start an integration's sign-in on its machine for the owner, read as it runs (a device code, a link): answered with a `session_id` to poll. Hand what it shows to the owner.",
            json!({ "integration_id": integration, "profile_id": profile, "node_id": node, "provider": text("The way in, for an integration with several."), "mode": { "type": "string", "enum": ["qr", "phone"], "description": "Telegram: a QR to scan (default), or a phone number and code." } }),
            &["integration_id"],
            "Started a sign-in",
            false,
        ),
        tool(
            OWNER_STEP_POLL_TOOL,
            "What a sign-in started with `integration_owner_step_start` printed since `cursor`, and whether it ended.",
            json!({ "session_id": text("The session's id."), "after_seq": { "type": "integer", "description": "The `seq` the last poll ended at; 0 at first." }, "wait_ms": { "type": "integer", "description": "How long to wait for more, at most a few seconds." } }),
            &["session_id"],
            "Read a sign-in",
            true,
        ),
        tool(
            OWNER_STEP_CANCEL_TOOL,
            "Call off a sign-in started with `integration_owner_step_start` on its machine.",
            json!({ "session_id": text("The session's id.") }),
            &["session_id"],
            "Called off a sign-in",
            false,
        ),
        tool(
            OWNER_STEP_INPUT_TOOL,
            "Answer what a sign-in started with `integration_owner_step_start` asks for now (`parsed.prompt`), with what the owner gave for it. Never a password: for an account that has one, the owner signs in from Settings.",
            json!({ "session_id": text("The session's id."), "kind": { "type": "string", "enum": ["phone", "code"], "description": "The prompt's `kind`." }, "value": text("The phone number with its country code, or the code.") }),
            &["session_id", "kind", "value"],
            "Answered a sign-in",
            false,
        ),
        tool(
            EXTENSION_PAIR_TOOL,
            "A step of a browser extension's setup for the owner: `poll` reads its checklist; `start`, `test` and `open_store` act on its machine. Making a pairing link needs the owner's screen there; revoking or cancelling a pairing is the owner's, from Settings.",
            json!({
                "integration": integration,
                "profile": profile,
                "step": { "type": "string", "enum": ["poll", "start", "test", "open_store"] },
                "browser_id": text("For `test`: one paired browser."),
                "replace_browser_id": text("For `start`: the browser whose pairing it replaces."),
                "browser": text("For `open_store`: the browser whose store page opens."),
            }),
            &["integration", "step"],
            "Set up an extension",
            false,
        ),
        tool(
            REMOTE_MCP_OAUTH_START_TOOL,
            "Start the owner's sign-in to a hosted MCP server, or to a program Pill signs in itself, at the profile's own level: answered with the `authorize_url` to hand the owner and a `flow_id` to poll. The browser comes back to the hub at `callback_origin`, the address the owner opens Pill on. One whose return is pasted is the owner's, from Settings. Never a client secret.",
            json!({
                "integration_id": integration,
                "profile_id": profile,
                "provider": text("The way in, for an integration with several."),
                "fields": { "type": "object", "description": "Only for a sign-in without a profile: the values its way in asks for. A named profile signs in with its own." },
                "callback_origin": text("One of this hub's own addresses, e.g. `https://hub.example.com`."),
            }),
            &["integration_id", "callback_origin"],
            "Started a sign-in",
            false,
        ),
        tool(
            REMOTE_MCP_OAUTH_POLL_TOOL,
            "How a sign-in started with `integration_remote_mcp_oauth_start` stands (`pending`, `expired`, `done`); ends it once the owner's browser came back to the hub.",
            json!({ "flow_id": text("Its `flow_id`.") }),
            &["flow_id"],
            "Checked a sign-in",
            // Ending it keeps the sign-in and marks the profile.
            false,
        ),
        tool(
            REMOTE_MCP_OAUTH_CANCEL_TOOL,
            "Call off a sign-in started with `integration_remote_mcp_oauth_start`.",
            json!({ "flow_id": text("Its `flow_id`.") }),
            &["flow_id"],
            "Called off a sign-in",
            false,
        ),
    ];
    let mut out = core;
    out.append(&mut setup);
    out
}

// ------------------------------------------------- a member's tier choices

/// Whether a profile may be moved to the way in `provider` (none: its
/// provider cleared, so the manifest's `auth.legacy_provider`): never to or
/// from one that signs in to IAM Identity Center (`auth.aws_sso`). Its
/// session and minted credentials are kept on its machine, and a key's
/// run would be given them beside its own; another profile is added
/// instead. Nor to or from one whose program signs itself in with a pasted
/// code (`AuthWay::pastes_code`): that sign-in is in the profile's own
/// folder and a key among its kept secrets, and the program would go on
/// using whichever it prefers (gcloud the key file, Firebase the account),
/// whatever the profile says. Nor to or from one its machine signs in
/// itself with an OAuth device code (`AuthWay::oauth_device`): that token
/// is among its kept secrets, and would be given beside the other way's.
/// Nor between a program's own sign-in (`auth.login_args`) and a way that
/// keeps secrets: a kept token goes on being handed to every run, and flyctl,
/// Railway, Netlify, Heroku and GitLab's CLIs all prefer it to their own
/// sign-in, so a profile that says `browser` would act as the token's account.
pub fn provider_switch_ok(entry: &Entry, row: &IntegrationProfileRow, provider: Option<&str>) -> Result<(), String> {
    let from = entry.provider_of(Some(row));
    let to = provider.or(entry.manifest.auth.legacy_provider.as_deref());
    if from == to {
        return Ok(());
    }
    let sso = |id: Option<&str>| entry.manifest.way(id).is_ok_and(|way| way.aws_sso.is_some());
    if sso(from) || sso(to) {
        return Err(format!("{}'s profile {} keeps the way it signs in: an IAM Identity Center profile and an access key profile are added apart", entry.name(), row.name));
    }
    let apart = |id: Option<&str>| entry.manifest.way(id).is_ok_and(|way| way.pastes_code() || way.oauth_device());
    let own = |id: Option<&str>| entry.manifest.way(id).is_ok_and(|way| !way.login_args.is_empty() && way.secrets.is_empty());
    let keyed = |id: Option<&str>| entry.manifest.way(id).is_ok_and(|way| !way.secrets.is_empty());
    if apart(from) || apart(to) || (own(from) && keyed(to)) || (keyed(from) && own(to)) {
        return Err(format!("{}'s profile {} keeps the way it signs in: add another profile for the other way", entry.name(), row.name));
    }
    Ok(())
}

/// Whether an update may leave a profile with `provider` and `fields`,
/// where its manifest seeds its folder with files (`profiles.seed_files`):
/// never the way in it has changed or cleared, nor a value it has that is
/// written into those files and says whose account they are for (a required
/// field, a `url` or an `email`). What the tool keeps in the folder
/// (vdirsyncer's copies of a member's calendars) would stay beside another
/// account's; a new profile starts clean. A way or value the profile does
/// not have yet is given freely, and one given again as it is changes
/// nothing.
pub fn seeded_profile_update_ok(entry: &Entry, row: &IntegrationProfileRow, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<(), String> {
    let manifest = &entry.manifest;
    if manifest.profile_spec().seed_files.is_empty() {
        return Ok(());
    }
    let set = |value: Option<&str>| value.map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
    if let Some(had) = set(row.provider.as_deref()) {
        if set(provider).as_ref() != Some(&had) {
            return Err("Add a new profile to switch providers; changing this profile in place would leave the previous account's local data behind.".into());
        }
    }
    for field in account_fields(manifest, entry.provider_of(Some(row))) {
        // The same address with or without the slash at its end (the sheet
        // drops it) is the same account.
        let value = |fields: &BTreeMap<String, String>| set(fields.get(&field.name).map(String::as_str)).map(|value| if field.field_type == FieldType::Url { value.trim_end_matches('/').to_owned() } else { value });
        let had = value(&row.fields);
        if had.is_some() && value(fields) != had {
            return Err("Add a new profile to connect a different account; changing this profile in place would mix local data from the previous account.".into());
        }
    }
    Ok(())
}

// ------------------------------------------------- Wave B: the owner's setup

/// The member read `integration.catalog`: every integration the hub knows,
/// sorted by id, as Settings draws it, and what each machine of the
/// workspace can do with one.
pub const CATALOG_READ: &str = "integration.catalog";
/// What a screen that draws Telegram's sign-in in the app (a QR or a phone
/// number and code) names in the read's `draws`. One from before says
/// nothing: it cannot draw that way in, so it is served the one it knows
/// ([`before_in_app_login`]), whatever this hub offers.
pub const CATALOG_DRAWS_TELEGRAM_AUTH: &str = "telegram_auth";
/// What a screen that shows the redirect address of a client the member made by
/// how it is connected names in the read's `draws`. One from before says
/// nothing, and is served the one address it can show
/// ([`before_connected_redirect`]).
pub const CATALOG_DRAWS_CONNECTED_REDIRECT: &str = "connected_redirect";

/// The owner's read `integration.profile_secrets_status`: which of a
/// profile's secrets its machine keeps, never their values.
pub const SECRETS_STATUS_READ: &str = "integration.profile_secrets_status";
/// Installs an integration's program on a machine, as its manifest pins it.
pub const INSTALL_COMMAND: &str = "integration.install";
/// Keeps a profile's secrets on its machine.
pub const SECRET_SET_COMMAND: &str = "integration.profile_secret_set";
/// Forgets a profile's secrets on its machine.
pub const SECRET_CLEAR_COMMAND: &str = "integration.profile_secret_clear";
/// The host's check of a profile's sign-in.
pub const TEST_COMMAND: &str = "integration.profile_test";
/// A profile's one secret read by its machine from an app signed in there
/// (a built-in way's `local_secret_import`), never crossing the wire.
pub const SECRET_IMPORT_COMMAND: &str = pill_proto::integrations_exec::PROFILE_SECRET_IMPORT_COMMAND;
/// A sign-in a built-in's own CLI or app keeps on a machine, looked for;
/// used for a profile; and that canceled ([`local_signin`]).
pub const LOCAL_SIGNIN_DETECT_COMMAND: &str = pill_proto::integrations_exec::LOCAL_SIGNIN_DETECT_COMMAND;
pub const LOCAL_SIGNIN_ADOPT_COMMAND: &str = pill_proto::integrations_exec::PROFILE_LOCAL_SIGNIN_ADOPT_COMMAND;
pub const LOCAL_SIGNIN_CANCEL_COMMAND: &str = pill_proto::integrations_exec::PROFILE_LOCAL_SIGNIN_CANCEL_COMMAND;
/// Opens one pane of Privacy & Security on a Mac of the owner's.
pub const OPEN_PRIVACY_PANE_COMMAND: &str = pill_proto::integrations_exec::OPEN_PRIVACY_PANE_COMMAND;
/// One of the manifest's own setup commands (`login`, `probe`).
pub const OWNER_STEP_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_COMMAND;
/// A live sign-in session started (§15.3, [`owner_step`]).
pub const OWNER_STEP_START_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_START_COMMAND;
/// What a live sign-in session printed since, and how it stands.
pub const OWNER_STEP_POLL_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_POLL_COMMAND;
/// A live sign-in session called off on its machine.
pub const OWNER_STEP_CANCEL_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_CANCEL_COMMAND;
/// What a live sign-in session asked for, answered by its owner; or the code
/// its page showed him.
pub const OWNER_STEP_INPUT_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_INPUT_COMMAND;
/// The hub's own commands a screen sends that are no record command: each
/// the owner's alone, held on the way in, never written, never kept for a
/// replay and never logged with its arguments ([`unrecorded`]). The list the
/// feed holds them aside by, from `pill-proto`, so the two never drift.
pub const UNRECORDED_COMMANDS: [&str; pill_proto::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS.len()] = pill_proto::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS;
/// Reads one of the owner's plugin files on a machine: what it would add.
pub const PLUGIN_CHECK_COMMAND: &str = pill_proto::integrations_exec::UNRECORDED_PLUGIN_COMMANDS[0];

#[cfg(test)]
pub(crate) mod tests;
