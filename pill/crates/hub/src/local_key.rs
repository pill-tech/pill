//! What the hub's local key alone may do once a device is paired, every
//! command and every read of Pill, and every verb of the hub's socket, said
//! to be one of three: a paired device's only, the local key's on the hub's
//! own machine alone, or open to it. One added later fails here until it is
//! said to be one of them, so nothing is open to that key because nobody
//! thought of it. The commands are the record's and the hub's own beside them
//! (`UNRECORDED_COMMANDS`), which the record's list does not name.
//!
//! What holds them is elsewhere: the record (`pill_record`'s
//! `reduce::direct`, whose own list [`LOCAL_KEY_HOLDS`] is taken as it is),
//! the hub's socket (`socket::asks_a_device`, `socket::HELD_BY_NAME`) and
//! each read's machines
//! (`registry::Machines`). That each is refused is tried in
//! `record/tests/local_key.rs` and `hub/tests/walls/local_key_gate.rs`: one
//! held here and named in neither fails too. `SECURITY.md` names each.
//!
//! Open is not harmless: starting work on a thread is open, and its agent
//! does what that thread may. `SECURITY.md` says which of the open ones
//! still reach another machine, or what the owner keeps.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::{reads, Caller, NewPart, RoutineWhen, SidebarPageAction};
use pill_record::{LocalKeyHold, LOCAL_KEY_HOLDS};
use serde_json::{json, Value};
use LocalKeyHold::{DeviceOnly, HubsMachineOnly};

/// Commands held beside those of [`LOCAL_KEY_HOLDS`]: by the socket (those
/// of [`crate::socket::HELD_BY_NAME`] whatever they say), or by
/// the change itself where it is made (the last device's revoke, a note for
/// a thread's next session, a job's or a routine's program's machine, a wait
/// on a hold for a member's go taken off).
const COMMANDS_HELD: &[(&str, LocalKeyHold)] = &[
    ("ask.answer", DeviceOnly),
    ("ask.answer_many", DeviceOnly),
    ("channel.check", DeviceOnly),
    ("device.pair", DeviceOnly),
    ("device.revoke", DeviceOnly),
    ("dictation.set_transcription", DeviceOnly),
    ("fleet.desktop_cancel_restart", DeviceOnly),
    ("fleet.desktop_restart", DeviceOnly),
    ("fleet.desktop_update", DeviceOnly),
    ("git_account.remove", DeviceOnly),
    ("integration.disconnect", DeviceOnly),
    ("integration.extension_pair", DeviceOnly),
    ("integration.local_signin_detect", DeviceOnly),
    ("integration.open_privacy_pane", DeviceOnly),
    ("integration.owner_step", DeviceOnly),
    ("integration.owner_step_cancel", DeviceOnly),
    ("integration.owner_step_input", DeviceOnly),
    ("integration.owner_step_poll", DeviceOnly),
    ("integration.owner_step_start", DeviceOnly),
    ("integration.plugin_approve", DeviceOnly),
    ("integration.plugin_check", DeviceOnly),
    ("integration.plugin_update", DeviceOnly),
    ("integration.pr_action", DeviceOnly),
    ("integration.profile_import", DeviceOnly),
    ("integration.profile_local_signin_adopt", DeviceOnly),
    ("integration.profile_local_signin_cancel", DeviceOnly),
    ("integration.profile_remove", DeviceOnly),
    ("integration.profile_secret_import", DeviceOnly),
    ("integration.profile_test", DeviceOnly),
    ("integration.remote_mcp_oauth_cancel", DeviceOnly),
    ("integration.remote_mcp_oauth_finish", DeviceOnly),
    ("integration.remote_mcp_oauth_poll", DeviceOnly),
    ("integration.remote_mcp_oauth_start", DeviceOnly),
    ("integration.secret_lease_unlock", DeviceOnly),
    ("integration.web_deploy_rollback", DeviceOnly),
    ("integration_session.takeover", DeviceOnly),
    ("item.wait", DeviceOnly),
    ("job.start", HubsMachineOnly),
    ("media_render.approve", DeviceOnly),
    ("media_render.upsert", DeviceOnly),
    ("node.remote_commands_configure", DeviceOnly),
    ("routine.create", HubsMachineOnly),
    ("routine.update", HubsMachineOnly),
    ("rule.add", DeviceOnly),
    ("rule.edit", DeviceOnly),
    ("sandbox_provider.update", DeviceOnly),
    ("secret.card_fill", DeviceOnly),
    ("secret.delete", DeviceOnly),
    ("secret.intake_link", DeviceOnly),
    ("secret.login_fill", DeviceOnly),
    ("secret.restore_version", DeviceOnly),
    ("secret.save", DeviceOnly),
    ("secret.set_owner", DeviceOnly),
    ("secret.set_policy", DeviceOnly),
    ("secret.totp_code", DeviceOnly),
    ("thread.compact", DeviceOnly),
    ("thread.cua_takeover", DeviceOnly),
    ("thread.respond", DeviceOnly),
    ("thread.rotate", DeviceOnly),
    ("tts.set_config", DeviceOnly),
    ("vault.conflict_resolve", DeviceOnly),
    ("vault.item_retake", DeviceOnly),
    ("vault.password_change", DeviceOnly),
    ("vault.password_disable", DeviceOnly),
    ("vault.password_enable", DeviceOnly),
    ("vault.password_set_options", DeviceOnly),
    ("vault.replace_secret_for_ask", DeviceOnly),
    ("vault.settings_unlock", DeviceOnly),
    ("vault.source_add", DeviceOnly),
    ("vault.source_delete", DeviceOnly),
    ("vault.source_probe", DeviceOnly),
    ("vault.source_sync", DeviceOnly),
    ("vault.source_update", DeviceOnly),
    ("vault.unlock_for_ask", DeviceOnly),
    ("wait.remove", DeviceOnly),
];

/// Reads held: some run a program, make a link or send what they find.
const READS_HELD: &[(&str, LocalKeyHold)] = &[
    ("cards.approve", DeviceOnly),
    ("cards.share", DeviceOnly),
    ("files.download_link", HubsMachineOnly),
    ("files.find", HubsMachineOnly),
    ("files.grep", HubsMachineOnly),
    ("files.list_on_node", HubsMachineOnly),
    ("files.read_from_node", HubsMachineOnly),
    ("files.recent", HubsMachineOnly),
    ("files.reveal", HubsMachineOnly),
    ("files.stream_ticket", HubsMachineOnly),
    ("files.volumes", HubsMachineOnly),
    ("git.detect", HubsMachineOnly),
    ("git.verify", HubsMachineOnly),
    ("integration.extension_pair", DeviceOnly),
    ("integration.wallet_list", DeviceOnly),
    ("integration_session.vnc_ticket", DeviceOnly),
    ("memory.detect", HubsMachineOnly),
    ("node.detect_local_skills", HubsMachineOnly),
    ("node.telemetry", HubsMachineOnly),
    ("plugin.validate", DeviceOnly),
    ("sidebar_page.action_preflight", HubsMachineOnly),
    ("sidebar_page.action_run", HubsMachineOnly),
    ("thread.changes", HubsMachineOnly),
    ("thread.rewind_preview", HubsMachineOnly),
];

/// Commands the local key may send, whatever they name.
#[rustfmt::skip]
const COMMANDS_OPEN: &[&str] = &[
    "account.cancel_sign_in", "account.discover_models", "account.finish_sign_in", "account.remove", "account.remove_model", "account.set_model", "account.sign_in", "account.spend_when_best", "account.turn_off", "account.turn_on", "account.warm_up",
    "agent_node.detach",
    "api_provider.remove", "api_provider.remove_model", "api_provider.set_model", "api_provider.test",
    "ask.combine", "ask.edit", "ask.escalate", "ask.raise", "ask.split", "ask.take_back", "ask.update", "ask.withdraw",
    "assistant.a2a.reply", "assistant.a2a.send", "assistant.contact.block", "assistant.contact.remove_owner_line", "assistant.contact.revoke_preapproval", "assistant.line.update", "assistant.note.resolve", "assistant.note.write", "assistant.request.dismiss_match", "assistant.request.reply_once", "assistant.request.reveal", "assistant.routine.toggle", "assistant.routine.upsert", "assistant.subscription.remove", "assistant.subscription.upsert",
    "attachment.upload",
    "board.channel_pref", "board.channel_update", "board.create_channel", "board.delete", "board.edit", "board.grant_set", "board.label", "board.mark_read", "board.post", "board.post_many", "board.react", "board.reply", "board.schedule", "board.schedule_cancel", "board.schema_register", "board.task_assign", "board.task_block", "board.task_cancel", "board.task_claim", "board.task_complete", "board.task_create", "board.task_fail", "board.task_move", "board.task_plan", "board.task_release", "board.task_renew", "board.task_reopen", "board.task_unblock", "board.unwatch", "board.watch",
    "channel.edit", "channel.in_app_react", "channel.in_app_send", "channel.location_request", "channel.pair_cancel", "channel.pair_finish", "channel.react", "channel.remove", "channel.rule_set", "channel.send", "channel.style_set", "channel.unsend",
    "compartment.create", "compartment.remove", "compartment.update",
    "composer_draft.clear", "composer_draft.transfer",
    "connection.remove", "connection.sign_in",
    "consult.cancel", "consult.pause",
    "contact.remove",
    "contact_channel.cards_set", "contact_channel.style_set", "contact_channel.voice_set",
    "decision.record", "decision.retract",
    "deliverable.answer_review", "deliverable.archive", "deliverable.commit_revision", "deliverable.note_add", "deliverable.note_discard", "deliverable.note_send_batch", "deliverable.note_update", "deliverable.pin", "deliverable.promote", "deliverable.register", "deliverable.resolve_proposal",
    // Pairing by a link: `pill`, at the hub's machine, does it with a device
    // paired, by the owner's decision (the socket's own words say what that
    // lets in). A device's token put in by hand is held (`device.pair`).
    "device.approve_pairing", "device.deny_pairing", "device.pair_link", "device.rename", "device.set_node", "device.set_push_meta",
    "dictation.local_model_download", "dictation.local_model_remove", "dictation.set_cleanup", "dictation.vocab_add", "dictation.vocab_import_csv", "dictation.vocab_remove",
    "discussion.create",
    "fleet.update_cancel", "fleet.update_pause", "fleet.update_resume", "fleet.update_start",
    "harness.remove", "harness.set_auth", "harness.set_icon", "harness.set_model", "harness.set_models", "harness.set_sources",
    "hold.set",
    "integration.revoke_once", "integration.session_stop", "integration.suggest_dismiss",
    "item.batch", "item.claim", "item.close", "item.decide_overlap", "item.drop", "item.file", "item.hold", "item.move", "item.park", "item.rank", "item.release", "item.renew", "item.reopen", "item.resume", "item.set_scope", "item.stuck", "item.update",
    "job.stop",
    "mcp_server.remove",
    "member.mark_in_app_read", "member.rename", "member.seen", "member.set_notification_prefs", "member.set_ui_prefs", "member.whats_new_seen",
    "model.add", "model.remove", "model.update",
    "node.cua_permission_open", "node.cua_permission_request", "node.cua_refresh", "node.cua_release_lease", "node.cua_restart", "node.detach_agent_managed", "node.disable_on_hub", "node.enable_on_hub", "node.gc_run", "node.pause", "node.rename", "node.resume", "node.retention_configure", "node.revoke", "node.spotlight_configure", "node.spotlight_refresh", "node.storage_refresh", "node.turn_off", "node.vm_configure", "node.vm_stop",
    "note.add", "note.address",
    "notifications.test",
    "outcome.close", "outcome.create", "outcome.hand_over", "outcome.move", "outcome.park", "outcome.propose", "outcome.rank", "outcome.rename", "outcome.reorder", "outcome.resume", "outcome.state",
    "outward.record",
    "page.add_version", "page.create",
    "picture.upload",
    "pill_router.set_model", "pill_router.sync",
    "place.add", "place.remove", "place.update",
    "playbook.copy", "playbook.create", "playbook.file", "playbook.remove", "playbook.update",
    "plugin.remove",
    "pr.link", "pr.unlink",
    "project.archive", "project.create", "project.pause", "project.propose", "project.rank", "project.rename", "project.resume", "project.set_check_in_ledger", "project.set_check_in_policy", "project.set_compartment", "project.set_description", "project.set_discussion_target", "project.set_hive_heartbeat", "project.set_icon", "project.set_memory", "project.set_memory_filters", "project.set_notifications", "project.set_places", "project.set_rule", "project.set_stuck_if_silent", "project.set_target", "project.set_vm_network", "project.start", "project.stop",
    "provider.install", "provider.remove",
    "queue.cancel", "queue.move", "queue.run_next",
    "resource.add", "resource.give_back", "resource.remove", "resource.take", "resource.update",
    "role.remove",
    "routine.propose", "routine.remove", "routine.reset_position", "routine.run_now", "routine.test", "routine.turn_off", "routine.turn_on",
    "rule.mark", "rule.remove",
    "sandbox.stop", "sandbox.wake",
    "sandbox_provider.remove", "sandbox_provider.reorder",
    "secret.store",
    "settings.propose",
    "sidebar_page.archive", "sidebar_page.auth_disconnect", "sidebar_page.badge_set", "sidebar_page.customize", "sidebar_page.dataset_put", "sidebar_page.delete", "sidebar_page.ready_ack", "sidebar_page.report_error", "sidebar_page.revert", "sidebar_page.store_set", "sidebar_page.unarchive", "sidebar_page.update_meta",
    "skill.delete",
    "snippet.remove",
    "source.remove",
    "thing.link", "thing.report", "thing.unlink", "thing.upsert",
    "thread.answer_peer", "thread.archive", "thread.ask_peer", "thread.create", "thread.cua_stop", "thread.edit", "thread.fork", "thread.handoff", "thread.integration_choose", "thread.interrupt", "thread.link", "thread.move", "thread.pin", "thread.pin_place", "thread.queued_cancel", "thread.queued_clear", "thread.queued_edit", "thread.queued_move", "thread.register", "thread.remove", "thread.rename", "thread.reorder", "thread.restore", "thread.seen", "thread.send", "thread.send_attached", "thread.set_auto_settle", "thread.set_prompt_cache_ttl", "thread.set_target", "thread.set_vm_network", "thread.snooze", "thread.steer", "thread.unarchive", "thread.wait_helpers",
    "threads.settle_idle",
    "token.revoke",
    "tts.local_model_download", "tts.local_model_remove",
    "usage.set_settings",
    "vault.lock_status", "vault.settings_lock",
    "wait.add",
    "wake.cancel", "wake.set",
    "wiki.archive", "wiki.asset_upload", "wiki.check_watch_paths", "wiki.clear_review", "wiki.flag_stale", "wiki.move", "wiki.pin", "wiki.review_schedule_set", "wiki.review_start", "wiki.split", "wiki.unarchive", "wiki.verify", "wiki.write",
    "workspace.name_assistant", "workspace.pause_hub", "workspace.rename", "workspace.resume_hub", "workspace.set_assistant_model", "workspace.set_assistant_picture", "workspace.set_auto_settle", "workspace.set_auto_update", "workspace.set_connection", "workspace.set_decision_model", "workspace.set_default_model", "workspace.set_drafts_window", "workspace.set_hub_node", "workspace.set_idle_compact", "workspace.set_read_aloud", "workspace.set_release_channel", "workspace.set_rules_budget", "workspace.set_session_rotation", "workspace.set_target", "workspace.set_timezone", "workspace.turn_off_hub",
];

/// The hub's own commands that no record command's name says, open to the
/// local key: what is only refreshed or asked of the owner, a wallet's card
/// named or put first, and what ends something.
#[rustfmt::skip]
const UNRECORDED_OPEN: &[&str] = &[
    "integration.pr_refresh",
    "integration.secret_lease_lock", "integration.secret_lease_revoke", "integration.spend_check", "integration.wallet_update", "integration.web_deploy_promote_ask",
    "media_render.cancel",
];

/// Reads the local key may make, whatever they name: of the record, or of
/// what the hub keeps itself.
#[rustfmt::skip]
const READS_OPEN: &[&str] = &[
    "accounts.list",
    "agent_node.list",
    "assistant.a2a.capabilities", "assistant.a2a.list", "assistant.audit.list", "assistant.contact.get", "assistant.contact.thread", "assistant.contacts.list", "assistant.lines.list", "assistant.note.list", "assistant.policy.get", "assistant.request.attachment", "assistant.requests.list", "assistant.routines.list", "assistant.subscriptions.list",
    "attachment.file", "attachment.picture",
    "board.grants_explain", "board.leases", "board.list_channels", "board.read", "board.schedules", "board.search", "board.stats", "board.tasks", "board.watches",
    "cards.action", "cards.approval", "cards.get", "cards.list", "cards.revoke",
    "channel.in_app_feed", "channel.location", "channel.sent",
    "channels.catalog",
    "deliverables.get", "deliverables.list", "deliverables.notes", "deliverables.pins", "deliverables.provider_link", "deliverables.provider_purge", "deliverables.provider_status", "deliverables.provider_sync", "deliverables.revisions", "deliverables.signature_status",
    "device.pairing_requests",
    "dictation.status", "dictation.vocab",
    "entities.resolve",
    "files.upload_ticket",
    "fleet.check", "fleet.status",
    "harness.versions",
    "hub.move_preflight", "hub.reset_plan", "hub.status",
    "inbox.history",
    "integration.catalog", "integration.profile_secrets_status",
    "items.closed",
    "job.find_verified", "job.output",
    "lifecycle.preflight",
    "media_renders.get", "media_renders.list",
    "node.capacity", "node.diagnostics",
    "memory.import_sessions",
    "models.search",
    "outward.list",
    "page.read",
    "pill_router.probe",
    "places.list", "places.targets",
    "plugins.available",
    "project.check_in_state", "project.since_seen",
    "providers.list",
    "recall.ask", "recall.read", "recall.search",
    "record.rows",
    "release.whats_new",
    "render.image",
    "reply.formats",
    "sandbox.destroy", "sandbox.preview", "sandbox.preview_revoke",
    "sandboxes.list",
    "secret.history",
    "secrets.list",
    "settings.defaults", "settings.list",
    "sidebar_page.call", "sidebar_page.contract_store_list", "sidebar_page.contract_store_upsert", "sidebar_page.dataset_get", "sidebar_page.diagnostics", "sidebar_page.guide", "sidebar_page.list", "sidebar_page.read", "sidebar_page.store_get",
    "skill.get_file",
    "thread.find", "thread.member_messages", "thread.queued_list",
    "threads.index", "threads.search",
    "tts.status",
    "usage.dashboard", "usage.settings", "usage.thread",
    "view_contract.bind", "view_contract.bindings_list", "view_contract.close", "view_contract.commit", "view_contract.open", "view_contract.prepare", "view_contract.read", "view_contract.unbind", "view_contract.write",
    "view_offer.current", "view_offer.evaluate", "view_offer.preview_bundle", "view_offer.reset", "view_offer.respond", "view_offer.update", "view_offer.update_check", "view_offer.updates",
    "wiki.asset_list", "wiki.asset_read", "wiki.history", "wiki.index", "wiki.read", "wiki.search",
];

/// What a verb of the socket (`do`) is to the local key. Beside `command` and
/// `read`, each is the whole of what it asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Verb {
    /// Held or open by the name it carries: the lists above.
    ByName,
    Held(LocalKeyHold),
    Open,
}

/// The socket's verbs, each once.
const VERBS: &[(&str, Verb)] = &[
    ("clients", Verb::Open),
    ("command", Verb::ByName),
    ("commands", Verb::Open),
    ("changes", Verb::Open),
    // Looks again at how screens reach the hub, as its start does: nothing a
    // caller names is dialled, or turned on.
    ("connection_refresh", Verb::Open),
    ("continue", Verb::Open),
    ("devices", Verb::Open),
    ("events", Verb::Open),
    ("follow", Verb::Open),
    ("found", Verb::Held(HubsMachineOnly)),
    ("gateway", Verb::Open),
    ("nodes", Verb::Open),
    ("pill_router_probe", Verb::Open),
    ("queue", Verb::Open),
    ("read", Verb::ByName),
    ("reads", Verb::Open),
    ("requests", Verb::Open),
    ("row", Verb::Open),
    ("rows", Verb::Open),
    ("secret", Verb::Held(DeviceOnly)),
    ("secrets", Verb::Open),
    ("session", Verb::Held(HubsMachineOnly)),
    ("sessions", Verb::Open),
    ("settings", Verb::Open),
    ("settle", Verb::Open),
    // Only a move a device started: there is none to go on with otherwise.
    ("snapshot", Verb::Open),
    ("status", Verb::Open),
    ("thread", Verb::Open),
    ("tool_stats", Verb::Open),
    ("tools", Verb::Open),
    ("transcript", Verb::Open),
    ("usage", Verb::Open),
];

/// The fields by which a command or a read names a secret the hub keeps, or
/// gives one to a program, wherever in its arguments they are. (A View's
/// `secret_refs` names a machine's own, and its `auth_refs` a member's
/// sign-ins: each is one too.)
const SECRET_FIELDS: &[&str] = &["auth_refs", "credential", "credentials", "env_keys", "env_secrets", "key_ref", "secret_ref", "secret_refs", "secrets"];

/// What the local key may do with a command or a read that has any of
/// [`SECRET_FIELDS`].
#[derive(Clone, Copy, Debug, PartialEq)]
enum Named {
    /// Held where it names one: by the socket, or by the record whatever it
    /// says.
    Held,
    /// Open, for the reason given.
    Open(&'static str),
}

/// Every command and read with any of [`SECRET_FIELDS`], and which: one
/// added, or given another of them, fails until what the local key may do
/// with it is weighed and said here.
#[rustfmt::skip]
const NAMES_A_SECRET: &[(&str, &[&str], Named)] = &[
    ("account.add", &["credential"], Named::Held),
    ("account.update", &["credential"], Named::Held),
    ("api_provider.add", &["credential", "secret_ref"], Named::Held),
    ("api_provider.update", &["credential", "secret_ref"], Named::Held),
    ("ask.raise", &["env_keys", "env_secrets"], Named::Open("a routine or a setting in one is refused: each has a proposal of its own")),
    ("ask.update", &["env_keys", "env_secrets"], Named::Open("it writes no change into an ask")),
    ("assistant.routine.upsert", &["env_keys", "env_secrets"], Named::Open("a routine that watches is refused, and no other of these runs a program")),
    ("channel.add", &["secret_ref", "secrets"], Named::Held),
    ("channel.check", &["secret_ref", "secrets"], Named::Held),
    ("channel.update", &["secret_ref", "secrets"], Named::Held),
    ("connection.make", &["credential"], Named::Held),
    ("dictation.set_transcription", &["key_ref"], Named::Held),
    ("git.verify", &["secret_ref"], Named::Held),
    ("git_account.add", &["secret_ref"], Named::Held),
    ("git_account.update", &["secret_ref"], Named::Held),
    ("integration.profile_add", &["secret_ref"], Named::Held),
    ("integration.profile_secret_set", &["secret_ref"], Named::Held),
    ("integration.profile_update", &["secret_ref"], Named::Held),
    ("integration.remote_mcp_oauth_start", &["secrets"], Named::Held),
    ("job.start", &["secrets"], Named::Held),
    ("mcp_server.add", &["secret_ref", "secrets"], Named::Held),
    ("mcp_server.update", &["secret_ref", "secrets"], Named::Held),
    ("pill_router.connect", &["secret_ref"], Named::Held),
    ("pill_router.update", &["secret_ref"], Named::Held),
    ("plugin.attach", &["credential"], Named::Held),
    ("plugin.validate", &["credential"], Named::Held),
    ("project.set_sent", &["credentials"], Named::Held),
    ("provider.add", &["key_ref"], Named::Held),
    ("routine.create", &["env_keys", "env_secrets"], Named::Held),
    ("routine.propose", &["env_keys", "env_secrets"], Named::Open("a thread's alone, and a yes to it is a device's")),
    ("routine.update", &["env_keys", "env_secrets"], Named::Held),
    ("sandbox_provider.add", &["credential"], Named::Held),
    ("sandbox_provider.update", &["credential"], Named::Held),
    ("settings.propose", &["credentials", "env_keys", "env_secrets"], Named::Open("a thread's alone, and a yes to it is a device's")),
    ("sidebar_page.upsert", &["auth_refs", "secret_refs"], Named::Held),
    ("tts.set_config", &["key_ref"], Named::Held),
];

/// What gives a type's whole schema.
type WholeSchema = fn() -> Value;

/// Commands whose own schema says less than they take, to keep their tools
/// small (`schemars(with)`, `schemars(schema_with)`), and the whole schema of
/// what it leaves out. A schema shortened later over a type that has any of
/// [`SECRET_FIELDS`] is to be said here: the walk cannot tell it was.
const SHORTENED: &[(&str, WholeSchema)] = &[
    ("ask.raise", reads::schema_of::<NewPart>),
    ("ask.update", reads::schema_of::<NewPart>),
    ("assistant.routine.upsert", reads::schema_of::<RoutineWhen>),
    ("integration.remote_mcp_oauth_start", members_sign_in),
    ("sidebar_page.upsert", reads::schema_of::<SidebarPageAction>),
];

/// What the member's `integration.remote_mcp_oauth_start` takes and a
/// thread's tool of that name neither says nor accepts: an OAuth client's
/// secret, as its sender typed it, never a kept one's name (left empty, the
/// one that very sign-in kept is used again, for the same client at the same
/// server alone).
fn members_sign_in() -> Value {
    json!({ "properties": { "secrets": { "type": "object" } } })
}

/// Those whose arguments have no schema to walk: none takes a kept secret's
/// name, by a reading of what each takes. One takes a value under a word of
/// [`SECRET_FIELDS`], as its sender typed it: a vault's password
/// (`integration.secret_lease_unlock`'s `credential`, held by its name). One
/// added here is read so too.
#[rustfmt::skip]
const NO_SCHEMA: &[&str] = &[
    "cards.action", "cards.approval", "cards.approve", "cards.get", "cards.list", "cards.revoke", "cards.share",
    "deliverables.provider_link", "deliverables.provider_purge", "deliverables.provider_status", "deliverables.provider_sync", "deliverables.signature_status",
    "files.stream_ticket", "files.upload_ticket",
    "integration.local_signin_detect", "integration.open_privacy_pane", "integration.plugin_update", "integration.pr_action", "integration.profile_import", "integration.profile_local_signin_adopt", "integration.profile_local_signin_cancel", "integration.profile_secret_import", "integration.remote_mcp_oauth_finish", "integration.secret_lease_lock", "integration.secret_lease_revoke", "integration.secret_lease_unlock", "integration.spend_check", "integration.wallet_list", "integration.wallet_update", "integration.web_deploy_promote_ask", "integration.web_deploy_rollback",
    "integration_session.takeover", "integration_session.vnc_ticket",
    "media_render.approve", "media_render.upsert",
    "media_renders.get", "media_renders.list",
    "secret.history",
    "thread.cua_takeover",
    "view_contract.bind", "view_contract.bindings_list", "view_contract.close", "view_contract.commit", "view_contract.open", "view_contract.prepare", "view_contract.read", "view_contract.unbind", "view_contract.write",
    "view_offer.current", "view_offer.evaluate", "view_offer.preview_bundle", "view_offer.reset", "view_offer.respond", "view_offer.update", "view_offer.update_check", "view_offer.updates",
];

/// Every command but those the hub alone sends: the record's, and the hub's
/// own beside them.
fn commands() -> Vec<&'static str> {
    let mut names: Vec<&str> = pill_proto::registry().into_iter().filter(|spec| spec.caller != Caller::Hub).map(|spec| spec.name).collect();
    names.extend(crate::integrations::UNRECORDED_COMMANDS);
    names.sort_unstable();
    names.dedup();
    names
}

/// The verbs `Socket::answer` takes, and `follow`, which `serve` does: read
/// from its source, as a `match` has no list of its own.
fn verbs() -> Vec<&'static str> {
    let source = include_str!("socket.rs");
    let from = source.find("            \"command\" => match built_on_heap(|| self.command(").expect("the verbs begin with `command`");
    let to = from + source[from..].find("is not something this socket does").expect("and end with any other");
    let mut verbs: Vec<&str> = source[from..to].lines().filter_map(|line| line.strip_prefix("            \"")?.split_once("\" =>").map(|(verb, _)| verb)).collect();
    assert!(source.contains("if verb == \"follow\""));
    verbs.push("follow");
    verbs
}

/// Every read: a thread's tools, the member's, and the app's own, and any
/// the hub answers by a name that is in none of those lists
/// ([`answered`]).
fn every_read() -> Vec<&'static str> {
    let mut names: Vec<&str> = reads::read_names();
    for more in [reads::PARITY_READS, reads::MEMBER_ONLY_READS, reads::ONCE_MEMBER_ONLY_READS, reads::APP_ONLY_READS, reads::SANDBOX_ONLY_READS, reads::VIEW_CONTRACT_READS, reads::VIEW_OFFER_READS, &crate::cards::app::READS] {
        names.extend(more);
    }
    names.extend(answered(include_str!("board.rs")));
    names.extend(answered(include_str!("reads.rs")));
    names.sort_unstable();
    names.dedup();
    names
}

/// The reads a source file answers by name (`"a.b" | "a.c" => built_on_heap(`
/// in a `match` of theirs).
fn answered(source: &'static str) -> Vec<&'static str> {
    let arms = source.lines().filter_map(|line| line.trim_start().split_once("=> built_on_heap(").map(|(names, _)| names)).filter(|names| names.starts_with('"'));
    arms.flat_map(|names| names.split('"').skip(1).step_by(2)).filter(|name| name.contains('.')).collect()
}

fn commands_held() -> Vec<(&'static str, LocalKeyHold)> {
    LOCAL_KEY_HOLDS.iter().chain(COMMANDS_HELD).copied().collect()
}

/// Each of `names` is in `held` or in `open`, once, and nothing else is.
fn each_is_one(what: &str, names: &[&str], held: &[(&str, LocalKeyHold)], open: &[&str]) {
    let said: Vec<&str> = held.iter().map(|(name, _)| *name).chain(open.iter().copied()).collect();
    let unsaid: Vec<&&str> = names.iter().filter(|name| !said.contains(name)).collect();
    assert!(unsaid.is_empty(), "say what the hub's local key may do with these {what} once a device is paired (hub/src/local_key.rs): {unsaid:?}");
    for name in &said {
        assert!(names.contains(name), "`{name}` is none of the {what}");
        assert_eq!(said.iter().filter(|other| *other == name).count(), 1, "`{name}` is said twice");
    }
}

#[test]
fn every_command_and_read_is_said_to_be_held_from_the_local_key_or_open_to_it() {
    each_is_one("commands", &commands(), &commands_held(), &[COMMANDS_OPEN, UNRECORDED_OPEN].concat());
    assert!(answered(include_str!("board.rs")).contains(&"integration.extension_pair"), "the reads the hub answers were not found");
    each_is_one("reads", &every_read(), READS_HELD, READS_OPEN);
}

#[test]
fn every_verb_of_the_socket_is_said_to_be_held_from_the_local_key_or_open_to_it() {
    let verbs = verbs();
    assert!(verbs.len() > 25, "the socket's verbs were not found: {verbs:?}");
    let said: Vec<&str> = VERBS.iter().map(|(verb, _)| *verb).collect();
    for verb in &verbs {
        assert_eq!(said.iter().filter(|one| *one == verb).count(), 1, "say once what the hub's local key may do with the socket's `{verb}` (hub/src/local_key.rs)");
    }
    for verb in &said {
        assert!(verbs.contains(verb), "`{verb}` is no verb of the socket's");
    }
}

/// What is said to be held is tried, by name, by the tests of what holds it.
/// (The record's own list is matched there command by command.)
#[test]
fn whatever_is_said_to_be_held_from_the_local_key_is_tried() {
    let tried = [include_str!("../../record/tests/local_key.rs"), include_str!("../tests/walls/local_key_gate.rs")].concat();
    let verbs: Vec<(&str, LocalKeyHold)> = VERBS.iter().filter_map(|(verb, what)| if let Verb::Held(hold) = what { Some((*verb, *hold)) } else { None }).collect();
    for (name, _) in commands_held().iter().chain(READS_HELD).chain(&verbs) {
        assert!(tried.contains(&format!("\"{name}\"")), "`{name}` is said to be held, and nothing tries it");
    }
}

/// What the socket weighs before the record is asked is held.
#[test]
fn whatever_the_socket_weighs_is_said_to_be_held() {
    let held = commands_held();
    for name in crate::socket::WEIGHED.iter().chain(crate::socket::HELD_BY_NAME) {
        assert!(held.iter().any(|(one, _)| one == name), "`{name}` is weighed, and not said to be held");
    }
}

/// One of the hub's own commands is no record command to weigh: held, it is
/// by its name or not at all.
#[test]
fn whatever_no_record_command_is_and_is_held_is_held_by_name() {
    let recorded: Vec<&str> = pill_proto::registry().into_iter().map(|spec| spec.name).collect();
    for (name, _) in COMMANDS_HELD {
        assert!(recorded.contains(name) || crate::socket::HELD_BY_NAME.contains(name), "`{name}` is no record command: the socket holds it by its name alone (`HELD_BY_NAME`)");
    }
}

/// The hub answers the Vault's commands before the record is asked
/// (`WayIn::vault`), so one held is held by its name: neither the record nor
/// [`crate::socket::WEIGHED`] alone would hold it.
#[test]
fn whatever_of_the_vaults_is_held_is_held_by_name() {
    let vaults: Vec<&str> = commands_held().into_iter().map(|(name, _)| name).filter(|name| name.starts_with("secret.") || name.starts_with("vault.")).collect();
    assert_eq!(vaults.len(), 23, "{vaults:?}");
    for name in vaults {
        assert!(crate::socket::HELD_BY_NAME.contains(&name), "`{name}` is the Vault's and said to be held: add it to the socket's `HELD_BY_NAME`");
    }
}

/// Which of [`SECRET_FIELDS`] are properties anywhere in a schema, those of
/// the types it names (`$defs`) among them.
fn secret_fields(schema: &Value, found: &mut BTreeSet<&'static str>) {
    match schema {
        Value::Object(of) => {
            if let Some(Value::Object(properties)) = of.get("properties") {
                found.extend(SECRET_FIELDS.iter().filter(|field| properties.contains_key(**field)));
            }
            of.values().for_each(|inner| secret_fields(inner, found));
        }
        Value::Array(of) => of.iter().for_each(|inner| secret_fields(inner, found)),
        _ => {}
    }
}

/// The arguments' schema of each command and read that has one: the record's
/// and the reads' own, and for the hub's own commands their tool's.
fn schemas() -> BTreeMap<&'static str, Value> {
    let mut schemas: BTreeMap<&str, Value> = pill_proto::registry().into_iter().filter(|spec| spec.caller != Caller::Hub).map(|spec| (spec.name, spec.args)).collect();
    schemas.extend(reads::reads().into_iter().map(|spec| (spec.name, spec.args)));
    let tools = crate::integrations::specs();
    for name in crate::integrations::UNRECORDED_COMMANDS {
        if let Some(tool) = tools.iter().find(|tool| tool.name == name.replace('.', "_")) {
            schemas.insert(name, tool.input.clone());
        }
    }
    schemas
}

/// A command or a read that comes to name a kept secret is weighed for the
/// local key before it is built: its value would go wherever its sender
/// says.
#[test]
fn whatever_names_a_kept_secret_is_weighed_for_the_local_key() {
    let schemas = schemas();
    let mut names = [commands(), every_read()].concat();
    names.sort_unstable();
    names.dedup();
    let unwalked: Vec<&str> = names.iter().copied().filter(|name| !schemas.contains_key(name)).collect();
    assert_eq!(unwalked, NO_SCHEMA, "these have no schema to walk: say by hand whether each names a kept secret (NO_SCHEMA)");
    let found: Vec<(&str, Vec<&str>)> = names
        .iter()
        .filter_map(|name| {
            let mut fields = BTreeSet::new();
            secret_fields(schemas.get(name)?, &mut fields);
            SHORTENED.iter().filter(|(short, _)| short == name).for_each(|(_, whole)| secret_fields(&whole(), &mut fields));
            (!fields.is_empty()).then(|| (*name, fields.into_iter().collect()))
        })
        .collect();
    let said: Vec<(&str, Vec<&str>)> = NAMES_A_SECRET.iter().map(|(name, fields, _)| (*name, fields.to_vec())).collect();
    assert_eq!(found, said, "say what the local key may do with a secret each of these names (NAMES_A_SECRET), and hold it in `socket::uses_a_kept_secret` where it hands one on");
    // What is said to be held is: by its name, by a look at what it names,
    // or whole, by the record. That the socket weighs it is no proof that it
    // looks at the field (`socket::uses_a_kept_secret`): the tests that send it
    // are (`tests/walls/local_key_gate.rs`).
    for (name, _, what) in NAMES_A_SECRET {
        let whole = LOCAL_KEY_HOLDS.contains(&(*name, DeviceOnly));
        let held = whole || crate::socket::WEIGHED.contains(name) || crate::socket::HELD_BY_NAME.contains(name) || READS_HELD.iter().any(|(read, _)| read == name);
        match what {
            Named::Held => assert!(held, "`{name}` is said to be held where it names a secret, and nothing holds it"),
            Named::Open(why) => assert!(!why.is_empty() && !whole, "`{name}` is said to be open, and is held whatever it says"),
        }
    }
}

/// The walk finds a field however deep it is, and no word that is only a
/// value or a description.
#[test]
fn a_secrets_field_is_found_wherever_a_schema_has_it() {
    let found = |schema: Value| {
        let mut fields = BTreeSet::new();
        secret_fields(&schema, &mut fields);
        fields.into_iter().collect::<Vec<_>>()
    };
    let deep = json!({ "properties": { "to": { "anyOf": [{ "$ref": "#/$defs/To" }, { "type": "null" }] } }, "$defs": { "To": { "oneOf": [{ "properties": { "secret_ref": {} } }, { "items": { "properties": { "env_keys": {} } } }] } } });
    assert_eq!(found(deep), ["env_keys", "secret_ref"]);
    assert!(found(json!({ "properties": { "kind": { "enum": ["credential"], "description": "secrets" } }, "required": ["secrets"] })).is_empty());
}

/// `SECURITY.md` names every command, read and verb that is held, and each of
/// the hub's own commands that is open.
#[test]
fn security_md_names_whatever_is_held_from_the_local_key() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../SECURITY.md");
    let whole = std::fs::read_to_string(path).unwrap_or_else(|why| panic!("{path}: {why}"));
    let from = whole.find("## The hub's local socket, and paired devices").expect("its section");
    let section = whole[from + 3..].split("\n## ").next().unwrap();
    let missing: Vec<&str> = commands_held().iter().chain(READS_HELD).map(|(name, _)| *name).filter(|name| !section.contains(&format!("`{name}`"))).collect();
    assert!(missing.is_empty(), "held from the local key, and SECURITY.md does not say so: {missing:?}");
    let missing: Vec<&&str> = UNRECORDED_OPEN.iter().chain(VERBS.iter().filter(|(_, what)| matches!(what, Verb::Held(_))).map(|(verb, _)| verb)).filter(|name| !section.contains(&format!("`{name}`"))).collect();
    assert!(missing.is_empty(), "SECURITY.md does not name these: {missing:?}");
}
