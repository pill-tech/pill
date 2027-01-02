//! Product features and how far each is rolled out: the one table that says
//! which parts of the app a hub offers its screens.
//!
//! A part of the app may be merged long before it is finished. Until it is,
//! no screen shows it: the hub says the features it offers in its welcome
//! ([`crate::client::Welcome::features`], each as `feat:<id>`), and the app
//! draws a gated part only where the hub said its feature. A hub from before
//! a feature says nothing of it, so an app newer than its hub never draws a
//! part whose reads that hub would refuse.
//!
//! The hub's own commands and reads are not gated here: a hidden feature's
//! are answered as any other. What is gated is what the app shows, and so
//! what it asks for. An agent's tools that would make what no screen shows
//! may ask the same list (`WayIn::offers_feature` in the hub), as
//! `media_renders`', `pill_link_cards`' and `outward_email_cal_drafts`' do; a
//! pull request card's are not offered at all
//! (`pill_hub::Config::withheld_tools`); and a feature the hub acts on by
//! itself asks it in its own code: `web_deploy_release` keeps no deploy and
//! refuses its commands where it is not offered
//! (`integrations::web_deploy`), and `vault_sync_dashlane` finds, adds and
//! syncs no Dashlane source (`vault_sync`).
//!
//! The app's copy of the ids is `client/app/src/features.ts`; its tests hold
//! the two alike.

use serde::{Deserialize, Serialize};

use crate::release_version::ReleaseVersion;

/// What a product feature is said with in the welcome, before its id. No
/// feature of the frames themselves
/// ([`CLIENT_FEATURES`](crate::client::CLIENT_FEATURES)) begins with it.
pub const FEATURE_PREFIX: &str = "feat:";

/// A browser keeps no bearer token of its hub in `localStorage`: an `HttpOnly`
/// session cookie on a page the hub serves, and a key that cannot be taken out
/// of the browser everywhere else. The hub answers `/session/…` and the device
/// proof frames only where it is offered. The device's token goes on being
/// taken either way.
pub const WEB_TOKEN_HARDENING_FEATURE: &str = "web_token_hardening";

/// How far a feature is rolled out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureStage {
    /// Merged but unfinished. No hub says it, on either track, unless told
    /// to by name (`PILL_HUB_FEATURES`): for review and test hubs kept
    /// apart.
    Hidden,
    /// Finished, and being lived with on Redpill. A Stable hub never says
    /// it unless told to.
    Redpill,
    /// Lived with on Redpill and approved: every hub says it.
    Stable,
}

/// The track a hub's features are chosen for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReleaseChannel {
    Stable,
    Redpill,
}

impl ReleaseChannel {
    /// A hub's track: Redpill for a Redpill build, and for a hub told to
    /// offer that track (`PILL_HUB_REDPILL`); else Stable.
    pub fn for_hub(app_version: &str, redpill_enabled: bool) -> ReleaseChannel {
        if redpill_enabled || is_redpill_version(app_version) {
            ReleaseChannel::Redpill
        } else {
            ReleaseChannel::Stable
        }
    }

    /// Whether a feature at `stage` is said on this track with nothing else
    /// told.
    fn offers(self, stage: FeatureStage) -> bool {
        match stage {
            FeatureStage::Hidden => false,
            FeatureStage::Redpill => self == ReleaseChannel::Redpill,
            FeatureStage::Stable => true,
        }
    }
}

/// Whether `version` is a Redpill build's: `MAJOR.MINOR.PATCH-redpill.N`, N
/// at least 1, as `pill_release::Version::redpill_build` reads it.
pub fn is_redpill_version(version: &str) -> bool {
    let Ok(version) = ReleaseVersion::parse(version) else { return false };
    match version.pre.as_slice() {
        [tag, n] => tag == "redpill" && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u64>().is_ok(),
        _ => false,
    }
}

/// One gated part of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProductFeature {
    /// Lower-case words joined with `_`; said as `feat:<id>`.
    pub id: &'static str,
    pub stage: FeatureStage,
    /// What a person sees once it is on.
    pub summary: &'static str,
}

const fn hidden(id: &'static str, summary: &'static str) -> ProductFeature {
    ProductFeature { id, stage: FeatureStage::Hidden, summary }
}

const fn redpill(id: &'static str, summary: &'static str) -> ProductFeature {
    ProductFeature { id, stage: FeatureStage::Redpill, summary }
}

const fn stable(id: &'static str, summary: &'static str) -> ProductFeature {
    ProductFeature { id, stage: FeatureStage::Stable, summary }
}

/// Every gated part of the app and its stage. A feature moves on by its
/// stage here, and leaves the table once no supported hub is without it.
pub const PRODUCT_FEATURES: &[ProductFeature] = &[
    // Drawn by the app now, where the hub says so.
    stable("inbox_history", "Inbox History: its link in the Inbox and its page"),
    // Unsaid, a row still says its answer and its tick sends it; another is
    // picked on the ask.
    stable("inbox_row_chooser", "Another answer to an ask, picked from its row in the Inbox: the answer's menu, and 1 to 9"),
    // Claude Code, Codex and OpenCode (from 2.3.1) compact in the background
    // unless their row says otherwise
    // (`wire::HarnessSettings::effective_background_compaction`), whatever
    // is said here: this is only the switch that turns it off.
    stable("background_compaction", "Background auto-compact, a switch on a harness's page in Settings"),
    // A View reads and writes its slots only where this is said. The stock
    // Views load their rows through them, so elsewhere they show samples.
    stable("view_data_contracts", "A View's Data sources, and its slots read and written through them"),
    // The record takes a capsule as an icon, and gives a project proposed
    // with none one, whatever is said here: unsaid, the app draws that
    // project's first letter, as it does for a hub from before them.
    stable("capsules", "Capsules: a new project's own, the first sync and an outcome shipped, and no Pill Pals"),
    // The record takes a folder bound to a machine whatever is said here;
    // a hub from before it refuses one, so the app offers no way to make
    // one where this is unsaid. Files reads either form.
    stable("sent_folder_machines", "Per-machine project folders in Settings and Files"),
    // The hub and its machines ask macOS themselves whatever is said here:
    // unsaid, a Mac's setup sheet has no button that opens its settings.
    stable("macos_native_permissions", "A Mac's permissions, asked for by Pill Node and opened in Privacy & Security from an integration's setup"),
    // The record takes the limits and holds to them whatever is said here;
    // a hub from before them reads none, so the app shows Jobs alone there.
    stable("sandbox_capacity_limits", "Max sandboxes, threads and jobs of cloud sandboxes, in all and by provider"),
    // The record holds an SMS in the owner's name, and takes the setting that
    // lets them in, whatever is said here; a hub from before it drops the
    // setting unsaid, so the app offers the switch only where this is said.
    stable("owner_sms_policy", "SMS from my number, a switch in the Assistant's New senders, and SMS from their number, one on a contact's page"),
    // The record takes the place beside the pre-approval it confirms whatever
    // is said here; a hub from before it drops the place unsaid, so there the
    // app moves the pre-approval itself first.
    stable("preapproval_new_place", "Another place chosen as a pre-approved sender is confirmed, where theirs is gone"),
    // The record takes the three settings whatever is said here, and they
    // hold wherever they are set; a hub from before them has none, so the
    // app draws and sends them only where this is said.
    stable("folder_access_policy", "Workspace, machine, and project folder access policy"),
    // Drawn only where the hub also says `deliverables_paged`
    // (`client::DELIVERABLES_PAGED_FEATURE`), which every hub that reads the
    // list so says, on either track.
    stable("deliverables_full_list", "Deliverables: agents' Pages in the list, and search, kinds and Load more over all of it"),
    // Also what a hub's agents are offered: with it unsaid, no card tool
    // (`pill-hub`'s `WayIn::cards_enabled`).
    redpill("pill_link_cards", "Interactive pill.link cards"),
    // Read from what the hub has long answered (a View's kept versions and
    // its datasets, `sidebar_page.read`): unsaid, All views and a View's
    // screen draw none of the four, and ask for none of it.
    stable("views_ux_v2", "Views: another View from the open one's name, how old its data is, an earlier version previewed, and shapes a new one starts from"),
    // Kept for parts of the app still being built.
    hidden("typed_inbox_parts", "Asks raised with typed pre-flight and secret-lease parts"),
    // The hub and its nodes open terminals whatever is said here: unsaid,
    // the app offers no way to one, neither its screen (`#/terminal`) nor its
    // launchers (a thread has no drawer of its own).
    stable("terminal", "Terminal: a screen of its own, and its launchers"),
    stable("vault_sync_ui", "Password manager sync in Settings, Vault"),
    // The hub waits for it too: where it is unsaid, Dashlane is neither found,
    // added nor synced (`pill-hub`'s `vault_sync::DASHLANE_FEATURE`).
    hidden("vault_sync_dashlane", "Dashlane password manager sync (gated until live E2E passes)"),
    // Its agents' tools wait for it too: a hub that does not say it names no
    // lease in `job_start` or `integration_exec`, and takes none.
    stable("vault_lease", "Bitwarden & OpenBao single-item secret lease & per-lease inbox unlock (NI-W4)"),
    // Said too, whatever is said here, by a hub with one set: a locked vault
    // always has the screens that open it.
    stable("vault_password", "The optional Vault password: set in Settings, Vault, and asked for at each use of an item"),
    // The hub takes `vault.replace_secret_for_ask` whatever is said here; one
    // from before does not know it, so the app asks for the password only
    // where this is said, and is refused in the ask as before where it is not.
    stable("vault_ask_replace_unlock", "A login the Vault password locks replaced from its ask, with the password typed there"),
    // The hub holds its tool, commands and read to this too: unsaid, no
    // thread is offered `secret_store`, and one sent is refused.
    stable("agent_vault_writes", "Agents save new credentials into Vault and rotate agent-created ones"),
    // The hub and its agents' tools wait for it (`WayIn::offers_feature`): one
    // that does not say it fills a login on the login's own sites alone, types
    // none by computer use and gives no job one. Apart from what a node says
    // it can do (`vault::VAULT_LOGIN_ANYWHERE_FEATURE`), asked besides.
    stable("vault_login_anywhere", "A vaulted login filled on any secure page, typed into apps and system prompts by computer use, and given to a job as a variable"),
    stable("disk_retention_ui", "A machine's disk retention and clean-up in Settings"),
    // A Mac alone, and one whose Pill says it can (the row's report says
    // which): unsaid, the app draws no Spotlight section and sends neither
    // of its commands.
    stable("spotlight_exclusions_ui", "Code and AI folders kept out of Spotlight, on a Mac's page in Settings"),
    hidden("role_context_window_ui", "A role's context window and cold compaction in Settings"),
    // The hub takes and keeps each of these settings whatever is said here;
    // one from before refuses them, so the app draws them only where said.
    stable("token_efficiency_settings_ui", "Advanced Settings for check-in coalescing, wiki warm compaction, idle auto-compaction, role rotation, and Claude prompt cache TTL"),
    // The hub keeps what a model takes, and sends or withholds a file by it,
    // whatever is said here: unsaid, the app neither shows nor changes a
    // model's PDFs, audio and video, says nothing of what pill-router's models
    // take (their Vision too), opens no capabilities of a subscription's
    // models to change (an API provider's open by `provider_model_picker` as
    // well), and marks no attached file "by path".
    stable("multimodal_input_controls", "What a model takes as input, set by hand"),
    hidden("multi_source_harnesses", "OpenCode and Pi on several sources at once, and the Add models sheet"),
    // The hub waits for it too: unsaid, it reads no models.dev for an API
    // provider's models, answers no `models.search`, and offers its agents
    // no `models_search` ([`crate::reads::MODELS_SEARCH_FEATURE`]).
    stable("provider_model_picker", "An API provider's models picked in the Add models sheet as it is added, with what models.dev knows of each"),
    // The card, its actions and the two tools that keep one: the hub offers
    // its threads those tools only where this is said
    // (`pill_hub::Config::withheld_tools`).
    stable("git_forges_pr_card", "Git Forges native PR deliverable card & actions (NI-W2)"),
    // Google Cloud and Firebase have no other way in: the app lists them, and
    // the hub's tools name them to an agent, only where this is said.
    stable("integration_code_sign_in", "GCP & Firebase browser OAuth code-paste sign-in ways"),
    // Fly.io, Railway, Netlify, Heroku and PlanetScale: unsaid, the hub lists
    // and suggests none of them and connects none, and the app draws none
    // (`pill-hub`'s `integrations::STAGED_BUILT_IN_INTEGRATIONS`).
    stable("integration_dev_clis_native_login", "Fly.io, Railway, Netlify, Heroku and PlanetScale, signed in through the browser"),
    // The hub answers without it too: Telegram's one way in from before
    // (`pill-hub`'s `integrations::before_in_app_login`).
    stable("telegram_in_app_login", "Telegram in-app QR and phone sign-in"),
    // The hub answers `integration.profile_import` whatever is said here; one
    // from before does not know it, so the app offers it only where said.
    stable("integration_profile_import", "An integration set up in one click from another one's connected profile"),
    // As the hosting CLIs: unsaid, the hub neither lists, suggests nor connects
    // Calendar & Contacts, and the app does not draw it (`pill-hub`'s
    // `integrations::STAGED_BUILT_IN_INTEGRATIONS`).
    stable("integration_vdirsyncer", "Calendar & Contacts, signed in to iCloud, Fastmail, Nextcloud, Google or any CalDAV server"),
    // Its agents' tools wait for it too: a hub that does not say it refuses
    // `media_render_*` and a `working_asset` commit (`WayIn::offers_feature`).
    stable("media_renders", "Metered media and 3D renders, followed as they run (NI-W7)"),
    // What the hub does waits for it too (`WayIn::offers_feature`): a hub that
    // does not say it holds no mail or invite for Inbox, and refuses
    // `integration_outward_send`. An agent sends there as before NI-W5, and
    // the app draws the draft's card from then.
    stable("outward_email_cal_drafts", "Email & calendar editable outward draft Inbox card and send gate (NI-W5)"),
    // No screen of its own yet: its agents' tools wait for it
    // (`WayIn::offers_feature`), and a hub that does not say it lists none of
    // them (`integration_subscribe`, `integration_unsubscribe`,
    // `integration_subscriptions`) nor any trigger in `integration_catalog`.
    stable("integration_subscriptions", "A thread's live subscriptions to its integrations' events"),
    // A hub that does not say it runs no `mcp_poll` trigger, names none in
    // `integration_catalog` or on an integration's page, and refuses one to
    // a routine (`crate::wire::INTEGRATION_MCP_TRIGGERS_FEATURE`).
    stable("integration_mcp_triggers", "Triggers that poll a read-only tool of an integration's MCP server"),
    // The app's alone: the hub takes a routine an integration's trigger sets
    // off (`RoutineWhen::IntegrationTrigger`) whatever is said here. One from
    // before refuses it, so the app offers to make one only where this is said.
    redpill("integration_trigger_routines", "Create routine beside each trigger on an integration's page"),
    hidden("web_deploy_release", "A web deploy's release card: staging to production, and rollback (NI-W1)"),
    // Its agents' tools wait for it too: a hub that does not say it offers
    // neither `snippet_save` nor `snippet_remove`, and refuses a thread
    // both, and `record_rows` of `snippets` (`WayIn::offers_feature`).
    stable("synced_snippets", "Cross-device composer snippets stored on the hub and usable by agents (C12)"),
    stable("synced_drafts", "Cross-device unsent composer drafts synced across your devices (C13)"),
    stable("composer_superpowers", "The composer's `/` popover, prompt snippets and smart paste (N14)"),
    // The hub reads a sent paste's marks whatever is said here
    // ([`crate::attach::sent_pastes`]); one from before shows them in a
    // title or a last line, so the app writes them only where said.
    stable("sent_paste_chips", "A long paste kept as its chip in the message once sent"),
    // The hub answers `view_offer.updates` and `view_offer.update` whatever is
    // said here; one from before refuses them, so the app asks only where said.
    hidden("stock_view_updates", "A built-in View's newer version, offered on its screen and in All views"),
    // The hub waits for it too (`sidebar_pages::STOCK_VIEW_EDITS_FEATURE`):
    // unsaid, it lists no edited View among the updates, refuses
    // `view_offer.update_check`, `view_offer.reset`, `keep_edits` and
    // `takes_update`, and no agent is told of the last.
    hidden("stock_view_edits", "An edited built-in View's updates, its edits kept, and Reset to built-in"),
    // Each is made of commands and rows every hub has, whatever is said
    // here: this is only whether the app offers them. The rest of the
    // redesign (the list's groups, a routine's page, its form's order) is
    // drawn on every hub.
    stable("routines_ux_v2", "Routines UX v2: All projects on Home's list, Duplicate routine, safe one-shot Test run, next-runs preview with daily-limit warning, and unsaved draft restore"),
    // The rest of the composer's redesign is drawn whatever is said here.
    // What these two put in the words is a reference as a drag makes, which a
    // hub from before takes too.
    stable("composer_ux_v2", "The composer's @ citing threads, outcomes and tasks, and a long draft expanded to the thread's height"),
    // The hub takes both whatever is said here (`ask.edit` of an outward
    // draft, `integration.secret_lease_unlock`); one from before refuses
    // them once the ask is answered, so the app offers them only where said.
    hidden("answered_ask_parts", "On an answered ask, a draft still waiting edited, and a vault unlocked for a lease still waiting"),
    stable("onboarding_flow", "The rebuilt setup guide: five screens over one capsule, in place of the tour and its sample workspace"),
    // The hub refuses both commands where this is unsaid, and the app asks
    // for neither.
    stable("local_signin_adopt", "Use existing sign-in on a machine, in an integration's setup"),
    // The hub catches nothing where this is unsaid: no machine is sent a
    // listener, and every address is pasted as before.
    stable("oauth_loopback_capture", "Automatic local OAuth loopback callback capture across Desktop, Web/Node, Mobile, and pill.link"),
    // The hub acts on it by itself: only where it is said does it ask its
    // machines for the folders besides a harness's own
    // (`wire::LookAround::more_sessions`).
    redpill("onboarding_memory_import", "Past sessions imported to Memory from the setup guide, those in a harness's other folders and other apps' too"),
    // Whole, but with no e-signature integration to connect: DocuSign's was
    // taken out. Read through `deliverables.signature_status`
    // ([`crate::reads::SIGNATURE_STATUS_READ`]).
    hidden("deliverable_signature_status", "DocuSign signature status pill and popover on Deliverables (NI-W6)"),
    // A step of `onboarding_flow`, so drawn only where that is said too. The
    // node says and asks for the same permissions whatever is said here.
    hidden("onboarding_permissions", "The setup guide's Permissions step, on the Mac Pill runs on"),
    // The way in alone: leaving another device, or choosing again, is the
    // desktop shell's and asks nothing of a hub.
    hidden("onboarding_join", "Connecting this computer to another device's Pill, from the setup guide and Settings"),
    // The app alone: a new thread's first message, written and not sent.
    stable("settings_search_ask_agent", "A search of Settings handed to an agent, in a new thread not sent until Start"),
    // The app's alone: nothing is asked of the hub for either.
    redpill("deliverable_image_compare_slider", "Two revisions of a picture compared under one divider"),
    stable("deliverable_thread_stepper", "A thread's files stepped through, one after another, while one is Expanded"),
    // The app's alone: it reads the archive's own bytes by the ways it reads
    // any file's. Unsaid, a zip or a tar is a file with no preview.
    stable("deliverable_archive_browser", "A zip or tar opened in place: its files listed, filtered, previewed and downloaded one by one"),
    // The hub takes and keeps `member.set_ui_prefs`'s `appearance` whatever is
    // said here; the app sends it, and a thread's tool names it, only where
    // this is said (`ui_prefs::APPEARANCE_FEATURE`).
    stable("appearance_customization", "Appearance, typography & custom theme settings synced across devices"),
    // The hub takes them whatever is said here (`ask.withdraw`'s
    // `note_files`, `note_refs`); one from before drops them unsaid, so the
    // app offers no way to attach one where this is unsaid.
    stable("ask_dismiss_attachments", "Files and references on the note an ask is dismissed with"),
    // The record takes the schedule, the downloads ahead of time and the
    // `updates` notification choices whatever is said here; a hub from
    // before them refuses each, so the app draws and sends them only where
    // this is said.
    stable("update_controls_v2", "Update notifications (in-app and push), scheduled auto-updates, and updates downloaded in the background"),
    // The hub keeps `in_app` and `push` whatever is said here (it says that
    // it can as `notifications::NOTIFICATION_CHANNELS_FEATURE`). Unsaid, it
    // weighs neither (`pill-hub`'s `notifications::FEATURE`), and the app
    // draws one list of switches for both ways and sends neither.
    redpill("notification_channels", "Separate In-app and Push notification toggles globally and per device"),
    stable("roles_ux_v2", "A project's Roles redesigned: a tighter list, and a page for each role with what it is doing now"),
    // The desktop app adds itself whatever is said here, when asked: unsaid,
    // nothing in the app asks it to.
    stable("linux_appimage_integration", "Add to Applications, for Pill's AppImage on Linux: a prompt on Home, and a section of Settings"),
    // The hub answers everything it reads whatever is said here: unsaid, the
    // app keeps to the list, and opens no file to draw it.
    stable("deliverables_library_v2", "The Deliverables Library as a grid, each file shown by what is in it, and the choice of grid or list"),
    // The choice is the member's own (`ui_prefs.answers_only`), which the
    // hub takes whatever is said here: unsaid, the app neither offers it,
    // reads it nor folds a thing.
    stable("discussions_answers_only", "Answers only: a thread's finished replies with their work folded to one line"),
    // The hub and its agents' tools read and write a Word file's tracked
    // changes and margin comments whatever is said here: unsaid, the app
    // draws neither on the page, and says both are kept as they are.
    stable("docx_track_changes_ui", "A Word file's tracked changes and margin comments, reviewed in the app"),
    // The record takes a View's badge and its own icon whatever is said here,
    // its standard icon kept beside them; a hub from before them reads neither,
    // so the app draws and sends them only where this is said, and agents are
    // offered them only there (`tools::Catalog::without_view_badges`).
    stable("sidebar_view_badges", "Views: status badges on the sidebar, icons that lead their rows, and brand, picture and SVG icons"),
    // The hub acts on it by itself, and the app draws nothing of it: unsaid, a
    // call of Web Browser's from another machine or a sandbox is held as any
    // other is, where no browser starts. A machine says whether it can hold one
    // (`integrations_exec::INTEGRATION_REMOTE_BROWSER_FEATURE`) whatever is
    // said here.
    stable("integration_remote_browser_calls", "Web Browser for threads on other machines and in sandboxes, in a browser held on the machine that keeps it"),
    // The hub keeps when each device was last seen, and tells its screens
    // which are connected, whatever is said here. Unsaid, the app reads
    // neither: a hub from before them never takes back a `connected` an app
    // still holds from a newer one, nor moves a time on.
    stable("device_last_active", "Live Active now and Last active timestamps in Settings > Devices and Notifications"),
    stable("cross_project_settings_propose", "Bundled settings proposals spanning multiple projects and workspace settings (up to 32 changes) with grouped review and one-click approval"),
    // The hub takes and keeps `member.set_ui_prefs`'s `locale` whatever is
    // said here; the app offers it, and speaks anything but English, and a
    // thread's tool names it, only where this is said
    // (`ui_prefs::I18N_CHINESE_FEATURE`). `/pill.json` says it too, so a
    // screen not paired yet speaks its device's language (`front::HubIds`).
    stable("i18n_chinese", "Chinese localization (zh-CN & zh-TW) and multi-language UI foundation"),
    // The hub takes a reference to one whatever is said here
    // (`client::VIEW_REF_FEATURE`); one from before refuses the message, so
    // the app offers a View only where both are said.
    stable("view_references", "A View cited with @, attached, or dragged from the sidebar into a message, and its chip and card"),
    // The app draws cards in their second design, and agents are offered the
    // `blocks` template (`cards::CardTemplate::Blocks`), only where this is
    // said. A `blocks` card made while it was is kept, and read, as any other.
    hidden("cards_ux_v2", "Cards drawn in their second design, and cards an agent composes of blocks"),
    // A failed turn says it either way. Unsaid, the hub keeps and tells no
    // address, and the app offers no card over the composer and no button to
    // verify with. Said, the address is told to the workspace's owner alone.
    stable("antigravity_verification", "Antigravity's account verification: a card over the composer to verify, reconnect and retry"),
    // The app draws a View of either kit whatever is said here, and the
    // record keeps the kit each needs. Unsaid, the hub publishes no View that
    // needs kit 3, and its guide and its lint are kit 2's
    // (`sidebar_pages::SidebarPages::with_kit`).
    stable("views_kit_3", "Views: the workbench kit, its colours and icons, and the Workbench shape"),
    // The app opens the page, once the person has pressed for it and said
    // yes to the site; the hub keeps who publishes a View
    // (`SidebarPage::author`) whatever is said here. Unsaid, the app refuses
    // `pill.open` an address, and the guide has a View copy it.
    hidden("view_open_links", "Views: a web page opened from a press, asked about the first time for each site"),
    // The hub waits for it too (`sidebar_pages::VIEW_CUSTOMIZE_FEATURE`):
    // unsaid, it changes no View's settings, whoever asks, `sidebar_page.read`
    // and the guide say nothing of them, and no agent is offered the tool. A
    // View's `pill-customize` block is held to its lint rule either way.
    hidden("view_customize", "Views: settings of a View's own, changed with no new version, and Customize in its bar"),
    // The app's alone: nothing new is asked of the hub. The rest of the redesign
    // (the answers at an ask's head, its figures and money first, one foot to
    // answer in) is drawn whatever is said here. Unsaid, files stand under each
    // other, a card in a thread asks every question whole and leaves once it is
    // answered, and a notice is answered through Comment.
    stable("asks_notices_ux_v2", "Asks and notices: files in tabs, beside the decision once expanded, short cards and receipts in threads, and a reply line on every notice"),
    // The line is measured and paced for a slow link whatever is said here:
    // unsaid, the app has no control of it, holds no picture back, and keeps
    // the line on `auto`.
    hidden("low_bandwidth_mode", "Low-bandwidth mode: its choice in Connections, its word beside Health, and pictures held until asked for"),
    // The hub and its agents' tools wait for it too (`WayIn::offers_feature`):
    // one that does not say it names the kind in no tool, and raises none
    // (`vault::VAULT_CARD_SAVE_FEATURE`).
    stable("vault_card_save", "A vaulted card saved on file with a merchant, on an approval of its own"),
    // Its tools and its takeover are the hub's, and offered only where this is
    // said, as is what the app draws of them: a screen in its thread, watched
    // and taken over, and Windows, allowed in Settings. Unsaid, a session's row
    // draws nothing.
    redpill("sandbox_screens", "A cloud sandbox's screen, Linux, Windows, macOS or Android: driven by an agent, watched live and taken over"),
    // The hub tells where the desktop app's update stands, and takes
    // `fleet.desktop_restart`, `fleet.desktop_update` and
    // `fleet.desktop_cancel_restart`, whatever is said here; a hub from before them
    // does neither, so there the app says only that the update is the desktop
    // app's.
    stable("desktop_update_control", "The desktop app's own update on every screen: how it stands, and taking it or restarting into it from another device"),
    // Unsaid, a browser goes on keeping its token as it did, and a hub takes
    // tokens from every device whatever is said here.
    hidden("web_token_hardening", "A browser's sign-in kept in an HttpOnly cookie or a key that never leaves it, not as a token a page can read"),
    // The record takes and keeps a provider's routing, and the scheduler holds
    // to it, whatever is said here; a hub from before it drops the fields
    // unsaid, so the app draws and sends them only where this is said.
    stable("sandbox_provider_pinned_only", "Pinned-only routing mode with optional auto-expiry timer for heavy-job sandbox providers"),
    // Unsaid, an action's line and what it opens to read as they did; its
    // entry's `row_hint` is sent and kept either way.
    hidden("native_action_ui", "An action's line with what it was about and how much came back, opened to a view in the shape of its answer"),
    // The app's alone: the page reads what the sidebar's list did, and puts
    // it in order with the same `outcome.reorder`. Unsaid, the sidebar lists
    // the outcomes and a project's Overview is as it was.
    redpill("project_overview_v2", "A project's Overview redesigned: what waits and works now in one band, and every outcome in priority order, put in order there"),
    // Its tools, a thread's commands and the hub's own speaking wait on it
    // while its page in Settings (TTS-3) is made: unsaid, no thread is offered
    // or may send one, the hub speaks nothing, and replies are read aloud in
    // the device's own voice as before.
    hidden("hub_tts", "Hub-served Read aloud: local downloadable voice models and cloud TTS APIs"),
    // Drawn only where the machine says it takes one too
    // (`ComputerUseStatus::takeover_supported`). Unsaid, computer use's preview
    // is watched and stopped as it was.
    redpill("cua_takeover", "Computer use taken over: the agent held back while a person drives its desktop from any device, then handed back"),
    // The hub takes `vault.item_retake`. Unsaid, a login that can't be read is
    // only said to be one, as before.
    hidden("vault_item_retake", "One synced login that can't be read, taken again from its password manager with the access it has"),
    // The app's page alone. Its read (`node.telemetry`) is answered whatever
    // this says; unsaid, a machine's page has no row that leads to it. Never
    // the wire feature's own id (`machine_telemetry`,
    // [`crate::wire::MACHINE_TELEMETRY_FEATURE`]), which a machine says.
    redpill("machine_resource_usage", "A machine's live usage on a page of its own: memory and power by app, and its processor, graphics, disk, network and battery"),
];

/// The features a hub says, and what it was told that names none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedFeatures {
    /// `feat:<id>`, each once, in the table's order.
    pub tokens: Vec<String>,
    /// The words of the override that name no feature, as given (trimmed,
    /// in lower case), each once. Never said to a client.
    pub unknown: Vec<String>,
}

/// The features a hub on `channel` says. `override_raw`
/// (`PILL_HUB_FEATURES`, or `PILL_FEATURES`) is words between commas, taken left to right over what the track offers:
///
/// - `all` or `*`: every feature in the table.
/// - `redpill`: what Redpill offers, on top of what is on already.
/// - `stable`: what Stable offers, and nothing else.
/// - `none`: nothing.
/// - `<id>` or `feat:<id>`: that one on; with a `-` before it, off.
///
/// A word that is none of these is `unknown`, and changes nothing.
pub fn resolve_features(channel: ReleaseChannel, override_raw: Option<&str>) -> ResolvedFeatures {
    resolve_in(PRODUCT_FEATURES, channel, override_raw)
}

/// [`resolve_features`] over any table, so its tests see every stage
/// whatever the real table's features have reached.
fn resolve_in(table: &[ProductFeature], channel: ReleaseChannel, override_raw: Option<&str>) -> ResolvedFeatures {
    let mut on: Vec<bool> = table.iter().map(|feature| channel.offers(feature.stage)).collect();
    let mut unknown: Vec<String> = Vec::new();
    for word in override_raw.unwrap_or_default().split(',') {
        let word = word.trim().to_ascii_lowercase();
        match word.as_str() {
            "" => {}
            "all" | "*" => on.fill(true),
            "none" => on.fill(false),
            "stable" => {
                for (on, feature) in on.iter_mut().zip(table) {
                    *on = ReleaseChannel::Stable.offers(feature.stage);
                }
            }
            "redpill" => {
                for (on, feature) in on.iter_mut().zip(table) {
                    *on |= ReleaseChannel::Redpill.offers(feature.stage);
                }
            }
            named => {
                let (id, wanted) = match named.strip_prefix('-') {
                    Some(id) => (id, false),
                    None => (named, true),
                };
                let id = id.strip_prefix(FEATURE_PREFIX).unwrap_or(id);
                match table.iter().position(|feature| feature.id == id) {
                    Some(at) => on[at] = wanted,
                    None if unknown.contains(&word) => {}
                    None => unknown.push(word),
                }
            }
        }
    }
    let tokens = table.iter().zip(on).filter(|(_, on)| *on).map(|(feature, _)| format!("{FEATURE_PREFIX}{}", feature.id)).collect();
    ResolvedFeatures { tokens, unknown }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ReleaseChannel::{Redpill, Stable};

    /// One feature at each stage, for what the real table may not hold.
    const STAGES: &[ProductFeature] = &[
        ProductFeature { id: "unfinished", stage: FeatureStage::Hidden, summary: "" },
        ProductFeature { id: "soaking", stage: FeatureStage::Redpill, summary: "" },
        ProductFeature { id: "shipped", stage: FeatureStage::Stable, summary: "" },
    ];

    fn said(channel: ReleaseChannel, told: &str) -> Vec<String> {
        let got = resolve_in(STAGES, channel, Some(told));
        assert_eq!(got.unknown, Vec::<String>::new(), "{told:?}");
        got.tokens
    }

    #[test]
    fn every_id_is_plain_said_once_and_no_feature_of_the_frames() {
        for (at, feature) in PRODUCT_FEATURES.iter().enumerate() {
            let id = feature.id;
            assert!(id.starts_with(|c: char| c.is_ascii_lowercase()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "{id}");
            assert!(!["all", "none", "stable", "redpill"].contains(&id), "{id} is a word of the override");
            assert!(!feature.summary.is_empty(), "{id} says what it is");
            assert!(PRODUCT_FEATURES[..at].iter().all(|other| other.id != id), "{id} is in the table twice");
            assert!(!crate::client::CLIENT_FEATURES.contains(&id), "{id} is a feature of the frames");
        }
        assert!(crate::client::CLIENT_FEATURES.iter().all(|wire| !wire.starts_with(FEATURE_PREFIX)), "the prefix is the product features' alone");
    }

    #[test]
    fn a_redpill_build_is_told_by_its_version_alone() {
        for redpill in ["0.1.1-redpill.1", "0.1.1-redpill.45", "v0.1.1-redpill.46+abc123", " 1.7.0-redpill.10 "] {
            assert!(is_redpill_version(redpill), "{redpill:?}");
        }
        for not in [
            "", "0.1.1", "0.1.1+abc123", "1.0.0", "0.1.0-0123456789ab", "0.1.1-redpill", "0.1.1-redpill.0", "0.1.1-redpill.01", "0.1.1-redpill.x",
            "0.1.1-redpill.1.2", "0.1.1-Redpill.1", "0.1.1-rc.1", "0.1.1+redpill.1", "0.1.1-redpill.99999999999999999999", "redpill.1", "nonsense",
        ] {
            assert!(!is_redpill_version(not), "{not:?}");
        }
    }

    #[test]
    fn a_hub_is_on_redpill_by_its_version_or_by_being_told() {
        assert_eq!(ReleaseChannel::for_hub("0.1.1-redpill.46+abc123", false), Redpill);
        assert_eq!(ReleaseChannel::for_hub("0.1.1+abc123", true), Redpill);
        assert_eq!(ReleaseChannel::for_hub("0.1.1+abc123", false), Stable);
        assert_eq!(ReleaseChannel::for_hub("0.1.0-0123456789ab", false), Stable);
        assert_eq!(ReleaseChannel::for_hub("nonsense", false), Stable);
    }

    #[test]
    fn a_track_offers_its_own_stages_and_never_a_hidden_one() {
        for told in [None, Some(""), Some(" , ,")] {
            assert_eq!(resolve_in(STAGES, Stable, told).tokens, ["feat:shipped"], "{told:?}");
            assert_eq!(resolve_in(STAGES, Redpill, told).tokens, ["feat:soaking", "feat:shipped"], "{told:?}");
        }
        for channel in [Stable, Redpill] {
            let got = resolve_features(channel, None);
            assert!(got.unknown.is_empty());
            for feature in PRODUCT_FEATURES.iter().filter(|feature| feature.stage == FeatureStage::Hidden) {
                assert!(!got.tokens.contains(&format!("{FEATURE_PREFIX}{}", feature.id)), "{} on {channel:?}", feature.id);
            }
        }
    }

    #[test]
    fn the_override_is_read_left_to_right() {
        assert_eq!(said(Stable, "unfinished"), ["feat:unfinished", "feat:shipped"]);
        assert_eq!(said(Stable, " FEAT:Unfinished , unfinished"), ["feat:unfinished", "feat:shipped"], "either way, any case, said once");
        assert_eq!(said(Redpill, "-soaking"), ["feat:shipped"]);
        assert_eq!(said(Redpill, "-feat:shipped"), ["feat:soaking"]);
        assert_eq!(said(Stable, "all"), ["feat:unfinished", "feat:soaking", "feat:shipped"]);
        assert_eq!(said(Stable, "*,-soaking"), ["feat:unfinished", "feat:shipped"]);
        assert_eq!(said(Stable, "-soaking,all"), ["feat:unfinished", "feat:soaking", "feat:shipped"], "the later word wins");
        assert_eq!(said(Redpill, "none"), Vec::<String>::new());
        assert_eq!(said(Redpill, "none,unfinished"), ["feat:unfinished"]);
        assert_eq!(said(Redpill, "unfinished,stable"), ["feat:shipped"], "stable clears what was on");
        assert_eq!(said(Stable, "unfinished,redpill"), ["feat:unfinished", "feat:soaking", "feat:shipped"], "redpill adds");
        assert_eq!(said(Stable, "none,redpill"), ["feat:soaking", "feat:shipped"]);
    }

    #[test]
    fn a_word_that_names_no_feature_is_told_apart_and_never_said() {
        let got = resolve_in(STAGES, Stable, Some("Nope,-gone,feat:lost,nope,-,feat:,unfinished"));
        assert_eq!(got.tokens, ["feat:unfinished", "feat:shipped"]);
        assert_eq!(got.unknown, ["nope", "-gone", "feat:lost", "-", "feat:"]);
        // A feature of the frames is none of the product's.
        assert_eq!(resolve_features(Stable, Some("app_version")).unknown, ["app_version"]);
    }

    #[test]
    fn the_real_table_is_said_whole_when_told_to() {
        let all: Vec<String> = PRODUCT_FEATURES.iter().map(|feature| format!("{FEATURE_PREFIX}{}", feature.id)).collect();
        assert_eq!(resolve_features(Stable, Some("all")).tokens, all);
    }

    /// Lived with on Redpill and approved: a public build offers each as a
    /// Redpill one does, and `-<id>` turns off that one and no other.
    #[test]
    fn what_has_graduated_is_offered_by_every_build_and_each_is_turned_off_by_name() {
        for id in [
            "inbox_history", "background_compaction", "view_data_contracts", "capsules", "sent_folder_machines", "macos_native_permissions", "telegram_in_app_login",
            "media_renders", "folder_access_policy", "deliverables_full_list", "vault_lease", "git_forges_pr_card", "composer_superpowers", "onboarding_flow",
            "sandbox_capacity_limits", "views_ux_v2", crate::vault::VAULT_PASSWORD_FEATURE.trim_start_matches(FEATURE_PREFIX), "integration_dev_clis_native_login",
            crate::integration_subscriptions::INTEGRATION_SUBSCRIPTIONS_FEATURE, "routines_ux_v2", "settings_search_ask_agent", "deliverable_thread_stepper",
            "ask_dismiss_attachments", "update_controls_v2", "roles_ux_v2", "docx_track_changes_ui", "inbox_row_chooser", "composer_ux_v2",
            "deliverables_library_v2", "sent_paste_chips", "agent_vault_writes", crate::integrations_exec::LOCAL_SIGNIN_ADOPT_PRODUCT_FEATURE,
            crate::reads::MODELS_SEARCH_FEATURE,
            crate::ui_prefs::APPEARANCE_FEATURE, "token_efficiency_settings_ui", "discussions_answers_only", "vault_sync_ui", "disk_retention_ui",
            "integration_vdirsyncer", "integration_profile_import", "deliverable_archive_browser", "oauth_loopback_capture",
            crate::command::CROSS_PROJECT_SETTINGS_FEATURE, crate::composer::SYNCED_SNIPPETS_FEATURE, crate::composer::SYNCED_DRAFTS_FEATURE,
            crate::spotlight::SPOTLIGHT_UI_FEATURE, "linux_appimage_integration", "sidebar_view_badges",
            "outward_email_cal_drafts", "vault_login_anywhere", crate::wire::INTEGRATION_MCP_TRIGGERS_FEATURE, crate::integrations_exec::REMOTE_BROWSER_PRODUCT_FEATURE,
            "asks_notices_ux_v2", "terminal", "antigravity_verification", "device_last_active", "view_references",
            crate::vault::VAULT_CARD_SAVE_FEATURE, "multimodal_input_controls", "vault_ask_replace_unlock", "views_kit_3",
            crate::ui_prefs::I18N_CHINESE_FEATURE, "sandbox_provider_pinned_only",
        ] {
            let token = format!("{FEATURE_PREFIX}{id}");
            for version in ["0.1.1", "1.0.0", "0.1.0-0123456789ab", "0.1.1-redpill.49"] {
                let channel = ReleaseChannel::for_hub(version, false);
                let offered = resolve_features(channel, None).tokens;
                assert!(offered.contains(&token), "{id} on {version}");
                let rest: Vec<String> = offered.into_iter().filter(|said| *said != token).collect();
                for off in [format!("-{id}"), format!("-{token}")] {
                    let told = resolve_features(channel, Some(&off));
                    assert_eq!((told.tokens, told.unknown), (rest.clone(), vec![]), "{off} on {version}");
                }
            }
        }
    }

    /// A sandbox's screen, until it has been lived with on Redpill: a public
    /// build offers neither its tools nor what the app draws of it.
    #[test]
    fn a_sandboxs_screen_is_offered_by_a_redpill_build_and_no_public_one() {
        let id = crate::sandbox_jobs::SANDBOX_SCREENS_FEATURE;
        assert_eq!(PRODUCT_FEATURES.iter().find(|feature| feature.id == id).map(|feature| feature.stage), Some(FeatureStage::Redpill));
        let token = format!("{FEATURE_PREFIX}{id}");
        let offers = |version: &str, told: Option<&str>| resolve_features(ReleaseChannel::for_hub(version, false), told).tokens.contains(&token);
        assert!(offers("1.0.3-redpill.1", None) && !offers("1.0.3-redpill.1", Some("-sandbox_screens")));
        for public in ["1.0.3", "1.0.0", "0.1.0-0123456789ab"] {
            assert!(!offers(public, None) && offers(public, Some(id)), "{public}");
        }
    }

    /// Past sessions offered in the setup guide, until that has been lived with
    /// on Redpill: a public build neither offers them nor has its machines look
    /// in the folders besides a harness's own.
    #[test]
    fn onboarding_memory_import_is_offered_on_redpill_and_not_stable() {
        let id = "onboarding_memory_import";
        assert_eq!(PRODUCT_FEATURES.iter().find(|feature| feature.id == id).map(|feature| feature.stage), Some(FeatureStage::Redpill));
        let token = format!("{FEATURE_PREFIX}{id}");
        let offers = |version: &str, told: Option<&str>| resolve_features(ReleaseChannel::for_hub(version, false), told).tokens.contains(&token);
        assert!(offers("1.0.4-redpill.1", None) && !offers("1.0.4-redpill.1", Some("-onboarding_memory_import")));
        for public in ["1.0.4", "1.0.0", "0.1.0-0123456789ab"] {
            assert!(!offers(public, None) && !offers(public, Some("onboarding_flow")) && offers(public, Some(id)), "{public}");
        }
    }

    /// The slider is lived with on Redpill first: a public build says it only
    /// when told to by its own name, never by the stepper's, which every build
    /// says.
    #[test]
    fn a_deliverables_slider_is_offered_by_a_redpill_build_and_no_public_one() {
        const SLIDER: &str = "deliverable_image_compare_slider";
        const STEPPER: &str = "deliverable_thread_stepper";
        let stage = |id: &str| PRODUCT_FEATURES.iter().find(|feature| feature.id == id).map(|feature| feature.stage);
        assert_eq!((stage(SLIDER), stage(STEPPER)), (Some(FeatureStage::Redpill), Some(FeatureStage::Stable)));
        let offers = |version: &str, told: Option<&str>, id: &str| resolve_features(ReleaseChannel::for_hub(version, false), told).tokens.contains(&format!("{FEATURE_PREFIX}{id}"));
        assert!(offers("1.0.1-redpill.1", None, SLIDER) && !offers("1.0.1-redpill.1", Some("-deliverable_image_compare_slider"), SLIDER));
        assert!(!offers("1.0.0", None, SLIDER) && offers("1.0.0", Some(SLIDER), SLIDER) && !offers("1.0.0", Some(STEPPER), SLIDER));
        for version in ["1.0.0", "1.0.1-redpill.1"] {
            assert!(offers(version, None, STEPPER) && offers(version, Some("-deliverable_image_compare_slider"), STEPPER), "{version}");
            assert!(!offers(version, Some("-deliverable_thread_stepper"), STEPPER), "{version}");
        }
    }

    /// Password manager sync is on every build; Dashlane, still hidden, comes
    /// with it on none, whatever is said of the sync itself.
    #[test]
    fn vault_sync_ui_is_offered_by_every_build_and_never_brings_dashlane() {
        let stage = |id: &str| PRODUCT_FEATURES.iter().find(|feature| feature.id == id).map(|feature| feature.stage);
        assert_eq!((stage("vault_sync_ui"), stage("vault_sync_dashlane")), (Some(FeatureStage::Stable), Some(FeatureStage::Hidden)));
        let offers = |version: &str, told: Option<&str>, id: &str| resolve_features(ReleaseChannel::for_hub(version, false), told).tokens.contains(&format!("{FEATURE_PREFIX}{id}"));
        for version in ["0.1.1-redpill.1", "1.0.1-redpill.6", "0.1.1", "1.0.0", "1.0.3", "0.1.0-0123456789ab"] {
            assert!(offers(version, None, "vault_sync_ui") && !offers(version, Some("-vault_sync_ui"), "vault_sync_ui"), "{version}");
            for told in [None, Some("vault_sync_ui"), Some("redpill"), Some("stable")] {
                assert!(!offers(version, told, "vault_sync_dashlane"), "{version}, told {told:?}");
            }
        }
    }

    /// Hidden until it has been run against a live Dashlane account: no
    /// build says it unless told to by name, password manager sync on or not.
    #[test]
    fn dashlane_sync_is_hidden_on_every_track() {
        let at = |id: &str| PRODUCT_FEATURES.iter().position(|feature| feature.id == id).expect("in the table");
        assert_eq!(PRODUCT_FEATURES[at("vault_sync_dashlane")].stage, FeatureStage::Hidden);
        assert_eq!(at("vault_sync_dashlane"), at("vault_sync_ui") + 1);
        for channel in [Stable, Redpill] {
            let says = |told| resolve_features(channel, told).tokens.iter().any(|said| said == "feat:vault_sync_dashlane");
            assert!(!says(None) && !says(Some("redpill")) && !says(Some("vault_sync_ui")), "{channel:?}");
            assert!(says(Some("vault_sync_ui,vault_sync_dashlane")), "{channel:?}");
        }
    }

    /// Lived with on Redpill and approved: every build offers kit 3, told its
    /// track or nothing, and one told to leave it out by name does not.
    #[test]
    fn views_kit_3_is_offered_by_every_build_and_turned_off_by_name() {
        const ID: &str = "views_kit_3";
        assert_eq!(PRODUCT_FEATURES.iter().find(|feature| feature.id == ID).map(|feature| feature.stage), Some(FeatureStage::Stable));
        let offers = |version: &str, told: Option<&str>| resolve_features(ReleaseChannel::for_hub(version, false), told).tokens.contains(&format!("{FEATURE_PREFIX}{ID}"));
        for version in ["0.1.1", "1.0.4", "0.1.0-0123456789ab", "1.0.4-redpill.7"] {
            assert!(offers(version, None) && offers(version, Some("stable")) && offers(version, Some("redpill")), "{version}");
            assert!(!offers(version, Some(&format!("-{ID}"))) && !offers(version, Some(&format!("stable,-{ID}"))), "{version}, told not to");
        }
    }

    /// An address is a way out of a View's sandbox: on neither track until the
    /// owner has seen it, and only where a hub is told to by name, never by
    /// the kit's.
    #[test]
    fn view_open_links_is_a_hidden_feature_on_every_track_until_named() {
        let at = PRODUCT_FEATURES.iter().find(|feature| feature.id == "view_open_links").expect("in the table");
        assert_eq!(at.stage, FeatureStage::Hidden);
        let says = |channel, told| resolve_features(channel, told).tokens.iter().any(|said| said == "feat:view_open_links");
        for channel in [Stable, Redpill] {
            assert!(!says(channel, None) && !says(channel, Some("redpill")) && !says(channel, Some("stable")) && !says(channel, Some("views_kit_3")), "{channel:?}");
            assert!(says(channel, Some("view_open_links")) && !says(channel, Some("all,-view_open_links")), "{channel:?}");
        }
    }

    /// Merged ahead of its panel: on neither track until that is whole and
    /// the owner has seen it, and only where a hub is told to by name.
    #[test]
    fn view_customize_is_a_hidden_feature_on_every_track_until_named() {
        let at = PRODUCT_FEATURES.iter().find(|feature| feature.id == "view_customize").expect("in the table");
        assert_eq!(at.stage, FeatureStage::Hidden);
        let says = |channel, told| resolve_features(channel, told).tokens.iter().any(|said| said == "feat:view_customize");
        for channel in [Stable, Redpill] {
            assert!(!says(channel, None) && !says(channel, Some("redpill")) && !says(channel, Some("stable")) && !says(channel, Some("views_kit_3")), "{channel:?}");
            assert!(says(channel, Some("view_customize")) && !says(channel, Some("all,-view_customize")), "{channel:?}");
        }
    }

    /// Merged ahead of its screens, and apart from the update of an unedited
    /// View, which may graduate by itself.
    #[test]
    fn stock_view_edits_is_a_hidden_feature_on_every_track_until_named() {
        assert_eq!(PRODUCT_FEATURES.iter().find(|feature| feature.id == "stock_view_edits").map(|feature| feature.stage), Some(FeatureStage::Hidden));
        let says = |channel, told| resolve_features(channel, told).tokens.iter().any(|said| said == "feat:stock_view_edits");
        for channel in [Stable, Redpill] {
            assert!(!says(channel, None) && !says(channel, Some("redpill")) && !says(channel, Some("stable")) && !says(channel, Some("stock_view_updates")), "{channel:?}");
            assert!(says(channel, Some("stock_view_edits")) && !says(channel, Some("all,-stock_view_edits")), "{channel:?}");
        }
    }

    #[test]
    fn pill_link_cards_are_said_on_redpill_and_never_on_stable_unless_told() {
        let cards = |channel, told| resolve_features(channel, told).tokens.iter().any(|token| token == "feat:pill_link_cards");
        assert!(cards(Redpill, None));
        assert!(!cards(Stable, None));
        assert!(cards(Stable, Some("pill_link_cards")));
        assert!(!cards(Redpill, Some("-pill_link_cards")));
    }

    /// Unfinished: no build of its own accord has the app hold a picture
    /// back, and one told to by name does.
    #[test]
    fn low_bandwidth_mode_is_offered_only_where_told() {
        let id = "low_bandwidth_mode";
        assert_eq!(PRODUCT_FEATURES.iter().find(|feature| feature.id == id).map(|feature| feature.stage), Some(FeatureStage::Hidden));
        for channel in [Stable, Redpill] {
            let says = |told: Option<&str>| resolve_features(channel, told).tokens.contains(&format!("{FEATURE_PREFIX}{id}"));
            assert!(!says(None) && says(Some(id)), "{channel:?}");
        }
    }

    /// Hidden until its visual sign-off: no build draws a native action
    /// drawer of its own accord, and one told to by name does.
    #[test]
    fn native_action_ui_is_offered_only_where_told() {
        let id = "native_action_ui";
        assert_eq!(PRODUCT_FEATURES.iter().find(|feature| feature.id == id).map(|feature| feature.stage), Some(FeatureStage::Hidden));
        for channel in [Stable, Redpill] {
            let says = |told: Option<&str>| resolve_features(channel, told).tokens.contains(&format!("{FEATURE_PREFIX}{id}"));
            assert!(!says(None) && says(Some(id)), "{channel:?}");
        }
    }

    /// Hidden until the hub speaks and Settings has its page: no build offers
    /// it of its own accord, and one told to by name does.
    #[test]
    fn hub_tts_is_offered_only_where_told() {
        let id = "hub_tts";
        assert_eq!(PRODUCT_FEATURES.iter().find(|feature| feature.id == id).map(|feature| feature.stage), Some(FeatureStage::Hidden));
        for channel in [Stable, Redpill] {
            let says = |told: Option<&str>| resolve_features(channel, told).tokens.contains(&format!("{FEATURE_PREFIX}{id}"));
            assert!(!says(None) && says(Some(id)), "{channel:?}");
        }
    }

    /// Hidden until the owner has signed its screens off.
    #[test]
    fn vault_item_retake_is_offered_only_where_told() {
        let id = "vault_item_retake";
        assert_eq!(PRODUCT_FEATURES.iter().find(|feature| feature.id == id).map(|feature| feature.stage), Some(FeatureStage::Hidden));
        for channel in [Stable, Redpill] {
            let says = |told: Option<&str>| resolve_features(channel, told).tokens.contains(&format!("{FEATURE_PREFIX}{id}"));
            assert!(!says(None) && says(Some(id)), "{channel:?}");
        }
    }

    #[test]
    fn a_stage_is_written_in_snake_case() {
        assert_eq!(serde_json::to_value([FeatureStage::Hidden, FeatureStage::Redpill, FeatureStage::Stable]).unwrap(), serde_json::json!(["hidden", "redpill", "stable"]));
    }
}
