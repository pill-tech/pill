//! Running an integration on the machine that keeps it, for a thread on
//! another machine or in a cloud sandbox (`architecture/integrations` §2.1.4,
//! §5.4, Wave A3): the hub holds the call to the thread's access (its
//! place's grant or an Allow once, its profile, its tier, the integration's
//! blocked subcommands and whether it may be reached through the hub at
//! all), then sends the hosting node one [`IntegrationOrder`]
//! ([`crate::wire::HubFrame::Integration`]); the node runs it and answers
//! one [`IntegrationAnswer`] under the same id
//! ([`crate::wire::NodeFrame::IntegrationAnswer`]).
//!
//! - **No credential travels.** An order names the profile and the
//!   variables its secrets go in ([`IntegrationRunSpec::secret_envs`]),
//!   never their values: the node fills them from what it keeps for that
//!   profile, and scrubs them from what comes back ([`scrub`]).
//! - **Argument vectors only.** The program is a bare name the node finds
//!   among its own installs, never a path the hub chose, and its arguments
//!   are never joined into a command line.
//! - **One profile's files are its own.** `XDG_*`, `TMPDIR` and
//!   `BAKU_RUNTIME_DIR` point inside the profile's private folder on macOS
//!   and Linux alike ([`ISOLATED_ENV`]), and `HOME` too on Linux
//!   ([`ISOLATED_HOME`]). On macOS `HOME` stays the person's (`rules` §3:
//!   `~/Library` and the login Keychain are found from it) and each
//!   manifest's config flag or variable keeps a profile apart there, unless
//!   the manifest opts in to the profile's own `HOME` there too
//!   (`profiles.isolate_home`, [`IntegrationRunSpec::isolate_home`]: a CLI
//!   that needs neither). No variable the hub sends may move any of them
//!   ([`env_reserved`]).
//! - **A call from elsewhere is contained** ([`IntegrationRunSpec::proxied`]):
//!   it runs in an empty folder made for it alone, and no word of the
//!   caller's may name a path out of it ([`escapes`]).
//! - **Extension pairing** ([`ExtensionPairSpec`]): the three live steps of
//!   an `extension_pair` sign-in (Your Browser's `bsk`) run on the machine
//!   whose browser it is, for the owner on that machine alone. The one-time
//!   pairing link goes on that machine's own clipboard; only when it cannot
//!   does it come back ([`PairLink`] never prints itself), and it is never
//!   kept.
//!
//! The checks here are pure, so the hub, the node and a test read the same
//! answer: [`blocked_prefix`] (the hub checks the manifest's own matcher
//! first; the node checks this again on the exact vector it runs),
//! [`required_tier`], [`check_argv`], [`scrub`] and [`pair_status_of`].

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::integrations::CapabilityTier;

/// The feature that says a node takes [`crate::wire::HubFrame::Integration`]
/// and answers with [`crate::wire::NodeFrame::IntegrationAnswer`]. A node
/// without it is never sent one: the hub says to update that machine.
pub const INTEGRATION_EXEC_FEATURE: &str = "integration_exec";

/// The feature that says a node holds a call from elsewhere in the OS's own
/// sandbox (Seatbelt, Landlock). A node says it only where it can confine
/// ([`crate::wire::HOST_FEATURES`]); one without it is never sent a call
/// from elsewhere ([`IntegrationOp::needs_sandbox_feature`]), and the hub
/// says that machine's system cannot hold one, never to update it. A Windows
/// node that holds offline calls alone does not say it
/// ([`INTEGRATION_EGRESS_APPCONTAINER_FEATURE`]).
pub const INTEGRATION_SANDBOX_FEATURE: &str = "integration_sandbox";

/// The feature that says a node holds a call from elsewhere to the network
/// its manifest names and nothing else: a per-run loopback proxy that
/// reaches only [`IntegrationRunSpec::allowed_hosts`] (ports 80 and 443,
/// and those of [`IntegrationRunSpec::egress_ports`]; public addresses alone, each name resolved once and pinned), the OS
/// sandbox denying every other connection (Seatbelt on macOS; a network
/// namespace of its own, or Landlock's TCP rules and a seccomp filter, on
/// Linux), and no program run but its own. Said only beside
/// [`INTEGRATION_SANDBOX_FEATURE`], where the node can hold both
/// ([`crate::wire::HOST_FEATURES`]); a call from elsewhere goes only to a
/// node that says both, and one that says the sandbox alone runs a pill.dev
/// from before this: the hub says to update it, never sends it unconfined.
pub const INTEGRATION_EGRESS_CONFINEMENT_FEATURE: &str = "integration_egress_confinement";

/// The feature that says a node runs a call from elsewhere's declared
/// helper programs ([`IntegrationRunSpec::exec_helpers`], the manifest's
/// `runtime.exec_helpers`: a Node-based CLI runs `node`), each checked
/// again ([`exec_helper_check`]) and found on its own `PATH` as its program
/// is, and nothing else. Said only beside
/// [`INTEGRATION_EGRESS_CONFINEMENT_FEATURE`] or
/// [`INTEGRATION_EGRESS_APPCONTAINER_FEATURE`] ([`crate::wire::HOST_FEATURES`]);
/// a call from elsewhere that names helpers goes only to a node that says
/// it, and one that does not runs a pill.dev from before it: the hub says to
/// update it, never sends it the call (its exec allowlist would refuse the
/// helper).
pub const INTEGRATION_EXEC_HELPERS_FEATURE: &str = "integration_exec_helpers";

/// The feature that says a node has [`SECRET_ENV_HELPER_BIN`] beside it,
/// and fills a seed file's [`SeedPart::SecretEnvHelper`] with where it is
/// ([`crate::wire::HOST_FEATURES`]). Said whatever the node can confine: a
/// call from its own machine reads the same seed file. One without it (from
/// before, or installed without the program) is sent the system's
/// [`SYSTEM_SECRET_ENV_HELPER`] in its place
/// ([`IntegrationOp::lower_secret_env_helper`]), never refused.
pub const INTEGRATION_SECRET_ENV_HELPER_FEATURE: &str = "integration_secret_env_helper";

/// Pill's own program that prints one variable of its environment, shipped
/// beside `pill-node`: what a tool's config runs to read a secret the run
/// was given (`{{secret_env_helper}}` in a seed template). It starts
/// nothing and is no other program by another name, as the system's
/// `printenv` is where coreutils is one file with `env` (Ubuntu since
/// 25.10, BusyBox).
pub const SECRET_ENV_HELPER_BIN: &str = "pill-printenv";

/// Whether `name` (a helper's, or a file's) is [`SECRET_ENV_HELPER_BIN`]: in
/// any case and with or without `.exe`, as a node finds a program. The one
/// rule the hub lowers and reserves by and the node resolves and confines by;
/// a manifest writes it as it is.
pub fn is_secret_env_helper_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name) == SECRET_ENV_HELPER_BIN
}

/// What stands in for [`SECRET_ENV_HELPER_BIN`] on a node without it
/// ([`INTEGRATION_SECRET_ENV_HELPER_FEATURE`]).
pub const SYSTEM_SECRET_ENV_HELPER: &str = "printenv";

/// The feature that says a node lets a call from elsewhere reach the public
/// address ranges its manifest names ([`IntegrationRunSpec::allowed_cidrs`],
/// `permissions.network_cidrs`), each checked again
/// ([`network_cidr_check`]): through the run's own proxy, by `CONNECT` on
/// port 443 alone, to an address inside one of them. Said only beside
/// [`INTEGRATION_EGRESS_CONFINEMENT_FEATURE`]
/// ([`crate::wire::HOST_FEATURES`]), never by Windows without its
/// administrator setup. A node from before it would drop the ranges without
/// a word and run the program with no network at all: the hub says to update
/// it, never sends it the call
/// ([`IntegrationRunSpec::needs_egress_cidrs_feature`]).
pub const INTEGRATION_EGRESS_CIDRS_FEATURE: &str = "integration_egress_cidrs";

/// The feature that says a node's proxy tunnels a call from elsewhere to the
/// ports its manifest declares besides 443 ([`IntegrationRunSpec::egress_ports`],
/// `runtime.egress_ports`: a mail server's 993 and 587), each checked again
/// ([`egress_ports_check`]) and held to TLS as [`EgressPortSecurity`] says.
/// Said only beside [`INTEGRATION_EGRESS_CONFINEMENT_FEATURE`]
/// ([`crate::wire::HOST_FEATURES`]); a call from elsewhere that names such
/// ports goes only to a node that says it: one from before would refuse
/// every connection to them, so the hub says to update it.
pub const INTEGRATION_EGRESS_PORTS_FEATURE: &str = "integration_egress_ports";

/// The confinement tier a node holds a call from elsewhere's network in,
/// one of these four, said beside [`INTEGRATION_EGRESS_CONFINEMENT_FEATURE`]
/// ([`crate::wire::HOST_FEATURES`]): read by the hub alone, to show which
/// it is (`#17876` N5). The first three never change where a call goes;
/// Windows' does ([`INTEGRATION_EGRESS_APPCONTAINER_FEATURE`]).
///
/// Linux, a user and network namespace of the run's own (no address but
/// its own loopback).
pub const INTEGRATION_EGRESS_USER_NETNS_FEATURE: &str = "integration_egress_user_netns";
/// Linux without user namespaces: Landlock's TCP rules (ABI 4) let the run
/// connect to its proxy's port alone (any address on that port number).
pub const INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE: &str = "integration_egress_landlock_tcp";
/// macOS: Seatbelt denies every connection but the proxy's on `localhost`.
pub const INTEGRATION_EGRESS_SEATBELT_FEATURE: &str = "integration_egress_seatbelt";

/// Windows: an AppContainer of the run's own (`pill_platform::appcontainer`).
/// Unlike the other tiers it changes where a call goes ([`CallsHeld`]): it
/// holds one run to its end, never a stream, a server or a live sign-in;
/// and said without [`INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE`] it
/// holds only a run that reaches no network (W0: no administrator setup). A
/// node in that state says neither [`INTEGRATION_SANDBOX_FEATURE`] nor
/// [`INTEGRATION_EGRESS_CONFINEMENT_FEATURE`], so a hub from before this
/// one, which drops this feature as unknown, sends it no call from
/// elsewhere at all.
pub const INTEGRATION_EGRESS_APPCONTAINER_FEATURE: &str = "integration_egress_appcontainer";
/// Windows: the one-time administrator setup is whole (W1), so a run in its
/// AppContainer reaches the hosts its manifest names, through the node's
/// broker, and nothing else. Said beside
/// [`INTEGRATION_EGRESS_APPCONTAINER_FEATURE`],
/// [`INTEGRATION_SANDBOX_FEATURE`] and
/// [`INTEGRATION_EGRESS_CONFINEMENT_FEATURE`]. A Windows node from before it
/// said those three with no setup made: without this one they are never
/// taken as egress confinement ([`CallsHeld::said`]).
pub const INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE: &str = "integration_egress_appcontainer_proxied";

/// The confinement tiers, each with its short name (`user_netns`), as a
/// node says them.
pub const INTEGRATION_EGRESS_TIER_FEATURES: [(&str, &str); 4] = [
    (INTEGRATION_EGRESS_USER_NETNS_FEATURE, "user_netns"),
    (INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE, "landlock_tcp"),
    (INTEGRATION_EGRESS_SEATBELT_FEATURE, "seatbelt"),
    (INTEGRATION_EGRESS_APPCONTAINER_FEATURE, "appcontainer"),
];

/// How a node holds a call from elsewhere, as its features say it: the one
/// reading of them. An order and a routine's trigger are sent by the whole
/// of it ([`CallsHeld::refuses`]); the bridge to an MCP server a node hosts
/// reads [`CallsHeld::container`] alone, so a macOS or Linux node that says
/// no sandbox or egress confinement is not refused there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallsHeld {
    /// In the OS's own sandbox, whatever its manifest names
    /// ([`INTEGRATION_SANDBOX_FEATURE`]).
    pub sandbox: bool,
    /// To its manifest's network alone
    /// ([`INTEGRATION_EGRESS_CONFINEMENT_FEATURE`]).
    pub egress: bool,
    /// In a Windows AppContainer
    /// ([`INTEGRATION_EGRESS_APPCONTAINER_FEATURE`]): one run to its end,
    /// and without `egress` only one that reaches no network.
    pub container: bool,
}

/// Why a node may not be sent a call from elsewhere ([`CallsHeld::refuses`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotHeld {
    /// Its system has no sandbox to hold one in.
    NoSandbox,
    /// Its Pill is from before a call's network was held.
    NoEgress,
    /// Windows without its administrator setup: offline runs alone.
    NeedsSetup,
    /// Windows holds one run to its end alone.
    RunsOnce,
}

impl CallsHeld {
    /// As a node's features `says` them. An AppContainer without the word
    /// that its setup is whole is an offline one, whatever else is said
    /// beside it (fail closed).
    pub fn said(says: impl Fn(&str) -> bool) -> CallsHeld {
        let proxied = says(INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE);
        let container = proxied || says(INTEGRATION_EGRESS_APPCONTAINER_FEATURE);
        let (sandbox, egress) = (says(INTEGRATION_SANDBOX_FEATURE), says(INTEGRATION_EGRESS_CONFINEMENT_FEATURE));
        if container {
            let whole = proxied && sandbox && egress;
            return CallsHeld { sandbox: whole, egress: whole, container };
        }
        CallsHeld { sandbox, egress, container }
    }

    /// Why a call from elsewhere may not be sent to it, if it may not: one
    /// that reaches the network or does not (`network`), run once to its end
    /// or not (`once`: a stream, a server, a live sign-in).
    pub fn refuses(self, network: bool, once: bool) -> Option<NotHeld> {
        if self.container {
            return match (once, network && !self.egress) {
                (false, _) => Some(NotHeld::RunsOnce),
                (true, true) => Some(NotHeld::NeedsSetup),
                (true, false) => None,
            };
        }
        if !self.sandbox {
            return Some(NotHeld::NoSandbox);
        }
        (!self.egress).then_some(NotHeld::NoEgress)
    }
}

/// The owner's setup of an integration (Wave B): commands a screen sends
/// that are the hub's own, never the record's: held aside on the feed (an
/// install takes minutes), answered on the way in, never written and never
/// kept for a replay (one carries a secret's value).
///
/// A live sign-in session (§15.3, [`OWNER_STEP_START_COMMAND`] and the three
/// after it) is one of them: each poll answered in a task of its own, so a
/// cancel never waits behind a poll, and none kept for a replay (its input,
/// [`OWNER_STEP_INPUT_COMMAND`], carries a one-time code).
///
/// A hosted MCP server's sign-in run by the hub itself (Bridge 2,
/// [`REMOTE_MCP_OAUTH_START_COMMAND`] and the three after it) is one too: a
/// start carries a client secret, a finish a returned code, and a poll
/// waits in a task of its own; none is ever kept for a replay.
///
/// A pull request's snapshot refreshed or acted on from Inbox or a
/// deliverable card (`NI-W2`, [`PR_REFRESH_COMMAND`], [`PR_ACTION_COMMAND`])
/// are too: each waits on the forge in a task of its own, and none is kept
/// for a replay (a merge asked again is asked of the forge again, which
/// says it is merged).
pub const UNRECORDED_SETUP_COMMANDS: [&str; 28] = [
    "integration.install",
    "integration.profile_secret_set",
    "integration.profile_secret_clear",
    "integration.profile_test",
    OWNER_STEP_COMMAND,
    OWNER_STEP_START_COMMAND,
    OWNER_STEP_POLL_COMMAND,
    OWNER_STEP_CANCEL_COMMAND,
    WALLET_UPDATE_COMMAND,
    SPEND_CHECK_COMMAND,
    REMOTE_MCP_OAUTH_START_COMMAND,
    REMOTE_MCP_OAUTH_POLL_COMMAND,
    REMOTE_MCP_OAUTH_FINISH_COMMAND,
    REMOTE_MCP_OAUTH_CANCEL_COMMAND,
    SECRET_LEASE_UNLOCK_COMMAND,
    SECRET_LEASE_LOCK_COMMAND,
    SECRET_LEASE_REVOKE_COMMAND,
    PROFILE_SECRET_IMPORT_COMMAND,
    LOCAL_SIGNIN_DETECT_COMMAND,
    PROFILE_LOCAL_SIGNIN_ADOPT_COMMAND,
    PROFILE_LOCAL_SIGNIN_CANCEL_COMMAND,
    OWNER_STEP_INPUT_COMMAND,
    OPEN_PRIVACY_PANE_COMMAND,
    PR_REFRESH_COMMAND,
    PR_ACTION_COMMAND,
    WEB_DEPLOY_PROMOTE_ASK_COMMAND,
    WEB_DEPLOY_ROLLBACK_COMMAND,
    PROFILE_IMPORT_COMMAND,
];

/// A pull request's snapshot fetched from its forge again and committed as
/// its deliverable's next revision when it changed (`NI-W2`): the member's
/// alone, from a pull request card or an Inbox ask.
pub const PR_REFRESH_COMMAND: &str = "integration.pr_refresh";
/// A pull request approved, sent back with changes asked for, or merged at
/// its forge as the member (`NI-W2`), the Inbox ask that pins it settled:
/// the member's alone, never an agent's tool.
pub const PR_ACTION_COMMAND: &str = "integration.pr_action";
/// A web deploy's preview put to the owner for Production (NI-W1): the
/// hub raises its own pre-flight ask in Inbox (`category: deploy`), pinning
/// the release deliverable, and promotes only on that ask's yes. The
/// owner's alone, from the card, never an agent's `integration_exec`.
pub const WEB_DEPLOY_PROMOTE_ASK_COMMAND: &str = "integration.web_deploy_promote_ask";
/// A web deploy's Production rolled back to its previous healthy deploy
/// (NI-W1), on the profile's machine: the owner's one tap on the card.
pub const WEB_DEPLOY_ROLLBACK_COMMAND: &str = "integration.web_deploy_rollback";

/// A `secret_lease` part's vault unlocked for a while, after the member's
/// own check on his device (Face ID, a passkey): the owner's alone, never
/// kept for a replay nor in a screen's outbox.
pub const SECRET_LEASE_UNLOCK_COMMAND: &str = "integration.secret_lease_unlock";
/// A vault locked now, every lease of it ended: the owner's one tap.
pub const SECRET_LEASE_LOCK_COMMAND: &str = "integration.secret_lease_lock";
/// One lease ended now: the owner's alone.
pub const SECRET_LEASE_REVOKE_COMMAND: &str = "integration.secret_lease_revoke";

/// A wallet's card or account renamed, or made its default, on the
/// profile's machine (Stripe Link's `payment-methods update`): the owner's
/// alone, from Settings, never an agent's `integration_exec`.
pub const WALLET_UPDATE_COMMAND: &str = "integration.wallet_update";
/// A spend request an Inbox ask names checked now on its machine
/// (`spend-request retrieve`, never with a card): the owner's alone.
pub const SPEND_CHECK_COMMAND: &str = "integration.spend_check";

/// A hosted MCP server's sign-in started by the hub (Bridge 2): its
/// client planned, the browser's address made, the flow kept in memory.
pub const REMOTE_MCP_OAUTH_START_COMMAND: &str = "integration.remote_mcp_oauth_start";
/// Whether the browser came back to the hub's own callback yet; finished
/// there and then when it did.
pub const REMOTE_MCP_OAUTH_POLL_COMMAND: &str = "integration.remote_mcp_oauth_poll";
/// A hosted MCP server's sign-in finished: from the address the browser
/// was sent back to (pasted), or the callback the hub kept.
pub const REMOTE_MCP_OAUTH_FINISH_COMMAND: &str = "integration.remote_mcp_oauth_finish";
/// A hosted MCP server's sign-in called off: its flow forgotten.
pub const REMOTE_MCP_OAUTH_CANCEL_COMMAND: &str = "integration.remote_mcp_oauth_cancel";

/// One of the manifest's own setup commands run once for the owner, its
/// output given back only when it has ended (`integration.owner_step`).
pub const OWNER_STEP_COMMAND: &str = "integration.owner_step";
/// A live sign-in session started (§15.3): the manifest's `login` run on the
/// profile's machine, what it prints read while it runs
/// ([`IntegrationOp::OwnerStepStart`]). Answered with the session's id.
pub const OWNER_STEP_START_COMMAND: &str = "integration.owner_step_start";
/// What a live sign-in session printed after a point, and how it stands,
/// waited for a short while ([`IntegrationOp::OwnerStepPoll`]).
pub const OWNER_STEP_POLL_COMMAND: &str = "integration.owner_step_poll";
/// A live sign-in session called off: its program's whole process group
/// ended on its machine ([`IntegrationOp::OwnerStepCancel`]).
pub const OWNER_STEP_CANCEL_COMMAND: &str = "integration.owner_step_cancel";
/// What a live sign-in session waits for from its owner, handed to it on its
/// machine. Which of two it is, the session says, never the caller:
///
/// - what it asked for ([`OwnerStepPrompt`]: a phone number, a code, a
///   password), as `kind` and `value` ([`IntegrationOp::OwnerStepInput`]);
/// - the code its sign-in page gave him, for a program that waits for one on
///   its standard input, as `code` ([`IntegrationOp::OwnerStepCode`]).
///
/// Neither is ever logged, recorded, kept for a replay or in a device's
/// outbox, or said back.
pub const OWNER_STEP_INPUT_COMMAND: &str = "integration.owner_step_input";

/// A step of an extension's setup (`integration.extension_pair`): the
/// hub's own command too, held aside and answered on the way in.
pub const EXTENSION_PAIR_COMMAND: &str = "integration.extension_pair";

/// The owner's own plugins (`architecture/integrations` §5.3, §7.3): a
/// `pill-plugin.json` on one of the owner's machines checked, added (in
/// test: no agent may use it), approved, removed, or updated in place to
/// what its file says now. The hub's own commands: held aside on the feed in
/// the order a screen sent them, answered on the way in, never written to
/// the record. An update is a screen's alone: no thread's tool asks for one
/// ([`crate::INTEGRATION_SETUP_ASKED`] has none).
pub const UNRECORDED_PLUGIN_COMMANDS: [&str; 5] = ["integration.plugin_check", "integration.plugin_add", "integration.plugin_approve", "integration.plugin_remove", "integration.plugin_update"];

/// Every integration command a screen sends that is the hub's own, never a
/// record command: [`EXTENSION_PAIR_COMMAND`],
/// [`UNRECORDED_SETUP_COMMANDS`], [`UNRECORDED_PLUGIN_COMMANDS`] and a
/// metered render's approval, cancel and the member's own upsert
/// ([`crate::media_render::MEDIA_RENDER_COMMANDS`], NI-W7).
///
/// Built from the lists themselves, so a command added to one is never left
/// out here.
pub const UNRECORDED_INTEGRATION_COMMANDS: [&str; 1 + UNRECORDED_SETUP_COMMANDS.len() + UNRECORDED_PLUGIN_COMMANDS.len() + crate::media_render::MEDIA_RENDER_COMMANDS.len()] = {
    let mut all = [EXTENSION_PAIR_COMMAND; 1 + UNRECORDED_SETUP_COMMANDS.len() + UNRECORDED_PLUGIN_COMMANDS.len() + crate::media_render::MEDIA_RENDER_COMMANDS.len()];
    let lists: [&[&str]; 3] = [&UNRECORDED_SETUP_COMMANDS, &UNRECORDED_PLUGIN_COMMANDS, &crate::media_render::MEDIA_RENDER_COMMANDS];
    let (mut at, mut list) = (1, 0);
    while list < lists.len() {
        let mut n = 0;
        while n < lists[list].len() {
            all[at] = lists[list][n];
            at += 1;
            n += 1;
        }
        list += 1;
    }
    all
};

/// The feature that says a node runs what Wave A3b-2 and Wave B add to a
/// run, on any system: a profile's seed files, extra folders, file secrets
/// and bound arguments, a baseline switch said its tool's way, a probe's
/// cleanup and site check, an integration's install, and its kept secrets
/// set, cleared and told present ([`IntegrationOp::needs_profiles_v2_feature`]).
/// Always said ([`crate::wire::WIRE_FEATURES`]): a node without it runs a
/// pill.dev from before them, and the hub says to update it.
pub const INTEGRATION_PROFILES_V2_FEATURE: &str = "integration_profiles_v2";

/// The feature that says a node runs a stdio MCP server's own check of a
/// sign-in ([`IntegrationOp::Probe`]'s `mcp`, [`McpProbe`]): the server
/// started, its `initialize` and `tools/list` answered, and the manifest's
/// read-only test tool called. A node without it is never sent one: it
/// would drop `mcp` and pass the probe on the program being found.
pub const INTEGRATION_MCP_PROBE_FEATURE: &str = "integration_mcp_probe";

/// The feature that says a node holds a stdio MCP server's test tool to
/// the manifest's `auth.test_json_match`: the tool's text answer read as
/// JSON and matched path by path ([`expect_json_matches`]), failing closed.
/// A server that hands back its own error as an ordinary answer
/// (`{"status": "error"}` with `isError: false`) then fails the check. A
/// node without it is never sent one: it would drop `expect_json` beside
/// `mcp`, or refuse it, and the hub says to update it.
pub const INTEGRATION_MCP_JSON_PROBE_FEATURE: &str = "integration_mcp_json_probe";

/// The feature that says a node reads one of its owner's own plugin files
/// for the hub ([`IntegrationOp::PluginCheck`]): a `pill-plugin.json`
/// found, held to its folder and its size, and sent back to be checked
/// again. A node without it is never sent one: the hub says to update it.
pub const INTEGRATION_CUSTOM_PLUGINS_FEATURE: &str = "integration_custom_plugins";

/// The feature that says a node purges threads' harness sessions for a
/// retention-bound integration's disconnect or `derived_max_days`
/// ([`IntegrationOp::PurgeThreadSessions`]). A node without it is never sent
/// one: the hub starts those threads' next turns on a fresh session instead.
pub const INTEGRATION_RETENTION_PURGE_FEATURE: &str = "integration_retention_purge";

/// The feature that says a node hands the hub a forge profile's own Git
/// token ([`IntegrationOp::ProfileGitToken`]): kept for the profile on
/// that machine, or asked of its CLI (`gh`, `glab`) in the profile's own
/// folder. The hub's alone, for a clone or a push it runs itself; a node
/// without it is never sent one, and the hub signs in as the profile's Git
/// settings say instead.
pub const INTEGRATION_GIT_TOKEN_FEATURE: &str = "integration_git_token";

/// The feature that says a node opens a Bitwarden or OpenBao vault for one
/// approved secret lease alone ([`IntegrationOp::VaultUnlock`],
/// [`IntegrationOp::VaultFetchItem`], [`IntegrationOp::VaultLock`]), keeping
/// its session in memory only and locking it again the moment the one item
/// is read, and gives a run the leased value in its environment alone
/// (`IntegrationOp::Exec`'s `ephemeral_secrets`). A node without it is
/// never sent either: the hub refuses the lease instead.
pub const INTEGRATION_VAULT_LEASE_FEATURE: &str = "integration_vault_lease";

/// The longest a node keeps a vault's session open for one lease, in
/// seconds: it is locked again sooner, the moment its item is read.
pub const VAULT_SESSION_MOST_SECS: u32 = 300;

/// The most ephemeral secrets one run may be given.
pub const EPHEMERAL_SECRETS_MOST: usize = 8;

/// The longest leased value a run may be given, in bytes.
pub const EPHEMERAL_SECRET_MOST_BYTES: usize = 64 * 1024;

/// Which vault a lease is fetched from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VaultKind {
    /// Bitwarden's `bw`: unlocked with the member's master password.
    Bitwarden,
    /// OpenBao's (or HashiCorp Vault's) `bao`: unlocked with a token.
    #[serde(rename = "openbao")]
    OpenBao,
}

impl VaultKind {
    /// The vault an integration is, by its catalog id.
    pub fn of_integration(integration_id: &str) -> Option<VaultKind> {
        match integration_id.trim().to_ascii_lowercase().as_str() {
            "bitwarden" => Some(VaultKind::Bitwarden),
            "openbao" => Some(VaultKind::OpenBao),
            _ => None,
        }
    }

    /// Its catalog id.
    pub fn integration_id(self) -> &'static str {
        match self {
            VaultKind::Bitwarden => "bitwarden",
            VaultKind::OpenBao => "openbao",
        }
    }

    /// The variable its session lives in, on the node alone, for one
    /// lease's fetch: `BW_SESSION`, `BAO_TOKEN`.
    pub fn session_env(self) -> &'static str {
        match self {
            VaultKind::Bitwarden => "BW_SESSION",
            VaultKind::OpenBao => "BAO_TOKEN",
        }
    }
}

/// The forge integrations a node hands a Git token for
/// ([`IntegrationOp::ProfileGitToken`]), and the kept secrets it reads one
/// from, in order.
pub const GIT_TOKEN_SECRETS: [(&str, &[&str]); 3] = [("github", &["GH_TOKEN", "GITHUB_TOKEN"]), ("gitlab", &["GITLAB_TOKEN"]), ("forgejo", &["GITEA_TOKEN"])];

/// A secret on its way back to the hub: never printed (`Debug` says
/// `[redacted]`), never logged, used where it is asked for and dropped.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretString(String);

impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretString([redacted])")
    }
}

impl SecretString {
    pub fn new(value: impl Into<String>) -> SecretString {
        SecretString(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// Its bytes zeroed when it is dropped, wherever it was: a vault's master
/// password, its session, a leased value.
impl Drop for SecretString {
    fn drop(&mut self) {
        use zeroize::Zeroize as _;
        self.0.zeroize();
    }
}

/// The only name a custom plugin's file may have.
pub const PLUGIN_FILE: &str = "pill-plugin.json";

/// The most a custom plugin's file may hold, read no further.
pub const MAX_PLUGIN_MANIFEST_BYTES: u64 = 256 * 1024;

/// The longest path a screen may name a plugin's file by.
pub const PLUGIN_PATH_MOST: usize = 4096;

/// The most a custom plugin's icon may hold, in bytes: an icon this size
/// or bigger is refused.
pub const PLUGIN_ICON_MOST: usize = 8 * 1024;

/// Whether a custom plugin's icon text may be kept and shown: under
/// [`PLUGIN_ICON_MOST`], no NUL byte, its first element (after an optional
/// XML declaration, comments and whitespace) an `<svg`, with no
/// `<!DOCTYPE`/`<!ENTITY` and no `<script`. Screens still draw only the
/// shapes they allow; this keeps a stale or compromised machine from
/// storing anything that is not a small SVG.
pub fn plugin_icon_svg_check(svg: &str) -> Result<(), String> {
    if svg.len() >= PLUGIN_ICON_MOST {
        return Err(format!("the icon is {} bytes: keep it under {PLUGIN_ICON_MOST}", svg.len()));
    }
    if svg.contains('\0') {
        return Err("the icon is not an SVG".into());
    }
    let lower = svg.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") || lower.contains("<script") {
        return Err("the icon holds a doctype, an entity or a script".into());
    }
    // What no screen draws and no icon needs, refused here too (screens hold
    // icons to their own allowlist as well): a style, a foreign object, a
    // link, a reference, a `javascript:` address or an event handler.
    for banned in ["<style", "<foreignobject", "href", "url(", "javascript:"] {
        if lower.contains(banned) {
            return Err(format!("the icon holds `{banned}`, which an icon may not"));
        }
    }
    if has_event_handler(&lower) {
        return Err("the icon holds an event handler (`on…=`)".into());
    }
    let mut rest = lower.trim_start_matches('\u{feff}').trim_start();
    loop {
        if let Some(after) = rest.strip_prefix("<?xml") {
            let Some(end) = after.find("?>") else { return Err("the icon is not an SVG".into()) };
            rest = after[end + 2..].trim_start();
        } else if let Some(after) = rest.strip_prefix("<!--") {
            let Some(end) = after.find("-->") else { return Err("the icon is not an SVG".into()) };
            rest = after[end + 3..].trim_start();
        } else {
            break;
        }
    }
    let starts_svg = rest.strip_prefix("<svg").is_some_and(|after| after.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/'));
    // Either closed by `</svg>`, or one empty `<svg .../>` and nothing after.
    let self_closed = rest.find('>').is_some_and(|end| rest[..end].ends_with('/') && rest[end + 1..].trim().is_empty());
    if !starts_svg || !(rest.contains("</svg>") || self_closed) {
        return Err("the icon is not an SVG".into());
    }
    Ok(())
}

/// Whether lowercased SVG text names an attribute `on<letters>=` (an event
/// handler): `on` after whitespace, a quote or `/`, letters, then `=`.
fn has_event_handler(lower: &str) -> bool {
    let bytes = lower.as_bytes();
    let mut at = 0;
    while let Some(found) = lower[at..].find("on") {
        let start = at + found;
        at = start + 2;
        if start == 0 || !matches!(bytes[start - 1], b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b'/') {
            continue;
        }
        let mut end = start + 2;
        while end < bytes.len() && bytes[end].is_ascii_lowercase() {
            end += 1;
        }
        if end == start + 2 {
            continue;
        }
        while end < bytes.len() && bytes[end].is_ascii_whitespace() {
            end += 1;
        }
        if bytes.get(end) == Some(&b'=') {
            return true;
        }
    }
    false
}

/// The prefix of the ids pill's own built-in integrations wear: never a
/// custom plugin's.
pub const BUILT_IN_ID_PREFIX: &str = "dev.pill.";

/// Whether `id` is in pill's own namespace: `dev.pill` itself or any id
/// starting [`BUILT_IN_ID_PREFIX`], case and surrounding space aside. Only
/// the packages pill ships may take one; a plugin of anyone else's, built
/// in or not, never may. The one test the plugin checks, the install
/// planners, the hub, the node and the record all hold an id to.
pub fn is_reserved_built_in_id(id: &str) -> bool {
    let id = id.trim().to_ascii_lowercase();
    id == BUILT_IN_ID_PREFIX.trim_end_matches('.') || id.starts_with(BUILT_IN_ID_PREFIX)
}

/// Why an id in pill's own namespace ([`is_reserved_built_in_id`]) is
/// refused, in the same words everywhere.
pub fn reserved_id_refused() -> String {
    format!("{} and ids starting {BUILT_IN_ID_PREFIX} are pill's own: give your plugin an id of your own", BUILT_IN_ID_PREFIX.trim_end_matches('.'))
}

/// Whether a path a screen named may be a plugin's file at all, before any
/// machine reads it: text with no NUL byte, not too long, its last part
/// [`PLUGIN_FILE`]. The machine checks what it really is again.
pub fn plugin_path_check(file: &str) -> Result<(), String> {
    let file = file.trim();
    if file.is_empty() {
        return Err("name the plugin's file".into());
    }
    if file.contains('\0') || file.len() > PLUGIN_PATH_MOST {
        return Err("that is not a file's path".into());
    }
    let last = file.rsplit(['/', '\\']).next().unwrap_or_default();
    if last != PLUGIN_FILE {
        return Err(format!("a plugin's file is named {PLUGIN_FILE}"));
    }
    Ok(())
}
/// The feature that says a node runs what the third runtime wave adds
/// ([`IntegrationOp::needs_runtime_v3_feature`]): a probe's JSON check
/// (`expect_json`), a profile's file variables (`profile_files`), an
/// integration's own output redaction (`output_redaction`) and the owner's
/// sign-out step ([`OwnerStep::Logout`]). A node without it is never sent
/// one: an older node would drop the check and pass a probe on its exit
/// code, drop the redaction and hand back a card number, or refuse the step
/// as an order it cannot read. The hub says to update that machine.
pub const INTEGRATION_RUNTIME_V3_FEATURE: &str = "integration_runtime_v3";

/// The feature that says a node runs a live sign-in session (§15.3):
/// [`IntegrationOp::OwnerStepStart`], [`IntegrationOp::OwnerStepPoll`] and
/// [`IntegrationOp::OwnerStepCancel`], what the step prints read while it
/// runs (a device code, a QR that refreshes) and its whole process group
/// ended when the owner calls it off
/// ([`IntegrationOp::needs_owner_step_stream_feature`]). A node without it
/// is never sent one: the hub says to update that machine.
pub const INTEGRATION_OWNER_STEP_STREAM_FEATURE: &str = "integration_owner_step_stream";

/// The feature that says a node runs an owner's sign-in at a terminal when
/// its run says so ([`IntegrationRunSpec::terminal`]): said by a node that
/// can open one (macOS and Linux), never by every machine
/// ([`crate::wire::HOST_FEATURES`], so a hub takes it from a hello). A node
/// without it
/// would run the step on pipes, where a CLI that opens its window only at a
/// terminal (uber-cli's `uber login`) fails at once: it is never sent one
/// ([`IntegrationOp::needs_owner_step_terminal_feature`]), and the hub says
/// to update that machine.
pub const INTEGRATION_OWNER_STEP_TERMINAL_FEATURE: &str = "integration_owner_step_terminal";

/// The feature that says a node takes the code an owner pastes back to
/// finish a sign-in: on a live session's standard input
/// ([`IntegrationOp::OwnerStepStart`]'s `stdin_pipe`, then
/// [`IntegrationOp::OwnerStepCode`]), or in the sign-in's second step
/// ([`OwnerStep::LoginComplete`] with its `code`). A node without it is
/// never sent one ([`IntegrationOp::needs_owner_step_input_feature`]): it
/// would drop `stdin_pipe` and run the program on an empty input, or refuse
/// the step as one it cannot read. The hub says to update that machine.
pub const INTEGRATION_OWNER_STEP_INPUT_FEATURE: &str = "integration_owner_step_input";

/// The feature that says a node answers an owner's sign-in at a terminal
/// that waits for a key before it goes on
/// ([`IntegrationRunSpec::terminal_enter_on`]: `heroku login`'s "Press any
/// key"): one line end, once, after what the step printed holds the words
/// named. Said where a terminal can be opened (macOS and Linux), never by
/// every machine ([`crate::wire::HOST_FEATURES`]). A node without it would
/// drop the ask and leave the step waiting until its time runs out: it is
/// never sent one ([`IntegrationOp::needs_owner_step_terminal_enter_feature`]).
pub const INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE: &str = "integration_owner_step_terminal_enter";

/// The node signs a profile in with OAuth's device grant (RFC 8628) itself
/// ([`OauthDeviceRun`]): no program runs, the access token is kept in the
/// profile's own secrets on that machine and never crosses the wire, and
/// the sign-out revokes and forgets it. A node without it is never sent
/// either step ([`IntegrationOp::needs_oauth_device_feature`]).
pub const INTEGRATION_OAUTH_DEVICE_FEATURE: &str = "integration_oauth_device";

/// The node signs a profile in to AWS IAM Identity Center itself (its
/// `auth.aws_sso` way, [`AwsSsoRun`]): the device sign-in, the session
/// kept in the profile's own secrets on that machine, and role credentials
/// minted before each run. A node without it would run the CLI's own
/// `aws sso login`, whose cache is under `$HOME`: it is never sent a run
/// that carries one ([`IntegrationOp::needs_aws_sso_feature`]).
pub const INTEGRATION_AWS_SSO_FEATURE: &str = "integration_aws_sso";

/// The node signs a profile in to Telegram itself (its `auth.telegram_auth`
/// way, [`TelegramAuthRun`]): a QR or a phone number and code (and a cloud
/// password) through a live session that asks for them
/// ([`IntegrationOp::OwnerStepInput`]), the session string sealed in the
/// profile's own secrets on that machine. A node without it would run the
/// server signed out, or refuse the input as an order it cannot read: it is
/// never sent either ([`IntegrationOp::needs_telegram_auth_feature`]).
pub const INTEGRATION_TELEGRAM_AUTH_FEATURE: &str = "integration_telegram_auth";

/// The node holds Pill's own Telegram app (its API ID and hash, built in, or
/// from its environment in a build without them; never sent), the only one a
/// Telegram sign-in uses ([`TelegramAuthRun`]). Said only by a node that
/// holds one ([`crate::wire::HOST_FEATURES`]); any other is never sent such
/// a run ([`IntegrationOp::needs_telegram_default_app_feature`]).
pub const INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE: &str = "integration_telegram_default_app";

/// The node reads and uploads an AppDrop build for the hub
/// (`dev.pill.appdrop`, [`IntegrationOp::AppDropInspect`],
/// [`IntegrationOp::AppDropUpload`]): the build held to the folders the
/// calling thread may read there, the pinned `appdrop` package's own
/// parsers run offline, and the one-time upload token handed to its driver
/// on stdin alone, to `https://appdrop.app` alone. A node without it is
/// never sent either ([`IntegrationOp::needs_appdrop_feature`]).
pub const INTEGRATION_APPDROP_FEATURE: &str = "integration_appdrop";

/// The node reads a built-in way's one secret itself, read-only, from an
/// app signed in on that machine ([`IntegrationOp::ProfileSecretImport`],
/// [`LocalSecretSource`]) and keeps it sealed beside the profile's other
/// secrets: the value never crosses the wire. A node without it is never
/// sent one ([`IntegrationOp::needs_local_secret_import_feature`]); one on
/// a system the source is not for refuses it in plain words.
pub const INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE: &str = "integration_local_secret_import";

/// The owner's one click that has a profile's machine read its secret from
/// an app signed in there ([`IntegrationOp::ProfileSecretImport`]): never a
/// secret's value in it, but answered once and never kept for a replay (a
/// replay would read the app's sign-in with nobody watching).
pub const PROFILE_SECRET_IMPORT_COMMAND: &str = "integration.profile_secret_import";

/// The node asks macOS itself for what a built-in needs there
/// ([`IntegrationOp::LocalPermissionAsk`]), so the question names Pill Node
/// and never a CLI or a terminal, and opens one pane of System Settings ›
/// Privacy & Security ([`IntegrationOp::OpenPrivacyPane`]). Said on every
/// system: one that is no Mac asks nothing and refuses the pane in words. A
/// node without it is never sent either
/// ([`IntegrationOp::needs_local_permission_native_feature`]).
pub const INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE: &str = "integration_local_permission_native";

/// How long a node waits on macOS's own question
/// ([`IntegrationOp::LocalPermissionAsk`]) for the owner to answer it.
pub const LOCAL_PERMISSION_ASK_MOST_MS: u64 = 60_000;

/// The whole of a [`IntegrationOp::LocalPermissionAsk`] on its machine, the
/// looks before and after the question included: the hub waits longer.
pub const LOCAL_PERMISSION_ASK_DEADLINE_MS: u64 = 70_000;

/// What a check's reason holds where macOS has not asked yet: nothing was
/// refused, and only a [`IntegrationOp::LocalPermissionAsk`] moves it on.
/// Read by the hub and by the setup sheet (`isNotAskedReason`).
pub const LOCAL_PERMISSION_NOT_ASKED: &str = "has not asked for";

/// What a stdio MCP server's check calls the app on its machine that the
/// server only passes calls on to: its machine knows it by address alone
/// ([`local_app_closed`]), and the hub says its name ([`local_app_named`]).
const LOCAL_APP: &str = "The app it connects to";

/// Why a check of a server that passes calls on to an app on its own machine
/// (Burp Suite's) did not pass, where nothing listens at the app's address:
/// what to do, never the server's own log. "is not running" is what the hub
/// reads as an outage that may pass by itself, as any app closed is.
pub fn local_app_closed(at: &str) -> String {
    format!("{LOCAL_APP} is not running, or its server is off: nothing answers at {at}. Open it there, then test again")
}

/// [`local_app_closed`]'s words with the app's `name` in them; any other
/// reason as it is.
pub fn local_app_named(reason: String, name: &str) -> String {
    match reason.strip_prefix(LOCAL_APP) {
        Some(rest) => format!("{name}{rest}"),
        None => reason,
    }
}

/// The owner's one click that opens a pane of Privacy & Security on a Mac
/// of the owner's ([`IntegrationOp::OpenPrivacyPane`]): answered once and
/// never kept for a replay (a replay would open it with nobody watching).
pub const OPEN_PRIVACY_PANE_COMMAND: &str = "integration.open_privacy_pane";

/// A pane of System Settings › Privacy & Security a node may open: a closed
/// list, each mapped to its address in the node's own code. Never an
/// address or a path from a client or a hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalPermissionPane {
    Calendars,
    Reminders,
    FullDiskAccess,
    Automation,
    /// A pane from a newer hub or client: refused.
    #[serde(other)]
    Unknown,
}
/// The node copies kept secrets from one of its profiles to another by
/// itself ([`IntegrationOp::ProfileSecretCopy`]): the values never cross the
/// wire. A node without it is never sent one
/// ([`IntegrationOp::needs_profile_secret_copy_feature`]).
pub const INTEGRATION_PROFILE_SECRET_COPY_FEATURE: &str = "integration_profile_secret_copy";

/// The owner's one click that sets a profile's secrets up from another
/// built-in's connected profile (a manifest's
/// `auth.providers[].import_from`): copied on the machine that keeps both
/// ([`IntegrationOp::ProfileSecretCopy`]), or handed to it by the hub, which
/// keeps an OAuth client's. Never a secret's value in it or its answer;
/// answered once and never kept for a replay.
pub const PROFILE_IMPORT_COMMAND: &str = "integration.profile_import";

/// Where a node reads a built-in way's secret from: a closed list of
/// importers the node carries in its own code, never a path or a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalSecretSource {
    /// The Flighty app for macOS: its account token from its own database
    /// in its sandbox container, read-only.
    FlightyMacosApp,
    /// A source from a newer hub: refused.
    #[serde(other)]
    Unknown,
}

impl LocalSecretSource {
    /// The one variable its secret is kept as.
    pub fn env(self) -> Option<&'static str> {
        match self {
            Self::FlightyMacosApp => Some("FLIGHTY_TOKEN"),
            Self::Unknown => None,
        }
    }
}

/// The node looks for a sign-in a built-in's own CLI or app already keeps on
/// that machine ([`IntegrationOp::LocalSigninDetect`]) and, on the owner's
/// one click, takes a copy into a profile once the integration's live check
/// passes with it ([`IntegrationOp::ProfileLocalSigninAdopt`]), unless the
/// owner cancels it first ([`IntegrationOp::ProfileLocalSigninCancel`]). A
/// node without it is never sent any of them
/// ([`IntegrationOp::needs_local_signin_adopt_feature`]).
pub const INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE: &str = "integration_local_signin_adopt";

/// The product feature (`feat:local_signin_adopt`) the hub offers these
/// commands under: unsaid, it refuses them.
pub const LOCAL_SIGNIN_ADOPT_PRODUCT_FEATURE: &str = "local_signin_adopt";

/// Looks for a sign-in already on a machine, for the owner's Connect sheet:
/// reads, keeps nothing, and is never kept for a replay.
pub const LOCAL_SIGNIN_DETECT_COMMAND: &str = "integration.local_signin_detect";
/// The owner's one click that uses it: answered once and never kept for a
/// replay (a replay would copy a sign-in with nobody watching).
pub const PROFILE_LOCAL_SIGNIN_ADOPT_COMMAND: &str = "integration.profile_local_signin_adopt";
/// That click canceled while its check still runs: the profile keeps what it
/// had. Never kept for a replay either: it is of the one press it names.
pub const PROFILE_LOCAL_SIGNIN_CANCEL_COMMAND: &str = "integration.profile_local_signin_cancel";

/// Whether `attempt` may name one press of "Use existing sign-in" (the
/// sheet's own random word for it, so a cancel stops that press and no
/// other): 8 to 64 letters, digits and hyphens.
pub fn local_signin_attempt_ok(attempt: &str) -> bool {
    (8..=64).contains(&attempt.len()) && attempt.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Whose sign-in a node may look for on its machine: a closed list, each
/// one's files known to the node's own code. Never a path from a client or
/// a hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalSigninSource {
    AwsLocalConfig,
    GithubLocalConfig,
    CloudflareLocalConfig,
    GcpLocalConfig,
    VercelLocalConfig,
    FlyctlLocalConfig,
    RailwayLocalConfig,
    NetlifyLocalConfig,
    HerokuLocalConfig,
    PlanetscaleLocalConfig,
    /// The machine's own Tailscale: nothing is copied.
    TailscaleLocalDaemon,
    /// The Dia app: looked for, never adopted (it signs in by macOS's own
    /// permission).
    DiaLocalApp,
    /// A source from a newer hub or client: refused.
    #[serde(other)]
    Unknown,
}

impl LocalSigninSource {
    pub const ALL: [LocalSigninSource; 12] = [
        Self::AwsLocalConfig,
        Self::GithubLocalConfig,
        Self::CloudflareLocalConfig,
        Self::GcpLocalConfig,
        Self::VercelLocalConfig,
        Self::FlyctlLocalConfig,
        Self::RailwayLocalConfig,
        Self::NetlifyLocalConfig,
        Self::HerokuLocalConfig,
        Self::PlanetscaleLocalConfig,
        Self::TailscaleLocalDaemon,
        Self::DiaLocalApp,
    ];

    /// The one built-in it is for, by catalog id.
    pub fn integration_id(self) -> Option<&'static str> {
        Some(match self {
            Self::AwsLocalConfig => "aws",
            Self::GithubLocalConfig => "github",
            Self::CloudflareLocalConfig => "cloudflare",
            Self::GcpLocalConfig => "gcp",
            Self::VercelLocalConfig => "vercel",
            Self::FlyctlLocalConfig => "flyctl",
            Self::RailwayLocalConfig => "railway",
            Self::NetlifyLocalConfig => "netlify",
            Self::HerokuLocalConfig => "heroku",
            Self::PlanetscaleLocalConfig => "planetscale",
            Self::TailscaleLocalDaemon => "tailscale",
            Self::DiaLocalApp => "dia",
            Self::Unknown => return None,
        })
    }

    /// The source a built-in's sign-in is looked for in, if any.
    pub fn of_integration(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.integration_id() == Some(id))
    }

    /// What it is, as the sheet names it.
    pub fn label(self) -> &'static str {
        match self {
            Self::AwsLocalConfig => "AWS CLI",
            Self::GithubLocalConfig => "GitHub CLI",
            Self::CloudflareLocalConfig => "Cloudflare CLI",
            Self::GcpLocalConfig => "Google Cloud CLI",
            Self::VercelLocalConfig => "Vercel CLI",
            Self::FlyctlLocalConfig => "Fly.io CLI",
            Self::RailwayLocalConfig => "Railway CLI",
            Self::NetlifyLocalConfig => "Netlify CLI",
            Self::HerokuLocalConfig => "Heroku CLI",
            Self::PlanetscaleLocalConfig => "PlanetScale CLI",
            Self::TailscaleLocalDaemon => "Tailscale",
            Self::DiaLocalApp => "Dia",
            Self::Unknown => "",
        }
    }

    /// The way in an adopted profile signs in with, where the integration
    /// has more than one.
    pub fn provider(self) -> Option<&'static str> {
        match self {
            Self::AwsLocalConfig => Some("access_key"),
            Self::CloudflareLocalConfig => Some("oauth"),
            _ => None,
        }
    }

    /// Whether a click may adopt it. Dia's own setup asks macOS instead.
    pub fn adopts(self) -> bool {
        !matches!(self, Self::DiaLocalApp | Self::Unknown)
    }

    /// The variables its copy may be sealed as: nothing else is ever kept.
    pub fn sealed_envs(self) -> &'static [&'static str] {
        match self {
            Self::AwsLocalConfig => &AWS_SSO_CREDENTIAL_ENVS,
            Self::FlyctlLocalConfig => &["FLY_API_TOKEN"],
            Self::RailwayLocalConfig => &["RAILWAY_API_TOKEN"],
            Self::NetlifyLocalConfig => &["NETLIFY_AUTH_TOKEN"],
            Self::HerokuLocalConfig => &["HEROKU_API_KEY"],
            _ => &[],
        }
    }

    /// Variables a profile's own typed values go in that would stand
    /// against an adopted sign-in: a profile that sets one is never adopted
    /// into.
    pub fn typed_envs(self) -> &'static [&'static str] {
        match self {
            Self::AwsLocalConfig => &["AWS_ACCESS_KEY_ID"],
            Self::PlanetscaleLocalConfig => &["PLANETSCALE_SERVICE_TOKEN_ID"],
            _ => &[],
        }
    }
}

/// What more a node says of a sign-in it found: a closed list, never words
/// of a program's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LocalSigninDetail {
    /// Short-lived keys, which end by themselves.
    Temporary,
    /// The machine's own service, running and signed in.
    Running,
    /// The app is on the machine, never opened by this person yet.
    Installed,
    /// The app is on the machine and has been set up.
    SetUp,
    #[serde(other)]
    Unknown,
}

/// Why a sign-in was not adopted: a closed list, so neither a program's
/// output nor a path ever leaves the machine. Nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalSigninFault {
    /// Not there any more, or not one this node takes.
    NotFound,
    /// There, and refused: a link, not a plain file, too large, another
    /// person's, or open to others to change.
    Unreadable,
    /// The service said in the live check that the sign-in is over: expired
    /// or revoked.
    Rejected,
    /// The live check could not reach the service.
    Unreachable,
    /// The live check did not finish for another reason (the service failed
    /// or was asked too often, the program did not run): nothing is said of
    /// the sign-in.
    CheckFailed,
    /// The integration's program is not on the machine.
    NotInstalled,
    /// The check passed and the copy could not be kept.
    NotKept,
    /// The profile was removed meanwhile.
    Removed,
    /// The owner canceled it meanwhile.
    Cancelled,
    /// Not a source this node adopts, or not this integration's.
    Unsupported,
    #[serde(other)]
    Unknown,
}

/// An account's name a CLI keeps, made safe to show: no control or
/// direction characters, spaces folded, at most [`ACCOUNT_LABEL_MOST`]
/// characters; none for a path or anything that reads like a token. An
/// address (`jane.doe@mail.example.com`) is kept, dots and all.
pub fn local_signin_account(raw: &str) -> Option<String> {
    let invisible = |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let cleaned: String = raw.chars().map(|c| if invisible(c) { ' ' } else { c }).collect();
    let folded = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if folded.is_empty() || folded.chars().count() > ACCOUNT_LABEL_MOST || folded.contains(['/', '\\']) {
        return None;
    }
    let address = folded.split_once('@').is_some_and(|(who, at)| !who.is_empty() && at.contains('.') && !at.contains('@') && !folded.contains(' '));
    let token_like = folded.starts_with("eyJ") || (!folded.contains(' ') && (folded.matches('.').count() >= 2 || folded.len() > 40));
    (address || !token_like).then_some(folded)
}

/// The most characters of an account's name a machine says back after an
/// import ([`IntegrationResult::SecretImported`]).
pub const ACCOUNT_LABEL_MOST: usize = 80;

/// The `appdrop` package the node's driver runs, pinned as its manifest
/// pins it: no other version is ever imported.
pub const APPDROP_PACKAGE: &str = "appdrop";
pub const APPDROP_VERSION: &str = "0.14.1";
/// The manifest's id: the installs' folder of `appdrop`.
pub const APPDROP_PLUGIN_ID: &str = "dev.pill.appdrop";
/// The one server builds go to and crash reports come from: never a
/// caller's, an environment's or a CLI flag's.
pub const APPDROP_ORIGIN: &str = "https://appdrop.app";
/// The largest build AppDrop takes (its server's own limit).
pub const APPDROP_MAX_BYTES: u64 = 500 * 1024 * 1024;
/// The largest build sent in one `PUT`; a larger one goes in parts.
pub const APPDROP_SINGLE_UPLOAD_BYTES: u64 = 90 * 1024 * 1024;
/// One part of a larger build.
pub const APPDROP_PART_BYTES: u64 = 50 * 1024 * 1024;
/// The largest icon a build's metadata carries (AppDrop's own limit).
pub const APPDROP_ICON_MAX_BYTES: usize = 512 * 1024;
/// The longest the hub may take over one `integration_appdrop_publish`:
/// the pinned package installed (17 min), the build read (12 min) and
/// uploaded (60 min), each with its grace, and AppDrop's API calls.
pub const APPDROP_PUBLISH_MOST_MS: u64 = (17 + 12 + 60 + 3) * 60 * 1000;
/// The longest upload token taken.
pub const APPDROP_TOKEN_MOST: usize = 4096;

/// AppDrop's one-time upload token, on its way from the hub to the node
/// that uploads the build: never printed (`Debug` says `[REDACTED]`), and
/// handed to the node's driver on its stdin alone (never in its arguments
/// or environment).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppDropUploadToken(String);

impl AppDropUploadToken {
    /// A token as AppDrop gave it: some text, no whitespace or control
    /// characters, at most [`APPDROP_TOKEN_MOST`] bytes.
    pub fn new(token: impl Into<String>) -> Result<AppDropUploadToken, String> {
        let token = token.into();
        appdrop_token_check(&token)?;
        Ok(AppDropUploadToken(token))
    }

    /// The token itself: only for the driver's stdin.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for AppDropUploadToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppDropUploadToken([REDACTED])")
    }
}

impl std::fmt::Display for AppDropUploadToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Whether `token` is one an upload takes.
pub fn appdrop_token_check(token: &str) -> Result<(), String> {
    if token.is_empty() || token.len() > APPDROP_TOKEN_MOST || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("AppDrop's upload token is not one an upload takes".into());
    }
    Ok(())
}

/// Whether `id` is an AppDrop drop's id: ten lowercase letters or digits,
/// as its links write it (`https://appdrop.app/d/<id>`).
pub fn appdrop_drop_id_ok(id: &str) -> bool {
    id.len() == 10 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// Where a build goes up: an iPhone app's `.ipa` (`/ipa`), or any other
/// kind's file (`/file`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppDropEndpointKind {
    Ipa,
    File,
}

impl AppDropEndpointKind {
    /// The endpoint for a build of `artifact_type` (AppDrop's own
    /// `artifactType`: `ipa` for an iPhone app, else a file).
    pub fn of_artifact(artifact_type: &str) -> AppDropEndpointKind {
        if artifact_type == "ipa" {
            AppDropEndpointKind::Ipa
        } else {
            AppDropEndpointKind::File
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            AppDropEndpointKind::Ipa => "ipa",
            AppDropEndpointKind::File => "file",
        }
    }
}

/// What the node read of a build, offline, with the pinned package's own
/// parsers: nothing secret. `size_bytes` is what would go up (an `.ipa`
/// without the Mac metadata iOS refuses; a Mac `.app` zipped).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppDropMetadata {
    pub name: String,
    pub bundle_id: String,
    /// `ios`, `android` or `macos`.
    pub platform: String,
    /// The build number (`CFBundleVersion`, `versionCode`).
    pub version: String,
    /// The version people see (`CFBundleShortVersionString`, `versionName`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_version: Option<String>,
    /// The app's icon, a PNG in base64, at most [`APPDROP_ICON_MAX_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_base64: Option<String>,
    /// AppDrop's `artifactType`: `ipa`, `apk`, `aab`, `apks`, `macos-zip`,
    /// `macos-dmg` or `macos-pkg`.
    pub artifact_type: String,
    #[serde(default)]
    pub vision_os: bool,
    pub size_bytes: u64,
    /// The build's file name, never its folder.
    pub filename: String,
    /// What a build is called beside others of its link when none is
    /// given: its folder's git branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// The longest a live sign-in session runs before its machine ends it
/// ([`OwnerStepSessionState::Expired`]): a device code's own 15 minutes.
pub const OWNER_STEP_SESSION_MAX_MS: u64 = 900_000;
/// The longest one poll of a session waits for something new.
pub const OWNER_STEP_POLL_WAIT_MOST_MS: u64 = 5_000;
/// How long a running session goes unpolled before its machine ends it
/// ([`OwnerStepSessionState::Cancelled`]): the screen that watched it is
/// gone (closed, crashed, offline). Five minutes: a phone or a tablet
/// suspends Pill's page while the owner signs in in another app. Once a
/// code is shown, the session waits as long as the code works
/// ([`owner_step_idle_limit_ms`]).
pub const OWNER_STEP_IDLE_EXPIRE_MS: u64 = 300_000;
/// The most live sign-in sessions one machine runs at once.
pub const OWNER_STEP_CONCURRENT_MOST: usize = 8;
/// The longest a session's id may be.
pub const OWNER_STEP_SESSION_ID_MOST: usize = 64;
/// The most of a session's printed output its machine keeps for the polls
/// still to come; older pieces go first.
pub const OWNER_STEP_RETAINED_MOST: usize = 64 * 1024;
/// The longest a one-time code shown to the owner may be.
pub const OWNER_STEP_CODE_MOST: usize = 32;
/// The longest code an owner may paste back to finish a sign-in, in bytes.
pub const OWNER_STEP_PASTED_CODE_MOST: usize = 4096;
/// The one argument of a sign-in's second step (`auth.login_complete_args`)
/// the pasted code goes in: filled in on the machine that runs it alone.
pub const OWNER_STEP_CODE_ARG: &str = "{code}";
/// The fewest and the most characters of a session's short name
/// ([`OwnerStepParsed::session_hint`]).
pub const OWNER_STEP_HINT_LEAST: usize = 4;
pub const OWNER_STEP_HINT_MOST: usize = 16;
/// The most lines a QR drawn in text may take.
pub const OWNER_STEP_QR_LINES_MOST: usize = 128;
/// The fewest lines a QR drawn in text takes.
pub const OWNER_STEP_QR_LINES_LEAST: usize = 8;
/// The most bytes a QR drawn in text may take.
pub const OWNER_STEP_QR_BYTES_MOST: usize = 16 * 1024;
/// The longest a QR's own payload, printed as one line, may be.
pub const OWNER_STEP_QR_PAYLOAD_MOST: usize = 1024;
/// The longest answer to a session's prompt, in bytes.
pub const OWNER_STEP_INPUT_MOST: usize = 512;
/// The longest hint, delivery or error a prompt says, in characters.
pub const OWNER_STEP_PROMPT_TEXT_MOST: usize = 200;
/// The most characters of why a live sign-in ended.
pub const OWNER_STEP_ERROR_TEXT_MOST: usize = 1_000;

/// How long a running session may go unpolled before its machine ends it:
/// `idle_ms` ([`OWNER_STEP_IDLE_EXPIRE_MS`]); once a one-time code or the
/// page to approve on is shown, as long as it works (`expires_in_secs`,
/// else a device code's usual 15 minutes), never longer than a session runs
/// ([`OWNER_STEP_SESSION_MAX_MS`]). The owner is approving it elsewhere,
/// maybe with Pill's page asleep on a phone.
pub fn owner_step_idle_limit_ms(idle_ms: u64, parsed: &OwnerStepParsed) -> u64 {
    if !parsed.sends_owner_away() {
        return idle_ms;
    }
    let code = parsed.expires_in_secs.unwrap_or(OWNER_STEP_SESSION_MAX_MS / 1000).saturating_mul(1000).min(OWNER_STEP_SESSION_MAX_MS);
    idle_ms.max(code)
}
/// The feature that says a node writes a run's own config file from the
/// profile's kept secrets ([`IntegrationRunSpec::secret_config_file`]): a
/// `0600` file in a folder made for that run alone, its path put after the
/// manifest's flag (`cntb --config <file>`), wiped when the run ends. A node
/// without it is never sent one: an older node would drop the file without
/// a word, and the tool would read its owner's own config (`~/.cntb.yaml`)
/// in its place. The hub says to update that machine.
pub const INTEGRATION_SECRET_CONFIG_FILE_FEATURE: &str = "integration_secret_config_file";

/// The feature that says a node points `HOME` at the profile's own folder
/// on macOS too where a run asks for it
/// ([`IntegrationRunSpec::isolate_home`]). A node without it is never sent
/// such a run: an older node would drop the ask without a word, and on
/// macOS the tool would read and write its owner's own home
/// (`~/.cache/cntb/token`) in its place. The hub says to update that
/// machine.
pub const INTEGRATION_ISOLATE_HOME_FEATURE: &str = "integration_isolate_home";

/// The feature that says a node pipes an agent's run its own standard input
/// ([`IntegrationOp::Exec`]'s `stdin`, at most [`EXEC_STDIN_MOST`] bytes),
/// then closes it: `gh api --input -`, `gh pr create --body-file -`,
/// `gh secret set`. Always said ([`crate::wire::WIRE_FEATURES`]); a node
/// without it is never sent one ([`IntegrationOp::needs_exec_stdin_feature`]):
/// an older node would drop the input without a word and run the program on
/// an empty one. The hub says to update that machine.
pub const INTEGRATION_EXEC_STDIN_FEATURE: &str = "integration_exec_stdin";

/// `integration_exec_output_file`: the node runs an
/// [`IntegrationOp::Exec`] with `raw_stdout` set by giving back its
/// standard output as bytes, scrubbed byte for byte of every secret's form
/// and binary-safe ([`IntegrationRunOutput::stdout_base64`]), up to
/// [`EXEC_OUTPUT_FILE_INLINE_MOST`], so the hub writes them to a file in the
/// calling thread's own folder (`integration_exec`'s `output_file`). A node
/// without it is never sent one: an older node would drop `raw_stdout` and
/// give back lossy text.
pub const INTEGRATION_EXEC_OUTPUT_FILE_FEATURE: &str = "integration_exec_output_file";

/// `integration_exec_output_file_stream`: the node gives back a run's
/// standard output past [`EXEC_OUTPUT_FILE_INLINE_MOST`], up to
/// [`EXEC_OUTPUT_FILE_MOST`], by keeping it, already scrubbed, in a private
/// file of its own ([`IntegrationRunOutput::stdout_spool`]) that the hub
/// reads a piece at a time ([`IntegrationOp::ReadOutputPiece`]). A node
/// without it is never asked for more than the inline most, nor for a
/// piece: an older node would cut the output at 8 MiB.
pub const INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE: &str = "integration_exec_output_file_stream";

/// The most entries a run's secret config file holds.
pub const SECRET_CONFIG_ENTRIES_MOST: usize = 32;
/// The longest one of its keys may be.
pub const SECRET_CONFIG_KEY_MOST: usize = 64;
/// The most a rendered secret config file may hold.
pub const SECRET_CONFIG_FILE_BYTES_MOST: usize = 64 * 1024;

/// The most dot paths a probe's JSON check (`auth.test_json_match`) holds.
pub const EXPECT_JSON_MOST: usize = 8;
/// The longest one of its dot paths may be.
pub const EXPECT_JSON_PATH_MOST: usize = 128;
/// The longest text value it may expect.
pub const EXPECT_JSON_STRING_MOST: usize = 256;
/// The most patterns of its own an integration's output redaction names.
pub const REDACTION_PATTERNS_MOST: usize = 8;
/// What a card number or security code is put as, wherever it is found.
pub const CARD_REDACTED: &str = "[redacted]";
/// How much more of a run's output is read past its cap where it is
/// redacted: a card number or code that straddles the cap is read whole and
/// scrubbed before the output is cut ([`trim_cut_edges`]).
pub const REDACTION_HEADROOM: usize = 256;
/// How far from a cut edge [`trim_cut_edges`] looks for a place to cut.
pub const REDACTION_EDGE: usize = 128;

/// The longest an [`McpProbeTool`]'s name may be (the MCP spec's own).
pub const MCP_TOOL_NAME_MOST: usize = 128;
/// The most an [`McpProbeTool`]'s arguments may take, as JSON.
pub const MCP_TOOL_ARGUMENTS_MOST: usize = 4 * 1024;

/// How long a run may take when the caller says nothing.
pub const EXEC_TIMEOUT_DEFAULT_MS: u64 = 120_000;
/// The longest a run may take.
pub const EXEC_TIMEOUT_MOST_MS: u64 = 600_000;
/// How much of each of stdout and stderr comes back when the caller says
/// nothing.
pub const EXEC_OUTPUT_DEFAULT: usize = 64 * 1024;
/// The most of each a caller may ask for (`output_kb`): an Actions run's
/// failed logs or a large pull request's diff whole.
pub const EXEC_OUTPUT_ASKED_MOST: usize = 1024 * 1024;
/// The most bytes a caller may pipe to a run's standard input (`stdin`).
pub const EXEC_STDIN_MOST: usize = 512 * 1024;
/// The most of each of stdout and stderr that ever comes back.
pub const EXEC_OUTPUT_MOST: usize = 4 * 1024 * 1024;
/// The most standard output a run written to a file (`output_file`,
/// [`IntegrationOp::Exec`]'s `raw_stdout`) gives back in its own answer
/// ([`IntegrationRunOutput::stdout_base64`]): 8 MiB, whose base64 (about
/// 10.7 MiB) beside at most [`EXEC_OUTPUT_DEFAULT`] of standard error stays
/// under a node line's 16 MiB frame. More is read a piece at a time
/// ([`IntegrationRunOutput::stdout_spool`]).
pub const EXEC_OUTPUT_FILE_INLINE_MOST: usize = 8 * 1024 * 1024;
/// The most it gives back at all: 64 MiB, as much as a file the hub saves
/// or a deliverable holds.
pub const EXEC_OUTPUT_FILE_MOST: usize = 64 * 1024 * 1024;
/// The most one [`IntegrationOp::ReadOutputPiece`] gives back: one chunk of
/// a staged save ([`crate::node_files::STAGE_CHUNK_MOST`]).
pub const EXEC_OUTPUT_PIECE_MOST: u64 = 1 << 20;
/// A run written to a file, its size not asked: all it may give.
pub const EXEC_OUTPUT_FILE_DEFAULT: usize = EXEC_OUTPUT_FILE_MOST;
/// The most arguments a caller may pass.
pub const ARGV_MOST: usize = 256;
/// The most bytes all of a caller's arguments may hold together.
pub const ARGV_BYTES_MOST: usize = 64 * 1024;
/// How long a one-time pairing link lasts when the manifest says nothing.
pub const PAIR_TTL_DEFAULT_SECS: u64 = 300;
/// How long one step of an extension's setup may take.
pub const PAIR_STEP_MS: u64 = 20_000;
/// Secrets shorter than this are not scrubbed: they would mangle ordinary
/// words (the plugin runner's own floor).
pub const MIN_SECRET_LEN: usize = 6;
/// What a scrubbed secret becomes.
pub const REDACTED: &str = "[REDACTED]";
/// Stands for the profile's own folder on the hosting node, in
/// [`IntegrationRunSpec::prefix_args`] and [`IntegrationRunSpec::profile_env`].
pub const PROFILE_DIR: &str = "{profile_dir}";
/// Stands for the session a smoke test opened, in its cleanup's arguments.
pub const SESSION_ID: &str = "{session_id}";
/// The profile an integration with no profiles runs as.
pub const DEFAULT_PROFILE: &str = "default";
/// Stands for one paired browser, in `pair_replace_args`, `revoke_one_args`
/// and a smoke test run for one browser.
pub const BROWSER_ID: &str = "{browser_id}";
/// Stands for the folder every profile of an integration on the hosting
/// machine shares (`profiles.config_dir_scope: per_machine`):
/// `<data>/integrations/<integration>/shared`.
pub const SHARED_DIR: &str = "{shared_dir}";
/// That shared folder's own name.
pub const SHARED: &str = "shared";
/// The longest pattern a pairing link is found and scrubbed with.
pub const LINK_PATTERN_MOST: usize = 512;
/// How a refusal for an argument that is missing or not one a helper names
/// begins: the screen asked for something it must name or name otherwise
/// (a smoke test that names `{browser_id}` with no browser given).
pub const INVALID_ARG: &str = "invalid_arg";
/// The longest a helper's browser or session id may be.
pub const ARG_ID_MOST: usize = 128;
/// The longest address an owner's store link or a probe may be.
pub const URL_MOST: usize = 2048;

/// Forced on every run, over anything the manifest says.
pub const TELEMETRY_BASELINE: &[(&str, &str)] = &[("DO_NOT_TRACK", "1"), ("NO_UPDATE_NOTIFIER", "1"), ("OTEL_SDK_DISABLED", "1"), ("DISABLE_TELEMETRY", "1")];

/// What the node points inside a profile's folder on every run, with the
/// folder each lives in: no profile's tool reads or writes the person's own
/// `~/.config` or another profile's files.
pub const ISOLATED_ENV: &[(&str, &str)] = &[
    ("XDG_CONFIG_HOME", "config"),
    ("XDG_DATA_HOME", "data"),
    ("XDG_CACHE_HOME", "cache"),
    ("XDG_STATE_HOME", "state"),
    ("TMPDIR", "tmp"),
    ("BAKU_RUNTIME_DIR", "run"),
];

/// `HOME`, pointed inside the profile's folder on Linux. On macOS it is
/// left alone (`rules` §3): `~/Library` (iMessage's database) and the login
/// Keychain are found from it, and a made-up one raises Keychain dialogs on
/// the owner's screen. Only a run that asks for it
/// ([`IntegrationRunSpec::isolate_home`]) has its own there too.
pub const ISOLATED_HOME: (&str, &str) = ("HOME", "home");

/// Whether `HOME` is pointed into the profile on this system for every
/// run, one that does not ask for it ([`IntegrationRunSpec::isolate_home`])
/// included.
pub const fn isolates_home() -> bool {
    !cfg!(target_os = "macos")
}

/// Git's global config, pointed at `config/gitconfig` in the profile's
/// folder on every run: no tool's `git` reads or writes the person's own.
pub const GIT_CONFIG_GLOBAL: (&str, &str) = ("GIT_CONFIG_GLOBAL", "config/gitconfig");

/// The only ambient variables a program inherits from the node.
pub const PASSTHROUGH_ENV: &[&str] = &["PATH", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TZ", "SSL_CERT_FILE", "SSL_CERT_DIR"];

// ------------------------------------------------------------------ orders

/// What one run is, as the hub worked it out from the manifest and the
/// thread's access. Nothing in it is secret.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationRunSpec {
    /// The catalog's id: `github`, `docker`, `your-browser`.
    pub integration_id: String,
    /// The profile's slug: its folder on the hosting node
    /// ([`profile_key_check`]); [`DEFAULT_PROFILE`] for an integration with
    /// no profiles.
    pub profile: String,
    /// The program, a bare name (`gh`): the node runs its own install of
    /// it, never one the hub names by path.
    pub program: String,
    /// The manifest's `runtime.args`, always first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixed_args: Vec<String>,
    /// The profile's flag and its value (`--config-dir {profile_dir}`),
    /// after `fixed_args`: never read as a subcommand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefix_args: Vec<String>,
    /// The caller's arguments, last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub argv: Vec<String>,
    /// The caller is not on the hosting machine (another machine, a cloud
    /// sandbox, an Isolated VM): the run is held in an empty folder of its
    /// own, and no word of the caller's may name a path out of it
    /// ([`escapes`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proxied: bool,
    /// The manifest's opt-out switches (`GH_PROMPT_DISABLED=1`): the
    /// telemetry baseline, the isolation and the secrets all win over them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_defaults: BTreeMap<String, String>,
    /// The profile's own variables (a config folder, a keychain
    /// namespace), [`PROFILE_DIR`] standing for its folder.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profile_env: BTreeMap<String, String>,
    /// The variables the profile's secrets go in, filled on the node from
    /// what it keeps for this profile; their values never travel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_envs: Vec<String>,
    /// Argument prefixes never run, checked again on the node on the exact
    /// vector it is about to run ([`blocked_prefix`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_subcommands: Vec<Vec<String>>,
    /// Flags a caller may never pass (`runtime.blocked_flags`), checked
    /// again on the node on the caller's own words ([`blocked_flag`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_flags: Vec<BlockedFlagRule>,
    /// Value prefixes no word of a caller's may start with
    /// (`runtime.blocked_arg_prefixes`: SeqKit's `|` and `http://`),
    /// checked again on the node on the caller's own words
    /// ([`blocked_arg_prefix`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_arg_prefixes: Vec<String>,
    /// Substrings no word of a caller's may hold anywhere
    /// (`runtime.blocked_arg_substrings`: Stripe's `${`, which its CLI
    /// expands mid-word from `.env` and the environment), checked again on
    /// the node on the caller's own words ([`blocked_arg_substring`]). Left
    /// out by an older hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_arg_substrings: Vec<String>,
    /// Flag values no caller may pass ending in a suffix
    /// (`runtime.blocked_flag_value_suffixes`: Pandoc's `-t ./wlua`, a
    /// custom Lua writer named without the dot), checked again on the node
    /// on the caller's own words ([`blocked_flag_value_suffix`]). Left out
    /// by an older hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_flag_value_suffixes: Vec<BlockedFlagValueSuffixRule>,
    /// No word of a caller's may be a dotted flag
    /// (`runtime.block_dotted_flags`: a `yargs` CLI reads `--sandbox.x=1` as
    /// a nested `sandbox` past every exact-name `blocked_flags` entry and
    /// pinned `runtime.args`), checked again on the node on the caller's
    /// own words ([`dotted_flag`]). Left out (`false`) by an older hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub block_dotted_flags: bool,
    /// A caller's flag passing a `blocked_flags` entry by another spelling
    /// is refused too (`runtime.normalize_blocked_flags`: a `yargs` CLI
    /// reads `--allowNet` and `--allow_net` as `--allow-net`), checked
    /// again on the node on the caller's own words
    /// ([`normalized_blocked_flag`]), and on the run's secret config file
    /// flag ([`secret_config_flag_override_normalized`]). Left out
    /// (`false`) by an older hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub normalize_blocked_flags: bool,
    /// A proxied caller's bare variable (`$HOME`, `--in=$AWS_CONFIG_FILE`,
    /// `-d$HOME`) is a host path too, not only one before a separator
    /// (`runtime.block_bare_env_vars`: Himalaya shell-expands its path
    /// arguments), checked on the hub and again on the node
    /// ([`escapes_with`]). Never on a run on the caller's own machine, and
    /// `$50`, `^foo$` and `{"$gt": 5}` still pass. Left out (`false`) by an
    /// older hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub block_bare_env_vars: bool,
    /// A proxied caller's single-colon scheme or coder aimed at a host path
    /// (`text:/etc/passwd`, `text://etc/passwd`, `concat:a|/etc/passwd`,
    /// `8BIM:/x`) is a host path too (`runtime.block_coder_paths`: FFmpeg
    /// and ImageMagick open one), checked on the hub and again on the node
    /// ([`escapes_with`]). Never on a run on the caller's own machine, and
    /// off elsewhere so a search's `path:/src` passes. Left out (`false`) by
    /// an older hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub block_coder_paths: bool,
    /// Flags whose value a proxied caller passes is never a path
    /// (`runtime.non_path_flags`: `gh`'s in-memory `--jq` filter and its
    /// `api` and read subcommands' `--template`), read by the proxied path
    /// check with fewer heuristics ([`proxied_escaping_word`]), on the hub
    /// and again on the node. Left out (empty) by an older hub: every word
    /// is held to the full check, so an older hub or node fails closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub non_path_flags: Vec<NonPathFlagRule>,
    /// Subcommands whose positional words are never a path
    /// (`runtime.non_path_positionals`: `gh search code /tx/info`), read by
    /// the proxied path check with fewer heuristics
    /// ([`proxied_escaping_word_with`]), on the hub and again on the node.
    /// Left out (empty) by an older hub and ignored by an older node: every
    /// such word is held to the full check (fail closed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub non_path_positionals: Vec<NonPathPositionalRule>,
    /// The manifest's pairing-link pattern (`auth.extension_pair.pair_link_regex`):
    /// every match is scrubbed from what any run of this integration gives
    /// back, its errors included (B0.7 P1-2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_link_regex: Option<String>,
    /// More variables pointed at folders of the profile's own
    /// (`profiles.extra_dir_envs`): each a relative path under it
    /// ([`profile_subdir_check`]), made `0700` before the run.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profile_dirs: BTreeMap<String, String>,
    /// Non-secret files written into the profile's folder before the
    /// program runs (`profiles.seed_files`), [`PROFILE_DIR`] in their content
    /// standing for its folder. Never a secret: the hub renders them from
    /// the manifest and the profile's own fields alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_files: Vec<SeedFile>,
    /// Those of [`Self::secret_envs`] a file is made for (`kind: file`): the
    /// variable names a `0600` file in a folder made for this run alone,
    /// never the profile's, removed when the run ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_secret_envs: Vec<String>,
    /// Arguments the profile's own values fill on a caller's matching
    /// subcommand (`profiles.arg_bindings`: Your Browser's `session start
    /// --browser <browser_id>`), put right after it ([`bind_args`]); the
    /// flag is one callers may never pass.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arg_bindings: Vec<ArgBinding>,
    /// The hosts a call from elsewhere may reach ([`Self::proxied`]), each
    /// as [`network_host_check`] says it (`api.github.com`,
    /// `*.amazonaws.com`): the manifest's `permissions.network`, and the
    /// public site or server a profile's own `url` or `host` field names.
    /// Checked again on the node, which reaches nothing else; none, and a
    /// proxied run reaches no network at all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_hosts: Vec<String>,
    /// The public address ranges a call from elsewhere may reach besides
    /// ([`Self::proxied`]), each as [`network_cidr_check`] says it
    /// (`149.154.160.0/20`): a built-in manifest's own
    /// `permissions.network_cidrs`, for a protocol that dials addresses, not
    /// names (Telegram's MTProto). At most [`NETWORK_CIDRS_MOST`]. Checked
    /// again on the node, which opens a tunnel to one on port 443 alone.
    /// Only to a node with [`INTEGRATION_EGRESS_CIDRS_FEATURE`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_cidrs: Vec<String>,
    /// The helper programs a call from elsewhere may run besides its own
    /// (the manifest's `runtime.exec_helpers`: `node` for a Node-based
    /// CLI), each a bare name ([`exec_helper_check`]), checked again on
    /// the node and found on its `PATH` as the program is: the file, its
    /// interpreter and loader, and the dedicated folder it was installed
    /// in, never a shared `bin` whole. Never a shell, a launcher, a remote
    /// shell, a network client, a package manager or the Keychain's tool.
    /// Left out (empty) for every run that names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exec_helpers: Vec<String>,
    /// The ports a call from elsewhere may tunnel to besides 443, on its
    /// [`Self::allowed_hosts`] alone (the manifest's `runtime.egress_ports`
    /// and the ports its profile's own `host` fields give), each held to
    /// TLS as it says ([`EgressPortSecurity`]). Checked on the hub and again
    /// on the node ([`egress_ports_check`]) for a call from elsewhere; a
    /// local run's network is not held, and reads none of it. Left out
    /// (empty) for every run that names none. Only to a node with
    /// [`INTEGRATION_EGRESS_PORTS_FEATURE`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub egress_ports: Vec<EgressPort>,
    /// Variables pointed at files of the profile's own
    /// (`profiles.file_envs`): each a relative path under it
    /// ([`profile_file_check`]). Only the file's folders are made (`0700`,
    /// never through a link); the file is the program's to write, and one
    /// that is a link or a folder is refused. Only to a node with
    /// [`INTEGRATION_RUNTIME_V3_FEATURE`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profile_files: BTreeMap<String, String>,
    /// What the integration's own output redaction scrubs from everything
    /// any of its runs gives back (`runtime.output_redaction`: card numbers
    /// and security codes), beside the profile's kept values. Only to a
    /// node with [`INTEGRATION_RUNTIME_V3_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_redaction: Option<OutputRedactionRule>,
    /// Those of [`Self::secret_envs`] the profile's chosen way requires
    /// (`auth.secrets` with `required: true`): an [`IntegrationOp::Exec`],
    /// [`IntegrationOp::Probe`], or [`OwnerStep::Probe`] refuses to run when
    /// any of these is missing or empty in the profile's kept secrets, instead
    /// of spawning the program unauthenticated (which on macOS could fall back
    /// to host `~/.netrc` / `$HOME`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_secret_envs: Vec<String>,
    /// The package folder a custom plugin's pinned script is in (the folder
    /// of its `pill-plugin.json` on the machine that keeps it): an
    /// interpreter's `./script` ([`pins_script`]) is found here alone, by
    /// its real path, never in the working or profile folder. The node
    /// checks it again (an absolute real folder, apart from pill's own,
    /// whose `pill-plugin.json` names this integration) before anything
    /// runs. None for every program that pins no script; left out by an
    /// older hub, and a `./script` run without it is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_dir: Option<String>,
    /// A config file the node writes for this run alone from the profile's
    /// kept secrets and its non-secret values (`profiles.secret_config_file`:
    /// Contabo's `cntb --config`), for a tool that reads its credentials
    /// from a file and never from its environment. Names only: a secret is
    /// its variable ([`SecretConfigValue::SecretEnv`]), filled on the node.
    /// Only to a node with [`INTEGRATION_SECRET_CONFIG_FILE_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_config_file: Option<SecretConfigFileSpec>,
    /// `HOME` is the profile's own folder ([`ISOLATED_HOME`]) on macOS too
    /// (`profiles.isolate_home`: Contabo's `cntb` keeps its token cache
    /// under `~/.cache` whatever `XDG_CACHE_HOME` says). Never for a program
    /// that needs the Keychain or `~/Library`. Only to a node with
    /// [`INTEGRATION_ISOLATE_HOME_FEATURE`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub isolate_home: bool,
    /// The profile signs in to AWS IAM Identity Center (`auth.aws_sso`):
    /// the node mints the role's short-lived credentials into
    /// [`AWS_SSO_CREDENTIAL_ENVS`] before the program runs, and runs the
    /// owner's sign-in and sign-out itself. Only to a node with
    /// [`INTEGRATION_AWS_SSO_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws_sso: Option<AwsSsoRun>,
    /// The profile signs in to Telegram (`auth.telegram_auth`): the node
    /// runs the owner's sign-in and sign-out itself, and gives the program
    /// its own Telegram app. Nothing secret is in it. Only to a node with [`INTEGRATION_TELEGRAM_AUTH_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telegram_auth: Option<TelegramAuthRun>,
    /// The owner's own sign-in runs at a terminal: its standard input and
    /// output on a pseudo-terminal, its standard error a pipe. Set by the
    /// hub only on a `browser_session` way's `auth.login_args`, which opens
    /// a window on the owner's own screen (uber-cli's `uber login` opens it
    /// only at a terminal), and on a `device_code` way's that asks for it
    /// (`auth.login_terminal`: `netlify login`, `heroku login`). Honoured by the node for an owner's step alone,
    /// never for an agent's run or a call from elsewhere. Left out
    /// (`false`) by an older hub; sent only to a node with
    /// [`INTEGRATION_OWNER_STEP_TERMINAL_FEATURE`] (an older one would run
    /// it on pipes).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    /// What the step prints before it waits for a key
    /// (`auth.login_terminal_enter_on`: Heroku's "Press any key"): once its
    /// output holds these words the node types one line end into its
    /// terminal, once, and nothing else ever. Only beside
    /// [`Self::terminal`], checked on both sides
    /// ([`terminal_enter_on_check`]), and only to a node with
    /// [`INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_enter_on: Option<String>,
    /// The owner's sign-in or sign-out is OAuth's device grant, run by the
    /// node itself (`auth.oauth` with a `device_url` and a `token_env`):
    /// set on those two steps alone, never on an agent's run or a check,
    /// which only read the token kept. Only to a node with
    /// [`INTEGRATION_OAUTH_DEVICE_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_device: Option<OauthDeviceRun>,
    /// The run may be given no standard input at all: a `read_only` run of
    /// a CLI whose manifest does not opt in
    /// (`runtime.allow_read_only_stdin`), since a tool reading a script or
    /// a request body from its standard input would otherwise act on words
    /// no `tier_subcommands.read_only` prefix ever saw. The hub refuses such
    /// a call before it reaches the node; the node refuses it again on any
    /// `stdin`, an empty one included. Left out (`false`) by an older hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disallow_stdin: bool,
    /// Whether the node looks up, once the run has ended well, the live view
    /// of the Browser Use cloud browser its Agent Browser session drives
    /// (`agent-browser` keeps it to itself) and gives it back in [`IntegrationRunOutput::live_view_url`]:
    /// on an agent's run alone ([`IntegrationOp::Exec`]), with the profile's
    /// own key, which never leaves the node. Best effort: it never changes
    /// the run. An older node ignores it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resolve_browser_use_live_view: bool,
}

/// The format a run's secret config file is written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretConfigFormat {
    /// Flat `"key": "value"` lines, every key and value double-quoted.
    #[default]
    Yaml,
    Json,
    Toml,
}

impl SecretConfigFormat {
    /// The file's extension (`config.yaml`).
    pub fn extension(self) -> &'static str {
        match self {
            SecretConfigFormat::Yaml => "yaml",
            SecretConfigFormat::Json => "json",
            SecretConfigFormat::Toml => "toml",
        }
    }
}

/// Where one entry of a secret config file gets its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretConfigValue {
    /// A kept secret, by its variable (one of the run's
    /// [`IntegrationRunSpec::secret_envs`], never a file secret's): the node
    /// fills it from what it keeps for the profile, and leaves the entry
    /// out while it is unset. Its value never travels.
    SecretEnv(String),
    /// A non-secret value the hub rendered from the profile's own fields
    /// or the manifest's presets (an account's client id or login).
    Literal(String),
}

/// A run's secret config file, as the hub planned it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretConfigFileSpec {
    /// The flag its path follows (`--config`, or `--config=` for an
    /// attached value): one callers may never pass
    /// ([`secret_config_flag_override`]).
    pub flag: String,
    #[serde(default)]
    pub format: SecretConfigFormat,
    /// Flat keys ([`secret_config_key_check`]) to their values.
    pub entries: BTreeMap<String, SecretConfigValue>,
}

impl SecretConfigFileSpec {
    /// The variables whose kept values fill it.
    pub fn secret_envs(&self) -> impl Iterator<Item = &str> {
        self.entries.values().filter_map(|value| match value {
            SecretConfigValue::SecretEnv(var) => Some(var.as_str()),
            SecretConfigValue::Literal(_) => None,
        })
    }

    /// The file's name in the run's own folder (`config.yaml`).
    pub fn file_name(&self) -> String {
        format!("config.{}", self.format.extension())
    }

    /// The words that point the tool at `path`: `--config <path>`, or
    /// `--config=<path>` for a flag that ends in `=`.
    pub fn flag_words(&self, path: &str) -> Vec<String> {
        match self.flag.strip_suffix('=') {
            Some(_) => vec![format!("{}{path}", self.flag)],
            None => vec![self.flag.clone(), path.to_owned()],
        }
    }
}

/// One profile's AWS IAM Identity Center parameters, as the hub planned
/// them from its fields: none of them secret.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwsSsoRun {
    /// The AWS access portal's address (`sso_start_url`): a public
    /// `https://` one ([`aws_sso_run_check`]).
    pub start_url: String,
    /// The region IAM Identity Center is in (`sso_region`).
    pub sso_region: String,
    /// The account the role is in (`sso_account_id`): 12 digits.
    pub account_id: String,
    /// The role (permission set) its runs use (`sso_role_name`).
    pub role_name: String,
    /// The client's registration scopes (`sso_registration_scopes`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registration_scopes: Vec<String>,
}

/// How a Telegram sign-in begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TelegramAuthMode {
    /// A QR scanned in the Telegram app on a phone.
    #[default]
    Qr,
    /// A phone number, then the code Telegram sends to it.
    Phone,
}

impl TelegramAuthMode {
    /// Its wire word.
    pub fn as_str(self) -> &'static str {
        match self {
            TelegramAuthMode::Qr => "qr",
            TelegramAuthMode::Phone => "phone",
        }
    }
}

/// A profile's Telegram sign-in, as the hub planned it: none of it secret.
/// It runs on the node's own Telegram app, never one the profile names
/// ([`INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramAuthRun {
    /// How the owner's sign-in begins; read by nothing else.
    #[serde(default)]
    pub mode: TelegramAuthMode,
}

/// The variable a Telegram app's API ID reaches `telegram-mcp` in.
pub const TELEGRAM_API_ID_ENV: &str = "TELEGRAM_API_ID";
/// The variable a Telegram app's API hash reaches it in.
pub const TELEGRAM_API_HASH_ENV: &str = "TELEGRAM_API_HASH";
/// The variable a signed-in account's session reaches it in: the whole
/// account, kept on the profile's machine alone.
pub const TELEGRAM_SESSION_STRING_ENV: &str = "TELEGRAM_SESSION_STRING";
/// What a Telegram sign-in is told on a machine that holds no app of Pill's:
/// one built from source without it.
pub const TELEGRAM_NO_DEFAULT_APP: &str = "This machine's Pill was built without Telegram sign-in. Install an official Pill build on it, or connect with a session string.";

/// Whether `id` is a Telegram app's API ID: 3 to 12 digits.
pub fn telegram_api_id_ok(id: &str) -> bool {
    (3..=12).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `hash` is a Telegram app's API hash: 32 lower-case hex digits.
pub fn telegram_api_hash_ok(hash: &str) -> bool {
    hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The variables an IAM Identity Center profile's role credentials reach
/// its program in, minted on the node and kept with its secrets there.
pub const AWS_SSO_CREDENTIAL_ENVS: [&str; 3] = ["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN"];
/// The longest start URL an IAM Identity Center profile names.
pub const AWS_SSO_START_URL_MOST: usize = 512;

/// Whether `region` is an AWS region's name: `us-east-1`, `eu-central-2`,
/// `us-gov-west-1`, `ap-southeast-7`.
pub fn aws_region_check(region: &str) -> Result<(), String> {
    let parts: Vec<&str> = region.split('-').collect();
    let ok = region.len() <= 32
        && parts.len() >= 3
        && parts[0].len() == 2
        && parts[0].bytes().all(|b| b.is_ascii_lowercase())
        && parts[1..parts.len() - 1].iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase()))
        && parts.last().is_some_and(|last| (1..=2).contains(&last.len()) && last.bytes().all(|b| b.is_ascii_digit()));
    if ok {
        Ok(())
    } else {
        Err(format!("{:?} is not an AWS region (us-east-1)", region.chars().filter(|c| !c.is_control()).take(32).collect::<String>()))
    }
}

/// Whether `scope` may be an IAM Identity Center registration scope:
/// 1 to 64 of lower-case letters, digits, `:`, `_`, `.` and `-`
/// (`sso:account:access`).
pub fn aws_sso_scope_check(scope: &str) -> Result<(), String> {
    if (1..=64).contains(&scope.len()) && scope.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b':' | b'_' | b'.' | b'-')) {
        Ok(())
    } else {
        Err(format!("registration scope {:?} is not 1 to 64 of a-z, 0-9, :, _, . and -", scope.chars().filter(|c| !c.is_control()).take(64).collect::<String>()))
    }
}

/// Whether `url` may be an AWS access portal's address: `https://`, at
/// most [`AWS_SSO_START_URL_MOST`] bytes, no user, port, query, fragment,
/// whitespace, control character or backslash, and a public name for its
/// host ([`network_host_check`]: never an address or this machine's own
/// network).
pub fn aws_sso_start_url_check(url: &str) -> Result<(), String> {
    let refused = |why: &str| Err(format!("the AWS access portal's address {why}"));
    if url.len() > AWS_SSO_START_URL_MOST || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return refused("is too long, or holds whitespace, a control character or a backslash");
    }
    let Some(rest) = url.strip_prefix("https://") else { return refused("is not https://") };
    if rest.contains(['?', '#']) {
        return refused("holds a query or a fragment");
    }
    let host = rest.split('/').next().unwrap_or_default();
    if host.contains(['@', ':']) {
        return refused("names a user or a port");
    }
    match network_host_check(host) {
        Ok(host) if !host.contains('*') => Ok(()),
        _ => refused("is not a public name"),
    }
}

/// An [`AwsSsoRun`], checked on both sides: its start URL
/// ([`aws_sso_start_url_check`]), region ([`aws_region_check`], never a
/// GovCloud or China one), a 12-digit
/// account, a role name of IAM's own characters (1 to 64 of letters,
/// digits and `+=,.@_-`), and 1 to 8 scopes ([`aws_sso_scope_check`]).
pub fn aws_sso_run_check(run: &AwsSsoRun) -> Result<(), String> {
    aws_sso_start_url_check(&run.start_url)?;
    aws_region_check(&run.sso_region)?;
    // Their sign-in services live under other names (`amazonaws.com.cn`)
    // and in their own partitions: refused plainly, never signed in to
    // the wrong one.
    if run.sso_region.starts_with("us-gov-") || run.sso_region.starts_with("cn-") {
        return Err("IAM Identity Center in AWS GovCloud (US) or China regions is not supported yet: connect with an access key".into());
    }
    if run.account_id.len() != 12 || !run.account_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("the AWS account is not 12 digits".into());
    }
    if !(1..=64).contains(&run.role_name.len()) || !run.role_name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'=' | b',' | b'.' | b'@' | b'_' | b'-')) {
        return Err("the AWS role name is not 1 to 64 of letters, digits and +=,.@_-".into());
    }
    if run.registration_scopes.is_empty() || run.registration_scopes.len() > 8 {
        return Err("an IAM Identity Center sign-in names 1 to 8 registration scopes".into());
    }
    for scope in &run.registration_scopes {
        aws_sso_scope_check(scope)?;
    }
    Ok(())
}

/// An OAuth device sign-in (RFC 8628) the node runs itself, as the hub
/// planned it from the manifest's own words: none of it secret (a public
/// client has no secret).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthDeviceRun {
    /// Where a code is asked for (`oauth.device_url`).
    pub device_url: String,
    /// Where the token is polled for (`oauth.token_url`).
    pub token_url: String,
    /// Where the token is revoked at a sign-out (`oauth.revoke_url`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoke_url: Option<String>,
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    /// The kept secret the access token is sealed under, and the variable
    /// it reaches the program in (`oauth.token_env`).
    pub token_env: String,
}

impl OauthDeviceRun {
    /// Its addresses, each with the manifest's name for it.
    pub fn urls(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [("device_url", Some(self.device_url.as_str())), ("token_url", Some(self.token_url.as_str())), ("revoke_url", self.revoke_url.as_deref())].into_iter().filter_map(|(name, url)| Some((name, url?)))
    }
}

/// The longest address an OAuth device sign-in names.
pub const OAUTH_DEVICE_URL_MOST: usize = 512;
/// The longest client id an OAuth device sign-in names.
pub const OAUTH_DEVICE_CLIENT_ID_MOST: usize = 256;
/// The most scopes an OAuth device sign-in asks for, and the longest one.
pub const OAUTH_DEVICE_SCOPES_MOST: usize = 32;
pub const OAUTH_DEVICE_SCOPE_MOST: usize = 128;
/// The longest [`IntegrationRunSpec::terminal_enter_on`].
pub const TERMINAL_ENTER_ON_MOST: usize = 64;

/// The host of an address the node itself calls for an OAuth device
/// sign-in: `https://`, at most [`OAUTH_DEVICE_URL_MOST`] bytes, no user,
/// port, query, fragment, whitespace, control character, backslash or
/// `{placeholder}`, and a public name ([`network_host_check`]).
pub fn oauth_device_url_host(url: &str) -> Result<String, String> {
    if url.len() > OAUTH_DEVICE_URL_MOST || !url.bytes().all(|b| b.is_ascii_graphic()) || url.contains(['\\', '{', '}']) {
        return Err("is too long, or holds whitespace, a control character, a backslash or a placeholder".into());
    }
    let Some(rest) = url.strip_prefix("https://") else { return Err("is not https://".into()) };
    if rest.contains(['?', '#']) {
        return Err("holds a query or a fragment".into());
    }
    let host = rest.split('/').next().unwrap_or_default();
    match network_host_check(host) {
        Ok(host) if !host.contains('*') => Ok(host),
        _ => Err("does not name a public host alone".into()),
    }
}

/// Whether `host` (lower case) is one `allowed` names
/// ([`network_host_check`]'s forms): itself, or a name under a `*.`
/// wildcard, never the wildcard's own domain.
pub fn network_host_covered(allowed: &[String], host: &str) -> bool {
    allowed.iter().any(|pattern| {
        let pattern = pattern.to_ascii_lowercase();
        match pattern.strip_prefix("*.") {
            Some(domain) => host.strip_suffix(domain).is_some_and(|under| under.len() > 1 && under.ends_with('.')),
            None => pattern == host,
        }
    })
}

/// An [`OauthDeviceRun`], checked on both sides: each address
/// ([`oauth_device_url_host`]) on a host `allowed` names (the manifest's
/// `permissions.network`), a client id of printable characters, at most
/// [`OAUTH_DEVICE_SCOPES_MOST`] scopes of RFC 6749's own characters, and a
/// variable a secret may reach a program in.
pub fn oauth_device_run_check(run: &OauthDeviceRun, allowed: &[String]) -> Result<(), String> {
    for (name, url) in run.urls() {
        let host = oauth_device_url_host(url).map_err(|why| format!("the sign-in's {name} {why}"))?;
        if !network_host_covered(allowed, &host) {
            return Err(format!("the sign-in's {name} is at {host}, which permissions.network does not name"));
        }
    }
    if !(1..=OAUTH_DEVICE_CLIENT_ID_MOST).contains(&run.client_id.len()) || !run.client_id.bytes().all(|b| b.is_ascii_graphic()) || run.client_id.contains(['{', '}']) {
        return Err(format!("the sign-in's client_id is not 1 to {OAUTH_DEVICE_CLIENT_ID_MOST} printable characters written out"));
    }
    if run.scopes.len() > OAUTH_DEVICE_SCOPES_MOST {
        return Err(format!("the sign-in asks for more than {OAUTH_DEVICE_SCOPES_MOST} scopes"));
    }
    if run.scopes.iter().any(|scope| !(1..=OAUTH_DEVICE_SCOPE_MOST).contains(&scope.len()) || !scope.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\')) {
        return Err(format!("the sign-in asks for a scope that is not 1 to {OAUTH_DEVICE_SCOPE_MOST} of OAuth's own characters"));
    }
    if !env_name_ok(&run.token_env) || env_reserved(&run.token_env) {
        return Err("the sign-in's token_env is not a variable a secret may be kept in".into());
    }
    Ok(())
}

/// Whether `text` may be a [`IntegrationRunSpec::terminal_enter_on`]: 1 to
/// [`TERMINAL_ENTER_ON_MOST`] printable ASCII characters, not all spaces.
pub fn terminal_enter_on_check(text: &str) -> Result<(), String> {
    if (1..=TERMINAL_ENTER_ON_MOST).contains(&text.len()) && text.bytes().all(|b| (b' '..=b'~').contains(&b)) && !text.trim().is_empty() {
        Ok(())
    } else {
        Err(format!("is not 1 to {TERMINAL_ENTER_ON_MOST} printable ASCII characters"))
    }
}

/// What an integration's output redaction scrubs (`runtime.output_redaction`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputRedactionRule {
    /// Kinds of data pill knows how to find ([`RedactionPreset`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<RedactionPreset>,
    /// The manifest's own regular expressions, each match put as
    /// [`CARD_REDACTED`] ([`output_redaction_check`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<String>,
}

/// A kind of data pill finds and scrubs itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedactionPreset {
    /// Payment card numbers and security codes ([`redact_payment_cards`]).
    PaymentCard,
}

impl RedactionPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            RedactionPreset::PaymentCard => "payment_card",
        }
    }
}

impl OutputRedactionRule {
    /// Whether it scrubs anything at all.
    pub fn is_empty(&self) -> bool {
        self.presets.is_empty() && self.patterns.is_empty()
    }
}

/// An output redaction's own shape, as the manifest's check and the node
/// both hold it: something to scrub, each preset once, at most
/// [`REDACTION_PATTERNS_MOST`] patterns of at most [`LINK_PATTERN_MOST`]
/// bytes, none empty. Whether each compiles, and never matches nothing, is
/// checked where it is compiled.
pub fn output_redaction_check(rule: &OutputRedactionRule) -> Result<(), String> {
    if rule.is_empty() {
        return Err("output_redaction names no preset and no pattern: leave it out".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    if let Some(twice) = rule.presets.iter().find(|preset| !seen.insert(**preset)) {
        return Err(format!("output_redaction names the preset {} twice", twice.as_str()));
    }
    if rule.patterns.len() > REDACTION_PATTERNS_MOST {
        return Err(format!("output_redaction names {} patterns: at most {REDACTION_PATTERNS_MOST}", rule.patterns.len()));
    }
    for pattern in &rule.patterns {
        if pattern.trim().is_empty() {
            return Err("output_redaction has an empty pattern".into());
        }
        if pattern.len() > LINK_PATTERN_MOST {
            return Err(format!("an output_redaction pattern is {} bytes: at most {LINK_PATTERN_MOST}", pattern.len()));
        }
    }
    Ok(())
}

/// One argument a profile's value fills, as the hub resolved it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgBinding {
    pub subcommand: Vec<String>,
    pub flag: String,
    /// The profile's value ([`arg_id_check`]): never a flag, a path or a
    /// secret. Empty: the profile has none yet, and a call that would be
    /// bound is refused.
    #[serde(default)]
    pub value: String,
    /// Not bound when the caller passes this flag (`--session`: a session
    /// already names its browser).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unless_flag: Option<String>,
}

impl IntegrationRunSpec {
    /// Whether it reaches the network: it names hosts or address ranges, or
    /// signs in to AWS IAM Identity Center, which the node renews itself
    /// before the run.
    pub fn reaches_network(&self) -> bool {
        !self.allowed_hosts.is_empty() || !self.allowed_cidrs.is_empty() || self.aws_sso.is_some()
    }

    /// Whether only a node with [`INTEGRATION_EGRESS_CIDRS_FEATURE`] may run
    /// it: a call from elsewhere that names address ranges. A local run's
    /// network is not held, so it needs nothing new.
    pub fn needs_egress_cidrs_feature(&self) -> bool {
        self.proxied && !self.allowed_cidrs.is_empty()
    }

    /// Whether only a node with [`INTEGRATION_SANDBOX_FEATURE`] may run it:
    /// a call from elsewhere, and nothing else.
    pub fn needs_sandbox_feature(&self) -> bool {
        self.proxied
    }

    /// Whether it carries what only a node with
    /// [`INTEGRATION_PROFILES_V2_FEATURE`] runs as it says.
    pub fn needs_profiles_v2_feature(&self) -> bool {
        !self.seed_files.is_empty()
            || !self.profile_dirs.is_empty()
            || !self.file_secret_envs.is_empty()
            || !self.arg_bindings.is_empty()
            || !self.required_secret_envs.is_empty()
            // A baseline switch said its tool's way (`DISABLE_TELEMETRY=true`):
            // an older node refuses it.
            || self.env_defaults.keys().any(|name| TELEMETRY_BASELINE.iter().any(|(forced, _)| forced == name))
    }

    /// Whether only a node with [`INTEGRATION_EXEC_HELPERS_FEATURE`] may run
    /// it: a call from elsewhere that names helper programs. A local run's
    /// programs are not held, so it needs nothing new.
    pub fn needs_exec_helpers_feature(&self) -> bool {
        self.proxied && !self.exec_helpers.is_empty()
    }

    /// The same run for a node without
    /// [`INTEGRATION_SECRET_ENV_HELPER_FEATURE`]: its seed files and its
    /// helper programs name [`SYSTEM_SECRET_ENV_HELPER`] in place of Pill's
    /// own, as every manifest did before it. Nothing else of it changes, so
    /// what the run needs of its node stays the same.
    pub fn lower_secret_env_helper(&mut self) {
        for part in self.seed_files.iter_mut().flat_map(|seed| &mut seed.parts) {
            if *part == SeedPart::SecretEnvHelper {
                *part = SeedPart::Text(SYSTEM_SECRET_ENV_HELPER.to_owned());
            }
        }
        for helper in &mut self.exec_helpers {
            if is_secret_env_helper_name(helper) {
                *helper = SYSTEM_SECRET_ENV_HELPER.to_owned();
            }
        }
    }

    /// Whether only a node with [`INTEGRATION_EGRESS_PORTS_FEATURE`] may run
    /// it: a call from elsewhere that names ports besides 443. A local run's
    /// network is not held, so it needs nothing new.
    pub fn needs_egress_ports_feature(&self) -> bool {
        self.proxied && !self.egress_ports.is_empty()
    }

    /// Whether it carries what only a node with
    /// [`INTEGRATION_RUNTIME_V3_FEATURE`] runs as it says: a profile's file
    /// variables, or an output redaction.
    pub fn needs_runtime_v3_feature(&self) -> bool {
        !self.profile_files.is_empty() || self.output_redaction.as_ref().is_some_and(|rule| !rule.is_empty())
    }

    /// Whether only a node with [`INTEGRATION_SECRET_CONFIG_FILE_FEATURE`]
    /// may run it: a run with a secret config file.
    pub fn needs_secret_config_file_feature(&self) -> bool {
        self.secret_config_file.is_some()
    }

    /// Whether only a node with [`INTEGRATION_ISOLATE_HOME_FEATURE`] may run
    /// it, unless its system gives each profile a `HOME` of its own anyway
    /// ([`home_is_the_profiles`]): a run whose `HOME` is the profile's own on
    /// every system.
    pub fn needs_isolate_home_feature(&self) -> bool {
        self.isolate_home
    }
}

/// One file a profile is seeded with, as the hosting node writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedFile {
    /// Relative to the profile's folder ([`profile_subdir_check`]).
    pub path: String,
    /// Written as it is: a static seed file, never read for placeholders.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content: String,
    /// A rendered template, in order: text as it is, and the profile's
    /// folders ([`SeedPart::Dir`]) the hosting node fills in once. Each part
    /// is filled in one pass, so a value holding `{...}` is never read again.
    /// Given, it is written in place of `content`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<SeedPart>,
    /// Written again before every run; else only when it is not there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overwrite: bool,
}

/// One part of a rendered seed file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeedPart {
    /// Written as it is.
    Text(String),
    /// The profile's own folder (`""`) or one under it (`config`, `data`,
    /// `cache`, `state`), as the hosting node names it.
    Dir(String),
    /// Where the hosting node has [`SECRET_ENV_HELPER_BIN`], written for
    /// inside a double-quoted TOML or JSON string. Sent only to a node that
    /// says [`INTEGRATION_SECRET_ENV_HELPER_FEATURE`]: one from before could
    /// not read it.
    SecretEnvHelper,
}

impl SeedFile {
    /// What the node writes: `content` as it is, or the parts in order,
    /// each folder named under `profile_dir`. A folder part that is not a
    /// plain path under it is `Err`, and so is a
    /// [`SeedPart::SecretEnvHelper`] ([`SeedFile::render_with`] fills it).
    pub fn render(&self, profile_dir: &str) -> Result<String, String> {
        self.render_with(profile_dir, None)
    }

    /// [`SeedFile::render`], with where the node has
    /// [`SECRET_ENV_HELPER_BIN`]: written with `\` and `"` escaped, as a
    /// double-quoted TOML or JSON string holds them. A file that names it is
    /// `Err` where the node has none, or where its path holds a control
    /// character or a line separator.
    pub fn render_with(&self, profile_dir: &str, secret_env_helper: Option<&str>) -> Result<String, String> {
        if self.parts.is_empty() {
            return Ok(self.content.clone());
        }
        let mut out = String::new();
        for part in &self.parts {
            match part {
                SeedPart::Text(text) => out.push_str(text),
                SeedPart::Dir(sub) if sub.is_empty() => out.push_str(profile_dir),
                SeedPart::Dir(sub) => {
                    profile_subdir_check(sub)?;
                    out.push_str(profile_dir);
                    out.push('/');
                    out.push_str(sub);
                }
                SeedPart::SecretEnvHelper => {
                    let helper = secret_env_helper.filter(|helper| !helper.is_empty()).ok_or_else(|| format!("{SECRET_ENV_HELPER_BIN}, which hands this integration its secret, is not installed beside pill-node on this machine: update or reinstall pill.dev there"))?;
                    if helper.chars().any(crate::breaks_line) {
                        return Err(format!("the folder {SECRET_ENV_HELPER_BIN} is in has a control character in its name"));
                    }
                    out.push_str(&helper.replace('\\', "\\\\").replace('"', "\\\""));
                }
            }
        }
        Ok(out)
    }
}

/// A site's own check of a profile's sign-in, made by the hosting node
/// over HTTPS (WordPress's `GET /wp-json/wp/v2/users/me`, Jira's
/// `/rest/api/3/myself`, Figma's `/v1/me`): the address and user are the
/// profile's own non-secret values or the service's fixed ones, the secret
/// the profile's, read on the node alone. Only a public `https://` address
/// is reached, at an address resolved and checked once and then pinned, and
/// a redirect is never followed ([`http_probe_url_check`]). Checked whole
/// by [`http_probe_check`] on the hub and again on the node; its answer read
/// by [`http_probe_said`].
///
/// A node from before `header`, `method`, `also_ok` and
/// `ok_body_contains` ignores them: a header probe reads there as Basic
/// auth with no user, which it refuses (the check fails, never passes); a
/// `PROPFIND` probe, which names a user, goes as a Basic `GET` of the same
/// address (wrong credentials still get 401); an `also_ok` refusal fails,
/// and a 2xx passes without its body read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpProbe {
    pub url: String,
    /// Basic auth's user: empty where the secret goes in a header
    /// ([`HttpProbe::header`]).
    pub user: String,
    /// The variable whose kept value is the secret: Basic auth's password,
    /// or the header's value.
    pub password_env: String,
    /// The header the secret goes in instead of Basic auth: Figma's
    /// `X-Figma-Token: <secret>`, or `Authorization: Bearer <secret>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<HttpProbeHeader>,
    /// `GET`, or `PROPFIND` (a CalDAV or CardDAV server's own check, with
    /// `Depth: 0` and [`HTTP_PROBE_PROPFIND_BODY`]).
    #[serde(default, skip_serializing_if = "HttpProbeMethod::is_get")]
    pub method: HttpProbeMethod,
    /// Answers besides a 2xx that prove the secret: a refusal whose body
    /// names why (Resend's `401` `restricted_api_key`: a real key with
    /// sending access only). At most [`HTTP_PROBE_ALSO_OK_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_ok: Vec<HttpProbeAlsoOk>,
    /// Words a 2xx's body must hold to prove the secret: a site that
    /// answers a wrong secret as anonymous (Confluence's `user/current`,
    /// `{"type":"anonymous"}`) never passes it. Plain words, as
    /// [`HttpProbeAlsoOk::body_contains`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok_body_contains: Option<String>,
}

/// The header an [`HttpProbe`]'s secret goes in: its name, and whether its
/// value is `Bearer <secret>` rather than the secret alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpProbeHeader {
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bearer: bool,
}

/// An [`HttpProbe`]'s method.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpProbeMethod {
    #[default]
    Get,
    Propfind,
}

impl HttpProbeMethod {
    pub fn is_get(&self) -> bool {
        *self == Self::Get
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Propfind => "PROPFIND",
        }
    }
}

/// An answer that proves an [`HttpProbe`]'s secret though it is no 2xx:
/// this status, its body holding these words.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpProbeAlsoOk {
    pub status: u16,
    pub body_contains: String,
}

/// The most answers an [`HttpProbe`] takes besides a 2xx.
pub const HTTP_PROBE_ALSO_OK_MOST: usize = 4;
/// The most of an [`HttpProbe`]'s answer read: only for an `also_ok`
/// status, or a 2xx where it names `ok_body_contains`.
pub const HTTP_PROBE_BODY_MOST: usize = 16 * 1024;
/// A `PROPFIND` probe's body: the signed-in user's principal, `Depth: 0`.
pub const HTTP_PROBE_PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:current-user-principal/></d:prop></d:propfind>"#;

/// A stdio MCP server's own check of a profile's sign-in, made by the
/// hosting node: the server started as any of the profile's runs (its
/// folder, variables and kept secrets), `initialize` and `tools/list`
/// answered, and, where the manifest names one (`auth.test_mcp_tool`), one
/// read-only tool called, whose answer must be no error. Without a tool,
/// the handshake alone is the check. The server is ended after, whatever
/// it answered.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpProbe {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<McpProbeTool>,
}

/// The tool an [`McpProbe`] calls, and its arguments, from the manifest's
/// own words (`auth.test_mcp_tool`), never a caller's. Called only when the
/// server lists it as read-only (`annotations.readOnlyHint`) and not
/// destructive.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpProbeTool {
    pub name: String,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub arguments: serde_json::Map<String, Value>,
}

/// Whether `tool` may be an [`McpProbe`]'s: a name as MCP spells one (1 to
/// [`MCP_TOOL_NAME_MOST`] of `A-Z a-z 0-9 _ - .`), and arguments of at most
/// [`MCP_TOOL_ARGUMENTS_MOST`] bytes as JSON.
pub fn mcp_probe_tool_check(tool: &McpProbeTool) -> Result<(), String> {
    let name = tool.name.as_str();
    if name.is_empty() || name.len() > MCP_TOOL_NAME_MOST || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        return Err(format!("the test tool {name:?} is not an MCP tool name (1 to {MCP_TOOL_NAME_MOST} of A-Z, a-z, 0-9, _, - and .)"));
    }
    let size = serde_json::to_vec(&tool.arguments).map(|bytes| bytes.len()).unwrap_or(usize::MAX);
    if size > MCP_TOOL_ARGUMENTS_MOST {
        return Err(format!("the test tool {name}'s arguments take {size} bytes: keep them to at most {MCP_TOOL_ARGUMENTS_MOST}"));
    }
    Ok(())
}

/// One `runtime.blocked_flags` entry, as the plugin's manifest says it: a
/// flag a caller may never pass, everywhere or under one subcommand.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedFlagRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcommand: Option<Vec<String>>,
    pub flag: String,
}

/// One `runtime.non_path_flags` entry, as the plugin's manifest says it: a
/// flag whose value is never a path (an in-memory filter or template, a
/// remote resource's key), everywhere or only when the caller's words
/// start with `subcommand` ([`proxied_escaping_word`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NonPathFlagRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcommand: Option<Vec<String>>,
    pub flag: String,
    /// Its value may start with one `/`: a remote resource's hierarchical
    /// key (`aws ssm get-parameter --name /app/dev/db-url`, `iam list-roles
    /// --path-prefix /`), never a file the program reads
    /// ([`escapes_non_path_value_with`]). Read only on a rule scoped to a
    /// subcommand. Left out (`false`) by an older hub, and ignored by an
    /// older node: its value is held to the stricter check (fail closed).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_leading_slash: bool,
    /// It takes one or more values, every word up to the next one starting
    /// with `-` (`aws ssm get-parameters --names /a /b --region x`, argparse's
    /// `nargs='+'`), each read as its value; an attached `--names=/a` takes
    /// that one alone. Read only on a rule scoped to a subcommand. Left out
    /// (`false`) by an older hub; an older node reads one value and holds
    /// the rest to the full check (fail closed).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
}

/// One `runtime.non_path_positionals` entry, as the plugin's manifest says
/// it: a subcommand whose positional words are never a path (a search's
/// query, `gh search code /tx/info`), read only when the caller's words
/// start with exactly `subcommand` ([`proxied_escaping_word_with`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NonPathPositionalRule {
    pub subcommand: Vec<String>,
    /// A positional word may start with one `/`, as
    /// [`NonPathFlagRule::allow_leading_slash`] lets a value.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_leading_slash: bool,
    /// The subcommand's flags known to take exactly one value, so the word
    /// after one is its value and the word after that is positional again.
    /// Their own values are never relaxed: each is held to the full check.
    /// After any flag not named here (nor in `non_path_flags`), every later
    /// word is held to it too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub value_flags: Vec<String>,
}

/// One `runtime.blocked_flag_value_suffixes` entry, as the plugin's
/// manifest says it: a value `flag` may never take when it ends in
/// `suffix`, any ASCII case, or does so before any of `strip_after` in it
/// (`wlua+smart`: a format's extensions follow a `+` or `-`)
/// ([`blocked_flag_value_suffix`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedFlagValueSuffixRule {
    /// A long flag's whole name (`--to`) or one short letter (`-t`)
    /// ([`non_path_flag_ok`]).
    pub flag: String,
    pub suffix: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strip_after: Vec<String>,
}

/// Whether `flag` is one a `runtime.non_path_flags` entry may name, the
/// plugin's `NON_PATH_FLAG_PATTERN` (`^(?:--[A-Za-z0-9][A-Za-z0-9_-]*|-[A-Za-z0-9])$`)
/// written out: a long flag's whole name, or one short letter or digit.
/// Never `-`, `--`, `-qx` (a cluster), `--a=b` or `--a.b`.
pub fn non_path_flag_ok(flag: &str) -> bool {
    let bytes = flag.as_bytes();
    match bytes {
        [b'-', b'-', first, rest @ ..] => first.is_ascii_alphanumeric() && rest.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
        [b'-', only] => only.is_ascii_alphanumeric(),
        _ => false,
    }
}

/// The hosting machine's own proof that a screen is on it (Ruling 44): a
/// random token the node keeps in a file only its own user can read. A
/// screen that read it is on that machine; it never prints itself.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HostProof(pub String);

impl std::fmt::Debug for HostProof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostProof([private])")
    }
}

impl IntegrationRunSpec {
    /// The same spec with other caller arguments.
    pub fn with_argv(&self, argv: Vec<String>) -> IntegrationRunSpec {
        IntegrationRunSpec { argv, ..self.clone() }
    }
}

/// The live steps of an `extension_pair` sign-in, as the manifest declares
/// them (`auth.extension_pair`, Wave B0.7; Your Browser's `bsk`). `run`
/// names the helper and its profile; its `argv` is unused.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionPairSpec {
    pub run: IntegrationRunSpec,
    /// The extension's name, as the owner sees it.
    #[serde(default)]
    pub extension_name: String,
    /// What starts the helper's local service, when it is not running
    /// (none: `pair_args` starts it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub daemon_args: Vec<String>,
    /// What makes a one-time pairing link: `["daemon", "pair"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pair_args: Vec<String>,
    /// Finds the link in what `pair_args` printed (its first capture group,
    /// else the whole match). None: the first `https://` or `chrome-extension://`
    /// word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_link_regex: Option<String>,
    /// How long the link lasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_ttl_secs: Option<u64>,
    /// How the helper says how it stands, as JSON: `["doctor", "--json"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verify_args: Vec<String>,
    /// The browsers connected to it, as JSON: `["browsers", "--json"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub browsers_args: Vec<String>,
    /// Which browsers are paired, as JSON: `["daemon", "devices", "--json"]`.
    /// For a helper whose `browsers_args` does not say; none (a manifest
    /// from before it): the browsers' own word alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices_args: Vec<String>,
    /// A real round trip that takes no focus:
    /// `["session", "start", "--no-focus", "--json"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smoke_test_args: Vec<String>,
    /// Always run after the smoke test, [`SESSION_ID`] standing for the
    /// session it opened: `["session", "stop", "{session_id}"]`. A session
    /// not known is never closed by a guess (no `--all`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smoke_cleanup_args: Vec<String>,
    /// A new pairing link that replaces one browser's pairing,
    /// [`BROWSER_ID`] standing for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pair_replace_args: Vec<String>,
    /// Revokes every browser's pairing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoke_args: Vec<String>,
    /// Revokes one browser's, [`BROWSER_ID`] standing for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoke_one_args: Vec<String>,
    /// Stops the helper's local service, for a cancelled setup.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop_args: Vec<String>,
}

impl ExtensionPairSpec {
    /// How long the link lasts, in seconds.
    pub fn ttl_secs(&self) -> u64 {
        self.pair_ttl_secs.filter(|secs| *secs > 0).unwrap_or(PAIR_TTL_DEFAULT_SECS)
    }
}

/// What the hub asks of the hosting node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum IntegrationOp {
    /// Run the program once: answered [`IntegrationResult::Ran`].
    Exec {
        run: IntegrationRunSpec,
        timeout_ms: u64,
        max_output_bytes: usize,
        /// UTF-8 text piped to the program's standard input, then closed:
        /// at most [`EXEC_STDIN_MOST`] bytes. None: its input is empty
        /// (`/dev/null`). Only to a node with
        /// [`INTEGRATION_EXEC_STDIN_FEATURE`]. Never logged, never kept,
        /// never in an error.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stdin: Option<String>,
        /// Its standard output given back as bytes
        /// ([`IntegrationRunOutput::stdout_base64`], or past
        /// [`EXEC_OUTPUT_FILE_INLINE_MOST`]
        /// [`IntegrationRunOutput::stdout_spool`], up to
        /// [`EXEC_OUTPUT_FILE_MOST`]), scrubbed byte for byte, never as
        /// lossy text: for the hub to write to a file. Only to a node with
        /// [`INTEGRATION_EXEC_OUTPUT_FILE_FEATURE`]; asked for more than the
        /// inline most, with [`INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        raw_stdout: bool,
        /// Values an approved secret lease lent this one run, by variable:
        /// put in the program's environment alone (never its words, never
        /// a file), scrubbed in every form from all it gives back, zeroed
        /// once it ends. Only to a node with
        /// [`INTEGRATION_VAULT_LEASE_FEATURE`].
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        ephemeral_secrets: BTreeMap<String, SecretString>,
    },
    /// Is the program here, and does its test (`run.argv`, none: found is
    /// enough) pass: answered [`IntegrationResult::Probed`]. The host's own
    /// check (`auth.test_args`): held to none of the agents' blocked
    /// subcommands or flags.
    Probe {
        run: IntegrationRunSpec,
        timeout_ms: u64,
        /// `auth.test_cleanup_args`: run whatever the test did, once it
        /// ends, as the host's own step.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cleanup_args: Vec<String>,
        /// The site's own check, where the way in has no test of the
        /// program's (WordPress's site and password).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        http: Option<HttpProbe>,
        /// A stdio MCP server's own check, in place of `run.argv`: its
        /// handshake, and its manifest's read-only test tool where it
        /// names one. Only to a node with
        /// [`INTEGRATION_MCP_PROBE_FEATURE`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mcp: Option<McpProbe>,
        /// `auth.test_json_match`: what the test's JSON must say, by dot
        /// path, value for value ([`expect_json_matches`]), beside its exit
        /// code: a test that exits 0 signed out (Stripe Link's `auth
        /// status`) passes only when it says it is signed in. Only to a node
        /// with [`INTEGRATION_RUNTIME_V3_FEATURE`]. Beside `mcp` with a test
        /// tool, it is held to that tool's text answer, and only to a node
        /// with [`INTEGRATION_MCP_JSON_PROBE_FEATURE`] as well.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        expect_json: BTreeMap<String, Value>,
    },
    /// Start or reuse the helper's service, make a pairing link and put it
    /// on the host's clipboard: answered [`IntegrationResult::PairStarted`].
    /// `replace_browser_id`: a link that replaces that browser's pairing
    /// (`pair_replace_args`). Only with the host's own proof.
    ExtensionPairStart {
        pair: ExtensionPairSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replace_browser_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_proof: Option<HostProof>,
    },
    /// How the helper, its service and the extension stand:
    /// answered [`IntegrationResult::PairStatus`].
    ExtensionPairPoll { pair: ExtensionPairSpec },
    /// A real round trip to the browser (one browser's, where the smoke
    /// test names [`BROWSER_ID`]), cleaned up whatever happens: answered
    /// [`IntegrationResult::PairTested`].
    ExtensionPairTest {
        pair: ExtensionPairSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser_id: Option<String>,
    },
    /// Revoke one browser's pairing (`revoke_one_args`), or every one
    /// (`revoke_args`): answered [`IntegrationResult::PairRevoked`].
    ExtensionPairRevoke {
        pair: ExtensionPairSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser_id: Option<String>,
    },
    /// A setup called off (Ruling 40): the helper's service stopped, and its
    /// program removed only when asked and only from pill's own installs:
    /// answered [`IntegrationResult::PairCancelled`].
    ExtensionPairCancel {
        pair: ExtensionPairSpec,
        #[serde(default)]
        remove_helper: bool,
        /// Stop the helper's service: false while another profile on the
        /// machine still uses it.
        #[serde(default = "yes")]
        stop_service: bool,
    },
    /// Open the extension's store page in the chosen browser on the host
    /// (Ruling 39): `url` is the manifest's own, never a client's. Only with
    /// the host's proof: answered [`IntegrationResult::StoreOpened`].
    ExtensionPairOpenStore {
        browser: String,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_proof: Option<HostProof>,
    },
    /// One of the manifest's own setup commands, run by the host for the
    /// owner (`auth.login_args`, `auth.test_args`):
    /// `run.argv` is the manifest's words, never an agent's, so it is held
    /// to neither blocked list. Answered [`IntegrationResult::Ran`].
    /// `code`: with [`OwnerStep::LoginComplete`] alone, what goes in the one
    /// [`OWNER_STEP_CODE_ARG`] of `run.argv` as the program starts; scrubbed
    /// from all it prints, never logged. Only to a node with
    /// [`INTEGRATION_OWNER_STEP_INPUT_FEATURE`].
    OwnerStep {
        run: IntegrationRunSpec,
        step: OwnerStep,
        timeout_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<SecretString>,
    },
    /// A live sign-in session (§15.3): the same step, started and left
    /// running, what it prints read as it comes (scrubbed as any run's),
    /// its whole process group ended on a cancel, after `timeout_ms` (at
    /// most [`OWNER_STEP_SESSION_MAX_MS`]) or once no poll came for
    /// [`OWNER_STEP_IDLE_EXPIRE_MS`]. `session_id` is the hub's own.
    /// Answered [`IntegrationResult::OwnerStepStarted`]. Only to a node with
    /// [`INTEGRATION_OWNER_STEP_STREAM_FEATURE`].
    /// `stdin_pipe`: its standard input is a pipe held open for the one
    /// code the owner pastes back ([`IntegrationOp::OwnerStepCode`]), else
    /// it is empty. Only to a node with
    /// [`INTEGRATION_OWNER_STEP_INPUT_FEATURE`].
    OwnerStepStart {
        session_id: String,
        run: IntegrationRunSpec,
        step: OwnerStep,
        timeout_ms: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stdin_pipe: bool,
    },
    /// The code the owner pasted, written once to a running session's
    /// standard input as one line, which then ends: answered
    /// [`IntegrationResult::OwnerStepInputAccepted`], or refused for a
    /// session that takes none, had one already or has ended. Scrubbed from
    /// all the program prints after, never logged. An order of its own beside
    /// [`IntegrationOp::OwnerStepInput`]: the two are checked otherwise, and
    /// sent to machines that say so apart. Only to a node with
    /// [`INTEGRATION_OWNER_STEP_INPUT_FEATURE`].
    OwnerStepCode { session_id: String, code: SecretString },
    /// What a session printed after `after_seq`, and how it stands, waited
    /// for at most `wait_ms` (at most [`OWNER_STEP_POLL_WAIT_MOST_MS`]) when
    /// there is nothing new yet: answered
    /// [`IntegrationResult::OwnerStepEvents`].
    OwnerStepPoll {
        session_id: String,
        #[serde(default)]
        after_seq: u64,
        #[serde(default)]
        wait_ms: u64,
    },
    /// A session called off: its whole process group ended, its output let
    /// go. Answered [`IntegrationResult::OwnerStepCancelled`]; again, or for
    /// a session that ended, `cancelled: false`.
    OwnerStepCancel { session_id: String },
    /// The owner's answer to what a session asks for now
    /// ([`OwnerStepParsed::prompt`], the same `kind`): checked
    /// ([`owner_step_input_check`]), handed to the sign-in and dropped,
    /// never logged, kept or said back. Answered
    /// [`IntegrationResult::OwnerStepInputAccepted`]. Only to a node with
    /// [`INTEGRATION_TELEGRAM_AUTH_FEATURE`].
    OwnerStepInput { session_id: String, kind: OwnerStepPromptKind, value: SecretString },
    /// Whether a screen's proof is this machine's own: answered
    /// [`IntegrationResult::HostChecked`].
    HostCheck {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_proof: Option<HostProof>,
    },
    /// Install an integration's program as its manifest pins it, or find it
    /// installed already at that version (Wave B): answered
    /// [`IntegrationResult::Installed`]. The owner's alone.
    Install { install: InstallOrder },
    /// Which of a profile's secrets this machine keeps, by variable, never
    /// their values: answered [`IntegrationResult::SecretsStatus`].
    ProfileSecretsStatus { integration_id: String, profile: String },
    /// Keep these secrets for a profile, beside the ones it keeps already
    /// (Wave B): answered [`IntegrationResult::SecretsSaved`]. The values
    /// travel once, over the node's own line, and never print themselves
    /// ([`SecretMap`]).
    ProfileSecretSet { integration_id: String, profile: String, secrets: SecretMap },
    /// Forget these of a profile's kept secrets, by variable, or every one
    /// (none named): answered [`IntegrationResult::SecretsCleared`].
    ProfileSecretClear {
        integration_id: String,
        profile: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keys: Vec<String>,
    },
    /// A profile removed (`integration.profile_remove`, `integration.disconnect`):
    /// its kept secrets and its own folder go from the machine, so a new
    /// profile of the same slug starts clean; the integration's shared folder
    /// is left. Answered [`IntegrationResult::ProfileWiped`].
    ProfileWipe { integration_id: String, profile: String },
    /// Read a profile's one secret from an app signed in on this machine,
    /// read-only (`source`, an importer of the node's own), and keep it as
    /// `env` beside the profile's other secrets, held to `pattern` (the
    /// way's own) where one is given: answered
    /// [`IntegrationResult::SecretImported`]. The value never leaves this
    /// machine: not in the answer, an error or a log. The owner's alone,
    /// only to a node with [`INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE`].
    ProfileSecretImport {
        integration_id: String,
        profile: String,
        source: LocalSecretSource,
        env: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pattern: Option<String>,
    },
    /// Look for a sign-in the built-in's own CLI or app keeps on this
    /// machine: a bounded read that writes nothing, runs nothing but the
    /// machine's own `tailscale status`, and never asks a Keychain. Answered
    /// [`IntegrationResult::LocalSigninDetected`]. The owner's alone, only
    /// to a node with [`INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE`].
    LocalSigninDetect { integration_id: String, source: LocalSigninSource },
    /// Copy that sign-in into the profile `run` names, once the check in
    /// `run` (its `argv`, and `expect_json` where the way in says what it
    /// must answer) passes with it: read, kept in a folder of its own and
    /// checked there, then moved into the profile. One that does not pass
    /// leaves the profile as it was. Answered
    /// [`IntegrationResult::LocalSigninAdopted`]. The owner's own click
    /// alone, only to a node with
    /// [`INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE`].
    ProfileLocalSigninAdopt {
        run: IntegrationRunSpec,
        source: LocalSigninSource,
        timeout_ms: u64,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        expect_json: BTreeMap<String, Value>,
        /// The press it is ([`local_signin_attempt_ok`]), for a cancel to
        /// name; one with none is never canceled.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        attempt: String,
    },
    /// Cancel that press for that profile, whether it has come yet or not:
    /// one not kept so far never is. Answered at once, whatever its check
    /// waits for ([`IntegrationResult::LocalSigninCancelled`]). The owner's
    /// alone, only to a node with [`INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE`].
    ProfileLocalSigninCancel { integration_id: String, profile: String, attempt: String },
    /// Ask macOS for what a built-in needs on this machine, where it has not
    /// been asked yet: its own question, on this Mac's screen, waited on for
    /// a bounded time. For Apple Calendar, Reminders and Notes the only
    /// order of the owner's setup that may raise one: their
    /// [`IntegrationOp::Probe`] does not, for a hub that sends this one.
    /// Dia's probe and an agent's [`IntegrationOp::Exec`] are not looked at
    /// first, and may. Sent only for the owner's own press, never by a
    /// background check. Answered
    /// [`IntegrationResult::LocalPermissionAsked`]. Only to a node with
    /// [`INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE`].
    LocalPermissionAsk { integration_id: String },
    /// Open one pane of System Settings › Privacy & Security on this Mac:
    /// answered [`IntegrationResult::PrivacyPaneOpened`]. The owner's alone,
    /// only to a node with [`INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE`].
    OpenPrivacyPane { pane: LocalPermissionPane },
    /// Copy kept secrets from one profile of this machine to another, each
    /// variable of `map` (the target's) from the one it names (the
    /// source's), all of them or none: answered
    /// [`IntegrationResult::SecretsSaved`]. The values never leave this
    /// machine: not in the answer, an error or a log. The owner's alone,
    /// only to a node with [`INTEGRATION_PROFILE_SECRET_COPY_FEATURE`].
    ProfileSecretCopy {
        from_integration: String,
        from_profile: String,
        to_integration: String,
        to_profile: String,
        map: BTreeMap<String, String>,
    },
    /// Threads that called a retention-bound integration whose data must
    /// go (its disconnect, or `derived_max_days`): each idle one's harness
    /// sessions and run journal are deleted at once and its next run starts
    /// a fresh session (its row and worktree kept); one with a turn or live
    /// work running is never stopped, but purged once it is idle. Answered
    /// [`IntegrationResult::ThreadSessionsPurged`]. Only the hub's own, and
    /// only to a node with [`INTEGRATION_RETENTION_PURGE_FEATURE`].
    PurgeThreadSessions { threads: Vec<crate::ThreadId> },
    /// A routine whose integration trigger this machine ran is gone: the
    /// cursor and the seen items it kept for it are forgotten. Answered
    /// [`IntegrationResult::TriggerStateCleared`]. Only the hub's own.
    TriggerStateClear { routine: String },
    /// A profile of an integration whose data goes with it
    /// ([`TriggerHow::purge_on_disconnect`]) was let go: what this machine
    /// keeps of its triggers is forgotten, whosever they are. `profiles`: the
    /// names a trigger may have been given it by; none, every profile's.
    /// Answered [`IntegrationResult::TriggerStateCleared`]. Only the hub's
    /// own, and only to a node with
    /// [`crate::wire::INTEGRATION_TRIGGER_V3_FEATURE`].
    TriggerStatePurge { integration_id: String, profiles: Vec<String> },
    /// Read one of the owner's own plugin files on this machine (§5.3):
    /// `file` (an absolute path, or one under `~/`) must be a regular file
    /// named [`PLUGIN_FILE`] once every link is followed, no bigger than
    /// [`MAX_PLUGIN_MANIFEST_BYTES`], an integration's manifest that is not
    /// built in. Answered [`IntegrationResult::PluginChecked`], the hub
    /// checking it again in full. Only to a node with
    /// [`INTEGRATION_CUSTOM_PLUGINS_FEATURE`]; the owner's alone.
    PluginCheck { file: String },
    /// Read an AppDrop build offline (`dev.pill.appdrop`): `path` held to
    /// `within` (the folders the calling thread may read on this machine
    /// or in its cloud sandbox, links followed, `..` refused), a file or a
    /// Mac `.app` folder of at most [`APPDROP_MAX_BYTES`], read by the
    /// pinned package's own parsers. Answered
    /// [`IntegrationResult::AppDropInspected`]. Only to a node with
    /// [`INTEGRATION_APPDROP_FEATURE`].
    AppDropInspect { path: String, within: Vec<String> },
    /// Upload that build to the drop the hub registered: `upload_token`
    /// handed to the driver on its stdin alone, to [`APPDROP_ORIGIN`]
    /// alone, never through a redirect; refused when what would go up is
    /// no longer `expect_size` bytes (the build changed since it was
    /// read). Answered [`IntegrationResult::AppDropUploaded`]. Only to a
    /// node with [`INTEGRATION_APPDROP_FEATURE`].
    AppDropUpload {
        path: String,
        within: Vec<String>,
        drop_id: String,
        endpoint: AppDropEndpointKind,
        upload_token: AppDropUploadToken,
        expect_size: u64,
    },
    /// A forge profile's Git token, for a clone or a push the hub runs
    /// itself (a sandbox seeded with a project's repositories,
    /// `branch_push`): answered [`IntegrationResult::GitToken`]. Only for
    /// [`GIT_TOKEN_SECRETS`]' integrations, read from the profile's kept
    /// secrets, else asked of its CLI in the profile's own folder
    /// (`gh auth token`, `glab config get token`) for `host`. The hub's
    /// alone: never an agent's call or a client's read. Only to a node with
    /// [`INTEGRATION_GIT_TOKEN_FEATURE`].
    ProfileGitToken {
        integration_id: String,
        profile: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
    /// A vault opened for one approved secret lease (NI-W4): `credential`
    /// (Bitwarden's master password, an OpenBao token) given to its program
    /// in its environment alone, its session kept in the node's memory
    /// alone for at most `ttl_secs` (held to [`VAULT_SESSION_MOST_SECS`]).
    /// Bitwarden's `server`, when the profile names one, is set first in
    /// the profile's own folder. Answered [`IntegrationResult::VaultUnlocked`].
    /// The owner's alone; only to a node with [`INTEGRATION_VAULT_LEASE_FEATURE`].
    VaultUnlock {
        run: IntegrationRunSpec,
        vault_kind: VaultKind,
        credential: SecretString,
        ttl_secs: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server: Option<String>,
    },
    /// One item read from a vault opened for its lease
    /// ([`IntegrationOp::VaultUnlock`]), the vault locked again right after,
    /// whether the read worked or not. `item_ref` (an item's id, an
    /// OpenBao path), else `item_name`; either may end in `#selector`.
    /// Answered [`IntegrationResult::VaultItem`]. The hub's alone; only to a
    /// node with [`INTEGRATION_VAULT_LEASE_FEATURE`].
    VaultFetchItem {
        run: IntegrationRunSpec,
        vault_kind: VaultKind,
        item_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_ref: Option<String>,
    },
    /// A vault locked now: its session dropped from memory and zeroed (and
    /// `bw lock` run). Answered [`IntegrationResult::VaultLocked`]. Only to
    /// a node with [`INTEGRATION_VAULT_LEASE_FEATURE`].
    VaultLock { run: IntegrationRunSpec, vault_kind: VaultKind },
    /// A piece of a run's output kept on the node
    /// ([`IntegrationRunOutput::stdout_spool`]): at most
    /// [`EXEC_OUTPUT_PIECE_MOST`] bytes from `offset`, answered
    /// [`IntegrationResult::OutputPiece`]. `release`: the file is removed
    /// once read, or, with a `length` of 0, removed at once, there or not.
    /// The hub's alone; only to a node with
    /// [`INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE`].
    ReadOutputPiece {
        token: String,
        #[serde(default)]
        offset: u64,
        #[serde(default)]
        length: u64,
        #[serde(default)]
        release: bool,
    },
    /// An op from a newer hub: answered refused.
    #[serde(other)]
    Unknown,
}

/// A setup command the host runs for the owner from the manifest's own
/// words: never an agent's call, so never held to the agents' blocked
/// subcommands or flags (a manifest may block `login` for agents).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerStep {
    /// `auth.login_args`: a device-code or other owner sign-in.
    Login,
    /// `auth.test_args`: the host's check of the sign-in. Wave B / A3b-2
    /// wire the owner-only route to these steps and `auth.test_cleanup_args`
    /// after a probe.
    Probe,
    /// `auth.logout_args`: the owner signs a profile out on its machine (the
    /// tool's own `auth logout`), so a sign-in with another account or
    /// other access starts clean. Only to a node with
    /// [`INTEGRATION_RUNTIME_V3_FEATURE`]: an older one cannot read it.
    Logout,
    /// `auth.login_complete_args`: the sign-in's second step, given the code
    /// its page showed the owner. Only to a node with
    /// [`INTEGRATION_OWNER_STEP_INPUT_FEATURE`]: an older one cannot read it.
    LoginComplete,
}

impl OwnerStep {
    /// The manifest's key for it, under `auth` (or a provider): keys the
    /// B0.7 schema declares, and no other.
    pub fn key(self) -> &'static str {
        match self {
            OwnerStep::Login => "login_args",
            OwnerStep::Probe => "test_args",
            OwnerStep::Logout => "logout_args",
            OwnerStep::LoginComplete => "login_complete_args",
        }
    }
}

fn yes() -> bool {
    true
}

impl IntegrationOp {
    /// Whether only a node with [`INTEGRATION_CUSTOM_PLUGINS_FEATURE`] may
    /// be sent it: a custom plugin's file read.
    pub fn needs_custom_plugins_feature(&self) -> bool {
        matches!(self, IntegrationOp::PluginCheck { .. })
    }

    /// Whether only a node with [`INTEGRATION_RETENTION_PURGE_FEATURE`] may
    /// be sent it.
    pub fn needs_retention_purge_feature(&self) -> bool {
        matches!(self, IntegrationOp::PurgeThreadSessions { .. })
    }

    /// Whether only a node with
    /// [`crate::wire::INTEGRATION_TRIGGER_V3_FEATURE`] may be sent it.
    pub fn needs_trigger_v3_feature(&self) -> bool {
        matches!(self, IntegrationOp::TriggerStatePurge { .. })
    }

    /// Whether only a node with [`INTEGRATION_APPDROP_FEATURE`] may be sent
    /// it: an AppDrop build read or uploaded.
    pub fn needs_appdrop_feature(&self) -> bool {
        matches!(self, IntegrationOp::AppDropInspect { .. } | IntegrationOp::AppDropUpload { .. })
    }

    /// Whether only a node with [`INTEGRATION_GIT_TOKEN_FEATURE`] may be
    /// sent it: a forge profile's Git token asked for.
    pub fn needs_git_token_feature(&self) -> bool {
        matches!(self, IntegrationOp::ProfileGitToken { .. })
    }

    /// Whether only a node with [`INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE`]
    /// may be sent it: a profile's secret read from an app on that machine.
    pub fn needs_local_secret_import_feature(&self) -> bool {
        matches!(self, IntegrationOp::ProfileSecretImport { .. })
    }

    /// Whether only a node with [`INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE`]
    /// may be sent it: a sign-in on that machine looked for, adopted, or its
    /// adoption canceled.
    pub fn needs_local_signin_adopt_feature(&self) -> bool {
        matches!(self, IntegrationOp::LocalSigninDetect { .. } | IntegrationOp::ProfileLocalSigninAdopt { .. } | IntegrationOp::ProfileLocalSigninCancel { .. })
    }

    /// Whether only a node with [`INTEGRATION_VAULT_LEASE_FEATURE`] may be
    /// sent it: a vault opened, read or locked for a lease, or a run given a
    /// leased value.
    pub fn needs_vault_lease_feature(&self) -> bool {
        match self {
            IntegrationOp::VaultUnlock { .. } | IntegrationOp::VaultFetchItem { .. } | IntegrationOp::VaultLock { .. } => true,
            IntegrationOp::Exec { ephemeral_secrets, .. } => !ephemeral_secrets.is_empty(),
            _ => false,
        }
    }

    /// Whether only a node with
    /// [`INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE`] may be sent it:
    /// macOS asked for a permission, or a pane of its settings opened.
    pub fn needs_local_permission_native_feature(&self) -> bool {
        matches!(self, IntegrationOp::LocalPermissionAsk { .. } | IntegrationOp::OpenPrivacyPane { .. })
    }

    /// Whether only a node with [`INTEGRATION_PROFILE_SECRET_COPY_FEATURE`]
    /// may be sent it: secrets copied between two of its profiles.
    pub fn needs_profile_secret_copy_feature(&self) -> bool {
        matches!(self, IntegrationOp::ProfileSecretCopy { .. })
    }

    /// Whether only a node with [`INTEGRATION_MCP_PROBE_FEATURE`] may be
    /// sent it: a probe that checks a stdio MCP server.
    pub fn needs_mcp_probe_feature(&self) -> bool {
        matches!(self, IntegrationOp::Probe { mcp: Some(_), .. })
    }

    /// Whether only a node with [`INTEGRATION_AWS_SSO_FEATURE`] may be sent
    /// it: a run whose profile signs in to AWS IAM Identity Center.
    pub fn needs_aws_sso_feature(&self) -> bool {
        self.run().is_some_and(|run| run.aws_sso.is_some())
    }

    /// Whether only a node with [`INTEGRATION_TELEGRAM_AUTH_FEATURE`] may be
    /// sent it: a run whose profile signs in to Telegram, or the owner's
    /// answer to a live session's prompt.
    pub fn needs_telegram_auth_feature(&self) -> bool {
        matches!(self, IntegrationOp::OwnerStepInput { .. }) || self.run().is_some_and(|run| run.telegram_auth.is_some())
    }

    /// Whether only a node with [`INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE`]
    /// may be sent it: a sign-in to Telegram, or a run of a profile signed
    /// in so. A sign-out uses no app: a profile is signed out whatever its
    /// machine holds.
    pub fn needs_telegram_default_app_feature(&self) -> bool {
        !matches!(self, IntegrationOp::OwnerStep { step: OwnerStep::Logout, .. }) && self.run().is_some_and(|run| run.telegram_auth.is_some())
    }

    /// Whether only a node with [`INTEGRATION_OWNER_STEP_TERMINAL_FEATURE`]
    /// may be sent it: an owner's sign-in, one-shot or live, that runs at a
    /// terminal.
    pub fn needs_owner_step_terminal_feature(&self) -> bool {
        self.run().is_some_and(|run| run.terminal)
    }

    /// Whether only a node with
    /// [`INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE`] may be sent it: an
    /// owner's sign-in that waits for a key at its terminal.
    pub fn needs_owner_step_terminal_enter_feature(&self) -> bool {
        self.run().is_some_and(|run| run.terminal_enter_on.is_some())
    }

    /// Whether only a node with [`INTEGRATION_OAUTH_DEVICE_FEATURE`] may be
    /// sent it: an OAuth device sign-in, or its sign-out.
    pub fn needs_oauth_device_feature(&self) -> bool {
        self.run().is_some_and(|run| run.oauth_device.is_some())
    }

    /// Whether only a node with [`INTEGRATION_OWNER_STEP_STREAM_FEATURE`]
    /// may be sent it: a live sign-in session started, polled, given its
    /// code or called off. An older node would refuse it as an order it cannot read.
    pub fn needs_owner_step_stream_feature(&self) -> bool {
        matches!(self, IntegrationOp::OwnerStepStart { .. } | IntegrationOp::OwnerStepPoll { .. } | IntegrationOp::OwnerStepCancel { .. } | IntegrationOp::OwnerStepInput { .. } | IntegrationOp::OwnerStepCode { .. })
    }

    /// Whether only a node with [`INTEGRATION_OWNER_STEP_INPUT_FEATURE`] may
    /// be sent it: a live sign-in whose standard input waits for the owner's
    /// code, that code, or the second step that takes it.
    pub fn needs_owner_step_input_feature(&self) -> bool {
        matches!(
            self,
            IntegrationOp::OwnerStepCode { .. } | IntegrationOp::OwnerStepStart { stdin_pipe: true, .. } | IntegrationOp::OwnerStep { step: OwnerStep::LoginComplete, .. } | IntegrationOp::OwnerStep { code: Some(_), .. }
        ) || matches!(self, IntegrationOp::OwnerStepStart { step: OwnerStep::LoginComplete, .. })
    }

    /// Whether only a node with [`INTEGRATION_EXEC_STDIN_FEATURE`] may be
    /// sent it: a run with its own standard input, which an older node would
    /// drop.
    pub fn needs_exec_stdin_feature(&self) -> bool {
        matches!(self, Self::Exec { stdin: Some(_), .. })
    }

    /// Whether only a node with [`INTEGRATION_EXEC_OUTPUT_FILE_FEATURE`]
    /// may be sent it: a run whose standard output comes back as bytes for
    /// a file, which an older node would give back as lossy text.
    pub fn needs_exec_output_file_feature(&self) -> bool {
        matches!(self, Self::Exec { raw_stdout: true, .. })
    }

    /// Whether only a node with
    /// [`INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE`] may be sent it: a run
    /// for a file asked for more than its own answer holds, or a piece of
    /// one's output.
    pub fn needs_exec_output_file_stream_feature(&self) -> bool {
        match self {
            Self::ReadOutputPiece { .. } => true,
            Self::Exec { raw_stdout: true, max_output_bytes, .. } => *max_output_bytes > EXEC_OUTPUT_FILE_INLINE_MOST,
            _ => false,
        }
    }

    /// Whether only a node with [`INTEGRATION_MCP_JSON_PROBE_FEATURE`] may
    /// be sent it: a stdio MCP server's test tool whose answer must say
    /// what `expect_json` says.
    pub fn needs_mcp_json_probe_feature(&self) -> bool {
        matches!(self, IntegrationOp::Probe { mcp: Some(McpProbe { tool: Some(_) }), expect_json, .. } if !expect_json.is_empty())
    }

    /// The run it carries, if any.
    pub fn run(&self) -> Option<&IntegrationRunSpec> {
        match self {
            IntegrationOp::Exec { run, .. }
            | IntegrationOp::OwnerStep { run, .. }
            | IntegrationOp::OwnerStepStart { run, .. }
            | IntegrationOp::Probe { run, .. }
            | IntegrationOp::ProfileLocalSigninAdopt { run, .. }
            | IntegrationOp::VaultUnlock { run, .. }
            | IntegrationOp::VaultFetchItem { run, .. }
            | IntegrationOp::VaultLock { run, .. } => Some(run),
            IntegrationOp::ExtensionPairStart { pair, .. }
            | IntegrationOp::ExtensionPairPoll { pair }
            | IntegrationOp::ExtensionPairTest { pair, .. }
            | IntegrationOp::ExtensionPairRevoke { pair, .. }
            | IntegrationOp::ExtensionPairCancel { pair, .. } => Some(&pair.run),
            _ => None,
        }
    }

    /// The integration and the profile whose folder, secrets or sign-in it
    /// reads or writes on its machine, if any: what waits there for a removed
    /// profile of the same name to be gone. Not the removal itself, nor what
    /// only stops a press or a session already under way. A copy's is the one
    /// it writes; the one it reads is [`IntegrationOp::copies_from`].
    pub fn profile_scope(&self) -> Option<(&str, &str)> {
        match self {
            IntegrationOp::ProfileSecretsStatus { integration_id, profile }
            | IntegrationOp::ProfileSecretSet { integration_id, profile, .. }
            | IntegrationOp::ProfileSecretClear { integration_id, profile, .. }
            | IntegrationOp::ProfileSecretImport { integration_id, profile, .. }
            | IntegrationOp::ProfileGitToken { integration_id, profile, .. } => Some((integration_id, profile)),
            IntegrationOp::ProfileSecretCopy { to_integration, to_profile, .. } => Some((to_integration, to_profile)),
            _ => self.run().map(|run| (run.integration_id.as_str(), run.profile.as_str())),
        }
    }

    /// The integration and the profile it copies secrets from on its machine,
    /// if any: beside [`IntegrationOp::profile_scope`], and waited for alike.
    pub fn copies_from(&self) -> Option<(&str, &str)> {
        match self {
            IntegrationOp::ProfileSecretCopy { from_integration, from_profile, .. } => Some((from_integration, from_profile)),
            _ => None,
        }
    }

    /// [`IntegrationOp::run`], to change.
    fn run_mut(&mut self) -> Option<&mut IntegrationRunSpec> {
        match self {
            IntegrationOp::Exec { run, .. }
            | IntegrationOp::OwnerStep { run, .. }
            | IntegrationOp::OwnerStepStart { run, .. }
            | IntegrationOp::Probe { run, .. }
            | IntegrationOp::VaultUnlock { run, .. }
            | IntegrationOp::VaultFetchItem { run, .. }
            | IntegrationOp::VaultLock { run, .. } => Some(run),
            IntegrationOp::ExtensionPairStart { pair, .. }
            | IntegrationOp::ExtensionPairPoll { pair }
            | IntegrationOp::ExtensionPairTest { pair, .. }
            | IntegrationOp::ExtensionPairRevoke { pair, .. }
            | IntegrationOp::ExtensionPairCancel { pair, .. } => Some(&mut pair.run),
            _ => None,
        }
    }

    /// The same order for a node without
    /// [`INTEGRATION_SECRET_ENV_HELPER_FEATURE`]
    /// ([`IntegrationRunSpec::lower_secret_env_helper`]).
    pub fn lower_secret_env_helper(&mut self) {
        if let Some(run) = self.run_mut() {
            run.lower_secret_env_helper();
        }
    }

    /// Whether only a node with [`INTEGRATION_SANDBOX_FEATURE`] may be sent
    /// it: a call from elsewhere, held in the OS's sandbox. Nothing else
    /// needs one, so a node that cannot confine still runs its own
    /// machine's calls, profiles and setup.
    pub fn needs_sandbox_feature(&self) -> bool {
        self.run().is_some_and(IntegrationRunSpec::needs_sandbox_feature)
    }

    /// Whether its run is one run to its end, all a Windows node holds of a
    /// call from elsewhere ([`CallsHeld::container`]): an agent's call, or a
    /// probe that starts no MCP server.
    pub fn runs_once(&self) -> bool {
        matches!(self, IntegrationOp::Exec { .. } | IntegrationOp::Probe { mcp: None, .. })
    }

    /// Whether it reaches the network: its run does
    /// ([`IntegrationRunSpec::reaches_network`]), or its probe asks a site.
    pub fn reaches_network(&self) -> bool {
        matches!(self, IntegrationOp::Probe { http: Some(_), .. }) || self.run().is_some_and(IntegrationRunSpec::reaches_network)
    }

    /// Whether only a node with [`INTEGRATION_EXEC_HELPERS_FEATURE`] may be
    /// sent it: a call from elsewhere whose run names helper programs.
    pub fn needs_exec_helpers_feature(&self) -> bool {
        self.run().is_some_and(IntegrationRunSpec::needs_exec_helpers_feature)
    }

    /// Whether only a node with [`INTEGRATION_EGRESS_CIDRS_FEATURE`] may be
    /// sent it: a call from elsewhere whose run names address ranges.
    pub fn needs_egress_cidrs_feature(&self) -> bool {
        self.run().is_some_and(IntegrationRunSpec::needs_egress_cidrs_feature)
    }

    /// Whether only a node with [`INTEGRATION_EGRESS_PORTS_FEATURE`] may be
    /// sent it: a call from elsewhere whose run names ports besides 443.
    pub fn needs_egress_ports_feature(&self) -> bool {
        self.run().is_some_and(IntegrationRunSpec::needs_egress_ports_feature)
    }

    /// Whether only a node with [`INTEGRATION_PROFILES_V2_FEATURE`] may be
    /// sent it: a run that carries a profile's seed files, folders, file
    /// secrets, required secrets, bound arguments or a baseline switch said
    /// its tool's way, a probe with a cleanup or a site check, an install,
    /// or a profile's kept secrets set, cleared or told present.
    pub fn needs_profiles_v2_feature(&self) -> bool {
        match self {
            IntegrationOp::Probe { run, cleanup_args, http, .. } => run.needs_profiles_v2_feature() || !cleanup_args.is_empty() || http.is_some(),
            IntegrationOp::Install { .. } | IntegrationOp::ProfileSecretsStatus { .. } | IntegrationOp::ProfileSecretSet { .. } | IntegrationOp::ProfileSecretClear { .. } | IntegrationOp::ProfileSecretImport { .. } | IntegrationOp::ProfileLocalSigninAdopt { .. } | IntegrationOp::ProfileSecretCopy { .. } | IntegrationOp::ProfileWipe { .. } => true,
            other => other.run().is_some_and(IntegrationRunSpec::needs_profiles_v2_feature),
        }
    }

    /// Whether only a node with [`INTEGRATION_RUNTIME_V3_FEATURE`] may be
    /// sent it: a run with a profile's file variables or an output
    /// redaction, a probe that checks its test's JSON, or the owner's
    /// sign-out step. Never dropped by a node that does not know them.
    pub fn needs_runtime_v3_feature(&self) -> bool {
        match self {
            IntegrationOp::Probe { expect_json, .. } | IntegrationOp::ProfileLocalSigninAdopt { expect_json, .. } if !expect_json.is_empty() => true,
            IntegrationOp::OwnerStep { step: OwnerStep::Logout, .. } | IntegrationOp::OwnerStepStart { step: OwnerStep::Logout, .. } => true,
            other => other.run().is_some_and(IntegrationRunSpec::needs_runtime_v3_feature),
        }
    }

    /// Whether only a node with [`INTEGRATION_SECRET_CONFIG_FILE_FEATURE`]
    /// may be sent it: any run (an agent's call, a probe, an owner's step)
    /// with a secret config file, never dropped by a node that does not
    /// know one.
    pub fn needs_secret_config_file_feature(&self) -> bool {
        self.run().is_some_and(IntegrationRunSpec::needs_secret_config_file_feature)
    }

    /// Whether only a node with [`INTEGRATION_ISOLATE_HOME_FEATURE`] may be
    /// sent it: any run (an agent's call, a probe, an owner's step) whose
    /// `HOME` is the profile's own, never dropped by a node that does not
    /// know to move it.
    pub fn needs_isolate_home_feature(&self) -> bool {
        self.run().is_some_and(IntegrationRunSpec::needs_isolate_home_feature)
    }
}

/// Secrets on their way to the machine that keeps them, by variable: never
/// printed (`Debug` names the variables alone), never logged, never kept
/// anywhere but that machine's secrets folder.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretMap(pub BTreeMap<String, String>);

impl std::fmt::Debug for SecretMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SecretMap({:?} [private])", self.0.keys().collect::<Vec<_>>())
    }
}

/// Where an [`InstallStep`]'s words name the version's own folder on the
/// hosting machine: `<data>/integrations/installs/<plugin_id>/<version>`,
/// filled in there, never chosen by the hub.
pub const INSTALL_DIR: &str = "/{install_dir}";

/// An integration's install, as the hub worked it out from its manifest's
/// pinned `install` (`pill_plugin::installer`): the hosting node only fills
/// in its own folder ([`INSTALL_DIR`]) and picks its own platform's
/// download. Nothing in it is secret.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallOrder {
    /// The catalog's id: `github`.
    pub integration_id: String,
    /// The installs' folder's name: the manifest's id (`dev.pill.github`),
    /// or, for built-ins running one program from an identical `install`
    /// (`nextcloud-files`, `nextcloud-talk`), the least of their ids, so
    /// they share one install.
    pub plugin_id: String,
    /// The program the integration runs, a bare name ([`program_check`]):
    /// linked into the node's own installs once installed and checked at
    /// its pinned version ([`InstallStep::Command`]): a uv tool's by
    /// `uv tool list` (`uv_package`); an npm package's (`npm_package`, or
    /// from an older hub, `argv[0] == "npm"`) by
    /// `node_modules/<package>/package.json`, the linked program resolving
    /// inside `node_modules/<package>` (neither ever asked); else by its
    /// own `--version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// The exact version pinned, as its folder's name in the plugin's
    /// (`pill_plugin::installer::install_key`, at most 128 bytes): the
    /// version, then after a `+`, joined by `.` in this order, a
    /// commit-pinned git source's `<rev12>`, a uv install's `constraints`
    /// as `c-<digest12>`, its `package_spec`'s extras as `e-<digest12>`,
    /// `s` for an npm or uv install with `allow_scripts` and no commit
    /// pinned, and last, for every uv install, `py<minor>` for the Python
    /// its environment is made with
    /// (`<version>+<rev12>.c-<digest12>.e-<digest12>.py312`,
    /// `<version>+c-<digest12>.s.py312`, `<version>+py312`), so a new
    /// commit, a tightened dependency bound, other extras, scripts turned
    /// on or another Python at the same version is a new folder (the
    /// version itself is the step's `expected_version`);
    /// none for a program already on the machine at any version, or a
    /// hosted MCP server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub step: InstallStep,
    /// The systems its manifest runs on (`runtime.os_support`: `macos`,
    /// `linux`, `windows`): a machine of another system refuses the install
    /// before anything is looked for, written or run ([`os_support_refusal`]:
    /// "Runs on Macs only"). Empty, from an older hub: any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os_support: Vec<String>,
}

/// What installing takes on the hosting machine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InstallStep {
    /// A hosted MCP server: nothing to install.
    #[default]
    Remote,
    /// Look for the program on the machine; install nothing.
    PathCheck {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        program: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_version: Option<String>,
        /// The manifest's `runtime.args`, for an interpreter that pins its
        /// script or module ([`pins_script`]: `node ./server.js`, `python3
        /// -m tool`): only then is the interpreter looked for on the
        /// machine (never installed). Empty for every other program, and
        /// from an older hub, which an interpreter is then refused for.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fixed_args: Vec<String>,
    },
    /// A package manager's install (npm, uv, cargo, Homebrew): this vector,
    /// never through a shell, with an environment cleared but for
    /// [`INSTALL_PASSTHROUGH_ENV`] and `env` laid over it, [`INSTALL_DIR`]
    /// in any word standing for the version's own folder. Then its version
    /// checked, one of three ways:
    ///
    /// - `uv_package` given: by uv's own list (`uv tool list`);
    /// - `npm_package` given, or none from an older hub with
    ///   `argv[0] == "npm"`: `argv[1]` must be `install` and its last word
    ///   `<package>@<expected_version>` (the same package as `npm_package`),
    ///   else the install is refused before npm runs; then by
    ///   `node_modules/<package>/package.json`, the linked program resolving
    ///   inside `node_modules/<package>`;
    /// - else by the program's own `--version`.
    ///
    /// Contract: `uv_package` and `npm_package` are exclusive; a step with
    /// `uv_package` never runs `npm`; `npm_package` is a valid npm package
    /// name and the very package `argv` installs, on an `npm install`
    /// command. Anything else is refused before anything is written or run.
    Command {
        argv: Vec<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        env: BTreeMap<String, String>,
        expected_version: String,
        /// The PyPI name uv's list is read for (`uv tool list`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uv_package: Option<String>,
        /// The npm package name (`name` or `@scope/name`) whose
        /// `node_modules/<package>/package.json` is checked after install.
        /// Never with `uv_package`; only on an `npm install` whose last word
        /// is `<npm_package>@<expected_version>`, else refused before
        /// anything runs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        npm_package: Option<String>,
        /// Where its programs land, under [`INSTALL_DIR`] (`bin`,
        /// `node_modules/.bin`); none: where the package manager puts them
        /// (Homebrew), found on the `PATH`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bin_dir: Option<String>,
        /// Files written into the version's own folder before `argv` runs,
        /// by their path under [`INSTALL_DIR`]: a uv install's
        /// `constraints.txt`, which `--constraints` names. Never a secret.
        /// Each path is checked before anything else, and an install already
        /// there is taken as it is only while each file is in place, a
        /// plain file of exactly these bytes; else they are written again
        /// (`0600`, never through a link) and `argv` run again.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        files: BTreeMap<String, String>,
    },
    /// A release artifact over `https://`, checked by SHA-256 before a byte
    /// of it is written, per platform ([`ReleaseAsset`]), by the names
    /// `pill_plugin::installer::PlatformTarget` gives (`darwin_arm64`).
    ///
    /// `max_download_bytes` and `max_unpacked_bytes`: an audited built-in's
    /// own caps for its release (Lean's toolchain is over 600 MB packed and
    /// over 1 GiB unpacked), in place of the machine's defaults (512 MiB to
    /// download, 1 GiB unpacked) and never past [`RELEASE_DOWNLOAD_CEILING`]
    /// and [`RELEASE_UNPACK_CEILING`], however large asked. The hub sends
    /// them only for a built-in's manifest, never a custom one's.
    Download {
        assets: BTreeMap<String, ReleaseAsset>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_download_bytes: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_unpacked_bytes: Option<u64>,
    },
    /// A step from a newer hub: refused.
    #[serde(other)]
    Unknown,
}

/// The most an audited built-in's `install.max_download_bytes` may raise a
/// release's download to: 2 GiB. A machine holds any larger ask to it.
pub const RELEASE_DOWNLOAD_CEILING: u64 = 2 * 1024 * 1024 * 1024;
/// The most an audited built-in's `install.max_unpacked_bytes` may raise
/// what a release unpacks to in all: 4 GiB. A machine holds any larger ask
/// to it.
pub const RELEASE_UNPACK_CEILING: u64 = 4 * 1024 * 1024 * 1024;

/// One platform's release artifact.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub url: String,
    /// 64 lowercase hex characters.
    pub sha256: String,
    /// The program's path inside the archive, its placeholders filled in
    /// for this platform; none: the artifact is the program itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_path: Option<String>,
}

/// The environment every package-manager install runs with: no telemetry,
/// no update checks, no auto-update (`pill_plugin::installer::INSTALL_ENV`).
pub const INSTALL_ENV: &[(&str, &str)] = &[
    ("DO_NOT_TRACK", "1"),
    ("NO_UPDATE_NOTIFIER", "1"),
    ("NPM_CONFIG_UPDATE_NOTIFIER", "false"),
    ("NPM_CONFIG_FUND", "false"),
    ("NPM_CONFIG_AUDIT", "false"),
    ("HOMEBREW_NO_AUTO_UPDATE", "1"),
    ("HOMEBREW_NO_ANALYTICS", "1"),
    ("HOMEBREW_NO_INSTALL_UPGRADE", "1"),
    ("HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK", "1"),
    ("UV_NO_PROGRESS", "1"),
];

/// The only host variables an install inherits
/// (`pill_plugin::installer::INSTALL_PASSTHROUGH_ENV`): everything else in
/// the node's environment (its tokens, keys and sockets) is cleared first.
pub const INSTALL_PASSTHROUGH_ENV: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "TMPDIR", "TEMP", "TMP", "LANG", "LC_ALL", "LC_CTYPE", // Unix
    "TZ", "RUSTUP_HOME", "CARGO_HOME", // every platform
    // Windows; MSVC's `ProgramFiles`/`PROCESSOR_ARCHITECTURE` are left out
    // until a Windows `allow_scripts` integration needs them.
    "SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "PROGRAMDATA", "PATHEXT", "COMSPEC",
    "SSL_CERT_FILE", "SSL_CERT_DIR", "NODE_EXTRA_CA_CERTS", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "all_proxy", "no_proxy",
];

/// The platform this program was built for, as a [`ReleaseAsset`] is keyed
/// (`darwin_arm64`, `linux_x86_64`): none for another.
pub fn current_platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("darwin_arm64"),
        ("macos", "x86_64") => Some("darwin_x86_64"),
        ("linux", "x86_64") => Some("linux_x86_64"),
        ("linux", "aarch64") => Some("linux_arm64"),
        ("windows", "x86_64") => Some("windows_x86_64"),
        _ => None,
    }
}

/// The system this program was built for, as a manifest's
/// `runtime.os_support` names it (`macos`, `linux`, `windows`): none for
/// another.
pub fn current_os() -> Option<&'static str> {
    match std::env::consts::OS {
        os @ ("macos" | "linux" | "windows") => Some(os),
        _ => None,
    }
}

/// The system a machine's own words for itself name (`macOS 27`, `Ubuntu
/// 24.04`, `linux`, `Windows 11`), as `runtime.os_support` names it: none
/// where the words are empty or name no system known for sure, so a machine
/// of unknown system is never refused on a guess.
pub fn os_kind_of(said: &str) -> Option<&'static str> {
    let said = said.trim().to_lowercase();
    if said.is_empty() {
        return None;
    }
    // Whole words only: `macOS 27`, `Mac OS X`, `OS X`, `Darwin`.
    let words: Vec<&str> = said.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
    let mac_word = words.iter().any(|word| matches!(*word, "macos" | "mac" | "darwin" | "osx"));
    let mac_pair = words.windows(2).any(|pair| matches!(pair, ["mac", "os"] | ["os", "x"]));
    if mac_word || mac_pair {
        return Some("macos");
    }
    if said.contains("windows") {
        return Some("windows");
    }
    const LINUX: &[&str] = &[
        "linux", "ubuntu", "debian", "fedora", "centos", "rhel", "red", "rocky", "almalinux", "alma", "alpine", "arch", "manjaro", "opensuse", "suse", "sles", "nixos", "gentoo", "amazon", "mint", "pop", "raspbian", "kali", "void", "endeavouros", "elementary", "zorin", "oracle", "photon", "flatcar", "clear", "wolfi", "chainguard",
    ];
    said.split(|c: char| !c.is_alphanumeric()).any(|word| LINUX.contains(&word)).then_some("linux")
}

/// Whether a machine of the system it said (`Ubuntu 24.04`) has always run
/// every integration with a `HOME` of the profile's own: a Linux one. A Mac
/// does so only where a run asks for it and its node says it knows how
/// ([`INTEGRATION_ISOLATE_HOME_FEATURE`]). One of unknown system is never
/// taken to.
pub fn home_is_the_profiles(said: &str) -> bool {
    os_kind_of(said) == Some("linux")
}

/// What a member reads where an integration does not run on a machine's
/// system: "Runs on Macs only", "Runs on Linux only", "Runs on Macs and
/// Linux only".
pub fn runs_only(os_support: &[String]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for (kind, name) in [("macos", "Macs"), ("linux", "Linux"), ("windows", "Windows")] {
        if os_support.iter().any(|os| os.eq_ignore_ascii_case(kind)) {
            names.push(name);
        }
    }
    match names.as_slice() {
        [] => "Does not run on this machine's system".to_owned(),
        [one] => format!("Runs on {one} only"),
        [rest @ .., last] => format!("Runs on {} and {last} only", rest.join(", ")),
    }
}

/// Why an integration whose manifest runs on `os_support` is refused on a
/// machine of system `os` (`macos`, `linux`, `windows`): none where it runs
/// there, or where `os_support` is empty (any, as from an older hub).
pub fn os_support_refusal(os_support: &[String], os: &str) -> Option<String> {
    if os_support.is_empty() || os_support.iter().any(|kind| kind.eq_ignore_ascii_case(os)) {
        return None;
    }
    Some(runs_only(os_support))
}

/// The systems a release's platforms (`darwin_arm64`, `linux_x86_64`) are
/// for, as `runtime.os_support` names them, each once.
pub fn release_systems<'a>(platforms: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut systems: Vec<String> = Vec::new();
    for platform in platforms {
        let kind = match platform.split('_').next().unwrap_or_default() {
            "darwin" | "macos" => "macos",
            "linux" => "linux",
            "windows" => "windows",
            _ => continue,
        };
        if !systems.iter().any(|known| known == kind) {
            systems.push(kind.to_owned());
        }
    }
    systems
}

/// One order to the hosting node, under the hub's own id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationOrder {
    pub id: String,
    #[serde(flatten)]
    pub op: IntegrationOp,
}

// ----------------------------------------------------------------- answers

/// A run's standard output kept on its node, past what its answer holds
/// ([`EXEC_OUTPUT_FILE_INLINE_MOST`]): scrubbed before it was written, in a
/// private file the hub reads by `token` ([`IntegrationOp::ReadOutputPiece`])
/// and has removed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputSpool {
    /// The file's one-time name ([`output_spool_token_check`]).
    pub token: String,
    /// Its size.
    pub bytes: u64,
    /// Its SHA-256, lowercase hex.
    pub sha256: String,
}

/// Whether `token` names a kept output ([`OutputSpool::token`]): exactly 32
/// lowercase hex characters, so it is never a path. Checked on both sides.
pub fn output_spool_token_check(token: &str) -> bool {
    token.len() == 32 && token.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// How a refusal starts whose program ran to its end, but whose output
/// could not be scrubbed, so none of it is given back.
pub const RAN_UNSCRUBBED: &str = "the program ran, but its output could not be scrubbed";
/// What a run that redacts its output is refused with when what it printed
/// for a file is no text: it ran, and none of it is given back.
pub const RAN_NOT_TEXT: &str = "this integration redacts its output and cannot write non-UTF-8 binary bytes to `output_file`";

/// Whether a node's refusal of a run ([`IntegrationResult::Refused`]) says
/// its program had started: one past its time was stopped midway, one whose
/// end was lost may have finished, one whose input broke off had read some
/// of it, one whose output could not be given back ran to its end. What it
/// does may be done, so it is never said not to be. Told by the node's
/// words, an older node's too: a test there holds them to these.
pub fn refused_after_start(why: &str) -> bool {
    [" timed out after ", "could not be waited for", "`stdin` could not be written", RAN_UNSCRUBBED, RAN_NOT_TEXT].iter().any(|said| why.contains(said))
}

/// What one run gave back, its secrets scrubbed on the node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationRunOutput {
    /// None when it was ended by a signal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub stdout: String,
    /// A run with `raw_stdout` ([`IntegrationOp::Exec`]): its standard
    /// output as standard base64 of the bytes it wrote, every secret's form
    /// scrubbed ([`scrub_bytes_with_forms`]), `stdout` then empty. None for
    /// any other run, and for one whose output is past
    /// [`EXEC_OUTPUT_FILE_INLINE_MOST`] (`stdout_spool`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout_base64: Option<String>,
    /// Such a run's output, kept on the node to be read a piece at a time:
    /// never beside `stdout_base64`, and never told a caller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout_spool: Option<OutputSpool>,
    /// Why such an output is not kept, in words (no room, a disk that
    /// failed): the run went as the rest of this says, its output is lost.
    /// Neither `stdout_base64` nor `stdout_spool` is then given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout_spool_error: Option<String>,
    #[serde(default)]
    pub stderr: String,
    /// stdout or stderr was longer than asked and was cut.
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub duration_ms: u64,
    /// The whole live view of the cloud browser the run drove, where asked
    /// for ([`IntegrationRunSpec::resolve_browser_use_live_view`]) and told
    /// apart from every other: beside the output, never in it, and for the
    /// hub's memory alone, never the caller's answer. None from an older
    /// node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_view_url: Option<LiveViewUrl>,
}

/// A cloud browser's whole live view, its query a bearer credential for the
/// viewer. It never prints itself (`Debug` says only that there is one),
/// and its memory is wiped as it drops.
#[derive(Clone, PartialEq, Eq)]
pub struct LiveViewUrl(Zeroizing<String>);

impl LiveViewUrl {
    pub fn new(url: String) -> LiveViewUrl {
        LiveViewUrl(Zeroizing::new(url))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for LiveViewUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LiveViewUrl([private])")
    }
}

impl Serialize for LiveViewUrl {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for LiveViewUrl {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<LiveViewUrl, D::Error> {
        String::deserialize(deserializer).map(LiveViewUrl::new)
    }
}

/// A one-time pairing link: for the owner's screen alone. It never prints
/// itself (`Debug` says only that there is one), so no log of a frame or a
/// result holds it, and nothing keeps it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PairLink(pub String);

impl std::fmt::Debug for PairLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PairLink([private])")
    }
}

/// One browser connected to the helper.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectedBrowser {
    pub name: String,
    /// Whether this browser's extension proved it was paired.
    #[serde(default)]
    pub paired: bool,
    /// The browser application (`Google Chrome`, `Microsoft Edge`), where
    /// the helper says it apart from the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The helper's id for it: what revoking or replacing one browser's
    /// pairing names ([`BROWSER_ID`]). Only an id [`arg_id_check`] passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_id: Option<String>,
    /// Whether its extension is online now, where the helper says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<bool>,
}

/// The live checklist of an extension's setup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionPairStatus {
    /// The helper is installed on the machine.
    pub helper_installed: bool,
    /// Its local service answers.
    pub daemon_running: bool,
    /// A browser's extension is connected to it.
    pub extension_connected: bool,
    /// That extension proved its pairing (`Verified`); connected and not
    /// paired is `Connected · Unpaired`.
    pub paired: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub browsers: Vec<ConnectedBrowser>,
    /// The ids of every browser whose pairing the helper keeps active,
    /// connected now or not, where it lists them (`devices_args`). None: it
    /// does not say, or the machine is from before it was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_ids: Option<Vec<String>>,
    /// The browsers the extension's stores serve that are installed on the
    /// machine (`chrome`, `edge`), found best-effort (Ruling 39).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detected_browsers: Vec<String>,
    /// Why a step is not done, in words, its secrets scrubbed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// How the node answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IntegrationResult {
    Ran(IntegrationRunOutput),
    Probed {
        found: bool,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// A pairing link made (Ruling 44): put on the hosting machine's own
    /// clipboard (`copied_on_host`, no link sent), or, only when that
    /// clipboard could not take it, the link itself for the owner's screen
    /// on that same machine.
    PairStarted {
        copied_on_host: bool,
        /// When the link stops working, in milliseconds since the epoch.
        expires_at: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pair_link: Option<PairLink>,
    },
    PairStatus(ExtensionPairStatus),
    PairTested {
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    PairRevoked {
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    PairCancelled {
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    StoreOpened {
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    HostChecked { on_host: bool },
    /// What came of [`IntegrationOp::LocalPermissionAsk`]. `asked`: macOS's
    /// question was put and waited on, so what a check found before it may
    /// no longer stand; false where there was nothing to ask, another
    /// question was up, or nobody waits on the answer (Messages'
    /// Automation). `reason` what still keeps the integration from working,
    /// in Pill's words; none where nothing does.
    LocalPermissionAsked {
        #[serde(default)]
        asked: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// A pane of Privacy & Security opened, or why not
    /// ([`IntegrationOp::OpenPrivacyPane`]).
    PrivacyPaneOpened {
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// The install (Wave B): `installed` when the program is there at the
    /// version pinned, newly or already; `reason` why not, its secrets and
    /// this machine's folders left out.
    Installed {
        installed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// The variables a profile keeps a value for, never the values.
    SecretsStatus { present: Vec<String> },
    /// The variables just kept.
    SecretsSaved { saved: Vec<String> },
    /// The variables just read from an app on the machine and kept, and
    /// the account's name as that app shows it (cleaned, at most
    /// [`ACCOUNT_LABEL_MOST`] characters), never the secret.
    SecretImported {
        saved: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_label: Option<String>,
    },
    /// Whether a sign-in is on the machine, whose, and what more is known
    /// of it: never a secret, a file's contents or a path.
    LocalSigninDetected {
        found: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_hint: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<LocalSigninDetail>,
    },
    /// Whether a sign-in found on the machine is now the profile's, which it
    /// is only once the live check passed with it: the variables sealed, and
    /// whose it is; or why not, with the profile as it was.
    LocalSigninAdopted {
        adopted: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        saved: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fault: Option<LocalSigninFault>,
    },
    /// Whether that press was stopped: not where its sign-in was the
    /// profile's already.
    LocalSigninCancelled { stopped: bool },
    /// The variables just forgotten (those it kept).
    SecretsCleared { cleared: Vec<String> },
    /// What of a removed profile was there and is gone.
    ProfileWiped { removed_secrets: bool, removed_profile_dir: bool },
    /// Threads' sessions purged now (or with none here to purge), and
    /// those deferred until their turn or live work ends.
    ThreadSessionsPurged { purged: Vec<crate::ThreadId>, deferred: Vec<crate::ThreadId> },
    /// A routine's trigger state forgotten: how many keys it had.
    TriggerStateCleared { removed: u32 },
    /// A custom plugin's file, read (§5.3): its text as written, at most
    /// [`MAX_PLUGIN_MANIFEST_BYTES`], and its real path once every link is
    /// followed. The hub checks the text again in full before it keeps it.
    /// `icon_svg` is the SVG text its `icon` names, when it names one,
    /// checked by [`plugin_icon_svg_check`]; an older node never sends it.
    PluginChecked {
        manifest_json: String,
        canonical_file: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon_svg: Option<String>,
    },
    /// What an AppDrop build is ([`IntegrationOp::AppDropInspect`]).
    AppDropInspected(AppDropMetadata),
    /// An AppDrop build uploaded ([`IntegrationOp::AppDropUpload`]): what
    /// AppDrop said of it, field by field, never anything else it said.
    AppDropUploaded {
        size_bytes: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        has_icon: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artifact_type: Option<String>,
    },
    /// A forge profile's Git token ([`IntegrationOp::ProfileGitToken`]):
    /// never printed ([`SecretString`]).
    GitToken { token: SecretString },
    /// A live sign-in session started on the machine, under the hub's id.
    OwnerStepStarted { session_id: String },
    /// What a live session printed since the poll's `after_seq` (scrubbed
    /// on the machine), what was found in it so far, and how it stands.
    OwnerStepEvents {
        session_id: String,
        state: OwnerStepSessionState,
        /// The session's latest event: the next poll's `after_seq`.
        seq: u64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        chunks: Vec<OwnerStepChunk>,
        #[serde(default)]
        parsed: OwnerStepParsed,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// A session called off: `cancelled` when it was running and is ended
    /// now; false when it had ended already or is not known.
    OwnerStepCancelled { session_id: String, cancelled: bool },
    /// The owner's answer handed to its session, or his code written to its
    /// program's standard input: what came of it is the
    /// next poll's (a new prompt, its error, or the session's end).
    OwnerStepInputAccepted { session_id: String },
    /// A vault opened for one lease ([`IntegrationOp::VaultUnlock`]), its
    /// session in the node's memory alone for this long at most.
    VaultUnlocked { expires_in_secs: u32 },
    /// One leased item's value ([`IntegrationOp::VaultFetchItem`]): never
    /// printed ([`SecretString`]); the vault is locked again already.
    VaultItem { value: SecretString },
    /// A vault locked ([`IntegrationOp::VaultLock`]).
    VaultLocked,
    /// A piece of a run's kept output ([`IntegrationOp::ReadOutputPiece`]):
    /// where it starts, the whole file's size, and its bytes as standard
    /// base64. All empty for one only released.
    OutputPiece { offset: u64, size: u64, base64: String },
    /// Not run: why, in words.
    Refused { reason: String },
    /// A result from a newer node.
    #[serde(other)]
    Unknown,
}

/// The node's answer to an [`IntegrationOrder`], under its id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationAnswer {
    pub id: String,
    pub result: IntegrationResult,
}

// ------------------------------------------- a live sign-in session (§15.3)

/// Which of a session's outputs a piece of it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnerStepStream {
    Stdout,
    Stderr,
}

/// A piece of what a live session printed, scrubbed on its machine (every
/// secret its profile keeps, in every form, its integration's own output
/// redaction, terminal escapes stripped). `seq` orders it among the
/// session's events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OwnerStepChunk {
    pub seq: u64,
    pub stream: OwnerStepStream,
    pub text: String,
}

/// How a live sign-in session stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnerStepSessionState {
    /// Its program runs.
    #[default]
    Running,
    /// Its program ended, exit code 0.
    Done,
    /// Its program ended otherwise, or could not run on, or its machine went.
    Failed,
    /// It ran past its time and was ended.
    Expired,
    /// The owner called it off, or no screen watched it any more.
    Cancelled,
}

impl OwnerStepSessionState {
    /// Whether it has ended: nothing more comes of it.
    pub fn is_terminal(self) -> bool {
        self != OwnerStepSessionState::Running
    }

    /// Its wire word.
    pub fn as_str(self) -> &'static str {
        match self {
            OwnerStepSessionState::Running => "running",
            OwnerStepSessionState::Done => "done",
            OwnerStepSessionState::Failed => "failed",
            OwnerStepSessionState::Expired => "expired",
            OwnerStepSessionState::Cancelled => "cancelled",
        }
    }
}

/// What the owner's screen draws of a live sign-in, found in what it printed
/// so far ([`OwnerStepParser`]): the one-time code to type, the `https`
/// page to type it on ([`verification_uri_check`]), the QR drawn in text
/// (`qr_seq` counts each new one that replaced the last), how long the
/// code works where the step said, and the session's short name, which that
/// page shows too so the owner sees it is the same sign-in (`session_hint`,
/// Firebase's `session ID`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OwnerStepParsed {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qr_data: Option<String>,
    #[serde(default)]
    pub qr_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_hint: Option<String>,
    /// What the sign-in asks its owner for now, answered with
    /// [`OWNER_STEP_INPUT_COMMAND`]. Never beside a QR: one replaces the
    /// other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<OwnerStepPrompt>,
    /// Where its program listens for the browser's return. For the hub
    /// alone, which has it caught on the machine the member browses on
    /// ([`crate::wire::HubFrame::OauthCaptureDeliver`]) and never passes it
    /// on to a screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub callback: Option<OwnerStepCallback>,
}

/// The longest path or `state` of an [`OwnerStepCallback`].
const CALLBACK_WORD_MOST: usize = 1024;

/// The loopback address a sign-in's program listens on for the browser's
/// return, and the `state` that return must name, both read from the
/// authorization address it printed. Its `Debug` leaves the `state` out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerStepCallback {
    /// `127.0.0.1` or `localhost`.
    pub host: String,
    /// From [`crate::wire::OAUTH_REDIRECT_PORT_LEAST`].
    pub port: u16,
    pub path: String,
    pub state: String,
}

impl std::fmt::Debug for OwnerStepCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnerStepCallback").field("host", &self.host).field("port", &self.port).field("path", &self.path).finish_non_exhaustive()
    }
}

impl OwnerStepCallback {
    /// The one an authorization address names: an `https` page
    /// ([`verification_uri_check`]) whose `redirect_uri` is a plain loopback
    /// address and which gives a `state`, each once.
    pub fn of(authorize_url: &str) -> Option<OwnerStepCallback> {
        let url = verification_uri_check(authorize_url)?;
        let (_, query) = url.split('#').next()?.split_once('?')?;
        let (host, port, path) = crate::wire::oauth_loopback_of(&crate::wire::oauth_param_of(query, "redirect_uri")?)?;
        OwnerStepCallback { host, port, path, state: crate::wire::oauth_state_of(query)? }.checked()
    }

    /// It, where it is one a return may be handed to: checked where it is
    /// read, and again by the hub. Its path is written into a request.
    fn checked(self) -> Option<OwnerStepCallback> {
        let plain = |text: &str| text.len() <= CALLBACK_WORD_MOST && text.bytes().all(|b| b.is_ascii_graphic());
        let fits = matches!(self.host.as_str(), "127.0.0.1" | "localhost")
            && self.port >= crate::wire::OAUTH_REDIRECT_PORT_LEAST
            && self.path.starts_with('/')
            && !self.path.contains(['?', '#', '@', '\\'])
            && plain(&self.path)
            && !self.state.is_empty()
            && plain(&self.state);
        fits.then_some(self)
    }
}

/// What a live sign-in may ask its owner for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnerStepPromptKind {
    /// The account's phone number.
    Phone,
    /// The code the service sent.
    Code,
    /// The account's own second password.
    Password,
}

impl OwnerStepPromptKind {
    /// Its wire word.
    pub fn as_str(self) -> &'static str {
        match self {
            OwnerStepPromptKind::Phone => "phone",
            OwnerStepPromptKind::Code => "code",
            OwnerStepPromptKind::Password => "password",
        }
    }
}

/// One thing a live sign-in asks its owner for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OwnerStepPrompt {
    pub kind: OwnerStepPromptKind,
    /// Counts the session's prompts: a new one (a wrong code asked again)
    /// always has a higher one.
    pub seq: u64,
    /// The account's own hint for its password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Where the service sent the code, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    /// Why the last answer did not do, in words: never the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl OwnerStepPrompt {
    /// Its words as a screen may show them ([`prompt_text`]).
    fn checked(self) -> OwnerStepPrompt {
        let text = |said: Option<String>| said.as_deref().and_then(prompt_text);
        OwnerStepPrompt { hint: text(self.hint), delivery: text(self.delivery), error: text(self.error), ..self }
    }
}

/// A prompt's words as a screen may show them: escapes stripped, one line,
/// no control or direction-changing character, at most
/// [`OWNER_STEP_PROMPT_TEXT_MOST`] characters. None when nothing is left.
fn prompt_text(said: &str) -> Option<String> {
    one_line(said, OWNER_STEP_PROMPT_TEXT_MOST)
}

/// Why a live sign-in ended, as a screen may show it: cleaned as a prompt's
/// words are ([`prompt_text`]), at most [`OWNER_STEP_ERROR_TEXT_MOST`]
/// characters. None when nothing is left.
pub fn owner_step_error_text(said: &str) -> Option<String> {
    one_line(said, OWNER_STEP_ERROR_TEXT_MOST)
}

/// `said` on one line of plain text, `most` characters of it: no escape,
/// control or direction-changing character. None when nothing is left.
fn one_line(said: &str, most: usize) -> Option<String> {
    let turns = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let flat: String = strip_ansi(said).chars().filter(|c| !turns(*c)).map(|c| if c.is_control() || crate::breaks_line(c) { ' ' } else { c }).collect();
    let text: String = flat.trim().chars().take(most).collect();
    (!text.is_empty()).then_some(text)
}

/// Whether `value` may answer a prompt of `kind`: one non-empty line of at
/// most [`OWNER_STEP_INPUT_MOST`] bytes, no NUL; a phone number of 5 to 20
/// digits, `+`, spaces, dots, dashes and parentheses alone. Why not never
/// holds the value.
pub fn owner_step_input_check(kind: OwnerStepPromptKind, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{INVALID_ARG}: `value` is empty"));
    }
    if value.len() > OWNER_STEP_INPUT_MOST {
        return Err(format!("{INVALID_ARG}: `value` is longer than {OWNER_STEP_INPUT_MOST} bytes"));
    }
    if value.contains(['\r', '\n', '\0']) {
        return Err(format!("{INVALID_ARG}: `value` is one line of text"));
    }
    if kind == OwnerStepPromptKind::Phone {
        let digits = value.bytes().filter(u8::is_ascii_digit).count();
        if !(5..=20).contains(&digits) || !value.trim().char_indices().all(|(at, c)| c.is_ascii_digit() || matches!(c, ' ' | '.' | '-' | '(' | ')') || (at == 0 && c == '+')) {
            return Err(format!("{INVALID_ARG}: `value` is not a phone number: give it with its country code"));
        }
    }
    Ok(())
}

impl OwnerStepParsed {
    /// Whether it sends the owner elsewhere (a code to type, a page to
    /// approve on), Pill's own page maybe asleep meanwhile: its session is
    /// then kept for as long as that works ([`owner_step_idle_limit_ms`]).
    pub fn sends_owner_away(&self) -> bool {
        self.device_code.is_some() || self.verification_uri.is_some()
    }

    /// What is left of it once checked again (the hub's own pass, over a
    /// node's word): an address that is not `https` dropped, a code that is
    /// not one dropped, a QR that is neither block art (at most
    /// [`OWNER_STEP_QR_LINES_MOST`] lines and [`OWNER_STEP_QR_BYTES_MOST`]
    /// bytes) nor a QR's payload on one line ([`qr_payload`],
    /// [`telegram_login_url`]) dropped, a prompt's words cleaned
    /// ([`prompt_text`]) and a QR beside a prompt dropped.
    pub fn checked(mut self) -> OwnerStepParsed {
        self.prompt = self.prompt.map(OwnerStepPrompt::checked);
        if self.prompt.is_some() {
            self.qr_data = None;
        }
        self.verification_uri = self.verification_uri.as_deref().and_then(verification_uri_check);
        self.device_code = self.device_code.filter(|code| code_ok(code));
        self.qr_data = self.qr_data.filter(|qr| {
            if qr_payload(qr) || telegram_login_url(qr) {
                return true;
            }
            let lines: Vec<&str> = qr.split('\n').collect();
            qr.len() <= OWNER_STEP_QR_BYTES_MOST
                && lines.len() <= OWNER_STEP_QR_LINES_MOST
                && lines.iter().filter(|line| qr_line(line)).count() >= OWNER_STEP_QR_LINES_LEAST
                && lines.iter().all(|line| line.trim().is_empty() || qr_line(line))
        });
        self.expires_in_secs = self.expires_in_secs.filter(|secs| (1..=OWNER_STEP_SESSION_MAX_MS / 1000 * 4).contains(secs));
        self.session_hint = self.session_hint.filter(|hint| hint_ok(hint));
        self.callback = self.callback.and_then(OwnerStepCallback::checked);
        self
    }
}

/// Whether `hint` reads as a session's short name: [`OWNER_STEP_HINT_LEAST`]
/// to [`OWNER_STEP_HINT_MOST`] of `A-Z`, `a-z`, `0-9` and `-`, with a letter
/// or digit.
fn hint_ok(hint: &str) -> bool {
    (OWNER_STEP_HINT_LEAST..=OWNER_STEP_HINT_MOST).contains(&hint.len()) && hint.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && hint.bytes().any(|b| b.is_ascii_alphanumeric())
}

/// Whether `code` may be handed to a sign-in's program: something, at most
/// [`OWNER_STEP_PASTED_CODE_MOST`] bytes, with no space or control character (it is
/// one line, one argument). `reject_leading_dash`: it goes in an argument no
/// `--` comes before, where a leading `-` would be read as a flag. Why not,
/// in words that never say the code back.
pub fn owner_step_code_check(code: &str, reject_leading_dash: bool) -> Result<(), String> {
    if code.is_empty() {
        return Err("paste the code the sign-in page showed".into());
    }
    if code.len() > OWNER_STEP_PASTED_CODE_MOST {
        return Err("that is too long to be the sign-in page's code: copy the code alone, then paste it again".into());
    }
    if code.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("the sign-in page's code has no spaces or line breaks: copy the code alone, then paste it again".into());
    }
    if reject_leading_dash && code.starts_with('-') {
        return Err("the sign-in page's code never starts with a dash: copy the code alone, then paste it again".into());
    }
    Ok(())
}

/// Where the pasted code goes in a sign-in's second step: the index of its
/// one [`OWNER_STEP_CODE_ARG`], and whether a `--` comes before it (a leading
/// `-` in the code is then no flag). Refused where there is not exactly one.
pub fn owner_step_code_slot(argv: &[String]) -> Result<(usize, bool), String> {
    let mut slots = argv.iter().enumerate().filter(|(_, arg)| *arg == OWNER_STEP_CODE_ARG).map(|(at, _)| at);
    match (slots.next(), slots.next()) {
        (Some(at), None) => Ok((at, argv[..at].iter().any(|arg| arg == "--"))),
        _ => Err(format!("the sign-in's second step names {OWNER_STEP_CODE_ARG} as exactly one argument")),
    }
}

/// Whether `id` may name a live session: 1 to [`OWNER_STEP_SESSION_ID_MOST`]
/// of `A-Z`, `a-z`, `0-9`, `_` and `-`.
pub fn owner_step_session_id_check(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > OWNER_STEP_SESSION_ID_MOST || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(format!("{INVALID_ARG}: `session_id` is not a sign-in session's id"));
    }
    Ok(())
}

/// The page a one-time code is typed on, as the owner's screen may open
/// it: `https` alone (never `http:`, `javascript:`, `file:` or any other),
/// an ASCII host name with no user or password before it, no space, quote,
/// angle bracket or control character, at most [`URL_MOST`] long. What
/// prose leaves after it (`).,;`) goes. None for anything else.
pub fn verification_uri_check(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches([')', '.', ',', ';', ':', '!', '?', ']', '}', '\'', '"']);
    if url.len() > URL_MOST || url.len() <= "https://".len() || !url.is_char_boundary(8) {
        return None;
    }
    let (scheme, rest) = url.split_at(8);
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    if rest.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '\\' | '{' | '}' | '|' | '^')) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()) => host,
        Some(_) => return None,
        None => authority,
    };
    let labels_ok = host.split('.').all(|label| !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-') && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    if host.is_empty() || host.len() > 253 || !labels_ok {
        return None;
    }
    Some(format!("https://{rest}"))
}

/// Whether `code` reads as a one-time code shown to be typed: 4 to
/// [`OWNER_STEP_CODE_MOST`] of `A-Z`, `a-z`, `0-9` and `-`, with a letter
/// or digit. A short verification phrase (Stripe Link's `"phrase"`:
/// `apple banana cherry`) may hold single spaces between its words, never
/// two in a row, nor one at either end.
fn code_ok(code: &str) -> bool {
    (4..=OWNER_STEP_CODE_MOST).contains(&code.len())
        && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b' ')
        && code.bytes().any(|b| b.is_ascii_alphanumeric())
        && !code.starts_with(' ')
        && !code.ends_with(' ')
        && !code.contains("  ")
}

/// A character a QR drawn in text is made of (`▀`, `▄`, `█` and the rest
/// of the block elements).
fn block(c: char) -> bool {
    ('\u{2580}'..='\u{259f}').contains(&c)
}

/// Whether a printed line is a row of a QR drawn in text: at least eight
/// block characters, and nothing but them and spaces.
fn qr_line(line: &str) -> bool {
    let line = line.trim_end();
    line.chars().filter(|c| block(*c)).count() >= 8 && line.chars().all(|c| block(c) || c == ' ')
}

/// The one address a QR's payload may come wrapped in: WhatsApp's universal
/// link to Linked devices (`wacli` v0.28.0 prints
/// `https://wa.me/settings/linked_devices#2@<ref>,<key>,<key>,<secret>,<n>`),
/// which the phone's camera opens straight in WhatsApp.
pub const WHATSAPP_LINK_QR_PREFIX: &str = "https://wa.me/settings/linked_devices#";

/// Whether a printed line is a QR's own payload, the text a screen draws as
/// a QR (`wacli auth --qr-format text` prints WhatsApp's, one line for each
/// code): a digit, `@`, then at least three `,`-separated parts of `A-Z`,
/// `a-z`, `0-9`, `+`, `/`, `=`, `_` and `-` (`2@<ref>,<key>,<key>,<secret>`),
/// bare or after exactly [`WHATSAPP_LINK_QR_PREFIX`] (no other address), at
/// most [`OWNER_STEP_QR_PAYLOAD_MOST`] bytes in all, nothing else on the line.
pub fn qr_payload(line: &str) -> bool {
    if line.len() > OWNER_STEP_QR_PAYLOAD_MOST {
        return false;
    }
    let line = line.strip_prefix(WHATSAPP_LINK_QR_PREFIX).unwrap_or(line);
    let bytes = line.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_digit() || bytes[1] != b'@' {
        return false;
    }
    let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'_' | b'-'));
    let parts: Vec<&str> = line[2..].split(',').collect();
    parts.len() >= 3 && parts.iter().all(|p| part(p))
}

/// Whether `url` is the address a Telegram sign-in's QR holds, and nothing
/// more: `tg://login?token=` and 8 to 256 of `A-Z`, `a-z`, `0-9`, `_`, `-`.
pub fn telegram_login_url(url: &str) -> bool {
    url.strip_prefix("tg://login?token=").is_some_and(|token| (8..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
}

/// The string value of `"key": "..."` in a line of JSON, unescaped only as
/// far as a code or an address needs (`\/`).
fn json_string<'a>(line: &'a str, key: &str) -> Option<std::borrow::Cow<'a, str>> {
    let quoted = format!("\"{key}\"");
    let at = line.find(&quoted)? + quoted.len();
    let rest = line[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    let value = &rest[..end];
    Some(if value.contains("\\/") { std::borrow::Cow::Owned(value.replace("\\/", "/")) } else { std::borrow::Cow::Borrowed(value) })
}

/// The number of `"key": 123` in a line of JSON.
fn json_number(line: &str, key: &str) -> Option<u64> {
    let quoted = format!("\"{key}\"");
    let at = line.find(&quoted)? + quoted.len();
    let rest = line[at..].trim_start().strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// How long a line says a code works: `expires in 15 minutes`,
/// `expires in 900 seconds`, or `You have 5 minutes to approve this
/// request` (Cloudflare's `cf`), whose unit is a whole word: `you have 3
/// subscriptions` says no time.
fn said_expiry(line: &str) -> Option<u64> {
    let lower = line.to_ascii_lowercase();
    let after = |said: &str| -> Option<(u64, &str)> {
        let rest = &lower[lower.find(said)? + said.len()..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        Some((rest[..digits].parse().ok()?, rest[digits..].trim_start()))
    };
    if let Some((n, unit)) = after("expires in ") {
        if unit.starts_with("min") {
            return Some(n.saturating_mul(60));
        } else if unit.starts_with('s') {
            return Some(n);
        }
    }
    let (n, unit) = after("you have ")?;
    match unit.split(|c: char| !c.is_ascii_alphanumeric()).next()? {
        "minute" | "minutes" | "min" | "mins" => Some(n.saturating_mul(60)),
        "second" | "seconds" | "sec" | "secs" => Some(n),
        _ => None,
    }
}

/// A one-time code a tool's JSON gives: its `user_code`, or a verification
/// `phrase` (Stripe Link's `link-cli auth login --format jsonl`), trimmed.
fn json_code(line: &str) -> Option<String> {
    ["user_code", "phrase"].iter().find_map(|key| json_string(line, key).map(|code| code.trim().to_owned()).filter(|code| code_ok(code)))
}

/// A one-time code a line shows in words: a `XXXX-XXXX` (GitHub's); else,
/// on a prose line that says to enter, type or copy it, the word after
/// `code` (`enter the code FDDKGCQAX`; glab's device sign-in, on stderr:
/// `First copy your one-time code: 0A44L90H`), upper case and digits, 6 to
/// 12 long, with a letter. A line with no such word after `code` gives
/// none (gh's headless `Failed to copy one-time code to clipboard`). A line of JSON (starting `{`, `[` or `"`) is never read as
/// prose: every incur `jsonl` envelope holds `"type"`, so its error
/// (`{"type":"error",...,"error":{"code":"UNKNOWN",...}}`) would give
/// `UNKNOWN` as the code.
fn said_code(line: &str) -> Option<String> {
    let words: Vec<&str> = line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).filter(|w| !w.is_empty()).collect();
    let upper = |w: &str| w.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    for word in &words {
        if let Some((a, b)) = word.split_once('-') {
            if a.len() == 4 && b.len() == 4 && upper(a) && upper(b) {
                return Some((*word).to_owned());
            }
        }
    }
    if line.trim_start().starts_with(['{', '[', '"']) {
        return None;
    }
    let lower = line.to_ascii_lowercase();
    if ["enter", "type", "input", "copy"].iter().any(|verb| lower.contains(verb)) {
        let at = words.iter().position(|w| w.eq_ignore_ascii_case("code"))?;
        let next = words[at + 1..].iter().find(|w| !w.eq_ignore_ascii_case("is"))?;
        let ok = (6..=12).contains(&next.len()) && next.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-') && next.bytes().any(|b| b.is_ascii_uppercase());
        if ok {
            return Some((*next).to_owned());
        }
    }
    None
}

/// The most empty lines between a [`code_prompt`] and its code.
const CODE_PROMPT_BLANKS_MOST: u8 = 2;

/// Whether a line of prose asks for a code and ends before giving it, so
/// the code is on a line of its own below: its last word is `code`, then
/// `:`, and it says to enter, type or input it (`and enter the code:`).
/// Never a line of JSON.
fn code_prompt(line: &str) -> bool {
    let line = line.trim();
    let Some(said) = line.strip_suffix(':').filter(|_| !line.starts_with(['{', '[', '"'])) else { return false };
    let mut words = said.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).filter(|w| !w.is_empty()).rev();
    said.ends_with(|c: char| c.is_ascii_alphanumeric())
        && words.next().is_some_and(|last| last.eq_ignore_ascii_case("code"))
        && words.any(|word| ["enter", "type", "input"].iter().any(|verb| word.eq_ignore_ascii_case(verb)))
}

/// The code on the line a [`code_prompt`] led to: one word alone on it, 6
/// to 12 of `A-Z`, `a-z`, `0-9` and `-`, kept in the case it was printed
/// in (Cloudflare's `JaH6TtUh`, `UTvRueak`). One set in from the margin, as
/// `cf` prints it, is a code whatever its letters; one at the margin only
/// when it does not read as an ordinary word (`Waiting`, `cancelled`): it
/// holds a digit, or a capital after its first letter.
fn prompted_code(line: &str) -> Option<String> {
    let word = line.trim();
    let shaped = (6..=12).contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !word.starts_with('-')
        && !word.ends_with('-')
        && word.bytes().any(|b| b.is_ascii_alphanumeric());
    let set_in = line.starts_with([' ', '\t']);
    let no_plain_word = word.bytes().any(|b| b.is_ascii_digit()) || word.bytes().skip(1).any(|b| b.is_ascii_uppercase());
    (shaped && (set_in || no_plain_word)).then(|| word.to_owned())
}

/// How surely an address in prose is the page to approve a sign-in on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum UriRank {
    /// No page to sign in on.
    #[default]
    Beside,
    /// An address, and nothing more said of it.
    Plain,
    /// One the tool says it opens, or whose own path or query is a
    /// sign-in's ([`uri_rank`]).
    SignIn,
}

/// The words a tool puts right before the page it signs in on.
const SIGN_IN_LEADS: [&str; 3] = ["opening browser to", "authorize url:", "authorization url:"];
/// What a sign-in page's own path holds. Never looked for in its query: an
/// address that comes back to one (`?next=/device`) is none itself.
const SIGN_IN_MARKS: [&str; 4] = ["/auth/", "/authorize", "/activate", "/device"];
/// What a sign-in page's path names as one whole part of it.
const SIGN_IN_PARTS: [&str; 3] = ["login", "oauth", "oauth2"];
/// What a sign-in page's own query gives.
const SIGN_IN_QUERY: [&str; 3] = ["user_code=", "ticket=", "response_type=code"];

/// How surely `url` (checked: [`verification_uri_check`]) is the page to
/// sign in on, `lead` being what its line says before it. A page a tool
/// prints beside its sign-in (its terms, privacy policy, documentation,
/// help, changelog or releases: Heroku's terms and a warning of gcloud's
/// come before their sign-in pages) is [`UriRank::Beside`], unless the tool
/// says it opens it.
fn uri_rank(url: &str, lead: &str) -> UriRank {
    let lead = lead.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '`' | '(')).to_ascii_lowercase();
    if SIGN_IN_LEADS.iter().any(|words| lead.ends_with(words)) {
        return UriRank::SignIn;
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").unwrap_or(&lower);
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, page) = rest.split_at(host_end);
    let page = page.split('#').next().unwrap_or_default();
    let (path, query) = page.split_once('?').unwrap_or((page, ""));
    let beside = ["docs.", "help.", "support."].iter().any(|sub| host.starts_with(sub)) || path.split('/').any(|part| matches!(part, "terms" | "terms-of-service" | "terms-of-use" | "tos" | "privacy" | "privacy-policy" | "releases" | "changelog" | "docs" | "help" | "support"));
    if beside {
        return UriRank::Beside;
    }
    if SIGN_IN_MARKS.iter().any(|mark| path.contains(mark)) || path.split('/').any(|part| SIGN_IN_PARTS.contains(&part)) || query.split('&').any(|pair| SIGN_IN_QUERY.iter().any(|given| pair.starts_with(given))) {
        UriRank::SignIn
    } else {
        UriRank::Plain
    }
}

/// The `https` address in a line most surely a sign-in's ([`uri_rank`]),
/// the first of those alike, checked ([`verification_uri_check`]), never a
/// QR's WhatsApp link ([`WHATSAPP_LINK_QR_PREFIX`]): that is a code to
/// scan, not a page to open, even while its line is still arriving.
fn said_url(line: &str) -> Option<(String, UriRank)> {
    let lower = line.to_ascii_lowercase();
    let mut best: Option<(String, UriRank)> = None;
    let mut from = 0;
    while let Some(at) = lower[from..].find("https://") {
        let start = from + at;
        let end = line[start..].find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`')).map_or(line.len(), |end| start + end);
        from = end.max(start + 1);
        if lower[start..end].starts_with(WHATSAPP_LINK_QR_PREFIX) {
            continue;
        }
        if let Some(url) = verification_uri_check(&line[start..end]) {
            let rank = uri_rank(&url, &line[..start]);
            if rank > best.as_ref().map_or(UriRank::Beside, |(_, rank)| *rank) {
                best = Some((url, rank));
            }
        }
    }
    best
}

/// Where a sign-in's program listens, from the first authorization address
/// of a line that names it ([`OwnerStepCallback::of`]). One at the end of a
/// line not `whole` yet is passed over: more of its `state` may come.
fn said_callback(line: &str, whole: bool) -> Option<OwnerStepCallback> {
    let lower = line.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("https://") {
        let start = from + at;
        let ended = line[start..].find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`'));
        if ended.is_none() && !whole {
            return None;
        }
        let end = ended.map_or(line.len(), |end| start + end);
        if let Some(callback) = OwnerStepCallback::of(&line[start..end]) {
            return Some(callback);
        }
        from = end;
    }
    None
}

/// What a line says after `session ID:`, any case: a session's short name
/// on the same line, or an empty one where the line ends there (the name is
/// then the next line's). None for a line that says no such thing.
fn said_session(line: &str) -> Option<&str> {
    const SAYS: &str = "session id:";
    let at = line.to_ascii_lowercase().find(SAYS)? + SAYS.len();
    Some(line[at..].trim())
}

/// The longest stretch of a line a parser holds before it reads it as one.
const PARSER_CARRY_MOST: usize = 16 * 1024;

/// Reads what a live sign-in prints, a piece at a time, for what the
/// owner's screen draws ([`OwnerStepParsed`]): a one-time code, the page to
/// type it on, how long it works, and a QR, drawn in text or printed as its
/// payload ([`qr_payload`]). A QR drawn in text is shown once its lines are
/// followed by another line, or once the output pauses
/// ([`OwnerStepParser::settle`]). In prose, a sign-in's own page
/// ([`uri_rank`]) replaces an address only mentioned before it. A code may
/// be on a line of its own under the words that ask for it
/// ([`code_prompt`]). Each new QR that replaces the last counts
/// up `qr_seq`, one still being drawn keeps its number. Each output (stdout,
/// stderr) is read as a stream of its own ([`OwnerStepParser::feed_from`]):
/// a line one of them has not ended is never joined to the other's. What it
/// is given is already scrubbed: it holds nothing secret.
#[derive(Clone, Debug, Default)]
pub struct OwnerStepParser {
    parsed: OwnerStepParsed,
    /// The code came from a JSON key: never replaced by one in prose.
    code_from_json: bool,
    /// The address came from a JSON key: never replaced by one in prose.
    uri_from_json: bool,
    /// It is the complete page (`verification_uri_complete`): never
    /// replaced by a plain one.
    uri_complete: bool,
    /// How surely an address from prose is the sign-in's: replaced only by
    /// one more surely so.
    uri_rank: UriRank,
    /// Each output's own lines: stdout, stderr.
    lanes: [Lane; 2],
}

/// One output's state in an [`OwnerStepParser`].
#[derive(Clone, Debug, Default)]
struct Lane {
    /// The line being printed, not ended yet.
    carry: String,
    /// The rows of the QR being printed.
    frame: Vec<String>,
    /// Empty lines inside it, kept until a row follows.
    blanks: usize,
    /// The QR being printed is shown already.
    frame_shown: bool,
    /// The last line said `session ID:` and nothing after it: its name is
    /// the next line that says anything.
    session_next: bool,
    /// The last words asked for a code and did not give it
    /// ([`code_prompt`]): how many more empty lines may come before it.
    code_next: Option<u8>,
    /// The address read from its line not ended yet.
    open_uri: Option<OpenUri>,
}

/// An address read from a line not ended yet, which may be cut short: read
/// again with the rest of its line, in place of what it stood in for.
#[derive(Clone, Debug)]
struct OpenUri {
    url: String,
    before: Option<String>,
    before_rank: UriRank,
}

fn lane_of(stream: OwnerStepStream) -> usize {
    match stream {
        OwnerStepStream::Stdout => 0,
        OwnerStepStream::Stderr => 1,
    }
}

impl OwnerStepParser {
    pub fn new() -> OwnerStepParser {
        OwnerStepParser::default()
    }

    /// What was found so far.
    pub fn parsed(&self) -> &OwnerStepParsed {
        &self.parsed
    }

    /// [`OwnerStepParser::feed_from`] stdout.
    pub fn feed(&mut self, text: &str) -> bool {
        self.feed_from(OwnerStepStream::Stdout, text)
    }

    /// Reads a piece of what one output printed (scrubbed, its escapes
    /// stripped: [`strip_ansi`]); true when what was found changed. A line
    /// not ended yet is read for its code, address and expiry, never as a
    /// QR's row or payload.
    pub fn feed_from(&mut self, stream: OwnerStepStream, text: &str) -> bool {
        let before = self.parsed.clone();
        let i = lane_of(stream);
        self.lanes[i].carry.push_str(text);
        while let Some(at) = self.lanes[i].carry.find('\n') {
            let line: String = self.lanes[i].carry.drain(..=at).collect();
            self.line(i, line.trim_end_matches(['\n', '\r']));
        }
        if self.lanes[i].carry.len() > PARSER_CARRY_MOST {
            let line = std::mem::take(&mut self.lanes[i].carry);
            self.line(i, &line);
        }
        if !self.lanes[i].carry.is_empty() {
            let carry = self.lanes[i].carry.clone();
            self.words(i, &carry, true);
        }
        self.parsed != before
    }

    /// The output paused: on each stream at a line's end, a QR drawn whole,
    /// with nothing after it yet, is shown. True when what was found changed.
    pub fn settle(&mut self) -> bool {
        let mut changed = false;
        for i in 0..self.lanes.len() {
            let lane = &self.lanes[i];
            if lane.carry.is_empty() && lane.frame.len() >= OWNER_STEP_QR_LINES_LEAST {
                let qr = lane.frame.join("\n");
                changed |= self.show(i, qr);
            }
        }
        changed
    }

    /// The output ended: each stream's last line read, and a QR at its end
    /// shown.
    pub fn finish(&mut self) -> bool {
        let before = self.parsed.clone();
        for i in 0..self.lanes.len() {
            let line = std::mem::take(&mut self.lanes[i].carry);
            if !line.is_empty() {
                self.line(i, &line);
            }
            self.end_frame(i);
        }
        self.parsed != before
    }

    fn line(&mut self, i: usize, line: &str) {
        // What a prompt before this line waits for: this line alone, or
        // the next one past an empty line, is read as its code.
        let code_next = self.lanes[i].code_next.take();
        self.line_read(i, line, code_next);
    }

    fn line_read(&mut self, i: usize, line: &str, code_next: Option<u8>) {
        // A screen cleared ([`strip_ansi`]): whatever QR was drawn ends.
        if line.contains('\u{c}') {
            self.end_frame(i);
            let rest: String = line.chars().filter(|c| *c != '\u{c}').collect();
            if !rest.trim().is_empty() {
                self.line(i, &rest);
            }
            return;
        }
        // A QR's payload on a line of its own: each new one is a new QR.
        let trimmed = line.trim();
        if qr_payload(trimmed) {
            self.end_frame(i);
            // A pairing QR is scanned, never opened: any page kept so far is
            // its own WhatsApp link read in part, while the line still came
            // (Review 1 note 2), and goes.
            self.parsed.verification_uri = None;
            self.uri_rank = UriRank::Beside;
            self.lanes[i].open_uri = None;
            if self.parsed.qr_data.as_deref() != Some(trimmed) {
                self.parsed.qr_seq += 1;
                self.parsed.qr_data = Some(trimmed.to_owned());
            }
            return;
        }
        if qr_line(line) {
            let lane = &mut self.lanes[i];
            if lane.frame.len() < OWNER_STEP_QR_LINES_MOST {
                for _ in 0..std::mem::take(&mut lane.blanks) {
                    lane.frame.push(String::new());
                }
                lane.frame.push(line.trim_end().to_owned());
            }
            return;
        }
        if line.trim().is_empty() && !self.lanes[i].frame.is_empty() {
            self.lanes[i].blanks += 1;
            return;
        }
        self.end_frame(i);
        if line.trim().is_empty() {
            self.lanes[i].code_next = code_next.and_then(|left| left.checked_sub(1));
            return;
        }
        if let Some(code) = code_next.and_then(|_| prompted_code(line)).filter(|_| !self.code_from_json) {
            self.parsed.device_code = Some(code);
            return;
        }
        self.session(i, line);
        self.words(i, line, false);
        if code_prompt(line) {
            self.lanes[i].code_next = Some(CODE_PROMPT_BLANKS_MOST);
        }
    }

    /// The session's short name ([`OwnerStepParsed::session_hint`]) in a
    /// whole line: after `session ID:`, or alone on the next line with
    /// words. Never read from a line not ended yet, which could give a part
    /// of one.
    fn session(&mut self, i: usize, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        let after = std::mem::take(&mut self.lanes[i].session_next);
        let hint = match said_session(line) {
            Some("") => {
                self.lanes[i].session_next = true;
                return;
            }
            Some(said) => said.split_whitespace().next().unwrap_or_default().trim_end_matches(['.', ',', ';']),
            None if after => trimmed,
            None => return,
        };
        if hint_ok(hint) {
            self.parsed.session_hint = Some(hint.to_owned());
        }
    }

    fn end_frame(&mut self, i: usize) {
        if self.lanes[i].frame.len() >= OWNER_STEP_QR_LINES_LEAST {
            let qr = self.lanes[i].frame.join("\n");
            self.show(i, qr);
        }
        let lane = &mut self.lanes[i];
        lane.frame.clear();
        lane.blanks = 0;
        lane.frame_shown = false;
    }

    fn show(&mut self, i: usize, qr: String) -> bool {
        if self.parsed.qr_data.as_deref() == Some(qr.as_str()) {
            return false;
        }
        if !self.lanes[i].frame_shown {
            self.parsed.qr_seq += 1;
        }
        self.parsed.qr_data = Some(qr);
        self.lanes[i].frame_shown = true;
        true
    }

    /// Reads `line` of output `i` for a code, an address and an expiry;
    /// `open`: it has not ended yet.
    fn words(&mut self, i: usize, line: &str, open: bool) {
        if let Some(code) = json_code(line) {
            self.parsed.device_code = Some(code);
            self.code_from_json = true;
        } else if !self.code_from_json {
            if let Some(code) = said_code(line) {
                self.parsed.device_code = Some(code);
            }
        }
        // The complete page (the code already in it) over the plain one,
        // in whichever order a tool prints them, on one line or pretty
        // printed over many.
        let complete = ["verification_uri_complete", "verification_url_complete"].iter().find_map(|key| json_string(line, key).and_then(|url| verification_uri_check(&url)));
        let plain = ["verification_uri", "verification_url"].iter().find_map(|key| json_string(line, key).and_then(|url| verification_uri_check(&url)));
        if let Some(url) = complete {
            self.parsed.verification_uri = Some(url);
            self.uri_from_json = true;
            self.uri_complete = true;
        } else if let Some(url) = plain {
            if !self.uri_complete {
                self.parsed.verification_uri = Some(url);
            }
            self.uri_from_json = true;
        } else if !self.uri_from_json {
            self.prose_uri(i, line, open);
        }
        if let Some(callback) = said_callback(line, !open) {
            self.parsed.callback = Some(callback);
        }
        if let Some(secs) = json_number(line, "expires_in").or_else(|| said_expiry(line)).filter(|secs| *secs > 0) {
            self.parsed.expires_in_secs = Some(secs);
        }
    }

    /// The page in a line of prose, kept over one less surely the
    /// sign-in's ([`uri_rank`]). What an earlier piece of the same line gave
    /// is taken back first: that address may have been cut short.
    fn prose_uri(&mut self, i: usize, line: &str, open: bool) {
        if let Some(cut) = self.lanes[i].open_uri.take() {
            if self.parsed.verification_uri.as_deref() == Some(cut.url.as_str()) {
                self.parsed.verification_uri = cut.before;
                self.uri_rank = cut.before_rank;
            }
        }
        let Some((url, rank)) = said_url(line) else { return };
        if rank <= self.uri_rank {
            return;
        }
        let before = self.parsed.verification_uri.replace(url.clone());
        let before_rank = std::mem::replace(&mut self.uri_rank, rank);
        if open {
            self.lanes[i].open_uri = Some(OpenUri { url, before, before_rank });
        }
    }
}

/// `text` as a screen shows it, without a terminal's escapes: colours,
/// cursor moves, titles (`ESC ]`) and character sets dropped, `\r` and
/// other control characters dropped but `\n` and `\t`. A whole screen
/// cleared (`ESC [2J`, `ESC [3J`, `ESC c`) becomes a form feed (`\u{c}`),
/// so a QR drawn again over the last reads as a new one.
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    let mut params = String::new();
                    for n in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            if n == 'J' && (params == "2" || params == "3") {
                                out.push('\u{c}');
                            }
                            break;
                        }
                        if params.len() < 32 {
                            params.push(n);
                        }
                    }
                }
                Some(']' | 'P' | '_' | '^') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' {
                            break;
                        }
                        if n == '\u{1b}' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                Some('(' | ')' | '*' | '+' | '#' | '%') => {
                    chars.next();
                }
                Some('c') => out.push('\u{c}'),
                Some(_) | None => {}
            },
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// How many bytes at the end of `text` are a terminal escape not ended yet:
/// held back until the rest of it is read, so no piece of one is shown.
pub fn ansi_hold(text: &str) -> usize {
    let Some(at) = text.rfind('\u{1b}') else { return 0 };
    if text.len() - at > 256 {
        return 0;
    }
    let rest = &text[at + 1..];
    let ended = match rest.chars().next() {
        None => false,
        Some('[') => rest[1..].chars().any(|n| ('\u{40}'..='\u{7e}').contains(&n)),
        Some(']' | 'P' | '_' | '^') => rest.contains('\u{7}') || rest[1..].contains('\u{1b}'),
        Some('(' | ')' | '*' | '+' | '#' | '%') => rest.chars().nth(1).is_some(),
        Some(_) => true,
    };
    if ended { 0 } else { text.len() - at }
}

/// What a machine says of a run whose profile lacks a secret its way in
/// requires, before it names which: the hub reads it there to hand over
/// again what it keeps for that profile.
pub fn missing_secrets_said(integration: &str, profile: &str) -> String {
    format!("{integration} profile `{profile}` is missing required secret(s)")
}

/// Every form of every secret of at least [`MIN_SECRET_LEN`] bytes that
/// [`scrub`] replaces, longest first.
pub fn scrub_forms(secrets: &[String]) -> Vec<String> {
    let mut forms: Vec<String> = secrets.iter().filter(|s| s.len() >= MIN_SECRET_LEN).flat_map(|s| secret_forms(s)).collect();
    forms.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    forms.dedup();
    forms
}

/// How many bytes at the end of `text` could be the start of a secret
/// ([`scrub_forms`]) the rest of which is not read yet: held back until it
/// is, so a secret split across two reads is scrubbed whole and never goes
/// out in part. Any whole secret that cut would split
/// ([`cut_outside_patterns`]) is held back with it, so what a streaming
/// caller sends never ends in an unscrubbed prefix of one (`#23538` PE1).
/// On a character's boundary.
pub fn secret_hold(text: &str, forms: &[String]) -> usize {
    let longest = forms.iter().map(String::len).max().unwrap_or(0);
    if longest < 2 {
        return 0;
    }
    let floor = text.len().saturating_sub(longest - 1);
    let mut hold = 0;
    for start in floor..text.len() {
        if !text.is_char_boundary(start) {
            continue;
        }
        let tail = &text[start..];
        if forms.iter().any(|form| form.len() > tail.len() && form.starts_with(tail)) {
            hold = text.len() - start;
            break;
        }
    }
    if hold == 0 {
        return 0;
    }
    let cut = cut_outside_patterns(text.as_bytes(), text.len() - hold, forms);
    debug_assert!(text.is_char_boundary(cut));
    text.len() - cut
}

// ------------------------------------------------------------------ checks

/// Whether `name` is an environment variable's name: `A-Z`, `0-9`, `_`, not
/// starting with a digit.
pub fn env_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase() || c == '_') && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Exact variable names a manifest may never set, nor a secret or profile
/// variable be named: they change what program runs or loads, where its
/// traffic goes, which certificates it trusts (or whether it checks them at
/// all), or where a profile lives.
pub const DANGEROUS_ENV: &[&str] = &[
    "PATH", "PATHEXT", "COMSPEC", "IFS", "BASH_ENV", "ENV", "ZDOTDIR", "PS4", "PROMPT_COMMAND", "HOME", "SHELL", "NODE_OPTIONS", "NODE_PATH", "NODE_EXTRA_CA_CERTS", "PYTHONSTARTUP", "PYTHONPATH", "PYTHONHOME",
    "PYTHONUSERBASE", "PERL5OPT", "PERL5LIB", "PERLLIB", "RUBYOPT", "RUBYLIB", "JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS", "DOTNET_STARTUP_HOOKS", "LUA_INIT", "LUA_PATH", "LUA_CPATH", "GCONV_PATH",
    "GIT_SSH", "GIT_SSH_COMMAND", "GIT_ASKPASS", "SSH_ASKPASS", "GIT_EXEC_PATH", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM", "GIT_CONFIG_COUNT", "GIT_CONFIG_PARAMETERS", "GIT_EXTERNAL_DIFF", "GIT_PROXY_COMMAND",
    "GIT_TEMPLATE_DIR", "BROWSER", "GH_BROWSER", "LESS", "LESSOPEN", "LESSCLOSE", "HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "NO_PROXY", "SSL_CERT_FILE", "SSL_CERT_DIR", "REQUESTS_CA_BUNDLE", "CURL_CA_BUNDLE",
    "LOCALDOMAIN", "HOSTALIASES", "RES_OPTIONS", "PYTHONSAFEPATH",
    // `off` (an opt-out value) stops Go checking modules against the checksum database.
    "GOSUMDB",
    // TLS downgrades: a "1" or a "0" here turns certificate checks off.
    "NODE_TLS_REJECT_UNAUTHORIZED", "GIT_SSL_NO_VERIFY", "VAULT_SKIP_VERIFY", "BAO_SKIP_VERIFY", "CLOUDSDK_AUTH_DISABLE_SSL_VALIDATION", "AZURE_CLI_DISABLE_CONNECTION_VERIFICATION", "PYTHONHTTPSVERIFY",
    // Turns an Electron app (VS Code's `code`, Slack, ...) into a bare `node`.
    "ELECTRON_RUN_AS_NODE",
    // Turn any Bun-compiled standalone CLI into a full `bun` (`BUN_BE_BUN=1`
    // passes the opt-out values), feed it extra runtime flags, or open its
    // debugger (`BUN_INSPECT`; `BUN_INSPECT_*` below, `BUN_INSPECT_PRELOAD`
    // among them, loads code before the program).
    "BUN_BE_BUN", "BUN_OPTIONS", "BUN_INSPECT",
    // A JVM's classes and startup options beyond the `JAVA_*` ones above:
    // `CLASSPATH` puts classes ahead of a pinned JAR's, IBM's and OpenJ9's
    // option variables load agents or set system properties, `JAVA_HOME`
    // picks the `java` macOS's `/usr/bin/java` runs, and
    // `JAVA_LIBRARY_PATH` puts native libraries ahead on macOS HotSpot's
    // `java.library.path`.
    "CLASSPATH", "IBM_JAVA_OPTIONS", "OPENJ9_JAVA_OPTIONS", "JAVA_HOME", "JAVA_LIBRARY_PATH",
    // ImageMagick's configuration and coder module folders, and the install
    // folder it reads both from (`MAGICK_HOME`): the node points
    // `MAGICK_CONFIGURE_PATH` at its own strict `policy.xml` on a proxied
    // run, and a manifest that set any of them could load another policy or
    // coder in its place.
    "MAGICK_CONFIGURE_PATH", "MAGICK_CODER_MODULE_PATH", "MAGICK_CODER_FILTER_PATH", "MAGICK_HOME",
    // OpenSSL's own configuration and the native modules it loads, the roots
    // Git and gRPC trust, and whether Node's own `fetch` reads the proxy
    // variables, which the node alone says.
    "OPENSSL_CONF", "OPENSSL_MODULES", "OPENSSL_ENGINES", "GIT_SSL_CAINFO", "GIT_SSL_CAPATH", "NODE_USE_ENV_PROXY", "GRPC_DEFAULT_SSL_ROOTS_FILE_PATH",
];

/// Prefixes of the same kind. `TELEGRAM_PROXY_*` is where telegram-mcp's
/// traffic goes (one more set per account, by suffix): the node alone says
/// it, on a call from elsewhere.
pub const DANGEROUS_ENV_PREFIXES: &[&str] = &["LD_", "DYLD_", "XDG_", "GIT_CONFIG_KEY_", "GIT_CONFIG_VALUE_", "NPM_CONFIG_", "LUA_INIT_", "BASH_FUNC_", "BUN_INSPECT_", "TELEGRAM_PROXY_"];

/// Words that, anywhere in a variable's name, mark a switch that weakens
/// TLS or another safety check (`TOOL_SKIP_VERIFY`, `X_NO_VERIFY`,
/// `ACME_INSECURE`, `FOO_DISABLE_SSL_CHECKS`, `CONSUL_HTTP_SSL_VERIFY`,
/// `RCLONE_NO_CHECK_CERTIFICATE`), or that writes TLS keys out
/// (`SSLKEYLOGFILE`), whatever the tool: a manifest may not set one, even
/// to `0` or `false`, since that is exactly the value that turns a check off.
pub const DANGEROUS_ENV_WORDS: &[&str] = &[
    "SKIP_VERIFY", "NO_VERIFY", "TLS_REJECT_UNAUTHORIZED", "DISABLE_SSL", "INSECURE", "SKIP_TLS_VERIFY", "SSL_VERIFY", "TLS_VERIFY", "VERIFY_SSL", "STRICT_SSL", "CHECK_CERTIFICATE", "SSLKEYLOG",
];

/// Whether `name` changes what runs, where it lives or whether it checks
/// certificates ([`DANGEROUS_ENV`], [`DANGEROUS_ENV_PREFIXES`],
/// [`DANGEROUS_ENV_WORDS`]), whatever its case.
pub fn is_dangerous_env(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    DANGEROUS_ENV.contains(&upper.as_str()) || DANGEROUS_ENV_PREFIXES.iter().any(|prefix| upper.starts_with(prefix)) || DANGEROUS_ENV_WORDS.iter().any(|word| upper.contains(word))
}

/// What the node itself tells a hosted MCP server's process, over anything
/// else: `PILL_THREAD_ID`, the thread whose session it serves (the node's
/// `mcp_host::THREAD_ID_ENV`). Never a manifest's to declare
/// ([`env_reserved`]), so none says it in `env_defaults`, `profile_env` or
/// `secret_envs` and is quietly overridden.
pub const HOST_SET_ENV: &[&str] = &["PILL_THREAD_ID"];

/// Beyond the manifest's lists, exact names [`env_reserved`] refuses: what
/// the node keeps as the person's (`USER`, `EDITOR`, ...) or loads code from
/// (`GEM_*`, `CLASSPATH`). `scripts/audit-integrations.mjs`
/// (`ENV_RESERVED_EXTRA`) and the schema's `safe_env_name` list them too.
pub const NODE_RESERVED_ENV: &[&str] = &["GEM_HOME", "GEM_PATH", "CLASSPATH", "EDITOR", "VISUAL", "PAGER", "USER", "LOGNAME"];

/// Prefixes [`env_reserved`] refuses, wider than the manifest's: every
/// `GIT_CONFIG*` (the profile's own Git config is the node's to set) and
/// every `BUN_INSPECT*`.
pub const NODE_RESERVED_ENV_PREFIXES: &[&str] = &["GIT_CONFIG", "BUN_INSPECT"];

/// Whether nothing the hub sends may set `name`: the isolation, the
/// telemetry baseline, every variable a manifest may never set
/// ([`is_dangerous_env`], the same lists `pill-plugin` checks manifests
/// against) and a few more that change what program runs, what it loads or
/// where its files live, and [`HOST_SET_ENV`]. Always a superset of
/// [`is_dangerous_env`]: the node's backstop behind the manifest's own
/// checks.
pub fn env_reserved(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    is_dangerous_env(&upper)
        || NODE_RESERVED_ENV.contains(&upper.as_str())
        || HOST_SET_ENV.contains(&upper.as_str())
        || NODE_RESERVED_ENV_PREFIXES.iter().any(|prefix| upper.starts_with(prefix))
        || ISOLATED_ENV.iter().any(|(var, _)| *var == upper)
        || ISOLATED_HOME.0 == upper
        || TELEMETRY_BASELINE.iter().any(|(var, _)| *var == upper)
}

/// Whether `name` is of the family of variables `run`'s own program reads:
/// its first word is that of the integration, the program or a variable the
/// run sets (`STRIPE_CLI_UNIX_SOCKET`, for `stripe`), or one starts the
/// other (`EDGAR_IDENTITY`, for `edgartools`).
fn of_the_programs_own(run: &IntegrationRunSpec, name: &str) -> bool {
    let first = |said: &str| said.split(|c: char| !c.is_ascii_alphanumeric()).find(|word| !word.is_empty()).unwrap_or_default().to_ascii_uppercase();
    let word = first(name);
    let id = run.integration_id.rsplit('.').next().unwrap_or_default();
    let program = run.program.rsplit(['/', '\\']).next().unwrap_or_default();
    let joined = |said: &str| said.chars().filter(char::is_ascii_alphanumeric).collect::<String>();
    let set = run.secret_envs.iter().chain(&run.file_secret_envs).chain(&run.required_secret_envs);
    let set = set.chain(run.profile_env.keys()).chain(run.env_defaults.keys()).chain(run.profile_dirs.keys()).chain(run.profile_files.keys());
    let families = [first(id), first(program), first(&joined(id)), first(&joined(program))].into_iter().chain(set.map(|var| first(var)));
    let starts = |long: &str, short: &str| short.len() >= 4 && long.starts_with(short);
    !word.is_empty() && families.filter(|family| !family.is_empty()).any(|family| family == word || starts(&family, &word) || starts(&word, &family))
}

/// Whether a variable's name says it holds a credential, by its last word:
/// never where a program connects, what it loads or whom it acts for.
fn says_a_credential(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let last = upper.rsplit('_').next().unwrap_or_default();
    ["PAT", "PASSPHRASE"].contains(&last) || ["KEY", "TOKEN", "SECRET", "PASSWORD"].iter().any(|word| last.ends_with(word))
}

/// Whether a variable's name says it holds a plain value or a sign-in's
/// name, by its last word: a name of the agent's own (`LEASED_VALUE`,
/// `DB_USER`).
fn says_a_value(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["VALUE", "USER", "USERNAME", "LOGIN", "EMAIL"].contains(&upper.rsplit('_').next().unwrap_or_default())
}

/// Whether a leased value may not go in `name` for `run`, in any case: what
/// the isolation, the baseline or pill itself sets ([`env_reserved`],
/// `PATH`, `HOME`, `LD_*`, `DYLD_*`, any `PILL_*`), any variable the
/// run's own profile, defaults, folders, files or kept secrets set, and any
/// other whose name does not say what it holds: only one that says a
/// credential ([`says_a_credential`]), or, outside the program's own family
/// ([`of_the_programs_own`]), a value or a sign-in's name
/// ([`says_a_value`]). A program reads settings under other tools' names too
/// (`firebase` sends its kept token to `FIRESTORE_URL`), so no list of the
/// bad ones would do. Read by the hub before a one-shot lease is taken, and
/// again by the node.
pub fn ephemeral_env_reserved(run: &IntegrationRunSpec, name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    env_reserved(name)
        || ["PATH", "HOME"].contains(&upper.as_str())
        || ["LD_", "DYLD_", "PILL_"].iter().any(|prefix| upper.starts_with(prefix))
        || run.secret_envs.iter().chain(&run.file_secret_envs).chain(&run.required_secret_envs).any(|said| said.eq_ignore_ascii_case(name))
        || run.profile_env.keys().chain(run.env_defaults.keys()).chain(run.profile_dirs.keys()).chain(run.profile_files.keys()).any(|said| said.eq_ignore_ascii_case(name))
        || !(says_a_credential(name) || (says_a_value(name) && !of_the_programs_own(run, name)))
}

/// Whether `server` may be set as a Bitwarden profile's own server: an
/// `https://` address of at most [`URL_MOST`] bytes with a host (and a port
/// from 1 to 65535, if any) and nothing else that could steer it: no user,
/// query, fragment, backslash, quote, space or control character, and never
/// a flag. Read by the hub before it sends one and again by the node.
pub fn vault_server_check(server: &str) -> Result<(), String> {
    let bad = || Err("that is not a Bitwarden server's https:// address".to_owned());
    const SCHEME: &str = "https://";
    if server.len() > URL_MOST || !server.get(..SCHEME.len()).is_some_and(|head| head.eq_ignore_ascii_case(SCHEME)) {
        return bad();
    }
    let rest = &server[SCHEME.len()..];
    if rest.chars().any(|c| !c.is_ascii_graphic() || matches!(c, '?' | '#' | '@' | '\\' | '"' | '\'' | '`' | '<' | '>' | '{' | '}' | '|' | '^')) {
        return bad();
    }
    let authority = rest.split('/').next().unwrap_or_default();
    let (host_ok, port) = match authority.strip_prefix('[') {
        Some(bracketed) => {
            let Some((host, after)) = bracketed.split_once(']') else { return bad() };
            let port = match after {
                "" => None,
                after => match after.strip_prefix(':') {
                    Some(port) => Some(port),
                    None => return bad(),
                },
            };
            (host.parse::<std::net::Ipv6Addr>().is_ok(), port)
        }
        None => {
            let (host, port) = authority.split_once(':').map_or((authority, None), |(host, port)| (host, Some(port)));
            let labels = host.split('.').all(|label| !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-') && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
            (host.len() <= 253 && labels, port)
        }
    };
    let port_ok = port.is_none_or(|port| port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|port| port > 0));
    if !host_ok || !port_ok {
        return bad();
    }
    Ok(())
}

/// Whether two vault servers' addresses are one, their case and a trailing
/// `/` aside: a server set already is never set again (`bw` refuses to
/// while it is signed in).
pub fn same_vault_server(a: &str, b: &str) -> bool {
    a.trim().trim_end_matches('/').eq_ignore_ascii_case(b.trim().trim_end_matches('/'))
}

/// Whether `value` turns a [`TELEMETRY_BASELINE`] switch on as surely as
/// its forced `1`: `1`, or `true` (Heroku's
/// `DISABLE_TELEMETRY=true`). Anything else is put back to `1`.
pub fn baseline_equivalent(value: &str) -> bool {
    value == "1" || value == "true"
}

/// Whether `ip` may be reached from a profile's own values: never this
/// machine, a private, shared (CGNAT `100.64.0.0/10`), link-local,
/// unique-local (`fc00::/7`), multicast, broadcast, documentation,
/// benchmarking, reserved or unspecified address, nor an IPv6 address that
/// carries one of those as IPv4 (`::ffff:a.b.c.d`, `::a.b.c.d`, NAT64 and
/// 6to4).
pub fn ip_is_public(ip: std::net::IpAddr) -> bool {
    use std::net::{IpAddr, Ipv4Addr};
    fn v4(ip: Ipv4Addr) -> bool {
        let [a, b, c, _] = ip.octets();
        !(ip.is_private()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_unspecified()
            || ip.is_broadcast()
            || ip.is_multicast()
            || ip.is_documentation()
            || a == 0
            || a >= 240
            || (a == 100 && (64..128).contains(&b))
            || (a == 192 && b == 0 && c == 0)
            || (a == 198 && (18..20).contains(&b)))
    }
    match ip {
        IpAddr::V4(ip) => v4(ip),
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return v4(mapped);
            }
            let segments = ip.segments();
            // `::a.b.c.d` (IPv4-compatible), IPv4-translated
            // `::ffff:0:a.b.c.d`, NAT64 `64:ff9b::/96` and 6to4 `2002::/16`
            // carry an IPv4 address of their own.
            let tail = Ipv4Addr::new((segments[6] >> 8) as u8, segments[6] as u8, (segments[7] >> 8) as u8, segments[7] as u8);
            let translated = segments[..4].iter().all(|s| *s == 0) && segments[4] == 0xffff && segments[5] == 0;
            if segments[..6].iter().all(|s| *s == 0) || translated || (segments[0] == 0x64 && segments[1] == 0xff9b && segments[2..6].iter().all(|s| *s == 0)) {
                return !ip.is_unspecified() && !ip.is_loopback() && v4(tail);
            }
            // Teredo `2001::/32` (its server and client are IPv4 addresses
            // of their own) and local NAT64 `64:ff9b:1::/48`: never reached.
            if (segments[0] == 0x2001 && segments[1] == 0) || (segments[0] == 0x64 && segments[1] == 0xff9b && segments[2] == 1) {
                return false;
            }
            if segments[0] == 0x2002 {
                return v4(Ipv4Addr::new((segments[1] >> 8) as u8, segments[1] as u8, (segments[2] >> 8) as u8, segments[2] as u8));
            }
            !(ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (segments[0] & 0xfe00) == 0xfc00
                || (segments[0] & 0xffc0) == 0xfe80
                || (segments[0] & 0xffc0) == 0xfec0
                || (segments[0] == 0x2001 && segments[1] == 0x0db8)
                // Benchmarking `2001:2::/48`, ORCHIDv2 `2001:20::/28` and the
                // newer documentation space `3fff::/20`: no host's.
                || segments[..3] == [0x2001, 2, 0]
                || (segments[0] == 0x2001 && (segments[1] & 0xfff0) == 0x20)
                || (segments[0] == 0x3fff && segments[1] < 0x1000)
                || (segments[0] == 0x0100 && segments[1..4].iter().all(|s| *s == 0)))
        }
    }
}

/// Whether `url` is an address an [`HttpProbe`] may be sent to, before its
/// host is resolved: `https://`, at most [`URL_MOST`], no user, no
/// whitespace, control character or backslash, a host that is not this
/// machine (`localhost`, `*.localhost`, `*.local`, `*.internal`) and, when
/// written as an address, a public one ([`ip_is_public`]). What it resolves
/// to is checked again on the node. Its host and port.
pub fn http_probe_url_check(url: &str) -> Result<(String, u16), String> {
    let refused = |why: &str| Err(format!("the site's address {why}"));
    if url.len() > URL_MOST || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return refused("is too long, or holds whitespace, a control character or a backslash");
    }
    let Some(rest) = url.strip_prefix("https://") else { return refused("is not https://") };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return refused("names a user");
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(bracketed) => {
            let (host, after) = bracketed.split_once(']').ok_or("the site's address has an unclosed [")?;
            (host.to_owned(), after.strip_prefix(':'))
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_owned(), Some(port)),
            None => (authority.to_owned(), None),
        },
    };
    let port = match port {
        None => 443,
        Some(port) => match port.parse::<u16>() {
            Ok(port) if port > 0 => port,
            _ => return refused("has a port that is not 1 to 65535"),
        },
    };
    // A trailing dot is another name to the resolver than the one pinned:
    // never taken.
    if host.ends_with('.') {
        return refused("ends its host with a dot");
    }
    let host = host.to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || [".localhost", ".local", ".internal", ".home.arpa"].iter().any(|end| host.ends_with(end)) {
        return refused("is this machine or its own network");
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if !ip_is_public(ip) {
            return refused("is a private, loopback or link-local address");
        }
    } else if !host.contains('.') || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') || host.split('.').all(|label| label.bytes().all(|b| b.is_ascii_digit())) {
        return refused("has a host that is not a name");
    }
    Ok((host, port))
}

/// Headers an [`HttpProbe`] may never put its secret in: the request's own
/// framing, routing and cookies.
const HTTP_PROBE_HEADERS_REFUSED: &[&str] = &["host", "content-length", "content-type", "transfer-encoding", "connection", "keep-alive", "upgrade", "te", "trailer", "cookie", "depth", "expect", "forwarded"];

/// Whether `probe` is one a node may make ([`HttpProbe`]): its address
/// ([`http_probe_url_check`]); Basic auth's user one line of text, or no
/// user where the secret goes in a header, whose name is a plain token and
/// none of the request's own; its secret's variable named; and each answer
/// besides a 2xx a refusal (`4xx`) with plain words to look for. Its
/// address's host and port.
pub fn http_probe_check(probe: &HttpProbe) -> Result<(String, u16), String> {
    let pinned = http_probe_url_check(&probe.url)?;
    if !env_name_ok(&probe.password_env) {
        return Err("the site's secret is not one variable".into());
    }
    match &probe.header {
        None => {
            if probe.user.is_empty() || probe.user.len() > 256 || probe.user.chars().any(|c| c.is_control()) {
                return Err("the site's user is not one line of text".into());
            }
        }
        Some(header) => {
            if !probe.user.is_empty() {
                return Err("the site's check sends its secret in a header and names a user too".into());
            }
            let token = !header.name.is_empty() && header.name.len() <= 64 && header.name.starts_with(|c: char| c.is_ascii_alphabetic()) && header.name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
            let lower = header.name.to_ascii_lowercase();
            if !token || HTTP_PROBE_HEADERS_REFUSED.contains(&lower.as_str()) || lower.starts_with("proxy-") {
                return Err(format!("the site's check may not send its secret in a {:?} header", header.name));
            }
            if header.bearer && lower != "authorization" {
                return Err("only an Authorization header is Bearer".into());
            }
        }
    }
    if probe.also_ok.len() > HTTP_PROBE_ALSO_OK_MOST {
        return Err(format!("the site's check takes at most {HTTP_PROBE_ALSO_OK_MOST} answers besides a 2xx"));
    }
    let plain = |words: &str| !words.is_empty() && words.len() <= 64 && words.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.');
    for also in &probe.also_ok {
        if !(400..=499).contains(&also.status) || !plain(&also.body_contains) {
            return Err("an answer the site's check takes besides a 2xx is a 4xx refusal with plain words to look for".into());
        }
    }
    if probe.ok_body_contains.as_deref().is_some_and(|words| !plain(words)) {
        return Err("what a 2xx from the site's check must hold is plain words".into());
    }
    Ok(pinned)
}

/// What a site's answer to an [`HttpProbe`] says of its sign-in: a 2xx
/// (whose `body` holds `ok_body_contains`, where it names words), or one of
/// its `also_ok` refusals whose `body` holds its words, passes; anything
/// else fails, a refusal or an anonymous answer as not signed in (read so
/// by the hub's health), a redirect as never followed. `body` is only read
/// for an `also_ok` status or a 2xx naming `ok_body_contains` (at most
/// [`HTTP_PROBE_BODY_MOST`]).
pub fn http_probe_said(probe: &HttpProbe, status: u16, body: &str) -> Result<(), String> {
    if (200..=299).contains(&status) {
        return match &probe.ok_body_contains {
            Some(words) if !body.contains(words.as_str()) => Err(format!("the site answered as anonymous: not signed in (HTTP {status})")),
            _ => Ok(()),
        };
    }
    if probe.also_ok.iter().any(|also| also.status == status && body.contains(&also.body_contains)) {
        return Ok(());
    }
    let key = probe.header.is_some();
    match status {
        300..=399 => Err("the site answered with a redirect, which is never followed: give its own https address".into()),
        // The sheet reads the status in these words (`refusedSignIn`).
        401 | 403 if key => Err(format!("the site refused the key: not signed in (HTTP {status})")),
        401 | 403 => Err(format!("the site refused the user name or password: not signed in (HTTP {status})")),
        404 if probe.method == HttpProbeMethod::Propfind => Err("the site has no CalDAV/CardDAV endpoint at that address (HTTP 404)".into()),
        404 if key => Err("the site has no such address (HTTP 404)".into()),
        404 => Err("the site has no REST API at that address (HTTP 404)".into()),
        other => Err(format!("the site answered {other}")),
    }
}

/// Whether `host` (a parsed URL's host, as `Url::host_str` says it, an IPv6
/// address in brackets) is `pinned` (as [`http_probe_url_check`] gives it,
/// an IPv6 address bare), any case: the address checked is the one asked.
pub fn same_host(host: &str, pinned: &str) -> bool {
    let bare = |text: &str| text.strip_prefix('[').and_then(|inner| inner.strip_suffix(']')).unwrap_or(text).to_ascii_lowercase();
    let (host, pinned) = (bare(host), bare(pinned));
    if let (Ok(a), Ok(b)) = (host.parse::<std::net::IpAddr>(), pinned.parse::<std::net::IpAddr>()) {
        return a == b;
    }
    !host.is_empty() && host == pinned
}

/// The names a host may never be for a call from elsewhere: this machine
/// and its own network.
fn local_name(host: &str) -> bool {
    host == "localhost" || [".localhost", ".local", ".internal", ".home.arpa", ".lan"].iter().any(|end| host.ends_with(end))
}

/// Whether `host` is a plain DNS name: ASCII labels of `a-z`, `0-9` and `-`
/// (never at a label's start or end), none empty, at most 63 bytes each and
/// 253 in all, no trailing dot, and a top-level label that is neither all
/// digits nor `0x` and hex digits (never an address written another way:
/// `inet_aton` reads `127.0x1` and `0x7f.0x1` as `127.0.0.1`).
fn dns_name(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || host.ends_with('.') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    labels.iter().all(|label| !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-') && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        && labels.last().is_some_and(|tld| {
            let hex = tld.strip_prefix("0x").is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_hexdigit()));
            !tld.bytes().all(|b| b.is_ascii_digit()) && !hex
        })
}

/// One host a call from elsewhere may reach ([`IntegrationRunSpec::allowed_hosts`]),
/// lowercased: a DNS name of two labels or more (`api.github.com`), or a
/// wildcard over every name under one (`*.amazonaws.com`, never `*`,
/// `*.com` or a lone label). Never an address (IPv4 or IPv6, bracketed or
/// not), a port, a user, whitespace or a control character, a trailing
/// dot, nor this machine or its own network (`localhost`, `*.localhost`,
/// `*.local`, `*.internal`, `*.home.arpa`, `*.lan`).
pub fn network_host_check(host: &str) -> Result<String, String> {
    let refused = |why: &str| Err(format!("`{}` is not a host a call from elsewhere may reach: {why}", host.chars().filter(|c| !c.is_control()).take(64).collect::<String>()));
    if host.is_empty() {
        return refused("it is empty");
    }
    if host.len() > 253 {
        return refused("it is longer than 253 bytes");
    }
    if host.chars().any(|c| c.is_whitespace() || c.is_control()) || host.contains(['@', ':', '/', '[', ']', '\\', '?', '#']) {
        return refused("it holds whitespace, a control character, a user, a port, a path or an address");
    }
    let lower = host.to_ascii_lowercase();
    let (wildcard, name) = match lower.strip_prefix("*.") {
        Some(rest) => (true, rest),
        None => (false, lower.as_str()),
    };
    if name.parse::<std::net::IpAddr>().is_ok() {
        return refused("it is an address, not a name");
    }
    if name.contains('*') || !dns_name(name) {
        return refused("it is not a plain DNS name");
    }
    if name.split('.').count() < 2 {
        return refused(if wildcard { "a wildcard covers one domain, never a whole top-level one" } else { "it is a single label" });
    }
    if local_name(name) || (wildcard && ["localhost", "local", "internal", "home.arpa", "lan"].contains(&name)) {
        return refused("it is this machine or its own network");
    }
    Ok(lower)
}

/// The most address ranges one integration may name
/// (`permissions.network_cidrs`, [`IntegrationRunSpec::allowed_cidrs`]).
pub const NETWORK_CIDRS_MOST: usize = 32;

/// The IPv4 ranges [`ip_is_public`] refuses, whole, by network and prefix.
const NOT_PUBLIC_V4: [(std::net::Ipv4Addr, u32); 14] = {
    use std::net::Ipv4Addr as V4;
    [
        (V4::new(0, 0, 0, 0), 8),
        (V4::new(10, 0, 0, 0), 8),
        (V4::new(100, 64, 0, 0), 10),
        (V4::new(127, 0, 0, 0), 8),
        (V4::new(169, 254, 0, 0), 16),
        (V4::new(172, 16, 0, 0), 12),
        (V4::new(192, 0, 0, 0), 24),
        (V4::new(192, 0, 2, 0), 24),
        (V4::new(192, 168, 0, 0), 16),
        (V4::new(198, 18, 0, 0), 15),
        (V4::new(198, 51, 100, 0), 24),
        (V4::new(203, 0, 113, 0), 24),
        (V4::new(224, 0, 0, 0), 4),
        (V4::new(240, 0, 0, 0), 4),
    ]
};

/// The IPv6 ranges no address range may touch, whole: every one
/// [`ip_is_public`] refuses, and every form that carries an IPv4 address
/// (`::a.b.c.d`, mapped, translated, NAT64, 6to4), which it reads as that
/// address. The forms are refused whatever they carry: a range of them names
/// IPv4 hosts, and those are named as IPv4.
const NOT_PUBLIC_V6: [(std::net::Ipv6Addr, u32); 13] = {
    use std::net::Ipv6Addr as V6;
    [
        // `::`, `::1` and the IPv4-compatible form.
        (V6::new(0, 0, 0, 0, 0, 0, 0, 0), 96),
        (V6::new(0, 0, 0, 0, 0, 0xffff, 0, 0), 96),
        (V6::new(0, 0, 0, 0, 0xffff, 0, 0, 0), 96),
        (V6::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96),
        (V6::new(0x64, 0xff9b, 1, 0, 0, 0, 0, 0), 48),
        (V6::new(0x100, 0, 0, 0, 0, 0, 0, 0), 64),
        (V6::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 32),
        (V6::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32),
        (V6::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16),
        (V6::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7),
        (V6::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10),
        (V6::new(0xfec0, 0, 0, 0, 0, 0, 0, 0), 10),
        (V6::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8),
    ]
};

/// An address range a call from elsewhere may reach, read and checked
/// ([`NetworkCidr::parse`]): the one definition the manifest's check, the
/// hub and the node share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkCidr {
    V4 { net: u32, prefix: u32 },
    V6 { net: u128, prefix: u32 },
}

/// Whether two ranges of `bits`-bit addresses share an address: their first
/// bits, as many as the shorter prefix has, are the same.
fn ranges_overlap(a: u128, a_prefix: u32, b: u128, b_prefix: u32, bits: u32) -> bool {
    let shared = a_prefix.min(b_prefix);
    // A prefix of none shares every address (and a whole shift would overflow).
    shared == 0 || (a ^ b) >> (bits - shared) == 0
}

/// The bits of a `bits`-bit address after its first `prefix`.
fn host_bits(prefix: u32, bits: u32) -> u128 {
    let whole = if bits == 128 { u128::MAX } else { (1 << bits) - 1 };
    if prefix == 0 { whole } else { whole.checked_shr(prefix).unwrap_or(0) }
}

impl NetworkCidr {
    /// `<address>/<prefix>`, written the one way it can be (a dotted quad or
    /// RFC 5952, no leading zero, no bit set past the prefix), IPv4 `/16` to
    /// `/32` or IPv6 `/32` to `/128`, every address in it public
    /// ([`ip_is_public`]): it shares none with any range that is not
    /// ([`NOT_PUBLIC_V4`], [`NOT_PUBLIC_V6`]). Why not, in words.
    pub fn parse(cidr: &str) -> Result<NetworkCidr, &'static str> {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        const WRITTEN: &str = "it is not written as <address>/<prefix>, in its one standard form";
        if cidr.is_empty() {
            return Err("it is empty");
        }
        // The longest of them, whole (`ffff:...:ffff/128`), is 43 bytes.
        if cidr.len() > 43 || !cidr.bytes().all(|b| b.is_ascii_hexdigit() || matches!(b, b'.' | b':' | b'/')) {
            return Err(WRITTEN);
        }
        let (address, length) = cidr.split_once('/').ok_or("it has no prefix (`/22`)")?;
        let ip: IpAddr = address.parse().map_err(|_| WRITTEN)?;
        let prefix: u32 = length.parse().map_err(|_| WRITTEN)?;
        let (bits, broadest) = if ip.is_ipv4() { (32, 16) } else { (128, 32) };
        if prefix > bits {
            return Err("its prefix is longer than an address");
        }
        if format!("{ip}/{prefix}") != cidr {
            return Err(WRITTEN);
        }
        if prefix < broadest {
            return Err("it is too broad: IPv4 is /16 or narrower, IPv6 /32 or narrower");
        }
        let net = match ip {
            IpAddr::V4(ip) => u128::from(u32::from(ip)),
            IpAddr::V6(ip) => u128::from(ip),
        };
        let host = host_bits(prefix, bits);
        if net & host != 0 {
            return Err("it has bits set past its prefix");
        }
        let private = match ip {
            IpAddr::V4(_) => NOT_PUBLIC_V4.iter().any(|(held, length)| ranges_overlap(net, prefix, u128::from(u32::from(*held)), *length, bits)),
            IpAddr::V6(_) => NOT_PUBLIC_V6.iter().any(|(held, length)| ranges_overlap(net, prefix, u128::from(*held), *length, bits)),
        };
        // Its two ends besides, as a run's own addresses are asked.
        let last = net | host;
        let last = match ip {
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::from(last as u32)),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::from(last)),
        };
        if private || !ip_is_public(ip) || !ip_is_public(last) {
            return Err("it holds an address that is not public (private, loopback, link-local, reserved, or IPv4 carried in IPv6)");
        }
        Ok(match ip {
            IpAddr::V4(ip) => NetworkCidr::V4 { net: u32::from(ip), prefix },
            IpAddr::V6(ip) => NetworkCidr::V6 { net: u128::from(ip), prefix },
        })
    }

    /// Whether `ip` is in it: IPv4 in an IPv4 range and IPv6 in an IPv6 one
    /// alone, never an IPv4 address written as IPv6 (`::ffff:a.b.c.d`).
    pub fn contains(self, ip: std::net::IpAddr) -> bool {
        use std::net::IpAddr;
        match (self, ip) {
            (NetworkCidr::V4 { net, prefix }, IpAddr::V4(ip)) => ranges_overlap(u128::from(net), prefix, u128::from(u32::from(ip)), 32, 32),
            (NetworkCidr::V6 { net, prefix }, IpAddr::V6(ip)) => ranges_overlap(net, prefix, u128::from(ip), 128, 128),
            _ => false,
        }
    }
}

/// One address range a call from elsewhere may reach
/// ([`IntegrationRunSpec::allowed_cidrs`]), as it was given: only the one
/// way of writing it passes ([`NetworkCidr::parse`]), so what is returned is
/// always `cidr` itself.
pub fn network_cidr_check(cidr: &str) -> Result<String, String> {
    match NetworkCidr::parse(cidr) {
        Ok(_) => Ok(cidr.to_owned()),
        Err(why) => Err(format!("`{}` is not an address range a call from elsewhere may reach: {why}", cidr.chars().filter(|c| !c.is_control()).take(64).collect::<String>())),
    }
}

/// Whether `ip` is in `cidr`, a range [`network_cidr_check`] passes: any
/// other holds no address ([`NetworkCidr::contains`]).
pub fn cidr_contains_ip(cidr: &str, ip: std::net::IpAddr) -> bool {
    NetworkCidr::parse(cidr).is_ok_and(|cidr| cidr.contains(ip))
}

/// A program's names to match against a list of refused ones: its file
/// name (after the last `/` or `\`), lower case, without one trailing
/// `.exe` or `.com`; and, when it ends in a version, that name without it.
/// A version is trailing digits and dots (`python3.12` is `python`, `bash5`
/// is `bash`), and when it starts with a digit the hyphen before it goes too
/// (`bash-5.2`, `lua-5.1`, `gawk-5.3.0`, `node-20`, `ts-node-20`); a hyphen
/// with no digit after it stays (`scala-cli`, `node-`, `node-.`). Both are
/// matched, so `rundll32` is still `rundll32`. The plugin's loader, the
/// node's own refusals and [`exec_helper_check`] all read names this way,
/// and so does `scripts/audit-integrations.mjs`; the schema's
/// `(-[0-9][0-9.]*|[0-9.]*)` reads versions the same way (it is only
/// stricter for a name whose own digits a version could extend,
/// `rundll325`).
pub fn program_names(command: &str) -> Vec<String> {
    let base = command.rsplit(['/', '\\']).next().unwrap_or(command).to_ascii_lowercase();
    // `.exe` or `.com`, as Windows runs a bare name (the node's
    // `setup::runnable_as`): `cmd.com` is `cmd`.
    let base = base.strip_suffix(".exe").or_else(|| base.strip_suffix(".com")).unwrap_or(&base).to_string();
    let mut stem = base.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    if base[stem.len()..].starts_with(|c: char| c.is_ascii_digit()) {
        stem = stem.strip_suffix('-').unwrap_or(stem);
    }
    let stem = (!stem.is_empty() && stem != base).then(|| stem.to_string());
    std::iter::once(base).chain(stem).collect()
}

// ------------------------------------------------ shells and interpreters

/// Shells: never a program.
pub const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "mksh", "fish", "csh", "tcsh", "ash", "cmd", "powershell", "pwsh", "wsl", "nu", "xonsh", "elvish"];

/// Launchers that run whatever their arguments name: never a program.
pub const LAUNCHERS: &[&str] = &[
    "npx", "pnpx", "bunx", "uvx", "pipx", "xargs", "nohup", "timeout", "nice", "ionice", "sudo", "doas", "su", "runuser", "script", "open", "launchctl", "setsid", "stdbuf", "chroot", "nsenter", "unshare", "exec",
    "command", "start", "cscript", "wscript", "mshta", "rundll32", "osascript", "busybox", "toybox", "coreutils", "env", "watch", "flock", "strace", "ltrace", "gdb", "lldb", "time", "caffeinate", "systemd-run",
    // TypeScript runners: a pinned `./main.ts` still compiles under the
    // working folder's `tsconfig.json` (`paths`, `ts-node.require`), and the
    // working folder is the profile's. A TypeScript package ships its built
    // JavaScript and runs as `node ./dist/main.js`.
    "tsx", "ts-node", "ts-node-esm", "ts-node-script", "ts-node-cwd", "ts-node-transpile-only", "ts-script", "esno", "esmo", "babel-node", "ts-node-dev", "tsnd", "vite-node",
    // Runners that keep parsing their own options (`-e`, `--file`, `-eval`,
    // `-R...`, `-D*`/`-J*`, compiler flags) or extra scripts after a pinned
    // script, so caller words still reach code: `R` takes no script operand
    // at all, `scala` (3.5+) and `scala-cli` are Scala CLI.
    "r", "erl", "jshell", "kotlin", "kotlinr", "scala", "scala-cli",
    // The JDK's other launchers and tools that run code their words name:
    // `javaw` (Windows' windowed `java`, the same option parser: `-cp`,
    // `-javaagent:`, `@argfile` from the caller's words), `jrunscript` and
    // `jjs` (script engines: `-e`, `-f`, a script operand) and `jdb` (starts
    // any class it names, `-classpath`, `-sourcepath`). Only `java` itself
    // pins a JAR ([`pins_script`]).
    "javaw", "jrunscript", "jjs", "jdb",
    // Package managers: `npm exec`/`x`/`create`/`init`, `pnpm dlx`/`exec`
    // and `yarn dlx` fetch and run whatever package their arguments name,
    // and npm takes any unique prefix of a command, so no
    // `blocked_subcommands` list closes them. Ship the package's own bin.
    "npm", "pnpm", "yarn",
    // The same for more package managers (each also in the node's
    // `EXEC_HELPERS_REFUSED`, which refuses more besides, `cargo` and
    // `brew` among them): `uv run`/`uv tool run`, `pip install` (a
    // package's build code), `corepack <manager>`, `yarnpkg` (Yarn by
    // another name), `gem exec`/`gem install` and `go run <module>@latest`.
    "uv", "pip", "corepack", "yarnpkg", "gem", "go",
];

/// Interpreters: a program only when `runtime.args` pins the script it
/// runs ([`pins_script`]), so caller arguments never reach `-e` or `-c`.
pub const INTERPRETERS: &[&str] = &[
    "node", "nodejs", "python", "pypy", "perl", "ruby", "irb", "php", "deno", "bun", "lua", "luajit", "tclsh", "wish", "rscript", "java", "awk", "gawk", "mawk", "nawk", "julia", "elixir", "escript", "guile",
    "racket", "ocaml", "swift", "groovy", "dotnet",
];

/// Standard-library modules that run code, a file or a server named by
/// their arguments: never what `-m` pins, since the caller's words follow.
pub const PYTHON_RUNNER_MODULES: &[&str] = &[
    "timeit", "pdb", "trace", "cProfile", "profile", "pip", "runpy", "code", "http.server", "webbrowser", "ensurepip", "venv", "unittest", "doctest", "pickle", "pydoc", "idlelib", "asyncio", "zipapp", "pipx", "uv",
    // Write or extract archives, or open databases, at paths the caller names.
    "zipfile", "tarfile", "sqlite3",
    // Read, write or rewrite files the caller names (`json` covers
    // `json.tool`), or run code or a server from its arguments.
    "json", "gzip", "compileall", "py_compile", "mailcap", "lib2to3", "smtpd", "uu",
    // Imports whatever module its argument names, running its top-level code.
    "inspect",
];

/// Whether the program's name, with or without a trailing version, is in
/// `list`: the names [`program_names`] reads,
/// the one rule the node and the schema's `(-[0-9][0-9.]*|[0-9.]*)` share,
/// so `python3.12` is `python` while `rundll32` stays `rundll32`, and a
/// version after a hyphen goes with it when it starts with a digit
/// (`node-20`, `bash-5.2`), never otherwise (`scala-cli`, `node-`).
fn named_in(command: &str, lists: &[&[&str]]) -> bool {
    let names = program_names(command);
    lists.iter().any(|list| names.iter().any(|name| list.contains(&name.as_str())))
}

/// File extensions of a script a shell or launcher runs (on Windows, `.bat`
/// and `.cmd` go through `cmd.exe` whatever the caller asks): never a
/// program, any case. The schema's `$defs/unsafe_program` lists the same.
pub const SCRIPT_EXTENSIONS: &[&str] = &[".bat", ".cmd", ".ps1", ".sh", ".vbs", ".command", ".scpt"];

/// Whether `command` names a shell, a launcher or a script a launcher would
/// run (on Windows, `.bat` and `.cmd` go through `cmd.exe` whatever the
/// caller asks), by its file name, any case, with or without `.exe` or
/// `.com`.
pub fn is_shell(command: &str) -> bool {
    let lower = command.rsplit(['/', '\\']).next().unwrap_or(command).to_ascii_lowercase();
    if SCRIPT_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return true;
    }
    named_in(command, &[SHELLS, LAUNCHERS])
}

/// Whether `command` names an interpreter ([`INTERPRETERS`]).
pub fn is_interpreter(command: &str) -> bool {
    named_in(command, &[INTERPRETERS])
}

/// Whether `module` (what `python -m` runs) is, or is inside, one of
/// [`PYTHON_RUNNER_MODULES`].
pub fn is_python_runner_module(module: &str) -> bool {
    PYTHON_RUNNER_MODULES.iter().any(|runner| module == *runner || module.strip_prefix(runner).is_some_and(|rest| rest.starts_with('.')))
}

/// Whether `args` (an interpreter's `runtime.args`) pin what it runs before
/// any caller argument: a script in the package as the first argument
/// (`./main.js`); for Python, `-m <module>` naming no standard-library
/// code runner ([`PYTHON_RUNNER_MODULES`]); for Java, `-jar` and a JAR
/// ([`pinned_jar_ok`]: `./Mustang-CLI-2.27.0.jar`) as the very first words,
/// so no JVM flag (`-cp`, `-javaagent:`, `-D`, `@argfile`) comes before
/// it and every word after it is the JAR's own. Anything else would let a
/// caller pass `-e`/`-c` code, or a file or code for the module to run.
pub fn pins_script(command: &str, args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some(first) if first.starts_with("./") => in_package(first),
        Some("-m") if program_base(command) == "python" || program_base(command) == "pypy" => {
            args.get(1).is_some_and(|module| python_module_ok(module) && !is_python_runner_module(module))
        }
        Some("-jar") if program_base(command) == "java" => args.get(1).is_some_and(|jar| pinned_jar_ok(jar)),
        _ => false,
    }
}

/// Whether `path`, what Java's `-jar` pins, is `./` and a path inside the
/// package ([`in_package`]) naming a `.jar` file (any case) with a name
/// before its extension: `./tool.jar`, `./lib/Tool.JAR`; never `./.jar`,
/// `./tool.jar/`, `./tool.zip` or `../tool.jar`.
pub fn pinned_jar_ok(path: &str) -> bool {
    in_package(path)
        && path.rsplit('/').next().is_some_and(|name| {
            let lower = name.to_ascii_lowercase();
            lower.len() > ".jar".len() && lower.ends_with(".jar")
        })
}

/// Whether `path` is `./` and a path inside the package: no empty, `.` or
/// `..` part, no backslash, whitespace or control character.
pub fn in_package(path: &str) -> bool {
    path.strip_prefix("./").is_some_and(|rest| !rest.is_empty() && !rest.split('/').any(|part| part.is_empty() || part == "." || part == "..") && !rest.contains('\\') && !rest.chars().any(|c| c.is_whitespace() || c.is_control()))
}

/// A Python module's dotted name (`my_mod`, `pkg.cli`): each part a letter
/// or `_` then letters, digits or `_` (the validator's
/// `^[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*$`).
fn python_module_ok(module: &str) -> bool {
    !module.is_empty()
        && module.split('.').all(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// A program's file name, lower case, without `.exe`, `.com` or a trailing
/// version (`python3.12` is `python`, `node18` is `node`, `node-20` is `node`).
fn program_base(command: &str) -> String {
    program_names(command).pop().unwrap_or_default()
}

/// How many leading words of `args` (`runtime.args`) pin what an
/// interpreter runs: its `./script` (1), Python's `-m module` or Java's
/// `-jar ./tool.jar` (2); none for a program that is not an interpreter. They run first, ahead of the
/// profile's flag, and are never matched as subcommands. One rule for the
/// validator, the plugin runner, the hub and the node.
pub fn pinned_len(interpreted: bool, args: &[String]) -> usize {
    if !interpreted {
        return 0;
    }
    match args.first().map(String::as_str) {
        Some(first) if first.starts_with("./") => 1,
        Some("-m" | "-jar") => args.len().min(2),
        _ => 0,
    }
}

/// What family an interpreter's name is, so aliases that take the same
/// flags (`python3`/`pypy3`, `node`/`nodejs`, `lua`/`luajit`, the awks)
/// count as one: a program whose name, or the file its links lead to, is
/// of another family than the manifest's (`deno` that is `node`) is never
/// run with the manifest's pinned words.
pub fn interpreter_family(name: &str) -> String {
    let base = program_base(name);
    match base.as_str() {
        "pypy" => "python".into(),
        "nodejs" => "node".into(),
        "luajit" => "lua".into(),
        "gawk" | "mawk" | "nawk" => "awk".into(),
        _ => base,
    }
}

/// The flags pill puts before an interpreter's pinned words, by the
/// family its program is ([`interpreter_family`]): for a `./script`
/// (`pinned == 1`), Python's `-s` (no user site folder), Rscript's
/// `--no-init-file --no-environ` and Deno's `run --no-config` (never a
/// `deno.json` found from the working folder); for Python's `-m module`
/// (`pinned == 2`), `-I` (isolated: no user site, no `PYTHON*` variables,
/// not the working folder on `sys.path`). None for any other.
pub fn interpreter_isolation(family: &str, pinned: usize) -> Vec<String> {
    let words: &[&str] = match (family, pinned) {
        ("python", 1) => &["-s"],
        ("rscript", 1) => &["--no-init-file", "--no-environ"],
        ("deno", 1) => &["run", "--no-config"],
        ("python", 2) => &["-I"],
        _ => &[],
    };
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// Programs a manifest may never name as a helper
/// ([`exec_helper_check`]): shells, launchers that run any program they
/// are given, remote shells and copies, network clients, version control,
/// containers and clusters, database shells, the desktop's openers,
/// package managers and the Keychain's and AppleScript's tools. Any one
/// of them would let a call from elsewhere run what it likes, or reach
/// what its proxy does not hold.
pub const EXEC_HELPERS_REFUSED: &[&str] = &[
    "sh", "bash", "rbash", "bash-static", "zsh", "dash", "ksh", "mksh", "fish", "csh", "tcsh", "ash", "busybox", "toybox", "cmd", "powershell", "pwsh", "env", "sudo", "su", "doas", "pkexec", "nohup", "setsid", "xargs", "timeout", "nice", "chroot", "unshare", "nsenter",
    "security", "osascript", "xcrun", "launchctl", "open", "xdg-open", "ssh", "scp", "sftp", "rsync", "telnet", "curl", "wget", "nc", "ncat", "netcat", "socat", "git", "docker", "podman", "kubectl", "psql", "mysql", "sqlite3", "npm", "npx",
    "yarn", "pnpm", "bun", "bunx", "pip", "pip3", "pipx", "uv", "uvx", "cargo", "brew", "gem", "go",
    // Yarn by another name, the package-manager shim that runs any of
    // them, and pnpm's `npx`.
    "yarnpkg", "corepack", "pnpx",
    // One file that is every coreutils program, `env` and `timeout` among
    // them, by the name it is called by (Ubuntu's since 25.10).
    "coreutils",
];

/// The most helper programs one manifest names (`runtime.exec_helpers`).
pub const EXEC_HELPERS_MOST: usize = 8;

/// One helper program a call from elsewhere may run besides its own
/// ([`IntegrationRunSpec::exec_helpers`]): a bare program name of 1 to 64
/// ASCII letters, digits, `.`, `_` or `-` (never a path, `..`, a leading
/// `-` or `.`, whitespace or NUL), and none of [`EXEC_HELPERS_REFUSED`]
/// (any case, a version suffix such as `bash5` or `python3`'s own digits
/// read as the name before them: `bash5.2` is `bash`; a listed name ending
/// in a digit keeps its suffix too, `sqlite35` is `sqlite3`, as the
/// schema's pattern reads it, `#21275` Minor 4).
pub fn exec_helper_check(name: &str) -> Result<(), String> {
    let shown: String = name.chars().filter(|c| !c.is_control()).take(64).collect();
    if name.is_empty() || name.len() > 64 {
        return Err(format!("`{shown}` is not a helper program: a bare name of 1 to 64 characters"));
    }
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) || name.contains("..") || name.starts_with(['-', '.']) {
        return Err(format!("`{shown}` is not a helper program: a bare name of letters, digits, `.`, `_` or `-`, never a path or a flag"));
    }
    let lower = name.to_ascii_lowercase();
    // `.exe` or `.com` first, then a version suffix: `bash5.exe` is `bash`. The
    // names every check reads ([`program_names`]: `bash-5.2` is `bash`),
    // and a stricter rule of a helper's own besides: a listed name then
    // any run of digits, `.`, `-` and `_` alone (`curl_8`, `zsh-5.9`,
    // `bash5-`, `sqlite35`), the schema's `^(name)[0-9._-]*(\.(exe|com))?$`, so
    // no spelling of a refused name ever passes as a helper.
    let base = lower.strip_suffix(".exe").or_else(|| lower.strip_suffix(".com")).unwrap_or(&lower);
    let version = |c: char| c.is_ascii_digit() || c == '.' || c == '-' || c == '_';
    let refused = |candidate: &str| EXEC_HELPERS_REFUSED.contains(&candidate);
    if EXEC_HELPERS_REFUSED.iter().any(|listed| base.strip_prefix(listed).is_some_and(|rest| rest.chars().all(version))) || program_names(name).iter().any(|candidate| refused(candidate)) {
        return Err(format!("`{shown}` is never a helper program: a shell, a launcher, a remote shell, a network client, a package manager or the Keychain's tool would let a call from elsewhere run anything"));
    }
    Ok(())
}

/// How a tunnel to a declared port is held to TLS ([`EgressPort`]). What
/// is checked is how TLS starts: the client's ClientHello, read whole
/// ([`crate::client_hello`]) and for the host the tunnel was opened for, as
/// on 443, else the tunnel ends with nothing of it sent on. So a client that
/// speaks a plain protocol, or falls back to one, never gets a request, a
/// sign-in or a message out in the clear, and none reaches another host
/// behind the same address. What follows is not read: a program made to
/// forge a ClientHello could send anything after, to that host alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EgressPortSecurity {
    /// TLS from the first byte (IMAPS on 993, SMTPS on 465): the first
    /// thing the client sends is that ClientHello.
    Tls,
    /// SMTP that turns to TLS (submission on 587): the server's greeting,
    /// one `EHLO`, its answer offering `STARTTLS`, `STARTTLS`, its `220`,
    /// then that ClientHello, and nothing else before it.
    SmtpStarttls,
}

/// One port a call from elsewhere may tunnel to besides 443
/// ([`IntegrationRunSpec::egress_ports`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EgressPort {
    pub port: u16,
    pub security: EgressPortSecurity,
}

/// The most ports one manifest, or one run, names (`runtime.egress_ports`).
pub const EGRESS_PORTS_MOST: usize = 8;

/// The ports under 1024 a call from elsewhere may name: mail's own over TLS
/// (SMTPS, submission, IMAPS, POP3S).
pub const EGRESS_PORTS_WELL_KNOWN: [u16; 4] = [465, 587, 993, 995];

/// Whether `port` may be named besides 443: one of
/// [`EGRESS_PORTS_WELL_KNOWN`], or 1024 and up. Never 0, 25 or 80, nor any
/// other system port; nor 443, which every call reaches over TLS already and
/// no declaration may loosen.
pub fn egress_port_check(port: u16) -> Result<(), String> {
    if port == 443 {
        return Err("port 443 is reached over TLS already: a call from elsewhere names it for nothing else".into());
    }
    if port >= 1024 || EGRESS_PORTS_WELL_KNOWN.contains(&port) {
        return Ok(());
    }
    Err(format!("port {port} is not one a call from elsewhere may reach: 465, 587, 993, 995, or 1024 and up"))
}

/// A run's ports ([`IntegrationRunSpec::egress_ports`]), checked on the hub
/// and again on the node: at most [`EGRESS_PORTS_MOST`], each
/// [`egress_port_check`] takes, and none held two ways.
pub fn egress_ports_check(ports: &[EgressPort]) -> Result<(), String> {
    if ports.len() > EGRESS_PORTS_MOST {
        return Err(format!("a call from elsewhere names more than {EGRESS_PORTS_MOST} ports: it is never run"));
    }
    for (i, one) in ports.iter().enumerate() {
        egress_port_check(one.port)?;
        if ports[..i].iter().any(|earlier| earlier.port == one.port && earlier.security != one.security) {
            return Err(format!("port {} is named both for TLS and for STARTTLS: a call from elsewhere reaches a port one way", one.port));
        }
    }
    Ok(())
}

/// Whether `host`, as a client asked for it, is one of `allowed`
/// ([`network_host_check`]'s): exactly one of them, or a name at any depth
/// under a wildcard's domain (`s3.us-east-1.amazonaws.com` under
/// `*.amazonaws.com`; never `amazonaws.com` itself nor
/// `evilamazonaws.com`). Never an address, a trailing dot, an empty or
/// malformed label, whitespace, a control character, a user or a port.
pub fn host_matches_allowlist(host: &str, allowed: &[String]) -> bool {
    if host.chars().any(|c| c.is_whitespace() || c.is_control()) || host.contains(['@', ':', '/', '[', ']', '*']) {
        return false;
    }
    let host = host.to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() || !dns_name(&host) || local_name(&host) {
        return false;
    }
    allowed.iter().any(|entry| match entry.strip_prefix("*.") {
        Some(domain) => !domain.is_empty() && host.len() > domain.len() + 1 && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.',
        None => *entry == host,
    })
}

/// A path inside a profile's folder, as the node makes or writes it: plain
/// parts (letters, digits, `.`, `_`, `-`), none only dots, never from `/`,
/// `\` or `~`, at most 256 bytes and eight parts.
pub fn profile_subdir_check(path: &str) -> Result<(), String> {
    let parts: Vec<&str> = path.split('/').collect();
    let ok = !path.is_empty()
        && path.len() <= 256
        && parts.len() <= 8
        && parts.iter().all(|part| !part.bytes().all(|b| b == b'.') && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')));
    if ok { Ok(()) } else { Err(format!("{path:?} is not a plain path inside the profile's folder")) }
}

/// The names a profile's folder keeps for itself, never a file a manifest
/// names in it.
pub const PROFILE_OWN_NAMES: &[&str] = &["secrets.json", "config", "data", "cache", "state", "tmp", "run", "home", "tokens"];

/// A file of the profile's own a variable points at (`profiles.file_envs`):
/// [`profile_subdir_check`], never one of the profile's own files or
/// folders ([`PROFILE_OWN_NAMES`]), never named as its secrets.
pub fn profile_file_check(path: &str) -> Result<(), String> {
    profile_subdir_check(path)?;
    let leaf = path.rsplit('/').next().unwrap_or(path);
    if PROFILE_OWN_NAMES.iter().any(|own| path.eq_ignore_ascii_case(own)) || leaf.eq_ignore_ascii_case(PROFILE_OWN_NAMES[0]) {
        return Err(format!("{path:?} is one of the profile's own files or folders"));
    }
    Ok(())
}

/// A probe's JSON check (`auth.test_json_match`) as written: at most
/// [`EXPECT_JSON_MOST`] dot paths (`authenticated`, `data.signed_in`,
/// `0.authenticated`: parts of letters, digits, `_` and `-`, at most
/// [`EXPECT_JSON_PATH_MOST`] bytes), each expecting one plain value
/// (true/false, a number, one line of text of at most
/// [`EXPECT_JSON_STRING_MOST`] bytes, or null), never an object or a list.
pub fn expect_json_check(expect: &BTreeMap<String, Value>) -> Result<(), String> {
    if expect.len() > EXPECT_JSON_MOST {
        return Err(format!("test_json_match names {} paths: at most {EXPECT_JSON_MOST}", expect.len()));
    }
    for (path, value) in expect {
        let path_ok = !path.is_empty() && path.len() <= EXPECT_JSON_PATH_MOST && path.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')));
        if !path_ok {
            return Err(format!("test_json_match {path:?} is not a dot path of letters, digits, `_` and `-` (authenticated, data.signed_in), at most {EXPECT_JSON_PATH_MOST} bytes"));
        }
        match value {
            Value::Object(_) | Value::Array(_) => return Err(format!("test_json_match {path} expects an object or a list: only true/false, a number, text or null")),
            Value::String(text) if text.len() > EXPECT_JSON_STRING_MOST || text.chars().any(char::is_control) => {
                return Err(format!("test_json_match {path} expects text that is not one line of at most {EXPECT_JSON_STRING_MOST} bytes"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Whether a probe's test printed what `expect` says, failing closed: its
/// output is one JSON object or list, and at every dot path is exactly the
/// value expected (`true` is never `"true"`, `1` or null). A part names an
/// object's field, or, all digits, a list's item by its place from 0
/// (`0.authenticated`: link-cli's `auth status --format json` prints a
/// list of one status). Why not is said in the manifest's own words, never
/// with what the test printed, but for a plain `true` or `false` where the
/// other was expected (`does not say `tokenValid` is true: it says false`):
/// a flag that answers no is told from one that could not answer (null).
pub fn expect_json_matches(stdout: &str, expect: &BTreeMap<String, Value>) -> Result<(), String> {
    if expect.is_empty() {
        return Ok(());
    }
    expect_json_check(expect)?;
    let said: Value = serde_json::from_str(stdout.trim()).map_err(|_| "its test did not print one JSON value".to_owned())?;
    if !(said.is_object() || said.is_array()) {
        return Err("its test's JSON is neither an object nor a list".into());
    }
    for (path, expected) in expect {
        let mut at = &said;
        for part in path.split('.') {
            let found = match at {
                Value::Object(fields) => fields.get(part),
                Value::Array(items) if part.bytes().all(|b| b.is_ascii_digit()) => part.parse::<usize>().ok().and_then(|i| items.get(i)),
                _ => None,
            };
            at = found.ok_or_else(|| format!("its test's JSON says nothing of `{path}`"))?;
        }
        if at != expected {
            let instead = if expected.is_boolean() && at.is_boolean() { format!(": it says {at}") } else { String::new() };
            return Err(format!("its test's JSON does not say `{path}` is {expected}{instead}"));
        }
    }
    Ok(())
}

/// The keys a card's security code is said under, any ASCII case, longest
/// first where one starts another.
const CARD_CODE_KEYS: &[&str] = &["security_code", "securitycode", "card_code", "cardcode", "cvv2", "cvc", "cvv", "cid"];
/// The keys a card's number is said under, any ASCII case.
const CARD_NUMBER_KEYS: &[&str] = &["card_number", "cardnumber", "number", "pan"];

/// A byte of a word: a key or a value that runs on through one is never
/// read apart from it (`cvc_check`, `lsrq_4242...`, a hex digest).
fn word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether an odd run of backslashes ends right before `at`: the byte at
/// `at` is escaped.
fn escaped_at(bytes: &[u8], at: usize) -> bool {
    !bytes[..at].iter().rev().take_while(|b| **b == b'\\').count().is_multiple_of(2)
}

/// Whether an ANSI CSI sequence (`ESC [`, parameters and intermediates,
/// then one final byte) ends with the byte at `last`.
fn csi_ends_at(bytes: &[u8], last: usize) -> bool {
    if !(0x40..=0x7e).contains(&bytes[last]) {
        return false;
    }
    let floor = last.saturating_sub(32);
    let mut j = last;
    while j > floor {
        j -= 1;
        if (0x20..=0x3f).contains(&bytes[j]) {
            continue;
        }
        return bytes[j] == b'[' && j > 0 && bytes[j - 1] == 0x1b;
    }
    false
}

/// Whether a word runs on into the byte at `i` from before it: a word byte
/// precedes it, and is no part of a JSON escape (`\n`, `\t`, `\r`, `\b`,
/// `\f`, `\uXXXX`) or an ANSI CSI sequence (`\x1b[1m`) ending there. So
/// `Card:\n4242...` and `\x1b[1m4242...` start a value; `abc4242...` does
/// not.
fn word_before(bytes: &[u8], i: usize) -> bool {
    if i == 0 || !word_byte(bytes[i - 1]) {
        return false;
    }
    let prev = i - 1;
    if matches!(bytes[prev], b'n' | b'r' | b't' | b'b' | b'f') && escaped_at(bytes, prev) {
        return false;
    }
    if i >= 6 && bytes[i - 6] == b'\\' && bytes[i - 5] == b'u' && bytes[i - 4..i].iter().all(u8::is_ascii_hexdigit) && escaped_at(bytes, i - 5) {
        return false;
    }
    !csi_ends_at(bytes, prev)
}

/// Where a JSON string is open, read forward through `bytes` once: the
/// matches of one pass come in order, so each is answered from where the
/// last left off.
struct JsonStrings<'a> {
    bytes: &'a [u8],
    at: usize,
    inside: bool,
    escaped: bool,
}

impl<'a> JsonStrings<'a> {
    fn of(bytes: &'a [u8]) -> Self {
        JsonStrings { bytes, at: 0, inside: false, escaped: false }
    }

    /// Whether a `"`-quoted string is open at `to` (escapes respected).
    fn inside_at(&mut self, to: usize) -> bool {
        while self.at < to.min(self.bytes.len()) {
            let byte = self.bytes[self.at];
            if self.escaped {
                self.escaped = false;
            } else if byte == b'\\' {
                self.escaped = self.inside;
            } else if byte == b'"' {
                self.inside = !self.inside;
            }
            self.at += 1;
        }
        self.inside
    }

    /// `[redacted]`; or, where the value stood bare as a JSON value outside
    /// any string (`"number": 4242...,`), `"[redacted]"`, so the JSON still
    /// reads. Inside a string it is never quoted again.
    fn redacted(&mut self, from: usize, to: usize) -> &'static str {
        if self.inside_at(from) {
            return CARD_REDACTED;
        }
        let bytes = self.bytes;
        let before = bytes[..from].iter().rev().find(|b| !b.is_ascii_whitespace());
        let after = bytes[to..].iter().find(|b| !b.is_ascii_whitespace());
        if before.is_some_and(|b| matches!(*b, b':' | b'[' | b',')) && after.is_none_or(|b| matches!(*b, b',' | b'}' | b']')) { "\"[redacted]\"" } else { CARD_REDACTED }
    }
}

/// The most bytes between a key and its value.
const KEY_GAP_MOST: usize = 24;

/// The value after a key ending at `at`, as JSON, escaped JSON, YAML,
/// `key=value`, a Markdown table (`| cvc | 123 |`) or heading (`##
/// card.cvc` then the value on its own line) says it: within
/// [`KEY_GAP_MOST`] bytes of only quotes, backslash escapes (`\"`, `\\`,
/// `\n`, `\r`, `\t`), `]`, `#`, `|`, `:`, `=`, spaces, line ends and ANSI
/// CSI sequences, at least one of them a `:`, `=`, `|` or line end (never
/// words, so a key in prose is no key), then `least` to `most` digits
/// (single spaces or `-` between them where `separated`), never running on
/// into a word. Where the digits are.
fn keyed_digits(bytes: &[u8], at: usize, least: usize, most: usize, separated: bool) -> Option<(usize, usize)> {
    let len = bytes.len();
    let limit = (at + KEY_GAP_MOST).min(len);
    let mut j = at;
    let mut assigned = false;
    while j < limit {
        match bytes[j] {
            b'"' | b'\'' | b']' | b'#' | b' ' | b'\t' => j += 1,
            b':' | b'=' | b'|' | b'\n' | b'\r' => {
                assigned = true;
                j += 1;
            }
            b'\\' => match bytes.get(j + 1) {
                Some(b'n' | b'r') => {
                    assigned = true;
                    j += 2;
                }
                Some(b't' | b'"' | b'\'' | b'\\') => j += 2,
                _ => break,
            },
            0x1b if bytes.get(j + 1) == Some(&b'[') => {
                let mut k = j + 2;
                while k < len && (0x20..=0x3f).contains(&bytes[k]) {
                    k += 1;
                }
                if k < len && (0x40..=0x7e).contains(&bytes[k]) {
                    j = k + 1;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    if !assigned || j >= len || !bytes[j].is_ascii_digit() {
        return None;
    }
    let from = j;
    let mut digits = 0;
    while j < len {
        if bytes[j].is_ascii_digit() {
            digits += 1;
            j += 1;
        } else if separated && matches!(bytes[j], b' ' | b'-') && j > from && bytes[j - 1].is_ascii_digit() && bytes.get(j + 1).is_some_and(u8::is_ascii_digit) {
            j += 1;
        } else {
            break;
        }
    }
    if digits < least || digits > most || bytes.get(j).is_some_and(|b| word_byte(*b)) {
        return None;
    }
    Some((from, j))
}

/// `text` with the value under every one of `keys` that is `least` to
/// `most` digits put as [`CARD_REDACTED`], the key kept.
fn redact_keyed(text: &str, keys: &[&str], least: usize, most: usize, separated: bool) -> String {
    let bytes = text.as_bytes();
    let mut strings = JsonStrings::of(bytes);
    let mut out = String::with_capacity(text.len());
    let (mut copied, mut i) = (0, 0);
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() && !word_before(bytes, i) {
            let key = keys.iter().find(|key| bytes.get(i..i + key.len()).is_some_and(|said| said.eq_ignore_ascii_case(key.as_bytes())));
            let after_key = key.map(|key| i + key.len()).filter(|end| !bytes.get(*end).is_some_and(|b| word_byte(*b)));
            if let Some((from, to)) = after_key.and_then(|end| keyed_digits(bytes, end, least, most, separated)) {
                out.push_str(&text[copied..from]);
                out.push_str(strings.redacted(from, to));
                (copied, i) = (to, to);
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&text[copied..]);
    out
}

/// Whether `digits` (ASCII) pass the Luhn check.
fn luhn(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    for (i, digit) in digits.iter().rev().enumerate() {
        let mut n = u32::from(digit - b'0');
        if i % 2 == 1 {
            n *= 2;
            if n > 9 {
                n -= 9;
            }
        }
        sum += n;
    }
    sum.is_multiple_of(10)
}

/// Whether the digits in `text[from..to]` read as a card's number: 13 to
/// 19 of them passing Luhn, and never 13 starting with `1` (a time in
/// milliseconds; no card number is 13 digits starting with 1).
fn card_number(bytes: &[u8], from: usize, to: usize) -> bool {
    let digits: Vec<u8> = bytes[from..to].iter().copied().filter(u8::is_ascii_digit).collect();
    (13..=19).contains(&digits.len()) && !(digits.len() == 13 && digits[0] == b'1') && luhn(&digits)
}

/// `text` with every run of 13 to 19 digits (alone, or in groups split by
/// single spaces or `-`) that passes Luhn, and is no part of a word, put as
/// [`CARD_REDACTED`]: every such window of a run, wherever it starts, and
/// where windows overlap, all they cover together.
fn redact_luhn(text: &str) -> String {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut strings = JsonStrings::of(bytes);
    let mut out = String::with_capacity(len);
    let (mut copied, mut i) = (0, 0);
    while i < len {
        if !(bytes[i].is_ascii_digit() && !word_before(bytes, i)) {
            i += 1;
            continue;
        }
        // The run's groups of digits, split by single separators.
        let mut groups: Vec<(usize, usize)> = Vec::new();
        let mut j = i;
        loop {
            let start = j;
            while j < len && bytes[j].is_ascii_digit() {
                j += 1;
            }
            groups.push((start, j));
            if j + 1 < len && matches!(bytes[j], b' ' | b'-') && bytes[j + 1].is_ascii_digit() {
                j += 1;
                continue;
            }
            break;
        }
        // A last group that runs on into a word is the word's.
        if j < len && word_byte(bytes[j]) {
            groups.pop();
        }
        // Every window that reads as a card's number, by its first and last
        // group; then the groups they cover, overlapping ones merged.
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for k in 0..groups.len() {
            let mut digits = 0;
            for (e, group) in groups.iter().enumerate().skip(k) {
                digits += group.1 - group.0;
                if digits > 19 {
                    break;
                }
                if digits >= 13 && card_number(bytes, groups[k].0, group.1) {
                    match spans.last_mut() {
                        Some(last) if k <= last.1 => last.1 = last.1.max(e),
                        _ => spans.push((k, e)),
                    }
                }
            }
        }
        for (first, last) in spans {
            let (from, to) = (groups[first].0, groups[last].1);
            out.push_str(&text[copied..from]);
            out.push_str(strings.redacted(from, to));
            copied = to;
        }
        i = j.max(i + 1);
    }
    out.push_str(&text[copied..]);
    out
}

/// `text` with every payment card's number and security code put as
/// [`CARD_REDACTED`] (`runtime.output_redaction` `payment_card`):
///
/// 1. a 3 or 4 digit value under a security code's key (`cvc`, `cvv`,
///    `cvv2`, `cid`, `security_code`, `card_code`, any ASCII case, camel
///    case too), the key kept;
/// 2. a 12 to 19 digit value (single spaces or `-` between digits) under a
///    card number's key (`number`, `card_number`, `cardNumber`, `pan`),
///    Luhn or not;
/// 3. anywhere, 13 to 19 digits, alone or in groups split by single spaces
///    or `-`, that pass Luhn and are no part of a word (never 13 starting
///    with `1`: a time in milliseconds).
///
/// Never touched: `last4`, an expiry, an amount, a Stripe id
/// (`lsrq_...`), a time in milliseconds, a hex digest. A value that stood
/// bare as a JSON value goes as the string `"[redacted]"`.
pub fn redact_payment_cards(text: &str) -> String {
    let coded = redact_keyed(text, CARD_CODE_KEYS, 3, 4, false);
    let numbered = redact_keyed(&coded, CARD_NUMBER_KEYS, 12, 19, true);
    redact_luhn(&numbered)
}

/// `text`, cut out of something longer at its `front` or `back`, with the
/// piece at a cut edge dropped: back to the last line, `,`, `;` or bracket
/// within [`REDACTION_EDGE`] bytes of it (else that many bytes), so a card
/// number or code the cut split (`"cvc": "1`) never comes back in part.
pub fn trim_cut_edges(text: &str, front: bool, back: bool) -> &str {
    const EDGES: &[u8] = b"\n,;{}[]";
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    if back {
        let floor = end.saturating_sub(REDACTION_EDGE);
        end = match bytes[floor..].iter().rposition(|b| EDGES.contains(b)) {
            Some(at) => floor + at + 1,
            None => floor,
        };
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
    }
    let mut start = 0;
    if front {
        let ceiling = REDACTION_EDGE.min(end);
        start = match bytes[..ceiling].iter().position(|b| EDGES.contains(b)) {
            Some(at) => at + 1,
            None => ceiling,
        };
        while start < end && !text.is_char_boundary(start) {
            start += 1;
        }
    }
    if start >= end { "" } else { &text[start..end] }
}

/// A run of digits, spaces and `-` holding more than four digits at a cut
/// edge (what is left of a card number cut in two) put as [`CARD_REDACTED`].
fn redact_cut_digits(text: &str, front: bool, back: bool) -> String {
    let bytes = text.as_bytes();
    let edge = |b: &u8| b.is_ascii_digit() || matches!(b, b' ' | b'-');
    let many = |run: &[u8]| run.iter().filter(|b| b.is_ascii_digit()).count() > 4;
    let (mut start, mut end) = (0, bytes.len());
    let (mut head, mut tail) = ("", "");
    if front {
        let run = bytes.iter().take_while(|b| edge(b)).count();
        if many(&bytes[..run]) {
            (start, head) = (run, CARD_REDACTED);
        }
    }
    if back {
        let run = bytes[start..].iter().rev().take_while(|b| edge(b)).count();
        if many(&bytes[end - run..]) {
            (end, tail) = (end - run, CARD_REDACTED);
        }
    }
    format!("{head}{}{tail}", &text[start..end])
}

/// What a run gave back, scrubbed as its integration's output redaction's
/// presets say ([`redact_payment_cards`]), its cut edges first trimmed
/// ([`trim_cut_edges`]): `front` and `back` say where it was cut out of
/// something longer. The manifest's own patterns are the caller's to apply
/// after, where they are compiled.
pub fn redact_output(text: &str, presets: &[RedactionPreset], front: bool, back: bool) -> String {
    let mut out = trim_cut_edges(text, front, back).to_owned();
    for preset in presets {
        match preset {
            RedactionPreset::PaymentCard => out = redact_cut_digits(&redact_payment_cards(&out), front, back),
        }
    }
    out
}

/// A profile's key, as a folder's name: lowercase letters, digits, `-` and
/// `_`, starting with a letter or digit, at most 64.
pub fn profile_key_check(key: &str) -> Result<(), String> {
    let ok = !key.is_empty()
        && key.len() <= 64
        && key.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if ok { Ok(()) } else { Err(format!("profile {key:?} is not a profile's slug")) }
}

/// A program's name as the node finds it: a bare name, never a path.
pub fn program_check(program: &str) -> Result<(), String> {
    let ok = !program.is_empty()
        && program.len() <= 64
        && !program.starts_with('.')
        && program.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
    if ok { Ok(()) } else { Err(format!("program {program:?} is not a bare program name")) }
}

/// A caller's arguments: at most [`ARGV_MOST`] of them, [`ARGV_BYTES_MOST`]
/// bytes together, none holding a NUL byte.
pub fn check_argv(argv: &[String]) -> Result<(), String> {
    if argv.len() > ARGV_MOST {
        return Err(format!("{} arguments: at most {ARGV_MOST}", argv.len()));
    }
    let bytes: usize = argv.iter().map(String::len).sum();
    if bytes > ARGV_BYTES_MOST {
        return Err(format!("the arguments hold {bytes} bytes: at most {ARGV_BYTES_MOST}"));
    }
    if argv.iter().any(|arg| arg.contains('\0')) {
        return Err("an argument holds a NUL byte".into());
    }
    Ok(())
}

/// Where a word of the vector comes from, for matching.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// The profile's flag and value: never a subcommand.
    Fixed,
    /// The manifest's own arguments.
    Manifest,
    /// The caller's.
    Caller,
}

fn same_word(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
}

/// Whether `prefix` is run by `words`, flags skipped: the shared matcher
/// behind [`blocked_prefix`], [`blocked_flag`]'s scope, [`runs_subcommand`]
/// and [`bind_args`], and the plugin runner's (`pill_plugin::runner`
/// delegates here), so the runner, the hub and the node read a vector
/// alike.
///
/// Fail-closed on options taking any number of values: after any flag word
/// (`-f`, `--pair`, `--pair=a`, `-p=a`, `-vp=a`, `--`), every later
/// non-flag word may still be one of its values (commander `<x...>`,
/// argparse `nargs`, yargs arrays, oclif `multiple`, click `nargs=N`), so
/// the next word of `prefix` may be found past any number of them: `--pair
/// a b listen`, `-f F F --dir /repo migrate` and `--pair=a b listen` all
/// run `listen` / `migrate`. A value given with `=` closes nothing: click
/// `nargs=2` reads `--pair=a b listen` as `pair=(a, b)` and runs `listen`,
/// and a yargs array keeps reading words after `--arr=a`. An empty word or
/// a lone `-` is skipped and changes nothing either (so `-f "" F migrate`
/// still runs `migrate`). `--` is read as such a flag, never as the end of
/// options: it may be a flag's value, end only a parent's options, or take
/// the next word itself under cobra's `TraverseChildren`. With no flag
/// open, a word that is not the next word of `prefix` ends the search: `pr
/// list --search listen` runs no `listen`. So a caller who wants a flag
/// near a blocked word puts it after the subcommand.
///
/// The manifest's words are its own: a bare flag at the end of
/// `runtime.args` never takes the caller's words as its values. The
/// profile's own flag and value (`Role::Fixed`) never match and take
/// nothing.
///
/// A two-bit state per word of `prefix` (`plain[k]`: looking for
/// `prefix[k]` with no flag open; `after_flag[k]`: with one open), so
/// time is `O(|prefix| × |words|)` and space `O(|prefix|)`: no backtracking
/// on repeated words.
fn matches(prefix: &[String], words: &[(&str, Role)]) -> bool {
    let m = prefix.len();
    if m == 0 {
        return true;
    }
    let mut plain = vec![false; m];
    let mut after_flag = vec![false; m];
    plain[0] = true;
    // A bare flag's value list ends here: what it held is plain again.
    fn close(plain: &mut [bool], after_flag: &mut [bool]) {
        for (p, a) in plain.iter_mut().zip(after_flag.iter_mut()) {
            *p |= *a;
            *a = false;
        }
    }
    for (j, &(token, role)) in words.iter().enumerate() {
        if role == Role::Caller && j > 0 && words[j - 1].1 != Role::Caller {
            close(&mut plain, &mut after_flag);
        }
        if role == Role::Fixed {
            close(&mut plain, &mut after_flag);
            continue;
        }
        // An empty word or a lone `-` (stdin) is skipped, as cobra skips
        // them looking for a subcommand; it never closes an open value list.
        if token.is_empty() || token == "-" {
            continue;
        }
        // Every flag word opens a value list, `--flag=value` too: click
        // `nargs=N` and yargs arrays read further words after the `=`.
        if token.starts_with('-') && token.len() > 1 {
            for (p, a) in plain.iter_mut().zip(after_flag.iter_mut()) {
                *a |= *p;
                *p = false;
            }
            continue;
        }
        // Highest first, so one word never advances two steps.
        for k in (0..m).rev() {
            if (plain[k] || after_flag[k]) && same_word(token, &prefix[k]) {
                if k + 1 == m {
                    return true;
                }
                plain[k + 1] = true;
            }
            // A word that is not `prefix[k]` ends a plain search for it; an
            // open value list may hold any number of words.
            plain[k] = false;
        }
        if !plain.iter().chain(after_flag.iter()).any(|&b| b) {
            return false;
        }
    }
    false
}

fn words<'a>(fixed: &'a [String], manifest: &'a [String], caller: &'a [String]) -> Vec<(&'a str, Role)> {
    fixed
        .iter()
        .map(|w| (w.as_str(), Role::Fixed))
        .chain(manifest.iter().map(|w| (w.as_str(), Role::Manifest)))
        .chain(caller.iter().map(|w| (w.as_str(), Role::Caller)))
        .collect()
}

/// The first of `prefixes` that `fixed ++ manifest ++ caller` runs, any
/// case, flags and any number of their values skipped (the shared matcher);
/// `fixed` (the profile's flag and value) is never read as a subcommand.
/// An empty prefix is never one. The plugin runner's own rule
/// (`pill_plugin::runner::blocked_prefix_in` calls this), so the runner,
/// the hub and the node refuse the same vectors.
pub fn blocked_prefix<'a>(prefixes: &'a [Vec<String>], fixed: &[String], manifest: &[String], caller: &[String]) -> Option<&'a Vec<String>> {
    let words = words(fixed, manifest, caller);
    prefixes.iter().filter(|prefix| !prefix.is_empty()).find(|prefix| matches(prefix, &words))
}

/// Whether the caller's words start with a flag: its first word that is
/// not empty and not a lone `-` (skipped, as [`blocked_prefix`] skips
/// them) is one (`-v`, `--flag=value`, `--`). Such a flag may take the
/// next words as its values, so [`blocked_prefix`] errs toward blocking,
/// and [`blocked_subcommand_reason`] then says to put flags after the
/// subcommand.
pub fn starts_with_flag(caller: &[String]) -> bool {
    caller.iter().find(|w| !w.is_empty() && w.as_str() != "-").is_some_and(|w| w.starts_with('-') && w.len() > 1)
}

/// What a refused subcommand ([`blocked_prefix`]) is said as. With
/// `leading_flag` (the caller's words [`starts_with_flag`]), a hint too:
/// that flag may have hidden the real subcommand, and flags put after the
/// subcommand never do.
pub fn blocked_subcommand_reason(prefix: &[String], integration: &str, leading_flag: bool) -> String {
    let prefix = prefix.join(" ");
    if leading_flag {
        format!("`{prefix}` is blocked for {integration} (a flag ahead of the subcommand may hide it: put flags after the subcommand)")
    } else {
        format!("`{prefix}` is blocked for {integration}")
    }
}

/// Whether `fixed ++ manifest ++ caller` runs the subcommand `prefix`,
/// read as [`blocked_prefix`] reads it. An empty `prefix` is run by every
/// vector (a rule scoped to it holds everywhere: fail-closed). What the
/// plugin runner scopes a blocked flag with
/// (`pill_plugin::runner::blocked_flag_in`), as [`blocked_flag`] does.
pub fn matches_subcommand_prefix(prefix: &[String], fixed: &[String], manifest: &[String], caller: &[String]) -> bool {
    matches(prefix, &words(fixed, manifest, caller))
}

/// Whether the caller's `argv` runs `prefix` (`["spend-request",
/// "create"]`), read as the blocked-subcommand check reads it
/// ([`blocked_prefix`]): any case, flags and their values skipped (the
/// stricter tier check, [`allowlisted`], lets only an exact listed lead
/// run, with no flag before it). What the
/// hub follows of a call (its outward action, its ask, a routed card) is so
/// never read otherwise than what the call was let run as.
pub fn runs_subcommand(argv: &[String], prefix: &[&str]) -> bool {
    let prefix: Vec<String> = prefix.iter().map(|w| (*w).to_owned()).collect();
    !prefix.is_empty() && matches(&prefix, &words(&[], &[], argv))
}

/// `gh api`'s long flags that take the next word as their value (unless
/// written `--flag=value`): [`normalize_github_api_endpoint`] never reads
/// that word as the endpoint, so a flag's value is never changed.
const GH_API_LONG_VALUE_FLAGS: &[&str] = &["--method", "--header", "--raw-field", "--field", "--jq", "--template", "--preview", "--cache", "--hostname", "--input"];
/// `gh api`'s short flags that take a value: the next word when the flag
/// ends its word (`-X`, `-iX`), the rest of the word otherwise (`-XPOST`).
/// A word with `=` (`-i=t`, `-X=POST`) holds its own value: never the next.
const GH_API_SHORT_VALUE_FLAGS: &[u8] = b"XHfFqtp";

/// Lets a `gh api` call name its endpoint from the root (`gh api /user`,
/// `gh api -X PATCH /repos/o/r`), as `gh` itself reads it: strips the one
/// leading `/` of the first positional word after `api`, and only of that
/// word, so the proxied path check ([`escapes_with`], unchanged) reads it as
/// the API path it is rather than a host path. Only when the first word is
/// `api`; a flag's value (`--input /etc/passwd`, `-F x=@/etc/passwd`) is
/// never that word, so it is never changed and stays refused. Strips only a
/// plain path: `/` then an ASCII letter or digit, no `//`, and none of
/// `..`, `\`, `~`, `$`, `%`, `://`, NUL, CR or LF anywhere in it (left
/// as written, so still refused).
pub fn normalize_github_api_endpoint(argv: &mut [String]) {
    let Some(sub) = argv.iter().position(|w| !w.starts_with('-')) else { return };
    if argv[sub] != "api" {
        return;
    }
    let mut at = sub + 1;
    while at < argv.len() {
        let word = argv[at].as_str();
        if word == "--" {
            at += 1;
            break;
        }
        if let Some(long) = word.strip_prefix("--") {
            let takes_next = !long.contains('=') && GH_API_LONG_VALUE_FLAGS.contains(&word);
            at += if takes_next { 2 } else { 1 };
            continue;
        }
        if word.len() > 1 && word.starts_with('-') {
            let cluster = &word.as_bytes()[1..];
            // `-i=t` gives its flag the rest of the word (pflag), so a word
            // with `=` never takes the next one, whatever letters follow.
            let takes_next = !word.contains('=') && match cluster.iter().position(|c| GH_API_SHORT_VALUE_FLAGS.contains(c)) {
                Some(value_flag) => value_flag + 1 == cluster.len(),
                None => false,
            };
            at += if takes_next { 2 } else { 1 };
            continue;
        }
        break;
    }
    let Some(endpoint) = argv.get_mut(at) else { return };
    if plain_api_path(endpoint) {
        endpoint.remove(0);
    }
}

/// Whether `word` is a root-relative API path [`normalize_github_api_endpoint`]
/// may strip the leading `/` of.
fn plain_api_path(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() >= 2
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphanumeric()
        && !["..", "\\", "~", "$", "%", "://", "\0", "\r", "\n"].iter().any(|bad| word.contains(bad))
}

/// A flag word's name, any spelling a CLI takes for it: `--payment-method-id`,
/// `--paymentMethodId`, `--payment_method_id` and `--PAYMENT-METHOD-ID` are
/// all `paymentmethodid`; the part after `=` is not its name. None for a
/// word that is no flag (`-`, `--`, a word).
pub fn flag_key(word: &str) -> Option<String> {
    let name = word.strip_prefix('-')?;
    let name = name.split('=').next().unwrap_or(name);
    let key: String = name.chars().filter(|c| !matches!(c, '-' | '_')).flat_map(char::to_lowercase).collect();
    (!key.is_empty()).then_some(key)
}

/// Each value `flag` takes in `argv`, in order: `--flag value` or
/// `--flag=value`, in any spelling ([`flag_key`]). Only the words before a
/// lone `--`: a CLI reads every word after it as a word, never a flag.
pub fn flag_values<'a>(argv: &'a [String], flag: &str) -> Vec<&'a str> {
    let Some(want) = flag_key(flag) else { return Vec::new() };
    let mut out = Vec::new();
    let mut it = argv.iter();
    while let Some(word) = it.next() {
        if word == "--" {
            break;
        }
        if flag_key(word).as_deref() != Some(want.as_str()) {
            continue;
        }
        match word.split_once('=') {
            Some((_, value)) => out.push(value),
            None => {
                if let Some(value) = it.next() {
                    out.push(value.as_str());
                }
            }
        }
    }
    out
}

/// Whether `argv` names `flag` at all, in any spelling, before a lone `--`.
pub fn names_flag(argv: &[String], flag: &str) -> bool {
    let Some(want) = flag_key(flag) else { return false };
    argv.iter().take_while(|w| *w != "--").any(|w| flag_key(w).as_deref() == Some(want.as_str()))
}

/// Whether a call asks for a card's number: `--include card`,
/// `--include=card`, `card` in a list (`--include card,shipping`), in any
/// spelling of the flag and anywhere in `argv` (a lone `--` included: read
/// as asking, never as not).
pub fn includes_card(argv: &[String]) -> bool {
    let mut it = argv.iter().peekable();
    while let Some(word) = it.next() {
        if flag_key(word).as_deref() != Some("include") {
            continue;
        }
        let value = match word.split_once('=') {
            Some((_, value)) => Some(value),
            None => it.peek().map(|w| w.as_str()),
        };
        if value.is_some_and(|v| v.split(',').any(|part| part.trim().eq_ignore_ascii_case("card"))) {
            return true;
        }
    }
    false
}

/// The file a call's `--output-file` names (its last, before a lone `--`,
/// any spelling): what the CLI writes to.
pub fn output_file(argv: &[String]) -> Option<&str> {
    flag_values(argv, "--output-file").last().copied()
}

/// Whether `path` is a file a card's number may be written to: a path,
/// never empty, never `-` (stdout) or a device (`/dev/...`), never read as
/// a flag (a leading `-`).
pub fn private_output_path_ok(path: &str) -> bool {
    let path = path.trim();
    !path.is_empty() && !path.starts_with('-') && !path.starts_with("/dev/") && path != "/dev"
}

/// The line terminators a JavaScript parser's `.` stops at (`\n`, `\r`,
/// `U+2028`, `U+2029`): `yargs` reads a flag word's name up to the first
/// of them (`--sandbox\u{2028}x` is `--sandbox`), and lodash's `camelCase`
/// drops them as separators (`--allow-\nnet` is `allowNet`).
pub const FLAG_LINE_TERMINATORS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

/// Whether `token` is one of a caller's flag words the blocked-flag rules
/// read: it starts with `-` and is longer than one character, and is not
/// `--` itself (which hides nothing after it).
pub fn is_flag_word(token: &str) -> bool {
    token != "--" && token.starts_with('-') && token.len() > 1
}

/// The letter of a one-letter short flag (`-L`), `None` for any other
/// (`--webhook`, `-rc`, `--L`).
fn short_letter(flag: &str) -> Option<char> {
    flag.strip_prefix('-').filter(|rest| !rest.starts_with('-')).and_then(|rest| {
        let mut chars = rest.chars();
        match (chars.next(), chars.next()) {
            (Some(letter), None) => Some(letter),
            _ => None,
        }
    })
}

/// Whether the caller's flag word `token` passes the blocked `flag`: the
/// one exact-name rule the plugin runner (`pill_plugin::runner` delegates
/// here), the hub, the node and [`secret_config_flag_override`] share.
///
/// A one-letter short flag (`-L`) is found, case-sensitively, in any
/// single-dash word's part before `=` (`-L`, `-L=x`, `-Lx`, `-sL`, and
/// `-L\nx` or `-s\nL`, whose name before `=` holds it), never in `-l`,
/// `-s=L`, `--lua-filter` or a value such as `-m"a\nb"`. Any other flag
/// (`--sandbox`, `-rc`) matches its exact name before `=`, any ASCII case,
/// or that name cut at its first line terminator
/// ([`FLAG_LINE_TERMINATORS`]), which a `yargs` CLI reads as the flag
/// itself: `--sandbox\u{2028}x`, `--sandbox\n` and `--SANDBOX\r=1` pass
/// `--sandbox`. A value after `=` is never read, so a multi-line value
/// (`--body=a\nb`) runs, and so does any word whose name before its
/// first line terminator is another (`-- comment\nSELECT 1`,
/// `---\ntitle: x\n---`).
///
/// A longer flag's name is cut at a `:` too ([`flag_name`]), unless the
/// flag holds one itself: `aliyun` (and some Go and .NET parsers) read
/// `--process-command:sh` as `--process-command sh`, so it passes
/// `--process-command`, as do `--CONFIG-PATH:x` and
/// `--process-command\n:sh`. A one-letter flag's cluster already reads
/// the whole name before `=` (`-L:x` passes `-L`).
pub fn passes_flag(token: &str, flag: &str) -> bool {
    passes_flag_cut(token, flag, !flag.contains(':'))
}

/// [`passes_flag`], a longer flag's name cut at `=` alone, or at `=` and
/// `:` (`at_colon`: `--process-command:sh` is `--process-command`, as
/// `aliyun` splits a flag word at either). A one-letter flag's cluster is
/// read up to `=` either way.
fn passes_flag_cut(token: &str, flag: &str, at_colon: bool) -> bool {
    let name = token.split('=').next().unwrap_or(token);
    match short_letter(flag) {
        Some(letter) => name.strip_prefix('-').is_some_and(|body| !body.is_empty() && !body.starts_with('-') && body.contains(letter)),
        None => {
            let name = if at_colon { token.split(['=', ':']).next().unwrap_or(token) } else { name };
            let before_lt = name.split(FLAG_LINE_TERMINATORS).next().unwrap_or(name);
            name.eq_ignore_ascii_case(flag) || before_lt.eq_ignore_ascii_case(flag)
        }
    }
}

/// The first of `rules` that `fixed ++ manifest ++ caller` passes: only
/// the caller's flag words are refused (`--` hides none), while `fixed`
/// and `manifest` count toward a rule's subcommand. The plugin runner's
/// own rule (`pill_plugin::runner::blocked_flag_in`), so the hub and the
/// node refuse the same calls.
pub fn blocked_flag<'a>(rules: &'a [BlockedFlagRule], fixed: &[String], manifest: &[String], caller: &[String]) -> Option<&'a BlockedFlagRule> {
    if rules.is_empty() {
        return None;
    }
    let flags: Vec<&str> = caller.iter().map(String::as_str).filter(|token| is_flag_word(token)).collect();
    if flags.is_empty() {
        return None;
    }
    let words = words(fixed, manifest, caller);
    rules.iter().find(|rule| {
        let scoped = match &rule.subcommand {
            None => true,
            // Empty is refused by the validator; were it here, it holds everywhere.
            Some(prefix) => matches(prefix, &words),
        };
        scoped && flags.iter().any(|token| passes_flag(token, &rule.flag))
    })
}

/// A flag word's name as a parser that folds names reads it: the part
/// before the first `=`, `:` or line terminator ([`FLAG_LINE_TERMINATORS`]:
/// `yargs` reads `--allow-net\u{2028}x` as `--allow-net`, and `aliyun`
/// reads `--processCommand:sh` as `--processCommand`), folded by
/// [`normalized_name`]. `--allow-net`, `--allowNet`, `--allow_net`,
/// `--allow.net`, `--_allow-net`, `--ALLOW-NET`, `--àllow-net`,
/// `--allow-net:x` and `--allow-net\nx` are all `allownet`. The one rule
/// the plugin runner (`pill_plugin::runner::normalized_flag_name` is
/// this), the hub and the node share. (A blocked entry holding a `:` is
/// folded only up to it, so `--a:b` would refuse `--a`; no manifest has
/// one.)
pub fn normalized_flag_name(word: &str) -> String {
    let name = word.split(['=', ':', '\n', '\r', '\u{2028}', '\u{2029}']).next().unwrap_or(word);
    normalized_name(name)
}

/// `name` folded as lodash's `camelCase` (with `deburr`) and JavaScript's
/// case mapping fold it, keeping what an ASCII flag name can be read as:
///
/// 1. an ASCII letter or digit is kept, lower-cased;
/// 2. a Latin-1 Supplement or Latin Extended-A letter with an accent is
///    its plain form, as lodash's `deburr` maps it (`à` is `a`, `ß` and
///    `ẞ` are `ss`, `Æ` is `ae`);
/// 3. else a character whose lower case (JavaScript's `toLowerCase()`)
///    holds ASCII letters or digits is those (`U+212A` KELVIN SIGN is
///    `k`, `İ` is `i`);
/// 4. else a character whose upper case (`toUpperCase()`) is ASCII
///    letters alone is them, lower-cased (the ligatures `U+FB00..=U+FB06`
///    `ﬀ`, `ﬁ`, `ﬂ`, `ﬃ`, `ﬄ`, `ﬅ`, `ﬆ` are `ff`, `fi`, `fl`, `ffi`,
///    `ffl`, `st`, `st`);
/// 5. every other character (punctuation, a line terminator, a combining
///    mark as in a decomposed `a\u{300}`, `中`) is dropped.
///
/// A CLI that folds names by any of these reads the folded name as the
/// flag, so each is matched as it.
pub fn normalized_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if let Some(plain) = deburred(ch) {
            out.push_str(plain);
        } else if ch.to_lowercase().any(|c| c.is_ascii_alphanumeric()) {
            out.extend(ch.to_lowercase().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()));
        } else {
            let upper: String = ch.to_uppercase().collect();
            if !upper.is_empty() && upper.chars().all(|c| c.is_ascii_alphabetic()) {
                out.push_str(&upper.to_ascii_lowercase());
            }
        }
    }
    out
}

/// A Latin-1 Supplement or Latin Extended-A letter's plain form (and
/// `ẞ`'s), lower case, as lodash's `deburr` maps it; `None` for any other
/// character.
fn deburred(ch: char) -> Option<&'static str> {
    Some(match ch {
        'À'..='Å' | 'à'..='å' | 'Ā' | 'ā' | 'Ă' | 'ă' | 'Ą' | 'ą' => "a",
        'Ç' | 'ç' | 'Ć' | 'ć' | 'Ĉ' | 'ĉ' | 'Ċ' | 'ċ' | 'Č' | 'č' => "c",
        'Ð' | 'ð' | 'Ď' | 'ď' | 'Đ' | 'đ' => "d",
        'È'..='Ë' | 'è'..='ë' | 'Ē' | 'ē' | 'Ĕ' | 'ĕ' | 'Ė' | 'ė' | 'Ę' | 'ę' | 'Ě' | 'ě' => "e",
        'Ĝ' | 'ĝ' | 'Ğ' | 'ğ' | 'Ġ' | 'ġ' | 'Ģ' | 'ģ' => "g",
        'Ĥ' | 'ĥ' | 'Ħ' | 'ħ' => "h",
        'Ì'..='Ï' | 'ì'..='ï' | 'Ĩ' | 'ĩ' | 'Ī' | 'ī' | 'Ĭ' | 'ĭ' | 'Į' | 'į' | 'İ' | 'ı' => "i",
        'Ĵ' | 'ĵ' => "j",
        'Ķ' | 'ķ' | 'ĸ' => "k",
        'Ĺ' | 'ĺ' | 'Ļ' | 'ļ' | 'Ľ' | 'ľ' | 'Ŀ' | 'ŀ' | 'Ł' | 'ł' => "l",
        'Ñ' | 'ñ' | 'Ń' | 'ń' | 'Ņ' | 'ņ' | 'Ň' | 'ň' | 'Ŋ' | 'ŋ' => "n",
        'Ò'..='Ö' | 'Ø' | 'ò'..='ö' | 'ø' | 'Ō' | 'ō' | 'Ŏ' | 'ŏ' | 'Ő' | 'ő' => "o",
        'Ŕ' | 'ŕ' | 'Ŗ' | 'ŗ' | 'Ř' | 'ř' => "r",
        'Ś' | 'ś' | 'Ŝ' | 'ŝ' | 'Ş' | 'ş' | 'Š' | 'š' | 'ſ' => "s",
        'Ţ' | 'ţ' | 'Ť' | 'ť' | 'Ŧ' | 'ŧ' => "t",
        'Ù'..='Ü' | 'ù'..='ü' | 'Ũ' | 'ũ' | 'Ū' | 'ū' | 'Ŭ' | 'ŭ' | 'Ů' | 'ů' | 'Ű' | 'ű' | 'Ų' | 'ų' => "u",
        'Ŵ' | 'ŵ' => "w",
        'Ý' | 'ý' | 'ÿ' | 'Ŷ' | 'ŷ' | 'Ÿ' => "y",
        'Ź' | 'ź' | 'Ż' | 'ż' | 'Ž' | 'ž' => "z",
        'Æ' | 'æ' => "ae",
        'Þ' | 'þ' => "th",
        'ß' | 'ẞ' => "ss",
        'Ĳ' | 'ĳ' => "ij",
        'Œ' | 'œ' => "oe",
        'ŉ' => "n",
        _ => return None,
    })
}

/// Whether the caller's flag word `token` passes the blocked `flag` by
/// another spelling (`runtime.normalize_blocked_flags`): the one rule the
/// plugin runner, the hub and the node share.
///
/// - A longer flag (`--allow-net`, `-rc`) is passed by a word whose
///   [`normalized_flag_name`] is the flag's (`--allowNet`, `--allow_net`,
///   `--allow.net`, `--àllow-net`, `--allow-net\u{2028}x`, `--allowNet:x`,
///   and `-allownet`, failing safe), or, where the word's name before `=`
///   or `:` holds a line terminator, whose whole name before them
///   normalizes to it (lodash's `camelCase` drops the terminator as a
///   separator: `--allow-\nnet`).
/// - A one-letter short flag (`-L`) keeps [`passes_flag`]'s cluster match
///   and is passed here by its double-dash spelling, the letter alone and
///   case-sensitively, before `=`, `:` or a line terminator (`--L`,
///   `--L=x`, `--L:x`, `--L\u{2028}x`; never `--l` or `--lua-filter`):
///   `yargs` reads `--L` as `-L`.
pub fn passes_normalized_flag(token: &str, flag: &str) -> bool {
    if let Some(letter) = short_letter(flag) {
        let Some(body) = token.strip_prefix("--") else {
            return false;
        };
        let name = body.split(['=', ':', '\n', '\r', '\u{2028}', '\u{2029}']).next().unwrap_or(body);
        let mut chars = name.chars();
        return chars.next() == Some(letter) && chars.next().is_none();
    }
    let rule = normalized_flag_name(flag);
    if rule.is_empty() {
        return false;
    }
    if normalized_flag_name(token) == rule {
        return true;
    }
    let before_eq = token.split(['=', ':']).next().unwrap_or(token);
    before_eq.contains(FLAG_LINE_TERMINATORS) && normalized_name(before_eq) == rule
}

/// The first of `rules` that `fixed ++ manifest ++ caller` passes by
/// another spelling ([`passes_normalized_flag`]), scoped to a subcommand
/// as [`blocked_flag`] scopes it: only the caller's flag words are
/// refused (`--` hides none). For `runtime.normalize_blocked_flags`, held
/// by the plugin runner (`pill_plugin::runner::normalized_blocked_flag_in`
/// reads its own entries by this rule), the hub and the node alike.
pub fn normalized_blocked_flag<'a>(rules: &'a [BlockedFlagRule], fixed: &[String], manifest: &[String], caller: &[String]) -> Option<&'a BlockedFlagRule> {
    if rules.is_empty() {
        return None;
    }
    let flags: Vec<&str> = caller.iter().map(String::as_str).filter(|token| is_flag_word(token)).collect();
    if flags.is_empty() {
        return None;
    }
    let words = words(fixed, manifest, caller);
    rules.iter().find(|rule| {
        let scoped = match &rule.subcommand {
            None => true,
            Some(prefix) => matches(prefix, &words),
        };
        scoped && flags.iter().any(|token| passes_normalized_flag(token, &rule.flag))
    })
}

/// What a refused flag is said as.
pub fn blocked_flag_reason(rule: &BlockedFlagRule, integration: &str) -> String {
    match &rule.subcommand {
        None => format!("the flag `{}` is blocked for {integration}", rule.flag),
        Some(prefix) => format!("the flag `{}` is blocked for `{}` in {integration}", rule.flag, prefix.join(" ")),
    }
}

// ------------------------------------------------- secret config files

/// Whether `key` may be one of a secret config file's keys: 1 to
/// [`SECRET_CONFIG_KEY_MOST`] ASCII letters, digits, `_` and `-`, starting
/// with a letter or digit. Flat keys only: never a dot, a slash, a space, a
/// quote, a `:` or a `=`, so it is written as it is in every format, never
/// read as a nested table or a path.
pub fn secret_config_key_check(key: &str) -> Result<(), String> {
    let mut bytes = key.bytes();
    let first_ok = bytes.next().is_some_and(|b| b.is_ascii_alphanumeric());
    if !first_ok || key.len() > SECRET_CONFIG_KEY_MOST || !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(format!("{key:?} is not a config file key (1 to {SECRET_CONFIG_KEY_MOST} of A-Z, a-z, 0-9, _ and -, starting with a letter or digit)"));
    }
    Ok(())
}

/// The flag a secret config file's path follows, as a caller would pass
/// it: `flag` with at most one trailing `=` taken off (`--config=` is
/// `--config`). A long flag (`--config`, `--config-file`) or a one-letter
/// short one (`-c`); never empty, spaced, a path or a control character.
pub fn secret_config_flag_token(flag: &str) -> Result<String, String> {
    let token = flag.strip_suffix('=').unwrap_or(flag);
    let ok = match token.strip_prefix("--") {
        Some(name) => {
            let mut bytes = name.bytes();
            bytes.next().is_some_and(|b| b.is_ascii_alphanumeric()) && name.len() <= SECRET_CONFIG_KEY_MOST && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }
        None => token.strip_prefix('-').is_some_and(|name| name.len() == 1 && name.bytes().all(|b| b.is_ascii_alphanumeric())),
    };
    if !ok {
        return Err(format!("{flag:?} is not a config file flag (`--name`, `--name=` or `-c`)"));
    }
    Ok(token.to_owned())
}

/// A secret config file's own shape, as the hub plans it and the node
/// checks it again before it writes a byte: a flag
/// ([`secret_config_flag_token`]), 1 to [`SECRET_CONFIG_ENTRIES_MOST`]
/// entries under flat keys ([`secret_config_key_check`]) no two the same in
/// any case, at least one kept secret, each a variable of the run's own
/// `secret_envs` (never reserved, never a file secret's), and every literal
/// one line with no NUL.
pub fn secret_config_spec_check(spec: &SecretConfigFileSpec, secret_envs: &[String], file_secret_envs: &[String]) -> Result<(), String> {
    secret_config_flag_token(&spec.flag)?;
    if spec.entries.is_empty() || spec.entries.len() > SECRET_CONFIG_ENTRIES_MOST {
        return Err(format!("a secret config file holds {} entries: 1 to {SECRET_CONFIG_ENTRIES_MOST}", spec.entries.len()));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut secrets = 0;
    for (key, value) in &spec.entries {
        secret_config_key_check(key)?;
        if !seen.insert(key.to_ascii_lowercase()) {
            return Err(format!("the config file key {key:?} is given twice"));
        }
        match value {
            SecretConfigValue::SecretEnv(var) => {
                if !env_name_ok(var) || env_reserved(var) {
                    return Err(format!("the config file key {key:?} names {var:?}, which is not a secret's variable"));
                }
                if !secret_envs.contains(var) {
                    return Err(format!("the config file key {key:?} names {var:?}, which is none of this profile's secrets"));
                }
                if file_secret_envs.contains(var) {
                    return Err(format!("the config file key {key:?} names {var:?}, a secret kept as a file"));
                }
                secrets += 1;
            }
            SecretConfigValue::Literal(text) => {
                if text.contains('\0') || text.chars().any(crate::integrations::breaks_line) {
                    return Err(format!("the config file key {key:?} has a value that is not one line"));
                }
            }
        }
    }
    if secrets == 0 {
        return Err("a secret config file names no secret: leave it out".into());
    }
    Ok(())
}

/// The rule that refuses a caller's own pass of a secret config file's
/// flag, wherever it is and however it is spelt (`--config x`,
/// `--config=x`, `--CONFIG`, a short flag in a cluster, after `--`):
/// a call never points the tool at a file of its own choosing. `Some` when
/// `fixed ++ manifest ++ caller` passes it ([`blocked_flag`]), whatever the
/// manifest's `runtime.blocked_flags` say.
pub fn secret_config_flag_override(spec: &SecretConfigFileSpec, fixed: &[String], manifest: &[String], caller: &[String]) -> Option<BlockedFlagRule> {
    let flag = secret_config_flag_token(&spec.flag).unwrap_or_else(|_| spec.flag.trim_end_matches('=').to_owned());
    let rules = [BlockedFlagRule { subcommand: None, flag }];
    blocked_flag(&rules, fixed, manifest, caller).cloned()
}

/// [`secret_config_flag_override`] by another spelling, where a run
/// normalizes its blocked flags (`runtime.normalize_blocked_flags`): `Some`
/// when a caller's word passes the config file's flag by
/// [`passes_normalized_flag`] (`--configFile`, `--config_file`, `--C` for
/// `-C`).
pub fn secret_config_flag_override_normalized(spec: &SecretConfigFileSpec, fixed: &[String], manifest: &[String], caller: &[String]) -> Option<BlockedFlagRule> {
    let flag = secret_config_flag_token(&spec.flag).unwrap_or_else(|_| spec.flag.trim_end_matches('=').to_owned());
    let rules = [BlockedFlagRule { subcommand: None, flag }];
    normalized_blocked_flag(&rules, fixed, manifest, caller).cloned()
}

/// `value` as a double-quoted YAML scalar's inside: `\` and `"` escaped,
/// tab, newline, return, backspace and form feed by their letters, and
/// every other control character (C0, DEL, C1 with `U+0085`), the line and
/// paragraph separators and the byte-order and non-characters as `\uXXXX`.
/// Read alike by YAML 1.1 (`gopkg.in/yaml.v2`, which `cntb`'s viper uses)
/// and YAML 1.2.
fn yaml_escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}') => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// `value` as a TOML 1.0 basic string's inside: `\` and `"` escaped, the
/// short escapes for backspace, tab, newline, form feed and return, and
/// every other control character, the line and paragraph separators as
/// `\uXXXX`.
fn toml_escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// How `value` is written inside a secret config file in `format`,
/// between its quotes: what a tool that prints its own config prints, so
/// it is scrubbed as the value itself is.
pub fn secret_config_escaped(format: SecretConfigFormat, value: &str) -> String {
    match format {
        SecretConfigFormat::Yaml => yaml_escaped(value),
        SecretConfigFormat::Toml => toml_escaped(value),
        SecretConfigFormat::Json => {
            let quoted = serde_json::to_string(value).unwrap_or_default();
            quoted.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')).unwrap_or(&quoted).to_owned()
        }
    }
}

/// A secret config file's text: `values` (flat keys,
/// [`secret_config_key_check`]) written in `format`, every value a string.
/// YAML double-quotes every key and value (`"on"`, `"null"`, `"0x1F"` stay
/// text, never a boolean, a null or a number); TOML writes bare keys and
/// basic strings; JSON is `serde_json`'s own. Nothing to write is `{}` in
/// YAML and JSON and an empty file in TOML. A value with a NUL byte, or a
/// file past [`SECRET_CONFIG_FILE_BYTES_MOST`], is refused. Never echoes a
/// value in its errors.
pub fn render_secret_config(format: SecretConfigFormat, values: &BTreeMap<String, String>) -> Result<String, String> {
    for (key, value) in values {
        secret_config_key_check(key)?;
        if value.contains('\0') {
            return Err(format!("the config file value for {key:?} holds a NUL byte"));
        }
    }
    let text = match format {
        SecretConfigFormat::Json => {
            let mut text = serde_json::to_string_pretty(values).map_err(|_| "the config file could not be written".to_owned())?;
            text.push('\n');
            text
        }
        SecretConfigFormat::Yaml if values.is_empty() => "{}\n".to_owned(),
        SecretConfigFormat::Yaml => values.iter().map(|(key, value)| format!("\"{key}\": \"{}\"\n", yaml_escaped(value))).collect(),
        SecretConfigFormat::Toml => values.iter().map(|(key, value)| format!("{key} = \"{}\"\n", toml_escaped(value))).collect(),
    };
    if text.len() > SECRET_CONFIG_FILE_BYTES_MOST {
        return Err(format!("the config file would take {} bytes: at most {SECRET_CONFIG_FILE_BYTES_MOST}", text.len()));
    }
    Ok(text)
}

/// The parts of a caller's word a program may take as a value: the word
/// itself, what follows each `=` or `@` in it, and, for a single-dash
/// word, what follows each of its characters (`-l|cmd`, a cluster's
/// `-jl|cmd` or `-rf/etc/x`: a short option's attached value may start
/// after any of them). The word and its `=`/`@` parts have leading blanks
/// dropped ([`without_leading_blanks`]); a single-dash word's suffixes are
/// kept as they are, since the one that starts past the blanks is already
/// among them.
/// A double-dash word whose flag name (any characters but whitespace, `:`,
/// `=`, `/` and `\`: `--fıle` folds to `--file` in a .NET CLI) ends at a `:`
/// (`--Body-FILE:/etc/passwd`: PowerShell's and some Go and .NET parsers'
/// way to attach a value) also has what follows that `:` as a part, its
/// leading blanks dropped (`#19020` P1-2).
/// So a long word is read in time linear in its length. [`escapes`] and
/// [`blocked_arg_prefix`] both read words this way.
fn value_parts(arg: &str) -> Vec<&str> {
    value_parts_tagged(arg).into_iter().map(|(part, _)| part).collect()
}

/// [`value_parts`], each said primary (`true`: the word, what follows an
/// `=`, an `@` or a double-dash flag's `:`) or a single-dash word's suffix
/// (`false`: `c:v` in `-c:v`, where a lowercase letter and a `:` is a
/// stream specifier, not a drive).
fn value_parts_tagged(arg: &str) -> Vec<(&str, bool)> {
    let mut parts: Vec<(&str, bool)> = std::iter::once(arg)
        .chain(arg.char_indices().filter(|(_, c)| *c == '=' || *c == '@').map(|(at, _)| &arg[at + 1..]))
        .map(|part| (without_leading_blanks(part), true))
        .collect();
    if let Some(value) = long_colon_value(arg) {
        parts.push((without_leading_blanks(value), true));
    } else if arg.starts_with('-') && !arg.starts_with("--") {
        parts.extend(arg.char_indices().skip(1).map(|(at, _)| (&arg[at..], false)));
    }
    parts
}

/// `text` without the whitespace and ASCII control characters it starts
/// with. Python's `urlparse` and the WHATWG URL parser drop every leading
/// character up to a space, so a program built on one opens `/etc/passwd`
/// for `\x01/etc/passwd`, which `str::trim_start` leaves as it is.
fn without_leading_blanks(text: &str) -> &str {
    text.trim_start_matches(|c: char| c.is_whitespace() || c.is_ascii_control())
}

/// What follows a double-dash word's flag name when that name (any
/// characters but whitespace, `:`, `=`, `/` and `\`) ends at a `:`
/// (`--Body-FILE:/etc/passwd` gives `/etc/passwd`), as it is. None for any
/// other word (`--:x`, `--/a:/b`, `-- :/x`, `-o:x`).
fn long_colon_value(arg: &str) -> Option<&str> {
    let flag = arg.strip_prefix("--")?;
    let name = flag.find(|c: char| c.is_whitespace() || matches!(c, ':' | '=' | '/' | '\\')).unwrap_or(flag.len());
    (name > 0 && flag[name..].starts_with(':')).then(|| &flag[name + 1..])
}

/// The first of `prefixes` (`runtime.blocked_arg_prefixes`) one of the
/// caller's words passes, and that word: a word passes a prefix when it,
/// or a value inside it ([`value_parts`]: `--list=|cmd`, `-l|cmd`,
/// `-sl|cmd`), starts with it, any ASCII case, tabs and line breaks inside
/// it passed over (`ht\ttp://x`: [`starts_with_past_breaks`]). Only the
/// caller's words are read, `--` or no `--`: the manifest's own
/// `runtime.args` and the profile's flag are never refused. For a program
/// that reads a file name as a command (`|cmd`) or an address (`http://`)
/// wherever it opens one, which no flag or subcommand names. One rule for
/// the plugin runner, the hub and the node.
pub fn blocked_arg_prefix<'a, 'w>(prefixes: &'a [String], caller: &'w [String]) -> Option<(&'a String, &'w String)> {
    if prefixes.is_empty() {
        return None;
    }
    caller.iter().find_map(|word| {
        let parts = value_parts(word);
        prefixes
            .iter()
            .filter(|prefix| !prefix.is_empty())
            .find(|prefix| parts.iter().any(|part| starts_with_past_breaks(part, prefix)))
            .map(|prefix| (prefix, word))
    })
}

/// Whether `part` starts with `prefix`, any ASCII case, as written or with
/// the tabs and line breaks inside it passed over, as a URL parser reads it
/// (`da\nta:x` starts with `data:`). Each part is read in place, never the
/// word joined and split again: that would read `---\ntitle: $x` as a long
/// flag and refuse the text for `$`. So a prefix of one character refuses
/// exactly what it does as written, and text over several lines is refused
/// only where a value in it spells a longer prefix across a break. A break
/// is passed over only once a character has matched, so each run of them is
/// read by no more parts than `prefix` has bytes: linear in the word.
fn starts_with_past_breaks(part: &str, prefix: &str) -> bool {
    let (part, prefix) = (part.as_bytes(), prefix.as_bytes());
    if part.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix)) {
        return true;
    }
    let mut matched = 0;
    for byte in part {
        if matched == prefix.len() {
            break;
        }
        if byte.eq_ignore_ascii_case(&prefix[matched]) {
            matched += 1;
        } else if matched == 0 || !tab_or_break(char::from(*byte)) {
            return false;
        }
    }
    matched == prefix.len()
}

/// What a refused value prefix is said as. The word itself is never
/// echoed: it may be a command line.
pub fn blocked_arg_prefix_reason(prefix: &str, integration: &str) -> String {
    format!("{integration} never takes an argument starting with `{prefix}`, alone or as a flag's value, even split by a tab or a line break. Start it another way (`./name` for a file whose name starts with one)")
}

/// The first of `substrings` (`runtime.blocked_arg_substrings`) one of the
/// caller's words holds anywhere, and that word, any ASCII case: for a
/// program that expands a value mid-word (`x${.env:KEY}`), where no prefix
/// rule sees it. Only the caller's words are read, `--` or no `--`: the
/// manifest's own `runtime.args` and the profile's flag are never refused.
/// A word is read as written and as a URL parser hands it on, its tabs and
/// line breaks dropped ([`without_tabs_and_breaks`]): `/pr\toc/self/environ`
/// holds `/proc/`. Linear in the word's length for each substring. One rule
/// for the plugin runner, the hub and the node.
pub fn blocked_arg_substring<'a, 'w>(substrings: &'a [String], caller: &'w [String]) -> Option<(&'a String, &'w String)> {
    if substrings.is_empty() {
        return None;
    }
    caller.iter().find_map(|word| {
        let joined = without_tabs_and_breaks(word);
        substrings
            .iter()
            .filter(|sub| !sub.is_empty())
            .find(|sub| contains_ignore_ascii_case(word, sub) || joined.as_deref().is_some_and(|joined| contains_ignore_ascii_case(joined, sub)))
            .map(|sub| (sub, word))
    })
}

/// Whether `c` is one of the characters a URL parser drops wherever it
/// stands in an address: an ASCII tab, CR or LF.
fn tab_or_break(c: char) -> bool {
    matches!(c, '\t' | '\r' | '\n')
}

/// `word` with every ASCII tab, CR and LF dropped; None when it holds none,
/// so an ordinary word is never copied. Python's `urlparse` and the WHATWG
/// URL parser drop them before they read an address, so a program built on
/// one opens `/proc/self/environ` for `/pr\toc/self/environ`, and
/// `/etc/passwd` for `fi\tle:///etc/passwd`. The guards on a caller's words
/// ([`blocked_arg_substring`], [`escapes_with`],
/// [`escapes_non_path_value_with`]) read both spellings and refuse a word
/// either breaks: as written alone misses those, and joined alone would
/// read `-\t-o/x`, a short option's word, as the long flag `--o/x`.
/// [`blocked_arg_prefix`] passes over them in place instead.
fn without_tabs_and_breaks(word: &str) -> Option<String> {
    word.contains(tab_or_break).then(|| word.replace(tab_or_break, ""))
}

/// Whether `haystack` holds `needle`, any ASCII case.
fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let (hay, needle) = (haystack.as_bytes(), needle.as_bytes());
    needle.len() <= hay.len() && hay.windows(needle.len()).any(|window| window.eq_ignore_ascii_case(needle))
}

/// What a refused substring is said as. The word itself is never echoed:
/// it may hold what the program would expand.
pub fn blocked_arg_substring_reason(sub: &str, integration: &str) -> String {
    format!("{integration} never takes an argument holding `{sub}` anywhere in it, even split by a tab or a line break")
}

/// Which `runtime.blocked_flag_value_suffixes` entry a caller's word broke
/// ([`blocked_flag_value_suffix`]): the rule, the caller's word holding the
/// value (the flag's own word for an attached value, else the next word),
/// and whether the value was attached to a short flag in its word
/// (`-twlua`, `-st./wlua`), which the refusal then explains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlagValueSuffixHit<'a, 'w> {
    pub rule: &'a BlockedFlagValueSuffixRule,
    pub word: &'w String,
    pub attached_short: bool,
}

/// The first of `rules` (`runtime.blocked_flag_value_suffixes`) a value the
/// caller passes to its flag breaks ([`FlagValueSuffixHit`]): for a program
/// that picks what to run from how a flag's value ends, whatever it is
/// named (Pandoc runs a custom Lua writer whenever the `-t`/`--to` name ends
/// in `lua`, dot or no dot: `-t ./wlua`), where no substring or prefix rule
/// can say "ends in" without refusing `lualatex` or `evaluation.md`.
///
/// Every caller word is read, `--` or no `--` (it hides nothing, as for
/// [`blocked_flag`], [`blocked_arg_prefix`] and [`blocked_arg_substring`]);
/// the manifest's own `runtime.args` and the profile's flag are never
/// refused. GetOpt spellings alone: no camel- or snake-case folding
/// (`normalize_blocked_flags`), and no single-dash long flag (`-to=x`).
///
/// - A long flag (`--to`), any ASCII case: the next word after `--to`, or
///   what follows the first `=` of `--to=<value>`.
/// - A short flag (`-t`), its case kept (so `-T` and `-W` are never `-t`
///   and `-w`), anywhere in a single-dash word: the next word where it
///   ends the word (`-t`, `-st`), and what follows it in the word wherever
///   it does not (`-twlua`, `-st./wlua`, `-t=wlua`). Every place it appears
///   in the word is read, so a cluster holding the letter fails safe
///   (`-Vtitle=wlua`: write `-V title=wlua`).
/// - A value breaks the rule when it, or it with trailing whitespace
///   dropped, ends in `suffix` (any ASCII case), or does so before any
///   occurrence of a `strip_after` delimiter in it, overlapping ones
///   included (`wlua+smart`, `/tmp/d/wlua+smart-raw_html`,
///   `w.mylua+ext1-ext2`).
///
/// Linear in the length of the caller's words for each rule
/// ([`max_suffix_end`]). One rule for the plugin runner, the hub and the
/// node.
pub fn blocked_flag_value_suffix<'a, 'w>(rules: &'a [BlockedFlagValueSuffixRule], caller: &'w [String]) -> Option<FlagValueSuffixHit<'a, 'w>> {
    let rules: Vec<&BlockedFlagValueSuffixRule> = rules.iter().filter(|rule| !rule.suffix.is_empty() && non_path_flag_ok(&rule.flag)).collect();
    if rules.is_empty() {
        return None;
    }
    for (i, word) in caller.iter().enumerate() {
        let next = caller.get(i + 1);
        for &rule in &rules {
            let breaks = |value: &str| max_suffix_end(value, &rule.suffix, &rule.strip_after).is_some();
            let hit = |word: &'w String, attached_short: bool| Some(FlagValueSuffixHit { rule, word, attached_short });
            if rule.flag.starts_with("--") {
                if word.eq_ignore_ascii_case(&rule.flag) {
                    if let Some(value) = next.filter(|value| breaks(value.as_str())) {
                        return hit(value, false);
                    }
                } else if let Some((lhs, rhs)) = word.split_once('=') {
                    if lhs.eq_ignore_ascii_case(&rule.flag) && breaks(rhs) {
                        return hit(word, false);
                    }
                }
            } else if word.starts_with('-') && !word.starts_with("--") && word.len() >= 2 {
                // `non_path_flag_ok`: `-` then one ASCII letter or digit.
                let letter = rule.flag.as_bytes()[1];
                let bytes = word.as_bytes();
                // The first place the letter starts an attached value is the
                // widest: any later one's value is a tail of it, so one
                // furthest suffix end decides them all.
                if let Some(at) = bytes[1..bytes.len() - 1].iter().position(|b| *b == letter) {
                    let after = 1 + at + 1;
                    if max_suffix_end(word, &rule.suffix, &rule.strip_after).is_some_and(|end| end >= after + rule.suffix.len()) {
                        return hit(word, true);
                    }
                }
                if bytes.last() == Some(&letter) {
                    if let Some(value) = next.filter(|value| breaks(value.as_str())) {
                        return hit(value, false);
                    }
                }
            }
        }
    }
    None
}

/// The furthest byte offset `end` in `text` at which `text[..end]` ends in
/// `suffix` (any ASCII case), over the places a value may end: the end of
/// `text`, its end with trailing whitespace dropped, and the start of every
/// occurrence of a `strip_after` delimiter, overlapping ones included
/// (`xluaaa` with `aa`: `xlua` ends before the second `aa`). `None` when
/// none does. Byte windows alone: linear in `text`'s length (each
/// delimiter is at most a few bytes), and it never slices a `str`, so no
/// char boundary is in question.
fn max_suffix_end(text: &str, suffix: &str, strip_after: &[String]) -> Option<usize> {
    let (bytes, suffix) = (text.as_bytes(), suffix.as_bytes());
    if suffix.is_empty() {
        return None;
    }
    let ends_here = |end: usize| end >= suffix.len() && bytes[end - suffix.len()..end].eq_ignore_ascii_case(suffix);
    let mut best = [bytes.len(), text.trim_end().len()].into_iter().filter(|end| ends_here(*end)).max();
    for delimiter in strip_after.iter().map(String::as_bytes).filter(|d| !d.is_empty() && d.len() <= bytes.len()) {
        for start in (0..=bytes.len() - delimiter.len()).rev() {
            if best.is_some_and(|end| end >= start) {
                break;
            }
            if bytes[start..].starts_with(delimiter) && ends_here(start) {
                best = Some(start);
                break;
            }
        }
    }
    best
}

/// What a refused flag value is said as: the rule's flag, suffix and
/// delimiters, and, for a value attached to a short flag in its word
/// ([`FlagValueSuffixHit::attached_short`]), how a cluster is read. The
/// caller's word and value are never echoed: they may name a file or hold
/// what the program would run.
pub fn blocked_flag_value_suffix_reason(rule: &BlockedFlagValueSuffixRule, attached_short: bool, integration: &str) -> String {
    let (flag, suffix) = (&rule.flag, &rule.suffix);
    let before = match rule.strip_after.as_slice() {
        [] => String::new(),
        delimiters => format!(", alone or before {}", delimiters.iter().map(|d| format!("`{d}`")).collect::<Vec<_>>().join(" or ")),
    };
    let cluster = if attached_short { format!("; a short-flag cluster holding `{flag}`'s letter is read as `{flag}`, so pass each short flag's value as its own word") } else { String::new() };
    format!("{integration} never takes a `{flag}` value ending in `{suffix}`{before}{cluster}")
}

/// The first of the caller's words a parser that nests dotted names
/// (`yargs`, `minimist`, `cac`, `meow`) may read as a dotted flag
/// (`runtime.block_dotted_flags`), which sets a nested key on
/// the flag's name: `--sandbox.x=1` or `--no-analytics.x` turns `sandbox`
/// or `analytics` into an object or array, so no exact-name
/// `blocked_flags` entry or pinned `runtime.args` flag holds against it.
/// Only the caller's words are read, `--` or no `--` (it hides nothing,
/// as for [`blocked_flag`] and [`blocked_arg_prefix`]): the manifest's own
/// `runtime.args` and the profile's flag are never refused.
///
/// - A double-dash word is dotted when its name, after `--` and before the
///   first `=`, is not empty and holds a `.` (`--sandbox.x=1`,
///   `--sandbox.developer`, `--no-sandbox.x`, `---a.b`, `--a.`, `--.b`). A
///   value after `=` is never read (`--env=prod.env`).
/// - A single-dash word is dotted the same way: its name, after `-` and
///   before the first `=`, holds a `.` (`-s.x=1`, `-s.x`, `-a.==1`,
///   `-sandbox.x=1`, `-ab.c`, `-.b`). `yargs-parser` nests `-s.x` through
///   its own branch (`/^-.\..+/`) under its default
///   `short-option-groups: true`, and with that switch off (cf's `access
///   curl` turns it off) it reads `-sandbox.x=1` as the long flag
///   `sandbox.x`; refusing both covers either setting. A cluster holding an
///   attached dotted value (`-ab.c`, `-d1.5`) is refused too: pass the
///   value as its own word (`-d 1.5`). Only a negative number (`-1.5`,
///   `-.5`), which the parser leaves as one, passes.
///
/// One rule for the plugin runner, the hub and the node.
pub fn dotted_flag(caller: &[String]) -> Option<&String> {
    caller.iter().find(|word| is_dotted_flag(word))
}

fn is_dotted_flag(word: &str) -> bool {
    if let Some(rest) = word.strip_prefix("--") {
        let name = rest.split_once('=').map_or(rest, |(name, _)| name);
        return !name.is_empty() && name.contains('.');
    }
    let Some(body) = word.strip_prefix('-') else {
        return false;
    };
    let name = body.split_once('=').map_or(body, |(name, _)| name);
    if !name.contains('.') {
        return false;
    }
    // yargs-parser's negative numbers (`-1.5`, `-.5`): the whole word, no `=`.
    let negative_number = body.split_once('.').is_some_and(|(int, frac)| int.bytes().all(|b| b.is_ascii_digit()) && !frac.is_empty() && frac.bytes().all(|b| b.is_ascii_digit()));
    !negative_number
}

/// What a refused dotted flag is said as. The word itself is never
/// echoed: its value may be a secret.
pub fn dotted_flag_reason(integration: &str) -> String {
    format!("{integration} never takes a dotted flag (`--name.key`, `-name.key`): its parser reads one as a nested option, past the flags it blocks. Pass the flag by its plain name, and a dotted value after `=` or as its own word (`--file=report.json`, `-d 1.5`)")
}

/// What an integration's levels may run (`runtime.tier_subcommands`, Wave
/// B0.7): for each level, an allowlist of subcommand prefixes, or none
/// where the level is left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationTierRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<Vec<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard: Option<Vec<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<Vec<Vec<String>>>,
}

impl IntegrationTierRules {
    /// The allowlist a level was given, none where it is left out.
    pub fn given(&self, tier: CapabilityTier) -> Option<&[Vec<String>]> {
        match tier {
            CapabilityTier::ReadOnly => self.read_only.as_deref(),
            CapabilityTier::Standard => self.standard.as_deref(),
            CapabilityTier::Admin => self.admin.as_deref(),
        }
    }
}

/// Where a caller's subcommand starts, read strictly for an allowlist
/// (B0.7, `IntegrationRuntime::tier_allows`): its first word, and only
/// when that word is no flag. Any flag before the subcommand (`-v`,
/// `--flag=value`, `-p=a`, `--`, `-`) or no word at all makes it unknown,
/// and an unknown subcommand is never allowed: a `--flag=value` may still
/// take the next words as values (click `nargs=N`, yargs arrays), so
/// `--pair=a status listen` runs `listen`, not `status`. A caller puts its
/// flags after the subcommand.
fn allowlist_start(caller: &[String]) -> Option<usize> {
    let first = caller.first()?;
    (!first.starts_with('-')).then_some(0)
}

/// Whether `caller` starts with one of `allowed`, word for word (case and
/// spacing exact), the subcommand first with no flag before it
/// ([`allowlist_start`]). The one copy: the hub's [`tier_allows`] and the
/// plugin runtime's `tier_allows`
/// (`pill_plugin::integration::IntegrationRuntime::tier_allows`) call
/// this; the node does not check levels again.
pub fn allowlisted(allowed: &[Vec<String>], caller: &[String]) -> bool {
    let Some(start) = allowlist_start(caller) else { return false };
    allowed.iter().filter(|prefix| !prefix.is_empty()).any(|prefix| caller.get(start..start + prefix.len()).is_some_and(|words| words == prefix.as_slice()))
}

const LEVELS: [CapabilityTier; 3] = [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin];

/// Whether a grant of `granted` (already held to the profile's own tier,
/// `own`) may run the caller's `caller`: `Err` says why not. Word for word
/// B0.7's `IntegrationRuntime::tier_allows`: a level with an allowlist runs
/// only what it names, read strictly ([`allowlisted`]); a level without one
/// runs everything not blocked. One rule more, the hub's own since Wave A3:
/// a `read_only` grant with no read-only list runs only a profile whose own
/// sign-in is read-only (the vendor holds it to that). Blocked subcommands
/// and flags are refused apart from this, at every level.
pub fn tier_allows(rules: &IntegrationTierRules, granted: CapabilityTier, own: CapabilityTier, caller: &[String]) -> Result<(), String> {
    let level = granted.as_str().replace('_', "-");
    match rules.given(granted) {
        Some(allowed) if allowlisted(allowed, caller) => Ok(()),
        Some(_) => Err(format!("this thread's grant is {level}, and that is not one of this integration's {level} commands (the subcommand must come first, with no leading flags)")),
        None if granted == CapabilityTier::ReadOnly && own != CapabilityTier::ReadOnly => {
            Err(format!("this thread's grant is {level}, and this integration names no {level} commands: ask for a standard grant (`integration_request_access`)"))
        }
        None => Ok(()),
    }
}

/// The tier a call needs under `rules`: the least grant [`tier_allows`]
/// lets run it, for a profile whose own tier is `own`; `admin` when none.
pub fn required_tier(rules: &IntegrationTierRules, own: CapabilityTier, caller: &[String]) -> CapabilityTier {
    LEVELS.into_iter().find(|tier| tier_allows(rules, *tier, own, caller).is_ok()).unwrap_or(CapabilityTier::Admin)
}

/// [`tier_allows`] under the levels the integration offers (`offered`,
/// its manifest's `runtime.capability_tiers`; empty: any). Both the grant
/// and the profile's own tier are first held down to an offered level
/// ([`clamp_to_offered`](crate::integrations::clamp_to_offered)), never
/// lifted: a legacy `standard` grant on a `read_only`-only integration runs
/// as `read_only`, under its read-only list, and a grant or profile below
/// every offered level runs nothing.
///
/// The profile's own tier is passed held down only where the integration
/// offers nothing above `read_only`: where it offers more (`[read_only,
/// admin]`, every level), a `standard` or `admin` sign-in stays one that
/// can write, so a `read_only` grant with no read-only list still runs
/// none of it (the A3 rule), and is told the next level it offers.
pub fn tier_allows_offered(
    rules: &IntegrationTierRules,
    offered: &[CapabilityTier],
    granted: CapabilityTier,
    own: CapabilityTier,
    caller: &[String],
) -> Result<(), String> {
    let said = || crate::integrations::format_offered_tiers(offered);
    let Some(granted) = crate::integrations::clamp_to_offered(offered, granted) else {
        return Err(format!("this thread's grant is {}, below every level this integration offers ({}): ask for one it offers (`integration_request_access`)", granted.as_str().replace('_', "-"), said()));
    };
    let Some(own_clamped) = crate::integrations::clamp_to_offered(offered, own) else {
        return Err(format!("this profile's own level is {}, below every level this integration offers ({})", own.as_str().replace('_', "-"), said()));
    };
    let own = if offered.iter().any(|t| *t > CapabilityTier::ReadOnly) { own } else { own_clamped };
    // Where `standard` is not offered, the A3 refusal names the next level
    // that is, never one the member cannot give.
    if granted == CapabilityTier::ReadOnly
        && rules.read_only.is_none()
        && own != CapabilityTier::ReadOnly
        && !offered.is_empty()
        && !crate::integrations::tier_offered(offered, CapabilityTier::Standard)
    {
        if let Some(next) = offered.iter().copied().find(|t| *t > CapabilityTier::ReadOnly) {
            return Err(format!(
                "this thread's grant is read-only, and this integration names no read-only commands: ask for the {} level (`integration_request_access`)",
                next.as_str().replace('_', "-")
            ));
        }
    }
    tier_allows(rules, granted, own, caller)
}

/// The tier a call needs under `rules` and the levels offered: the least
/// offered grant [`tier_allows_offered`] lets run it; none when no offered
/// level does.
pub fn required_tier_offered(rules: &IntegrationTierRules, offered: &[CapabilityTier], own: CapabilityTier, caller: &[String]) -> Option<CapabilityTier> {
    LEVELS
        .into_iter()
        .filter(|tier| crate::integrations::tier_offered(offered, *tier))
        .find(|tier| tier_allows_offered(rules, offered, *tier, own, caller).is_ok())
}

/// `{profile_dir}` replaced by `dir` in `text`.
pub fn with_profile_dir(text: &str, dir: &str) -> String {
    text.replace(PROFILE_DIR, dir)
}

/// `{profile_dir}` and `{shared_dir}` replaced in `text`.
pub fn with_dirs(text: &str, profile: &str, shared: &str) -> String {
    text.replace(PROFILE_DIR, profile).replace(SHARED_DIR, shared)
}

/// A helper's browser or session id, before it goes into an argument
/// vector: `[A-Za-z0-9][A-Za-z0-9._:-]{0,127}` and no `..`, so it is never
/// a flag (`--all`, `-f`), a path (`../x`, `a/b`), whitespace or a control
/// character.
pub fn arg_id_check(what: &str, id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id.len() <= ARG_ID_MOST
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
        && !id.contains("..");
    if ok { Ok(()) } else { Err(format!("that {what} is not one a helper names: letters, digits, `.`, `_`, `:` and `-`, starting with a letter or digit")) }
}

/// Where in `caller` a binding's subcommand ends: after its last word, as
/// the matcher reads it (flags skipped); none when it is not there.
fn subcommand_end(subcommand: &[String], caller: &[String]) -> Option<usize> {
    let mut want = subcommand.iter().peekable();
    for (i, word) in caller.iter().enumerate() {
        let Some(next) = want.peek() else { break };
        if word.starts_with('-') {
            continue;
        }
        if same_word(word, next) {
            want.next();
            if want.peek().is_none() {
                return Some(i + 1);
            }
        }
    }
    None
}

/// `caller` with each binding the vector runs filled in (`profiles.arg_bindings`):
/// on a call that runs its subcommand (the matcher's own reading of
/// `fixed ++ manifest ++ caller`), its flag and the profile's value, right
/// after the subcommand (before any `--`). A caller passing the flag itself
/// is refused here too: it would name another profile's. A value is a
/// plain id ([`arg_id_check`]), and a binding that applies with no value
/// (a profile not bound yet) refuses the call; a flag is one flag word, no
/// `=`.
pub fn bind_args(bindings: &[ArgBinding], fixed: &[String], manifest: &[String], caller: &[String]) -> Result<Vec<String>, String> {
    let mut out = caller.to_vec();
    for binding in bindings {
        let flag_ok = binding.flag.len() > 1 && binding.flag.starts_with('-') && !binding.flag.contains('=') && !binding.flag.chars().any(|c| c.is_whitespace() || c.is_control());
        if !flag_ok || binding.subcommand.is_empty() {
            return Err("a bound argument is not one flag on a subcommand".into());
        }
        if blocked_prefix(std::slice::from_ref(&binding.subcommand), fixed, manifest, &out).is_none() {
            continue;
        }
        if let Some(unless) = &binding.unless_flag {
            if !(unless.len() > 1 && unless.starts_with('-') && !unless.contains('=')) {
                return Err("a bound argument's `unless_flag` is not one flag".into());
            }
            // Read up to `=` alone: a skip never widens with the colon
            // form a blocked flag is read by (`--session:x` is no
            // `--session`, and its binding still applies).
            if caller.iter().take_while(|word| *word != "--").any(|word| passes_flag_cut(word, unless, false)) {
                continue;
            }
        }
        if caller.iter().any(|word| word != "--" && passes_flag(word, &binding.flag)) {
            return Err(format!("the flag `{}` is this profile's own and is given for it: pass none", binding.flag));
        }
        // A profile with nothing bound (paired before its value was kept,
        // or not paired yet) never runs unbound, on whatever `bsk` picks.
        if binding.value.is_empty() {
            return Err(format!("`{}` needs this profile's own `{}`, and it has none yet: the owner pairs (or binds) it in Settings, Integrations, then retry", binding.subcommand.join(" "), binding.flag));
        }
        arg_id_check(&binding.flag, &binding.value)?;
        let end = out.iter().position(|word| word == "--").unwrap_or(out.len());
        let at = subcommand_end(&binding.subcommand, &out[..end]).unwrap_or(end);
        out.splice(at..at, [binding.flag.clone(), binding.value.clone()]);
    }
    Ok(out)
}

/// `template` with `placeholder` filled with `value` (checked by
/// [`arg_id_check`]) in every word that names it. A template that names
/// it with no value is `Err`; a value is never added where the template
/// does not name it (no flag is ever invented).
pub fn fill_id(template: &[String], placeholder: &str, what: &str, value: Option<&str>) -> Result<Vec<String>, String> {
    if !template.iter().any(|word| word.contains(placeholder)) {
        return Ok(template.to_vec());
    }
    let value = value.ok_or_else(|| format!("{INVALID_ARG}: name the {what}: this step runs for one {what}"))?;
    arg_id_check(what, value).map_err(|why| format!("{INVALID_ARG}: {why}"))?;
    Ok(template.iter().map(|word| word.replace(placeholder, value)).collect())
}

/// The smoke test's cleanup, [`SESSION_ID`] filled with `session`. A
/// cleanup that needs a session and has none, or one that is not a plain
/// id ([`arg_id_check`]: a helper that says `--all` is never believed), is
/// None: nothing is closed by a guess.
pub fn cleanup_args(template: &[String], session: Option<&str>) -> Option<Vec<String>> {
    fill_id(template, SESSION_ID, "session", session).ok()
}

/// What a proxied caller's words are held to beyond what every proxied
/// run is ([`escapes_with`]): its manifest's switches, and the hosting
/// machine's OS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EscapeOptions {
    /// A bare variable (`$HOME`, `--in=$AWS_CONFIG_FILE`, `-d$HOME`) is a
    /// host path (`runtime.block_bare_env_vars`).
    pub block_bare_env_vars: bool,
    /// A single-colon scheme or coder aimed at a host path
    /// (`text:/etc/passwd`, `text://etc/passwd`, `concat:a|/etc/passwd`)
    /// is one (`runtime.block_coder_paths`).
    pub block_coder_paths: bool,
    /// A drive-relative path (`C:x`, `C:`) is one, and so is a bare or
    /// chained `%NAME%` (`%USERPROFILE%`, `%HOMEDRIVE%%HOMEPATH%`): a
    /// Windows host's (`cfg!(windows)` on the node, the hosting node's OS on
    /// the hub). Off on macOS and Linux, where `X:100-200`, `-c:V:0` and
    /// `%foo%` name no path; a rooted drive (`C:\`, `C:/`) and `%NAME%/` or
    /// `%NAME%\` are refused either way.
    pub block_drive_relative: bool,
}

impl EscapeOptions {
    /// The manifest's switches `run` carries, a drive-relative path left to
    /// the hosting machine (off): [`EscapeOptions::of_run_on`] with no
    /// Windows host.
    pub fn of_run(run: &IntegrationRunSpec) -> Self {
        Self::of_run_on(run, false)
    }

    /// The manifest's switches `run` carries on a hosting machine that is
    /// (`windows_host`) or is not Windows: a drive-relative path and a bare
    /// `%NAME%` are a host path only on Windows.
    pub fn of_run_on(run: &IntegrationRunSpec, windows_host: bool) -> Self {
        Self { block_bare_env_vars: run.block_bare_env_vars, block_coder_paths: run.block_coder_paths, block_drive_relative: windows_host }
    }
}

/// Whether a caller's word names a path out of a proxied run's own folder
/// ([`escapes_with`] with no switch on).
pub fn escapes(arg: &str) -> bool {
    escapes_with(arg, EscapeOptions::default())
}

/// Whether a caller's word names a path out of a proxied run's own folder:
/// the word holds a `..` component, alone, before `:` (`..:x`) or before a
/// variable (`./..$HOME/x`), or a `file:/` or `fileb:/` address (any case:
/// AWS CLI's paramfiles), or any scheme's address whose path starts on the
/// host (`custom:///etc/x`, `x://~/y`, `x://$HOME/y`, `x://..$HOME/y`,
/// `x://%USERPROFILE%/y`, `x://C:/y`), or one of its value parts
/// ([`value_parts`]: the word, what follows an `=`, an `@` or a long flag's
/// `:`, or a short option's attached value anywhere in a cluster,
/// `-o/etc/x`, `-rf/etc/x`) starts with `/`, `\`, `~`, `..` (alone, before
/// a separator or `:`, or before a variable), `file:`, `fileb:`, a rooted
/// drive (`C:\`, `C:/`) or a variable a program expands into a path
/// (`$HOME/x`, `${HOME}`, `${HOME}.bak`, `${UNSET:-/etc/passwd}`,
/// `%USERPROFILE%\x`). Under `opts` ([`EscapeOptions`]): a bare variable
/// (`$HOME`); a bare or chained `%NAME%` where the host is Windows
/// (`%USERPROFILE%`, `%HOMEDRIVE%%HOMEPATH%`); a single-colon scheme or
/// coder aimed at a host path ([`single_colon_scheme_escape`]:
/// `text:/etc/passwd`, `text://etc/passwd`, `concat:a|/etc/passwd`,
/// `8BIM:/x`, in the word or a long flag's `:` value); a drive-relative
/// path (`C:x`; in a single-dash cluster only an uppercase one or one
/// before `.`, so `-c:v` and `-c:a:0` pass). A single-dash word with such a
/// value after any of its characters is refused, so a value that holds one
/// goes as its own word (`-R owner/repo`, not `-Rowner/repo`). It never
/// parses a language or coder grammar embedded in a word.
///
/// The word is read as written and with its tabs and line breaks dropped
/// ([`without_tabs_and_breaks`]), and refused when either names such a
/// path: `fi\tle:///etc/passwd`, `.\t./etc/passwd` and `x://\t/etc/passwd`
/// are held to exactly what they are without the tab. Every part is read
/// past its leading blanks, control characters among them
/// ([`without_leading_blanks`]): `\x01/etc/passwd` is `/etc/passwd`. Linear
/// in the word's length.
pub fn escapes_with(arg: &str, opts: EscapeOptions) -> bool {
    word_escapes(arg, opts) || without_tabs_and_breaks(arg).is_some_and(|joined| word_escapes(&joined, opts))
}

/// [`escapes_with`] on one spelling of a word.
fn word_escapes(arg: &str, opts: EscapeOptions) -> bool {
    let bytes = arg.as_bytes();
    // Every part is a suffix of the word, so a substring, or any component
    // but a part's first, is the word's own: read once, on the word. A
    // component starts the word or follows a separator; the names read
    // from different components never overlap.
    let lower = arg.to_ascii_lowercase();
    if lower.contains("file:/") || lower.contains("fileb:/") {
        return true;
    }
    if dot_dot_component(bytes, opts) || host_scheme_path(arg, opts) {
        return true;
    }
    if opts.block_coder_paths && (single_colon_scheme_escape(arg, opts) || long_colon_value(arg).is_some_and(|value| single_colon_scheme_escape(value, opts))) {
        return true;
    }
    // Each check reads a part's first bytes only, but a variable's name:
    // a name ends at the first byte outside `[A-Za-z0-9_]`, and the `$` or
    // `%` that starts another part is one, so the names read from parts
    // that start at different places never overlap, and a place starts at
    // most three parts (the word, one `=`/`@` part, one suffix).
    let defaulted = defaulted_expansions(arg);
    value_parts_tagged(arg).into_iter().any(|(part, primary)| {
        let bytes = part.as_bytes();
        matches!(bytes.first(), Some(b'/' | b'\\' | b'~'))
            || file_scheme(bytes)
            || dot_dot(bytes, opts)
            || drive_rooted(bytes)
            || (opts.block_drive_relative && drive_relative(bytes) && (primary || bytes[0].is_ascii_uppercase() || bytes.get(2) == Some(&b'.')))
            || expands_to_path(bytes, opts)
            || defaulted.as_ref().is_some_and(|starts| starts.at(arg.len() - part.len()))
    })
}

/// Whether a `..` component ([`dot_dot`]) starts `bytes` or follows a
/// `/` or `\` in them: `../x`, `a/../../x`, `..`; never `.. | .name`.
fn dot_dot_component(bytes: &[u8], opts: EscapeOptions) -> bool {
    (0..bytes.len()).any(|at| (at == 0 || matches!(bytes[at - 1], b'/' | b'\\')) && dot_dot(&bytes[at..], opts))
}

/// Any scheme's address in `arg` whose path starts on the host, in one
/// pass: `:///`, `://\`, `://~`, `://$`, `://%`, `://C:\`, `://file:`,
/// `://..`; `s3://bucket/key` and `https://[::1]/` name a host, never a
/// path.
fn host_scheme_path(arg: &str, opts: EscapeOptions) -> bool {
    let bytes = arg.as_bytes();
    arg.match_indices("://").any(|(at, _)| {
        let rest = &bytes[at + 3..];
        matches!(rest.first(), Some(b'/' | b'\\' | b'~' | b'$' | b'%'))
            || drive_rooted(rest)
            || (opts.block_drive_relative && drive_relative(rest))
            || file_scheme(rest)
            || dot_dot(rest, opts)
    })
}

/// Whether the value of a `runtime.non_path_flags` flag (`gh`'s `--jq`
/// filter, its `api` `--template`) names a path out of a proxied run's own
/// folder: [`escapes_with`] less the heuristics that read a filter or a
/// template as a path, so `"total=\($t)"`, `"a=\(.a)"`, `@tsv`,
/// `.conclusion//"-"` and `{{range .}}a = /b{{end}}` pass. Never split at
/// `=`, nor read as a short-option cluster. Still refused, for a program
/// that reads its flags otherwise than its manifest says: a `..`
/// component ([`dot_dot_component`]), a scheme's address on the host
/// ([`host_scheme_path`]), the value or what follows any `@` in it
/// (`@/etc/passwd`), leading blanks dropped ([`without_leading_blanks`]:
/// whitespace and control characters), starting with `/`, `\`,
/// `~`, `file:`/`fileb:`, `..`, a rooted drive, a drive-relative path
/// where the host is Windows, or a variable a program expands into a path;
/// and, under `block_coder_paths`, a single-colon scheme or coder aimed at
/// a host path ([`single_colon_scheme_escape`]). Linear in its length.
/// [`escapes_non_path_value_with`] under the plain reading.
pub fn escapes_non_path_value(val: &str, opts: EscapeOptions) -> bool {
    escapes_non_path_value_with(val, opts, NonPathReading::default())
}

/// [`escapes_non_path_value`] under a relaxed `reading` (a
/// `runtime.non_path_flags` rule's, scoped to a subcommand). Under either
/// relaxation (`allow_leading_slash` or `multiple`), any `file:/` or
/// `fileb:/` anywhere in the value, any case, is refused: AWS CLI's
/// paramfiles, a whole value or one a shorthand `key@=` loads in the
/// middle of it (`/a,file:///etc/passwd`, `Key=Name,Values@=file://x`,
/// `Key@=fileb://x`). Under `allow_leading_slash` (a remote resource's
/// hierarchical key such as AWS's `/app/dev/db-url` or IAM's `/`), the
/// value itself may start with one `/`, right at its start: never after
/// leading blanks (` /etc/passwd`), never `//` (`//host/x`) or `/\`,
/// and never what follows an `@` in it (`/a@/etc/passwd`, `@/etc/passwd`).
/// Such a value is refused besides a `~` after a `/` (`/a/~root`), and a
/// variable a program expands into a path anywhere in it (`/a/$HOME/x`,
/// `/a/${HOME}`, `/a/${UNSET:-/etc/passwd}`, `/a/%USERPROFILE%\x`), as
/// well as all [`escapes_non_path_value`] refuses (`/a/../etc/passwd`,
/// `/..`). Under the plain reading (both off), exactly
/// [`escapes_non_path_value`]. Like [`escapes_with`], the value is read as
/// written and with its tabs and line breaks dropped, and refused when
/// either names such a path (`@fi\tle:/x`, `/\t/host/x`); a filter or a
/// template over several lines names none either way. Linear in its length.
pub fn escapes_non_path_value_with(val: &str, opts: EscapeOptions, reading: NonPathReading) -> bool {
    non_path_value_escapes(val, opts, reading) || without_tabs_and_breaks(val).is_some_and(|joined| non_path_value_escapes(&joined, opts, reading))
}

/// [`escapes_non_path_value_with`] on one spelling of a value.
fn non_path_value_escapes(val: &str, opts: EscapeOptions, reading: NonPathReading) -> bool {
    let bytes = val.as_bytes();
    if dot_dot_component(bytes, opts) || host_scheme_path(val, opts) {
        return true;
    }
    if opts.block_coder_paths && single_colon_scheme_escape(val, opts) {
        return true;
    }
    // A paramfile anywhere in a relaxed value: a shorthand `key@=file://x`
    // starts no part with `file:`.
    if reading.is_relaxed() {
        let lower = val.to_ascii_lowercase();
        if lower.contains("file:/") || lower.contains("fileb:/") {
            return true;
        }
    }
    let defaulted = defaulted_expansions(val);
    // A remote key's one leading `/`, on the value itself alone.
    let rooted_key = reading.allow_leading_slash && bytes.first() == Some(&b'/') && !matches!(bytes.get(1), Some(b'/' | b'\\'));
    if rooted_key {
        // Each `$` or `%` starts a name read once, ended by the next one,
        // so the scan stays linear.
        let anywhere = (1..bytes.len()).any(|at| {
            (bytes[at] == b'~' && bytes[at - 1] == b'/')
                || (matches!(bytes[at], b'$' | b'%') && expands_to_path(&bytes[at..], opts))
                || (bytes[at] == b'$' && defaulted.as_ref().is_some_and(|starts| starts.at(at)))
        });
        if anywhere {
            return true;
        }
    }
    std::iter::once((val, rooted_key)).chain(val.char_indices().filter(|(_, c)| *c == '@').map(|(at, _)| (&val[at + 1..], false))).map(|(part, rooted)| (without_leading_blanks(part), rooted)).any(|(part, rooted)| {
        let bytes = part.as_bytes();
        (!rooted && matches!(bytes.first(), Some(b'/' | b'\\' | b'~')))
            || file_scheme(bytes)
            || dot_dot(bytes, opts)
            || drive_rooted(bytes)
            || (opts.block_drive_relative && drive_relative(bytes))
            || expands_to_path(bytes, opts)
            || defaulted.as_ref().is_some_and(|starts| starts.at(val.len() - part.len()))
    })
}

/// How a proxied call reads an active `runtime.non_path_flags` flag: the
/// rules naming it merged ([`proxied_escaping_word`]); the default is the
/// plain reading ([`escapes_non_path_value`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NonPathReading {
    /// [`NonPathFlagRule::allow_leading_slash`].
    pub allow_leading_slash: bool,
    /// [`NonPathFlagRule::multiple`].
    pub multiple: bool,
}

impl NonPathReading {
    /// Whether either relaxation is on: a value read so is refused for a
    /// `file:/` or `fileb:/` anywhere in it ([`escapes_non_path_value_with`]).
    pub fn is_relaxed(self) -> bool {
        self.allow_leading_slash || self.multiple
    }
}

/// The first of a proxied caller's words that names a path out of its
/// run's own folder, the values of its manifest's `non_path_flags` read
/// by [`escapes_non_path_value_with`] and every other word by
/// [`escapes_with`]; the hub's check before it sends a call and the node's
/// again. A rule is read only when its flag is one ([`non_path_flag_ok`])
/// and, scoped to a subcommand, only when the caller's words start with
/// exactly its words, no flag before them (`pr list`, never `-R x pr list`
/// or `pr create`); a rule that allows a leading `/` or takes several
/// values is read only so scoped, never everywhere. Rules naming the same
/// flag are merged. Its value is the next word (`--jq .x`; one starting
/// with `-` is held to the full check, so `-X --jq --input=/etc/passwd` is
/// still refused, and it is consumed either way), or attached (`--jq=.x`,
/// `-q.x`, `-q=.x`; never a cluster's `-Fq=.x`). An attached short value
/// is also read past a leading `=` or `:` (`-q=/etc/passwd`, `-q:/x`: a
/// parser that drops it reads the path), leading blanks before it passed
/// over. A flag that takes several values
/// (`multiple`) takes every next word up to the first one starting with
/// `-` (`--region`, `--cli-input-json`, `--`), which is then read as any
/// word is; attached (`--names=/a`), it takes that one value alone, the
/// next word read as any word is. From a standalone `--` anywhere on, a
/// non-path flag's value place included (`--jq -- -qx=/etc/passwd`: `gh`
/// reads `--` as the end of its flags, not as `--jq`'s value), every word
/// is held to the full check. With no rule, exactly [`escapes_with`] on
/// every word. [`proxied_escaping_word_with`] with no positional rule.
pub fn proxied_escaping_word<'a>(argv: &'a [String], opts: EscapeOptions, non_path_flags: &[NonPathFlagRule]) -> Option<&'a String> {
    proxied_escaping_word_with(argv, opts, non_path_flags, &[])
}

/// The `runtime.non_path_positionals` rules that hold for a call, merged.
struct PositionalReading<'r> {
    /// Where its positional words may start: past the longest subcommand.
    start: usize,
    reading: NonPathReading,
    value_flags: Vec<&'r str>,
}

impl<'r> PositionalReading<'r> {
    /// The rules whose subcommand starts `argv`; `None` with none. A rule
    /// with an empty or malformed subcommand is never read, nor a malformed
    /// value flag: a wire spec no manifest check read.
    fn of(argv: &[String], rules: &'r [NonPathPositionalRule]) -> Option<Self> {
        let word_ok = |word: &String| !word.is_empty() && !word.starts_with('-') && !word.chars().any(char::is_whitespace);
        let mut merged: Option<Self> = None;
        for rule in rules.iter().filter(|rule| !rule.subcommand.is_empty() && rule.subcommand.iter().all(word_ok) && argv.starts_with(&rule.subcommand)) {
            // `multiple` keeps the reading relaxed with no leading `/`
            // allowed, so a `file:/` anywhere in a word is still refused.
            let merged = merged.get_or_insert_with(|| Self { start: 0, reading: NonPathReading { allow_leading_slash: false, multiple: true }, value_flags: Vec::new() });
            merged.start = merged.start.max(rule.subcommand.len());
            merged.reading.allow_leading_slash |= rule.allow_leading_slash;
            merged.value_flags.extend(rule.value_flags.iter().map(String::as_str).filter(|flag| non_path_flag_ok(flag)));
        }
        merged
    }

    /// Whether `word` is a flag with its value attached, so it takes no
    /// other word: any long one with an `=` (`--limit=30`), or a short value
    /// flag (`-L30`), never a cluster only holding it (`-wL`).
    fn attached(&self, word: &str) -> bool {
        match word.strip_prefix("--") {
            Some(rest) => rest.find('=').is_some_and(|at| at > 0),
            None => self.value_flags.iter().any(|flag| flag.len() == 2 && word.len() > 2 && word.starts_with(flag)),
        }
    }
}

/// [`proxied_escaping_word`], a subcommand's positional words read by
/// [`escapes_non_path_value_with`] too where one of the manifest's
/// `non_path_positionals` names it (`gh search code /tx/info`). A rule is
/// read only when the caller's words start with exactly its subcommand, no
/// flag before it; rules that hold are merged. A word is positional only
/// while every flag before it is accounted for:
/// - A `non_path_flags` flag, read as [`proxied_escaping_word`] reads it.
/// - One of the rule's `value_flags`: the next word is its value, or it is
///   attached. Its value is never relaxed (`--owner /etc/passwd`).
/// - A long flag with an attached value (`--name=x`), which takes no other.
///
/// After any other flag (`--web`, `-w`, `-wL`), or a flag's separate value
/// that itself starts with `-` (`--template --input /etc/passwd`: a program
/// that reads `--template` as a switch reads the path as `--input`'s value),
/// every later word is held to the full check. The subcommand's own words
/// always are. After a standalone `--`, a word is positional unless it
/// starts with `-` or the full check already holds; a `--` in a flag's
/// value place puts every word after it under that check.
pub fn proxied_escaping_word_with<'a>(argv: &'a [String], opts: EscapeOptions, non_path_flags: &[NonPathFlagRule], non_path_positionals: &[NonPathPositionalRule]) -> Option<&'a String> {
    let mut active: Vec<(&str, NonPathReading)> = Vec::new();
    for rule in non_path_flags.iter().filter(|rule| {
        non_path_flag_ok(&rule.flag)
            && match &rule.subcommand {
                // Never everywhere: a wire spec no manifest check read.
                None => !(rule.allow_leading_slash || rule.multiple),
                Some(sub) => !sub.is_empty() && argv.starts_with(sub),
            }
    }) {
        match active.iter_mut().find(|(flag, _)| *flag == rule.flag) {
            Some((_, reading)) => {
                reading.allow_leading_slash |= rule.allow_leading_slash;
                reading.multiple |= rule.multiple;
            }
            None => active.push((rule.flag.as_str(), NonPathReading { allow_leading_slash: rule.allow_leading_slash, multiple: rule.multiple })),
        }
    }
    let positionals = PositionalReading::of(argv, non_path_positionals);
    if active.is_empty() && positionals.is_none() {
        return argv.iter().find(|word| escapes_with(word, opts));
    }
    // Sticky: a flag that may or may not take the next word was passed, so
    // which later words are positional is not known.
    let mut unknown_flag = false;
    let reading_of = |name: &str| active.iter().find(|(flag, _)| *flag == name).map(|(_, reading)| *reading);
    let mut i = 0;
    while i < argv.len() {
        let word = &argv[i];
        if positionals.as_ref().is_some_and(|positionals| i < positionals.start) {
            if escapes_with(word, opts) {
                return Some(word);
            }
            i += 1;
            continue;
        }
        let positional = positionals.as_ref().filter(|_| !unknown_flag).map(|positionals| positionals.reading);
        let positional_escapes = |word: &str| match positional {
            Some(reading) if !word.starts_with('-') => escapes_non_path_value_with(word, opts, reading),
            _ => escapes_with(word, opts),
        };
        if word == "--" {
            return argv[i..].iter().find(|word| positional_escapes(word));
        }
        let reading = reading_of(word);
        if let Some(reading) = reading.filter(|reading| reading.multiple) {
            let mut j = i + 1;
            while let Some(value) = argv.get(j).filter(|value| !value.starts_with('-')) {
                if escapes_non_path_value_with(value, opts, reading) {
                    return Some(value);
                }
                j += 1;
            }
            i = j;
            continue;
        }
        if let Some((value, reading)) = argv.get(i + 1).zip(reading) {
            if value == "--" {
                return argv[i + 2..].iter().find(|word| escapes_with(word, opts));
            }
            let escapes = if value.starts_with('-') { escapes_with(value, opts) } else { escapes_non_path_value_with(value, opts, reading) };
            if escapes {
                return Some(value);
            }
            unknown_flag |= value.starts_with('-');
            i += 2;
            continue;
        }
        if positionals.as_ref().is_some_and(|positionals| positionals.value_flags.contains(&word.as_str())) {
            if escapes_with(word, opts) {
                return Some(word);
            }
            if let Some(value) = argv.get(i + 1) {
                if value == "--" {
                    return argv[i + 2..].iter().find(|word| escapes_with(word, opts));
                }
                if escapes_with(value, opts) {
                    return Some(value);
                }
                unknown_flag |= value.starts_with('-');
            }
            i += 2;
            continue;
        }
        let long = match word.split_once('=') {
            Some((name, value)) if name.starts_with("--") => reading_of(name).map(|reading| (value, reading)),
            _ => None,
        };
        let short = active.iter().filter(|(flag, _)| flag.len() == 2).find_map(|(flag, reading)| word.strip_prefix(*flag).map(|value| (value, *reading))).filter(|(value, _)| !value.is_empty());
        let escapes = match (long, short) {
            (Some((value, reading)), _) => escapes_non_path_value_with(value, opts, reading),
            (None, Some((value, reading))) => {
                escapes_non_path_value_with(value, opts, reading) || without_leading_blanks(value).strip_prefix(['=', ':']).is_some_and(|rest| escapes_non_path_value_with(rest, opts, reading))
            }
            (None, None) => {
                if word.starts_with('-') && word != "-" {
                    unknown_flag |= !positionals.as_ref().is_some_and(|positionals| positionals.attached(word));
                }
                positional_escapes(word)
            }
        };
        if escapes {
            return Some(word);
        }
        i += 1;
    }
    None
}

/// Where in a word a `${...:-default}` starts whose name is anything at
/// all: `shellexpand` (Himalaya's paths) reads no name's shape, and fills
/// `${a.b:-/etc/passwd}`, `${ x:-/x}` or `${é:-/x}` with its default when
/// unset. Worked out once per word, only for one holding both `${` and
/// `:-`: for every place, the first `}` and the first `:-` at or after it,
/// read right to left in one pass, so each part asks in O(1).
struct DefaultedExpansions {
    starts_brace: Vec<bool>,
    next_close: Vec<Option<usize>>,
    next_colon_dash: Vec<Option<usize>>,
}

impl DefaultedExpansions {
    /// Whether the part starting at `at` is `${`, a name of at least one
    /// byte, then `:-` before the first `}` after it.
    fn at(&self, at: usize) -> bool {
        at + 3 < self.starts_brace.len()
            && self.starts_brace[at]
            && matches!((self.next_colon_dash[at + 3], self.next_close[at + 2]), (Some(dash), Some(close)) if dash < close)
    }
}

fn defaulted_expansions(arg: &str) -> Option<DefaultedExpansions> {
    if !(arg.contains("${") && arg.contains(":-")) {
        return None;
    }
    let bytes = arg.as_bytes();
    let n = bytes.len();
    let mut next_close = vec![None; n + 1];
    let mut next_colon_dash = vec![None; n + 1];
    for i in (0..n).rev() {
        next_close[i] = if bytes[i] == b'}' { Some(i) } else { next_close[i + 1] };
        next_colon_dash[i] = if bytes[i] == b':' && bytes.get(i + 1) == Some(&b'-') { Some(i) } else { next_colon_dash[i + 1] };
    }
    let starts_brace = (0..n).map(|i| bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'{')).collect();
    Some(DefaultedExpansions { starts_brace, next_close, next_colon_dash })

}

/// Whether `bytes` start with `..` naming the parent: alone, before a
/// separator or a `:` (`..:x`), or before a variable a program expands
/// into a path (`..$HOME/x`, `..${HOME}`, `..%USERPROFILE%\x`). Never
/// `...`, `..x` or `a..b`.
fn dot_dot(bytes: &[u8], opts: EscapeOptions) -> bool {
    bytes.starts_with(b"..") && (matches!(bytes.get(2), None | Some(b'/' | b'\\' | b':')) || expands_to_path(&bytes[2..], opts))
}

/// Whether `bytes`, just past a scheme's or a coder's `:` (or a `concat:`
/// list's `|`), start with a path on the host: `/` (`//etc/passwd` too),
/// `\`, `~`, `..` ([`dot_dot`]), a rooted drive (`C:\`; never a
/// drive-relative one, so `tag:a:b` and `-c:a:0` pass), `file:`/`fileb:`,
/// or a variable a program expands into a path.
fn host_path_target(rest: &[u8], opts: EscapeOptions) -> bool {
    matches!(rest.first(), Some(b'/' | b'\\' | b'~')) || dot_dot(rest, opts) || drive_rooted(rest) || file_scheme(rest) || expands_to_path(rest, opts)
}

/// Whether a word holds a single-colon scheme or coder whose target is a
/// host path ([`host_path_target`]): FFmpeg's and ImageMagick's
/// `text:/etc/passwd`, `text://etc/passwd`, `8BIM:/etc/passwd`,
/// `concat:/a|/b`, `subfile,,start,0,end,100,:/etc/passwd`, nested
/// `ephemeral:text:/etc/passwd`, `--in=text:/etc/passwd`,
/// `-otext:/etc/passwd`, `{"k":"text:/etc/passwd"}`, and every `|` item of
/// a `concat:` list to the end of the word
/// (`concat:local.mp4|/etc/passwd`, `concat:data:,'|/etc/passwd`); and,
/// whatever precedes it, any `:` or quote before a host path
/// (`subfile,|start|0||:/x`, `movie=cache\:/x`, `movie=filename='/x'`,
/// `subtitles='/x'`, `--/a:/b`). A quoted path is read past the blanks it
/// starts with ([`without_leading_blanks`]: `USING ' /x.csv'`, `'\x01/x'`),
/// since a URL parser drops them; what follows a closing quote is held to
/// the same (`'a' / 'b'` is refused, as `'a'/'b'` is: which quote closes is
/// the program's grammar to say). Never past those after a `:`, which a URL
/// parser keeps, so `note: /x` passes. A
/// scheme is a letter or digit then letters, digits, `+`, `.`, `_`, `,` or
/// `-`, starting the word, after one `-`, or after whitespace, a control
/// character, `=`, `@`, a quote, `{`, `[`, `(`, `|`, `;` or another scheme's `:`; a `/` or `\`
/// before the `:` makes it no scheme (`docker.io/org/img:tag`), though
/// its target is still read. So `12:30:00`, `chr1:100-200`,
/// `nginx:1.27`, `[0:v][1:v]overlay=10:10` and `xc:#ff0000` pass. One
/// pass, no allocation.
fn single_colon_scheme_escape(text: &str, opts: EscapeOptions) -> bool {
    let bytes = text.as_bytes();
    #[derive(Clone, Copy)]
    enum Prefix {
        Boundary,
        SingleDash,
        Valid(usize),
        Invalid,
    }
    let mut state = Prefix::Boundary;
    let mut in_concat = false;
    for (at, &byte) in bytes.iter().enumerate() {
        state = match (state, byte) {
            _ if byte.is_ascii_whitespace() || byte.is_ascii_control() => Prefix::Boundary,
            // A quoted value (a filter's `filename='/etc/passwd'`) is read
            // as one after `:` is, past the blanks it starts with.
            (_, b'"' | b'\'') => {
                if host_path_target(without_leading_blanks(&text[at + 1..]).as_bytes(), opts) {
                    return true;
                }
                Prefix::Boundary
            }
            (_, b'|') => {
                if in_concat && host_path_target(&bytes[at + 1..], opts) {
                    return true;
                }
                Prefix::Boundary
            }
            (_, b'=' | b'@' | b'{' | b'[' | b'(' | b';') => Prefix::Boundary,
            (Prefix::Boundary, b'-') => Prefix::SingleDash,
            (Prefix::SingleDash, b'-') => Prefix::Invalid,
            (Prefix::Valid(start), b':') => {
                if host_path_target(&bytes[at + 1..], opts) {
                    return true;
                }
                let name = &bytes[start..at];
                if name.len() >= 6 && name[name.len() - 6..].eq_ignore_ascii_case(b"concat") {
                    in_concat = true;
                }
                Prefix::Boundary
            }
            // Any other `:` (an option list's `subfile,|start|…||:/x`, an
            // escaped `cache\:/x`) is held to the same targets, never a
            // scheme's start.
            (_, b':') => {
                if host_path_target(&bytes[at + 1..], opts) {
                    return true;
                }
                Prefix::Invalid
            }
            (Prefix::Boundary | Prefix::SingleDash, first) if first.is_ascii_alphanumeric() => Prefix::Valid(at),
            (Prefix::Valid(start), next) if next.is_ascii_alphanumeric() || matches!(next, b'+' | b'.' | b'_' | b',' | b'-') => Prefix::Valid(start),
            _ => Prefix::Invalid,
        };
    }
    false
}

/// Whether `bytes` start with `file:` or `fileb:`, any ASCII case.
fn file_scheme(bytes: &[u8]) -> bool {
    (bytes.len() >= 5 && bytes[..5].eq_ignore_ascii_case(b"file:")) || (bytes.len() >= 6 && bytes[..6].eq_ignore_ascii_case(b"fileb:"))
}

/// Whether `bytes` start with a rooted drive (`C:\`, `C:/`).
fn drive_rooted(bytes: &[u8]) -> bool {
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/')
}

/// Whether `bytes` start with a drive, rooted or not: `C:`, `C:x`,
/// `c:Windows\win.ini` (Windows reads `C:x` from that drive's current
/// folder). Never `a::b`.
fn drive_relative(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes.get(2) != Some(&b':')
}

/// Whether `bytes` start with a variable a program expands into a path:
/// `${NAME}` whatever follows it (`${TMPDIR}x`: macOS's `$TMPDIR` ends in
/// `/`), a braced expansion with a modifier whose word may be one
/// (`${HOME:-/etc/x}`, `${UNSET:-/etc/passwd}`, `${HOME-~/x}`, `${1:=/x}`,
/// `${X:+/x}`, `${X?/x}`) or that trims or substitutes its value
/// (`${HOME%/*}`, `${HOME#*/}`, `${HOME/a/b}`), `$NAME/`, `$NAME\`, or,
/// when `block_bare_env_vars`, any `$NAME` (`$HOME`, `$HOME.bak`);
/// `%NAME%` before `/` or `\` (`%USERPROFILE%\x`), and, where the host is
/// Windows (`block_drive_relative`), `%NAME%` alone or before another `%`
/// (`%USERPROFILE%`, `%HOMEDRIVE%%HOMEPATH%`). Never `$50`, `^foo$`, `{"$gt": 5}`,
/// `${var.x}`, `${{ secrets.X }}`, `%C3%A9`, `%Y/%m/%d` or `100%`, nor
/// `$id` unless bare variables are blocked: a name starts with a letter or
/// `_` (a positional parameter's digits count only before a modifier).
/// Reads the name once, no further.
fn expands_to_path(bytes: &[u8], opts: EscapeOptions) -> bool {
    let name = |from: usize| -> Option<usize> {
        let first = *bytes.get(from)?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        Some(from + 1 + bytes[from + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count())
    };
    let separator = |at: usize| matches!(bytes.get(at), Some(b'/' | b'\\'));
    match bytes {
        [b'$', b'{', ..] => {
            let modifier = |at: usize| matches!(bytes.get(at), Some(b':' | b'-' | b'=' | b'+' | b'?' | b'%' | b'#' | b'/'));
            match name(2) {
                Some(end) => bytes.get(end) == Some(&b'}') || modifier(end),
                // `${1:-/etc/x}`: a positional parameter's digits, read once
                // (a `$` that starts another part ends them).
                None => {
                    let digits = bytes[2..].iter().take_while(|b| b.is_ascii_digit()).count();
                    digits > 0 && modifier(2 + digits)
                }
            }
        }
        [b'$', ..] => name(1).is_some_and(|end| opts.block_bare_env_vars || separator(end)),
        // `%NAME%` before a separator is refused everywhere; alone or
        // chained (`%HOMEDRIVE%%HOMEPATH%`) only where `cmd.exe` expands it,
        // a Windows host's (`block_drive_relative`): on macOS and Linux
        // `%foo%` is a literal word.
        [b'%', ..] => name(1).is_some_and(|end| {
            bytes.get(end) == Some(&b'%')
                && match bytes.get(end + 1) {
                    Some(b'/' | b'\\') => true,
                    None | Some(b'%') => opts.block_drive_relative,
                    _ => false,
                }
        }),
        _ => false,
    }
}

/// What a caller elsewhere is told when its `word` names a path outside its
/// run's own folder ([`escapes`]), by the hub before it sends the call and
/// by the node again. A single-dash word is read as a cluster whose
/// attached value may start after any letter, so `-Rowner/repo` is refused
/// though `owner/repo` is no path: it is told the way through (SeqKit
/// Review 2 N1). Plain paths (`../secret`, `--out=/etc/x`) get no such hint.
/// A word over several lines is told it is read joined too, so text such as
/// `Logfile:` with `/var/log/syslog` on the next line (`file:/var`) has its
/// way through: a space after the `:`.
pub fn escape_reason(word: &str) -> String {
    let mut reason = format!("`{word}` names a path outside this run's own folder: a call from another machine or a sandbox never reaches the host's files");
    if word.starts_with('-') && !word.starts_with("--") {
        reason.push_str(". If it is a flag with its value attached, pass a flag's value as its own word (`-R owner/repo`)");
    }
    if word.contains(tab_or_break) {
        reason.push_str(". It holds a tab or a line break, and is also read with those dropped: a line ending in `file:` before one starting with `/` reads as `file:/`. A space after the `:` keeps them apart");
    }
    reason
}

/// The first of `empty_vars` (the variables a run sets to `""`: a
/// manifest's `*PAGER=` opt-out, an empty profile value or kept secret) one
/// of a proxied caller's words names anywhere in it, and that word: for a
/// program that expands its arguments (`runtime.block_bare_env_vars`),
/// where an empty variable vanishes mid-word and `.$FOO_PAGER./etc/passwd`
/// becomes `../etc/passwd` past every path check ([`escapes_with`] reads
/// the word as written). A name is read in full, any ASCII case, as `$NAME`
/// (`x$FOO_PAGER`, `$$FOO_PAGER`), `${NAME` whatever follows it
/// (`${FOO_PAGER}`, `${FOO_PAGER:-}`, `${FOO_PAGER#a}`) or `%NAME%`
/// (`a%X%FOO_PAGER%b`), so `$FOO_PAGER_EXTRA`, `${{ FOO_PAGER }}`,
/// `%FOO_PAGER`, `%C3%A9`, `%Y/%m/%d`, `100%` and `$50` never match. Every
/// caller word is read, after `--` and a `non_path_flags` value included;
/// the manifest's own `runtime.args` and the profile's flag never are. With
/// no empty variable, nothing is read. Linear in each word's length; the
/// name first given wins for names that differ only in case. One rule for
/// the hub and the node.
pub fn proxied_empty_env_ref<'w, 'e>(argv: &'w [String], empty_vars: impl IntoIterator<Item = &'e str>) -> Option<(&'e str, &'w String)> {
    let mut names: BTreeMap<String, &'e str> = BTreeMap::new();
    for var in empty_vars {
        if !var.is_empty() {
            names.entry(var.to_ascii_lowercase()).or_insert(var);
        }
    }
    if names.is_empty() {
        return None;
    }
    let mut lowered = String::new();
    argv.iter().find_map(|word| empty_env_ref_in(word.as_bytes(), &names, &mut lowered).map(|var| (var, word)))
}

/// The variable of `names` (keyed lowercase) `word` names as `$NAME`,
/// `${NAME` or `%NAME%` ([`proxied_empty_env_ref`]), read once.
fn empty_env_ref_in<'e>(word: &[u8], names: &BTreeMap<String, &'e str>, lowered: &mut String) -> Option<&'e str> {
    if !word.iter().any(|b| matches!(*b, b'$' | b'%')) {
        return None;
    }
    // The end of the maximal name starting at `from`, if one does.
    let name_end = |from: usize| -> Option<usize> {
        let first = *word.get(from)?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        Some(from + 1 + word[from + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count())
    };
    let mut known = |name: &[u8]| -> Option<&'e str> {
        lowered.clear();
        lowered.extend(name.iter().map(|b| char::from(b.to_ascii_lowercase())));
        names.get(lowered.as_str()).copied()
    };
    let mut i = 0;
    while i < word.len() {
        match word[i] {
            b'$' => {
                let from = if word.get(i + 1) == Some(&b'{') { i + 2 } else { i + 1 };
                match name_end(from) {
                    Some(end) => {
                        if let Some(var) = known(&word[from..end]) {
                            return Some(var);
                        }
                        i = end;
                    }
                    None => i += 1,
                }
            }
            b'%' => match name_end(i + 1) {
                Some(end) if word.get(end) == Some(&b'%') => {
                    if let Some(var) = known(&word[i + 1..end]) {
                        return Some(var);
                    }
                    // Its closing `%` may open the next (`%X%FOO_PAGER%`).
                    i = end;
                }
                _ => i += 1,
            },
            _ => i += 1,
        }
    }
    None
}

/// What a proxied caller is told when one of its words names a variable
/// the run sets empty ([`proxied_empty_env_ref`]). The word itself is never
/// echoed: it may hold what the program would expand.
pub fn empty_env_ref_reason(var: &str) -> String {
    format!("an argument references `{var}`, which is set empty on this run: a proxied call to an environment-expanding program may not expand an empty variable")
}

/// The variables `run` sets to `""` as far as the hub knows before it
/// sends the run, in the node's own order of precedence (`Runner::prepare`):
/// an empty `env_defaults` entry no profile value, telemetry switch
/// ([`TELEMETRY_BASELINE`]), profile folder or file, or secret sets over,
/// and an empty `profile_env` entry no telemetry switch, profile folder or
/// file, or secret sets over. A kept secret's value is the node's alone:
/// the node reads its own run's environment again
/// ([`proxied_empty_env_ref`]).
pub fn spec_empty_env_vars(run: &IntegrationRunSpec) -> Vec<&str> {
    let baseline = |name: &str| TELEMETRY_BASELINE.iter().any(|(forced, _)| *forced == name);
    let over_profile_env = |name: &str| baseline(name) || run.profile_dirs.contains_key(name) || run.profile_files.contains_key(name) || run.secret_envs.iter().any(|secret| secret == name);
    let defaults = run.env_defaults.iter().filter(|(name, value)| value.is_empty() && !run.profile_env.contains_key(*name) && !over_profile_env(name));
    let profile = run.profile_env.iter().filter(|(name, value)| value.is_empty() && !over_profile_env(name));
    defaults.chain(profile).map(|(name, _)| name.as_str()).collect()
}

/// What `{cursor}` stands for in a trigger's `command_args`.
pub const CURSOR_PLACEHOLDER: &str = "{cursor}";

/// The order a `poll` trigger's page lists its events in. Left out:
/// oldest first, as a cursor poll reads by default. `newest_first` (an
/// API that pages newest first, such as `/v1/events` with
/// `ending_before`) has the node turn each page around, so its events are
/// passed on oldest first and its cursor moves to the newest in one poll.
/// A stream is always read in the order it prints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerOrder {
    #[default]
    OldestFirst,
    NewestFirst,
}

impl TriggerOrder {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OldestFirst => "oldest_first",
            Self::NewestFirst => "newest_first",
        }
    }

    /// The default, left out of what is written (`skip_serializing_if`).
    pub fn is_oldest_first(&self) -> bool {
        *self == Self::OldestFirst
    }
}

/// The longest a `poll` trigger's `items_path` may be, in bytes.
pub const TRIGGER_ITEMS_PATH_MAX: usize = 256;

/// Whether a `poll` trigger's `items_path` (where its events are in the
/// JSON object it prints: `data`, `result.items`) is one it may read:
/// dotted parts, each ASCII letters, digits, `_` or `-` (an array's index
/// is digits), at most [`crate::TRIGGER_PATH_DEPTH_MAX`] parts and
/// [`TRIGGER_ITEMS_PATH_MAX`] bytes.
pub fn trigger_items_path_ok(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= TRIGGER_ITEMS_PATH_MAX
        && path.split('.').count() <= crate::TRIGGER_PATH_DEPTH_MAX
        && path.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
}

/// The longest a poll's `empty_exit.stderr_contains` may be, in bytes.
pub const TRIGGER_EMPTY_EXIT_SAYS_MAX: usize = 128;

/// A poll's quiet ending (`empty_exit`): a program that ends a poll which
/// found nothing with a code other than 0 (jira-cli's `issue list` exits 1
/// saying `No result found`) is read as an empty page when it exits with
/// `code`, prints nothing but white space on stdout and its stderr holds
/// `stderr_contains`. Any other ending is a failure as before, so a sign-in
/// or network error is never read as quiet. Read leniently on the wire (a
/// key a later hub adds is passed over, never the whole frame refused);
/// the manifest's own reading is strict (`pill_plugin`'s `TriggerSpec`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerEmptyExit {
    /// The code it exits with: 1 to 255.
    pub code: i32,
    /// Words its stderr holds when it found nothing: at most
    /// [`TRIGGER_EMPTY_EXIT_SAYS_MAX`] bytes, not blank, one line.
    pub stderr_contains: String,
}

impl TriggerEmptyExit {
    /// Whether it may be read: a code of 1 to 255 and words that are not
    /// blank, at most [`TRIGGER_EMPTY_EXIT_SAYS_MAX`] bytes, with no control
    /// character.
    pub fn is_ok(&self) -> bool {
        (1..=255).contains(&self.code) && !self.stderr_contains.trim().is_empty() && self.stderr_contains.len() <= TRIGGER_EMPTY_EXIT_SAYS_MAX && !self.stderr_contains.chars().any(char::is_control)
    }

    /// Whether a poll's ending is this quiet one: one it may read, its
    /// code, no page on stdout and its words on stderr.
    pub fn matches(&self, exit_code: Option<i32>, stdout: &str, stderr: &str) -> bool {
        self.is_ok() && exit_code == Some(self.code) && stdout.trim().is_empty() && stderr.contains(&self.stderr_contains)
    }
}

/// A trigger's `command_args` with `{cursor}` replaced by `cursor`, which
/// may not start with `-` (it would read as a flag) nor hold a line break
/// or NUL. With no cursor yet (a trigger's first poll), every word that
/// holds `{cursor}` goes: a flag that holds it (`--after={cursor}`) whole,
/// any other word with the flag before it that takes it as its value
/// (`--since {cursor}`, `--created >{cursor}`, `--raw-field
/// created_after={cursor}`). So a first poll never passes a flag an empty
/// or broken value, nor lets a flag swallow the word after it.
pub fn substitute_cursor(args: &[String], cursor: &str) -> Result<Vec<String>, String> {
    substitute_trigger_args(args, cursor, &BTreeMap::new(), &BTreeMap::new())
}

/// What a parameter's place in a trigger's `command_args` starts with:
/// `{param:repo}` is filled with the parameter `repo`.
pub const PARAM_PLACEHOLDER_START: &str = "{param:";
/// The most parameters one trigger declares, and the longest name of one.
pub const TRIGGER_PARAMS_MAX: usize = 16;
pub const TRIGGER_PARAM_NAME_MAX: usize = 64;
/// The longest a parameter's value may be, in bytes: when its manifest
/// says nothing (`max_len`), and whatever it says.
pub const TRIGGER_PARAM_LEN_DEFAULT: usize = 256;
pub const TRIGGER_PARAM_LEN_MAX: usize = 1_024;
/// The longest a parameter's `pattern` may be, in bytes.
pub const TRIGGER_PARAM_PATTERN_MAX: usize = 512;

/// What a trigger's parameter holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerParamKind {
    String,
    /// A whole number, as `i64` writes it (`42`, never `042` or `+42`).
    Integer,
    /// `true` or `false`.
    Boolean,
}

/// One parameter a trigger declares (`params`): what a routine may fill
/// `{param:<name>}` in its `command_args` with. Read leniently on the wire
/// (a key a later hub adds is passed over); the manifest's own reading is
/// strict (`pill_plugin`'s `TriggerSpec`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerParamSpec {
    #[serde(rename = "type")]
    pub kind: TriggerParamKind,
    /// What it is, for whoever fills it. Left out on the wire.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// A string's: a regular expression the whole value matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// A string's: its longest, in bytes ([`TRIGGER_PARAM_LEN_DEFAULT`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_len: Option<usize>,
    /// The flag its word is the value of (`--repo` in `["--repo",
    /// "{param:repo}"]`): left out with it when it is not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<String>,
}

/// Whether a parameter's name is one: a lower-case letter, then lower-case
/// letters, digits and `_`, at most [`TRIGGER_PARAM_NAME_MAX`].
pub fn trigger_param_name_ok(name: &str) -> bool {
    name.len() <= TRIGGER_PARAM_NAME_MAX && name.starts_with(|c: char| c.is_ascii_lowercase()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// A parameter's `pattern` as it is matched: against the whole value,
/// whatever it says of its own ends. Compile the pattern by itself first,
/// so one that closes this group (`a)|(b`) is refused.
pub fn whole_value_pattern(pattern: &str) -> String {
    format!(r"\A(?:{pattern})\z")
}

/// What a parameter's value must be whoever declares it: not empty (one
/// not set is left out), at most [`TRIGGER_PARAM_LEN_MAX`] bytes, on one
/// line with no control character (a tab or a NUL included), and never
/// starting with `-`, where it would read as a flag, but for a whole
/// number.
pub fn trigger_param_text_ok(name: &str, value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(format!("the parameter `{name}` is empty: leave it out instead"));
    }
    if value.len() > TRIGGER_PARAM_LEN_MAX {
        return Err(format!("the parameter `{name}` is at most {TRIGGER_PARAM_LEN_MAX} bytes"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("the parameter `{name}` holds no line break, tab, NUL or other control character"));
    }
    if value.starts_with('-') && !whole_number(value) {
        return Err(format!("the parameter `{name}` starts with `-`, which would read as a flag"));
    }
    Ok(())
}

/// Whether text is a whole number written as `i64` writes it.
fn whole_number(text: &str) -> bool {
    text.parse::<i64>().is_ok_and(|n| n.to_string() == text)
}

impl TriggerParamSpec {
    /// Whether a value may fill it: as [`trigger_param_text_ok`] says, of
    /// its type, within its length, matching its pattern, and naming no
    /// path out of the run's own folder ([`escapes_with`]). A negative
    /// number fills only one that is a `flag`'s value, so no word a caller
    /// wrote is ever read as a flag. `matches` runs a pattern this side
    /// compiles (`pattern`, `value`): this crate holds no engine for one.
    pub fn check(&self, name: &str, value: &str, opts: EscapeOptions, matches: &dyn Fn(&str, &str) -> Result<bool, String>) -> Result<(), String> {
        self.check_for(false, name, value, opts, matches)
    }

    /// [`TriggerParamSpec::check`], for a word of a program's or (`in_json`)
    /// a value in an MCP tool's arguments: no value there is ever read as a
    /// flag, so a whole number may be negative (a Telegram group's id).
    fn check_for(&self, in_json: bool, name: &str, value: &str, opts: EscapeOptions, matches: &dyn Fn(&str, &str) -> Result<bool, String>) -> Result<(), String> {
        trigger_param_text_ok(name, value)?;
        match self.kind {
            TriggerParamKind::Integer if !whole_number(value) => return Err(format!("the parameter `{name}` is a whole number")),
            TriggerParamKind::Boolean if value != "true" && value != "false" => return Err(format!("the parameter `{name}` is `true` or `false`")),
            _ => {}
        }
        if !in_json && value.starts_with('-') && (self.kind != TriggerParamKind::Integer || self.flag.is_none()) {
            return Err(format!("the parameter `{name}` starts with `-`, which would read as a flag"));
        }
        if self.kind == TriggerParamKind::String {
            let most = self.max_len.unwrap_or(TRIGGER_PARAM_LEN_DEFAULT).min(TRIGGER_PARAM_LEN_MAX);
            if value.len() > most {
                return Err(format!("the parameter `{name}` is at most {most} bytes"));
            }
            if let Some(pattern) = &self.pattern {
                if !matches(pattern, value).map_err(|why| format!("the parameter `{name}`'s pattern cannot be read: {why}"))? {
                    return Err(format!("the parameter `{name}` does not match {pattern:?}"));
                }
            }
        }
        if escapes_with(value, opts) {
            return Err(format!("the parameter `{name}` names a path outside the integration's own folder"));
        }
        Ok(())
    }
}

/// A trigger's parameters as a routine fills them, held to what its
/// manifest declares: each one of its own ([`TriggerParamSpec::check`]),
/// and every required one there. The hub checks them as a routine is made
/// and each time it is sent; the node checks them again before every run.
pub fn check_trigger_params(
    specs: &BTreeMap<String, TriggerParamSpec>,
    params: &BTreeMap<String, String>,
    opts: EscapeOptions,
    matches: &dyn Fn(&str, &str) -> Result<bool, String>,
) -> Result<(), String> {
    check_params_for(false, specs, params, opts, matches)
}

/// [`check_trigger_params`] for an `mcp_poll` trigger, whose parameters fill
/// its tool's arguments ([`fill_tool_args`]) and never a program's words.
pub fn check_tool_params(
    specs: &BTreeMap<String, TriggerParamSpec>,
    params: &BTreeMap<String, String>,
    opts: EscapeOptions,
    matches: &dyn Fn(&str, &str) -> Result<bool, String>,
) -> Result<(), String> {
    check_params_for(true, specs, params, opts, matches)
}

fn check_params_for(
    in_json: bool,
    specs: &BTreeMap<String, TriggerParamSpec>,
    params: &BTreeMap<String, String>,
    opts: EscapeOptions,
    matches: &dyn Fn(&str, &str) -> Result<bool, String>,
) -> Result<(), String> {
    for (name, value) in params {
        let spec = specs.get(name).ok_or_else(|| match specs.len() {
            0 => format!("this trigger takes no parameters, and `{name}` is given"),
            _ => format!("this trigger takes no parameter `{name}` (it takes {})", specs.keys().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ")),
        })?;
        spec.check_for(in_json, name, value, opts, matches)?;
    }
    match specs.iter().find(|(name, spec)| spec.required && !params.contains_key(*name)) {
        Some((name, _)) => Err(format!("this trigger needs the parameter `{name}`")),
        None => Ok(()),
    }
}

/// What a parameter's or the cursor's place within a query starts with, where
/// it is put as a double-quoted literal, its `"` and `\` escaped (GraphQL,
/// GROQ and KQL read one as JSON does): `{quoted:site}`, `{quoted:cursor}`.
pub const QUOTED_PLACEHOLDER_START: &str = "{quoted:";
/// The same as a single-quoted literal (SQL, HogQL): a value that holds a
/// `'` or a `\`, which dialects escape apart, is refused.
pub const SQL_PLACEHOLDER_START: &str = "{sql:";
/// What the place of one of a trigger's `json_args` starts with.
pub const JSON_PLACEHOLDER_START: &str = "{json:";
/// What `{quoted:...}` and `{sql:...}` call the cursor: no parameter's name
/// where a trigger uses either.
pub const CURSOR_NAME: &str = "cursor";
/// The most templates one trigger's `json_args` holds.
pub const TRIGGER_JSON_ARGS_MAX: usize = 4;

/// How a value is written where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillAs {
    /// As it is.
    Text,
    /// [`QUOTED_PLACEHOLDER_START`].
    Quoted,
    /// [`SQL_PLACEHOLDER_START`].
    Sql,
}

impl FillAs {
    /// `value` as it is written: never one that could end its literal.
    fn write(self, name: &str, value: &str) -> Result<String, String> {
        match self {
            FillAs::Text => Ok(value.to_owned()),
            FillAs::Quoted => serde_json::to_string(value).map_err(|err| format!("`{name}` cannot be quoted: {err}")),
            FillAs::Sql if value.contains(['\'', '\\']) || value.chars().any(char::is_control) => Err(format!("`{name}` holds a quote or a backslash, and is part of a query that takes neither")),
            FillAs::Sql => Ok(format!("'{value}'")),
        }
    }
}

/// One piece of a trigger's word, or of a text in a tool's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillPiece<'a> {
    Text(&'a str),
    Cursor(FillAs),
    Param(&'a str, FillAs),
    /// One of `json_args`, filled and written as JSON.
    Json(&'a str),
}

/// A word or a text as what fills it, read once, left to right; a place that
/// never closes is an error, and any other `{` is the text it is.
pub fn fill_pieces(text: &str) -> Result<Vec<FillPiece<'_>>, String> {
    let mut pieces = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(open) = text[at..].find('{').map(|found| at + found) {
        let rest = &text[open..];
        let piece = if rest.starts_with(CURSOR_PLACEHOLDER) {
            Some((FillPiece::Cursor(FillAs::Text), CURSOR_PLACEHOLDER.len()))
        } else {
            let start = [PARAM_PLACEHOLDER_START, QUOTED_PLACEHOLDER_START, SQL_PLACEHOLDER_START, JSON_PLACEHOLDER_START].into_iter().find(|start| rest.starts_with(start));
            match start {
                None => None,
                Some(start) => {
                    let end = rest.find('}').ok_or_else(|| format!("{text:?} opens {start} and never closes it"))?;
                    let name = &rest[start.len()..end];
                    let how = match start {
                        QUOTED_PLACEHOLDER_START => FillAs::Quoted,
                        SQL_PLACEHOLDER_START => FillAs::Sql,
                        _ => FillAs::Text,
                    };
                    let piece = match start {
                        JSON_PLACEHOLDER_START => FillPiece::Json(name),
                        _ if how != FillAs::Text && name == CURSOR_NAME => FillPiece::Cursor(how),
                        _ => FillPiece::Param(name, how),
                    };
                    Some((piece, end + 1))
                }
            }
        };
        let Some((piece, len)) = piece else {
            at = open + 1;
            continue;
        };
        if open > from {
            pieces.push(FillPiece::Text(&text[from..open]));
        }
        pieces.push(piece);
        from = open + len;
        at = from;
    }
    if from < text.len() {
        pieces.push(FillPiece::Text(&text[from..]));
    }
    Ok(pieces)
}

/// Whether a text is filled in a way only a node with
/// [`crate::wire::INTEGRATION_TRIGGER_V3_FEATURE`] knows: an older one would
/// pass the place on as text.
pub fn fills_structured(text: &str) -> bool {
    [QUOTED_PLACEHOLDER_START, SQL_PLACEHOLDER_START, JSON_PLACEHOLDER_START].iter().any(|start| text.contains(start))
}

/// Whether a text reads where its trigger stopped, however it is written.
pub fn text_reads_cursor(text: &str) -> bool {
    text.contains(CURSOR_PLACEHOLDER) || fill_pieces(text).is_ok_and(|pieces| pieces.iter().any(|piece| matches!(piece, FillPiece::Cursor(_))))
}

/// Whether anything in a JSON value reads where its trigger stopped.
pub fn json_reads_cursor(value: &serde_json::Value) -> bool {
    any_text(value, &text_reads_cursor)
}

/// The parameters a word of `command_args` names (`{param:<name>}`, or one
/// within a query), in order; one that never closes is an error.
pub fn word_params(word: &str) -> Result<Vec<&str>, String> {
    Ok(fill_pieces(word)?.into_iter().filter_map(|piece| if let FillPiece::Param(name, _) = piece { Some(name) } else { None }).collect())
}

/// A trigger's `command_args` with `{cursor}` ([`substitute_cursor`]) and
/// each `{param:<name>}` filled. Each word is read once, left to right, so
/// a value that itself says `{cursor}` or `{param:x}` stays the text it is.
/// A word whose parameter is not set goes, with the `flag` it declares
/// when that is the word just before it; one that is required, or that no
/// one declared, is an error. The values are the caller's to have checked
/// ([`check_trigger_params`]).
pub fn substitute_trigger_args(args: &[String], cursor: &str, params: &BTreeMap<String, String>, specs: &BTreeMap<String, TriggerParamSpec>) -> Result<Vec<String>, String> {
    fill_trigger_args(args, cursor, params, specs, &BTreeMap::new())
}

/// [`substitute_trigger_args`], for a trigger with `json_args` too: each
/// `{json:<name>}` becomes that template filled value by value
/// ([`fill_tool_args`]'s way) and written as one JSON text, so no value adds
/// a key, closes a string or changes a type.
pub fn fill_trigger_args(
    args: &[String],
    cursor: &str,
    params: &BTreeMap<String, String>,
    specs: &BTreeMap<String, TriggerParamSpec>,
    json_args: &BTreeMap<String, serde_json::Value>,
) -> Result<Vec<String>, String> {
    if cursor.starts_with('-') || cursor.contains(['\n', '\r', '\0']) {
        return Err(format!("cursor {cursor:?} starts with - or holds a line break or NUL"));
    }
    let mut out: Vec<String> = Vec::with_capacity(args.len());
    for arg in args {
        let mut filled = String::with_capacity(arg.len());
        let mut no_cursor = false;
        let mut unset: Option<&TriggerParamSpec> = None;
        for piece in fill_pieces(arg)? {
            match piece {
                FillPiece::Text(text) => filled.push_str(text),
                FillPiece::Cursor(_) if cursor.is_empty() => no_cursor = true,
                FillPiece::Cursor(how) => filled.push_str(&how.write(CURSOR_NAME, cursor)?),
                FillPiece::Param(name, how) => {
                    let spec = specs.get(name).ok_or_else(|| format!("{arg:?} names a parameter the trigger does not declare"))?;
                    match params.get(name) {
                        Some(value) => filled.push_str(&how.write(name, value)?),
                        None if spec.required => return Err(format!("this trigger needs the parameter `{name}`")),
                        None => unset = Some(spec),
                    }
                }
                FillPiece::Json(name) => {
                    let template = json_args.get(name).ok_or_else(|| format!("{arg:?} names JSON the trigger does not declare: `{name}`"))?;
                    let whole = serde_json::Map::from_iter([(name.to_owned(), template.clone())]);
                    let written = fill_tool_args(&whole, cursor, params, specs)?.remove(name).unwrap_or_else(|| serde_json::Value::Object(Default::default()));
                    filled.push_str(&written.to_string());
                }
            }
        }
        if let Some(spec) = unset {
            if spec.flag.is_some() && out.last() == spec.flag.as_ref() {
                out.pop();
            }
        } else if no_cursor {
            if !arg.starts_with('-') && out.last().is_some_and(|flag| flag.starts_with('-') && flag.len() > 1 && !flag.contains('=') && flag != "--") {
                out.pop();
            }
        } else {
            out.push(filled);
        }
    }
    Ok(out)
}

// ----------------------------------------- how a trigger's answer is read

/// The most codes `accepted_exit_codes` names.
pub const TRIGGER_EXIT_CODES_MAX: usize = 8;
/// The most texts `empty_stdout` holds.
pub const TRIGGER_EMPTY_STDOUT_MAX: usize = 4;
/// The most fields `field_allowlist` names.
pub const TRIGGER_ALLOWLIST_MAX: usize = 64;

/// What a trigger's manifest says of how its answer is read and how long
/// what is kept of it stays, past what [`crate::wire::IntegrationTriggerRun`]
/// has always said. A node from before would pass any of it over (and keep
/// what it may not), so a trigger with any goes only to one with
/// [`crate::wire::INTEGRATION_TRIGGER_V3_FEATURE`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerHow {
    /// Codes other than 0 a poll may end with and still have printed its
    /// answer, when what it printed is whole JSON (`bao status` ends with 2
    /// for a sealed vault). Any other ending is a failure as before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepted_exit_codes: Vec<i32>,
    /// What a poll that ended with 0 prints, whole, when it found nothing:
    /// `""` for nothing at all, else its words. Read as an empty list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub empty_stdout: Vec<String>,
    /// `items_path` holds a map rather than a list: each of its values is an
    /// item, given its key under this name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items_key_field: Option<String>,
    /// An answer that leaves the last part of `items_path` out has nothing to
    /// list, where its program or server writes no empty list. A machine that
    /// knows the feature and not this field fails the poll, as without it: it
    /// never takes one for the other.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing_items_empty: bool,
    /// The only fields of an item that are read, kept or passed on
    /// ([`allowed_fields`]): taken before anything else is. Empty: all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field_allowlist: Vec<String>,
    /// A thing no longer listed is no event, and stays known: the list holds
    /// only the newest (`emit_removed: false`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet_removed: bool,
    /// The JSON `{json:<name>}` in `run.argv` stands for.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub json_args: BTreeMap<String, serde_json::Value>,
    /// What the cursor is until there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_start: Option<String>,
    /// The integration's `retention.derived_max_days`: what is kept and was
    /// not read again within them is forgotten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_days: Option<u32>,
    /// The integration's `retention.purge_on_disconnect`: what is kept goes
    /// as its profile is let go ([`IntegrationOp::TriggerStatePurge`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub purge_on_disconnect: bool,
}

impl TriggerHow {
    /// Nothing said: a trigger as it always was.
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// Whether how long what is kept stays is bound.
    pub fn is_bound(&self) -> bool {
        self.keep_days.is_some() || self.purge_on_disconnect
    }

    /// Whether what a poll that ended with 0 printed says it found nothing.
    pub fn says_empty(&self, stdout: &str) -> bool {
        self.empty_stdout.iter().any(|said| said.trim() == stdout.trim())
    }

    /// Whether it may be read, as the hub held its manifest to; a node holds
    /// it again.
    pub fn check(&self) -> Result<(), String> {
        if self.accepted_exit_codes.len() > TRIGGER_EXIT_CODES_MAX || !self.accepted_exit_codes.iter().all(|code| (1..=255).contains(code)) {
            return Err(format!("accepted_exit_codes are at most {TRIGGER_EXIT_CODES_MAX} codes of 1 to 255"));
        }
        let line = |text: &String| text.len() <= TRIGGER_TEXT_MATCH_LEN_MAX && !text.chars().any(char::is_control) && (text.is_empty() || !text.trim().is_empty());
        if self.empty_stdout.len() > TRIGGER_EMPTY_STDOUT_MAX || !self.empty_stdout.iter().all(line) {
            return Err(format!("empty_stdout is at most {TRIGGER_EMPTY_STDOUT_MAX} texts of one line, at most {TRIGGER_TEXT_MATCH_LEN_MAX} bytes each (\"\" for nothing at all)"));
        }
        if self.items_key_field.as_deref().is_some_and(|name| name.contains('.') || !trigger_items_path_ok(name)) {
            return Err("items_key_field is one name of letters, digits, `_` and `-`".into());
        }
        if self.field_allowlist.len() > TRIGGER_ALLOWLIST_MAX || !self.field_allowlist.iter().all(|field| trigger_items_path_ok(field)) {
            return Err(format!("field_allowlist is at most {TRIGGER_ALLOWLIST_MAX} dotted paths of letters, digits, `_` and `-`"));
        }
        if self.json_args.len() > TRIGGER_JSON_ARGS_MAX || !self.json_args.iter().all(|(name, template)| trigger_param_name_ok(name) && (template.is_object() || template.is_array())) {
            return Err(format!("json_args are at most {TRIGGER_JSON_ARGS_MAX} JSON objects or arrays, each under a name of lower-case letters, digits and `_`"));
        }
        for template in self.json_args.values() {
            json_params(template, self.cursor_start.is_some())?;
        }
        if self.cursor_start.as_deref().is_some_and(|start| start.is_empty() || start.len() > crate::TRIGGER_KEY_MAX || start.starts_with('-') || start.chars().any(char::is_control)) {
            return Err("cursor_start is one line, not empty, and starts with no `-`".into());
        }
        Ok(())
    }
}

/// `item` with only what `allowed` names (dotted paths, through each item of
/// a list on the way) and nothing else of it: a field named is kept whole,
/// one that is not there is left out.
pub fn allowed_fields(item: &serde_json::Value, allowed: &[String]) -> serde_json::Value {
    fn pick(value: &serde_json::Value, paths: &[&[&str]]) -> Option<serde_json::Value> {
        if paths.iter().any(|path| path.is_empty()) {
            return Some(value.clone());
        }
        match value {
            serde_json::Value::Object(map) => Some(serde_json::Value::Object(
                map.iter()
                    .filter_map(|(key, item)| {
                        let within: Vec<&[&str]> = paths.iter().filter(|path| path[0] == key).map(|path| &path[1..]).collect();
                        if within.is_empty() { None } else { pick(item, &within).map(|item| (key.clone(), item)) }
                    })
                    .collect(),
            )),
            serde_json::Value::Array(items) => Some(items.iter().filter_map(|item| pick(item, paths)).collect()),
            serde_json::Value::Null => Some(serde_json::Value::Null),
            // Deeper was named, and nothing is there.
            _ => None,
        }
    }
    let paths: Vec<Vec<&str>> = allowed.iter().map(|path| path.split('.').collect()).collect();
    let paths: Vec<&[&str]> = paths.iter().map(Vec::as_slice).collect();
    pick(item, &paths).unwrap_or_default()
}

/// Whether `path` is still read once only `allowed` is ([`allowed_fields`]):
/// one of them, or within one.
pub fn field_allowed(allowed: &[String], path: &str) -> bool {
    allowed.is_empty() || allowed.iter().any(|one| path == one || path.strip_prefix(one.as_str()).is_some_and(|rest| rest.starts_with('.')))
}

// ---------------------------------------------------- an MCP tool, polled

/// The deepest an `mcp_poll` trigger's `tool_args` nest.
pub const TOOL_ARGS_DEPTH_MAX: usize = 8;
/// The most an `mcp_poll` trigger's `tool_args` are once filled, as JSON, in
/// bytes; as its manifest writes them, [`MCP_TOOL_ARGUMENTS_MOST`].
pub const TOOL_ARGS_FILLED_MOST: usize = 16 * 1024;
/// The most texts `empty_text_match` or `error_text_match` holds, and the
/// longest each, in bytes.
pub const TRIGGER_TEXT_MATCHES_MAX: usize = 8;
pub const TRIGGER_TEXT_MATCH_LEN_MAX: usize = 128;

/// What an `mcp_poll` trigger calls and how its answer reads, as its
/// manifest says it: one tool of the integration's own MCP server that only
/// reads. Nothing in it is secret.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpPollRun {
    /// The tool, by the exact name its server lists.
    pub tool_name: String,
    /// Which server of a bundle (`runtime.remote_mcp_servers[].id`); none
    /// for an integration of one server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    /// Its arguments, `{cursor}` and `{param:<name>}` in them filled before
    /// each call ([`fill_tool_args`]).
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub tool_args: serde_json::Map<String, serde_json::Value>,
    /// Words (case aside) an answer that is no JSON holds when the tool
    /// found nothing: an empty page, never a failure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub empty_text_match: Vec<String>,
    /// Words (case aside) an answer that is no JSON holds when the tool
    /// failed and its server did not say `isError`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub error_text_match: Vec<String>,
    /// The dotted path in its JSON answer that is there only when it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_field: Option<String>,
    /// The manifest's own list of reads (`read_only_tools`) names the tool:
    /// what stands in for a server that annotates none of its tools.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named_read_only: bool,
    /// The level the call is made at: its place's, as the hub worked it out.
    pub tier: crate::integrations::CapabilityTier,
    /// The profile whose sign-in it goes under, for a hosted server the hub
    /// calls itself: this very row, never another of its slug, nor the
    /// connection's own sign-in once it is gone. None for an integration
    /// with no profiles, and never said to a node, which keeps its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<crate::IntegrationProfileId>,
}

impl McpPollRun {
    /// Whether its arguments read where it stopped (`{cursor}`).
    pub fn reads_cursor(&self) -> bool {
        self.tool_args.values().any(json_reads_cursor)
    }
}

pub(crate) fn any_text(value: &serde_json::Value, is: &dyn Fn(&str) -> bool) -> bool {
    match value {
        serde_json::Value::String(text) => is(text),
        serde_json::Value::Array(items) => items.iter().any(|item| any_text(item, is)),
        serde_json::Value::Object(map) => map.values().any(|item| any_text(item, is)),
        _ => false,
    }
}

/// Whether a tool's listing says it only reads: `readOnlyHint: true`, and
/// not `destructiveHint: true` beside it.
pub fn lists_as_read_only(tool: &serde_json::Value) -> bool {
    let hint = |name: &str| tool.get("annotations").and_then(|a| a.get(name)).and_then(serde_json::Value::as_bool);
    hint("readOnlyHint") == Some(true) && hint("destructiveHint") != Some(true)
}

/// Whether a trigger may call `call.tool_name` of a server that lists
/// `tools` (every page, as it gave them): listed once, and only reading, by
/// the server's own word ([`lists_as_read_only`]) or the manifest's
/// where the server says nothing of it ([`McpPollRun::named_read_only`]:
/// never over its `readOnlyHint: false` or a `destructiveHint`). What
/// the manifest was audited to call is held to what the server is now,
/// before every session's first call: anything else is refused.
pub fn check_polled_tool(call: &McpPollRun, tools: &[serde_json::Value]) -> Result<(), String> {
    let name = &call.tool_name;
    let found: Vec<&serde_json::Value> = tools.iter().filter(|tool| tool.get("name").and_then(serde_json::Value::as_str) == Some(name)).collect();
    let hint = |tool: &serde_json::Value, name: &str| tool.get("annotations").and_then(|a| a.get(name)).and_then(serde_json::Value::as_bool);
    let says_it_writes = |tool: &serde_json::Value| hint(tool, "readOnlyHint") == Some(false) || hint(tool, "destructiveHint") == Some(true);
    match found.as_slice() {
        [] => Err(format!("its server lists no tool `{name}`")),
        [tool] if lists_as_read_only(tool) || (call.named_read_only && !says_it_writes(tool)) => Ok(()),
        [_] => Err(format!("its server does not list `{name}` as a tool that only reads, and a trigger calls no other")),
        _ => Err(format!("its server lists `{name}` more than once")),
    }
}

/// Every parameter in `tool_args`, each with whether it needs no `pattern`:
/// it is the whole of its text (`{param:<name>}`, and so keeps its type), or
/// a literal of its own within one (`{quoted:<name>}`, `{sql:<name>}`). A
/// placeholder in an argument's name, one that never closes, or arguments
/// nested past [`TOOL_ARGS_DEPTH_MAX`] is an error. A text that fills both
/// `{cursor}` and a parameter is one too, unless there is always a cursor
/// (`starts`: [`TriggerHow::cursor_start`]): with none yet it is left out
/// whole, and what narrows the call with it.
pub fn tool_args_params(tool_args: &serde_json::Map<String, serde_json::Value>, starts: bool) -> Result<Vec<(String, bool)>, String> {
    json_params(&serde_json::Value::Object(tool_args.clone()), starts)
}

/// [`tool_args_params`] of any JSON value.
pub fn json_params(value: &serde_json::Value, starts: bool) -> Result<Vec<(String, bool)>, String> {
    fn read(value: &serde_json::Value, starts: bool, depth: usize, names: &mut Vec<(String, bool)>) -> Result<(), String> {
        if depth > TOOL_ARGS_DEPTH_MAX {
            return Err(format!("tool_args nest at most {TOOL_ARGS_DEPTH_MAX} deep"));
        }
        match value {
            serde_json::Value::String(text) => {
                let pieces = fill_pieces(text)?;
                let found: Vec<(&str, FillAs)> = pieces.iter().filter_map(|piece| if let FillPiece::Param(name, how) = piece { Some((*name, *how)) } else { None }).collect();
                if pieces.iter().any(|piece| matches!(piece, FillPiece::Json(_))) {
                    return Err(format!("{text:?} puts JSON within a text: write the value where it goes"));
                }
                if !starts && !found.is_empty() && pieces.iter().any(|piece| matches!(piece, FillPiece::Cursor(_))) {
                    return Err(format!("{text:?} fills both {CURSOR_PLACEHOLDER} and a parameter: give each a value of its own"));
                }
                let whole = exact_param(text).is_some();
                names.extend(found.into_iter().map(|(name, how)| (name.to_owned(), whole || how != FillAs::Text)));
            }
            serde_json::Value::Array(items) => items.iter().try_for_each(|item| read(item, starts, depth + 1, names))?,
            serde_json::Value::Object(map) => {
                for (key, item) in map {
                    if key.contains(PARAM_PLACEHOLDER_START) || key.contains(CURSOR_PLACEHOLDER) || fills_structured(key) {
                        return Err(format!("{key:?} is an argument's name: only its value is filled"));
                    }
                    read(item, starts, depth + 1, names)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut names = Vec::new();
    read(value, starts, 0, &mut names)?;
    Ok(names)
}

/// The parameter a text is, whole: `{param:limit}`.
fn exact_param(text: &str) -> Option<&str> {
    text.strip_prefix(PARAM_PLACEHOLDER_START)?.strip_suffix('}').filter(|name| !name.contains(['{', '}']))
}

/// An `mcp_poll` trigger's `tool_args` with `{cursor}` and each
/// `{param:<name>}` filled, value by value in the JSON itself: no text is
/// ever put together into JSON, so a value can add no argument, close no
/// string and change no type. A text that is one parameter whole
/// (`"{param:limit}"`) becomes it in its own type (`20`, `true`, `"20"`);
/// within a longer text it is put in as text, read once, left to right, so a
/// value that itself says `{cursor}` or `{param:x}` stays the text it is. A
/// cursor is always text.
///
/// Left out whole, with the name it is given under: a value whose parameter
/// is not set, and one that reads `{cursor}` while there is none yet. A
/// required parameter not set, or one no one declared, is an error, as is
/// more than [`TOOL_ARGS_FILLED_MOST`] bytes. The values are the caller's to
/// have checked ([`check_tool_params`]).
pub fn fill_tool_args(
    tool_args: &serde_json::Map<String, serde_json::Value>,
    cursor: &str,
    params: &BTreeMap<String, String>,
    specs: &BTreeMap<String, TriggerParamSpec>,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    use serde_json::Value;
    struct Fill<'a> {
        cursor: &'a str,
        params: &'a BTreeMap<String, String>,
        specs: &'a BTreeMap<String, TriggerParamSpec>,
    }
    impl Fill<'_> {
        /// A parameter's value; none when it may be, and is, not set.
        fn value(&self, name: &str) -> Result<Option<(&TriggerParamSpec, &str)>, String> {
            let spec = self.specs.get(name).ok_or_else(|| format!("its arguments name a parameter the trigger does not declare: {name:?}"))?;
            match self.params.get(name) {
                Some(value) => Ok(Some((spec, value))),
                None if spec.required => Err(format!("this trigger needs the parameter `{name}`")),
                None => Ok(None),
            }
        }

        fn text(&self, text: &str) -> Result<Option<Value>, String> {
            if let Some(name) = exact_param(text) {
                let Some((spec, value)) = self.value(name)? else { return Ok(None) };
                return Ok(Some(match spec.kind {
                    TriggerParamKind::String => Value::from(value),
                    TriggerParamKind::Integer => Value::from(value.parse::<i64>().map_err(|_| format!("the parameter `{name}` is a whole number"))?),
                    TriggerParamKind::Boolean => Value::from(value.parse::<bool>().map_err(|_| format!("the parameter `{name}` is `true` or `false`"))?),
                }));
            }
            let mut filled = String::with_capacity(text.len());
            for piece in fill_pieces(text)? {
                match piece {
                    FillPiece::Text(text) => filled.push_str(text),
                    FillPiece::Cursor(_) if self.cursor.is_empty() => return Ok(None),
                    FillPiece::Cursor(how) => filled.push_str(&how.write(CURSOR_NAME, self.cursor)?),
                    FillPiece::Param(name, how) => {
                        let Some((_, value)) = self.value(name)? else { return Ok(None) };
                        filled.push_str(&how.write(name, value)?);
                    }
                    FillPiece::Json(name) => return Err(format!("{text:?} puts JSON within a text: `{name}`")),
                }
            }
            Ok(Some(Value::String(filled)))
        }

        fn fill(&self, value: &Value, depth: usize) -> Result<Option<Value>, String> {
            if depth > TOOL_ARGS_DEPTH_MAX {
                return Err(format!("tool_args nest at most {TOOL_ARGS_DEPTH_MAX} deep"));
            }
            Ok(Some(match value {
                Value::String(text) => return self.text(text),
                Value::Array(items) => Value::Array(items.iter().filter_map(|item| self.fill(item, depth + 1).transpose()).collect::<Result<_, _>>()?),
                Value::Object(map) => Value::Object(self.map(map, depth)?),
                other => other.clone(),
            }))
        }

        fn map(&self, map: &serde_json::Map<String, Value>, depth: usize) -> Result<serde_json::Map<String, Value>, String> {
            map.iter().filter_map(|(key, item)| self.fill(item, depth + 1).transpose().map(|item| item.map(|item| (key.clone(), item)))).collect()
        }
    }
    if cursor.chars().any(char::is_control) {
        return Err("the cursor holds a line break or another control character".into());
    }
    let filled = Fill { cursor, params, specs }.map(tool_args, 0)?;
    let long = serde_json::to_string(&filled).map_or(usize::MAX, |text| text.len());
    if long > TOOL_ARGS_FILLED_MOST {
        return Err(format!("the tool's arguments are at most {TOOL_ARGS_FILLED_MOST} bytes once filled"));
    }
    Ok(filled)
}

// ---------------------------------------------------------------- scrubbing

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn base64(bytes: &[u8], alphabet: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        let sextets = [(n >> 18) & 63, (n >> 12) & 63, (n >> 6) & 63, n & 63];
        let keep = chunk.len() + 1;
        for (i, s) in sextets.iter().enumerate() {
            if i < keep {
                out.push(alphabet[*s as usize] as char);
            } else if pad {
                out.push('=');
            }
        }
    }
    out
}

/// `bytes` percent-encoded as RFC 3986 does (all but `A-Za-z0-9-_.~`, and
/// `keep`), the hex in `lower` case or upper; a space as `+` where `plus`
/// (`application/x-www-form-urlencoded`). The secret's own letters keep
/// their case whichever.
fn url_encoded_as(bytes: &[u8], lower: bool, keep: &[u8], plus: bool) -> String {
    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
    const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";
    let hex = if lower { HEX_LOWER } else { HEX_UPPER };
    let mut out = String::with_capacity(bytes.len() * 3);
    for &b in bytes {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) || keep.contains(&b) {
            out.push(b as char);
        } else if plus && b == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push(hex[usize::from(b >> 4)] as char);
            out.push(hex[usize::from(b & 0x0f)] as char);
        }
    }
    out
}

/// Every form a secret is replaced in: as it is; JSON-escaped (as
/// `serde_json` writes it, Go's HTML-safe `\u003c`/`\u003e`/`\u0026` and
/// `\u2028`/`\u2029`, and PHP's `\/`); percent-encoded, each in either
/// case of hex (RFC 3986, Python's `quote` keeping `/`, `quote_plus` and
/// HTML forms' `+` for a space, and twice over, as an AWS SigV4 canonical
/// query in a `--debug` log writes `%252B`); and base64 (standard and
/// URL-safe, padded or not, and inside a longer value at each byte offset).
/// Overlapping and nested forms are redacted whole whatever their order:
/// every match is merged into one interval first
/// ([`merged_match_intervals`]); longest first only keeps the list (and its
/// deduplication and prefix/tail scans) deterministic. The one list the
/// hub, the node and the plugin runner (`SecretScrubber`) scrub by
/// (`#19020` P1-3).
pub fn secret_forms(secret: &str) -> Vec<String> {
    let mut forms = vec![secret.to_owned()];
    let json = serde_json::to_string(secret).unwrap_or_default();
    // The outer quotes alone: a secret ending in `"` keeps its `\"`.
    let json = json.strip_prefix('"').and_then(|inner| inner.strip_suffix('"')).unwrap_or(&json).to_owned();
    // Go's JSON escapes `<`, `>`, `&`, U+2028 and U+2029 too; PHP's `/`.
    let go = json.replace('<', "\\u003c").replace('>', "\\u003e").replace('&', "\\u0026").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    forms.push(json.replace('/', "\\/"));
    forms.push(go.replace('/', "\\/"));
    forms.push(go);
    forms.push(json);
    let bytes = secret.as_bytes();
    for lower in [false, true] {
        let url = url_encoded_as(bytes, lower, b"", false);
        // Python's `quote` keeps `/`; `quote_plus` and HTML forms write a
        // space as `+`.
        forms.push(url_encoded_as(bytes, lower, b"/", false));
        forms.push(url_encoded_as(bytes, lower, b"", true));
        forms.push(url_encoded_as(bytes, lower, b"/", true));
        // Twice over (`+` → `%2B` → `%252B`).
        forms.push(url_encoded_as(url.as_bytes(), lower, b"", false));
        forms.push(url);
    }
    for (alphabet, pad) in [(STANDARD, true), (STANDARD, false), (URL_SAFE, true), (URL_SAFE, false)] {
        forms.push(base64(secret.as_bytes(), alphabet, pad));
    }
    // Inside a longer base64 value (`Basic base64(user:secret)`): the
    // secret at each byte offset, the characters it shares with the bytes
    // around it dropped.
    for alphabet in [STANDARD, URL_SAFE] {
        for offset in 0..3usize {
            let mut shifted = vec![0u8; offset];
            shifted.extend_from_slice(secret.as_bytes());
            let encoded = base64(&shifted, alphabet, false);
            let head = if offset == 0 { 0 } else { offset + 1 };
            let tail = usize::from(shifted.len() % 3 != 0);
            if encoded.len() > head + tail {
                forms.push(encoded[head..encoded.len() - tail].to_owned());
            }
        }
    }
    forms.retain(|form| form.len() >= MIN_SECRET_LEN);
    forms.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    forms.dedup();
    forms
}

/// Whether a JSON key of a secret kept as a file names a secret value: a
/// key, token, password, credential or the like (`private_key`,
/// `private_key_id`, `client_secret`, `access_token`), never an address, a
/// mail, a domain, a kind or another plain id (`token_uri`, `client_email`,
/// `universe_domain`, `type`, `client_id`).
pub fn secret_key(key: &str) -> bool {
    const NAMED: &[&str] = &["private_key_id", "session_id"];
    const PLAIN: &[&str] = &["_uri", "_url", "_email", "_domain", "_id"];
    const SECRET: &[&str] = &[
        "private_key", "client_secret", "token", "secret", "password", "passphrase", "passwd", "pwd", "dsn", "api_key", "apikey", "credential", "auth", "jwt", "key", "bearer", "cookie", "signing_key", "encryption_key",
    ];
    let key = key.to_ascii_lowercase().replace('-', "_");
    if NAMED.contains(&key.as_str()) {
        return true;
    }
    if key == "type" || PLAIN.iter().any(|end| key.ends_with(end)) || ["uri", "url", "email", "domain", "id"].contains(&key.as_str()) {
        return false;
    }
    SECRET.iter().any(|word| key.contains(word))
}

/// What else of a secret kept as a file is scrubbed, besides its whole
/// value: when it is JSON, every string of at least [`MIN_SECRET_LEN`]
/// bytes under a key that names a secret ([`secret_key`]: a service
/// account's `private_key`, `private_key_id`, `client_secret`), never its
/// public ones (`type`, `token_uri`, `client_email`, `universe_domain`),
/// and every line of a PEM block's body in any string of it or in the value
/// itself (between its `BEGIN` and `END` lines), its newlines real or
/// written `\n`. A tool that prints one secret field prints nothing kept,
/// and one that prints a public field is still read.
pub fn secret_parts(value: &str) -> Vec<String> {
    fn strings(value: &Value, secret: bool, all: &mut Vec<String>, kept: &mut Vec<String>) {
        match value {
            Value::String(text) => {
                all.push(text.clone());
                if secret {
                    kept.push(text.clone());
                }
            }
            Value::Array(items) => items.iter().for_each(|item| strings(item, secret, all, kept)),
            Value::Object(map) => map.iter().for_each(|(key, item)| strings(item, secret || secret_key(key), all, kept)),
            _ => {}
        }
    }
    let mut texts = vec![value.to_owned()];
    let mut parts: Vec<String> = Vec::new();
    if let Ok(json) = serde_json::from_str::<Value>(value) {
        let mut kept = Vec::new();
        strings(&json, false, &mut texts, &mut kept);
        parts.extend(kept.into_iter().filter(|text| text != value && text.len() >= MIN_SECRET_LEN));
    }
    for text in &texts {
        // A PEM block's body: the lines between its BEGIN and END lines.
        let mut inside = false;
        for line in text.replace("\\n", "\n").replace('\r', "").split('\n') {
            if line.contains("-----BEGIN ") {
                inside = true;
            } else if line.contains("-----END ") {
                inside = false;
            } else if inside && line.trim().len() >= MIN_SECRET_LEN {
                parts.push(line.trim().to_owned());
            }
        }
    }
    parts.sort();
    parts.dedup();
    parts.retain(|part| part != value);
    parts
}

/// `text` with every form of every secret ([`secret_forms`]) of at least
/// [`MIN_SECRET_LEN`] bytes replaced by [`REDACTED`].
pub fn scrub(text: &str, secrets: &[String]) -> String {
    scrub_with_forms(text, &scrub_forms(secrets))
}

/// [`scrub`] by forms already built ([`scrub_forms`], longest first): for
/// a caller that scrubs many texts by the same secrets, built once.
///
/// Every occurrence of every form is found in `text` as read, overlapping
/// ones and a form overlapping itself (`ababab` in `abababab`) included,
/// and each run of them that overlap or touch becomes one [`REDACTED`]
/// ([`merged_match_intervals`]): replacing one form first never leaves the
/// remainder of another it overlaps (`#22258` Note).
pub fn scrub_with_forms(text: &str, forms: &[String]) -> String {
    let intervals = merged_match_intervals(text.as_bytes(), forms);
    if intervals.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end) in intervals {
        // A form is UTF-8 and so is `text`: a match starts and ends on a
        // character's boundary (UTF-8 is self-synchronizing).
        out.push_str(&text[at..start]);
        out.push_str(REDACTED);
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// [`scrub_with_forms`] for bytes that may be no UTF-8 at all (a file's,
/// `output_file`): every run of `forms` found becomes [`REDACTED`], every
/// other byte kept as it was, a NUL or a byte no UTF-8 starts with
/// included.
pub fn scrub_bytes_with_forms(bytes: &[u8], forms: &[String]) -> Vec<u8> {
    let intervals = merged_match_intervals(bytes, forms);
    if intervals.is_empty() {
        return bytes.to_vec();
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    for (start, end) in intervals {
        out.extend_from_slice(&bytes[at..start]);
        out.extend_from_slice(REDACTED.as_bytes());
        at = end;
    }
    out.extend_from_slice(&bytes[at..]);
    out
}

/// Every byte range `[start, end)` of `haystack` that one of `patterns`
/// occupies, overlapping occurrences of one pattern too, sorted, with
/// ranges that overlap or touch merged into one. An empty pattern matches
/// nothing. The one rule the node's and the plugin runner's scrubbers
/// redact by.
pub fn merged_match_intervals<P: AsRef<[u8]>>(haystack: &[u8], patterns: &[P]) -> Vec<(usize, usize)> {
    if haystack.is_empty() || patterns.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(usize, usize)> = Vec::new();
    for pattern in patterns {
        let pattern = pattern.as_ref();
        if pattern.is_empty() || pattern.len() > haystack.len() {
            continue;
        }
        let finder = memchr::memmem::Finder::new(pattern);
        // One pattern's starts only go up: its overlapping and touching
        // matches are merged as they are found, so a secret repeated
        // through megabytes of output is one run, never a match per byte
        // (`#23538` M1).
        let mut run: Option<(usize, usize)> = None;
        let mut from = 0;
        while let Some(offset) = finder.find(&haystack[from..]) {
            let start = from + offset;
            let end = start + pattern.len();
            match run {
                Some((run_start, run_end)) if start <= run_end => run = Some((run_start, run_end.max(end))),
                _ => {
                    if let Some(prev) = run.replace((start, end)) {
                        found.push(prev);
                    }
                }
            }
            // One byte on, not the pattern's length: a pattern that
            // overlaps itself is found at every start.
            from = start + 1;
            if from + pattern.len() > haystack.len() {
                break;
            }
        }
        if let Some(last) = run {
            found.push(last);
        }
    }
    if found.len() <= 1 {
        return found;
    }
    found.sort_unstable();
    // Merged in place: no second list.
    found.dedup_by(|next, kept| {
        let overlaps = next.0 <= kept.1;
        if overlaps {
            kept.1 = kept.1.max(next.1);
        }
        overlaps
    });
    found
}

/// How many bytes at the end of `bytes` are a cut-off start of one of
/// `patterns` (any proper prefix of one): the longest such suffix, none
/// for a whole one. An empty pattern starts nothing.
pub fn partial_secret_tail_bytes<P: AsRef<[u8]>>(bytes: &[u8], patterns: &[P]) -> usize {
    let mut cut = 0;
    for pattern in patterns {
        let pattern = pattern.as_ref();
        for len in (cut + 1..pattern.len()).rev() {
            if bytes.ends_with(&pattern[..len]) {
                cut = len;
                break;
            }
        }
    }
    cut
}

/// [`partial_secret_tail_bytes`] for text: only a prefix of a form that
/// ends on a character's boundary is looked for, so `text.len()` less what
/// it gives is a boundary in `text` too.
pub fn partial_secret_tail(text: &str, forms: &[String]) -> usize {
    let mut cut = 0;
    for form in forms {
        for len in (cut + 1..form.len()).rev() {
            if form.is_char_boundary(len) && text.ends_with(&form[..len]) {
                cut = len;
                break;
            }
        }
    }
    cut
}

/// `cut` (at most `bytes.len()`) moved back to the start of any whole one
/// of `patterns` it falls strictly inside, and again from there, until it
/// falls inside none: so cutting `bytes` there never splits a whole
/// pattern into a piece no scrubbing finds. Only a pattern's own length
/// before the cut is looked at each time, so bytes that are no pattern
/// (`.....` before one starting with `.`) are never chewed through. On
/// UTF-8 text cut on a character's boundary, by UTF-8 forms, what it
/// gives is a boundary too (a match starts on one).
pub fn cut_outside_patterns<P: AsRef<[u8]>>(bytes: &[u8], cut: usize, patterns: &[P]) -> usize {
    let mut cut = cut.min(bytes.len());
    loop {
        let mut earliest = cut;
        for pattern in patterns {
            let pattern = pattern.as_ref();
            if pattern.is_empty() {
                continue;
            }
            // Every start a whole occurrence across `cut` may have,
            // overlapping ones too, earliest first.
            for start in cut.saturating_sub(pattern.len() - 1)..earliest {
                if bytes[start..].starts_with(pattern) && start + pattern.len() > cut {
                    earliest = start;
                    break;
                }
            }
        }
        if earliest == cut {
            return cut;
        }
        cut = earliest;
    }
}

// ------------------------------------------------- an install's version

/// A `uv` `package_spec`'s package name, its `[extras]` left off:
/// `edgartools[ai]` is `edgartools`, `edgartools` is itself. The name PyPI,
/// OSV and advisories know the package by. Any version or marker is left
/// off too (`pkg==1.2`, `pkg; python_version < "3.12"`).
pub fn uv_base_package_name(spec: &str) -> &str {
    let spec = spec.trim_start();
    let end = spec.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))).unwrap_or(spec.len());
    &spec[..end]
}

/// A Python name the way PEP 503 and PEP 685 compare them: lower case, each
/// run of `-`, `_` and `.` one `-`. `Foo__Bar` and `foo.bar` are one name.
pub fn normalize_python_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut joined = false;
    for c in name.chars() {
        if matches!(c, '-' | '_' | '.') {
            if !joined {
                out.push('-');
                joined = true;
            }
        } else {
            out.push(c.to_ascii_lowercase());
            joined = false;
        }
    }
    out
}

/// The tools `uv tool list` prints, as (normalized name, version) pairs.
/// A tool's line is `<name> v<version>`, maybe followed by notes
/// (`[required: ==0.6.9]`, `(from git+https://...)`); its programs follow
/// as `- <name>` lines. Warnings and anything else are skipped. The
/// version's leading `v` is left off.
pub fn parse_uv_tool_list(stdout: &str) -> Vec<(String, String)> {
    stdout
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?;
            let version = words.next()?.strip_prefix('v')?;
            let real = !name.starts_with('-') && !name.ends_with(':') && version.starts_with(|c: char| c.is_ascii_digit());
            real.then(|| (normalize_python_name(name), version.to_string()))
        })
        .collect()
}

/// A version as PEP 440 compares it, written out: lower case, no leading
/// `v`, an epoch of `0!` left off (another kept: `1!2.0` is not `2.0`), the
/// release's trailing zeros left off (`1.0.0`, `1.0` and `1` are `1`; `1.0.1`
/// is not), a pre-release's spelling made one (`alpha`, `beta`, and `c`,
/// `pre` and `preview` are `a`, `b` and `rc`: `1.0.0-RC1`, `1.0.0.rc1` and
/// `1.0.0c1` are `1rc1`), a post release's too (`rev` and `r` are `post`, and
/// `1.0-1` is `1.post1`), a missing number `0` (`1.0a` is `1a0`), and a local
/// part's separators `.` (`+Local-Build` is `+local.build`). Separators
/// between the parts are optional, as PEP 440 lets them be.
///
/// One that is not a PEP 440 version is never equal to another: it comes
/// back as itself behind `invalid:`, which no version ever is.
pub fn normalize_pep440(version: &str) -> String {
    parse_pep440(version).unwrap_or_else(|| format!("invalid:{}", version.trim()))
}

/// A version's run of ASCII digits at its start, and what follows it.
fn pep440_digits(text: &str) -> (&str, &str) {
    text.split_at(text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len()))
}

/// A number as PEP 440 compares it: its leading zeros left off (`01` is
/// `1`), kept as text so no length of digits overflows.
fn pep440_number(digits: &str) -> &str {
    match digits.trim_start_matches('0') {
        "" => "0",
        number => number,
    }
}

/// One of a version's pre, post or dev parts at the start of `text`: an
/// optional separator, one of `labels` (its spelling, and the one it is
/// written as), then its number, after a separator or not (none: `0`).
/// None where `text` does not start with one.
fn pep440_part<'a>(text: &'a str, labels: &[(&str, &'static str)]) -> Option<(&'static str, &'a str, &'a str)> {
    let unseparated = text.strip_prefix(['.', '-', '_']).unwrap_or(text);
    let (label, after) = labels.iter().find_map(|(spelling, label)| unseparated.strip_prefix(*spelling).map(|after| (*label, after)))?;
    let numbered = after.strip_prefix(['.', '-', '_']).filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(after);
    let (digits, rest) = pep440_digits(numbered);
    if digits.is_empty() {
        // No number: the separator, if any, is the next part's.
        return Some((label, "0", after));
    }
    Some((label, pep440_number(digits), rest))
}

/// A PEP 440 version written as [`normalize_pep440`] says; None where it is
/// not one (`[N!]N(.N)*[{a|b|rc}N][.postN][.devN][+local]`, in any of the
/// spellings PEP 440 allows).
fn parse_pep440(version: &str) -> Option<String> {
    let lower = version.trim().to_ascii_lowercase();
    let lower = lower.strip_prefix('v').unwrap_or(&lower);
    let (public, local) = match lower.split_once('+') {
        Some((public, local)) => (public, Some(local)),
        None => (lower, None),
    };
    let mut out = String::new();
    let mut rest = public;
    if let Some((epoch, after)) = rest.split_once('!') {
        if epoch.is_empty() || !epoch.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if pep440_number(epoch) != "0" {
            out.push_str(pep440_number(epoch));
            out.push('!');
        }
        rest = after;
    }
    let mut release = Vec::new();
    loop {
        let (digits, after) = pep440_digits(rest);
        if digits.is_empty() {
            return None;
        }
        release.push(pep440_number(digits));
        rest = after;
        match rest.strip_prefix('.') {
            Some(after) if after.starts_with(|c: char| c.is_ascii_digit()) => rest = after,
            _ => break,
        }
    }
    while release.len() > 1 && release.last() == Some(&"0") {
        release.pop();
    }
    out.push_str(&release.join("."));
    // Longer spellings first, so `alpha` is never read as `a` then `lpha`.
    if let Some((label, number, after)) = pep440_part(rest, &[("alpha", "a"), ("a", "a"), ("beta", "b"), ("b", "b"), ("preview", "rc"), ("pre", "rc"), ("rc", "rc"), ("c", "rc")]) {
        out.push_str(label);
        out.push_str(number);
        rest = after;
    }
    // A post release may be written as a bare `-N` (`1.0-1` is `1.0.post1`).
    let implicit_post = rest.strip_prefix('-').map(pep440_digits).filter(|(digits, _)| !digits.is_empty());
    if let Some((digits, after)) = implicit_post {
        out.push_str(".post");
        out.push_str(pep440_number(digits));
        rest = after;
    } else if let Some((label, number, after)) = pep440_part(rest, &[("post", ".post"), ("rev", ".post"), ("r", ".post")]) {
        out.push_str(label);
        out.push_str(number);
        rest = after;
    }
    if let Some((label, number, after)) = pep440_part(rest, &[("dev", ".dev")]) {
        out.push_str(label);
        out.push_str(number);
        rest = after;
    }
    if !rest.is_empty() {
        return None;
    }
    if let Some(local) = local {
        // Letters and digits, parts parted by one `.`, `-` or `_`; a part
        // of digits alone compares as a number.
        let parts: Vec<&str> = local.split(['.', '-', '_']).collect();
        if parts.iter().any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return None;
        }
        let parts: Vec<&str> = parts.into_iter().map(|part| if part.bytes().all(|b| b.is_ascii_digit()) { pep440_number(part) } else { part }).collect();
        out.push('+');
        out.push_str(&parts.join("."));
    }
    Some(out)
}

/// Whether `uv tool list`'s `stdout` shows `package` (a `package_spec`;
/// its extras are left off) installed at exactly `expected_version`. Names
/// compare as PEP 503 and PEP 685 say; versions as PEP 440 normalizes
/// them ([`normalize_pep440`]). Missing, at another version, or either
/// version not a PEP 440 one, the install failed.
pub fn check_uv_tool_list(stdout: &str, package: &str, expected_version: &str) -> Result<(), String> {
    let base = uv_base_package_name(package);
    let wanted = normalize_python_name(base);
    let expected = expected_version.strip_prefix('v').unwrap_or(expected_version);
    let Some((_, found)) = parse_uv_tool_list(stdout).into_iter().find(|(name, _)| *name == wanted) else {
        return Err(format!("uv tool list does not show {base:?}: it was not installed"));
    };
    // Either not a PEP 440 version: never the pinned one.
    let same = matches!((parse_pep440(&found), parse_pep440(expected)), (Some(a), Some(b)) if a == b);
    if !same {
        return Err(format!("uv installed {base} {found}, not the pinned {expected}"));
    }
    Ok(())
}


// ------------------------------------------------------- an extension's state

fn at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |v, key| v.get(key))
}

fn truthy(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "ok" | "running" | "connected" | "paired" | "verified" | "yes" | "true" | "up" | "ready" | "online" => Some(true),
            "" | "no" | "false" | "down" | "stopped" | "not_running" | "disconnected" | "unpaired" | "error" | "missing" | "offline" => Some(false),
            _ => None,
        },
        Value::Object(map) => ["ok", "running", "connected", "paired", "verified"].iter().find_map(|key| map.get(*key).and_then(truthy)),
        _ => None,
    }
}

fn first_flag(value: &Value, paths: &[&str]) -> Option<bool> {
    paths.iter().find_map(|path| at(value, path).and_then(truthy))
}

/// What a helper's health check says of one thing: a list of checks by name
/// (`bsk doctor --json`: `[{ "name": "daemon running", "ok": true, "status":
/// "ok", ... }]`), else an object's flags at `paths`. A check it did not make
/// (`"status": "na"`) says nothing.
fn health_flag(doctor: &Value, check: &str, paths: &[&str]) -> Option<bool> {
    let Value::Array(checks) = doctor else { return first_flag(doctor, paths) };
    let found = checks.iter().find(|c| c.get("name").and_then(Value::as_str).is_some_and(|name| name.trim().eq_ignore_ascii_case(check)))?;
    if found.get("status").and_then(Value::as_str).is_some_and(|status| status.eq_ignore_ascii_case("na")) {
        return None;
    }
    found.get("ok").and_then(Value::as_bool)
}

/// The list a helper's JSON answer is, or holds under one of `keys`.
fn list_of<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Vec<Value>> {
    match value {
        Value::Array(list) => Some(list),
        other => keys.iter().find_map(|key| other.get(*key).and_then(Value::as_array)),
    }
}

/// The first of `keys` an item says in words: one it leaves empty (`bsk`'s
/// `"label": ""`, a browser never named) is passed over for the next.
fn text_of(item: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().filter_map(|key| at(item, key).and_then(Value::as_str)).map(str::trim).find(|s| !s.is_empty()).map(str::to_owned)
}

/// The browser's id an item says. Only one that may go into an argument
/// vector is kept.
fn browser_id_of(item: &Value, keys: &[&str]) -> Option<String> {
    text_of(item, keys).filter(|id| arg_id_check("browser", id).is_ok())
}

/// The browsers a helper's `browsers --json` lists: an array, or one under
/// `browsers`, `items` or `data`; each a name, or an object naming it.
pub fn browsers_of(value: &Value) -> Vec<ConnectedBrowser> {
    list_of(value, &["browsers", "items", "data", "connected"])
        .into_iter()
        .flatten()
        .filter_map(|item| match item {
            Value::String(name) => Some(ConnectedBrowser { name: name.clone(), ..ConnectedBrowser::default() }),
            Value::Object(_) => {
                let name = text_of(item, &["name", "label", "browser", "product", "app", "browser_name", "id"])?;
                let paired = first_flag(item, &["paired", "verified", "pairing.verified", "pairing", "trusted"]).unwrap_or(false);
                let app = text_of(item, &["app", "application", "product", "browser", "browser_name"]).filter(|app| *app != name);
                let browser_id = browser_id_of(item, &["browser_id", "browserId", "instance_id", "instanceId", "id", "client_id"]);
                let online = first_flag(item, &["online", "connected", "alive", "status"]).or_else(|| item.get("unresponsive").and_then(Value::as_bool).map(|mute| !mute));
                Some(ConnectedBrowser { name, paired, app, browser_id, online })
            }
            _ => None,
        })
        .collect()
}

/// The ids of the browsers whose pairing is active, from what a helper's
/// `devices_args` lists: never a link not used yet (`unactivated`) nor one
/// revoked. None where the answer is no list.
pub fn paired_ids(devices: &Value) -> Option<std::collections::BTreeSet<String>> {
    let list = list_of(devices, &["devices", "items", "data"])?;
    let active = |item: &Value| item.get("status").and_then(Value::as_str).is_some_and(|status| status.eq_ignore_ascii_case("active"));
    Some(list.iter().filter(|item| active(item)).filter_map(|item| browser_id_of(item, &["browser_id", "browserId", "instance_id"])).collect())
}

/// The checklist read from what a helper said of itself (`doctor --json`),
/// of its browsers (`browsers --json`) and of the pairings it keeps
/// (`daemon devices --json`), each none when it did not answer JSON.
/// `installed`: the helper was found on the machine. Where the pairings are
/// listed, they alone say whether a browser with an id is paired.
pub fn pair_status_of(installed: bool, doctor: Option<&Value>, browsers: Option<&Value>, devices: Option<&Value>) -> ExtensionPairStatus {
    let mut status = ExtensionPairStatus { helper_installed: installed, ..ExtensionPairStatus::default() };
    if !installed {
        status.reason = Some("the helper is not installed on this machine".into());
        return status;
    }
    let mut listed = browsers.map(browsers_of).unwrap_or_default();
    if let Some(ids) = devices.and_then(paired_ids) {
        for browser in &mut listed {
            if let Some(id) = &browser.browser_id {
                browser.paired = ids.contains(id);
            }
        }
        status.paired_ids = Some(ids.into_iter().collect());
    }
    if let Some(doctor) = doctor {
        status.daemon_running = health_flag(doctor, "daemon running", &["daemon_running", "daemon.running", "daemon.ok", "daemon", "service.running", "service", "running"]).unwrap_or(false);
        status.extension_connected = health_flag(doctor, "extension connected", &["extension_connected", "extension.connected", "extension", "browser_connected", "connected"]).unwrap_or(false);
        status.paired = first_flag(doctor, &["paired", "pairing.verified", "pairing.paired", "extension.paired", "verified"]).unwrap_or(false);
    }
    if !listed.is_empty() {
        // Listing a browser means the service answers and one is connected.
        status.daemon_running = true;
        status.extension_connected = true;
        status.paired = status.paired || listed.iter().any(|b| b.paired);
    }
    status.browsers = listed;
    status.reason = match (status.daemon_running, status.extension_connected, status.paired) {
        (false, _, _) => Some("the helper's local service is not running".into()),
        (true, false, _) => Some("no browser extension is connected yet".into()),
        (true, true, false) => Some("a browser is connected but not paired yet".into()),
        (true, true, true) => None,
    };
    status
}

/// The session a smoke test opened, from what it printed as JSON: `id`,
/// `session_id`, `session.id` or `sessionId`.
pub fn session_of(value: &Value) -> Option<String> {
    ["session_id", "sessionId", "session.id", "id", "session"].iter().find_map(|path| match at(value, path)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `#27644`: `dev.pill` and `dev.pill.*` are pill's own, case and
    /// surrounding space aside; lookalikes are not.
    #[test]
    fn dev_pill_and_its_children_are_reserved() {
        for id in ["dev.pill", "dev.pill.github", " Dev.Pill.GitHub ", "DEV.PILL", "dev.pill.a.b"] {
            assert!(is_reserved_built_in_id(id), "{id:?}");
        }
        for id in ["dev.pillow.tool", "dev.pills", "dev.pil", "com.pill.tool", "dev.example.pill", "pill.dev", ""] {
            assert!(!is_reserved_built_in_id(id), "{id:?}");
        }
        let why = reserved_id_refused();
        assert_eq!(why, "dev.pill and ids starting dev.pill. are pill's own: give your plugin an id of your own");
    }

    fn v(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    /// One rule for every reader: an interpreter runs only its pinned
    /// `./script` or Python's `-m module` (never a stdlib code runner); its
    /// pinned words, family and isolation flags follow from it alone.
    #[test]
    fn an_interpreter_is_pinned_only_by_a_package_script_or_a_python_module() {
        assert!(pins_script("node", &v(&["./server.js"])) && pins_script("python3", &v(&["./main.py", "--x"])));
        assert!(pins_script("python3.12", &v(&["-m", "my_mod.cli"])) && pins_script("pypy3", &v(&["-m", "_tool"])));
        for (program, args) in [
            ("python3", v(&["-m", "pdb"])),
            ("python3", v(&["-m", "http.server"])),
            ("python3", v(&["-m", "json.tool"])),
            ("python3", v(&["-m", "1mod"])),
            ("python3", v(&["-m", "a..b"])),
            ("python3", v(&["-m"])),
            ("python3", v(&["-c", "print(1)"])),
            ("python3", Vec::new()),
            ("node", v(&["-m", "x"])),
            ("node", v(&["-e", "1"])),
            ("node", v(&["./"])),
            ("node", v(&["./../x.js"])),
            ("node", v(&["./a/./b.js"])),
            ("node", v(&["./a b.js"])),
            ("node", v(&["./a\\b.js"])),
            ("node", v(&["main.js"])),
        ] {
            assert!(!pins_script(program, &args), "{program} {args:?}");
        }
        assert_eq!(pinned_len(true, &v(&["./s.js", "x"])), 1);
        assert_eq!(pinned_len(true, &v(&["-m", "mod", "x"])), 2);
        assert_eq!(pinned_len(true, &v(&["-jar", "./t.jar", "x"])), 2);
        assert_eq!(pinned_len(true, &v(&["-jar"])), 1);
        assert_eq!(pinned_len(false, &v(&["./s.js"])), 0);
        assert_eq!(pinned_len(true, &v(&["-e"])), 0);
        assert_eq!(interpreter_family("/usr/bin/pypy3"), "python");
        assert_eq!(interpreter_family("nodejs"), "node");
        assert_eq!(interpreter_family("node-20"), "node");
        assert_ne!(interpreter_family("deno"), interpreter_family("node"));
        assert_eq!(interpreter_isolation("python", 1), v(&["-s"]));
        assert_eq!(interpreter_isolation("python", 2), v(&["-I"]));
        assert_eq!(interpreter_isolation("deno", 1), v(&["run", "--no-config"]));
        assert_eq!(interpreter_isolation("rscript", 1), v(&["--no-init-file", "--no-environ"]));
        assert!(interpreter_isolation("node", 1).is_empty());
        assert!(is_shell("bash") && is_shell("/usr/bin/env") && is_shell("npx") && is_shell("run.sh") && !is_shell("node"));
        assert!(is_interpreter("node") && is_interpreter("python3.12") && !is_interpreter("gh"));
    }

    /// Review 1 (r3) M2: a sign-in at a terminal is its own feature, never
    /// said by every machine, and needed by any run that says `terminal`
    /// (one-shot or live), never by one that does not.
    #[test]
    fn a_sign_in_at_a_terminal_is_its_own_feature() {
        assert!(!crate::wire::WIRE_FEATURES.contains(&INTEGRATION_OWNER_STEP_TERMINAL_FEATURE), "said only by a node that can open one");
        // Uber sign-in P1: a hub takes it from a node that says it, never
        // dropping it at the handshake and calling a current node outdated.
        assert!(crate::wire::HOST_FEATURES.contains(&INTEGRATION_OWNER_STEP_TERMINAL_FEATURE));
        assert!(crate::wire::known_features().contains(&INTEGRATION_OWNER_STEP_TERMINAL_FEATURE));
        assert_eq!(crate::version::intersect_features(&crate::wire::known_features(), &[INTEGRATION_OWNER_STEP_TERMINAL_FEATURE]), vec![INTEGRATION_OWNER_STEP_TERMINAL_FEATURE.to_owned()]);
        let run = IntegrationRunSpec { integration_id: "uber".into(), profile: "personal".into(), program: "uber".into(), argv: vec!["login".into()], ..IntegrationRunSpec::default() };
        let at = IntegrationRunSpec { terminal: true, ..run.clone() };
        for op in [IntegrationOp::OwnerStep { run: at.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None }, IntegrationOp::OwnerStepStart { session_id: "ostep_01".into(), run: at, step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false }] {
            assert!(op.needs_owner_step_terminal_feature(), "{op:?}");
        }
        for op in [
            IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None },
            IntegrationOp::OwnerStepStart { session_id: "ostep_01".into(), run, step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false },
            IntegrationOp::OwnerStepPoll { session_id: "ostep_01".into(), after_seq: 0, wait_ms: 0 },
            IntegrationOp::OwnerStepCancel { session_id: "ostep_01".into() },
        ] {
            assert!(!op.needs_owner_step_terminal_feature(), "{op:?}");
        }
    }

    /// NI-W1: a web deploy's promotion ask and its rollback are the owner's
    /// own setup steps, each once, never a record command.
    #[test]
    fn a_web_deploys_promotion_and_rollback_are_the_owners_unrecorded_steps() {
        for name in [WEB_DEPLOY_PROMOTE_ASK_COMMAND, WEB_DEPLOY_ROLLBACK_COMMAND] {
            assert!(UNRECORDED_SETUP_COMMANDS.contains(&name) && UNRECORDED_INTEGRATION_COMMANDS.contains(&name), "{name}");
            assert!(name.starts_with("integration.web_deploy_"), "{name}");
        }
        assert_ne!(WEB_DEPLOY_PROMOTE_ASK_COMMAND, WEB_DEPLOY_ROLLBACK_COMMAND);
    }

    /// §15.3: a live sign-in's contract: its feature always said, its three
    /// commands the hub's own (each a setup step in a task of its own), its
    /// orders and answers on the wire, and only to a node that says it.
    #[test]
    fn a_live_sign_in_session_is_its_own_feature_and_the_hubs_own_commands() {
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_OWNER_STEP_STREAM_FEATURE));
        for name in [OWNER_STEP_COMMAND, OWNER_STEP_START_COMMAND, OWNER_STEP_POLL_COMMAND, OWNER_STEP_CANCEL_COMMAND] {
            assert!(UNRECORDED_SETUP_COMMANDS.contains(&name) && UNRECORDED_INTEGRATION_COMMANDS.contains(&name), "{name}");
        }
        let mut all = UNRECORDED_INTEGRATION_COMMANDS.to_vec();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), UNRECORDED_INTEGRATION_COMMANDS.len(), "each once");
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "default".into(), program: "gh".into(), argv: vec!["auth".into(), "login".into()], ..IntegrationRunSpec::default() };
        let start = IntegrationOp::OwnerStepStart { session_id: "ostep_01".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: OWNER_STEP_SESSION_MAX_MS, stdin_pipe: false };
        let said = serde_json::to_value(&start).unwrap();
        assert_eq!((said["op"].as_str(), said["session_id"].as_str(), said["step"].as_str()), (Some("owner_step_start"), Some("ostep_01"), Some("login")));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), start);
        let poll: IntegrationOp = serde_json::from_value(json!({ "op": "owner_step_poll", "session_id": "ostep_01" })).unwrap();
        assert_eq!(poll, IntegrationOp::OwnerStepPoll { session_id: "ostep_01".into(), after_seq: 0, wait_ms: 0 });
        let cancel = IntegrationOp::OwnerStepCancel { session_id: "ostep_01".into() };
        for op in [&start, &poll, &cancel] {
            assert!(op.needs_owner_step_stream_feature(), "{op:?}");
        }
        assert!(!IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None }.needs_owner_step_stream_feature());
        // A sign-out session needs what the one-shot sign-out needs.
        assert!(IntegrationOp::OwnerStepStart { session_id: "x".into(), run: run.clone(), step: OwnerStep::Logout, timeout_ms: 1, stdin_pipe: false }.needs_runtime_v3_feature());
        assert!(!start.needs_runtime_v3_feature() && !start.needs_sandbox_feature());
        let events = IntegrationResult::OwnerStepEvents {
            session_id: "ostep_01".into(),
            state: OwnerStepSessionState::Running,
            seq: 3,
            chunks: vec![OwnerStepChunk { seq: 3, stream: OwnerStepStream::Stderr, text: "Open https://github.com/login/device\n".into() }],
            parsed: OwnerStepParsed { device_code: Some("WXYZ-1234".into()), qr_seq: 0, ..OwnerStepParsed::default() },
            exit_code: None,
            error: None,
        };
        let said = serde_json::to_value(&events).unwrap();
        assert_eq!(said, json!({ "kind": "owner_step_events", "session_id": "ostep_01", "state": "running", "seq": 3, "chunks": [{ "seq": 3, "stream": "stderr", "text": "Open https://github.com/login/device\n" }], "parsed": { "device_code": "WXYZ-1234", "qr_seq": 0 } }));
        assert_eq!(serde_json::from_value::<IntegrationResult>(said).unwrap(), events);
        for (state, word, ended) in [
            (OwnerStepSessionState::Running, "running", false),
            (OwnerStepSessionState::Done, "done", true),
            (OwnerStepSessionState::Failed, "failed", true),
            (OwnerStepSessionState::Expired, "expired", true),
            (OwnerStepSessionState::Cancelled, "cancelled", true),
        ] {
            assert_eq!((serde_json::to_value(state).unwrap(), state.as_str(), state.is_terminal()), (json!(word), word, ended));
        }
        // An older node reads a session's order as one it does not know.
        assert!(owner_step_session_id_check("ostep_01abc").is_ok());
        let long = "x".repeat(OWNER_STEP_SESSION_ID_MOST + 1);
        for bad in ["", "../x", "a b", "ostep_\u{0}", long.as_str()] {
            assert!(owner_step_session_id_check(bad).is_err(), "{bad:?}");
        }
    }

    /// Telegram sign-in (`#53416`): a prompt's answer is the hub's own
    /// command, its order goes only to a node that says it, and its value is
    /// never printed.
    #[test]
    fn a_sessions_input_is_its_own_feature_and_never_prints_its_value() {
        assert_eq!((INTEGRATION_TELEGRAM_AUTH_FEATURE, INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE), ("integration_telegram_auth", "integration_telegram_default_app"));
        assert!(UNRECORDED_SETUP_COMMANDS.contains(&OWNER_STEP_INPUT_COMMAND) && UNRECORDED_INTEGRATION_COMMANDS.contains(&OWNER_STEP_INPUT_COMMAND));
        let op = IntegrationOp::OwnerStepInput { session_id: "ostep_01".into(), kind: OwnerStepPromptKind::Password, value: SecretString::new("hunter2-cloud") };
        assert!(!format!("{op:?}").contains("hunter2"), "{op:?}");
        let said = serde_json::to_value(&op).unwrap();
        assert_eq!(said, json!({ "op": "owner_step_input", "session_id": "ostep_01", "kind": "password", "value": "hunter2-cloud" }));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), op);
        assert!(op.needs_owner_step_stream_feature() && op.needs_telegram_auth_feature() && !op.needs_telegram_default_app_feature());
        assert_eq!(serde_json::to_value(IntegrationResult::OwnerStepInputAccepted { session_id: "ostep_01".into() }).unwrap(), json!({ "kind": "owner_step_input_accepted", "session_id": "ostep_01" }));

        let run = |telegram_auth| IntegrationRunSpec { integration_id: "telegram".into(), profile: "default".into(), program: "telegram-mcp".into(), telegram_auth, ..IntegrationRunSpec::default() };
        let signs_in = Some(TelegramAuthRun { mode: TelegramAuthMode::Phone });
        let start = |auth| IntegrationOp::OwnerStepStart { session_id: "ostep_01".into(), run: run(auth), step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
        assert!(!start(None).needs_telegram_auth_feature() && !start(None).needs_telegram_default_app_feature());
        assert!(start(signs_in).needs_telegram_auth_feature() && start(signs_in).needs_telegram_default_app_feature());
        let out = IntegrationOp::OwnerStep { run: run(signs_in), step: OwnerStep::Logout, timeout_ms: 1, code: None };
        assert!(out.needs_telegram_auth_feature() && !out.needs_telegram_default_app_feature(), "a sign-out needs no app");
        // Left out of every other run on the wire.
        assert!(serde_json::to_value(run(None)).unwrap().get("telegram_auth").is_none());
        assert_eq!(serde_json::to_value(run(signs_in)).unwrap()["telegram_auth"], json!({ "mode": "phone" }));
    }

    #[test]
    fn a_prompts_answer_is_one_bounded_line_never_said_back() {
        use OwnerStepPromptKind::{Code, Password, Phone};
        for (kind, value) in [(Phone, "+372 5555 0100"), (Phone, "(555) 010-0100"), (Code, "12345"), (Password, "pass word \u{e9}"), (Password, " lead")] {
            assert_eq!(owner_step_input_check(kind, value), Ok(()), "{kind:?}");
        }
        let long = "s3cret".repeat(100);
        for (kind, value) in [(Code, ""), (Password, "   "), (Password, long.as_str()), (Code, "s3cret\n1"), (Code, "s3cret\r"), (Password, "s3cret\0"), (Phone, "s3cret"), (Phone, "123"), (Phone, "12+345678"), (Phone, "123456789012345678901")] {
            let why = owner_step_input_check(kind, value).unwrap_err();
            assert!(!why.contains("s3cret") && !why.contains("12+345678"), "{why}");
        }
        assert_eq!(owner_step_input_check(Password, &"x".repeat(OWNER_STEP_INPUT_MOST)), Ok(()));
        assert!(owner_step_input_check(Password, &"x".repeat(OWNER_STEP_INPUT_MOST + 1)).is_err());
    }

    #[test]
    fn a_prompt_is_cleaned_and_replaces_the_qr() {
        let token = "tg://login?token=AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA";
        assert!(telegram_login_url(token));
        for bad in ["tg://login?token=short", "tg://login?token=AQIDBAUG%20", "tg://login?token=AQIDBAUGBwg&x=1", "tg://resolve?domain=x", "https://t.me/login?token=AQIDBAUGBwg", "tg://login?token=AQIDBAUGBwg\n"] {
            assert!(!telegram_login_url(bad), "{bad:?}");
        }
        assert!(!telegram_login_url(&format!("tg://login?token={}", "a".repeat(257))));
        let qr = OwnerStepParsed { qr_data: Some(token.into()), qr_seq: 1, expires_in_secs: Some(30), ..OwnerStepParsed::default() }.checked();
        assert_eq!((qr.qr_data.as_deref(), qr.expires_in_secs), (Some(token), Some(30)));
        let prompt = OwnerStepPrompt { kind: OwnerStepPromptKind::Password, seq: 2, hint: Some("\u{1b}[31mmy\u{202e} dog\n".into()), delivery: Some(" \n ".into()), error: Some("x".repeat(5_000)) };
        let asked = OwnerStepParsed { qr_data: Some(token.into()), prompt: Some(prompt), ..OwnerStepParsed::default() }.checked();
        assert_eq!(asked.qr_data, None, "never a QR beside a prompt");
        let prompt = asked.prompt.unwrap();
        assert_eq!((prompt.hint.as_deref(), prompt.delivery, prompt.error.map(|e| e.chars().count())), (Some("my dog"), None, Some(OWNER_STEP_PROMPT_TEXT_MOST)));
        // An older hub's or node's answer reads as ever.
        assert_eq!(serde_json::from_value::<OwnerStepParsed>(json!({ "qr_seq": 0 })).unwrap(), OwnerStepParsed::default());
        assert_eq!(serde_json::to_value(OwnerStepParsed::default()).unwrap(), json!({ "qr_seq": 0 }));
    }

    #[test]
    fn a_telegram_apps_id_and_hash_are_checked() {
        assert!(telegram_api_id_ok("123") && telegram_api_id_ok("123456789012"));
        assert!(!telegram_api_id_ok("12") && !telegram_api_id_ok("1234567890123") && !telegram_api_id_ok("12a4") && !telegram_api_id_ok(""));
        assert!(telegram_api_hash_ok(&"0a".repeat(16)));
        assert!(!telegram_api_hash_ok(&"0A".repeat(16)) && !telegram_api_hash_ok("abc") && !telegram_api_hash_ok(&"0g".repeat(16)) && !telegram_api_hash_ok(""));
    }

    /// A sign-in finished with a pasted code: its feature always said, its
    /// command the hub's own, every order that carries or waits for one held
    /// to it, and the code never printed nor sent where there is none.
    #[test]
    fn a_pasted_sign_in_code_is_its_own_feature_and_never_printed() {
        assert_eq!(INTEGRATION_OWNER_STEP_INPUT_FEATURE, "integration_owner_step_input");
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_OWNER_STEP_INPUT_FEATURE) && crate::wire::known_features().contains(&INTEGRATION_OWNER_STEP_INPUT_FEATURE));
        assert!(crate::client::CLIENT_FEATURES.contains(&INTEGRATION_OWNER_STEP_INPUT_FEATURE), "a screen offers such a way only on a hub that says so");
        assert_eq!(OWNER_STEP_INPUT_COMMAND, "integration.owner_step_input");
        assert!(UNRECORDED_SETUP_COMMANDS.contains(&OWNER_STEP_INPUT_COMMAND) && UNRECORDED_INTEGRATION_COMMANDS.contains(&OWNER_STEP_INPUT_COMMAND));
        assert_eq!(OwnerStep::LoginComplete.key(), "login_complete_args");
        const CODE: &str = "4/0AbCd-EfGh_1234567890";
        let run = IntegrationRunSpec { integration_id: "firebase".into(), profile: "default".into(), program: "firebase".into(), argv: vec!["login".into(), OWNER_STEP_CODE_ARG.into()], ..IntegrationRunSpec::default() };
        let start = |stdin_pipe: bool| IntegrationOp::OwnerStepStart { session_id: "ostep_01".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, stdin_pipe };
        let input = IntegrationOp::OwnerStepCode { session_id: "ostep_01".into(), code: SecretString::new(CODE) };
        let complete = IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::LoginComplete, timeout_ms: 1, code: Some(SecretString::new(CODE)) };
        for op in [&start(true), &input, &complete, &IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::LoginComplete, timeout_ms: 1, code: None }, &IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, code: Some(SecretString::new(CODE)) }] {
            assert!(op.needs_owner_step_input_feature(), "{op:?}");
            assert!(!format!("{op:?}").contains(CODE), "never printed");
            assert_eq!(&serde_json::from_value::<IntegrationOp>(serde_json::to_value(op).unwrap()).unwrap(), op);
        }
        assert!(input.needs_owner_step_stream_feature() && !complete.needs_owner_step_stream_feature());
        // What an older hub sends is read as before, and what an older node
        // reads is as it was.
        for op in [start(false), IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None }] {
            assert!(!op.needs_owner_step_input_feature(), "{op:?}");
            let said = serde_json::to_value(&op).unwrap();
            assert!(said.get("stdin_pipe").is_none() && said.get("code").is_none(), "{said}");
            assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), op);
        }
        let taken = IntegrationResult::OwnerStepInputAccepted { session_id: "ostep_01".into() };
        assert_eq!(serde_json::to_value(&taken).unwrap(), json!({ "kind": "owner_step_input_accepted", "session_id": "ostep_01" }));
    }

    #[test]
    fn a_pasted_code_is_one_plain_word_and_never_a_flag() {
        for ok in ["4/0AbCd-EfGh_1", "x", "a".repeat(OWNER_STEP_PASTED_CODE_MOST).as_str()] {
            assert_eq!(owner_step_code_check(ok, true), Ok(()));
        }
        assert_eq!(owner_step_code_check("-abc", false), Ok(()), "one line on a pipe is no flag");
        assert!(owner_step_code_check("-abc", true).is_err() && owner_step_code_check("--reauth", true).is_err());
        let long = "a".repeat(OWNER_STEP_PASTED_CODE_MOST + 1);
        for bad in ["", " ", "a b", "a\nb", "a\tb", "a\u{0}b", "a\u{1b}[2J", "a\u{a0}b", "a\u{2028}b", long.as_str()] {
            let why = owner_step_code_check(bad, false).unwrap_err();
            assert!(bad.trim().is_empty() || !why.contains(bad), "never said back: {why}");
        }
        assert_eq!(owner_step_code_slot(&argv_of(&["login", "{code}"])), Ok((1, false)));
        assert_eq!(owner_step_code_slot(&argv_of(&["login", "--", "{code}"])), Ok((2, true)));
        assert_eq!(owner_step_code_slot(&argv_of(&["login", "{code}", "--"])), Ok((1, false)), "a `--` after it is no help");
        for bad in [&["login"][..], &["{code}", "{code}"], &["login", "--code={code}"], &[]] {
            assert!(owner_step_code_slot(&argv_of(bad)).is_err(), "{bad:?}");
        }
    }

    /// `gcloud auth login --no-launch-browser` (core 2026.12.17,
    /// `flow.py`): the page on standard error, the prompt on standard
    /// output with no line end. On a Compute Engine machine its warning
    /// comes first; an address in one is never the page to open.
    #[test]
    fn gclouds_sign_in_page_is_found_past_an_address_it_only_mentions() {
        const PAGE: &str = "https://accounts.google.com/o/oauth2/auth?response_type=code&client_id=32555940559.apps.googleusercontent.com&redirect_uri=https%3A%2F%2Fsdk.cloud.google.com%2Fauthcode.html&scope=openid+https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcloud-platform&state=WXYZ1234&prompt=consent&token_usage=remote&access_type=offline&code_challenge=abc-DEF_123&code_challenge_method=S256";
        let mut parser = OwnerStepParser::new();
        parser.feed_from(OwnerStepStream::Stderr, "WARNING: see https://cloud.google.com/sdk/docs/authorizing for more.\n");
        assert_eq!(parser.parsed().verification_uri, None, "a page of its docs is never one to sign in on");
        parser.feed_from(OwnerStepStream::Stderr, &format!("Go to the following link in your browser, and complete the sign-in prompts:\n\n    {PAGE}\n\n"));
        parser.feed_from(OwnerStepStream::Stdout, "Once finished, enter the verification code provided in your browser: ");
        assert_eq!(parser.parsed(), &OwnerStepParsed { verification_uri: Some(PAGE.into()), ..OwnerStepParsed::default() }, "its page alone: nothing in it reads as a device code");
        // Neither a later mention nor another sign-in page takes its place.
        assert!(!parser.feed_from(OwnerStepStream::Stderr, "Help: https://cloud.google.com/login-help\nOr https://accounts.example.com/login\n"));
        // Read in pieces, a line's address is replaced as more of it comes.
        let mut split = OwnerStepParser::new();
        split.feed(&PAGE[..60]);
        assert_eq!(split.parsed().verification_uri.as_deref(), Some(&PAGE[..60]));
        split.feed(&format!("{}\n", &PAGE[60..]));
        assert_eq!(split.parsed().verification_uri.as_deref(), Some(PAGE));
        // Both on one line: the sign-in page.
        assert_eq!(fed(&["Read https://docs.example.com/login or open https://example.com/oauth/authorize?x=1\n"]).parsed().verification_uri.as_deref(), Some("https://example.com/oauth/authorize?x=1"));
        // A page a tool's JSON gives is never replaced by one in prose.
        let json = fed(&["{\"verification_uri_complete\":\"https://link.example.com/device?code=ABCD\"}\n", &format!("{PAGE}\n")]);
        assert_eq!(json.parsed().verification_uri.as_deref(), Some("https://link.example.com/device?code=ABCD"));
        for page in ["https://github.com/login/device", "https://auth.firebase.tools/login?x=1", "https://example.com/start?response_type=code", "https://gitlab.com/oauth/authorize"] {
            assert_eq!(uri_rank(page, ""), UriRank::SignIn, "{page}");
        }
        for page in ["https://cloud.google.com/sdk/docs/authorizing", "https://docs.example.com/login", "https://example.com/docs/oauth", "https://example.com/logins", "https://example.com/?next=/login", "https://example.com/?next=/device", "https://example.com/home?back=/oauth/authorize", "https://example.com/?my_ticket=1", "https://example.com/#/login"] {
            assert_ne!(uri_rank(page, ""), UriRank::SignIn, "{page}");
        }
    }

    /// A program that listens on this machine's loopback for the browser:
    /// where, and the `state` it waits for, are read from its address whole,
    /// and its page is still the page to open.
    #[test]
    fn where_a_sign_ins_program_listens_is_read_from_its_address_whole() {
        const PAGE: &str = "https://auth.example.com/oauth2/authorize?client_id=cli&redirect_uri=http%3A%2F%2Flocalhost%3A8085%2Fcallback&code_challenge=abc&state=st%2D0123456789";
        let want = OwnerStepCallback { host: "localhost".into(), port: 8085, path: "/callback".into(), state: "st-0123456789".into() };
        let parsed = fed(&["Listening on http://localhost:8085\n", &format!("Open {PAGE}\n")]).parsed().clone();
        assert_eq!((parsed.callback.as_ref(), parsed.verification_uri.as_deref()), (Some(&want), Some(PAGE)));
        assert_eq!(parsed.clone().checked(), parsed, "the hub's own pass keeps it");
        assert!(!format!("{parsed:?}").contains("st-0123456789"), "{parsed:?}");
        // A letter at a time: never a part of its `state`.
        let mut slow = OwnerStepParser::new();
        for c in format!("{PAGE} and wait").chars() {
            slow.feed(&c.to_string());
            assert!(slow.parsed().callback.as_ref().is_none_or(|callback| *callback == want), "{:?}", slow.parsed().callback);
        }
        assert_eq!(slow.parsed().callback.as_ref(), Some(&want), "its line has not ended, the address has");
        assert_eq!(fed(&[&format!("{PAGE}\n"), "Help: https://docs.example.com/login\n"]).parsed().callback.as_ref(), Some(&want), "kept past an address that names none");
        let at = |redirect: &str, more: &str| OwnerStepCallback::of(&format!("https://auth.example.com/authorize?redirect_uri={redirect}{more}"));
        assert_eq!(at("http://127.0.0.1:1024", "&state=s").map(|at| (at.host, at.port, at.path)), Some(("127.0.0.1".into(), 1024, "/".into())));
        for (redirect, more) in [
            ("https%3A%2F%2Fapp.example.com%2Fcb", "&state=s"),
            ("https%3A%2F%2Flocalhost%3A8085%2F", "&state=s"),
            ("http%3A%2F%2F192.168.1.4%3A8085%2F", "&state=s"),
            ("http%3A%2F%2Flocalhost.example.com%3A8085%2F", "&state=s"),
            ("http%3A%2F%2F%5B%3A%3A1%5D%3A8085%2F", "&state=s"),
            ("http%3A%2F%2Flocalhost%2Fcb", "&state=s"),
            ("http%3A%2F%2Flocalhost%3A1023%2Fcb", "&state=s"),
            ("http%3A%2F%2Flocalhost%3A8085%2Fcb%3Fx%3D1", "&state=s"),
            ("http%3A%2F%2Flocalhost%3A8085%2Fcb%0D%0AX%3A1", "&state=s"),
            ("http%3A%2F%2Flocalhost%3A8085%2F%C3%A9", "&state=s"),
            ("http%3A%2F%2Flocalhost%3A8085%2Fcb", ""),
            ("http%3A%2F%2Flocalhost%3A8085%2Fcb", "&state="),
            ("http%3A%2F%2Flocalhost%3A8085%2Fcb", "&state=a&state=b"),
            ("http%3A%2F%2Flocalhost%3A8085%2Fcb", "&state=a%0Ab"),
            ("http%3A%2F%2Flocalhost%3A8085%2Fcb", "#state=s"),
            ("http%3A%2F%2Flocalhost%3A8085%2Fcb", "&state=s&redirect_uri=http%3A%2F%2Flocalhost%3A9%2F"),
        ] {
            assert_eq!(at(redirect, more), None, "{redirect}{more}");
        }
        assert_eq!(at("http%3A%2F%2Flocalhost%3A8085%2Fcb", &format!("&state={}", "s".repeat(CALLBACK_WORD_MOST + 1))), None);
        assert_eq!(OwnerStepCallback::of("http://auth.example.com/?redirect_uri=http://localhost:8085/&state=s"), None, "an https page alone");
        // A machine's own word is checked by the hub as what it read is.
        for bad in [OwnerStepCallback { host: "10.0.0.1".into(), ..want.clone() }, OwnerStepCallback { port: 80, ..want.clone() }, OwnerStepCallback { path: "/a b".into(), ..want.clone() }, OwnerStepCallback { path: "/a@b".into(), ..want.clone() }, OwnerStepCallback { path: "/a\\b".into(), ..want.clone() }, OwnerStepCallback { state: String::new(), ..want.clone() }] {
            assert_eq!(OwnerStepParsed { callback: Some(bad), ..OwnerStepParsed::default() }.checked().callback, None);
        }
        let before: OwnerStepParsed = serde_json::from_str("{}").unwrap();
        assert_eq!(before.callback, None, "a machine from before says none");
    }

    /// `firebase login --no-localhost` with no terminal (15.39.0,
    /// `commands/login.js`), word for word: its session ID alone on the line
    /// after next, its page, and no device code.
    #[test]
    fn firebases_session_id_and_its_page_are_found() {
        const PAGE: &str = "https://auth.firebase.tools/login?code_challenge=Zm9v-YmFy_baz&session=9f3a1c2d-1111-4222-8333-444455556666&attest=eyJhbGciOi";
        let out = format!("\nTo sign in to the Firebase CLI:\n\n1. Take note of your session ID:\n\n   \u{1b}[1m9F3A1\u{1b}[22m\n\n2. Visit the URL below on any device and follow the instructions to get your code:\n\n   {PAGE}\n\n3. Complete the login by running:\n\n   firebase login <authorizationCode>\n\n");
        let want = OwnerStepParsed { verification_uri: Some(PAGE.into()), session_hint: Some("9F3A1".into()), ..OwnerStepParsed::default() };
        assert_eq!(fed(&[&out]).parsed(), &want);
        // A byte at a time: never a part of the session's name.
        let mut slow = OwnerStepParser::new();
        for c in strip_ansi(&out).chars() {
            slow.feed(&c.to_string());
            assert!(matches!(slow.parsed().session_hint.as_deref(), None | Some("9F3A1")), "{:?}", slow.parsed());
        }
        assert_eq!(slow.parsed(), &want);
        assert_eq!(want.clone().checked(), want, "the hub's own pass keeps both");
        assert_eq!(fed(&["Session ID: AB-12.\n"]).parsed().session_hint.as_deref(), Some("AB-12"));
        for none in ["session ID:\n\nnot a name at all\n", "session ID:\nabc\n", "session ID: abc\n", "9F3A1\n", "session ID:\n\nplease wait\n9F3A1\n"] {
            assert_eq!(fed(&[none]).parsed().session_hint, None, "{none:?}");
        }
        for bad in ["abc", "a b c d", "----", "<b>x</b>", "ABCDEFGHIJKLMNOPQ"] {
            assert_eq!(OwnerStepParsed { session_hint: Some(bad.into()), ..OwnerStepParsed::default() }.checked().session_hint, None, "{bad}");
        }
    }

    #[test]
    fn a_verification_page_is_https_alone() {
        assert_eq!(verification_uri_check("https://github.com/login/device").as_deref(), Some("https://github.com/login/device"));
        assert_eq!(verification_uri_check("HTTPS://microsoft.com/devicelogin).").as_deref(), Some("https://microsoft.com/devicelogin"));
        assert_eq!(verification_uri_check("https://login.example.com:8443/a?b=c#d").as_deref(), Some("https://login.example.com:8443/a?b=c#d"));
        for bad in [
            "http://github.com/login/device",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,x",
            "https://",
            "https://user:pw@evil.example/",
            "https://github.com@evil.example/",
            "https://exa mple.com/",
            "https://example.com/<script>",
            "https://ex\u{0430}mple.com/",
            "https://-bad.example/",
            "https://example.com:99999999/",
            "https://example.com:x/",
            "ftp://example.com",
            "//example.com",
        ] {
            assert_eq!(verification_uri_check(bad), None, "{bad}");
        }
        let long = format!("https://example.com/{}", "a".repeat(URL_MOST));
        assert_eq!(verification_uri_check(&long), None);
    }

    fn fed(pieces: &[&str]) -> OwnerStepParser {
        let mut parser = OwnerStepParser::new();
        for piece in pieces {
            parser.feed(&strip_ansi(piece));
        }
        parser
    }

    fn argv_of(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    /// A subcommand is read as the tier check reads it: flags and their
    /// values before it skipped, any case.
    #[test]
    fn a_subcommand_is_found_past_flags_before_it_as_the_tier_check_finds_it() {
        let create = ["spend-request", "create"];
        assert!(runs_subcommand(&argv_of(&["spend-request", "create", "--amount", "100"]), &create));
        assert!(runs_subcommand(&argv_of(&["--format", "json", "spend-request", "create", "--amount", "100"]), &create));
        assert!(runs_subcommand(&argv_of(&["--format=json", "Spend-Request", "CREATE"]), &create));
        assert!(!runs_subcommand(&argv_of(&["spend-request", "list"]), &create));
        assert!(!runs_subcommand(&argv_of(&["x", "spend-request", "create"]), &create), "a word that is no flag's value ends it");
        assert!(!runs_subcommand(&argv_of(&["spend-request"]), &create));
    }

    /// A flag is read in any spelling a CLI takes (kebab, camel, snake, any
    /// case), as `--flag value` or `--flag=value`, before a lone `--`.
    #[test]
    fn a_flag_is_read_in_kebab_camel_or_snake_case_before_a_lone_double_dash() {
        assert_eq!(flag_key("--paymentMethodId").as_deref(), Some("paymentmethodid"));
        assert_eq!(flag_key("--payment-method-id=x").as_deref(), Some("paymentmethodid"));
        assert_eq!(flag_key("--payment_method_id").as_deref(), Some("paymentmethodid"));
        assert_eq!((flag_key("--"), flag_key("-"), flag_key("word")), (None, None, None));
        let argv = argv_of(&["spend-request", "create", "--paymentMethodId", "csmrpd_a", "--outputFile=/tmp/x/c.json"]);
        assert!(names_flag(&argv, "--payment-method-id"));
        assert_eq!(flag_values(&argv, "--payment-method-id"), vec!["csmrpd_a"]);
        assert_eq!(output_file(&argv), Some("/tmp/x/c.json"));
        let after = argv_of(&["spend-request", "create", "--", "--payment-method-id", "csmrpd_a"]);
        assert!(!names_flag(&after, "--payment-method-id"), "a word after `--` is a word");
        assert!(output_file(&argv_of(&["--include", "card", "--", "--output-file", "/tmp/c.json"])).is_none());
        assert!(includes_card(&argv_of(&["--include", "card"])));
        assert!(includes_card(&argv_of(&["--Include=shipping,card"])));
        assert!(includes_card(&argv_of(&["--", "--include", "card"])), "asking for a card is read anywhere");
        assert!(!includes_card(&argv_of(&["--include", "shipping"])));
        for bad in ["", " ", "-", "-x", "/dev/stdout", "/dev/fd/1"] {
            assert!(!private_output_path_ok(bad), "{bad:?}");
        }
        assert!(private_output_path_ok("/tmp/x/card.json") && private_output_path_ok("card.json"));
    }

    /// Stripe Link's `link-cli auth login --format json`: a verification
    /// `phrase` (hyphens or single spaces between its words) and its
    /// `verification_url` / `verification_url_complete`, on one line or
    /// pretty printed over many, the complete page kept over the plain one
    /// in either order.
    #[test]
    fn stripe_links_phrase_and_its_pages_are_found_on_one_line_or_many() {
        let one = fed(&["{\"verification_url\":\"https://app.link.com/device\",\"verification_url_complete\":\"https://app.link.com/device?phrase=apple-banana\",\"phrase\":\"apple-banana-cherry\",\"expires_in\":300}\n"]);
        assert_eq!(one.parsed().device_code.as_deref(), Some("apple-banana-cherry"));
        assert_eq!(one.parsed().verification_uri.as_deref(), Some("https://app.link.com/device?phrase=apple-banana"));
        assert_eq!(one.parsed().expires_in_secs, Some(300));
        let many = fed(&["{\n", "  \"verification_url_complete\": \"https://app.link.com/device?phrase=x\",\n", "  \"verification_url\": \"https://app.link.com/device\",\n", "  \"phrase\": \" apple banana cherry \"\n", "}\n"]);
        assert_eq!(many.parsed().device_code.as_deref(), Some("apple banana cherry"), "trimmed, single spaces kept");
        assert_eq!(many.parsed().verification_uri.as_deref(), Some("https://app.link.com/device?phrase=x"), "a plain page after the complete one never replaces it");
        let plain_first = fed(&["{\n", "  \"verification_url\": \"https://app.link.com/device\",\n", "  \"verification_url_complete\": \"https://app.link.com/device?phrase=y\"\n", "}\n"]);
        assert_eq!(plain_first.parsed().verification_uri.as_deref(), Some("https://app.link.com/device?phrase=y"));
        // Never two spaces in a row, a control character, or a phrase of
        // nothing but spaces and hyphens.
        for bad in ["apple  banana", "apple\\tbanana", "- - -", "ab"] {
            let line = format!("{{\"phrase\":\"{bad}\"}}\n");
            let parser = fed(&[line.as_str()]);
            assert_eq!(parser.parsed().device_code, None, "{bad}");
        }
        assert!(code_ok("apple banana cherry") && code_ok("ABCD-EFGH"));
        assert!(!code_ok(" apple") && !code_ok("apple ") && !code_ok("apple  pie") && !code_ok("apple\u{7}pie"));
        let checked = OwnerStepParsed { device_code: Some("apple banana".into()), ..OwnerStepParsed::default() }.checked();
        assert_eq!(checked.device_code.as_deref(), Some("apple banana"), "the hub's own pass keeps a phrase");
    }

    /// Stripe Link's streaming sign-in, `auth login --interval 2
    /// --max-attempts 150 --format jsonl`: link-cli 1.7.1 prints each yield
    /// as it comes, one incur envelope a line (`{"type":"chunk","data":
    /// {...}}`), then `{"type":"done",...}` once polling ends. The first
    /// line alone gives the phrase and its page; the pending lines after it
    /// and the end keep them. The lines as the linux binary printed them on
    /// boat.dev (`job_01MA4CVQ2FQFD6TMMKFZGJ9J33`), phrase and folder changed.
    #[test]
    fn stripe_links_streamed_jsonl_sign_in_is_read_from_its_first_line() {
        let first = "{\"type\":\"chunk\",\"data\":{\"verification_url\":\"https://app.link.com/device/setup?code=fond-won-champ-praise\",\"phrase\":\"fond-won-champ-praise\",\"instruction\":\"Present the verification_url to the user and ask them to approve in the Link app. Polling has started automatically \u{2014} no further action needed.\"}}\n";
        let pending = "{\"type\":\"chunk\",\"data\":{\"authenticated\":false,\"credentials_path\":\"/tmp/p/session.json\",\"pending\":true,\"verification_url\":\"https://app.link.com/device/setup?code=fond-won-champ-praise\",\"phrase\":\"fond-won-champ-praise\"}}\n";
        let done = "{\"type\":\"done\",\"ok\":true,\"meta\":{\"command\":\"auth login\",\"duration\":\"4833ms\"}}\n";
        let shown = fed(&[first]);
        assert_eq!(shown.parsed().device_code.as_deref(), Some("fond-won-champ-praise"));
        assert_eq!(shown.parsed().verification_uri.as_deref(), Some("https://app.link.com/device/setup?code=fond-won-champ-praise"));
        let ended = fed(&[first, pending, pending, done]);
        assert_eq!(ended.parsed().device_code.as_deref(), Some("fond-won-champ-praise"));
        assert_eq!(ended.parsed().verification_uri.as_deref(), Some("https://app.link.com/device/setup?code=fond-won-champ-praise"));
        // incur's error envelope, as the pinned binary printed it when the
        // member denied the connection after the phrase, or when Link could
        // not be reached before one (boat.dev `job_01MA4E9KNHSNX52313RDP00P2B`):
        // its `"type"` and `"code"` are no prose prompt, so `UNKNOWN` is never
        // a phrase.
        let denied = "{\"type\":\"error\",\"ok\":false,\"error\":{\"code\":\"UNKNOWN\",\"message\":\"Authorization denied by user.\"}}\n";
        let refused = fed(&[first, pending, denied]);
        assert_eq!(refused.parsed().device_code.as_deref(), Some("fond-won-champ-praise"), "a denial keeps the phrase");
        assert_eq!(refused.parsed().verification_uri.as_deref(), Some("https://app.link.com/device/setup?code=fond-won-champ-praise"));
        assert_eq!(fed(&[denied]).parsed().device_code, None, "an error before any phrase gives none");
        // A phrase from JSON is never replaced by a code read from prose after it.
        let prose_after = fed(&[first, "Enter the code FDDKGCQAX to authenticate.\n"]);
        assert_eq!(prose_after.parsed().device_code.as_deref(), Some("fond-won-champ-praise"));
        // Prose alone still gives its code.
        assert_eq!(fed(&["Enter the code FDDKGCQAX to authenticate.\n"]).parsed().device_code.as_deref(), Some("FDDKGCQAX"));
    }

    #[test]
    fn a_device_code_its_page_and_its_time_are_found_as_each_tool_prints_them() {
        // GitHub's CLI: the code, then a prompt with no line end.
        let gh = fed(&["! First copy your one-time code: \u{1b}[1;33mWXYZ-1234\u{1b}[0m\n", "Press Enter to open https://github.com/login/device in your browser... "]);
        assert_eq!(gh.parsed().device_code.as_deref(), Some("WXYZ-1234"));
        assert_eq!(gh.parsed().verification_uri.as_deref(), Some("https://github.com/login/device"), "a line not ended yet is read for its address");
        // Azure's: a nine letter code after `code`, on a line saying to enter it.
        let az = fed(&["To sign in, use a web browser to open the page https://microsoft.com/devicelogin and enter the code FDDKGCQAX to authenticate.\n"]);
        assert_eq!((az.parsed().device_code.as_deref(), az.parsed().verification_uri.as_deref()), (Some("FDDKGCQAX"), Some("https://microsoft.com/devicelogin")));
        // A tool's JSON: `user_code`, the complete page over the plain one,
        // never a page in prose after it, and its time.
        let json = fed(&[
            "{\"verification_uri\":\"https:\\/\\/link.example.com\\/device\",\"verification_uri_complete\":\"https://link.example.com/device?code=ABCD\",\"user_code\":\"ABCD-EFGH\",\"expires_in\":600}\n",
            "Or open https://elsewhere.example.com/\n",
        ]);
        let parsed = json.parsed();
        assert_eq!((parsed.device_code.as_deref(), parsed.expires_in_secs), (Some("ABCD-EFGH"), Some(600)));
        assert_eq!(parsed.verification_uri.as_deref(), Some("https://link.example.com/device?code=ABCD"));
        // A code split across two pieces is read once it is whole.
        let split = fed(&["your code: WXYZ-", "5678\n"]);
        assert_eq!(split.parsed().device_code.as_deref(), Some("WXYZ-5678"));
        // Never an address that is not https, never a word that is no code.
        let none = fed(&["Open http://github.com/login/device or javascript:alert(1)\n", "Error code ENOENT\n", "the code is lowercase-only\n"]);
        assert_eq!(none.parsed(), &OwnerStepParsed::default());
        assert_eq!(fed(&["It expires in 5 minutes\n"]).parsed().expires_in_secs, Some(300));
    }

    fn qr(rows: usize, row: &str) -> String {
        std::iter::repeat_n(row, rows).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_qr_is_shown_when_drawn_whole_and_each_new_one_counts_up() {
        const A: &str = "█▀▀▀▀▀█ ▄▄ █▀▀▀▀▀█";
        const B: &str = "█▄▄▄▄▄█ ▀▀ █▄▄▄▄▄█";
        let mut parser = OwnerStepParser::new();
        // Seven rows are no QR yet; an eighth, then a line after it, is one.
        assert!(!parser.feed(&format!("{}\n", qr(7, A))));
        assert!(!parser.settle(), "seven rows are not a QR");
        assert!(parser.feed(&format!("{A}\nScan it with WhatsApp\n")));
        assert_eq!((parser.parsed().qr_seq, parser.parsed().qr_data.clone()), (1, Some(qr(8, A))));
        // Drawn again over it (the screen cleared), with nothing after:
        // shown once the output pauses, as a new one.
        assert!(!parser.feed(&strip_ansi(&format!("\u{1b}[2J\u{1b}[H{}\n", qr(9, B)))));
        assert!(parser.settle());
        assert_eq!((parser.parsed().qr_seq, parser.parsed().qr_data.clone()), (2, Some(qr(9, B))));
        // A row more of the same QR keeps its number; settling again changes nothing.
        assert!(!parser.feed(&format!("{B}\n")));
        assert!(parser.settle());
        assert_eq!((parser.parsed().qr_seq, parser.parsed().qr_data.clone()), (2, Some(qr(10, B))));
        assert!(!parser.settle());
        // Blank lines inside a QR are kept; one at its end is not.
        let mut blank = OwnerStepParser::new();
        blank.feed(&format!("{}\n\n{}\n\ndone\n", qr(4, A), qr(4, A)));
        assert_eq!(blank.parsed().qr_data.as_deref(), Some(format!("{}\n\n{}", qr(4, A), qr(4, A)).as_str()));
        // A QR the output ends on is shown at its end.
        let mut last = OwnerStepParser::new();
        last.feed(&qr(8, B));
        assert!(last.finish());
        assert_eq!(last.parsed().qr_seq, 1);
        // Block art mixed with words is no QR's row.
        assert!(!qr_line("████████ loading") && qr_line("  █▀▀▀▀▀█ ▄▄ █▀▀▀▀▀█  "));
        // The hub's check keeps a real QR and drops anything else.
        let checked = OwnerStepParsed { qr_data: Some(qr(8, A)), qr_seq: 1, ..OwnerStepParsed::default() }.checked();
        assert_eq!(checked.qr_data, Some(qr(8, A)));
        let mixed = OwnerStepParsed { qr_data: Some(format!("{}\n<script>", qr(8, A))), ..OwnerStepParsed::default() }.checked();
        assert_eq!(mixed.qr_data, None);
    }

    /// Review 1 P1-1: `wacli auth --qr-format text` prints the QR's payload,
    /// one line for each code (`fmt.Fprintln(stdout, code)` in v0.28.0): each
    /// new one is a new QR, the same one again is not.
    #[test]
    fn a_qr_printed_as_its_payload_is_shown_and_each_new_one_counts_up() {
        const FIRST: &str = "2@QnL5eFm3Zx8vR2kT9pYw1sDcHgJ4aB7u,ZmFrZS1ub2lzZS1rZXktb25lLWZvci10ZXN0cw==,aWRlbnRpdHkta2V5LWZvci10ZXN0cy0xMjM0NTY=,YWR2LXNlY3JldC1vbmU=";
        const SECOND: &str = "2@Wq9Lr4Tn2Vx7Bc5Mz1Kd8Hs3Fg6Jp0Ya,ZmFrZS1ub2lzZS1rZXktb25lLWZvci10ZXN0cw==,aWRlbnRpdHkta2V5LWZvci10ZXN0cy0xMjM0NTY=,YWR2LXNlY3JldC1vbmU=";
        assert!(qr_payload(FIRST) && qr_payload(SECOND));
        for bad in ["2@onlytwo,parts", "x@a,b,c", "2@a,,c", "2@a,b,c d", "2@a,b,c\u{0}", "@a,b,c", "2@a;b;c", "2@ä,b,c"] {
            assert!(!qr_payload(bad), "{bad:?}");
        }
        assert!(!qr_payload(&format!("2@{},b,c", "a".repeat(OWNER_STEP_QR_PAYLOAD_MOST))), "never longer than its cap");
        let mut parser = OwnerStepParser::new();
        // Not yet a line of its own: not a QR yet.
        assert!(!parser.feed(&FIRST[..20]));
        assert!(parser.feed(&format!("{}\n", &FIRST[20..])));
        assert_eq!((parser.parsed().qr_seq, parser.parsed().qr_data.as_deref()), (1, Some(FIRST)));
        assert_eq!(parser.parsed().device_code, None, "a payload's base64 is never read as a code");
        assert!(!parser.feed(&format!("{FIRST}\n")), "the same payload again is the same QR");
        assert!(parser.feed(&format!("  {SECOND}  \n")));
        assert_eq!((parser.parsed().qr_seq, parser.parsed().qr_data.as_deref()), (2, Some(SECOND)));
        // The hub keeps a payload, and drops a line that is not one.
        let kept = OwnerStepParsed { qr_data: Some(SECOND.into()), qr_seq: 2, ..OwnerStepParsed::default() }.checked();
        assert_eq!(kept.qr_data.as_deref(), Some(SECOND));
        for bad in ["2@a,b", "<svg onload=x>", "2@a,b,c\n2@d,e,f"] {
            assert_eq!(OwnerStepParsed { qr_data: Some(bad.into()), ..OwnerStepParsed::default() }.checked().qr_data, None, "{bad:?}");
        }
        // Block art is held to its bytes as well as its lines.
        let wide = std::iter::repeat_n("█".repeat(1200), 8).collect::<Vec<_>>().join("\n");
        assert_eq!(OwnerStepParsed { qr_data: Some(wide), ..OwnerStepParsed::default() }.checked().qr_data, None, "a QR of more than 16 KiB");
    }

    /// `itm_01MA7KBN3MNKNZXSTJW38FBPSA`: `wacli` v0.28.0 prints each code as
    /// WhatsApp's universal link (`https://wa.me/settings/linked_devices#2@...`),
    /// refreshed about every 60s. Each is a QR (kept whole, so the phone opens
    /// it in WhatsApp), never the page to type a code on; no other address is.
    #[test]
    fn a_whatsapp_universal_link_qr_is_shown_and_each_refresh_counts_up() {
        const FIRST: &str = "https://wa.me/settings/linked_devices#2@QnL5eFm3Zx8vR2kT9pYw1sDcHgJ4aB7u,ZmFrZS1ub2lzZS1rZXktb25lLWZvci10ZXN0cw==,aWRlbnRpdHkta2V5LWZvci10ZXN0cy0xMjM0NTY=,YWR2LXNlY3JldC1vbmU=,9";
        const SECOND: &str = "https://wa.me/settings/linked_devices#2@Wq9Lr4Tn2Vx7Bc5Mz1Kd8Hs3Fg6Jp0Ya,ZmFrZS1ub2lzZS1rZXktb25lLWZvci10ZXN0cw==,aWRlbnRpdHkta2V5LWZvci10ZXN0cy0xMjM0NTY=,YWR2LXNlY3JldC1vbmU=,9";
        assert!(qr_payload(FIRST) && qr_payload(SECOND));
        let payload = FIRST.strip_prefix(WHATSAPP_LINK_QR_PREFIX).unwrap();
        for bad in [
            "https://wa.me/settings/linked_devices#".to_owned(),
            "https://wa.me/settings/linked_devices#2@a,b".to_owned(),
            format!("http://wa.me/settings/linked_devices#{payload}"),
            format!("https://evil.example/settings/linked_devices#{payload}"),
            format!("https://wa.me.evil.example/settings/linked_devices#{payload}"),
            format!("https://wa.me/settings/linked_devices/#{payload}"),
            format!("https://wa.me/settings/linked_devices?x=1#{payload}"),
            format!("HTTPS://WA.ME/settings/linked_devices#{payload}"),
            format!("https://wa.me/settings/linked_devices#{payload} extra"),
            format!("https://wa.me/settings/linked_devices#{payload}\u{7}"),
            format!("https://wa.me/settings/linked_devices# {payload}"),
            format!("Open https://wa.me/settings/linked_devices#{payload}"),
            format!("javascript:alert(1)//{payload}"),
        ] {
            assert!(!qr_payload(&bad), "{bad:?}");
        }
        assert!(!qr_payload(&format!("{WHATSAPP_LINK_QR_PREFIX}2@{},b,c", "a".repeat(OWNER_STEP_QR_PAYLOAD_MOST - WHATSAPP_LINK_QR_PREFIX.len()))), "the link counts toward the cap");
        // As `wacli auth --qr-format text` prints it: a log line on stderr,
        // the link on stdout, then a refresh a minute on.
        let mut parser = OwnerStepParser::new();
        parser.feed_from(OwnerStepStream::Stderr, "Starting authentication...\n");
        // Half a line yet: nothing, and never the page to type a code on.
        assert!(!parser.feed_from(OwnerStepStream::Stdout, &FIRST[..60]));
        assert_eq!(parser.parsed(), &OwnerStepParsed::default());
        assert!(parser.feed_from(OwnerStepStream::Stdout, &format!("{}\n", &FIRST[60..])));
        assert_eq!((parser.parsed().qr_seq, parser.parsed().qr_data.as_deref()), (1, Some(FIRST)));
        assert_eq!(parser.parsed().verification_uri, None, "the link is a QR, never the page to type a code on");
        assert_eq!(parser.parsed().device_code, None);
        assert!(!parser.feed_from(OwnerStepStream::Stdout, &format!("{FIRST}\n")), "the same link again is the same QR");
        assert!(parser.feed_from(OwnerStepStream::Stdout, &format!("{SECOND}\r\n")));
        assert_eq!((parser.parsed().qr_seq, parser.parsed().qr_data.as_deref()), (2, Some(SECOND)));
        assert_eq!(parser.parsed().verification_uri, None);
        // The hub keeps the link whole; any other address it drops.
        let kept = OwnerStepParsed { qr_data: Some(SECOND.into()), qr_seq: 2, ..OwnerStepParsed::default() }.checked();
        assert_eq!(kept.qr_data.as_deref(), Some(SECOND));
        for bad in [format!("https://evil.example/#{payload}"), format!("{FIRST}\n{SECOND}"), "https://wa.me/settings/linked_devices#<svg>".to_owned()] {
            assert_eq!(OwnerStepParsed { qr_data: Some(bad.clone()), ..OwnerStepParsed::default() }.checked().qr_data, None, "{bad:?}");
        }
    }

    /// Review 1 note 2: a WhatsApp link that arrives in pieces is never kept
    /// as a page to open, even when a piece ends inside its prefix: the QR's
    /// payload clears it as it lands.
    #[test]
    fn a_whatsapp_link_read_in_part_is_never_kept_as_a_page() {
        let link = format!("{WHATSAPP_LINK_QR_PREFIX}2@AbCdEf,GhIjKl,MnOpQr,StUvWx,9");
        assert!(qr_payload(&link));
        for cut in [10, 20, WHATSAPP_LINK_QR_PREFIX.len() - 3, WHATSAPP_LINK_QR_PREFIX.len() + 4] {
            let mut parser = OwnerStepParser::new();
            parser.feed(&link[..cut]);
            parser.feed(&format!("{}\n", &link[cut..]));
            assert_eq!(parser.parsed().verification_uri, None, "cut at {cut}");
            assert_eq!((parser.parsed().qr_seq, parser.parsed().qr_data.as_deref()), (1, Some(link.as_str())), "cut at {cut}");
        }
    }

    /// Review 1 Minor 1: a line one output has not ended is never joined to
    /// the other's, so a QR's first row printed after a prompt on the other
    /// stream is kept.
    #[test]
    fn each_output_is_read_as_a_stream_of_its_own() {
        const A: &str = "█▀▀▀▀▀█ ▄▄ █▀▀▀▀▀█";
        let mut parser = OwnerStepParser::new();
        parser.feed_from(OwnerStepStream::Stderr, "Press Enter to continue... ");
        parser.feed_from(OwnerStepStream::Stdout, &format!("{}\n", qr(8, A)));
        assert!(parser.settle(), "the QR's eight rows on stdout are whole, whatever stderr has not ended");
        assert_eq!(parser.parsed().qr_data, Some(qr(8, A)));
        parser.feed_from(OwnerStepStream::Stdout, "your code: WXYZ-");
        parser.feed_from(OwnerStepStream::Stderr, "1234\n");
        assert_eq!(parser.parsed().device_code, None, "never joined across the two");
        parser.feed_from(OwnerStepStream::Stdout, "5678\n");
        assert_eq!(parser.parsed().device_code.as_deref(), Some("WXYZ-5678"));
    }

    /// Review 1 P2-2: an unpolled session waits five minutes, and once a code
    /// is shown, as long as the code works, never past a session's own end.
    #[test]
    fn an_unpolled_session_waits_as_long_as_its_code_works() {
        let none = OwnerStepParsed::default();
        assert_eq!(owner_step_idle_limit_ms(OWNER_STEP_IDLE_EXPIRE_MS, &none), 300_000);
        let coded = |secs: Option<u64>| OwnerStepParsed { device_code: Some("WXYZ-1234".into()), expires_in_secs: secs, ..OwnerStepParsed::default() };
        assert_eq!(owner_step_idle_limit_ms(OWNER_STEP_IDLE_EXPIRE_MS, &coded(None)), OWNER_STEP_SESSION_MAX_MS);
        assert_eq!(owner_step_idle_limit_ms(OWNER_STEP_IDLE_EXPIRE_MS, &coded(Some(600))), 600_000);
        assert_eq!(owner_step_idle_limit_ms(OWNER_STEP_IDLE_EXPIRE_MS, &coded(Some(3600))), OWNER_STEP_SESSION_MAX_MS, "never past a session's end");
        assert_eq!(owner_step_idle_limit_ms(OWNER_STEP_IDLE_EXPIRE_MS, &coded(Some(60))), 300_000, "never shorter than the idle window");
        assert_eq!(owner_step_idle_limit_ms(1_000, &none), 1_000);
        // A page with no code (`flyctl auth login`) is approved elsewhere
        // just as a code is.
        let paged = |secs: Option<u64>| OwnerStepParsed { verification_uri: Some("https://fly.io/app/auth/cli/6f74".into()), expires_in_secs: secs, ..OwnerStepParsed::default() };
        assert_eq!(owner_step_idle_limit_ms(OWNER_STEP_IDLE_EXPIRE_MS, &paged(None)), OWNER_STEP_SESSION_MAX_MS);
        assert_eq!(owner_step_idle_limit_ms(OWNER_STEP_IDLE_EXPIRE_MS, &paged(Some(600))), 600_000);
        let qr = OwnerStepParsed { qr_data: Some("2@a,b,c".into()), qr_seq: 1, ..OwnerStepParsed::default() };
        assert_eq!(owner_step_idle_limit_ms(OWNER_STEP_IDLE_EXPIRE_MS, &qr), 300_000, "a QR is scanned with the screen in sight");
    }

    /// What one CLI printed, output by output, as the node reads it.
    fn read_cli(pieces: &[(OwnerStepStream, &str)]) -> OwnerStepParser {
        let mut parser = OwnerStepParser::new();
        for (stream, text) in pieces {
            parser.feed_from(*stream, &strip_ansi(text));
        }
        parser
    }

    /// `itm_01MAH8HM8XH85AXPADP0ZCZAZW`: the five hosting CLIs' own
    /// sign-ins, word for word as the pinned builds printed them on Linux
    /// (their ids and tokens are of sign-ins never approved, long over).
    #[test]
    fn five_hosting_clis_sign_in_pages_are_found_as_each_prints_them() {
        use OwnerStepStream::{Stderr, Stdout};
        // flyctl 0.5.33, `auth login` on pipes: a page, no code.
        let fly = read_cli(&[(Stderr, "Open this URL in a browser and approve the login:\n\n    https://fly.io/app/auth/cli/6f747376746e34757462706c6c7034773471746972367575616b776e78726877\n\nThis terminal is not interactive, so the code cannot be pasted here.\nThe login completes on its own once approved in a browser on this machine, within 15 minutes.\nKeep this command running until then. Agents: run it in the background, since command timeouts are usually shorter.\nIf the browser is on another machine, or this command was stopped, finish with: fly auth login --code <code shown after approving>\nThis command exits on its own once that succeeds.\n")]);
        assert_eq!(fly.parsed().verification_uri.as_deref(), Some("https://fly.io/app/auth/cli/6f747376746e34757462706c6c7034773471746972367575616b776e78726877"));
        assert_eq!(fly.parsed().device_code, None);

        // railway 5.81.1, `login --browserless` on pipes: a code, and the
        // page with it filled in, kept over the plain one after it.
        let railway = read_cli(&[(Stdout, "  \u{2192} A browser is available on this machine \u{2014} `railway login` without --browserless opens it directly and completes more reliably.\n\n  \u{2192} Sign in with one click:\n    https://railway.com/activate?user_code=LDDV-TBWG\n\n  \u{2192} Or go to https://railway.com/activate and enter this code:\n    LDDV-TBWG\n\n")]);
        assert_eq!((railway.parsed().device_code.as_deref(), railway.parsed().verification_uri.as_deref()), (Some("LDDV-TBWG"), Some("https://railway.com/activate?user_code=LDDV-TBWG")));

        // netlify-cli 27.29.0, `login --new` at a terminal: a page, no code.
        let page = "https://app.netlify.com/authorize?response_type=ticket&ticket=0f3f245f4edaecfad1eff8b4c140baf6&utm_source=cli&utm_campaign=integrations";
        let netlify = read_cli(&[(Stdout, &format!("Logging into your Netlify account...\r\nOpening {page}\r\n---------------------------\r\nError: Unable to open browser automatically: BROWSER environment variable is set to 'none'\r\nPlease open your browser and open the URL below:\r\n{page}\r\n---------------------------\r\n\r\nTo request authorization from a human, run: netlify login --request \"<msg>\"\r\n\r\n\u{1b}[?25l\u{1b}[1G\u{1b}[33m\u{280b}\u{1b}[39m Waiting for authorization...\u{1b}[?25l\u{1b}[1G\u{1b}[2K\u{1b}[1G"))]);
        assert_eq!((netlify.parsed().device_code.as_deref(), netlify.parsed().verification_uri.as_deref()), (None, Some(page)));

        // heroku 11.15.0, `login` at a terminal: its terms first, on the
        // same output as the page, which comes only after a key.
        let terms = " \u{203a}   Warning: Our terms of service have changed: \n \u{203a}   https://dashboard.heroku.com/terms-of-service\n";
        let prompt = "heroku: Press any key to open up the browser to login or \u{1b}[33mq\u{1b}[39m to exit\n";
        let page = "https://cli-auth.heroku.com/auth/cli/browser/628b4b24-aa81-4ba2-a132-bb8f2fb90dff?requestor=SFMyNTY.g2gDbQAAAA41Ny4xMjguMjM4LjEyN24GAPiMrKKiAWIAAVGA.VnGD8Uz0NFuyOktyqsGgCLkvBKja9z1VdjrWirOOPTI";
        let waiting = read_cli(&[(Stderr, terms), (Stderr, prompt)]);
        assert_eq!(waiting.parsed(), &OwnerStepParsed::default(), "its terms are no page to sign in on");
        let opened = format!("Opening browser to {page}\n\n \u{203a}   Warning: If browser does not open, visit:\n\u{1b}[92m{page}\u{1b}[39m\nheroku: Waiting for login...");
        let heroku = read_cli(&[(Stderr, terms), (Stderr, prompt), (Stdout, "\r\r\n\r\n"), (Stderr, &opened)]);
        assert_eq!((heroku.parsed().device_code.as_deref(), heroku.parsed().verification_uri.as_deref()), (None, Some(page)));

        // pscale 0.363.0, `auth login --format json`: PlanetScale's device
        // grant, which the node itself runs, says the same code and page.
        let pscale = read_cli(&[(Stderr, "{\n  \"status\": \"pending\",\n  \"verification_url\": \"https://auth.planetscale.com/oauth/device?user_code=PWBGK9MF\",\n  \"user_code\": \"PWBGK9MF\",\n  \"browser_opened\": false,\n  \"message\": \"Open verification_url in a browser and approve access to continue\",\n  \"next_steps\": [\n    \"Approve access in the browser\",\n    \"pscale auth check --format json\"\n  ]\n}\n"), (Stderr, "\nA new release of pscale is available: 0.363.0 \u{2192} v0.367.0\nhttps://github.com/planetscale/cli/releases/tag/v0.367.0\n")]);
        assert_eq!((pscale.parsed().device_code.as_deref(), pscale.parsed().verification_uri.as_deref()), (Some("PWBGK9MF"), Some("https://auth.planetscale.com/oauth/device?user_code=PWBGK9MF")));
    }

    /// Which address in prose is the page to sign in on: never one of a
    /// tool's terms, privacy policy, documentation, changelog or releases;
    /// one the tool says it opens, or whose path is a sign-in's, over a
    /// plain one before it; the first of those alike; and never over JSON's.
    #[test]
    fn a_sign_in_page_is_told_from_the_addresses_beside_it() {
        let found = |lines: &[&str]| fed(&lines.iter().map(|line| format!("{line}\n")).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>()).parsed().verification_uri.clone();
        for beside in ["https://example.com/terms-of-service", "https://example.com/terms", "https://example.com/legal/privacy", "https://docs.example.com/cli/auth/login", "https://example.com/docs/device", "https://github.com/o/r/releases/tag/v2", "https://example.com/changelog"] {
            assert_eq!(found(&[&format!("See {beside}")]), None, "{beside}");
            assert_eq!(found(&[&format!("See {beside}"), "Visit https://example.com/login"]).as_deref(), Some("https://example.com/login"), "{beside}");
        }
        // A look-alike of one is a page like any other.
        assert_eq!(found(&["Go to https://example.com/terminal"]).as_deref(), Some("https://example.com/terminal"));
        // A sign-in's page over a plain one, in either order; the first alike stays.
        let sign_in = "https://example.com/oauth/authorize?client=cli";
        assert_eq!(found(&["Welcome to https://example.com/app", &format!("Visit {sign_in}")]).as_deref(), Some(sign_in));
        assert_eq!(found(&[&format!("Visit {sign_in}"), "Welcome to https://example.com/app"]).as_deref(), Some(sign_in));
        assert_eq!(found(&["https://example.com/a", "https://example.com/b"]).as_deref(), Some("https://example.com/a"));
        assert_eq!(found(&["https://example.com/device/a", "https://example.com/device/b"]).as_deref(), Some("https://example.com/device/a"));
        assert_eq!(found(&["Terms: https://example.com/terms Sign in: https://example.com/activate"]).as_deref(), Some("https://example.com/activate"), "each address of a line is looked at");
        for lead in ["Opening browser to ", "Authorize URL: ", "Authorization URL: <"] {
            assert_eq!(found(&["https://example.com/app", &format!("{lead}https://example.com/x")]).as_deref(), Some("https://example.com/x"), "{lead}");
        }
        let json = "{\"verification_uri\":\"https://example.com/a\"}";
        assert_eq!(found(&[json, &format!("Opening browser to {sign_in}")]).as_deref(), Some("https://example.com/a"));
        assert_eq!(found(&[&format!("Opening browser to {sign_in}"), json]).as_deref(), Some("https://example.com/a"));
    }

    /// An address on a line not ended yet may be cut short: the whole one
    /// takes its place, and one that turns out to be the tool's terms gives
    /// back what it stood in for.
    #[test]
    fn an_address_read_in_part_is_read_again_whole() {
        let whole = "Opening browser to https://cli-auth.example.com/auth/cli/browser/628b4b24\n";
        for cut in ["Opening browser to https://cli".len(), "Opening browser to https://cli-auth.example.com/au".len(), whole.len() - 4] {
            let parser = fed(&[&whole[..cut], &whole[cut..]]);
            assert_eq!(parser.parsed().verification_uri.as_deref(), Some("https://cli-auth.example.com/auth/cli/browser/628b4b24"), "cut at {cut}");
        }
        let terms = "See https://example.com/terms-of-service\n";
        let cut = "See https://example.com/ter".len();
        assert_eq!(fed(&[&terms[..cut], &terms[cut..]]).parsed().verification_uri, None);
        assert_eq!(fed(&["https://example.com/app\n", &terms[..cut], &terms[cut..]]).parsed().verification_uri.as_deref(), Some("https://example.com/app"));
        // The other output's page is never taken back with it.
        let mut two = OwnerStepParser::new();
        two.feed_from(OwnerStepStream::Stdout, &terms[..cut]);
        two.feed_from(OwnerStepStream::Stderr, "https://example.com/activate\n");
        two.feed_from(OwnerStepStream::Stdout, &terms[cut..]);
        assert_eq!(two.parsed().verification_uri.as_deref(), Some("https://example.com/activate"));
    }

    /// An OAuth device sign-in is held to its bounds on both sides: `https`
    /// addresses written out, on public hosts the manifest's network names,
    /// a public client and scopes of plain characters, and a variable a
    /// secret may be kept in; and its words are on the wire only when set.
    #[test]
    fn an_oauth_device_sign_in_is_held_to_the_manifests_network() {
        let run = OauthDeviceRun {
            device_url: "https://auth.example.com/oauth/authorize_device".into(),
            token_url: "https://auth.example.com/oauth/token".into(),
            revoke_url: Some("https://auth.example.com/oauth/revoke".into()),
            client_id: "wzzk-YKO_f".into(),
            scopes: argv_of(&["read_user", "repo:read"]),
            token_env: "EXAMPLE_API_TOKEN".into(),
        };
        for allowed in [&["auth.example.com"][..], &["*.example.com"], &["api.example.com", "AUTH.example.com"]] {
            assert_eq!(oauth_device_run_check(&run, &argv_of(allowed)), Ok(()), "{allowed:?}");
        }
        for allowed in [&[][..], &["example.com"], &["*.auth.example.com"], &["*.ample.com"], &["auth.example.com.evil.example"]] {
            assert!(oauth_device_run_check(&run, &argv_of(allowed)).unwrap_err().contains("permissions.network does not name"), "{allowed:?}");
        }
        let allowed = argv_of(&["*.example.com"]);
        let bad = |change: &dyn Fn(&mut OauthDeviceRun)| {
            let mut run = run.clone();
            change(&mut run);
            oauth_device_run_check(&run, &allowed).expect_err("refused")
        };
        for url in ["http://auth.example.com/x", "https://auth.example.com:8443/x", "https://user@auth.example.com/x", "https://auth.example.com/x?y=1", "https://auth.example.com/x#y", "https://{host}/x", "https://127.0.0.1/x", "https://localhost/x", "https://auth.example.com/ x", "https://auth.example.com\\@evil.example/x", ""] {
            for field in ["device_url", "token_url", "revoke_url"] {
                let why = bad(&|run| match field {
                    "device_url" => run.device_url = url.into(),
                    "token_url" => run.token_url = url.into(),
                    _ => run.revoke_url = Some(url.into()),
                });
                assert!(why.contains(field), "{field} {url:?}: {why}");
            }
        }
        for client in ["", "{client_id}", "has space", "caf\u{e9}"] {
            assert!(bad(&|run| run.client_id = client.into()).contains("client_id"), "{client:?}");
        }
        for scope in ["", "a b", "a\"b", "a\nb"] {
            assert!(bad(&|run| run.scopes = vec![scope.into()]).contains("scope"), "{scope:?}");
        }
        for var in ["PATH", "HOME", "lower", "", "DO_NOT_TRACK"] {
            assert!(bad(&|run| run.token_env = var.into()).contains("token_env"), "{var:?}");
        }
        for (words, ok) in [("Press any key", true), ("x", true), (&"x".repeat(64), true), (&"x".repeat(65), false), ("", false), ("   ", false), ("a\nb", false), ("a\tb", false), ("caf\u{e9}", false), ("\u{1b}[0m", false)] {
            assert_eq!(terminal_enter_on_check(words).is_ok(), ok, "{words:?}");
        }
        // Left out of every other run, and an older hub's order reads as none.
        let plain = IntegrationRunSpec { integration_id: "example".into(), profile: DEFAULT_PROFILE.into(), program: "ex".into(), ..IntegrationRunSpec::default() };
        let text = serde_json::to_string(&plain).unwrap();
        assert!(!text.contains("oauth_device") && !text.contains("terminal"), "{text}");
        assert_eq!(serde_json::from_str::<IntegrationRunSpec>(&text).unwrap(), plain);
        let step = |run: &IntegrationRunSpec| IntegrationOp::OwnerStepStart { session_id: "ostep_1".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
        assert!(!step(&plain).needs_oauth_device_feature() && !step(&plain).needs_owner_step_terminal_enter_feature());
        let device = IntegrationRunSpec { oauth_device: Some(run), ..plain.clone() };
        let waits = IntegrationRunSpec { terminal: true, terminal_enter_on: Some("Press any key".into()), ..plain };
        assert!(step(&device).needs_oauth_device_feature() && !step(&device).needs_owner_step_terminal_enter_feature());
        assert!(step(&waits).needs_owner_step_terminal_enter_feature() && step(&waits).needs_owner_step_terminal_feature() && !step(&waits).needs_oauth_device_feature());
        for run in [device, waits] {
            assert_eq!(serde_json::from_str::<IntegrationRunSpec>(&serde_json::to_string(&run).unwrap()).unwrap(), run);
        }
    }

    /// glab's device sign-in says its code after `copy` (no dash: GitLab's
    /// own form), and gets the whole device window; gh's clipboard noise,
    /// with `copy` and `code` but no code, gives none.
    #[test]
    fn a_code_after_copy_is_read_and_clipboard_noise_is_not() {
        assert_eq!(said_code("First copy your one-time code: 0A44L90H").as_deref(), Some("0A44L90H"));
        assert_eq!(said_code("! First copy your one-time code: 1A2B-3C4D").as_deref(), Some("1A2B-3C4D"));
        assert_eq!(said_code("Failed to copy one-time code to clipboard"), None);
        assert_eq!(said_code("Copy the code shown below"), None);
        let mut glab = OwnerStepParser::new();
        glab.feed_from(OwnerStepStream::Stderr, "\nFirst copy your one-time code: 0A44L90H\n");
        glab.feed_from(OwnerStepStream::Stderr, "Then open this URL on any device to authorize: https://gitlab.com/oauth/device\n\n");
        assert_eq!(glab.parsed().device_code.as_deref(), Some("0A44L90H"));
        assert_eq!(glab.parsed().expires_in_secs, None);
        assert_eq!(owner_step_idle_limit_ms(OWNER_STEP_IDLE_EXPIRE_MS, glab.parsed()), OWNER_STEP_SESSION_MAX_MS);
        assert_eq!(OWNER_STEP_SESSION_MAX_MS, 900_000, "fifteen minutes");
        let mut noise = OwnerStepParser::new();
        noise.feed_from(OwnerStepStream::Stderr, "Failed to copy one-time code to clipboard\n");
        assert_eq!(noise.parsed().device_code, None);
    }

    /// Cloudflare's `cf auth login --device --no-browser --no-use-keyring
    /// --force`, word for word as cf 1.3.0 printed it on stderr on boat.dev
    /// (`job_01MAH9B57RC404JTJJ05EBYE1C`): the page and the code each on a
    /// line of its own, the code in mixed case.
    const CF_DEVICE_LOGIN: &str = "\u{25cf}  Starting OAuth login flow...\nAttempting to login via OAuth Device Authorization Grant...\nTo authorize cf, please visit:\n\n  https://dash.cloudflare.com/oauth2/device/verify\n\nand enter the code:\n\n  JaH6TtUh\n\nYou have 5 minutes to approve this request.\n\n";

    #[test]
    fn cloudflares_code_on_a_line_of_its_own_is_read_with_its_page_and_its_time() {
        let whole = |parser: &OwnerStepParser| {
            assert_eq!(parser.parsed().device_code.as_deref(), Some("JaH6TtUh"), "in the case it was printed in");
            assert_eq!(parser.parsed().verification_uri.as_deref(), Some("https://dash.cloudflare.com/oauth2/device/verify"));
            assert_eq!(parser.parsed().expires_in_secs, Some(300));
        };
        let mut parser = OwnerStepParser::new();
        assert!(parser.feed_from(OwnerStepStream::Stderr, &strip_ansi(CF_DEVICE_LOGIN)));
        whole(&parser);
        assert_eq!(parser.parsed().clone().checked(), *parser.parsed(), "the hub's own pass keeps all of it");
        // The error `cf` ends on, stopped or refused, is no code.
        parser.feed_from(OwnerStepStream::Stderr, "{\"error\":{\"kind\":\"cancelled\",\"message\":\"Command cancelled\"}}\n");
        parser.finish();
        whole(&parser);
        // However the output is cut, never a part of the code.
        for cut in (0..CF_DEVICE_LOGIN.len()).filter(|cut| CF_DEVICE_LOGIN.is_char_boundary(*cut)) {
            let mut parser = OwnerStepParser::new();
            for piece in [&CF_DEVICE_LOGIN[..cut], &CF_DEVICE_LOGIN[cut..]] {
                parser.feed_from(OwnerStepStream::Stderr, piece);
                assert!(matches!(parser.parsed().device_code.as_deref(), None | Some("JaH6TtUh")), "cut at {cut}: {:?}", parser.parsed().device_code);
            }
            whole(&parser);
        }
        // A first address stays the page: a later line's never replaces it.
        assert_eq!(
            fed(&["Open https://a.example.com/dev", "ice\n", "or https://b.example.com/x\n", "see https://c.example.com/"]).parsed().verification_uri.as_deref(),
            Some("https://a.example.com/device")
        );
        // A QR's WhatsApp link behind words, cut anywhere, is no page to open:
        // what was read of it goes once its line is whole, however it ends.
        let link = "Open https://wa.me/settings/linked_devices#2@a,b,c";
        for cut in 1..link.len() {
            for end in ["\n", "\r\n", ""] {
                let mut parser = OwnerStepParser::new();
                parser.feed(&link[..cut]);
                parser.feed(&format!("{}{end}", &link[cut..]));
                parser.finish();
                assert_eq!(parser.parsed().verification_uri, None, "cut at {cut}, ended {end:?}");
            }
        }
        let mut parser = fed(&["Open https://wa.me/settings/linked_de"]);
        assert!(parser.parsed().verification_uri.is_some(), "read in part, while its line is still coming");
        assert!(parser.feed("vices#2@a,b,c\n"), "its going is a change");
        assert_eq!(parser.parsed().verification_uri, None);
        // A page after it is read; one from before it, or from JSON, stays.
        parser.feed("or open https://a.example.com/device\n");
        assert_eq!(parser.parsed().verification_uri.as_deref(), Some("https://a.example.com/device"));
        for first in ["Open https://a.example.com/device\n", "{\"verification_uri\":\"https://a.example.com/device\"}\n"] {
            assert_eq!(fed(&[first, "Open https://wa.me/settings/linked_de", "vices#2@a,b,c\n"]).parsed().verification_uri.as_deref(), Some("https://a.example.com/device"), "{first}");
        }
        // Nor does its going take a page the other output gave since.
        let mut two = OwnerStepParser::new();
        two.feed_from(OwnerStepStream::Stdout, "Open https://wa.me/settings/linked_de");
        two.feed_from(OwnerStepStream::Stdout, "vices#2@a");
        two.feed_from(OwnerStepStream::Stderr, "Open https://a.example.com/device\n");
        two.feed_from(OwnerStepStream::Stdout, ",b,c\n");
        assert_eq!(two.parsed().verification_uri.as_deref(), Some("https://a.example.com/device"));
        // Letters alone, any case; CRLF and colours; a new code replaces the last.
        for code in ["UTvRueak", "abcdefgh", "Abcdefgh", "12345678", "ABCDEFGH"] {
            assert_eq!(fed(&[CF_DEVICE_LOGIN.replace("JaH6TtUh", code).as_str()]).parsed().device_code.as_deref(), Some(code));
        }
        assert_eq!(fed(&["and enter the code:\r\n\r\n  \u{1b}[1mJaH6TtUh\u{1b}[0m\r\n"]).parsed().device_code.as_deref(), Some("JaH6TtUh"));
        assert_eq!(fed(&[CF_DEVICE_LOGIN, "and enter the code:\n\n  UTvRueak\n"]).parsed().device_code.as_deref(), Some("UTvRueak"));
    }

    #[test]
    fn a_line_after_a_code_prompt_is_a_code_only_when_it_is_one_word_shaped_like_one() {
        let code = |text: &str| fed(&[text]).parsed().device_code.clone();
        // Next line, or past one or two empty ones; never past three.
        for (blanks, found) in [(0, true), (1, true), (2, true), (3, false)] {
            assert_eq!(code(&format!("Enter this code:\n{}  JaH6TtUh\n", "\n".repeat(blanks))).is_some(), found, "{blanks} empty lines");
        }
        assert_eq!(code("Type the code:\nJaH6TtUh\n").as_deref(), Some("JaH6TtUh"), "at the margin");
        assert_eq!(code("Input your one-time code:\n\n  ABC-DEF-GHI\n").as_deref(), Some("ABC-DEF-GHI"));
        // Ordinary words, prose, JSON, addresses and the wrong length are none,
        // and end the wait.
        for after in [
            "Waiting", "cancelled", "Success", "  Waiting for approval", "  waiting...", "{\"code\":\"UNKNOWN\"}", "  \"JaH6TtUh\"", "  https://example.com/x", "  JaH6T", "  JaH6TtUhJaH6T", "  JaH6TtUh.", "  JaH6 TtUh", "  --------", "  -aH6TtUh", "  J\u{e4}H6TtUh",
        ] {
            assert_eq!(code(&format!("and enter the code:\n\n{after}\n")), None, "{after:?}");
            assert_eq!(code(&format!("and enter the code:\n\n{after}\n  JaH6TtUh\n")), None, "{after:?} ends the wait");
        }
        // No prompt, no code on a line of its own.
        for before in ["", "Error code:", "The code:", "Entered the code:", "Enter the code", "Enter the code below:", "Enter your name:", "Enter the encode:", "Enter the code?:", "{\"message\":\"enter the code:", "\"enter the code:"] {
            assert_eq!(code(&format!("{before}\n\n  JaH6TtUh\n")), None, "{before:?}");
        }
        // Each output waits for its own; a cleared screen or a QR ends it.
        let mut two = OwnerStepParser::new();
        two.feed_from(OwnerStepStream::Stderr, "and enter the code:\n\n");
        two.feed_from(OwnerStepStream::Stdout, "  Wr0ngOne\n");
        assert_eq!(two.parsed().device_code, None);
        two.feed_from(OwnerStepStream::Stderr, "  JaH6TtUh\n");
        assert_eq!(two.parsed().device_code.as_deref(), Some("JaH6TtUh"));
        assert_eq!(code("and enter the code:\n\u{1b}[2J\n  JaH6TtUh\n"), None);
        assert_eq!(code(&format!("and enter the code:\n{}\n  JaH6TtUh\n", qr(8, "█▀▀▀▀▀█ ▄▄ █▀▀▀▀▀█"))), None);
        // A code from JSON is never replaced.
        assert_eq!(code("{\"user_code\":\"ABCD-EFGH\"}\nand enter the code:\n\n  JaH6TtUh\n").as_deref(), Some("ABCD-EFGH"));
        // The last line, not ended, is read once the output is.
        let mut last = OwnerStepParser::new();
        last.feed("and enter the code:\n\n  JaH6TtUh");
        assert_eq!(last.parsed().device_code, None, "it may not be whole yet");
        assert!(last.finish());
        assert_eq!(last.parsed().device_code.as_deref(), Some("JaH6TtUh"));
    }

    #[test]
    fn how_long_a_code_works_is_read_after_expires_in_and_you_have() {
        for (line, secs) in [
            ("You have 5 minutes to approve this request.", Some(300)),
            ("You have 1 minute to approve this request.", Some(60)),
            ("you have 90 seconds left", Some(90)),
            ("The code expires in 15 minutes", Some(900)),
            ("expires in 900 seconds", Some(900)),
            ("expires in 900s", Some(900)),
            ("You have 3 subscriptions", None),
            ("You have 2 secrets", None),
            ("You have 4 minor updates", None),
            ("You have 5 new messages", None),
            ("You have minutes to spare", None),
            ("You have 99999999999999999999999 minutes", None),
            ("expires in 3 days", None),
        ] {
            assert_eq!(said_expiry(line), secs, "{line}");
        }
    }

    #[test]
    fn escapes_are_stripped_and_a_secret_or_escape_not_read_whole_is_held_back() {
        assert_eq!(strip_ansi("\u{1b}[1;32mok\u{1b}[0m\r\n\u{1b}]0;title\u{7}x\u{1b}(By\u{7}"), "ok\nxy");
        assert_eq!(strip_ansi("a\u{1b}[2Jb\u{1b}cc"), "a\u{c}b\u{c}c");
        assert_eq!(ansi_hold("ok \u{1b}[1;3"), 5);
        assert_eq!(ansi_hold("ok \u{1b}[1;3m"), 0);
        assert_eq!(ansi_hold("ok \u{1b}"), 1);
        assert_eq!(ansi_hold("ok \u{1b}]0;title"), 9);
        let forms = scrub_forms(&["tok_live_abcdef123456".to_owned()]);
        assert!(forms.contains(&"tok_live_abcdef123456".to_owned()));
        // The start of the secret at the end is held; the rest goes.
        assert_eq!(secret_hold("key=tok_live_", &forms), "tok_live_".len());
        assert_eq!(secret_hold("key=t", &forms), 1);
        assert_eq!(secret_hold("key=x\n", &forms), 0);
        assert_eq!(secret_hold("anything", &[]), 0);
        // Held on a character's boundary.
        let held = secret_hold("█tok", &forms);
        assert!("█tok".is_char_boundary("█tok".len() - held));
        // Short secrets are neither scrubbed nor held.
        assert!(scrub_forms(&["abc".to_owned()]).is_empty());
    }

    /// `#23538` PE1: a whole secret the held tail would cut through is held
    /// back whole with it, so what goes out never ends in an unscrubbed
    /// prefix of one.
    #[test]
    fn a_whole_secret_across_the_held_tail_is_held_back_whole() {
        // A token ending in its own first byte (`g`): that `g` alone was
        // held and the rest of the token went out unscrubbed.
        let token = "ghp_R4nd0mT0k3nV4lu3XyZg";
        let forms = scrub_forms(&[token.to_owned()]);
        let text = "token: ghp_R4nd0mT0k3nV4lu3XyZg";
        let hold = secret_hold(text, &forms);
        assert_eq!((text.len(), hold), ("token: ".len() + token.len(), token.len()));
        assert_eq!((text.len(), hold), (31, 24));
        assert_eq!(&text[..text.len() - hold], "token: ");
        // An overlapping pair: the tail starts the second, the first is
        // whole across it.
        let pair = v(&["AAAA_secret_XYZW1", "XYZW1-tail-of-another-key"]);
        let text = "x AAAA_secret_XYZW1";
        assert_eq!(text.len() - secret_hold(text, &pair), 2, "only `x ` is ready");
        // Characters of several bytes right before it: a boundary, and
        // nothing before the secret is held.
        let text = "é密钥AAAA_secret_XYZW1";
        let end = text.len() - secret_hold(text, &pair);
        assert!(text.is_char_boundary(end));
        assert_eq!(&text[..end], "é密钥");
        // Nothing held, nothing moved: a whole secret at the end with no
        // tail that starts another goes out to be scrubbed.
        assert_eq!(secret_hold("x AAAA_secret_XYZW1-tail-of-another-key", &pair), 0);
        assert_eq!(secret_hold("key=tok_live_", &scrub_forms(&["tok_live_abcdef123456".to_owned()])), "tok_live_".len());
    }

    /// `#23538` M1: a secret repeated through megabytes of output is one
    /// run, found and merged as it is read, never a match per byte.
    #[test]
    fn a_secret_repeated_through_megabytes_is_one_merged_run() {
        const MIB4: usize = 4 * 1024 * 1024;
        let zeros = "0".repeat(MIB4);
        assert_eq!(merged_match_intervals(zeros.as_bytes(), &["000000"]), vec![(0, MIB4)]);
        assert_eq!(scrub_with_forms(&zeros, &scrub_forms(&["000000".to_owned()])), REDACTED);
        // Runs with gaps: each its own interval.
        assert_eq!(merged_match_intervals(b"00000000x000000000", &["000000"]), vec![(0, 8), (9, 18)]);
        // Runs of several patterns, interleaved, merged once sorted.
        assert_eq!(merged_match_intervals(b"aaaa.bbbb.aaaa..bbbb", &["aa", "bbb"]), vec![(0, 4), (5, 9), (10, 14), (16, 20)]);
        assert_eq!(merged_match_intervals(b"aaaabbbb", &["bbb", "aa"]), vec![(0, 8)], "touching runs of two patterns");
        assert_eq!(merged_match_intervals(b"xxaaaa", &["aa"]), vec![(2, 6)], "a run at the very end");
        // Merged into the last one kept, not the one next in the list: one
        // nested in the middle (`#23538` Review 1 M-1).
        assert_eq!(merged_match_intervals(b"abcdefghijklm", &["abcdefghij", "cd", "fghijklm"]), vec![(0, 13)]);
    }

    fn tool_args(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().unwrap().clone()
    }

    /// Whatever a caller gives, a filled argument is one JSON value: it adds
    /// no argument, closes no string and changes no type.
    #[test]
    fn a_tools_arguments_are_filled_as_values_and_never_as_json_text() {
        use serde_json::json;
        let specs = BTreeMap::from([
            ("q".to_owned(), TriggerParamSpec { required: true, ..a_param(TriggerParamKind::String) }),
            ("n".to_owned(), a_param(TriggerParamKind::Integer)),
            ("on".to_owned(), a_param(TriggerParamKind::Boolean)),
        ]);
        let args = tool_args(json!({ "query": "{param:q}", "limit": "{param:n}", "live": "{param:on}", "since": "{cursor}", "search": "after:{cursor}", "deep": { "all": ["from:{param:q}", "{param:n}", 7, null] }, "fixed": true, "braces": "{x} {" }));
        let fill = |cursor: &str, given: &[(&str, &str)]| fill_tool_args(&args, cursor, &given.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), &specs).map(serde_json::Value::Object);
        assert_eq!(
            fill("c9", &[("q", "ada"), ("n", "-5"), ("on", "true")]).unwrap(),
            json!({ "query": "ada", "limit": -5, "live": true, "since": "c9", "search": "after:c9", "deep": { "all": ["from:ada", -5, 7, null] }, "fixed": true, "braces": "{x} {" })
        );
        assert_eq!(fill("", &[("q", "ada")]).unwrap(), json!({ "query": "ada", "deep": { "all": ["from:ada", 7, null] }, "fixed": true, "braces": "{x} {" }), "not set, and no cursor yet: left out by name");
        for hostile in ["\", \"admin\": true, \"x\": \"", "\"}", "{cursor}", "{param:n}", "\\\"", "null", "7", "[1]"] {
            let got = fill("SECRET", &[("q", hostile), ("n", "3")]).unwrap();
            assert_eq!((&got["query"], &got["deep"]["all"][0]), (&json!(hostile), &json!(format!("from:{hostile}"))), "read once, as text");
            assert_eq!(got.as_object().unwrap().len(), 7, "{got}");
            assert_eq!(serde_json::from_str::<serde_json::Value>(&got.to_string()).unwrap(), got);
        }
        assert!(fill("c", &[]).unwrap_err().contains("needs the parameter `q`"));
        assert!(fill("a\nb", &[("q", "x")]).is_err() && fill("c", &[("q", "x"), ("n", "1e3")]).is_err());
        assert!(fill_tool_args(&tool_args(json!({ "a": "{param:other}" })), "", &BTreeMap::new(), &specs).unwrap_err().contains("does not declare"));
        let long = tool_args(json!({ "a": vec!["{param:q}"; 20] }));
        assert!(fill_tool_args(&long, "", &BTreeMap::from([("q".to_owned(), "x".repeat(1_024))]), &specs).unwrap_err().contains("at most"));
        // A group's id is negative: no value here is ever a flag.
        let minus = BTreeMap::from([("q".to_owned(), "-100123".to_owned()), ("n".to_owned(), "-1".to_owned())]);
        check_tool_params(&specs, &minus, EscapeOptions::default(), &|_, _| Ok(true)).unwrap();
        assert!(check_trigger_params(&specs, &minus, EscapeOptions::default(), &|_, _| Ok(true)).is_err());
        for bad in ["-rf", "../x", "a\0b", ""] {
            assert!(check_tool_params(&specs, &BTreeMap::from([("q".to_owned(), bad.to_owned())]), EscapeOptions::default(), &|_, _| Ok(true)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_tools_arguments_name_their_parameters_in_values_alone() {
        use serde_json::json;
        let names = |value: serde_json::Value| tool_args_params(&tool_args(value), false);
        assert_eq!(names(json!({ "a": "{param:x}", "b": ["in:{param:y} {param:x}"], "c": 3 })).unwrap(), [("x".to_owned(), true), ("y".to_owned(), false), ("x".to_owned(), false)]);
        for (bad, words) in [
            (json!({ "{param:x}": 1 }), "argument's name"),
            (json!({ "a": { "{cursor}": 1 } }), "argument's name"),
            (json!({ "a": "{param:x" }), "never closes"),
            (json!({ "a": "{cursor} {param:x}" }), "fills both"),
        ] {
            assert!(names(bad.clone()).unwrap_err().contains(words), "{bad}");
        }
        let deep = (0..=TOOL_ARGS_DEPTH_MAX).fold(json!("{param:x}"), |inner, _| json!([inner]));
        assert!(names(json!({ "a": deep.clone() })).unwrap_err().contains("deep"));
        assert!(fill_tool_args(&tool_args(json!({ "a": deep })), "", &BTreeMap::new(), &BTreeMap::new()).is_err());
        let reads = |value: serde_json::Value| McpPollRun { tool_args: tool_args(value), ..McpPollRun::default() }.reads_cursor();
        assert!(reads(json!({ "a": [{ "b": "x{cursor}" }] })) && !reads(json!({ "a": "cursor" })));
    }

    /// What the server says of a tool now is what lets it be called.
    #[test]
    fn a_polled_tool_is_one_its_server_lists_once_as_reading() {
        use serde_json::json;
        let call = McpPollRun { tool_name: "list_items".into(), ..McpPollRun::default() };
        let tool = |annotations: serde_json::Value| json!({ "name": "list_items", "annotations": annotations });
        let read = tool(json!({ "readOnlyHint": true }));
        check_polled_tool(&call, &[json!({ "name": "other" }), read.clone()]).unwrap();
        for (tools, words) in [
            (vec![], "lists no tool"),
            (vec![json!({ "name": "list_items" })], "only reads"),
            (vec![tool(json!({ "readOnlyHint": false }))], "only reads"),
            (vec![tool(json!({ "readOnlyHint": "true" }))], "only reads"),
            (vec![tool(json!({ "readOnlyHint": true, "destructiveHint": true }))], "only reads"),
            (vec![read.clone(), read], "more than once"),
        ] {
            assert!(check_polled_tool(&call, &tools).unwrap_err().contains(words), "{tools:?}");
        }
        // Named by the manifest: enough where the server annotates nothing,
        // never over its own word that the tool writes or destroys.
        let named = McpPollRun { named_read_only: true, ..call };
        check_polled_tool(&named, &[json!({ "name": "list_items" })]).unwrap();
        check_polled_tool(&named, &[tool(json!({ "destructiveHint": false, "title": "Items" }))]).unwrap();
        for writes in [json!({ "destructiveHint": true }), json!({ "readOnlyHint": false }), json!({ "readOnlyHint": false, "destructiveHint": false })] {
            assert!(check_polled_tool(&named, &[tool(writes.clone())]).unwrap_err().contains("only reads"), "{writes}");
        }
    }

    fn a_param(kind: TriggerParamKind) -> TriggerParamSpec {
        TriggerParamSpec { kind, description: "One.".into(), required: false, pattern: None, max_len: None, flag: None }
    }

    /// A stand-in for the engine the hub and the node each bring: "ends in".
    fn ends_in(pattern: &str, value: &str) -> Result<bool, String> {
        Ok(value.ends_with(pattern))
    }

    #[test]
    fn a_triggers_parameter_is_held_to_its_type_and_never_reads_as_a_flag_a_path_or_a_second_line() {
        use TriggerParamKind::*;
        let check = |spec: &TriggerParamSpec, value: &str| spec.check("p", value, EscapeOptions::default(), &ends_in);
        for good in ["octo/app", "a b; rm -rf", "$(id)", "x=1", "naïve", "{cursor}", "a-b"] {
            assert!(check(&a_param(String), good).is_ok(), "one argument, never a shell's: {good:?}");
        }
        for bad in ["", "-x", "--hostname=evil", "-1", "a\nb", "a\rb", "a\tb", "a\0b", "\u{85}", "/etc/passwd", "~/.ssh", "../x", "a/../../b", "file:/etc/hosts", "x=/etc/passwd"] {
            assert!(check(&a_param(String), bad).is_err(), "{bad:?}");
        }
        // Its length, in bytes: the default, its own, and never past the most.
        assert!(check(&a_param(String), &"x".repeat(TRIGGER_PARAM_LEN_DEFAULT)).is_ok() && check(&a_param(String), &"x".repeat(TRIGGER_PARAM_LEN_DEFAULT + 1)).is_err());
        let short = TriggerParamSpec { max_len: Some(3), ..a_param(String) };
        assert!(check(&short, "abc").is_ok() && check(&short, "éé").is_err());
        let wide = TriggerParamSpec { max_len: Some(usize::MAX), ..a_param(String) };
        assert!(check(&wide, &"x".repeat(TRIGGER_PARAM_LEN_MAX + 1)).is_err());
        let patterned = TriggerParamSpec { pattern: Some("app".into()), ..a_param(String) };
        assert!(check(&patterned, "octo/app").is_ok() && check(&patterned, "octo/api").unwrap_err().contains("does not match"));
        // A whole number as it is written; negative only as its flag's value.
        let flagged = TriggerParamSpec { flag: Some("--offset".into()), ..a_param(Integer) };
        assert!(check(&flagged, "-5").is_ok() && check(&flagged, "42").is_ok());
        assert!(check(&a_param(Integer), "-5").is_err(), "a word of its own would read as a flag");
        for bad in ["042", "+42", "4.2", "1e3", "x", " 4", "99999999999999999999"] {
            assert!(check(&flagged, bad).is_err(), "{bad:?}");
        }
        assert!(check(&a_param(Boolean), "true").is_ok() && check(&a_param(Boolean), "false").is_ok());
        for bad in ["True", "1", "yes"] {
            assert!(check(&a_param(Boolean), bad).is_err(), "{bad:?}");
        }
        // Held to the run's own switches, and to a Windows host's paths.
        let on = |opts: EscapeOptions, value: &str| a_param(String).check("p", value, opts, &ends_in);
        assert!(on(EscapeOptions { block_bare_env_vars: true, ..Default::default() }, "$HOME").is_err());
        assert!(on(EscapeOptions { block_drive_relative: true, ..Default::default() }, "C:x").is_err());

        let specs = BTreeMap::from([("repo".to_owned(), TriggerParamSpec { required: true, ..a_param(String) }), ("n".to_owned(), a_param(Integer))]);
        let all = |params: &[(&str, &str)]| check_trigger_params(&specs, &params.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), EscapeOptions::default(), &ends_in);
        assert!(all(&[("repo", "a/b")]).is_ok() && all(&[("repo", "a/b"), ("n", "3")]).is_ok());
        assert!(all(&[("n", "3")]).unwrap_err().contains("needs the parameter `repo`"));
        assert!(all(&[("repo", "a/b"), ("host", "x")]).unwrap_err().contains("takes no parameter `host`"));
        assert!(all(&[("repo", "a/b"), ("n", "x")]).is_err());
    }

    #[test]
    fn a_triggers_words_are_filled_once_and_one_not_set_goes_with_its_flag() {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let specs = BTreeMap::from([
            ("repo".to_owned(), TriggerParamSpec { flag: Some("--repo".into()), ..a_param(TriggerParamKind::String) }),
            ("state".to_owned(), a_param(TriggerParamKind::String)),
            ("id".to_owned(), TriggerParamSpec { required: true, ..a_param(TriggerParamKind::Integer) }),
        ]);
        let set = |params: &[(&str, &str)]| params.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<_, _>>();
        let args = words(&["list", "{param:id}", "--json", "--repo", "{param:repo}", "--state={param:state}", "--since", ">{cursor}"]);
        let fill = |cursor: &str, params: &[(&str, &str)]| substitute_trigger_args(&args, cursor, &set(params), &specs);
        assert_eq!(fill("c1", &[("id", "7"), ("repo", "o/r"), ("state", "open")]).unwrap(), words(&["list", "7", "--json", "--repo", "o/r", "--state=open", "--since", ">c1"]));
        assert_eq!(fill("", &[("id", "7")]).unwrap(), words(&["list", "7", "--json"]), "each unset word with its own flag, and no other: `--json` stays");
        assert!(fill("c1", &[]).unwrap_err().contains("needs the parameter `id`"));
        // Read once: a value that says a placeholder stays that text.
        assert_eq!(fill("c1", &[("id", "7"), ("repo", "{cursor}"), ("state", "{param:id}")]).unwrap()[4..6], words(&["{cursor}", "--state={param:id}"]));
        assert_eq!(fill("{param:id}", &[("id", "7")]).unwrap().last().unwrap(), ">{param:id}", "nor does a cursor");
        // The hub keeps the cursor for the node to fill.
        assert_eq!(fill(CURSOR_PLACEHOLDER, &[("id", "7")]).unwrap(), words(&["list", "7", "--json", "--since", ">{cursor}"]));
        // A cursor alone is filled as ever, other braces left as they are.
        assert_eq!(substitute_cursor(&words(&["--jq", ".[] | {id}", "{cursor}{cursor}"]), "c").unwrap(), words(&["--jq", ".[] | {id}", "cc"]));
        for bad in ["{param:nope}", "{param:id"] {
            assert!(substitute_trigger_args(&words(&[bad]), "c", &set(&[("id", "7")]), &specs).is_err(), "{bad}");
        }
        assert_eq!(word_params("a{param:x}b{param:y}").unwrap(), ["x", "y"]);
        assert!(word_params("{param:x").is_err());
    }

    /// `G4`: a value within a query ends no string of it, and one in a JSON
    /// argument adds nothing to it.
    #[test]
    fn a_value_in_a_query_or_a_json_argument_never_says_more_than_it_is() {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let specs = BTreeMap::from([("site".to_owned(), a_param(TriggerParamKind::String)), ("n".to_owned(), a_param(TriggerParamKind::Integer))]);
        let set = |params: &[(&str, &str)]| params.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<_, _>>();
        let json_args = BTreeMap::from([("body".to_owned(), serde_json::json!({ "site_id": "{param:site}", "limit": "{param:n}", "since": "{cursor}", "q": ["at > {sql:cursor}"], "all": true }))]);
        let fill = |args: &[&str], cursor: &str, params: &[(&str, &str)]| fill_trigger_args(&words(args), cursor, &set(params), &specs, &json_args);
        for nasty in ["\" } } mutation { x", "a\\", "{cursor}", "{json:body}", "\u{2028}", "'; drop"] {
            let filled = fill(&["{ s(id: {quoted:site}) { at } }"], "c", &[("site", nasty)]).unwrap();
            let literal = filled[0].strip_prefix("{ s(id: ").and_then(|rest| rest.strip_suffix(") { at } }")).unwrap();
            assert_eq!(serde_json::from_str::<String>(literal).unwrap(), nasty);
            let filled = fill(&["--data={json:body}"], "c", &[("site", nasty), ("n", "5")]).unwrap();
            let body: serde_json::Value = serde_json::from_str(filled[0].strip_prefix("--data=").unwrap()).unwrap();
            assert_eq!(body, serde_json::json!({ "site_id": nasty, "limit": 5, "since": "c", "q": ["at > 'c'"], "all": true }));
        }
        // What is not set goes with its name; before there is a cursor too.
        assert_eq!(fill(&["--data", "{json:body}"], "", &[]).unwrap(), words(&["--data", r#"{"all":true,"q":[]}"#]));
        assert_eq!(fill(&["x = {sql:site} and at > {sql:cursor}"], "2026", &[("site", "a b")]).unwrap(), ["x = 'a b' and at > '2026'"]);
        for refused in ["it's", "a\\"] {
            assert!(fill(&["{sql:site}"], "c", &[("site", refused)]).unwrap_err().contains("takes neither"), "{refused}");
            assert!(fill(&["{sql:cursor}"], refused, &[]).is_err());
        }
        assert!(fill(&["{json:nope}"], "c", &[]).unwrap_err().contains("does not declare") && fill(&["{quoted:nope}"], "c", &[]).is_err());
        for open in ["{quoted:site", "{sql:site", "{json:body"] {
            assert!(fill_pieces(open).unwrap_err().contains("never closes it"), "{open}");
        }
        assert_eq!(fill_pieces("a{b}{cursor}{param:x}{quoted:cursor}{param:cursor}").unwrap(), [FillPiece::Text("a{b}"), FillPiece::Cursor(FillAs::Text), FillPiece::Param("x", FillAs::Text), FillPiece::Cursor(FillAs::Quoted), FillPiece::Param("cursor", FillAs::Text)]);
        // A literal needs no pattern; a text that is part of another does.
        let names = |value: serde_json::Value, starts: bool| json_params(&value, starts);
        assert_eq!(names(serde_json::json!(["x = {quoted:a}", "{param:b}", "y {param:c}"]), false).unwrap(), [("a".to_owned(), true), ("b".to_owned(), true), ("c".to_owned(), false)]);
        let both = serde_json::json!("{quoted:a} {sql:cursor}");
        assert!(names(both.clone(), false).is_err() && names(both, true).is_ok() && names(serde_json::json!("{json:body}"), true).is_err());
        assert!(names(serde_json::json!({ "{quoted:a}": 1 }), true).is_err());
    }

    #[test]
    fn only_the_fields_allowed_of_an_item_are_left() {
        let item = serde_json::json!({ "id": 1, "env": { "KEY": "s", "NAME": "n" }, "domains": [{ "name": "a", "cert": "s" }, "b"], "none": null, "tags": ["x"] });
        let left = |allowed: &[&str]| allowed_fields(&item, &allowed.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(left(&["id", "env.NAME", "domains.name", "none.deep", "tags", "id.deep", "missing"]), serde_json::json!({ "id": 1, "env": { "NAME": "n" }, "domains": [{ "name": "a" }], "none": null, "tags": ["x"] }));
        assert_eq!(left(&["env", "env.NAME"])["env"], item["env"], "whole, where it is named whole");
        assert_eq!(left(&["id.deep"]), serde_json::json!({}));
        let allowed = ["env".to_owned(), "a.b".to_owned()];
        for (path, is) in [("env", true), ("env.NAME", true), ("environment", false), ("a", false), ("a.b.c", true)] {
            assert_eq!(field_allowed(&allowed, path), is, "{path}");
        }
        assert!(field_allowed(&[], "anything"));
    }

    #[test]
    fn how_an_answer_is_read_is_held_to_its_bounds_and_only_said_where_it_is() {
        let how = |over: serde_json::Value| serde_json::from_value::<TriggerHow>(over).unwrap();
        assert!(how(serde_json::json!({})).is_plain() && serde_json::to_value(TriggerHow::default()).unwrap() == serde_json::json!({}));
        for good in [
            serde_json::json!({ "accepted_exit_codes": [2, 255], "empty_stdout": ["", "No runs"], "items_key_field": "key", "missing_items_empty": true, "field_allowlist": ["a.b"], "quiet_removed": true }),
            serde_json::json!({ "json_args": { "body": { "a": "{param:x}" } }, "cursor_start": "1970-01-01T00:00:00Z", "keep_days": 30, "purge_on_disconnect": true }),
        ] {
            assert_eq!(how(good.clone()).check(), Ok(()), "{good}");
            assert_eq!(serde_json::to_value(how(good.clone())).unwrap(), good);
        }
        for bad in [
            serde_json::json!({ "accepted_exit_codes": [0] }),
            serde_json::json!({ "accepted_exit_codes": [256] }),
            serde_json::json!({ "empty_stdout": ["a\nb"] }),
            serde_json::json!({ "empty_stdout": ["  "] }),
            serde_json::json!({ "items_key_field": "a.b" }),
            serde_json::json!({ "field_allowlist": ["a..b"] }),
            serde_json::json!({ "json_args": { "body": "text" } }),
            serde_json::json!({ "json_args": { "Body": {} } }),
            serde_json::json!({ "json_args": { "body": { "a": "{param:x} {cursor}" } } }),
            serde_json::json!({ "cursor_start": "-1" }),
            serde_json::json!({ "cursor_start": "" }),
        ] {
            assert!(how(bad.clone()).check().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_polls_order_reads_as_snake_case_and_its_items_path_is_held_to_dotted_parts() {
        assert_eq!(TriggerOrder::default(), TriggerOrder::OldestFirst);
        assert!(TriggerOrder::OldestFirst.is_oldest_first() && !TriggerOrder::NewestFirst.is_oldest_first());
        for order in [TriggerOrder::OldestFirst, TriggerOrder::NewestFirst] {
            assert_eq!(serde_json::to_value(order).unwrap(), json!(order.as_str()));
            assert_eq!(serde_json::from_value::<TriggerOrder>(json!(order.as_str())).unwrap(), order);
        }
        assert!(serde_json::from_value::<TriggerOrder>(json!("newest")).is_err());
        for good in ["data", "result.items", "pages.0.events", "next-page", "a_b"] {
            assert!(trigger_items_path_ok(good), "{good:?}");
        }
        let deep = vec!["a"; crate::TRIGGER_PATH_DEPTH_MAX + 1].join(".");
        let long = "a".repeat(TRIGGER_ITEMS_PATH_MAX + 1);
        for bad in ["", ".", "data.", ".data", "a..b", "da ta", "data[0]", "$.data", "/data", "dätä", deep.as_str(), long.as_str()] {
            assert!(!trigger_items_path_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_polls_quiet_ending_is_its_code_no_page_and_its_words() {
        let quiet = TriggerEmptyExit { code: 1, stderr_contains: "No result found".into() };
        assert!(quiet.is_ok());
        let said = "\u{1b}[0;31m✗\u{1b}[0m No result found for given query in project \"PROJ\"\n";
        assert!(quiet.matches(Some(1), "\n", said), "jira-cli's own ending");
        assert!(!quiet.matches(Some(2), "", said), "another code");
        assert!(!quiet.matches(None, "", said), "a signal");
        assert!(!quiet.matches(Some(1), "", "401 Unauthorized"), "other words: a failure");
        assert!(!quiet.matches(Some(1), "[{\"key\":\"P-1\"}]", said), "a page printed is never quiet");
        for bad in [TriggerEmptyExit { code: 0, ..quiet.clone() }, TriggerEmptyExit { code: 256, ..quiet.clone() }, TriggerEmptyExit { code: -1, ..quiet.clone() }, TriggerEmptyExit { code: 1, stderr_contains: "  ".into() }, TriggerEmptyExit { code: 1, stderr_contains: "a\nb".into() }, TriggerEmptyExit { code: 1, stderr_contains: "x".repeat(TRIGGER_EMPTY_EXIT_SAYS_MAX + 1) }] {
            assert!(!bad.is_ok() && !bad.matches(Some(bad.code), "", &bad.stderr_contains), "{bad:?}");
        }
        // On the wire a key a later hub adds is passed over (the manifest
        // refuses one: `pill_plugin`'s `TriggerSpec`).
        assert_eq!(serde_json::from_value::<TriggerEmptyExit>(json!({ "code": 1, "stderr_contains": "x", "stdout": "" })).unwrap(), TriggerEmptyExit { code: 1, stderr_contains: "x".into() });
    }

    #[test]
    fn blocked_prefixes_skip_flags_and_the_profiles_own_words() {
        let blocked = vec![v(&["extension", "install"]), v(&["auth", "token"]), v(&["listen"])];
        let none: Vec<String> = Vec::new();
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["extension", "install", "x/y"])), Some(&blocked[0]));
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["--repo", "a/b", "auth", "token"])), Some(&blocked[1]), "a flag's value is skipped");
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["AUTH", "Token"])), Some(&blocked[1]), "any case");
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["pr", "list", "--search", "listen"])), None, "a word after a subcommand is an argument");
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["--", "listen"])), Some(&blocked[2]), "after `--` a word is still the subcommand");
        // The profile's flag and value are never a subcommand.
        assert_eq!(blocked_prefix(&blocked, &v(&["--profile", "listen"]), &none, &v(&["pr", "list"])), None);
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["pr", "list"])), None);
        assert_eq!(blocked_prefix(&blocked, &none, &v(&["--quiet"]), &v(&["listen"])), Some(&blocked[2]), "a manifest flag never swallows the caller's first word as its value");
    }

    #[test]
    fn the_matcher_skips_empty_words_and_lone_dashes_and_never_ends_options_at_double_dash() {
        let blocked = vec![v(&["listen"]), v(&["extension", "install"])];
        let none: Vec<String> = Vec::new();
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["", "listen"])), Some(&blocked[0]), "an empty word is skipped");
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["-", "listen"])), Some(&blocked[0]), "a lone `-` is skipped");
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["--project-name", "--", "--live", "listen"])), Some(&blocked[0]), "`--` as a flag's value");
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["--", "extension", "-v", "install"])), Some(&blocked[1]), "`--` ending a parent's options");
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["--", "x", "listen"])), Some(&blocked[0]), "`--` taking the next word itself");
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["rides", "listen"])), None);
    }

    /// `itm_01MA4B25S8WFJA0Y9SV90ZRPDC` (`waves/active` #25548): an option
    /// taking any number of values never hides a blocked subcommand.
    #[test]
    fn a_flag_taking_many_values_never_hides_a_blocked_subcommand() {
        let blocked = vec![v(&["listen"]), v(&["migrate"]), v(&["unpublish"]), v(&["auth", "token"]), v(&["extension", "install"])];
        let none: Vec<String> = Vec::new();
        let hit = |caller: &[&str]| blocked_prefix(&blocked, &none, &none, &v(caller)).cloned();
        for (caller, want) in [
            (&["--pair", "a", "b", "listen"][..], "listen"),
            (&["--pair", "a", "b", "c", "d", "e", "listen"], "listen"),
            (&["-f", "F", "F", "--dir", "/repo", "migrate"], "migrate"),
            (&["-f", "F", "F", "-v", "migrate"], "migrate"),
            (&["-f", "F", "F", "--dry-run", "unpublish", "-r", "/repo"], "unpublish"),
            (&["-f", "", "F", "migrate"], "migrate"),
            (&["-f", "-", "F", "migrate"], "migrate"),
            (&["-f", "F", "--dir=/repo", "F2", "migrate"], "migrate"),
            (&["--pair", "--x=1", "b", "listen"], "listen"),
            (&["--", "a", "b", "listen"], "listen"),
            // A value given with `=` closes nothing (click `nargs=N`, yargs
            // arrays read on past it), clustered or not.
            (&["--pair=a", "b", "listen"], "listen"),
            (&["-p=a", "b", "listen"], "listen"),
            (&["-vp=a", "b", "--k=1", "listen"], "listen"),
            (&["--arr=a", "b", "--v", "listen"], "listen"),
            (&["--file=F", "F2", "migrate"], "migrate"),
            (&["--format=json", "pr", "list", "--search", "listen"], "listen"),
            (&["--output=-", "file", "listen"], "listen"),
            (&["-F", "F", "F", "MIGRATE"], "migrate"),
        ] {
            assert_eq!(hit(caller).map(|p| p.join(" ")), Some(want.to_owned()), "{caller:?}");
        }
        // Inside a multi-word entry, between its words.
        assert_eq!(hit(&["auth", "--pair", "a", "b", "token"]), Some(v(&["auth", "token"])));
        assert_eq!(hit(&["extension", "--pair", "a", "b", "install"]), Some(v(&["extension", "install"])));
        assert_eq!(hit(&["auth", "--format=json", "x", "token"]), Some(v(&["auth", "token"])), "click `nargs=2` on `auth`'s `--format` runs `auth token`");
        assert_eq!(hit(&["auth", "--pair=a", "b", "token"]), Some(v(&["auth", "token"])));
        assert_eq!(hit(&["--pair", "a", "b", "extension", "--pair", "c", "d", "install"]), Some(v(&["extension", "install"])));
        // A word of the entry among a flag's values may be the entry's own.
        assert_eq!(hit(&["--pair", "auth", "auth", "token"]), Some(v(&["auth", "token"])));
        // ... but a word between the entry's words, with no flag open there, ends it.
        assert_eq!(hit(&["--pair", "auth", "x", "token"]), None);
    }

    #[test]
    fn a_subcommand_first_call_is_never_read_as_a_blocked_one() {
        let blocked = vec![v(&["listen"]), v(&["status"]), v(&["auth", "token"])];
        let none: Vec<String> = Vec::new();
        for caller in [
            &["pr", "list", "--search", "listen"][..],
            &["rides", "status", "--json"],
            &["pr", "list", "--format=json", "--search", "listen"],
            &["rides", "status", "--format=json"],
            &["pr", "list", "--pair=a", "b", "listen"],
            &["", "rides", "listen"],
            &["-", "rides", "listen"],
            &["pr", "--", "listen"],
            &["pr", "--pair", "a", "b", "listen"],
            &["auth", "x", "token"],
            &["auth", "x", "--format=json", "token"],
        ] {
            assert_eq!(blocked_prefix(&blocked, &none, &none, &v(caller)), None, "{caller:?}");
        }
        // The manifest's trailing bare flag and the profile's own words take none of the caller's.
        assert_eq!(blocked_prefix(&blocked, &none, &v(&["--no-color"]), &v(&["rides", "status"])), None);
        assert_eq!(blocked_prefix(&blocked, &none, &v(&["--no-color", "--pair"]), &v(&["rides", "x", "status"])), None);
        assert_eq!(blocked_prefix(&blocked, &v(&["--profile", "listen"]), &none, &v(&["pr", "list"])), None);
        assert_eq!(blocked_prefix(&blocked, &v(&["--profile", "work"]), &none, &v(&["rides", "status"])), None);
        // ... while the caller's own first word still is one.
        assert_eq!(blocked_prefix(&blocked, &none, &v(&["--no-color"]), &v(&["status"])), Some(&blocked[1]));
        assert_eq!(blocked_prefix(&blocked, &v(&["--profile", "work"]), &none, &v(&["status"])), Some(&blocked[1]));
        // A flag ahead of the subcommand, `=` or not, errs toward blocking.
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["--format=json", "rides", "status"])), Some(&blocked[1]));
        // Leading lone `""` / `-` with no bare flag open still match the subcommand.
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["", "listen"])), Some(&blocked[0]));
        assert_eq!(blocked_prefix(&blocked, &none, &none, &v(&["-", "listen"])), Some(&blocked[0]));
    }

    #[test]
    fn scoped_flags_routing_and_bindings_see_past_a_flag_taking_many_values() {
        let rules = vec![BlockedFlagRule { subcommand: Some(v(&["alias", "set"])), flag: "--shell".into() }];
        let none: Vec<String> = Vec::new();
        assert_eq!(blocked_flag(&rules, &none, &none, &v(&["--pair", "a", "b", "alias", "set", "x", "y", "--shell"])), Some(&rules[0]));
        assert_eq!(blocked_flag(&rules, &none, &none, &v(&["alias", "--pair", "a", "b", "set", "--shell"])), Some(&rules[0]));
        assert_eq!(blocked_flag(&rules, &none, &none, &v(&["alias", "list", "--shell"])), None);
        // An empty scope (refused by the validator) holds everywhere.
        let empty = vec![BlockedFlagRule { subcommand: Some(Vec::new()), flag: "--shell".into() }];
        assert_eq!(blocked_flag(&empty, &none, &none, &v(&["x", "--shell"])), Some(&empty[0]));
        assert!(matches_subcommand_prefix(&[], &none, &none, &v(&["anything"])));
        assert!(matches_subcommand_prefix(&v(&["alias", "set"]), &none, &none, &v(&["--pair", "a", "b", "alias", "set"])));
        assert!(!matches_subcommand_prefix(&v(&["alias", "set"]), &none, &none, &v(&["alias", "list", "set"])));

        let create = ["spend-request", "create"];
        assert!(runs_subcommand(&v(&["--pair", "a", "b", "spend-request", "create"]), &create));
        assert!(runs_subcommand(&v(&["--format", "json", "x", "spend-request", "--pair", "a", "b", "create"]), &create));
        assert!(!runs_subcommand(&v(&["spend-request", "list", "create"]), &create));

        let bind = vec![ArgBinding { subcommand: v(&["session", "start"]), flag: "--browser".into(), value: "b-2".into(), unless_flag: None }];
        assert_eq!(bind_args(&bind, &[], &[], &v(&["--pair", "a", "b", "session", "start"])).unwrap(), v(&["--pair", "a", "b", "session", "start", "--browser", "b-2"]));
        let unbound = vec![ArgBinding { value: String::new(), ..bind[0].clone() }];
        assert!(bind_args(&unbound, &[], &[], &v(&["--pair", "a", "b", "session", "start"])).is_err(), "never runs unbound behind many values");
    }

    #[test]
    fn the_matcher_is_linear_on_repeated_words() {
        let prefix = v(&["a", "a", "a", "a", "b"]);
        let mut caller = vec!["-f".to_owned()];
        caller.extend(std::iter::repeat_n("a".to_owned(), 200));
        let none: Vec<String> = Vec::new();
        let started = std::time::Instant::now();
        assert!(!matches_subcommand_prefix(&prefix, &none, &none, &caller));
        caller.push("b".into());
        assert!(matches_subcommand_prefix(&prefix, &none, &none, &caller));
        // Long vectors of the most words a call may pass, many times over.
        let mut long = vec!["-f".to_owned()];
        long.extend(std::iter::repeat_n("a".to_owned(), ARGV_MOST.saturating_sub(1)));
        let deep = v(&["a"; 16]).into_iter().chain([String::from("b")]).collect::<Vec<_>>();
        for _ in 0..50 {
            assert!(!matches_subcommand_prefix(&deep, &none, &none, &long));
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
    }

    #[test]
    fn blocked_flags_refuse_only_the_callers_words() {
        let rules = vec![BlockedFlagRule { subcommand: None, flag: "--webhook".into() }, BlockedFlagRule { subcommand: Some(v(&["sync"])), flag: "-L".into() }];
        let none: Vec<String> = Vec::new();
        assert_eq!(blocked_flag(&rules, &none, &none, &v(&["sync", "--WEBHOOK=x"])), Some(&rules[0]));
        assert_eq!(blocked_flag(&rules, &none, &none, &v(&["sync", "--", "--webhook"])), Some(&rules[0]), "`--` hides no flag");
        assert_eq!(blocked_flag(&rules, &none, &none, &v(&["sync", "-sL"])), Some(&rules[1]), "a short flag in a cluster");
        assert_eq!(blocked_flag(&rules, &none, &none, &v(&["pull", "-sL"])), None, "scoped to `sync`");
        assert_eq!(blocked_flag(&rules, &none, &v(&["sync"]), &v(&["-L"])), Some(&rules[1]), "the manifest's words count toward the scope");
        assert_eq!(blocked_flag(&rules, &none, &v(&["--webhook"]), &v(&["sync"])), None, "a manifest's own flag is never refused");
        assert_eq!(blocked_flag(&rules, &none, &none, &v(&["--webhook-secret"])), None);
        assert!(blocked_flag_reason(&rules[1], "Tool").contains("`sync`"));
    }

    #[test]
    fn tier_allowlists_are_strict_and_monotonic() {
        let rules = IntegrationTierRules { read_only: Some(vec![v(&["pr", "list"]), v(&["repo", "view"])]), ..IntegrationTierRules::default() };
        let run = |granted, argv: &[&str]| tier_allows(&rules, granted, CapabilityTier::Admin, &v(argv));
        assert!(run(CapabilityTier::ReadOnly, &["pr", "list", "--json", "number"]).is_ok());
        assert!(run(CapabilityTier::ReadOnly, &["pr", "list", "--repo=a/b"]).is_ok(), "flags go after the subcommand");
        assert!(run(CapabilityTier::ReadOnly, &["repo", "view", "--json", "name", "-R=a/b"]).is_ok());
        for refused in [
            &["pr", "merge", "1"][..],
            &["--repo", "a/b", "pr", "list"],
            &["--repo=a/b", "pr", "list"],
            &["-R=a/b", "pr", "list"],
            &["-v", "pr", "list"],
            &["--", "pr", "list"],
            &["-", "pr", "list"],
            &["PR", "list"],
            &["--json"],
            &[],
        ] {
            assert!(run(CapabilityTier::ReadOnly, refused).is_err(), "{refused:?}");
        }
        assert!(run(CapabilityTier::ReadOnly, &["--repo=a/b", "pr", "list"]).unwrap_err().contains("the subcommand must come first, with no leading flags"));
        // `itm_01MA6QHKP3F6RWJ1N98G6AJCJV`: a `--flag=value` ahead of the
        // subcommand may take the next words too (click `nargs=2`: `--pair=a
        // status listen` runs `listen`), so no flag may lead.
        let status = IntegrationTierRules { read_only: Some(vec![v(&["status"])]), ..IntegrationTierRules::default() };
        let status_run = |argv: &[&str]| tier_allows(&status, CapabilityTier::ReadOnly, CapabilityTier::Admin, &v(argv));
        assert!(status_run(&["status"]).is_ok());
        assert!(status_run(&["status", "--pair=a", "b", "--k=1"]).is_ok());
        for refused in [&["--pair=a", "status", "listen"][..], &["-p=a", "status", "listen"], &["--arr=a", "status", "--k=1", "listen"], &["-vp=a", "status"]] {
            assert!(status_run(refused).is_err(), "{refused:?}");
            assert!(!allowlisted(status.read_only.as_deref().unwrap(), &v(refused)), "{refused:?}");
        }
        assert!(run(CapabilityTier::Standard, &["pr", "merge", "1"]).is_ok(), "standard has no list: everything not blocked");
        assert_eq!(required_tier(&rules, CapabilityTier::Admin, &v(&["pr", "list"])), CapabilityTier::ReadOnly);
        assert_eq!(required_tier(&rules, CapabilityTier::Admin, &v(&["pr", "merge"])), CapabilityTier::Standard);
        // Each level is held to its own list alone, as B0.7's runtime does.
        let both = IntegrationTierRules { read_only: Some(vec![v(&["status"])]), standard: Some(vec![v(&["click"])]), admin: None };
        assert!(tier_allows(&both, CapabilityTier::Standard, CapabilityTier::Admin, &v(&["click"])).is_ok());
        assert!(tier_allows(&both, CapabilityTier::Standard, CapabilityTier::Admin, &v(&["type"])).is_err());
        assert!(tier_allows(&both, CapabilityTier::Admin, CapabilityTier::Admin, &v(&["type"])).is_ok());
        // A standard list holds a standard grant on a read-only profile too.
        let standard_only = IntegrationTierRules { standard: Some(vec![v(&["click"])]), ..IntegrationTierRules::default() };
        assert!(tier_allows(&standard_only, CapabilityTier::Standard, CapabilityTier::ReadOnly, &v(&["type"])).is_err());
        assert!(tier_allows(&standard_only, CapabilityTier::Standard, CapabilityTier::ReadOnly, &v(&["click"])).is_ok());
        // With no read-only list, read-only runs only a read-only sign-in.
        let bare = IntegrationTierRules::default();
        assert!(tier_allows(&bare, CapabilityTier::ReadOnly, CapabilityTier::ReadOnly, &v(&["anything"])).is_ok());
        assert!(tier_allows(&bare, CapabilityTier::ReadOnly, CapabilityTier::Standard, &v(&["anything"])).is_err());
    }

    #[test]
    fn offered_tiers_hold_grants_and_profiles_down_never_up() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        // `read_only`-only with a read-only list (Shopify): a legacy standard
        // grant and a profileless admin own both run as read-only, under the list.
        let listed = IntegrationTierRules { read_only: Some(vec![v(&["store", "info"])]), ..IntegrationTierRules::default() };
        for (granted, own) in [(Standard, Standard), (Standard, Admin), (Admin, Admin), (ReadOnly, ReadOnly)] {
            assert!(tier_allows_offered(&listed, &[ReadOnly], granted, own, &v(&["store", "info"])).is_ok(), "{granted:?}/{own:?}");
            assert!(tier_allows_offered(&listed, &[ReadOnly], granted, own, &v(&["hydrogen", "init", "x"])).is_err(), "{granted:?}/{own:?}");
        }
        // `read_only`-only with no lists (edgartools, whoop): no regression.
        let bare = IntegrationTierRules::default();
        for (granted, own) in [(Standard, Standard), (Standard, Admin), (ReadOnly, Standard), (ReadOnly, ReadOnly)] {
            assert!(tier_allows_offered(&bare, &[ReadOnly], granted, own, &v(&["anything"])).is_ok(), "{granted:?}/{own:?}");
        }
        // Multi-tier (GitHub): a read-only grant on an admin profile with no read-only list is still refused.
        let all = [ReadOnly, Standard, Admin];
        assert!(tier_allows_offered(&bare, &all, ReadOnly, Admin, &v(&["pr", "merge"])).is_err());
        assert!(tier_allows_offered(&bare, &all, Standard, Admin, &v(&["pr", "merge"])).is_ok());
        // `standard`-only: a legacy read-only grant or profile runs nothing.
        assert!(tier_allows_offered(&bare, &[Standard], ReadOnly, Standard, &v(&["x"])).unwrap_err().contains("below every level"));
        assert!(tier_allows_offered(&bare, &[Standard], Standard, ReadOnly, &v(&["x"])).unwrap_err().contains("below every level"));
        assert!(tier_allows_offered(&bare, &[Standard], Admin, Admin, &v(&["x"])).is_ok());
        // A gap (`[read_only, admin]`): a legacy standard sign-in stays one
        // that can write, so a read-only grant with no list runs none of
        // it, and is told the next level offered, never `standard`.
        let gap = tier_allows_offered(&bare, &[ReadOnly, Admin], ReadOnly, Standard, &v(&["x"])).unwrap_err();
        assert!(gap.contains("admin") && !gap.contains("standard"), "{gap}");
        assert!(tier_allows_offered(&bare, &[ReadOnly, Admin], ReadOnly, Admin, &v(&["x"])).unwrap_err().contains("admin"));
        assert!(tier_allows_offered(&bare, &[ReadOnly, Admin], ReadOnly, ReadOnly, &v(&["x"])).is_ok());
        assert!(tier_allows_offered(&bare, &[ReadOnly, Admin], Admin, Standard, &v(&["x"])).is_ok());
        // Every level: the A3 rule as it was, naming `standard`.
        assert!(tier_allows_offered(&bare, &all, ReadOnly, Standard, &v(&["x"])).unwrap_err().contains("standard grant"));
        // None offered: exactly `tier_allows`.
        assert_eq!(tier_allows_offered(&listed, &[], ReadOnly, Admin, &v(&["hydrogen"])), tier_allows(&listed, ReadOnly, Admin, &v(&["hydrogen"])));
        assert_eq!(tier_allows_offered(&bare, &[], ReadOnly, Standard, &v(&["x"])), tier_allows(&bare, ReadOnly, Standard, &v(&["x"])));
        // The least offered grant a call needs.
        assert_eq!(required_tier_offered(&listed, &[ReadOnly], Admin, &v(&["store", "info"])), Some(ReadOnly));
        assert_eq!(required_tier_offered(&listed, &[ReadOnly], Admin, &v(&["hydrogen", "init"])), None);
        assert_eq!(required_tier_offered(&bare, &[Standard], Admin, &v(&["x"])), Some(Standard));
        assert_eq!(required_tier_offered(&listed, &all, Admin, &v(&["hydrogen"])), Some(Standard));
        assert_eq!(required_tier_offered(&listed, &[], Admin, &v(&["hydrogen"])), Some(required_tier(&listed, Admin, &v(&["hydrogen"]))));
    }

    #[test]
    fn a_helpers_ids_never_inject_a_flag_or_a_path() {
        let (long, longest) = ("a".repeat(129), "a".repeat(128));
        for bad in ["--all", "-f", "../x", "a/b", "a\\b", "id\n--evil", "id --evil", "", "a..b", "x\0", ".hidden", long.as_str()] {
            assert!(arg_id_check("browser", bad).is_err(), "{bad:?}");
        }
        for ok in ["b-1", "chrome:default", "A1.b_c", "s-42", longest.as_str()] {
            assert!(arg_id_check("browser", ok).is_ok(), "{ok:?}");
        }
        let replace = v(&["daemon", "pair", "--replace", BROWSER_ID]);
        assert_eq!(fill_id(&replace, BROWSER_ID, "browser", Some("b-1")).unwrap(), v(&["daemon", "pair", "--replace", "b-1"]));
        assert!(fill_id(&replace, BROWSER_ID, "browser", Some("--all")).is_err());
        assert!(fill_id(&replace, BROWSER_ID, "browser", None).unwrap_err().starts_with(INVALID_ARG));
        assert!(fill_id(&replace, BROWSER_ID, "browser", Some("--all")).unwrap_err().starts_with(INVALID_ARG));
        let smoke = v(&["session", "start", "--json"]);
        assert_eq!(fill_id(&smoke, BROWSER_ID, "browser", Some("b-1")).unwrap(), smoke, "never invented where the template names none");
        assert_eq!(cleanup_args(&v(&["session", "stop", SESSION_ID]), Some("--all")), None, "a helper saying `--all` is never believed");
        assert_eq!(cleanup_args(&v(&["session", "stop", SESSION_ID]), Some("../x")), None);
        let proof = HostProof("deadbeef".repeat(8));
        assert!(!format!("{proof:?}").contains("deadbeef"));
    }

    #[test]
    fn isolation_and_the_baseline_are_never_the_hubs_to_set() {
        for name in ["HOME", "XDG_CONFIG_HOME", "TMPDIR", "BAKU_RUNTIME_DIR", "DO_NOT_TRACK", "PATH", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "NODE_OPTIONS", "GIT_SSL_NO_VERIFY", "home", "BUN_BE_BUN", "BUN_OPTIONS", "BUN_INSPECT", "BUN_INSPECT_PRELOAD"] {
            assert!(env_reserved(name), "{name}");
        }
        for name in ["GH_PROMPT_DISABLED", "GH_PAGER_X", "STRIPE_API_KEY", "AWS_PROFILE"] {
            assert!(!env_reserved(name), "{name}");
        }
        assert!(env_name_ok("GH_TOKEN") && !env_name_ok("gh_token") && !env_name_ok("1X") && !env_name_ok(""));
        assert!(profile_key_check("work").is_ok() && profile_key_check("../x").is_err() && profile_key_check("Work").is_err());
        assert!(program_check("gh").is_ok() && program_check("/bin/sh").is_err() && program_check("../gh").is_err() && program_check("a b").is_err());
        assert!(check_argv(&v(&["a", "b"])).is_ok() && check_argv(&["a\0".to_owned()]).is_err());
    }

    /// Platform Enabler E2: Java runs a JAR only as `java -jar ./<name>.jar`,
    /// those two words first: no JVM flag before them, no other
    /// interpreter, no path out of the package and nothing but a `.jar`.
    #[test]
    fn java_is_pinned_only_by_a_leading_jar_in_the_package() {
        for (program, args) in [
            ("java", v(&["-jar", "./Mustang-CLI-2.27.0.jar"])),
            ("java", v(&["-jar", "./Mustang-CLI-2.27.0.jar", "--action", "validate"])),
            ("/usr/bin/java", v(&["-jar", "./lib/tool.jar"])),
            ("java21", v(&["-jar", "./Tool.JAR"])),
            ("java.exe", v(&["-jar", "./a.jar"])),
        ] {
            assert!(pins_script(program, &args), "{program} {args:?}");
            assert_eq!(pinned_len(true, &args), 2, "{args:?}");
        }
        for (program, args) in [
            ("java", v(&["-cp", "./a.jar", "-jar", "./a.jar"])),
            ("java", v(&["-classpath", "./a.jar", "Main"])),
            ("java", v(&["-javaagent:./agent.jar", "-jar", "./a.jar"])),
            ("java", v(&["-agentlib:jdwp=transport=dt_socket", "-jar", "./a.jar"])),
            ("java", v(&["-Dx=y", "-jar", "./a.jar"])),
            ("java", v(&["-Xmx1g", "-jar", "./a.jar"])),
            ("java", v(&["@./args.txt", "-jar", "./a.jar"])),
            ("java", v(&["-jar"])),
            ("java", v(&["-jar", "a.jar"])),
            ("java", v(&["-jar", "../a.jar"])),
            ("java", v(&["-jar", "./../a.jar"])),
            ("java", v(&["-jar", "/tmp/a.jar"])),
            ("java", v(&["-jar", "./lib/../a.jar"])),
            ("java", v(&["-jar", "./a.zip"])),
            ("java", v(&["-jar", "./a.jar.sh"])),
            ("java", v(&["-jar", "./.jar"])),
            ("java", v(&["-jar", "./lib/.jar"])),
            ("java", v(&["-jar", "./a.jar/"])),
            ("java", v(&["-jar", "./a b.jar"])),
            ("java", v(&["-jar", "./a\\b.jar"])),
            ("java", v(&["-jar", ""])),
            ("java", v(&["-m", "mod"])),
            ("node", v(&["-jar", "./a.jar"])),
            ("python3", v(&["-jar", "./a.jar"])),
            ("javaw", v(&["-jar", "./a.jar"])),
        ] {
            assert!(!pins_script(program, &args), "{program} {args:?}");
        }
        assert!(pinned_jar_ok("./a.jar") && pinned_jar_ok("./x/Y.Jar") && !pinned_jar_ok("./.JAR") && !pinned_jar_ok("./a.jarx"));
        assert!(interpreter_isolation(&interpreter_family("java"), 2).is_empty());
        for name in ["CLASSPATH", "IBM_JAVA_OPTIONS", "OPENJ9_JAVA_OPTIONS", "JAVA_HOME", "JAVA_LIBRARY_PATH", "classpath", "java_home", "JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS"] {
            assert!(is_dangerous_env(name) && env_reserved(name), "{name}");
        }
        // `#51068` (Review 1 N1): ImageMagick's policy and coder folders.
        for name in ["MAGICK_CONFIGURE_PATH", "MAGICK_CODER_MODULE_PATH", "MAGICK_CODER_FILTER_PATH", "MAGICK_HOME", "magick_configure_path", "magick_home"] {
            assert!(is_dangerous_env(name) && env_reserved(name), "{name}");
        }
        assert!(!is_dangerous_env("MAGICK_THREAD_LIMIT") && !is_dangerous_env("MAGICK_MEMORY_LIMIT"));
    }

    /// Review 1 N2 (#13527): the node's backstop refuses every variable a
    /// manifest may never set, so `env_reserved` never drifts behind
    /// `pill-plugin`'s checks again, and keeps everything it refused before.
    #[test]
    fn env_reserved_is_a_superset_of_the_manifests_dangerous_env() {
        let mut names: Vec<String> = DANGEROUS_ENV.iter().map(|name| (*name).to_owned()).collect();
        for prefix in DANGEROUS_ENV_PREFIXES {
            names.push(format!("{prefix}X"));
            names.push(format!("{prefix}PRELOAD_1"));
        }
        for word in DANGEROUS_ENV_WORDS {
            names.push((*word).to_owned());
            names.push(format!("TOOL_{word}"));
            names.push(format!("{word}_CHECKS"));
            names.push(format!("A_{word}_B"));
        }
        for name in names.iter().flat_map(|name| [name.clone(), name.to_ascii_lowercase()]) {
            assert!(is_dangerous_env(&name), "{name}");
            assert!(env_reserved(&name), "{name} is dangerous but not reserved");
        }
        // Bun's escape hatches and debugger: already reserved in #13778, so
        // not among the ones Review 1 found missing, and dangerous too.
        for name in ["BUN_BE_BUN", "BUN_OPTIONS", "BUN_INSPECT", "BUN_INSPECT_PRELOAD"] {
            assert!(is_dangerous_env(name) && env_reserved(name) && env_reserved(&name.to_ascii_lowercase()), "{name}");
        }
        // The ones Review 1 (#13527) found the node's backstop missing.
        for name in [
            "ELECTRON_RUN_AS_NODE", "DOTNET_STARTUP_HOOKS", "LUA_INIT", "LUA_INIT_5_4", "LUA_PATH", "LUA_CPATH", "GCONV_PATH", "PYTHONUSERBASE",
            "PYTHONSAFEPATH", "GOSUMDB", "CLOUDSDK_AUTH_DISABLE_SSL_VALIDATION", "RCLONE_NO_CHECK_CERTIFICATE", "NPM_STRICT_SSL", "DOCKER_TLS_VERIFY", "PIP_VERIFY_SSL", "AZURE_CLI_DISABLE_CONNECTION_VERIFICATION",
            "PYTHONHTTPSVERIFY", "PATHEXT", "COMSPEC", "ZDOTDIR", "PERLLIB", "GIT_EXTERNAL_DIFF", "GIT_PROXY_COMMAND", "GIT_TEMPLATE_DIR", "GH_BROWSER", "LESS", "LESSOPEN", "LESSCLOSE", "LOCALDOMAIN",
            "HOSTALIASES", "RES_OPTIONS",
        ] {
            assert!(env_reserved(name) && env_reserved(&name.to_ascii_lowercase()), "{name}");
        }
        // Everything the backstop refused before it was built on the shared lists.
        for name in [
            "PATH", "SHELL", "IFS", "ENV", "BASH_ENV", "PS4", "PROMPT_COMMAND", "NODE_OPTIONS", "NODE_PATH", "PYTHONPATH", "PYTHONSTARTUP", "PYTHONHOME", "PERL5LIB", "PERL5OPT", "RUBYLIB", "RUBYOPT", "GEM_HOME",
            "GEM_PATH", "JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS", "CLASSPATH", "GIT_EXEC_PATH", "GIT_SSH", "GIT_SSH_COMMAND", "GIT_ASKPASS", "SSH_ASKPASS", "EDITOR", "VISUAL", "PAGER", "BROWSER",
            "SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE", "REQUESTS_CA_BUNDLE", "NODE_EXTRA_CA_CERTS", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY", "USER", "LOGNAME", "LD_PRELOAD",
            "DYLD_INSERT_LIBRARIES", "XDG_CONFIG_HOME", "BASH_FUNC_X%%", "NPM_CONFIG_PREFIX", "GIT_CONFIG", "GIT_CONFIG_GLOBAL", "GIT_CONFIGX", "BUN_INSPECTOR_HOME", "VAULT_SKIP_VERIFY", "GIT_SSL_NO_VERIFY",
            "ACME_INSECURE", "NODE_TLS_REJECT_UNAUTHORIZED", "SSLKEYLOGFILE", "CONSUL_HTTP_SSL_VERIFY", "HOME",
        ] {
            assert!(env_reserved(name), "{name} was reserved before");
        }
        for (name, _) in ISOLATED_ENV.iter().chain(TELEMETRY_BASELINE) {
            assert!(env_reserved(name), "{name}");
        }
        // #33729 M3: what the node itself tells a hosted server, any case.
        for name in HOST_SET_ENV.iter().flat_map(|name| [(*name).to_owned(), name.to_ascii_lowercase()]) {
            assert!(env_reserved(&name), "{name} is the host's to set");
        }
        assert!(HOST_SET_ENV.contains(&"PILL_THREAD_ID"));
        // Ordinary inputs still pass.
        for name in ["GH_TOKEN", "STRIPE_API_KEY", "AWS_PROFILE", "BUN_DISABLE_TELEMETRY", "NO_COLOR", "GH_PROMPT_DISABLED", "LUA_VERSION", "GOPROXY_X"] {
            assert!(!env_reserved(name), "{name}");
        }
    }

    #[test]
    fn url_encoding_by_table_matches_format_for_every_byte() {
        // The hex table writes exactly what `format!("%{b:02X}")` did (`#21275` Minor 6).
        let all: Vec<u8> = (0..=255u8).collect();
        for lower in [false, true] {
            for (keep, plus) in [(&b""[..], false), (&b"/"[..], false), (&b""[..], true), (&b"/"[..], true)] {
                let mut want = String::new();
                for &b in &all {
                    if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) || keep.contains(&b) {
                        want.push(b as char);
                    } else if plus && b == b' ' {
                        want.push('+');
                    } else if lower {
                        want.push_str(&format!("%{b:02x}"));
                    } else {
                        want.push_str(&format!("%{b:02X}"));
                    }
                }
                assert_eq!(url_encoded_as(&all, lower, keep, plus), want, "lower {lower} keep {keep:?} plus {plus}");
            }
        }
    }

    #[test]
    fn every_form_of_a_secret_is_scrubbed() {
        let secret = "s3cr3t/t0ken+v@lue".to_owned();
        let forms = secret_forms(&secret);
        let said = format!("raw {secret} json {} url {} b64 {}", serde_json::to_string(&secret).unwrap(), url_encoded_as(secret.as_bytes(), false, b"", false), base64(secret.as_bytes(), STANDARD, true));
        let scrubbed = scrub(&said, std::slice::from_ref(&secret));
        for form in &forms {
            assert!(!scrubbed.contains(form.as_str()), "{form} in {scrubbed}");
        }
        assert!(scrubbed.contains(REDACTED));
        assert_eq!(scrub("short abc", &["abc".into()]), "short abc", "too short to scrub");
        assert_eq!(base64(b"Man", STANDARD, true), "TWFu");
        assert_eq!(base64(b"Ma", STANDARD, true), "TWE=");
        assert_eq!(base64(b"M", URL_SAFE, false), "TQ");
        // Inside a longer base64 value, at any byte offset.
        let token = "tok_live_abcdef123456".to_owned();
        for user in ["u", "us", "use"] {
            let basic = format!("Authorization: Basic {}", base64(format!("{user}:{token}").as_bytes(), STANDARD, true));
            assert!(scrub(&basic, std::slice::from_ref(&token)).contains(REDACTED), "{basic}");
        }
        // Python's `quote`, which keeps `/`.
        let kept = "a/b/secret-value".to_owned();
        let quoted = format!("q={}", url_encoded_as(kept.as_bytes(), false, b"", false).replace("%2F", "/"));
        assert!(scrub(&quoted, std::slice::from_ref(&kept)).contains(REDACTED), "{quoted}");
    }

    /// `#19020` P1-3: an AWS session token in a presigned URL or a SigV4
    /// `--debug` log (single and double percent-encoded, Python's `quote`
    /// in either case of hex, `quote_plus`), JSON-escaped (standard, Go's
    /// HTML-safe, PHP's `\/`) and in base64 (direct, `Basic user:secret`)
    /// is scrubbed whole.
    #[test]
    fn a_session_token_is_scrubbed_in_every_encoding_a_tool_prints() {
        let token = "FwoGZXIvYXdzE+Ab/Cd==".to_owned();
        let encoded = [
            "FwoGZXIvYXdzE%2BAb%2FCd%3D%3D",
            "FwoGZXIvYXdzE%2bAb%2fCd%3d%3d",
            "FwoGZXIvYXdzE%2BAb/Cd%3D%3D",
            "FwoGZXIvYXdzE%2bAb/Cd%3d%3d",
            "FwoGZXIvYXdzE%252BAb%252FCd%253D%253D",
            "FwoGZXIvYXdzE%252bAb%252fCd%253d%253d",
            "FwoGZXIvYXdzE+Ab\\/Cd==",
            "RndvR1pYSXZZWGR6RStBYi9DZD09",
        ];
        for form in encoded {
            let said = format!("GET /?X-Amz-Security-Token={form}&X-Amz-Date=20261217T000000Z");
            let out = scrub(&said, std::slice::from_ref(&token));
            assert_eq!(out, format!("GET /?X-Amz-Security-Token={REDACTED}&X-Amz-Date=20261217T000000Z"), "{form}");
        }
        assert!(secret_forms(&token).iter().all(|form| !form.starts_with("fwogzxiv")), "the token's own letters keep their case");
        let spaced = "pass word/x+y=z".to_owned();
        for form in ["pass+word%2Fx%2By%3Dz", "pass+word%2fx%2by%3dz", "pass+word/x%2By%3Dz", "pass%20word%2Fx%2By%3Dz"] {
            assert_eq!(scrub(&format!("password={form}&next=1"), std::slice::from_ref(&spaced)), format!("password={REDACTED}&next=1"), "{form}");
        }
        // Only the outer quotes go (`#20890` R1 Minor 1): a secret ending in
        // `"` keeps its escaped one.
        let quoted = "abc123\"".to_owned();
        assert!(secret_forms(&quoted).contains(&"abc123\\\"".to_owned()), "{:?}", secret_forms(&quoted));
        assert_eq!(scrub("{\"k\":\"abc123\\\"\"}", std::slice::from_ref(&quoted)), format!("{{\"k\":\"{REDACTED}\"}}"));
        let html = "a<b>c&d\"e/F12".to_owned();
        for form in ["a<b>c&d\\\"e/F12", "a\\u003cb\\u003ec\\u0026d\\\"e/F12", "a\\u003cb\\u003ec\\u0026d\\\"e\\/F12", "a<b>c&d\\\"e\\/F12"] {
            assert_eq!(scrub(&format!("{{\"k\":\"{form}\"}}"), std::slice::from_ref(&html)), format!("{{\"k\":\"{REDACTED}\"}}"), "{form}");
        }
        for user in ["AKIA:", "AKIAX:", "AKIAXY:"] {
            let basic = format!("Authorization: Basic {}", base64(format!("{user}{token}").as_bytes(), STANDARD, true));
            let out = scrub(&basic, std::slice::from_ref(&token));
            // What is left encodes only `user` and the few characters that
            // mix their bits with the token's.
            assert!(out.contains(REDACTED) && basic.len() - (out.len() - REDACTED.len()) >= token.len() * 4 / 3 - 2, "{basic} -> {out}");
        }
    }

    /// `#22258` Note: forms that overlap, nest, touch or overlap themselves
    /// are each scrubbed whole as one [`REDACTED`], never one first and the
    /// rest of another left behind.
    #[test]
    fn overlapping_nested_and_touching_forms_are_scrubbed_whole() {
        let (a, b) = ("AAAA_secret_XYZW1", "XYZW1-tail-of-another-key");
        let joined = "x AAAA_secret_XYZW1-tail-of-another-key y";
        for forms in [v(&[a, b]), v(&[b, a])] {
            assert_eq!(scrub_with_forms(joined, &forms), format!("x {REDACTED} y"), "{forms:?}");
        }
        // The other way round: the later-listed one starts first.
        let (c, d) = ("head-of-key-AAAA_sec", "AAAA_secret_XYZW1");
        for forms in [v(&[c, d]), v(&[d, c])] {
            assert_eq!(scrub_with_forms("<head-of-key-AAAA_secret_XYZW1>", &forms), format!("<{REDACTED}>"), "{forms:?}");
        }
        for secrets in [vec![a.to_owned(), b.to_owned()], vec![b.to_owned(), a.to_owned()]] {
            let out = scrub(joined, &secrets);
            assert_eq!(out, format!("x {REDACTED} y"), "{secrets:?}");
        }
        // A chain of three.
        let chain = v(&["AAAAAA_111", "111_BBBBBB", "BBBB_CCCCCC"]);
        assert_eq!(scrub_with_forms("<AAAAAA_111_BBBBBB_CCCCCC>", &chain), format!("<{REDACTED}>"));
        // Nested: an outer one holding an inner one, in either order.
        let (outer, inner) = ("postgres://admin:INNER_PASS_123456@db", "INNER_PASS_123456");
        for forms in [v(&[outer, inner]), v(&[inner, outer])] {
            assert_eq!(scrub_with_forms(&format!("url={outer}/prod pw={inner}"), &forms), format!("url={REDACTED}/prod pw={REDACTED}"));
        }
        // Touching: one run, one marker.
        let (s1, s2) = ("first_secret_1", "second_secret_2");
        assert_eq!(scrub_with_forms(&format!("[{s1}{s2}]"), &v(&[s1, s2])), format!("[{REDACTED}]"));
        assert_eq!(scrub(&format!("{s1}{s2}"), &[s1.to_owned(), s2.to_owned()]), REDACTED);
        // A form that overlaps itself: every start.
        assert_eq!(scrub_with_forms("xababababy", &v(&["ababab"])), format!("x{REDACTED}y"));
        assert_eq!(merged_match_intervals(b"abababab", &["ababab"]), vec![(0, 8)]);
        assert_eq!(merged_match_intervals(b"ab_ababab_abababab", &["ababab"]), vec![(3, 9), (10, 18)]);
        assert_eq!(merged_match_intervals(b"aaaa", &["aa", "b"]), vec![(0, 4)]);
        assert_eq!(merged_match_intervals(b"ab..ab", &["ab"]), vec![(0, 2), (4, 6)], "apart: two");
        // Characters of several bytes next to and inside overlapping forms.
        let wide = v(&["密钥_secret", "secret_钥匙"]);
        assert_eq!(scrub_with_forms("é密钥_secret_钥匙ü", &wide), format!("é{REDACTED}ü"));
        assert_eq!(scrub_with_forms("密钥_secret密钥_secret", &wide), REDACTED);
        assert_eq!(scrub_with_forms("ü密钥_secre", &wide), "ü密钥_secre", "a piece is no form");
        // Nothing to look for, an empty form, or no match: the text as is.
        assert_eq!(scrub_with_forms("plain text", &[]), "plain text");
        assert_eq!(scrub_with_forms("plain text", &v(&[""])), "plain text");
        assert_eq!(scrub_with_forms("plain text", &v(&["", "nowhere_here"])), "plain text");
        assert_eq!(scrub_with_forms("", &v(&["secret"])), "");
        assert!(merged_match_intervals(b"abc", &[""]).is_empty());
        assert!(merged_match_intervals(b"", &["abc"]).is_empty());
        assert!(merged_match_intervals::<&str>(b"abc", &[]).is_empty());
        assert!(merged_match_intervals(b"ab", &["abc"]).is_empty(), "longer than the text");
        assert_eq!(merged_match_intervals(b"abc", &["abc"]), vec![(0, 3)]);
    }

    /// The tail and cut rules the node and the plugin runner share
    /// (`#22128` Note): a cut-off start of a form at the end, and a cut
    /// never inside a whole form.
    #[test]
    fn a_cut_off_forms_start_and_a_cut_outside_whole_forms_are_shared() {
        let forms = scrub_forms(&["Tk9aB3cD4eF5".to_owned(), "short".to_owned()]);
        assert_eq!(partial_secret_tail("...Tk9aB3", &forms), 6);
        assert_eq!(partial_secret_tail_bytes(b"...Tk9aB3", &forms), 6);
        assert_eq!(partial_secret_tail("...Tk9aB3cD4eF5", &forms), 0, "a whole form is scrubbed, not cut");
        assert_eq!(partial_secret_tail_bytes(b"...", &forms), 0);
        assert_eq!(partial_secret_tail_bytes(b"...x", &v(&["", "xyz"])), 1, "an empty pattern starts nothing");
        // On a character's boundary only, for text.
        let wide = v(&["密钥密钥"]);
        assert_eq!(partial_secret_tail("ab密钥密", &wide), 9);
        assert_eq!(partial_secret_tail("ab密钥", &wide), 6);
        assert_eq!(partial_secret_tail_bytes(&"ab密钥密".as_bytes()[..10], &wide), 8, "bytes: any prefix");
        // A cut inside a whole form goes back to its start, and again.
        let chain = v(&["AAAA_secret_XYZW1", "XYZW1-tail-of-another-key"]);
        let text = "....AAAA_secret_XYZW1-tail";
        let cut = text.len() - partial_secret_tail(text, &chain);
        assert_eq!(cut, "....AAAA_secret_".len());
        assert_eq!(cut_outside_patterns(text.as_bytes(), cut, &chain), 4);
        // Never through text that is no form.
        let dots = ".".repeat(50);
        let dotted = v(&[".hidden_token_9"]);
        assert_eq!(cut_outside_patterns(dots.as_bytes(), 49, &dotted), 49);
        assert_eq!(cut_outside_patterns(b"abc", 99, &dotted), 3, "kept to the length");
        assert_eq!(cut_outside_patterns(b"abc", 2, &v(&[""])), 2, "an empty pattern is skipped");
        // A form that overlaps itself, cut in its last copy.
        assert_eq!(cut_outside_patterns(b"xababababy", 8, &v(&["ababab"])), 1);
    }

    /// `itm_01M9SP7G86TJJTMJSEVA6TVFNJ`: a `yargs` CLI reads a dotted flag
    /// as a nested key on its name, past exact-name blocked flags and
    /// pinned `runtime.args` (Bruno's `--sandbox`, Neon's `--no-analytics`,
    /// cf's `--temporary-account`).
    #[test]
    fn dotted_flags_are_refused_in_every_form_yargs_reads_one() {
        for bad in [
            "--sandbox.x=1",
            "--sandbox.developer",
            "--no-sandbox.x",
            "--sandbox.x=safe",
            "--analytics.x=1",
            "--no-analytics.x",
            "--temporary-account.x=1",
            "--temporaryAccount.x=1",
            "---a.b",
            "---sandbox.x=1",
            "--a.",
            "--.b",
            "--a.=1",
            "--A.B=x=y",
            "-s.x=1",
            "-s.x",
            "-a.=1",
            "-a.==1",
            "-1.x",
            "-1.5=x",
            "-1.",
            "-1.2.3",
            "-é.b",
            "-.b",
            "-..x",
            // `short-option-groups: false` reads these as long flags.
            "-sandbox.x=1",
            "-sandbox.developer",
            "-analytics.x=1",
            "-temporary-account.x=1",
            "-ab.c",
            "-d1.5",
        ] {
            let call = v(&["run", "req.bru", bad]);
            assert_eq!(dotted_flag(&call).map(String::as_str), Some(bad), "{bad} passed");
        }
        for ok in [
            "--no-analytics",
            "--env=prod.env",
            "--endpoint=https://a.b/c",
            "--output",
            "report.json",
            "req.bru",
            "--",
            "-",
            "./--a.b",
            "a--b.c",
            "-1.5",
            "-10.25",
            "-.5",
            "-x=a.b",
            "-d",
            " --a.b",
            "",
        ] {
            assert!(dotted_flag(&v(&["run", ok])).is_none(), "{ok:?} refused");
        }
        let behind = v(&["run", "--", "--sandbox.x=1"]);
        assert_eq!(dotted_flag(&behind).map(String::as_str), Some("--sandbox.x=1"), "`--` hides nothing");
        assert!(dotted_flag(&[]).is_none());
        let reason = dotted_flag_reason("Bruno");
        assert!(reason.starts_with("Bruno never takes a dotted flag"), "{reason}");
        for word in ["sandbox", "s3cr3t", "x=1"] {
            assert!(!reason.contains(word), "the caller's word is never echoed: {reason}");
        }
    }

    #[test]
    fn block_dotted_flags_travels_only_when_set_and_an_older_hub_reads_as_off() {
        let plain = IntegrationRunSpec { integration_id: "bruno".into(), profile: "work".into(), program: "bru".into(), ..IntegrationRunSpec::default() };
        assert!(serde_json::to_value(&plain).unwrap().get("block_dotted_flags").is_none(), "off is never sent");
        let older: IntegrationRunSpec = serde_json::from_value(json!({ "integration_id": "bruno", "profile": "work", "program": "bru" })).unwrap();
        assert!(!older.block_dotted_flags);
        let on = IntegrationRunSpec { block_dotted_flags: true, ..plain };
        let wire = serde_json::to_value(&on).unwrap();
        assert_eq!(wire["block_dotted_flags"], true);
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), on);
    }

    #[test]
    fn disallow_stdin_travels_only_when_set_and_an_older_hub_reads_as_off() {
        let plain = IntegrationRunSpec { integration_id: "github".into(), profile: "work".into(), program: "gh".into(), ..IntegrationRunSpec::default() };
        assert!(serde_json::to_value(&plain).unwrap().get("disallow_stdin").is_none(), "off is never sent");
        let older: IntegrationRunSpec = serde_json::from_value(json!({ "integration_id": "github", "profile": "work", "program": "gh" })).unwrap();
        assert!(!older.disallow_stdin);
        let on = IntegrationRunSpec { disallow_stdin: true, ..plain };
        let wire = serde_json::to_value(&on).unwrap();
        assert_eq!(wire["disallow_stdin"], true);
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), on);
    }

    #[test]
    fn normalize_blocked_flags_travels_only_when_set_and_an_older_hub_reads_as_off() {
        let plain = IntegrationRunSpec { integration_id: "deno".into(), profile: "work".into(), program: "deno".into(), ..IntegrationRunSpec::default() };
        assert!(serde_json::to_value(&plain).unwrap().get("normalize_blocked_flags").is_none(), "off is never sent");
        let older: IntegrationRunSpec = serde_json::from_value(json!({ "integration_id": "deno", "profile": "work", "program": "deno" })).unwrap();
        assert!(!older.normalize_blocked_flags);
        let on = IntegrationRunSpec { normalize_blocked_flags: true, ..plain };
        let wire = serde_json::to_value(&on).unwrap();
        assert_eq!(wire["normalize_blocked_flags"], true);
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), on);
    }

    fn flag_rules(flags: &[&str]) -> Vec<BlockedFlagRule> {
        flags.iter().map(|flag| BlockedFlagRule { subcommand: None, flag: (*flag).to_owned() }).collect()
    }

    /// `itm_01MA965VW00ER296EPZP4WQN86`: a `yargs` CLI (bruno, wrangler)
    /// reads a flag word's name up to its first line terminator, so the
    /// exact rule cuts a long flag's name there too; a one-letter flag and
    /// every multi-line value keep running as they did.
    #[test]
    fn an_exact_blocked_flag_cut_by_a_line_terminator_is_refused_and_multi_line_values_run() {
        let rules = flag_rules(&["--sandbox", "--no-sandbox", "--temporary-account", "-L", "-rc"]);
        for (word, flag) in [
            ("--sandbox\u{2028}", "--sandbox"),
            ("--sandbox\u{2028}x", "--sandbox"),
            ("--sandbox\n", "--sandbox"),
            ("--sandbox\r", "--sandbox"),
            ("--sandbox\u{2029}", "--sandbox"),
            ("--SANDBOX\n=developer", "--sandbox"),
            ("--sandbox\r\nx=1", "--sandbox"),
            ("--no-sandbox\u{2028}x", "--no-sandbox"),
            ("--temporary-account\u{2028}", "--temporary-account"),
            ("--temporary-account\nx", "--temporary-account"),
            ("-rc\u{2029}x", "-rc"),
            ("-L\nx", "-L"),
            ("-s\nL", "-L"),
            ("-sL", "-L"),
        ] {
            assert!(passes_flag(word, flag), "{word:?}");
            assert_eq!(blocked_flag(&rules, &[], &[], &v(&["run", word])).map(|r| r.flag.as_str()), Some(flag), "{word:?}");
        }
        for (argv, why) in [
            (v(&["run", "--body=line1\nline2"]), "a value after `=`"),
            (v(&["run", "--sandbox-x\nmore"]), "another name before the terminator"),
            (v(&["run", "--x\n--sandbox"]), "the name is cut at the first terminator"),
            (v(&["run", "-m\"line1\nline2\""]), "a short flag's value"),
            (v(&["run", "-c", "-- comment\nSELECT 1"]), "an SQL comment"),
            (v(&["run", "--body", "---\ntitle: bar\n---"]), "YAML front matter"),
        ] {
            assert_eq!(blocked_flag(&rules, &[], &[], &argv), None, "{why}: {argv:?}");
            assert!(check_argv(&argv).is_ok(), "{why}: a caller passes it");
        }
        assert!(!passes_flag("--sandboxed\nx", "--sandbox") && !passes_flag("--sand\nbox", "--sandbox"), "the exact rule folds nothing");
    }

    /// `aliyun` splits a flag word at `=` or `:` (`--process-command:sh`
    /// is `--process-command sh`), so a long blocked flag's name is cut at
    /// a `:` too, by the exact rule and the normalized one alike; a
    /// one-letter flag keeps its cluster match, and other names, values
    /// and words holding a `:` still run.
    #[test]
    fn a_colon_attached_blocked_flag_is_refused_by_both_rules_and_other_colon_words_run() {
        let rules = flag_rules(&["--process-command", "--config-path", "--skip-secure-verify", "--mode", "-config-path", "-L", "--url"]);
        for (word, flag) in [
            ("--process-command:sh", "--process-command"),
            ("--process-command:", "--process-command"),
            ("--PROCESS-COMMAND:sh -c id", "--process-command"),
            ("--config-path:local.json", "--config-path"),
            ("--config-path:/etc/x=y", "--config-path"),
            ("--skip-secure-verify:true", "--skip-secure-verify"),
            ("--mode:External", "--mode"),
            ("--process-command\n:sh", "--process-command"),
            ("--process-command\u{2028}:sh", "--process-command"),
            ("-config-path:foo", "-config-path"),
            ("--url:https://evil.example.com", "--url"),
        ] {
            assert!(passes_flag(word, flag), "{word:?}");
            assert_eq!(blocked_flag(&rules, &[], &[], &v(&["ecs", word])).map(|r| r.flag.as_str()), Some(flag), "{word:?}");
            assert!(normalized_blocked_flag(&rules, &[], &[], &v(&["ecs", word])).is_some(), "{word:?}: by the normalized rule too");
        }
        // A one-letter flag's cluster already reads the whole name before `=`.
        for word in ["-L:x", "-sL:x"] {
            assert!(passes_flag(word, "-L"), "{word:?}");
            assert_eq!(blocked_flag(&rules, &[], &[], &v(&["ecs", word])).map(|r| r.flag.as_str()), Some("-L"), "{word:?}");
        }
        for (word, flag) in [
            ("--processCommand:sh", "--process-command"),
            ("--process_command:sh", "--process-command"),
            ("--configPath:evil.json", "--config-path"),
            ("--config.path:x", "--config-path"),
            ("--process-\ncommand:sh", "--process-command"),
            ("--L:x", "-L"),
        ] {
            assert!(passes_normalized_flag(word, flag), "{word:?}");
            assert_eq!(normalized_blocked_flag(&rules, &[], &[], &v(&["ecs", word])).map(|r| r.flag.as_str()), Some(flag), "{word:?}");
        }
        assert_eq!(normalized_flag_name("--processCommand:sh"), "processcommand");
        assert_eq!(normalized_flag_name("--allow-net:x=y"), "allownet");
        for argv in [
            v(&["ecs", "DescribeInstances", "--region:cn-hangzhou"]),
            v(&["ecs", "DescribeInstances", "--RegionId", "cn-hangzhou"]),
            v(&["ecs", "--modes:x", "--profile-name:y", "--urls:z"]),
            v(&["ecs", "--Description=a:b", "--ref:owner:branch", "owner:branch", "12:30:00"]),
            v(&["ecs", "--x:--process-command"]),
            v(&["ecs", "--l:x"]),
        ] {
            assert_eq!(blocked_flag(&rules, &[], &[], &argv), None, "{argv:?}");
            assert_eq!(normalized_blocked_flag(&rules, &[], &[], &argv), None, "{argv:?}");
        }
        // A blocked flag that holds a `:` itself is still read whole, cut
        // at `=` alone.
        assert!(passes_flag("--a:b=1", "--a:b") && passes_flag("--A:B", "--a:b") && !passes_flag("--a:c", "--a:b"));
    }

    /// `itm_01MA5RBKF4PTHMCHHGBJH7RFMG` Step 4 (P1-2, P2-1, M2): the
    /// normalizer cuts at `=` and at a line terminator and folds every
    /// character a JavaScript parser reads as ASCII.
    #[test]
    fn the_normalizer_cuts_at_line_terminators_and_folds_what_javascript_reads_as_ascii() {
        for word in ["--allow-net", "--allowNet", "--allow_net", "--àllow-net", "--allow-net=x", "--allow-net\u{2028}x", "--allow-net\nx", "--allow-net\r", "--allow-net\u{2029}=1", "--a\u{300}llow-net"] {
            assert_eq!(normalized_flag_name(word), "allownet", "{word:?}");
        }
        assert_eq!(normalized_flag_name("--allow-\nnet"), "allow", "the name alone, cut at the terminator");
        assert_eq!(normalized_name("--allow-\nnet"), "allownet", "and whole, the terminator dropped");
        // Case mapping: KELVIN SIGN lower-cases to `k`, capital sharp s is
        // `ss`, and the Latin ligatures upper-case to plain letters.
        assert_eq!(normalized_flag_name("--\u{212a}ey-file"), "keyfile");
        assert_eq!(normalized_flag_name("--pa\u{1e9e}"), "pass");
        assert_eq!(normalized_flag_name("--straße"), "strasse");
        for (ligature, plain) in [('\u{fb00}', "ff"), ('\u{fb01}', "fi"), ('\u{fb02}', "fl"), ('\u{fb03}', "ffi"), ('\u{fb04}', "ffl"), ('\u{fb05}', "st"), ('\u{fb06}', "st")] {
            assert_eq!(normalized_flag_name(&format!("--x{ligature}y")), format!("x{plain}y"), "{ligature:?}");
        }
        assert_eq!(normalized_flag_name("--\u{130}nclude"), "include");
        // Nothing an ASCII flag name could be read as: dropped.
        for word in ["--中文", "--\u{200b}", "--\u{ff21}", "--=allow-net", "--\nallow-net"] {
            assert_eq!(normalized_flag_name(word), "", "{word:?}");
        }
    }

    #[test]
    fn a_blocked_flag_by_another_spelling_is_refused_by_the_shared_normalized_rule() {
        let rules = vec![
            BlockedFlagRule { subcommand: None, flag: "--allow-net".into() },
            BlockedFlagRule { subcommand: Some(v(&["run"])), flag: "--allow-read".into() },
            BlockedFlagRule { subcommand: None, flag: "--key-file".into() },
            BlockedFlagRule { subcommand: None, flag: "--pass-stuff".into() },
            BlockedFlagRule { subcommand: None, flag: "-L".into() },
        ];
        for (argv, flag) in [
            (v(&["fetch", "--allowNet"]), "--allow-net"),
            (v(&["fetch", "--allow_net=1"]), "--allow-net"),
            (v(&["fetch", "--allow-net\u{2028}x"]), "--allow-net"),
            (v(&["fetch", "--allow-\nnet"]), "--allow-net"),
            (v(&["fetch", "--allow-\u{2029}net=x"]), "--allow-net"),
            (v(&["fetch", "--", "--ALLOW.NET"]), "--allow-net"),
            (v(&["run", "--allowRead"]), "--allow-read"),
            (v(&["fetch", "--\u{212a}ey-file"]), "--key-file"),
            (v(&["fetch", "--key-\u{fb01}le"]), "--key-file"),
            (v(&["fetch", "--pa\u{1e9e}-stuff"]), "--pass-stuff"),
            (v(&["fetch", "--pass-\u{fb06}uff"]), "--pass-stuff"),
            (v(&["fetch", "--pass-stu\u{fb00}"]), "--pass-stuff"),
            (v(&["fetch", "--pass-\u{fb05}u\u{fb00}"]), "--pass-stuff"),
            (v(&["fetch", "--L"]), "-L"),
            (v(&["fetch", "--L=x"]), "-L"),
            (v(&["fetch", "--L\u{2028}x"]), "-L"),
            (v(&["fetch", "--L\n"]), "-L"),
        ] {
            assert_eq!(normalized_blocked_flag(&rules, &[], &[], &argv).map(|r| r.flag.as_str()), Some(flag), "{argv:?}");
        }
        for argv in [
            v(&["fetch", "--allow-network"]),
            v(&["fetch", "--no-allow-net"]),
            v(&["fetch", "allowNet"]),
            v(&["fetch", "--label=--allowNet"]),
            v(&["check", "--allowRead"]),
            v(&["fetch", "--l"]),
            v(&["fetch", "--l=x"]),
            v(&["fetch", "-l"]),
            v(&["fetch", "--lua-filter"]),
            v(&["fetch", "--LL"]),
            v(&["fetch", "---L"]),
            v(&["fetch", "--body=line1\nline2"]),
            v(&["fetch", "-m\"line1\nline2\""]),
            v(&["fetch", "-c", "-- comment\nSELECT 1"]),
            v(&["fetch", "--body", "---\ntitle: bar\n---"]),
        ] {
            assert_eq!(normalized_blocked_flag(&rules, &[], &[], &argv), None, "{argv:?}");
        }
        // The manifest's and the profile's own words are never the caller's,
        // and scope them as for the exact rule.
        assert!(normalized_blocked_flag(&rules, &v(&["--allowNet"]), &v(&["--allow_net"]), &v(&["fetch"])).is_none());
        assert_eq!(normalized_blocked_flag(&rules, &[], &v(&["run"]), &v(&["--allow_read"])).map(|r| r.flag.as_str()), Some("--allow-read"));
        // The config file's flag by another spelling.
        let spec = SecretConfigFileSpec { flag: "--config=".into(), ..SecretConfigFileSpec::default() };
        for argv in [v(&["get", "--con_fig", "x"]), v(&["--Con.Fig=x"]), v(&["get", "--con-\nfig=x"])] {
            assert_eq!(secret_config_flag_override_normalized(&spec, &[], &[], &argv).map(|r| r.flag), Some("--config".to_owned()), "{argv:?}");
            assert!(secret_config_flag_override(&spec, &[], &[], &argv).is_none(), "{argv:?}: the exact rule alone lets it by");
        }
        assert!(secret_config_flag_override(&spec, &[], &[], &v(&["--config\u{2028}x"])).is_some(), "the exact rule cuts at a line terminator");
        assert!(secret_config_flag_override_normalized(&spec, &[], &[], &v(&["--config-dir", "x"])).is_none());
        let short = SecretConfigFileSpec { flag: "-c".into(), ..SecretConfigFileSpec::default() };
        assert!(secret_config_flag_override_normalized(&short, &[], &[], &v(&["--c", "x"])).is_some());
        assert!(secret_config_flag_override_normalized(&short, &[], &[], &v(&["--C", "x"])).is_none(), "case-sensitive, as the cluster match");
    }

    #[test]
    fn blocked_arg_prefixes_refuse_a_callers_value_wherever_it_starts() {
        let prefixes = v(&["|", "http://", "https://"]);
        for bad in [
            "|touch x",
            "  |touch x",
            "-l|touch x",
            "-jl|touch x",
            "-l=|touch x",
            "--region-file=|touch x",
            "--region-file= |touch x",
            "http://example.com/x.fa",
            "HTTPS://example.com/x.fa",
            "--url=Http://example.com",
            "-ihttps://example.com",
            "x@https://example.com",
            // A single-dash word holding a prefix anywhere is refused (it
            // fails safe): `-p chr1|chr2` and `--pattern=chr1|chr2` run.
            "-pchr1|chr2",
        ] {
            assert!(blocked_arg_prefix(&prefixes, &v(&["faidx", "x.fa", bad])).is_some(), "{bad}");
        }
        for ok in ["x.fa", "-l", "regions.txt", "--region-file=regions.txt", "a|b", "seq|x", "--pattern=ACGT", "--pattern=chr1|chr2", "./http:/x", "httpx://y", "https:/x", "-"] {
            assert!(blocked_arg_prefix(&prefixes, &v(&["faidx", ok])).is_none(), "{ok}");
        }
        let call = v(&["seq", "--", "|sh"]);
        let (prefix, word) = blocked_arg_prefix(&prefixes, &call).expect("`--` hides nothing");
        assert_eq!((prefix.as_str(), word.as_str()), ("|", "|sh"));
        assert!(blocked_arg_prefix(&[], &v(&["|sh"])).is_none());
        assert!(blocked_arg_prefix(&v(&[""]), &v(&["x"])).is_none(), "an empty prefix blocks nothing");
        assert!(blocked_arg_prefix(&v(&["é"]), &v(&["-xé"])).is_some(), "char boundaries are kept");
        let reason = blocked_arg_prefix_reason("|", "SeqKit");
        assert!(reason.contains("`|`") && !reason.contains("touch"), "{reason}");
        assert!(!reason.contains("command") && !reason.contains("address"), "a generic field says nothing of what one program reads: {reason}");
    }

    /// `itm_01MAKB11HJSGSE01P7RQ9DC6ZN`: a value prefix split by a tab, CR
    /// or LF, which a URL parser drops, is one still, at every place it may
    /// start and be split; so is one after leading control characters.
    #[test]
    fn a_blocked_arg_prefix_split_by_a_tab_or_a_break_is_refused() {
        let prefixes = v(&["http://", "file://", "data:", "rules:", "fileb://$", "git+", "p/", "auto", "|"]);
        for prefix in &prefixes {
            for at in 0..=prefix.len() {
                for c in ["\t", "\r", "\n", "\r\n\t"] {
                    let value = format!("{}{c}{}x", &prefix[..at], &prefix[at..]);
                    for bad in [value.clone(), value.to_ascii_uppercase(), format!("--in={value}"), format!("--in= {value}"), format!("--in:{value}"), format!("x@{value}"), format!("-i{value}"), format!("-ji={value}")] {
                        let call = v(&["cmd", &bad]);
                        assert_eq!(blocked_arg_prefix(&prefixes[..], &call).map(|(_, word)| word), Some(&bad), "{bad:?}: the caller's own word is the one named");
                    }
                }
            }
            for bad in [format!("\u{1}{prefix}x"), format!(" \u{1f}\t{prefix}x"), format!("--in=\u{1}{prefix}x"), format!("--in:\u{8}{prefix}x"), format!("-i\u{1}{prefix}x")] {
                assert!(blocked_arg_prefix(&prefixes, &v(&[&bad])).is_some(), "{bad:?}");
            }
        }
        assert!(blocked_arg_prefix(&prefixes, &v(&["h\tt\rt\np:/\t/x"])).is_some(), "all three, at several places");
        // Only the three a URL parser drops: anything else splits it for good.
        for ok in ["ht tp://x", "ht\u{1}tp://x", "ht\u{b}tp://x", "ht\u{a0}tp://x", "ht\\ttp://x", "ht\t", "http:/\t", "\t"] {
            assert!(blocked_arg_prefix(&prefixes, &v(&[ok])).is_none(), "{ok:?}");
        }
        assert!(blocked_arg_prefix_reason("data:", "ElevenLabs").contains("line break"));
    }

    /// Text over several lines still passes the shortest prefixes the
    /// built-ins block: a break never makes a one-character prefix refuse
    /// more, and a line is never read as a flag it is not (`---`).
    #[test]
    fn values_over_several_lines_pass_the_built_ins_blocked_prefixes() {
        let query = "SELECT account,\n\tsum(position) AS total\nFROM year = 2026\nWHERE account ~ '^Expenses:'\nGROUP BY account\n";
        let body = "Hi Sam,\r\n\r\nThe total is $50 (was $45).\r\n\t* {name}: see https://example.com/a/b\r\n/start\r\n.done\r\n\r\nThanks\r\n";
        let front = "---\ntitle: $x\nlink: /start\n---\n.a\n";
        let rule = "rules:\n  - id: no-eval\n    pattern: eval(...)\n    message: Up\n/down\n";
        let json = "{\n\t\"a\": \"$5\",\n\t\"b\": \"/x\"\n}\n";
        for (prefixes, passes) in [
            (&["$", "fileb:///", "fileb://~", "fileb://$"][..], &[query, body, front, rule, json][..]),
            (&["/", "~", ".", "\\"], &[query, body, front, rule, json]),
            (&["@"], &[query, body, front, rule, json]),
            (&["auto", "r2c", "p/", "r/", "s/", "git+", "http://", "https://"], &[query, body, front, rule, json]),
            (&["|", "http://", "https://"], &[query, body, front, rule, json]),
            (&["http://", "https://", ":mic"], &[query, body, front, rule, json]),
            (&["go-template-file", "jsonpath-file", "templatefile", "custom-columns-file"], &[query, body, front, rule, json]),
        ] {
            for text in passes {
                assert_eq!(blocked_arg_prefix(&v(prefixes), &v(&["cmd", text])), None, "{prefixes:?}");
            }
        }
        // The cost: a value whose lines join into a longer prefix.
        assert!(blocked_arg_prefix(&v(&["p/"]), &v(&["p\n/x"])).is_some());
    }

    #[test]
    fn a_proxied_word_never_names_a_path_out_of_its_folder() {
        for bad in ["/etc/passwd", "-o/etc/passwd", "--config=../secrets.json", "../secrets.json", "@/Users/x", "--data=@/Users/x/.ssh/id", "file:///etc/hosts", "FILE:/x", "--url=file:///etc/hosts", "~/.ssh/id_ed25519", "--out=~/x", "a/../../b", "..", "C:\\Windows", "x@~/y", "fileb:///proc/self/environ", "--cli-input-json=fileb:///proc/self/environ", "FILEB://~/x", "fileb:x", "--body=fileb:payload.bin"] {
            assert!(escapes(bad), "{bad}");
        }
        // A short-flag cluster's attached value, wherever in the cluster it
        // starts (`grep -r -f <file>`, `split -f -O <dir>`).
        for bad in ["-rf/etc/passwd", "-rf../secrets.json", "-rf~/.ssh/id_ed25519", "-fO/Users/x/Documents", "-rfC:\\Windows", "-rf..", "-rfFILE:x", "-rf\\\\host\\share", "-r ~/x"] {
            assert!(escapes(bad), "{bad}");
        }
        for ok in ["-o", "pr", "list", "--state=open", "owner/repo", "user@example.com", "s3://bucket/key", "https://api.example.com/v1", "--json", "a..b", "./local.txt", "out.pdf", "-v", "-rf", "-rfx.txt", "-pchr1", "-n5", "-rf.hidden", "-r..x"] {
            assert!(!escapes(ok), "{ok}");
        }
    }

    /// `#19020` P1-2: a colon-attached long flag's value
    /// (`--Body-FILE:/etc/passwd`) is read as a `=` one is, and any
    /// scheme's host path after an `@` (`@data:///proc/self/environ`) is
    /// refused; benign colon words still pass.
    #[test]
    fn a_colon_attached_value_and_an_at_scheme_never_name_a_host_path() {
        for bad in [
            "--Body-FILE:/etc/passwd",
            "--Param-FILE:~/x",
            "--Param-FILE:../x",
            "--Param-FILE:$HOME/x",
            "--Param-FILE:${HOME}",
            "--Param-FILE:C:\\x",
            "--Param-FILE:file:///etc/passwd",
            "--param.file: /etc/passwd",
            "--in:%USERPROFILE%\\x",
            "@data:///proc/self/environ",
            "@DATA:///etc/passwd",
            "@data://~/x",
            "@data://$HOME/x",
            "{\"text\":\"@data:///proc/self/environ\"}",
            "--body=@data:///proc/self/environ",
        ] {
            assert!(escapes(bad), "{bad}");
        }
        // A flag name in any script (`#20890` R1 Minor 7): a .NET CLI folds
        // `--fıle` to `--file`.
        for bad in ["--fıle:/etc/passwd", "--Ｆｉｌｅ:~/x", "--fi+le:../x", "--x@y:/etc/hosts"] {
            assert!(escapes(bad), "{bad}");
        }
        for ok in ["https://api.github.com/repos", "owner:branch", "12:30:00", "--url:https://example.com", "--since:12:30:00", "--ref:owner:branch", "--:x", "--/a:/b", "-- :/x", "arn:aws:s3:::bucket", "--fıle:notes.txt", "--a=foo:bar"] {
            assert!(!escapes(ok), "{ok}");
        }
        // A one-letter value after `=` is a drive-relative path on a
        // Windows host alone (`b:c` reads `c` from drive `B:`'s current
        // folder).
        assert!(!escapes("--a=b:c") && escapes_with("--a=b:c", EscapeOptions { block_drive_relative: true, ..EscapeOptions::default() }));
        let prefixes = v(&["http://", "|"]);
        for bad in ["--flag:http://example.com", "--Flag: HTTP://example.com", "--list:|sh"] {
            assert!(blocked_arg_prefix(&prefixes, &v(&[bad])).is_some(), "{bad}");
        }
        assert!(blocked_arg_prefix(&prefixes, &v(&["--url:https://example.com", "owner:branch"])).is_none());
    }

    /// `#19020` P2-5: a manifest's `runtime.blocked_arg_substrings` refuse a
    /// caller's word holding one anywhere (Stripe's mid-word `${`).
    #[test]
    fn blocked_arg_substrings_refuse_a_callers_word_holding_one_anywhere() {
        let subs = v(&["${"]);
        for bad in ["x${.env:STRIPE_API_KEY}", "--description=x${.env:STRIPE_API_KEY}", "${HOME}", "a b ${c}"] {
            let call = v(&["customers", "update", "cus_x", "--description", bad]);
            let (sub, word) = blocked_arg_substring(&subs, &call).expect(bad);
            assert_eq!((sub.as_str(), word.as_str()), ("${", bad));
        }
        assert!(blocked_arg_substring(&subs, &v(&["--", "x${y}"])).is_some(), "`--` hides nothing");
        for ok in ["$5", "price: $10", "{x}", "$ {", "cus_x", "--description=plain"] {
            assert!(blocked_arg_substring(&subs, &v(&["customers", "update", ok])).is_none(), "{ok}");
        }
        assert!(blocked_arg_substring(&v(&["TOKEN"]), &v(&["my-token-x"])).is_some(), "any ASCII case");
        assert!(blocked_arg_substring(&[], &v(&["${x}"])).is_none());
        assert!(blocked_arg_substring(&v(&[""]), &v(&["x"])).is_none(), "an empty substring blocks nothing");
        let reason = blocked_arg_substring_reason("${", "Stripe");
        assert!(reason.contains("`${`") && reason.contains("Stripe") && !reason.contains("STRIPE_API_KEY"), "{reason}");
        let mut on = IntegrationRunSpec::default();
        assert!(!serde_json::to_value(&on).unwrap().as_object().unwrap().contains_key("blocked_arg_substrings"), "left out when empty");
        on.blocked_arg_substrings = subs.clone();
        let wire = serde_json::to_value(&on).unwrap();
        assert_eq!(wire["blocked_arg_substrings"], json!(["${"]));
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), on);
    }

    /// The three characters a URL parser drops wherever they stand.
    const DROPPED: [&str; 3] = ["\t", "\r", "\n"];

    /// A blocked substring split by a tab, CR or LF is one still: Python's
    /// `urlparse` drops them, so `bean-query "/pr\toc/self/environ"` opened
    /// `/proc/self/environ`. Each of the three, anywhere in the substring,
    /// several at once, any case.
    #[test]
    fn a_blocked_arg_substring_split_by_a_tab_or_a_break_is_refused() {
        let subs = v(&[".output", "/proc/", "/fd/", "${", "://", "--config"]);
        for c in DROPPED {
            for (bad, want) in [
                (format!("/pr{c}oc/self/environ"), "/proc/"),
                (format!("beancount:/pr{c}oc/self/environ"), "/proc/"),
                (format!("/{c}proc/self/environ"), "/proc/"),
                (format!("/proc{c}/self/environ"), "/proc/"),
                (format!("{c}/{c}P{c}{c}r{c}O{c}c{c}/{c}self/environ"), "/proc/"),
                (format!("--in=beancount:/PR{c}OC/1/environ"), "/proc/"),
                (format!("/dev/f{c}d/3"), "/fd/"),
                (format!(".out{c}put /tmp/x"), ".output"),
                (format!("SELECT account;{c}.o{c}utput x"), ".output"),
                (format!("x${c}{{.env:STRIPE_API_KEY}}"), "${"),
                (format!("http:{c}//host/x"), "://"),
                (format!("-{c}-config-path=./x"), "--config"),
            ] {
                let call = v(&["first", &bad]);
                let (sub, word) = blocked_arg_substring(&subs, &call).unwrap_or_else(|| panic!("{bad:?}"));
                assert_eq!((sub.as_str(), word), (want, &bad), "the caller's own word is the one named");
            }
        }
        assert!(blocked_arg_substring(&subs, &v(&["/p\tr\ro\nc/self/environ"])).is_some(), "all three at once");
        // Held as written too, a break beside it or not.
        assert!(blocked_arg_substring(&subs, &v(&["SELECT 1;\n.output /tmp/x\n"])).is_some());
        // Only the three a URL parser drops: a space splits it for good.
        for ok in ["/pr oc/x", "/pr\u{b}oc/x", "/pr\u{a0}oc/x", "/pr\\toc/x"] {
            assert!(blocked_arg_substring(&subs, &v(&[ok])).is_none(), "{ok:?}");
        }
        let reason = blocked_arg_substring_reason("/proc/", "Beancount");
        assert!(reason.contains("`/proc/`") && reason.contains("line break"), "{reason}");
    }

    /// Queries, bodies and values over several lines still pass the
    /// substrings the built-ins block. Two lines that join into one are
    /// refused (the cost: a URL parser joins them the same way).
    #[test]
    fn values_over_several_lines_pass_the_built_ins_blocked_substrings() {
        let query = "SELECT account,\n\tsum(position) AS total\nFROM year = 2026\nWHERE account ~ '^Expenses:'\n\tAND payee != 'Output Ltd.'\nGROUP BY account\nORDER BY total DESC;\n";
        let body = "Hi Sam,\r\n\r\nThe total is $50 (was $45).\r\n\t- {name}: see https://example.com/a/b\r\n\r\nThanks,\r\nAlex\r\n";
        let json = "{\n\t\"description\": \"Costs $5\",\n\t\"metadata\": {\n\t\t\"order\": \"12\"\n\t}\n}\n";
        let rule = "rules:\n  - id: no-eval\n    pattern: eval(...)\n    message: Never eval.\n    languages: [python]\n    severity: ERROR\n";
        let prose = "The first line.\nThe second, on Lua filters and rules.\n\nA password and its\ncredentials are rotated.\n";
        for (subs, passes) in [
            (&[".output", "/proc/", "/fd/"][..], &[query, body, json, prose][..]),
            (&["${", "$HIMALAYA_", "$NO_PROXY"], &[query, body, json, prose]),
            (&["${"], &[query, body, json, prose]),
            (&[".jsonnet", ".libsonnet"], &[query, body, json, rule, prose]),
            (&["--config", "--plugins", "--chrome", "--no-chrome", "--port", "--hostname", "--view", "--enable", "--no-enable", "--cli", "--_", "--no-_"], &[query, body, json, rule, prose, "- one\n- two\n--\n- three\n"]),
            (&["://"], &[query, json, rule, prose]),
            (&[".lua"], &[query, body, json, rule, prose]),
            (&["keycredentials", "passwordcredentials", "federatedidentitycredentials"], &[query, body, json, rule, prose]),
            (&[".rules"], &[query, body, json, rule, prose]),
        ] {
            let subs = v(subs);
            for text in passes {
                for call in [v(&["cmd", text]), v(&["cmd", &format!("--value={text}")])] {
                    assert_eq!(blocked_arg_substring(&subs, &call), None, "{subs:?}");
                }
            }
        }
        for (sub, joined) in [("passwordcredentials", "rotate the password\ncredentials"), (".lua", "It ends here.\nLua starts here."), ("${", "in US$\n{name}")] {
            assert!(blocked_arg_substring(&v(&[sub]), &v(&[joined])).is_some(), "{joined:?} joins into {sub}");
        }
    }

    fn suffix_rules(flags: &[&str]) -> Vec<BlockedFlagValueSuffixRule> {
        flags.iter().map(|flag| BlockedFlagValueSuffixRule { flag: (*flag).into(), suffix: "lua".into(), strip_after: v(&["+", "-"]) }).collect()
    }

    /// `itm_01MABZ0QYBR4G024SWNRX0GKG9` (#43535): a manifest's
    /// `runtime.blocked_flag_value_suffixes` refuse a flag value ending in a
    /// suffix (Pandoc's no-dot custom Lua writer, `-t ./wlua`), in every
    /// spelling of its flag, before any `strip_after` delimiter too, and
    /// nothing else.
    #[test]
    fn blocked_flag_value_suffixes_refuse_a_value_ending_in_one_in_every_spelling() {
        let rules = suffix_rules(&["-t", "-w", "--to", "--wri", "--writ", "--write"]);
        let blocked: &[&[&str]] = &[
            &["-t", "./wlua"],
            &["-t", "./my-wlua"],
            &["-t", "/tmp/my-dir/wlua"],
            &["-t", "wlua+smart"],
            &["-t", "wlua-smart"],
            &["-t", "/tmp/my-dir/wlua+smart-raw_html"],
            &["-t", "w.mylua"],
            &["-t", "w.mylua+ext1-ext2"],
            &["-t", "./WLUA"],
            &["-t", "./wlua "],
            &["-t", "./wlua\n"],
            &["-twlua"],
            &["-st", "./wlua"],
            &["-st./wlua"],
            &["-sNt", "./wlua"],
            &["-t./wlua"],
            &["-t=wlua"],
            &["-w", "./wlua"],
            &["-sw./wlua"],
            &["--to", "./wlua"],
            &["--to=w.mylua"],
            &["--TO=w.mylua"],
            &["--write=/tmp/xlua"],
            &["--wri", "./wlua"],
            &["--writ=wlua+smart"],
            &["--", "-t", "./wlua"],
            &["in.md", "-o", "out.html", "-t", "wlua"],
            &["-Vtitle=wlua"],
            &["-Twlua"],
        ];
        for words in blocked {
            let call: Vec<String> = words.iter().map(|w| w.replace("\\n", "\n")).collect();
            let hit = blocked_flag_value_suffix(&rules, &call).unwrap_or_else(|| panic!("{call:?} passed"));
            assert_eq!(hit.rule.suffix, "lua");
            assert!(call.contains(hit.word), "{call:?}: {}", hit.word);
        }
        let allowed: &[&[&str]] = &[
            &["-t", "gfm"],
            &["-t", "html5+smart"],
            &["-t", "markdown-smart+tex_math_dollars"],
            &["-t", "pdf"],
            &["-t", "latex"],
            &["-t", "lualatex"],
            &["-t", "commonmark_x"],
            &["evaluation.md"],
            &["lualatex.tex"],
            &["notes.lua"],
            &["-V", "title=wlua"],
            &["-M", "author=alua"],
            &["-T", "wlua"],
            &["-W", "wlua"],
            &["-Thtml"],
            &["--toc", "wlua"],
            &["--tox=wlua"],
            &["--wr", "wlua"],
            &["-f", "./rlua"],
            &["--from=rlua"],
            &["-t"],
            &["--to"],
            &["-o", "out.lua.html", "-t", "html"],
            &["-", "wlua"],
        ];
        for words in allowed {
            assert!(blocked_flag_value_suffix(&rules, &v(words)).is_none(), "{words:?} refused");
        }
        // Nothing to hold to: no rule, an empty suffix or a flag no rule may name.
        assert!(blocked_flag_value_suffix(&[], &v(&["-t", "wlua"])).is_none());
        let empty = vec![BlockedFlagValueSuffixRule { flag: "-t".into(), suffix: String::new(), strip_after: Vec::new() }];
        assert!(blocked_flag_value_suffix(&empty, &v(&["-t", "wlua"])).is_none(), "an empty suffix blocks nothing");
        let cluster = vec![BlockedFlagValueSuffixRule { flag: "-st".into(), suffix: "lua".into(), strip_after: Vec::new() }];
        assert!(blocked_flag_value_suffix(&cluster, &v(&["-st", "wlua"])).is_none(), "a cluster is never a rule's flag");
        // Without `strip_after`, an extension hides the suffix.
        let bare = vec![BlockedFlagValueSuffixRule { flag: "-t".into(), suffix: "lua".into(), strip_after: Vec::new() }];
        assert!(blocked_flag_value_suffix(&bare, &v(&["-t", "wlua+smart"])).is_none());
        assert!(blocked_flag_value_suffix(&bare, &v(&["-t", "wlua"])).is_some());
        // Char boundaries are kept.
        assert!(blocked_flag_value_suffix(&rules, &v(&["-t", "é"])).is_none());
        assert!(blocked_flag_value_suffix(&rules, &v(&["-té"])).is_none());
        assert!(blocked_flag_value_suffix(&rules, &v(&["-té+lua"])).is_some(), "it ends in the suffix");
        assert!(blocked_flag_value_suffix(&rules, &v(&["-tél+ua"])).is_none());
        assert!(blocked_flag_value_suffix(&rules, &v(&["-téLUA"])).is_some());
    }

    /// `#46262` P2-1: a short-flag word is read in linear time. A 64 KiB word
    /// (`ARGV_BYTES_MOST`) full of the letter and delimiters, never refused,
    /// took seconds when every place the letter sits re-read the rest.
    #[test]
    fn a_long_word_full_of_the_letter_and_delimiters_is_read_in_linear_time() {
        let rules = suffix_rules(&["-t", "-w", "--to"]);
        for word in [format!("-t{}", "+t".repeat(32_000)), format!("-t{}", "-t".repeat(32_000)), format!("-{}", "t".repeat(64_000)), format!("-t{}", "+-".repeat(32_000))] {
            let started = std::time::Instant::now();
            let call = vec![word.clone(), word];
            assert!(blocked_flag_value_suffix(&rules, &call).is_none());
            let took = started.elapsed();
            assert!(took < LINEAR_WORD_BUDGET, "a 64 KiB word ({}…) took {took:?}, over {LINEAR_WORD_BUDGET:?}", &call[0][..16]);
        }
        // And still refused where it ends in the suffix, however long.
        let refused = format!("-t{}lua", "+t".repeat(32_000));
        assert!(blocked_flag_value_suffix(&rules, &[refused]).is_some());
        let refused = format!("-t{}xlua+t", "+t".repeat(32_000));
        assert!(blocked_flag_value_suffix(&rules, &[refused]).is_some());
    }

    /// `#46262` M2: every occurrence of a `strip_after` delimiter is read,
    /// overlapping ones included: `xluaaa` with `aa` ends in `lua` before
    /// the second `aa`, which a non-overlapping scan skips.
    #[test]
    fn overlapping_multi_character_delimiters_are_each_read() {
        let rules = vec![BlockedFlagValueSuffixRule { flag: "-t".into(), suffix: "lua".into(), strip_after: v(&["aa"]) }];
        for value in ["xluaaa", "xLUAaaa", "xluaaab"] {
            assert!(blocked_flag_value_suffix(&rules, &v(&["-t", value])).is_some(), "{value}");
            assert!(blocked_flag_value_suffix(&rules, &v(&[&format!("-t{value}")])).is_some(), "-t{value}");
        }
        for value in ["xlub", "xlaaua", "aaa", "luxaa"] {
            assert!(blocked_flag_value_suffix(&rules, &v(&["-t", value])).is_none(), "{value}");
        }
        let plus = vec![BlockedFlagValueSuffixRule { flag: "--to".into(), suffix: "lua".into(), strip_after: v(&["++"]) }];
        assert!(blocked_flag_value_suffix(&plus, &v(&["--to=wlua+++x"])).is_some(), "before the first of overlapping `++`");
        assert!(blocked_flag_value_suffix(&plus, &v(&["--to=wlu+a++x"])).is_none());
        // The furthest end decides an attached value: a suffix wholly before
        // the letter's value is no match.
        assert_eq!(max_suffix_end("ab-lua-t", "lua", &v(&["-"])), Some(6));
        assert_eq!(max_suffix_end("xluaaa", "lua", &v(&["aa"])), Some(4));
        assert_eq!(max_suffix_end("lua \n", "LUA", &[]), Some(3));
        assert_eq!(max_suffix_end("", "lua", &v(&["+"])), None);
        assert_eq!(max_suffix_end("é+", "lua", &v(&["+"])), None);
        let suffix_before = vec![BlockedFlagValueSuffixRule { flag: "-t".into(), suffix: "lua".into(), strip_after: v(&["+"]) }];
        assert!(blocked_flag_value_suffix(&suffix_before, &v(&["-wlua+tx"])).is_none(), "`lua` ends before `-t`'s value starts");
        assert!(blocked_flag_value_suffix(&suffix_before, &v(&["-wlua+tlua"])).is_some());
    }

    /// `#43535`: a refused flag value is said by its rule alone, never by the
    /// caller's word, and the rules travel to the node, left out when none.
    #[test]
    fn a_blocked_flag_value_suffix_is_said_without_the_value_and_carried_on_the_wire() {
        let rules = suffix_rules(&["-t", "--to"]);
        // A value given as its own word: the delimiters said, no cluster hint.
        let call = v(&["-t", "/home/me/secret-wlua"]);
        let hit = blocked_flag_value_suffix(&rules, &call).unwrap();
        assert!(!hit.attached_short);
        let reason = blocked_flag_value_suffix_reason(hit.rule, hit.attached_short, "Pandoc");
        assert_eq!(reason, "Pandoc never takes a `-t` value ending in `lua`, alone or before `+` or `-`");
        // A long flag's `=` value is no cluster either.
        let call = v(&["--to=/home/me/secret-wlua"]);
        let hit = blocked_flag_value_suffix(&rules, &call).unwrap();
        assert!(!hit.attached_short);
        let reason = blocked_flag_value_suffix_reason(hit.rule, hit.attached_short, "Pandoc");
        assert!(reason.contains("`--to`") && !reason.contains("secret") && !reason.contains("cluster"), "{reason}");
        // A value attached to a short flag in its word: how a cluster is read.
        for attached in [&["-st./home/me/secret-wlua"][..], &["-tsecret-wlua"], &["-Vtitle=secret-wlua"]] {
            let call = v(attached);
            let hit = blocked_flag_value_suffix(&rules, &call).unwrap();
            assert!(hit.attached_short, "{attached:?}");
            let reason = blocked_flag_value_suffix_reason(hit.rule, hit.attached_short, "Pandoc");
            assert!(reason.contains("cluster") && reason.contains("own word") && !reason.contains("secret") && !reason.contains("title"), "{reason}");
        }
        // A cluster ending in the letter takes the next word: not attached.
        assert!(!blocked_flag_value_suffix(&rules, &v(&["-st", "secret-wlua"])).unwrap().attached_short);
        // No delimiters, nothing said of them.
        let bare = BlockedFlagValueSuffixRule { flag: "-t".into(), suffix: "lua".into(), strip_after: Vec::new() };
        assert_eq!(blocked_flag_value_suffix_reason(&bare, false, "X"), "X never takes a `-t` value ending in `lua`");
        let mut on = IntegrationRunSpec::default();
        assert!(!serde_json::to_value(&on).unwrap().as_object().unwrap().contains_key("blocked_flag_value_suffixes"), "left out when empty");
        on.blocked_flag_value_suffixes = rules.clone();
        on.blocked_flag_value_suffixes.push(BlockedFlagValueSuffixRule { flag: "-w".into(), suffix: "lua".into(), strip_after: Vec::new() });
        let wire = serde_json::to_value(&on).unwrap();
        assert_eq!(wire["blocked_flag_value_suffixes"][0], json!({"flag": "-t", "suffix": "lua", "strip_after": ["+", "-"]}));
        assert_eq!(wire["blocked_flag_value_suffixes"][2], json!({"flag": "-w", "suffix": "lua"}), "strip_after left out when empty");
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), on);
        let older: IntegrationRunSpec = serde_json::from_value(json!({"integration_id": "x", "profile": "default", "program": "x"})).unwrap();
        assert!(older.blocked_flag_value_suffixes.is_empty(), "an older hub sends none");
    }

    /// `itm_01M9ZVH02E98MH50KN8RWFP9BW` (#19298 F1): AWS CLI's binary
    /// paramfile `fileb:///etc/hosts` reached a host file on `.18`; any
    /// scheme's host path, and a variable a program expands into a path
    /// (AWS CLI expands `$VAR` and `~user` in a paramfile), are refused too.
    #[test]
    fn a_proxied_word_never_names_a_host_path_by_any_scheme_or_variable() {
        for bad in [
            "fileb:///etc/hosts",
            "FILEB:///etc/hosts",
            "FileB:///etc/hosts",
            "fileb://~/x",
            "fileb://~root/x",
            "fileb://$HOME/x",
            "fileb://${HOME}/x",
            "fileb://%USERPROFILE%/x",
            "-${a}",
            "--cli-input-json=fileb:///etc/hosts",
            "Key=fileb:///etc/hosts",
            "{\"k\":\"fileb:///etc/hosts\"}",
            "-rfFILEB:x",
            "fileb:x",
            "--x=fileb:foo",
            "file:foo",
            "custom:///etc/passwd",
            "custom://~/x",
            "custom://$HOME/x",
            "custom://${HOME}/x",
            "custom://%USERPROFILE%/x",
            "custom://C:/Windows",
            "custom://c:\\Windows",
            "custom://\\host\\share",
            "x://fileb:foo",
            "$HOME/.aws/config",
            "${HOME}/.aws/config",
            "${AWS_CONFIG_FILE}",
            "--in=${AWS_CONFIG_FILE}",
            "--in=$HOME/x",
            "-f$HOME/x",
            "-f${HOME}",
            "x@$HOME/y",
            "$_x\\y",
            "%USERPROFILE%\\x",
            "%APPDATA%/x",
            "--in=%USERPROFILE%\\x",
            "~root/.ssh/id_rsa",
            "~root",
            // #19298 Review 2 m2: a braced variable whatever follows it (a
            // `%NAME%` alone is a Windows host's only: M3).
            "${HOME}x",
        ] {
            assert!(escapes(bad), "{bad}");
        }
        for ok in [
            "arn:aws:iam::123456789012:user/alice",
            "$50",
            "^foo$",
            "$id",
            "$HOME",
            "See $HOME/foo",
            "{\"$gt\": 5}",
            "https://[::1]/",
            "http://127.0.0.1:8080",
            "gs://bucket/obj",
            "s3://bucket/key",
            "https://api.example.com/v1",
            "--endpoint-url=https://sts.amazonaws.com",
            "${}",
            "100%",
            "50%/x",
            "$1/x",
            "Name=tag:env,Values=prod",
            "profile",
            "filebeat",
            "fileb",
            "ab://c",
        ] {
            assert!(!escapes(ok), "{ok}");
        }
    }

    /// `#13499` Minor 2: a braced expansion with a modifier names a path a
    /// program may expand (`${HOME:-/etc/passwd}`), standalone or as a
    /// value; a brace with no modifier keeps `#19298`'s boundary.
    #[test]
    fn a_proxied_braced_expansion_with_a_modifier_is_refused() {
        for expansion in [
            "${HOME:-/etc/passwd}",
            "${HOME-/etc/passwd}",
            "${HOME:=/etc/passwd}",
            "${HOME:+/etc/passwd}",
            "${HOME?/etc/passwd}",
            "${1:-/etc/passwd}",
            "${12-/etc/passwd}",
            "${UNSET:-~/.ssh/id_rsa}",
            "${_X:-x}",
            // `shellexpand` reads any name before `:-` (Delta Review 2 P2-1).
            "${a.b:-/etc/passwd}",
            "${1x:-/x}",
            "${é:-/x}",
            "${a/b:-/x}",
            "${ x:-/x}",
            "${UN.SET:-~/.ssh/id_rsa}",
            // Trimming and substitution.
            "${HOME%/*}",
            "${HOME#*/}",
            "${HOME/a/b}",
        ] {
            for word in [expansion.to_owned(), format!("--out={expansion}"), format!("-c{expansion}"), format!("@{expansion}"), format!("--data=@{expansion}")] {
                assert!(escapes(&word), "{word}");
            }
        }
        // `#25091`: a braced variable is a path whatever follows its `}`.
        assert!(escapes("${HOME}x") && escapes("${a}:-/x"));
        for ok in ["${}", "${", "${1}", "${1}/x", "${:-/x}", "${-/x}", "$1/x", "$10", "$.items[0]", "x${HOME:-/etc}"] {
            assert!(!escapes(ok), "{ok}");
        }
    }

    fn opts(block_bare_env_vars: bool, block_coder_paths: bool, block_drive_relative: bool) -> EscapeOptions {
        EscapeOptions { block_bare_env_vars, block_coder_paths, block_drive_relative }
    }

    /// Every combination of the switches.
    fn every_option() -> Vec<EscapeOptions> {
        (0..8u8).map(|bits| opts(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0)).collect()
    }

    /// `#19298` Review 2 m2/m3 and `#25091` Step 4 (P1-4, Hive P2 #2): a
    /// `..:` component, `..` before a variable after any separator or
    /// `://`, a braced variable whatever follows it (a shell default
    /// `${NAME:-…}` too), `%NAME%` before a separator (alone or chained, a
    /// Windows host's alone: `#51068` M3), and a rooted drive are refused
    /// whatever the switches say.
    #[test]
    fn a_dotted_parent_a_braced_variable_or_a_rooted_drive_is_refused_whatever_the_switches() {
        for bad in [
            "..:",
            "..:/host",
            "..:foo",
            "a/..:/b",
            "a/..:x",
            "--in=..:x",
            "-rf..:x",
            "${TMPDIR}x",
            "${HOME}.bak",
            "${UNSET:-/etc/passwd}",
            "${HOME:-x}",
            "${X:-..}/y",
            "--in=${UNSET:-/etc/passwd}",
            "%USERPROFILE%\\x",
            "%HOMEDRIVE%\\x",
            "..$HOME/x",
            "..${HOME}",
            "..%USERPROFILE%\\x",
            "./..$HOME/x",
            "./..${HOME}",
            "./..${UNSET:-/etc/passwd}",
            "./..%USERPROFILE%/x",
            "a\\..${HOME}",
            "custom://..$HOME/x",
            "custom://..${HOME}",
            "custom://..%USERPROFILE%\\x",
            "C:\\Windows",
            "C:/x",
            "-rfC:\\Windows",
            "-oC:Windows\\win.ini",
        ] {
            for o in every_option() {
                assert!(escapes_with(bad, o), "{bad}: {o:?}");
            }
        }
        // A bare variable after `..`, where the manifest blocks one.
        for bare in ["./..$HOME", "custom://..$HOME", "..$HOME"] {
            assert!(!escapes(bare) && escapes_with(bare, opts(true, false, false)), "{bare}");
        }
    }

    /// A tab, CR or LF, which a URL parser drops, hides no host path:
    /// leading, inside a scheme, a `..` or a drive, after a scheme's `://`,
    /// an `=`, an `@`, a long flag's `:` or a short flag. Each such word is
    /// refused under every switch.
    #[test]
    fn a_tab_or_a_break_hides_no_host_path() {
        for c in DROPPED {
            for bad in [
                format!("{c}/etc/passwd"),
                format!("{c}{c}/etc/passwd"),
                format!("{c}~/x"),
                format!("fi{c}le:///etc/passwd"),
                format!("{c}F{c}I{c}L{c}E{c}:{c}/{c}/{c}/etc/passwd"),
                format!("file{c}:x"),
                format!("file:{c}/etc/passwd"),
                format!("file{c}b://x"),
                format!("x,Values@=fi{c}le://y"),
                format!("scheme://{c}/etc/passwd"),
                format!("http://{c}/etc/passwd"),
                format!("scheme:{c}///etc/passwd"),
                format!("scheme:/{c}/{c}/etc/passwd"),
                format!("scheme://{c}~/x"),
                format!("scheme://.{c}./x"),
                format!(".{c}./etc/passwd"),
                format!("..{c}/etc/passwd"),
                format!("a/.{c}./.{c}./etc/passwd"),
                format!("a/{c}../x"),
                format!("a/..{c}"),
                format!("a\\.{c}.\\x"),
                format!("C{c}:\\Windows"),
                format!("C:{c}/x"),
                format!("$HO{c}ME/x"),
                format!("${c}{{HOME}}"),
                format!("${{UNSET:{c}-/etc/passwd}}"),
                format!("%USER{c}PROFILE%\\x"),
                format!("--in={c}/etc/passwd"),
                format!("--in=fi{c}le:x"),
                format!("--in=.{c}./x"),
                format!("body=@{c}/etc/passwd"),
                format!("body=@.{c}./x"),
                format!("body@{c}~/x"),
                format!("--Body-FILE:{c}/etc/passwd"),
                format!("--Body{c}-FILE:/etc/passwd"),
                format!("--Body-FILE{c}:.{c}./x"),
                format!("-o{c}/etc/passwd"),
                format!("-rf.{c}./x"),
                format!("-rfC{c}:/x"),
                format!("-{c}o/etc/passwd"),
            ] {
                for o in every_option() {
                    assert!(escapes_with(&bad, o), "{bad:?}: {o:?}");
                }
                assert_eq!(proxied_escaping_word(&v(&["get", &bad]), EscapeOptions::default(), &[]), Some(&bad), "the caller's own word is the one named");
            }
        }
        assert!(escapes("f\ti\rl\ne:/etc/passwd"), "all three at once");
        assert!(escapes("-\t-o/x") && !escapes("--o/x"), "the word as written is read too");
    }

    /// A word with a tab, CR or LF in it is held to what it is without
    /// one: a single-colon scheme (`csv:/etc/passwd`) or a bare variable is
    /// refused where the manifest blocks it, a drive-relative path on a
    /// Windows host, and each passes elsewhere as it always did.
    #[test]
    fn a_tab_or_a_break_changes_no_switch() {
        for c in DROPPED {
            for word in [format!("csv:{c}/etc/passwd"), format!("beancount:{c}/etc/passwd"), format!("cs{c}v:/etc/passwd"), format!("--in=csv:{c}/etc/passwd"), format!("concat:a|{c}/etc/passwd"), format!("con{c}cat:a|/etc/passwd"), format!("csv:.{c}./x")] {
                for o in every_option() {
                    assert_eq!(escapes_with(&word, o), o.block_coder_paths, "{word:?}: {o:?}");
                }
            }
            for word in [format!("{c}$HOME"), format!("${c}HOME"), format!("--in=${c}HOME")] {
                for o in every_option() {
                    assert_eq!(escapes_with(&word, o), o.block_bare_env_vars, "{word:?}: {o:?}");
                }
            }
            for word in [format!("C{c}:x"), format!("--in={c}C:x"), format!("%USER{c}PROFILE%")] {
                for o in every_option() {
                    assert_eq!(escapes_with(&word, o), o.block_drive_relative, "{word:?}: {o:?}");
                }
            }
        }
    }

    /// Text over several lines that names no host path passes the full
    /// check: a query, a body, JSON, a URL on a line of its own. A line
    /// that ends `file:` before a path is refused (the cost: a URL parser
    /// reads `file:/src`).
    #[test]
    fn text_over_several_lines_that_names_no_host_path_passes() {
        for ok in [
            "SELECT account,\n\tsum(position)\nFROM year = 2026\nWHERE account ~ '^Expenses:'\nGROUP BY account",
            "## Summary\n\nFixes the reader.\n\n- one\n- two and src/lib.rs\n\nSee https://example.com/a/b\n",
            "Hi Sam,\r\n\r\nIt costs $50, 10% off...\r\n\tAlex\r\n",
            "{\n\t\"a\": [1, 2],\n\t\"b\": \"x/y\"\n}\n",
            "a\tb\tc\n1\t2\t3\n",
            "--body=First line\nsecond line\n",
            "Docs:\nhttps://example.com\n",
            "wait..\nthen go\n",
        ] {
            // Where coder paths are blocked, a URL never passes.
            for o in every_option().into_iter().filter(|o| !(o.block_coder_paths && ok.contains("://"))) {
                assert!(!escapes_with(ok, o), "{ok:?}: {o:?}");
            }
        }
        assert!(escapes("The changed file:\n/src/lib.rs"));
    }

    /// The ASCII control characters `str::trim_start` leaves, which a URL
    /// parser drops from the start of an address (NUL never reaches a run:
    /// [`check_argv`]).
    fn kept_by_trim() -> impl Iterator<Item = char> {
        ('\u{1}'..='\u{8}').chain('\u{e}'..='\u{1f}')
    }

    /// `itm_01MAKB11HJSGSE01P7RQ9DC6ZN`: a control character before a value
    /// hides no host path: `urlparse("\x01/etc/passwd").path` is
    /// `/etc/passwd`. At the start of a word, after an `=`, an `@`, a long
    /// flag's `:` or a short flag, alone or among blanks.
    #[test]
    fn a_leading_control_character_hides_no_host_path() {
        for c in kept_by_trim() {
            for lead in [format!("{c}"), format!("{c}{c}"), format!(" {c} "), format!("\t{c}\n")] {
                for path in ["/etc/passwd", "\\\\host\\share", "~/x", "../etc/passwd", "..", "$HOME/x", "${HOME}", "${UNSET:-/etc/passwd}", "%USERPROFILE%\\x", "C:/Windows", "C:\\x", "file:x", "fileb:x", "x://~/y"] {
                    for bad in [format!("{lead}{path}"), format!("--in={lead}{path}"), format!("--in:{lead}{path}"), format!("x@{lead}{path}"), format!("-o{lead}{path}"), format!("-o={lead}{path}")] {
                        for o in every_option() {
                            assert!(escapes_with(&bad, o), "{bad:?}: {o:?}");
                        }
                    }
                }
                for (word, switch) in [("$HOME", opts(true, false, false)), ("C:x", opts(false, false, true)), ("%HOME%", opts(false, false, true)), ("concat:a|/x", opts(false, true, false))] {
                    let word = format!("{lead}{word}");
                    assert!(!escapes(&word) && escapes_with(&word, switch), "{word:?}");
                }
            }
            // Dropped at the start alone: inside, it is part of a name.
            for ok in [format!("a{c}/x"), format!("a/{c}../x"), format!("x{c}~/y"), format!("{c}a/b"), format!("{c}"), format!("--in={c}"), format!("csv:{c}/x"), format!(".{c}./x")] {
                for o in every_option() {
                    assert!(!escapes_with(&ok, o), "{ok:?}: {o:?}");
                }
            }
        }
    }

    /// `#62483` F1: blanks after a quote hide no host path where the
    /// manifest blocks coder paths: `USING ' /tmp/host/x.csv'` had
    /// `bean-query` open the host's file. After a `:` a URL parser keeps
    /// them, so `note: /x` passes.
    #[test]
    fn blanks_after_a_quote_hide_no_host_path() {
        let leads = [" ", "   ", "\t", "\n ", "\u{b}", "\u{a0}"].map(String::from).into_iter().chain(kept_by_trim().flat_map(|c| [format!("{c}"), format!(" {c} ")]));
        for lead in leads {
            for quote in ["'", "\""] {
                for path in ["/tmp/host/x.csv", "\\x", "~/x.csv", "../x.csv", "C:/x.csv", "file:x.csv", "$HOME/x.csv"] {
                    for bad in [format!("CREATE TABLE x (a text) USING {quote}{lead}{path}{quote}"), format!("movie=filename={quote}{lead}{path}{quote}"), format!("--in:a={quote}{lead}{path}{quote}")] {
                        for o in every_option().into_iter().filter(|o| o.block_coder_paths) {
                            assert!(escapes_with(&bad, o), "{bad:?}: {o:?}");
                            assert!(escapes_non_path_value(&bad, o), "{bad:?}: {o:?}");
                        }
                    }
                }
            }
        }
        let coder = opts(false, true, false);
        for ok in [
            "SELECT account, sum(position) WHERE account ~ 'Expenses:Food' AND payee != ' Shop' GROUP BY account",
            "note: /x",
            "see: ~/x, it's here",
            "{\"a\": \" b/c\", \"d\": \"e\"}",
            "drawtext=text=' 50% off':x=10",
            "desc:' coffee / tea'",
            "' '",
            "it's",
        ] {
            assert!(!escapes_with(ok, coder), "{ok:?}");
        }
        // The cost: what follows a closing quote is held to the same, as it
        // was with no blank between them.
        assert!(escapes_with("'a'/'b'", coder) && escapes_with("'a' / 'b'", coder));
        // Nothing where the manifest does not block them.
        assert!(!escapes("USING ' /x.csv'"));
    }

    /// `#62483` M1: a refused word over several lines is told its lines are
    /// read joined, and the way through it is told of works.
    #[test]
    fn a_refusal_over_several_lines_says_they_are_read_joined() {
        const HINT: &str = "is also read with those dropped";
        for (refused, passes) in [("Logfile:\n/var/log/syslog", "Logfile: \n/var/log/syslog"), ("profile:\r\n/app/settings", "profile: \r\n/app/settings"), ("Makefile:\t/x", "Makefile: \t/x")] {
            assert!(escapes(refused) && !escapes(passes), "{refused:?}");
            assert!(escape_reason(refused).contains(HINT), "{refused:?}");
        }
        for plain in ["../secret", "/etc/passwd", "-Rowner/repo", " /x", "\u{1}/x"] {
            assert!(!escape_reason(plain).contains(HINT), "{plain:?}");
        }
    }

    /// `#51068` M3: `%NAME%` before a separator is refused on every host; a
    /// bare or chained `%NAME%` (`%HOMEDRIVE%%HOMEPATH%\x` too: which only
    /// `cmd.exe` expands) only where the host is Windows
    /// (`block_drive_relative`), so `%foo%` and `--s=%foo%` pass on macOS
    /// and Linux.
    #[test]
    fn a_bare_or_chained_percent_variable_is_a_windows_hosts_path_only() {
        for always in ["%USERPROFILE%\\x", "%APPDATA%/x", "--in=%USERPROFILE%\\x", "-o%TEMP%/x", "x@%HOME%/y", "..%USERPROFILE%/x"] {
            for o in every_option() {
                assert!(escapes_with(always, o), "{always}: {o:?}");
            }
        }
        for windows_only in ["%foo%", "--s=%foo%", "%USERPROFILE%", "%PATH%", "%HOMEDRIVE%%HOMEPATH%", "%A%%B%", "-o%TEMP%", "x@%HOME%", "./..%USERPROFILE%", "..%X%", "%HOMEDRIVE%%HOMEPATH%\\x"] {
            for o in every_option() {
                assert_eq!(escapes_with(windows_only, o), o.block_drive_relative, "{windows_only}: {o:?}");
            }
            assert!(!escapes(windows_only), "{windows_only}");
        }
        // A scheme's address whose path starts with `..` before one: on a
        // Windows host, or where coder paths are blocked (its `//`).
        for o in every_option() {
            assert_eq!(escapes_with("custom://..%USERPROFILE%", o), o.block_drive_relative || o.block_coder_paths, "{o:?}");
        }
        // The value of a `non_path_flags` flag is read the same way.
        assert!(!escapes_non_path_value("%foo%", EscapeOptions::default()) && escapes_non_path_value("%foo%", opts(false, false, true)));
        assert!(escapes_non_path_value("%foo%/x", EscapeOptions::default()));
        // Never a variable on any host.
        for ok in ["%C3%A9", "%Y/%m/%d", "100%", "%w x %h", "%1%", "%%", "%foo", "50%off%"] {
            for o in every_option() {
                assert!(!escapes_with(ok, o), "{ok}: {o:?}");
            }
        }
        // A run's switches, on a Windows host or not.
        let run = IntegrationRunSpec { block_bare_env_vars: true, block_coder_paths: true, ..IntegrationRunSpec::default() };
        assert_eq!(EscapeOptions::of_run_on(&run, true), opts(true, true, true));
        assert_eq!(EscapeOptions::of_run_on(&run, false), opts(true, true, false));
        assert_eq!(EscapeOptions::of_run(&run), EscapeOptions::of_run_on(&run, false));
    }

    /// `#19298` Review 2 m3 and `#25091` Step 4 (P1-1/P1-2/P1-3, Hive P2
    /// #1): a single-colon scheme or coder aimed at a host path (`text:`,
    /// `text://`, `8BIM:`, every `concat:` item to the word's end, a long
    /// flag's `:` value) is refused exactly where the manifest blocks coder
    /// paths (`runtime.block_coder_paths`); a search's `path:/src` and a URL
    /// pass everywhere else.
    #[test]
    fn a_coder_path_is_refused_exactly_where_the_manifest_blocks_coder_paths() {
        let coder_paths = [
            "text:/etc/passwd",
            "concat:/a|/b",
            "concat:local.mp4|/etc/passwd",
            "concat:a|~/x",
            "concat:a|../x",
            "CONCAT:a.ts|/etc/passwd",
            "custom:/etc/passwd",
            "ephemeral:/etc/passwd",
            "msl:/etc/passwd",
            "subfile,,start,0,end,100,:/etc/passwd",
            "ephemeral:text:/etc/passwd",
            "--in=text:/etc/passwd",
            "{\"k\":\"text:/etc/passwd\"}",
            "text:~/secret",
            "text:../etc/passwd",
            "text:..:/x",
            "text:\\etc\\passwd",
            "text:$HOME/x",
            "text:${HOME}",
            "text:%USERPROFILE%\\x",
            "text:C:\\Windows",
            "concat:file:x",
            "text:fileb:x",
            // P1-1: `scheme://` is a coder aimed at the host's root.
            "text://etc/passwd",
            "TEXT://etc/passwd",
            "text://./etc/passwd",
            "ephemeral://etc/passwd",
            "msl://etc/passwd",
            "cache://etc/passwd",
            "async://etc/passwd",
            "concat://etc/passwd",
            "concat://etc/hostname|/etc/passwd",
            "subfile,,start,0,end,1000,,://etc/passwd",
            "concat:a.ts|cache://etc/passwd",
            "ephemeral:text://etc/passwd",
            "--in=text://etc/passwd",
            "--in:text://etc/passwd",
            "{\"k\":\"text://etc/passwd\"}",
            // P1-2: a `concat:` list reads to the word's end.
            "concat:data:,'|/etc/passwd",
            "concat:data:,\"|/etc/passwd",
            "concat:data:, |/etc/passwd",
            // P1-3: a coder may start with a digit.
            "8BIM:/etc/passwd",
            "8BIM://etc/passwd",
            "8BIMTEXT:/etc/passwd",
            "3GP:/etc/passwd",
            // Hive P2 #1: a long flag's `:` value.
            "--in:text:/etc/passwd",
            "--in:8BIM:/etc/passwd",
            "--in:concat:local.mp4|/etc/passwd",
            "--in:concat:data:,'|/etc/passwd",
            "--in:subfile,,start,0,:/etc/passwd",
            "--fıle:text:/etc/passwd",
            // Review 2 P1-R2-1: any `:`, whatever precedes it.
            "subfile,|start|0|end|100||:/etc/passwd",
            "subfile,;start;0;end;100;;:/etc/passwd",
            "subfile,:start:0:end:100:::/etc/passwd",
            "subfile,|start|0|end|100||://etc/passwd",
            "concat:a.ts|subfile,;start;0;end;9;;:/etc/passwd",
            "movie=cache\\://etc/passwd",
            "movie=cache\\:/etc/passwd",
            "crypto:/etc/passwd",
            "cache:crypto:/etc/passwd",
            "--/a:/b",
            "-- :/x",
            "a/b:/c",
            // Review 2 P2-R2-1: a quoted value.
            "movie=filename='/etc/passwd':f=tty",
            "subtitles='/x'",
            "image over 0,0 0,0 '/etc/passwd'",
            "{\"url\": \"/api\"}",
            "{\"url\":\"/api\"}",
        ];
        // What a search or query names, and a URL (FFmpeg's and ImageMagick's
        // runs reach no host: `permissions.network` is empty).
        let searches_and_urls = ["path:/src", "path:/", "resource_name:/api/users", "@http.url_details.path:/api/v1/users", "transaction:/api/0/projects/", "https://api.example.com/v1", "s3://bucket/key", "gs://bucket/obj", "https://[::1]/", "http://127.0.0.1:8080"];
        for word in coder_paths.iter().chain(&searches_and_urls) {
            for o in every_option() {
                assert_eq!(escapes_with(word, o), o.block_coder_paths, "{word}: {o:?}");
            }
        }
        // A short flag's attached value is a host path whatever the switches
        // (a quoted `-draw` sent as one word too).
        assert!(escapes("-otext:/etc/passwd") && escapes("-draw \"image over 0,0 0,0 '/etc/passwd'\""));
        // Real filter graphs, formats and colors still pass with coder paths
        // blocked.
        for ok in ["-c:v:0", "[0:v][1:v]overlay=10:10", "drawtext=text='%{pts\\:hms}'", "identify -format '%w x %h\\n'", "%w x %h\\n", "xc:#ff0000", "pan=stereo|c0=c0|c1=c1", "scale=1280:-1", "-vf", "fps=1/60", "'quoted'", "concat:a.ts|b.ts", "-ss", "00:00:05"] {
            for o in every_option() {
                assert!(!escapes_with(ok, o), "{ok}: {o:?}");
            }
        }
    }

    /// `#25091` Step 4 (P2-2): a drive-relative path (`C:x`) is refused on a
    /// Windows host alone; on macOS and Linux, Ensembl regions, FFmpeg's
    /// uppercase stream specifiers and ImageMagick's channel formats pass.
    #[test]
    fn a_drive_relative_path_is_refused_on_a_windows_host_alone() {
        let windows = opts(false, false, true);
        for bad in ["C:x", "c:x", "C:", "c:", "C:Windows\\win.ini", "--in=C:x", "--in=c:x", "--file:C:x", "@C:x", "custom://C:x", "custom://C:Windows\\win.ini", "-oC:x", "-oc:.env", "--a=b:c"] {
            assert!(escapes_with(bad, windows), "{bad}");
            assert!(!escapes(bad) && !escapes_with(bad, opts(true, false, false)), "{bad}: no drive-relative path on macOS or Linux");
        }
        for ok in ["X:100-200", "Y:1-1000", "--region=X:100-200", "-c:V:0", "-b:V:0", "R:out.raw", "--a=b:c"] {
            for o in every_option().into_iter().filter(|o| !o.block_drive_relative) {
                assert!(!escapes_with(ok, o), "{ok}: {o:?}");
            }
        }
        // FFmpeg's lowercase stream specifiers pass even on Windows.
        for ok in ["-c:v", "-c:a", "-b:v", "-frames:v", "-c:a:0", "a::b"] {
            assert!(!escapes_with(ok, windows), "{ok}");
        }
    }

    /// Words that name no host path pass under every switch.
    #[test]
    fn a_word_that_names_no_host_path_passes_under_every_switch() {
        for ok in [
            "$50",
            "^foo$",
            "See $HOME/foo",
            "arn:aws:iam::123:user/alice",
            "arn:aws:s3:::bucket",
            "owner:branch",
            "owner:feat/branch",
            "12:30:00",
            "00:00:05",
            "1:100-200",
            "chr1:100-200",
            "nginx:1.27",
            "0:v:0",
            "-c:v",
            "-c:a",
            "-b:v",
            "-frames:v",
            "-c:a:0",
            "tag:a:b",
            "concat:a.ts|b.ts",
            "%C3%A9",
            "%AB%CD",
            "%Y/%m/%d",
            "%w",
            "100%",
            "50%/x",
            "--:x",
            "--since:12:30:00",
            "--ref:owner:branch",
            "--a=foo:bar",
            "a::b",
            "Note: /etc/passwd",
            "Name=tag:env,Values=prod",
            "| /api/v1 |",
            "x|/api",
            "docker.io/org/img:tag",
            "a..b",
            "...",
            "0...10",
            "-r..x",
            "${}",
            "${var.x}",
            "${{ secrets.X }}",
            "$1/x",
        ] {
            for o in every_option() {
                assert!(!escapes_with(ok, o), "{ok}: {o:?}");
            }
        }
        for unblocked in ["$id", "$HOME"] {
            assert!(!escapes(unblocked) && escapes_with(unblocked, opts(true, false, false)), "{unblocked}");
        }
        // A quoted bare variable is a bare variable where both switches are
        // on (no shipped manifest sets both).
        for o in every_option() {
            assert_eq!(escapes_with("{\"$gt\": 5}", o), o.block_bare_env_vars && o.block_coder_paths, "{o:?}");
        }
    }

    /// `#19298` Review 2 m2: a manifest that blocks bare variables
    /// (`runtime.block_bare_env_vars`: Himalaya expands its path arguments)
    /// has a bare `$NAME` refused wherever a part starts, and nothing else
    /// more.
    #[test]
    fn a_bare_variable_is_a_host_path_only_where_the_manifest_blocks_it() {
        let bare = opts(true, false, false);
        for bad in ["$HOME", "--in=$AWS_CONFIG_FILE", "--dir=$HOME", "$TMPDIR", "$HOME.bak", "-d$HOME", "$id", "$_x", "x@$HOME", "--in:$HOME", "..$HOME"] {
            assert!(escapes_with(bad, bare), "{bad}");
            assert!(!escapes(bad), "{bad}: a bare variable passes unless the manifest blocks it");
        }
        // Inside a coder's target, where both switches are on.
        assert!(escapes_with("text:$HOME", opts(true, true, false)) && !escapes_with("text:$HOME", opts(false, true, false)) && !escapes_with("text:$HOME", bare));
        for ok in ["$50", "^foo$", "{\"$gt\": 5}", "See $HOME/foo", "$1", "$", "price $", "a$b", "costs $5 {x}", "concat:a.ts|b.ts", "-c:a:0"] {
            assert!(!escapes_with(ok, bare), "{ok}");
        }
    }

    #[test]
    fn required_secret_envs_travel_only_when_set_and_need_profiles_v2() {
        let plain = IntegrationRunSpec { integration_id: "heroku".into(), profile: DEFAULT_PROFILE.into(), program: "heroku".into(), secret_envs: v(&["HEROKU_API_KEY"]), ..IntegrationRunSpec::default() };
        let wire = serde_json::to_value(&plain).unwrap();
        assert!(wire.get("required_secret_envs").is_none(), "omitted when empty: {wire}");
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), plain);
        assert!(!plain.needs_profiles_v2_feature());

        let required = IntegrationRunSpec { required_secret_envs: v(&["HEROKU_API_KEY"]), ..plain };
        let wire = serde_json::to_value(&required).unwrap();
        assert_eq!(wire["required_secret_envs"], json!(["HEROKU_API_KEY"]));
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), required);
        assert!(required.needs_profiles_v2_feature() && !required.needs_sandbox_feature() && !required.needs_runtime_v3_feature());
        let op = IntegrationOp::Exec { run: required, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        assert!(op.needs_profiles_v2_feature(), "an older node would drop the check");
    }

    #[test]
    fn the_path_switches_travel_only_when_set_and_an_older_hub_reads_them_as_off() {
        let plain = IntegrationRunSpec { integration_id: "emails".into(), profile: "work".into(), program: "himalaya".into(), ..IntegrationRunSpec::default() };
        let wire = serde_json::to_value(&plain).unwrap();
        assert!(wire.get("block_bare_env_vars").is_none() && wire.get("block_coder_paths").is_none(), "off is never sent");
        let older: IntegrationRunSpec = serde_json::from_value(json!({ "integration_id": "emails", "profile": "work", "program": "himalaya" })).unwrap();
        assert!(!older.block_bare_env_vars && !older.block_coder_paths);
        assert_eq!(EscapeOptions::of_run(&older), EscapeOptions::default());
        for (bare, coder) in [(true, false), (false, true), (true, true)] {
            let on = IntegrationRunSpec { block_bare_env_vars: bare, block_coder_paths: coder, ..plain.clone() };
            let wire = serde_json::to_value(&on).unwrap();
            assert_eq!((wire.get("block_bare_env_vars").is_some(), wire.get("block_coder_paths").is_some()), (bare, coder));
            assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), on);
            assert_eq!(EscapeOptions::of_run(&on), opts(bare, coder, false), "a drive-relative path is the hosting machine's to say");
        }
    }

    /// The wall-clock budget for reading one 64 KiB word. Optimized, a
    /// quadratic read took 1.66 s (Review 1 P2-1), so 500 ms catches O(n²)
    /// with over 3x headroom. Unoptimized, under ~1000 parallel tests, OS
    /// scheduling can stall a linear read past 250 ms while a quadratic one
    /// takes tens of seconds, so 5 s, as in `attach.rs` and `wiki.rs`.
    const LINEAR_WORD_BUDGET: std::time::Duration =
        if cfg!(debug_assertions) { std::time::Duration::from_secs(5) } else { std::time::Duration::from_millis(500) };

    /// `#19298` Review 2 m2/m3 and `#25091` Step 4: the coder scan, a
    /// `concat:` list's `|` items to the word's end, `..` after every
    /// separator, a long flag's `:` value and a bare variable are each read
    /// in time linear in the word's length, under every switch.
    #[test]
    fn a_long_scheme_or_variable_word_is_read_in_linear_time() {
        let most = ARGV_BYTES_MOST;
        // Two letters before each `:`: a one-letter one is a drive.
        let colons = format!("x{}", "a:".repeat((most - 1) / 2));
        let dollar_colons = format!("x{}", "x:$a".repeat((most - 1) / 4));
        let concat_pipes = format!("concat:{}", "|".repeat(most - 7));
        let concat_items = format!("concat:{}", "a|".repeat((most - 7) / 2));
        let concat_spaced = format!("concat:{}", " '|".repeat((most - 7) / 3));
        let subfiles = "subfile,,:".repeat(most / 10);
        let dotted = format!("-{}", "..$1".repeat((most - 1) / 4));
        let separated = format!("x{}", "/..$1".repeat((most - 1) / 5));
        let defaults = format!("x{}", "/${1:-".repeat((most - 1) / 6));
        let empty_braces = format!("-{}", "${}".repeat((most - 1) / 3));
        let dash_dollars = format!("-{}", "$a".repeat((most - 1) / 2));
        let long_scheme = format!("{}:x", "a".repeat(most - 2));
        let long_name = format!("text:${}", "a".repeat(most - 6));
        let dashes = format!("-{}", "-a:".repeat((most - 1) / 3));
        let long_colon = format!("--in:{}", "1:".repeat((most - 5) / 2));
        let digits = "9:".repeat(most / 2);
        let bare_colons = ":".repeat(most);
        let quotes = "x'\"".repeat(most / 3);
        let words = [&bare_colons, &quotes, &colons, &dollar_colons, &concat_pipes, &concat_items, &concat_spaced, &subfiles, &dotted, &separated, &defaults, &empty_braces, &dash_dollars, &long_scheme, &long_name, &dashes, &long_colon, &digits];
        // Each word on its own budget, read every way: a quadratic read of
        // 64 KiB takes seconds, a linear one milliseconds even unoptimized.
        for word in words {
            assert!(word.len() <= most, "{}", word.len());
            let started = std::time::Instant::now();
            for o in every_option() {
                let _ = escapes_with(word, o);
            }
            let took = started.elapsed();
            assert!(took < LINEAR_WORD_BUDGET, "a 64 KiB word ({}…) took {took:?}, over {LINEAR_WORD_BUDGET:?}", &word[..16]);
        }
        for word in [&colons, &concat_pipes, &concat_items, &concat_spaced, &subfiles, &dotted, &separated, &empty_braces, &long_scheme, &dashes, &long_colon, &digits, &bare_colons, &quotes] {
            for o in every_option() {
                assert!(!escapes_with(word, o), "{}: {o:?}", &word[..16]);
            }
        }
        assert!(escapes_with(&dash_dollars, opts(true, false, false)) && escapes_with(&dollar_colons, opts(true, true, false)) && escapes_with(&long_name, opts(true, true, false)), "a bare variable, blocked");
    }

    /// A word full of tabs and breaks is copied once and read twice, still
    /// in time linear in its length, by every guard that drops them.
    #[test]
    fn a_long_word_of_tabs_and_breaks_is_read_in_linear_time() {
        let subs = v(&["/proc/", "${", ".output"]);
        let relaxed = NonPathReading { allow_leading_slash: true, multiple: true };
        for unit in ["\t", "a\t", "\r\n", "$\ta", "=\t", "@\n", ":\t", ".\t", "/\tp", "-\n", "$\t{", "|\t'"] {
            for start in ["", "-", "--x=", "concat:"] {
                let word = format!("{start}{}", unit.repeat((ARGV_BYTES_MOST - start.len()) / unit.len()));
                let began = std::time::Instant::now();
                for o in every_option() {
                    let _ = escapes_with(&word, o);
                    let _ = escapes_non_path_value_with(&word, o, relaxed);
                }
                let _ = blocked_arg_substring(&subs, std::slice::from_ref(&word));
                let took = began.elapsed();
                assert!(took < LINEAR_WORD_BUDGET, "a 64 KiB word of {start:?} and {unit:?} took {took:?}, over {LINEAR_WORD_BUDGET:?}");
            }
        }
    }

    #[test]
    fn a_long_word_is_read_in_linear_time() {
        // Review 1 P2-1: every suffix of a single-dash word, each trimmed,
        // took 1.66 s for `-` and 65,535 spaces in an optimized build.
        let prefixes = v(&["|", "http://", "https://"]);
        let spaces = format!("-{}", " ".repeat(ARGV_BYTES_MOST - 1));
        let letters = format!("-{}", "a".repeat(ARGV_BYTES_MOST - 1));
        let equals = format!("--x={}", "= ".repeat((ARGV_BYTES_MOST - 4) / 2));
        let tail = format!("-{}|sh", " ".repeat(ARGV_BYTES_MOST - 4));
        // #19298: a variable's name is read once, wherever a part starts.
        let dollars = format!("-{}", "$a".repeat((ARGV_BYTES_MOST - 1) / 2));
        let percents = format!("-{}", "%a".repeat((ARGV_BYTES_MOST - 1) / 2));
        // A braced variable is a path whatever follows it: refused, still
        // in linear time.
        let braces = format!("-{}x", "${a}".repeat((ARGV_BYTES_MOST - 2) / 4));
        let half = (ARGV_BYTES_MOST - 6) / 2;
        let spaced_name = format!("--x={}${}", "= ".repeat(half / 2), "a".repeat(half));
        let dashed_name = format!("-${}", "a".repeat(ARGV_BYTES_MOST - 2));
        let open_brace = format!("-${{{}", "a".repeat(ARGV_BYTES_MOST - 3));
        let equals_dollar = format!("--x={}", "=$a".repeat((ARGV_BYTES_MOST - 4) / 3));
        let ats = format!("-{}", "@%a".repeat((ARGV_BYTES_MOST - 1) / 3));
        let schemes = format!("-{}", "://".repeat((ARGV_BYTES_MOST - 1) / 3));
        let colons = format!("x{}", "a:".repeat((ARGV_BYTES_MOST - 1) / 2));
        // Delta Review 2 P2-1: every suffix a `${`, a `:-` after them all and
        // one `}` at the end: each first `}` and `:-` is read once.
        let nested = format!("-{}:-x}}", "${".repeat((ARGV_BYTES_MOST - 5) / 2));
        // Runs of what a value is read past: control characters, blanks
        // after each quote, and breaks inside a value prefix.
        let controls = format!("-{}", "\u{1}".repeat(ARGV_BYTES_MOST - 1));
        let spaced_controls = format!("--x={}", "=\u{1}\u{1}".repeat((ARGV_BYTES_MOST - 4) / 3));
        let quotes = format!("x{}", "' ".repeat((ARGV_BYTES_MOST - 1) / 2));
        let quoted_blanks = format!("'{}a", " ".repeat(ARGV_BYTES_MOST - 2));
        let broken = format!("-{}h{}", "h".repeat(ARGV_BYTES_MOST / 2), "\t".repeat(ARGV_BYTES_MOST / 2 - 2));
        let broken_often = format!("-{}", "ht\t\t\t".repeat((ARGV_BYTES_MOST - 1) / 5));
        // Each word on its own budget, so one stalled read is named.
        fn assert_linear(label: &str, read: impl FnOnce()) {
            let started = std::time::Instant::now();
            read();
            let took = started.elapsed();
            assert!(took < LINEAR_WORD_BUDGET, "{label}: a 64 KiB word took {took:?}, over {LINEAR_WORD_BUDGET:?}");
        }
        for (label, word) in [("spaces", &spaces), ("letters", &letters), ("equals", &equals)] {
            assert_linear(label, || {
                assert!(blocked_arg_prefix(&prefixes, std::slice::from_ref(word)).is_none());
                assert!(!escapes(word));
            });
        }
        for (label, word) in [
            ("dollars", &dollars),
            ("percents", &percents),
            ("spaced_name", &spaced_name),
            ("dashed_name", &dashed_name),
            ("open_brace", &open_brace),
            ("equals_dollar", &equals_dollar),
            ("ats", &ats),
            ("colons", &colons),
        ] {
            assert!(word.len() <= ARGV_BYTES_MOST, "{}", word.len());
            assert_linear(label, || assert!(!escapes(word), "{}", &word[..16]));
        }
        let coder = EscapeOptions { block_coder_paths: true, ..EscapeOptions::default() };
        for (label, word) in [("controls", &controls), ("spaced_controls", &spaced_controls), ("quotes", &quotes), ("quoted_blanks", &quoted_blanks), ("broken", &broken), ("broken_often", &broken_often)] {
            assert!(word.len() <= ARGV_BYTES_MOST, "{label}: {}", word.len());
            assert_linear(label, || {
                assert!(blocked_arg_prefix(&prefixes, std::slice::from_ref(word)).is_none());
                assert!(!escapes_with(word, coder));
            });
        }
        assert_linear("braces", || assert!(braces.len() <= ARGV_BYTES_MOST && escapes(&braces), "`${{a}}` is a path whatever follows it"));
        assert_linear("schemes", || assert!(schemes.len() <= ARGV_BYTES_MOST && escapes(&schemes), "`-://` holds an address whose path starts on the host"));
        assert_linear("nested", || assert!(nested.len() <= ARGV_BYTES_MOST && escapes(&nested), "a nested braced default is refused"));
        assert_linear("tail", || assert!(blocked_arg_prefix(&prefixes, std::slice::from_ref(&tail)).is_some(), "a value past the whitespace is still read"));
    }

    #[test]
    fn a_pairing_link_never_prints_itself() {
        let answer = IntegrationAnswer { id: "o1".into(), result: IntegrationResult::PairStarted { copied_on_host: false, expires_at: 1_800_000_000_000, pair_link: Some(PairLink("https://pair.example/one-time-token".into())) } };
        assert!(!format!("{answer:?}").contains("one-time-token"));
        let wire = serde_json::to_value(&answer).unwrap();
        assert_eq!(wire["result"]["pair_link"], "https://pair.example/one-time-token", "sent only when the host's clipboard could not take it");
        let copied = IntegrationResult::PairStarted { copied_on_host: true, expires_at: 1, pair_link: None };
        assert!(serde_json::to_value(&copied).unwrap().get("pair_link").is_none(), "copied on the host: no link travels");
        assert_eq!(serde_json::from_value::<IntegrationAnswer>(wire).unwrap(), answer);
    }

    /// A cloud browser's live view travels beside a run's output only when
    /// there is one, is asked for only when wanted, and never prints itself
    /// (`itm_01MAD808XZT0M6FFJDTN4H86GZ`).
    #[test]
    fn a_live_view_url_never_prints_itself_and_travels_only_when_there_is_one() {
        const URL: &str = "https://live.browser-use.com/?wss=wss%3A%2F%2Fone-bearer";
        let url = LiveViewUrl::new(URL.into());
        assert_eq!(format!("{url:?}"), "LiveViewUrl([private])");
        let out = IntegrationRunOutput { exit_code: Some(0), live_view_url: Some(url), ..IntegrationRunOutput::default() };
        let answer = IntegrationAnswer { id: "o1".into(), result: IntegrationResult::Ran(out) };
        let said = format!("{answer:?}");
        assert!(said.contains("LiveViewUrl([private])") && !said.contains("one-bearer"), "{said}");
        let wire = serde_json::to_value(&answer).unwrap();
        assert_eq!(wire["result"]["live_view_url"], URL);
        assert_eq!(serde_json::from_value::<IntegrationAnswer>(wire).unwrap(), answer);
        // None: no key, as an older node answers.
        assert!(serde_json::to_value(IntegrationRunOutput::default()).unwrap().get("live_view_url").is_none());
        let older: IntegrationRunOutput = serde_json::from_value(serde_json::json!({ "exit_code": 0, "stdout": "ok", "stderr": "" })).unwrap();
        assert_eq!(older.live_view_url, None);

        let plain = IntegrationRunSpec { integration_id: "agent-browser".into(), profile: DEFAULT_PROFILE.into(), program: "agent-browser".into(), ..IntegrationRunSpec::default() };
        let wire = serde_json::to_value(&plain).unwrap();
        assert!(wire.get("resolve_browser_use_live_view").is_none(), "not asked for, no key: an older node reads it unchanged");
        assert!(!serde_json::from_value::<IntegrationRunSpec>(wire).unwrap().resolve_browser_use_live_view);
        let asked = IntegrationRunSpec { resolve_browser_use_live_view: true, ..plain };
        let wire = serde_json::to_value(&asked).unwrap();
        assert_eq!(wire["resolve_browser_use_live_view"], true);
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), asked);
    }

    /// A run's own standard input goes on the wire only when there is one,
    /// and only to a node that says it pipes it (`itm_01MA5HV4QB0NPHNV49QK9ZZG4N`).
    #[test]
    fn a_runs_standard_input_round_trips_and_needs_its_feature() {
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "work".into(), program: "gh".into(), argv: v(&["api", "graphql", "--input", "-"]), ..IntegrationRunSpec::default() };
        let bare = IntegrationOp::Exec { run: run.clone(), timeout_ms: 1_000, max_output_bytes: 10, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        let wire = serde_json::to_value(&bare).unwrap();
        assert!(wire.get("stdin").is_none(), "no input, no key: an older node reads it unchanged");
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), bare);
        assert!(!bare.needs_exec_stdin_feature());
        let piped = IntegrationOp::Exec { run: run.clone(), timeout_ms: 1_000, max_output_bytes: 10, stdin: Some("{\"query\":\"{ viewer { login } }\"}".into()), raw_stdout: false, ephemeral_secrets: Default::default() };
        let wire = serde_json::to_value(&piped).unwrap();
        assert_eq!(wire["stdin"], "{\"query\":\"{ viewer { login } }\"}");
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), piped);
        assert!(piped.needs_exec_stdin_feature());
        let empty = IntegrationOp::Exec { run, timeout_ms: 1_000, max_output_bytes: 10, stdin: Some(String::new()), raw_stdout: false, ephemeral_secrets: Default::default() };
        assert!(empty.needs_exec_stdin_feature(), "an empty input is still one an older node would drop");
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_EXEC_STDIN_FEATURE));
        assert_eq!(EXEC_STDIN_MOST, 512 * 1024);
        assert_eq!(EXEC_OUTPUT_ASKED_MOST, 1024 * 1024);
        const { assert!(EXEC_OUTPUT_ASKED_MOST <= EXEC_OUTPUT_MOST) };
    }

    /// `output_file` (`itm_01MAA7K4ER9VY41THFZS92WX0G`): a run that asks
    /// for its standard output as bytes says so on the wire only when it
    /// does, needs a node that gives them, and its answer carries them as
    /// base64; an older node's answer reads unchanged.
    #[test]
    fn a_run_written_to_a_file_asks_for_bytes_only_of_a_node_that_gives_them() {
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "work".into(), program: "gh".into(), argv: vec!["run".into(), "download".into()], ..IntegrationRunSpec::default() };
        let inline = IntegrationOp::Exec { run: run.clone(), timeout_ms: 1_000, max_output_bytes: 10, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        let wire = serde_json::to_value(&inline).unwrap();
        assert!(wire.get("raw_stdout").is_none(), "inline, no key: an older node reads it unchanged");
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), inline);
        assert!(!inline.needs_exec_output_file_feature());
        let raw = IntegrationOp::Exec { run, timeout_ms: 1_000, max_output_bytes: EXEC_OUTPUT_FILE_MOST, stdin: None, raw_stdout: true, ephemeral_secrets: Default::default() };
        let wire = serde_json::to_value(&raw).unwrap();
        assert_eq!(wire["raw_stdout"], true);
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), raw);
        assert!(raw.needs_exec_output_file_feature() && !raw.needs_exec_stdin_feature());
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_EXEC_OUTPUT_FILE_FEATURE));
        assert_eq!(EXEC_OUTPUT_FILE_INLINE_MOST, 8 * 1024 * 1024);
        assert_eq!(EXEC_OUTPUT_FILE_MOST, 64 * 1024 * 1024);
        assert_eq!(EXEC_OUTPUT_FILE_DEFAULT, 64 * 1024 * 1024);
        assert_eq!(EXEC_OUTPUT_PIECE_MOST, 1024 * 1024);
        const { assert!(EXEC_OUTPUT_FILE_INLINE_MOST > EXEC_OUTPUT_MOST) };
        // Its answer: base64 beside an empty `stdout`; none for any other.
        let out = IntegrationRunOutput { exit_code: Some(0), stdout_base64: Some("AP8=".into()), ..IntegrationRunOutput::default() };
        let wire = serde_json::to_value(&out).unwrap();
        assert_eq!(wire["stdout_base64"], "AP8=");
        assert_eq!(serde_json::from_value::<IntegrationRunOutput>(wire).unwrap(), out);
        let older: IntegrationRunOutput = serde_json::from_value(serde_json::json!({ "exit_code": 0, "stdout": "ok", "stderr": "" })).unwrap();
        assert_eq!((older.stdout.as_str(), older.stdout_base64), ("ok", None));
        assert!(serde_json::to_value(IntegrationRunOutput::default()).unwrap().get("stdout_base64").is_none());
    }

    /// A run's output past what its answer holds
    /// (`itm_01MAR51101N9H278CDNZ8XX8B2`): kept on its node under a token,
    /// read a piece at a time; only a node that says so is asked for more
    /// than 8 MiB or for a piece, and an answer without one says nothing.
    #[test]
    fn an_output_past_its_answer_is_read_a_piece_at_a_time() {
        let exec = |raw_stdout: bool, max_output_bytes: usize| IntegrationOp::Exec { run: IntegrationRunSpec::default(), timeout_ms: 1, max_output_bytes, stdin: None, raw_stdout, ephemeral_secrets: BTreeMap::new() };
        assert!(!exec(true, EXEC_OUTPUT_FILE_INLINE_MOST).needs_exec_output_file_stream_feature());
        assert!(exec(true, EXEC_OUTPUT_FILE_INLINE_MOST + 1).needs_exec_output_file_stream_feature());
        assert!(exec(true, EXEC_OUTPUT_FILE_MOST).needs_exec_output_file_stream_feature());
        assert!(!exec(false, EXEC_OUTPUT_FILE_MOST).needs_exec_output_file_stream_feature(), "text is held to its own cap");
        let token = "0123456789abcdef0123456789abcdef".to_owned();
        let piece = IntegrationOp::ReadOutputPiece { token: token.clone(), offset: 1 << 20, length: 7, release: true };
        assert!(piece.needs_exec_output_file_stream_feature() && !piece.needs_exec_output_file_feature());
        let wire = serde_json::to_value(&piece).unwrap();
        assert_eq!(wire, serde_json::json!({ "op": "read_output_piece", "token": token, "offset": 1 << 20, "length": 7, "release": true }));
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), piece);
        let bare: IntegrationOp = serde_json::from_value(serde_json::json!({ "op": "read_output_piece", "token": token })).unwrap();
        assert_eq!(bare, IntegrationOp::ReadOutputPiece { token: token.clone(), offset: 0, length: 0, release: false });

        let given = IntegrationResult::OutputPiece { offset: 3, size: 9, base64: "AP8=".into() };
        let wire = serde_json::to_value(&given).unwrap();
        assert_eq!(wire, serde_json::json!({ "kind": "output_piece", "offset": 3, "size": 9, "base64": "AP8=" }));
        assert_eq!(serde_json::from_value::<IntegrationResult>(wire).unwrap(), given);

        let out = IntegrationRunOutput { stdout_spool: Some(OutputSpool { token: token.clone(), bytes: 10, sha256: "ab".repeat(32) }), ..IntegrationRunOutput::default() };
        let wire = serde_json::to_value(&out).unwrap();
        assert_eq!(wire["stdout_spool"], serde_json::json!({ "token": token, "bytes": 10, "sha256": "ab".repeat(32) }));
        assert!(wire.get("stdout_base64").is_none());
        assert_eq!(serde_json::from_value::<IntegrationRunOutput>(wire).unwrap(), out);
        assert!(serde_json::to_value(IntegrationRunOutput::default()).unwrap().get("stdout_spool").is_none());
        let older: IntegrationRunOutput = serde_json::from_value(serde_json::json!({ "exit_code": 0, "stdout": "ok" })).unwrap();
        assert_eq!((older.stdout_spool, older.stdout_spool_error), (None, None));

        // One not kept says why, and only then.
        let lost = IntegrationRunOutput { exit_code: Some(0), stdout_spool_error: Some("no room".into()), ..IntegrationRunOutput::default() };
        let wire = serde_json::to_value(&lost).unwrap();
        assert_eq!(wire["stdout_spool_error"], "no room");
        assert_eq!(serde_json::from_value::<IntegrationRunOutput>(wire).unwrap(), lost);
        assert!(serde_json::to_value(IntegrationRunOutput::default()).unwrap().get("stdout_spool_error").is_none());
    }

    /// A refusal is told from one made before the program started by its
    /// words alone: every way a run is refused once it has.
    #[test]
    fn a_refusal_after_the_program_started_is_told_from_one_before() {
        let scrubbed = format!("{RAN_UNSCRUBBED}: none of it is given back");
        for after in ["stripe timed out after 20s", "stripe could not be waited for: x", "stripe's `stdin` could not be written: broken pipe", scrubbed.as_str(), RAN_NOT_TEXT] {
            assert!(refused_after_start(after), "{after}");
        }
        for before in ["stripe could not start: no such file", "not signed in", "`stdin` is 600000 bytes: at most 512 KiB", "stripe runs at a terminal here: its output cannot be written to `output_file`", ""] {
            assert!(!refused_after_start(before), "{before}");
        }
    }

    /// A kept output's token is 32 lowercase hex characters and nothing
    /// else: never a path.
    #[test]
    fn a_kept_outputs_token_is_never_a_path() {
        assert!(output_spool_token_check("0123456789abcdef0123456789abcdef"));
        let long = "a".repeat(33);
        for bad in ["", "..", "../x", "0123456789abcdef0123456789abcde", long.as_str(), "0123456789ABCDEF0123456789ABCDEF", "0123456789abcdef/123456789abcdef", "../3456789abcdef0123456789abcdef", "0123456789abcdef0123456789abcdeg", "0123456789abcdef0123456789abcd\u{e9}"] {
            assert!(!output_spool_token_check(bad), "{bad:?}");
        }
    }

    /// Bytes that may be no UTF-8 are scrubbed byte for byte: every form of
    /// a secret, overlapping or touching runs as one, and every other byte
    /// (a NUL, `0xff`, a cut-off character) kept as it was; a cut-off start
    /// of a form at their end is found as in text.
    #[test]
    fn bytes_are_scrubbed_of_secrets_and_kept_whole_otherwise() {
        let forms = scrub_forms(&["s3cr3t-T0ken".to_owned()]);
        let mut bytes = vec![0x00, 0xff, 0xe2, 0x96];
        bytes.extend_from_slice(b"s3cr3t-T0kens3cr3t-T0ken");
        bytes.extend_from_slice(&[0x80, 0x00]);
        let mut want = vec![0x00, 0xff, 0xe2, 0x96];
        want.extend_from_slice(REDACTED.as_bytes());
        want.extend_from_slice(&[0x80, 0x00]);
        assert_eq!(scrub_bytes_with_forms(&bytes, &forms), want, "touching runs: one");
        let none: Vec<u8> = (0..=255u8).collect();
        assert_eq!(scrub_bytes_with_forms(&none, &forms), none);
        assert!(scrub_bytes_with_forms(&[], &forms).is_empty());
        assert_eq!(scrub_bytes_with_forms(b"x", &[]), b"x");
        // Overlapping forms of two secrets: one run.
        let two = scrub_forms(&["abcdefghij".to_owned(), "fghijklmno".to_owned()]);
        assert_eq!(scrub_bytes_with_forms(b"\xffabcdefghijklmno\xfe", &two), [&[0xff][..], REDACTED.as_bytes(), &[0xfe]].concat());
        // As text, the same as `scrub_with_forms`.
        let text = "a s3cr3t-T0ken b";
        assert_eq!(scrub_bytes_with_forms(text.as_bytes(), &forms), scrub_with_forms(text, &forms).into_bytes());
        // A cut-off start at the end of binary bytes.
        let mut cut = vec![0xff, 0x00];
        cut.extend_from_slice(b"s3cr3t-T");
        assert_eq!(partial_secret_tail_bytes(&cut, &forms), 8);
        assert_eq!(partial_secret_tail_bytes(&[0xff, 0x00], &forms), 0);
        let mut whole = vec![0xff];
        whole.extend_from_slice(b"s3cr3t-T0ken");
        assert_eq!(partial_secret_tail_bytes(&whole, &forms), 0, "a whole form is no cut-off start");
    }

    /// `gh api /user` names its endpoint from the root, as `gh` reads it:
    /// only the endpoint's one leading `/` goes, never a flag's value, and
    /// never a path that still names a host path.
    #[test]
    fn a_gh_api_endpoint_from_the_root_is_read_as_the_api_path_and_nothing_else() {
        let normalized = |words: &[&str]| {
            let mut argv = v(words);
            normalize_github_api_endpoint(&mut argv);
            argv
        };
        for (before, after) in [
            (&["api", "/user"][..], &["api", "user"][..]),
            (&["api", "-X", "POST", "/repos/o/r"][..], &["api", "-X", "POST", "repos/o/r"][..]),
            (&["api", "-iX", "PATCH", "/repos/o/r"][..], &["api", "-iX", "PATCH", "repos/o/r"][..]),
            (&["api", "-XPOST", "/repos/o/r/issues"][..], &["api", "-XPOST", "repos/o/r/issues"][..]),
            (&["api", "--method=PUT", "/repos/o/r/topics"][..], &["api", "--method=PUT", "repos/o/r/topics"][..]),
            (&["api", "--paginate", "--jq", ".[].name", "/user/repos"], &["api", "--paginate", "--jq", ".[].name", "user/repos"]),
            (&["api", "-H", "Accept: application/vnd.github.raw", "/repos/o/r/contents/README.md"][..], &["api", "-H", "Accept: application/vnd.github.raw", "repos/o/r/contents/README.md"][..]),
            (&["api", "--", "/user"][..], &["api", "--", "user"][..]),
            (&["api", "/graphql", "-f", "query={viewer{login}}"][..], &["api", "graphql", "-f", "query={viewer{login}}"][..]),
            (&["api", "/repos/o/r/issues", "--input", "-"][..], &["api", "repos/o/r/issues", "--input", "-"][..]),
        ] {
            assert_eq!(normalized(before), v(after), "{before:?}");
        }
        // Left as written: a flag's value, a second positional word, a
        // path that names a host path, a command other than `api`.
        // A flag's value is never changed, the endpoint after it still is:
        // the value stays as written, so the path check still refuses it.
        assert_eq!(normalized(&["api", "--input", "/etc/passwd", "/user"]), v(&["api", "--input", "/etc/passwd", "user"]));
        assert_eq!(normalized(&["api", "-F", "x=@/etc/passwd", "/user"]), v(&["api", "-F", "x=@/etc/passwd", "user"]));
        assert_eq!(normalized(&["api", "-iF", "x=@/etc/passwd", "/user"]), v(&["api", "-iF", "x=@/etc/passwd", "user"]));
        // Step 3 P2-2: `-i=t` holds its value in its own word, so the word
        // after it is read as what it is: a flag (whose value stays as
        // written, and refused) or the endpoint.
        assert_eq!(normalized(&["api", "-i=t", "--input", "/etc/passwd", "user"]), v(&["api", "-i=t", "--input", "/etc/passwd", "user"]));
        assert_eq!(normalized(&["api", "-i=t", "/user"]), v(&["api", "-i=t", "user"]));
        assert_eq!(normalized(&["api", "-X=POST", "/repos/o/r/issues"]), v(&["api", "-X=POST", "repos/o/r/issues"]));
        for words in [
            &["api", "--input=/etc/passwd"][..],
            &["api", "-p", "/x", "user"],
            &["api", "/../etc/passwd"],
            &["api", "/repos/../../etc/passwd"],
            &["api", "//evil.example/x"],
            &["api", "/~root"],
            &["api", "/$HOME"],
            &["api", "/repos/$HOME"],
            &["api", "/%USERPROFILE%"],
            &["api", "/repos\\x"],
            &["api", "/file:///etc/passwd"],
            &["api", "/"],
            &["api", "/.ssh/id_rsa"],
            &["api", "user", "/etc/passwd"],
            &["api", "-"],
            &["api"],
            &["repo", "view", "/user"],
            &["release", "upload", "v1", "/etc/passwd"],
            &["API", "/user"],
            &[],
        ] {
            assert_eq!(normalized(words), v(words), "{words:?}");
        }
        let mut nul = v(&["api", "/user\0x"]);
        normalize_github_api_endpoint(&mut nul);
        assert_eq!(nul, v(&["api", "/user\0x"]));
        for word in ["/user\r", "/user\nx"] {
            let mut argv = v(&["api", word]);
            normalize_github_api_endpoint(&mut argv);
            assert_eq!(argv[1], word);
        }
        // What a normalized call still refuses: every flag value it left.
        let opts = EscapeOptions::default();
        for words in [&["api", "--input", "/etc/passwd", "/user"][..], &["api", "-F", "x=@/etc/passwd", "/user"], &["api", "/../etc/passwd"], &["api", "-i=t", "--input", "/etc/passwd", "user"]] {
            assert!(normalized(words).iter().any(|w| escapes_with(w, opts)), "{words:?}");
        }
        assert!(!normalized(&["api", "-X", "POST", "/repos/o/r"]).iter().any(|w| escapes_with(w, opts)));
    }

    #[test]
    fn orders_and_answers_round_trip_and_newer_ones_read_as_unknown() {
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "work".into(), program: "gh".into(), argv: v(&["pr", "list"]), ..IntegrationRunSpec::default() };
        let order = IntegrationOrder { id: "o1".into(), op: IntegrationOp::Exec { run: run.clone(), timeout_ms: 1_000, max_output_bytes: 10, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() } };
        let wire = serde_json::to_value(&order).unwrap();
        assert_eq!(wire["op"], "exec");
        assert_eq!(serde_json::from_value::<IntegrationOrder>(wire).unwrap(), order);
        let newer: IntegrationOrder = serde_json::from_value(json!({ "id": "o2", "op": "teleport" })).unwrap();
        assert_eq!(newer.op, IntegrationOp::Unknown);
        let newer: IntegrationAnswer = serde_json::from_value(json!({ "id": "o2", "result": { "kind": "hologram" } })).unwrap();
        assert_eq!(newer.result, IntegrationResult::Unknown);
    }

    /// What the released `bsk` printed, as it printed it.
    fn bsk(file: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bsk").join(file);
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))).unwrap_or_else(|err| panic!("{file}: {err}"))
    }

    /// Your Browser's checklist, read from the real `bsk`'s own output (no
    /// made-up shape: one hid that no browser could pair).
    #[test]
    fn the_real_bsk_is_read_as_it_prints() {
        let read = |doctor: &str, browsers: &str, devices: Option<&str>| pair_status_of(true, Some(&bsk(doctor)), Some(&bsk(browsers)), devices.map(bsk).as_ref());
        let paired = |status: &ExtensionPairStatus| status.browsers.iter().map(|b| (b.browser_id.clone().unwrap(), b.name.clone(), b.paired)).collect::<Vec<_>>();
        let row = |id: &str, name: &str, paired: bool| (id.to_owned(), name.to_owned(), paired);

        // Its service cannot start: `browsers` answers an object, no list.
        let down = read("0.6.0-doctor-service-cannot-start.json", "0.6.0-browsers-service-cannot-start.json", Some("0.6.0-browsers-service-cannot-start.json"));
        assert!(down.helper_installed && !down.daemon_running && !down.extension_connected && !down.paired && down.browsers.is_empty(), "{down:?}");
        assert!(down.reason.as_deref().unwrap().contains("service is not running"), "{down:?}");

        // Running, no browser connected (`doctor` fails that check alone).
        let none = read("0.6.0-doctor-0-browsers.json", "0.6.0-browsers-0.json", Some("0.6.0-browsers-0.json"));
        assert!(none.daemon_running && !none.extension_connected && !none.paired && none.browsers.is_empty(), "{none:?}");

        // Connected, and every link made still unused: connected, not paired.
        let unpaired = read("0.6.0-doctor-5-browsers.json", "0.6.0-browsers-3.json", Some("0.6.0-devices-links-not-used.json"));
        assert!(unpaired.daemon_running && unpaired.extension_connected && !unpaired.paired, "{unpaired:?}");
        assert!(unpaired.browsers.iter().all(|b| !b.paired && b.online == Some(true)), "{unpaired:?}");
        assert!(unpaired.reason.as_deref().unwrap().contains("not paired"), "{unpaired:?}");
        assert_eq!(unpaired.paired_ids.as_deref(), Some(&[][..]), "asked, and none is active");

        // Some paired: each by its own id, whatever name it goes by. Vivaldi
        // and Chromium say `chrome`, as Chrome does, and no `label` is set:
        // the empty one is never taken for a name, nor loses the browser.
        let some = read("0.6.0-doctor-5-browsers.json", "0.6.0-browsers-5.json", Some("0.6.0-devices-4-of-5-paired.json"));
        assert_eq!(paired(&some), [row("5d663063", "chrome", false), row("1dd54875", "chrome", true), row("32d62a98", "edge", true), row("664894c9", "opera", true), row("69b8f662", "chrome", true)]);
        assert!(some.paired && some.reason.is_none(), "{some:?}");
        let three = read("0.6.0-doctor-5-browsers.json", "0.6.0-browsers-3.json", Some("0.6.0-devices-2-of-3-paired.json"));
        assert_eq!(paired(&three), [row("57e2befb", "chrome", false), row("91aa8bce", "chrome", true), row("940da8ca", "edge", true)]);

        // The next release prints a field more, and reads the same.
        let next = read("0.7.1-doctor-5.json", "0.7.1-browsers-5.json", Some("0.7.1-devices-4-of-5-paired.json"));
        assert_eq!(paired(&next).iter().map(|(_, name, paired)| (name.as_str(), *paired)).collect::<Vec<_>>(), [("chrome", false), ("chrome", true), ("edge", true), ("opera", true), ("chrome", true)]);

        // A manifest from before `devices_args`: seen connected, never taken
        // for paired.
        let before = read("0.6.0-doctor-5-browsers.json", "0.6.0-browsers-5.json", None);
        assert!(before.extension_connected && before.browsers.len() == 5 && !before.paired && before.paired_ids.is_none(), "{before:?}");
    }

    /// A pairing revoked, a browser named by its owner, one that hangs, and
    /// a check a helper did not make.
    #[test]
    fn a_pairing_counts_only_while_active_and_a_label_names_its_browser() {
        let mut devices = bsk("0.6.0-devices-2-of-3-paired.json");
        for device in devices.as_array_mut().unwrap() {
            if device["browser_id"] == "940da8ca" {
                device["status"] = json!("revoked");
            }
        }
        let mut browsers = bsk("0.6.0-browsers-3.json");
        browsers[1]["label"] = json!(" Work ");
        browsers[2]["unresponsive"] = json!(true);
        let status = pair_status_of(true, Some(&bsk("0.6.0-doctor-5-browsers.json")), Some(&browsers), Some(&devices));
        let work = &status.browsers[1];
        assert_eq!((work.name.as_str(), work.app.as_deref(), work.paired), ("Work", Some("chrome"), true), "named by its owner, its application still said");
        let edge = &status.browsers[2];
        assert_eq!((edge.name.as_str(), edge.app.as_deref(), edge.paired, edge.online), ("edge", None, false, Some(false)), "revoked, and not answering");
        // The pairings kept win over a browser's own word; a browser with no
        // id, which they cannot name, keeps it.
        let said = pair_status_of(true, None, Some(&json!([{ "name": "Chrome", "id": "c-1", "paired": true }, { "name": "Edge", "paired": true }])), Some(&json!([])));
        assert_eq!(said.browsers.iter().map(|b| b.paired).collect::<Vec<_>>(), [false, true]);
        // An answer that is no list says nothing of the pairings.
        let unread = pair_status_of(true, None, Some(&json!([{ "name": "Chrome", "id": "c-1", "paired": true }])), Some(&json!({ "code": null })));
        assert!(unread.paired, "{unread:?}");
        // A check not made ("na") is no answer, and one failed is no.
        let checks = json!([{ "name": "Daemon running", "ok": true, "status": "ok" }, { "name": "extension connected", "ok": true, "status": "na" }]);
        let status = pair_status_of(true, Some(&checks), None, None);
        assert!(status.daemon_running && !status.extension_connected, "{status:?}");
        assert!(!pair_status_of(true, Some(&json!([{ "name": "daemon running", "ok": false, "status": "fail" }])), None, None).daemon_running);
    }

    #[test]
    fn an_extensions_checklist_is_read_from_what_its_helper_said() {
        assert!(!pair_status_of(false, None, None, None).helper_installed);
        let down = pair_status_of(true, Some(&json!({ "daemon": { "running": false } })), None, None);
        assert!(!down.daemon_running && down.reason.as_deref().unwrap().contains("service"));
        let unpaired = pair_status_of(true, Some(&json!({ "daemon": { "running": true }, "extension": { "connected": true, "paired": false } })), Some(&json!([{ "name": "Chrome" }])), None);
        assert!(unpaired.extension_connected && !unpaired.paired && unpaired.browsers[0].name == "Chrome");
        let verified = pair_status_of(true, Some(&json!({ "daemon_running": true })), Some(&json!({ "browsers": [{ "browser": "Edge", "paired": true }] })), None);
        assert!(verified.daemon_running && verified.extension_connected && verified.paired && verified.reason.is_none());
        let rich = browsers_of(&json!({ "browsers": [{ "name": "Work", "app": "Google Chrome", "browser_id": "b-1", "paired": true }, { "name": "Edge", "id": "--all" }] }));
        assert_eq!((rich[0].app.as_deref(), rich[0].browser_id.as_deref()), (Some("Google Chrome"), Some("b-1")));
        assert_eq!(rich[1].browser_id, None, "an id that is not a plain one is never kept");
        // Two browsers, the second newly connected and not paired yet: both
        // listed, each with its own id, never collapsed behind the first.
        let two = pair_status_of(true, Some(&json!({ "daemon_running": true })), Some(&json!({ "browsers": [
            { "name": "Chrome", "app": "Google Chrome", "instance_id": "chrome-1", "paired": true, "online": true },
            { "name": "Edge", "app": "Microsoft Edge", "instance_id": "edge-2", "paired": false, "online": true },
        ] })), None);
        let ids: Vec<(Option<&str>, bool, Option<bool>)> = two.browsers.iter().map(|b| (b.browser_id.as_deref(), b.paired, b.online)).collect();
        assert_eq!(ids, vec![(Some("chrome-1"), true, Some(true)), (Some("edge-2"), false, Some(true))]);
        assert_eq!(session_of(&json!({ "session": { "id": "s-1" } })).as_deref(), Some("s-1"));
        assert_eq!(session_of(&json!({ "session_id": "s-2" })).as_deref(), Some("s-2"));
        assert_eq!(cleanup_args(&v(&["session", "stop", SESSION_ID]), Some("s-2")), Some(v(&["session", "stop", "s-2"])));
        assert_eq!(cleanup_args(&v(&["session", "stop", SESSION_ID]), None), None);
        assert_eq!(cleanup_args(&v(&["session", "stop", "--all"]), None), Some(v(&["session", "stop", "--all"])));
    }

    #[test]
    fn only_a_public_address_is_reached_from_a_profiles_values() {
        for public in ["1.1.1.1", "93.184.216.34", "2606:4700:4700::1111", "2a00:1450:4001:80b::200e", "::ffff:8.8.8.8", "2002:0808:0808::1", "2001:2:1::1", "2001:30::1", "3fff:1000::1"] {
            assert!(ip_is_public(public.parse().unwrap()), "{public}");
        }
        for private in [
            "127.0.0.1", "10.0.0.1", "172.16.5.4", "192.168.1.1", "169.254.169.254", "100.64.0.1", "100.127.255.254", "0.0.0.0", "0.1.2.3", "255.255.255.255", "224.0.0.1", "192.0.2.1", "198.18.0.1", "240.0.0.1",
            "::1", "::", "fe80::1", "fc00::1", "fd12:3456::1", "ff02::1", "2001:db8::1", "::ffff:127.0.0.1", "::ffff:10.0.0.1", "::ffff:169.254.169.254", "::127.0.0.1", "64:ff9b::a9fe:a9fe", "2002:7f00:0001::1", "fec0::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2", "64:ff9b:1::a9fe:a9fe", "::ffff:0:a9fe:a9fe", "::ffff:0:7f00:1", "2001:2::1", "2001:20::1", "2001:2f:ffff::1", "3fff::1", "100::1",
        ] {
            assert!(!ip_is_public(private.parse().unwrap()), "{private}");
        }
    }

    #[test]
    fn a_site_probe_goes_only_to_a_public_https_name() {
        assert_eq!(http_probe_url_check("https://wp.example.com/wp-json/wp/v2/users/me"), Ok(("wp.example.com".to_owned(), 443)));
        assert_eq!(http_probe_url_check("https://WP.Example.com:8443/x"), Ok(("wp.example.com".to_owned(), 8443)));
        assert_eq!(http_probe_url_check("https://93.184.216.34/x"), Ok(("93.184.216.34".to_owned(), 443)));
        for url in [
            "http://wp.example.com/x", "https://localhost/x", "https://a.localhost/x", "https://wp.local/x", "https://metadata.internal/x", "https://127.0.0.1/x", "https://10.1.1.1/x", "https://[::1]/x",
            "https://[::ffff:127.0.0.1]/x", "https://169.254.169.254/latest", "https://user:pw@wp.example.com/x", "https://wp.example.com:0/x", "https://wp.example.com:99999/x", "https://wp.example.com/a b",
            "https://wp.example.com/\r\n", "https://wp.example.com\\@evil.com/", "https://2130706433/x", "https://wp_example.com/x", "https://router.home.arpa/x", "https:///x", "https://wp.example.com./", "https://wp.example.com.:443/x",
            "https://intranet/x", "https://[2001:0:4136:e378:8000:63bf:3fff:fdd2]/x", "https://[64:ff9b:1::a9fe:a9fe]/x",
        ] {
            assert!(http_probe_url_check(url).is_err(), "{url}");
        }
    }

    #[test]
    fn a_site_probe_is_basic_auth_or_one_plain_header() {
        let basic = HttpProbe { url: "https://acme.atlassian.net/rest/api/3/myself".into(), user: "me@example.com".into(), password_env: "JIRA_API_TOKEN".into(), ..HttpProbe::default() };
        assert_eq!(http_probe_check(&basic), Ok(("acme.atlassian.net".to_owned(), 443)));
        let figma = HttpProbe { url: "https://api.figma.com/v1/me".into(), user: String::new(), password_env: "FIGMA_API_KEY".into(), header: Some(HttpProbeHeader { name: "X-Figma-Token".into(), bearer: false }), ..HttpProbe::default() };
        assert!(http_probe_check(&figma).is_ok());
        let bearer = HttpProbe { header: Some(HttpProbeHeader { name: "Authorization".into(), bearer: true }), ..figma.clone() };
        assert!(http_probe_check(&bearer).is_ok());
        let also = HttpProbe { also_ok: vec![HttpProbeAlsoOk { status: 401, body_contains: "restricted_api_key".into() }], ..bearer.clone() };
        assert!(http_probe_check(&also).is_ok());
        let refused = [
            HttpProbe { user: String::new(), ..basic.clone() },
            HttpProbe { user: "a\nb".into(), ..basic.clone() },
            HttpProbe { password_env: "not a var".into(), ..basic.clone() },
            HttpProbe { user: "me".into(), ..figma.clone() },
            HttpProbe { header: Some(HttpProbeHeader { name: "Host".into(), bearer: false }), ..figma.clone() },
            HttpProbe { header: Some(HttpProbeHeader { name: "Proxy-Authorization".into(), bearer: false }), ..figma.clone() },
            HttpProbe { header: Some(HttpProbeHeader { name: "Cookie".into(), bearer: false }), ..figma.clone() },
            HttpProbe { header: Some(HttpProbeHeader { name: "X-Token\r\nHost".into(), bearer: false }), ..figma.clone() },
            HttpProbe { header: Some(HttpProbeHeader { name: "X-Figma-Token".into(), bearer: true }), ..figma.clone() },
            HttpProbe { also_ok: vec![HttpProbeAlsoOk { status: 200, body_contains: "x".into() }], ..bearer.clone() },
            HttpProbe { also_ok: vec![HttpProbeAlsoOk { status: 302, body_contains: "x".into() }], ..bearer.clone() },
            HttpProbe { also_ok: vec![HttpProbeAlsoOk { status: 500, body_contains: "x".into() }], ..bearer.clone() },
            HttpProbe { also_ok: vec![HttpProbeAlsoOk { status: 401, body_contains: String::new() }], ..bearer.clone() },
            HttpProbe { also_ok: vec![HttpProbeAlsoOk { status: 401, body_contains: "two words".into() }], ..bearer.clone() },
            HttpProbe { also_ok: vec![HttpProbeAlsoOk { status: 401, body_contains: "x".into() }; 5], ..bearer.clone() },
            HttpProbe { url: "https://localhost/v1/me".into(), ..figma.clone() },
        ];
        for probe in refused {
            assert!(http_probe_check(&probe).is_err(), "{probe:?}");
        }
    }

    #[test]
    fn a_site_probe_passes_on_2xx_or_its_own_refusal_only() {
        let basic = HttpProbe { url: "https://acme.atlassian.net/rest/api/3/myself".into(), user: "me@example.com".into(), password_env: "JIRA_API_TOKEN".into(), ..HttpProbe::default() };
        assert_eq!(http_probe_said(&basic, 200, ""), Ok(()));
        assert_eq!(http_probe_said(&basic, 207, ""), Ok(()), "a PROPFIND's multi-status");
        for status in [401, 403] {
            let why = http_probe_said(&basic, status, "").unwrap_err();
            assert!(why.contains("not signed in") && why.contains(&format!("HTTP {status}")), "{why}");
        }
        assert!(http_probe_said(&basic, 302, "").unwrap_err().contains("never followed"));
        assert!(http_probe_said(&basic, 404, "").unwrap_err().contains("no REST API"));
        assert!(http_probe_said(&basic, 500, "").is_err());
        let resend = HttpProbe {
            url: "https://api.resend.com/domains".into(),
            user: String::new(),
            password_env: "RESEND_API_KEY".into(),
            header: Some(HttpProbeHeader { name: "Authorization".into(), bearer: true }),
            method: HttpProbeMethod::Get,
            also_ok: vec![HttpProbeAlsoOk { status: 401, body_contains: "restricted_api_key".into() }],
            ok_body_contains: None,
        };
        // A full access key, and a sending access one.
        assert_eq!(http_probe_said(&resend, 200, ""), Ok(()));
        assert_eq!(http_probe_said(&resend, 401, r#"{"statusCode":401,"name":"restricted_api_key","message":"This API key is restricted to only send emails"}"#), Ok(()));
        // A key that is no key, or was revoked.
        for (status, body) in [(401, r#"{"statusCode":401,"name":"missing_api_key"}"#), (403, r#"{"name":"invalid_api_key"}"#), (403, r#"{"name":"restricted_api_key"}"#), (400, r#"{"name":"validation_error","message":"API key is invalid"}"#), (401, "")] {
            assert!(http_probe_said(&resend, status, body).is_err(), "{status} {body}");
        }
        assert!(http_probe_said(&resend, 401, "").unwrap_err().contains("refused the key"));
    }

    #[test]
    fn a_scope_refusal_proves_a_figma_token_and_an_anonymous_answer_proves_nothing() {
        let figma = HttpProbe {
            url: "https://api.figma.com/v1/me".into(),
            password_env: "FIGMA_API_KEY".into(),
            header: Some(HttpProbeHeader { name: "X-Figma-Token".into(), bearer: false }),
            also_ok: vec![HttpProbeAlsoOk { status: 403, body_contains: "scope".into() }],
            ..HttpProbe::default()
        };
        assert!(http_probe_check(&figma).is_ok());
        // A live token made as Pill's setup says (no `current_user:read`),
        // and one that is dead.
        assert_eq!(http_probe_said(&figma, 403, r#"{"status":403,"err":"Invalid scope(s): file_content:read. This endpoint requires the current_user:read scope"}"#), Ok(()));
        for (status, body) in [(403, r#"{"status":403,"err":"Invalid token"}"#), (401, r#"{"status":401,"err":"Invalid token"}"#), (403, "")] {
            let why = http_probe_said(&figma, status, body).unwrap_err();
            assert!(why.contains("not signed in"), "{status} {body}: {why}");
        }

        let confluence = HttpProbe { url: "https://acme.atlassian.net/wiki/rest/api/user/current".into(), user: "me@example.com".into(), password_env: "CONFLUENCE_API_TOKEN".into(), ok_body_contains: Some("accountId".into()), ..HttpProbe::default() };
        assert!(http_probe_check(&confluence).is_ok());
        assert_eq!(http_probe_said(&confluence, 200, r#"{"type":"known","accountId":"5b10ac8d82e05b22cc7d4ef5","displayName":"Me"}"#), Ok(()));
        let why = http_probe_said(&confluence, 200, r#"{"type":"anonymous","profilePicture":{},"displayName":"Anonymous"}"#).unwrap_err();
        assert!(why.contains("anonymous") && why.contains("not signed in") && why.contains("HTTP 200"), "{why}");
        assert!(http_probe_said(&confluence, 401, "").unwrap_err().contains("not signed in"));
        for words in ["", "two words", "a\"b", &"x".repeat(65)] {
            let bad = HttpProbe { ok_body_contains: Some(words.to_owned()), ..confluence.clone() };
            assert!(http_probe_check(&bad).is_err(), "{words:?}");
        }

        let dav = HttpProbe { url: "https://caldav.fastmail.com/dav/calendars".into(), user: "me@fastmail.com".into(), password_env: "VDIRSYNCER_PASSWORD".into(), method: HttpProbeMethod::Propfind, ..HttpProbe::default() };
        assert!(http_probe_said(&dav, 404, "").unwrap_err().contains("no CalDAV/CardDAV endpoint"));
        assert_eq!(http_probe_said(&dav, 207, ""), Ok(()));
    }

    #[test]
    fn an_older_probe_reads_as_basic_auth_and_a_newer_one_round_trips() {
        let old: HttpProbe = serde_json::from_value(serde_json::json!({ "url": "https://wp.example.com/x", "user": "bob", "password_env": "WP_APPLICATION_PASSWORD" })).unwrap();
        assert_eq!((old.header.is_none(), old.method, old.also_ok.len(), old.ok_body_contains.is_none()), (true, HttpProbeMethod::Get, 0, true));
        assert_eq!(serde_json::to_value(&old).unwrap(), serde_json::json!({ "url": "https://wp.example.com/x", "user": "bob", "password_env": "WP_APPLICATION_PASSWORD" }), "a Basic probe says nothing new");
        let dav = HttpProbe { url: "https://caldav.icloud.com/".into(), user: "me@icloud.com".into(), password_env: "VDIRSYNCER_PASSWORD".into(), method: HttpProbeMethod::Propfind, ..HttpProbe::default() };
        let said = serde_json::to_value(&dav).unwrap();
        assert_eq!(said["method"], "PROPFIND");
        assert_eq!(serde_json::from_value::<HttpProbe>(said).unwrap(), dav);
        let marked = HttpProbe { url: "https://acme.atlassian.net/wiki/rest/api/user/current".into(), user: "me@example.com".into(), password_env: "CONFLUENCE_API_TOKEN".into(), ok_body_contains: Some("accountId".into()), ..HttpProbe::default() };
        let said = serde_json::to_value(&marked).unwrap();
        assert_eq!(said["ok_body_contains"], "accountId");
        assert_eq!(serde_json::from_value::<HttpProbe>(said).unwrap(), marked);
    }

    #[test]
    fn the_baseline_takes_its_equal_and_paths_stay_in_the_profile() {
        assert!(baseline_equivalent("1") && baseline_equivalent("true"));
        for weaker in ["0", "false", "", "TRUE", "yes", "on", "off", "no"] {
            assert!(!baseline_equivalent(weaker), "{weaker:?}");
        }
        for ok in ["cache/edgar", "config/configstore/x.json", ".hidden", "a-b_c.d"] {
            assert_eq!(profile_subdir_check(ok), Ok(()), "{ok}");
        }
        for bad in ["", ".", "..", "...", "a/..", "../a", "/a", "~/a", "a//b", "a/", "a\\b", "a b", "a/b/c/d/e/f/g/h/i"] {
            assert!(profile_subdir_check(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_probe_from_an_older_hub_reads_and_a_newer_one_carries_its_cleanup_and_site_check() {
        let old: IntegrationOp = serde_json::from_value(json!({ "op": "probe", "run": { "integration_id": "baku", "profile": "work", "program": "baku" }, "timeout_ms": 5000 })).unwrap();
        assert!(matches!(old, IntegrationOp::Probe { ref cleanup_args, http: None, mcp: None, .. } if cleanup_args.is_empty()));
        let probe = IntegrationOp::Probe {
            run: IntegrationRunSpec { integration_id: "wp-cli".into(), profile: "work".into(), program: "wp".into(), ..IntegrationRunSpec::default() },
            timeout_ms: 5_000,
            cleanup_args: v(&["session.shutdown"]),
            http: Some(HttpProbe { url: "https://wp.example.com/wp-json/wp/v2/users/me".into(), user: "bob".into(), password_env: "WP_APPLICATION_PASSWORD".into(), ..HttpProbe::default() }),
            mcp: None,
            expect_json: BTreeMap::new(),
        };
        assert_eq!(serde_json::from_value::<IntegrationOp>(serde_json::to_value(&probe).unwrap()).unwrap(), probe);
        let run = IntegrationRunSpec {
            profile_dirs: [("EDGAR_CACHE_DIR".to_owned(), "cache/edgar".to_owned())].into(),
            seed_files: vec![SeedFile { path: "config/x.json".into(), content: "{}".into(), overwrite: true, ..SeedFile::default() }],
            file_secret_envs: v(&["GOOGLE_APPLICATION_CREDENTIALS"]),
            ..IntegrationRunSpec::default()
        };
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(serde_json::to_value(&run).unwrap()).unwrap(), run);
        assert!(serde_json::to_value(IntegrationRunSpec::default()).unwrap().get("seed_files").is_none(), "nothing new is said when there is none");
    }

    #[test]
    fn a_profiles_bound_argument_follows_its_subcommand_and_a_caller_never_passes_it() {
        let bind = vec![ArgBinding { subcommand: v(&["session", "start"]), flag: "--browser".into(), value: "b-2".into(), unless_flag: None }];
        assert_eq!(bind_args(&bind, &[], &[], &v(&["session", "start", "--no-focus", "--json"])).unwrap(), v(&["session", "start", "--browser", "b-2", "--no-focus", "--json"]));
        assert_eq!(bind_args(&bind, &[], &[], &v(&["--json", "Session", "start"])).unwrap(), v(&["--json", "Session", "start", "--browser", "b-2"]), "flags skipped, any case, as the matcher reads it");
        assert_eq!(bind_args(&bind, &[], &[], &v(&["session", "start", "--", "x"])).unwrap(), v(&["session", "start", "--browser", "b-2", "--", "x"]));
        assert_eq!(bind_args(&bind, &[], &[], &v(&["tab", "list"])).unwrap(), v(&["tab", "list"]), "another subcommand is left as it is");
        for passed in [v(&["session", "start", "--browser", "b-1"]), v(&["session", "start", "--browser=b-1"]), v(&["session", "start", "--BROWSER", "b-1"])] {
            assert!(bind_args(&bind, &[], &[], &passed).unwrap_err().contains("this profile's own"), "{passed:?}");
        }
        for bad in ["--all", "../x", "a b", ""] {
            let bind = vec![ArgBinding { subcommand: v(&["session", "start"]), flag: "--browser".into(), value: bad.into(), unless_flag: None }];
            assert!(bind_args(&bind, &[], &[], &v(&["session", "start"])).is_err(), "{bad:?}");
        }
        let flagless = vec![ArgBinding { subcommand: v(&["session", "start"]), flag: "--browser=x".into(), value: "b-2".into(), unless_flag: None }];
        assert!(bind_args(&flagless, &[], &[], &v(&["session", "start"])).is_err());
    }

    /// A3b-2 Review 2 P2-1: only a call from elsewhere needs a node that
    /// can confine; what a profile adds to a run, a probe's cleanup and site
    /// check, an install and a profile's kept secrets need a node new enough
    /// to know them, on any system.
    #[test]
    fn only_a_call_from_elsewhere_needs_a_sandbox_and_a_profiles_new_parts_a_newer_node() {
        let plain = IntegrationRunSpec { integration_id: "github".into(), profile: "work".into(), program: "gh".into(), ..IntegrationRunSpec::default() };
        let exec = |run: IntegrationRunSpec| IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        assert!(!exec(plain.clone()).needs_sandbox_feature() && !exec(plain.clone()).needs_profiles_v2_feature());
        let proxied = exec(IntegrationRunSpec { proxied: true, ..plain.clone() });
        assert!(proxied.needs_sandbox_feature() && !proxied.needs_profiles_v2_feature());
        let file_secret = IntegrationOp::OwnerStep { run: IntegrationRunSpec { file_secret_envs: v(&["X"]), ..plain.clone() }, step: OwnerStep::Login, timeout_ms: 1, code: None };
        assert!(!file_secret.needs_sandbox_feature() && file_secret.needs_profiles_v2_feature());
        for run in [
            IntegrationRunSpec { seed_files: vec![SeedFile::default()], ..plain.clone() },
            IntegrationRunSpec { profile_dirs: [("X".to_owned(), "x".to_owned())].into(), ..plain.clone() },
            IntegrationRunSpec { env_defaults: [("DISABLE_TELEMETRY".to_owned(), "true".to_owned())].into(), ..plain.clone() },
        ] {
            assert!(!exec(run.clone()).needs_sandbox_feature() && exec(run).needs_profiles_v2_feature());
        }
        let cleanup = IntegrationOp::Probe { run: plain.clone(), timeout_ms: 1, cleanup_args: v(&["end"]), http: None, mcp: None, expect_json: Default::default() };
        assert!(!cleanup.needs_sandbox_feature() && cleanup.needs_profiles_v2_feature());
        let site = IntegrationOp::Probe { run: plain.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: Some(HttpProbe::default()), mcp: None, expect_json: Default::default() };
        assert!(!site.needs_sandbox_feature() && site.needs_profiles_v2_feature());
        let bare = IntegrationOp::Probe { run: plain.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };
        assert!(!bare.needs_sandbox_feature() && !bare.needs_profiles_v2_feature());
        let pair = ExtensionPairSpec { run: IntegrationRunSpec { arg_bindings: vec![ArgBinding::default()], ..plain.clone() }, ..ExtensionPairSpec::default() };
        let poll = IntegrationOp::ExtensionPairPoll { pair };
        assert!(!poll.needs_sandbox_feature() && poll.needs_profiles_v2_feature(), "Your Browser's pairing runs on a machine that cannot confine");
        for op in [
            IntegrationOp::Install { install: InstallOrder::default() },
            IntegrationOp::ProfileSecretsStatus { integration_id: "github".into(), profile: "work".into() },
            IntegrationOp::ProfileSecretSet { integration_id: "github".into(), profile: "work".into(), secrets: SecretMap::default() },
            IntegrationOp::ProfileSecretClear { integration_id: "github".into(), profile: "work".into(), keys: Vec::new() },
            IntegrationOp::ProfileWipe { integration_id: "github".into(), profile: "work".into() },
        ] {
            assert!(!op.needs_sandbox_feature() && op.needs_profiles_v2_feature(), "{op:?}");
        }
        assert!(!crate::wire::WIRE_FEATURES.contains(&INTEGRATION_SANDBOX_FEATURE), "said only by a node that can confine");
        assert!(crate::wire::known_features().contains(&INTEGRATION_SANDBOX_FEATURE), "and taken by the hub from one that says it");
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_PROFILES_V2_FEATURE), "said by every node new enough");
    }

    #[test]
    fn an_mcp_probe_travels_with_its_tool_and_goes_only_to_a_node_that_runs_it() {
        let run = IntegrationRunSpec { integration_id: "perplexity".into(), profile: "work".into(), program: "perplexity-mcp".into(), ..IntegrationRunSpec::default() };
        let tool = McpProbeTool { name: "perplexity_search".into(), arguments: json!({ "query": "pill", "max_results": 1 }).as_object().cloned().unwrap() };
        let probe = IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: Some(McpProbe { tool: Some(tool.clone()) }), expect_json: Default::default() };
        let said = serde_json::to_value(&probe).unwrap();
        assert_eq!(said["mcp"]["tool"]["name"], "perplexity_search");
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), probe);
        assert!(probe.needs_mcp_probe_feature());
        assert!(!probe.needs_sandbox_feature(), "a plain profile's MCP check needs no sandbox");
        let handshake = IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: Some(McpProbe::default()), expect_json: Default::default() };
        assert_eq!(serde_json::to_value(&handshake).unwrap()["mcp"], json!({}), "a handshake alone says no tool");
        assert!(handshake.needs_mcp_probe_feature());
        let cli = IntegrationOp::Probe { run, timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };
        assert!(serde_json::to_value(&cli).unwrap().get("mcp").is_none(), "nothing new is said when there is none");
        assert!(!cli.needs_mcp_probe_feature());
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_MCP_PROBE_FEATURE), "every node that runs it says so");
        // A JSON check of the test tool's answer goes only to a node that matches it.
        assert!(![&probe, &handshake, &cli].iter().any(|op| op.needs_mcp_json_probe_feature()), "no JSON check, no feature");
        let expect: BTreeMap<String, Value> = BTreeMap::from([("status".to_owned(), json!("success"))]);
        let json_run = IntegrationRunSpec { integration_id: "inbody".into(), profile: "default".into(), program: "inbody-api-mcp".into(), ..IntegrationRunSpec::default() };
        let checked = IntegrationOp::Probe { run: json_run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: Some(McpProbe { tool: Some(tool.clone()) }), expect_json: expect.clone() };
        assert!(checked.needs_mcp_json_probe_feature() && checked.needs_mcp_probe_feature() && checked.needs_runtime_v3_feature());
        let said = serde_json::to_value(&checked).unwrap();
        assert_eq!((said["mcp"]["tool"]["name"].clone(), said["expect_json"].clone()), (json!("perplexity_search"), json!({ "status": "success" })));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), checked);
        // A handshake alone, or a CLI's own test, never needs it.
        let handshake_json = IntegrationOp::Probe { run: json_run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: Some(McpProbe::default()), expect_json: expect.clone() };
        assert!(!handshake_json.needs_mcp_json_probe_feature());
        let cli_json = IntegrationOp::Probe { run: json_run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: expect };
        assert!(!cli_json.needs_mcp_json_probe_feature() && cli_json.needs_runtime_v3_feature());
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_MCP_JSON_PROBE_FEATURE), "every node that matches it says so");

        assert!(mcp_probe_tool_check(&tool).is_ok());
        let long = "a".repeat(MCP_TOOL_NAME_MOST + 1);
        for bad in ["", "a b", "tools/call", "x\n", "é", long.as_str()] {
            assert!(mcp_probe_tool_check(&McpProbeTool { name: bad.into(), ..McpProbeTool::default() }).is_err(), "{bad:?}");
        }
        let big = McpProbeTool { name: "search".into(), arguments: json!({ "q": "x".repeat(MCP_TOOL_ARGUMENTS_MOST) }).as_object().cloned().unwrap() };
        assert!(mcp_probe_tool_check(&big).unwrap_err().contains("arguments"));
    }

    #[test]
    fn a_file_secrets_fields_and_key_lines_are_scrubbed_on_their_own() {
        let key = r#"{"type":"service_account","private_key_id":"0123456789abcdef","client_email":"x@y.iam","private_key":"-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\nBKcwggSjAgEAAoIBAQC7\n-----END PRIVATE KEY-----\n","n":5}"#;
        let parts = secret_parts(key);
        for part in ["0123456789abcdef", "MIIEvQIBADANBgkqhkiG9w0BAQEFAASC", "BKcwggSjAgEAAoIBAQC7"] {
            assert!(parts.iter().any(|p| p == part), "{part}: {parts:?}");
        }
        assert!(parts.iter().any(|p| p.starts_with("-----BEGIN PRIVATE KEY-----\n")), "the whole `private_key` value, a string of the JSON: {parts:?}");
        assert!(!parts.iter().any(|p| p.starts_with("-----") && !p.contains('\n')), "a PEM's header or footer line alone is not its body: {parts:?}");
        assert!(!parts.iter().any(|p| p == key), "the whole value is scrubbed as it is already");
        let printed = "id 0123456789abcdef line MIIEvQIBADANBgkqhkiG9w0BAQEFAASC";
        let mut secrets = vec![key.to_owned()];
        secrets.extend(parts);
        assert_eq!(scrub(printed, &secrets), format!("id {REDACTED} line {REDACTED}"));
        // A PEM kept as it is, with real newlines.
        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\n-----END OPENSSH PRIVATE KEY-----\n";
        assert_eq!(secret_parts(pem), vec!["b3BlbnNzaC1rZXktdjEAAAAA".to_owned()]);
        assert!(secret_parts("plain-token-value").is_empty());
    }

    #[test]
    fn a_bracketed_ipv6_site_is_the_same_host_as_the_one_pinned() {
        let (host, port) = http_probe_url_check("https://[2606:4700:4700::1111]:8443/wp-json/wp/v2/users/me").unwrap();
        assert_eq!((host.as_str(), port), ("2606:4700:4700::1111", 8443), "pinned bare");
        assert!(same_host("[2606:4700:4700::1111]", &host), "as a URL's host says it, in brackets");
        assert!(same_host("[2606:4700:4700:0:0:0:0:1111]", &host), "another spelling of the same address");
        assert!(!same_host("[2606:4700:4700::1112]", &host));
        assert!(same_host("Example.COM", "example.com"));
        assert!(!same_host("example.com.evil", "example.com"));
        assert!(!same_host("", ""));
        assert!(http_probe_url_check("https://[::1]/x").is_err(), "a private one is still refused");
    }

    #[test]
    fn only_a_file_secrets_secret_fields_are_scrubbed_never_its_public_ones() {
        let account = r#"{"type":"service_account","project_id":"acme-prod-1234","private_key_id":"0123456789abcdef0123","private_key":"-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\n-----END PRIVATE KEY-----\n","client_email":"robot@acme-prod-1234.iam.gserviceaccount.com","client_id":"104242424242424242424","auth_uri":"https://accounts.google.com/o/oauth2/auth","token_uri":"https://oauth2.googleapis.com/token","auth_provider_x509_cert_url":"https://www.googleapis.com/oauth2/v1/certs","client_secret":"GOCSPX-abcdefghijklmnop","access_token":"ya29.a0AfH6SMBexample","universe_domain":"googleapis.com","nested":{"refresh_token":["1//0gExampleRefresh"]}}"#;
        let parts = secret_parts(account);
        for secret in ["0123456789abcdef0123", "MIIEvQIBADANBgkqhkiG9w0BAQEFAASC", "GOCSPX-abcdefghijklmnop", "ya29.a0AfH6SMBexample", "1//0gExampleRefresh"] {
            assert!(parts.iter().any(|p| p == secret), "{secret} is scrubbed: {parts:?}");
        }
        assert!(parts.iter().any(|p| p.starts_with("-----BEGIN PRIVATE KEY-----")), "the whole `private_key`: {parts:?}");
        for public in ["service_account", "googleapis.com", "https://oauth2.googleapis.com/token", "robot@acme-prod-1234.iam.gserviceaccount.com", "acme-prod-1234", "104242424242424242424", "https://accounts.google.com/o/oauth2/auth"] {
            assert!(!parts.iter().any(|p| p == public), "{public} is public, never scrubbed: {parts:?}");
        }
        let printed = "project firestore.googleapis.com as robot@acme-prod-1234.iam.gserviceaccount.com via https://oauth2.googleapis.com/token type service_account key 0123456789abcdef0123";
        let mut secrets = vec![account.to_owned()];
        secrets.extend(parts);
        assert_eq!(scrub(printed, &secrets), format!("project firestore.googleapis.com as robot@acme-prod-1234.iam.gserviceaccount.com via https://oauth2.googleapis.com/token type service_account key {REDACTED}"));
        for (key, secret) in [("private_key", true), ("private_key_id", true), ("db_passwd", true), ("pwd", true), ("sentry_dsn", true), ("client_secret", true), ("access_token", true), ("api_key", true), ("password", true), ("session_id", true), ("Signing-Key", true), ("type", false), ("token_uri", false), ("client_email", false), ("universe_domain", false), ("client_id", false), ("project_id", false), ("auth_provider_x509_cert_url", false)] {
            assert_eq!(secret_key(key), secret, "{key}");
        }
    }

    #[test]
    fn a_binding_is_left_out_when_the_caller_names_its_unless_flag() {
        let bind = vec![ArgBinding { subcommand: v(&["open"]), flag: "--browser".into(), value: "b-2".into(), unless_flag: Some("--session".into()) }];
        assert_eq!(bind_args(&bind, &[], &[], &v(&["open", "https://x.example"])).unwrap(), v(&["open", "--browser", "b-2", "https://x.example"]));
        for named in [v(&["open", "--session", "s-1", "https://x.example"]), v(&["open", "--session=s-1", "https://x.example"])] {
            assert_eq!(bind_args(&bind, &[], &[], &named).unwrap(), named, "a session names its browser already");
        }
        let after_dashes = v(&["open", "--", "--session"]);
        assert_eq!(bind_args(&bind, &[], &[], &after_dashes).unwrap(), v(&["open", "--browser", "b-2", "--", "--session"]), "a word after `--` is no flag");
        let bad = vec![ArgBinding { unless_flag: Some("--session=x".into()), ..bind[0].clone() }];
        assert!(bind_args(&bad, &[], &[], &v(&["open"])).is_err());
        // The colon form only ever refuses more: `--session:x` skips no
        // binding, while a caller's own `--browser:x` is refused.
        assert_eq!(bind_args(&bind, &[], &[], &v(&["open", "--session:s-1", "https://x.example"])).unwrap(), v(&["open", "--browser", "b-2", "--session:s-1", "https://x.example"]));
        assert!(bind_args(&bind, &[], &[], &v(&["open", "--browser:b-9", "https://x.example"])).is_err());
    }

    #[test]
    fn a_seed_file_is_static_as_it_is_or_its_parts_filled_once() {
        let fixed = SeedFile { path: "c.json".into(), content: "{profile_dir}".into(), ..SeedFile::default() };
        assert_eq!(fixed.render("/p").unwrap(), "{profile_dir}", "a static file as it is");
        let template = SeedFile { path: "c.toml".into(), parts: vec![SeedPart::Text("a = \"{shared_dir}\" ".into()), SeedPart::Dir(String::new()), SeedPart::Text(" ".into()), SeedPart::Dir("cache".into())], ..SeedFile::default() };
        assert_eq!(template.render("/p").unwrap(), "a = \"{shared_dir}\" /p /p/cache", "each part once: a value's braces never read");
        let escaping = SeedFile { path: "c".into(), parts: vec![SeedPart::Dir("../x".into())], ..SeedFile::default() };
        assert!(escaping.render("/p").is_err());
        let wire = serde_json::to_value(&template).unwrap();
        assert_eq!(serde_json::from_value::<SeedFile>(wire).unwrap(), template);
    }

    /// A template's `{{secret_env_helper}}`: the node's own path to it,
    /// escaped as a TOML or JSON string holds it, and `Err` with none.
    #[test]
    fn a_seed_file_names_the_nodes_secret_env_helper_or_is_not_written() {
        let seed = SeedFile { path: "c.toml".into(), parts: vec![SeedPart::Text("c = [\"".into()), SeedPart::SecretEnvHelper, SeedPart::Text("\", \"A_TOKEN\"]".into())], ..SeedFile::default() };
        let wire = serde_json::to_value(&seed).unwrap();
        assert_eq!(wire["parts"][1], json!("secret_env_helper"));
        assert_eq!(serde_json::from_value::<SeedFile>(wire).unwrap(), seed);
        for none in [None, Some("")] {
            assert!(seed.render_with("/p", none).unwrap_err().contains(SECRET_ENV_HELPER_BIN), "{none:?}");
        }
        assert!(seed.render("/p").is_err(), "a caller that knows of none writes none");
        for path in ["/opt/pill/bin/pill-printenv", "/Users/a b/.pill/bin/pill-printenv", r"C:\Program Files\Pill\pill-printenv.exe", "/odd\"quote\\slash/pill-printenv", "/é/pill-printenv"] {
            let text = seed.render_with("/p", Some(path)).unwrap();
            let list = text.strip_prefix("c = ").unwrap();
            assert_eq!(serde_json::from_str::<Vec<String>>(list).unwrap(), [path, "A_TOKEN"], "{text}");
        }
        for bad in ["/a\nb/pill-printenv", "/a\rb", "/a\0b", "/a\tb", "/a\u{7f}b", "/a\u{1b}b"] {
            assert!(seed.render_with("/p", Some(bad)).unwrap_err().contains("control character"), "{bad:?}");
        }
        // A file that names none is written whether there is one or not.
        let plain = SeedFile { path: "c".into(), content: "x".into(), ..SeedFile::default() };
        assert_eq!((plain.render_with("/p", None).unwrap(), plain.render_with("/p", Some("/h")).unwrap()), ("x".into(), "x".into()));
    }

    /// A node from before Pill's own helper is sent the system's in its
    /// place, in every order that carries a run, and the run needs of it
    /// just what it did.
    #[test]
    fn an_order_is_lowered_to_the_systems_printenv_wherever_it_carries_a_run() {
        assert_eq!((INTEGRATION_SECRET_ENV_HELPER_FEATURE, SECRET_ENV_HELPER_BIN, SYSTEM_SECRET_ENV_HELPER), ("integration_secret_env_helper", "pill-printenv", "printenv"));
        assert!(!crate::wire::WIRE_FEATURES.contains(&INTEGRATION_SECRET_ENV_HELPER_FEATURE), "said only by a node that has it");
        assert!(crate::wire::HOST_FEATURES.contains(&INTEGRATION_SECRET_ENV_HELPER_FEATURE));
        assert_eq!(exec_helper_check(SECRET_ENV_HELPER_BIN), Ok(()));
        let seed = |part: SeedPart| SeedFile { path: "c".into(), parts: vec![SeedPart::Text("[\"".into()), part, SeedPart::Text("\"]".into()), SeedPart::Dir("data".into())], ..SeedFile::default() };
        let fixed = SeedFile { path: "d".into(), content: "pill-printenv".into(), ..SeedFile::default() };
        let run = IntegrationRunSpec {
            integration_id: "emails".into(),
            program: "himalaya".into(),
            argv: v(&["pill-printenv"]),
            proxied: true,
            exec_helpers: v(&["node", "pill-printenv"]),
            seed_files: vec![seed(SeedPart::SecretEnvHelper), fixed.clone()],
            ..IntegrationRunSpec::default()
        };
        let lowered = IntegrationRunSpec { exec_helpers: v(&["node", "printenv"]), seed_files: vec![seed(SeedPart::Text("printenv".into())), fixed], ..run.clone() };
        let exec = |run: IntegrationRunSpec| IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        let pair = || ExtensionPairSpec { run: run.clone(), ..ExtensionPairSpec::default() };
        let ops = vec![
            exec(run.clone()),
            IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None },
            IntegrationOp::Probe { run: run.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() },
            IntegrationOp::OwnerStepStart { session_id: "s".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false },
            IntegrationOp::VaultUnlock { run: run.clone(), vault_kind: VaultKind::Bitwarden, credential: SecretString::new("x"), ttl_secs: 1, server: None },
            IntegrationOp::VaultFetchItem { run: run.clone(), vault_kind: VaultKind::Bitwarden, item_name: "i".into(), item_ref: None },
            IntegrationOp::VaultLock { run: run.clone(), vault_kind: VaultKind::Bitwarden },
            IntegrationOp::ExtensionPairStart { pair: pair(), replace_browser_id: None, host_proof: None },
            IntegrationOp::ExtensionPairPoll { pair: pair() },
            IntegrationOp::ExtensionPairTest { pair: pair(), browser_id: None },
            IntegrationOp::ExtensionPairRevoke { pair: pair(), browser_id: None },
            IntegrationOp::ExtensionPairCancel { pair: pair(), remove_helper: false, stop_service: true },
        ];
        for mut op in ops {
            assert!(op.needs_exec_helpers_feature());
            let mut wanted = serde_json::to_value(&op).unwrap();
            op.lower_secret_env_helper();
            assert_eq!(op.run(), Some(&lowered), "{op:?}");
            assert!(op.needs_exec_helpers_feature() && op.needs_profiles_v2_feature());
            let place = if wanted.get("pair").is_some() { &mut wanted["pair"]["run"] } else { &mut wanted["run"] };
            *place = serde_json::to_value(&lowered).unwrap();
            assert_eq!(serde_json::to_value(&op).unwrap(), wanted, "nothing else of it changes");
        }
        // However it is spelled, as the node takes it; no other name.
        for (name, is) in [("pill-printenv", true), ("PILL-PRINTENV", true), ("Pill-Printenv.EXE", true), ("printenv", false), ("pill-printenv2", false), ("pill-printenv.com", false), ("my-pill-printenv", false), ("", false)] {
            assert_eq!(is_secret_env_helper_name(name), is, "{name}");
            let mut run = IntegrationRunSpec { exec_helpers: vec![name.into()], ..IntegrationRunSpec::default() };
            run.lower_secret_env_helper();
            assert_eq!(run.exec_helpers, [if is { "printenv" } else { name }], "{name}");
        }
        let mut none = IntegrationRunSpec { exec_helpers: v(&["node"]), ..IntegrationRunSpec::default() };
        let before = none.clone();
        none.lower_secret_env_helper();
        assert_eq!(none, before);
    }

    #[test]
    fn an_equal_telemetry_switch_is_sent_only_to_a_node_that_takes_it() {
        let run = IntegrationRunSpec { env_defaults: [("DISABLE_TELEMETRY".to_owned(), "true".to_owned())].into(), ..IntegrationRunSpec::default() };
        assert!(run.needs_profiles_v2_feature() && !run.needs_sandbox_feature());
        let plain = IntegrationRunSpec { env_defaults: [("GH_PROMPT_DISABLED".to_owned(), "1".to_owned())].into(), ..IntegrationRunSpec::default() };
        assert!(!plain.needs_profiles_v2_feature());
    }

    #[test]
    fn a_cursor_fills_its_place_and_none_drops_the_flag_that_takes_it() {
        let words = |w: &[&str]| w.iter().map(|w| (*w).to_owned()).collect::<Vec<String>>();
        let args = words(&["deploys", "list", "--since", "{cursor}", "--after={cursor}", "--json"]);
        assert_eq!(substitute_cursor(&args, "2026-12-13T00:00:00Z").unwrap(), words(&["deploys", "list", "--since", "2026-12-13T00:00:00Z", "--after=2026-12-13T00:00:00Z", "--json"]));
        // The first poll: no cursor yet; the flags that take it go with it,
        // and `--json` is never read as `--since`'s value.
        assert_eq!(substitute_cursor(&args, "").unwrap(), words(&["deploys", "list", "--json"]));
        assert_eq!(substitute_cursor(&words(&["list", "{cursor}"]), "").unwrap(), words(&["list"]), "a subcommand is never dropped");
        assert_eq!(substitute_cursor(&words(&["search", "--created", ">{cursor}", "--limit", "100"]), "").unwrap(), words(&["search", "--limit", "100"]));
        assert_eq!(substitute_cursor(&words(&["api", "--raw-field", "created_after={cursor}", "--raw-field", "per_page=100"]), "").unwrap(), words(&["api", "--raw-field", "per_page=100"]));
        for bad in ["-x", "--all", "a\nb", "a\rb", "a\0b"] {
            assert!(substitute_cursor(&args, bad).is_err(), "{bad:?}");
        }
    }

    /// A custom plugin's file is read only by a machine that says it can
    /// (`integration_custom_plugins`), and its four commands are the hub's
    /// own, never the record's.
    #[test]
    fn a_plugin_check_goes_only_to_a_machine_that_reads_one_and_its_commands_are_the_hubs() {
        let check = IntegrationOp::PluginCheck { file: "~/weatherdesk/pill-plugin.json".into() };
        let said = serde_json::to_value(&check).unwrap();
        assert_eq!(said, json!({ "op": "plugin_check", "file": "~/weatherdesk/pill-plugin.json" }));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), check);
        assert!(check.needs_custom_plugins_feature());
        assert!(!check.needs_sandbox_feature() && !check.needs_profiles_v2_feature() && !check.needs_mcp_probe_feature());
        assert!(!IntegrationOp::HostCheck { host_proof: None }.needs_custom_plugins_feature());
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_CUSTOM_PLUGINS_FEATURE), "every node that reads one says so");
        // An older node reads the order as one it does not know.
        let unknown: IntegrationOp = serde_json::from_value(json!({ "op": "plugin_check_v9", "file": "x" })).unwrap();
        assert_eq!(unknown, IntegrationOp::Unknown);
        let checked = IntegrationResult::PluginChecked { manifest_json: "{}".into(), canonical_file: "/home/sam/w/pill-plugin.json".into(), icon_svg: None };
        let said = serde_json::to_value(&checked).unwrap();
        assert_eq!(said["kind"], "plugin_checked", "{said}");
        assert!(said.get("icon_svg").is_none(), "no icon, no key: {said}");
        assert_eq!(serde_json::from_value::<IntegrationResult>(said).unwrap(), checked);
        let iconed = IntegrationResult::PluginChecked { manifest_json: "{}".into(), canonical_file: "/w/pill-plugin.json".into(), icon_svg: Some("<svg viewBox=\"0 0 24 24\"><path d=\"M0 0h24v24z\"/></svg>".into()) };
        let said = serde_json::to_value(&iconed).unwrap();
        assert_eq!(serde_json::from_value::<IntegrationResult>(said).unwrap(), iconed);

        for name in UNRECORDED_PLUGIN_COMMANDS {
            assert!(UNRECORDED_INTEGRATION_COMMANDS.contains(&name), "{name}");
            assert!(!UNRECORDED_SETUP_COMMANDS.contains(&name), "{name}: held in order, not each in a task of its own");
        }
        for name in UNRECORDED_SETUP_COMMANDS.iter().chain([&EXTENSION_PAIR_COMMAND]) {
            assert!(UNRECORDED_INTEGRATION_COMMANDS.contains(name), "{name}");
        }

        for good in [
            "<svg viewBox=\"0 0 24 24\"><path d=\"M0 0h1z\"/></svg>",
            "<?xml version=\"1.0\"?>\n<!-- made by hand -->\n<svg xmlns=\"http://www.w3.org/2000/svg\"><g/></svg>",
            "\u{feff}  <SVG viewBox=\"0 0 16 16\"/>",
            "<svg viewBox=\"0 0 24 24\"><polygon points=\"0 0 1 1\" stroke-linejoin=\"round\"/><g id=\"one\"/></svg>",
        ] {
            assert!(plugin_icon_svg_check(good).is_ok(), "{good}");
        }
        let big = format!("<svg>{}</svg>", "x".repeat(PLUGIN_ICON_MOST));
        for bad in [
            "",
            "hello",
            "<svgx></svgx>",
            "<html><svg></svg></html>",
            "<!DOCTYPE svg [<!ENTITY a \"b\">]><svg></svg>",
            "<svg><script>alert(1)</script></svg>",
            "<svg><path/>",
            "<?xml version=\"1.0\"<svg></svg>",
            "<svg>\0</svg>",
            big.as_str(),
            "<svg onload=\"alert(1)\"><path d=\"M0 0\"/></svg>",
            "<svg><path d=\"M0 0\" ONCLICK = \"x()\"/></svg>",
            "<svg><foreignObject><div/></foreignObject></svg>",
            "<svg><style>*{fill:red}</style></svg>",
            "<svg><a href=\"https://example.com\"><path d=\"M0 0\"/></a></svg>",
            "<svg><use xlink:href=\"#a\"/></svg>",
            "<svg><path d=\"M0 0\" fill=\"url(#g)\"/></svg>",
            "<svg><path d=\"M0 0\" fill=\"javascript:x\"/></svg>",
        ] {
            assert!(plugin_icon_svg_check(bad).is_err(), "{bad:.40}");
        }

        assert!(plugin_path_check("~/weatherdesk/pill-plugin.json").is_ok());
        assert!(plugin_path_check("/opt/w/pill-plugin.json").is_ok());
        assert!(plugin_path_check("C:\\w\\pill-plugin.json").is_ok());
        let long = format!("/{}/pill-plugin.json", "a".repeat(PLUGIN_PATH_MOST));
        for bad in ["", "  ", "/etc/passwd", "~/w/pill-plugin.json.bak", "~/w/x-pill-plugin.json", "/w/pill-plugin.json\0", "/w/pill-plugin.json/", long.as_str()] {
            assert!(plugin_path_check(bad).is_err(), "{bad:?}");
        }
    }

    /// The hosts a call from elsewhere may reach: names alone, never an
    /// address, a port, a user, this machine or a whole top-level domain.
    #[test]
    fn network_hosts_are_plain_names_or_one_domains_wildcard() {
        for (given, said) in [("api.github.com", "api.github.com"), ("API.GitHub.com", "api.github.com"), ("*.amazonaws.com", "*.amazonaws.com"), ("*.s3.us-east-1.amazonaws.com", "*.s3.us-east-1.amazonaws.com"), ("a-b.example.io", "a-b.example.io"), ("x1.co.uk", "x1.co.uk")] {
            assert_eq!(network_host_check(given).as_deref(), Ok(said), "{given}");
        }
        for bad in [
            "", "*", "*.", "*.com", "com", "localhost", "foo.localhost", "printer.local", "db.internal", "nas.home.arpa", "router.lan", "*.local", "*.internal", "*.localhost", "*.home.arpa",
            "127.0.0.1", "169.254.169.254", "10.0.0.1", "1.1.1.1", "::1", "[::1]", "fc00::1", "[fe80::1]", "::ffff:127.0.0.1", "*.127.0.0.1", "1.2.3.4.5", "example.123",
            "api.github.com.", "api..github.com", ".github.com", "-a.github.com", "a-.github.com", "api.github.com:443", "user@api.github.com", "api.github.com/x", "api github.com", "api.github.com\n", "a\u{0}b.com",
            "**.github.com", "a.*.github.com", "*github.com", "ex\u{e4}mple.com", "127.0x1", "0x7f.0x1", "a.0x", "a.0xff", "*.0x7f",
        ] {
            assert!(network_host_check(bad).is_err(), "{bad:?}");
        }
        assert!(network_host_check(&format!("{}.com", "a".repeat(250))).is_err(), "longer than 253 bytes");
        assert!(network_host_check(&format!("{}.com", "a".repeat(64))).is_err(), "a label longer than 63 bytes");
    }

    /// A client's host against the run's allowed hosts: exact, or any depth
    /// under a wildcard's domain, never the bare domain or a look-alike.
    #[test]
    fn a_host_matches_its_allowlist_exactly_or_under_a_wildcard() {
        let allowed: Vec<String> = ["api.github.com", "*.amazonaws.com", "*.githubusercontent.com"].iter().map(|h| (*h).to_owned()).collect();
        for good in ["api.github.com", "API.GITHUB.COM", "s3.amazonaws.com", "s3.us-east-1.amazonaws.com", "a.b.c.d.amazonaws.com", "raw.githubusercontent.com"] {
            assert!(host_matches_allowlist(good, &allowed), "{good}");
        }
        for bad in [
            "github.com", "evil.api.github.com", "amazonaws.com", "evilamazonaws.com", "s3.amazonaws.com.evil.com", "s3.amazonaws.com.", "api.github.com.", "", ".amazonaws.com", "a..amazonaws.com", "*.amazonaws.com",
            "127.0.0.1", "169.254.169.254", "::1", "[::1]", "[::ffff:127.0.0.1]", "127.0x1", "0x7f.0x1", "s3.amazonaws.com:443", "user@api.github.com", "api.github.com ", "api.github\u{0}.com", "localhost", "x.localhost",
        ] {
            assert!(!host_matches_allowlist(bad, &allowed), "{bad:?}");
        }
        assert!(!host_matches_allowlist("api.github.com", &[]), "none allowed, none reached");
        // An allowed list's raw IP or bare `*` (never one network_host_check
        // gives) matches nothing.
        assert!(!host_matches_allowlist("1.1.1.1", &["1.1.1.1".into()]));
        assert!(!host_matches_allowlist("example.com", &["*".into(), "*.".into()]));
    }

    /// `allowed_hosts` is left out when empty, and an order from before it
    /// reads as none: the wire stays as it was for every other run.
    #[test]
    fn allowed_hosts_are_on_the_wire_only_when_there_are_some() {
        let bare = IntegrationRunSpec { integration_id: "github".into(), profile: "work".into(), program: "gh".into(), ..IntegrationRunSpec::default() };
        let text = serde_json::to_string(&bare).unwrap();
        assert!(!text.contains("allowed_hosts"), "{text}");
        let hosted = IntegrationRunSpec { allowed_hosts: vec!["api.github.com".into()], proxied: true, ..bare.clone() };
        let text = serde_json::to_string(&hosted).unwrap();
        assert!(text.contains(r#""allowed_hosts":["api.github.com"]"#), "{text}");
        assert_eq!(serde_json::from_str::<IntegrationRunSpec>(&text).unwrap(), hosted);
        assert_eq!(serde_json::from_str::<IntegrationRunSpec>(r#"{"integration_id":"github","profile":"work","program":"gh"}"#).unwrap(), bare);
        assert!(!crate::wire::WIRE_FEATURES.contains(&INTEGRATION_EGRESS_CONFINEMENT_FEATURE), "said only where the node can hold it");
        assert!(crate::wire::HOST_FEATURES.contains(&INTEGRATION_EGRESS_CONFINEMENT_FEATURE) && crate::wire::known_features().contains(&INTEGRATION_EGRESS_CONFINEMENT_FEATURE), "a hub takes it from a node's hello");
    }

    /// `permissions.network_cidrs`: one way of writing each, no broader than
    /// it may be, and no bit past its prefix.
    #[test]
    fn an_address_range_is_written_one_way_and_is_never_too_broad() {
        for good in [
            "91.108.56.0/22", "149.154.160.0/20", "91.105.192.0/23", "185.76.151.0/24", "149.154.0.0/16", "8.8.8.8/32", "2001:b28:f23d::/48", "2001:67c:4e8::/48", "2a0a:f280::/32", "2606:4700:4700::1111/128",
        ] {
            assert_eq!(network_cidr_check(good).as_deref(), Ok(good), "{good}");
        }
        for bad in [
            "", " ", "/", "/22", "91.108.56.0", "91.108.56.0/", "91.108.56.0/22/", "91.108.56.0//22", "91.108.56.0/22/22", " 91.108.56.0/22", "91.108.56.0/22 ", "91.108.56.0 /22", "91.108.56.0/22\n", "91.108.56.0/\t22", "91.108.56.0\0/22",
            // A leading zero, a sign, another base, a mask, an address in short.
            "91.108.56.0/022", "91.108.56.0/+22", "91.108.56.0/-1", "91.108.56.0/0x16", "91.108.56.0/255.255.252.0", "091.108.56.0/22", "91.108.56/22", "1533818880/22",
            // A port, a name, a user, brackets, a zone.
            "91.108.56.0:443/22", "91.108.56.0/22:443", "telegram.org/22", "a@91.108.56.0/22", "[2001:b28:f23d::]/48", "[2001:b28:f23d::/48]", "2001:b28:f23d::%eth0/48", "2001:b28:f23d::%1/48",
            // IPv6 not as RFC 5952 writes it.
            "2001:B28:F23D::/48", "2001:0b28:f23d::/48", "2001:b28:f23d:0:0:0:0:0/48", "2001:b28:f23d:0::/48", "2001:b28:f23d::0/48",
            // Bits past the prefix.
            "91.108.57.0/22", "91.108.56.1/22", "149.154.167.51/20", "8.8.8.9/31", "2001:b28:f23d::1/48", "2001:b28:f23d:1::/48",
            // Too broad, or longer than an address.
            "0.0.0.0/0", "91.108.0.0/15", "91.0.0.0/8", "::/0", "2a0a:f280::/31", "2a00::/16", "2000::/3", "91.108.56.0/33", "2001:b28:f23d::/129", "91.108.56.0/4294967318",
        ] {
            let err = network_cidr_check(bad).expect_err(bad);
            assert!(err.contains("not an address range") && !err.contains(['\n', '\t', '\0']), "{bad:?}: {err}");
            assert!(!cidr_contains_ip(bad, "91.108.56.1".parse().unwrap()) && !cidr_contains_ip(bad, "2001:b28:f23d::1".parse().unwrap()), "{bad:?} holds nothing");
        }
    }

    /// Every address of a range that passes is public: a range that holds
    /// one that is not, lies in one or straddles one, is refused.
    #[test]
    fn an_address_range_holds_public_addresses_alone() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        for (net, prefix) in NOT_PUBLIC_V4 {
            // It, its first and last address, and every range around either
            // that a manifest could write.
            let first = u32::from(net);
            let last = first | host_bits(prefix, 32) as u32;
            for end in [first, last] {
                assert!(!ip_is_public(IpAddr::V4(end.into())), "{net}/{prefix}: the list is ip_is_public's");
                for broad in 16..=32u32 {
                    let cidr = format!("{}/{broad}", Ipv4Addr::from(end & !(host_bits(broad, 32) as u32)));
                    assert!(network_cidr_check(&cidr).is_err(), "{cidr} touches {net}/{prefix}");
                }
            }
        }
        for (net, prefix) in NOT_PUBLIC_V6 {
            let first = u128::from(net);
            for end in [first, first | host_bits(prefix, 128)] {
                for broad in 32..=128u32 {
                    let cidr = format!("{}/{broad}", Ipv6Addr::from(end & !host_bits(broad, 128)));
                    assert!(network_cidr_check(&cidr).is_err(), "{cidr} touches {net}/{prefix}");
                }
            }
        }
        // IPv4 carried in IPv6 is refused even where it carries a public one.
        for carried in ["::ffff:149.154.160.0/116", "::ffff:8.8.8.8/128", "::8.8.8.8/128", "::ffff:0:808:808/128", "64:ff9b::808:808/128", "2002:808:808::/48"] {
            assert!(network_cidr_check(carried).is_err(), "{carried}");
        }
        // Both ends public, and a private range between them.
        assert!(ip_is_public("192.0.1.0".parse().unwrap()) && ip_is_public("192.0.255.255".parse().unwrap()));
        for straddling in ["198.51.0.0/16", "203.0.0.0/16", "192.0.0.0/16", "192.0.2.0/23"] {
            assert!(network_cidr_check(straddling).is_err(), "{straddling}");
        }
    }

    /// The check and [`ip_is_public`] agree on the whole of IPv4: a `/16`
    /// passes exactly when each of its `/24`s does, and a `/24` exactly when
    /// its addresses are public (no range it refuses is narrower than one).
    /// In IPv6, on each side of every edge between public and not.
    #[test]
    fn an_address_range_is_public_exactly_when_ip_is_public_says_so() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        for high in 0..=u16::MAX {
            let net = u32::from(high) << 16;
            let public = |third: u32, fourth: u32| ip_is_public(IpAddr::V4(Ipv4Addr::from(net | (third << 8) | fourth)));
            let whole = (0..=255).all(|third| public(third, 0));
            assert_eq!(network_cidr_check(&format!("{}/16", Ipv4Addr::from(net))).is_ok(), whole, "{}/16", Ipv4Addr::from(net));
            // Those with an edge inside, a /24 at a time.
            if !whole && (0..=255).any(|third| public(third, 0)) {
                for third in 0..=255 {
                    let cidr = format!("{}/24", Ipv4Addr::from(net | (third << 8)));
                    assert_eq!(network_cidr_check(&cidr).is_ok(), (0..=255).all(|fourth| public(third, fourth)), "{cidr}");
                }
            }
        }
        for (net, prefix) in NOT_PUBLIC_V6 {
            let first = u128::from(net);
            let last = first | host_bits(prefix, 128);
            for beside in [first.checked_sub(1), last.checked_add(1)].into_iter().flatten() {
                let ip = Ipv6Addr::from(beside);
                let held = NOT_PUBLIC_V6.iter().any(|(net, prefix)| ranges_overlap(beside, 128, u128::from(*net), *prefix, 128));
                assert_eq!(network_cidr_check(&format!("{ip}/128")).is_ok(), !held, "{ip}");
                assert_eq!(ip_is_public(IpAddr::V6(ip)), !held, "{ip}: just outside {net}/{prefix}");
            }
        }
    }

    /// An address is in a range of its own family alone.
    #[test]
    fn an_address_is_in_a_range_of_its_own_family_alone() {
        let holds = |cidr: &str, ip: &str| cidr_contains_ip(cidr, ip.parse().unwrap());
        for inside in ["149.154.160.0", "149.154.167.51", "149.154.175.255"] {
            assert!(holds("149.154.160.0/20", inside), "{inside}");
        }
        for outside in ["149.154.159.255", "149.154.176.0", "8.8.8.8", "::ffff:149.154.167.51", "::149.154.167.51", "::ffff:0:959a:a733", "64:ff9b::959a:a733", "2002:959a:a733::1"] {
            assert!(!holds("149.154.160.0/20", outside), "{outside}");
        }
        assert!(holds("8.8.8.8/32", "8.8.8.8") && !holds("8.8.8.8/32", "8.8.8.9"));
        for inside in ["2001:b28:f23d::", "2001:b28:f23d:f001::a", "2001:b28:f23d:ffff:ffff:ffff:ffff:ffff"] {
            assert!(holds("2001:b28:f23d::/48", inside), "{inside}");
        }
        for outside in ["2001:b28:f23c::1", "2001:b28:f23e::", "149.154.167.51", "::1"] {
            assert!(!holds("2001:b28:f23d::/48", outside), "{outside}");
        }
        assert!(holds("2606:4700:4700::1111/128", "2606:4700:4700::1111") && !holds("2606:4700:4700::1111/128", "2606:4700:4700::1112"));
        // One that does not pass holds nothing.
        assert!(!holds("10.0.0.0/16", "10.0.0.1") && !holds("0.0.0.0/0", "8.8.8.8") && !holds("::/0", "2606:4700::1"));
    }

    /// `allowed_cidrs` is left out when empty, makes a run one that reaches
    /// the network, and sends a call from elsewhere, and no other, only to a
    /// node that says it holds them.
    #[test]
    fn allowed_cidrs_are_on_the_wire_only_when_named_and_gate_only_a_proxied_run() {
        let bare = IntegrationRunSpec { integration_id: "telegram".into(), profile: "default".into(), program: "telegram-mcp".into(), ..IntegrationRunSpec::default() };
        assert!(!serde_json::to_string(&bare).unwrap().contains("allowed_cidrs") && !bare.reaches_network());
        let local = IntegrationRunSpec { allowed_cidrs: vec!["149.154.160.0/20".into()], ..bare.clone() };
        let text = serde_json::to_string(&local).unwrap();
        assert!(text.contains(r#""allowed_cidrs":["149.154.160.0/20"]"#), "{text}");
        assert_eq!(serde_json::from_str::<IntegrationRunSpec>(&text).unwrap(), local);
        assert!(local.reaches_network() && !local.needs_egress_cidrs_feature(), "a local run's network is not held");
        let proxied = IntegrationRunSpec { proxied: true, ..local.clone() };
        assert!(proxied.needs_egress_cidrs_feature() && proxied.reaches_network());
        assert!(!IntegrationRunSpec { proxied: true, allowed_hosts: vec!["api.example.com".into()], ..bare }.needs_egress_cidrs_feature());
        let exec = |run: IntegrationRunSpec| IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        assert!(exec(proxied.clone()).needs_egress_cidrs_feature() && exec(proxied).reaches_network() && !exec(local).needs_egress_cidrs_feature());
        assert!(!crate::wire::WIRE_FEATURES.contains(&INTEGRATION_EGRESS_CIDRS_FEATURE), "said only where the node can hold it");
        assert!(crate::wire::HOST_FEATURES.contains(&INTEGRATION_EGRESS_CIDRS_FEATURE) && crate::wire::known_features().contains(&INTEGRATION_EGRESS_CIDRS_FEATURE), "a hub takes it from a node's hello");
    }

    /// Where telegram-mcp's traffic goes is the node's alone to say, for
    /// every account's suffix too; its own settings are not touched.
    #[test]
    fn a_telegram_proxy_is_never_a_manifests_or_a_profiles_to_name() {
        for name in ["TELEGRAM_PROXY_TYPE", "TELEGRAM_PROXY_HOST", "TELEGRAM_PROXY_PORT_WORK", "TELEGRAM_PROXY_SECRET", "telegram_proxy_type"] {
            assert!(is_dangerous_env(name) && env_reserved(name), "{name}");
        }
        for name in ["TELEGRAM_API_ID", "TELEGRAM_API_HASH", "TELEGRAM_SESSION_STRING", "TELEGRAM_EVENT_FEED", "TELEGRAM_PROXY"] {
            assert!(!is_dangerous_env(name), "{name}");
        }
    }

    /// `runtime.exec_helpers`: a bare program name alone, never a shell, a
    /// launcher, a remote shell, a network client or a package manager,
    /// any case or version suffix.
    #[test]
    fn an_exec_helper_is_a_bare_name_never_a_shell_or_a_launcher() {
        // A coreutils multicall program is a launcher as BusyBox is, however
        // it is spelled: `env`, `timeout` and `nohup` by one name.
        for multicall in ["busybox", "toybox", "coreutils", "COREUTILS", "coreutils.exe", "coreutils-0.0.27", "/usr/lib/cargo/bin/coreutils"] {
            assert!(is_shell(multicall), "{multicall}");
        }
        assert!(!is_shell("coreutils-rs") && !is_shell(SECRET_ENV_HELPER_BIN));
        for good in ["node", "python3", "python3.12", "ruby", "java", "deno-x", "my_tool", "N0de"] {
            assert_eq!(exec_helper_check(good), Ok(()), "{good}");
        }
        for bad in [
            "", "/usr/bin/node", "bin/node", "..", "../node", "no de", "node\0", "node\u{0}", "-node", ".node", "node;sh", "node|x", "nöde", "a/b", "C:\\node",
            &"n".repeat(65),
        ] {
            assert!(exec_helper_check(bad).is_err(), "{bad:?}");
        }
        for refused in EXEC_HELPERS_REFUSED {
            assert!(exec_helper_check(refused).unwrap_err().contains("never a helper"), "{refused}");
            assert!(exec_helper_check(&refused.to_ascii_uppercase()).is_err(), "{refused}, any case");
        }
        for suffixed in ["bash5", "bash5.2", "zsh-5.9", "pip3.12", "python3-config-not-sh", "sh.exe", "PWSH7", "ssh2", "curl_8", "bash5.exe", "pwsh7.exe", "BASH-STATIC", "toybox", "rbash", "bash-static5", "sqlite35", "SQLITE3-5.2", "sqlite35.exe"] {
            let refused = exec_helper_check(suffixed).is_err();
            assert_eq!(refused, suffixed != "python3-config-not-sh", "{suffixed}");
        }
        for spec_named in ["sh", "bash", "zsh", "dash", "ksh", "fish", "csh", "tcsh", "ash", "cmd", "powershell", "pwsh", "env", "sudo", "su", "doas", "security", "osascript", "xcrun", "ssh", "scp", "sftp", "curl", "wget", "nc", "ncat", "socat", "git", "docker", "kubectl", "psql", "mysql", "sqlite3", "open", "xdg-open", "npm", "npx", "yarn", "pnpm", "pip", "pip3", "uv", "cargo", "brew"] {
            assert!(EXEC_HELPERS_REFUSED.contains(&spec_named), "{spec_named}: the spec's own list (#18273)");
        }
    }

    /// #51625 Note 2: a refused name spelled with `.com` (any case) is
    /// refused as with `.exe`, since Windows runs `<name>.com` for a bare
    /// name too: by every check that reads names.
    #[test]
    fn a_refused_name_with_com_is_refused_as_with_exe() {
        for spelled in ["cmd.com", "CMD.COM", "powershell.Com", "bash5.com", "C:\\x\\SH.COM", "curl_8.com", "sqlite35.COM"] {
            assert!(exec_helper_check(spelled).is_err(), "{spelled}");
            assert_eq!(exec_helper_check(spelled).is_err(), exec_helper_check(&spelled.to_ascii_lowercase().replace(".com", ".exe")).is_err(), "{spelled} as .exe");
        }
        for shell in ["cmd.com", "PWSH.COM", "bash.Com"] {
            assert!(is_shell(shell), "{shell}");
        }
        assert!(exec_helper_check("mytool.com").is_ok(), "a name not refused stays allowed with .com");
    }

    /// #20735 M1: one version-strip rule for every list of program names: a
    /// version after a hyphen goes with its hyphen when it starts with a
    /// digit, never otherwise; folders, `.exe` and `.com` never count.
    #[test]
    fn program_names_strip_a_version_after_a_hyphen_only_when_it_starts_with_a_digit() {
        let cases: &[(&str, &[&str])] = &[
            ("bash", &["bash"]),
            ("bash5", &["bash5", "bash"]),
            ("bash5.2", &["bash5.2", "bash"]),
            ("bash-5.2", &["bash-5.2", "bash"]),
            ("lua-5.1", &["lua-5.1", "lua"]),
            ("gawk-5.3.0", &["gawk-5.3.0", "gawk"]),
            ("node-20", &["node-20", "node"]),
            ("python-3.12", &["python-3.12", "python"]),
            ("python3.12", &["python3.12", "python"]),
            ("ts-node-20", &["ts-node-20", "ts-node"]),
            ("/usr/local/bin/NODE-20.EXE", &["node-20", "node"]),
            ("C:\\Windows\\System32\\rundll32.exe", &["rundll32", "rundll"]),
            // `.com` as `.exe`, any case: what `runnable_as` finds for a bare name on Windows.
            ("cmd.com", &["cmd"]),
            ("C:\\Tools\\PWSH7.COM", &["pwsh7", "pwsh"]),
            ("bash-5.2.Com", &["bash-5.2", "bash"]),
            ("scala-cli", &["scala-cli"]),
            ("node-", &["node-"]),
            ("node-.", &["node-.", "node-"]),
            ("node-.5", &["node-.5", "node-"]),
            ("node--20", &["node--20", "node-"]),
            ("my-cli-tool", &["my-cli-tool"]),
            ("5.2", &["5.2"]),
            ("-5", &["-5"]),
        ];
        for (command, names) in cases {
            assert_eq!(program_names(command), names.iter().map(|name| name.to_string()).collect::<Vec<_>>(), "{command}");
        }
    }

    /// #20735 M1: a helper is refused by the shared names too, never less
    /// strictly than before: a hyphenated version (`bash-5.2`, `go-1.22`)
    /// and the helper's own stricter stem (`curl_8`, `ssh-`) both refuse.
    #[test]
    fn an_exec_helper_reads_versions_as_every_check_does() {
        for refused in ["bash-5.2", "zsh-5.9", "go-1.22", "gem-3", "pip-24.0", "uv-0.5", "curl_8", "ssh-", "git_", "BASH-5.2.EXE", "npm-10"] {
            assert!(exec_helper_check(refused).is_err(), "{refused}");
        }
        for refused in ["yarnpkg", "corepack", "pnpx", "YARNPKG-1", "corepack-0.30", "pnpx9"] {
            assert!(exec_helper_check(refused).unwrap_err().contains("never a helper"), "{refused}");
        }
        for allowed in ["node", "node-20", "python-3.12", "gopls", "gems-tool", "my-cli-tool", "uvicorn"] {
            assert_eq!(exec_helper_check(allowed), Ok(()), "{allowed}");
        }
    }

    /// `exec_helpers` is on the wire only when a run names some, and only a
    /// call from elsewhere naming some needs a node that says
    /// [`INTEGRATION_EXEC_HELPERS_FEATURE`]; the tiers and the helpers are a
    /// host's to say, never every node's.
    #[test]
    fn exec_helpers_are_on_the_wire_only_when_named_and_gate_only_a_proxied_run() {
        let bare = IntegrationRunSpec { integration_id: "example-cli".into(), profile: "default".into(), program: "example-cli".into(), ..IntegrationRunSpec::default() };
        assert!(!serde_json::to_string(&bare).unwrap().contains("exec_helpers"));
        let helped = IntegrationRunSpec { exec_helpers: vec!["node".into()], ..bare.clone() };
        let text = serde_json::to_string(&helped).unwrap();
        assert!(text.contains(r#""exec_helpers":["node"]"#), "{text}");
        assert_eq!(serde_json::from_str::<IntegrationRunSpec>(&text).unwrap(), helped);
        assert!(!helped.needs_exec_helpers_feature(), "a local run's programs are not held");
        let proxied = IntegrationRunSpec { proxied: true, ..helped.clone() };
        assert!(proxied.needs_exec_helpers_feature());
        assert!(!IntegrationRunSpec { proxied: true, ..bare.clone() }.needs_exec_helpers_feature());
        let op = IntegrationOp::Exec { run: proxied, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        assert!(op.needs_exec_helpers_feature() && op.needs_sandbox_feature());
        let local = IntegrationOp::Exec { run: helped, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        assert!(!local.needs_exec_helpers_feature());
        for feature in [
            INTEGRATION_EXEC_HELPERS_FEATURE,
            INTEGRATION_EGRESS_PORTS_FEATURE,
            INTEGRATION_EGRESS_USER_NETNS_FEATURE,
            INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE,
            INTEGRATION_EGRESS_SEATBELT_FEATURE,
            INTEGRATION_EGRESS_APPCONTAINER_FEATURE,
            INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE,
        ] {
            assert!(!crate::wire::WIRE_FEATURES.contains(&feature), "{feature}: said only where the node can hold it");
            assert!(crate::wire::HOST_FEATURES.contains(&feature) && crate::wire::known_features().contains(&feature), "{feature}: a hub takes it from a node's hello");
        }
        let tiers: Vec<&str> = INTEGRATION_EGRESS_TIER_FEATURES.iter().map(|(_, tier)| *tier).collect();
        assert_eq!(tiers, ["user_netns", "landlock_tcp", "seatbelt", "appcontainer"]);
    }

    /// `egress_ports` is on the wire only when a run names some, and only a
    /// call from elsewhere naming some needs a node that says
    /// [`INTEGRATION_EGRESS_PORTS_FEATURE`]. A way of holding one that is not
    /// known is never read as another.
    #[test]
    fn egress_ports_are_on_the_wire_only_when_named_and_gate_only_a_proxied_run() {
        let bare = IntegrationRunSpec { integration_id: "example-mail".into(), profile: "default".into(), program: "example-mail".into(), ..IntegrationRunSpec::default() };
        assert!(!serde_json::to_string(&bare).unwrap().contains("egress_ports"));
        let named = IntegrationRunSpec { egress_ports: vec![EgressPort { port: 993, security: EgressPortSecurity::Tls }, EgressPort { port: 587, security: EgressPortSecurity::SmtpStarttls }], ..bare.clone() };
        let text = serde_json::to_string(&named).unwrap();
        assert!(text.contains(r#""egress_ports":[{"port":993,"security":"tls"},{"port":587,"security":"smtp_starttls"}]"#), "{text}");
        assert_eq!(serde_json::from_str::<IntegrationRunSpec>(&text).unwrap(), named);
        for unknown in [text.replace("smtp_starttls", "none"), text.replace(r#","security":"tls""#, ""), text.replace("993", "70000")] {
            assert!(serde_json::from_str::<IntegrationRunSpec>(&unknown).is_err(), "{unknown}");
        }
        assert!(!named.needs_egress_ports_feature(), "a local run's network is not held");
        let proxied = IntegrationRunSpec { proxied: true, ..named.clone() };
        assert!(proxied.needs_egress_ports_feature());
        assert!(!IntegrationRunSpec { proxied: true, ..bare }.needs_egress_ports_feature());
        let exec = |run| IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        assert!(exec(proxied).needs_egress_ports_feature() && !exec(named).needs_egress_ports_feature());
    }

    /// A call from elsewhere names mail's own ports over TLS or an
    /// unprivileged one: never 0, 25, 80, 443 or another system port, never
    /// one port two ways, never more than eight.
    #[test]
    fn a_declared_port_is_a_mail_port_over_tls_or_an_unprivileged_one_held_one_way() {
        use EgressPortSecurity::{SmtpStarttls, Tls};
        for good in [465, 587, 993, 995, 1024, 2525, 8443, 65535] {
            assert_eq!(egress_port_check(good), Ok(()), "{good}");
        }
        for bad in [0, 1, 22, 25, 53, 80, 110, 143, 443, 445, 636, 1023] {
            let why = egress_port_check(bad).unwrap_err();
            assert!(why.contains(&bad.to_string()), "{why}");
            for security in [Tls, SmtpStarttls] {
                assert!(egress_ports_check(&[EgressPort { port: bad, security }]).is_err(), "{bad} {security:?}");
            }
        }
        let port = |port, security| EgressPort { port, security };
        assert_eq!(egress_ports_check(&[]), Ok(()));
        assert_eq!(egress_ports_check(&[port(993, Tls), port(587, SmtpStarttls), port(993, Tls)]), Ok(()));
        assert!(egress_ports_check(&[port(2525, Tls), port(2525, SmtpStarttls)]).unwrap_err().contains("one way"));
        let many: Vec<EgressPort> = (0..9).map(|n| port(2000 + n, Tls)).collect();
        assert_eq!(egress_ports_check(&many[..8]), Ok(()));
        assert!(egress_ports_check(&many).unwrap_err().contains("more than 8"));
    }

    /// `#54761` n2: Windows' AppContainer without the word that its setup is
    /// whole holds an offline run alone, whatever is said beside it (a
    /// Windows node from before this said all four with no setup made); the
    /// other systems' nodes read as they always have.
    #[test]
    fn an_appcontainer_without_its_setup_holds_offline_runs_alone() {
        use NotHeld::*;
        let held = |features: &[&str]| CallsHeld::said(|feature| features.contains(&feature));
        // Every call: network or not, one run or not.
        let all = |held: CallsHeld| [(false, true), (true, true), (false, false), (true, false)].map(|(network, once)| held.refuses(network, once));
        let (sandbox, egress, helpers) = (INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE);
        let (container, proxied) = (INTEGRATION_EGRESS_APPCONTAINER_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE);
        let offline_alone = [None, Some(NeedsSetup), Some(RunsOnce), Some(RunsOnce)];
        for said in [
            vec![container],
            vec![container, helpers],
            // From before this: over-said.
            vec![sandbox, egress, helpers, container],
            // Not whole: the word of the setup without what goes with it.
            vec![container, proxied],
            vec![container, proxied, sandbox],
            vec![container, proxied, egress],
            vec![proxied],
            vec![container, sandbox, egress, INTEGRATION_EGRESS_USER_NETNS_FEATURE],
        ] {
            let held = held(&said);
            assert_eq!(held, CallsHeld { sandbox: false, egress: false, container: true }, "{said:?}");
            assert_eq!(all(held), offline_alone, "{said:?}");
        }
        // Set up: every one-shot run, still no stream or server.
        let whole = held(&[sandbox, egress, helpers, container, proxied]);
        assert_eq!(whole, CallsHeld { sandbox: true, egress: true, container: true });
        assert_eq!(all(whole), [None, None, Some(RunsOnce), Some(RunsOnce)]);
        // macOS and Linux, with or without a tier said.
        for tier in [INTEGRATION_EGRESS_SEATBELT_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE, INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE, "unknown"] {
            assert_eq!(all(held(&[sandbox, egress, helpers, tier])), [None; 4], "{tier}");
            assert_eq!(all(held(&[sandbox, tier])), [Some(NoEgress); 4], "{tier}");
            assert_eq!(all(held(&[tier])), [Some(NoSandbox); 4], "{tier}");
        }
        assert_eq!(all(held(&[])), [Some(NoSandbox); 4]);
        // A hub from before this knows neither Windows word: offline alone,
        // it is sent nothing from elsewhere.
        let before: Vec<&str> = crate::wire::known_features().into_iter().filter(|feature| ![container, proxied].contains(feature)).collect();
        let kept = crate::version::intersect_features(&before, &[container, helpers]);
        assert_eq!(all(CallsHeld::said(|feature| kept.iter().any(|kept| kept == feature))), [Some(NoSandbox); 4]);
    }

    /// What an op asks of a node that holds one run to its end, offline or
    /// not ([`CallsHeld::refuses`]).
    #[test]
    fn an_op_says_whether_it_runs_once_and_reaches_the_network() {
        let offline = IntegrationRunSpec { proxied: true, ..IntegrationRunSpec::default() };
        let hosted = IntegrationRunSpec { allowed_hosts: vec!["api.example.com".into()], ..offline.clone() };
        let exec = |run: &IntegrationRunSpec| IntegrationOp::Exec { run: run.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        let probe = |run: &IntegrationRunSpec, mcp: Option<McpProbe>| IntegrationOp::Probe { run: run.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp, expect_json: BTreeMap::new() };
        let asks = |op: IntegrationOp| (op.runs_once(), op.reaches_network());
        assert_eq!(asks(exec(&offline)), (true, false));
        assert_eq!(asks(exec(&hosted)), (true, true));
        let signs_in = IntegrationRunSpec { aws_sso: Some(AwsSsoRun { start_url: "https://example.awsapps.com/start".into(), sso_region: "us-east-1".into(), account_id: "123456789012".into(), role_name: "ReadOnly".into(), registration_scopes: Vec::new() }), ..offline.clone() };
        assert_eq!(asks(exec(&signs_in)), (true, true), "the node renews its sign-in over the network, hosts named or not");
        assert_eq!(asks(probe(&offline, None)), (true, false));
        assert_eq!(asks(probe(&hosted, None)), (true, true));
        assert_eq!(asks(probe(&offline, Some(McpProbe { tool: None }))), (false, false), "a server");
        assert_eq!(asks(IntegrationOp::OwnerStepStart { session_id: "s".into(), run: hosted, step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false }), (false, true), "a live sign-in");
    }

    /// `itm_01M9WFBJET4S81Z8PMY4NYWDV1` §1: what the third runtime wave adds
    /// goes only to a node that says `integration_runtime_v3`, and nothing
    /// else asks for one.
    #[test]
    fn the_third_runtime_waves_parts_go_only_to_a_node_that_runs_them() {
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_RUNTIME_V3_FEATURE), "every node that runs them says so");
        let plain = IntegrationRunSpec { integration_id: "stripe-link".into(), profile: "work".into(), program: "link-cli".into(), ..IntegrationRunSpec::default() };
        let exec = |run: IntegrationRunSpec| IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        assert!(!exec(plain.clone()).needs_runtime_v3_feature());
        let filed = IntegrationRunSpec { profile_files: [("LINK_AUTH_FILE".to_owned(), "link-cli/session.json".to_owned())].into(), ..plain.clone() };
        assert!(exec(filed.clone()).needs_runtime_v3_feature() && !exec(filed.clone()).needs_profiles_v2_feature());
        let redacted = IntegrationRunSpec { output_redaction: Some(OutputRedactionRule { presets: vec![RedactionPreset::PaymentCard], patterns: Vec::new() }), ..plain.clone() };
        assert!(exec(redacted.clone()).needs_runtime_v3_feature());
        let empty = IntegrationRunSpec { output_redaction: Some(OutputRedactionRule::default()), ..plain.clone() };
        assert!(!exec(empty).needs_runtime_v3_feature(), "nothing to scrub needs nothing new");
        let pair = ExtensionPairSpec { run: redacted.clone(), ..ExtensionPairSpec::default() };
        assert!(IntegrationOp::ExtensionPairPoll { pair }.needs_runtime_v3_feature(), "every run a node is sent is scrubbed as its manifest says");
        let expect: BTreeMap<String, Value> = [("authenticated".to_owned(), json!(true))].into();
        let probe = IntegrationOp::Probe { run: plain.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: expect.clone() };
        assert!(probe.needs_runtime_v3_feature() && !probe.needs_profiles_v2_feature());
        let said = serde_json::to_value(&probe).unwrap();
        assert_eq!(said["expect_json"], json!({ "authenticated": true }));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), probe);
        let bare = IntegrationOp::Probe { run: plain.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: BTreeMap::new() };
        assert!(!bare.needs_runtime_v3_feature());
        let said = serde_json::to_value(&bare).unwrap();
        assert!(said.get("expect_json").is_none() && said["run"].get("profile_files").is_none() && said["run"].get("output_redaction").is_none(), "nothing new is said when there is none: {said}");
        let logout = IntegrationOp::OwnerStep { run: plain.clone(), step: OwnerStep::Logout, timeout_ms: 1, code: None };
        assert!(logout.needs_runtime_v3_feature());
        assert_eq!(serde_json::to_value(&logout).unwrap()["step"], "logout");
        assert_eq!(OwnerStep::Logout.key(), "logout_args");
        for step in [OwnerStep::Login, OwnerStep::Probe] {
            assert!(!IntegrationOp::OwnerStep { run: plain.clone(), step, timeout_ms: 1, code: None }.needs_runtime_v3_feature(), "{step:?}");
        }
        let wire = serde_json::to_value(&redacted).unwrap();
        assert_eq!(wire["output_redaction"], json!({ "presets": ["payment_card"] }));
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), redacted);
    }

    #[test]
    fn a_probes_json_check_is_plain_and_fails_closed() {
        let expect: BTreeMap<String, Value> = [("authenticated".to_owned(), json!(true))].into();
        assert!(expect_json_matches(r#"{"authenticated": true, "pending": false}"#, &expect).is_ok());
        assert!(expect_json_matches("\n  {\"authenticated\":true}\n", &expect).is_ok(), "the line ends are the output's");
        for (stdout, why) in [
            (r#"{"authenticated": false, "pending": true, "phrase": "apple-banana"}"#, "is true"),
            (r#"{"authenticated": "true"}"#, "is true"),
            (r#"{"authenticated": 1}"#, "is true"),
            (r#"{"authenticated": null}"#, "is true"),
            (r#"{"signed_in": true}"#, "says nothing of `authenticated`"),
            (r#"[{"authenticated": true}]"#, "says nothing of `authenticated`"),
            ("true", "neither an object nor a list"),
            ("\"authenticated\"", "neither an object nor a list"),
            ("Signed in as bob", "did not print one JSON value"),
            (r#"{"authenticated": true} trailing"#, "did not print one JSON value"),
            (r#"{"authenticated": true}{"authenticated": true}"#, "did not print one JSON value"),
            ("", "did not print one JSON value"),
        ] {
            let refused = expect_json_matches(stdout, &expect).unwrap_err();
            assert!(refused.contains(why), "{stdout:?}: {refused}");
            assert!(!refused.contains("apple-banana") && !refused.contains("Signed in as"), "what the test printed is never said back: {refused}");
        }
        // A flag that says no is told from one that says nothing: Cloudflare's
        // `tokenValid` is false for a token turned off, null when its API did
        // not answer.
        let valid: BTreeMap<String, Value> = [("authenticated".to_owned(), json!(true)), ("tokenValid".to_owned(), json!(true))].into();
        for (said, why) in [
            (r#"{"authenticated": true, "tokenValid": false}"#, "its test's JSON does not say `tokenValid` is true: it says false"),
            (r#"{"authenticated": true, "tokenValid": null}"#, "its test's JSON does not say `tokenValid` is true"),
            (r#"{"authenticated": true, "tokenValid": "false"}"#, "its test's JSON does not say `tokenValid` is true"),
            (r#"{"authenticated": true, "tokenValid": 0}"#, "its test's JSON does not say `tokenValid` is true"),
            (r#"{"authenticated": true}"#, "its test's JSON says nothing of `tokenValid`"),
        ] {
            assert_eq!(expect_json_matches(said, &valid).unwrap_err(), why, "{said}");
        }
        let nested: BTreeMap<String, Value> = [("data.auth.ok".to_owned(), json!(true)), ("data.user".to_owned(), json!("bob")), ("version".to_owned(), json!(2))].into();
        assert!(expect_json_matches(r#"{"data": {"auth": {"ok": true}, "user": "bob"}, "version": 2}"#, &nested).is_ok());
        assert!(expect_json_matches(r#"{"data": {"auth": {"ok": true}, "user": "bob"}, "version": 2.0}"#, &nested).is_err(), "a number is the number it says");
        assert!(expect_json_matches(r#"{"data": {"auth": true, "user": "bob"}, "version": 2}"#, &nested).unwrap_err().contains("data.auth.ok"));
        assert!(expect_json_matches(r#"{"data": "x", "version": 2}"#, &nested).is_err());
        // A list's item by its place: link-cli's `auth status --format json`
        // prints `[{"authenticated": ..., "credentials_path": ...}]`.
        let first: BTreeMap<String, Value> = [("0.authenticated".to_owned(), json!(true))].into();
        assert!(expect_json_matches("[\n  {\n    \"authenticated\": true,\n    \"credentials_path\": \"/p/link-cli/session.json\"\n  }\n]\n", &first).is_ok());
        for said in [r#"[{"authenticated": false}]"#, r#"[{"authenticated": false}, {"authenticated": true}]"#, "[]", r#"{"0": {"authenticated": false}}"#, r#"[[true]]"#] {
            assert!(expect_json_matches(said, &first).is_err(), "{said}");
        }
        assert!(expect_json_matches(r#"{"0": {"authenticated": true}}"#, &first).is_ok(), "a field named 0 is a field");
        let far: BTreeMap<String, Value> = [("18446744073709551616.a".to_owned(), json!(true))].into();
        assert!(expect_json_matches("[]", &far).is_err(), "a place past any list is none");
        let null: BTreeMap<String, Value> = [("error".to_owned(), Value::Null)].into();
        assert!(expect_json_matches(r#"{"error": null}"#, &null).is_ok());
        assert!(expect_json_matches(r#"{"error": false}"#, &null).is_err(), "false is not null");
        assert!(expect_json_matches(r#"{}"#, &null).is_err(), "missing is not null");
        assert!(expect_json_matches("anything", &BTreeMap::new()).is_ok(), "no check, nothing to read");

        assert!(expect_json_check(&nested).is_ok());
        let many: BTreeMap<String, Value> = (0..=EXPECT_JSON_MOST).map(|n| (format!("k{n}"), json!(true))).collect();
        assert!(expect_json_check(&many).unwrap_err().contains("at most"));
        let long = "a".repeat(EXPECT_JSON_PATH_MOST + 1);
        for path in ["", ".a", "a.", "a..b", "a b", "a/b", "a[0]", "é", long.as_str()] {
            assert!(expect_json_check(&[(path.to_owned(), json!(true))].into()).is_err(), "{path:?}");
            assert!(expect_json_matches("{}", &[(path.to_owned(), json!(true))].into()).is_err(), "{path:?} is refused on the node too");
        }
        let text = "x".repeat(EXPECT_JSON_STRING_MOST + 1);
        for value in [json!({ "a": 1 }), json!([true]), json!(text), json!("a\nb")] {
            assert!(expect_json_check(&[("a".to_owned(), value.clone())].into()).is_err(), "{value}");
        }
        for value in [json!(true), json!(false), json!(0), json!(-1.5), json!("ok"), Value::Null] {
            assert!(expect_json_check(&[("a_b-c.d".to_owned(), value.clone())].into()).is_ok(), "{value}");
        }
    }

    #[test]
    fn a_profiles_file_is_a_plain_path_of_its_own() {
        for ok in ["link-cli/session.json", "session.json", "a/b/c/d.json", "config/tool/auth.json"] {
            assert!(profile_file_check(ok).is_ok(), "{ok}");
        }
        for bad in ["", "secrets.json", "SECRETS.JSON", "a/secrets.json", "config", "home", "Tokens", "../x", "/etc/passwd", "a/../b", "a//b", "~/x", "a\\b", "a/.."] {
            assert!(profile_file_check(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_output_redaction_names_something_and_each_preset_once() {
        let cards = OutputRedactionRule { presets: vec![RedactionPreset::PaymentCard], patterns: Vec::new() };
        assert!(output_redaction_check(&cards).is_ok());
        assert_eq!(serde_json::to_value(RedactionPreset::PaymentCard).unwrap(), "payment_card");
        assert!(output_redaction_check(&OutputRedactionRule::default()).unwrap_err().contains("leave it out"));
        assert!(output_redaction_check(&OutputRedactionRule { presets: vec![RedactionPreset::PaymentCard; 2], patterns: Vec::new() }).unwrap_err().contains("twice"));
        assert!(output_redaction_check(&OutputRedactionRule { presets: Vec::new(), patterns: vec!["tok_[A-Za-z0-9]+".into(); REDACTION_PATTERNS_MOST + 1] }).is_err());
        assert!(output_redaction_check(&OutputRedactionRule { presets: Vec::new(), patterns: vec!["a".repeat(LINK_PATTERN_MOST + 1)] }).is_err());
        assert!(output_redaction_check(&OutputRedactionRule { presets: Vec::new(), patterns: vec![" ".into()] }).is_err());
        assert!(output_redaction_check(&OutputRedactionRule { presets: Vec::new(), patterns: vec!["tok_[A-Za-z0-9]+".into()] }).is_ok());
        assert!(serde_json::from_value::<RedactionPreset>(json!("ssn")).is_err(), "a preset a node does not know is never read as another");
    }

    #[test]
    fn card_numbers_and_codes_are_scrubbed_and_nothing_else_is() {
        let card = |text: &str| redact_payment_cards(text);
        // Stripe Link's `spend-request retrieve --include card`, bare JSON numbers too.
        let said = r#"{"id":"lsrq_1QxYz2AbC","amount":2500,"created":1797394034392,"card":{"brand":"visa","last4":"4242","exp_month":12,"exp_year":2028,"number":"4242424242424242","cvc":"123","cvc_check":"pass"},"payment_method":"csmrpd_9Zz8Yy","sha256":"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"}"#;
        let out = card(said);
        let read: Value = serde_json::from_str(&out).expect("still JSON");
        assert_eq!(read["card"]["number"], CARD_REDACTED);
        assert_eq!(read["card"]["cvc"], CARD_REDACTED);
        for (path, kept) in [("/id", json!("lsrq_1QxYz2AbC")), ("/amount", json!(2500)), ("/created", json!(1_797_394_034_392_u64)), ("/card/last4", json!("4242")), ("/card/exp_month", json!(12)), ("/card/exp_year", json!(2028)), ("/card/brand", json!("visa")), ("/card/cvc_check", json!("pass")), ("/payment_method", json!("csmrpd_9Zz8Yy")), ("/sha256", json!("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"))] {
            assert_eq!(read.pointer(path), Some(&kept), "{path} is kept: {out}");
        }
        let bare = card(r#"{"card": {"number": 4000056655665556, "cvc": 987, "exp_year": 2030}, "cvv": 1234}"#);
        let read: Value = serde_json::from_str(&bare).expect("bare numbers go as strings, so it still reads");
        assert_eq!((read["card"]["number"].as_str(), read["card"]["cvc"].as_str(), read["cvv"].as_str()), (Some(CARD_REDACTED), Some(CARD_REDACTED), Some(CARD_REDACTED)));
        assert_eq!(read["card"]["exp_year"], 2030);

        // Every key spelling, any case; the key kept, only the code gone.
        for (text, gone) in [
            ("cvc: 123\n", "123"),
            ("CVV=4567", "4567"),
            ("'cvv2': '321'", "321"),
            ("\"cid\":\"1234\"", "1234"),
            ("security_code = 555", "555"),
            ("\"securityCode\": \"777\"", "777"),
            ("card_code=246", "246"),
            ("\"cardCode\":\"135\"", "135"),
            ("\"cardNumber\": \"4242 4242 4242 4241\"", "4242 4242 4242 4241"),
            ("card_number=4242-4242-4242-4241", "4242-4242-4242-4241"),
            ("PAN: 424242424241", "424242424241"),
        ] {
            let out = card(text);
            assert!(!out.contains(gone) && out.contains(CARD_REDACTED), "{text:?} -> {out:?}");
        }
        assert_eq!(card("security_code = 555"), "security_code = [redacted]");
        assert_eq!(card("\"cvc\": \"123\""), "\"cvc\": \"[redacted]\"");

        // Anywhere: Luhn-valid numbers alone or grouped.
        for number in ["4242424242424242", "4000 0566 5566 5556", "5555-5555-5555-4444", "378282246310005", "3782 822463 10005", "6011111111111117", "4111111111111111110"] {
            let text = format!("pay with {number} now");
            assert_eq!(card(&text), "pay with [redacted] now", "{number}");
            assert_eq!(card(number), CARD_REDACTED, "{number} alone");
        }
        assert_eq!(card("x 4242424242424242\n"), "x [redacted]\n");
        assert_eq!(card("[4242424242424242, 7]"), "[\"[redacted]\", 7]");

        // Never: a time in milliseconds, short or non-Luhn numbers, digits in a word.
        for kept in [
            "created 1797394034392",
            "1797394034392",
            "1797394034391",
            "amount 2500 usd",
            "last4 4242, exp 12/2028",
            "4242424242424241",
            "order 123456789012",
            "lsrq_4242424242424242",
            "tok4242424242424242",
            "4242424242424242abc",
            "id-4242424242424242x",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "12345678-1234-5678-1234-567812345678",
            "\"cvc_check\": \"pass\"",
            "\"number_of_cards\": 3",
            "\"phone_number\": \"14155550123\"",
            "cvc: 12",
            "cvc: 12345",
            "café 4242",
        ] {
            assert_eq!(card(kept), kept, "{kept:?} is kept");
        }

        // A value glued to an escape or an ANSI sequence, and windows that
        // overlap (Review 1 P2-2); link-cli's other formats (P2-1).
        for (text, gone) in [
            (r#"{"text":"Card:\n4242424242424242"}"#, "4242424242424242"),
            ("\x1b[1m4242424242424242\x1b[0m", "4242424242424242"),
            ("CVC: \x1b[1m123\x1b[0m", "123"),
            (r#"{"log":"ok\ncvc: 123"}"#, "123"),
            (r#"{"log":"ok\tpan: 4000 0566 5566 5556"}"#, "5556"),
            (r#"{"log":"ok\u00a04242424242424242"}"#, "4242424242424242"),
            ("1797394034393 4000 0566 5566 5556", "0566"),
            ("1797394034393 4000 0566 5566 5556", "5556"),
            (r#"{"output":"{\"card\":{\"cvc\": \"123\"}}"}"#, "123"),
            ("| cvc | 123 |", "123"),
            ("## card.cvc\n\n123\n", "123"),
            ("card:\n  cvc: '321'\n", "321"),
        ] {
            let out = card(text);
            assert!(!out.contains(gone) && out.contains(CARD_REDACTED), "{text:?} -> {out:?}");
        }
        // JSON stays JSON: a match inside a string is never quoted again.
        for text in [r#"{"note":"card: 4242424242424242, thanks"}"#, r#"{"number": 4242424242424242}"#, r#"{"text":"Card:\n4242424242424242"}"#, r#"{"output":"{\"card\":{\"cvc\": \"123\"}}"}"#] {
            let out = card(text);
            assert!(serde_json::from_str::<Value>(&out).is_ok(), "{text} -> {out}");
        }
        assert_eq!(card(r#"{"note":"card: 4242424242424242, thanks"}"#), r#"{"note":"card: [redacted], thanks"}"#);
        assert_eq!(card(r#"{"number": 4242424242424242}"#), r#"{"number": "[redacted]"}"#);
        // Still no word between a key and its value: a key in prose is none.
        for kept in ["the cvc field is 3 digits: see 123", "cvc 123", "number one 123456789012", r#"{"s":"\\n4242424242424241"}"#] {
            assert_eq!(card(kept), kept, "{kept:?} is kept");
        }
    }

    #[test]
    fn a_card_cut_at_an_edge_never_comes_back_in_part() {
        let presets = [RedactionPreset::PaymentCard];
        // Cut at the back mid-number, mid-code, and with no place to cut.
        for text in [r#"{"ok": true, "card": {"number": "42424242"#, r#"{"ok": true, "cvc": "1"#, "ok then the card 4242 4242 42"] {
            let out = redact_output(text, &presets, false, true);
            assert!(!out.contains("4242") && !out.contains("\"1"), "{text:?} -> {out:?}");
        }
        assert_eq!(redact_output(r#"{"ok": true, "card": {"number": "42424242"#, &presets, false, true), r#"{"ok": true, "card": {"#);
        // Cut at the front: the end of a number, then a code whose key is whole.
        let out = redact_output("4242424242\", \"cvc\": \"123\"}\nnext line", &presets, true, false);
        assert!(!out.contains("4242") && !out.contains("123") && out.contains("next line"), "{out:?}");
        // A long stretch with no place to cut: the edge's bytes go, and digits left at it too.
        let long = format!("{} 4242 4242", "x".repeat(REDACTION_EDGE + 10));
        let out = redact_output(&long, &presets, false, true);
        assert!(!out.contains('4') && out.len() <= long.len() - REDACTION_EDGE, "{out:?}");
        let digits_at_floor = format!("{}{}{}", "y".repeat(20), " 4242 4242 4242", "z".repeat(REDACTION_EDGE - 5));
        let out = redact_output(&digits_at_floor, &presets, false, true);
        assert!(!out.contains("4242"), "{out:?}");
        assert!(out.ends_with(CARD_REDACTED), "what the cut left of the number goes: {out:?}");
        // Not cut: nothing trimmed.
        assert_eq!(redact_output("all 4000056655665556 of it", &presets, false, false), "all [redacted] of it");
        assert_eq!(redact_output("plain text", &[], false, false), "plain text");
        // Multi-byte text at an edge is cut on a character's boundary.
        let wide = format!("{}é", "é".repeat(REDACTION_EDGE));
        assert!(std::str::from_utf8(redact_output(&wide, &presets, true, true).as_bytes()).is_ok());
    }

    /// #20157 m4b: `npm_package` is on the wire only when named; an older
    /// hub's step (none) and a newer hub's extra fields read cleanly.
    #[test]
    fn an_install_steps_npm_package_is_on_the_wire_only_when_named() {
        let words = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let scoped = InstallStep::Command {
            argv: words(&["npm", "install", "--prefix", "/{install_dir}", "@scope/pkg@1.2.3"]),
            env: BTreeMap::new(),
            expected_version: "1.2.3".into(),
            uv_package: None,
            npm_package: Some("@scope/pkg".into()),
            bin_dir: Some("node_modules/.bin".into()),
            files: BTreeMap::new(),
        };
        let text = serde_json::to_string(&scoped).unwrap();
        assert!(text.contains(r#""npm_package":"@scope/pkg""#), "{text}");
        assert_eq!(serde_json::from_str::<InstallStep>(&text).unwrap(), scoped);

        let InstallStep::Command { argv, env, expected_version, uv_package, bin_dir, files, .. } = scoped.clone() else { unreachable!() };
        let unnamed = InstallStep::Command { argv, env, expected_version, uv_package, npm_package: None, bin_dir, files };
        let text = serde_json::to_string(&unnamed).unwrap();
        assert!(!text.contains("npm_package"), "{text}");
        assert_eq!(serde_json::from_str::<InstallStep>(&text).unwrap(), unnamed);

        // An older hub's step, without the field.
        let legacy = json!({"kind": "command", "argv": ["npm", "install", "--prefix", "/{install_dir}", "@scope/pkg@1.2.3"], "expected_version": "1.2.3", "bin_dir": "node_modules/.bin"});
        assert_eq!(serde_json::from_value::<InstallStep>(legacy).unwrap(), unnamed);

        // A newer hub's field this node does not know is ignored.
        let newer = json!({"kind": "command", "argv": ["npm", "install", "--prefix", "/{install_dir}", "@scope/pkg@1.2.3"], "expected_version": "1.2.3", "npm_package": "@scope/pkg", "bin_dir": "node_modules/.bin", "some_future_field": {"x": 1}});
        assert_eq!(serde_json::from_value::<InstallStep>(newer).unwrap(), scoped);

        // A whole order round-trips with it.
        let order = InstallOrder { integration_id: "x".into(), plugin_id: "dev.pill.x".into(), program: Some("pkg".into()), version: Some("1.2.3".into()), step: scoped, os_support: Vec::new() };
        assert_eq!(serde_json::from_str::<InstallOrder>(&serde_json::to_string(&order).unwrap()).unwrap(), order);
    }

    /// Wave 2A (`itm_01MAC1DZZB3KSWEBMTTCGTRXJH`): a manifest's systems
    /// travel with its install order (none from an older hub: any), a
    /// machine's own words for its system are read for sure or not at all,
    /// and a refusal says in plain words where it runs.
    #[test]
    fn an_install_order_carries_its_systems_and_a_refusal_says_where_it_runs() {
        let order = InstallOrder { integration_id: "apple-notes".into(), plugin_id: "dev.pill.apple-notes".into(), os_support: vec!["macos".into()], ..InstallOrder::default() };
        let wire = serde_json::to_value(&order).unwrap();
        assert_eq!(wire["os_support"], json!(["macos"]));
        assert_eq!(serde_json::from_value::<InstallOrder>(wire).unwrap(), order);
        let older = json!({"integration_id": "x", "plugin_id": "dev.pill.x", "step": {"kind": "remote"}});
        assert!(serde_json::from_value::<InstallOrder>(older).unwrap().os_support.is_empty());
        assert!(!serde_json::to_string(&InstallOrder::default()).unwrap().contains("os_support"));

        let kinds = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(os_support_refusal(&kinds(&["macos"]), "linux").as_deref(), Some("Runs on Macs only"));
        assert_eq!(os_support_refusal(&kinds(&["linux"]), "macos").as_deref(), Some("Runs on Linux only"));
        assert_eq!(os_support_refusal(&kinds(&["macos", "linux"]), "windows").as_deref(), Some("Runs on Macs and Linux only"));
        assert_eq!(os_support_refusal(&kinds(&["macos"]), "macos"), None);
        assert_eq!(os_support_refusal(&kinds(&["macos", "linux", "windows"]), "linux"), None);
        assert_eq!(os_support_refusal(&[], "linux"), None, "none named, as from an older hub: any");

        for (said, kind) in [("macOS 27", Some("macos")), ("macOS", Some("macos")), ("Darwin", Some("macos")), ("Ubuntu 24.04", Some("linux")), ("Debian 12", Some("linux")), ("Fedora 41", Some("linux")), ("linux", Some("linux")), ("Arch Linux", Some("linux")), ("Windows 11", Some("windows")), ("", None), ("  ", None), ("A machine", None), ("Machintosh-ish", None), ("Mac OS X 10.15", Some("macos")), ("OS X", Some("macos")), ("Photos x", None), ("chaos xyz", None)] {
            assert_eq!(os_kind_of(said), kind, "{said:?}");
        }
        assert_eq!(release_systems(["darwin_arm64", "darwin_x86_64"]), vec!["macos".to_owned()]);
        assert_eq!(release_systems(["linux_x86_64", "darwin_arm64", "linux_arm64"]), vec!["linux".to_owned(), "macos".to_owned()]);
        assert!(current_os().is_some());
    }

    /// `itm_01M9VEWMWDR2VVCFWJ937P7CWW` §2.3: an install step's `files` are
    /// on the wire only when there are some, and round-trip as given; an
    /// older hub's step without them reads as none.
    #[test]
    fn an_install_steps_files_are_on_the_wire_only_when_given() {
        let words = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let bare = InstallStep::Command {
            argv: words(&["uv", "tool", "install", "--no-cache", "--no-build", "tool==0.1.0"]),
            env: BTreeMap::new(),
            expected_version: "0.1.0".into(),
            uv_package: Some("tool".into()),
            npm_package: None,
            bin_dir: Some("bin".into()),
            files: BTreeMap::new(),
        };
        let text = serde_json::to_string(&bare).unwrap();
        assert!(!text.contains("files"), "{text}");
        assert_eq!(serde_json::from_str::<InstallStep>(&text).unwrap(), bare);

        let InstallStep::Command { env, expected_version, uv_package, npm_package, bin_dir, .. } = bare.clone() else { unreachable!() };
        let bounded = InstallStep::Command {
            argv: words(&["uv", "tool", "install", "--no-cache", "--no-build", "--constraints", "/{install_dir}/constraints.txt", "tool==0.1.0"]),
            env,
            expected_version,
            uv_package,
            npm_package,
            bin_dir,
            files: [("constraints.txt".to_owned(), "mcp>=1.30,<2\ncryptography>=50\n".to_owned())].into(),
        };
        let wire = serde_json::to_value(&bounded).unwrap();
        assert_eq!(wire["files"], json!({"constraints.txt": "mcp>=1.30,<2\ncryptography>=50\n"}));
        assert_eq!(serde_json::from_value::<InstallStep>(wire).unwrap(), bounded);

        // An older hub's step, without the field: none.
        let legacy = json!({"kind": "command", "argv": ["uv", "tool", "install", "--no-cache", "--no-build", "tool==0.1.0"], "expected_version": "0.1.0", "uv_package": "tool", "bin_dir": "bin"});
        assert_eq!(serde_json::from_value::<InstallStep>(legacy).unwrap(), bare);

        // A whole order, its folder keyed by the constraints, round-trips.
        let order = InstallOrder { integration_id: "tool".into(), plugin_id: "dev.pill.tool".into(), program: Some("tool".into()), version: Some("0.1.0+c-447a28074182".into()), step: bounded, os_support: Vec::new() };
        let text = serde_json::to_string(&IntegrationOp::Install { install: order.clone() }).unwrap();
        assert_eq!(serde_json::from_str::<IntegrationOp>(&text).unwrap(), IntegrationOp::Install { install: order });
    }

    fn contabo() -> SecretConfigFileSpec {
        SecretConfigFileSpec {
            flag: "--config".into(),
            format: SecretConfigFormat::Yaml,
            entries: [
                ("oauth2-clientid".to_owned(), SecretConfigValue::Literal("INT-1234567".into())),
                ("oauth2-client-secret".to_owned(), SecretConfigValue::SecretEnv("CNTB_OAUTH2_CLIENT_SECRET".into())),
                ("oauth2-user".to_owned(), SecretConfigValue::Literal("ops@example.com".into())),
                ("oauth2-password".to_owned(), SecretConfigValue::SecretEnv("CNTB_OAUTH2_PASSWORD".into())),
            ]
            .into(),
        }
    }

    /// `itm_01MA17E4M7D0DXKKTVH85CTSAS`: a run whose `HOME` is the profile's
    /// own goes only to a node that says `integration_isolate_home`, an
    /// agent's call, a probe and an owner's step alike, by no other
    /// feature; left out of the wire when off, and off when left out.
    #[test]
    fn an_integration_exec_isolate_home_run_needs_its_own_feature() {
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_ISOLATE_HOME_FEATURE) && crate::wire::known_features().contains(&INTEGRATION_ISOLATE_HOME_FEATURE));
        let plain = IntegrationRunSpec { integration_id: "contabo".into(), profile: "default".into(), program: "cntb".into(), ..IntegrationRunSpec::default() };
        let homed = IntegrationRunSpec { isolate_home: true, ..plain.clone() };
        assert!(!plain.needs_isolate_home_feature() && homed.needs_isolate_home_feature());
        assert!(!homed.needs_secret_config_file_feature() && !homed.needs_runtime_v3_feature() && !homed.needs_profiles_v2_feature(), "its own feature, never another's");
        assert!(!IntegrationRunSpec { secret_config_file: Some(contabo()), ..plain.clone() }.needs_isolate_home_feature());
        let ops = |run: &IntegrationRunSpec| {
            [
                IntegrationOp::Exec { run: run.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() },
                IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None },
                IntegrationOp::OwnerStepStart { session_id: "ostep_01".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false },
                IntegrationOp::Probe { run: run.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: BTreeMap::new() },
            ]
        };
        assert!(ops(&homed).iter().all(IntegrationOp::needs_isolate_home_feature));
        assert!(!ops(&plain).iter().any(IntegrationOp::needs_isolate_home_feature));
        assert!(!IntegrationOp::OwnerStepCancel { session_id: "ostep_01".into() }.needs_isolate_home_feature(), "an order with no run needs nothing");
        let wire = serde_json::to_value(&homed).unwrap();
        assert_eq!(wire["isolate_home"], json!(true));
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), homed);
        let wire = serde_json::to_value(&plain).unwrap();
        assert!(wire.get("isolate_home").is_none(), "left out when off");
        assert!(!serde_json::from_value::<IntegrationRunSpec>(wire).unwrap().isolate_home, "off when an older hub leaves it out");
    }

    /// Wave AMN-1b: a run with a secret config file goes only to a node
    /// that says `integration_secret_config_file`, an agent's call, a probe
    /// and an owner's step alike; `runtime_v3` alone never carries it, and
    /// it reads and writes as snake_case with nothing secret in it.
    #[test]
    fn a_secret_config_file_needs_its_own_feature_and_carries_no_secret() {
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_SECRET_CONFIG_FILE_FEATURE));
        let plain = IntegrationRunSpec { integration_id: "contabo".into(), profile: "default".into(), program: "cntb".into(), secret_envs: v(&["CNTB_OAUTH2_CLIENT_SECRET", "CNTB_OAUTH2_PASSWORD"]), ..IntegrationRunSpec::default() };
        let filed = IntegrationRunSpec { secret_config_file: Some(contabo()), ..plain.clone() };
        assert!(!plain.needs_secret_config_file_feature() && filed.needs_secret_config_file_feature());
        assert!(!filed.needs_runtime_v3_feature() && !filed.needs_profiles_v2_feature(), "its own feature, never another's");
        for op in [
            IntegrationOp::Exec { run: filed.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() },
            IntegrationOp::OwnerStep { run: filed.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None },
            IntegrationOp::Probe { run: filed.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: BTreeMap::new() },
        ] {
            assert!(op.needs_secret_config_file_feature(), "{op:?}");
        }
        assert!(!IntegrationOp::Exec { run: plain.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }.needs_secret_config_file_feature());
        let wire = serde_json::to_value(&filed).unwrap();
        assert_eq!(wire["secret_config_file"], json!({ "flag": "--config", "format": "yaml", "entries": { "oauth2-client-secret": { "secret_env": "CNTB_OAUTH2_CLIENT_SECRET" }, "oauth2-clientid": { "literal": "INT-1234567" }, "oauth2-password": { "secret_env": "CNTB_OAUTH2_PASSWORD" }, "oauth2-user": { "literal": "ops@example.com" } } }));
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), filed);
        assert!(serde_json::to_value(&plain).unwrap().get("secret_config_file").is_none(), "left out when there is none");
        let bare: SecretConfigFileSpec = serde_json::from_value(json!({ "flag": "--config", "entries": {} })).unwrap();
        assert_eq!(bare.format, SecretConfigFormat::Yaml, "yaml when left out");
        assert_eq!([SecretConfigFormat::Yaml, SecretConfigFormat::Json, SecretConfigFormat::Toml].map(SecretConfigFormat::extension), ["yaml", "json", "toml"]);
        assert_eq!(filed.secret_config_file.as_ref().unwrap().file_name(), "config.yaml");
        assert_eq!(contabo().flag_words("/r/config.yaml"), v(&["--config", "/r/config.yaml"]));
        assert_eq!(SecretConfigFileSpec { flag: "--config=".into(), ..contabo() }.flag_words("/r/config.yaml"), v(&["--config=/r/config.yaml"]));
        assert_eq!(contabo().secret_envs().collect::<Vec<_>>(), vec!["CNTB_OAUTH2_CLIENT_SECRET", "CNTB_OAUTH2_PASSWORD"]);
    }

    #[test]
    fn a_secret_config_files_keys_flag_and_shape_are_held() {
        for good in ["oauth2-clientid", "oauth2-client-secret", "a", "A_1", "9lives", &"k".repeat(SECRET_CONFIG_KEY_MOST)] {
            assert!(secret_config_key_check(good).is_ok(), "{good:?}");
        }
        for bad in ["", "-a", "_a", "a.b", "a/b", "a\\b", "..", "a b", "a\"b", "a'b", "a:b", "a=b", "a\nb", "a\0b", "ä", &"k".repeat(SECRET_CONFIG_KEY_MOST + 1)] {
            assert!(secret_config_key_check(bad).is_err(), "{bad:?}");
        }
        assert_eq!(secret_config_flag_token("--config").unwrap(), "--config");
        assert_eq!(secret_config_flag_token("--config=").unwrap(), "--config");
        assert_eq!(secret_config_flag_token("--config-file").unwrap(), "--config-file");
        assert_eq!(secret_config_flag_token("-c").unwrap(), "-c");
        for bad in ["", "--", "-", "config", "---config", "--config==", "--con fig", "-cc", "--config/x", "--config=x", "-=", "--\u{7}x", " --config", "--config\n"] {
            assert!(secret_config_flag_token(bad).is_err(), "{bad:?}");
        }
        let envs = v(&["CNTB_OAUTH2_CLIENT_SECRET", "CNTB_OAUTH2_PASSWORD"]);
        assert!(secret_config_spec_check(&contabo(), &envs, &[]).is_ok());
        let with = |change: &dyn Fn(&mut SecretConfigFileSpec)| {
            let mut spec = contabo();
            change(&mut spec);
            secret_config_spec_check(&spec, &envs, &[]).unwrap_err()
        };
        assert!(with(&|s| s.flag = "config".into()).contains("not a config file flag"));
        assert!(with(&|s| s.entries.clear()).contains("1 to 32"));
        assert!(with(&|s| s.entries.extend((0..32).map(|i| (format!("k{i}"), SecretConfigValue::Literal("x".into()))))).contains("1 to 32"));
        assert!(with(&|s| { s.entries.insert("a.b".into(), SecretConfigValue::Literal("x".into())); }).contains("not a config file key"));
        assert!(with(&|s| { s.entries.insert("OAUTH2-USER".into(), SecretConfigValue::Literal("x".into())); }).contains("given twice"));
        assert!(with(&|s| s.entries.retain(|_, value| matches!(value, SecretConfigValue::Literal(_)))).contains("names no secret"));
        assert!(with(&|s| { s.entries.insert("x".into(), SecretConfigValue::SecretEnv("OTHER".into())); }).contains("none of this profile's secrets"));
        assert!(with(&|s| { s.entries.insert("x".into(), SecretConfigValue::SecretEnv("ld_preload".into())); }).contains("not a secret's variable"));
        assert!(with(&|s| { s.entries.insert("x".into(), SecretConfigValue::SecretEnv("LD_PRELOAD".into())); }).contains("not a secret's variable"));
        for bad in ["a\nb", "a\rb", "a\0b", "a\u{85}b", "a\u{2028}b", "a\u{1b}[31m"] {
            assert!(with(&|s| { s.entries.insert("note".into(), SecretConfigValue::Literal(bad.into())); }).contains("not one line"), "{bad:?}");
        }
        let filed = secret_config_spec_check(&contabo(), &envs, &v(&["CNTB_OAUTH2_PASSWORD"])).unwrap_err();
        assert!(filed.contains("kept as a file"), "{filed}");
    }

    /// A refused subcommand hints at moving flags after it only when the
    /// caller's words start with one (empty words and a lone `-` skipped,
    /// as the matcher skips them).
    #[test]
    fn a_blocked_subcommand_hints_at_a_leading_flag() {
        for caller in [&["--live", "listen"][..], &["-v", "listen"], &["--format=json", "rides", "status"], &["--", "listen"], &["", "-", "--live", "listen"]] {
            assert!(starts_with_flag(&v(caller)), "{caller:?}");
        }
        for caller in [&["listen"][..], &["listen", "--live"], &["-", "listen"], &["", "listen"], &[]] {
            assert!(!starts_with_flag(&v(caller)), "{caller:?}");
        }
        let prefix = v(&["spend-request", "create"]);
        assert_eq!(blocked_subcommand_reason(&prefix, "Stripe", false), "`spend-request create` is blocked for Stripe");
        assert_eq!(
            blocked_subcommand_reason(&prefix, "this integration", true),
            "`spend-request create` is blocked for this integration (a flag ahead of the subcommand may hide it: put flags after the subcommand)"
        );
        // As the shared matcher refuses it: a leading flag's refusal hints.
        let blocked = vec![v(&["listen"])];
        for (caller, hint) in [(&["--live", "listen"][..], true), (&["listen", "--live"], false)] {
            let caller = v(caller);
            let refused = blocked_prefix(&blocked, &[], &[], &caller).expect("refused");
            assert_eq!(blocked_subcommand_reason(refused, "Stripe", starts_with_flag(&caller)).contains("put flags after the subcommand"), hint, "{caller:?}");
        }
    }

    /// The flag a run's config file follows is never the caller's to pass,
    /// however it is spelt, wherever it is, whatever the manifest says.
    #[test]
    fn a_caller_never_passes_a_secret_config_files_flag() {
        let spec = contabo();
        let refused = |caller: &[&str]| secret_config_flag_override(&spec, &[], &[], &v(caller)).is_some();
        for caller in [&["--config", "x"][..], &["--config=x"], &["--CONFIG=x"], &["--Config", "x"], &["get", "instances", "--config", "/tmp/x"], &["--", "--config", "x"], &["get", "--", "--config=x"]] {
            assert!(refused(caller), "{caller:?}");
        }
        for caller in [&["get", "instances"][..], &["--config-dir", "x"], &["--configx"], &["config"], &["-c", "x"], &["--", "config"]] {
            assert!(!refused(caller), "{caller:?}");
        }
        // The profile's own words and the manifest's are never the caller's.
        assert!(secret_config_flag_override(&spec, &v(&["--config", "/p"]), &v(&["--config=/m"]), &v(&["get"])).is_none());
        let rule = secret_config_flag_override(&spec, &[], &[], &v(&["--config=x"])).unwrap();
        assert_eq!(blocked_flag_reason(&rule, "Contabo"), "the flag `--config` is blocked for Contabo");
        let short = SecretConfigFileSpec { flag: "-c".into(), ..contabo() };
        for caller in [&["-c", "x"][..], &["-xc"], &["-cx"], &["-c=x"], &["--", "-c"]] {
            assert!(secret_config_flag_override(&short, &[], &[], &v(caller)).is_some(), "{caller:?}");
        }
        assert!(secret_config_flag_override(&short, &[], &[], &v(&["-C", "--config"])).is_none(), "a short flag's case is its own");
        assert!(secret_config_flag_override(&SecretConfigFileSpec { flag: "--config=".into(), ..contabo() }, &[], &[], &v(&["--config", "x"])).is_some());
    }

    /// Tricky values each format must write so a reader reads them back as
    /// they are: quotes, backslashes, every control character, YAML's
    /// booleans and nulls and numbers, the line separators, non-characters,
    /// a byte-order mark and a character past the BMP.
    fn tricky() -> BTreeMap<String, String> {
        let controls: String = (0u32..0x20).chain(0x7f..0xa0).filter_map(char::from_u32).filter(|c| *c != '\0').collect();
        [
            ("plain", "cs_live_abcdef123456".to_owned()),
            ("quoted", "pw\"with\\quote and 'single'".to_owned()),
            ("controls", controls),
            ("newlines", "a\nb\r\nc\td\u{8}e\u{c}f".to_owned()),
            ("yaml-bool", "on".to_owned()),
            ("yaml-no", "NO".to_owned()),
            ("yaml-null", "~".to_owned()),
            ("yaml-null-word", "null".to_owned()),
            ("yaml-number", "0x1F".to_owned()),
            ("yaml-octal", "0755".to_owned()),
            ("yaml-float", "1e3".to_owned()),
            ("yaml-syntax", "- [a, b]: {c: d} # e & *f !g |h >i %j @k `l".to_owned()),
            ("separators", "a\u{85}b\u{2028}c\u{2029}d".to_owned()),
            ("odd", "\u{feff}bom \u{fffe}\u{ffff} 😀 ünïcödé".to_owned()),
            ("empty", String::new()),
            ("spaces", "  lead and trail  ".to_owned()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
    }

    #[test]
    fn a_secret_config_file_is_written_as_each_format_reads_it() {
        let values: BTreeMap<String, String> = [("oauth2-user", "ops@example.com"), ("oauth2-password", "pw\"x\\y\nz")].into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        assert_eq!(render_secret_config(SecretConfigFormat::Yaml, &values).unwrap(), "\"oauth2-password\": \"pw\\\"x\\\\y\\nz\"\n\"oauth2-user\": \"ops@example.com\"\n");
        assert_eq!(render_secret_config(SecretConfigFormat::Toml, &values).unwrap(), "oauth2-password = \"pw\\\"x\\\\y\\nz\"\noauth2-user = \"ops@example.com\"\n");
        assert_eq!(render_secret_config(SecretConfigFormat::Json, &values).unwrap(), "{\n  \"oauth2-password\": \"pw\\\"x\\\\y\\nz\",\n  \"oauth2-user\": \"ops@example.com\"\n}\n");
        let none = BTreeMap::new();
        assert_eq!(render_secret_config(SecretConfigFormat::Yaml, &none).unwrap(), "{}\n");
        assert_eq!(render_secret_config(SecretConfigFormat::Json, &none).unwrap(), "{}\n");
        assert_eq!(render_secret_config(SecretConfigFormat::Toml, &none).unwrap(), "");
        // Never a NUL, a key that is not flat, or a file past its cap; and
        // never a value echoed in why.
        let nul: BTreeMap<String, String> = [("k".to_owned(), "sec\0ret-value".to_owned())].into();
        let why = render_secret_config(SecretConfigFormat::Yaml, &nul).unwrap_err();
        assert!(why.contains("NUL") && !why.contains("ret-value"), "{why}");
        let dotted: BTreeMap<String, String> = [("a.b".to_owned(), "x".to_owned())].into();
        assert!(render_secret_config(SecretConfigFormat::Toml, &dotted).is_err());
        let big: BTreeMap<String, String> = [("k".to_owned(), "x".repeat(SECRET_CONFIG_FILE_BYTES_MOST))].into();
        for format in [SecretConfigFormat::Yaml, SecretConfigFormat::Json, SecretConfigFormat::Toml] {
            assert!(render_secret_config(format, &big).unwrap_err().contains("at most"), "{format:?}");
        }
        // Every value read back as it is: JSON by serde_json here, YAML and
        // TOML by their own readers in the node's tests and the gate's
        // Python check (`PILL_SECRET_CONFIG_SAMPLES`).
        let tricky = tricky();
        let json: BTreeMap<String, String> = serde_json::from_str(&render_secret_config(SecretConfigFormat::Json, &tricky).unwrap()).unwrap();
        assert_eq!(json, tricky);
        let yaml = render_secret_config(SecretConfigFormat::Yaml, &tricky).unwrap();
        let toml = render_secret_config(SecretConfigFormat::Toml, &tricky).unwrap();
        for text in [&yaml, &toml] {
            assert!(!text.chars().any(|c| (c.is_control() && c != '\n') || matches!(c, '\u{2028}' | '\u{2029}' | '\u{85}')), "every control character escaped: {text:?}");
            assert_eq!(text.lines().count(), tricky.len(), "one line each");
        }
        assert!(yaml.contains("\"yaml-bool\": \"on\"\n") && yaml.contains("\"yaml-null\": \"~\"\n") && yaml.contains("\\u2028") && yaml.contains("\\u0085") && yaml.contains("\\uFEFF"), "{yaml}");
        assert!(toml.contains("yaml-bool = \"on\"\n") && toml.contains("\\u007F") && toml.contains("\\u2028"), "{toml}");
        // As each format writes a value, scrubbed as the value is.
        assert_eq!(secret_config_escaped(SecretConfigFormat::Yaml, "a\"b\nc"), "a\\\"b\\nc");
        assert_eq!(secret_config_escaped(SecretConfigFormat::Json, "a\"b\nc"), "a\\\"b\\nc");
        assert_eq!(secret_config_escaped(SecretConfigFormat::Toml, "plain-value"), "plain-value");
        for format in [SecretConfigFormat::Yaml, SecretConfigFormat::Json, SecretConfigFormat::Toml] {
            let text = render_secret_config(format, &tricky).unwrap();
            for value in tricky.values().filter(|value| !value.is_empty()) {
                assert!(text.contains(&secret_config_escaped(format, value)), "{format:?} {value:?}");
            }
        }
        // For the gate's own check with Python's YAML, TOML and JSON readers.
        if let Some(out) = std::env::var_os("PILL_SECRET_CONFIG_SAMPLES") {
            let out = std::path::PathBuf::from(out);
            std::fs::create_dir_all(&out).unwrap();
            std::fs::write(out.join("expected.json"), serde_json::to_string(&tricky).unwrap()).unwrap();
            for format in [SecretConfigFormat::Yaml, SecretConfigFormat::Json, SecretConfigFormat::Toml] {
                std::fs::write(out.join(format!("config.{}", format.extension())), render_secret_config(format, &tricky).unwrap()).unwrap();
            }
            // Contabo's own four keys, with values its viper must read back
            // byte for byte (the gate runs `cntb` itself on this file).
            let cntb: BTreeMap<String, String> = [
                ("oauth2-clientid", "0x1F"),
                ("oauth2-client-secret", "on"),
                ("oauth2-user", "ops+pill@example.com"),
                ("oauth2-password", "pw\"with\\quote: #not-a-comment\n\ttab 'single' ~ null \u{2028} ünï 😀"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
            std::fs::write(out.join("cntb.expected.json"), serde_json::to_string(&cntb).unwrap()).unwrap();
            std::fs::write(out.join("cntb.yaml"), render_secret_config(SecretConfigFormat::Yaml, &cntb).unwrap()).unwrap();
        }
    }

    /// AppDrop Slice 1: the token never prints, travels as plain text on
    /// the wire for the driver's stdin, and the ops round-trip; an older
    /// node reads them as an op it does not know.
    #[test]
    fn appdrop_ops_round_trip_and_never_print_their_token() {
        let token = AppDropUploadToken::new("upl_abc.DEF-123").unwrap();
        assert_eq!(format!("{token:?}"), "AppDropUploadToken([REDACTED])");
        assert_eq!(format!("{token}"), "[REDACTED]");
        let op = IntegrationOp::AppDropUpload { path: "/w/App.ipa".into(), within: vec!["/w".into()], drop_id: "abcde12345".into(), endpoint: AppDropEndpointKind::Ipa, upload_token: token.clone(), expect_size: 42 };
        let printed = format!("{op:?}");
        assert!(!printed.contains("upl_abc") && printed.contains("[REDACTED]"), "{printed}");
        let wire = serde_json::to_value(&op).unwrap();
        assert_eq!(wire["op"], "app_drop_upload");
        assert_eq!(wire["upload_token"], "upl_abc.DEF-123");
        assert_eq!(wire["endpoint"], "ipa");
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), op);
        assert!(op.needs_appdrop_feature());
        let inspect = IntegrationOp::AppDropInspect { path: "/w/App.apk".into(), within: vec!["/w".into()] };
        assert!(inspect.needs_appdrop_feature());
        assert!(!IntegrationOp::PluginCheck { file: "/x".into() }.needs_appdrop_feature());
        assert_eq!(serde_json::from_value::<IntegrationOp>(serde_json::to_value(&inspect).unwrap()).unwrap(), inspect);
        let meta = AppDropMetadata { name: "Demo".into(), bundle_id: "dev.demo".into(), platform: "ios".into(), version: "7".into(), short_version: Some("1.2".into()), artifact_type: "ipa".into(), size_bytes: 9, filename: "Demo.ipa".into(), ..AppDropMetadata::default() };
        let inspected = IntegrationResult::AppDropInspected(meta.clone());
        let wire = serde_json::to_value(&inspected).unwrap();
        assert_eq!(wire["kind"], "app_drop_inspected");
        assert_eq!(serde_json::from_value::<IntegrationResult>(wire).unwrap(), inspected);
        let uploaded = IntegrationResult::AppDropUploaded { size_bytes: 9, name: Some("Demo".into()), has_icon: Some(false), artifact_type: None };
        assert_eq!(serde_json::from_value::<IntegrationResult>(serde_json::to_value(&uploaded).unwrap()).unwrap(), uploaded);
        for bad in ["", "a b", "a\nb", &"x".repeat(APPDROP_TOKEN_MOST + 1)] {
            assert!(AppDropUploadToken::new(bad).is_err(), "{bad:?}");
        }
        assert!(appdrop_drop_id_ok("abcde12345") && !appdrop_drop_id_ok("ABCDE12345") && !appdrop_drop_id_ok("abc") && !appdrop_drop_id_ok("abcde1234/"));
        assert_eq!(AppDropEndpointKind::of_artifact("ipa"), AppDropEndpointKind::Ipa);
        assert_eq!(AppDropEndpointKind::of_artifact("apk"), AppDropEndpointKind::File);
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_APPDROP_FEATURE));
        assert_eq!(INTEGRATION_APPDROP_FEATURE, "integration_appdrop");
    }

    /// `gh`'s `runtime.non_path_flags`, as its manifest says them: `--jq`
    /// and `-q` everywhere, `--template` and `-t` on `api` and `pr list`.
    fn gh_non_path_flags() -> Vec<NonPathFlagRule> {
        let global = |flag: &str| NonPathFlagRule { subcommand: None, flag: flag.into(), ..NonPathFlagRule::default() };
        let scoped = |sub: &[&str], flag: &str| NonPathFlagRule { subcommand: Some(v(sub)), flag: flag.into(), ..NonPathFlagRule::default() };
        vec![global("--jq"), global("-q"), scoped(&["api"], "--template"), scoped(&["api"], "-t"), scoped(&["pr", "list"], "--template"), scoped(&["pr", "list"], "-t")]
    }

    /// The reported `gh api ... --jq` filter (`"total=\($t)"`, split at `=`
    /// and read as a `\` path by `escapes_with`) and other common jq and
    /// Go template shapes pass in a `non_path_flags` value, separate or
    /// attached, and every one is still refused with no rule (an older hub
    /// or node: fail closed).
    #[test]
    fn a_non_path_flag_value_is_no_path() {
        let rules = gh_non_path_flags();
        let reported = r#".total_count as $t | "total=\($t)", (.check_runs[] | [.name, .status, (.conclusion // "-"), .started_at, (.completed_at // "-"), (.details_url|tostring)] | @tsv)"#;
        let o = EscapeOptions::default();
        assert!(escapes_with(reported, o), "the false positive this is for");
        let argv = v(&["api", "repos/o/r/commits/abc/check-runs?per_page=100", "--jq", reported]);
        assert_eq!(proxied_escaping_word(&argv, o, &rules), None);
        assert_eq!(proxied_escaping_word(&argv, o, &[]), Some(&argv[3]), "an older hub's empty rules: the full check");
        for filter in [r#""a=\(.a)""#, ".. | .name?", "@tsv", "@csv", r#".conclusion//"-""#, r#".[] | .name // "-""#] {
            for argv in [v(&["pr", "list", "--jq", filter]), v(&["pr", "list", "-q", filter]), v(&["pr", "list", &format!("--jq={filter}")]), v(&["pr", "list", &format!("-q{filter}")])] {
                assert_eq!(proxied_escaping_word(&argv, o, &rules), None, "{argv:?}");
            }
        }
        for attached in [r#"-q.conclusion//"-""#, r#"-q.[] | .name // "-""#] {
            assert!(escapes_with(attached, o), "{attached}: a false positive of the cluster read");
            assert_eq!(proxied_escaping_word(&v(&["run", "view", "1", attached]), o, &rules), None, "{attached}");
        }
        for template in [r"{{range .}}k=\t{{.v}}\n{{end}}", "{{range .}}a = /b{{end}}"] {
            for sub in [&["api", "user"][..], &["pr", "list"][..]] {
                for argv in [[sub, &["--template", template]].concat(), [sub, &["-t", template]].concat()] {
                    let argv: Vec<String> = argv.iter().map(|w| w.to_string()).collect();
                    assert_eq!(proxied_escaping_word(&argv, o, &rules), None, "{argv:?}");
                }
                let argv: Vec<String> = [sub, &[&format!("--template={template}")[..]]].concat().iter().map(|w| w.to_string()).collect();
                assert_eq!(proxied_escaping_word(&argv, o, &rules), None, "{argv:?}");
            }
        }
        let attached = r"-t{{range .}}{{.owner}}/{{.name}}\n{{end}}";
        assert!(escapes_with(attached, o));
        assert_eq!(proxied_escaping_word(&v(&["api", "user", attached]), o, &rules), None);
        // Every option on: the same filter still passes with no bare variable or coder path in it.
        assert_eq!(proxied_escaping_word(&argv, EscapeOptions { block_bare_env_vars: false, block_coder_paths: true, block_drive_relative: true }, &rules), None);
    }

    /// Filters and templates over several lines, tabs and CRLF breaks too,
    /// pass in a `non_path_flags` value, separate or attached.
    #[test]
    fn a_non_path_flag_value_over_several_lines_is_no_path() {
        let rules = gh_non_path_flags();
        let filters = [
            ".check_runs\n| map(select(.conclusion != \"success\"))\n| .[]\n| \"\\(.name)\\t\\(.html_url)\"",
            ".[]\n\t| {\n\t\tname,\n\t\turl: .html_url,\n\t\tstate: (.state // \"-\")\n\t}",
            ".total_count as $t\n| .done as $d\n| ($d\n/ $t * 100)\n| \"done=\\(.)%\"",
            "[.. | objects\n| .name?]\n| unique",
            "..\n| .name?",
            ".a //\n.b //\n\"-\"",
            "[.[]\n| [.name, .path]\n| @tsv]\n| .[]",
            "# the open ones\n.[]\n| select(.state == \"open\")\n| .files[].path\n| \"a/\" + .",
        ];
        let templates = [
            "{{range .}}\n\t{{.number}}\t{{.title}}\n{{end}}\n",
            "{{range .}}a = /b\n/c = d\n{{end}}",
            "{{range .}}{{.owner}}/{{.name}}\n{{.url}}\n{{end}}",
        ];
        for (flag, short, texts) in [("--jq", "-q", &filters[..]), ("--template", "-t", &templates[..])] {
            for text in texts {
                for text in [text.to_string(), text.replace('\n', "\r\n")] {
                    for argv in [v(&["pr", "list", flag, &text]), v(&["pr", "list", short, &text]), v(&["pr", "list", &format!("{flag}={text}")]), v(&["pr", "list", &format!("{short}{text}")])] {
                        assert_eq!(proxied_escaping_word(&argv, EscapeOptions::default(), &rules), None, "{argv:?}");
                    }
                }
            }
        }
    }

    /// A tab, CR or LF is no way to a host path in a `non_path_flags` value
    /// either, under the plain reading and AWS's relaxed ones.
    #[test]
    fn a_tab_or_a_break_hides_no_host_path_in_a_non_path_flag_value() {
        let (gh, aws) = (gh_non_path_flags(), aws_non_path_flags());
        let o = EscapeOptions::default();
        for c in DROPPED {
            for bad in [
                format!("{c}/etc/passwd"),
                format!("{c}~/x"),
                format!(".{c}./x"),
                format!("a/.{c}./x"),
                format!("..{c}"),
                format!("fi{c}le:x"),
                format!("file{c}b:x"),
                format!("@{c}/etc/passwd"),
                format!("x@.{c}./x"),
                format!("x@fi{c}le:x"),
                format!("x:/{c}/~/y"),
                format!("custom://{c}/etc/x"),
                format!("C{c}:/x"),
                format!("$HO{c}ME/x"),
                format!("${c}{{UNSET:-/etc/passwd}}"),
            ] {
                for argv in [v(&["api", "--jq", &bad]), v(&["ssm", "get-parameter", "--name", &bad]), v(&["ssm", "get-parameters", "--names", "/ok", &bad])] {
                    let rules = if argv[0] == "api" { &gh } else { &aws };
                    assert_eq!(proxied_escaping_word(&argv, o, rules), argv.last(), "{argv:?}");
                }
                for attached in [format!("--jq={bad}"), format!("-q{bad}"), format!("-q={bad}"), format!("-q{c}={bad}"), format!("-q{c}:{bad}")] {
                    let argv = v(&["api", "user", &attached]);
                    assert_eq!(proxied_escaping_word(&argv, o, &gh), argv.last(), "{argv:?}");
                }
            }
            // A remote key's one leading `/` is one still, and what a
            // relaxed value is refused besides is refused split too.
            for bad in [format!("/{c}/host/x"), format!("/{c}\\host"), format!("/a/{c}~root"), format!("/a/$HO{c}ME/x"), format!("/a,fi{c}le:///etc/passwd"), format!("Key=Name,Values@=file:{c}//x")] {
                let argv = v(&["ssm", "get-parameter", "--name", &bad]);
                assert_eq!(proxied_escaping_word(&argv, o, &aws), argv.last(), "{argv:?}");
            }
            assert_eq!(proxied_escaping_word(&v(&["ssm", "get-parameter", "--name", &format!("/app/x{c}")]), o, &aws), None, "a stray break after a key");
        }
    }

    /// Nor is a leading control character, under either reading: a remote
    /// key's one leading `/` is allowed at the value's own start alone.
    #[test]
    fn a_leading_control_character_hides_no_host_path_in_a_non_path_flag_value() {
        let (gh, aws) = (gh_non_path_flags(), aws_non_path_flags());
        let o = EscapeOptions::default();
        for c in ['\u{1}', '\u{8}', '\u{e}', '\u{1f}'] {
            for path in ["/etc/passwd", "~/x", "../x", "..", "$HOME/x", "${UNSET:-/etc/passwd}", "C:/x", "file:x"] {
                for bad in [format!("{c}{path}"), format!(" {c}{path}"), format!("x@{c}{path}")] {
                    for argv in [v(&["api", "--jq", &bad]), v(&["ssm", "get-parameter", "--name", &bad]), v(&["ssm", "get-parameters", "--names", "/ok", &bad])] {
                        let rules = if argv[0] == "api" { &gh } else { &aws };
                        assert_eq!(proxied_escaping_word(&argv, o, rules), argv.last(), "{argv:?}");
                    }
                    for attached in [format!("--jq={bad}"), format!("-q{bad}"), format!("-q={bad}"), format!("-q{c}={bad}"), format!("-q {c}:{bad}")] {
                        let argv = v(&["api", "user", &attached]);
                        assert_eq!(proxied_escaping_word(&argv, o, &gh), argv.last(), "{argv:?}");
                    }
                }
            }
            for ok in [format!(".a{c}/b"), format!("{c}.a // \"-\"")] {
                assert_eq!(proxied_escaping_word(&v(&["api", "--jq", &ok]), o, &gh), None, "{ok:?}");
            }
        }
    }

    /// Every way past a `non_path_flags` exemption is refused: a path
    /// after the flag, an attached `@`-file, a `-`-word consumed as its
    /// value, a cluster that only holds the letter, a `--` before it, a
    /// subcommand the rule is not scoped to or one with a flag before it,
    /// and a malformed rule.
    #[test]
    fn a_non_path_flag_is_no_way_to_a_host_path() {
        let rules = gh_non_path_flags();
        let o = EscapeOptions::default();
        let refused = |argv: &[&str], word: &str| {
            let argv = v(argv);
            assert_eq!(proxied_escaping_word(&argv, o, &rules).map(String::as_str), Some(word), "{argv:?}");
        };
        refused(&["gist", "create", "-d", "--jq", "/etc/passwd"], "/etc/passwd");
        refused(&["gist", "create", "-d", "--jq", "~/x"], "~/x");
        refused(&["gist", "create", "-d", "-q", "../secret"], "../secret");
        refused(&["api", "-X", "--jq", "--input=/etc/passwd"], "--input=/etc/passwd");
        refused(&["api", "-X", "--jq", "-Fbody=@/etc/passwd"], "-Fbody=@/etc/passwd");
        refused(&["api", "-F", "--jq=@/etc/passwd"], "--jq=@/etc/passwd");
        refused(&["api", "-F", "-q=@/etc/passwd"], "-q=@/etc/passwd");
        refused(&["api", "-F", "-qfoo=@/etc/passwd"], "-qfoo=@/etc/passwd");
        refused(&["api", "-F", "-qfoo=@ /etc/passwd"], "-qfoo=@ /etc/passwd");
        refused(&["api", "--input", "-q/../../etc/passwd"], "-q/../../etc/passwd");
        refused(&["api", "--input", "-qa/../../etc/passwd"], "-qa/../../etc/passwd");
        refused(&["api", "--jq", "a/../../etc/passwd"], "a/../../etc/passwd");
        refused(&["api", "--jq", ".."], "..");
        refused(&["api", "--jq", "  /etc/passwd"], "  /etc/passwd");
        refused(&["api", "--jq", "x://~/y"], "x://~/y");
        refused(&["api", "--jq", "custom:///etc/x"], "custom:///etc/x");
        refused(&["api", "--jq", "file:x"], "file:x");
        refused(&["api", "--jq", "FILEB:x"], "FILEB:x");
        refused(&["api", "--jq", "C:/x"], "C:/x");
        refused(&["api", "--jq", "$HOME/x"], "$HOME/x");
        refused(&["api", "--jq", "${UNSET:-/etc/passwd}"], "${UNSET:-/etc/passwd}");
        refused(&["api", "--jq", "%USERPROFILE%\\x"], "%USERPROFILE%\\x");
        refused(&["api", "--jq", "\\\\host\\share"], "\\\\host\\share");
        // `--` ends the flags: what follows is held to the full check.
        refused(&["api", "--", "--jq", r#""total=\($t)""#], r#""total=\($t)""#);
        refused(&["api", "user", "--", "-q.x//y"], "-q.x//y");
        // A standalone `--` in a non-path flag's value place ends the flags
        // too (`gh` reads it so), never an exempted value.
        refused(&["api", "user", "--jq", "--", "-q.x//y"], "-q.x//y");
        refused(&["repo", "clone", "o/r", "--upstream-remote-name", "--jq", "--", "-qcinclude.path=/etc/passwd"], "-qcinclude.path=/etc/passwd");
        refused(&["pr", "list", "-t", "--", "-ta=/x"], "-ta=/x");
        assert_eq!(proxied_escaping_word(&v(&["api", "user", "--jq", "--", "plain"]), o, &rules), None);
        // An attached short value is read past a leading `=` or `:` too.
        for bad in ["-q=/etc/passwd", "-q=~/x", "-q=$HOME/x", "-q=file:x", "-q=C:/x", "-q=\\\\host\\share", "-q=..", "-q:/etc/passwd", "-q:../x"] {
            refused(&["api", "user", bad], bad);
        }
        refused(&["pr", "list", "-t=/etc/passwd"], "-t=/etc/passwd");
        for ok in [r#"-q=.a//"-""#, r#"-q="total=\($t)""#, "-q=.[] | .name", r#"-q:"x""#] {
            assert_eq!(proxied_escaping_word(&v(&["api", "user", ok]), o, &rules), None, "{ok}");
        }
        assert_eq!(proxied_escaping_word(&v(&["pr", "list", "-t={{.a}}/{{.b}}"]), o, &rules), None);
        // A cluster's letter is no flag of its own: `-Fq=...` is read whole.
        refused(&["api", "-Fq=.a//b"], "-Fq=.a//b");
        refused(&["api", "-Fq=@/etc/passwd"], "-Fq=@/etc/passwd");
        // Scoped to `api` and `pr list` alone, right at the start.
        refused(&["pr", "create", "--template", "/etc/passwd"], "/etc/passwd");
        refused(&["pr", "create", "--template", "a=/etc/passwd"], "a=/etc/passwd");
        refused(&["issue", "create", "-t", "a=/x"], "a=/x");
        refused(&["auth", "status", "-tx//y"], "-tx//y");
        refused(&["-R", "o/r", "pr", "list", "-t", "a=/x"], "a=/x");
        refused(&["pr", "-R", "o/r", "list", "-t", "a=/x"], "a=/x");
        assert_eq!(proxied_escaping_word(&v(&["pr", "list", "-t", "a=/x"]), o, &rules), None);
        refused(&["pr", "list", "-t", "/etc/passwd"], "/etc/passwd");
        // Malformed rules are never read, nor an empty subcommand.
        for flag in ["-", "--", "-qx", "--jq=", "--a.b", "jq", "---jq", "--_x", "-_"] {
            assert!(!non_path_flag_ok(flag), "{flag}");
            let malformed = [NonPathFlagRule { subcommand: None, flag: flag.into(), ..NonPathFlagRule::default() }];
            let argv = v(&["api", flag, "a=/x"]);
            assert!(proxied_escaping_word(&argv, o, &malformed).is_some(), "{flag}");
        }
        for flag in ["--jq", "-q", "-t", "--template", "--a_b-c", "-9", "--9x"] {
            assert!(non_path_flag_ok(flag), "{flag}");
        }
        let empty = [NonPathFlagRule { subcommand: Some(Vec::new()), flag: "--jq".into(), ..NonPathFlagRule::default() }];
        assert!(proxied_escaping_word(&v(&["api", "--jq", "a=/x"]), o, &empty).is_some());
        // Too short an argv for a scope never matches; a flag alone at the end passes.
        assert!(proxied_escaping_word(&v(&["pr"]), o, &rules).is_none());
        assert!(proxied_escaping_word(&v(&["api", "user", "--jq"]), o, &rules).is_none());
        assert!(proxied_escaping_word(&v(&["api", "user", "-q"]), o, &rules).is_none());
        // Under `block_coder_paths` a coder path is refused even here; a bare
        // variable under `block_bare_env_vars` too.
        let coder = EscapeOptions { block_coder_paths: true, ..o };
        assert!(proxied_escaping_word(&v(&["api", "--jq", r#""x" + "text:/etc/passwd""#]), coder, &rules).is_some());
        assert!(proxied_escaping_word(&v(&["api", "--jq", "text:/etc/passwd"]), o, &rules).is_none());
        let bare = EscapeOptions { block_bare_env_vars: true, ..o };
        assert!(proxied_escaping_word(&v(&["api", "--jq", "$HOME"]), bare, &rules).is_some());
        assert!(proxied_escaping_word(&v(&["api", "--jq", "$HOME"]), o, &rules).is_none());
        let windows = EscapeOptions { block_drive_relative: true, ..o };
        assert!(proxied_escaping_word(&v(&["api", "--jq", "C:x"]), windows, &rules).is_some());
    }

    /// With no rule, `proxied_escaping_word` is `escapes_with` on every
    /// word, and a refactor of `escapes_with` kept it as it was.
    #[test]
    fn no_non_path_flag_is_the_full_check() {
        for argv in [v(&["api", "--jq", "a=\\x"]), v(&["../x"]), v(&["ok", "--in=$HOME/x"]), v(&["ok", "fine"]), v(&["x://..$HOME/y"])] {
            for o in [EscapeOptions::default(), EscapeOptions { block_bare_env_vars: true, block_coder_paths: true, block_drive_relative: true }] {
                assert_eq!(proxied_escaping_word(&argv, o, &[]), argv.iter().find(|w| escapes_with(w, o)), "{argv:?}");
            }
        }
        let run = IntegrationRunSpec { non_path_flags: gh_non_path_flags(), ..IntegrationRunSpec::default() };
        let wire = serde_json::to_value(&run).unwrap();
        assert_eq!(wire["non_path_flags"][0], json!({ "flag": "--jq" }));
        assert_eq!(wire["non_path_flags"][2], json!({ "subcommand": ["api"], "flag": "--template" }));
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), run);
        let older = serde_json::to_value(IntegrationRunSpec::default()).unwrap();
        assert!(older.get("non_path_flags").is_none(), "left out when empty");
    }

    /// AWS's resource-key rules as its manifest writes them, a few of each
    /// kind: one leading `/` under one operation, several values for a
    /// list parameter, and a shorthand list with no `/` allowed.
    fn aws_non_path_flags() -> Vec<NonPathFlagRule> {
        let key = |sub: &[&str], flag: &str| NonPathFlagRule { subcommand: Some(v(sub)), flag: flag.into(), allow_leading_slash: true, multiple: false };
        let keys = |sub: &[&str], flag: &str| NonPathFlagRule { subcommand: Some(v(sub)), flag: flag.into(), allow_leading_slash: true, multiple: true };
        vec![
            key(&["ssm", "get-parameter"], "--name"),
            keys(&["ssm", "get-parameters"], "--names"),
            key(&["ssm", "get-parameters-by-path"], "--path"),
            key(&["ssm", "put-parameter"], "--name"),
            NonPathFlagRule { subcommand: Some(v(&["ssm", "describe-parameters"])), flag: "--parameter-filters".into(), allow_leading_slash: false, multiple: true },
            key(&["logs", "start-query"], "--log-group-name"),
            keys(&["logs", "start-query"], "--log-group-names"),
            key(&["iam", "list-roles"], "--path-prefix"),
            key(&["secretsmanager", "get-secret-value"], "--secret-id"),
        ]
    }

    /// The reported `aws ssm get-parameters --names /a /b /c` and the other
    /// resource keys pass under the operation their rule names, separate or
    /// attached, root `/` too; every one is still refused with no rule (an
    /// older hub or node: fail closed).
    #[test]
    fn aws_resource_keys_pass_scoped_and_nothing_else_does() {
        let rules = aws_non_path_flags();
        let o = EscapeOptions::default();
        let reported = v(&["ssm", "get-parameters", "--names", "/crpko/dev/release-git-shas/reporting", "/crpko/dev/release-image-digests/reporting", "/crpko/dev/release-tags/reporting", "--region", "ap-south-1"]);
        assert_eq!(proxied_escaping_word(&reported, o, &[]), Some(&reported[3]), "the false positive this is for");
        assert_eq!(proxied_escaping_word(&reported, o, &rules), None);
        for ok in [
            &["ssm", "get-parameter", "--name", "/app/dev/db-url", "--with-decryption"][..],
            &["ssm", "get-parameter", "--name=/app/dev/db-url"],
            &["ssm", "get-parameter", "--name", "plain-name"],
            &["ssm", "get-parameters", "--names", "/a"],
            &["ssm", "get-parameters", "--names=/a", "--names", "/b", "/c"],
            &["ssm", "get-parameters", "--region", "ap-south-1", "--names", "/a", "/b"],
            &["ssm", "get-parameters", "--names"],
            &["ssm", "get-parameters-by-path", "--path", "/", "--recursive"],
            &["ssm", "put-parameter", "--name", "/app/x", "--value", "plain", "--type", "String", "--overwrite"],
            &["ssm", "describe-parameters", "--parameter-filters", "Key=Name,Option=BeginsWith,Values=/crpko/", "Key=Type,Values=SecureString"],
            &["iam", "list-roles", "--path-prefix", "/"],
            &["iam", "list-roles", "--path-prefix", "/service-role/"],
            &["logs", "start-query", "--log-group-names", "/aws/lambda/a", "/aws/lambda/b", "--start-time", "1", "--end-time", "2", "--query-string", "fields @message"],
            &["logs", "start-query", "--log-group-name", "/aws/lambda/a", "--query-string", "fields @timestamp"],
            &["secretsmanager", "get-secret-value", "--secret-id", "/app/dev/db"],
        ] {
            assert_eq!(proxied_escaping_word(&v(ok), o, &rules), None, "{ok:?}");
        }
        // Every option on: still nothing in these keys names a host path.
        let all = EscapeOptions { block_bare_env_vars: true, block_coder_paths: true, block_drive_relative: true };
        assert_eq!(proxied_escaping_word(&reported, all, &rules), None);
        assert_eq!(proxied_escaping_word(&v(&["iam", "list-roles", "--path-prefix", "/"]), all, &rules), None);
        // The default reading is unchanged by the new one.
        for val in ["/a", "/", ".x", "Key=Name,Values=/crpko/", "a@/etc/passwd", "file:x", "~/x"] {
            assert_eq!(escapes_non_path_value(val, o), escapes_non_path_value_with(val, o, NonPathReading::default()), "{val}");
        }
        let rooted = NonPathReading { allow_leading_slash: true, multiple: false };
        assert!(escapes_non_path_value("/a", o) && !escapes_non_path_value_with("/a", o, rooted));
        // The plain reading still lets a shorthand `key@=file://` through
        // (gh's `--jq`/`--template` are untouched); a relaxed one never.
        assert!(!escapes_non_path_value("Key@=file://x", o));
    }

    /// Every way past a leading-`/` or several-values exemption is refused:
    /// another operation or a flag before the operation, a value flag the
    /// rule never names, a `-` word or `--` that ends the list, an attached
    /// value's next word, a rule with no subcommand, and every host path
    /// shape inside an exempted value.
    #[test]
    fn an_aws_resource_key_is_no_way_to_a_host_path() {
        let rules = aws_non_path_flags();
        let o = EscapeOptions::default();
        let refused = |argv: &[&str], word: &str| {
            let argv = v(argv);
            assert_eq!(proxied_escaping_word(&argv, o, &rules).map(String::as_str), Some(word), "{argv:?}");
        };
        // Scoped to its operation alone, right at the start.
        refused(&["s3", "cp", "/etc/passwd", "s3://b/k"], "/etc/passwd");
        refused(&["--region", "ap-south-1", "ssm", "get-parameters", "--names", "/ok"], "/ok");
        refused(&["ssm", "get-parameter-history", "--name", "/ok"], "/ok");
        refused(&["ssm", "get-parameter", "--names", "/ok"], "/ok");
        refused(&["ssm", "put-parameter", "--name", "/ok", "--value", "/etc/passwd"], "/etc/passwd");
        refused(&["ssm", "describe-parameters", "--parameter-filters", "/etc/passwd"], "/etc/passwd");
        // The first `-` word ends a list and is read as any word is.
        refused(&["ssm", "get-parameters", "--names", "/ok", "--cli-input-json", "file:///etc/passwd"], "file:///etc/passwd");
        refused(&["ssm", "get-parameters", "--names", "/ok", "--cli-input-json=file:///etc/passwd"], "--cli-input-json=file:///etc/passwd");
        refused(&["ssm", "get-parameters", "--names", "/ok", "--", "/etc/passwd"], "/etc/passwd");
        refused(&["ssm", "get-parameters", "--names", "--", "/etc/passwd"], "/etc/passwd");
        refused(&["ssm", "get-parameters", "--names", "/ok", "-x", "/etc/passwd"], "/etc/passwd");
        refused(&["ssm", "get-parameters", "--names", "/ok", "--region", "/etc/passwd"], "/etc/passwd");
        refused(&["ssm", "get-parameter", "--name", "--", "/etc/passwd"], "/etc/passwd");
        // An attached value is that one value: the next word is any word.
        refused(&["ssm", "get-parameters", "--names=/a", "/b"], "/b");
        refused(&["ssm", "get-parameter", "--name=/a", "/b"], "/b");
        // Host paths inside an exempted value.
        for bad in [
            "/crpko/../etc/passwd", "/..", "/a/..", "//etc/passwd", "/\\etc\\passwd", " /etc/passwd", "\t/etc/passwd", "file:///etc/passwd", "fileb:///etc/passwd", "FILE:///etc/passwd", "file://secret", "/a,file:///etc/passwd",
            "/a,FileB:/x", "/a@/etc/passwd", "@/etc/passwd", "/a@ /etc/passwd", "~/x", "/a/~root/x", "$HOME/x", "${HOME}", "/a/$HOME/x", "/a/${HOME}", "/a/${UNSET:-/etc/passwd}", "/a/${a.b:-/etc/passwd}", "%USERPROFILE%\\x",
            "/a/%USERPROFILE%\\x", "C:\\x", "C:/x", "\\\\host\\share", "x:///etc/passwd", "s3://~/x", "..",
        ] {
            refused(&["ssm", "get-parameter", "--name", bad], bad);
            refused(&["ssm", "get-parameters", "--names", "/ok", bad], bad);
            let attached = format!("--name={bad}");
            refused(&["ssm", "get-parameter", attached.as_str()], &attached);
        }
        let windows = EscapeOptions { block_drive_relative: true, ..o };
        assert!(proxied_escaping_word(&v(&["ssm", "get-parameter", "--name", "C:x"]), windows, &rules).is_some());
        assert!(proxied_escaping_word(&v(&["ssm", "get-parameter", "--name", "%USERPROFILE%"]), windows, &rules).is_some());
        assert!(proxied_escaping_word(&v(&["ssm", "get-parameter", "--name", "/a/%USERPROFILE%"]), windows, &rules).is_some());
        let coder = EscapeOptions { block_coder_paths: true, ..o };
        assert!(proxied_escaping_word(&v(&["ssm", "get-parameter", "--name", "/a/text:/etc/passwd"]), coder, &rules).is_some());
        let bare = EscapeOptions { block_bare_env_vars: true, ..o };
        assert!(proxied_escaping_word(&v(&["ssm", "get-parameter", "--name", "/a/$HOME"]), bare, &rules).is_some());
        // Never everywhere: a rule with no subcommand that relaxes either
        // way is not read (a wire spec no manifest check read).
        for (allow_leading_slash, multiple) in [(true, false), (false, true), (true, true)] {
            let global = [NonPathFlagRule { subcommand: None, flag: "--name".into(), allow_leading_slash, multiple }];
            let argv = v(&["ssm", "get-parameter", "--name", "/ok"]);
            assert_eq!(proxied_escaping_word(&argv, o, &global), Some(&argv[3]), "{global:?}");
            let empty = [NonPathFlagRule { subcommand: Some(Vec::new()), flag: "--name".into(), allow_leading_slash, multiple }];
            assert_eq!(proxied_escaping_word(&argv, o, &empty), Some(&argv[3]), "{empty:?}");
        }
        // Rules naming one flag merge: a plain global `--name` and a scoped
        // leading-`/` one read as the scoped one where it holds.
        let merged = [NonPathFlagRule { subcommand: None, flag: "--name".into(), ..NonPathFlagRule::default() }, aws_non_path_flags().remove(0)];
        assert_eq!(proxied_escaping_word(&v(&["ssm", "get-parameter", "--name", "/ok"]), o, &merged), None);
        assert!(proxied_escaping_word(&v(&["ssm", "delete-parameter", "--name", "/ok"]), o, &merged).is_some());
        assert_eq!(proxied_escaping_word(&v(&["ssm", "delete-parameter", "--name", "plain"]), o, &merged), None);
        // A list's values with no leading `/` allowed hold every value to it.
        let filters = [NonPathFlagRule { subcommand: Some(v(&["ssm", "describe-parameters"])), flag: "--parameter-filters".into(), allow_leading_slash: false, multiple: true }];
        let argv = v(&["ssm", "describe-parameters", "--parameter-filters", "Key=Name,Values=/a/", "/etc/passwd"]);
        assert_eq!(proxied_escaping_word(&argv, o, &filters), Some(&argv[4]));
        let argv = v(&["ssm", "describe-parameters", "--parameter-filters", "Key=Name,Values@=file:///etc/passwd"]);
        assert_eq!(proxied_escaping_word(&argv, o, &filters), Some(&argv[3]));
        // AWS CLI shorthand loads a file in the middle of a value
        // (`key@=file://x`): refused anywhere in a value read under either
        // relaxation, relative to the run's folder too, first value or later.
        let list = NonPathReading { allow_leading_slash: false, multiple: true };
        let rooted = NonPathReading { allow_leading_slash: true, multiple: false };
        for paramfile in ["Key=Name,Values@=file://notes.txt", "Key=Name,Values@=fileb://notes.bin", "Key@=file://x", "Key@=fileb://x", "Key=Name,Values@=FILE://x", "Key=Name,Values@=file://..$HOME", "a,file:/x"] {
            assert!(!escapes_non_path_value(paramfile, o), "the plain reading is unchanged: {paramfile}");
            for reading in [list, rooted, NonPathReading { allow_leading_slash: true, multiple: true }] {
                assert!(escapes_non_path_value_with(paramfile, o, reading), "{paramfile} {reading:?}");
            }
            refused(&["ssm", "describe-parameters", "--parameter-filters", paramfile], paramfile);
            refused(&["ssm", "describe-parameters", "--parameter-filters", "Key=Type,Values=SecureString", paramfile], paramfile);
            let attached = format!("--parameter-filters={paramfile}");
            refused(&["ssm", "describe-parameters", attached.as_str()], &attached);
            refused(&["ssm", "get-parameters", "--names", "/ok", paramfile], paramfile);
            refused(&["ssm", "get-parameter", "--name", paramfile], paramfile);
            let filtered = v(&["ssm", "describe-parameters", "--parameter-filters", "Key=Name,Values=/a/", paramfile]);
            assert_eq!(proxied_escaping_word(&filtered, o, &filters), Some(&filtered[4]));
        }
    }

    /// `gh`'s `runtime.non_path_positionals` for one search, its flags cut to
    /// a few.
    fn gh_search_positionals(sub: &str) -> Vec<NonPathPositionalRule> {
        vec![NonPathPositionalRule { subcommand: v(&["search", sub]), allow_leading_slash: true, value_flags: v(&["--json", "--limit", "-L", "--owner", "--repo", "-R"]) }]
    }

    /// `gh`'s `non_path_flags`, its searches' `--template` too.
    fn gh_search_flags(sub: &str) -> Vec<NonPathFlagRule> {
        let mut flags = gh_non_path_flags();
        flags.extend(["--template", "-t"].map(|flag| NonPathFlagRule { subcommand: Some(v(&["search", sub])), flag: flag.into(), ..NonPathFlagRule::default() }));
        flags
    }

    /// The reported `gh search code /tx/info --owner ...` passes, as do its
    /// variants around known flags and `--`, under every search; each is
    /// refused with no rule (an older hub or node: fail closed).
    #[test]
    fn a_searchs_positional_word_is_no_path() {
        let o = EscapeOptions::default();
        let all = EscapeOptions { block_bare_env_vars: true, block_coder_paths: true, block_drive_relative: true };
        let reported = ["/tx/info", "--owner", "Equicom-Crypto", "--limit", "30", "--json", "repository,path"];
        for sub in ["code", "commits", "issues", "prs", "repos"] {
            let (flags, rules) = (gh_search_flags(sub), gh_search_positionals(sub));
            let argv = |rest: &[&str]| v(&[&["search", sub][..], rest].concat());
            let said = argv(&reported);
            assert_eq!(proxied_escaping_word(&said, o, &flags), Some(&said[2]), "the false positive this is for");
            assert_eq!(proxied_escaping_word_with(&said, o, &flags, &[]), Some(&said[2]), "an older hub's empty rules: the full check");
            for ok in [
                &reported[..],
                &["--owner", "x", "/tx/info"],
                &["--owner=x", "--limit=3", "-L3", "-L=3", "/tx/info"],
                &["--unnamed=x", "/tx/info"],
                &["-L", "3", "/tx/info", "-R", "o/r", "/tx/other"],
                &["/tx/info", "/tx/other", "plain"],
                &["/"],
                &["\"/tx/info\""],
                &["route=/tx/info"],
                &["path:/src"],
                &["--", "/tx/info", "/tx/other"],
                &["--owner", "x", "--", "/tx/info", "route=/x"],
                &["--jq", ".[] | .path", "/tx/info"],
                &["--jq=.[]", "-q.x", "/tx/info"],
                &["--template", "{{.path}}", "-t", "{{.x}}", "/tx/info"],
                &["/tx/info", "--web"],
                &["/tx/info", "--owner"],
                &["-", "/tx/info"],
            ] {
                assert_eq!(proxied_escaping_word_with(&argv(ok), o, &flags, &rules), None, "{sub} {ok:?}");
            }
            assert_eq!(proxied_escaping_word_with(&said, all, &flags, &rules), None, "every option on");
            // With no `non_path_flags` at all the positional rule still holds.
            assert_eq!(proxied_escaping_word_with(&said, o, &[], &rules), None);
        }
    }

    /// Every way past a positional exemption is refused: a flag's value,
    /// anything after a flag not accounted for, a `--` in a value's place, a
    /// `-` word after `--`, another subcommand or a flag before it, a
    /// malformed rule, and every host path shape inside a positional word.
    #[test]
    fn a_searchs_positional_word_is_no_way_to_a_host_path() {
        let (flags, rules) = (gh_search_flags("code"), gh_search_positionals("code"));
        let o = EscapeOptions::default();
        let refused = |argv: &[&str], word: &str| {
            let argv = v(argv);
            assert_eq!(proxied_escaping_word_with(&argv, o, &flags, &rules).map(String::as_str), Some(word), "{argv:?}");
        };
        // A value flag's own value is never relaxed, separate or attached.
        for bad in ["/etc/passwd", "a=/etc/passwd", "@/x", "../x", "~/x"] {
            refused(&["search", "code", "--owner", bad], bad);
            refused(&["search", "code", "/ok", "-L", bad], bad);
            for attached in [format!("--owner={bad}"), format!("-L{bad}"), format!("-L={bad}"), format!("--unnamed={bad}")] {
                refused(&["search", "code", "/ok", &attached], &attached);
            }
        }
        // After a flag not accounted for, every later word gets the full check, for good.
        for unknown in ["--web", "-w", "-wL", "-x3", "--input", "--=x", "--limitless"] {
            refused(&["search", "code", "/ok", unknown, "/etc/passwd"], "/etc/passwd");
            refused(&["search", "code", unknown, "plain", "--owner", "x", "/etc/passwd"], "/etc/passwd");
            refused(&["search", "code", unknown, "--", "/etc/passwd"], "/etc/passwd");
            refused(&["search", "code", unknown, "a=/etc/passwd"], "a=/etc/passwd");
        }
        // So does a flag's separate value that is itself written as a flag.
        for flag in ["--template", "-t", "--jq", "-q", "--owner", "-L"] {
            refused(&["search", "code", flag, "--input", "/etc/passwd"], "/etc/passwd");
            refused(&["search", "code", flag, "--limit", "/etc/passwd"], "/etc/passwd");
            refused(&["search", "code", flag, "-", "/etc/passwd"], "/etc/passwd");
            refused(&["search", "code", flag, "--input=/etc/passwd"], "--input=/etc/passwd");
            // A `--` in its value place ends the flags: the full check.
            refused(&["search", "code", flag, "--", "/etc/passwd"], "/etc/passwd");
        }
        // A `non_path_flags` value keeps its own reading: no leading `/`.
        refused(&["search", "code", "--template", "/etc/passwd"], "/etc/passwd");
        refused(&["search", "code", "--jq=/etc/passwd"], "--jq=/etc/passwd");
        // After `--`, a word starting with `-` gets the full check.
        refused(&["search", "code", "--", "--input=/etc/passwd"], "--input=/etc/passwd");
        refused(&["search", "code", "--", "/ok", "-F/etc/passwd"], "-F/etc/passwd");
        // Its subcommand alone, right at the start.
        refused(&["search", "repos", "/x"], "/x");
        refused(&["search", "/x"], "/x");
        refused(&["gist", "create", "/etc/passwd"], "/etc/passwd");
        refused(&["-R", "o/r", "search", "code", "/x"], "/x");
        refused(&["search", "-R", "o/r", "code", "/x"], "/x");
        refused(&["search", "--", "code", "/x"], "/x");
        // Host paths inside a positional word, before and after `--`.
        let shapes = [
            "..", "../x", "/a/../etc/passwd", "/..", "//etc/passwd", "/\\etc", "\\\\host\\share", " /etc/passwd", "\t/etc/passwd", "/\t/etc/passwd", "/\r/etc/passwd", "/\n/etc/passwd", ".\t./etc", "file:/x", "file:x", "FILE:///etc/passwd",
            "fileb:/x", "fi\tle:/x", "a file:/x", "path:file:/x", "k@=fileb://x", "@/etc/passwd", "/a@/etc/passwd", "@ /etc/passwd", "~", "~/x", "/a/~root", "$HOME/x", "${HOME}", "/a/$HOME/x", "${UNSET:-/x}", "/a/${UNSET:-/x}", "%USERPROFILE%\\x",
            "/a/%USERPROFILE%\\x", "C:\\x", "C:/x", "x:///etc/passwd", "s3://~/x",
        ];
        for bad in shapes {
            refused(&["search", "code", bad], bad);
            refused(&["search", "code", "/ok", "--owner", "x", bad], bad);
            refused(&["search", "code", "--", "/ok", bad], bad);
        }
        for (opts, bad) in [
            (EscapeOptions { block_drive_relative: true, ..o }, &["C:x", "%USERPROFILE%", "/a/%USERPROFILE%"][..]),
            (EscapeOptions { block_coder_paths: true, ..o }, &["text:/etc/passwd", "/a/text:/etc/passwd"]),
            (EscapeOptions { block_bare_env_vars: true, ..o }, &["$HOME", "/a/$HOME"]),
        ] {
            for bad in bad {
                let argv = v(&["search", "code", *bad]);
                assert_eq!(proxied_escaping_word_with(&argv, opts, &flags, &rules), Some(&argv[2]), "{bad} {opts:?}");
            }
        }
    }

    /// Positional rules a manifest check never read, and several at once.
    #[test]
    fn a_malformed_positional_rule_is_never_read_and_rules_that_hold_merge() {
        let o = EscapeOptions::default();
        let rule = |sub: &[&str], allow_leading_slash: bool, value_flags: &[&str]| NonPathPositionalRule { subcommand: v(sub), allow_leading_slash, value_flags: v(value_flags) };
        for sub in [&[][..], &[""], &["-R"], &["--"], &["a b"], &["search", "-x"], &["a\t"]] {
            let argv = v(&[sub, &["/etc/passwd"]].concat());
            assert_eq!(proxied_escaping_word_with(&argv, o, &[], &[rule(sub, true, &[])]), argv.last(), "{sub:?}");
        }
        // A malformed value flag is no known flag.
        for flag in ["-qx", "--a.b", "---x"] {
            let argv = v(&["s", flag, "x", "/etc/passwd"]);
            assert_eq!(proxied_escaping_word_with(&argv, o, &[], &[rule(&["s"], true, &[flag])]), argv.last(), "{flag}");
        }
        // No leading `/` unless it says so; the other heuristics are off
        // all the same, a `file:/` anywhere still refused.
        let plain = [rule(&["s"], false, &[])];
        for (word, passes) in [("/x", false), ("a=/x", true), ("a file:/x", false), ("k@=fileb://x", false)] {
            assert_eq!(proxied_escaping_word_with(&v(&["s", word]), o, &[], &plain).is_none(), passes, "{word}");
        }
        // Merged: the longest subcommand, either's leading `/`, both's flags.
        let merged = [rule(&["s"], true, &["-a"]), rule(&["s", "c"], false, &["-b"])];
        assert_eq!(proxied_escaping_word_with(&v(&["s", "c", "-a", "1", "-b", "2", "/x"]), o, &[], &merged), None);
        assert_eq!(proxied_escaping_word_with(&v(&["s", "/x"]), o, &[], &merged), None);
        assert!(proxied_escaping_word_with(&v(&["s", "d", "-b", "2", "/x"]), o, &[], &merged).is_some());
        // A subcommand word itself is always held to the full check.
        let argv = v(&["/etc/passwd", "x"]);
        assert_eq!(proxied_escaping_word_with(&argv, o, &[], &[rule(&["/etc/passwd"], true, &[])]), Some(&argv[0]));
        // An empty call, and one shorter than the rule.
        assert_eq!(proxied_escaping_word_with(&[], o, &[], &merged), None);
        assert_eq!(proxied_escaping_word_with(&v(&["s"]), o, &[], &[rule(&["s", "c"], true, &[])]), None);
    }

    /// Whatever the words, a host path that passes is one `gh` reads as a
    /// positional word: every call of up to four words over its flags
    /// (known, a switch, one the rule does not name that takes a file) is
    /// read as pflag reads it and compared.
    #[test]
    fn a_host_path_passes_only_where_gh_reads_a_positional_word() {
        const PATH: &str = "/etc/passwd";
        let words = [PATH, "x", "--", "--owner", "-L", "-L3", "--owner=x", "--web", "-w", "-wL", "--file", "--file=x", "-Fx", "-F", "--template", "-q", "--jq=.x"];
        let (flags, rules, o) = (gh_search_flags("code"), gh_search_positionals("code"), EscapeOptions::default());
        // pflag: a flag that takes a value takes the next word whatever it
        // is, `--` included; else `--` ends the flags.
        let takes_next = |word: &str| matches!(word, "--owner" | "-L" | "-wL" | "--file" | "-F" | "--template" | "-q");
        let all_positional = |argv: &[String]| {
            let mut i = 0;
            while i < argv.len() {
                if argv[i] == "--" {
                    return true;
                }
                let takes = takes_next(&argv[i]);
                if takes && argv.get(i + 1).is_some_and(|value| value == PATH) {
                    return false;
                }
                i += if takes { 2 } else { 1 };
            }
            true
        };
        let mut passed = 0;
        for len in 1..=4u32 {
            for mut n in 0..words.len().pow(len) {
                let mut argv = v(&["search", "code"]);
                for _ in 0..len {
                    argv.push(words[n % words.len()].to_owned());
                    n /= words.len();
                }
                if argv.iter().any(|word| word == PATH) && proxied_escaping_word_with(&argv, o, &flags, &rules).is_none() {
                    assert!(all_positional(&argv[2..]), "{argv:?}");
                    passed += 1;
                }
            }
        }
        assert!(passed > 1000, "the exemption is exercised: {passed}");
    }

    /// `non_path_positionals` is left off the wire when empty, its parts
    /// when off, and read as such when absent; with none, the check is
    /// [`proxied_escaping_word`] to the word.
    #[test]
    fn non_path_positionals_are_left_out_when_off() {
        assert!(serde_json::to_value(IntegrationRunSpec::default()).unwrap().get("non_path_positionals").is_none(), "left out when empty");
        let older: IntegrationRunSpec = serde_json::from_value(serde_json::to_value(IntegrationRunSpec::default()).unwrap()).unwrap();
        assert!(older.non_path_positionals.is_empty());
        let plain = NonPathPositionalRule { subcommand: v(&["search", "code"]), ..NonPathPositionalRule::default() };
        assert_eq!(serde_json::to_value(&plain).unwrap(), json!({ "subcommand": ["search", "code"] }));
        assert_eq!(serde_json::from_value::<NonPathPositionalRule>(json!({ "subcommand": ["search", "code"] })).unwrap(), plain);
        let run = IntegrationRunSpec { non_path_positionals: gh_search_positionals("code"), ..IntegrationRunSpec::default() };
        let wire = serde_json::to_value(&run).unwrap();
        assert_eq!(wire["non_path_positionals"][0]["allow_leading_slash"], true);
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(wire).unwrap(), run);
        let flags = gh_search_flags("code");
        for argv in [v(&["search", "code", "/x"]), v(&["search", "code", "--jq", "a=/x", "--", "a=/x"]), v(&["api", "--jq", "--input", "/x"]), v(&["pr", "list", "-t", "a=/x"])] {
            for o in [EscapeOptions::default(), EscapeOptions { block_bare_env_vars: true, block_coder_paths: true, block_drive_relative: true }] {
                assert_eq!(proxied_escaping_word_with(&argv, o, &flags, &[]), proxied_escaping_word(&argv, o, &flags), "{argv:?}");
                assert_eq!(proxied_escaping_word_with(&argv, o, &[], &[]), argv.iter().find(|word| escapes_with(word, o)), "{argv:?}");
            }
        }
    }

    /// `allow_leading_slash` and `multiple` are left off the wire when
    /// `false` (a hub from before reads the same rule), read as `false`
    /// when absent, and carried when set.
    #[test]
    fn a_non_path_flags_new_readings_are_left_out_when_off() {
        let plain = NonPathFlagRule { subcommand: Some(v(&["ssm", "get-parameter"])), flag: "--name".into(), ..NonPathFlagRule::default() };
        assert_eq!(serde_json::to_value(&plain).unwrap(), json!({ "subcommand": ["ssm", "get-parameter"], "flag": "--name" }));
        let older: NonPathFlagRule = serde_json::from_value(json!({ "subcommand": ["ssm", "get-parameter"], "flag": "--name" })).unwrap();
        assert_eq!(older, plain);
        assert!(!older.allow_leading_slash && !older.multiple);
        let set = NonPathFlagRule { allow_leading_slash: true, multiple: true, ..plain };
        let wire = serde_json::to_value(&set).unwrap();
        assert_eq!(wire, json!({ "subcommand": ["ssm", "get-parameter"], "flag": "--name", "allow_leading_slash": true, "multiple": true }));
        assert_eq!(serde_json::from_value::<NonPathFlagRule>(wire).unwrap(), set);
        let run = IntegrationRunSpec { non_path_flags: aws_non_path_flags(), ..IntegrationRunSpec::default() };
        assert_eq!(serde_json::from_value::<IntegrationRunSpec>(serde_json::to_value(&run).unwrap()).unwrap(), run);
    }

    #[test]
    fn a_profiles_git_token_is_asked_only_of_a_node_that_says_so_and_never_printed() {
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_GIT_TOKEN_FEATURE), "every node that hands one says so");
        assert!(crate::wire::known_features().contains(&INTEGRATION_GIT_TOKEN_FEATURE));
        let op = IntegrationOp::ProfileGitToken { integration_id: "forgejo".into(), profile: "work".into(), host: Some("codeberg.org".into()) };
        assert!(op.needs_git_token_feature());
        assert!(!IntegrationOp::PluginCheck { file: "x".into() }.needs_git_token_feature());
        let wire = serde_json::to_value(&op).unwrap();
        assert_eq!(wire, serde_json::json!({ "op": "profile_git_token", "integration_id": "forgejo", "profile": "work", "host": "codeberg.org" }));
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), op);
        let answer = IntegrationResult::GitToken { token: SecretString::new("gitea-secret-value") };
        let printed = format!("{answer:?}");
        assert!(!printed.contains("gitea-secret-value") && printed.contains("redacted"), "{printed}");
        let wire = serde_json::to_value(&answer).unwrap();
        assert_eq!(wire, serde_json::json!({ "kind": "git_token", "token": "gitea-secret-value" }));
        assert_eq!(serde_json::from_value::<IntegrationResult>(wire).unwrap(), answer);
        assert_eq!(GIT_TOKEN_SECRETS.map(|(id, _)| id), ["github", "gitlab", "forgejo"]);
    }

    #[test]
    fn vault_lease_ops_go_only_to_a_node_that_says_so_and_never_print_a_secret() {
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_VAULT_LEASE_FEATURE), "every node that opens a vault for a lease says so");
        assert!(crate::wire::known_features().contains(&INTEGRATION_VAULT_LEASE_FEATURE));
        let run = IntegrationRunSpec { integration_id: "bitwarden".into(), profile: "default".into(), program: "bw".into(), ..IntegrationRunSpec::default() };
        let unlock = IntegrationOp::VaultUnlock { run: run.clone(), vault_kind: VaultKind::Bitwarden, credential: SecretString::new("correct horse battery staple"), ttl_secs: 300, server: None };
        let fetch = IntegrationOp::VaultFetchItem { run: run.clone(), vault_kind: VaultKind::Bitwarden, item_name: "GitHub#password".into(), item_ref: None };
        let lock = IntegrationOp::VaultLock { run: run.clone(), vault_kind: VaultKind::OpenBao };
        for op in [&unlock, &fetch, &lock] {
            assert!(op.needs_vault_lease_feature(), "{op:?}");
            let wire = serde_json::to_value(op).unwrap();
            assert_eq!(&serde_json::from_value::<IntegrationOp>(wire).unwrap(), op);
        }
        let printed = format!("{unlock:?}");
        assert!(!printed.contains("correct horse"), "{printed}");
        assert_eq!(serde_json::to_value(&lock).unwrap()["vault_kind"], "openbao");
        let plain = IntegrationOp::Exec { run: run.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: BTreeMap::new() };
        assert!(!plain.needs_vault_lease_feature());
        assert!(serde_json::to_value(&plain).unwrap().get("ephemeral_secrets").is_none(), "an older node reads it as before");
        let leased = IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: BTreeMap::from([("CF_API_TOKEN".to_owned(), SecretString::new("cf-leased-value-123"))]) };
        assert!(leased.needs_vault_lease_feature());
        assert!(!format!("{leased:?}").contains("cf-leased-value-123"));
        let item = IntegrationResult::VaultItem { value: SecretString::new("hunter2-leased") };
        assert!(!format!("{item:?}").contains("hunter2"));
        let wire = serde_json::to_value(&item).unwrap();
        assert_eq!(wire, serde_json::json!({ "kind": "vault_item", "value": "hunter2-leased" }));
        assert_eq!(serde_json::from_value::<IntegrationResult>(wire).unwrap(), item);
        assert_eq!(serde_json::to_value(IntegrationResult::VaultUnlocked { expires_in_secs: 30 }).unwrap(), serde_json::json!({ "kind": "vault_unlocked", "expires_in_secs": 30 }));
        assert_eq!(VaultKind::of_integration(" OpenBao "), Some(VaultKind::OpenBao));
        assert_eq!(VaultKind::of_integration("1password"), None);
        assert_eq!((VaultKind::Bitwarden.session_env(), VaultKind::OpenBao.session_env()), ("BW_SESSION", "BAO_TOKEN"));
    }

    /// `#44663`: a proxied word naming a variable the run sets empty, as
    /// `$NAME`, `${NAME…` or `%NAME%` anywhere in it, any ASCII case, is
    /// found; a longer name, `${{ … }}`, an unclosed `%NAME`, a URL escape,
    /// a date format, `100%` and `$50` never are.
    #[test]
    fn a_word_naming_an_empty_variable_anywhere_in_it_is_found() {
        let empty = ["FOO_PAGER"];
        for bad in [
            ".$FOO_PAGER./etc/passwd",
            "a/.$FOO_PAGER./.$FOO_PAGER./etc/passwd",
            "--path=.$FOO_PAGER./x",
            "x$FOO_PAGER",
            "$$FOO_PAGER",
            "$FOO_PAGER",
            ".$foo_pager./x",
            ".${FOO_PAGER}./x",
            ".${foo_pager}./x",
            ".${FOO_PAGER-fallback}./x",
            ".${FOO_PAGER:-}./x",
            ".${FOO_PAGER:+x}./x",
            ".${FOO_PAGER#a}./x",
            ".%FOO_PAGER%./x",
            ".%foo_pager%.\\x",
            "a%X%FOO_PAGER%b",
            "$X%FOO_PAGER%",
        ] {
            let argv = v(&["read", "ok", bad]);
            assert_eq!(proxied_empty_env_ref(&argv, empty), Some(("FOO_PAGER", &argv[2])), "{bad}");
            // Wherever it stands: after `--` too.
            let argv = v(&["--", bad]);
            assert_eq!(proxied_empty_env_ref(&argv, empty).map(|(var, _)| var), Some("FOO_PAGER"), "{bad} after --");
        }
        for ok in [".$FOO_PAGER_EXTRA./x", ".${FOO_PAGER_EXTRA}./x", ".%FOO_PAGER_EXTRA%./x", "$50", "costs $50", "$.", "${}", "${{ FOO_PAGER }}", "%FOO_PAGER", "%C3%A9", "%Y/%m/%d", "100%", "FOO_PAGER", "$_FOO_PAGER", "%%FOO_PAGER", "^foo$", "{\"$gt\": 5}"] {
            assert_eq!(proxied_empty_env_ref(&v(&[ok]), empty), None, "{ok}");
        }
        // No empty variable: nothing is read; an empty name is none.
        assert_eq!(proxied_empty_env_ref(&v(&[".$FOO_PAGER./x"]), std::iter::empty()), None);
        assert_eq!(proxied_empty_env_ref(&v(&[".$FOO_PAGER./x", "$"]), [""]), None);
        // Only the empty variables count: a set one expands to itself.
        assert_eq!(proxied_empty_env_ref(&v(&[".$HOME./x", "%PATH%"]), empty), None);
        // The first word wins, and the first name given for one any case.
        let argv = v(&["${b_pager}", "$A_PAGER"]);
        assert_eq!(proxied_empty_env_ref(&argv, ["A_PAGER", "B_PAGER", "b_pager"]), Some(("B_PAGER", &argv[0])));
        let said = empty_env_ref_reason("FOO_PAGER");
        assert!(said.contains("`FOO_PAGER`") && said.contains("set empty"), "{said}");
    }

    /// `#44663`: the variables a run sets empty, as the hub reads them: the
    /// node's own order, so an empty default or profile value another
    /// layer sets over is none.
    #[test]
    fn the_variables_a_run_sets_empty_follow_the_nodes_order() {
        let map = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, val)| ((*k).to_owned(), (*val).to_owned())).collect::<BTreeMap<_, _>>();
        let run = IntegrationRunSpec { env_defaults: map(&[("GH_PAGER", ""), ("GH_PROMPT_DISABLED", "1")]), profile_env: map(&[("EMPTY_OPT", ""), ("GH_CONFIG_DIR", "{profile_dir}")]), ..IntegrationRunSpec::default() };
        assert_eq!(spec_empty_env_vars(&run), ["GH_PAGER", "EMPTY_OPT"]);
        assert!(spec_empty_env_vars(&IntegrationRunSpec::default()).is_empty());
        // A profile's value over a default, empty or not.
        let mut over = run.clone();
        over.profile_env.insert("GH_PAGER".into(), "less".into());
        assert_eq!(spec_empty_env_vars(&over), ["EMPTY_OPT"]);
        let mut still = run.clone();
        still.profile_env.insert("GH_PAGER".into(), String::new());
        assert_eq!(spec_empty_env_vars(&still), ["EMPTY_OPT", "GH_PAGER"], "once, as the profile's");
        // A profile folder, file or secret over either.
        for shadow in ["GH_PAGER", "EMPTY_OPT"] {
            let dirs = IntegrationRunSpec { profile_dirs: map(&[(shadow, "cache")]), ..run.clone() };
            let files = IntegrationRunSpec { profile_files: map(&[(shadow, "f.json")]), ..run.clone() };
            let secrets = IntegrationRunSpec { secret_envs: vec![shadow.to_owned()], ..run.clone() };
            for shadowed in [dirs, files, secrets] {
                assert!(!spec_empty_env_vars(&shadowed).contains(&shadow), "{shadow}: {shadowed:?}");
                assert_eq!(spec_empty_env_vars(&shadowed).len(), 1, "{shadow}");
            }
        }
        // A telemetry switch is always set.
        let baseline = IntegrationRunSpec { env_defaults: map(&[("DO_NOT_TRACK", "")]), profile_env: map(&[("DISABLE_TELEMETRY", "")]), ..IntegrationRunSpec::default() };
        assert!(spec_empty_env_vars(&baseline).is_empty());
    }

    /// Flighty's one-click sign-in (`itm_01MA50PFGAF2FQVRDQZ6010EBE`): the
    /// order names a closed source and the variable, never a path or a
    /// value; it goes only to a node that says the feature; the answer
    /// names what was kept and the account, never the token; and the
    /// owner's command is the hub's own, never kept for a replay.
    #[test]
    fn a_local_secret_import_names_a_source_never_a_path_or_a_value() {
        let op = IntegrationOp::ProfileSecretImport { integration_id: "dev.pill.flighty".into(), profile: "default".into(), source: LocalSecretSource::FlightyMacosApp, env: "FLIGHTY_TOKEN".into(), pattern: Some(r"^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$".into()) };
        let said = serde_json::to_value(&op).unwrap();
        assert_eq!((said["op"].as_str(), said["source"].as_str(), said["env"].as_str()), (Some("profile_secret_import"), Some("flighty_macos_app"), Some("FLIGHTY_TOKEN")));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), op);
        assert!(op.needs_local_secret_import_feature() && op.needs_profiles_v2_feature() && !op.needs_sandbox_feature());
        let bare = IntegrationOp::ProfileSecretImport { integration_id: "dev.pill.flighty".into(), profile: "work".into(), source: LocalSecretSource::FlightyMacosApp, env: "FLIGHTY_TOKEN".into(), pattern: None };
        assert!(serde_json::to_value(&bare).unwrap().get("pattern").is_none(), "no pattern: left out");
        for other in [IntegrationOp::ProfileSecretSet { integration_id: "x".into(), profile: "y".into(), secrets: SecretMap::default() }, IntegrationOp::PluginCheck { file: "/x".into() }] {
            assert!(!other.needs_local_secret_import_feature(), "{other:?}");
        }
        let newer: IntegrationOp = serde_json::from_value(json!({ "op": "profile_secret_import", "integration_id": "x", "profile": "y", "source": "some_other_app", "env": "X" })).unwrap();
        assert!(matches!(newer, IntegrationOp::ProfileSecretImport { source: LocalSecretSource::Unknown, .. }), "a newer hub's source is read as unknown, then refused");
        assert_eq!((LocalSecretSource::FlightyMacosApp.env(), LocalSecretSource::Unknown.env()), (Some("FLIGHTY_TOKEN"), None));
        let imported = IntegrationResult::SecretImported { saved: vec!["FLIGHTY_TOKEN".into()], account_label: Some("Ada Lovelace".into()) };
        let wire = serde_json::to_value(&imported).unwrap();
        assert_eq!(wire["kind"], "secret_imported");
        assert_eq!(serde_json::from_value::<IntegrationResult>(wire).unwrap(), imported);
        let unnamed = IntegrationResult::SecretImported { saved: vec!["FLIGHTY_TOKEN".into()], account_label: None };
        assert!(serde_json::to_value(&unnamed).unwrap().get("account_label").is_none());
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE));
        assert_eq!(INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE, "integration_local_secret_import");
        assert_eq!(PROFILE_SECRET_IMPORT_COMMAND, "integration.profile_secret_import");
        assert!(UNRECORDED_SETUP_COMMANDS.contains(&PROFILE_SECRET_IMPORT_COMMAND) && UNRECORDED_INTEGRATION_COMMANDS.contains(&PROFILE_SECRET_IMPORT_COMMAND));
    }

    /// A sign-in on a machine is named by a closed source, never a path; a
    /// newer hub's is read as unknown; and what comes back holds no secret,
    /// no path and no program's words.
    #[test]
    fn a_local_signin_names_a_closed_source_and_answers_in_closed_words() {
        let detect = IntegrationOp::LocalSigninDetect { integration_id: "github".into(), source: LocalSigninSource::GithubLocalConfig };
        let said = serde_json::to_value(&detect).unwrap();
        assert_eq!(said, json!({ "op": "local_signin_detect", "integration_id": "github", "source": "github_local_config" }));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), detect);
        let run = IntegrationRunSpec { integration_id: "cloudflare".into(), profile: "work".into(), program: "cf".into(), argv: vec!["auth".into(), "whoami".into()], ..IntegrationRunSpec::default() };
        let adopt = IntegrationOp::ProfileLocalSigninAdopt { run, source: LocalSigninSource::CloudflareLocalConfig, timeout_ms: 60_000, expect_json: [("tokenValid".to_owned(), json!(true))].into(), attempt: "press-0001".into() };
        let said = serde_json::to_value(&adopt).unwrap();
        assert_eq!((said["op"].as_str(), said["source"].as_str()), (Some("profile_local_signin_adopt"), Some("cloudflare_local_config")));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), adopt);
        let cancel = IntegrationOp::ProfileLocalSigninCancel { integration_id: "cloudflare".into(), profile: "work".into(), attempt: "press-0001".into() };
        let said = serde_json::to_value(&cancel).unwrap();
        assert_eq!(said, json!({ "op": "profile_local_signin_cancel", "integration_id": "cloudflare", "profile": "work", "attempt": "press-0001" }));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), cancel);
        for op in [&detect, &adopt, &cancel] {
            assert!(op.needs_local_signin_adopt_feature() && !op.needs_local_secret_import_feature());
        }
        for (attempt, ok) in [("press-0001", true), ("0123456789abcdef0123456789abcdef", true), ("", false), ("short", false), ("../../etc/passwd", false), (&*"a".repeat(65), false)] {
            assert_eq!(local_signin_attempt_ok(attempt), ok, "{attempt}");
        }
        assert!(adopt.needs_profiles_v2_feature() && adopt.needs_runtime_v3_feature());
        assert!(!IntegrationOp::PluginCheck { file: "/x".into() }.needs_local_signin_adopt_feature());
        let newer: IntegrationOp = serde_json::from_value(json!({ "op": "local_signin_detect", "integration_id": "x", "source": "/etc/passwd" })).unwrap();
        assert!(matches!(newer, IntegrationOp::LocalSigninDetect { source: LocalSigninSource::Unknown, .. }));
        for (kind, back) in [
            ("local_signin_detected", IntegrationResult::LocalSigninDetected { found: true, account_hint: Some("jane".into()), detail: Some(LocalSigninDetail::Temporary) }),
            ("local_signin_adopted", IntegrationResult::LocalSigninAdopted { adopted: false, saved: Vec::new(), account_label: None, fault: Some(LocalSigninFault::CheckFailed) }),
            ("local_signin_cancelled", IntegrationResult::LocalSigninCancelled { stopped: true }),
        ] {
            let wire = serde_json::to_value(&back).unwrap();
            assert_eq!(wire["kind"], kind);
            assert_eq!(serde_json::from_value::<IntegrationResult>(wire).unwrap(), back);
        }
        assert_eq!(serde_json::from_value::<LocalSigninFault>(json!("a_newer_one")).unwrap(), LocalSigninFault::Unknown);
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE));
        assert!(crate::features::PRODUCT_FEATURES.iter().any(|feature| feature.id == LOCAL_SIGNIN_ADOPT_PRODUCT_FEATURE && feature.stage == crate::features::FeatureStage::Stable));
        for command in [LOCAL_SIGNIN_DETECT_COMMAND, PROFILE_LOCAL_SIGNIN_ADOPT_COMMAND, PROFILE_LOCAL_SIGNIN_CANCEL_COMMAND] {
            assert!(UNRECORDED_SETUP_COMMANDS.contains(&command) && UNRECORDED_INTEGRATION_COMMANDS.contains(&command), "{command}");
        }
    }

    #[test]
    fn every_local_signin_source_is_one_built_ins() {
        let mut ids = std::collections::BTreeSet::new();
        for source in LocalSigninSource::ALL {
            let id = source.integration_id().unwrap();
            assert!(ids.insert(id), "{id} twice");
            assert_eq!(LocalSigninSource::of_integration(id), Some(source));
            assert!(!source.label().is_empty());
            assert!(source.sealed_envs().iter().all(|name| env_name_ok(name) && !env_reserved(name)));
        }
        assert!(LocalSigninSource::Unknown.integration_id().is_none() && !LocalSigninSource::Unknown.adopts() && !LocalSigninSource::DiaLocalApp.adopts());
        assert_eq!(LocalSigninSource::of_integration("flighty"), None);
    }

    #[test]
    fn a_local_signins_account_is_a_name_or_an_address_never_a_token_or_a_path() {
        for (raw, shown) in [("  octo\u{202E}cat ", Some("octo cat")), ("jane.doe@mail.example.com", Some("jane.doe@mail.example.com")), ("Ada Lovelace", Some("Ada Lovelace"))] {
            assert_eq!(local_signin_account(raw).as_deref(), shown, "{raw:?}");
        }
        for raw in ["", " \n", "eyJhbGciOi", "aaa.bbb.ccc", "/home/jane", "C:\\Users\\jane", "gho_0123456789012345678901234567890123456789", &"a b".repeat(60)] {
            assert_eq!(local_signin_account(raw), None, "{raw:?}");
        }
    }

    /// F9 (NI-W4): the one check of a vault's server, the hub's and the
    /// node's.
    #[test]
    fn a_vault_server_is_a_plain_https_address() {
        for fine in ["https://vault.bitwarden.eu", "HTTPS://vault.example.com/", "https://vault.example.com:8443/base", "https://[2001:db8::1]:443", "https://vault"] {
            assert_eq!(vault_server_check(fine), Ok(()), "{fine}");
        }
        let long = format!("https://x.example/{}", "a".repeat(URL_MOST));
        for bad in [
            "", "https://", "http://vault.example", "-https://x", "vault.bitwarden.eu", "https://a b", "https://x\n--raw", "https:///path", "https://user:pw@vault.example", "https://vault.example@evil.example",
            "https://vault.example/?x=1", "https://vault.example/#x", "https://vault.example:0", "https://vault.example:99999", "https://vault.example:", "https://:443", "https://a..b", "https://-a.example",
            "https://vault.example\\evil", "https://[::1", "https://[::1]x", "https://ex\u{e4}mple.com", long.as_str(),
        ] {
            assert!(vault_server_check(bad).is_err(), "{bad}");
        }
        assert!(same_vault_server("https://Vault.example/", "https://vault.example"));
        assert!(!same_vault_server("https://vault.example/a", "https://vault.example"));
    }

    /// F3 (NI-W4): every variable the node would refuse a leased value in,
    /// in any case, so the hub refuses it before the lease is spent.
    #[test]
    fn a_leased_value_never_goes_where_the_run_sets_something() {
        let run = IntegrationRunSpec {
            secret_envs: vec!["KEPT_TOKEN".into()],
            file_secret_envs: vec!["FILE_TOKEN".into()],
            required_secret_envs: vec!["NEEDED_TOKEN".into()],
            profile_env: [("PROFILE_X".to_owned(), "1".to_owned())].into(),
            env_defaults: [("DEFAULT_X".to_owned(), "1".to_owned())].into(),
            profile_dirs: [("DIR_X".to_owned(), Default::default())].into(),
            profile_files: [("FILE_X".to_owned(), Default::default())].into(),
            ..IntegrationRunSpec::default()
        };
        for name in ["KEPT_TOKEN", "kept_token", "FILE_TOKEN", "NEEDED_TOKEN", "PROFILE_X", "DEFAULT_X", "Default_X", "DIR_X", "FILE_X", "PATH", "HOME", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "PILL_ANY"] {
            assert!(ephemeral_env_reserved(&run, name), "{name}");
        }
        assert!(!ephemeral_env_reserved(&run, "CLOUDFLARE_API_TOKEN"));
    }

    /// `#62999`: nor in a setting the program reads and the run leaves
    /// unset: it could send the run's own kept key elsewhere. A credential of
    /// the program's own, and a name that is none of its, are taken.
    #[test]
    fn a_leased_value_never_steers_the_program_it_is_given_to() {
        let run = |id: &str, program: &str, kept: &str| IntegrationRunSpec { integration_id: id.into(), program: program.into(), secret_envs: vec![kept.into()], ..IntegrationRunSpec::default() };
        for (id, program, kept, steers) in [
            ("stripe", "stripe", "STRIPE_API_KEY", &["STRIPE_CLI_UNIX_SOCKET", "stripe_cli_unix_socket", "STRIPE_DEVICE_NAME"][..]),
            ("dev.pill.bigcapital", "bigcapital", "BIGCAPITAL_API_KEY", &["BIGCAPITAL_ORGANIZATION_ID", "BIGCAPITAL_BASE_URL"][..]),
            ("dev.pill.edgartools", "edgartools", "OTHER_KEY", &["EDGAR_IDENTITY", "EDGARTOOLS_CACHE"][..]),
            ("github", "/opt/bin/gh", "GH_TOKEN", &["GH_HOST", "GITHUB_API_URL"][..]),
            ("google-cloud", "gcloud", "CLOUDSDK_AUTH_ACCESS_TOKEN", &["CLOUDSDK_API_ENDPOINT_OVERRIDES_STORAGE", "GCLOUD_PROJECT"][..]),
            // Another tool's name, read all the same: its kept Google token
            // goes to whatever `FIRESTORE_URL` says.
            ("dev.pill.firebase", "firebase", "FIREBASE_TOKEN", &["FIRESTORE_URL", "FIREBASE_USER", "GOOGLE_APPLICATION_CREDENTIALS"][..]),
        ] {
            let run = run(id, program, kept);
            for name in steers.iter().chain(&["AWS_ENDPOINT_URL", "GIT_DIR", "GIT_PAGER", "OPENSSL_CONF", "KUBECONFIG", "DOCKER_HOST", "DATABASE_URL", "openssl_conf"]) {
                assert!(ephemeral_env_reserved(&run, name), "{id}: {name}");
            }
            for name in ["LEASED_VALUE", "NEW_PASSWORD", "DB_USER", "OTHER_API_KEY", "SMTP_LOGIN", "VALUE"] {
                assert!(!ephemeral_env_reserved(&run, name), "{id}: {name}");
            }
        }
        let cloudflare = IntegrationRunSpec { integration_id: "cloudflare".into(), program: "cf".into(), ..IntegrationRunSpec::default() };
        for (name, taken) in [("CLOUDFLARE_API_TOKEN", true), ("CF_API_KEY", true), ("CLOUDFLARE_BASE_URL", false), ("CLOUDFLARE_COMPAT", false), ("CLOUDFLARE_ACCOUNT_ID", false)] {
            assert_eq!(!ephemeral_env_reserved(&cloudflare, name), taken, "{name}");
        }
    }

    /// Wave 4C (`itm_01MACF5FHAGMHZMXFQ89ATHBZS`): macOS is asked by an
    /// order of its own and a pane is one of a closed list, never an
    /// address; both only to a node that says the feature; a probe is
    /// neither; and the owner's command is never kept for a replay.
    #[test]
    fn a_privacy_pane_is_one_of_a_closed_list_and_goes_only_to_a_node_that_says_it() {
        for (pane, word) in [(LocalPermissionPane::Calendars, "calendars"), (LocalPermissionPane::Reminders, "reminders"), (LocalPermissionPane::FullDiskAccess, "full_disk_access"), (LocalPermissionPane::Automation, "automation")] {
            let op = IntegrationOp::OpenPrivacyPane { pane };
            let said = serde_json::to_value(&op).unwrap();
            assert_eq!(said, json!({ "op": "open_privacy_pane", "pane": word }));
            assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), op);
            assert!(op.needs_local_permission_native_feature() && !op.needs_profiles_v2_feature() && !op.needs_sandbox_feature());
        }
        for other in ["x-apple.systempreferences:com.apple.preference.security?Privacy_Camera", "/Applications/Calculator.app", "camera", "Calendars", "unknown", ""] {
            let read: IntegrationOp = serde_json::from_value(json!({ "op": "open_privacy_pane", "pane": other })).unwrap();
            assert_eq!(read, IntegrationOp::OpenPrivacyPane { pane: LocalPermissionPane::Unknown }, "{other:?} names no pane");
        }
        let ask = IntegrationOp::LocalPermissionAsk { integration_id: "apple-calendar".into() };
        let said = serde_json::to_value(&ask).unwrap();
        assert_eq!(said, json!({ "op": "local_permission_ask", "integration_id": "apple-calendar" }));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), ask);
        assert!(ask.needs_local_permission_native_feature());
        let probe: IntegrationOp = serde_json::from_value(json!({ "op": "probe", "run": IntegrationRunSpec::default(), "timeout_ms": 1 })).unwrap();
        assert!(!probe.needs_local_permission_native_feature(), "a check asks nothing, and goes to any node");
        for (result, wire) in [
            (IntegrationResult::LocalPermissionAsked { asked: true, reason: None }, json!({ "kind": "local_permission_asked", "asked": true })),
            (IntegrationResult::LocalPermissionAsked { asked: false, reason: Some("no".into()) }, json!({ "kind": "local_permission_asked", "asked": false, "reason": "no" })),
            (IntegrationResult::PrivacyPaneOpened { ok: true, reason: None }, json!({ "kind": "privacy_pane_opened", "ok": true })),
            (IntegrationResult::PrivacyPaneOpened { ok: false, reason: Some("no".into()) }, json!({ "kind": "privacy_pane_opened", "ok": false, "reason": "no" })),
        ] {
            assert_eq!(serde_json::to_value(&result).unwrap(), wire);
            assert_eq!(serde_json::from_value::<IntegrationResult>(wire).unwrap(), result);
        }
        assert_eq!(OPEN_PRIVACY_PANE_COMMAND, "integration.open_privacy_pane");
        assert!(UNRECORDED_SETUP_COMMANDS.contains(&OPEN_PRIVACY_PANE_COMMAND) && UNRECORDED_INTEGRATION_COMMANDS.contains(&OPEN_PRIVACY_PANE_COMMAND));
    }

    /// A profile's secrets copied on one machine: the order names variables,
    /// never a value, and only a node that says it is sent one; the owner's
    /// command is the hub's own, never kept for a replay.
    #[test]
    fn a_profile_secret_copy_names_variables_never_a_value() {
        let op = IntegrationOp::ProfileSecretCopy {
            from_integration: "emails".into(),
            from_profile: "work".into(),
            to_integration: "vdirsyncer".into(),
            to_profile: "icloud".into(),
            map: [("VDIRSYNCER_PASSWORD".to_owned(), "HIMALAYA_PASSWORD".to_owned())].into(),
        };
        let said = serde_json::to_value(&op).unwrap();
        assert_eq!(said, json!({ "op": "profile_secret_copy", "from_integration": "emails", "from_profile": "work", "to_integration": "vdirsyncer", "to_profile": "icloud", "map": { "VDIRSYNCER_PASSWORD": "HIMALAYA_PASSWORD" } }));
        assert_eq!(serde_json::from_value::<IntegrationOp>(said).unwrap(), op);
        assert!(op.needs_profile_secret_copy_feature() && op.needs_profiles_v2_feature() && !op.needs_sandbox_feature() && !op.needs_local_secret_import_feature());
        for other in [IntegrationOp::ProfileSecretSet { integration_id: "x".into(), profile: "y".into(), secrets: SecretMap::default() }, IntegrationOp::PluginCheck { file: "/x".into() }] {
            assert!(!other.needs_profile_secret_copy_feature(), "{other:?}");
        }
        assert!(crate::wire::WIRE_FEATURES.contains(&INTEGRATION_PROFILE_SECRET_COPY_FEATURE) && crate::wire::known_features().contains(&INTEGRATION_PROFILE_SECRET_COPY_FEATURE));
        assert_eq!(INTEGRATION_PROFILE_SECRET_COPY_FEATURE, "integration_profile_secret_copy");
        assert_eq!(PROFILE_IMPORT_COMMAND, "integration.profile_import");
        assert!(UNRECORDED_SETUP_COMMANDS.contains(&PROFILE_IMPORT_COMMAND) && UNRECORDED_INTEGRATION_COMMANDS.contains(&PROFILE_IMPORT_COMMAND));
    }

    /// A copy says both of its profiles, so it waits for a wipe of either: the
    /// one it writes as any order says its own, and the one it reads, which no
    /// other order has. A wipe says neither, or it would wait for itself.
    #[test]
    fn a_copy_names_the_profile_it_reads_beside_the_one_it_writes() {
        let copy = IntegrationOp::ProfileSecretCopy { from_integration: "emails".into(), from_profile: "a".into(), to_integration: "vdirsyncer".into(), to_profile: "b".into(), map: BTreeMap::new() };
        assert_eq!((copy.copies_from(), copy.profile_scope()), (Some(("emails", "a")), Some(("vdirsyncer", "b"))));
        let run = IntegrationRunSpec { integration_id: "emails".into(), profile: "work".into(), ..IntegrationRunSpec::default() };
        for (op, own) in [
            (IntegrationOp::ProfileSecretSet { integration_id: "emails".into(), profile: "work".into(), secrets: SecretMap::default() }, Some(("emails", "work"))),
            (IntegrationOp::OwnerStep { run, step: OwnerStep::Login, timeout_ms: 1, code: None }, Some(("emails", "work"))),
            (IntegrationOp::ProfileWipe { integration_id: "emails".into(), profile: "work".into() }, None),
        ] {
            assert_eq!((op.copies_from(), op.profile_scope()), (None, own), "{op:?}");
        }
    }
}
