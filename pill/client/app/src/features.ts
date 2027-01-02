// The parts of the app a hub offers its screens. A part may be merged long before it is finished: it is drawn only where
// the hub this screen is on said `feat:<id>` in its welcome. Which ones a hub says, and at what stage each is, is the
// hub's own table (`pill/crates/proto/src/features.rs`); the ids here are its ids, held 1:1 by `test/features.test.mjs`.
//
// An app may be newer than its hub (a phone's comes with its own): a hub from before a part never says it, so nothing
// of that part is drawn there, and no read that hub would refuse is sent.

import { historyOfferedBy } from "./asks/historyOffered";
import { outwardDraftsOfferedBy } from "./asks/outwardDraftOffered";
import { noticeRefOfferedBy } from "./attach/noticeRef";
import { viewRefOfferedBy } from "./attach/viewRef";
import { capsulesSaidBy } from "./craft/which";
import { archivesOfferedBy } from "./deliverables/archive/offered";
import { chineseOfferedBy } from "./i18n/offered";
import { lowBandwidthReadBy } from "./lowBandwidth";
import { overviewSaidBy } from "./project/overviewOffered";
import { REMOTE_THREADS_FEATURE, remoteThreadsSaidBy } from "./settings/remoteCommands";
import { lowBandwidthMode, status } from "./sync";
import { terminalOfferedBy } from "./terminal/offered";
import { kit3OfferedBy } from "./views/kit3Offered";
import { APPROVAL_POLICY_FEATURE, approvalRulesSaidBy } from "./views/model";

/** What a part is said with in the welcome's `features`, before its id. */
export const FEATURE_PREFIX = "feat:";

/** Every gated part's id, in the hub's table's order. */
export const PRODUCT_FEATURE_IDS = [
  "inbox_history",
  "inbox_row_chooser",
  "background_compaction",
  "view_data_contracts",
  "capsules",
  "sent_folder_machines",
  "macos_native_permissions",
  "sandbox_capacity_limits",
  "owner_sms_policy",
  "preapproval_new_place",
  "folder_access_policy",
  "deliverables_full_list",
  "pill_link_cards",
  "views_ux_v2",
  "typed_inbox_parts",
  "terminal",
  "vault_sync_ui",
  "vault_sync_dashlane",
  "vault_lease",
  "vault_password",
  "vault_ask_replace_unlock",
  "agent_vault_writes",
  "vault_login_anywhere",
  "disk_retention_ui",
  "spotlight_exclusions_ui",
  "role_context_window_ui",
  "token_efficiency_settings_ui",
  "multimodal_input_controls",
  "multi_source_harnesses",
  "provider_model_picker",
  "git_forges_pr_card",
  "integration_code_sign_in",
  "integration_dev_clis_native_login",
  "telegram_in_app_login",
  "integration_profile_import",
  "integration_vdirsyncer",
  "media_renders",
  "outward_email_cal_drafts",
  "integration_subscriptions",
  "integration_mcp_triggers",
  "integration_trigger_routines",
  "web_deploy_release",
  "synced_snippets",
  "synced_drafts",
  "composer_superpowers",
  "sent_paste_chips",
  "stock_view_updates",
  "stock_view_edits",
  "routines_ux_v2",
  "composer_ux_v2",
  "answered_ask_parts",
  "onboarding_flow",
  "local_signin_adopt",
  "oauth_loopback_capture",
  "onboarding_memory_import",
  "deliverable_signature_status",
  "onboarding_permissions",
  "onboarding_join",
  "settings_search_ask_agent",
  "deliverable_image_compare_slider",
  "deliverable_thread_stepper",
  "deliverable_archive_browser",
  "appearance_customization",
  "ask_dismiss_attachments",
  "update_controls_v2",
  "notification_channels",
  "roles_ux_v2",
  "linux_appimage_integration",
  "deliverables_library_v2",
  "discussions_answers_only",
  "docx_track_changes_ui",
  "sidebar_view_badges",
  "integration_remote_browser_calls",
  "device_last_active",
  "cross_project_settings_propose",
  "i18n_chinese",
  "view_references",
  "cards_ux_v2",
  "antigravity_verification",
  "views_kit_3",
  "view_open_links",
  "view_customize",
  "asks_notices_ux_v2",
  "low_bandwidth_mode",
  "vault_card_save",
  "sandbox_screens",
  "desktop_update_control",
  "web_token_hardening",
  "sandbox_provider_pinned_only",
  "native_action_ui",
  "project_overview_v2",
  "hub_tts",
  "cua_takeover",
  "vault_item_retake",
  "machine_resource_usage",
] as const;

export type ProductFeatureId = (typeof PRODUCT_FEATURE_IDS)[number];

/**
 * Whether the hub `status` is of said it offers `id` (`inbox_history`, or `feat:inbox_history`). Never before the first
 * welcome, nor on a hub that said nothing of it.
 */
export function hasFeatureIn(status: { features?: readonly string[] | null } | null | undefined, id: ProductFeatureId | `${typeof FEATURE_PREFIX}${ProductFeatureId}`): boolean {
  return status?.features?.includes(id.startsWith(FEATURE_PREFIX) ? id : FEATURE_PREFIX + id) === true;
}

/** Whether the hub this screen is on offers `id`: read as it draws, so it follows the hub's next welcome. */
export const hasFeature = (id: ProductFeatureId): boolean => hasFeatureIn(status(), id);

// The rules that tell Inbox History from the Inbox ask it of a leaf that knows no engine.
historyOfferedBy(() => hasFeature("inbox_history"));
// So does the card an outward draft is drawn as.
outwardDraftsOfferedBy(() => hasFeature("outward_email_cal_drafts"));
// So does what tells a zip or a tar from a file nothing here opens.
archivesOfferedBy(() => hasFeature("deliverable_archive_browser"));
// So does what draws a project's icon: null until the hub has said what it offers.
capsulesSaidBy(() => (status()?.features ? hasFeature("capsules") : null));
// So does what sets a Chinese text in its own type: null until the hub has said what it offers.
chineseOfferedBy(() => (status()?.features ? hasFeature("i18n_chinese") : null));
// And what says what a machine's Remote commands switch covers (no gated part: every hub that holds threads back says it).
remoteThreadsSaidBy(() => status()?.features?.includes(REMOTE_THREADS_FEATURE) === true);
// And those that lead to the Terminal's screen, or draw it.
terminalOfferedBy(() => hasFeature("terminal"));
// And those that draw a project's Overview, or list its outcomes in the sidebar: null until the hub has said what it offers.
overviewSaidBy(() => (status()?.features ? hasFeature("project_overview_v2") : null));
// And what words a View's briefs: the kit an agent makes it with, and the shapes it may start from.
kit3OfferedBy(() => hasFeature("views_kit_3"));
// And every screen that holds what would load by itself on a slow line, with what that line says of itself.
lowBandwidthReadBy(() => {
  const s = status();
  const open = s?.line === "open";
  return { offered: hasFeatureIn(s, "low_bandwidth_mode"), known: !!s?.features, waiting: open && !s?.features, open, slow: s?.slowLink === true, mode: lowBandwidthMode(), rttMs: s?.rttMs ?? null };
});
// And whether a message may name a notice: a feature of the frames, not a part of the app (`@pill/sync` `NOTICE_REF`).
export const NOTICE_REF_FEATURE = "notice_ref";
noticeRefOfferedBy(() => status()?.features?.includes(NOTICE_REF_FEATURE) === true);

/**
 * The hub takes a View (`spg_…`) as a reference: listed, as an inline chip and in `entities.resolve` (`view_ref`). A hub
 * from before it refuses a message that names one, so there no View is offered or dragged as one (`attach/viewRef.ts`).
 * That it can is not yet that it is offered: both this and the part itself (`view_references`) must be said.
 */
export const VIEW_REF_FEATURE = "view_ref";
viewRefOfferedBy(() => status()?.features?.includes(VIEW_REF_FEATURE) === true && hasFeature("view_references"));

// And whether a device may be linked to the machine it runs on (`device.set_node`): a feature of the frames, not a part of
// the app (`@pill/sync` `DEVICE_NODE_LINK`), on a hub that shows when devices were last active, which is all the link is for.
export const DEVICE_NODE_LINK_FEATURE = "device_node_link";
export const deviceNodeOffered = (): boolean => hasFeature("device_last_active") && status()?.features?.includes(DEVICE_NODE_LINK_FEATURE) === true;

// And whether the hub's approvals of Views' scripts say the rules they were given under (`@pill/sync` `PAGE_APPROVAL_POLICY`).
approvalRulesSaidBy(() => status()?.features?.includes(APPROVAL_POLICY_FEATURE) === true);

/**
 * The hub's agents read a View by its sections and change it by them (`@pill/sync` `VIEW_SECTIONS`): a feature of the
 * frames, not a part of the app. What the app writes for an agent names `sidebar_page_patch`, `outline` or `section` only
 * where this is said: a hub from before it has none of them.
 */
export const VIEW_SECTIONS_FEATURE = "view_sections";
export const viewSectionsOffered = (): boolean => status()?.features?.includes(VIEW_SECTIONS_FEATURE) === true;

/**
 * The hub keeps a "Not now" on a thread's Connect card (`@pill/sync` `INTEGRATION_SUGGEST_DISMISS`): a feature of the
 * frames, not a part of the app. A hub from before it has no such command, and is sent none.
 */
export const INTEGRATION_SUGGEST_DISMISS_FEATURE = "integration_suggest_dismiss";
export const suggestDismissOffered = (): boolean => status()?.features?.includes(INTEGRATION_SUGGEST_DISMISS_FEATURE) === true;
