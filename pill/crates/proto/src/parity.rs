//! 100% MCP tool parity's permanent ratchet (TP-4,
//! `architecture/mcp-tool-parity` §1.3 and §2): every way a member's app
//! reaches the hub is an agent's MCP tool too, or is named, with why, in
//! the one audited physical and security kernel
//! ([`PHYSICAL_OR_SECURITY_ONLY`]).
//!
//! Six surfaces are held, each so that a new member can never slip by:
//!
//! - a [`crate::Command`] the hub does not send itself (`Caller::Hub`): a
//!   thread's tool ([`crate::offered_to_threads`]), sent through a hub tool
//!   of its own ([`crate::SENT_THROUGH_HUB_TOOLS`]), or in the kernel. The
//!   kernel's commands are exactly [`crate::HUMAN_ONLY_COMMANDS`];
//! - a read ([`crate::reads::reads`]): a tool, unless in
//!   [`crate::reads::MEMBER_ONLY_READS`]; an app's own read
//!   ([`crate::reads::APP_ONLY_READS`]) is in the kernel;
//! - a command the hub keeps off the record
//!   ([`crate::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS`]): in
//!   [`UNRECORDED_REACH`];
//! - a [`crate::client::Wanted`] frame: in [`WANTED_REACH`], by the tag
//!   [`crate::client::Wanted::tag`] says (an exhaustive `match`, so a new
//!   variant does not compile until it is placed);
//! - a [`crate::RowKind`]: in [`ROW_KIND_REACH`] (`RowKind::ALL`, made by
//!   the same macro as the enum);
//! - a [`crate::client::ClientFrame`] a member's screen sends: in
//!   [`CLIENT_FRAME_REACH`], by the tag [`ClientFrame::tag`] says (an
//!   exhaustive `match` too, held in the order `client.rs` declares).
//!
//! `pill-proto`'s tests hold the lists whole and in step with the enums;
//! `pill-hub`'s (`tools::tests::every_parity_reach_names_a_tool_a_thread_reaches`)
//! hold every tool named here to a tool the hub offers and some thread
//! reaches.

use crate::client::{ClientFrame, Wanted};
use crate::reads::RowCollection;
use crate::RowKind;

/// Which way into the hub a kernel entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    /// A record command ([`crate::COMMAND_NAMES`]).
    Command,
    /// A command the hub keeps off the record
    /// ([`crate::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS`]).
    Unrecorded,
    /// A read by its name ([`crate::reads::reads`], or an app's own).
    Read,
    /// A `Wanted` frame, by its tag ([`Wanted::tag`]).
    Wanted,
    /// A kind of row ([`RowKind::as_str`]).
    RowKind,
    /// A frame a member's screen sends, by its tag ([`ClientFrame::tag`]).
    ClientFrame,
}

/// Why a kernel entry is no agent's tool: the five classes of
/// `architecture/mcp-tool-parity` §2, and no other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KernelClass {
    /// A secret's raw value, pasted or returned (§2.1): agents name a kept
    /// secret (`secret_ref`) or raise a secret-input ask instead.
    RawSecret,
    /// What an agent doing it would forge the member's own say or hand
    /// over the root of trust (§2.2).
    AntiSelfForgery,
    /// Retired into another surface (§2.3): Integrations manages it.
    RetiredAlias,
    /// The member's browser or client's own transport or telemetry (§2.4).
    ClientTransport,
    /// The app's alias of what an agent already does with a tool of its
    /// own (§2.5), named in [`KernelEntry::covered_by`].
    CoveredAlias,
}

/// One entry of the kernel: what it is, its class, why, and for a covered
/// alias the tools that already do it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelEntry {
    pub surface: Surface,
    pub name: &'static str,
    pub class: KernelClass,
    pub why: &'static str,
    /// The agent tools that already reach what it does: required of a
    /// [`KernelClass::CoveredAlias`], and may name a tool beside another
    /// class too.
    pub covered_by: &'static [&'static str],
}

const fn entry(surface: Surface, name: &'static str, class: KernelClass, why: &'static str, covered_by: &'static [&'static str]) -> KernelEntry {
    KernelEntry { surface, name, class, why, covered_by }
}

use KernelClass::{AntiSelfForgery, ClientTransport, CoveredAlias, RawSecret, RetiredAlias};

const MCP_RETIRED: &str = "retired: MCP servers are managed through Integrations (`integration_*`), never as standalone `mcp_server_*` agent tools";
const VAULT_PASSWORD: &str = "the Vault password, a recovery key or what they hold open, typed by the owner alone on their own screen or a one-use link's: a thread sees `vault_locked` in `secrets_list` and asks with a `vault_unlock` part";
const VAULT_SOURCE: &str = "a password manager the owner's vault syncs from, its credential and how it settles: the owner's alone";
const DRAFT: &str = "the member's unsent words, carried between their own screens: a thread writing one would put words in their composer";
const LEASE: &str = "the owner's own hold on their vault, opened after a check on their device and ended by one tap: a thread asks for a lease with a `secret_lease` part";
const LOCAL_SIGN_IN: &str = "the owner's one press, watched, that copies a sign-in or a secret already on their machine into a profile: never run with nobody watching";
const CARD_APP: &str = "the member's app drawing, sharing or answering a pill.link card of the In-app chat or the shared links ledger, as the member";
const CARD_APPROVAL: &str = "the terms of a public share and the member's approval of it: a thread approving it would let itself publish";
const VIEW_HOST: &str = "a mounted View's typed data, over its host's own bridge for as long as it is mounted: agents keep a View's rows and datasets with the `sidebar_page_*` tools";
const VIEW_OFFER: &str = "whether the member's app offers a reviewed stock View, and the member's answer to it: agents make a View with `sidebar_page_upsert`";
const RENDER_APP: &str = "the app's own read of a metered render, for its card and the Tray";
const CLIPBOARD: &str = "the text on a machine's clipboard, read because the owner pressed their own control and sent to the line that asked alone: it may be a password, so no thread reads it";
const TERMINAL: &str = "the owner's own live terminal, its keystrokes and output streamed to the screen that watches it: a thread runs commands with `job_start`, held to its own walls";
const DICTATION_PCM: &str = "the member's live microphone audio, streamed from his client while he speaks: no agent holds his microphone";
const READ_ALOUD: &str = "a reply spoken on the member's own screen, its audio streamed to the connection that asked alone: no agent speaks through it";

/// The audited physical and security kernel: the only ways into the hub
/// that are no agent's tool. As small as it can be: an entry added here is
/// reviewed against `architecture/mcp-tool-parity` §2, and its count is
/// pinned.
pub const PHYSICAL_OR_SECURITY_ONLY: &[KernelEntry] = &[
    // ---------------------------------------------------- record commands
    // Exactly `HUMAN_ONLY_COMMANDS`, each with its own reason there too.
    entry(Surface::Command, "account.finish_sign_in", RawSecret, "carries what the person pasted from the provider (a token or an auth file): a secret's value no thread ever holds", &["account_sign_in"]),
    entry(Surface::Command, "device.pair", AntiSelfForgery, "trusts a raw public key as one of the member's devices across every sealed compartment: only the member pairs his own screen", &[]),
    entry(Surface::Command, "workspace.move_hub", AntiSelfForgery, "moves the hub and is answered with a token that takes it over: the root of trust", &[]),
    entry(Surface::Command, "thread.respond", AntiSelfForgery, "answers a request a thread's agent made of the member: a thread answering it would answer itself", &[]),
    entry(Surface::Command, "page.sign_off", AntiSelfForgery, "the member's sign-off on a page version: a thread signing off would forge his approval", &[]),
    entry(Surface::Command, "sidebar_page.action_approve", AntiSelfForgery, "the target node's owner approving what a View runs on his node: a thread approving it would let any View run code on his machine", &[]),
    entry(Surface::Command, "fleet.desktop_restart", AntiSelfForgery, "the owner's Restart on the desktop app that runs the hub: it stops the hub and every thread on its machine, the caller's too, so a thread pressing it would answer for him that they may end", &[]),
    entry(Surface::Command, "fleet.desktop_update", AntiSelfForgery, "the owner's Update on the desktop app that runs the hub, which restarts it by itself once it is ready: a thread pressing it would answer for him that every thread on its machine may end", &[]),
    entry(Surface::Command, "fleet.desktop_cancel_restart", AntiSelfForgery, "the owner's Cancel on the restart the desktop app counts down to: a thread pressing it would hold back for good an update he asked for", &[]),
    entry(Surface::Command, "thread.fork", ClientTransport, "the composer's Fork on one of the member's own messages, a new thread of his from that point (§2.4): a thread starts its own with `thread_create` or hands on with `thread_handoff`", &["thread_create", "thread_handoff"]),
    entry(Surface::Command, "attachment.upload", ClientTransport, "the composer's upload of a file the member picked, for his own message: a thread hands files on by path or id", &["thread_send_attached"]),
    entry(Surface::Command, "thread.edit", ClientTransport, "rewinds the member's own composer message and runs the thread again from it: the words are his", &[]),
    entry(Surface::Command, "sidebar_page.ready_ack", ClientTransport, "the member's client saying a View version ran and was ready: telemetry of his screen", &["sidebar_page_diagnostics"]),
    entry(Surface::Command, "sidebar_page.report_error", ClientTransport, "the member's client reporting how a View version failed as it ran: telemetry of his screen", &["sidebar_page_diagnostics"]),
    entry(Surface::Command, "consult.pause", CoveredAlias, "a client's Pause on a consult's card", &["consult_model"]),
    entry(Surface::Command, "node.detach_agent_managed", CoveredAlias, "the member's Disconnect in Places", &["agent_node_detach"]),
    entry(Surface::Command, "mcp_server.add", RetiredAlias, MCP_RETIRED, &[]),
    entry(Surface::Command, "mcp_server.update", RetiredAlias, MCP_RETIRED, &[]),
    entry(Surface::Command, "mcp_server.set_access", RetiredAlias, MCP_RETIRED, &[]),
    entry(Surface::Command, "mcp_server.remove", RetiredAlias, MCP_RETIRED, &[]),
    entry(Surface::Command, "mcp_server.test", RetiredAlias, MCP_RETIRED, &[]),
    // The vault (VC-1, AVW-1, VS-1, VP-1).
    entry(Surface::Command, "secret.save", RawSecret, "keeps a value the owner typed in the vault", &["secret_intake_link", "secret_store"]),
    entry(Surface::Command, "secret.delete", AntiSelfForgery, "lets a vaulted secret go: the owner's alone", &[]),
    entry(Surface::Command, "secret.set_policy", AntiSelfForgery, "grants a card's use without asking: a thread granting it would approve its own spends", &["ask_raise"]),
    entry(Surface::Command, "secret.restore_version", AntiSelfForgery, "puts an earlier version of a vaulted secret back: the owner's alone; a thread rotates one an agent made", &["secret_store"]),
    entry(Surface::Command, "secret.set_owner", AntiSelfForgery, "says who reaches a vaulted secret: a thread saying it would let itself in", &[]),
    entry(Surface::Command, "vault.source_probe", AntiSelfForgery, VAULT_SOURCE, &[]),
    entry(Surface::Command, "vault.source_add", RawSecret, VAULT_SOURCE, &[]),
    entry(Surface::Command, "vault.source_update", RawSecret, VAULT_SOURCE, &[]),
    entry(Surface::Command, "vault.source_delete", AntiSelfForgery, VAULT_SOURCE, &[]),
    entry(Surface::Command, "vault.source_sync", AntiSelfForgery, VAULT_SOURCE, &[]),
    entry(Surface::Command, "vault.conflict_resolve", AntiSelfForgery, VAULT_SOURCE, &[]),
    entry(Surface::Command, "vault.item_retake", AntiSelfForgery, VAULT_SOURCE, &[]),
    entry(Surface::Command, "vault.lock_status", RawSecret, VAULT_PASSWORD, &["secrets_list"]),
    entry(Surface::Command, "vault.password_enable", RawSecret, VAULT_PASSWORD, &[]),
    entry(Surface::Command, "vault.password_change", RawSecret, VAULT_PASSWORD, &[]),
    entry(Surface::Command, "vault.password_disable", RawSecret, VAULT_PASSWORD, &[]),
    entry(Surface::Command, "vault.password_set_options", RawSecret, VAULT_PASSWORD, &[]),
    entry(Surface::Command, "vault.settings_unlock", RawSecret, VAULT_PASSWORD, &[]),
    entry(Surface::Command, "vault.settings_lock", RawSecret, VAULT_PASSWORD, &[]),
    entry(Surface::Command, "vault.unlock_for_ask", RawSecret, VAULT_PASSWORD, &["secret_intake_link", "ask_raise"]),
    entry(Surface::Command, "vault.replace_secret_for_ask", RawSecret, VAULT_PASSWORD, &["secret_intake_link", "ask_raise"]),
    // The member's own screens.
    entry(Surface::Command, "member.mark_in_app_read", ClientTransport, "how far the member has read the In-app chat, said by their own screens alone: a thread saying it would clear what they have not seen", &[]),
    entry(Surface::Command, "composer_draft.put", ClientTransport, DRAFT, &[]),
    entry(Surface::Command, "composer_draft.clear", ClientTransport, DRAFT, &[]),
    entry(Surface::Command, "composer_draft.transfer", ClientTransport, DRAFT, &[]),
    entry(Surface::Command, "channel.in_app_send", ClientTransport, "the member's own message to the assistant in the In-app chat: a thread sending it would speak as the member", &["channel_send"]),
    entry(Surface::Command, "channel.in_app_react", ClientTransport, "the member's own tapback in the In-app chat", &["channel_react"]),
    entry(Surface::Command, "integration.session_stop", CoveredAlias, "the member's Stop or Lock on a running metered session: a thread stops what it started through the integration itself, and the hub reaps the rest", &["integration_exec"]),
    entry(Surface::Command, "integration.suggest_dismiss", ClientTransport, "the member's Not now on a Connect card, kept on the thread without a message: a thread saying it would hide a card the member never answered", &[]),
    // ------------------------------------------------ unrecorded commands
    // A hosted MCP server's sign-in is started, polled and called off with
    // the hub's setup tools (`integration_remote_mcp_oauth_*`, Home's and
    // the owner's): only its finish, the counterpart of
    // `account.finish_sign_in`, is no thread's.
    entry(Surface::Unrecorded, "integration.remote_mcp_oauth_finish", RawSecret, "a hosted MCP server's sign-in finished from the address the browser came back to: it carries the vendor's returned code, the owner's own to paste", &["integration_remote_mcp_oauth_poll"]),
    entry(Surface::Unrecorded, "integration.wallet_update", CoveredAlias, "Settings' rename of a card in the owner's wallet, or the default made: an agent runs the same `payment-methods update` with `integration_exec` (at the `admin` level, `integrations/stripe_link.rs`)", &["integration_exec"]),
    entry(Surface::Unrecorded, "integration.spend_check", AntiSelfForgery, "the owner's check, from an Inbox ask, of a spend request: it carries out his no at the provider and settles the ask, the outward action and what the hub follows of it, which `integration_exec` never does: a thread doing it would settle its own spend", &[]),
    entry(Surface::Unrecorded, "integration.secret_lease_unlock", AntiSelfForgery, LEASE, &["ask_raise"]),
    entry(Surface::Unrecorded, "integration.secret_lease_lock", AntiSelfForgery, LEASE, &[]),
    entry(Surface::Unrecorded, "integration.secret_lease_revoke", AntiSelfForgery, LEASE, &[]),
    entry(Surface::Unrecorded, "integration.profile_secret_import", RawSecret, LOCAL_SIGN_IN, &["integration_profile_secret_set"]),
    entry(Surface::Unrecorded, "integration.local_signin_detect", ClientTransport, "the owner's Connect sheet looking, as it opens, for a sign-in already on the machine it names, to offer his own press of it: whether there is one and whose, never a secret, for that sheet alone", &[]),
    entry(Surface::Unrecorded, "integration.profile_local_signin_adopt", RawSecret, LOCAL_SIGN_IN, &["integration_owner_step"]),
    entry(Surface::Unrecorded, "integration.profile_local_signin_cancel", ClientTransport, "the owner's Cancel on the one press his Connect sheet waits on, by that sheet's own word for it: it stops that check, carries no secret and changes nothing kept", &[]),
    entry(Surface::Unrecorded, "integration.profile_import", RawSecret, LOCAL_SIGN_IN, &["integration_profile_secret_set"]),
    entry(Surface::Unrecorded, "integration.pr_action", AntiSelfForgery, "approves, sends back or merges a pull request at its forge as the member, and settles the ask that pins it: a thread doing it would answer that ask itself", &["ask_raise"]),
    entry(Surface::Unrecorded, "integration.web_deploy_promote_ask", AntiSelfForgery, "the owner's press on a deploy's card that puts it to Production: a thread asks for one with `ask_raise`", &["ask_raise"]),
    entry(Surface::Unrecorded, "integration.web_deploy_rollback", AntiSelfForgery, "the owner's one tap on a deploy's card, Production rolled back at once with nobody asked: a thread asks for one with `ask_raise`", &["ask_raise"]),
    entry(Surface::Unrecorded, "integration.plugin_update", AntiSelfForgery, "takes a changed file of the owner's plugin with its approval kept, once the owner has read what changed: a thread's change of one is added, and approved, anew", &["integration_plugin_add"]),
    entry(Surface::Unrecorded, "media_render.approve", AntiSelfForgery, "the owner's Approve on what a metered render will cost: a thread approving it would approve its own spend", &["media_render_start"]),
    entry(Surface::Unrecorded, "integration_session.takeover", AntiSelfForgery, "a person's Take over of a cloud sandbox's screen, or their Hand back: it holds the agent's own input back, so an agent calling it would let itself back in", &[]),
    entry(Surface::Unrecorded, "thread.cua_takeover", AntiSelfForgery, "the owner's Take over of the desktop a thread drives, or their Hand back: it holds the agent's own input back, so an agent calling it would let itself back in", &[]),
    // ------------------------------------------------------- app's reads
    entry(Surface::Read, "integration_session.vnc_ticket", ClientTransport, "a one-time ticket for the owner's app to open a cloud sandbox screen's VNC through the hub: an agent sees the screen with `sandbox_screen_action`", &["sandbox_screen_action"]),
    entry(Surface::Read, "files.stream_ticket", ClientTransport, "a one-time ticket for the member's browser to stream a file's bytes over HTTP: agents read files with `files_read_from_node`", &["files_read_from_node"]),
    entry(Surface::Read, "files.upload_ticket", ClientTransport, "a one-time ticket for the member's browser to send a file up whole over HTTP", &[]),
    entry(Surface::Read, "deliverables.provider_link", CoveredAlias, "the app's own read of a cloud provider's document link", &["deliverable_provider_link"]),
    entry(Surface::Read, "deliverables.provider_sync", CoveredAlias, "the app's own pull or push of a cloud provider's document", &["deliverable_provider_sync"]),
    entry(Surface::Read, "deliverables.provider_status", CoveredAlias, "the app's own read of a cloud provider's document's sync state", &["deliverable_provider_status"]),
    entry(Surface::Read, "deliverables.provider_purge", CoveredAlias, "the app's own letting go of a cloud provider's synced copies", &["deliverable_provider_purge"]),
    entry(Surface::Read, "cards.get", ClientTransport, CARD_APP, &["card_list"]),
    entry(Surface::Read, "cards.list", ClientTransport, CARD_APP, &["card_list"]),
    entry(Surface::Read, "cards.share", ClientTransport, CARD_APP, &["card_create"]),
    entry(Surface::Read, "cards.revoke", ClientTransport, CARD_APP, &["card_revoke"]),
    entry(Surface::Read, "cards.action", ClientTransport, CARD_APP, &[]),
    entry(Surface::Read, "cards.approval", AntiSelfForgery, CARD_APPROVAL, &["card_create"]),
    entry(Surface::Read, "cards.approve", AntiSelfForgery, CARD_APPROVAL, &["card_create"]),
    entry(Surface::Read, "view_contract.open", ClientTransport, VIEW_HOST, &[]),
    entry(Surface::Read, "view_contract.read", ClientTransport, VIEW_HOST, &["sidebar_page_contract_store_list"]),
    entry(Surface::Read, "view_contract.write", ClientTransport, VIEW_HOST, &["sidebar_page_contract_store_upsert"]),
    entry(Surface::Read, "view_contract.close", ClientTransport, VIEW_HOST, &[]),
    entry(Surface::Read, "view_contract.bindings_list", ClientTransport, VIEW_HOST, &[]),
    entry(Surface::Read, "view_contract.bind", ClientTransport, VIEW_HOST, &[]),
    entry(Surface::Read, "view_contract.unbind", ClientTransport, VIEW_HOST, &[]),
    entry(Surface::Read, "view_contract.prepare", ClientTransport, VIEW_HOST, &[]),
    entry(Surface::Read, "view_contract.commit", ClientTransport, VIEW_HOST, &[]),
    entry(Surface::Read, "view_offer.evaluate", ClientTransport, VIEW_OFFER, &[]),
    entry(Surface::Read, "view_offer.current", ClientTransport, VIEW_OFFER, &[]),
    entry(Surface::Read, "view_offer.respond", ClientTransport, VIEW_OFFER, &[]),
    entry(Surface::Read, "view_offer.preview_bundle", ClientTransport, VIEW_OFFER, &[]),
    entry(Surface::Read, "view_offer.updates", ClientTransport, VIEW_OFFER, &[]),
    entry(Surface::Read, "view_offer.update", ClientTransport, VIEW_OFFER, &[]),
    entry(Surface::Read, "view_offer.update_check", ClientTransport, VIEW_OFFER, &[]),
    entry(Surface::Read, "view_offer.reset", ClientTransport, VIEW_OFFER, &[]),
    entry(Surface::Read, "media_renders.list", CoveredAlias, RENDER_APP, &["media_render_status"]),
    entry(Surface::Read, "media_renders.get", CoveredAlias, RENDER_APP, &["media_render_status"]),
    entry(Surface::Read, "deliverables.signature_status", ClientTransport, "where a Deliverable's DocuSign envelopes stand, for the app's own badge: a thread reads an envelope through the integration", &["integration_exec"]),
    entry(Surface::Read, "integration.wallet_list", CoveredAlias, "Settings' read of every Link account's cards, bank accounts and balance, never a card's number: an agent lists the ones of the account it may use with `integration_exec`", &["integration_exec"]),
    entry(Surface::Read, "secret.history", ClientTransport, "the earlier versions of an agent-made secret, by their metadata, as Settings' Vault draws them to put one back: never a value", &["secrets_list"]),
    // ---------------------------------------------------- Wanted frames
    entry(Surface::Wanted, "picture", ClientTransport, "an icon's stored picture bytes, base64, for the member's client to draw (`clients.rs`: `pictures.get`): the screen's own drawing, no capability; agents set icons with `picture_upload` and `project_set_icon`", &["picture_upload", "project_set_icon"]),
    entry(Surface::Wanted, "dictation_transcribe", ClientTransport, DICTATION_PCM, &[]),
    entry(Surface::Wanted, "dictation_warm", ClientTransport, DICTATION_PCM, &[]),
    entry(Surface::Wanted, "dictation_begin", ClientTransport, DICTATION_PCM, &[]),
    entry(Surface::Wanted, "dictation_chunk", ClientTransport, DICTATION_PCM, &[]),
    entry(Surface::Wanted, "dictation_end", ClientTransport, DICTATION_PCM, &[]),
    entry(Surface::Wanted, "dictation_abort", ClientTransport, DICTATION_PCM, &[]),
    entry(Surface::Wanted, "tts_speak", ClientTransport, READ_ALOUD, &[]),
    entry(Surface::Wanted, "tts_cancel", ClientTransport, READ_ALOUD, &[]),
    entry(Surface::Wanted, "integration_session_frames", ClientTransport, "a metered session's last live frames, held in the hub's memory for the member's screen alone: a thread looks at its session through the integration itself", &["integration_exec"]),
    entry(Surface::Wanted, "terminal_open", ClientTransport, TERMINAL, &["job_start"]),
    entry(Surface::Wanted, "terminal_list", ClientTransport, TERMINAL, &["job_start"]),
    entry(Surface::Wanted, "terminal_subscribe", ClientTransport, TERMINAL, &["job_start"]),
    entry(Surface::Wanted, "terminal_unsubscribe", ClientTransport, TERMINAL, &["job_start"]),
    entry(Surface::Wanted, "terminal_input", ClientTransport, TERMINAL, &["job_start"]),
    entry(Surface::Wanted, "terminal_resize", ClientTransport, TERMINAL, &["job_start"]),
    entry(Surface::Wanted, "terminal_close", ClientTransport, TERMINAL, &["job_start"]),
    entry(Surface::Wanted, "terminal_status", ClientTransport, TERMINAL, &["job_start"]),
    entry(Surface::Wanted, "terminal_clipboard_read", ClientTransport, CLIPBOARD, &[]),
    entry(Surface::Wanted, "cua_input", AntiSelfForgery, "the owner's own clicks and keys on a desktop they took over from its agent: an agent sending them would forge a person's hand", &[]),
    entry(Surface::Wanted, "unknown", ClientTransport, "a frame this hub does not know (an older or newer client's), answered `failed`: no capability at all", &[]),
    // ---------------------------------------------------- client frames
    entry(Surface::ClientFrame, "hello", ClientTransport, "a screen's line opened with its device's own token and features: an agent reaches the hub over its own MCP line", &[]),
    entry(Surface::ClientFrame, "view", ClientTransport, "which project the member's screen shows: what the feed sends it", &[]),
    entry(Surface::ClientFrame, "open", ClientTransport, "a thread came on the member's screen: what the feed sends it", &[]),
    entry(Surface::ClientFrame, "close", ClientTransport, "a thread left the member's screen", &[]),
    entry(Surface::ClientFrame, "ping", ClientTransport, "the screen's line kept alive", &[]),
    entry(Surface::ClientFrame, "deliverables", ClientTransport, "which list of deliverables the member's screen shows: the feed then says what to read again, never what it holds, and an agent reads the same lists", &["deliverables_list", "record_rows"]),
    entry(Surface::ClientFrame, "pair", AntiSelfForgery, "a screen pairing itself with a pairing link's one-time token: only the member lets his own screen in", &[]),
    entry(Surface::ClientFrame, "focus", ClientTransport, "whether this device is in use now, so the member's others keep quiet", &[]),
    entry(Surface::ClientFrame, "register_push", ClientTransport, "this device's push token and key, kept sealed: an agent notifies with `notify_user`", &["notify_user"]),
    entry(Surface::ClientFrame, "unregister_push", ClientTransport, "this device takes no more pushes", &[]),
    entry(Surface::ClientFrame, "secret_intake", RawSecret, "a one-use intake link's own form, the secret typed in: no device's line, no agent's", &["secret_intake_link"]),
    entry(Surface::ClientFrame, "pace", ClientTransport, "whether the screen's line is on a slow link now: how the feed gathers and packs what it sends that screen, and which live pictures it holds back at the screen's own word, never what it may send", &[]),
    entry(Surface::ClientFrame, "device_prove", ClientTransport, "a screen asks for the challenge its own key signs, in place of saying its token: an agent holds no device's key", &[]),
    entry(Surface::ClientFrame, "device_key_add", AntiSelfForgery, "the public half of a screen's own key, taken only from that screen's own line with its device's own token: nobody else gives a device a way in", &[]),
    entry(Surface::ClientFrame, "unknown", ClientTransport, "a frame from a newer client this hub does not know: ignored, no capability at all", &[]),
    // ------------------------------------------------------ kinds of row
    entry(Surface::RowKind, "integration_session", CoveredAlias, "a metered session as the member's chip and strip show it: a thread asks the integration itself how its own stands", &["integration_exec"]),
    entry(Surface::RowKind, "composer_draft", ClientTransport, DRAFT, &[]),
];

/// The kernel's entry for `name` on `surface`, if it is in the kernel.
pub fn kernel(surface: Surface, name: &str) -> Option<&'static KernelEntry> {
    PHYSICAL_OR_SECURITY_ONLY.iter().find(|entry| entry.surface == surface && entry.name == name)
}

/// How a member's way into the hub is an agent's too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The tool that does it.
    Tool(&'static str),
    /// The tools that do it between them.
    Tools(&'static [&'static str]),
    /// The record command of the same name, a thread's tool.
    Command,
    /// A `record_rows` collection.
    Collection(RowCollection),
    /// Every read by its name: each one a tool, held by the reads' own
    /// ratchet.
    EveryRead,
    /// Every `Wanted` frame, each placed in [`WANTED_REACH`].
    EveryWanted,
    /// Every record command, each a tool or in the kernel (its own ratchet).
    EveryCommand,
    /// In the kernel ([`PHYSICAL_OR_SECURITY_ONLY`]), with why.
    Kernel,
}

impl Reach {
    /// The tools it names, none for a command, a collection's
    /// (`record_rows`), every read or the kernel.
    pub fn tools(&self) -> Vec<&'static str> {
        match *self {
            Reach::Tool(tool) => vec![tool],
            Reach::Tools(tools) => tools.to_vec(),
            Reach::Collection(_) => vec!["record_rows"],
            Reach::Command | Reach::EveryRead | Reach::EveryWanted | Reach::EveryCommand | Reach::Kernel => Vec::new(),
        }
    }
}

/// Every command the hub keeps off the record, and how an agent reaches
/// it: those the record also has as its own commands (asked of the member),
/// the hub's own tools, or the kernel.
pub const UNRECORDED_REACH: &[(&str, Reach)] = &[
    ("integration.extension_pair", Reach::Tool("integration_extension_pair")),
    ("integration.install", Reach::Command),
    ("integration.profile_secret_set", Reach::Command),
    ("integration.profile_secret_clear", Reach::Command),
    ("integration.profile_test", Reach::Tool("integration_profile_test")),
    ("integration.owner_step", Reach::Tool("integration_owner_step")),
    ("integration.owner_step_start", Reach::Tool("integration_owner_step_start")),
    ("integration.owner_step_poll", Reach::Tool("integration_owner_step_poll")),
    ("integration.owner_step_cancel", Reach::Tool("integration_owner_step_cancel")),
    ("integration.owner_step_input", Reach::Tool("integration_owner_step_input")),
    ("integration.open_privacy_pane", Reach::Tool("integration_owner_step")),
    ("integration.wallet_update", Reach::Kernel),
    ("integration.spend_check", Reach::Kernel),
    ("integration.remote_mcp_oauth_start", Reach::Tool("integration_remote_mcp_oauth_start")),
    ("integration.remote_mcp_oauth_poll", Reach::Tool("integration_remote_mcp_oauth_poll")),
    ("integration.remote_mcp_oauth_finish", Reach::Kernel),
    ("integration.remote_mcp_oauth_cancel", Reach::Tool("integration_remote_mcp_oauth_cancel")),
    ("integration.plugin_check", Reach::Tool("integration_plugin_check")),
    ("integration.plugin_add", Reach::Command),
    ("integration.plugin_approve", Reach::Command),
    ("integration.plugin_remove", Reach::Command),
    ("integration.plugin_update", Reach::Kernel),
    ("integration.secret_lease_unlock", Reach::Kernel),
    ("integration.secret_lease_lock", Reach::Kernel),
    ("integration.secret_lease_revoke", Reach::Kernel),
    ("integration.profile_secret_import", Reach::Kernel),
    ("integration.local_signin_detect", Reach::Kernel),
    ("integration.profile_local_signin_adopt", Reach::Kernel),
    ("integration.profile_local_signin_cancel", Reach::Kernel),
    ("integration.profile_import", Reach::Kernel),
    ("integration.pr_refresh", Reach::Tool("integration_pr_refresh")),
    ("integration.pr_action", Reach::Kernel),
    ("integration.web_deploy_promote_ask", Reach::Kernel),
    ("integration.web_deploy_rollback", Reach::Kernel),
    ("media_render.approve", Reach::Kernel),
    ("media_render.cancel", Reach::Tool("media_render_cancel")),
    ("media_render.upsert", Reach::Tools(&["media_render_start", "media_render_update"])),
    ("integration_session.takeover", Reach::Kernel),
    ("thread.cua_takeover", Reach::Kernel),
];

impl Wanted {
    /// Its tag on the wire (`what`). An exhaustive `match`, no wildcard: a
    /// variant added does not compile until it is named here, and then
    /// [`WANTED_REACH`] must place it (`pill-proto`'s ratchet).
    pub fn tag(&self) -> &'static str {
        match self {
            Wanted::ClosedItems { .. } => "closed_items",
            Wanted::Threads { .. } => "threads",
            Wanted::ThreadJobs { .. } => "thread_jobs",
            Wanted::Page { .. } => "page",
            Wanted::Picture { .. } => "picture",
            Wanted::Folder { .. } => "folder",
            Wanted::File { .. } => "file",
            Wanted::Settings => "settings",
            Wanted::Found { .. } => "found",
            Wanted::Changes { .. } => "changes",
            Wanted::SinceSeen { .. } => "since_seen",
            Wanted::ChannelSent { .. } => "channel_sent",
            Wanted::BoardChannels { .. } => "board_channels",
            Wanted::BoardRead { .. } => "board_read",
            Wanted::Providers => "providers",
            Wanted::Read { .. } => "read",
            Wanted::UsageDashboard { .. } => "usage_dashboard",
            Wanted::UsageSettings { .. } => "usage_settings",
            Wanted::DictationTranscribe { .. } => "dictation_transcribe",
            Wanted::DictationStatus => "dictation_status",
            Wanted::DictationWarm { .. } => "dictation_warm",
            Wanted::DictationBegin { .. } => "dictation_begin",
            Wanted::DictationChunk { .. } => "dictation_chunk",
            Wanted::DictationEnd { .. } => "dictation_end",
            Wanted::DictationAbort { .. } => "dictation_abort",
            Wanted::TtsStatus => "tts_status",
            Wanted::TtsSpeak { .. } => "tts_speak",
            Wanted::TtsCancel { .. } => "tts_cancel",
            Wanted::HarnessSignIn { .. } => "harness_sign_in",
            Wanted::HarnessUpdates { .. } => "harness_updates",
            Wanted::SidebarPageAuth { .. } => "sidebar_page_auth",
            Wanted::ThreadsPage { .. } => "threads_page",
            Wanted::NoticesPage { .. } => "notices_page",
            Wanted::ItemsPage { .. } => "items_page",
            Wanted::Items { .. } => "items",
            Wanted::IntegrationSessionFrames { .. } => "integration_session_frames",
            Wanted::TerminalOpen { .. } => "terminal_open",
            Wanted::TerminalList { .. } => "terminal_list",
            Wanted::TerminalSubscribe { .. } => "terminal_subscribe",
            Wanted::TerminalUnsubscribe { .. } => "terminal_unsubscribe",
            Wanted::TerminalInput { .. } => "terminal_input",
            Wanted::TerminalResize { .. } => "terminal_resize",
            Wanted::CuaInput { .. } => "cua_input",
            Wanted::TerminalClose { .. } => "terminal_close",
            Wanted::TerminalStatus { .. } => "terminal_status",
            Wanted::TerminalClipboardRead { .. } => "terminal_clipboard_read",
            Wanted::Unknown => "unknown",
        }
    }
}

impl ClientFrame {
    /// Its tag on the wire (`t`). An exhaustive `match`, no wildcard: a
    /// variant added does not compile until it is named here, and then
    /// [`CLIENT_FRAME_REACH`] must place it (`pill-proto`'s ratchet).
    pub fn tag(&self) -> &'static str {
        match self {
            ClientFrame::Hello(_) => "hello",
            ClientFrame::View(_) => "view",
            ClientFrame::Open(_) => "open",
            ClientFrame::Close(_) => "close",
            ClientFrame::Page(_) => "page",
            ClientFrame::Detail(_) => "detail",
            ClientFrame::Get(_) => "get",
            ClientFrame::Cmd(_) => "cmd",
            ClientFrame::Ping(_) => "ping",
            ClientFrame::Board(_) => "board",
            ClientFrame::Deliverables(_) => "deliverables",
            ClientFrame::Pair(_) => "pair",
            ClientFrame::Focus(_) => "focus",
            ClientFrame::RegisterPush(_) => "register_push",
            ClientFrame::UnregisterPush => "unregister_push",
            ClientFrame::SecretIntake(_) => "secret_intake",
            ClientFrame::Pace(_) => "pace",
            ClientFrame::DeviceProve => "device_prove",
            ClientFrame::DeviceKeyAdd(_) => "device_key_add",
            ClientFrame::Unknown => "unknown",
        }
    }
}

/// Every frame a member's screen sends, by its tag, and how an agent
/// reaches what it does.
pub const CLIENT_FRAME_REACH: &[(&str, Reach)] = &[
    ("hello", Reach::Kernel),
    ("view", Reach::Kernel),
    ("open", Reach::Kernel),
    ("close", Reach::Kernel),
    ("page", Reach::Tools(&["recall_read", "thread_member_messages"])),
    ("detail", Reach::Tool("recall_read")),
    ("get", Reach::EveryWanted),
    ("cmd", Reach::EveryCommand),
    ("ping", Reach::Kernel),
    ("board", Reach::Tools(&["board_read", "board_watch"])),
    ("deliverables", Reach::Kernel),
    ("pair", Reach::Kernel),
    ("focus", Reach::Kernel),
    ("register_push", Reach::Kernel),
    ("unregister_push", Reach::Kernel),
    ("secret_intake", Reach::Kernel),
    ("pace", Reach::Kernel),
    ("device_prove", Reach::Kernel),
    ("device_key_add", Reach::Kernel),
    ("unknown", Reach::Kernel),
];

/// The reach of a client frame's tag.
pub fn client_frame_reach(tag: &str) -> Option<Reach> {
    CLIENT_FRAME_REACH.iter().find(|(name, _)| *name == tag).map(|(_, reach)| *reach)
}

/// Every `Wanted` frame, by its tag, and how an agent reaches what it gets.
pub const WANTED_REACH: &[(&str, Reach)] = &[
    ("closed_items", Reach::Tool("items_closed")),
    ("threads", Reach::Collection(RowCollection::Threads)),
    ("thread_jobs", Reach::Collection(RowCollection::Jobs)),
    ("page", Reach::Tool("page_read")),
    ("picture", Reach::Kernel),
    ("folder", Reach::Tool("files_list_on_node")),
    ("file", Reach::Tool("files_read_from_node")),
    ("settings", Reach::Tool("settings_list")),
    ("found", Reach::Tools(&["harness_versions", "harness_sign_in", "git_detect", "files_find"])),
    ("changes", Reach::Tool("thread_changes")),
    ("since_seen", Reach::Tool("project_since_seen")),
    ("channel_sent", Reach::Tool("channel_sent")),
    ("board_channels", Reach::Tool("board_list_channels")),
    ("board_read", Reach::Tools(&["board_read", "board_search", "board_tasks", "board_leases", "board_schedules", "board_watches", "board_stats", "board_grants_explain"])),
    ("providers", Reach::Tool("providers_list")),
    ("read", Reach::EveryRead),
    ("usage_dashboard", Reach::Tool("usage_dashboard")),
    ("usage_settings", Reach::Tools(&["usage_settings", "usage_set_settings"])),
    ("dictation_transcribe", Reach::Kernel),
    ("dictation_status", Reach::Tool("dictation_status")),
    ("dictation_warm", Reach::Kernel),
    ("dictation_begin", Reach::Kernel),
    ("dictation_chunk", Reach::Kernel),
    ("dictation_end", Reach::Kernel),
    ("dictation_abort", Reach::Kernel),
    ("tts_status", Reach::Tool("tts_status")),
    ("tts_speak", Reach::Kernel),
    ("tts_cancel", Reach::Kernel),
    ("harness_sign_in", Reach::Tool("harness_sign_in")),
    ("harness_updates", Reach::Tool("harness_updates")),
    ("sidebar_page_auth", Reach::Tool("sidebar_page_auth")),
    ("threads_page", Reach::Tools(&["threads_index", "record_rows"])),
    ("notices_page", Reach::Collection(RowCollection::Notices)),
    ("items_page", Reach::Tools(&["record_rows", "items_closed"])),
    ("items", Reach::Collection(RowCollection::Items)),
    ("integration_session_frames", Reach::Kernel),
    ("terminal_open", Reach::Kernel),
    ("terminal_list", Reach::Kernel),
    ("terminal_subscribe", Reach::Kernel),
    ("terminal_unsubscribe", Reach::Kernel),
    ("terminal_input", Reach::Kernel),
    ("terminal_resize", Reach::Kernel),
    ("cua_input", Reach::Kernel),
    ("terminal_close", Reach::Kernel),
    ("terminal_status", Reach::Kernel),
    ("terminal_clipboard_read", Reach::Kernel),
    ("unknown", Reach::Kernel),
];

/// Every kind of row, and how an agent reads (or, for the member's own
/// marks, writes) it.
pub const ROW_KIND_REACH: &[(RowKind, Reach)] = &[
    (RowKind::Workspace, Reach::Collection(RowCollection::Workspace)),
    (RowKind::Member, Reach::Collection(RowCollection::Members)),
    (RowKind::Device, Reach::Collection(RowCollection::Devices)),
    (RowKind::Node, Reach::Collection(RowCollection::Nodes)),
    (RowKind::Contact, Reach::Collection(RowCollection::Contacts)),
    (RowKind::Project, Reach::Collection(RowCollection::Projects)),
    (RowKind::Outcome, Reach::Collection(RowCollection::Outcomes)),
    (RowKind::Item, Reach::Tools(&["record_rows", "items_closed"])),
    (RowKind::Playbook, Reach::Collection(RowCollection::Playbooks)),
    (RowKind::GitAccount, Reach::Collection(RowCollection::GitAccounts)),
    (RowKind::PrLink, Reach::Collection(RowCollection::PrLinks)),
    (RowKind::Health, Reach::Collection(RowCollection::Health)),
    (RowKind::Hold, Reach::Collection(RowCollection::Holds)),
    (RowKind::Thing, Reach::Collection(RowCollection::Things)),
    (RowKind::ItemThing, Reach::Collection(RowCollection::ItemThings)),
    (RowKind::Ask, Reach::Collection(RowCollection::Asks)),
    (RowKind::Notice, Reach::Collection(RowCollection::Notices)),
    (RowKind::Rule, Reach::Collection(RowCollection::Rules)),
    (RowKind::RuleUse, Reach::Collection(RowCollection::RuleUses)),
    (RowKind::Role, Reach::Collection(RowCollection::Roles)),
    (RowKind::Model, Reach::Collection(RowCollection::Models)),
    (RowKind::Account, Reach::Tool("accounts_list")),
    (RowKind::SignIn, Reach::Collection(RowCollection::SignIns)),
    (RowKind::Harness, Reach::Collection(RowCollection::Harnesses)),
    (RowKind::Thread, Reach::Collection(RowCollection::Threads)),
    (RowKind::Seen, Reach::Tools(&["thread_seen", "member_seen", "threads_index"])),
    (RowKind::Wake, Reach::Collection(RowCollection::Wakes)),
    (RowKind::Routine, Reach::Collection(RowCollection::Routines)),
    (RowKind::Run, Reach::Collection(RowCollection::Runs)),
    (RowKind::Connection, Reach::Collection(RowCollection::Connections)),
    (RowKind::SessionSource, Reach::Collection(RowCollection::Sources)),
    (RowKind::Resource, Reach::Collection(RowCollection::Resources)),
    (RowKind::Place, Reach::Collection(RowCollection::Places)),
    (RowKind::Provider, Reach::Tool("providers_list")),
    (RowKind::QueueEntry, Reach::Collection(RowCollection::QueueEntries)),
    (RowKind::Job, Reach::Collection(RowCollection::Jobs)),
    (RowKind::Page, Reach::Collection(RowCollection::Pages)),
    (RowKind::Note, Reach::Tools(&["page_read", "note_add", "note_address"])),
    (RowKind::Channel, Reach::Collection(RowCollection::Channels)),
    (RowKind::Plugin, Reach::Collection(RowCollection::Plugins)),
    (RowKind::ChannelRule, Reach::Collection(RowCollection::ChannelRules)),
    (RowKind::Recall, Reach::Tools(&["recall_search", "recall_read", "recall_ask"])),
    (RowKind::BoardChannel, Reach::Tool("board_list_channels")),
    (RowKind::BoardPost, Reach::Tools(&["board_read", "board_search"])),
    (RowKind::Compartment, Reach::Collection(RowCollection::Compartments)),
    (RowKind::BoardLabel, Reach::Tool("board_label")),
    (RowKind::BoardClaim, Reach::Tools(&["board_tasks", "board_leases"])),
    (RowKind::BoardSchedule, Reach::Tool("board_schedules")),
    (RowKind::BoardWatch, Reach::Tool("board_watches")),
    (RowKind::BoardRead, Reach::Tools(&["board_read", "board_mark_read"])),
    (RowKind::BoardGrant, Reach::Tool("board_grants_explain")),
    (RowKind::BoardSchema, Reach::Tool("board_schema_register")),
    (RowKind::Dictation, Reach::Tools(&["dictation_status", "dictation_vocab"])),
    (RowKind::Tts, Reach::Tool("tts_status")),
    (RowKind::WikiPage, Reach::Tools(&["wiki_read", "wiki_index"])),
    (RowKind::WikiRevision, Reach::Tool("wiki_history")),
    (RowKind::WikiReviewSchedule, Reach::Tool("wiki_review_schedule_set")),
    (RowKind::WikiAsset, Reach::Tools(&["wiki_asset_list", "wiki_asset_read"])),
    (RowKind::OutwardAction, Reach::Tool("outward_list")),
    (RowKind::SidebarPage, Reach::Tools(&["sidebar_page_list", "sidebar_page_read"])),
    (RowKind::SidebarPageEntry, Reach::Tools(&["sidebar_page_store_get", "sidebar_page_dataset_get"])),
    (RowKind::AssistantRequest, Reach::Tool("assistant_requests_list")),
    (RowKind::Preapproval, Reach::Tools(&["assistant_contact_get", "assistant_contact_preapprove"])),
    (RowKind::AuditEntry, Reach::Tool("assistant_audit_list")),
    (RowKind::A2aMessage, Reach::Tool("assistant_a2a_list")),
    (RowKind::Subscription, Reach::Tool("assistant_subscriptions_list")),
    (RowKind::Skill, Reach::Collection(RowCollection::Skills)),
    (RowKind::McpServer, Reach::Collection(RowCollection::McpServers)),
    (RowKind::IntegrationConnection, Reach::Collection(RowCollection::IntegrationConnections)),
    (RowKind::IntegrationProfile, Reach::Collection(RowCollection::IntegrationProfiles)),
    (RowKind::IntegrationAccess, Reach::Collection(RowCollection::IntegrationAccess)),
    (RowKind::IntegrationThreadGrant, Reach::Collection(RowCollection::IntegrationThreadGrants)),
    (RowKind::IntegrationAccessRequest, Reach::Collection(RowCollection::IntegrationAccessRequests)),
    (RowKind::IntegrationSession, Reach::Kernel),
    (RowKind::Deliverable, Reach::Tools(&["deliverables_list", "deliverables_get"])),
    (RowKind::DeliverableRevision, Reach::Tool("deliverables_revisions")),
    (RowKind::DeliverableNote, Reach::Tool("deliverables_notes")),
    (RowKind::DeliverablePin, Reach::Tool("deliverables_pins")),
    (RowKind::Decision, Reach::Collection(RowCollection::Decisions)),
    (RowKind::AssistantNote, Reach::Tools(&["assistant_note_list", "assistant_note_write", "assistant_note_resolve"])),
    (RowKind::Snippet, Reach::Collection(RowCollection::Snippets)),
    (RowKind::ComposerDraft, Reach::Kernel),
];

/// The reach of a `Wanted` frame's tag.
pub fn wanted_reach(tag: &str) -> Option<Reach> {
    WANTED_REACH.iter().find(|(name, _)| *name == tag).map(|(_, reach)| *reach)
}

/// The reach of a kind of row.
pub fn row_kind_reach(kind: RowKind) -> Option<Reach> {
    ROW_KIND_REACH.iter().find(|(of, _)| *of == kind).map(|(_, reach)| *reach)
}

/// Every tool the parity tables name: what `pill-hub` holds to tools it
/// offers and some thread reaches.
pub fn named_tools() -> Vec<&'static str> {
    let mut tools: Vec<&'static str> = Vec::new();
    for reach in UNRECORDED_REACH.iter().map(|(_, r)| r).chain(WANTED_REACH.iter().map(|(_, r)| r)).chain(ROW_KIND_REACH.iter().map(|(_, r)| r)).chain(CLIENT_FRAME_REACH.iter().map(|(_, r)| r)) {
        tools.extend(reach.tools());
    }
    for entry in PHYSICAL_OR_SECURITY_ONLY {
        tools.extend(entry.covered_by.iter().copied());
    }
    tools.sort_unstable();
    tools.dedup();
    tools
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// The `Wanted` variants as the source declares them, by tag: read
    /// from `client.rs` itself, so a variant added is seen here without an
    /// instance of it (the enum's `#[serde(other)]` hides the rest).
    fn wanted_tags_in_source() -> Vec<String> {
        enum_tags_in_source("pub enum Wanted {")
    }

    /// The `ClientFrame` variants as the source declares them, by tag.
    fn client_frame_tags_in_source() -> Vec<String> {
        enum_tags_in_source("pub enum ClientFrame {")
    }

    /// An enum's variants in `client.rs`, by their snake-case tag.
    fn enum_tags_in_source(head: &str) -> Vec<String> {
        let source = include_str!("client.rs");
        let start = source.find(head).unwrap_or_else(|| panic!("`{head}`"));
        let body = &source[start..];
        let end = body.find("\n}\n").expect("the enum's end");
        let mut tags = Vec::new();
        for line in body[..end].lines().skip(1) {
            // A variant sits at four spaces, an upper-case name first.
            let Some(rest) = line.strip_prefix("    ") else { continue };
            if !rest.starts_with(|c: char| c.is_ascii_uppercase()) {
                continue;
            }
            let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            let mut tag = String::new();
            for (i, c) in name.chars().enumerate() {
                if c.is_ascii_uppercase() {
                    if i > 0 {
                        tag.push('_');
                    }
                    tag.push(c.to_ascii_lowercase());
                } else {
                    tag.push(c);
                }
            }
            tags.push(tag);
        }
        tags
    }

    fn unique<'a>(names: impl IntoIterator<Item = &'a str>, what: &str) -> HashSet<&'a str> {
        let mut seen = HashSet::new();
        for name in names {
            assert!(seen.insert(name), "{what}: `{name}` twice");
        }
        seen
    }

    /// The kernel: counted, each entry once, each with a reason, each in one
    /// of §2's classes, and a covered alias names the tools that cover it.
    #[test]
    fn the_kernel_is_counted_and_every_entry_says_why() {
        // 141 exactly: 49 record commands (`HUMAN_ONLY_COMMANDS`), 18
        // unrecorded commands, 36 app reads, 21 `Wanted` frames, 15 client
        // frames that are a screen's own transport or its own sign-in and 2
        // kinds of row. An entry added or dropped changes this, reviewed
        // against §2.
        assert_eq!(PHYSICAL_OR_SECURITY_ONLY.len(), 141, "an entry added to the kernel is reviewed against §2");
        let mut seen = HashSet::new();
        for entry in PHYSICAL_OR_SECURITY_ONLY {
            assert!(seen.insert((entry.surface, entry.name)), "{:?} `{}` twice", entry.surface, entry.name);
            assert!(!entry.why.trim().is_empty(), "`{}` says no why", entry.name);
            if entry.class == KernelClass::CoveredAlias {
                assert!(!entry.covered_by.is_empty(), "`{}` is a covered alias naming no tool", entry.name);
            }
        }
    }

    /// Every record command the hub does not send itself is a thread's
    /// tool, sent through a hub tool of its own, or in the kernel; the
    /// kernel's commands are exactly `HUMAN_ONLY_COMMANDS`, none offered.
    #[test]
    fn every_command_is_a_tool_or_in_the_kernel() {
        let mut missing = Vec::new();
        for spec in crate::registry() {
            if spec.caller == crate::Caller::Hub {
                continue;
            }
            let tool = crate::offered_to_threads(spec.name, spec.caller) || crate::sent_through_hub_tool(spec.name);
            let walled = kernel(Surface::Command, spec.name).is_some();
            assert!(!(tool && walled), "`{}` is a tool and in the kernel", spec.name);
            if !tool && !walled {
                missing.push(spec.name);
            }
        }
        assert!(missing.is_empty(), "commands neither a thread's tool nor in PHYSICAL_OR_SECURITY_ONLY: {missing:?}");
        let human: HashSet<&str> = crate::HUMAN_ONLY_COMMANDS.iter().map(|(name, _)| *name).collect();
        let walled: HashSet<&str> = PHYSICAL_OR_SECURITY_ONLY.iter().filter(|entry| entry.surface == Surface::Command).map(|entry| entry.name).collect();
        assert_eq!(walled, human, "the kernel's commands are HUMAN_ONLY_COMMANDS, no more and no fewer");
        for name in &walled {
            assert!(crate::COMMAND_NAMES.contains(name), "`{name}` is no command");
        }
    }

    /// Every read is a tool (the hub's read tools, a sandbox's, or a hub
    /// tool of the same name) unless the member's alone, which needs a
    /// kernel entry; every read of the member's app is in the kernel.
    #[test]
    fn every_read_is_a_tool_or_in_the_kernel() {
        let names: Vec<&str> = crate::reads::reads().iter().map(|spec| spec.name).collect();
        for name in crate::reads::MEMBER_ONLY_READS {
            assert!(kernel(Surface::Read, name).is_some(), "`{name}` is the member's alone and in no kernel entry");
        }
        for name in crate::reads::APP_ONLY_READS {
            assert!(!names.contains(name), "`{name}` is an app's read and one of the reads");
            assert!(kernel(Surface::Read, name).is_some(), "`{name}` is an app's read in no kernel entry");
        }
        for entry in PHYSICAL_OR_SECURITY_ONLY.iter().filter(|entry| entry.surface == Surface::Read) {
            assert!(
                crate::reads::APP_ONLY_READS.contains(&entry.name) || crate::reads::MEMBER_ONLY_READS.contains(&entry.name),
                "`{}` is in the kernel but is a tool",
                entry.name
            );
        }
    }

    /// Every command the hub keeps off the record is placed, once, and the
    /// ones placed as the record's own command are a thread's tool.
    #[test]
    fn every_unrecorded_command_is_placed() {
        let all = unique(crate::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS, "UNRECORDED_INTEGRATION_COMMANDS");
        for name in crate::integrations_exec::UNRECORDED_SETUP_COMMANDS.iter().chain(&crate::integrations_exec::UNRECORDED_PLUGIN_COMMANDS) {
            assert!(all.contains(name), "`{name}` is unrecorded and not in UNRECORDED_INTEGRATION_COMMANDS");
        }
        let placed = unique(UNRECORDED_REACH.iter().map(|(name, _)| *name), "UNRECORDED_REACH");
        assert_eq!(placed, all, "UNRECORDED_REACH places every unrecorded command");
        for (name, reach) in UNRECORDED_REACH {
            match reach {
                Reach::Command => {
                    let spec = crate::registry().into_iter().find(|spec| spec.name == *name).unwrap_or_else(|| panic!("`{name}` is no record command"));
                    assert!(crate::offered_to_threads(spec.name, spec.caller), "`{name}` is a record command no thread is offered");
                }
                Reach::Kernel => assert!(kernel(Surface::Unrecorded, name).is_some(), "`{name}` is placed in the kernel and has no entry"),
                Reach::Tool(_) | Reach::Tools(_) => {}
                other => panic!("`{name}` is placed as {other:?}"),
            }
        }
        for entry in PHYSICAL_OR_SECURITY_ONLY.iter().filter(|entry| entry.surface == Surface::Unrecorded) {
            assert_eq!(UNRECORDED_REACH.iter().find(|(name, _)| *name == entry.name).map(|(_, reach)| *reach), Some(Reach::Kernel), "`{}`", entry.name);
        }
    }

    /// Every `Wanted` variant the source declares is placed once, in the
    /// order declared; `Wanted::tag` says the tag serde reads and writes.
    #[test]
    fn every_wanted_frame_is_placed() {
        let declared = wanted_tags_in_source();
        assert!(declared.len() >= 42, "{declared:?}");
        let placed: Vec<&str> = WANTED_REACH.iter().map(|(tag, _)| *tag).collect();
        unique(placed.iter().copied(), "WANTED_REACH");
        assert_eq!(placed, declared, "WANTED_REACH places every Wanted variant, in the order declared");
        for (tag, reach) in WANTED_REACH {
            // A frame's reach is a tool, tools, a collection, every read or
            // the kernel: never a whole other surface.
            assert!(!matches!(reach, Reach::Command | Reach::EveryWanted | Reach::EveryCommand), "`{tag}` is placed as {reach:?}");
            // A tag serde knows: anything else reads as `unknown`.
            let read = serde_json::from_value::<Wanted>(serde_json::json!({ "what": tag }));
            if let Ok(wanted) = &read {
                assert_eq!(wanted.tag(), *tag, "`{tag}` reads as another variant");
            }
            if *reach == Reach::Kernel {
                assert!(kernel(Surface::Wanted, tag).is_some(), "`{tag}` is placed in the kernel and has no entry");
            }
        }
        for entry in PHYSICAL_OR_SECURITY_ONLY.iter().filter(|entry| entry.surface == Surface::Wanted) {
            assert_eq!(wanted_reach(entry.name), Some(Reach::Kernel), "`{}`", entry.name);
        }
        // The tag is serde's own, for the variants with no fields to fill.
        for wanted in [Wanted::Settings, Wanted::Providers, Wanted::DictationStatus, Wanted::TtsStatus] {
            assert_eq!(serde_json::to_value(&wanted).unwrap()["what"], wanted.tag());
        }
        let read: Wanted = serde_json::from_value(serde_json::json!({ "what": "since_seen", "project": "prj_01M97EWDP5QCEZDEZM20FGYDE0" })).unwrap();
        assert_eq!(read.tag(), "since_seen");
        let unknown: Wanted = serde_json::from_value(serde_json::json!({ "what": "no_such_frame" })).unwrap();
        assert_eq!(unknown.tag(), "unknown");
    }

    /// Every `ClientFrame` variant the source declares is placed once, in
    /// the order declared; `ClientFrame::tag` says the tag serde reads and
    /// writes; a frame in the kernel has its entry, and only those.
    #[test]
    fn every_client_frame_is_placed() {
        let declared = client_frame_tags_in_source();
        assert!(declared.len() >= 17, "{declared:?}");
        let placed: Vec<&str> = CLIENT_FRAME_REACH.iter().map(|(tag, _)| *tag).collect();
        unique(placed.iter().copied(), "CLIENT_FRAME_REACH");
        assert_eq!(placed, declared, "CLIENT_FRAME_REACH places every ClientFrame variant, in the order declared");
        for (tag, reach) in CLIENT_FRAME_REACH {
            assert_ne!(*reach, Reach::Command, "`{tag}`");
            assert_ne!(*reach, Reach::EveryRead, "`{tag}`: a read goes in a `get`");
            // Only `get` carries every `Wanted` frame, and only `cmd` every
            // command.
            assert_eq!(*reach == Reach::EveryWanted, *tag == "get", "`{tag}`");
            assert_eq!(*reach == Reach::EveryCommand, *tag == "cmd", "`{tag}`");
            if *reach == Reach::Kernel {
                assert!(kernel(Surface::ClientFrame, tag).is_some(), "`{tag}` is placed in the kernel and has no entry");
            }
        }
        for entry in PHYSICAL_OR_SECURITY_ONLY.iter().filter(|entry| entry.surface == Surface::ClientFrame) {
            assert_eq!(client_frame_reach(entry.name), Some(Reach::Kernel), "`{}`", entry.name);
        }
        assert_eq!(client_frame_reach("get"), Some(Reach::EveryWanted));
        assert_eq!(client_frame_reach("cmd"), Some(Reach::EveryCommand));
        // The tag is serde's own.
        for frame in [ClientFrame::UnregisterPush, ClientFrame::Ping(crate::client::Ping { n: 1 })] {
            assert_eq!(serde_json::to_value(&frame).unwrap()["t"], frame.tag());
        }
        let unknown: ClientFrame = serde_json::from_value(serde_json::json!({ "t": "no_such_frame" })).unwrap();
        assert_eq!(unknown.tag(), "unknown");
    }

    /// Every kind of row is placed once, and a collection placed is one
    /// `record_rows` reads.
    #[test]
    fn every_row_kind_is_placed() {
        let placed: Vec<RowKind> = ROW_KIND_REACH.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(placed, RowKind::ALL, "ROW_KIND_REACH places every RowKind, in the order declared");
        for (kind, reach) in ROW_KIND_REACH {
            assert_ne!(*reach, Reach::Command, "{kind:?}");
            assert_ne!(*reach, Reach::EveryRead, "{kind:?}");
            assert!(!matches!(reach, Reach::EveryWanted | Reach::EveryCommand), "{kind:?} is placed as {reach:?}");
            if *reach == Reach::Kernel {
                assert!(kernel(Surface::RowKind, kind.as_str()).is_some(), "{kind:?} is placed in the kernel and has no entry");
            }
        }
        for entry in PHYSICAL_OR_SECURITY_ONLY.iter().filter(|entry| entry.surface == Surface::RowKind) {
            assert_eq!(RowKind::parse(entry.name).and_then(row_kind_reach), Some(Reach::Kernel), "`{}`", entry.name);
        }
        // Each collection once at most: one kind of row, one collection.
        let mut collections = HashSet::new();
        for (kind, reach) in ROW_KIND_REACH {
            if let Reach::Collection(collection) = reach {
                assert!(collections.insert(format!("{collection:?}")), "{kind:?}: {collection:?} twice");
            }
        }
    }

    /// The tools named are tool names (no dot), each once.
    #[test]
    fn the_tools_named_are_tool_names() {
        let tools = named_tools();
        assert!(tools.len() > 40, "{tools:?}");
        for tool in tools {
            assert!(!tool.is_empty() && !tool.contains('.') && tool.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "`{tool}`");
        }
    }
}
