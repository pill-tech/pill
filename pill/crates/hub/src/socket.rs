//! The way in for commands.
//!
//! One local socket. A caller sends one line of JSON and reads one line
//! back. Any command in the record's list can be sent on it as its caller,
//! the record can be read, a thread's pieces can be read, and the change
//! feed can be followed.
//!
//! Who a caller is: the socket's file is the hub's user's alone, and a
//! connection from any other user is closed. On top of that a caller shows
//! something only it holds. A member or an outside caller shows the hub's
//! local key, a file only the hub's user can read. A thread shows its
//! token, and so can speak only as itself.
//!
//! A thread's `command` and `read` here, by its token, are its tool calls,
//! made as its harness makes them (`Tools::run`): held to its tier, its
//! channels and the integrations it is offered, a sealed compartment's
//! read as an id that is not there. It names no rows to expect. So the
//! socket is never a way around what its tools let it do, for an agent
//! that finds its token (the key its harness is given for model requests)
//! and the socket's file, as a harness on the hub's own machine and user
//! could. A demo's seat shows the hub's local key, which speaks as the
//! member anyway: it is held to the record's rules, not to a tier.
//!
//! The local key is a file any program of the hub's user can read, so it
//! says less than a paired device's token does. Once an owner has a device
//! paired, a member shown by the local key alone may not put a device's
//! token in with no screen waiting (`device.pair`), turn a machine's remote
//! commands on or run a command on another machine, answer an ask or make a
//! standing approval ([`asks_a_device`]), change or use the Vault
//! ([`HELD_BY_NAME`]) or hand a kept secret on ([`uses_a_kept_secret`]), or
//! make another's messages arrive as the owner's, let a machine in, or widen
//! what threads, MCP servers or cards reach
//! (`SqliteStore::asks_for_a_device`). Nor does it read, list, search or send
//! on a file of any machine but the hub's own
//! ([`crate::registry::Machines`]). Those are done from a signed-in device,
//! whose commands come in by `clients` and never here. With no device paired
//! yet (a first launch, or after `pill-hub reset-devices`) all of it is open.
//!
//! What the terminal's setup and pairing screens (`pill`) do is open to the
//! local key all the same, by the owner's decision: make a pairing link, let
//! the screen that shows it in or turn it away, and choose how screens reach
//! the hub (`device.pair_link`, `device.approve_pairing`,
//! `device.deny_pairing`, `workspace.set_connection`). So a program of the
//! hub's user can pair a device of its own and do the rest from there: what
//! is held above stops a command sent here, not that. `SECURITY.md` says so,
//! and what keeps such a program out (a user of the hub's own).
//!
//! A query offered beside the commands (`pill_proto::reads`) is
//! `{"do":"read","as":…,"name":"board.read","args":{…}}`.
//!
//! A request:
//!
//! ```text
//! {"do":"command","as":{"kind":"member","member":"mem_…","key":"…"},
//!  "id":"…","name":"thread.send","args":{"thread":"thr_…","text":"…"}}
//! ```
//!
//! and its answer, `{"ok":true,"result":{…}}` or
//! `{"ok":false,"error":"…","rejected":{…}}`.
//!
//! What grows with the record is read a page at a time, never whole: a
//! workspace's history alone is gigabytes, and one answer holding it all
//! has taken the hub down. `events`, `rows`, `changes` and `follow` take a
//! `limit` ([`SOCKET_DEFAULT_LIMIT`] left out, [`SOCKET_MAX_LIMIT`] at the
//! most) and say `has_more`, with where the next page starts:
//!
//! - `events`: beside `result`, `next_rev` and `next_seq`, sent back as
//!   `rev` and `after_seq`.
//! - `rows`: beside `result`, `next_after`, sent back as `after`.
//! - `changes`: in `result`, `rev`, sent back as `rev`; `head_rev` is where
//!   the record is.
//! - `follow`: nothing to send back. Each page is a line of its own, one
//!   after another, until the caller has everything.
//!
//! A draft not sent (`composer_draft`) is its member's own screens' alone,
//! here as in the feed to clients: no other member, outside caller or seat
//! is given one, its key, whose it is, or a change or an event about it
//! ([`given_to`]). `rows` pages through the caller's own as if there were no
//! others. `changes`, `events` and `follow` leave out what is held back, but
//! their cursors (`rev`, `next_rev`, `next_seq`) are the whole record's and
//! run on past it, so a caller that goes on from one misses nothing of its
//! own: a page may hold fewer than `limit`, or none, and still say
//! `has_more`, and a gap may show that something was held back, never what
//! or whose.
//!
//! Nor is the name of an item the Vault password locks told here by the list
//! of what is kept or by its policy: `secrets` lists none, the workspace's row
//! leaves its policy out wherever it is read, and an event that one was set
//! says `locked` for its name and nothing of the command that set it
//! ([`NamesTold`]). Not every way to such a name is closed: a thread's own
//! token still lists them with `secrets.list`, to ask for the one it needs,
//! and another row may say one (a project's `sent.credentials`, an ask).

use std::net::SocketAddr;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pill_proto::command::{Expect, GitAccountAdd};
use pill_proto::{
    git_forge_of, registry, Actor, AnyRow, Applied, Change, Command, Device, EventKind, GitSignIn, IntegrationConnectionRow,
    IntegrationProfileRow, Member, MemberId, NodeId, Rejected, Revision, Routine, RoutineDoes, RoutineGate, RoutineWhen, RowKind, RowRef, Shown,
    SyncCollection, ThreadId, Workspace, WORKSPACE_KEY,
};
use pill_record::{device_holds, RecordStore, SqliteStore, StoreError, DEVICE_ONLY};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
#[cfg(unix)]
use tokio::net::UnixListener;
use tokio::sync::{mpsc, oneshot};

use crate::way_in::WayIn;

use crate::clock::Clock;
use crate::keys::vault_lock::NamesTold;
use crate::keys::Keys;
use crate::nodes::Nodes;
use crate::outbox::Outbox;
use crate::reads::built_on_heap;
use crate::record::Record;
use crate::registry::Machines;
use crate::runner::Msg;
use crate::tokens::Tokens;
use crate::tool_args::{clipped_escaped, from_args};
use crate::transcripts::Transcripts;

/// The longest `connection_refresh` waits on Tailscale's program, each of
/// whose answers has a bound of its own (`places`).
const REFRESH_WAIT: Duration = Duration::from_secs(30);
/// How long changes are gathered before a follower is sent them.
const FOLLOW_EVERY: Duration = Duration::from_millis(100);
/// The most pieces one request for a thread's list returns.
const MOST_PIECES: usize = 10_000;
/// How many events, rows or changes one answer holds when `limit` is left
/// out.
pub(crate) const SOCKET_DEFAULT_LIMIT: usize = 1_000;
/// The most events, rows or changes one answer may be asked for.
pub(crate) const SOCKET_MAX_LIMIT: usize = 5_000;

/// Who a caller says it is, and what it shows for it.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum As {
    Member { member: pill_proto::MemberId, key: String },
    Thread { token: String },
    Outside { name: String, key: String },
    /// A thread's seat, with the hub's local key: what a demo or a test
    /// seeds a board with. Only while `PILL_HUB_DEMO_SEATS=1`.
    Seat { thread: ThreadId, key: String },
    /// The hub's own seat, with the local key: what a demo or a test stages
    /// of the hub's own doing, and only the ask it raises for a payment
    /// provider's request (which no thread or member may raise), applied
    /// straight to the record ([`Socket::hub_seat_command`]). Only while
    /// `PILL_HUB_DEMO_SEATS=1`.
    HubSeat { key: String },
}

/// Whether the socket takes a thread's seat by its id and the local key.
///
/// The same switch lets a demo or a test do over the socket what asks for a
/// paired device ([`asks_a_device`], [`Shown::LocalKey`]): a caller that may take any thread's
/// seat is held back by nothing there. It is read from the hub's own
/// environment, never from a request, nothing Pill ships sets it, and a hub
/// that has it set says so in its log as it starts to listen.
pub(crate) fn seats_open() -> bool {
    std::env::var("PILL_HUB_DEMO_SEATS").is_ok_and(|v| v == "1")
}

/// What `actor`, let in here, showed the hub. A member showed the local key
/// and nothing more: a paired device's commands and reads come in by
/// `clients`. So did an outside caller, whose words are no better than a
/// member's sent the same way.
fn shown_by(actor: &Actor) -> Shown {
    match actor {
        Actor::Member { .. } | Actor::Outside { .. } if !seats_open() => Shown::LocalKey,
        _ => Shown::Unsaid,
    }
}

/// Why the local key alone is not enough, and what is. `data` is the hub's
/// folder, which the way back in is told.
fn paired_refused(data: &Path) -> String {
    format!("a device is already paired with this hub, so this is done in Pill on a signed-in device, not from this machine's command line. If every paired device is lost, stop the hub and run `pill-hub reset-devices --data \"{}\"`", data.display())
}

/// [`paired_refused`], for `name`: a device's token put in by hand has a way
/// that is open here, a pairing link.
fn refused_for(name: &str, data: &Path) -> String {
    let why = paired_refused(data);
    match name {
        "device.pair" => format!("{why}. To pair another device from here, make it a link: `pill-hub cmd device.pair_link '{{}}' --data \"{}\"`", data.display()),
        _ => why,
    }
}

/// Whether `command`, from a member shown by the local key alone, is one
/// that asks for a paired device while an owner has one: it would let its
/// sender in with nobody shown a screen waiting, let another machine's
/// commands run, or say yes in the member's name, now or from then on.
///
/// Pairing by a link and how screens reach the hub are not: the terminal's
/// screens do them here (`device.pair_link`, `device.approve_pairing`,
/// `device.deny_pairing`, `workspace.set_connection`; see the module's own
/// words for what that lets in).
///
/// What the record weighs itself, as it makes the change, is not here
/// (`reduce::direct`): what would let another speak as the owner, or widens
/// what is reached (asked here first all the same where a pasted key would
/// be kept, or a machine asked, before the record is: [`WEIGHED`]), a job, watcher, gate or script that may run on another
/// machine, the revoke of the last device
/// (`reduce::pairing::device_revoke`), and what a message sent with the
/// local key may have an agent do (`by_local_key`).
///
/// Nor may that key use a secret the hub keeps ([`uses_a_kept_secret`]).
fn asks_a_device(store: &SqliteStore, command: &Command) -> Result<bool, StoreError> {
    Ok(lets_in_or_says_yes(command) || uses_a_kept_secret(store, command)?)
}

/// [`asks_a_device`], but for the secrets.
fn lets_in_or_says_yes(command: &Command) -> bool {
    match command {
        Command::DevicePair(_) => true,
        // `ask.answer`, and the two other commands that answer an ask.
        Command::AskAnswer(_) | Command::AskAnswerMany(_) | Command::ThreadRespond(_) => true,
        Command::NodeRemoteCommandsConfigure(set) => set.enabled,
        // A standing approval answers asks before they are raised.
        Command::RuleAdd(_) | Command::RuleEdit(_) => pill_proto::sets_standing_rule(command),
        _ => false,
    }
}

/// Whether `command` has a secret the hub keeps handed to something of its
/// sender's choosing: named by its name to a provider, a channel, a forge, a
/// sandbox, a reader or a program; or, already given to one of those, sent on
/// to another address or another program than it was given for, or left where
/// another may be given it. Whoever sends it would read the value there, or
/// have it go where its owner never sent it. A value pasted with the command
/// is its sender's own, and is not one.
///
/// Those the record holds whatever they say (a model provider, an account,
/// pill-router, a Git account, an integration's profile: `reduce::direct`) are
/// not here.
fn uses_a_kept_secret(store: &SqliteStore, command: &Command) -> Result<bool, StoreError> {
    let named = |name: &str| !name.trim().is_empty();
    let some = |name: &Option<String>| name.as_deref().is_some_and(named);
    let of_a_forge = |row: &IntegrationProfileRow| row.git_config.is_some() || git_forge_of(&row.integration_id).is_some();
    Ok(match command {
        Command::DictationSetTranscription(a) => some(&a.key_ref),
        Command::TtsSetConfig(a) => some(&a.key_ref),
        // One the channel keeps already is read where none is given.
        Command::ChannelCheck(a) => a.channel.is_some() || a.secrets.iter().any(|secret| named(&secret.secret_ref)),
        // A forge profile's token goes to the profile's own forge, kept on
        // the hub or on its machine, under the profile's slug.
        // Removed, it frees its slug at once, and its machine is asked to
        // forget the token only after, if it is there to be asked: a profile
        // added under that slug at the forge's own address would be given it.
        Command::IntegrationProfileRemove(a) => store.find::<IntegrationProfileRow>(a.profile.as_str())?.is_some_and(|row| of_a_forge(&row)),
        Command::IntegrationDisconnect(a) => match store.find::<IntegrationConnectionRow>(a.connection.as_str())? {
            Some(connection) => {
                git_forge_of(&connection.integration_id).is_some() || store.integration_profiles_of(&connection.integration_id)?.iter().any(of_a_forge)
            }
            None => false,
        },
        // It takes the profile made for it, whose machine is asked to forget
        // its token only after, or takes its own address back from one there
        // was already, which is then at the forge's own.
        Command::GitAccountRemove(a) => {
            store.all::<IntegrationProfileRow>()?.iter().any(|row| row.git_config.as_ref().and_then(|git| git.legacy_git_account.as_ref()) == Some(&a.git_account))
        }
        Command::SandboxProviderAdd(a) => some(&a.credential),
        Command::SandboxProviderUpdate(a) => some(&a.credential),
        Command::ConnectionMake(a) => some(&a.credential),
        Command::ConnectionUpdate(a) if named(&a.reader) || a.reader_text.is_some() || a.backend.is_some() || a.runs_on.is_some() => {
            store.find::<pill_proto::Connection>(a.connection.as_str())?.is_some_and(|row| some(&row.credential))
        }
        // Its command is given them, on the hub's own machine or in a cloud
        // sandbox.
        Command::JobStart(a) => !a.secrets.is_empty(),
        Command::RoutineCreate(a) => programs_given_secrets(&a.when, &a.does, a.gate.as_ref()),
        // As it would be: another script put in the place of one that is
        // given them has them too. Its name, its note and its settings
        // change nothing of that.
        Command::RoutineUpdate(a) if a.when.is_some() || a.does.is_some() || a.gate.is_some() => match store.find::<Routine>(a.routine.as_str())? {
            Some(row) => programs_given_secrets(a.when.as_ref().unwrap_or(&row.when), a.does.as_ref().unwrap_or(&row.does), a.gate.as_ref().unwrap_or(&row.gate).as_ref()),
            None => false,
        },
        _ => false,
    })
}

/// Whether a routine's watcher, script or gate is given a kept secret.
fn programs_given_secrets(when: &RoutineWhen, does: &RoutineDoes, gate: Option<&RoutineGate>) -> bool {
    matches!(when, RoutineWhen::Watch(watch) if !watch.env_keys.is_empty() || !watch.env_secrets.is_empty())
        || matches!(does, RoutineDoes::Script { env_keys, env_secrets, .. } if !env_keys.is_empty() || !env_secrets.is_empty())
        || gate.is_some_and(|gate| !gate.env_keys.is_empty() || !gate.env_secrets.is_empty())
}

/// Whether a read has the hub send a kept secret to an address its sender
/// names: `git.verify` of a Git secret, to the forge it is given. The only
/// one that does. Read as the read itself is: one that cannot be, it refuses.
fn reads_with_a_kept_secret(name: &str, args: &Value) -> bool {
    if name != "git.verify" {
        return false;
    }
    let Ok(asked) = serde_json::from_value::<GitAccountAdd>(args.clone()) else { return false };
    matches!(&asked.sign_in, GitSignIn::App { secret_ref, .. } if !secret_ref.trim().is_empty()) && asked.token.as_ref().is_none_or(|token| token.0.trim().is_empty())
}

/// The commands [`asks_a_device`] is about, and those the record holds to a
/// device itself that are asked here first too
/// ([`SqliteStore::asks_for_a_device`]: those that keep a pasted key, or ask
/// a machine something, before the record sees them), by name: any other is
/// sent on without a look at the record.
pub(crate) const WEIGHED: &[&str] = &[
    "device.pair",
    "ask.answer",
    "ask.answer_many",
    "thread.respond",
    "node.remote_commands_configure",
    "rule.add",
    "rule.edit",
    "assistant.contact.add_owner_line",
    "assistant.contact.approve",
    "assistant.contact.update",
    "assistant.policy.set_unknown",
    "assistant.audit.undo",
    "contact.update",
    "channel.add",
    "channel.update",
    "channel.pair_start",
    "plugin.update",
    // Its secrets are kept, or its host is asked, before the record is.
    "mcp_server.add",
    "mcp_server.update",
    "mcp_server.test",
    // Its key is kept and its program run by the hub.
    "plugin.attach",
    "sandbox_provider.add",
    // Its page is read from a file and kept, and its machine is asked about
    // its actions (`before_publish`).
    "sidebar_page.upsert",
    // Its reader's text is kept.
    "connection.make",
    "connection.update",
    // Named with them: its machine is asked by the check the record starts.
    "connection.test",
    // Its sign-in is let go, or its profiles read and marked, before the
    // record is told.
    "integration.connect",
    "integration.set_access",
    "integration.update",
    // Its files are kept.
    "skill.create",
    "skill.put_files",
    // Its files are put back on its machine.
    "thread.rewind",
    // They use a kept secret, or may ([`uses_a_kept_secret`]), as some of
    // those above do too; or keep a pasted one, or try it at an address, before
    // the record is told.
    "account.add",
    "account.update",
    "api_provider.add",
    "api_provider.update",
    "channel.check",
    "dictation.set_transcription",
    "git_account.add",
    "git_account.remove",
    "git_account.update",
    "integration.disconnect",
    "integration.profile_add",
    "integration.profile_remove",
    "integration.profile_update",
    "job.start",
    "pill_router.connect",
    "pill_router.update",
    "provider.add",
    "routine.create",
    "routine.update",
    "sandbox_provider.update",
    "tts.set_config",
];

/// Commands held by their name, whatever their arguments, before any of
/// them is read or done: a refusal says nothing of what was sent, and no
/// secret in it is parsed or copied.
///
/// The hub's own, no record's (`integrations::UNRECORDED_COMMANDS`), that say
/// yes as the owner or act at a service as him: a render approved, or put
/// down whole as if it were; a pull request approved or merged, with the ask
/// that pins it answered; a cloud sandbox's screen, or the desktop a thread
/// drives, taken from its agent or handed back; Production rolled back; a vault unlocked for a
/// lease; a plugin of the owner's let be used by agents, or put in force as
/// its file says now; a sign-in a tool's own CLI keeps on a machine looked
/// for, used for a profile, or that use called off; a connected profile's
/// password or OAuth client copied to another integration's. And an
/// integration's setup, which runs its program on a machine or reads one
/// there, or keeps a sign-in: installed, checked, signed in to by any step,
/// its secrets set, cleared or brought over, a browser paired, a machine's
/// privacy settings opened, and a plugin of the owner's own read, added or
/// removed. (A thread's own call of one it may ask for is the typed command,
/// asked of the owner: `pill_proto::INTEGRATION_SETUP_ASKED`.)
///
/// The desktop app updated or restarted into its update, which stops this hub
/// and every turn on its machine, or held back from it.
///
/// And the Vault's, which the hub answers before the record is asked
/// (`WayIn::vault`): what changes a secret or who may use it, the Vault
/// password and what it unlocks (a no to an unlock too), a password
/// manager's sync, and a secret used, or a link made for one, as the owner,
/// whom no grant holds. A thread's own calls of these are not held here.
pub(crate) const HELD_BY_NAME: &[&str] = &[
    pill_proto::media_render::MEDIA_RENDER_APPROVE_COMMAND,
    pill_proto::media_render::MEDIA_RENDER_UPSERT_COMMAND,
    pill_proto::integrations_exec::PR_ACTION_COMMAND,
    pill_proto::SESSION_TAKEOVER_COMMAND,
    pill_proto::CUA_TAKEOVER_COMMAND,
    pill_proto::integrations_exec::WEB_DEPLOY_ROLLBACK_COMMAND,
    crate::desktop_control::RESTART_COMMAND,
    crate::desktop_control::UPDATE_COMMAND,
    crate::desktop_control::CANCEL_COMMAND,
    pill_proto::integrations_exec::SECRET_LEASE_UNLOCK_COMMAND,
    crate::integrations::PLUGIN_APPROVE_COMMAND,
    crate::integrations::PLUGIN_UPDATE_COMMAND,
    crate::integrations::LOCAL_SIGNIN_DETECT_COMMAND,
    crate::integrations::LOCAL_SIGNIN_ADOPT_COMMAND,
    crate::integrations::LOCAL_SIGNIN_CANCEL_COMMAND,
    pill_proto::integrations_exec::PROFILE_IMPORT_COMMAND,
    crate::integrations::INSTALL_COMMAND,
    crate::integrations::TEST_COMMAND,
    crate::integrations::SECRET_SET_COMMAND,
    crate::integrations::SECRET_CLEAR_COMMAND,
    crate::integrations::SECRET_IMPORT_COMMAND,
    crate::integrations::OWNER_STEP_COMMAND,
    crate::integrations::OWNER_STEP_START_COMMAND,
    crate::integrations::OWNER_STEP_POLL_COMMAND,
    crate::integrations::OWNER_STEP_INPUT_COMMAND,
    crate::integrations::OWNER_STEP_CANCEL_COMMAND,
    crate::integrations::PAIR_COMMAND,
    crate::integrations::OPEN_PRIVACY_PANE_COMMAND,
    crate::integrations::PLUGIN_CHECK_COMMAND,
    crate::integrations::PLUGIN_ADD_COMMAND,
    crate::integrations::PLUGIN_REMOVE_COMMAND,
    pill_proto::integrations_exec::REMOTE_MCP_OAUTH_START_COMMAND,
    pill_proto::integrations_exec::REMOTE_MCP_OAUTH_POLL_COMMAND,
    pill_proto::integrations_exec::REMOTE_MCP_OAUTH_FINISH_COMMAND,
    pill_proto::integrations_exec::REMOTE_MCP_OAUTH_CANCEL_COMMAND,
    "secret.save",
    "secret.delete",
    "secret.set_policy",
    "secret.restore_version",
    "secret.set_owner",
    "secret.card_fill",
    "secret.login_fill",
    "secret.totp_code",
    "secret.intake_link",
    "vault.password_enable",
    "vault.password_change",
    "vault.password_disable",
    "vault.password_set_options",
    "vault.settings_unlock",
    "vault.unlock_for_ask",
    "vault.replace_secret_for_ask",
    "vault.source_probe",
    "vault.source_add",
    "vault.source_update",
    "vault.source_delete",
    "vault.source_sync",
    "vault.conflict_resolve",
    "vault.item_retake",
];

pub(crate) struct Socket {
    pub clock: Arc<dyn Clock>,
    pub record: Record,
    pub transcripts: Transcripts,
    pub keys: Arc<Keys>,
    pub tokens: Arc<Tokens>,
    pub nodes: Nodes,
    pub outbox: Outbox,
    pub gateway: Option<Arc<crate::gateway::Kept>>,
    pub runner: mpsc::UnboundedSender<Msg>,
    pub node_address: SocketAddr,
    pub started: Instant,
    /// Where every command goes in.
    pub way: Arc<WayIn>,
    pub tools: Arc<crate::tools::Tools>,
    pub clients: Option<Arc<crate::clients::Clients>>,
    pub local: Option<Arc<crate::local::LocalNode>>,
    pub past: Arc<crate::past::Past>,
    /// What writes Memory's answers (`recall.ask`).
    pub decider: Arc<crate::decisions::Decider>,
    pub setup: Arc<crate::setup::Setup>,
    pub usage: Arc<crate::usage::Requests>,
    /// What the hub's start puts right on tasks of its own: `settle` waits
    /// for it, as [`crate::Hub::settle`] does.
    pub sweeps: crate::Sweeps,
    /// Routines' programs on nodes, settled with the rest.
    pub routines: Arc<crate::routines::Routines>,
    /// The hub's folder, as a refusal names it ([`paired_refused`]).
    pub data: PathBuf,
}

/// All a thread asks of the hub's socket: its commands, the reads kept to
/// what it may see, the lists of commands, reads and settings, and its own
/// model requests. Everything else (the record whole, the live feed, a
/// transcript, the gateway, devices, nodes, status, the tools of another
/// thread) is a member's, refused before it is looked at.
pub(crate) const THREAD_VERBS: &[&str] = &["command", "read", "reads", "commands", "settings", "requests"];

/// Why a command with `expect` from anyone but a member is refused; the
/// record says the same in its `apply`. It names no row.
pub(crate) const EXPECT_REFUSED: &str = "`expect` is a member's: send the command without it";

/// Whether a caller is given a row, or an event about it, by the row's key:
/// a draft not sent, only to the member it is kept for, whom its key names
/// first (`pill_proto::composer_draft_key`), as `pill_sync` sends one. The
/// key alone tells: a draft that is gone has no more than that, and one let
/// go with its thread is so by whoever removed the thread.
fn given_to(actor: &Actor, row: &RowRef) -> bool {
    row.kind != RowKind::ComposerDraft || matches!(actor, Actor::Member { member } if pill_proto::composer_draft_is_of(&row.id, member))
}

/// Whether a thread may ask the socket for `verb`.
pub(crate) fn thread_may_ask(verb: &str) -> bool {
    THREAD_VERBS.contains(&verb)
}

fn thread_refused(verb: &str) -> Value {
    no(format!("`{verb}` is not a thread's: a thread reads with `read` (`record.rows` and its tools' other reads) and changes with `command`, each held to its tools"))
}

fn ok(result: impl serde::Serialize) -> Value {
    json!({ "ok": true, "result": result })
}

fn no(error: impl Into<String>) -> Value {
    json!({ "ok": false, "error": error.into() })
}

fn refused(rejected: &Rejected) -> Value {
    json!({ "ok": false, "error": rejected.to_string(), "rejected": rejected })
}

impl Socket {
    /// Listens on `path` and serves every connection until the task is
    /// dropped.
    #[cfg(unix)]
    pub(crate) fn listen(self, path: &Path) -> Result<tokio::task::JoinHandle<()>, String> {
        if seats_open() {
            eprintln!("pill-hub: PILL_HUB_DEMO_SEATS=1 is set, for a demo or a test alone: whoever holds this hub's local key speaks as any thread, and is held to no paired device");
        }
        // A socket file left by a hub that is gone.
        if path.exists() {
            if std::os::unix::net::UnixStream::connect(path).is_ok() {
                return Err(format!("{}: a hub is already listening there", path.display()));
            }
            let _ = std::fs::remove_file(path);
        }
        let listener = UnixListener::bind(path).map_err(|err| format!("{}: {err}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|err| format!("{}: {err}", path.display()))?;
        // The hub's own user, as the file's owner.
        let owner = std::fs::metadata(path).map_err(|err| format!("{}: {err}", path.display()))?.uid();
        let socket = Arc::new(self);
        Ok(tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                // Another user's process is not a local caller.
                if stream.peer_cred().map(|cred| cred.uid()).ok() != Some(owner) {
                    continue;
                }
                let socket = socket.clone();
                let (read, write) = stream.into_split();
                tokio::spawn(async move { socket.serve(read, write).await });
            }
        }))
    }

    /// Listens on Windows: a named pipe that only the hub's own user may
    /// open, from this machine alone, named in the file at `path`
    /// (`crate::win_os`), served until the task is dropped, which takes the
    /// file away. The pipe's DACL is what the peer's uid is on Unix.
    #[cfg(windows)]
    pub(crate) fn listen(self, path: &Path) -> Result<tokio::task::JoinHandle<()>, String> {
        if seats_open() {
            eprintln!("pill-hub: PILL_HUB_DEMO_SEATS=1 is set, for a demo or a test alone: whoever holds this hub's local key speaks as any thread, and is held to no paired device");
        }
        let mut listener = crate::win_os::PipeListener::bind(path).map_err(|err| format!("{}: {err}", path.display()))?;
        let socket = Arc::new(self);
        Ok(tokio::spawn(async move {
            loop {
                let Ok(pipe) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let socket = socket.clone();
                let (read, write) = tokio::io::split(pipe);
                tokio::spawn(async move { socket.serve(read, write).await });
            }
        }))
    }

    async fn serve<R, W>(self: Arc<Self>, read: R, mut write: W)
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let mut lines = Lines::new(read);
        loop {
            let line = match lines.next_line().await {
                Ok(Some(line)) => line,
                Ok(None) => return,
                // What is left of it is not read to find where it ends: said,
                // and the connection closed.
                Err(why) => {
                    if why.kind() == std::io::ErrorKind::InvalidData {
                        let _ = send(&mut write, &no(why.to_string())).await;
                    }
                    return;
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            let request: Value = match serde_json::from_str(&line) {
                Ok(request) => request,
                Err(err) => {
                    if send(&mut write, &no(format!("not JSON: {err}"))).await.is_err() {
                        return;
                    }
                    continue;
                }
            };
            let actor = match self.caller(request.get("as")).await {
                Ok(actor) => actor,
                Err(why) => {
                    if send(&mut write, &no(why)).await.is_err() {
                        return;
                    }
                    continue;
                }
            };
            // A thread asks only for what `THREAD_VERBS` names; the feed is
            // never its, so this comes before the connection becomes one.
            let verb = request["do"].as_str().unwrap_or("command");
            if matches!(actor, Actor::Thread { .. }) && !thread_may_ask(verb) {
                if send(&mut write, &thread_refused(verb)).await.is_err() {
                    return;
                }
                continue;
            }
            // The hub's demo seat never follows the feed: it raises one kind
            // of ask, or says what a profile's check found
            // (`hub_seat_command`), and nothing else.
            if matches!(actor, Actor::Hub) && verb != "command" {
                if send(&mut write, &no(format!("`{verb}` is not the hub seat's"))).await.is_err() {
                    return;
                }
                continue;
            }
            if verb == "follow" {
                let (rev, limit) = match revision_of(&request).and_then(|rev| Ok((rev, limit_of(&request)?))) {
                    Ok(asked) => asked,
                    Err(why) => {
                        if send(&mut write, &no(why)).await.is_err() {
                            return;
                        }
                        continue;
                    }
                };
                // The connection is the feed's from here on.
                self.follow(&actor, &request, rev, limit, &mut lines, &mut write).await;
                return;
            }
            let answer = self.answer(actor, &request).await;
            if send(&mut write, &answer).await.is_err() {
                return;
            }
        }
    }

    /// Who is calling. Nothing is done for a caller that cannot show what
    /// only it holds.
    async fn caller(&self, shown: Option<&Value>) -> Result<Actor, String> {
        let Some(shown) = shown else {
            return Err("`as` is missing: who is calling, and its key or token".into());
        };
        let shown: As = from_args(shown.clone()).map_err(|err| format!("`as`: {err}"))?;
        match shown {
            As::Member { member, key } => {
                if !self.keys.is_local_key(&key) {
                    return Err("that is not this hub's local key".into());
                }
                let id = member.clone();
                let row = self.record.read(move |store| store.find::<Member>(id.as_str())).await.map_err(|err| err.to_string())?;
                match row {
                    Some(row) if !row.revoked => Ok(Actor::Member { member }),
                    Some(_) => Err(format!("member {member} has been removed")),
                    None => Err(format!("member {member} does not exist")),
                }
            }
            As::Thread { token } => match self.tokens.caller(&token) {
                Some(thread) => Ok(Actor::Thread { thread }),
                None => Err("that token is no running thread's".into()),
            },
            As::Seat { thread, key } => {
                if !seats_open() {
                    return Err("a thread's seat is taken only while PILL_HUB_DEMO_SEATS=1".into());
                }
                if !self.keys.is_local_key(&key) {
                    return Err("that is not this hub's local key".into());
                }
                let id = thread.clone();
                match self.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.map_err(|err| err.to_string())? {
                    Some(_) => Ok(Actor::Thread { thread }),
                    None => Err(format!("thread {thread} does not exist")),
                }
            }
            As::HubSeat { key } => {
                if !seats_open() {
                    return Err("the hub's seat is taken only while PILL_HUB_DEMO_SEATS=1".into());
                }
                if !self.keys.is_local_key(&key) {
                    return Err("that is not this hub's local key".into());
                }
                Ok(Actor::Hub)
            }
            As::Outside { name, key } => {
                if !self.keys.is_local_key(&key) {
                    return Err("that is not this hub's local key".into());
                }
                if name.trim().is_empty() {
                    return Err("an outside caller has a name".into());
                }
                Ok(Actor::Outside { name })
            }
        }
    }

    async fn answer(&self, actor: Actor, request: &Value) -> Value {
        let verb = request["do"].as_str().unwrap_or("command");
        // Checked again here for any other way in to `answer`.
        if matches!(actor, Actor::Thread { .. }) && !thread_may_ask(verb) {
            return thread_refused(verb);
        }
        // A thread's command or read by its token is its tool call, nothing
        // wider. A seat (`PILL_HUB_DEMO_SEATS=1`, shown with the hub's local
        // key, which lets its holder speak as the member anyway) seeds a
        // demo or a test as the thread on the record's rules alone, so a
        // demo can stage what only a harness does (a helper's helper); it
        // still names no rows to expect.
        if let (Actor::Thread { thread }, "command" | "read") = (&actor, verb) {
            if request["as"]["kind"] == "thread" {
                return built_on_heap(|| self.as_tool(thread, verb == "read", request)).await;
            }
        }
        // The hub's demo seat: one command, and only straight to the record.
        if matches!(actor, Actor::Hub) {
            return match verb {
                "command" => match self.hub_seat_command(request).await {
                    Ok(applied) => ok(applied),
                    Err(rejected) => refused(&rejected),
                },
                _ => no(format!("`{verb}` is not the hub seat's: it raises a payment provider's ask or says what a profile's check found, and does nothing else")),
            };
        }
        match verb {
            "command" => match built_on_heap(|| self.command(actor.clone(), request)).await {
                Ok(mut applied) => {
                    // A thread removed lets every member's draft in it go.
                    self.hold_events(&actor, &mut applied.events);
                    ok(applied)
                }
                Err(rejected) => refused(&rejected),
            },
            "row" => {
                let Some(kind) = request["kind"].as_str().and_then(RowKind::parse) else {
                    return no("`kind` is not a kind of row");
                };
                let row = RowRef::new(kind, request["id"].as_str().unwrap_or_default());
                // As one that is not there.
                if !given_to(&actor, &row) {
                    return ok(None::<AnyRow>);
                }
                match self.record.read(move |store| store.row(&row)).await {
                    Ok(row) => ok(row.map(|row| self.current(row))),
                    Err(err) => no(err.to_string()),
                }
            }
            "rows" => {
                let Some(kind) = request["kind"].as_str().and_then(RowKind::parse) else {
                    return no("`kind` is not a kind of row");
                };
                let limit = match limit_of(request) {
                    Ok(limit) => limit,
                    Err(why) => return no(why),
                };
                let after = match &request["after"] {
                    Value::Null => None,
                    Value::String(id) => Some(id.clone()),
                    _ => return no("`after` is a row's id: the last page's `next_after`"),
                };
                // Drafts are kept in the order of their keys, a member's
                // together: read from the first of the caller's own, and one
                // past the page, which alone says whether more of them follow
                // (`more` would tell of another member's). No one else has
                // any.
                let drafts = kind == RowKind::ComposerDraft;
                let after = match &actor {
                    _ if !drafts => after,
                    Actor::Member { member } => after.max(Some(format!("{member}:"))),
                    _ => return json!({ "ok": true, "result": [], "has_more": false }),
                };
                let read = limit + usize::from(drafts);
                match self.record.read(move |store| store.rows_page(kind, after.as_deref(), read)).await {
                    Ok((mut rows, mut more)) => {
                        if drafts {
                            rows.retain(|row| given_to(&actor, &row.row_ref()));
                            more = rows.len() > limit;
                            rows.truncate(limit);
                        }
                        let next = rows.last().filter(|_| more).map(AnyRow::key);
                        let mut answer = ok(rows.into_iter().map(|row| self.current(row)).collect::<Vec<_>>());
                        answer["has_more"] = json!(more);
                        if let Some(next) = next {
                            answer["next_after"] = json!(next);
                        }
                        answer
                    }
                    Err(err) => no(err.to_string()),
                }
            }
            "changes" => {
                let limit = match limit_of(request) {
                    Ok(limit) => limit,
                    Err(why) => return no(why),
                };
                let rev = match revision_of(request) {
                    Ok(rev) => rev,
                    Err(why) => return no(why),
                };
                match self.page(FeedAt::from(rev), collections_of(request), false, limit).await {
                    Ok(page) => {
                        let page = self.held_for(&actor, page);
                        ok(json!({ "rev": page.changes_to, "changes": page.changes, "has_more": page.more_changes, "head_rev": page.head }))
                    }
                    Err(err) => no(err),
                }
            }
            "events" => {
                let limit = match limit_of(request) {
                    Ok(limit) => limit,
                    Err(why) => return no(why),
                };
                let after_seq = match &request["after_seq"] {
                    Value::Null => None,
                    given => match given.as_u64() {
                        Some(seq) => Some(seq),
                        None => return no("`after_seq` is an event's `seq`, a whole number: the last page's `next_seq`, with its `next_rev` as `rev`"),
                    },
                };
                if after_seq.is_some() && request["rev"].is_null() {
                    return no("`after_seq` needs the `rev` of the same event: the last page's `next_rev`");
                }
                let rev = match revision_of(request) {
                    Ok(rev) => rev,
                    Err(why) => return no(why),
                };
                match self.record.read(move |store| store.events_since_page(rev, after_seq, limit)).await {
                    Ok((mut events, more)) => {
                        // Where the page ended, whatever is held back of it.
                        let next = events.last().filter(|_| more).map(|last| (last.rev, last.seq));
                        self.hold_events(&actor, &mut events);
                        let mut answer = ok(events);
                        answer["has_more"] = json!(more);
                        if let Some((rev, seq)) = next {
                            answer["next_rev"] = json!(rev);
                            answer["next_seq"] = json!(seq);
                        }
                        answer
                    }
                    Err(err) => no(err.to_string()),
                }
            }
            "queue" => match self.record.read(|store| store.queue_order()).await {
                Ok(queue) => ok(queue),
                Err(err) => no(err.to_string()),
            },
            "thread" => {
                let Some(thread) = request["thread"].as_str().and_then(|id| ThreadId::parse(id).ok()) else {
                    return no("`thread` is not a thread's id");
                };
                let row = RowRef::new(RowKind::Thread, thread.to_string());
                match self.record.read(move |store| store.row(&row)).await {
                    Ok(row) => ok(json!({
                        "row": row.map(|row| self.current(row)),
                        "hub": self.transcripts.view(&thread).unwrap_or_default(),
                        // Whether its token is good for model requests now
                        // (`Tokens::turn_open`: the record's turn, a turn run
                        // ahead of the queue, or work its node holds that asks
                        // the model while the thread is not held), and the
                        // answer on its way.
                        "token_good": self.tokens.turn_open(&thread),
                        "arriving": self.gateway.as_ref().and_then(|gateway| gateway.feed().arriving_for(&thread)),
                    })),
                    Err(err) => no(err.to_string()),
                }
            }
            // A look at a pill-router before it is connected (Settings →
            // Harnesses): the member's alone, never a thread's and no tool's.
            // At the address given (pill-router on this machine where none
            // is), with the key given, if any: never the key the hub keeps
            // (`pill-router:key`), which goes to the connected address alone.
            // What it found is said back, never the key.
            "pill_router_probe" => {
                if !matches!(actor, Actor::Member { .. }) {
                    return no("looking at a pill-router before it is connected is a member's to do");
                }
                let given = request["url"].as_str().map(str::trim).filter(|url| !url.is_empty()).unwrap_or(crate::pill_router::DEFAULT_URL);
                let url = match pill_proto::api::check_pill_router_url(given) {
                    Ok(url) => url,
                    Err(why) => return no(why),
                };
                let key = request["api_key"].as_str().map(str::trim).filter(|key| !key.is_empty());
                let mut probed = crate::pill_router::probe(&url, key).await;
                probed.status.checked_at = self.clock.now();
                ok(json!({ "url": url, "status": probed.status, "models": probed.models }))
            }
            // A secret is put under a name, or taken away. Its value goes
            // in and never comes out: an account's row names it, and the
            // gateway asks for it by that name.
            "secret" => {
                if !matches!(actor, Actor::Member { .. }) {
                    return no("a secret is a member's to set");
                }
                // A paired device's alone once there is one, as `secret.save`
                // and `secret.delete` are ([`HELD_BY_NAME`]): refused before
                // its name or value is looked at.
                match self.a_device_holds(&actor).await {
                    Ok(false) => {}
                    Ok(true) => return no(paired_refused(&self.data)),
                    Err(why) => return no(why),
                }
                let Some(name) = request["name"].as_str().map(str::trim).filter(|name| !name.is_empty()) else {
                    return no("`name` is missing: the name the secret is kept under");
                };
                // The hub's own sign-in flows are kept under these names.
                if crate::oauth::reserved(name) {
                    return no(format!("names that begin `{}` are the hub's own: keep the secret under another name", crate::oauth::FLOW_PREFIX));
                }
                // pill-router's key is kept by its own commands alone, so
                // the hub takes each change up (and the record says whether
                // there is one): never put or dropped here.
                if crate::way_in::pill_router_reserved(name) {
                    return no("names that begin `pill-router:` are pill-router's key: paste or clear it in Settings → Harnesses → pill-router");
                }
                // A hosted MCP server's sign-in is the hub's to keep, renew
                // and forget: never put or dropped by name.
                if crate::remote_mcp::reserved(name) {
                    return no(format!("names that begin `{}` are hosted MCP servers' sign-ins, kept by the hub: sign in or out in Settings → Integrations", crate::remote_mcp::TOKEN_PREFIX));
                }
                // A password manager's own key is its source's, kept and let
                // go with it.
                if pill_proto::vault::source_secret_reserved(name) {
                    return no(format!("names that begin `{}` are password managers' keys, kept by the hub: connect or disconnect one in Settings \u{2192} Vault", pill_proto::vault::VAULT_SOURCE_SECRET_PREFIX));
                }
                // One the Vault password locks is let go, or written over,
                // only from Settings where the owner unlocked it. Asked with
                // the vault held, so a password set meanwhile locks it first
                // or finds it written.
                // Not read, it may be one.
                let unsealed = || match self.keys.try_vault_sealed(name)? {
                    true => Err(format!("`{name}` is locked by the Vault password: change it in Settings \u{2192} Vault")),
                    false => Ok(()),
                };
                let provider = pill_proto::vault::VaultProvider::of_name(name);
                // One under a password manager's names is let go here only
                // where no source has it (`keep_items`), as `secret.delete`
                // lets it go: its manager's names held until its policy is
                // gone too, so a pull that takes the name next is granted
                // nothing of it. A source's own is refused: dropped here
                // alone, its manager is owed no delete, and the next pull
                // brings it back.
                if request["drop"].as_bool() == Some(true) {
                    let gone = async {
                        let _names = crate::vault_sync::names_held(&self.keys, provider.into_iter().collect()).await;
                        if provider.is_some() && self.way.is_a_sources_item(name).await.map_err(|why| why.to_string())? {
                            return Err(format!("`{name}` is synced from a password manager: delete it in Settings \u{2192} Vault or in the password manager"));
                        }
                        let was = {
                            let _writing = self.way.vault_writing().await.map_err(|why| why.to_string())?;
                            unsealed()?;
                            self.keys.drop_secret(name)?
                        };
                        if provider.is_some() {
                            self.way.clear_policies_as_owner(&[name.to_owned()]).await;
                        }
                        Ok(was)
                    };
                    return match self.way.one_secret(name, Box::pin(gone)).await {
                        Ok(was) => ok(json!({ "name": name, "dropped": was })),
                        Err(err) => no(err),
                    };
                }
                let Some(value) = request["value"].as_str().filter(|value| !value.is_empty()) else {
                    return no("`value` is missing: the secret itself");
                };
                // As one kept in the vault: with a Vault password on, locked
                // with the rest unless it is the hub's own.
                //
                // Under a password manager's names, only over one that is no
                // source's any more, as `secret.save` has it (`name_checked`):
                // written over here alone, a source's item would still be told
                // as synced, with nothing owed to its manager. Asked with the
                // names held until it is written, so no pull takes one first.
                let kept = async {
                    let _names = crate::vault_sync::names_held(&self.keys, provider.into_iter().collect()).await;
                    if provider.is_some() {
                        let of_a_source = self.keys.try_provenance(name)?.is_some_and(|prov| !prov.source_id.is_empty());
                        if of_a_source || !self.keys.secret_kept(name) {
                            return Err(format!("`{name}` is in a password manager's namespace: its items are kept by their source's sync. Change it in Settings \u{2192} Vault or in the password manager, or keep the secret under another name"));
                        }
                    }
                    let _writing = self.way.vault_writing().await.map_err(|why| why.to_string())?;
                    unsealed()?;
                    self.way.stale_policy_dropped(name).await.map_err(|why| why.to_string())?;
                    let infra = crate::reads::secret_infra_while_locked(&self.record, &self.keys).await?;
                    self.keys.put_typed_secret_as(name, value, self.clock.now(), None, &crate::keys::Typed::default(), false, infra.as_ref()).map(Option::unwrap_or_default)
                };
                match self.way.one_secret(name, Box::pin(kept)).await {
                    Ok(version) => ok(json!({ "name": name, "version": version })),
                    Err(err) => no(err),
                }
            }
            // What setup reads of a node's machine: the harnesses it
            // has, each one's own folder of sessions, how an install goes.
            // The cutover of a move: this hub is demoted and its folder
            // copied, with a manifest of sums, to `to`.
            "snapshot" => {
                if !matches!(actor, Actor::Member { .. }) {
                    return no("moving the hub is a member's to do");
                }
                let Some(to) = request["to"].as_str().filter(|t| !t.trim().is_empty()) else {
                    return no("name the folder to copy the hub into: `to`");
                };
                let places = &self.way.places;
                let drain = std::time::Duration::from_millis(places.config.move_drain_ms);
                let debounce = self.way.book.get().map(|book| book.engine());
                match crate::mobility::export(&self.record, &places.keys, debounce.as_deref(), &places.config.data, std::path::Path::new(to), &actor, drain).await {
                    Ok(done) => {
                        // Demoted: nothing more is let in or run here.
                        places.demote();
                        ok(done)
                    }
                    // Demoted, though the copy was not put in place (TEAR-W8-FU1
                    // P1-1): this hub is the hub no longer all the same, so its
                    // relay, nodes, channels and sweeps stop as on a success.
                    Err(why) => {
                        if self.record.is_demoted() {
                            places.demote();
                        }
                        no(why)
                    }
                }
            }
            // The node's last answer unless `fresh`, or there is none.
            "found" => {
                if !matches!(actor, Actor::Member { .. }) {
                    return no("what a machine has is a member's to ask");
                }
                let Some(Ok(node)) = request["node"].as_str().map(NodeId::parse) else {
                    return no("name the node: `node`");
                };
                // What is on another machine is a paired device's to look at,
                // and on any, the owner's.
                let machines = match self.machines(&actor).await {
                    Ok(machines) => machines.owners(&self.record, &actor).await,
                    Err(why) => Err(why),
                };
                if let Err(why) = machines.and_then(|machines| machines.allow(&node)) {
                    return no(self.with_the_way_back(why));
                }
                // The folders to look in for repositories: those the member
                // names now (first run), else those the projects send.
                let named: Option<Vec<String>> = request["folders"].as_array().map(|folders| folders.iter().filter_map(|f| f.as_str().map(str::to_owned)).collect());
                let fresh = request["fresh"].as_bool() == Some(true) || named.is_some();
                let folders = match named {
                    Some(folders) => folders,
                    None => self
                        .record
                        .read({
                            // Those on this machine, or on any: never one bound to another.
                            let on = node.clone();
                            move |store| Ok(store.all::<pill_proto::Project>()?.into_iter().flat_map(|p| p.settings.sent.folders).filter(|f| f.read_on(&on)).map(|f| f.path).collect::<Vec<String>>())
                        })
                        .await
                        .unwrap_or_default(),
                };
                let kept = if fresh { None } else { self.setup.last(&node) };
                let found = match kept {
                    Some(found) => found,
                    None => match self.setup.look(&self.outbox, &node, folders).await {
                        Ok(found) => found,
                        Err(err) => return no(err),
                    },
                };
                ok(self.setup.answer_known(&self.record, &node, found).await)
            }
            // Past sessions nodes have found: by words in their title or
            // first message, newest first.
            "sessions" => {
                if !matches!(actor, Actor::Member { .. }) {
                    return no("past sessions are a member's to look through");
                }
                let node = match request["node"].as_str().map(NodeId::parse) {
                    Some(Ok(node)) => Some(node),
                    Some(Err(_)) => return no("`node` is not a node's id"),
                    None => None,
                };
                let words = request["words"].as_str().unwrap_or_default().to_owned();
                let source = request["source"].as_str().map(str::to_owned);
                let limit = request["limit"].as_u64().unwrap_or(50).clamp(1, 1_000) as u32;
                let past = self.past.clone();
                match tokio::task::spawn_blocking(move || past.find(&words, node.as_ref(), source.as_deref(), limit)).await {
                    Ok(Ok(mut found)) => {
                        // Each with the thread that went on from it and what
                        // that thread said it did, over time.
                        crate::registry::enrich_sessions(&self.record, &mut found).await;
                        ok(found)
                    }
                    Ok(Err(err)) => no(err),
                    Err(err) => no(err.to_string()),
                }
            }
            // One past session, a page of it, read from its node.
            "session" => {
                if !matches!(actor, Actor::Member { .. }) {
                    return no("past sessions are a member's to read");
                }
                let Some((node, source, session)) = session_of(request) else {
                    return no("name the session: `node`, `source` and `session`");
                };
                let from = request["from"].as_u64().unwrap_or(0);
                let limit = request["limit"].as_u64().map(|limit| limit.min(u32::MAX as u64) as u32);
                // One another machine keeps is read there by a paired device,
                // and on any, by the owner.
                let machines = match self.machines(&actor).await {
                    Ok(machines) => machines.owners(&self.record, &actor).await,
                    Err(why) => Err(why),
                };
                if let Err(why) = machines.and_then(|machines| machines.allow(&node)) {
                    return no(self.with_the_way_back(why));
                }
                match self.past.read(&self.outbox, &node, &source, &session, from, limit).await {
                    Ok(page) => ok(json!({ "from": page.from, "entries": page.entries, "next": page.next })),
                    Err(err) => no(err),
                }
            }
            // Imported past sessions are Memory only: searched and read,
            // never gone on from as a live thread.
            "continue" => no("imported past sessions are memory only: they are searched and read (`recall.search`, `recall.read`), never continued"),
            "secrets" => {
                if !matches!(actor, Actor::Member { .. }) {
                    return no("the names of the secrets are a member's to read");
                }
                // The hub's own, never a member's secret to name: left out,
                // as the registry's read leaves them out. So is a profile's
                // secret staged for an ask, which that read marks as the
                // hub's (`hub_owned`) and this has no way to.
                let kept = self.keys.secret_names();
                // Asked once they are read: a password set meanwhile holds
                // back what it locks.
                let told = self.keys.names_told();
                let names: Vec<Value> = kept
                    .into_iter()
                    .filter(|(name, _)| !crate::way_in::never_listed(name) && !crate::way_in::staged_setup_secret(name))
                    // Locked by the Vault password, its name is told only
                    // where Settings is unlocked; which are not read, none is.
                    .filter(|(name, _)| told.tells(name))
                    .map(|(name, version)| json!({ "name": name, "version": version }))
                    .collect();
                ok(names)
            }
            // The records of model requests, newest first: sizes, times and
            // how each ended, never a request's or an answer's text. A
            // thread reads its own.
            "requests" => {
                let asked = match request["thread"].as_str() {
                    Some(id) => match ThreadId::parse(id) {
                        Ok(thread) => Some(thread),
                        Err(_) => return no("`thread` is not a thread's id"),
                    },
                    None => None,
                };
                // A thread reads its own requests and no other's.
                let thread = match &actor {
                    Actor::Member { .. } => asked,
                    Actor::Thread { thread } if asked.as_ref().is_none_or(|asked| asked == thread) => Some(thread.clone()),
                    _ => return no("another thread's requests are a member's to read"),
                };
                let Some(gateway) = &self.gateway else {
                    return no("this hub keeps no gateway for model requests");
                };
                let limit = request["limit"].as_u64().unwrap_or(100) as usize;
                let feed = gateway.feed().clone();
                let read = tokio::task::spawn_blocking(move || feed.requests().read(thread.as_ref(), limit)).await;
                match read {
                    Ok(Ok(records)) => ok(records),
                    Ok(Err(err)) => no(err),
                    Err(err) => no(err.to_string()),
                }
            }
            // The usage dashboard, as a client asks for it
            // (`Wanted::UsageDashboard`), and the usage settings and
            // rebuild: `pill-hub usage`.
            "usage" => {
                let Actor::Member { member } = &actor else {
                    return no("usage is a member's to read");
                };
                // Any member reads; only the owner changes the settings,
                // builds the rollups again or writes the demo's usage.
                let changes = request["rebuild"].as_bool() == Some(true) || request.get("demo").is_some_and(|d| !d.is_null()) || !request["change"].is_null();
                if changes {
                    let id = member.clone();
                    let row = match self.record.read(move |store| store.find::<Member>(id.as_str())).await {
                        Ok(row) => row,
                        Err(err) => return no(err.to_string()),
                    };
                    if !row.is_some_and(|row| row.role == pill_proto::MemberRole::Owner && !row.revoked) {
                        return no(crate::usage::OWNER_ONLY);
                    }
                }
                let usage = self.usage.clone();
                let now = self.record.now();
                let request = request.clone();
                // A dashboard by thread or outcome: through the record's
                // links as they stand, as the member sees them.
                let scope = match dashboard_of(&request, now) {
                    Ok(Some(ask)) => match crate::reads::resolve_usage_event_scope(&self.record, None, &ask.filter, ask.group_by).await {
                        Ok(scope) => scope,
                        Err(err) => return no(err),
                    },
                    Ok(None) => None,
                    Err(err) => return no(err),
                };
                let done = tokio::task::spawn_blocking(move || usage_verb(&usage, &request, now, scope)).await;
                match done {
                    Ok(Ok(value)) => ok(value),
                    Ok(Err(err)) => no(err),
                    Err(err) => no(err.to_string()),
                }
            }
            "gateway" => match &self.gateway {
                Some(gateway) => ok(json!({ "process": gateway.view(), "feed": gateway.feed().view() })),
                None => no("this hub keeps no gateway for model requests"),
            },
            "transcript" => {
                let Some(thread) = request["thread"].as_str().and_then(|id| ThreadId::parse(id).ok()) else {
                    return no("`thread` is not a thread's id");
                };
                let after = request["after"].as_u64().unwrap_or(0);
                let limit = (request["limit"].as_u64().unwrap_or(1_000) as usize).clamp(1, MOST_PIECES);
                let detail = request["detail"].as_bool().unwrap_or(false);
                let transcripts = self.transcripts.clone();
                let read = tokio::task::spawn_blocking(move || transcripts.read(&thread, after, limit, detail)).await;
                match read {
                    Ok(Ok(pieces)) => ok(pieces),
                    Ok(Err(err)) => no(err),
                    Err(err) => no(err.to_string()),
                }
            }
            "nodes" => {
                let (refusals, last) = self.nodes.refused();
                let local = self.local.as_ref().map(|local| local.now());
                ok(json!({ "nodes": self.nodes.list(), "refused": refusals, "last_refused": last, "local": local }))
            }
            "status" => ok(json!({
                "revision": self.record.revision(),
                "nodes_address": self.node_address.to_string(),
                // Why no node is taken there yet: null once they are.
                "nodes_waiting": self.way.places.nodes_waiting(),
                "connected": self.outbox.nodes(),
                "transcripts": self.transcripts.tally(),
                "unread_frames": self.nodes.unread(),
                "models_address": self.gateway.as_ref().map(|gateway| gateway.address().to_string()),
                "clients_address": self.clients_address(),
                // How the relay's connection is now, live: null on a hub
                // that runs none.
                "relay": self.relay_now(),
                // Whether cloud sandboxes' threads reach the gateway, and
                // why not when they cannot.
                "sandbox_model_access": self.way.places.sandbox_links_here().map(|links| links.model_access()),
                // What each connected sandbox's server runs, and whether it
                // is the hub's release.
                "sandbox_node": self.way.places.sandbox_links_here().map(|links| links.node_versions()),
                "up_ms": self.started.elapsed().as_millis() as u64,
            })),
            // Looks again at how screens reach the hub (a `tailscale serve`
            // set up since it started), and says how they do now: the
            // workspace's `connection`, the relay as `status` says it, and
            // where screens dial.
            "connection_refresh" => {
                if !matches!(actor, Actor::Member { .. }) {
                    return no("looking again at how screens reach the hub is a member's to do");
                }
                let looked = Box::pin(self.way.places.refresh(self.clients.as_ref().map(|clients| clients.address())));
                match tokio::time::timeout(REFRESH_WAIT, looked).await {
                    Ok(Ok(())) => {}
                    Ok(Err(rejected)) => return refused(&rejected),
                    Err(_) => return no(format!("Tailscale on this machine did not answer within {} seconds: try again", REFRESH_WAIT.as_secs())),
                }
                match self.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await {
                    Ok(Some(row)) => ok(json!({ "connection": row.connection, "relay": self.relay_now(), "clients_address": self.clients_address() })),
                    Ok(None) => no("this hub has no workspace yet"),
                    Err(err) => no(err.to_string()),
                }
            }
            // The devices that were paired. A device's token is never kept:
            // what is shown is its digest.
            "devices" => ok(self.keys.devices()),
            // What agents' tool calls answered, by tool and by `record_rows`
            // collection, against the inline cap: the member's alone.
            "tool_stats" => {
                if !matches!(actor, Actor::Member { .. }) {
                    return no("the tool payload statistics are the member's");
                }
                ok(self.way.tool_payloads.full())
            }
            // The feed to clients: where it listens and what it has done.
            "clients" => match &self.clients {
                Some(clients) => {
                    let stats = clients.feed.stats();
                    ok(json!({
                        "address": clients.address().to_string(),
                        "revision": stats.rev,
                        "connected": stats.connected,
                        "ever": stats.clients,
                        "refused": stats.refused,
                        "unread_frames": stats.unread_frames,
                        "lagged": stats.lagged,
                        "pieces_in": stats.pieces_in,
                        "piece_frames": stats.piece_frames,
                        "fills": stats.fills,
                        "holes": stats.holes,
                        "commands": stats.commands,
                        "tails": stats.tails,
                    }))
                }
                None => no("no client is let in: PILL_HUB_CLIENTS names where they dial"),
            },
            "commands" => ok(registry()),
            // The queries offered beside the commands, and one of them done
            // as the caller: a thread reads only what its tools may.
            "reads" => ok(pill_proto::reads()),
            "read" => {
                let Some(name) = request["name"].as_str() else {
                    return no("`name` is missing: which read (`pill-hub get reads` lists them)");
                };
                if reads_with_a_kept_secret(name, &request["args"]) {
                    match self.a_device_holds(&actor).await {
                        Ok(false) => {}
                        Ok(true) => return no(paired_refused(&self.data)),
                        Err(why) => return no(why),
                    }
                }
                let with = crate::registry::ReadWith {
                    now: self.clock.now(),
                    transcripts: Some(&self.transcripts),
                    past: Some(&self.past),
                    places: Some(&self.way.places),
                    way: Some(&self.way),
                    stores: self.way.stores.get(),
                    decider: Some(&self.decider),
                    outbox: Some(&self.outbox),
                    shown: shown_by(&actor),
                };
                match Box::pin(crate::board::read(&self.record, &with, &actor, name, request["args"].clone())).await {
                    Ok(answer) => ok(answer),
                    Err(why) => no(self.with_the_way_back(why)),
                }
            }
            // Every setting, with the schemas of the commands that change it.
            "settings" => ok(pill_proto::settings_json()),
            // What a thread's harness is offered: how many tools, their size
            // as a node is sent them, and the list's name. With a thread:
            // that thread's own list (its tier, and only the integrations it
            // is offered); without one: the whole catalog.
            "tools" => {
                let asked = match request.get("thread").filter(|thread| !thread.is_null()) {
                    Some(thread) => match thread.as_str().map(ThreadId::parse) {
                        Some(Ok(thread)) => Some(thread),
                        _ => return no("`thread` is not a thread's id"),
                    },
                    None => None,
                };
                let (count, bytes, list) = match asked {
                    Some(thread) => {
                        let (digest, tools) = self.tools.list_for(&thread).await;
                        (tools.len(), serde_json::to_vec(&tools).map(|bytes| bytes.len()).unwrap_or(0), digest)
                    }
                    None => {
                        let (count, bytes) = self.tools.size();
                        (count, bytes, self.tools.digest().to_owned())
                    }
                };
                ok(json!({ "tools": count, "bytes": bytes, "list": list }))
            }
            // Answers once the hub has dealt with everything it had heard
            // of before this, and every piece it had taken is written: what
            // its start puts right too, as [`crate::Hub::settle`].
            "settle" => {
                self.sweeps.settled().await;
                self.transcripts.flush().await;
                self.routines.settle().await;
                let (done, wait) = oneshot::channel();
                if self.runner.send(Msg::Settle(done)).is_ok() {
                    let _ = wait.await;
                }
                self.routines.settle().await;
                ok(json!({ "revision": self.record.revision() }))
            }
            other => no(format!("`{other}` is not something this socket does")),
        }
    }

    /// How the relay's connection is now; none on a hub that runs none.
    fn relay_now(&self) -> Option<crate::relay::RelayStatus> {
        self.way.places.relay.get().map(|relay| relay.status())
    }

    /// Where screens dial on this machine; none when no client is let in.
    fn clients_address(&self) -> Option<String> {
        self.clients.as_ref().map(|clients| clients.address().to_string())
    }

    /// A row as a reader is to see it.
    fn current(&self, row: AnyRow) -> AnyRow {
        match crate::desktop_control::laid_over(&self.way.places, self.way.lines.current(self.transcripts.current(row))) {
            AnyRow::Workspace(mut workspace) if !workspace.vault_policies.is_empty() => {
                self.names_told().hold_policies(&mut workspace);
                AnyRow::Workspace(workspace)
            }
            row => row,
        }
    }

    /// Which kept secrets' names are told here: none the Vault password
    /// locks, as `secrets` lists none. A paired device's screen, where
    /// Settings is unlocked, reads by `clients`.
    fn names_told(&self) -> NamesTold {
        if seats_open() { NamesTold::EVERY } else { self.keys.names_told() }
    }

    /// `events` as `actor` is given them: none about a row that is not its to
    /// be given ([`given_to`]), and no name the Vault password locks.
    fn hold_events(&self, actor: &Actor, events: &mut Vec<pill_proto::Event>) {
        events.retain(|event| given_to(actor, &event.row));
        if events.iter().any(|event| event.kind == EventKind::VaultPolicySet) {
            let told = self.names_told();
            events.iter_mut().for_each(|event| told.hold_event(event));
        }
    }

    /// `page` as `actor` is sent it. Where it ends ([`Page::next`],
    /// [`Page::whole_to`]) is asked of it before: that is by all that was
    /// read.
    fn held_for(&self, actor: &Actor, mut page: Page) -> Page {
        page.changes.retain(|change| given_to(actor, &change.row_ref()));
        self.hold_events(actor, &mut page.events);
        page
    }

    /// The machines `actor` may have asked or read here
    /// ([`Machines::of`]), or why they cannot be told.
    async fn machines(&self, actor: &Actor) -> Result<Machines, String> {
        Machines::of(&self.record, &shown_by(actor), actor).await
    }

    /// Whether `actor` showed the local key alone while an owner's device
    /// holds what is a device's, or why that cannot be told.
    async fn a_device_holds(&self, actor: &Actor) -> Result<bool, String> {
        let (Actor::Member { member }, Shown::LocalKey) = (actor, shown_by(actor)) else { return Ok(false) };
        let member = member.clone();
        self.record.read(move |store| Ok(device_holds(&store.all::<Device>()?, &store.all::<Member>()?, Some(&member)))).await.map_err(|err| err.to_string())
    }

    /// `why`, a refusal's words, with the way back in for this hub where it
    /// is the record's own that a paired device is asked for
    /// ([`paired_refused`]).
    fn with_the_way_back(&self, why: String) -> String {
        if why.contains(DEVICE_ONLY) { why.replace(DEVICE_ONLY, &paired_refused(&self.data)) } else { why }
    }

    // --------------------------------------------------------------- commands

    /// A thread's `command` or `read`, done as the same tool call from its
    /// harness ([`crate::tools::Tools::run_for_socket`]), answered as the
    /// socket answers any: what it gave back, or why not, with the refusal
    /// whole where the record refused it. Its `id` names the call, so the
    /// same one sent again is done once; left out, the call is new.
    async fn as_tool(&self, thread: &ThreadId, read: bool, request: &Value) -> Value {
        let Some(name) = request["name"].as_str() else {
            return match read {
                true => no("`name` is missing: which read (`pill-hub get reads` lists them)"),
                false => refused(&Rejected::invalid("`name` is missing: the command's name")),
            };
        };
        if !read && request.get("expect").is_some_and(|expect| !expect.is_null() && expect.as_array().is_none_or(|rows| !rows.is_empty())) {
            return refused(&Rejected::not_allowed(EXPECT_REFUSED));
        }
        let arguments = request.get("args").cloned().unwrap_or(Value::Null);
        let call = match request["id"].as_str().map(str::trim).filter(|id| !id.is_empty()) {
            Some(id) => format!("socket:{id}"),
            None => format!("socket:{}", crate::keys::random_hex(16).unwrap_or_else(|_| format!("{}-{}", self.clock.now(), next_call()))),
        };
        let (content, error) = self.tools.run_for_socket(thread, read, name, arguments, call).await;
        match error {
            None => ok(serde_json::from_str::<Value>(&content).unwrap_or(Value::String(content))),
            Some(why) => match refusal_in(&why) {
                // The refusal whole, and the words with any hint the tool
                // gave beside it (what the thread is offered of a kind).
                Some((rejected, words)) => json!({ "ok": false, "error": words, "rejected": rejected }),
                None => no(why),
            },
        }
    }

    /// The hub's demo seat (`PILL_HUB_DEMO_SEATS=1`, the local key): an
    /// `ask.raise` whose parts name a payment provider's request, as the hub
    /// raises it from a thread's spend request (`integrations::stripe_link`),
    /// so a demo can picture one without a payment provider; and what a check
    /// of a profile's sign-in found (`hub.integration_profile_checked`), so a
    /// demo or a test can stage a profile signed in without a machine to
    /// check it (a new one starts unchecked, `itm_01MA7KBN3MNKNZXSTJW38FBPSA`);
    /// and an outward draft the member said yes to marked sent
    /// (`hub.answer_used` on that part alone, unused, saying no draft or
    /// spend), so a demo can picture a sent draft without a mail server
    /// (NI-W5); and what became at the provider of a payment the member said
    /// no to (`hub.ask_spend_status`, never one that paid), so a demo or a
    /// test can stage one that was not cancelled, and then was.
    /// Nothing else: every other command is refused, and the way in is never
    /// taken as the hub (it refuses the hub's own doing).
    async fn hub_seat_command(&self, request: &Value) -> Result<Applied, Rejected> {
        if !seats_open() {
            return Err(Rejected::not_allowed("the hub's seat is taken only while PILL_HUB_DEMO_SEATS=1"));
        }
        let name = request["name"].as_str().unwrap_or_default();
        let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
        let command = crate::tool_args::command(name, args).map_err(|err| Rejected::invalid(format!("`{name}`: {err}")))?;
        match &command {
            Command::HubIntegrationProfileChecked(_) => {}
            Command::HubAnswerUsed(used) => {
                let id = used.ask.clone();
                let ask = self.record.read(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.ok().flatten();
                let approved_draft = ask.as_ref().is_some_and(|ask| approved_unsent_draft(ask, &used.part));
                if !approved_draft || used.draft.is_some() || used.spend.is_some() || used.unapplied.is_some() || used.last_message.is_some() {
                    return Err(Rejected::not_allowed("the hub's seat marks sent only an outward draft the member said yes to, not yet used"));
                }
            }
            Command::HubAskSpendStatus(said) => {
                let id = said.ask.clone();
                let ask = self.record.read(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.ok().flatten();
                // Their no in words too, as the hub takes it: any answer of theirs but a yes.
                let denied = ask.as_ref().filter(|ask| ask.provider_spend()).is_some_and(|ask| {
                    ask.parts.iter().filter(|part| matches!(part.spec, pill_proto::PartSpec::Spend { .. })).all(|part| part.answer.as_ref().is_some_and(|given| given.value != pill_proto::AnswerValue::Yes && given.through != pill_proto::SPEND_PROVIDER_THROUGH && given.by.is_some()))
                });
                if !denied || pill_proto::spend_settles(&said.approval_status) == Some(true) {
                    return Err(Rejected::not_allowed("the hub's seat says only what became of a payment the member said no to, never that it was approved"));
                }
            }
            Command::AskRaise(raise) => {
                if raise.thread.is_none() || !raise.parts.iter().any(|p| p.spec.names_spend_provider()) {
                    return Err(Rejected::not_allowed("the hub's seat raises a payment provider's ask on a thread alone"));
                }
                // Never an outward action's id nor a lease's vault or lease: what
                // the record stamps and the hub keeps (NI-P3) is no demo's to name.
                if let Some(field) = raise.parts.iter().find_map(|p| p.spec.names_hub_only()) {
                    return Err(Rejected::not_allowed(format!("the hub's seat never names `{field}`: the hub's alone")));
                }
                // Nor an item to unlock: whether the vault has it and its use,
                // and what kind it is, are the way in's to check and stamp
                // (`WayIn::check_vault_unlock_parts`), which this goes past.
                // Nor a secret to lend: whether its target could take it is
                // the way in's to check too (`vault_lease::check_targets`).
                // Nor a card to save on file: its asker's alone, checked there
                // too (`WayIn::check_spend_cards`).
                let vaults = raise.parts.iter().find_map(|p| match p.spec {
                    pill_proto::PartSpec::VaultUnlock { .. } => Some("vault_unlock"),
                    pill_proto::PartSpec::SecretLease { .. } => Some("secret_lease"),
                    pill_proto::PartSpec::CardSave { .. } => Some("card_save"),
                    _ => None,
                });
                if let Some(kind) = vaults {
                    return Err(Rejected::not_allowed(format!("the hub's seat never raises a `{kind}` part: a thread's own ask does")));
                }
            }
            _ => return Err(Rejected::not_allowed(format!("the hub's seat raises a payment provider's ask, says what a profile's check found, marks an approved draft sent (`hub.answer_used`) or says what became of a payment the member said no to (`hub.ask_spend_status`), never `{name}`"))),
        }
        self.record.hub(format!("demo-hub-seat:{}", self.way.fresh_ulid()), command).await
    }

    async fn command(&self, actor: Actor, request: &Value) -> Result<Applied, Rejected> {
        let Some(name) = request["name"].as_str() else {
            return Err(Rejected::invalid("`name` is missing: the command's name"));
        };
        // Copied only once it is let through: it may carry a secret.
        let none = json!({});
        let args = request.get("args").unwrap_or(&none);
        let id = request["id"].as_str().map(str::to_owned);
        let expect: Vec<Expect> = match request.get("expect") {
            Some(expect) => from_args(expect.clone()).map_err(|err| Rejected::invalid(format!("`expect`: {err}")))?,
            None => Vec::new(),
        };
        // `expect` is a member's compare-and-set: a failed one answers with
        // the rows it names. A thread (by its token or a seat) or an
        // outside caller is refused for sending it, before anything is
        // read, as the record refuses it too.
        if !expect.is_empty() && !matches!(actor, Actor::Member { .. } | Actor::Hub) {
            return Err(Rejected::not_allowed(EXPECT_REFUSED));
        }
        let shown = shown_by(&actor);
        if let (Actor::Member { member }, Shown::LocalKey, true) = (&actor, &shown, WEIGHED.contains(&name) || HELD_BY_NAME.contains(&name)) {
            self.held_to_a_device(member, name, args).await?;
        }
        // The record's own refusal, with the way back in for this hub.
        self.way.send_shown(shown, actor, id, name, args.clone(), expect).await.map_err(|refused| match refused {
            Rejected::NotAllowed { reason } if reason == DEVICE_ONLY => Rejected::not_allowed(paired_refused(&self.data)),
            // The rows it expected, as they are now: read as any here is.
            Rejected::Expect { mut current } => {
                for row in &mut current {
                    row.now = row.now.take().map(|now| self.current(now));
                }
                Rejected::Expect { current }
            }
            other => other,
        })
    }

    /// Refuses `name` with `args`, from `member` by the local key alone,
    /// when it asks for a paired device and one holds them to it. What the
    /// record cannot say now is refused too.
    async fn held_to_a_device(&self, member: &MemberId, name: &str, args: &Value) -> Result<(), Rejected> {
        // One held by its name is not read: it is no record command, or may
        // carry a secret.
        let command = match HELD_BY_NAME.contains(&name) {
            true => None,
            // Read as the way in reads it: one it cannot read, it refuses itself.
            false => match crate::tool_args::command(name, args.clone()) {
                Ok(command) => Some(command),
                Err(_) => return Ok(()),
            },
        };
        let member = member.clone();
        let refused = self
            .record
            .read(move |store| {
                if !device_holds(&store.all::<Device>()?, &store.all::<Member>()?, Some(&member)) {
                    return Ok(false);
                }
                let Some(command) = command else { return Ok(true) };
                Ok(store.asks_for_a_device(&command)? || asks_a_device(store, &command)?)
            })
            .await
            .map_err(|err| Rejected::Failed { error: err.to_string() })?;
        if refused {
            return Err(Rejected::not_allowed(refused_for(name, &self.data)));
        }
        Ok(())
    }

    // ------------------------------------------------------------------- feed

    /// The next page of the feed from `at`: at most `limit` changes and,
    /// with `events`, at most `limit` events, read together.
    async fn page(&self, at: FeedAt, collections: Vec<SyncCollection>, events: bool, limit: usize) -> Result<Page, String> {
        let mut page = self
            .record
            .read(move |store| {
                let head = store.revision();
                let (changes_to, changes, more_changes) = store.changes_since_page(&collections, at.changes, limit)?;
                let (events, more_events) = if events { store.events_since_page(at.events, at.after_seq, limit)? } else { (Vec::new(), false) };
                Ok(Page { head, changes_to, changes, more_changes, events, more_events })
            })
            .await
            .map_err(|err| err.to_string())?;
        page.changes = page
            .changes
            .into_iter()
            .map(|change| match change {
                Change::Put { row } => Change::Put { row: self.current(row) },
                gone => gone,
            })
            .collect();
        Ok(page)
    }

    /// Sends what changed after `rev`, and then each further change as it
    /// happens, until the caller hangs up. A caller far behind is caught up
    /// a page at a time, each its own line and sent before the next is read:
    /// one that reads slowly, or has gone, holds no more than a page.
    ///
    /// Changes and events run out at their own pace, so each keeps its own
    /// place. A line's `rev` is the revision everything up to has been sent:
    /// a caller that follows again from it misses nothing.
    async fn follow<R, W>(&self, actor: &Actor, request: &Value, rev: Revision, limit: usize, lines: &mut Lines<R>, write: &mut W)
    where
        R: AsyncRead + Unpin + Send,
        W: AsyncWrite + Unpin + Send,
    {
        let mut head = rev;
        let mut at = FeedAt::from(rev);
        let collections = collections_of(request);
        let events = request["events"].as_bool().unwrap_or(false);
        let mut watch = self.record.follow();
        let mut first = true;
        // Whether the last page left something behind it.
        let mut more = false;
        loop {
            if first || more || self.record.revision() != head {
                let Ok(page) = self.page(at, collections.clone(), events, limit).await else {
                    return;
                };
                let was_more = std::mem::replace(&mut more, page.more_changes || page.more_events);
                at = page.next();
                let read_to = page.head;
                if first || was_more || page.head != head {
                    let whole_to = page.whole_to();
                    let page = self.held_for(actor, page);
                    let mut line = json!({ "ok": true, "rev": whole_to, "changes": page.changes, "has_more": more });
                    if events {
                        line["events"] = json!(page.events);
                    }
                    if send(write, &line).await.is_err() {
                        return;
                    }
                }
                head = read_to;
                first = false;
                if more {
                    continue;
                }
            }
            tokio::select! {
                changed = watch.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    // A burst of changes is one line.
                    tokio::time::sleep(FOLLOW_EVERY).await;
                }
                line = lines.next_line() => {
                    if !matches!(line, Ok(Some(_))) {
                        return;
                    }
                }
            }
        }
    }
}

/// The longest request read, its line's end not counted: as large as a
/// client's frame may be (`pill_sync::Config::inbound_most`), so what the app
/// may ask the command line may. The largest there is, a batch of past
/// sessions brought into Memory, is 12 MiB before it is written as JSON
/// (`pill_proto::session_format::IMPORT_BATCH_BYTES_MOST`).
const REQUEST_MOST: usize = 36 << 20;

/// The lines of a connection, each held to [`REQUEST_MOST`]: one that never
/// ends is given up there, not kept in memory for as long as it comes.
struct Lines<R> {
    read: BufReader<R>,
    /// What has come of the next line. Kept here, so a call dropped half way
    /// (`Socket::follow` waits on this beside the feed) loses none of it.
    line: Vec<u8>,
    most: usize,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    fn new(read: R) -> Lines<R> {
        Lines { read: BufReader::new(read), line: Vec::new(), most: REQUEST_MOST }
    }

    /// The next line, without its end; none once the connection ended. One too
    /// long, or not UTF-8, is `InvalidData`, and nothing after it is read.
    async fn next_line(&mut self) -> std::io::Result<Option<String>> {
        let bad = |why: String| Err(std::io::Error::new(std::io::ErrorKind::InvalidData, why));
        loop {
            let chunk = self.read.fill_buf().await?;
            let ended = chunk.is_empty();
            let end = chunk.iter().position(|byte| *byte == b'\n');
            let taken = &chunk[..end.unwrap_or(chunk.len())];
            // Its end may be `\r\n`, the `\r` come before the `\n` has.
            let ends = usize::from(taken.last().or(self.line.last()) == Some(&b'\r'));
            if self.line.len() + taken.len() - ends > self.most {
                self.line = Vec::new();
                return bad(format!("a request is at most {} MiB", self.most >> 20));
            }
            self.line.extend_from_slice(taken);
            let used = taken.len() + usize::from(end.is_some());
            self.read.consume(used);
            if end.is_none() && !ended {
                continue;
            }
            if ended && self.line.is_empty() {
                return Ok(None);
            }
            let mut line = std::mem::take(&mut self.line);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return match String::from_utf8(line) {
                Ok(line) => Ok(Some(line)),
                Err(_) => bad("a request is UTF-8".into()),
            };
        }
    }
}

#[cfg(test)]
mod lines_tests {
    use super::*;

    fn lines(read: tokio::io::DuplexStream, most: usize) -> Lines<tokio::io::DuplexStream> {
        Lines { most, ..Lines::new(read) }
    }

    #[tokio::test]
    async fn lines_are_read_as_they_end_and_the_last_without_one() {
        let (mut far, near) = tokio::io::duplex(8);
        let writing = tokio::spawn(async move {
            far.write_all("one\r\n\ntwo is longer than the pipe\nl\u{e9}st".as_bytes()).await.unwrap();
        });
        let mut lines = lines(near, 64);
        for said in ["one", "", "two is longer than the pipe", "l\u{e9}st"] {
            assert_eq!(lines.next_line().await.unwrap().as_deref(), Some(said));
        }
        assert_eq!(lines.next_line().await.unwrap(), None);
        writing.await.unwrap();
    }

    /// SEC-3A M-3: a line with no end was kept in memory as long as it came.
    #[tokio::test]
    async fn a_line_that_never_ends_is_given_up_at_its_bound() {
        let (mut far, near) = tokio::io::duplex(1024);
        let writing = tokio::spawn(async move {
            let mut sent = 0usize;
            while far.write_all(&[b'x'; 512]).await.is_ok() {
                sent += 512;
            }
            sent
        });
        let mut at_most = lines(near, 4096);
        let why = at_most.next_line().await.unwrap_err();
        assert_eq!(why.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(at_most.line.capacity(), 0, "nothing of it is kept");
        drop(at_most);
        assert!(writing.await.unwrap() < 4096 + 16 * 1024, "nor is the rest of it read");
        // One exactly as long as it may be is a request.
        for end in [&b"\n"[..], b"\r\n"] {
            let (mut far, near) = tokio::io::duplex(8192);
            far.write_all(&[&[b'y'; 4096][..], end].concat()).await.unwrap();
            assert_eq!(lines(near, 4096).next_line().await.unwrap().map(|line| line.len()), Some(4096), "{end:?}");
        }
        // Its `\r` come apart from its `\n`; and a `\r` that ends nothing is
        // counted.
        for (rest, held) in [(&b"\n"[..], Some(4096)), (b"z\n", None)] {
            let (mut far, near) = tokio::io::duplex(8192);
            let mut lines = lines(near, 4096);
            far.write_all(&[&[b'y'; 4096][..], b"\r"].concat()).await.unwrap();
            assert!(tokio::time::timeout(Duration::from_millis(50), lines.next_line()).await.is_err(), "it has not ended");
            far.write_all(rest).await.unwrap();
            assert_eq!(lines.next_line().await.ok().flatten().map(|line| line.len()), held, "{rest:?}");
        }
    }

    #[tokio::test]
    async fn a_call_dropped_half_way_loses_nothing_of_the_line() {
        let (mut far, near) = tokio::io::duplex(64);
        let mut lines = lines(near, 64);
        far.write_all(b"half").await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(50), lines.next_line()).await.is_err());
        far.write_all(b" a line\n").await.unwrap();
        assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("half a line"));
    }
}

/// How far a follower has been sent the feed.
#[derive(Clone, Copy)]
struct FeedAt {
    /// Every change up to here.
    changes: Revision,
    /// Every event before this revision, and of this one those up to
    /// `after_seq` (all of them, where it is none).
    events: Revision,
    after_seq: Option<u64>,
}

impl From<Revision> for FeedAt {
    fn from(rev: Revision) -> FeedAt {
        FeedAt { changes: rev, events: rev, after_seq: None }
    }
}

/// One page of the feed.
struct Page {
    /// The record's revision as it was read.
    head: Revision,
    /// The revision `changes` are whole up to.
    changes_to: Revision,
    changes: Vec<Change>,
    more_changes: bool,
    events: Vec<pill_proto::Event>,
    more_events: bool,
}

impl Page {
    /// Where the page after this one starts. With no events left, that is the
    /// record's revision, even for a caller that asked from past it (its
    /// record was put back to an earlier one).
    fn next(&self) -> FeedAt {
        match self.events.last().filter(|_| self.more_events) {
            Some(last) => FeedAt { changes: self.changes_to, events: last.rev, after_seq: Some(last.seq) },
            None => FeedAt { changes: self.changes_to, events: self.head, after_seq: None },
        }
    }

    /// The revision that all of the feed up to has been sent, once this page
    /// has: the last event's own may have more of its events to come.
    fn whole_to(&self) -> Revision {
        match self.events.last().filter(|_| self.more_events) {
            Some(last) => self.changes_to.min(Revision(last.rev.0.saturating_sub(1))),
            None => self.changes_to,
        }
    }
}

/// A refusal as a tool call gives it (`tools::refusal`: the reason in
/// words, then the refusal whole on a line of its own), read back whole
/// wherever it sits among other lines (a hint after it, as an integration's
/// refusal adds what the thread is offered); with the words, the refusal's
/// line taken out. None when no refusal is in it.
fn refusal_in(why: &str) -> Option<(Rejected, String)> {
    why.lines().filter(|line| line.starts_with('{')).find_map(|line| {
        let rejected: Rejected = serde_json::from_str(line).ok()?;
        why.contains(&crate::tools::refusal(&rejected)).then(|| (rejected, why.replacen(&format!("\n{line}"), "", 1)))
    })
}

/// A number for a thread's call that names none, where no random bytes
/// could be had: never the same twice while the hub runs.
fn next_call() -> u64 {
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The revision a request asks from: the record's start when left out. One
/// that is no revision is refused, not read as the start: a caller that sent
/// a page's `next_rev` back as a string would be given the first page for
/// ever.
fn revision_of(request: &Value) -> Result<Revision, String> {
    match &request["rev"] {
        Value::Null => Ok(Revision::ZERO),
        given => given.as_u64().map(Revision).ok_or_else(|| "`rev` is a revision, a whole number from 0 (0 when left out)".to_owned()),
    }
}

/// How many events, rows or changes a request asks for at most.
fn limit_of(request: &Value) -> Result<usize, String> {
    match &request["limit"] {
        Value::Null => Ok(SOCKET_DEFAULT_LIMIT),
        given => given
            .as_u64()
            .and_then(|limit| usize::try_from(limit).ok())
            .filter(|limit| (1..=SOCKET_MAX_LIMIT).contains(limit))
            .ok_or_else(|| format!("`limit` is a whole number in 1..={SOCKET_MAX_LIMIT} ({SOCKET_DEFAULT_LIMIT} when left out): read what is past it a page at a time")),
    }
}

fn collections_of(request: &Value) -> Vec<SyncCollection> {
    let named: Option<Vec<SyncCollection>> =
        request.get("collections").and_then(|named| serde_json::from_value(named.clone()).ok());
    named.unwrap_or_else(|| SyncCollection::ALL.to_vec())
}

async fn send<W: AsyncWrite + Unpin>(write: &mut W, value: &Value) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(value).unwrap_or_default();
    line.push(b'\n');
    write.write_all(&line).await
}

/// The node, source and session a request names.
fn session_of(request: &Value) -> Option<(NodeId, String, String)> {
    let node = NodeId::parse(request["node"].as_str()?).ok()?;
    let source = request["source"].as_str().filter(|source| !source.is_empty())?.to_owned();
    let session = request["session"].as_str().filter(|session| !session.is_empty())?.to_owned();
    Some((node, source, session))
}

/// `usage`: `{"range", "tz", "group_by", "filter"}` reads the dashboard;
/// `{"settings": true, "change"?}` the settings; `{"rebuild": true}` builds
/// the rollups again from the events.
fn usage_verb(usage: &crate::usage::Requests, request: &Value, now: pill_proto::Millis, scope: Option<std::sync::Arc<crate::usage::scope::EventScope>>) -> Result<Value, String> {
    if request["rebuild"].as_bool() == Some(true) {
        return usage.rebuild();
    }
    if let Some(demo) = request.get("demo").filter(|d| !d.is_null()) {
        return usage.demo(demo["days"].as_i64(), demo["live"].as_u64().unwrap_or(3), now);
    }
    if request["settings"].as_bool() == Some(true) || !request["change"].is_null() {
        let change: Option<pill_proto::usage::UsageChange> = match &request["change"] {
            Value::Null => None,
            change => Some(from_args(change.clone()).map_err(|err| format!("`change`: {err}"))?),
        };
        return usage.settings(change.as_ref());
    }
    let Some(mut ask) = dashboard_of(request, now)? else { return Err("not a usage read".into()) };
    ask.scope = scope;
    Ok((*usage.dashboard(&ask)?).clone())
}

/// Whether an ask's `part` is an outward draft the member said yes to
/// himself, not lapsed nor sent: what the demo seat may mark sent. Never on a
/// yes a Hive or the owner's assistant gave for him, nor on an ask withdrawn
/// (as `outward_draft::approved_outward_draft`).
fn approved_unsent_draft(ask: &pill_proto::Ask, part: &str) -> bool {
    ask.state != pill_proto::AskState::Withdrawn
        && ask.part(part).is_some_and(|part| {
            matches!(part.spec, pill_proto::PartSpec::OutwardDraft { .. })
                && part.answer.as_ref().is_some_and(|given| matches!(given.value, pill_proto::AnswerValue::Yes) && pill_record::ask_answer_members_own(given).is_some() && given.used.is_none() && given.lapsed.is_none())
        })
}

/// The dashboard a `usage` request asks for; none when it asks for the
/// settings, a rebuild or the demo's usage.
fn dashboard_of(request: &Value, now: pill_proto::Millis) -> Result<Option<crate::usage::read::Ask>, String> {
    if request["rebuild"].as_bool() == Some(true) || request.get("demo").is_some_and(|d| !d.is_null()) || request["settings"].as_bool() == Some(true) || !request["change"].is_null() {
        return Ok(None);
    }
    let range = match &request["range"] {
        Value::Null => pill_proto::usage::UsageRange::D30,
        Value::String(text) => pill_proto::usage::UsageRange::parse(text).ok_or_else(|| format!("`range` is one of 24h, 7d, 30d, 90d, all, not \"{}\"", clipped_escaped(text)))?,
        other => from_args(other.clone()).map_err(|err| format!("`range`: {err}"))?,
    };
    let group_by = match request["group_by"].as_str().or(request["groupBy"].as_str()) {
        None => pill_proto::usage::UsageGroup::Model,
        Some(text) => pill_proto::usage::UsageGroup::parse(text).ok_or_else(|| format!("`group_by` is one of model, provider, harness, role, project, thread, outcome, not \"{}\"", clipped_escaped(text)))?,
    };
    let tz = request["tz"].as_str().map(str::to_owned);
    if let Some(tz) = &tz {
        if crate::usage::zone::Zone::parse(tz).is_none() {
            return Err(crate::usage::zone::unknown(tz));
        }
    }
    let filter = match &request["filter"] {
        Value::Null => pill_proto::usage::UsageFilter::default(),
        filter => from_args(filter.clone()).map_err(|err| format!("`filter`: {err}"))?,
    };
    Ok(Some(crate::usage::read::Ask { range, tz, group_by, filter, now, scope: None }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, args: Value) -> Command {
        assert!(WEIGHED.contains(&name), "`{name}` is never weighed");
        crate::tool_args::command(name, args).unwrap_or_else(|why| panic!("`{name}`: {why}"))
    }

    const NODE: &str = "nod_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    const ASK: &str = "ask_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    const THREAD: &str = "thr_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    const RULE: &str = "rul_01M9A5T4XQ0S44Q5BAK8ENDVZC";

    #[test]
    fn a_yes_a_token_and_remote_commands_ask_for_a_device_and_the_terminals_screens_do_not() {
        let yes = json!({ "kind": "yes" });
        let standing = json!({ "kind": "standing", "standing": { "gate": "deploy" } });
        for command in [
            read("device.pair", json!({ "name": "x", "public_key": "sha256:0" })),
            read("ask.answer", json!({ "ask": ASK, "part": "p1", "value": yes })),
            read("ask.answer_many", json!({ "answers": [{ "ask": ASK, "part": "p1", "value": yes }] })),
            read("thread.respond", json!({ "thread": THREAD, "request": ASK, "response": yes })),
            read("node.remote_commands_configure", json!({ "node": NODE, "enabled": true })),
            read("rule.add", json!({ "scope": { "kind": "workspace" }, "text": "Go on", "kind": standing })),
            read("rule.edit", json!({ "rule": RULE, "standing": standing["standing"] })),
        ] {
            assert!(lets_in_or_says_yes(&command), "{command:?}");
        }
        for command in [
            read("node.remote_commands_configure", json!({ "node": NODE, "enabled": false })),
            read("rule.add", json!({ "scope": { "kind": "workspace" }, "text": "Write short commits" })),
            read("rule.edit", json!({ "rule": RULE, "text": "Write shorter commits" })),
        ] {
            assert!(!lets_in_or_says_yes(&command), "{command:?}");
        }
        // Pairing by a link and how screens reach the hub: these four, and
        // no other pairing command, are sent on without a look.
        let request = json!({ "request": "prq_01M9A5T4XQ0S44Q5BAK8ENDVZC" });
        for (name, args) in [
            ("device.pair_link", json!({})),
            ("device.approve_pairing", request.clone()),
            ("device.deny_pairing", request),
            ("workspace.set_connection", json!({ "relay": true, "relay_url": "https://other.example.com", "custom": "https://hub.example.com" })),
        ] {
            assert!(!WEIGHED.contains(&name), "`{name}`");
            let command = crate::tool_args::command(name, args).unwrap_or_else(|why| panic!("`{name}`: {why}"));
            assert!(!lets_in_or_says_yes(&command), "{command:?}");
        }
    }

    /// The demo seat marks sent only a draft the member approved himself:
    /// never on a yes that names him but was given for him, nor on an ask
    /// withdrawn since.
    #[test]
    fn the_demo_seat_sends_only_a_draft_the_member_approved_himself() {
        let ask = |state: &str, change: Value| -> pill_proto::Ask {
            let mut answer = json!({ "value": { "kind": "yes" }, "by": "mem_01M9A5T4XQ0S44Q5BAK8ENDVZC", "at": 1, "through": "web", "on": {} });
            answer.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            serde_json::from_value(json!({
                "id": "ask_01M9A5T4XQ0S44Q5BAK8ENDVZC", "thread": THREAD, "title": "Send it", "state": state,
                "raised": { "by": { "kind": "hub" }, "at": 1 }, "rev": 1, "created_rev": 1,
                "parts": [{
                    "id": "p1",
                    "spec": { "kind": "outward_draft", "channel": "email", "to": ["alex@supplier.example"], "subject": "Terms", "body": "We accept." },
                    "answer": answer,
                }]
            }))
            .unwrap()
        };
        assert!(approved_unsent_draft(&ask("answered", json!({})), "p1"));
        assert!(!approved_unsent_draft(&ask("answered", json!({})), "p2"), "no such part");
        assert!(!approved_unsent_draft(&ask("withdrawn", json!({})), "p1"), "withdrawn");
        for change in [json!({ "through": pill_proto::ask::ASSISTANT_THROUGH }), json!({ "hive": THREAD }), json!({ "by": null }), json!({ "used": 2 }), json!({ "lapsed": "moved on" }), json!({ "value": { "kind": "no" } })] {
            assert!(!approved_unsent_draft(&ask("answered", change.clone()), "p1"), "{change}");
        }
    }

    #[test]
    fn an_owners_device_holds_every_member_and_a_reviewers_only_them() {
        let member = |id: &str, role: &str, revoked: bool| -> Member {
            serde_json::from_value(json!({ "id": format!("mem_01M9A5T4XQ0S44Q5BAK8ENDVZ{id}"), "name": id, "role": role, "revoked": revoked, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let members = [member("A", "owner", false), member("B", "member", false), member("C", "owner", true)];
        let device = |of: Option<&Member>, revoked: bool| -> Device {
            serde_json::from_value(json!({ "id": "dev_01M9A5T4XQ0S44Q5BAK8ENDVZC", "name": "x", "public_key": "sha256:0", "member": of.map(|row| &row.id), "revoked": revoked, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let [owner, reviewer, gone] = &members;
        let holds = |device: &Device, caller: &Member| device_holds(std::slice::from_ref(device), &members, Some(&caller.id));
        assert!(!device_holds(&[], &members, Some(&owner.id)), "a first launch");
        assert!(holds(&device(Some(owner), false), owner) && holds(&device(Some(owner), false), reviewer), "whoever the key says it is");
        assert!(holds(&device(Some(reviewer), false), reviewer) && !holds(&device(Some(reviewer), false), owner));
        assert!(holds(&device(None, false), owner), "nobody's: from before devices were a member's");
        assert!(!holds(&device(Some(gone), false), owner), "a removed owner's lets nobody in");
        assert!(!holds(&device(Some(owner), true), owner) && !holds(&device(None, true), owner), "revoked");
    }

    #[test]
    fn a_limit_is_a_whole_number_the_hub_can_hold() {
        assert_eq!(limit_of(&json!({})), Ok(SOCKET_DEFAULT_LIMIT));
        assert_eq!(limit_of(&json!({ "limit": null })), Ok(SOCKET_DEFAULT_LIMIT));
        for limit in [1, SOCKET_DEFAULT_LIMIT, SOCKET_MAX_LIMIT] {
            assert_eq!(limit_of(&json!({ "limit": limit })), Ok(limit));
        }
        for limit in [json!(0), json!(-1), json!(SOCKET_MAX_LIMIT + 1), json!(u64::MAX), json!(1.5), json!("10"), json!(true), json!([1])] {
            let why = limit_of(&json!({ "limit": limit })).expect_err("refused");
            assert!(why.contains("1..=5000"), "{limit}: {why}");
        }
    }

    #[test]
    fn a_revision_is_a_whole_number_or_left_out() {
        assert_eq!(revision_of(&json!({})), Ok(Revision::ZERO));
        assert_eq!(revision_of(&json!({ "rev": null })), Ok(Revision::ZERO));
        assert_eq!(revision_of(&json!({ "rev": 0 })), Ok(Revision::ZERO));
        assert_eq!(revision_of(&json!({ "rev": 7 })), Ok(Revision(7)));
        for rev in [json!("7"), json!(-1), json!(1.5), json!(true), json!([7]), json!({})] {
            assert!(revision_of(&json!({ "rev": rev })).is_err(), "{rev}");
        }
    }

    /// A draft, and an event about it, is its own member's alone, by the
    /// whole of the member's id; any other row is everyone's.
    #[test]
    fn a_draft_is_given_to_its_own_member_alone() {
        let mut ids = pill_proto::IdGen::new();
        let (ann, ben, thread): (pill_proto::MemberId, pill_proto::MemberId, ThreadId) = (ids.id(1), ids.id(2), ids.id(3));
        let member = |id: &pill_proto::MemberId| Actor::Member { member: id.clone() };
        let others = [Actor::Outside { name: ann.to_string() }, Actor::Thread { thread: thread.clone() }, Actor::Hub];
        let draft = RowRef::new(RowKind::ComposerDraft, format!("{ann}:{thread}"));
        assert!(given_to(&member(&ann), &draft) && !given_to(&member(&ben), &draft));
        assert!(others.iter().all(|actor| !given_to(actor, &draft)));
        // A key that names no member, or only begins with one, is no one's.
        for key in [String::new(), ann.to_string(), format!("{ann}0:new:home"), ":new:home".into()] {
            assert!(!given_to(&member(&ann), &RowRef::new(RowKind::ComposerDraft, key.clone())), "{key:?}");
        }
        let row = RowRef::new(RowKind::Thread, thread.to_string());
        assert!(given_to(&member(&ben), &row) && others.iter().all(|actor| given_to(actor, &row)));
    }

    fn missing() -> Rejected {
        Rejected::not_found(RowRef::new(RowKind::Connection, "con_01M9A5T4XQ0S44Q5BAK8ENDVZC"))
    }

    #[test]
    fn a_tools_refusal_is_read_back_whole_with_its_hint_kept() {
        // As the record refuses: the words, then the refusal.
        let plain = crate::tools::refusal(&missing());
        assert_eq!(refusal_in(&plain), Some((missing(), missing().to_string())));
        // As an integration is refused: a hint follows, and stays in the words.
        let hinted = format!("{plain}\nNo connections are offered to this thread.");
        let (rejected, words) = refusal_in(&hinted).expect("read back");
        assert_eq!(rejected, missing());
        assert_eq!(words, format!("{missing}\nNo connections are offered to this thread.", missing = missing()));
        assert!(!words.contains('{'), "{words}");
        // Words alone, or a line that only looks like one, are no refusal.
        assert_eq!(refusal_in("`hub_status` is not one of this thread's tools"), None);
        let forged = format!("something else\n{}", serde_json::to_string(&missing()).unwrap());
        assert_eq!(refusal_in(&forged), None, "the words must be the refusal's own");
    }

    /// What a `usage` request sent is said back cut and made plain, after the
    /// part of it that is wrong.
    #[test]
    fn a_usage_request_refused_is_said_short_and_plain() {
        let dir = std::env::temp_dir().join(format!("pill-hub-usage-refused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let usage = crate::usage::Requests::open(&dir.join("usage.db"), crate::usage::Keep::default()).unwrap();
        let refused = |request: Value| usage_verb(&usage, &request, 1_800_000_000_000, None).unwrap_err();
        for sent in ["x".repeat(100_000), "`\n\u{1b}\u{2028}".repeat(1_000)] {
            for (request, begins, says) in [
                (json!({ "change": { "op": sent } }), "`change`: ", "expected one of `tz`"),
                (json!({ "change": { "op": "tz", "tz": sent } }), "\"", "is not a time zone the database knows"),
                (json!({ "range": sent }), "`range` is one of 24h, 7d, 30d, 90d, all, not \"", "…"),
                (json!({ "range": { (sent.as_str()): 1 } }), "`range`: ", "expected one of `24h`"),
                (json!({ "group_by": sent }), "`group_by` is one of model, provider, harness, role, project, thread, outcome, not \"", "…"),
                (json!({ "tz": sent }), "\"", "is not a time zone the database knows"),
                (json!({ "filter": { "include": sent } }), "`filter`: include: invalid type: string \"", "expected struct"),
            ] {
                let why = refused(request);
                assert!(why.starts_with(begins) && why.contains(says), "{why}");
                assert!(why.chars().count() < 400 && !why.contains(['\n', '\u{1b}', '\u{2028}']), "{why}");
            }
        }
        assert_eq!(refused(json!({ "range": "1y" })), "`range` is one of 24h, 7d, 30d, 90d, all, not \"1y\"");
        assert_eq!(refused(json!({ "tz": "Mars/Phobos" })), "\"Mars/Phobos\" is not a time zone the database knows");
        assert!(dashboard_of(&json!({ "range": { "custom": { "from": 1, "to": 2 } }, "filter": {}, "tz": "Asia/Dubai" }), 3).unwrap().is_some());
        drop(usage);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether disconnecting an integration uses a kept secret is told by its
    /// own profiles alone: past another's that does not read, and never past
    /// its own, but for a forge's, told by its id.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_disconnect_is_weighed_past_another_integrations_profile_that_does_not_read() {
        use crate::integrations::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("disconnect-past", &["docker", "github"]).await;
        let weighs = async |integration: &'static str| {
            let connection = w.hub.record.read(move |store| store.integration_connection_of(integration)).await.unwrap().unwrap().id;
            let command = read("integration.disconnect", json!({ "connection": connection }));
            w.hub.record.read(move |store| uses_a_kept_secret(store, &command)).await.map_err(|_| ())
        };
        assert_eq!((weighs("docker").await, weighs("github").await), (Ok(false), Ok(true)), "the premise");
        assert_eq!(w.spoiled(Unread::PROFILES, "github", weighs("docker")).await, Ok(false), "another's");
        assert_eq!(w.spoiled(Unread::PROFILES, "docker", weighs("docker")).await, Err(()), "its own");
        assert_eq!(w.spoiled(Unread::PROFILES, "github", weighs("github")).await, Ok(true), "a forge's own");
        w.end().await;
    }
}
