// The parts of the app a hub offers its screens. A part may be merged long before it is finished: it is drawn only where
// the hub this screen is on said `feat:<id>` in its welcome. Which ones a hub says, and at what stage each is, is the
// hub's own table (`pill/crates/proto/src/features.rs`); the ids here are its ids, held 1:1 by `test/features.test.mjs`.
//
// An app may be newer than its hub (a phone's comes with its own): a hub from before a part never says it, so nothing
// of that part is drawn there, and no read that hub would refuse is sent.

import { historyOfferedBy } from "./asks/historyOffered";
import { outwardDraftsOfferedBy } from "./asks/outwardDraftOffered";
import { noticeRefOfferedBy } from "./attach/noticeRef";
import { capsulesSaidBy } from "./craft/which";
import { archivesOfferedBy } from "./deliverables/archive/offered";
import { REMOTE_THREADS_FEATURE, remoteThreadsSaidBy } from "./settings/remoteCommands";
import { status } from "./sync";
import { terminalOfferedBy } from "./terminal/offered";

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
  "web_deploy_release",
  "synced_snippets",
  "synced_drafts",
  "composer_superpowers",
  "sent_paste_chips",
  "stock_view_updates",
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
  "roles_ux_v2",
  "linux_appimage_integration",
  "deliverables_library_v2",
  "discussions_answers_only",
  "docx_track_changes_ui",
  "sidebar_view_badges",
  "integration_remote_browser_calls",
  "device_last_active",
  "cross_project_settings_propose",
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
// And what says what a machine's Remote commands switch covers (no gated part: every hub that holds threads back says it).
remoteThreadsSaidBy(() => status()?.features?.includes(REMOTE_THREADS_FEATURE) === true);
// And those that tell the Terminal's screen from a thread's Terminal drawer.
terminalOfferedBy(() => hasFeature("terminal"));
// And whether a message may name a notice: a feature of the frames, not a part of the app (`@pill/sync` `NOTICE_REF`).
export const NOTICE_REF_FEATURE = "notice_ref";
noticeRefOfferedBy(() => status()?.features?.includes(NOTICE_REF_FEATURE) === true);
