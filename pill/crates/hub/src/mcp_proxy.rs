//! The hub's MCP servers, hosted on their nodes and reached from anywhere
//! a thread runs through the hub (`architecture/centralized-skills-and-mcp`,
//! Slice 3; `pill_proto::wire::HUB_MCP_PROXY_FEATURE`).
//!
//! - **Hosted on one node alone.** Each live server that is on is run by
//!   its `host_node`, from a catalog the hub sends that node alone
//!   ([`McpHostCatalog`]), its secrets read from the hub's key store as it
//!   is made and held in memory only. No other node, sandbox or VM is ever
//!   sent one. A host is sent its catalog as it is welcomed, whenever a
//!   server is added, changed, opened or closed, or removed (a server moved
//!   from one host to another changes both), and whenever it changed
//!   otherwise (a secret rotated): looked at again every [`CATALOG_EVERY`].
//! - **Given per turn.** As a turn is sent, the servers its thread may use
//!   where it runs ([`resolve`], one [`pill_proto::AccessPolicy`] evaluator
//!   failing closed: none for a contact's conversation, a sealed project
//!   only where named, none where the runtime is unknown) go with it
//!   (`StartTurn.mcp_servers`) by id and name alone, `local` when the turn
//!   runs on the server's own host, never in a sandbox or a VM. What it was
//!   given, and where it runs, is noted for the node or link it went to.
//! - **Every call checked.** A message for a server hosted elsewhere comes
//!   from the place that runs the thread ([`McpProxyReq`]); the hub takes it
//!   only from the link that holds the thread's open turn, or (before that
//!   turn's start is written: a harness's first `initialize`) the link the
//!   record's running turn was dispatched to; for a server that turn was
//!   given (worked out again from the record when the hub forgot it: a
//!   restart); and only while the record says now that the thread may use
//!   it where it runs (on, its access, the thread live, its project's walls)
//!   and its host is online and hosts the hub's servers. A host on its way
//!   back (its link dropped, or the hub started, a moment ago) or not yet
//!   sent its catalog is waited for, briefly ([`HOST_RECONNECT_WAIT`]), and
//!   the call held to the record again after. Between turns, from
//!   the place that ran the thread's last turn, only what keeps a warm
//!   session in step goes on: its opening, a ping, a list, and the
//!   notifications [`pill_proto::MCP_ANY_TIME_NOTIFICATIONS`] names, by
//!   method whatever the id ([`pill_proto::mcp_needs_a_turn`], the node's
//!   gate too); a call is refused. What a turn was given outlives its
//!   link's brief drops, and is worked out again from the record after a
//!   restart, by the calling link and the thread's effective target
//!   ([`caller_runtime`]). A refusal is a JSON-RPC error
//!   (`-32003` not the thread's, `-32001` the host away, `-32000` busy), in
//!   words that carry no address or secret. Whether a message waits for an
//!   answer is its own to say, never its sender's. At most
//!   [`MCP_PROXY_PER_THREAD_MOST`] calls of a thread and
//!   [`MCP_PROXY_PER_HOST_MOST`] of a host go at once, each waited for
//!   [`MCP_PROXY_CALL_TIMEOUT_MS`]; at most [`SESSIONS_PER_THREAD_MOST`]
//!   sessions per thread and server and [`SESSIONS_PER_HOST_MOST`] per
//!   host (a full host makes room by closing the session idle longest,
//!   only once every other bound passed, `McpHub::room_for`), each
//!   forgotten when its host forgets it; every frame, written whole, within
//!   [`MCP_PROXY_REPLY_MOST`];
//!   a server's own messages throttled per session ([`NOTICES_PER_SECOND`]).
//!   Between the record's word and the call reaching its host only the
//!   turn is looked at again: a change of access in that moment is caught
//!   by the next message, and by [`McpHub::refresh_soon`]'s recheck.
//! - **Warm across turns, closed when it must be.** A session outlives its
//!   turn (its harness keeps it), but a turn that ends fails the calls of
//!   its thread still under way, each cancelled on its host. A session is
//!   closed on its host when its harness ends it, its calling place goes
//!   away or no longer runs the thread, its server moves, or the thread may
//!   no longer use it (a change of access closes it on both sides, and a
//!   close owed to a place away is sent as it is welcomed again). A host
//!   that goes away fails what it was asked.
//! - **Tried on its host.** `mcp_server.test` is asked of the host
//!   ([`McpTest`]) and its answer kept by the record.
//! - **Integrations, through the same engine** (Bridge 1, `unify_clean`).
//!   Every enabled Integration whose runtime is an MCP server (`stdio_mcp`
//!   or `remote_mcp`; the built-in catalog and the owner's approved plugins
//!   alone) is a server of the hub's for each profile a thread may use where
//!   it runs ([`Bridge`]): its id worked out from the integration and its
//!   profile ([`integration_server_id`], the same across restarts), its name
//!   its catalog id, or with its profile's slug where the thread may use
//!   more than one ([`integration_server_name`]); one that shares a name
//!   with a server added by hand wins. What a thread may use is the
//!   record's integration access (`pill_record::resolve_integration_access_for_thread`:
//!   its project's reach, sealed projects, never a contact's conversation,
//!   the runtime scope, a one-shot grant), at the level its integration
//!   offers ([`crate::integrations::effective_tier`]).
//!   - A `stdio_mcp` server runs on the machine that keeps its profile,
//!     reached from elsewhere unless its owner turned that off on its
//!     connection (`proxy_allowed: false`, `#26009`;
//!     [`crate::integrations::hosting_node`]). Its host is
//!     sent how to run it ([`McpHostSpec::integration`]) and never a secret:
//!     the host reads them itself, held in the OS's sandbox and its egress
//!     proxy unless it is a machine's own (`local_only`, Dia).
//!   - A `remote_mcp` server is called by the hub itself over Streamable
//!     HTTP ([`crate::remote_mcp::mcp_post`]: public HTTPS alone, no
//!     redirect, each answer within [`MCP_PROXY_REPLY_MOST`]), with the
//!     profile's sign-in from the hub's key store
//!     ([`crate::remote_mcp::RemoteMcpTokenStore`]), renewed once at a time
//!     as it runs out or is refused; given to a turn only once signed in
//!     (or when it signs in with nothing). Its session (`Mcp-Session-Id`)
//!     is kept per thread, server and caller's session, and ended on the
//!     server (`DELETE`) as it is closed, swept or taken away.
//!   - Every call of either is held to its level's tool policy
//!     ([`crate::remote_mcp::ToolPolicy`]): its tool list filtered, a call
//!     of a tool not in it refused before it leaves the hub at every level
//!     (with no list held, the hub lists the session's tools itself first:
//!     after an idle sweep, a restart or a server's 404), and again under a
//!     renewed sign-in before a refused call is sent once more; a call's
//!     result stripped of `_meta`, and of the sign-in's own tokens. Every
//!     Read-only grant goes through the hub, its own machine's turns too
//!     (never `local`). One message at a time: a batch is refused.
//!   - pill-router's Sound server ([`crate::sound_mcp`]) is one more, no
//!     Integration's: every thread of work's while pill-router serves it,
//!     called by the hub at the owner's own address for it, stopped and
//!     counted as a hosted server's messages are.
//!   - A hosted server's messages (requests, notifications and responses
//!     alike) count with the thread's host calls, each on a task whose
//!     abort is registered first, stopped by a cancel, a close, the turn's
//!     end, the caller's link going or the server being taken away.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use pill_proto::wire::{HubFrame, HUB_MCP_PROXY_FEATURE};
use pill_proto::{
    mcp_request_id, mcp_rpc_error, EffectiveRuntime, McpHostCatalog, McpHostSpec, McpProxyCancel, McpProxyClose, McpProxyReply, McpProxyReq, McpProxyServerNotice, McpServerId, McpServerRow,
    McpServerStatus, McpTest, McpTestOutcome, McpTestResult, Node, NodeId, ResolvedMcpServer, Thread, ThreadId, ThreadState, TurnId, MCP_ACCESS_DENIED, MCP_BUSY, MCP_HOST_OFFLINE, MCP_PROXY_CALL_TIMEOUT_MS,
    MCP_HOST_SESSION_IDLE_MS, MCP_HUB_PING_ID, MCP_PROXY_PER_HOST_MOST, MCP_PROXY_PER_THREAD_MOST, MCP_PROXY_REPLY_MOST, MCP_SESSION_GONE, MCP_TEST_WAIT_MS,
};
use pill_plugin::integration::{ReadOnlyEnforcement, RuntimeMode};
use pill_proto::{CapabilityTier, IntegrationConnectionRow, IntegrationProfileId, IntegrationProfileRow, McpTransport, Millis, MCP_RESERVED_NAMES};
use pill_record::{SqliteStore, StoreError};
use serde_json::Value;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use crate::access_policy::{self, Audience};
use crate::custom_plugins::{CustomPlugins, Known};
use crate::keys::Keys;
use crate::integrations::{outward_email_cal, run_cloud_guard};
use crate::outward_draft::ApprovedOutwardDraft;
use crate::remote_mcp::{GrantedScope, RemoteMcpTokenStore, RemoteMcpTokens, SharedTransport, ToolPolicy};
use crate::outbox::Outbox;
use crate::record::Record;
use crate::sound_mcp::{self, SoundBridge, SoundPlan};
use crate::transcripts::{ThreadView, Transcripts};

/// The most threads whose given servers are noted at once; past it, the
/// oldest go (a turn of theirs sent again notes them again).
pub const GIVEN_MOST: usize = 4096;
/// The most sessions one thread keeps with one server through the hub.
pub const SESSIONS_PER_THREAD_MOST: usize = 8;
/// The most sessions one host is asked to keep through the hub: past it,
/// the one idle longest (no call of it under way) is closed on its host to
/// make room ([`McpHub::make_room`]). A host keeps a harness's session
/// virtual (no process) until it first calls something
/// (`pill_node::mcp_host::VIRTUAL_SESSIONS_MOST`, its live ones far fewer),
/// so most of these cost it nothing.
pub const SESSIONS_PER_HOST_MOST: usize = 512;
/// A relayed `initialize` this slow (or slower) is said in the log.
pub const SLOW_INIT_WARN: Duration = Duration::from_secs(3);
/// A host's server whose last relayed `initialize`s' 95th percentile is
/// this slow is said in the log, once [`INIT_HEALTH_SAMPLES_LEAST`] are
/// kept.
pub const SLOW_INIT_P95_WARN: Duration = Duration::from_secs(3);
/// How long after a server's slowness is said it is not said again.
pub const SLOW_INIT_ALERT_COOLDOWN: Duration = Duration::from_secs(60);
/// How many of a server's last relayed `initialize`s are kept.
pub const INIT_HEALTH_WINDOW: usize = 32;
/// How many a 95th percentile needs.
pub const INIT_HEALTH_SAMPLES_LEAST: usize = 3;
/// How long a host's server's relayed `initialize`s are kept once none
/// is relayed: well past [`SLOW_INIT_ALERT_COOLDOWN`], so a host's link
/// dropping and coming back keeps its history and its cooldown.
pub const INIT_HEALTH_TTL: Duration = Duration::from_secs(3600);
/// The most hosts' servers whose relayed `initialize`s are kept: past it
/// the one relayed longest ago goes.
pub const INIT_HEALTH_MOST: usize = 1024;
/// The most messages of callers being checked at once, over every caller:
/// past it a request is answered busy and a notification dropped.
pub const CHECKING_MOST: usize = 256;
/// The most messages a server may send of its own for one session in a
/// second ([`NOTICE_BYTES_MOST`] bytes of them at most): past either, the
/// rest of that second's are dropped.
pub const NOTICES_PER_SECOND: u32 = 64;
pub const NOTICE_BYTES_MOST: usize = 2 * 1024 * 1024;
/// How long a session no message went through is kept in the hub's map:
/// as long as its host keeps it ([`MCP_HOST_SESSION_IDLE_MS`]), so the hub
/// never counts a session its host has already ended.
const SESSION_FORGOTTEN: Duration = Duration::from_millis(MCP_HOST_SESSION_IDLE_MS);
/// How often calls are looked at for their time and their turn.
const TICK: Duration = Duration::from_secs(1);
/// How often every host's catalog is worked out again, and sent where it
/// changed (a secret rotated, a change a hook missed).
pub const CATALOG_EVERY: Duration = Duration::from_secs(30);
/// How long past a call's own time the hub waits for its host: the host
/// answers its own time-out first.
const CALL_GRACE: Duration = Duration::from_secs(5);

/// How long a message waits for its host to be ready: back after its link
/// dropped or the hub started ([`HOST_TRANSIENT_WINDOW`]), and sent its
/// catalog. Well within what a harness waits for a handshake
/// ([`pill_proto::MCP_PROXY_INIT_TIMEOUT_MS`]).
pub const HOST_RECONNECT_WAIT: Duration = Duration::from_secs(5);
/// How long after its link dropped, or after the hub started, a host not
/// connected is taken to be on its way back. Past it, it is offline: a
/// message for it is refused at once.
pub const HOST_TRANSIENT_WINDOW: Duration = Duration::from_secs(30);
/// The most hosts whose links' drops are remembered at once: past it, the
/// one longest ago goes.
const LAST_DOWN_MOST: usize = 256;

/// How long a message relayed to its host node is waited for: its own time
/// ([`pill_proto::mcp_proxy_wait_ms`]: an `initialize` handshake far
/// shorter than a call, #29511) and [`CALL_GRACE`]. A hosted (`remote_mcp`)
/// server's `initialize` is run under the call budget here
/// ([`McpHub::remote_run`]), but its calling node waits for any
/// `initialize` through the hub only the handshake time and its own grace
/// (25s), then lets it go: that bounds it too.
fn relay_wait(message: &serde_json::Value) -> Duration {
    Duration::from_millis(pill_proto::mcp_proxy_wait_ms(message)) + CALL_GRACE
}

/// What a caller is told of a server that is not its thread's to use here:
/// the same words whatever the reason, so no one learns from them which
/// servers the hub keeps.
pub const NOT_GIVEN: &str = "this MCP server is not this thread's to use here";
/// What a caller is told of a thread it does not run.
pub const NOT_HERE: &str = "this thread does not run at this place";
/// What a caller is told of a thread whose turn has ended.
pub const TURN_ENDED: &str = "this thread's turn has ended: it can call nothing until its next turn";
/// What a caller is told when the server's host cannot take the call.
pub const HOST_AWAY: &str = "this MCP server's machine is offline, or runs a pill.dev without the hub's MCP servers";
/// What a caller is told when the server's host is a Windows machine, and
/// the server is one held in its host's own sandbox ([`McpHub::cannot_hold`]).
pub const HOST_CANNOT_HOLD: &str = "this MCP server runs only held in its machine's own sandbox, and its machine runs Windows, where Pill cannot hold a server in one";
/// What a caller is told when the server reaches its service by addresses
/// (`permissions.network_cidrs`), and its host runs a Pill from before that,
/// which would run it with no network ([`McpHub::cannot_hold`]).
pub const HOST_NEEDS_CIDRS: &str = "this MCP server's machine runs a pill.dev from before integrations could reach a service by its addresses: update that machine's pill.dev, then retry";
/// What a caller is told when the host went away mid-call.
pub const HOST_LEFT: &str = "this MCP server's machine went away before it answered";
/// What a caller is told when the host took too long.
pub const TOO_SLOW: &str = "this MCP server took too long to answer";
/// What a caller is told of a message or an answer past
/// [`MCP_PROXY_REPLY_MOST`], its whole frame counted.
pub const TOO_LARGE: &str = "this MCP message is larger than the hub passes on (8 MiB)";
/// What a caller is told of an approved email whose files make its frame
/// that large.
pub const OUTWARD_TOO_LARGE: &str = "the approved draft is larger with its files than Pill passes on to this integration (8 MiB, about 6 MB of files): an answered draft cannot be changed, so ask again with fewer or smaller files, or a link to them. Nothing was sent; the member's yes was not used";
/// What a caller is told of an approved email or invite whose server did not
/// start, or answer, on its machine.
pub const OUTWARD_NOT_STARTED: &str = "this MCP server did not start, or did not answer, on its machine: nothing was sent, and the member's yes was not used. Try again, or have the member test it in Settings, Integrations";
/// What a caller is told when the hub could not read its record.
pub const NOT_READY: &str = "the hub could not check this call just now: try again";
/// What a caller is told past [`SESSIONS_PER_THREAD_MOST`] or
/// [`SESSIONS_PER_HOST_MOST`].
pub const TOO_MANY_SESSIONS: &str = "too many sessions with this MCP server are open: end one first";
/// What a test of a server switched off keeps.
pub const TEST_OFF: &str = "This MCP server is off: turn it on, then test it.";
/// What a test keeps when the server's machine is connected but runs a Pill
/// from before the hub's MCP servers.
pub const TEST_OLD_PILL: &str = "This machine runs an older version of Pill without MCP server support: update Pill there, then test again.";
/// What a test keeps when the server's machine is not connected.
pub const TEST_AWAY: &str = "This machine is offline: test the server again once it is back.";
/// What a caller is told past [`CHECKING_MOST`] or the in-flight bounds.
pub const BUSY: &str = "too many MCP calls are under way: try again shortly";
/// What a caller is told of a batch for an Integration's server.
pub const NO_BATCH: &str = "an integration's MCP server takes one message at a time, never a batch";
/// What a caller is told of a tool call at Read-only before the session
/// listed its tools.
pub const LIST_FIRST: &str = "list this server's tools (`tools/list`) first: each call is checked against what it lists at this thread's level";
/// What a caller is told of a tool not listed for its level.
pub const TOOL_REFUSED: &str = "this tool is not one this MCP server lists for this thread's level";
/// The built-in Flighty's manifest id: its server's 401 is watched for
/// ([`McpHub::sign_in_ended`]).
const FLIGHTY_ID: &str = "dev.pill.flighty";
/// What a Flighty profile whose token was refused is kept with.
pub const FLIGHTY_SIGN_IN_ENDED: &str = "Flighty rejected this token — reconnect in Settings → Integrations → Flighty to refresh it.";
/// What Flighty's server says of a token its API refused, word for word
/// (`flighty_mcp` 0.1.0's `FlightyAuthError`): the 401 of a revoked or
/// replaced token, and the 403 the health check reads alike.
const FLIGHTY_REFUSED: [&str; 2] = ["Flighty API rejected authentication/access (401)", "Flighty API rejected authentication/access (403)"];
/// How often one profile is kept as signed out by tool calls' answers.
const EXPIRED_SAID_EVERY: Duration = Duration::from_secs(10 * 60);
/// The most profiles remembered as said signed out before old ones go.
const EXPIRED_SAID_MOST: usize = 256;

/// Whether a tool call's answer says the server's sign-in was refused:
/// Flighty's `Flighty API rejected authentication/access (401)`, as an
/// error result (`isError`) or a JSON-RPC error.
pub fn auth_rejected(message: &Value) -> bool {
    let says = |text: &str| FLIGHTY_REFUSED.iter().any(|refused| text.contains(refused));
    let failed = message.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
    let in_content = failed && message.pointer("/result/content").and_then(Value::as_array).is_some_and(|parts| parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str)).any(says));
    let in_error = message.pointer("/error/message").and_then(Value::as_str).is_some_and(says);
    in_content || in_error
}

/// What a caller is told of a hosted server whose sign-in is gone.
pub const SIGNED_OUT: &str = "this integration is signed out, or its sign-in expired: the owner signs in again in Settings, Integrations";
/// How long opening a `stdio_mcp` server's session waits for its sign-in to
/// be renewed and handed to its machine ([`McpHub::sign_in_ready`]): within
/// what a harness waits for a handshake
/// ([`pill_proto::MCP_PROXY_INIT_TIMEOUT_MS`]). The renewal goes on past it,
/// so the next try finds it done.
const SIGN_IN_READY_WAIT: Duration = Duration::from_secs(10);
/// What a caller is told of a hosted server that could not be reached.
pub const REMOTE_AWAY: &str = "this hosted MCP server could not be reached, or answered with an error: try again shortly";
/// What a caller is told when a server answered nothing to a request.
pub const NO_ANSWER: &str = "this MCP server gave no answer";
/// What a call of the hub's own says when its session with a hosted server
/// ended under it ([`McpHub::hub_tool_call`]).
const OWN_SESSION_GONE: &str = "its session with the server ended: could not be reached";
/// What a harness is told of its own answer to a hosted server's
/// elicitation: the hub answers every one, with the owner, in Inbox.
pub const ELICITATION_HUBS_OWN: &str = "a hosted MCP server's elicitation is answered by the owner in Inbox, never by the harness";
/// The most of a call's time kept back, past an elicitation's wait, to
/// tell its server the answer and read the call's own
/// ([`McpHub::elicit`]): a quarter of a shorter call's.
const ELICIT_REPLY_MARGIN: Duration = Duration::from_secs(5);
/// JSON-RPC's code for a message that is no request it takes (a batch).
pub const MCP_INVALID_REQUEST: i64 = -32600;
/// JSON-RPC's code for a call it cannot check yet ([`LIST_FIRST`]).
pub const MCP_INVALID_PARAMS: i64 = -32602;
/// What an Integration's server's id is worked out under
/// ([`integration_server_id`]).
pub const INTEGRATION_ID_DOMAIN: &[u8] = b"pill.integration.mcp.v1\0";
/// The most tools one session's list is kept of.
pub const TOOLS_KEPT_MOST: usize = 4096;
/// The most bytes of tools one session's list is kept of, each tool counted
/// as written.
pub const TOOLS_CACHE_BYTES_MOST: usize = 1_048_576;
/// The most pages of `tools/list` the hub reads itself for a session it
/// holds no list of ([`McpHub::hydrate_host`], [`McpHub::hydrate_remote`]).
pub const HYDRATE_PAGES_MOST: usize = 16;
/// How long the hub waits for a session's server to answer a `ping`, before
/// an approved draft's yes is spent on a call in it.
const PING_WAIT: Duration = Duration::from_secs(15);
/// As [`PING_WAIT`], of a session on a host: the time its server may take to
/// start there ([`pill_proto::MCP_PROXY_INIT_TIMEOUT_MS`],
/// [`pill_proto::MCP_HUB_PING_ID`]), and 10 s for it to answer.
const HOST_PING_WAIT: Duration = Duration::from_millis(pill_proto::MCP_PROXY_INIT_TIMEOUT_MS + 10_000);
/// How long the hub waits for each page of a list it asks for itself.
const HYDRATE_PAGE_WAIT: Duration = Duration::from_secs(30);
/// A View's MCP adapter call's whole time (an adapter run's,
/// [`crate::view_contracts::adapter::ADAPTER_TIMEOUT_MS`]), and the half of
/// it its session may take to open, list and renew its sign-in before the
/// call: past that, nothing is called.
pub const VIEW_CALL_BUDGET: (Duration, Duration) = (Duration::from_millis(crate::view_contracts::adapter::ADAPTER_TIMEOUT_MS), Duration::from_millis(crate::view_contracts::adapter::ADAPTER_TIMEOUT_MS / 2));
/// The most messages to hosted servers under way at once, over the hub.
pub const REMOTE_CALLS_MOST: usize = 256;
/// The most messages to one hosted server under way at once.
pub const REMOTE_PER_SERVER_MOST: usize = 64;
/// The longest tool name a harness hands a model's provider, a server's
/// name and its tool's composed (`mcp__<server>__<tool>`): a provider
/// refuses a whole request that carries a longer one, so every turn of the
/// thread would fail, not one tool.
pub const HARNESS_TOOL_NAME_MOST: usize = 64;
/// What a harness puts around a server's and a tool's names: `mcp__` and
/// `__`.
pub const HARNESS_TOOL_NAME_FRAME: usize = "mcp__".len() + "__".len();
/// The shortest a tool's name an Integration's server always leaves room
/// for within [`HARNESS_TOOL_NAME_MOST`]: an alias
/// ([`harness_tool_name`]) keeps at least 8 of its first characters.
pub const TOOL_NAME_LEAST: usize = 17;
/// The most characters of an Integration's MCP server's name
/// ([`integration_server_name`], [`bundle_member_name`]): the composed
/// name of any of its tools fits within [`HARNESS_TOOL_NAME_MOST`].
pub const INTEGRATION_SERVER_NAME_MOST: usize = HARNESS_TOOL_NAME_MOST - HARNESS_TOOL_NAME_FRAME - TOOL_NAME_LEAST;
/// The most characters of an Integration's MCP server's name before they
/// were held to [`INTEGRATION_SERVER_NAME_MOST`] (what older transcripts
/// name it by: [`legacy_integration_server_name`]).
pub const LEGACY_SERVER_NAME_MOST: usize = 64;
/// What a server's name cut short ends with: `-` and 6 hex digits of its
/// whole name's hash ([`fit_server_name`]).
const SERVER_NAME_TAIL: usize = 7;
/// What a server's name's hash is made under.
const SERVER_NAME_DOMAIN: &[u8] = b"pill.mcp.server-name.v1\0";
/// What an alias ends with: `_` and 8 hex digits of its tool's name's hash.
const TOOL_ALIAS_TAIL: usize = 9;
/// What a tool's alias's hash is made under.
const TOOL_ALIAS_DOMAIN: &[u8] = b"pill.mcp.tool-alias.v1\0";
/// How long each attempt at one of MCP's own lists
/// ([`pill_proto::MCP_ANY_TIME_LISTS`]) to a hosted server is waited on
/// before a second is sent beside it ([`hedged_list`]): the whole list is
/// held to its 25 s window ([`list_window`]), which with its
/// `notifications/initialized` waited on first ends inside a harness's own
/// wait for a list (Claude Code's 30 s), so one stalled connection is
/// tried again rather than leaving the session with no tools.
pub const REMOTE_LIST_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);
/// The pause before a list's second attempt (shorter where the attempt's
/// time is: a tenth of it).
const REMOTE_LIST_RETRY_BACKOFF: Duration = Duration::from_millis(200);
/// What a list's attempt that ran out of time is said as: read as a timeout
/// ([`crate::remote_mcp::PostFailure`]), by the transport's own words
/// ([`crate::remote_mcp::failure::NOT_ANSWERED_WITHIN`]).
const LIST_ATTEMPT_TIMED_OUT: &str = "this list did not answer within its attempt's time";
/// How long a session's message waits on its `notifications/initialized`
/// still under way, so the server hears it first: never longer, so a
/// notification that hangs never holds the session.
pub const REMOTE_INITIALIZED_WAIT: Duration = Duration::from_secs(2);
/// The methods a hosted server's failure is logged with by name; any other
/// is `other`, a response `response` (a harness's method is never logged as
/// said).
const LOGGED_METHODS: [&str; 17] = [
    "initialize",
    "notifications/initialized",
    "notifications/cancelled",
    "notifications/roots/list_changed",
    "ping",
    "tools/list",
    "tools/call",
    "resources/list",
    "resources/templates/list",
    "resources/read",
    "resources/subscribe",
    "resources/unsubscribe",
    "prompts/list",
    "prompts/get",
    "completion/complete",
    "logging/setLevel",
    "tasks/get",
];
/// What a caller is told of a thread at its limit of messages under way.
pub const THREAD_BUSY: &str = "this thread has 32 MCP calls under way already: wait for one to end";
/// What a caller is told when a server's tools could not be listed for a
/// call to be checked against.
pub const NOT_LISTED: &str = "this MCP server's tools could not be listed to check this call: try again";
/// The most sessions the hub lists the tools of at once for their calls, on
/// one machine ([`McpHub::list_for_call`]): cold calls never pile listings
/// onto a host past it (Bridge 1 N2). Calls waiting on one session's listing
/// count once: it is listed once.
pub const LISTINGS_PER_HOST_MOST: usize = 32;
/// The most such sessions listed at once, over every machine.
pub const LISTINGS_MOST: usize = 128;
/// A call refused for want of room to list its session's tools.
pub const LISTINGS_BUSY: &str = "too many MCP tool lists are being read on that machine now: try again shortly";

/// What one turn of a thread was given, where it runs, and the turn it
/// was dispatched for (the record's `Thread::turn` then).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    pub runtime: EffectiveRuntime,
    pub servers: Vec<McpServerId>,
    pub turn: Option<TurnId>,
}

/// Where a thread's turns stood as one of its messages was taken in: what
/// says that message's turn is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TurnMark {
    /// Taken in this open turn, by its start's piece.
    Open(i64),
    /// Taken with no turn open: before its turn's start was written (a
    /// harness's first `initialize`), or between turns. The pieces of the
    /// thread's last start and last end then (0, none), so a turn that both
    /// started and ended between two looks is seen all the same.
    Before { started_seq: u64, ended_seq: u64 },
}

impl TurnMark {
    /// How `caller` holds a thread's turn, by the transcript alone.
    fn of(view: Option<&ThreadView>, caller: &NodeId) -> TurnMark {
        match view {
            Some(v) if v.turn_open && v.held_by(caller) => TurnMark::Open(v.started_seq as i64),
            Some(v) => TurnMark::Before { started_seq: v.started_seq, ended_seq: v.ended_seq },
            None => TurnMark::Before { started_seq: 0, ended_seq: 0 },
        }
    }

    /// This mark brought up to `view`; none once its turn is over: the open
    /// turn it was taken in is no longer open there, or, taken with none
    /// open, one came and went since or another place runs the thread. With
    /// neither a start nor an end since, it stands (between turns).
    fn now(self, view: Option<&ThreadView>, caller: &NodeId) -> Option<TurnMark> {
        let at = TurnMark::of(view, caller);
        let TurnMark::Before { started_seq, ended_seq } = self else { return (at == self).then_some(self) };
        if matches!(at, TurnMark::Open(_)) {
            return Some(at);
        }
        let Some(v) = view else { return Some(self) };
        // The end of a turn the hub had ended itself may come late: owed
        // already as this was taken, it is the turn before's, not its own.
        let owed = started_seq > ended_seq;
        let went = !v.turn_open && (v.started_seq > started_seq || (v.ended_seq > ended_seq && !owed));
        let elsewhere = v.runner().is_some_and(|runner| runner != *caller);
        (!went && !elsewhere).then_some(self)
    }
}

/// One call under way, by the hub's own id.
#[derive(Debug)]
struct Pending {
    caller: NodeId,
    caller_call: String,
    thread: ThreadId,
    server: McpServerId,
    host: NodeId,
    session_id: Option<String>,
    /// The JSON-RPC id of the request, for the error that answers it.
    request: Option<serde_json::Value>,
    deadline: Instant,
    /// The turn it was taken in, or how its thread's turns stood when it
    /// was taken before its turn's start was written, until the sweep sees
    /// that start.
    mark: TurnMark,
    /// An Integration's server's list or call: its answer held to the
    /// tool policy ([`shape_answer`]).
    shape: Option<Shape>,
    /// An `initialize` request.
    is_init: bool,
    /// An Integration's server's `initialize`: its integration, whose
    /// manifest's `safety_notes` its answer is given
    /// ([`McpHub::attach_safety_notes`]). None for any other request and
    /// for a server added by hand.
    integration: Option<String>,
    /// It opened its session at the hub: taken out again (and closed on its
    /// host) unless it is answered with a result.
    opened_session: bool,
    /// A tool call to an Integration's server whose answer may say its
    /// sign-in ended (Flighty's 401, [`auth_rejected`]): the profile it runs
    /// as, kept as signed out when it does.
    expiry_watch: Option<IntegrationProfileId>,
    /// An approved email or invite, its yes claimed: settled from the
    /// answer ([`McpHub::take_reply`]), or, however else the call is let go
    /// (cancelled, past its time, a link gone), as not confirmed.
    outward_settle: Option<outward_email_cal::Settling>,
    /// When it was sent on.
    started: Instant,
}

/// How a host's server's relayed `initialize`s went, as
/// [`McpHub::init_latency_health`] says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InitLatencyHealth {
    /// How many of its last are kept (at most [`INIT_HEALTH_WINDOW`]):
    /// answered or timed out, never failed.
    pub samples: usize,
    pub last_ms: u64,
    /// The 95th percentile of those kept; 0 with fewer than
    /// [`INIT_HEALTH_SAMPLES_LEAST`].
    pub p95_ms: u64,
    pub timeouts: u64,
    /// Answered with an error, or with no result.
    pub failures: u64,
    /// Times its slowness was said in the log.
    pub alerts: u64,
    /// Times it was slow again within its cooldown.
    pub suppressed: u64,
}

/// When a relayed `initialize` is slow enough to be said: one this slow, a
/// 95th percentile this slow, and how long before it is said again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitLatencyLimits {
    pub single: Duration,
    pub p95: Duration,
    pub cooldown: Duration,
}

impl Default for InitLatencyLimits {
    fn default() -> Self {
        InitLatencyLimits { single: SLOW_INIT_WARN, p95: SLOW_INIT_P95_WARN, cooldown: SLOW_INIT_ALERT_COOLDOWN }
    }
}

/// A host's server's last relayed `initialize`s.
#[derive(Default)]
struct InitTrack {
    said: InitLatencyHealth,
    window: VecDeque<Duration>,
    last_alert: Option<Instant>,
    /// When one was last relayed ([`INIT_HEALTH_TTL`]).
    last_seen: Option<Instant>,
}

/// The 95th percentile of `window`, nearest rank.
fn percentile_95(window: &VecDeque<Duration>) -> Duration {
    let mut sorted: Vec<Duration> = window.iter().copied().collect();
    sorted.sort_unstable();
    let rank = (sorted.len() * 95).div_ceil(100).max(1);
    sorted.get(rank - 1).copied().unwrap_or_default()
}

/// Whether a host's answer is a result: an object (or a batch's item)
/// holding one and no error.
fn answered_with_a_result(message: Option<&Value>) -> bool {
    let one = |m: &Value| m.get("result").is_some() && m.get("error").is_none();
    match message {
        Some(Value::Array(items)) => items.iter().any(one),
        Some(m) => one(m),
        None => false,
    }
}

/// What an answer of an Integration's server is held to: the method it
/// answers and the policy of the thread's level.
#[derive(Clone, Debug)]
struct Shape {
    method: Shaped,
    policy: ToolPolicy,
    /// The longest a listed tool's name is given to a harness as
    /// ([`tool_name_most`] of its server's name; past it, an alias,
    /// [`harness_tool_name`]).
    tool_most: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shaped {
    /// `tools/list`; `paged`: a page after the first (`cursor`).
    List { paged: bool },
    /// `tools/call`.
    Call,
}

/// The tool method a message is, where it is one an answer is held for.
fn shaped(message: &Value) -> Option<Shaped> {
    match message.get("method").and_then(Value::as_str) {
        Some("tools/list") => Some(Shaped::List { paged: message.pointer("/params/cursor").is_some_and(|cursor| !cursor.is_null()) }),
        Some("tools/call") => Some(Shaped::Call),
        _ => None,
    }
}

/// Whether a message opens a session: an `initialize` request.
fn opens(message: &Value) -> bool {
    message.get("method").and_then(Value::as_str) == Some("initialize") && mcp_request_id(message).is_some()
}

/// A session of a thread's harness with a server, as the hub passed its
/// messages: closed on its host when its caller goes, ends it, the server
/// moves or the thread may no longer use it. Kept warm across turns.
#[derive(Clone, Debug)]
struct Bound {
    caller: NodeId,
    host: NodeId,
    last: Instant,
    /// [`State::touches`] as a message last went through it: which of two
    /// sessions with the same `last` (a coarse clock) was idle longer.
    touch: u64,
    /// The server's own messages this second, and their bytes.
    window: Instant,
    notices: u32,
    notice_bytes: usize,
    /// An Integration's server's tools as it listed them for this session
    /// (every page merged, as given; within [`TOOLS_KEPT_MOST`] and
    /// [`TOOLS_CACHE_BYTES_MOST`]): what its calls are checked against.
    tools: Option<Arc<Vec<Value>>>,
}

type SessionKey = (ThreadId, McpServerId, Option<String>);

/// A thread's session with a hosted (`remote_mcp`) server, called by the
/// hub itself: the server's own session id and protocol version once it
/// said them, and the tools it listed.
#[derive(Clone, Debug)]
struct RemoteBound {
    caller: NodeId,
    last: Instant,
    plan: RemotePlan,
    mcp_session: Option<String>,
    protocol: Option<String>,
    tools: Option<Arc<Vec<Value>>>,
    /// The session's `notifications/initialized` under way: its sender is
    /// dropped as that message's task ends, however it ends (answered,
    /// timed out, stopped). The session's next messages wait on it, up to
    /// [`REMOTE_INITIALIZED_WAIT`], so a list never overtakes it on a
    /// connection of its own.
    initialized: Option<tokio::sync::watch::Receiver<()>>,
    /// One the hub opened for a call of its own ([`OwnSession`]), its
    /// caller no node: it ends with that call, never because its thread
    /// runs nowhere, runs elsewhere or may no longer use the server, and no
    /// other call goes in it.
    hub_owned: bool,
}

/// One message to a hosted server under way (a request, a notification or
/// a response alike), by the hub's own id: its task's abort registered
/// before the task is made.
#[derive(Debug)]
struct RemoteCall {
    caller: NodeId,
    caller_call: String,
    thread: ThreadId,
    server: McpServerId,
    session_id: Option<String>,
    request: Option<Value>,
    /// A request: its caller waits for an answer.
    expects: bool,
    /// As [`Pending::mark`].
    mark: TurnMark,
    abort: futures_util::future::AbortHandle,
    /// What its caller is answered where its server is taken from its
    /// thread under it: a Sound render's, which may have happened
    /// ([`sound_mcp::lost_render`]).
    if_revoked: Option<Value>,
}

/// Tests only: where the hosts' catalogs stop once read from the record,
/// and where what turns were given does once checked against it
/// ([`Outbox::pause_at`]).
#[cfg(test)]
const CATALOGS_READ: &str = "mcp catalogs read";
#[cfg(test)]
const GIVEN_CHECKED: &str = "mcp given checked";
/// Tests only: where an approved draft's yes is spent and its call not yet
/// sent.
#[cfg(test)]
const OUTWARD_CLAIMED: &str = "outward claimed";

/// A link that takes the hub's MCP servers.
#[derive(Clone, Copy, Debug)]
struct LinkSpeaks {
    /// A cloud sandbox's: it hosts none.
    sandbox: bool,
    /// It holds one run to its end alone in its sandbox (Windows,
    /// [`pill_proto::integrations_exec::CallsHeld::container`]): never sent
    /// a call of a server that runs only held in one.
    runs_once: bool,
    /// It lets a server held in its sandbox reach the address ranges its
    /// manifest names
    /// ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE`]):
    /// one that does not is never sent a call of a server that names some.
    egress_cidrs: bool,
    /// It has Pill's own `pill-printenv`
    /// ([`pill_proto::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE`]):
    /// one that does not could not read a catalog that names it, and is sent
    /// the system's `printenv` in its place ([`catalog_servers`]).
    secret_env_helper: bool,
    /// The connection that said so: what is made for it goes on that one
    /// alone.
    conn: u64,
    /// Its link-up is past its catalog ([`McpHub::link_up`]): messages go to
    /// it from now on, never ahead of that. A sandbox's, sent none, at once.
    ready: bool,
}

#[derive(Default)]
struct State {
    /// Links that said [`HUB_MCP_PROXY_FEATURE`], by the connection each
    /// said it on.
    speaks: HashMap<NodeId, LinkSpeaks>,
    /// What each thread's last turn was given, by the node or link it was
    /// sent to: kept across that link's drops (its turn runs on), and
    /// forgotten only past [`GIVEN_MOST`] or as it is given anew.
    given: HashMap<(NodeId, ThreadId), Given>,
    order: VecDeque<(NodeId, ThreadId)>,
    pending: HashMap<String, Pending>,
    /// When each profile was last kept as signed out by a tool call's
    /// answer ([`McpHub::sign_in_ended`]): once per [`EXPIRED_SAID_EVERY`].
    expired_said: HashMap<IntegrationProfileId, Instant>,
    sessions: HashMap<SessionKey, Bound>,
    /// Messages passed through `sessions` so far ([`Bound::touch`]).
    touches: u64,
    /// What each host was last sent (a hash of it, never its secrets).
    catalogs: HashMap<NodeId, String>,
    /// Tests asked of hosts, waiting for their answers.
    tests: HashMap<String, (NodeId, McpServerId, oneshot::Sender<McpTestResult>)>,
    /// Closes of every session of a thread with a server ([`McpHub::revoke`])
    /// a node was away for: sent as it is welcomed again, so a server taken
    /// from a thread while its place was offline is never used on there
    /// (a local one included). At most [`OWED_MOST`] per node.
    owed: HashMap<NodeId, Vec<(ThreadId, McpServerId)>>,
    /// Sessions with hosted servers the hub calls itself.
    remote: HashMap<SessionKey, RemoteBound>,
    /// Calls of hosted servers under way.
    remote_calls: HashMap<String, RemoteCall>,
    /// Lists the hub asked a host for itself, by the hub's own id: the host
    /// they went to, and where the answer goes.
    internal: HashMap<String, (NodeId, oneshot::Sender<McpProxyReply>)>,
    /// Calls waiting on the hub's own listing of their session's tools
    /// ([`McpHub::list_for_call`]), by the hub's own id: counted with the
    /// thread's calls under way, and stopped (their slot taken out) by a
    /// cancel, a close, their caller's link going or their server being
    /// taken away.
    listing: HashMap<String, Listing>,
    /// Messages waiting for their host to be ready ([`McpHub::wait_host`]),
    /// by the hub's own id: counted and stopped as `listing`'s are.
    waiting_host: HashMap<String, WaitingHost>,
    /// When each host's link last dropped, until it is ready again: at most
    /// [`LAST_DOWN_MOST`], none kept long past [`HOST_TRANSIENT_WINDOW`].
    last_down: HashMap<NodeId, Instant>,
    /// Nodes connected without [`HUB_MCP_PROXY_FEATURE`], by the connection
    /// that did not say it: never waited for on that one.
    unspeaking: HashMap<NodeId, u64>,
    /// Sessions a View's MCP adapter holds with a `stdio_mcp` server on
    /// its host ([`McpHub::view_adapter_call`]), by their own key: whatever
    /// their server says of its own goes nowhere, an elicitation declined
    /// and marked so the call fails closed.
    view_sessions: HashMap<SessionKey, ViewSession>,
}

/// A View's own session with a `stdio_mcp` server on its host.
#[derive(Debug)]
struct ViewSession {
    host: NodeId,
    elicited: Arc<std::sync::atomic::AtomicBool>,
}

/// A call waiting on its session's listing. Taking it out of
/// [`State::listing`] drops `stop`, which ends the wait: the call is never
/// sent.
#[derive(Debug)]
struct Listing {
    /// The machine its session's tools are listed on.
    host: NodeId,
    caller: NodeId,
    caller_call: String,
    thread: ThreadId,
    server: McpServerId,
    session_id: Option<String>,
    request: Option<Value>,
    _stop: oneshot::Sender<()>,
}

/// A message waiting for its host to be ready. Taking it out of
/// [`State::waiting_host`] drops `stop`, which ends the wait: the message is
/// never sent.
#[derive(Debug)]
struct WaitingHost {
    host: NodeId,
    caller: NodeId,
    caller_call: String,
    thread: ThreadId,
    server: McpServerId,
    session_id: Option<String>,
    _stop: oneshot::Sender<()>,
}

/// How a host stands for a message to it now ([`McpHub::host_stands`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostStands {
    Ready,
    /// Being welcomed, or taken to be on its way back: worth a short wait.
    Coming,
    /// Offline, or it does not host the hub's servers.
    Away,
}

/// How a message's wait for its host ended ([`McpHub::wait_host`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostWait {
    Ready,
    Away,
    /// Cancelled, closed or its caller gone: never sent, no one to tell.
    Stopped,
}

impl State {
    /// The messages of `thread` under way through the hub, over every server
    /// and kind: host calls and hosted servers' messages together.
    fn under_way(&self, thread: &ThreadId) -> usize {
        self.pending.values().filter(|p| &p.thread == thread).count() + self.remote_calls.values().filter(|call| &call.thread == thread).count() + self.listing.values().filter(|waiting| &waiting.thread == thread).count() + self.waiting_host.values().filter(|waiting| &waiting.thread == thread).count()
    }

    /// Takes out every message waiting for its host that `which` names: its
    /// wait ends and it is never sent.
    fn stop_waiting_host(&mut self, which: impl Fn(&WaitingHost) -> bool) {
        self.waiting_host.retain(|_, waiting| !which(waiting));
    }

    /// Notes that `host`'s link dropped now. Those that dropped longer than
    /// `window` ago say nothing any more and go.
    fn note_down(&mut self, host: &NodeId, window: Duration) {
        self.last_down.retain(|_, at| at.elapsed() < window);
        if !self.last_down.contains_key(host) && self.last_down.len() >= LAST_DOWN_MOST {
            let oldest = self.last_down.iter().min_by_key(|(_, at)| **at).map(|(host, _)| host.clone());
            if let Some(oldest) = oldest {
                self.last_down.remove(&oldest);
            }
        }
        self.last_down.insert(host.clone(), Instant::now());
    }

    /// Takes out every call waiting on a listing that `which` names: its
    /// wait ends and it is never sent. Handed back, to be told why where
    /// its caller still waits.
    fn stop_listing(&mut self, which: impl Fn(&Listing) -> bool) -> Vec<Listing> {
        let ids: Vec<String> = self.listing.iter().filter(|(_, waiting)| which(waiting)).map(|(id, _)| id.clone()).collect();
        ids.into_iter().filter_map(|id| self.listing.remove(&id)).collect()
    }

    /// Takes out (and stops) every hosted server's message `which` names,
    /// handed back for a caller that still waits to be told.
    fn abort_remote(&mut self, which: impl Fn(&RemoteCall) -> bool) -> Vec<RemoteCall> {
        let mut stopped = Vec::new();
        let ids: Vec<String> = self.remote_calls.iter().filter(|(_, call)| which(call)).map(|(id, _)| id.clone()).collect();
        for id in ids {
            if let Some(call) = self.remote_calls.remove(&id) {
                call.abort.abort();
                stopped.push(call);
            }
        }
        stopped
    }
}

/// Why the hub could not list a session's tools itself.
#[derive(Debug)]
enum Hydrate {
    /// The session is no longer held: its caller opens it again.
    Gone,
    Refused(Refusal),
}

/// The most closes kept owed to one node away; past it, the oldest go (its
/// turns' next dispatch gives each what it may use anew).
pub const OWED_MOST: usize = 1024;

impl State {
    /// Notes what `key`'s turn was given, in place of what it was, as the
    /// newest: past [`GIVEN_MOST`] the oldest go. Every way `given` is
    /// filled goes through here (a turn sent, or worked out again from the
    /// record after a restart), so the bound holds for all of them.
    fn note_given(&mut self, key: (NodeId, ThreadId), given: Given) {
        if self.given.insert(key.clone(), given).is_some() {
            self.order.retain(|held| held != &key);
        }
        self.order.push_back(key);
        while self.order.len() > GIVEN_MOST {
            if let Some(oldest) = self.order.pop_front() {
                self.given.remove(&oldest);
            }
        }
    }
}

/// The hub's side of its MCP servers: what each host runs, what each turn
/// may use, and every proxied call. Shared by the runner, the nodes' side
/// and the way in.
pub struct McpHub {
    record: Record,
    keys: Arc<Keys>,
    outbox: Outbox,
    transcripts: Transcripts,
    state: Mutex<State>,
    next: AtomicU64,
    kick: tokio::sync::Notify,
    /// When the hub started: its hosts are dialling again for a while after.
    started: Instant,
    /// Woken as a host becomes ready, or says it hosts none: what
    /// [`McpHub::wait_host_simple`] waits on.
    host_up: tokio::sync::Notify,
    /// [`HOST_RECONNECT_WAIT`] and [`HOST_TRANSIENT_WINDOW`], in
    /// milliseconds (others in tests).
    host_reconnect_wait_ms: AtomicU64,
    host_transient_window_ms: AtomicU64,
    /// Access changed: every given server is held to the record again.
    recheck: std::sync::atomic::AtomicBool,
    running: OnceLock<()>,
    me: OnceLock<Weak<McpHub>>,
    /// One working-out of catalogs at a time, so none arrives behind an
    /// older one.
    pushing: tokio::sync::Mutex<()>,
    /// Callers' messages being checked now ([`CHECKING_MOST`]).
    checking: Arc<tokio::sync::Semaphore>,
    /// The provider whose sandbox a cloud sandbox's link is
    /// ([`McpHub::set_link_provider`]).
    link_provider: OnceLock<LinkProvider>,
    /// The owner's plugins, whose approved ones are bridged with the
    /// built-ins ([`McpHub::set_custom_plugins`]).
    plugins: OnceLock<Arc<CustomPlugins>>,
    /// The way in ([`McpHub::set_way`]).
    way: OnceLock<Weak<crate::way_in::WayIn>>,
    /// How hosted servers are reached ([`McpHub::set_remote_transport`]):
    /// public HTTPS alone, made as first needed.
    transport: OnceLock<SharedTransport>,
    /// A View's MCP adapter call's whole time and, within it, the time its
    /// session may take to open and list before the call
    /// ([`McpHub::view_adapter_call`]): [`VIEW_CALL_BUDGET`] by default.
    view_budget: Mutex<(Duration, Duration)>,
    /// One renewal of a hosted server's sign-in at a time, per sign-in.
    refreshing: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// One listing of a session's tools by the hub at a time, per session.
    hydrating: Mutex<HashMap<SessionKey, Arc<tokio::sync::Mutex<()>>>>,
    /// What each thread may use where it runs, worked out a moment ago
    /// ([`ADMIT_MEMO_FOR`]): every message of a turn is checked against the
    /// record, never against this for longer, and a change of access
    /// ([`McpHub::refresh_soon`]) forgets it all.
    admit_memo: Mutex<AdmitMemo>,
    /// Moved on by every [`McpHub::refresh_soon`].
    generation: AtomicU64,
    /// How long a call is given, in milliseconds: its listing by the hub
    /// included ([`MCP_PROXY_CALL_TIMEOUT_MS`]; shorter in tests).
    call_budget_ms: AtomicU64,
    /// How long each attempt at a hosted server's list is waited on, in
    /// milliseconds ([`REMOTE_LIST_ATTEMPT_TIMEOUT`]; shorter in tests).
    remote_list_attempt_ms: AtomicU64,
    /// The last attempt numbered of a list the hub sends a hosted server
    /// itself ([`McpHub::hydrate_page`]): each attempt's JSON-RPC id is its
    /// own, never one another (a hedge, a retry, a later listing) used.
    hub_list_attempts: AtomicU64,
    /// How long a session's message waits on its `notifications/initialized`,
    /// in milliseconds ([`REMOTE_INITIALIZED_WAIT`]; shorter in tests).
    remote_initialized_wait_ms: AtomicU64,
    /// Each hosted server's elicitation waiting on the owner's ask, by the
    /// ask's id: told as the record says it was answered or withdrawn
    /// ([`McpHub::elicit`]).
    elicits: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
    /// The id of each hosted server's elicitation the hub is answering, by
    /// the session it came in: a harness's answer to one is refused
    /// ([`answers_an_elicitation`]).
    answering: Mutex<std::collections::HashSet<(SessionKey, String)>>,
    /// Each host's server's last relayed `initialize`s.
    init_health: Mutex<HashMap<(NodeId, McpServerId), InitTrack>>,
    init_limits: Mutex<InitLatencyLimits>,
    /// Run Cloud's active simulators, their owners and heartbeats
    /// ([`run_cloud_guard`]).
    run_cloud: Mutex<run_cloud_guard::Ledger>,
    /// Run Cloud's upload limits, as the hub's environment sets them.
    run_cloud_config: run_cloud_guard::GuardConfig,
    /// The metered sessions the hub supervises (NI-P4): told of each Run
    /// Cloud call answered ([`McpHub::set_sessions`]).
    sessions: OnceLock<Weak<crate::integrations::sessions::Sessions>>,
    /// pill-router's Sound server ([`crate::sound_mcp`]).
    sound: SoundBridge,
    /// DocuSign envelopes sent under a pre-flight approval (NI-W6),
    /// followed by the hub once sent.
    envelopes: OnceLock<Weak<crate::integrations::docusign_envelopes::DocusignEnvelopes>>,
}

/// What each thread may use where it runs, by thread and runtime: when it
/// was worked out, under which generation, and what it was.
type AdmitMemo = HashMap<(ThreadId, String), (Instant, u64, Bridged)>;

/// How long what a thread may use is kept between its messages.
const ADMIT_MEMO_FOR: Duration = Duration::from_secs(2);
/// The most threads' worked-out uses kept at once.
const ADMIT_MEMO_MOST: usize = 1024;

/// The sandbox provider a cloud sandbox's link belongs to, by its link, as
/// the hub's sandbox bindings keep it (they outlive a restart).
pub type LinkProvider = Box<dyn Fn(&NodeId) -> Option<pill_proto::SandboxProviderId> + Send + Sync>;

/// A refusal of a call: its JSON-RPC code and its words.
type Refusal = (i64, &'static str);

/// What a renewal says of a hosted server's sign-in when none is kept for
/// it: read back by the health check (`integrations::health`), which keeps
/// the member's own test's reason over it, so both read the one constant.
pub(crate) const NOT_SIGNED_IN: &str = "it is not signed in";

/// Why [`McpHub::renew`] had no token to use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Renewal {
    /// None kept, kept for another server, refused, or for another
    /// audience: signed out.
    SignedOut(String),
    /// The token endpoint did not answer as one (a 5xx, the network, a
    /// timeout, no JSON): nothing is said of the sign-in.
    Away(String),
}

impl Renewal {
    /// A renewal's failure, by the token endpoint's words
    /// (`remote_mcp::post_token`): signed out only for good: an OAuth
    /// error renewing again will not get past (`signed_in::lasting`:
    /// `invalid_grant`, `invalid_client`, `unauthorized_client`,
    /// `refresh_token_*`; or `invalid_token`), a token for another audience
    /// or server (its words end `: refused`), or a bare 4xx other than a
    /// timeout or a rate limit. Anything else is away: a 5xx or 429 with
    /// its own error (`server_error`, `temporarily_unavailable`,
    /// `slow_down`, `too_many_requests`, `ratelimited`), no JSON, the
    /// network, a timeout.
    fn of_refresh(why: &str) -> Renewal {
        let said = why.to_lowercase();
        let code = said.split("refused the ").nth(1).and_then(|rest| rest.split_once(": ")).map(|(_, code)| code.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<String>());
        let lasting = code.as_deref().is_some_and(|code| crate::signed_in::lasting(code) || code == "invalid_token");
        let elsewhere = said.trim_end().ends_with(": refused") || said.contains("another audience");
        let client_error = said.split("answered ").skip(1).any(|rest| rest.starts_with('4') && !rest.starts_with("408") && !rest.starts_with("429"));
        if lasting || elsewhere || client_error {
            Renewal::SignedOut(why.to_owned())
        } else {
            Renewal::Away(why.to_owned())
        }
    }

    fn health(self) -> RemoteHealth {
        match self {
            Renewal::SignedOut(why) => RemoteHealth::SignedOut(why),
            Renewal::Away(why) => RemoteHealth::Away(why),
        }
    }
}

/// What [`McpHub::probe_remote`] found of a hosted server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RemoteHealth {
    /// It answered, listing this many tools.
    Ok(u64),
    /// Its sign-in is gone, refused or not renewed.
    SignedOut(String),
    /// It did not answer as a server does (a 5xx, a timeout, the network).
    Away(String),
}

/// The requests a message holds (one, or a batch's): none for a
/// notification or a response, whatever its sender says.
pub fn expects_reply(message: &serde_json::Value) -> bool {
    match message {
        serde_json::Value::Array(items) => items.iter().any(|item| mcp_request_id(item).is_some()),
        one => mcp_request_id(one).is_some(),
    }
}

/// A session the hub opened with a hosted server for one call of its own
/// ([`McpHub::session_tool_call`]): its binding let go and the session
/// ended on the server however the call ends, an abort included.
struct OwnSession<'a> {
    hub: &'a McpHub,
    key: SessionKey,
}

impl Drop for OwnSession<'_> {
    fn drop(&mut self) {
        let ended = self.hub.state().remote.remove(&self.key);
        // Ended on the server as any session the hub lets go is, under its
        // sign-in or key ([`McpHub::end_remote`]).
        if let Some(bound) = ended {
            self.hub.end_remote(bound);
        }
    }
}

/// Whether a frame, written whole, fits [`MCP_PROXY_REPLY_MOST`]: its text,
/// if it does.
fn fitting(frame: &HubFrame) -> Option<String> {
    serde_json::to_string(frame).ok().filter(|text| text.len() <= MCP_PROXY_REPLY_MOST)
}

impl McpHub {
    pub fn new(record: Record, keys: Arc<Keys>, outbox: Outbox, transcripts: Transcripts) -> Arc<McpHub> {
        let sound = SoundBridge::new(record.clone(), keys.clone());
        let hub = Arc::new(McpHub {
            record,
            keys,
            outbox,
            transcripts,
            state: Mutex::default(),
            next: AtomicU64::new(0),
            kick: tokio::sync::Notify::new(),
            started: Instant::now(),
            host_up: tokio::sync::Notify::new(),
            host_reconnect_wait_ms: AtomicU64::new(millis(HOST_RECONNECT_WAIT)),
            host_transient_window_ms: AtomicU64::new(millis(HOST_TRANSIENT_WINDOW)),
            recheck: std::sync::atomic::AtomicBool::new(false),
            running: OnceLock::new(),
            me: OnceLock::new(),
            pushing: tokio::sync::Mutex::new(()),
            checking: Arc::new(tokio::sync::Semaphore::new(CHECKING_MOST)),
            link_provider: OnceLock::new(),
            plugins: OnceLock::new(),
            way: OnceLock::new(),
            transport: OnceLock::new(),
            view_budget: Mutex::new(VIEW_CALL_BUDGET),
            refreshing: Mutex::default(),
            hydrating: Mutex::default(),
            admit_memo: Mutex::default(),
            generation: AtomicU64::new(0),
            call_budget_ms: AtomicU64::new(MCP_PROXY_CALL_TIMEOUT_MS),
            remote_list_attempt_ms: AtomicU64::new(millis(REMOTE_LIST_ATTEMPT_TIMEOUT)),
            hub_list_attempts: AtomicU64::new(0),
            remote_initialized_wait_ms: AtomicU64::new(millis(REMOTE_INITIALIZED_WAIT)),
            elicits: Arc::default(),
            answering: Mutex::default(),
            init_health: Mutex::default(),
            init_limits: Mutex::default(),
            run_cloud: Mutex::default(),
            run_cloud_config: run_cloud_guard::GuardConfig::from_env(),
            sessions: OnceLock::new(),
            sound,
            envelopes: OnceLock::new(),
        });
        let _ = hub.me.set(Arc::downgrade(&hub));
        let elicits = hub.elicits.clone();
        let me = Arc::downgrade(&hub);
        hub.record.subscribe(move |events| {
            // pill-router connected, changed or disconnected, or its Sound
            // server come, gone or moved, whoever wrote it (the member, his
            // yes to an ask, the hub's own look): what threads were given of
            // it is worked out again.
            if events.iter().any(|event| moves_sound(event.kind, &event.detail)) {
                if let Some(hub) = me.upgrade() {
                    hub.refresh_soon();
                }
            }
            for event in events {
                if matches!(event.kind, pill_proto::EventKind::AskAnswered | pill_proto::EventKind::AskWithdrawn) && event.row.kind == pill_proto::RowKind::Ask {
                    if let Some(told) = elicits.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&event.row.id) {
                        let _ = told.send(());
                    }
                }
            }
        });
        hub
    }

    /// A mail or calendar server's `tools/call` held to an approved draft
    /// ([`outward_email_cal::mcp_gate`]): what to send in its place, if
    /// anything. A send's yes is checked and not spent
    /// ([`McpHub::claim_outward`]).
    async fn outward_gate(&self, thread: &ThreadId, integration: &str, token_key: &str, tools: Option<&[Value]>, message: &Value) -> Result<outward_email_cal::McpGate, String> {
        if !outward_email_cal::gated(integration) {
            return Ok(outward_email_cal::McpGate::Open);
        }
        let way = self.way.get().and_then(Weak::upgrade);
        // A hub that does not offer drafts holds no call for one.
        if way.as_ref().is_some_and(|way| !way.offers_feature(outward_email_cal::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE)) {
            return Ok(outward_email_cal::McpGate::Open);
        }
        // The tool as the server lists it: what its arguments are.
        let name = message.pointer("/params/name").and_then(Value::as_str);
        let schema = tools.into_iter().flatten().find(|tool| tool.get("name").and_then(Value::as_str) == name).and_then(|tool| tool.get("inputSchema")).unwrap_or(&Value::Null);
        outward_email_cal::mcp_gate(way.as_deref(), thread, integration, token_key, schema, message).await
    }

    /// An approved draft's yes, spent once, right before its send leaves,
    /// with what settles it after.
    async fn claim_outward(&self, approved: ApprovedOutwardDraft) -> Result<outward_email_cal::Settling, String> {
        let way = self.way.get().and_then(Weak::upgrade).ok_or("the hub is still starting: retry")?;
        outward_email_cal::claim(&way, &approved).await?;
        Ok(outward_email_cal::Settling::new(&way, approved))
    }

    /// The metered sessions the hub supervises: each Run Cloud call
    /// answered is told to them. The first one set stays.
    pub fn set_sessions(&self, sessions: &Arc<crate::integrations::sessions::Sessions>) {
        let _ = self.sessions.set(Arc::downgrade(sessions));
    }

    /// Where the hub keeps files: what pill-router's Sound server makes is
    /// kept there ([`SoundBridge::set_stores`]). The first one set stays.
    pub fn set_stores(&self, stores: crate::attachments::Stores) {
        self.sound.set_stores(stores);
    }

    /// The DocuSign envelopes the hub follows (NI-W6): an envelope a held
    /// call sent is told to them. The first one set stays.
    pub fn set_envelopes(&self, envelopes: &Arc<crate::integrations::docusign_envelopes::DocusignEnvelopes>) {
        let _ = self.envelopes.set(Arc::downgrade(envelopes));
    }

    /// How a cloud sandbox's link is known as its provider's sandbox, for
    /// a turn's runtime worked out again after a restart
    /// ([`caller_runtime`]). The first one set stays; with none, a
    /// sandbox's link is known only by its node row.
    pub fn set_link_provider(&self, provider: LinkProvider) {
        let _ = self.link_provider.set(provider);
    }

    /// The way in, for a sign-in the hub renews and hands to a `stdio_mcp`
    /// server's machine ([`McpHub::sign_in_ready`]), and for what an email
    /// or invite sent through a hosted server is held to an approved draft
    /// with (NI-W5, [`outward_email_cal::mcp_gate`]). The first set stays;
    /// with none, such a server's session is not opened, and such a send is
    /// refused.
    pub fn set_way(&self, way: Weak<crate::way_in::WayIn>) {
        let _ = self.way.set(way);
    }

    /// The owner's plugins: their approved ones are bridged as the
    /// built-ins are (an Integration's MCP server). The first set stays;
    /// with none, the built-ins alone.
    pub fn set_custom_plugins(&self, plugins: Arc<CustomPlugins>) {
        let _ = self.plugins.set(plugins);
    }

    /// A View's MCP adapter call's whole time and the part of it before its
    /// call (tests: [`VIEW_CALL_BUDGET`] by default). Rust's alone.
    #[doc(hidden)]
    pub fn set_view_budget(&self, total: Duration, before_call: Duration) {
        *self.view_budget.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (total, before_call.min(total));
    }

    /// A View's MCP adapter call's deadlines from now: its whole call's,
    /// and the one its session must be open and listed by.
    fn view_deadlines(&self) -> (tokio::time::Instant, tokio::time::Instant) {
        let (total, before_call) = *self.view_budget.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = tokio::time::Instant::now();
        (now + total, now + before_call.min(total))
    }

    /// How hosted (`remote_mcp`) servers are reached: the first set stays
    /// (tests); with none, the hub's own public HTTPS client.
    pub fn set_remote_transport(&self, transport: Arc<dyn crate::remote_mcp::DynTransport>) {
        let _ = self.transport.set(SharedTransport(transport));
    }

    /// A hosted server's health, as the hub's integration health check
    /// reads it (`crate::integrations::health::remote_check`): its sign-in
    /// renewed silently where due ([`McpHub::fresh_tokens`], never a
    /// browser), then `initialize` and every page of `tools/list` over the
    /// hub's public HTTPS client, no redirect, within `within`. Reads only:
    /// no tool is called, but for an API key's one read-only check call
    /// (`auth.test_mcp_tool`), held to its Read-only allowlist.
    pub(crate) async fn probe_remote(&self, plan: &RemotePlan, within: Duration) -> RemoteHealth {
        let Some(transport) = self.transport() else { return RemoteHealth::Away("the hub has no HTTPS client for hosted servers".into()) };
        let deadline = tokio::time::Instant::now() + within;
        let late = || RemoteHealth::Away(format!("it did not answer within {}s (timeout)", within.as_secs()));
        // An API key goes in its own header and is proved by its read-only
        // check call, as the member's test proves it (`crate::remote_mcp_key`):
        // a server may list its tools to anyone, so a listing proves nothing.
        let check = plan.auth.api_key.as_ref().and_then(|key| key.test_tool.clone().map(|tool| (tool, ToolPolicy::for_api_key(CapabilityTier::ReadOnly, key.read_only_tools.as_deref()))));
        // Refused only where the server refused the token or key outright
        // (`401`), as the member's test reads it ([`crate::remote_mcp_key::judge`]):
        // a `403` or a check failing in its own words (a JSON-RPC error,
        // `isError`, no answer, its session gone) says nothing sure of it,
        // and is away (a passing failure, `unreachable` only on the second
        // in a row), never signed out.
        let refused = crate::remote_mcp_key::judge;
        let tools = |bearer: Option<String>| {
            let transport = transport.clone();
            let (url, headers) = (plan.url.clone(), plan.headers.clone());
            let auth = plan.auth.clone();
            let check = check.clone();
            async move {
                let probe = crate::remote_mcp_oauth::probe_session(&transport, &url, auth.credential(bearer.as_deref()), &headers, check.as_ref().map(|(tool, policy)| (tool, policy)));
                tokio::time::timeout_at(deadline, probe).await.map(|listed| listed.map(|tools| tools.len() as u64))
            }
        };
        // A server that signs in with nothing is called with no token.
        if !plan.auth.signs_in {
            return match tools(None).await {
                Err(_) => late(),
                Ok(Ok(count)) => RemoteHealth::Ok(count),
                Ok(Err(why)) => RemoteHealth::Away(why),
            };
        }
        let tokens = match self.renew_detached(plan, None, deadline).await {
            Ok(tokens) => tokens,
            Err(renewal) => return renewal.health(),
        };
        match tools(Some(tokens.access_token.clone())).await {
            Err(_) => late(),
            Ok(Ok(count)) => RemoteHealth::Ok(count),
            // A token refused before its time: renewed once and tried
            // again before it is said signed out.
            Ok(Err(why)) if refused(&why) => {
                let again = match self.renew_detached(plan, Some(tokens.access_token.clone()), deadline).await {
                    Ok(again) => again,
                    Err(renewal) => return renewal.health(),
                };
                match tools(Some(again.access_token)).await {
                    Err(_) => late(),
                    Ok(Ok(count)) => RemoteHealth::Ok(count),
                    Ok(Err(why)) if refused(&why) => RemoteHealth::SignedOut(format!("{why} (401), renewed or not")),
                    Ok(Err(why)) => RemoteHealth::Away(why),
                }
            }
            Ok(Err(why)) => RemoteHealth::Away(why),
        }
    }

    /// [`McpHub::renew`] for the health check and a View's call, never cut
    /// short: run in a task of its own, waited on until `deadline`. One
    /// still under way then is said away, and goes on to the end, so a refresh token the
    /// server rotated is always kept (`renew`'s `save_if`), never lost to a
    /// check that stopped waiting. With no handle on the hub (tests), it is
    /// waited on whole.
    pub(crate) async fn renew_detached(&self, plan: &RemotePlan, stale: Option<String>, deadline: tokio::time::Instant) -> Result<RemoteMcpTokens, Renewal> {
        let late = || Renewal::Away("its token endpoint did not answer in time (timeout): its renewal goes on".into());
        let Some(me) = self.me.get().and_then(std::sync::Weak::upgrade) else {
            let transport = self.transport().ok_or_else(|| Renewal::Away("the hub has no HTTPS client for hosted servers".into()))?;
            let store = RemoteMcpTokenStore::new(self.keys.clone());
            return self.renew(&store, &transport, plan, stale.as_deref()).await;
        };
        let (told, answer) = tokio::sync::oneshot::channel();
        let plan = plan.clone();
        tokio::spawn(async move {
            let renewed = match me.transport() {
                Some(transport) => {
                    let store = RemoteMcpTokenStore::new(me.keys.clone());
                    me.renew(&store, &transport, &plan, stale.as_deref()).await
                }
                None => Err(Renewal::Away("the hub has no HTTPS client for hosted servers".into())),
            };
            let _ = told.send(renewed);
        });
        match tokio::time::timeout_at(deadline, answer).await {
            Err(_) => Err(late()),
            Ok(Err(_)) => Err(Renewal::Away("its renewal ended unsaid".into())),
            Ok(Ok(renewed)) => renewed,
        }
    }

    /// The hub's HTTPS client for hosted servers: public addresses alone,
    /// no redirect, answers up to [`MCP_PROXY_REPLY_MOST`], waited for as a
    /// proxied call is.
    pub(crate) fn transport(&self) -> Option<SharedTransport> {
        if let Some(transport) = self.transport.get() {
            return Some(transport.clone());
        }
        match crate::remote_mcp::HyperTransport::public(&[]) {
            Ok(made) => {
                let made = made.with_response_most(MCP_PROXY_REPLY_MOST).with_within(Duration::from_millis(MCP_PROXY_CALL_TIMEOUT_MS));
                let _ = self.transport.set(SharedTransport(Arc::new(made)));
                self.transport.get().cloned()
            }
            Err(err) => {
                eprintln!("pill-hub: no HTTPS client for hosted MCP servers: {err}");
                None
            }
        }
    }

    /// An Integration's server's `initialize` answer with its manifest's
    /// `safety_notes` added to `result.instructions`
    /// ([`crate::remote_mcp::attach_initialize_safety_notes`]), as the
    /// catalog agents see now holds it (an approved custom plugin's too).
    /// An integration the catalog does not hold is left as is.
    fn attach_safety_notes(&self, integration: &str, answer: &mut Value) {
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        if let Some(entry) = catalog.get(integration) {
            // Nothing said of drafts where this hub does not offer them.
            let without = self.way.get().and_then(Weak::upgrade).is_some_and(|way| !way.offers_feature(outward_email_cal::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE));
            let entry = if without { outward_email_cal::before_drafts(entry) } else { std::borrow::Cow::Borrowed(entry) };
            crate::remote_mcp::attach_initialize_safety_notes(answer, &entry.manifest.agent_hints.safety_notes);
        }
    }

    /// What Integrations are bridged with now ([`Bridge`]): the catalog
    /// agents see and the hosted servers' kept sign-ins.
    pub fn bridge(&self) -> Bridge {
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        // Not known yet (the hub still starting): held, as if it did.
        let outward_drafts = self.way.get().and_then(Weak::upgrade).is_none_or(|way| way.offers_feature(outward_email_cal::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE));
        Bridge { catalog, tokens: Some(RemoteMcpTokenStore::new(self.keys.clone())), now: now_ms(), outward_drafts }
    }

    /// The servers a turn of `row` sent to `node` may use ([`resolve_with`],
    /// Integrations bridged), as the record says now.
    pub async fn resolve_turn(&self, row: &Thread, runtime: Option<&EffectiveRuntime>, node: &NodeId, in_place: bool) -> Result<Vec<ResolvedMcpServer>, crate::record::RecordError> {
        let (at, on, here, bridge) = (row.clone(), runtime.cloned(), node.clone(), self.bridge());
        let mut given = self.record.read_fast(move |store| resolve_with(store, Some(&bridge), &at, on.as_ref(), &here, in_place)).await?;
        // One this machine would run in place with no network, dropping the
        // address ranges it does not know: called through the hub instead,
        // which says to update it.
        for server in given.iter_mut().filter(|server| server.local) {
            if server.integration.as_deref().is_some_and(|integration| self.cannot_hold(node, integration) == Some(HOST_NEEDS_CIDRS)) {
                server.local = false;
                server.safety_notes.clear();
            }
        }
        Ok(given)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn me(&self) -> Option<Arc<McpHub>> {
        self.me.get().and_then(Weak::upgrade)
    }

    fn id(&self, what: &str) -> String {
        format!("{what}-{}", self.next.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Whether `node` (a node or a sandbox's link) takes the hub's MCP
    /// servers on its present connection.
    pub fn speaks(&self, node: &NodeId) -> bool {
        self.state().speaks.contains_key(node)
    }

    /// Whether `node` hosts the hub's servers now: connected, speaking
    /// them, no sandbox's link, and sent its catalog on the connection it
    /// has (never on the word of one that connection replaced).
    pub fn hosts_now(&self, node: &NodeId) -> bool {
        self.hosts_on(node).is_some()
    }

    /// What `node` said on the connection it hosts the hub's servers on now
    /// ([`McpHub::hosts_now`]).
    fn hosts_on(&self, node: &NodeId) -> Option<LinkSpeaks> {
        self.hosts_in(&self.state(), node)
    }

    /// [`McpHub::hosts_on`], under the hub's lock already held. The outbox's
    /// own is only ever taken inside it, never the other way round.
    fn hosts_in(&self, state: &State, node: &NodeId) -> Option<LinkSpeaks> {
        let speaks = state.speaks.get(node).copied().filter(|speaks| !speaks.sandbox && speaks.ready)?;
        (self.outbox.connection(node) == Some(speaks.conn)).then_some(speaks)
    }

    /// Sends a host a message for one of its servers (`integration`'s, or
    /// one added by hand), on the connection its catalog went on alone: never
    /// ahead of it on one that took its place, nor where that one said it
    /// cannot hold the server. `false`: not sent ([`McpHub::why_unsent`]).
    fn send_to_host(&self, host: &NodeId, integration: Option<&str>, text: String) -> bool {
        let Some(on) = self.hosts_on(host) else { return false };
        if integration.is_some_and(|integration| self.refused_by(on, integration).is_some()) {
            return false;
        }
        self.outbox.send_text_on(host, on.conn, text)
    }

    /// Why a message for `integration`'s server was not sent to `host`.
    fn why_unsent(&self, host: &NodeId, integration: Option<&str>) -> Refusal {
        match integration.and_then(|integration| self.cannot_hold(host, integration)) {
            Some(why) => (MCP_ACCESS_DENIED, why),
            None => (MCP_HOST_OFFLINE, HOST_AWAY),
        }
    }

    fn host_reconnect_wait(&self) -> Duration {
        Duration::from_millis(self.host_reconnect_wait_ms.load(Ordering::Relaxed))
    }

    fn host_transient_window(&self) -> Duration {
        Duration::from_millis(self.host_transient_window_ms.load(Ordering::Relaxed))
    }

    /// Tests only: how long a message waits for its host
    /// ([`HOST_RECONNECT_WAIT`]).
    #[cfg(test)]
    pub(crate) fn set_host_reconnect_wait(&self, wait: Duration) {
        self.host_reconnect_wait_ms.store(millis(wait), Ordering::Relaxed);
    }

    /// Tests only: how long a host is taken to be on its way back
    /// ([`HOST_TRANSIENT_WINDOW`]).
    #[cfg(test)]
    pub(crate) fn set_host_transient_window(&self, window: Duration) {
        self.host_transient_window_ms.store(millis(window), Ordering::Relaxed);
    }

    /// `node` connected on `conn` without [`HUB_MCP_PROXY_FEATURE`] (a Pill
    /// from before it): whatever waits for it hears at once that it hosts
    /// none. Nothing once a newer connection took its place.
    pub fn note_unspeaking(&self, node: &NodeId, conn: u64) {
        {
            let mut state = self.state();
            if self.outbox.connection(node) != Some(conn) {
                return;
            }
            state.unspeaking.insert(node.clone(), conn);
        }
        self.host_up.notify_waiters();
    }

    /// Tests only: whether `node` is known to host none on the connection it
    /// has ([`McpHub::note_unspeaking`]).
    #[cfg(test)]
    pub(crate) fn unspeaking(&self, node: &NodeId) -> bool {
        let noted = self.state().unspeaking.get(node).copied();
        noted.is_some() && noted == self.outbox.connection(node)
    }

    /// How `host` stands for a message to it now.
    fn host_stands(&self, state: &mut State, host: &NodeId) -> HostStands {
        let conn = self.outbox.connection(host);
        let speaks = state.speaks.get(host).copied();
        if speaks.is_some_and(|speaks| speaks.sandbox) {
            return HostStands::Away;
        }
        if let Some(conn) = conn {
            return if speaks.is_some_and(|speaks| speaks.ready && speaks.conn == conn) {
                HostStands::Ready
            } else if state.unspeaking.get(host) == Some(&conn) {
                HostStands::Away
            } else {
                HostStands::Coming
            };
        }
        // Its line gone, its end not said here yet ([`McpHub::link_down`]):
        // it dropped just now.
        if speaks.is_some() {
            state.last_down.entry(host.clone()).or_insert_with(Instant::now);
        }
        let window = self.host_transient_window();
        if self.started.elapsed() < window || state.last_down.get(host).is_some_and(|at| at.elapsed() < window) {
            HostStands::Coming
        } else {
            HostStands::Away
        }
    }

    /// Waits, at most `within`, for `host` to be ready: `true` at once when
    /// it is; `false` at once when it is offline or hosts none, as soon as it
    /// says so, or when it was not in time.
    async fn wait_host_simple(&self, host: &NodeId, within: Duration) -> bool {
        let came = async {
            loop {
                let notified = self.host_up.notified();
                tokio::pin!(notified);
                // Enabled before the look, so a host up between the two is
                // not missed.
                notified.as_mut().enable();
                let stands = self.host_stands(&mut self.state(), host);
                match stands {
                    HostStands::Ready => return true,
                    HostStands::Away => return false,
                    HostStands::Coming => notified.await,
                }
            }
        };
        tokio::time::timeout(within, came).await.unwrap_or(false)
    }

    /// [`McpHub::wait_host_simple`] for `req` from `caller`, until `until`:
    /// held to its thread's calls under way and its host's (its place
    /// counted while it waits), and ended at once by a cancel of it, a close
    /// of its session or its caller's link going. Never called holding a
    /// place among the messages being checked. What it was admitted by is
    /// old once this returns: checked again ([`McpHub::readmit`]).
    async fn wait_host(&self, caller: &NodeId, req: &McpProxyReq, host: &NodeId, until: Instant) -> Result<HostWait, Refusal> {
        let slot = self.id("mcp-host-wait");
        let (stop, stopped) = oneshot::channel::<()>();
        {
            let mut state = self.state();
            match self.host_stands(&mut state, host) {
                HostStands::Ready => return Ok(HostWait::Ready),
                HostStands::Away => return Ok(HostWait::Away),
                HostStands::Coming => {}
            }
            // Its caller went before this was noted: nothing would stop it.
            if !self.outbox.connected(caller) {
                return Ok(HostWait::Stopped);
            }
            if state.under_way(&req.thread) >= MCP_PROXY_PER_THREAD_MOST {
                return Err((MCP_BUSY, THREAD_BUSY));
            }
            let for_host = state.pending.values().filter(|p| &p.host == host).count() + state.waiting_host.values().filter(|waiting| &waiting.host == host).count();
            if for_host >= MCP_PROXY_PER_HOST_MOST {
                return Err((MCP_BUSY, BUSY));
            }
            state.waiting_host.insert(
                slot.clone(),
                WaitingHost { host: host.clone(), caller: caller.clone(), caller_call: req.call_id.clone(), thread: req.thread.clone(), server: req.server.clone(), session_id: req.session_id.clone(), _stop: stop },
            );
        }
        let ready = tokio::select! {
            ready = self.wait_host_simple(host, until.saturating_duration_since(Instant::now())) => ready,
            _ = stopped => false,
        };
        // Still its own: not stopped meanwhile.
        let held = self.state().waiting_host.remove(&slot).is_some();
        Ok(match (held, ready) {
            (false, _) => HostWait::Stopped,
            (true, true) => HostWait::Ready,
            (true, false) => HostWait::Away,
        })
    }

    /// Why `host` cannot hold `integration`'s `stdio_mcp` server, if it
    /// cannot ([`McpHub::refused_by`]), as the connection it has now says:
    /// nothing is said of one away, or back and not welcomed yet.
    fn cannot_hold(&self, host: &NodeId, integration: &str) -> Option<&'static str> {
        let speaks = self.state().speaks.get(host).copied()?;
        if self.outbox.connection(host) != Some(speaks.conn) {
            return None;
        }
        self.refused_by(speaks, integration)
    }

    /// Why a host that said `speaks` is never sent a call of
    /// `integration`'s `stdio_mcp` server, if it is not: a Windows machine,
    /// for a server held in its host's own sandbox
    /// ([`McpHub::held_in_sandbox`]); one from before address ranges, for a
    /// held server that names some
    /// ([`crate::integrations::mcp_needs_egress_cidrs`]).
    fn refused_by(&self, speaks: LinkSpeaks, integration: &str) -> Option<&'static str> {
        if speaks.runs_once && self.held_in_sandbox(integration) {
            return Some(HOST_CANNOT_HOLD);
        }
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        (!speaks.egress_cidrs && catalog.get(integration).is_some_and(crate::integrations::mcp_needs_egress_cidrs)).then_some(HOST_NEEDS_CIDRS)
    }

    /// Whether `integration`'s `stdio_mcp` server runs only held in its
    /// host's own sandbox ([`crate::integrations::mcp_confined`]; one not in
    /// the catalog counts as held).
    fn held_in_sandbox(&self, integration: &str) -> bool {
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        catalog.get(integration).is_none_or(crate::integrations::mcp_confined)
    }

    /// A server was added, changed, opened or closed, or removed: every
    /// host's catalog is worked out again soon and sent where it changed,
    /// and every server a turn was given is held to the record again, its
    /// sessions closed where the thread may no longer use it.
    pub fn refresh_soon(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.admit_memo.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        self.recheck.store(true, Ordering::Release);
        self.kick.notify_one();
    }

    /// What `thread` may use at `runtime`, as worked out a moment ago.
    fn memo(&self, thread: &ThreadId, runtime: &EffectiveRuntime) -> Option<Bridged> {
        let key = (thread.clone(), runtime_key(runtime));
        let generation = self.generation.load(Ordering::Acquire);
        let memo = self.admit_memo.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        memo.get(&key).filter(|(at, held, _)| *held == generation && at.elapsed() < ADMIT_MEMO_FOR).map(|(_, _, bridged)| bridged.clone())
    }

    /// Keeps what `thread` may use at `runtime`, worked out under
    /// `generation` (none kept when access changed meanwhile), as worked out
    /// now: only ever what was freshly worked out (`fresh`), never what the
    /// memo itself handed out, so its [`ADMIT_MEMO_FOR`] runs from when the
    /// record was read and never slides under steady traffic.
    fn remember(&self, thread: &ThreadId, runtime: &EffectiveRuntime, generation: u64, bridged: Bridged, fresh: bool) {
        if !fresh || self.generation.load(Ordering::Acquire) != generation {
            return;
        }
        let mut memo = self.admit_memo.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if memo.len() >= ADMIT_MEMO_MOST {
            memo.retain(|_, (at, _, _)| at.elapsed() < ADMIT_MEMO_FOR);
            if memo.len() >= ADMIT_MEMO_MOST {
                memo.clear();
            }
        }
        memo.insert((thread.clone(), runtime_key(runtime)), (Instant::now(), generation, bridged));
    }

    /// The hub's own task, started with the first link that speaks it.
    fn run(&self) {
        if self.running.set(()).is_err() {
            return;
        }
        let Some(me) = self.me() else { return };
        let weak = Arc::downgrade(&me);
        drop(me);
        tokio::spawn(async move {
            let mut last = Instant::now();
            loop {
                let kicked = {
                    let Some(hub) = weak.upgrade() else { break };
                    tokio::select! {
                        () = hub.kick.notified() => true,
                        () = tokio::time::sleep(TICK) => false,
                    }
                };
                let Some(hub) = weak.upgrade() else { break };
                hub.sweep();
                hub.remind_run_cloud();
                if hub.recheck.swap(false, Ordering::AcqRel) {
                    hub.revoke(None).await;
                }
                if kicked || last.elapsed() >= CATALOG_EVERY {
                    last = Instant::now();
                    hub.push_catalogs(None, false).await;
                }
            }
        });
    }

    /// A node or sandbox's link welcomed on `conn`: one that speaks the hub's MCP
    /// servers is noted, and a node (never a sandbox's link) is sent what it
    /// hosts now, whatever it was sent before. What its threads' turns were
    /// given is held to the record again for it alone: a close it missed
    /// while away (access changed, a server switched off) is sent now, so a
    /// server no longer the thread's is never used on for the rest of its
    /// turn, local or not. Nothing once a newer connection took its place, or
    /// it ended; and one replaced meanwhile sends that newer one nothing it
    /// did not say it takes.
    pub async fn link_up(&self, node: &NodeId, conn: u64, features: &[String], sandbox: bool) {
        if !features.iter().any(|feature| feature == HUB_MCP_PROXY_FEATURE) {
            if self.outbox.connection(node) == Some(conn) {
                self.link_down(node);
                if !sandbox {
                    self.note_unspeaking(node, conn);
                }
            }
            return;
        }
        let owed = {
            let mut state = self.state();
            if self.outbox.connection(node) != Some(conn) || state.speaks.get(node).is_some_and(|had| conn < had.conn) {
                return;
            }
            let held = pill_proto::integrations_exec::CallsHeld::said(|said| features.iter().any(|feature| feature == said));
            let runs_once = held.container;
            // Beside egress confinement alone, as an order is gated
            // ([`crate::files::Files::reaches_integration_cidrs`]).
            let egress_cidrs = held.egress && features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE);
            let secret_env_helper = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE);
            // A host takes no message until its catalog is queued, below.
            state.speaks.insert(node.clone(), LinkSpeaks { sandbox, runs_once, egress_cidrs, secret_env_helper, conn, ready: sandbox });
            state.unspeaking.remove(node);
            state.catalogs.remove(node);
            state.owed.remove(node).unwrap_or_default()
        };
        // What it was owed while away goes first: a server taken from one of
        // its threads then is closed for it now.
        for (thread, server) in owed {
            self.send_on_or_owe(node, Some(conn), &thread, &server);
        }
        self.run();
        if !sandbox {
            self.push_catalogs_on(Some(node), Some(conn), true).await;
            // Ready even where the record could not be read: its catalog is
            // worked out again soon ([`CATALOG_EVERY`]), and it may hold the
            // one it had.
            {
                let mut state = self.state();
                if let Some(speaks) = state.speaks.get_mut(node).filter(|speaks| speaks.conn == conn) {
                    speaks.ready = true;
                    state.last_down.remove(node);
                }
            }
            self.host_up.notify_waiters();
        }
        self.revoke(Some((node, conn))).await;
    }

    /// A node or link went away: calls it made are cancelled on their
    /// hosts and its sessions there closed; calls it was asked as a host
    /// fail. What its turns were given is kept: a turn runs on across a
    /// brief drop, and every call is checked again anyway. So is how its
    /// servers say hello, their cooldown with it: a link that flaps is no
    /// reason to say a slow server again at once ([`INIT_HEALTH_TTL`]).
    pub fn link_down(&self, node: &NodeId) {
        let mut to_caller = Vec::new();
        let mut to_host: Vec<(NodeId, HubFrame)> = Vec::new();
        let to_end: Vec<RemoteBound>;
        {
            let mut state = self.state();
            if state.speaks.remove(node).is_some_and(|speaks| !speaks.sandbox) {
                state.note_down(node, self.host_transient_window());
            }
            // Said by the connection it has now, it stands.
            if state.unspeaking.get(node).copied() != self.outbox.connection(node) {
                state.unspeaking.remove(node);
            }
            state.catalogs.remove(node);
            let ids: Vec<String> = state.pending.iter().filter(|(_, p)| &p.caller == node || &p.host == node).map(|(id, _)| id.clone()).collect();
            for id in ids {
                let Some(p) = state.pending.remove(&id) else { continue };
                if &p.host == node {
                    to_caller.push(p);
                } else {
                    to_host.push((p.host.clone(), HubFrame::McpProxyCancel(McpProxyCancel { call_id: id, thread: p.thread.clone(), server: p.server.clone() })));
                }
            }
            let gone: Vec<SessionKey> = state.sessions.iter().filter(|(_, b)| &b.caller == node || &b.host == node).map(|(k, _)| k.clone()).collect();
            for key in gone {
                if let Some(bound) = state.sessions.remove(&key) {
                    if &bound.caller == node && &bound.host != node {
                        let (thread, server, session_id) = key;
                        to_host.push((bound.host, HubFrame::McpProxyClose(McpProxyClose { thread, server, session_id })));
                    }
                }
            }
            state.tests.retain(|_, (host, _, _)| host != node);
            // Its calls of hosted servers are stopped, and its sessions with
            // them ended on each server.
            state.abort_remote(|call| &call.caller == node);
            state.stop_listing(|waiting| &waiting.caller == node);
            state.stop_waiting_host(|waiting| &waiting.caller == node);
            // Lists asked of it as a host fail where they wait.
            state.internal.retain(|_, (host, _)| *host != *node);
            let ended: Vec<SessionKey> = state.remote.iter().filter(|(_, bound)| &bound.caller == node).map(|(key, _)| key.clone()).collect();
            to_end = ended.into_iter().filter_map(|key| state.remote.remove(&key)).collect();
        }
        for p in to_caller {
            self.refuse(&p.caller, &p.caller_call, p.session_id.clone(), p.request.as_ref(), MCP_HOST_OFFLINE, HOST_LEFT);
        }
        for (host, frame) in to_host {
            self.outbox.send(&host, &frame);
        }
        for bound in to_end {
            self.end_remote(bound);
        }
    }

    /// Notes what a turn of `thread` sent to `node` was given, and the turn
    /// it was dispatched for, in place of what its last turn there was.
    pub fn give(&self, node: &NodeId, thread: &ThreadId, turn: Option<&TurnId>, runtime: Option<&EffectiveRuntime>, servers: &[ResolvedMcpServer]) {
        let mut state = self.state();
        let key = (node.clone(), thread.clone());
        let Some(runtime) = runtime.filter(|_| !servers.is_empty()) else {
            if state.given.remove(&key).is_some() {
                state.order.retain(|held| held != &key);
            }
            return;
        };
        let given = Given { runtime: runtime.clone(), servers: servers.iter().map(|server| server.id.clone()).collect(), turn: turn.cloned() };
        state.note_given(key, given);
    }

    /// What the last turn of `thread` sent to `node` was given.
    pub fn given(&self, node: &NodeId, thread: &ThreadId) -> Option<Given> {
        self.state().given.get(&(node.clone(), thread.clone())).cloned()
    }

    /// A refusal of a call, to its caller under its own id: a JSON-RPC
    /// error answering the request (nothing for a notification).
    fn refuse(&self, caller: &NodeId, caller_call: &str, session_id: Option<String>, request: Option<&serde_json::Value>, code: i64, why: &str) {
        let reply = McpProxyReply { call_id: caller_call.to_owned(), session_id, message: Some(mcp_rpc_error(request, code, why)), error: Some(why.to_owned()) };
        self.outbox.send(caller, &HubFrame::McpProxyReply(reply));
    }

    /// A message of a thread's harness for a server hosted elsewhere, from
    /// `caller`: checked, and passed on to its host, or answered at once
    /// with why not. Never waits on the reader; at most [`CHECKING_MOST`]
    /// are checked at once.
    pub fn take_req(&self, caller: &NodeId, mut req: McpProxyReq) {
        // Whether it waits for an answer is the message's to say, never
        // its sender's.
        req.expects_reply = expects_reply(&req.message);
        let request = mcp_request_id(&req.message).cloned();
        let Ok(permit) = self.checking.clone().try_acquire_owned() else {
            if req.expects_reply {
                self.refuse(caller, &req.call_id, req.session_id.clone(), request.as_ref(), MCP_BUSY, BUSY);
            }
            return;
        };
        let Some(hub) = self.me() else { return };
        let initialized = self.initialized_barrier(caller, &req);
        let caller = caller.clone();
        tokio::spawn(async move {
            let (caller_call, session_id, expects) = (req.call_id.clone(), req.session_id.clone(), req.expects_reply);
            if let Err((code, why)) = hub.forward(&caller, req, permit, initialized).await {
                if expects {
                    hub.refuse(&caller, &caller_call, session_id, request.as_ref(), code, why);
                }
            }
        });
    }

    /// A session's `notifications/initialized` from the caller that holds
    /// the session, as it arrives: its barrier ([`RemoteBound::initialized`])
    /// set before anything is awaited, so a message that arrives right
    /// after it always waits for it, however their checks interleave. The
    /// sender is the message's own until its task ends (a refusal drops it at
    /// once, letting the session go on).
    fn initialized_barrier(&self, caller: &NodeId, req: &McpProxyReq) -> Option<tokio::sync::watch::Sender<()>> {
        if req.message.get("method").and_then(Value::as_str) != Some("notifications/initialized") {
            return None;
        }
        let key: SessionKey = (req.thread.clone(), req.server.clone(), req.session_id.clone());
        let mut state = self.state();
        let bound = state.remote.get_mut(&key).filter(|bound| bound.caller == *caller)?;
        let (done, waited_on) = tokio::sync::watch::channel(());
        bound.initialized = Some(waited_on);
        Some(done)
    }

    /// `mark` as `thread`'s transcript stands now, for a message about to
    /// be passed on: refused where its turn ended while it was checked.
    fn still(&self, mark: TurnMark, caller: &NodeId, thread: &ThreadId) -> Result<TurnMark, Refusal> {
        mark.now(self.transcripts.view(thread).as_ref(), caller).ok_or((MCP_ACCESS_DENIED, TURN_ENDED))
    }

    /// `permit`: its place among the messages being checked
    /// ([`CHECKING_MOST`]), let go before any wait on its session's listing.
    /// `initialized`: a `notifications/initialized`'s barrier, set as it
    /// arrived ([`McpHub::initialized_barrier`]); dropped on any refusal.
    async fn forward(&self, caller: &NodeId, mut req: McpProxyReq, permit: tokio::sync::OwnedSemaphorePermit, initialized: Option<tokio::sync::watch::Sender<()>>) -> Result<(), Refusal> {
        let mut permit = Some(permit);
        let view = self.transcripts.view(&req.thread);
        let taken = TurnMark::of(view.as_ref(), caller);
        let open = matches!(taken, TurnMark::Open(_));
        let given = self.given(caller, &req.thread);
        let runner = view.and_then(|view| view.runner());
        // Another place holds the thread: never this caller's.
        if !open && runner.as_ref().is_some_and(|runner| runner != caller) {
            return Err((MCP_ACCESS_DENIED, NOT_HERE));
        }
        // Between turns, as at the node, a session's opening, a ping and its
        // lists go on (a warm session's harness refreshing its tools); a
        // call does not. Only for a caller that ran the thread's last turn.
        let any_time = !needs_a_turn(&req.message);
        let between = !open && any_time && (given.is_some() || runner.as_ref() == Some(caller));
        if !open && !between && given.as_ref().is_none_or(|given| given.turn.is_none()) {
            return Err((MCP_ACCESS_DENIED, TURN_ENDED));
        }
        let sandbox_link = self.state().speaks.get(caller).is_some_and(|speaks| speaks.sandbox);
        // Read only when what its turn was given must be worked out again
        // (a restart): never on every call.
        let link_provider = if sandbox_link && given.is_none() { self.link_provider.get().and_then(|of| of(caller)) } else { None };
        let (thread, server) = (req.thread.clone(), req.server.clone());
        let at = Calling { caller: caller.clone(), sandbox_link, link_provider, open, between };
        let checked_as = at.clone();
        let bridge = self.bridge();
        // What the thread may use there, worked out a moment ago for the
        // turn it was given: the record is read for the rest all the same.
        let generation = self.generation.load(Ordering::Acquire);
        let memo_at = given.as_ref().map(|given| given.runtime.clone());
        let known = memo_at.as_ref().and_then(|runtime| self.memo(&req.thread, runtime));
        let fresh = known.is_none();
        let (checked, computed) = self
            .record
            .read(move |store| admit(store, Some(&bridge), known, &thread, &server, &at, given.as_ref()))
            .await
            .map_err(|err| {
                eprintln!("pill-hub: a proxied MCP call could not be checked: {err}");
                (MCP_HOST_OFFLINE, NOT_READY)
            })?;
        if let (Some(runtime), Some(bridged)) = (memo_at, computed) {
            self.remember(&req.thread, &runtime, generation, bridged, fresh);
        }
        let (mut admit, regiven) = match checked {
            Admitted::Yes { admit, regiven } => (*admit, regiven),
            Admitted::NotGiven => return Err((MCP_ACCESS_DENIED, NOT_GIVEN)),
            Admitted::TurnOver => return Err((MCP_ACCESS_DENIED, TURN_ENDED)),
        };
        // A call to an integration that bounds what Pill keeps of its
        // data taints its thread: what the thread writes to the record
        // from now on is tagged with it, and purged with it. The tool's
        // own name is kept with it: a harness that names its call bare
        // (Antigravity) is redacted by it. So is the server's, as its
        // thread knows it: a call of it is still found once its profile is
        // removed or given another slug.
        // A resource read, a prompt got or a completion asked brings its
        // data as a call does ([`taints_retention`]); only its handshake,
        // ping and tool and prompt lists do not. A tool's name is kept for
        // a tool call alone: a resource's URI or a prompt's name never
        // stands for a tool.
        if let Some((integration, profile)) = admit.source.as_ref().filter(|_| taints_retention(&req.message)) {
            let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
            if catalog.get(integration).is_some_and(|entry| entry.manifest.retention.is_some()) {
                let tool = retention_tool(&req.message);
                self.transcripts.taint_by(&req.thread, integration, profile.as_ref(), tool, admit.name.as_deref(), now_ms());
            }
        }
        // Given anew from the record (the hub restarted, or forgot it).
        if let Some(regiven) = regiven {
            self.state().note_given((caller.clone(), req.thread.clone()), regiven);
        }
        // An Integration's server takes one message at a time: a batch could
        // carry a call past its tool policy.
        if admit.bridged && req.message.is_array() {
            return Err((MCP_INVALID_REQUEST, NO_BATCH));
        }
        let host = match admit.reach {
            // Signed out since its turn was given it: its host may still
            // hold what it was started with, so nothing more is passed on.
            Reach::Host(_) if !admit.signed_in => return Err((MCP_ACCESS_DENIED, SIGNED_OUT)),
            Reach::Host(ref host) => host.clone(),
            Reach::Remote(plan) => {
                let mark = self.still(taken, caller, &req.thread)?;
                return self.forward_remote(caller, req, plan, mark, initialized);
            }
            Reach::Sound(plan) => {
                let mark = self.still(taken, caller, &req.thread)?;
                return self.forward_sound(caller, req, plan, mark);
            }
        };
        // Its host on its way back is waited for up to `wait_until` in all; a
        // message that never left the hub for want of its host is relayed
        // once more, every check made again.
        let wait_until = Instant::now() + self.host_reconnect_wait();
        let mut again = false;
        loop {
            // One known not to hold the server is not waited for: refused as
            // it is relayed.
            let cannot_hold = admit.source.as_ref().is_some_and(|(integration, _)| self.cannot_hold(&host, integration).is_some());
            if !cannot_hold && (again || !self.hosts_now(&host)) {
                // Waited for without holding its place among the messages
                // being checked.
                drop(permit.take());
                match self.wait_host(caller, &req, &host, wait_until).await? {
                    HostWait::Ready => {}
                    HostWait::Away => return Err((MCP_HOST_OFFLINE, HOST_AWAY)),
                    HostWait::Stopped => return Ok(()),
                }
                self.still(taken, caller, &req.thread)?;
                admit = self.readmit(caller, &req, &checked_as, &host).await?;
            }
            let to = RelayTo { caller, host: &host, checked_as: &checked_as, taken, retry_until: (!again).then_some(wait_until) };
            match self.relay(to, req, admit, &mut permit).await? {
                Relayed::Done => return Ok(()),
                Relayed::Unsent(back) => (req, admit) = *back,
            }
            again = true;
        }
    }

    /// A message admitted, held to its host ([`RelayTo`]) and handed to it:
    /// its sign-in readied, its tool checked, every bound held. Handed back
    /// under its caller's own id where it never left the hub and may be
    /// relayed once more.
    async fn relay(&self, to: RelayTo<'_>, mut req: McpProxyReq, mut admit: Admit, permit: &mut Option<tokio::sync::OwnedSemaphorePermit>) -> Result<Relayed, Refusal> {
        let RelayTo { caller, host, checked_as, taken, .. } = to;
        // Before its sign-in is handed over: a host that cannot hold it is
        // given none.
        if let Some(why) = admit.source.as_ref().and_then(|(integration, _)| self.cannot_hold(host, integration)) {
            return Err((MCP_ACCESS_DENIED, why));
        }
        // Its session opened: a sign-in the hub keeps for it is renewed and
        // on its machine first. Waited for without holding its place among
        // the messages being checked.
        if let Some((integration, profile)) = admit.source.as_ref().filter(|_| opens(&req.message)) {
            drop(permit.take());
            self.sign_in_ready(integration, profile.as_ref(), host).await?;
            // Checked again after the wait: signed out, taken away or moved
            // meanwhile, it is never opened.
            admit = self.readmit(caller, &req, checked_as, host).await?;
        }
        // An Integration's server: a tool call is held to what its session
        // lists at the thread's level before it leaves the hub (the hub lists
        // it itself when it holds no list: after an idle sweep, a restart, or
        // a harness that never listed), at every level; its list and its
        // calls' results are held to it as they come back.
        let shape = admit.policy.clone().and_then(|policy| shaped(&req.message).map(|method| Shape { method, policy, tool_most: admit.tool_most }));
        // A tool call whose answer may say its sign-in ended: its profile.
        let expiry_watch = match (&shape, &admit.source) {
            (Some(Shape { method: Shaped::Call, .. }), Some((integration, Some(profile)))) if self.watches_sign_in(integration) => Some(profile.clone()),
            _ => None,
        };
        let mut hydrated = None;
        // An approved draft this call sends, its yes not spent yet, and the
        // call as its thread made it, for the hub to check again should it
        // never leave.
        let mut approved: Option<ApprovedOutwardDraft> = None;
        let mut called: Option<Value> = None;
        let integration = admit.source.as_ref().map(|(integration, _)| integration.as_str());
        if let Some(Shape { method: Shaped::Call, policy, .. }) = &shape {
            let key = (req.thread.clone(), req.server.clone(), req.session_id.clone());
            let held = self.state().sessions.get(&key).and_then(|bound| bound.tools.clone());
            let tools = match held {
                Some(tools) => tools,
                // Waited for without holding its place among the messages
                // being checked.
                None => match self.list_for_call(caller, &req, host, integration, permit.take()).await {
                    Ok(tools) => {
                        hydrated = Some(tools.clone());
                        tools
                    }
                    // Its host no longer holds the session either: its caller
                    // opens it again (`initialize`) and sends the call once more.
                    Err(Listed::Gone) => return Ok(self.gone_from_host(caller, &req)),
                    // Cancelled, closed or taken away meanwhile: never sent,
                    // its caller told already where it still waits.
                    Err(Listed::Stopped) => return Ok(Relayed::Done),
                    Err(Listed::Refused(refused)) => return Err(refused),
                },
            };
            // A tool named by its alias ([`harness_tool_name`]) is checked
            // and sent under its own name.
            unalias_call(&mut req.message, &tools);
            check_call(&req.message, Some(tools.as_slice()), policy)?;
            // An email or invite sent as the member (NI-W5): held to a draft
            // the member approved, as a hosted server's is
            // ([`McpHub::remote_exchange_named`]).
            if let Some((integration, profile)) = &admit.source {
                let token_key = crate::remote_mcp::token_key(integration, profile.as_ref().map(IntegrationProfileId::as_str));
                match Box::pin(self.outward_gate(&req.thread, integration, &token_key, Some(tools.as_slice()), &req.message)).await {
                    Ok(outward_email_cal::McpGate::Open) => {}
                    Ok(outward_email_cal::McpGate::Stripped(stripped)) => req.message = stripped,
                    Ok(outward_email_cal::McpGate::Outward(gated)) => {
                        // One no answer would settle is never sent.
                        if !req.expects_reply {
                            return Ok(Relayed::Done);
                        }
                        called = Some(std::mem::replace(&mut req.message, gated.message));
                        approved = Some(gated.approved);
                    }
                    Err(why) => return Ok(self.refuse_outward(caller, &req.call_id, &req, &why)),
                }
            }
        }
        // Its session asked after before the yes is spent on it, its server
        // started there for it (a list may be told from what the host keeps,
        // with none running): one gone is opened again by its caller, which
        // sends the same call, its yes still good.
        if approved.is_some() {
            match self.ping_for_call(caller, &req, host, integration, permit.take()).await {
                Ok(()) => {}
                Err(Listed::Gone) => {
                    let key = (req.thread.clone(), req.server.clone(), req.session_id.clone());
                    {
                        let mut state = self.state();
                        if state.sessions.get(&key).is_some_and(|bound| bound.host == *host) {
                            state.sessions.remove(&key);
                        }
                    }
                    return Ok(self.gone_from_host(caller, &req));
                }
                Err(Listed::Stopped) => return Ok(Relayed::Done),
                // Its host went as it was asked: the call as its thread made
                // it waits for it, and is checked again.
                Err(Listed::Refused((_, HOST_AWAY))) if to.retry_until.is_some_and(|until| until > Instant::now()) => {
                    if let Some(called) = called {
                        req.message = called;
                    }
                    return Ok(Relayed::Unsent(Box::new((req, admit))));
                }
                Err(Listed::Refused((_, OUTWARD_NOT_STARTED))) => return Ok(self.refuse_outward(caller, &req.call_id, &req, OUTWARD_NOT_STARTED)),
                Err(Listed::Refused(refused)) => return Err(refused),
            }
        }
        let hub_id = self.id("mcp");
        // Its turn as it stands now, after the record was read: one the
        // transcript says ended meanwhile is never passed on.
        let mark = self.still(taken, caller, &req.thread)?;
        let caller_call = std::mem::replace(&mut req.call_id, hub_id.clone());
        let frame = HubFrame::McpProxyReq(req);
        let text = fitting(&frame);
        let HubFrame::McpProxyReq(req) = frame else { return Err((MCP_HOST_OFFLINE, NOT_READY)) };
        let Some(text) = text else {
            if approved.is_some() {
                return Ok(self.refuse_outward(caller, &caller_call, &req, OUTWARD_TOO_LARGE));
            }
            return Err((MCP_BUSY, TOO_LARGE));
        };
        let mut moved = None;
        let evicted;
        let is_init = opens(&req.message);
        let opening_of = if is_init { integration.map(str::to_owned) } else { None };
        let opened_session;
        {
            let mut state = self.state();
            let key = (req.thread.clone(), req.server.clone(), req.session_id.clone());
            evicted = Self::room_for(&mut state, &key, host, req.expects_reply)?;
            opened_session = is_init && !state.sessions.contains_key(&key);
            if req.expects_reply {
                let deadline = Instant::now() + relay_wait(&req.message);
                state.pending.insert(
                    hub_id.clone(),
                    Pending {
                        caller: caller.clone(),
                        caller_call: caller_call.clone(),
                        thread: req.thread.clone(),
                        server: req.server.clone(),
                        host: host.clone(),
                        session_id: req.session_id.clone(),
                        request: mcp_request_id(&req.message).cloned(),
                        deadline,
                        mark,
                        shape,
                        is_init,
                        integration: opening_of,
                        opened_session,
                        expiry_watch,
                        outward_settle: None,
                        started: Instant::now(),
                    },
                );
            }
            let now = Instant::now();
            state.touches += 1;
            let touch = state.touches;
            let bound = state.sessions.entry(key.clone()).or_insert_with(|| Bound { caller: caller.clone(), host: host.clone(), last: now, touch, window: now, notices: 0, notice_bytes: 0, tools: None });
            bound.caller = caller.clone();
            bound.last = now;
            bound.touch = touch;
            if bound.tools.is_none() {
                bound.tools = hydrated;
            }
            if bound.host != *host {
                // The server moved to another host: the old one lets go.
                moved = Some(std::mem::replace(&mut bound.host, host.clone()));
            }
        }
        if let Some(old) = moved {
            self.outbox.send(&old, &HubFrame::McpProxyClose(McpProxyClose { thread: req.thread.clone(), server: req.server.clone(), session_id: req.session_id.clone() }));
        }
        if let Some((thread, server, session_id)) = evicted {
            self.outbox.send(host, &HubFrame::McpProxyClose(McpProxyClose { thread, server, session_id }));
        }
        let key = (req.thread.clone(), req.server.clone(), req.session_id.clone());
        // The yes, spent last: its frame fits, its place is taken, and its
        // host is there to be sent it.
        if let Some(approved) = approved.filter(|_| self.reaches(host, integration)) {
            let settle = match self.claim_outward(approved).await {
                Ok(settle) => settle,
                Err(why) => {
                    let held = Self::forget_unsent(&mut self.state(), &hub_id, &key, host, opened_session);
                    return Ok(if held.is_some() { self.refuse_outward(caller, &caller_call, &req, &why) } else { Relayed::Done });
                }
            };
            #[cfg(test)]
            self.outbox.paused(OUTWARD_CLAIMED).await;
            let confined = integration.is_some_and(|integration| self.held_in_sandbox(integration));
            // Still under way, put on its host's line and given what settles
            // it, all in one hold of the lock every end of a call takes (a
            // cancel, a sweep, a link's drop, its answer): one ended before
            // is never sent, and one ended after was, and is told so.
            let unsent = {
                let mut state = self.state();
                let on = self.hosts_in(&state, host).filter(|on| !(on.runs_once && confined));
                if !state.pending.contains_key(&hub_id) {
                    Some((settle, false))
                } else if on.is_some_and(|on| self.outbox.send_text_on(host, on.conn, text)) {
                    if let Some(pending) = state.pending.get_mut(&hub_id) {
                        pending.outward_settle = Some(settle);
                    }
                    None
                } else {
                    Self::forget_unsent(&mut state, &hub_id, &key, host, opened_session);
                    Some((settle, true))
                }
            };
            let Some((settle, away)) = unsent else { return Ok(Relayed::Done) };
            // Its yes is spent, so it is not sent again by itself.
            if away {
                not_sent(Some(settle), "its machine went away before it was sent").await;
                return Err(self.why_unsent(host, integration));
            }
            not_sent(Some(settle), "its call was stopped before it was sent").await;
            return Ok(Relayed::Done);
        }
        if called.is_some() {
            // Its host went as it was checked: nothing spent, nothing sent.
            return self.unsent(to, req, admit, &hub_id, caller_call, called, opened_session);
        }
        if self.send_to_host(host, integration, text) {
            return Ok(Relayed::Done);
        }
        self.unsent(to, req, admit, &hub_id, caller_call, None, opened_session)
    }

    /// A message that never left the hub, handed back under its caller's own
    /// id (and as its thread `called` it) to be relayed once more, or refused
    /// where it was already.
    #[allow(clippy::too_many_arguments)]
    fn unsent(&self, to: RelayTo<'_>, mut req: McpProxyReq, admit: Admit, hub_id: &str, caller_call: String, called: Option<Value>, opened_session: bool) -> Result<Relayed, Refusal> {
        let RelayTo { host, retry_until, .. } = to;
        let integration = admit.source.as_ref().map(|(integration, _)| integration.as_str());
        let key = (req.thread.clone(), req.server.clone(), req.session_id.clone());
        let held = Self::forget_unsent(&mut self.state(), hub_id, &key, host, opened_session);
        if req.expects_reply && held.is_none() {
            // Cancelled, or failed to its caller, in between.
            return Ok(Relayed::Done);
        }
        if retry_until.is_none_or(|until| until <= Instant::now()) {
            return Err(self.why_unsent(host, integration));
        }
        req.call_id = caller_call;
        if let Some(called) = called {
            req.message = called;
        }
        Ok(Relayed::Unsent(Box::new((req, admit))))
    }

    /// Whether `host` would be sent a message for `integration`'s server now
    /// ([`McpHub::send_to_host`]).
    fn reaches(&self, host: &NodeId, integration: Option<&str>) -> bool {
        self.hosts_on(host).is_some_and(|on| !(on.runs_once && integration.is_some_and(|integration| self.held_in_sandbox(integration))))
    }

    /// A call whose host no longer holds its session: its caller is told so,
    /// opens it again (`initialize`) and sends the call once more.
    fn gone_from_host(&self, caller: &NodeId, req: &McpProxyReq) -> Relayed {
        if req.expects_reply {
            self.outbox.send(caller, &HubFrame::McpProxyReply(McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: None, error: Some(MCP_SESSION_GONE.to_owned()) }));
        }
        Relayed::Done
    }

    /// An email or invite not sent for `why`, said to its caller as its
    /// server would say a refusal, so its thread reads it.
    fn refuse_outward(&self, caller: &NodeId, call_id: &str, req: &McpProxyReq, why: &str) -> Relayed {
        if req.expects_reply {
            let answer = outward_email_cal::refused_answer(mcp_request_id(&req.message), why);
            self.outbox.send(caller, &HubFrame::McpProxyReply(McpProxyReply { call_id: call_id.to_owned(), session_id: req.session_id.clone(), message: Some(answer), error: None }));
        }
        Relayed::Done
    }

    /// `req`, admitted before a wait for `host` or its sign-in, held to the
    /// record again after it: signed out, taken away, its turn over or its
    /// server moved off `host` meanwhile, it is refused.
    async fn readmit(&self, caller: &NodeId, req: &McpProxyReq, at: &Calling, host: &NodeId) -> Result<Admit, Refusal> {
        let (bridge, given) = (self.bridge(), self.given(caller, &req.thread));
        let (thread, server, at) = (req.thread.clone(), req.server.clone(), at.clone());
        let (checked, _) = self.record.read(move |store| admit(store, Some(&bridge), None, &thread, &server, &at, given.as_ref())).await.map_err(|_| (MCP_HOST_OFFLINE, NOT_READY))?;
        match checked {
            Admitted::Yes { admit: now, .. } if !now.signed_in => Err((MCP_ACCESS_DENIED, SIGNED_OUT)),
            Admitted::Yes { admit: now, .. } if matches!(&now.reach, Reach::Host(at) if at == host) => Ok(*now),
            Admitted::Yes { .. } => Err((MCP_HOST_OFFLINE, NOT_READY)),
            Admitted::NotGiven => Err((MCP_ACCESS_DENIED, NOT_GIVEN)),
            Admitted::TurnOver => Err((MCP_ACCESS_DENIED, TURN_ENDED)),
        }
    }

    /// The sign-in the hub keeps for a `stdio_mcp` server's profile
    /// (`oauth_pkce`, [`crate::integrations::oauth_pkce::signs_in`]),
    /// renewed where due and handed to `host` where it has not been
    /// ([`crate::integrations::oauth_pkce::ensure_fresh`]), before a session
    /// of it is opened there: never opened to fail for want of its
    /// credentials. Nothing for any other server. Its own task, so a wait cut
    /// short never loses a refresh token rotated meanwhile.
    async fn sign_in_ready(&self, integration: &str, profile: Option<&IntegrationProfileId>, host: &NodeId) -> Result<(), Refusal> {
        use crate::integrations::oauth_pkce;
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        let Some(entry) = catalog.get(integration).filter(|entry| entry.manifest.auth.ways().iter().any(|way| way.hub_pkce())).cloned() else { return Ok(()) };
        let Some(wanted) = profile.cloned() else { return Err((MCP_ACCESS_DENIED, SIGNED_OUT)) };
        let row = self.record.read(move |store| store.find::<IntegrationProfileRow>(wanted.as_str())).await.map_err(|_| (MCP_HOST_OFFLINE, NOT_READY))?;
        let Some(row) = row else { return Err((MCP_ACCESS_DENIED, NOT_GIVEN)) };
        if !oauth_pkce::signs_in(&entry, row.provider.as_deref()) {
            return Ok(());
        }
        let Some(way) = self.way.get().and_then(Weak::upgrade) else { return Err((MCP_HOST_OFFLINE, NOT_READY)) };
        let (key, name, host) = (crate::remote_mcp::token_key(integration, Some(row.id.as_str())), entry.name().to_owned(), host.clone());
        let readied = tokio::spawn(async move { oauth_pkce::ensure_fresh(&way, &entry, &row, &host).await });
        match tokio::time::timeout(SIGN_IN_READY_WAIT, readied).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(why))) => {
                eprintln!("pill-hub: {name}'s MCP server was not opened: {why}");
                // Still signed in: its machine or the provider did not answer.
                Err(if program_signed_in(&RemoteMcpTokenStore::new(self.keys.clone()), &key) { (MCP_HOST_OFFLINE, NOT_READY) } else { (MCP_ACCESS_DENIED, SIGNED_OUT) })
            }
            Ok(Err(_)) | Err(_) => Err((MCP_HOST_OFFLINE, NOT_READY)),
        }
    }

    /// A message that never reached its host: its call forgotten, and a
    /// session it opened here (`opened_session`) with it. Nothing to close
    /// there: its host never heard of it. The call, were it still under way
    /// here (never so of a notification): one that was not was cancelled, or
    /// its caller told already.
    fn forget_unsent(state: &mut State, hub_id: &str, key: &SessionKey, host: &NodeId, opened_session: bool) -> Option<Pending> {
        let held = state.pending.remove(hub_id);
        if opened_session && state.sessions.get(key).is_some_and(|bound| &bound.host == host) {
            state.sessions.remove(key);
        }
        held
    }

    /// A session `p` opened that never answered its `initialize` with a
    /// result (cancelled, past its time, its turn ended, an error): taken
    /// out, to be closed on its host. None when `p` opened none, or its
    /// session is no longer the one it opened there.
    fn unopened(state: &mut State, p: &Pending) -> Option<(NodeId, HubFrame)> {
        if !(p.is_init && p.opened_session) {
            return None;
        }
        let key = (p.thread.clone(), p.server.clone(), p.session_id.clone());
        if !state.sessions.get(&key).is_some_and(|bound| bound.host == p.host) {
            return None;
        }
        state.sessions.remove(&key);
        Some((p.host.clone(), HubFrame::McpProxyClose(McpProxyClose { thread: p.thread.clone(), server: p.server.clone(), session_id: p.session_id.clone() })))
    }

    /// When a relayed `initialize` is slow enough to be said in the log
    /// ([`InitLatencyLimits`]; tests make them short).
    pub fn set_init_latency_limits(&self, limits: InitLatencyLimits) {
        *self.init_limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = limits;
    }

    /// How each host's server's relayed `initialize`s went: their last
    /// times, their 95th percentile, how many timed out or failed, and how
    /// often it was said to be slow.
    pub fn init_latency_health(&self) -> HashMap<(NodeId, McpServerId), InitLatencyHealth> {
        self.init_health.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().map(|(key, track)| (key.clone(), track.said.clone())).collect()
    }

    /// A relayed `initialize` of `server` on `host`, kept: past a limit (one
    /// this slow, a 95th percentile this slow, a time-out), said in the log
    /// once a cooldown, with nothing of the server but its id.
    fn note_init(&self, host: &NodeId, server: &McpServerId, elapsed: Duration, timed_out: bool, failed: bool) {
        let limits = *self.init_limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let said = {
            let mut health = self.init_health.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let key = (host.clone(), server.clone());
            if !health.contains_key(&key) && health.len() >= INIT_HEALTH_MOST {
                // Full: the one relayed longest ago goes.
                let oldest = health.iter().min_by_key(|(_, track)| track.last_seen).map(|(key, _)| key.clone());
                if let Some(oldest) = oldest {
                    health.remove(&oldest);
                }
            }
            let track = health.entry(key).or_default();
            track.last_seen = Some(Instant::now());
            // A failure is counted, never taken as how long the server
            // takes to say hello.
            if timed_out || !failed {
                if track.window.len() >= INIT_HEALTH_WINDOW {
                    track.window.pop_front();
                }
                track.window.push_back(elapsed);
            }
            let p95 = if track.window.len() >= INIT_HEALTH_SAMPLES_LEAST { percentile_95(&track.window) } else { Duration::ZERO };
            track.said.samples = track.window.len();
            track.said.last_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
            track.said.p95_ms = u64::try_from(p95.as_millis()).unwrap_or(u64::MAX);
            track.said.timeouts += u64::from(timed_out);
            track.said.failures += u64::from(failed);
            let slow = timed_out || elapsed >= limits.single || (track.window.len() >= INIT_HEALTH_SAMPLES_LEAST && p95 >= limits.p95);
            if !slow {
                None
            } else if track.last_alert.is_some_and(|at| at.elapsed() < limits.cooldown) {
                track.said.suppressed += 1;
                None
            } else {
                track.last_alert = Some(Instant::now());
                track.said.alerts += 1;
                Some((track.said.last_ms, track.said.p95_ms, track.said.samples))
            }
        };
        if let Some((elapsed_ms, p95_ms, samples)) = said {
            eprintln!("pill-hub: mcp initialize slow: host={host} server={server} elapsed_ms={elapsed_ms} p95_ms={p95_ms} samples={samples} timed_out={timed_out} failed={failed}");
        }
    }

    /// Forgets every host's server none of whose `initialize`s was relayed
    /// for `max_age`. Says how many.
    fn prune_init_health(&self, max_age: Duration) -> usize {
        let mut health = self.init_health.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = health.len();
        health.retain(|_, track| track.last_seen.is_some_and(|at| at.elapsed() < max_age));
        before - health.len()
    }

    /// Whether a message of the session `key` may go to `host` now, every
    /// bound held before anything changes: the calls under way of its thread
    /// and of its host (for a request), then, for a session new to the hub,
    /// the sessions of its thread with its server and of its host. Only once
    /// every one passes is the session idle longest on a full host
    /// forgotten ([`McpHub::make_room`]), its key handed back to be closed on
    /// its host; a refusal changes nothing.
    fn room_for(state: &mut State, key: &SessionKey, host: &NodeId, expects_reply: bool) -> Result<Option<SessionKey>, Refusal> {
        if expects_reply {
            // Host calls and hosted servers' messages together.
            if state.under_way(&key.0) >= MCP_PROXY_PER_THREAD_MOST {
                return Err((MCP_BUSY, THREAD_BUSY));
            }
            if state.pending.values().filter(|p| &p.host == host).count() >= MCP_PROXY_PER_HOST_MOST {
                return Err((MCP_BUSY, BUSY));
            }
        }
        if state.sessions.contains_key(key) {
            return Ok(None);
        }
        if state.sessions.keys().filter(|(thread, server, _)| *thread == key.0 && *server == key.1).count() >= SESSIONS_PER_THREAD_MOST {
            return Err((MCP_BUSY, TOO_MANY_SESSIONS));
        }
        Self::make_room(state, host)
    }

    /// Room on `host` for one more session: under [`SESSIONS_PER_HOST_MOST`]
    /// as it is, or made by forgetting the session there idle longest (no
    /// call of it under way), whose key is handed back to be closed on its
    /// host. With every one of them busy, a refusal.
    fn make_room(state: &mut State, host: &NodeId) -> Result<Option<SessionKey>, Refusal> {
        if state.sessions.values().filter(|bound| &bound.host == host).count() < SESSIONS_PER_HOST_MOST {
            return Ok(None);
        }
        let busy = |key: &SessionKey| state.pending.values().any(|p| p.thread == key.0 && p.server == key.1 && p.session_id == key.2);
        let oldest = state.sessions.iter().filter(|(key, bound)| &bound.host == host && !busy(key)).min_by_key(|(_, bound)| (bound.last, bound.touch)).map(|(key, _)| key.clone());
        let Some(oldest) = oldest else { return Err((MCP_BUSY, TOO_MANY_SESSIONS)) };
        state.sessions.remove(&oldest);
        Ok(Some(oldest))
    }

    /// A caller no longer waits for its call: its host stops it.
    pub fn take_cancel(&self, caller: &NodeId, cancel: &McpProxyCancel) {
        let found = {
            let mut state = self.state();
            let id = state.pending.iter().find(|(_, p)| &p.caller == caller && p.caller_call == cancel.call_id && p.thread == cancel.thread).map(|(id, _)| id.clone());
            id.and_then(|id| state.pending.remove(&id).map(|p| (id, p)))
        };
        if let Some((id, p)) = found {
            let close = Self::unopened(&mut self.state(), &p);
            self.outbox.send(&p.host, &HubFrame::McpProxyCancel(McpProxyCancel { call_id: id, thread: p.thread, server: p.server }));
            // Its opening given up on: the session it opened goes too.
            if let Some((host, close)) = close {
                self.outbox.send(&host, &close);
            }
            return;
        }
        // A hosted server's call, or one waiting on its listing or its
        // host: stopped where it waits.
        let mut state = self.state();
        state.abort_remote(|call| &call.caller == caller && call.caller_call == cancel.call_id && call.thread == cancel.thread);
        state.stop_listing(|waiting| &waiting.caller == caller && waiting.caller_call == cancel.call_id && waiting.thread == cancel.thread);
        state.stop_waiting_host(|waiting| &waiting.caller == caller && waiting.caller_call == cancel.call_id && waiting.thread == cancel.thread);
    }

    /// A caller's session ended (its harness went): its host ends it. Only
    /// a session the hub passed messages of for that caller.
    pub fn take_close(&self, caller: &NodeId, close: McpProxyClose) {
        let hosts: Vec<(SessionKey, NodeId)> = {
            let mut state = self.state();
            let keys: Vec<SessionKey> = state
                .sessions
                .iter()
                .filter(|((thread, server, session_id), bound)| &bound.caller == caller && *thread == close.thread && *server == close.server && (close.session_id.is_none() || *session_id == close.session_id))
                .map(|(key, _)| key.clone())
                .collect();
            keys.into_iter().filter_map(|key| state.sessions.remove(&key).map(|bound| (key, bound.host))).collect()
        };
        for ((thread, server, session_id), host) in hosts {
            self.outbox.send(&host, &HubFrame::McpProxyClose(McpProxyClose { thread, server, session_id }));
        }
        // A hosted server's session: ended on the server.
        let ended: Vec<RemoteBound> = {
            let mut state = self.state();
            let keys: Vec<SessionKey> = state
                .remote
                .iter()
                .filter(|((thread, server, session_id), bound)| &bound.caller == caller && *thread == close.thread && *server == close.server && (close.session_id.is_none() || *session_id == close.session_id))
                .map(|(key, _)| key.clone())
                .collect();
            state.abort_remote(|call| &call.caller == caller && call.thread == close.thread && call.server == close.server && (close.session_id.is_none() || call.session_id == close.session_id));
            state.stop_listing(|waiting| &waiting.caller == caller && waiting.thread == close.thread && waiting.server == close.server && (close.session_id.is_none() || waiting.session_id == close.session_id));
            state.stop_waiting_host(|waiting| &waiting.caller == caller && waiting.thread == close.thread && waiting.server == close.server && (close.session_id.is_none() || waiting.session_id == close.session_id));
            keys.into_iter().filter_map(|key| state.remote.remove(&key)).collect()
        };
        for bound in ended {
            self.end_remote(bound);
        }
    }

    /// Whether a tool call to `integration`'s server is watched for an
    /// answer that says its sign-in ended ([`auth_rejected`]): the built-in
    /// Flighty's, whose server says a 401 as an ordinary error answer.
    fn watches_sign_in(&self, integration: &str) -> bool {
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        catalog.get(integration).is_some_and(|entry| entry.manifest.built_in && entry.manifest.id == FLIGHTY_ID)
    }

    /// A profile whose tool call was answered with its sign-in ended, kept
    /// as signed out (`hub.integration_profile_checked`, expired), with
    /// what to do: at most once per [`EXPIRED_SAID_EVERY`] for a profile.
    /// Best effort, never waited on: the caller has its answer already.
    fn sign_in_ended(&self, profile: &IntegrationProfileId) {
        {
            let mut state = self.state();
            let now = Instant::now();
            if state.expired_said.get(profile).is_some_and(|said| now.duration_since(*said) < EXPIRED_SAID_EVERY) {
                return;
            }
            if state.expired_said.len() >= EXPIRED_SAID_MOST {
                state.expired_said.retain(|_, said| now.duration_since(*said) < EXPIRED_SAID_EVERY);
            }
            state.expired_said.insert(profile.clone(), now);
        }
        let checked = pill_proto::IntegrationProfileChecked::found(profile.clone(), pill_proto::ProfileAuthState::Expired, Some(FLIGHTY_SIGN_IN_ENDED.to_owned()));
        let id = format!("integration-sign-in-ended:{profile}:{}:{}", now_ms(), self.next.fetch_add(1, Ordering::Relaxed));
        self.record.hub_detached(id, pill_proto::Command::HubIntegrationProfileChecked(checked), format!("profile {profile}'s ended sign-in could not be kept"));
    }

    /// A profile signed in anew: its secret read from an app or kept by
    /// the owner (`integration.profile_secret_import`,
    /// `.profile_secret_set`). Its sign-in is said good again
    /// ([`McpHub::profile_checked_ok`]), and every session its `stdio_mcp`
    /// server holds, at any level, is ended here and on its host: a server
    /// started with the old secret is never called again, its harness
    /// opening a new session (with the new one) on its next call.
    pub fn profile_signed_in_again(&self, integration: &str, profile: &IntegrationProfileId) {
        self.profile_now_good(integration, profile, true);
    }

    /// A profile whose test passed with no secret changed
    /// (`integration.profile_test`): the window that keeps one refused
    /// token from being said twice is cleared, and calls still under way
    /// are no longer watched; its live sessions go on (the same secret).
    pub fn profile_checked_ok(&self, integration: &str, profile: &IntegrationProfileId) {
        self.profile_now_good(integration, profile, false);
    }

    /// [`McpHub::profile_signed_in_again`] and [`McpHub::profile_checked_ok`]:
    /// the refusal window cleared, calls under way unwatched (a late answer
    /// of the old token never marks the profile signed out), and, where
    /// `end_sessions`, its server's sessions ended.
    fn profile_now_good(&self, integration: &str, profile: &IntegrationProfileId, end_sessions: bool) {
        let servers = stdio_server_ids(integration, profile.as_str());
        {
            let mut state = self.state();
            state.expired_said.remove(profile);
            for pending in state.pending.values_mut().filter(|pending| servers.contains(&pending.server)) {
                pending.expiry_watch = None;
            }
        }
        if end_sessions {
            self.end_profile_sessions(integration, profile);
        }
    }

    /// Every session a profile's `stdio_mcp` server holds, ended here and on
    /// its host: its secret changed, or its sign-in was let go.
    pub(crate) fn end_profile_sessions(&self, integration: &str, profile: &IntegrationProfileId) {
        let servers = stdio_server_ids(integration, profile.as_str());
        let to_host: Vec<(NodeId, HubFrame)> = {
            let mut state = self.state();
            let keys: Vec<SessionKey> = state.sessions.keys().filter(|(_, at, _)| servers.contains(at)).cloned().collect();
            keys.into_iter()
                .filter_map(|key| {
                    let bound = state.sessions.remove(&key)?;
                    let (thread, server, session_id) = key;
                    Some((bound.host, HubFrame::McpProxyClose(McpProxyClose { thread, server, session_id })))
                })
                .collect()
        };
        for (host, frame) in to_host {
            self.outbox.send(&host, &frame);
        }
    }

    /// A profile's `stdio_mcp` server ended on `host` for every thread that
    /// was given it, whether or not the hub still holds a session of it
    /// there: `host` was away while its sign-in was let go.
    pub(crate) fn close_profile_on(&self, integration: &str, profile: &IntegrationProfileId, host: &NodeId) {
        let servers = stdio_server_ids(integration, profile.as_str());
        let closes: HashSet<(ThreadId, McpServerId)> = {
            let mut state = self.state();
            state.sessions.retain(|(_, at, _), bound| !servers.contains(at) || bound.host != *host);
            state
                .given
                .iter()
                .flat_map(|((_, thread), given)| servers.iter().filter(|server| given.servers.contains(*server)).map(|server| (thread.clone(), server.clone())))
                .collect()
        };
        for (thread, server) in closes {
            self.outbox.send(host, &HubFrame::McpProxyClose(McpProxyClose { thread, server, session_id: None }));
        }
    }

    /// A host's answer: to the caller that waits for it, under its own id.
    /// Only from the host it was sent to; its whole frame held to
    /// [`MCP_PROXY_REPLY_MOST`].
    pub fn take_reply(&self, host: &NodeId, reply: McpProxyReply) {
        // Not started for want of the sign-in the hub handed over: handed
        // over again before the next session is opened.
        if let (Some(why), Some(way)) = (&reply.error, self.way.get().and_then(Weak::upgrade)) {
            way.remote_mcp_oauth.cli.missed(host, why);
        }
        // A list the hub asked for itself: to where it waits.
        let asked = {
            let mut state = self.state();
            match state.internal.get(&reply.call_id) {
                Some((asked, _)) if asked == host => state.internal.remove(&reply.call_id),
                _ => None,
            }
        };
        if let Some((_, to)) = asked {
            let _ = to.send(reply);
            return;
        }
        let found = {
            let mut state = self.state();
            match state.pending.get(&reply.call_id) {
                Some(p) if &p.host == host => state.pending.remove(&reply.call_id),
                _ => None,
            }
        };
        let Some(mut p) = found else { return };
        // An approved email or invite: how it went, said on its card.
        if let Some(settle) = p.outward_settle.take() {
            settle.finish_apart(reply.message.clone(), reply.message.is_none() && reply.error.as_deref() == Some(MCP_SESSION_GONE));
        }
        // A tool call's answer that says the profile's sign-in ended
        // (Flighty's 401): kept so on its row, never a silent failure.
        if let (Some(profile), Some(message)) = (p.expiry_watch.as_ref(), reply.message.as_ref()) {
            if auth_rejected(message) {
                self.sign_in_ended(profile);
            }
        }
        if p.is_init {
            let answered = answered_with_a_result(reply.message.as_ref());
            // Its host gave up waiting on its server: a time-out, as one
            // the hub gave up on is, never a failure.
            let timed_out = !answered && reply.error.as_deref() == Some(TOO_SLOW);
            self.note_init(host, &p.server, p.started.elapsed(), timed_out, !answered && !timed_out);
            // Opened here and answered with an error (or not at all): the
            // session goes, here and on its host.
            if !answered {
                let close = Self::unopened(&mut self.state(), &p);
                if let Some((host, close)) = close {
                    self.outbox.send(&host, &close);
                }
            }
        }
        let session_id = reply.session_id.clone().or_else(|| p.session_id.clone());
        // An Integration's server's list or call: held to the thread's
        // level, its list kept for the session's calls.
        let message = match (reply.message, p.shape) {
            (Some(answer), Some(shape)) => {
                let (answer, listed) = shape_answer(&shape, answer);
                if let Some((paged, tools)) = listed {
                    let key = (p.thread.clone(), p.server.clone(), p.session_id.clone());
                    let held = if paged { self.state().sessions.get(&key).and_then(|bound| bound.tools.clone()) } else { None };
                    let kept = kept_tools(held.as_deref().map(Vec::as_slice), tools);
                    if let Some(bound) = self.state().sessions.get_mut(&key) {
                        bound.tools = Some(kept);
                    }
                }
                Some(answer)
            }
            (message, _) => message,
        };
        // An Integration's server's opening: its manifest's safety notes
        // go with the server's own instructions.
        let mut message = message;
        if let (true, Some(integration), Some(answer)) = (p.is_init, p.integration.as_deref(), message.as_mut()) {
            self.attach_safety_notes(integration, answer);
        }
        let reply = match (message, reply.error) {
            (Some(message), _) => McpProxyReply { call_id: p.caller_call.clone(), session_id: session_id.clone(), message: Some(message), error: None },
            // A session its host no longer holds: the caller opens it again.
            (None, Some(error)) if error == MCP_SESSION_GONE => McpProxyReply { call_id: p.caller_call.clone(), session_id: session_id.clone(), message: None, error: Some(error) },
            (None, error) => {
                let why = plain_text(&error.unwrap_or_else(|| "this MCP server gave no answer".to_owned()));
                McpProxyReply { call_id: p.caller_call.clone(), session_id: session_id.clone(), message: Some(mcp_rpc_error(p.request.as_ref(), MCP_HOST_OFFLINE, &why)), error: Some(why) }
            }
        };
        match fitting(&HubFrame::McpProxyReply(reply)) {
            Some(text) => {
                self.outbox.send_text(&p.caller, text);
            }
            None => self.refuse(&p.caller, &p.caller_call, session_id, p.request.as_ref(), MCP_HOST_OFFLINE, TOO_LARGE),
        }
    }

    /// A message a server sent of its own for a session: to the caller of
    /// that session, only from its host, at most [`NOTICES_PER_SECOND`]
    /// and [`NOTICE_BYTES_MOST`] a second, each frame within
    /// [`MCP_PROXY_REPLY_MOST`].
    pub fn take_notice(&self, host: &NodeId, notice: McpProxyServerNotice) {
        let key = (notice.thread.clone(), notice.server.clone(), notice.session_id.clone());
        // A View's own session: nothing its server says reaches anyone. An
        // elicitation is declined at once (no Inbox Ask), and the call it
        // came in fails closed.
        let view = self.state().view_sessions.get(&key).map(|view| (view.host.clone(), view.elicited.clone()));
        if let Some((at, elicited)) = view {
            if &at != host {
                return;
            }
            // Declined once: a server that keeps asking is answered no more.
            if notice.message.get("method").and_then(Value::as_str) == Some("elicitation/create") && !elicited.swap(true, Ordering::SeqCst) {
                if let Some(id) = notice.message.get("id").filter(|id| !id.is_null()) {
                    let declined = crate::remote_mcp_elicit::response(id, &crate::remote_mcp_elicit::Reply::Decline);
                    let frame = HubFrame::McpProxyReq(McpProxyReq { call_id: self.id("view-decline"), thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message: declined, expects_reply: false });
                    self.outbox.send(host, &frame);
                }
            }
            return;
        }
        let frame = HubFrame::McpProxyServerNotice(notice);
        let Some(text) = fitting(&frame) else { return };
        let caller = {
            let mut state = self.state();
            let Some(bound) = state.sessions.get_mut(&key).filter(|bound| &bound.host == host) else { return };
            let now = Instant::now();
            if now.duration_since(bound.window) >= Duration::from_secs(1) {
                bound.window = now;
                bound.notices = 0;
                bound.notice_bytes = 0;
            }
            if bound.notices >= NOTICES_PER_SECOND || bound.notice_bytes + text.len() > NOTICE_BYTES_MOST {
                return;
            }
            bound.notices += 1;
            bound.notice_bytes += text.len();
            bound.caller.clone()
        };
        self.outbox.send_text(&caller, text);
    }

    /// A host's answer to a test, to the test that waits for it.
    pub fn take_test_result(&self, host: &NodeId, result: McpTestResult) {
        let waiting = {
            let mut state = self.state();
            match state.tests.get(&result.id) {
                Some((asked, server, _)) if asked == host && *server == result.server => state.tests.remove(&result.id),
                _ => None,
            }
        };
        if let Some((_, _, to)) = waiting {
            let _ = to.send(result);
        }
    }

    /// `server` tried on its host: what it found, or why it was not tried
    /// (off, offline, a pill.dev from before, no answer in time). Its words
    /// never carry the server's secrets, address or command, nor a control
    /// character.
    pub async fn test(&self, row: &McpServerRow) -> McpTestOutcome {
        let offline = |why: &str| McpTestOutcome { status: McpServerStatus::Offline, tool_count: None, error: Some(why.to_owned()) };
        if !row.on {
            return McpTestOutcome { status: McpServerStatus::Error, tool_count: None, error: Some(TEST_OFF.to_owned()) };
        }
        let host = &row.host_node;
        // Takes them, its catalog sent or about to be (sent below first).
        let takes = self.state().speaks.get(host).is_some_and(|speaks| !speaks.sandbox) && self.outbox.connected(host);
        if !takes {
            // Connected but not speaking the hub's MCP servers: a Pill from
            // before them, to update; else away.
            return offline(if self.outbox.connected(host) { TEST_OLD_PILL } else { TEST_AWAY });
        }
        // What it runs, as the record says now, before it is tried.
        self.push_catalogs(Some(host), false).await;
        let id = self.id("mcp-test");
        let (to, answer) = oneshot::channel();
        self.state().tests.insert(id.clone(), (host.clone(), row.id.clone(), to));
        if !self.outbox.send(host, &HubFrame::McpTest(McpTest { id: id.clone(), server: row.id.clone() })) {
            self.state().tests.remove(&id);
            return offline("This machine went away before it was asked.");
        }
        let found = tokio::time::timeout(Duration::from_millis(MCP_TEST_WAIT_MS), answer).await;
        self.state().tests.remove(&id);
        match found {
            Ok(Ok(result)) => McpTestOutcome { status: result.status, tool_count: result.tool_count, error: result.error.map(|error| self.scrub(row, &error)) },
            Ok(Err(_)) => offline("This machine went away before it answered."),
            Err(_) => McpTestOutcome { status: McpServerStatus::Error, tool_count: None, error: Some("This machine did not answer in time.".to_owned()) },
        }
    }

    /// `text` with what the hub holds of `row` that no reader may see (its
    /// secrets' values, its address, its command and arguments, its plain
    /// values) put out of sight, and no control character but a line
    /// break or a tab, cut to [`pill_proto::MCP_TEXT_MOST`] after.
    pub fn scrub(&self, row: &McpServerRow, text: &str) -> String {
        let spec = self.spec_of(row);
        let mut hidden = pill_proto::mcp_hidden_values(&spec);
        hidden.sort_by_key(|value| std::cmp::Reverse(value.len()));
        let mut out = text.to_owned();
        for value in &hidden {
            if out.contains(value.as_str()) {
                out = out.replace(value.as_str(), "\u{2026}");
            }
        }
        plain_text(&out)
    }

    /// Calls past their time fail; a turn that ended fails its calls still
    /// under way (each cancelled on its host). Sessions stay warm across
    /// turns, ended only when their caller no longer runs their thread, or
    /// nothing went through them for [`SESSION_FORGOTTEN`]; one of the hub's
    /// own ([`RemoteBound::hub_owned`]) for the latter alone.
    fn sweep(&self) {
        let now = Instant::now();
        let mut to_caller = Vec::new();
        let mut to_host: Vec<(NodeId, HubFrame)> = Vec::new();
        let mut remote_ended: Vec<RemoteCall> = Vec::new();
        let mut timed_out: Vec<(NodeId, McpServerId, Duration)> = Vec::new();
        let remote_gone: Vec<RemoteBound>;
        {
            let mut state = self.state();
            let view = |thread: &ThreadId| self.transcripts.view(thread);
            let ids: Vec<String> = state.pending.keys().cloned().collect();
            for id in ids {
                let Some(p) = state.pending.get_mut(&id) else { continue };
                // Taken before the turn's start was written: its turn is
                // the first open one seen, or one that came and went
                // since the last look.
                let mark = p.mark.now(view(&p.thread).as_ref(), &p.caller);
                p.mark = mark.unwrap_or(p.mark);
                let ended = mark.is_none();
                let late = p.deadline <= now;
                if !ended && !late {
                    continue;
                }
                let Some(p) = state.pending.remove(&id) else { continue };
                to_host.push((p.host.clone(), HubFrame::McpProxyCancel(McpProxyCancel { call_id: id, thread: p.thread.clone(), server: p.server.clone() })));
                // Its opening given up on: the session it opened goes too.
                to_host.extend(Self::unopened(&mut state, &p));
                if p.is_init && late {
                    timed_out.push((p.host.clone(), p.server.clone(), p.started.elapsed()));
                }
                to_caller.push((p, if late { TOO_SLOW } else { TURN_ENDED }));
            }
            let gone: Vec<SessionKey> = state
                .sessions
                .iter()
                .filter(|((thread, _, _), bound)| now.duration_since(bound.last) >= SESSION_FORGOTTEN || view(thread).is_none_or(|v| v.runner().is_some_and(|runner| runner != bound.caller)))
                .map(|(key, _)| key.clone())
                .collect();
            for key in gone {
                if let Some(bound) = state.sessions.remove(&key) {
                    let (thread, server, session_id) = key;
                    to_host.push((bound.host, HubFrame::McpProxyClose(McpProxyClose { thread, server, session_id })));
                }
            }
            // Calls of hosted servers whose turn ended: stopped, and their
            // callers told (each waits its own time itself).
            let ids: Vec<String> = state.remote_calls.keys().cloned().collect();
            for id in ids {
                let Some(call) = state.remote_calls.get_mut(&id) else { continue };
                if let Some(mark) = call.mark.now(view(&call.thread).as_ref(), &call.caller) {
                    call.mark = mark;
                    continue;
                }
                if let Some(call) = state.remote_calls.remove(&id) {
                    call.abort.abort();
                    if call.expects {
                        remote_ended.push(call);
                    }
                }
            }
            let gone: Vec<SessionKey> = state
                .remote
                .iter()
                .filter(|((thread, _, _), bound)| now.duration_since(bound.last) >= SESSION_FORGOTTEN || !bound.hub_owned && view(thread).is_none_or(|v| v.runner().is_some_and(|runner| runner != bound.caller)))
                .map(|(key, _)| key.clone())
                .collect();
            for (thread, server, session_id) in &gone {
                state.abort_remote(|call| &call.thread == thread && &call.server == server && &call.session_id == session_id);
            }
            remote_gone = gone.into_iter().filter_map(|key| state.remote.remove(&key)).collect();
        }
        for (host, server, elapsed) in timed_out {
            self.note_init(&host, &server, elapsed, true, false);
        }
        self.prune_init_health(INIT_HEALTH_TTL);
        for (p, why) in to_caller {
            let code = if why == TOO_SLOW { MCP_HOST_OFFLINE } else { MCP_ACCESS_DENIED };
            self.refuse(&p.caller, &p.caller_call, p.session_id.clone(), p.request.as_ref(), code, why);
        }
        for (host, frame) in to_host {
            self.outbox.send(&host, &frame);
        }
        for call in remote_ended {
            self.refuse(&call.caller, &call.caller_call, call.session_id.clone(), call.request.as_ref(), MCP_ACCESS_DENIED, TURN_ENDED);
        }
        for bound in remote_gone {
            self.end_remote(bound);
        }
    }

    /// Every server a turn was given held to the record again: where the
    /// thread may no longer use it there (off, removed, moved out of its
    /// reach, its access narrowed, the thread archived), it is taken from
    /// what the turn was given, and both the place that runs the thread
    /// and the server's host are told to close its sessions
    /// ([`McpProxyClose`] with no session: every one). `only`: what was
    /// given at that node or link alone (it came back on that connection,
    /// and is told on no other that did not say it takes them).
    ///
    /// One signed out stays given (a call to it is answered
    /// [`SIGNED_OUT`], and it goes on once signed in again), but no process
    /// started under its last sign-in does: its sessions are closed on its
    /// host, on one that came back whether or not the hub still holds any.
    async fn revoke(&self, only: Option<(&NodeId, u64)>) {
        let given: Vec<((NodeId, ThreadId), Given)> = self.state().given.iter().filter(|((node, _), _)| only.is_none_or(|(only, _)| only == node)).map(|(key, given)| (key.clone(), given.clone())).collect();
        if given.is_empty() {
            return;
        }
        let asked = given.clone();
        let bridge = self.bridge();
        let (lost, signed_out) = match self
            .record
            .read(move |store| {
                let mut lost = Vec::new();
                let mut signed_out: Vec<(ThreadId, McpServerId, NodeId)> = Vec::new();
                // What each thread may use where it runs, worked out once
                // for every server it was given, at every place.
                let mut known: HashMap<(ThreadId, String), Bridged> = HashMap::new();
                for ((node, thread), given) in &asked {
                    for server in &given.servers {
                        let at = (thread.clone(), runtime_key(&given.runtime));
                        let (admitted, computed) = authorize_known(store, Some(&bridge), known.get(&at).cloned(), thread, server, &given.runtime)?;
                        if let Some(computed) = computed {
                            known.entry(at).or_insert(computed);
                        }
                        match admitted {
                            None => lost.push((node.clone(), thread.clone(), server.clone())),
                            Some(Admit { signed_in: false, reach: Reach::Host(host), .. }) => signed_out.push((thread.clone(), server.clone(), host)),
                            Some(_) => {}
                        }
                    }
                }
                Ok((lost, signed_out))
            })
            .await
        {
            Ok(found) => found,
            Err(err) => {
                eprintln!("pill-hub: the MCP servers turns were given could not be checked again: {err}");
                self.recheck.store(true, Ordering::Release);
                return;
            }
        };
        #[cfg(test)]
        self.outbox.paused(GIVEN_CHECKED).await;
        let mut to: Vec<(NodeId, HubFrame)> = Vec::new();
        let mut ended: Vec<RemoteBound> = Vec::new();
        let mut refused: Vec<Listing> = Vec::new();
        let mut unheard: Vec<RemoteCall> = Vec::new();
        {
            let mut state = self.state();
            for (thread, server, host) in signed_out {
                let mut hosts: HashSet<NodeId> = only.map(|(only, _)| only).filter(|only| **only == host).cloned().into_iter().collect();
                let keys: Vec<SessionKey> = state.sessions.keys().filter(|(t, s, _)| *t == thread && *s == server).cloned().collect();
                hosts.extend(keys.iter().filter_map(|key| state.sessions.remove(key)).map(|bound| bound.host));
                to.extend(hosts.into_iter().map(|host| (host, HubFrame::McpProxyClose(McpProxyClose { thread: thread.clone(), server: server.clone(), session_id: None }))));
            }
            for (node, thread, server) in lost {
                if let Some(given) = state.given.get_mut(&(node.clone(), thread.clone())) {
                    given.servers.retain(|held| *held != server);
                }
                let close = || HubFrame::McpProxyClose(McpProxyClose { thread: thread.clone(), server: server.clone(), session_id: None });
                to.push((node.clone(), close()));
                let keys: Vec<SessionKey> = state.sessions.keys().filter(|(t, s, _)| *t == thread && *s == server).cloned().collect();
                for key in keys {
                    if let Some(bound) = state.sessions.remove(&key) {
                        if !to.iter().any(|(at, frame)| *at == bound.host && matches!(frame, HubFrame::McpProxyClose(c) if c.thread == thread && c.server == server && c.session_id.is_none())) {
                            to.push((bound.host, close()));
                        }
                    }
                }
                // A hosted server's sessions of it: ended on the server. Never
                // one the hub calls in itself: a stop of what the thread left
                // running (and billed) goes through all the same.
                let keys: Vec<SessionKey> = state.remote.iter().filter(|((t, s, _), bound)| *t == thread && *s == server && !bound.hub_owned).map(|(key, _)| key.clone()).collect();
                ended.extend(keys.into_iter().filter_map(|key| state.remote.remove(&key)));
                let stopped = state.abort_remote(|call| call.thread == thread && call.server == server);
                if server == sound_mcp::server_id() {
                    unheard.extend(stopped.into_iter().filter(|call| call.expects));
                }
                // Waiting on a listing: never sent, and its caller told.
                for waiting in state.stop_listing(|waiting| waiting.thread == thread && waiting.server == server) {
                    refused.push(waiting);
                }
            }
        }
        // pill-router's Sound server's calls are answered as they are
        // stopped, never left to run out their caller's time: a render as
        // one that may have happened.
        for call in unheard {
            match call.if_revoked {
                Some(answer) => {
                    self.outbox.send(&call.caller, &HubFrame::McpProxyReply(McpProxyReply { call_id: call.caller_call, session_id: call.session_id, message: Some(answer), error: None }));
                }
                None => self.refuse(&call.caller, &call.caller_call, call.session_id.clone(), call.request.as_ref(), MCP_ACCESS_DENIED, NOT_GIVEN),
            }
        }
        for (node, frame) in to {
            match frame {
                HubFrame::McpProxyClose(McpProxyClose { thread, server, session_id: None }) => {
                    let on = only.filter(|(only, _)| **only == node).map(|(_, conn)| conn);
                    self.send_on_or_owe(&node, on, &thread, &server);
                }
                frame => {
                    self.outbox.send(&node, &frame);
                }
            }
        }
        for bound in ended {
            self.end_remote(bound);
        }
        for waiting in refused {
            self.refuse(&waiting.caller, &waiting.caller_call, waiting.session_id.clone(), waiting.request.as_ref(), MCP_ACCESS_DENIED, NOT_GIVEN);
        }
    }

    /// Closes every session of `thread` with `server` at `node`, or, with
    /// `node` away (the outbox drops what it cannot send), keeps the close
    /// owed to it until it is welcomed again ([`McpHub::link_up`]). `on`: on
    /// that connection of its alone, or on a newer one that takes the hub's
    /// MCP servers.
    fn send_on_or_owe(&self, node: &NodeId, on: Option<u64>, thread: &ThreadId, server: &McpServerId) {
        let close = HubFrame::McpProxyClose(McpProxyClose { thread: thread.clone(), server: server.clone(), session_id: None });
        let sent = match on {
            Some(conn) => self.outbox.send_on(node, conn, &close),
            None => self.outbox.send(node, &close),
        };
        if sent {
            return;
        }
        let mut state = self.state();
        // One that came up meanwhile has taken what was owed already: what
        // is owed only now would wait for the one after it.
        let came = state.speaks.get(node).map(|speaks| speaks.conn).filter(|came| on.is_none_or(|conn| *came > conn));
        if came.is_some_and(|conn| self.outbox.send_on(node, conn, &close)) {
            return;
        }
        let owed = state.owed.entry(node.clone()).or_default();
        if !owed.iter().any(|(t, s)| t == thread && s == server) {
            owed.push((thread.clone(), server.clone()));
        }
        if owed.len() > OWED_MOST {
            let extra = owed.len() - OWED_MOST;
            owed.drain(..extra);
        }
    }

    /// Tests only: how many closes are owed to `node`.
    #[doc(hidden)]
    pub fn owed_to(&self, node: &NodeId) -> usize {
        self.state().owed.get(node).map_or(0, Vec::len)
    }

    /// Works out what each host (or `only` that one) runs now and sends it
    /// where it changed since it was last sent (`force`: whatever it was).
    /// Only to a node that speaks the hub's MCP servers and is no sandbox;
    /// one working-out at a time, so a catalog never arrives behind an
    /// older one.
    pub async fn push_catalogs(&self, only: Option<&NodeId>, force: bool) {
        self.push_catalogs_on(only, None, force).await;
    }

    /// [`McpHub::push_catalogs`], `on` that connection alone when given one.
    /// Each host's is worked out for the connection it had as this began,
    /// and sent on no other: one that took its place since is sent its own.
    async fn push_catalogs_on(&self, only: Option<&NodeId>, on: Option<u64>, force: bool) {
        let _one = self.pushing.lock().await;
        let hosts: Vec<(NodeId, LinkSpeaks)> = {
            let state = self.state();
            let hosts = state.speaks.iter().filter(|(node, speaks)| !speaks.sandbox && only.is_none_or(|only| only == *node) && on.is_none_or(|on| on == speaks.conn));
            hosts.map(|(node, speaks)| (node.clone(), *speaks)).collect()
        };
        if hosts.is_empty() {
            return;
        }
        let asked: Vec<NodeId> = hosts.iter().map(|(host, _)| host.clone()).collect();
        let catalog = self.bridge().catalog;
        let (rows, integrations) = match self.record.read(move |store| Ok((hosted_rows(store, &asked)?, hosted_integrations(store, &catalog, &asked)?))).await {
            Ok(read) => read,
            Err(err) => {
                eprintln!("pill-hub: the MCP servers' hosts could not be read: {err}");
                return;
            }
        };
        #[cfg(test)]
        self.outbox.paused(CATALOGS_READ).await;
        for (host, said) in hosts {
            let conn = said.conn;
            let Some(rows) = rows.get(&host) else { continue };
            let own: Vec<McpHostSpec> = rows.iter().map(|row| self.spec_of(row)).collect();
            // Its Integrations' `stdio_mcp` servers: how to run each, and
            // no secret.
            // One its host cannot hold is among them: no call of it is sent
            // there ([`McpHub::cannot_hold`]), and a thread on that machine
            // is told why by the machine itself, or, where it would not know
            // why, by the hub ([`McpHub::resolve_turn`]).
            let servers = catalog_servers(own, integrations.get(&host).cloned().unwrap_or_default(), said);
            let catalog = McpHostCatalog { id: self.id("mcp-catalog"), servers };
            let print = fingerprint(&catalog.servers);
            {
                let mut state = self.state();
                if !state.speaks.get(&host).is_some_and(|speaks| !speaks.sandbox && speaks.conn == conn) || self.outbox.connection(&host) != Some(conn) {
                    continue;
                }
                if !force && state.catalogs.get(&host) == Some(&print) {
                    continue;
                }
                state.catalogs.insert(host.clone(), print);
            }
            if !self.outbox.send_on(&host, conn, &HubFrame::McpHostCatalog(catalog)) {
                let mut state = self.state();
                // Not what a newer connection was sent since.
                if state.speaks.get(&host).is_none_or(|speaks| speaks.conn == conn) {
                    state.catalogs.remove(&host);
                }
            }
        }
    }

    /// What a host runs one server with: its secrets' values read from the
    /// key store now, in memory only. One not kept is left out (the
    /// server's test says what it lacks).
    fn spec_of(&self, row: &McpServerRow) -> McpHostSpec {
        let mut secrets = std::collections::BTreeMap::new();
        for secret in &row.secrets {
            match self.keys.secret(secret.secret_ref.trim()) {
                Some((value, _)) => {
                    secrets.insert(secret.name.clone(), value);
                }
                None => eprintln!("pill-hub: MCP server {} names a secret that is not kept: it is sent without it", row.id),
            }
        }
        McpHostSpec { id: row.id.clone(), name: row.name.clone(), transport: row.transport.clone(), secrets, integration: None }
    }

    /// Tests only: what each host was last sent, by its hash.
    #[doc(hidden)]
    pub fn catalog_sent_to(&self, node: &NodeId) -> bool {
        self.state().catalogs.contains_key(node)
    }

    /// A message of a thread's harness for a hosted (`remote_mcp`) server,
    /// admitted: called by the hub itself, never sent to a node. A session
    /// opens only with the harness's own `initialize` (any other message for
    /// one the hub does not hold is answered [`MCP_SESSION_GONE`], and its
    /// caller opens it again). Every message (a request, a notification or a
    /// response alike) counts: at most [`MCP_PROXY_PER_THREAD_MOST`] of a
    /// thread under way through the hub (host calls with them),
    /// [`REMOTE_PER_SERVER_MOST`] of one server and [`REMOTE_CALLS_MOST`] in
    /// all, and [`SESSIONS_PER_THREAD_MOST`] sessions of a thread with the
    /// server. Each runs on a task of its own whose abort is registered
    /// before the task is made, stopped by its caller's cancel or close, its
    /// turn's end, its link's drop or its server being taken away.
    fn forward_remote(&self, caller: &NodeId, req: McpProxyReq, plan: RemotePlan, mark: TurnMark, mut initialized: Option<tokio::sync::watch::Sender<()>>) -> Result<(), Refusal> {
        let key: SessionKey = (req.thread.clone(), req.server.clone(), req.session_id.clone());
        let opening = opens(&req.message);
        let hub_id = self.id("mcp-remote");
        let (abort, registration) = futures_util::future::AbortHandle::new_pair();
        // `initialized`: dropped as this message's task ends, however it
        // ends: the session's messages waiting on it go on.
        {
            let mut state = self.state();
            if state.under_way(&key.0) >= MCP_PROXY_PER_THREAD_MOST {
                return Err((MCP_BUSY, THREAD_BUSY));
            }
            if state.remote_calls.len() >= REMOTE_CALLS_MOST || state.remote_calls.values().filter(|call| call.server == key.1).count() >= REMOTE_PER_SERVER_MOST {
                return Err((MCP_BUSY, BUSY));
            }
            let now = Instant::now();
            // The profile's server moved to another origin since the session
            // opened (its own address or region changed): the session is
            // gone, ended under its own plan (its own server, a key kept for
            // that server alone), never carried on to the new address. So it
            // is where the manifest's fixed headers changed (a plugin
            // approved again): a server may answer them with other tools, or
            // mark them otherwise, than the ones this session holds its
            // calls to.
            if state.remote.get(&key).is_some_and(|bound| !crate::remote_mcp::same_origin(&bound.plan.url, &plan.url) || bound.plan.headers != plan.headers) {
                let moved = state.remote.remove(&key);
                drop(state);
                if let Some(moved) = moved {
                    self.end_remote(moved);
                }
                if req.expects_reply {
                    self.outbox.send(caller, &HubFrame::McpProxyReply(McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: None, error: Some(MCP_SESSION_GONE.to_owned()) }));
                }
                return Ok(());
            }
            match state.remote.get_mut(&key) {
                Some(bound) => {
                    bound.caller = caller.clone();
                    bound.last = now;
                    bound.plan = plan.clone();
                }
                None if opening => {
                    // The hub's own are none of the harness's.
                    if state.remote.iter().filter(|((thread, server, _), bound)| !bound.hub_owned && *thread == key.0 && *server == key.1).count() >= SESSIONS_PER_THREAD_MOST {
                        return Err((MCP_BUSY, TOO_MANY_SESSIONS));
                    }
                    state.remote.insert(key.clone(), RemoteBound { caller: caller.clone(), last: now, plan: plan.clone(), mcp_session: None, protocol: None, tools: None, initialized: None, hub_owned: false });
                }
                None => {
                    drop(state);
                    if req.expects_reply {
                        self.outbox.send(caller, &HubFrame::McpProxyReply(McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: None, error: Some(MCP_SESSION_GONE.to_owned()) }));
                    }
                    return Ok(());
                }
            }
            // The session's `notifications/initialized` whose barrier was not
            // set as it arrived ([`McpHub::initialized_barrier`]: another
            // caller's link, or called here directly): set now.
            if initialized.is_none() && req.message.get("method").and_then(Value::as_str) == Some("notifications/initialized") {
                let (done, waited_on) = tokio::sync::watch::channel(());
                if let Some(bound) = state.remote.get_mut(&key) {
                    bound.initialized = Some(waited_on);
                }
                initialized = Some(done);
            }
            state.remote_calls.insert(
                hub_id.clone(),
                RemoteCall {
                    caller: caller.clone(),
                    caller_call: req.call_id.clone(),
                    thread: req.thread.clone(),
                    server: req.server.clone(),
                    session_id: req.session_id.clone(),
                    request: mcp_request_id(&req.message).cloned(),
                    expects: req.expects_reply,
                    mark,
                    abort,
                    if_revoked: None,
                },
            );
        }
        let Some(hub) = self.me() else {
            self.state().remote_calls.remove(&hub_id);
            return Err((MCP_HOST_OFFLINE, NOT_READY));
        };
        let at = caller.clone();
        let run = futures_util::future::Abortable::new(
            async move {
                let _initialized = initialized;
                hub.remote_run(hub_id, at, req, plan).await;
            },
            registration,
        );
        tokio::spawn(run);
        Ok(())
    }

    /// A message of a thread's harness for pill-router's Sound server,
    /// admitted: held to the same bounds as a hosted server's and stopped as
    /// one is ([`McpHub::forward_remote`]), but with no session of its own
    /// to open or lose, so none is ever sent again for want of one. Only a
    /// request is anything to it.
    fn forward_sound(&self, caller: &NodeId, req: McpProxyReq, plan: SoundPlan, mark: TurnMark) -> Result<(), Refusal> {
        if !req.expects_reply {
            return Ok(());
        }
        let Some(hub) = self.me() else { return Err((MCP_HOST_OFFLINE, NOT_READY)) };
        let McpProxyReq { call_id, thread, server, session_id, message, .. } = req;
        let hub_id = self.id("mcp-sound");
        let (abort, registration) = futures_util::future::AbortHandle::new_pair();
        {
            let mut state = self.state();
            if state.under_way(&thread) >= MCP_PROXY_PER_THREAD_MOST {
                return Err((MCP_BUSY, THREAD_BUSY));
            }
            if state.remote_calls.len() >= REMOTE_CALLS_MOST || state.remote_calls.values().filter(|call| call.server == server).count() >= REMOTE_PER_SERVER_MOST {
                return Err((MCP_BUSY, BUSY));
            }
            state.remote_calls.insert(
                hub_id.clone(),
                RemoteCall {
                    caller: caller.clone(),
                    caller_call: call_id,
                    thread: thread.clone(),
                    server,
                    session_id,
                    request: mcp_request_id(&message).cloned(),
                    expects: true,
                    mark,
                    abort,
                    if_revoked: sound_mcp::lost_render(&message),
                },
            );
        }
        let run = async move {
            let _gone = Underway { hub: &hub, id: hub_id.clone() };
            let budget = hub.call_budget();
            let answering = hub.sound.answer(&thread, &plan, &message, Instant::now() + budget, now_ms());
            let outcome = tokio::time::timeout(budget, answering).await.map(|answer| answer.map_or(Exchanged::Nothing, Exchanged::Answer));
            hub.remote_answered(&hub_id, outcome);
        };
        tokio::spawn(futures_util::future::Abortable::new(run, registration));
        Ok(())
    }

    /// A hosted server's message, made and (for a request) answered: to its
    /// caller under its own id, unless it was stopped meanwhile; waited for
    /// at most [`MCP_PROXY_CALL_TIMEOUT_MS`]. Taken out of what is under way
    /// as it ends, whatever it was.
    async fn remote_run(&self, hub_id: String, caller: NodeId, req: McpProxyReq, plan: RemotePlan) {
        // However it ends (answered, stopped, a panic), it is no longer
        // under way.
        let _gone = Underway { hub: self, id: hub_id.clone() };
        let key: SessionKey = (req.thread.clone(), req.server.clone(), req.session_id.clone());
        let budget = self.remote_budget(&req.message);
        let mut called = Called::default();
        let outcome = tokio::time::timeout(budget, self.remote_exchange_named(&key, &plan, &req.message, &caller, &mut called)).await;
        if outcome.is_err() {
            log_remote_failure(&plan.integration, &req.message, None, false, budget, "timeout");
        }
        // A Run Cloud or Browser Use Cloud call answered: its simulator or
        // cloud browser kept, touched, framed or ended (NI-P4), off this
        // call's way.
        if let (Ok(Exchanged::Answer(answer)), Some(sessions)) = (&outcome, self.sessions.get().and_then(Weak::upgrade)) {
            let supervised = plan.integration == crate::integrations::sessions::RUN_CLOUD || plan.integration == crate::integrations::sessions::BROWSER_USE_CLOUD;
            if supervised && req.message.get("method").and_then(Value::as_str) == Some("tools/call") {
                // In order, one after another: a start's row is kept before
                // the screenshot or stop answered right after it is read.
                // Under the name it was sent as: the tool's own, where it
                // was called by its alias ([`harness_tool_name`]).
                let mut message = req.message.clone();
                if let Some(name) = called.sent_as.take() {
                    message["params"]["name"] = Value::String(name);
                }
                if plan.integration == crate::integrations::sessions::RUN_CLOUD {
                    // The simulator's signed viewer, taken before `_meta` was
                    // stripped from what the caller reads: held in memory alone.
                    sessions.run_cloud_enqueue(req.thread.clone(), plan.clone(), message, answer.clone(), called.viewer_url.take());
                } else {
                    sessions.browser_use_cloud_enqueue(req.thread.clone(), plan.clone(), message, answer.clone());
                }
            }
        }
        self.remote_answered(&hub_id, outcome);
    }

    /// What the message under way as `hub_id` came to, said to its caller
    /// under its own id, unless it was stopped meanwhile.
    fn remote_answered(&self, hub_id: &str, outcome: Result<Exchanged, tokio::time::error::Elapsed>) {
        // Taken out in a statement of its own: the hub's lock is never held
        // as its caller's guard lets go ([`Underway`] takes that lock
        // itself).
        let removed = self.state().remote_calls.remove(hub_id);
        let Some(call) = removed else { return };
        if !call.expects {
            return;
        }
        let session_id = call.session_id.clone();
        let refused = |code: i64, why: &str| McpProxyReply { call_id: call.caller_call.clone(), session_id: session_id.clone(), message: Some(mcp_rpc_error(call.request.as_ref(), code, why)), error: Some(why.to_owned()) };
        let reply = match outcome {
            Err(_) => refused(MCP_HOST_OFFLINE, TOO_SLOW),
            Ok(Exchanged::Answer(answer)) => McpProxyReply { call_id: call.caller_call.clone(), session_id: session_id.clone(), message: Some(answer), error: None },
            Ok(Exchanged::Gone) => McpProxyReply { call_id: call.caller_call.clone(), session_id: session_id.clone(), message: None, error: Some(MCP_SESSION_GONE.to_owned()) },
            Ok(Exchanged::Refused((code, why))) => refused(code, why),
            Ok(Exchanged::Nothing) => refused(MCP_HOST_OFFLINE, NO_ANSWER),
        };
        match fitting(&HubFrame::McpProxyReply(reply)) {
            Some(text) => {
                self.outbox.send_text(&call.caller, text);
            }
            None => self.refuse(&call.caller, &call.caller_call, session_id, call.request.as_ref(), MCP_HOST_OFFLINE, TOO_LARGE),
        }
    }

    /// One message to a hosted server for `key`'s session: its sign-in
    /// renewed as it runs out (or once on a `401`), a tool call held to the
    /// tools the session lists at the thread's level before it leaves (the
    /// hub lists them itself when it holds none, at every level), and held
    /// again under a renewed sign-in before it is sent once more; the
    /// server's own messages passed on to the caller, its session and
    /// protocol kept from its `initialize`, its list and its calls' results
    /// held to the level. No word said carries its address, and nothing it
    /// says carries its sign-in on ([`crate::remote_mcp::scrub_secrets`]).
    async fn remote_exchange(&self, key: &SessionKey, plan: &RemotePlan, message: &Value, caller: &NodeId) -> Exchanged {
        self.remote_exchange_named(key, plan, message, caller, &mut Called::default()).await
    }

    /// [`McpHub::remote_exchange`], saying in `called` the tool a
    /// `tools/call` was checked and sent as (its own name, where it was
    /// called by its alias, [`harness_tool_name`]) once it leaves the hub:
    /// what is kept of the call afterwards names it so, however its
    /// session's list changes meanwhile; and a Run Cloud simulator's signed
    /// viewer its answer carried in `_meta` ([`run_cloud_viewer_in`]),
    /// taken before `_meta` is stripped from what the caller reads.
    async fn remote_exchange_named(&self, key: &SessionKey, plan: &RemotePlan, message: &Value, caller: &NodeId, called: &mut Called) -> Exchanged {
        // When the call's own time runs out ([`McpHub::remote_run`]): what
        // an elicitation's wait is bounded by.
        let deadline = Instant::now() + self.remote_budget(message);
        // A harness never answers a server's elicitation: the hub does, with
        // the owner, and a harness's answer could race the owner's.
        let answering = |id: &Value| self.answering.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&(key.clone(), id.to_string()));
        if answers_an_elicitation(message, answering) {
            return Exchanged::Refused((MCP_ACCESS_DENIED, ELICITATION_HUBS_OWN));
        }
        let Some(transport) = self.transport() else { return Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY)) };
        // The hub answers the server's elicitations itself, in Inbox: it says
        // so as the session opens, whatever the harness said.
        let opened_with = crate::remote_mcp_elicit::with_elicitation(message);
        let message = &opened_with;
        let store = RemoteMcpTokenStore::new(self.keys.clone());
        let mut tokens = None;
        if plan.auth.signs_in {
            match self.fresh_tokens(&store, &transport, plan, None).await {
                Ok(fresh) => tokens = Some(fresh),
                Err(refused) => return Exchanged::Refused(refused),
            }
        }
        let mut secrets: Vec<String> = tokens.as_ref().map(RemoteMcpTokens::secrets).unwrap_or_default();
        let policy = remote_policy(plan, tokens.as_ref());
        let shape = shaped(message).map(|method| Shape { method, policy, tool_most: plan.tool_most });
        let opening = opens(message);
        if !matches!(message.get("method").and_then(Value::as_str), Some("initialize" | "notifications/initialized")) {
            self.wait_initialized(key, deadline).await;
        }
        let held = self.state().remote.get(key).map(|bound| (bound.mcp_session.clone(), bound.protocol.clone(), bound.tools.clone()));
        let (session, protocol, mut tools) = match held {
            // A harness's `initialize` again opens a new session with the
            // server: the one held ends there.
            Some((Some(old), _, _)) if opening => {
                let bearer = tokens.as_ref().map(|tokens| tokens.access_token.clone());
                let (url, headers, transport) = (plan.url.clone(), plan.headers.clone(), transport.clone());
                let auth = plan.auth.clone();
                tokio::spawn(async move { crate::remote_mcp::mcp_delete(&transport, &url, auth.credential(bearer.as_deref()), &headers, &old).await });
                (None, None, None)
            }
            Some(held) => held,
            None => return Exchanged::Gone,
        };
        let mut bearer = tokens.as_ref().map(|tokens| tokens.access_token.clone());
        let mut unaliased: Option<Value> = None;
        if let Some(Shape { method: Shaped::Call, .. }) = &shape {
            if tools.is_none() {
                match self.hydrate_remote(key, plan, &transport, session.as_deref(), protocol.as_deref(), bearer.as_deref()).await {
                    Ok((listed, renewed)) => {
                        tools = Some(listed);
                        // Renewed on a `401` while listing: the call goes
                        // under the renewed sign-in at once, never the
                        // refused one again (#22611 N1).
                        if let Some(fresh) = renewed {
                            secrets.extend(fresh.secrets());
                            bearer = Some(fresh.access_token.clone());
                            tokens = Some(fresh);
                        }
                    }
                    Err(Hydrate::Gone) => return Exchanged::Gone,
                    Err(Hydrate::Refused(refused)) => return Exchanged::Refused(refused),
                }
            }
            // A tool named by its alias ([`harness_tool_name`]) is checked
            // and sent under its own name.
            if let Some(real) = tools.as_deref().zip(message.pointer("/params/name").and_then(Value::as_str)).and_then(|(tools, name)| real_tool_name(name, tools)) {
                let mut called = message.clone();
                called["params"]["name"] = Value::String(real.to_owned());
                unaliased = Some(called);
            }
            // Held to the sign-in it is sent under.
            if let Err(refused) = check_call(unaliased.as_ref().unwrap_or(message), tools.as_deref().map(Vec::as_slice), &remote_policy(plan, tokens.as_ref())) {
                return Exchanged::Refused(refused);
            }
        }
        let message = unaliased.as_ref().unwrap_or(message);
        if let Some(Shape { method: Shaped::Call, .. }) = &shape {
            called.sent_as = message.pointer("/params/name").and_then(Value::as_str).map(str::to_owned);
        }
        // NI-W6: a live signature or financial change waits on a member's
        // pre-flight yes that fits this very call, used once and told to the
        // record as used before the server hears anything; none fails
        // closed, nothing sent. From here on, however this ends (answered,
        // refused, timed out), its outward action says how ([`Guard`]).
        use crate::integrations::preflight::{mark, refused_unsent, Ended};
        let mut preflight: Option<crate::integrations::preflight::Guard> = None;
        if let (Some(Shape { method: Shaped::Call, .. }), true) = (&shape, crate::integrations::preflight::GATED.contains(&plan.integration.as_str())) {
            let tool = message.pointer("/params/name").and_then(Value::as_str).unwrap_or_default();
            let args = message.pointer("/params/arguments").cloned().unwrap_or(Value::Null);
            if let crate::integrations::preflight::Gate::Held(mut need) = crate::integrations::preflight::classify_remote(&plan.integration, tool, &args) {
                use crate::integrations::preflight::{self as pf, Recipients};
                let profile = pf::profile_of_token_key(&plan.token_key);
                // What the call leaves to its server's own record (an amount, a
                // payee, who signs) is read there first; a call no approval
                // could fit, or a record that does not say, spends nothing.
                if let Err(why) = self.preflight_reads(&key.0, plan, profile.as_ref(), &mut need, &args).await {
                    return Exchanged::Answer(run_cloud_guard::refused_answer(mcp_request_id(message), &pf::refusal(&need, &why)));
                }
                // A send that names no recipient is checked against the ones
                // it would really reach, read first; one that cannot be is
                // refused, nothing spent.
                let recipients = pf::recipients_of(&need, tool, &args);
                // No yes for it at all: refused without reading anything.
                let no_yes = match recipients {
                    Recipients::ReadFrom(_) => pf::any_candidate(&self.record, &key.0, &need).await.err(),
                    _ => None,
                };
                let checked = match recipients {
                    _ if no_yes.is_some() => Err(pf::refusal(&need, no_yes.as_deref().unwrap_or_default())),
                    Recipients::Named => Ok(args.clone()),
                    Recipients::Missing => Err(pf::refusal(&need, "the envelope names no recipient by email: name each one in `templateRoles[].email` (or `recipients.signers[].email`) so they can be checked against the approval")),
                    Recipients::Incomplete => Err(pf::refusal(&need, "a recipient has no email (an SMS or phone delivery) and cannot be checked against the approval: name every recipient by email")),
                    Recipients::ReadFrom(envelope) => {
                        let read = Box::pin(self.hub_read_tool_call(&key.0, &plan.integration, profile.as_ref(), "getEnvelope", serde_json::json!({ "envelopeId": envelope, "include": "recipients" }))).await;
                        // Every recipient of every kind (signers, carbon copies,
                        // editors...), each by email, with any the call names.
                        let emails = match &read {
                            Ok(answer) if !pf::mcp_answer_text(answer).1 => pf::read_recipients(&crate::integrations::docusign_envelopes::envelope_body(answer)),
                            _ => Err("the envelope's recipients could not be read".to_owned()),
                        };
                        match emails {
                            Ok(emails) => Ok(pf::with_recipients(&args, &emails)),
                            Err(why) => Err(pf::refusal(&need, &format!("{why} to check against the approval"))),
                        }
                    }
                };
                let bound = match checked {
                    Ok(bound) => bound,
                    Err(why) => return Exchanged::Answer(run_cloud_guard::refused_answer(mcp_request_id(message), &why)),
                };
                match pf::claim(&self.record, &key.0, need, profile.as_ref(), pf::Call::Remote(&bound)).await {
                    Ok(claimed) => preflight = Some(crate::integrations::preflight::Guard::new(&self.record, claimed)),
                    Err(why) => return Exchanged::Answer(run_cloud_guard::refused_answer(mcp_request_id(message), &why)),
                }
            }
        }
        // An email or invite sent as the member through a hosted mail or
        // calendar server (NI-W5): held to a draft the member approved, its
        // arguments that draft's, its yes spent once right before it
        // leaves; refused without one. Settled from the answer below.
        let mut outward_settle: Option<outward_email_cal::Settling> = None;
        let mut approved: Option<ApprovedOutwardDraft> = None;
        let gated_message: Value;
        let message = match &shape {
            Some(Shape { method: Shaped::Call, .. }) if outward_email_cal::mail_or_calendar_server(&plan.url) => {
                match Box::pin(self.outward_gate(&key.0, &plan.integration, &plan.token_key, tools.as_deref().map(Vec::as_slice), message)).await {
                    Ok(outward_email_cal::McpGate::Open) => message,
                    Ok(outward_email_cal::McpGate::Stripped(stripped)) => {
                        gated_message = stripped;
                        &gated_message
                    }
                    Ok(outward_email_cal::McpGate::Outward(gated)) => {
                        gated_message = gated.message;
                        approved = Some(gated.approved);
                        &gated_message
                    }
                    Err(why) => return Exchanged::Answer(refused_unsent(&mut preflight, outward_email_cal::refused_answer(mcp_request_id(message), &why))),
                }
            }
            _ => message,
        };
        // Run Cloud's billing guard ([`run_cloud_guard`]): an upload checked
        // before anything is billed or sent, a simulator another thread owns
        // warned of, and what it says carried on the call's result.
        let guarded = (plan.integration == run_cloud_guard::INTEGRATION && matches!(&shape, Some(Shape { method: Shaped::Call, .. }))).then(|| {
            let tool = message.pointer("/params/name").and_then(Value::as_str).unwrap_or_default().to_owned();
            let args = message.pointer("/params/arguments").cloned().unwrap_or(Value::Null);
            (tool, args)
        });
        let mut guard_notes: Vec<String> = Vec::new();
        if let Some((tool, args)) = &guarded {
            let before = self.run_cloud.lock().unwrap_or_else(std::sync::PoisonError::into_inner).before_call(&self.run_cloud_config, key.0.as_str(), key.1.as_str(), tool, args, now_ms());
            match before {
                run_cloud_guard::Before::Refuse(why) => return Exchanged::Answer(refused_unsent(&mut preflight, run_cloud_guard::refused_answer(mcp_request_id(message), &why))),
                run_cloud_guard::Before::Go(notes) => guard_notes = notes,
            }
        }
        // An approved draft's yes is good once, and a session the server let
        // go of would lose it: the session is asked after first (a `ping`),
        // and the yes spent only once the server answers in it. One gone is
        // opened again by its caller, which sends the same call, its yes
        // still good.
        if let Some(approved) = approved {
            if session.is_some() {
                let mut pinged = self.ping_remote(plan, &transport, session.as_deref(), protocol.as_deref(), bearer.as_deref(), deadline).await;
                if plan.auth.signs_in && pinged.as_ref().is_ok_and(crate::remote_mcp::McpPosted::unauthorized) {
                    let fresh = match self.fresh_tokens(&store, &transport, plan, Some(bearer.as_deref().unwrap_or_default())).await {
                        Ok(fresh) => fresh,
                        Err(refused) => return Exchanged::Refused(refused),
                    };
                    // Held to the renewed sign-in, as a call sent again is.
                    if let Err(refused) = check_call(message, tools.as_deref().map(Vec::as_slice), &remote_policy(plan, Some(&fresh))) {
                        return Exchanged::Refused(refused);
                    }
                    secrets.extend(fresh.secrets());
                    bearer = Some(fresh.access_token.clone());
                    tokens = Some(fresh);
                    pinged = self.ping_remote(plan, &transport, session.as_deref(), protocol.as_deref(), bearer.as_deref(), deadline).await;
                }
                match pinged {
                    Err(_) => return Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY)),
                    Ok(pinged) if pinged.unauthorized() => return Exchanged::Refused((MCP_ACCESS_DENIED, SIGNED_OUT)),
                    // A `400` too: how MCP's own SDK servers answer a session
                    // they no longer know.
                    Ok(pinged) if pinged.session_gone() || pinged.status == 400 => {
                        self.state().remote.remove(key);
                        return Exchanged::Gone;
                    }
                    // Any answer at all, an error (`ping` unknown) too.
                    Ok(_) => {}
                }
            }
            match self.claim_outward(approved).await {
                Ok(settle) => outward_settle = Some(settle),
                Err(why) => return Exchanged::Answer(outward_email_cal::refused_answer(mcp_request_id(message), &why)),
            }
        }
        // Any attempt of this message whose elicitation was raised as an
        // owner's ask ([`Elicitor::elicited`]).
        let elicited = std::sync::atomic::AtomicBool::new(false);
        let post = |bearer: Option<String>, secrets: Vec<String>| {
            let (transport, url, session, protocol) = (transport.clone(), plan.url.clone(), session.clone(), protocol.clone());
            let elicitor = Elicitor { hub: self, key: key.clone(), plan: plan.clone(), secrets: Mutex::new(secrets), deadline, transport: transport.clone(), elicited: &elicited };
            async move {
                let posted = crate::remote_mcp::mcp_post_answering(&transport, &url, plan.auth.credential(bearer.as_deref()), &plan.headers, session.as_deref(), protocol.as_deref(), message, MCP_PROXY_REPLY_MOST, &elicitor).await;
                // A sign-in renewed to answer an elicitation is scrubbed
                // from what the server says too.
                (posted, elicitor.secrets.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner))
            }
        };
        // One of MCP's own lists (idempotent, read-only) is hedged within its
        // list window ([`hedged_list`]): an attempt that failed in passing
        // (a timeout, a network or TLS failure, a `429` or `5xx`) is sent once
        // more, and one still unanswered at its attempt's time is kept while a
        // second goes beside it, the first answer taken; never once the server
        // asked its owner something in it. Nothing else is ever sent twice but
        // on a `401`, below.
        let listing = message.get("method").and_then(Value::as_str).is_some_and(|method| pill_proto::MCP_ANY_TIME_LISTS.contains(&method));
        let attempt_time = self.remote_list_attempt_timeout();
        let backoff = REMOTE_LIST_RETRY_BACKOFF.min(attempt_time / 10);
        let started = Instant::now();
        let list_deadline = (started + list_window(attempt_time, backoff)).min(deadline);
        let left = |until: Instant| until.saturating_duration_since(Instant::now());
        let failed = |attempt: u32, retrying: bool, why: &str| log_remote_failure(&plan.integration, message, Some(attempt), retrying, started.elapsed(), crate::remote_mcp::PostFailure::of(why).kind());
        // An attempt held to the list window.
        let within_window = |bearer: Option<String>, secrets: Vec<String>| {
            let sending = post(bearer, secrets.clone());
            async move { tokio::time::timeout(left(list_deadline), sending).await.unwrap_or_else(|_| (Err(LIST_ATTEMPT_TIMED_OUT.to_owned()), secrets)) }
        };
        let error_of = |sent: &(Result<crate::remote_mcp::McpPosted, String>, Vec<String>)| sent.0.as_ref().err().cloned();
        // What it came to, and how many times it was sent.
        let (mut posted, seen, sends) = if !listing {
            let sent = post(bearer.clone(), secrets.clone()).await;
            if let Err(why) = &sent.0 {
                failed(1, false, why);
            }
            (sent.0, sent.1, 1u32)
        } else {
            let hedge = Hedge { attempt_time, backoff, deadline: list_deadline };
            let ((sent, seen), sends) = hedged_list(hedge, || post(bearer.clone(), secrets.clone()), error_of, || (Err(LIST_ATTEMPT_TIMED_OUT.to_owned()), secrets.clone()), &failed, || !elicited.load(Ordering::SeqCst)).await;
            (sent, seen, sends)
        };
        secrets = seen;
        // Refused its token: renewed once (once at a time), held to the
        // renewed sign-in's policy (a renewal can grant more or less), and
        // only then tried once more.
        if plan.auth.signs_in && posted.as_ref().is_ok_and(crate::remote_mcp::McpPosted::unauthorized) {
            let used = tokens.as_ref().map(|tokens| tokens.access_token.clone()).unwrap_or_default();
            match self.fresh_tokens(&store, &transport, plan, Some(&used)).await {
                Ok(fresh) => {
                    secrets.extend(fresh.secrets());
                    if let Some(Shape { method: Shaped::Call, .. }) = &shape {
                        if let Err(refused) = check_call(message, tools.as_deref().map(Vec::as_slice), &remote_policy(plan, Some(&fresh))) {
                            // Refused its token, then held under the renewed one: never sent.
                            mark(&mut preflight, Ended::NotSent);
                            not_sent(outward_settle.take(), "the renewed sign-in does not allow it").await;
                            return Exchanged::Refused(refused);
                        }
                    }
                    // A list's, still within its window.
                    let (again, seen) = if listing { within_window(Some(fresh.access_token.clone()), secrets.clone()).await } else { post(Some(fresh.access_token.clone()), secrets.clone()).await };
                    if let Err(why) = &again {
                        failed(sends + 1, false, why);
                    }
                    (posted, secrets) = (again, seen);
                    tokens = Some(fresh);
                }
                Err(refused) => {
                    // Refused its token and no renewed one: never acted on.
                    mark(&mut preflight, Ended::NotSent);
                    not_sent(outward_settle.take(), "its sign-in was refused").await;
                    return Exchanged::Refused(refused);
                }
            }
        }
        let posted = match posted {
            Ok(posted) => posted,
            // It may have left: the guard keeps its outcome unknown.
            Err(_) => {
                // It may have reached the server: said unconfirmed.
                if let Some(settle) = outward_settle.take() {
                    Box::pin(settle.finish(None)).await;
                }
                return Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY));
            }
        };
        if posted.unauthorized() {
            mark(&mut preflight, Ended::NotSent);
            not_sent(outward_settle.take(), "its sign-in was refused").await;
            return Exchanged::Refused((MCP_ACCESS_DENIED, SIGNED_OUT));
        }
        if posted.session_gone() {
            not_sent(outward_settle.take(), "its session with the server had ended").await;
            if session.is_some() {
                // The server never took it; the harness opens a new session
                // and calls again, which needs a new yes.
                mark(&mut preflight, Ended::SessionGone);
                self.state().remote.remove(key);
                return Exchanged::Gone;
            }
            mark(&mut preflight, Ended::NotSent);
            return Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY));
        }
        // A policy made from the token the answer came under.
        let shape = shape.map(|shape| Shape { policy: remote_policy(plan, tokens.as_ref()), ..shape });
        for mut notice in posted.notices.into_iter().take(NOTICES_PER_SECOND as usize) {
            crate::remote_mcp::scrub_secrets(&mut notice, &secrets);
            let frame = HubFrame::McpProxyServerNotice(McpProxyServerNotice { thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message: notice });
            if let Some(text) = fitting(&frame) {
                self.outbox.send_text(caller, text);
            }
        }
        let request = mcp_request_id(message).cloned();
        let answer = request.as_ref().and_then(|id| posted.answers.into_iter().find(|answer| answer.get("id") == Some(id)));
        // A Run Cloud simulator's signed viewer, before `shape_answer` strips
        // `_meta` from the answer the caller (and its model) reads: held
        // apart, in memory alone, for the hub's own live view.
        if guarded.is_some() {
            called.viewer_url = answer.as_ref().and_then(run_cloud_viewer_in).map(Zeroizing::new);
        }
        let shaped_answer = match (answer, shape) {
            (Some(answer), Some(shape)) => Some(shape_answer(&shape, answer)),
            (Some(answer), None) => Some((answer, None)),
            (None, _) => None,
        };
        let listed = match &shaped_answer {
            Some((_, Some((paged, given)))) => {
                let held = if *paged { self.state().remote.get(key).and_then(|bound| bound.tools.clone()) } else { None };
                Some(kept_tools(held.as_deref().map(Vec::as_slice), given.clone()))
            }
            _ => None,
        };
        {
            let mut state = self.state();
            if let Some(bound) = state.remote.get_mut(key) {
                bound.last = Instant::now();
                if opening {
                    bound.mcp_session = posted.session_id.clone();
                    bound.protocol = shaped_answer.as_ref().and_then(|(answer, _)| answer.pointer("/result/protocolVersion")).and_then(Value::as_str).filter(|version| version.len() <= 32 && version.bytes().all(|b| b.is_ascii_graphic())).map(str::to_owned);
                    bound.tools = None;
                } else if let Some(session) = &posted.session_id {
                    bound.mcp_session = Some(session.clone());
                }
                if let Some(listed) = listed {
                    bound.tools = Some(listed);
                }
            }
        }
        if let Some(settle) = outward_settle.take() {
            Box::pin(settle.finish(shaped_answer.as_ref().map(|(answer, _)| answer))).await;
        }
        match shaped_answer {
            Some((mut answer, _)) => {
                if let Some((tool, args)) = &guarded {
                    let mut notes = guard_notes;
                    notes.extend(self.run_cloud.lock().unwrap_or_else(std::sync::PoisonError::into_inner).after_call(key.0.as_str(), key.1.as_str(), tool, args, answer.get("result"), now_ms()));
                    if let Some(result) = answer.get_mut("result") {
                        run_cloud_guard::annotate(result, &notes);
                    }
                }
                crate::remote_mcp::scrub_secrets(&mut answer, &secrets);
                // Its opening: the manifest's safety notes go with the
                // server's own instructions, once those are scrubbed.
                if opening {
                    self.attach_safety_notes(&plan.integration, &mut answer);
                }
                if let Some(guard) = preflight.take() {
                    self.preflight_answered(guard, &answer).await;
                }
                Exchanged::Answer(answer)
            }
            // Sent, and nothing came back: the guard keeps its outcome unknown.
            None => Exchanged::Nothing,
        }
    }

    /// What a held call to a hosted finance or signature server leaves to
    /// that server's own record, read before its approval is checked
    /// ([`crate::integrations::preflight::hosted`]): nothing is read for a
    /// thread with no unused yes, nor for a call none could fit.
    async fn preflight_reads(&self, thread: &ThreadId, plan: &RemotePlan, profile: Option<&pill_proto::IntegrationProfileId>, need: &mut crate::integrations::preflight::Need, args: &Value) -> Result<(), String> {
        use crate::integrations::preflight::{self as pf, hosted};
        if need.hosted.is_none() {
            return Ok(());
        }
        // Whether it could fit at all, before anything of the thread's is looked at.
        let any = hosted::first_reads(need, args, &[])?;
        pf::any_candidate(&self.record, thread, need).await?;
        let reads = if any.is_empty() { hosted::first_reads(need, args, &pf::candidate_signers(&self.record, thread, need).await)? } else { any };
        for read in &reads {
            let answer = Box::pin(self.hub_read_tool_call(thread, &plan.integration, profile, read.tool, read.args.clone())).await;
            match &answer {
                // A document's text is read from the answer whole: the first
                // record in it would hide what stands beside it.
                Ok(answer) if !pf::mcp_answer_text(answer).1 && read.kind == hosted::provider::Kind::DocumentContent => hosted::learn(need, read, answer.get("result").unwrap_or(&Value::Null))?,
                Ok(answer) if !pf::mcp_answer_text(answer).1 => hosted::learn(need, read, &crate::integrations::docusign_envelopes::envelope_body(answer))?,
                _ => return Err(format!("what it acts on could not be read (`{}`) to check against the approval", read.tool)),
            }
        }
        // The document that goes out says what the pinned revision does, as
        // the hub keeps it: a plain text, which the member is shown as it is.
        if need.integration == pf::PANDADOC && need.dispatch {
            let way = self.way.get().and_then(Weak::upgrade).ok_or("the hub is still starting: call again")?;
            Box::pin(pf::resolve_pinned_deliverables(&way, thread, need)).await?;
        }
        Ok(())
    }

    /// Whether a hosted server still holds `session`: a `ping` in it, under
    /// the sign-in a call would go with, waited for within `deadline` and at
    /// most [`PING_WAIT`].
    async fn ping_remote(&self, plan: &RemotePlan, transport: &SharedTransport, session: Option<&str>, protocol: Option<&str>, bearer: Option<&str>, deadline: Instant) -> Result<crate::remote_mcp::McpPosted, String> {
        let message = ping_message(format!("pill-hub-{}", self.id("ping")));
        let started = Instant::now();
        let wait = PING_WAIT.min(deadline.saturating_duration_since(started));
        let asked = crate::remote_mcp::mcp_post(transport, &plan.url, plan.auth.credential(bearer), &plan.headers, session, protocol, &message, MCP_PROXY_REPLY_MOST);
        let pinged = tokio::time::timeout(wait, asked).await.unwrap_or_else(|_| Err(LIST_ATTEMPT_TIMED_OUT.to_owned()));
        let why = match pinged {
            Ok(pinged) => return Ok(pinged),
            Err(why) => why,
        };
        match crate::remote_mcp::PostFailure::of(&why) {
            // Said of the session, not a failure to reach it: `405` by one
            // that takes no `ping`, `400` by one that may not know it (its
            // caller tells them apart).
            crate::remote_mcp::PostFailure::Status(status @ (400 | 405)) => Ok(crate::remote_mcp::McpPosted { status, ..Default::default() }),
            failure => {
                log_remote_failure(&plan.integration, &message, Some(1), false, started.elapsed(), failure.kind());
                Err(why)
            }
        }
    }

    /// A held call's answer (NI-W6): its outward action brought up to date
    /// with the provider's ids and how it ended, and an envelope sent for
    /// signing followed from now.
    /// A send of a draft whose answer leaves its envelope's id out is
    /// followed by the id the call itself named.
    async fn preflight_answered(&self, guard: crate::integrations::preflight::Guard, answer: &Value) {
        use crate::integrations::preflight;
        let Some(claimed) = guard.claimed().cloned() else { return };
        let (text, failed) = preflight::mcp_answer_text(answer);
        let extracted = preflight::extract_for(&claimed.need, &text);
        let ended = preflight::answered(&claimed.need, &text, failed);
        let outward = guard.finish(&extracted, ended).await;
        if failed || !claimed.need.track_envelope {
            return;
        }
        let envelope_id = extracted.envelope_id.clone().or_else(|| claimed.called_envelope());
        let (Some(envelope_id), Some(envelopes)) = (envelope_id, self.envelopes.get().and_then(Weak::upgrade)) else { return };
        envelopes.track(&claimed, &envelope_id, extracted.status.as_deref(), outward, self.record.now());
    }

    /// Run Cloud's simulators left untouched past their heartbeat
    /// ([`run_cloud_guard::Ledger::due`]): every session the owning thread
    /// holds with that profile's Run Cloud server is told, as a hosted
    /// server's own message (`notifications/message`), once per interval
    /// each. The thread's next call there says it too.
    fn remind_run_cloud(&self) {
        let due = {
            let mut ledger = self.run_cloud.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if ledger.is_empty() {
                return;
            }
            ledger.due(now_ms())
        };
        if due.is_empty() {
            return;
        }
        let mut sends: Vec<(NodeId, HubFrame)> = Vec::new();
        {
            let state = self.state();
            for reminder in &due {
                let notice = run_cloud_guard::reminder_notice(reminder);
                for (key, bound) in state.remote.iter().filter(|(key, bound)| key.0.as_str() == reminder.thread && key.1.as_str() == reminder.profile && bound.plan.integration == run_cloud_guard::INTEGRATION) {
                    sends.push((bound.caller.clone(), HubFrame::McpProxyServerNotice(McpProxyServerNotice { thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message: notice.clone() })));
                }
            }
        }
        for (caller, frame) in sends {
            if let Some(text) = fitting(&frame) {
                self.outbox.send_text(&caller, text);
            }
        }
    }

    /// One tool call to a remote-MCP integration for a thread, made by the
    /// hub itself (NI-P4: a metered session's stop, `stop_simulator`): in
    /// the thread's own session with the server where one is held, else in
    /// one the hub opens for the call alone and ends after, under `plan`
    /// (or one worked out from the catalog and the profile). The answer,
    /// scrubbed of the sign-in as every call's is.
    pub async fn session_tool_call(&self, thread: &ThreadId, integration: &str, profile: Option<&pill_proto::IntegrationProfileId>, plan: Option<RemotePlan>, tool: &str, arguments: Value) -> Result<Value, String> {
        self.hub_tool_call(thread, integration, profile, plan, tool, arguments, false).await.map(|(answer, _)| answer)
    }

    /// [`McpHub::session_tool_call`], with the signed simulator viewer a Run
    /// Cloud answer carried in its `_meta` ([`run_cloud_viewer_in`]), taken
    /// before `_meta` is stripped from the answer: the hub's own ask for a
    /// live view again (`get_simulator`,
    /// [`crate::integrations::sessions::Sessions::refresh_live_view_url`]).
    pub async fn session_tool_call_with_live_url(&self, thread: &ThreadId, integration: &str, profile: Option<&pill_proto::IntegrationProfileId>, plan: Option<RemotePlan>, tool: &str, arguments: Value) -> Result<(Value, Option<Zeroizing<String>>), String> {
        self.hub_tool_call(thread, integration, profile, plan, tool, arguments, false).await
    }

    /// A read the hub makes itself for a thread (NI-W6: a DocuSign
    /// envelope's status, `getEnvelope`): as [`McpHub::session_tool_call`],
    /// but in the thread's session at any level it holds, Read-only
    /// included, else in one of the hub's own. Its answer scrubbed of the
    /// sign-in as every call's is; held to the tools the session lists.
    ///
    /// DocuSign's Read-only sign-in has no eSignature permission, so its
    /// envelopes are never read in a Read-only session.
    pub async fn hub_read_tool_call(&self, thread: &ThreadId, integration: &str, profile: Option<&pill_proto::IntegrationProfileId>, tool: &str, arguments: Value) -> Result<Value, String> {
        let any_tier = integration != crate::integrations::preflight::DOCUSIGN;
        self.hub_tool_call(thread, integration, profile, None, tool, arguments, any_tier).await.map(|(answer, _)| answer)
    }

    /// The one way the hub makes a thread's tool call itself, behind
    /// [`McpHub::session_tool_call`], its live-view kin and
    /// [`McpHub::hub_read_tool_call`]: the answer, and the signed simulator
    /// viewer it carried, if any. `any_tier` takes the thread's session at
    /// Read-only too: a read's alone.
    ///
    /// In the thread's own open session with the server where there is one;
    /// where there is none, or that one ended under the call, in one the hub
    /// opens for it.
    #[allow(clippy::too_many_arguments)]
    async fn hub_tool_call(&self, thread: &ThreadId, integration: &str, profile: Option<&pill_proto::IntegrationProfileId>, plan: Option<RemotePlan>, tool: &str, arguments: Value, any_tier: bool) -> Result<(Value, Option<Zeroizing<String>>), String> {
        // The thread's own session with the server, only under the very
        // sign-in the session was started with: another profile's (another
        // organization's) or a Read-only binding would stop nothing (a read
        // goes at any level). Nor one opened under other fixed headers than
        // `plan`'s, where one is given: its server may list other tools
        // under those.
        let token_key = crate::remote_mcp::token_key(integration, profile.map(|p| p.as_str()));
        let plan = plan.filter(|plan| plan.token_key == token_key);
        let same_headers = |bound: &RemotePlan| plan.as_ref().is_none_or(|plan| plan.headers == bound.headers);
        // Never another call's own, which ends with that call.
        let held = self
            .state()
            .remote
            .iter()
            .find(|(key, bound)| !bound.hub_owned && key.0 == *thread && bound.plan.integration == integration && bound.plan.token_key == token_key && (any_tier || bound.plan.tier != CapabilityTier::ReadOnly) && same_headers(&bound.plan))
            .map(|(key, bound)| (key.clone(), bound.plan.clone(), bound.caller.clone()));
        if let Some((key, plan, caller)) = held {
            if let Some(done) = self.hub_call_in(&key, &plan, &caller, tool, &arguments).await? {
                return Ok(done);
            }
            // The thread's session ended under the call, which its server
            // never took: made once more, in a session of the hub's own.
        }
        let plan = match plan {
            Some(plan) => plan,
            None => self.plan_for(integration, profile).await?,
        };
        let server = integration_server_id(integration, profile.map_or(integration, |p| p.as_str()));
        let (own, caller) = self.open_own_session(thread, server, &plan).await?;
        self.hub_call_in(&own.key, &plan, &caller, tool, &arguments).await?.ok_or_else(|| OWN_SESSION_GONE.to_owned())
    }

    /// A session of the hub's own with a hosted server, opened for one call
    /// of `thread`'s ([`McpHub::hub_tool_call`]) and let go as it is dropped,
    /// with the caller it goes under: no node.
    async fn open_own_session(&self, thread: &ThreadId, server: McpServerId, plan: &RemotePlan) -> Result<(OwnSession<'_>, NodeId), String> {
        let caller: NodeId = "nod_00000000000000000000000000".parse().map_err(|_| "no caller")?;
        let key: SessionKey = (thread.clone(), server, Some(format!("pill-hub-{}", self.id("session-call"))));
        self.state().remote.insert(key.clone(), RemoteBound { caller: caller.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: None, protocol: None, tools: None, initialized: None, hub_owned: true });
        // Let go however this ends: answered, failed or aborted.
        let own = OwnSession { hub: self, key };
        let open = serde_json::json!({ "jsonrpc": "2.0", "id": format!("pill-hub-{}", self.id("open")), "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "pill-hub", "version": env!("CARGO_PKG_VERSION") } } });
        match tokio::time::timeout(self.call_budget(), self.remote_exchange(&own.key, plan, &open, &caller)).await {
            Ok(Exchanged::Answer(_)) => {}
            Ok(Exchanged::Refused((_, why))) => return Err(why.to_owned()),
            _ => return Err(REMOTE_AWAY.to_owned()),
        }
        // Held to a notification's own time ([`McpHub::remote_budget`]): one
        // that hangs never takes the call's. Nor does one refused, or
        // answered with what is no MCP message: the call says itself where
        // its server is away. Only a session gone leaves nothing to call in.
        let initialized = serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        match tokio::time::timeout(self.remote_budget(&initialized), self.remote_exchange(&own.key, plan, &initialized, &caller)).await {
            Ok(Exchanged::Gone) => Err(OWN_SESSION_GONE.to_owned()),
            Ok(Exchanged::Refused(_) | Exchanged::Answer(_) | Exchanged::Nothing) | Err(_) => Ok((own, caller)),
        }
    }

    /// One tool call of the hub's own in the session `key` names
    /// ([`McpHub::hub_tool_call`]): its answer, with the signed simulator
    /// viewer it carried, if any; none where the session is gone, its server
    /// never having taken the call.
    async fn hub_call_in(&self, key: &SessionKey, plan: &RemotePlan, caller: &NodeId, tool: &str, arguments: &Value) -> Result<Option<(Value, Option<Zeroizing<String>>)>, String> {
        let call = serde_json::json!({ "jsonrpc": "2.0", "id": format!("pill-hub-{}", self.id("call")), "method": "tools/call", "params": { "name": tool, "arguments": arguments } });
        let mut called = Called::default();
        match tokio::time::timeout(self.call_budget(), self.remote_exchange_named(key, plan, &call, caller, &mut called)).await {
            Ok(Exchanged::Answer(answer)) => Ok(Some((answer, called.viewer_url.take()))),
            Ok(Exchanged::Gone) => Ok(None),
            Ok(Exchanged::Refused((_, why))) => Err(why.to_owned()),
            Ok(Exchanged::Nothing) => Err(NO_ANSWER.to_owned()),
            Err(_) => Err(TOO_SLOW.to_owned()),
        }
    }

    /// A remote-MCP integration's plan for a profile (or its connection),
    /// worked out from the catalog and the record: its address, sign-in
    /// and policy at `standard`, as a thread's turn would be given it.
    async fn plan_for(&self, integration: &str, profile: Option<&pill_proto::IntegrationProfileId>) -> Result<RemotePlan, String> {
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        let entry = catalog.get(integration).cloned().ok_or_else(|| format!("{integration} is not in the catalog"))?;
        let row = match profile {
            Some(id) => {
                let id = id.clone();
                self.record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.map_err(|err| err.to_string())?
            }
            None => None,
        };
        let provider = row.as_ref().and_then(|p| p.provider.as_deref());
        let fields = entry.kept_fields(row.as_ref());
        let endpoint = entry.remote_mcp_endpoints(provider, &fields)?.into_iter().next().ok_or_else(|| format!("{integration} names no server"))?;
        let auth = crate::integrations::remote_mcp_auth(&entry, provider)?;
        let token_key = crate::remote_mcp::token_key(integration, row.as_ref().map(|p| p.id.as_str()));
        Ok(RemotePlan { integration: integration.to_owned(), server_name: endpoint.name, url: endpoint.url, headers: endpoint.headers, token_key, tier: CapabilityTier::Standard, auth, tool_most: usize::MAX })
    }

    /// How a trigger's `mcp_poll` of a hosted server goes now: its server
    /// (the bundle's `server_id`, else the one there is) and its sign-in,
    /// under the very profile it was planned for. Read again at every poll,
    /// from the catalog and the record as they are: an integration switched
    /// off or disconnected, or a profile removed, is not called again,
    /// though the trigger is only stopped a moment later. What its place is
    /// given, and the level it calls at ([`McpPollRun::tier`]), are not
    /// worked out again here: the routines do, at each change of either, and
    /// stop or start it anew (`Worker::reconcile`).
    ///
    /// [`McpPollRun::tier`]: pill_proto::integrations_exec::McpPollRun::tier
    pub(crate) async fn poll_plan(&self, run: &pill_proto::wire::IntegrationTriggerRun) -> Result<RemotePlan, String> {
        let call = run.mcp.as_ref().ok_or("the trigger names no tool to call")?;
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        let entry = catalog.get(&run.integration_id).cloned().ok_or_else(|| format!("{} is not in the catalog", run.integration_id))?;
        if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp {
            return Err(format!("{} is no hosted MCP server", entry.name()));
        }
        let (integration, profile) = (run.integration_id.clone(), call.profile.clone());
        let (connected, row) = self
            .record
            .read(move |store| {
                let connected = store.all::<pill_proto::IntegrationConnectionRow>()?.into_iter().any(|c| c.integration_id == integration && c.enabled);
                let row = match profile {
                    Some(id) => store.find::<IntegrationProfileRow>(id.as_str())?.filter(|p| p.integration_id == integration),
                    None => None,
                };
                Ok((connected, row))
            })
            .await
            .map_err(|err| err.to_string())?;
        if !connected {
            return Err(format!("{} is not connected now, or is switched off", entry.name()));
        }
        if row.is_none() && (call.profile.is_some() || run.run.profile != pill_proto::integrations_exec::DEFAULT_PROFILE) {
            return Err(format!("{} has no profile `{}` now", entry.name(), run.run.profile));
        }
        crate::integrations::polled_server(&entry, row.as_ref(), call)
    }

    /// One op of a View's MCP adapter (Foundations F3 follow-up), run in a
    /// session of the View's own, never a thread's: opened for this call
    /// alone (`initialize` advertising no capability, so no elicitation),
    /// its tools listed, the tool held to the View's level and to the very
    /// input schema its adapter was approved with
    /// ([`pill_plugin::integration::canonical_sha256`], compared in constant
    /// time) before anything is called, then ended however it ends. A
    /// `remote_mcp` server is called by the hub under its profile's sign-in
    /// (`host` none), a `stdio_mcp` one on its hosting machine. An
    /// elicitation is declined at once, no Inbox Ask raised, and the call
    /// fails closed. Its result is scrubbed of the sign-in and of `_meta`;
    /// a lost compare-and-set (its adapter's `conflict`) is said as one.
    pub async fn view_adapter_call(&self, call: ViewMcpCall) -> Result<Value, ViewMcpError> {
        match call.host.clone() {
            None => {
                let plan = self.view_plan(&call).await.ok_or(ViewMcpError::NotRun)?;
                self.view_remote_call(plan, &call).await
            }
            Some(host) => self.view_host_call(&host, &call).await,
        }
    }

    /// A View's `remote_mcp` call's plan: its profile's server as the
    /// adapter's op names it, its sign-in, at the View's own level.
    async fn view_plan(&self, call: &ViewMcpCall) -> Option<RemotePlan> {
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        let entry = catalog.get(&call.integration).cloned()?;
        if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp {
            return None;
        }
        let row = match &call.profile {
            Some(id) => {
                let id = id.clone();
                Some(self.record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.ok()??)
            }
            None => None,
        };
        let provider = row.as_ref().and_then(|p| p.provider.as_deref());
        let fields = entry.kept_fields(row.as_ref());
        let endpoints = entry.remote_mcp_endpoints(provider, &fields).ok()?;
        let endpoint = crate::view_contracts::adapter::remote_endpoint(&endpoints, &call.server)?.clone();
        let auth = crate::integrations::remote_mcp_auth(&entry, provider).ok()?;
        let token_key = crate::remote_mcp::token_key(&call.integration, row.as_ref().map(|p| p.id.as_str()));
        Some(RemotePlan { integration: call.integration.clone(), server_name: endpoint.name, url: endpoint.url, headers: endpoint.headers, token_key, tier: call.tier, auth, tool_most: usize::MAX })
    }

    /// [`McpHub::view_adapter_call`] of a hosted server, under `plan`: the
    /// whole call within its deadline, its session opened, listed and its
    /// sign-in renewed within the earlier one ([`McpHub::view_deadlines`]),
    /// else nothing is called.
    async fn view_remote_call(&self, plan: RemotePlan, call: &ViewMcpCall) -> Result<Value, ViewMcpError> {
        let (deadline, opened_by) = self.view_deadlines();
        let lost = if call.writes { ViewMcpError::Ambiguous } else { ViewMcpError::NotRun };
        let before = |why: ViewPost| if why == ViewPost::RateLimited { ViewMcpError::RateLimited } else { ViewMcpError::NotRun };
        let transport = self.transport().ok_or(ViewMcpError::NotRun)?;
        // Renewed in a task of its own: past `opened_by` nothing is called,
        // and the renewal goes on, so a refresh token the server rotated is
        // kept ([`McpHub::renew_detached`]).
        let tokens = if plan.auth.signs_in { Some(self.renew_detached(&plan, None, opened_by).await.map_err(|_| ViewMcpError::NotRun)?) } else { None };
        let secrets = tokens.as_ref().map(RemoteMcpTokens::secrets).unwrap_or_default();
        let mut s = ViewRemote { hub: self, plan, transport, tokens, secrets, session: None, protocol: None, refuser: RefuseElicitation::default() };
        // Opened for this call alone, no capability advertised.
        let open = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-open", "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "pill-hub-view", "version": env!("CARGO_PKG_VERSION") } } });
        let posted = s.post(&open, MCP_PROXY_REPLY_MOST, opened_by, None, false).await.map_err(before)?;
        s.session = posted.session_id.clone();
        let opened = posted.answers.iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some("pill-view-open")).and_then(|answer| answer.get("result"));
        let Some(opened) = opened else { return Err(ViewMcpError::NotRun) };
        s.protocol = opened.get("protocolVersion").and_then(Value::as_str).filter(|v| v.len() <= 32 && v.bytes().all(|b| b.is_ascii_graphic())).map(str::to_owned);
        if s.elicited() {
            return Err(ViewMcpError::NotRun);
        }
        let _ = s.post(&serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), MCP_PROXY_REPLY_MOST, opened_by, None, false).await;
        // Its tools, every page within the hub's bounds.
        let mut given: Vec<Value> = Vec::new();
        let mut bytes = 0usize;
        let mut cursor: Option<Value> = None;
        for page in 0..HYDRATE_PAGES_MOST {
            let id = format!("pill-view-list-{page}");
            let params = cursor.as_ref().map_or_else(|| serde_json::json!({}), |cursor| serde_json::json!({ "cursor": cursor }));
            if tokio::time::Instant::now() >= opened_by {
                return Err(ViewMcpError::NotRun);
            }
            let listed = s.post(&serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params }), MCP_PROXY_REPLY_MOST, opened_by, None, false).await.map_err(before)?;
            if s.elicited() {
                return Err(ViewMcpError::NotRun);
            }
            let answer = listed.answers.iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some(id.as_str()));
            let Some(result) = answer.filter(|answer| answer.get("error").is_none()).and_then(|answer| answer.get("result")) else { return Err(ViewMcpError::NotRun) };
            let full = take_page(&mut given, &mut bytes, result);
            cursor = result.get("nextCursor").filter(|cursor| !cursor.is_null()).cloned();
            if cursor.is_none() || full {
                break;
            }
        }
        let tools = kept_tools(None, given);
        // Held to the View's level under the sign-in it goes with, and to
        // the input schema approved: else nothing is called.
        crate::remote_mcp::authorize_tool_call(&call.tool, &tools, &remote_policy(&s.plan, s.tokens.as_ref())).map_err(|_| ViewMcpError::NotRun)?;
        if !schema_pinned(&tools, &call.tool, &call.tool_schema_sha256) {
            return Err(ViewMcpError::NotRun);
        }
        // Opened and listed past its time: nothing is called.
        if tokio::time::Instant::now() >= opened_by {
            return Err(ViewMcpError::NotRun);
        }
        let message = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-call", "method": "tools/call", "params": { "name": call.tool, "arguments": Value::Object(call.args.clone()) } });
        let most = crate::view_contracts::adapter::ADAPTER_OUTPUT_MOST.min(MCP_PROXY_REPLY_MOST);
        let posted = match s.post(&message, most, deadline, Some((call.tool.as_str(), tools.as_slice())), call.writes).await {
            Ok(posted) => posted,
            Err(ViewPost::RateLimited) => return Err(ViewMcpError::RateLimited),
            Err(ViewPost::NotSent) => return Err(ViewMcpError::NotRun),
            Err(ViewPost::Lost) => return Err(lost),
        };
        // An elicitation at any stage: its server's word is never taken.
        if s.elicited() {
            return Err(lost);
        }
        let answer = posted.answers.into_iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some("pill-view-call"));
        let Some(mut answer) = answer else { return Err(lost) };
        crate::remote_mcp::scrub_secrets(&mut answer, &s.secrets);
        view_answer(answer, call, lost)
    }

    /// [`McpHub::view_adapter_call`] of a `stdio_mcp` server, on `host`:
    /// a session of the View's own there ([`State::view_sessions`]), its
    /// messages sent and answered as the hub's own listings are, closed on
    /// its host however the call ends.
    async fn view_host_call(&self, host: &NodeId, call: &ViewMcpCall) -> Result<Value, ViewMcpError> {
        let (deadline, opened_by) = self.view_deadlines();
        let lost = if call.writes { ViewMcpError::Ambiguous } else { ViewMcpError::NotRun };
        let left = |until: tokio::time::Instant| until.saturating_duration_since(tokio::time::Instant::now());
        if !self.wait_host_simple(host, self.host_reconnect_wait().min(left(opened_by))).await || self.cannot_hold(host, &call.integration).is_some() {
            return Err(ViewMcpError::NotRun);
        }
        let profile_key = call.profile.as_ref().map_or(call.connection_id.as_str(), |p| p.as_str());
        let server = match self.bridge().catalog.get(&call.integration) {
            Some(entry) => stdio_server_id(entry, &call.integration, profile_key, call.tier),
            None => integration_server_id(&call.integration, profile_key),
        };
        let key: SessionKey = (view_thread(), server, Some(format!("pill-view-{}", self.id("session"))));
        let elicited = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.state().view_sessions.insert(key.clone(), ViewSession { host: host.clone(), elicited: elicited.clone() });
        let _end = ViewHostEnd { hub: self, key: key.clone(), host: host.clone() };
        // A sign-in the hub keeps for it, on its machine before it is opened.
        match tokio::time::timeout_at(opened_by, self.sign_in_ready(&call.integration, call.profile.as_ref(), host)).await {
            Ok(Ok(())) => {}
            _ => return Err(ViewMcpError::NotRun),
        }
        let said = |elicited: &std::sync::atomic::AtomicBool| elicited.load(Ordering::SeqCst);
        let open = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-open", "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "pill-hub-view", "version": env!("CARGO_PKG_VERSION") } } });
        let opened = self.view_host_ask(host, &call.integration, &key, open, left(opened_by)).await.map_err(|_| ViewMcpError::NotRun)?;
        if opened.get("result").is_none() || said(&elicited) {
            return Err(ViewMcpError::NotRun);
        }
        let initialized = HubFrame::McpProxyReq(McpProxyReq { call_id: self.id("view-initialized"), thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message: serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), expects_reply: false });
        self.outbox.send(host, &initialized);
        let mut given: Vec<Value> = Vec::new();
        let mut bytes = 0usize;
        let mut cursor: Option<Value> = None;
        for page in 0..HYDRATE_PAGES_MOST {
            let params = cursor.as_ref().map_or_else(|| serde_json::json!({}), |cursor| serde_json::json!({ "cursor": cursor }));
            if left(opened_by).is_zero() {
                return Err(ViewMcpError::NotRun);
            }
            let listed = self.view_host_ask(host, &call.integration, &key, serde_json::json!({ "jsonrpc": "2.0", "id": format!("pill-view-list-{page}"), "method": "tools/list", "params": params }), left(opened_by)).await.map_err(|_| ViewMcpError::NotRun)?;
            if said(&elicited) {
                return Err(ViewMcpError::NotRun);
            }
            let Some(result) = listed.get("result").filter(|_| listed.get("error").is_none()) else { return Err(ViewMcpError::NotRun) };
            let full = take_page(&mut given, &mut bytes, result);
            cursor = result.get("nextCursor").filter(|cursor| !cursor.is_null()).cloned();
            if cursor.is_none() || full {
                break;
            }
        }
        let tools = kept_tools(None, given);
        crate::remote_mcp::authorize_tool_call(&call.tool, &tools, &stdio_policy(call.tier)).map_err(|_| ViewMcpError::NotRun)?;
        if !schema_pinned(&tools, &call.tool, &call.tool_schema_sha256) {
            return Err(ViewMcpError::NotRun);
        }
        if left(opened_by).is_zero() {
            return Err(ViewMcpError::NotRun);
        }
        let message = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-call", "method": "tools/call", "params": { "name": call.tool, "arguments": Value::Object(call.args.clone()) } });
        let answer = match self.view_host_ask(host, &call.integration, &key, message, left(deadline)).await {
            Ok(answer) => answer,
            Err(HostAsk::NotSent) => return Err(ViewMcpError::NotRun),
            Err(HostAsk::Lost) => return Err(lost),
        };
        if said(&elicited) {
            return Err(lost);
        }
        if serde_json::to_vec(&answer).map_or(usize::MAX, |bytes| bytes.len()) > crate::view_contracts::adapter::ADAPTER_OUTPUT_MOST {
            return Err(lost);
        }
        view_answer(answer, call, lost)
    }

    /// One request of a View's own session to its server on `host`, its
    /// answer waited for at most `wait`.
    async fn view_host_ask(&self, host: &NodeId, integration: &str, key: &SessionKey, message: Value, wait: Duration) -> Result<Value, HostAsk> {
        let id = self.id("view-ask");
        let (to, answer) = oneshot::channel();
        self.state().internal.insert(id.clone(), (host.clone(), to));
        let _asked = Asked { hub: self, id: id.clone() };
        let asked = HubFrame::McpProxyReq(McpProxyReq { call_id: id, thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message, expects_reply: true });
        if !serde_json::to_string(&asked).is_ok_and(|text| self.send_to_host(host, Some(integration), text)) {
            return Err(HostAsk::NotSent);
        }
        match tokio::time::timeout(wait, answer).await {
            Ok(Ok(McpProxyReply { message: Some(message), .. })) => Ok(message),
            _ => Err(HostAsk::Lost),
        }
    }

    /// One listing of `key`'s session's tools by the hub at a time: the
    /// first to take its lock lists, the rest find what it kept.
    fn one_listing(&self, key: &SessionKey) -> (Arc<tokio::sync::Mutex<()>>, Forget<'_>) {
        let lock = self.hydrating.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(key.clone()).or_default().clone();
        (lock, Forget { hub: self, key: key.clone() })
    }

    /// The tools of the session `req` is for, listed by the hub on `host`
    /// before the call is checked against them ([`McpHub::hydrate_host`]):
    /// the call held to the thread's calls under way first (its place
    /// counted while it waits), `permit` let go, and the wait bounded by the
    /// call's own budget ([`MCP_PROXY_CALL_TIMEOUT_MS`]) and ended at once by
    /// a cancel of it, a close of its session, its caller's link going or
    /// its server being taken away ([`Listed::Stopped`]: never sent).
    async fn list_for_call(&self, caller: &NodeId, req: &McpProxyReq, host: &NodeId, integration: Option<&str>, permit: Option<tokio::sync::OwnedSemaphorePermit>) -> Result<Arc<Vec<Value>>, Listed> {
        let key: SessionKey = (req.thread.clone(), req.server.clone(), req.session_id.clone());
        self.asked_for_call(caller, req, host, permit, self.hydrate_host(host, integration, &key)).await
    }

    /// Whether `host` still holds the session `req` is for
    /// ([`McpHub::ping_host`]), asked before an approved draft's yes is
    /// spent on it: waited for and stopped as [`McpHub::list_for_call`] is.
    async fn ping_for_call(&self, caller: &NodeId, req: &McpProxyReq, host: &NodeId, integration: Option<&str>, permit: Option<tokio::sync::OwnedSemaphorePermit>) -> Result<(), Listed> {
        let key: SessionKey = (req.thread.clone(), req.server.clone(), req.session_id.clone());
        self.asked_for_call(caller, req, host, permit, self.ping_host(host, integration, &key)).await
    }

    /// What the hub asks `host` for itself before `req` goes there
    /// (`asking`), held to the call's bounds and stopped with it
    /// ([`McpHub::list_for_call`]).
    async fn asked_for_call<T>(&self, caller: &NodeId, req: &McpProxyReq, host: &NodeId, permit: Option<tokio::sync::OwnedSemaphorePermit>, asking: impl std::future::Future<Output = Result<T, Hydrate>>) -> Result<T, Listed> {
        let slot = self.id("mcp-listing");
        let (stop, stopped) = oneshot::channel::<()>();
        {
            let mut state = self.state();
            if state.under_way(&req.thread) >= MCP_PROXY_PER_THREAD_MOST {
                return Err(Listed::Refused((MCP_BUSY, THREAD_BUSY)));
            }
            // Bounded per machine and in all, by sessions listed: the
            // session's own lock keeps one listing per session, so calls
            // waiting on one session's list count once, and a call joining a
            // session already being listed adds none.
            let mine = (host, &req.thread, &req.server, &req.session_id);
            let sessions: HashSet<_> = state.listing.values().map(|waiting| (&waiting.host, &waiting.thread, &waiting.server, &waiting.session_id)).collect();
            let on_host = sessions.iter().filter(|(at, ..)| *at == host).count();
            if !sessions.contains(&mine) && (sessions.len() >= LISTINGS_MOST || on_host >= LISTINGS_PER_HOST_MOST) {
                return Err(Listed::Refused((MCP_BUSY, LISTINGS_BUSY)));
            }
            state.listing.insert(
                slot.clone(),
                Listing { host: host.clone(), caller: caller.clone(), caller_call: req.call_id.clone(), thread: req.thread.clone(), server: req.server.clone(), session_id: req.session_id.clone(), request: mcp_request_id(&req.message).cloned(), _stop: stop },
            );
        }
        drop(permit);
        let budget = Duration::from_millis(self.call_budget_ms.load(Ordering::Relaxed));
        let listed = tokio::select! {
            listed = tokio::time::timeout(budget, asking) => Some(listed),
            _ = stopped => None,
        };
        // Still its own: not stopped meanwhile.
        let held = self.state().listing.remove(&slot).is_some();
        match listed {
            _ if !held => Err(Listed::Stopped),
            None => Err(Listed::Stopped),
            Some(Err(_)) => Err(Listed::Refused((MCP_HOST_OFFLINE, TOO_SLOW))),
            Some(Ok(Ok(got))) => Ok(got),
            Some(Ok(Err(Hydrate::Gone))) => Err(Listed::Gone),
            Some(Ok(Err(Hydrate::Refused(refused)))) => Err(Listed::Refused(refused)),
        }
    }

    /// A `ping` of `key`'s session on its host, its server started there to
    /// answer it ([`MCP_HUB_PING_ID`]): any JSON-RPC answer is proof a call
    /// would reach it; a session not held there is gone ([`Hydrate::Gone`]).
    async fn ping_host(&self, host: &NodeId, integration: Option<&str>, key: &SessionKey) -> Result<(), Hydrate> {
        let number = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let id = format!("mcp-ping-{number}");
        let (to, answer) = oneshot::channel();
        self.state().internal.insert(id.clone(), (host.clone(), to));
        let _asked = Asked { hub: self, id: id.clone() };
        let message = ping_message(format!("{MCP_HUB_PING_ID}{number}"));
        let asked = HubFrame::McpProxyReq(McpProxyReq { call_id: id, thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message, expects_reply: true });
        if !fitting(&asked).is_some_and(|text| self.send_to_host(host, integration, text)) {
            return Err(Hydrate::Refused(self.why_unsent(host, integration)));
        }
        match tokio::time::timeout(HOST_PING_WAIT, answer).await {
            Ok(Ok(McpProxyReply { message: Some(_), .. })) => Ok(()),
            Ok(Ok(McpProxyReply { error: Some(error), .. })) if error == MCP_SESSION_GONE => Err(Hydrate::Gone),
            Ok(Err(_)) => Err(Hydrate::Refused((MCP_HOST_OFFLINE, HOST_LEFT))),
            Ok(Ok(_)) | Err(_) => Err(Hydrate::Refused((MCP_HOST_OFFLINE, OUTWARD_NOT_STARTED))),
        }
    }

    /// A session's tools, listed by the hub itself on its host (a list a
    /// harness never asked for, or one the hub forgot: an idle sweep, a
    /// restart): every page up to [`HYDRATE_PAGES_MOST`], each waited for
    /// [`HYDRATE_PAGE_WAIT`], kept within [`TOOLS_KEPT_MOST`] and
    /// [`TOOLS_CACHE_BYTES_MOST`], one listing per session at once. A host
    /// that no longer holds the session says so ([`Hydrate::Gone`]): its
    /// caller opens it again and calls once more.
    async fn hydrate_host(&self, host: &NodeId, integration: Option<&str>, key: &SessionKey) -> Result<Arc<Vec<Value>>, Hydrate> {
        let (lock, _forget) = self.one_listing(key);
        let _one = lock.lock().await;
        if let Some(tools) = self.state().sessions.get(key).and_then(|bound| bound.tools.clone()) {
            return Ok(tools);
        }
        let mut given: Vec<Value> = Vec::new();
        let mut bytes = 0usize;
        let mut cursor: Option<Value> = None;
        let mut waited = false;
        for _ in 0..HYDRATE_PAGES_MOST {
            let id = self.id("mcp-list");
            let params = cursor.as_ref().map_or_else(|| serde_json::json!({}), |cursor| serde_json::json!({ "cursor": cursor }));
            let message = serde_json::json!({ "jsonrpc": "2.0", "id": format!("pill-hub-{id}"), "method": "tools/list", "params": params });
            let (to, mut answer) = oneshot::channel();
            self.state().internal.insert(id.clone(), (host.clone(), to));
            // Its wait let go (answered, timed out, or the listing dropped
            // by its caller's cancel): the entry goes with it.
            let _asked = Asked { hub: self, id: id.clone() };
            let asked = HubFrame::McpProxyReq(McpProxyReq { call_id: id.clone(), thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message, expects_reply: true });
            let Some(asked) = fitting(&asked) else { return Err(Hydrate::Refused((MCP_BUSY, TOO_LARGE))) };
            let mut sent = self.send_to_host(host, integration, asked.clone());
            // Never sent: asked once more where its host is back shortly.
            if !sent && !waited {
                waited = true;
                self.state().internal.remove(&id);
                if self.wait_host_simple(host, self.host_reconnect_wait()).await {
                    let (to, again) = oneshot::channel();
                    answer = again;
                    self.state().internal.insert(id.clone(), (host.clone(), to));
                    sent = self.send_to_host(host, integration, asked);
                }
            }
            if !sent {
                self.state().internal.remove(&id);
                return Err(Hydrate::Refused(self.why_unsent(host, integration)));
            }
            let reply = match tokio::time::timeout(HYDRATE_PAGE_WAIT, answer).await {
                Ok(Ok(reply)) => reply,
                Ok(Err(_)) => return Err(Hydrate::Refused((MCP_HOST_OFFLINE, HOST_LEFT))),
                Err(_) => {
                    self.state().internal.remove(&id);
                    return Err(Hydrate::Refused((MCP_HOST_OFFLINE, TOO_SLOW)));
                }
            };
            let page = match (reply.message, reply.error) {
                (None, Some(error)) if error == MCP_SESSION_GONE => return Err(Hydrate::Gone),
                (Some(message), _) => message,
                (None, _) => return Err(Hydrate::Refused((MCP_HOST_OFFLINE, NOT_LISTED))),
            };
            let Some(result) = page.get("result").filter(|_| page.get("error").is_none()) else { return Err(Hydrate::Refused((MCP_HOST_OFFLINE, NOT_LISTED))) };
            let full = take_page(&mut given, &mut bytes, result);
            cursor = result.get("nextCursor").filter(|cursor| !cursor.is_null()).cloned();
            if cursor.is_none() || full {
                break;
            }
        }
        let kept = kept_tools(None, given);
        if let Some(bound) = self.state().sessions.get_mut(key) {
            bound.tools = Some(kept.clone());
        }
        Ok(kept)
    }

    /// A hosted server's session's tools, listed by the hub itself (as
    /// [`McpHub::hydrate_host`]) under the session's own id and the sign-in
    /// it was called with, kept on the session.
    /// A `401` is renewed once, as a call's is ([`McpHub::fresh_tokens`]),
    /// before it is taken as signed out; the renewed sign-in is handed back
    /// with the list, so the call it was listed for is sent under it at
    /// once (#22611 N1). Each page is hedged as a harness's list is
    /// ([`hedged_list`]), within [`HYDRATE_PAGE_WAIT`]: a page that failed
    /// in passing or stalls past its attempt's time is sent once more.
    async fn hydrate_remote(&self, key: &SessionKey, plan: &RemotePlan, transport: &SharedTransport, session: Option<&str>, protocol: Option<&str>, bearer: Option<&str>) -> Result<(Arc<Vec<Value>>, Option<RemoteMcpTokens>), Hydrate> {
        let mut bearer: Option<String> = bearer.map(str::to_owned);
        let mut renewed: Option<RemoteMcpTokens> = None;
        let (lock, _forget) = self.one_listing(key);
        let _one = lock.lock().await;
        if let Some(tools) = self.state().remote.get(key).and_then(|bound| bound.tools.clone()) {
            return Ok((tools, None));
        }
        let mut given: Vec<Value> = Vec::new();
        let mut bytes = 0usize;
        let mut cursor: Option<Value> = None;
        for page in 0..HYDRATE_PAGES_MOST {
            let params = cursor.as_ref().map_or_else(|| serde_json::json!({}), |cursor| serde_json::json!({ "cursor": cursor }));
            let (mut posted, mut id) = self.hydrate_page(plan, transport, session, protocol, bearer.as_deref(), page, &params).await;
            if renewed.is_none() && plan.auth.signs_in && matches!(&posted, Ok(posted) if posted.unauthorized()) {
                let store = RemoteMcpTokenStore::new(self.keys.clone());
                let fresh = self.fresh_tokens(&store, transport, plan, Some(bearer.as_deref().unwrap_or_default())).await.map_err(Hydrate::Refused)?;
                bearer = Some(fresh.access_token.clone());
                renewed = Some(fresh);
                (posted, id) = self.hydrate_page(plan, transport, session, protocol, bearer.as_deref(), page, &params).await;
            }
            let Ok(posted) = posted else { return Err(Hydrate::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY))) };
            if posted.unauthorized() {
                return Err(Hydrate::Refused((MCP_ACCESS_DENIED, SIGNED_OUT)));
            }
            if posted.session_gone() {
                self.state().remote.remove(key);
                return Err(Hydrate::Gone);
            }
            // The answer to the very attempt taken, by its own id.
            let answer = posted.answers.into_iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some(id.as_str()));
            let Some(result) = answer.as_ref().filter(|answer| answer.get("error").is_none()).and_then(|answer| answer.get("result")) else { return Err(Hydrate::Refused((MCP_HOST_OFFLINE, NOT_LISTED))) };
            let full = take_page(&mut given, &mut bytes, result);
            cursor = result.get("nextCursor").filter(|cursor| !cursor.is_null()).cloned();
            if cursor.is_none() || full {
                break;
            }
        }
        let kept = kept_tools(None, given);
        if let Some(bound) = self.state().remote.get_mut(key) {
            bound.tools = Some(kept.clone());
        }
        Ok((kept, renewed))
    }

    /// One page of a hosted server's tools the hub lists itself
    /// ([`McpHub::hydrate_remote`]), hedged within [`HYDRATE_PAGE_WAIT`]
    /// ([`hedged_list`]): never an elicitation, so always sent again where
    /// a list may be. Each attempt goes under a JSON-RPC id of its own
    /// (`pill-hub-list-<page>-<n>`, [`McpHub::hub_list_attempts`]), never
    /// one a sibling or an earlier listing in the session used; what it came
    /// to, with the id of the attempt it is (empty: none answered in time).
    #[allow(clippy::too_many_arguments)]
    async fn hydrate_page(&self, plan: &RemotePlan, transport: &SharedTransport, session: Option<&str>, protocol: Option<&str>, bearer: Option<&str>, page: usize, params: &Value) -> (Result<crate::remote_mcp::McpPosted, String>, String) {
        let attempt_time = self.remote_list_attempt_timeout();
        let started = Instant::now();
        let hedge = Hedge { attempt_time, backoff: REMOTE_LIST_RETRY_BACKOFF.min(attempt_time / 10), deadline: started + HYDRATE_PAGE_WAIT };
        let send = || {
            let id = format!("pill-hub-list-{page}-{}", self.hub_list_attempts.fetch_add(1, Ordering::Relaxed).saturating_add(1));
            let message = serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params });
            async move { (crate::remote_mcp::mcp_post(transport, &plan.url, plan.auth.credential(bearer), &plan.headers, session, protocol, &message, MCP_PROXY_REPLY_MOST).await, id) }
        };
        // Only its method is logged ([`logged_method`]), never its id.
        let logged = serde_json::json!({ "method": "tools/list" });
        let failed = |attempt: u32, retrying: bool, why: &str| log_remote_failure(&plan.integration, &logged, Some(attempt), retrying, started.elapsed(), crate::remote_mcp::PostFailure::of(why).kind());
        let error = |sent: &(Result<crate::remote_mcp::McpPosted, String>, String)| sent.0.as_ref().err().cloned();
        let (posted, _sends) = hedged_list(hedge, send, error, || (Err(LIST_ATTEMPT_TIMED_OUT.to_owned()), String::new()), failed, || true).await;
        posted
    }

    /// A hosted server's sign-in, current: renewed (once at a time per
    /// sign-in, [`crate::remote_mcp::refresh_tokens`], its audience held to
    /// the server's) when it runs out within
    /// [`crate::remote_mcp::REFRESH_SKEW_MS`] or the server refused `stale`,
    /// and kept again only over the very one it renewed: one another call
    /// put in its place meanwhile (a renewal, a new sign-in) is read and
    /// used instead. A renewal the key store cannot keep is kept once more
    /// outright, so a rotated refresh token is never lost unsaid. Fails
    /// closed: none kept, or a renewal refused, is [`SIGNED_OUT`].
    async fn fresh_tokens(&self, store: &RemoteMcpTokenStore, transport: &SharedTransport, plan: &RemotePlan, stale: Option<&str>) -> Result<RemoteMcpTokens, Refusal> {
        self.renew(store, transport, plan, stale).await.map_err(|_| (MCP_ACCESS_DENIED, SIGNED_OUT))
    }

    /// A hosted server's sign-in kept under `token_key`, current, for a
    /// caller of the hub's own other than a proxied call (a Deliverable
    /// provider's, [`crate::deliverable_providers::hub_credentials`]): the
    /// same renewal as a call's ([`McpHub::fresh_tokens`]), under the same
    /// one-at-a-time lock per sign-in, so a rotated refresh token is never
    /// lost or renewed twice whoever asks. Signed in for every one of
    /// `urls`, else signed out. Never a token in its refusal.
    pub async fn fresh_sign_in(&self, token_key: &str, urls: &[&str], integration: &str, stale: Option<&str>) -> Result<RemoteMcpTokens, &'static str> {
        let transport = self.transport().ok_or(REMOTE_AWAY)?;
        let store = RemoteMcpTokenStore::new(self.keys.clone());
        self.renew_at(&store, &transport, token_key, urls, integration, stale).await.map_err(|_| SIGNED_OUT)
    }

    /// [`McpHub::fresh_tokens`], saying why one is not had: signed out
    /// (none kept, kept for another server, a renewal the server refused,
    /// a token for another audience) or away (the token endpoint did not
    /// answer as one: a 5xx, the network, a timeout, no JSON), in the
    /// token endpoint's own words. Read by the hub's health check
    /// ([`McpHub::probe_remote`]), which counts an away one as passing.
    async fn renew(&self, store: &RemoteMcpTokenStore, transport: &SharedTransport, plan: &RemotePlan, stale: Option<&str>) -> Result<RemoteMcpTokens, Renewal> {
        self.renew_at(store, transport, &plan.token_key, &[plan.url.as_str()], &plan.integration, stale).await
    }

    async fn renew_at(&self, store: &RemoteMcpTokenStore, transport: &SharedTransport, token_key: &str, urls: &[&str], integration: &str, stale: Option<&str>) -> Result<RemoteMcpTokens, Renewal> {
        let now = now_ms();
        let needs = |tokens: &RemoteMcpTokens| stale.is_some_and(|used| used == tokens.access_token) || tokens.expiring(now);
        // Every sign-in this gives back is held to the server the profile
        // names (every one of `urls`): one signed in for another server
        // (its region or environment changed since, or a sign-in for it put
        // in this one's place meanwhile, before the lock or while it
        // renewed) is signed out, never sent there.
        let here = |tokens: RemoteMcpTokens| {
            if urls.iter().all(|url| tokens.signed_in_for(url)) {
                Ok(tokens)
            } else {
                Err(Renewal::SignedOut("it is signed in for another server than the profile names".into()))
            }
        };
        // What is kept now, read again (a renewal let go for one put in its
        // place meanwhile), held as above.
        let kept_now = || store.load(token_key).ok_or_else(|| Renewal::SignedOut(NOT_SIGNED_IN.into())).and_then(|(tokens, _)| here(tokens));
        let tokens = kept_now()?;
        if !needs(&tokens) {
            return Ok(tokens);
        }
        let lock = self.refreshing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(token_key.to_owned()).or_default().clone();
        let _one = lock.lock().await;
        // Renewed meanwhile by another call: that one is used.
        let (tokens, version) = store.load(token_key).ok_or_else(|| Renewal::SignedOut(NOT_SIGNED_IN.into()))?;
        let tokens = here(tokens)?;
        if !needs(&tokens) {
            return Ok(tokens);
        }
        let Some(refresh) = tokens.refresh_token.clone() else {
            // Nothing to renew with: a token about to run out is tried as
            // it is; one refused is signed out.
            return if stale.is_some() { Err(Renewal::SignedOut("its token was refused, and nothing renews it".into())) } else { Ok(tokens) };
        };
        let renewed = crate::remote_mcp::refresh_tokens(transport, &tokens.client(), &refresh, &tokens.resource, &tokens.signed_in_scopes).await.map_err(|why| Renewal::of_refresh(&why))?;
        crate::remote_mcp::verify_token_audience(&renewed.access_token, &tokens.resource, &tokens.issuer, &tokens.token_audiences, tokens.allow_issuer_subdomain_audiences, tokens.allow_named_audiences).map_err(Renewal::SignedOut)?;
        let kept = tokens.renewed(renewed, now_ms());
        match store.save_if(token_key, &kept, version, now_ms()) {
            Ok(Some(_)) => Ok(kept),
            // Put in its place meanwhile (a new sign-in): that one is used,
            // this renewal let go; one for another server is signed out.
            Ok(None) => kept_now(),
            Err(err) => {
                eprintln!("pill-hub: a hosted MCP server's renewed sign-in ({}) could not be kept over the one it renewed: {err}; trying once more", integration);
                // Once more over what is kept now, never over a newer
                // sign-in that landed meanwhile, nor over one for another
                // server that carries the same access token.
                match store.load(token_key) {
                    Some((now_kept, now_version)) if urls.iter().all(|url| now_kept.signed_in_for(url)) && now_kept.access_token == tokens.access_token => match store.save_if(token_key, &kept, now_version, now_ms()) {
                        Ok(Some(_)) => Ok(kept),
                        Ok(None) => kept_now(),
                        Err(again) => {
                            eprintln!("pill-hub: a hosted MCP server's renewed sign-in ({}) could not be kept: {again}; used for this call alone, its next renewal may need the owner to sign in again", integration);
                            Ok(kept)
                        }
                    },
                    Some((newer, _)) => here(newer),
                    None => Err(Renewal::SignedOut(NOT_SIGNED_IN.into())),
                }
            }
        }
    }

    /// A hosted server's session ended on the server (`DELETE` with its
    /// session id), best-effort, off the caller's path. Its sign-in goes
    /// only where it was made for ([`RemoteMcpTokens::signed_in_for`]): a
    /// key kept since for another address (the profile's server moved) is
    /// never sent to this one, and the session is left to the server to
    /// let go.
    fn end_remote(&self, bound: RemoteBound) {
        if let Some(session) = bound.mcp_session {
            self.end_remote_session(bound.plan, session);
        }
    }

    /// [`Self::end_remote`] of the session a server gave the id `session`
    /// under `plan`: a trigger's too. Signed out since, nothing is sent.
    pub(crate) fn end_remote_session(&self, plan: RemotePlan, session: String) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let Some(transport) = self.transport() else { return };
        let store = RemoteMcpTokenStore::new(self.keys.clone());
        runtime.spawn(async move {
            let bearer = if plan.auth.signs_in {
                match store.load(&plan.token_key).filter(|(tokens, _)| tokens.signed_in_for(&plan.url)) {
                    Some((tokens, _)) => Some(tokens.access_token),
                    None => return,
                }
            } else {
                None
            };
            crate::remote_mcp::mcp_delete(&transport, &plan.url, plan.auth.credential(bearer.as_deref()), &plan.headers, &session).await;
        });
    }

    /// A hosted server's sign-in let go (its profile removed, its
    /// connection gone, its level lowered: Bridge 2): every session the hub
    /// holds with it under that sign-in ends here and on the server, and
    /// every message to it under way is stopped. The next call finds it
    /// signed out.
    pub fn forget_remote_sign_in(&self, token_key: &str) {
        let ended: Vec<RemoteBound> = {
            let mut state = self.state();
            let keys: Vec<SessionKey> = state.remote.iter().filter(|(_, bound)| bound.plan.token_key == token_key).map(|(key, _)| key.clone()).collect();
            let gone: Vec<(ThreadId, McpServerId)> = keys.iter().map(|(thread, server, _)| (thread.clone(), server.clone())).collect();
            state.abort_remote(|call| gone.iter().any(|(thread, server)| call.thread == *thread && call.server == *server));
            keys.into_iter().filter_map(|key| state.remote.remove(&key)).collect()
        };
        for bound in ended {
            self.end_remote(bound);
        }
    }

    /// A hosted server's elicitation (`elicitation/create`, read by
    /// [`crate::remote_mcp_elicit::read_request`]) answered by the owner: an
    /// ask on the asking thread, in Inbox, waited for at most three quarters
    /// of a call's time (the call itself waits on it, held open by its
    /// server), then withdrawn where nobody answered. A yes is told to the
    /// record as used before the server hears it, so it can no longer be
    /// taken back; one the record will not let be used is a no. What the
    /// server is told: [`crate::remote_mcp_elicit::reply_of`]. One that
    /// cannot be read, or asked, is declined, or cancelled, unasked.
    ///
    /// The ask is the member's who started the thread, else the owner's
    /// ([`McpHub::elicit_recipient`]), addressed to them (`to`): never a
    /// Hive's nor a parent thread's, so it reaches Inbox on a project's
    /// thread or a helper alike, and only they answer it. None to ask:
    /// cancelled. It is waited for until the call's own time
    /// (`deadline`) is all but out, keeping back [`ELICIT_REPLY_MARGIN`]
    /// (a quarter of a shorter call's) to tell the server and read the
    /// call's answer.
    /// The sources an elicitation's ask carries: the thread's (what it
    /// called this session), with the server's own integration when that
    /// bounds what Pill keeps (under no profile, which a purge of any of
    /// its profiles takes).
    fn elicit_sources(&self, thread: &ThreadId, plan: &RemotePlan, at: pill_proto::Millis) -> Vec<pill_proto::RetentionSource> {
        let had = self.transcripts.retention_sources(thread);
        let catalog = self.plugins.get().map_or(Known::BuiltIn, |plugins| plugins.for_agents());
        if !catalog.get(&plan.integration).is_some_and(|entry| entry.manifest.retention.is_some()) {
            return had;
        }
        let own = pill_proto::RetentionSource { integration_id: plan.integration.clone(), profile_id: None, at };
        pill_proto::merge_retention_sources(&had, &[own])
    }

    /// Tests only: [`Self::elicit_marking`], its mark let go.
    #[cfg(test)]
    async fn elicit(&self, thread: &ThreadId, plan: &RemotePlan, request: &Value, secrets: &[String], deadline: Instant) -> Value {
        self.elicit_marking(thread, plan, request, secrets, deadline, &std::sync::atomic::AtomicBool::new(false)).await
    }

    /// A hosted server's elicitation answered by the owner, as above, with
    /// `asked` set the moment its form is read, before anything is awaited,
    /// so no sibling attempt slips in while its recipient is looked up or
    /// its ask raised: a hedge meanwhile waits rather than asking twice.
    /// One declined unasked (a form that cannot be read) never sets it, and
    /// one cancelled unasked (no one to ask, no id to raise it under) lets
    /// it go again: those never stop a list being sent again
    /// ([`Elicitor::elicited`]). A raise that fails leaves it set: never a
    /// second ask.
    async fn elicit_marking(&self, thread: &ThreadId, plan: &RemotePlan, request: &Value, secrets: &[String], deadline: Instant, asked: &std::sync::atomic::AtomicBool) -> Value {
        use crate::remote_mcp_elicit::{raise_of, read_request, reply_of, response, Reply, APPROVE};
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let Ok(form) = read_request(request, secrets) else { return response(&id, &Reply::Decline) };
        // Marked before the first await: a hedge polling this attempt never
        // sees it unmarked while an ask may yet be raised.
        asked.store(true, Ordering::SeqCst);
        let unasked = || {
            asked.store(false, Ordering::SeqCst);
            response(&id, &Reply::Cancel)
        };
        let Some(to) = self.elicit_recipient(thread).await else { return unasked() };
        let mut raise = raise_of(thread, &form, &elicit_place(self, plan), &to);
        // What a retention-bound server asks, and what it is answered, is
        // its data: tagged with it (and with what the thread called), so it
        // goes with it, even on the thread's first call to that server.
        raise.retention_sources = self.elicit_sources(thread, plan, now_ms());
        // No id that is this boot's own to raise it under: never raised,
        // the server told `cancel` rather than an earlier boot's ask replayed.
        let Some(command) = elicit_command_id() else { return unasked() };
        let raised = self.record.hub(command, pill_proto::Command::AskRaise(raise)).await;
        let ask = match raised.map(|applied| applied.output) {
            Ok(pill_proto::Output::Raised { ask }) => ask.id,
            _ => return response(&id, &Reply::Cancel),
        };
        let (told, wait) = oneshot::channel();
        self.elicits.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(ask.to_string(), told);
        // However the wait ends (answered, past its time, the call stopped),
        // nothing is left waiting, nor the ask open.
        let mut open = OpenElicit { hub: self, ask: ask.clone(), settled: false };
        let read = |ask: pill_proto::AskId| async move { self.record.read(move |store| store.find::<pill_proto::Ask>(ask.as_str())).await.ok().flatten() };
        let settled_now = read(ask.clone()).await.is_some_and(|row| row.state != pill_proto::AskState::Open);
        if !settled_now {
            let margin = ELICIT_REPLY_MARGIN.min(self.call_budget() / 4);
            let _ = tokio::time::timeout_at(tokio::time::Instant::from_std(deadline.checked_sub(margin).unwrap_or(deadline)), wait).await;
        }
        let Some(row) = read(ask.clone()).await else { return response(&id, &Reply::Cancel) };
        if row.state == pill_proto::AskState::Open {
            return response(&id, &Reply::Cancel);
        }
        open.settled = true;
        let mut reply = reply_of(&form, &row);
        if matches!(reply, Reply::Accept(_)) {
            let used = pill_proto::Command::HubAnswerUsed(pill_proto::command::AnswerUse { ask: ask.clone(), part: APPROVE.to_owned(), draft: None, spend: None, last_message: None, unapplied: None });
            match self.record.hub(format!("answer-used:{ask}:{APPROVE}"), used).await.map(|applied| applied.output) {
                Ok(pill_proto::Output::AnswerUsed) => {}
                // A yes the record will not let be used is a no to the
                // server, and nothing waits on the ask any more: one asked
                // again is withdrawn, one left answered is said unused to
                // its member, as the wait's end does ([`OpenElicit`]).
                // Defensive: an elicitation's ask has one approve part, and
                // its fields, if any, are shown only on a yes (never `on`).
                // With fields the parts go `together`, but `reply_of` gives
                // `Accept` only once every required one is answered, so
                // neither asked again nor "the parts go together" can
                // refuse this use; only a record error, or its thread
                // removed, gets here.
                _ => {
                    reply = Reply::Decline;
                    open.settled = false;
                }
            }
        }
        response(&id, &reply)
    }

    /// Who answers a hosted server's elicitation on `thread`: the member
    /// who started it while still one, else the workspace's owner (the one
    /// with the lowest id, as `integrations::setup_thread_owner` finds
    /// them). None: no one to ask.
    async fn elicit_recipient(&self, thread: &ThreadId) -> Option<pill_proto::MemberId> {
        let id = thread.clone();
        let found = self
            .record
            .read(move |store| {
                let members = store.all::<pill_proto::Member>()?;
                let live = |member: &pill_proto::MemberId| members.iter().any(|row| &row.id == member && !row.revoked);
                let started = store.find::<Thread>(id.as_str())?.and_then(|row| match row.origin {
                    pill_proto::ThreadOrigin::Member { member } => Some(member),
                    _ => None,
                });
                if let Some(member) = started.filter(|member| live(member)) {
                    return Ok(Some(member));
                }
                Ok(members.iter().filter(|row| row.role == pill_proto::MemberRole::Owner && !row.revoked).map(|row| row.id.clone()).min_by(|a, b| a.as_str().cmp(b.as_str())))
            })
            .await;
        found.ok().flatten()
    }

    /// How long a hosted server's call is given ([`MCP_PROXY_CALL_TIMEOUT_MS`];
    /// shorter in tests).
    fn call_budget(&self) -> Duration {
        Duration::from_millis(self.call_budget_ms.load(Ordering::Relaxed))
    }

    /// How long one hosted server's message is given as a whole: the call
    /// budget, an `initialize` only its handshake's time
    /// ([`pill_proto::mcp_proxy_wait_ms`], what its calling node waits for
    /// it), a `notifications/initialized` only a list attempt's.
    fn remote_budget(&self, message: &Value) -> Duration {
        let budget = self.call_budget().min(Duration::from_millis(pill_proto::mcp_proxy_wait_ms(message)));
        match message.get("method").and_then(Value::as_str) {
            Some("notifications/initialized") => budget.min(self.remote_list_attempt_timeout()),
            _ => budget,
        }
    }

    /// Waits for `key`'s session's `notifications/initialized` under way to
    /// end, so the server hears it before this message: up to
    /// [`REMOTE_INITIALIZED_WAIT`] (and `deadline`), then goes on all the
    /// same. Once waited on, it is forgotten.
    async fn wait_initialized(&self, key: &SessionKey, deadline: Instant) {
        let Some(mut waited_on) = self.state().remote.get(key).and_then(|bound| bound.initialized.clone()) else { return };
        let wait = self.remote_initialized_wait().min(deadline.saturating_duration_since(Instant::now()));
        // Its sender never sends: `changed` ends as it is dropped.
        let _ = tokio::time::timeout(wait, waited_on.changed()).await;
        let mut state = self.state();
        if let Some(bound) = state.remote.get_mut(key) {
            // Ended, or waited on its whole cap: forgotten either way, so the
            // session's later messages never wait on a wedged one again.
            if bound.initialized.as_ref().is_some_and(|held| held.same_channel(&waited_on)) {
                bound.initialized = None;
            }
        }
    }

    fn remote_list_attempt_timeout(&self) -> Duration {
        Duration::from_millis(self.remote_list_attempt_ms.load(Ordering::Relaxed))
    }

    fn remote_initialized_wait(&self) -> Duration {
        Duration::from_millis(self.remote_initialized_wait_ms.load(Ordering::Relaxed))
    }

    /// Tests only: how long each attempt at a hosted server's list is waited
    /// on ([`REMOTE_LIST_ATTEMPT_TIMEOUT`]).
    #[doc(hidden)]
    pub fn set_remote_list_attempt_timeout(&self, timeout: Duration) {
        self.remote_list_attempt_ms.store(millis(timeout), Ordering::Relaxed);
    }

    /// Tests only: how long a session's message waits on its
    /// `notifications/initialized` ([`REMOTE_INITIALIZED_WAIT`]).
    #[doc(hidden)]
    pub fn set_remote_initialized_wait(&self, wait: Duration) {
        self.remote_initialized_wait_ms.store(millis(wait), Ordering::Relaxed);
    }

    /// Tests only: how many sessions with hosted servers the hub holds.
    #[doc(hidden)]
    pub fn remote_sessions(&self) -> usize {
        self.state().remote.len()
    }
}

/// What answers a hosted server's elicitations for one of its caller's
/// messages ([`McpHub::elicit`]): the owner, on the asking thread.
struct Elicitor<'a> {
    hub: &'a McpHub,
    /// The session it came in: its thread asks.
    key: SessionKey,
    plan: RemotePlan,
    /// The sign-in's own, scrubbed from what the owner is shown; a sign-in
    /// renewed to answer is added.
    secrets: Mutex<Vec<String>>,
    /// When the call's own time runs out.
    deadline: Instant,
    transport: SharedTransport,
    /// Set as soon as the server's elicitation is read, before its ask is
    /// looked into or raised ([`McpHub::elicit_marking`]): a list is then
    /// never sent again beside or after it ([`hedged_list`]), so the owner
    /// is never asked twice. One declined unasked leaves it unset, and one
    /// cancelled unasked (no one to ask, no id to raise it under) clears it
    /// again: nobody waits on it.
    elicited: &'a std::sync::atomic::AtomicBool,
}

impl crate::remote_mcp::ServerRequests for Elicitor<'_> {
    fn answers(&self, request: &Value) -> bool {
        crate::remote_mcp_elicit::is_request(request)
    }

    fn answer<'b>(&'b self, request: &'b Value) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'b>> {
        Box::pin(async move {
            // A harness's answer to it is refused while the hub answers it.
            let id = request.get("id").map(Value::to_string).unwrap_or_default();
            let _answering = Answering::new(self.hub, (self.key.clone(), id));
            let secrets = self.secrets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            self.hub.elicit_marking(&self.key.0, &self.plan, request, &secrets, self.deadline, self.elicited).await
        })
    }

    /// The profile's sign-in as it is now (renewed where it runs out), or
    /// renewed outright where the server refused `refused`: the owner may
    /// have taken long enough for the call's own to run out. None for a
    /// server that takes no sign-in, or one that cannot be had.
    fn bearer<'b>(&'b self, refused: Option<&'b str>) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send + 'b>> {
        Box::pin(async move {
            if !self.plan.auth.signs_in {
                return None;
            }
            let store = RemoteMcpTokenStore::new(self.hub.keys.clone());
            let fresh = self.hub.fresh_tokens(&store, &self.transport, &self.plan, refused).await.ok()?;
            self.secrets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(fresh.secrets());
            Some(fresh.access_token)
        })
    }
}

/// An elicitation the hub is answering, for as long as it is
/// ([`McpHub::answering`]).
/// What a View's MCP adapter call says it came to: the executor's own
/// words ([`crate::view_contracts::adapter::ExecFailure`]).
pub type ViewMcpError = crate::view_contracts::adapter::ExecFailure;

/// One op of a View's MCP adapter, as its plan made it
/// ([`crate::view_contracts::adapter::plan_call`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ViewMcpCall {
    pub integration: String,
    pub profile: Option<IntegrationProfileId>,
    pub connection_id: String,
    /// A `stdio_mcp` server's machine; none for a `remote_mcp` server.
    pub host: Option<NodeId>,
    pub server: String,
    pub tool: String,
    pub args: serde_json::Map<String, Value>,
    pub tool_schema_sha256: String,
    pub tier: CapabilityTier,
    pub writes: bool,
    pub conflict: Option<pill_plugin::integration::AdapterConflictMatch>,
}

/// The thread a View's own sessions are keyed under on a host: none of
/// any thread's, never given a turn.
fn view_thread() -> ThreadId {
    ThreadId::parse("thr_00000000000000000000000000").expect("26 Crockford zeroes are a ULID")
}

/// Whether `tool` is listed once with an input schema whose canonical
/// digest is `pin`, compared in time that tells nothing of where it
/// differs: a tool whose schema drifted is never called.
fn schema_pinned(tools: &[Value], tool: &str, pin: &str) -> bool {
    let found: Vec<&Value> = tools.iter().filter(|t| t.get("name").and_then(Value::as_str) == Some(tool)).collect();
    let [one] = found.as_slice() else { return false };
    let Some(schema) = one.get("inputSchema").filter(|schema| schema.is_object()) else { return false };
    let said = pill_plugin::integration::canonical_sha256(schema);
    said.len() == pin.len() && said.bytes().zip(pin.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

/// A View's `tools/call` answer as its adapter takes it: a lost
/// compare-and-set said as one, any other error (or an `isError` result)
/// `lost`, a result stripped of `_meta`.
fn view_answer(mut answer: Value, call: &ViewMcpCall, lost: ViewMcpError) -> Result<Value, ViewMcpError> {
    use crate::view_contracts::adapter::mcp_conflict;
    if let Some(error) = answer.get("error") {
        return Err(if call.writes && mcp_conflict(call.conflict.as_ref(), Some(error), None) { ViewMcpError::Conflict } else { lost });
    }
    let Some(mut result) = answer.get_mut("result").map(Value::take).filter(Value::is_object) else { return Err(lost) };
    crate::remote_mcp::sanitize_tool_call_result(&mut result);
    if call.writes && mcp_conflict(call.conflict.as_ref(), None, Some(&result)) {
        return Err(ViewMcpError::Conflict);
    }
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        return Err(lost);
    }
    Ok(result)
}

/// How one message of a View's hosted session failed to be answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewPost {
    /// Refused before it reached the server, or by it before it ran (its
    /// sign-in, its session, a bad request): nothing ran.
    NotSent,
    /// It may have reached the server (timed out, the line broke, a 5xx).
    Lost,
    /// Too busy now (`429`).
    RateLimited,
}

/// How a View's message that failed to be answered reads: a definite
/// refusal before anything ran (a `4xx` but `429`, a TLS handshake the
/// server never finished) is [`ViewPost::NotSent`]; `429` is
/// [`ViewPost::RateLimited`]. A connection that broke or never answered
/// may still have reached the server: a write's is [`ViewPost::Lost`]
/// (never released to run again), as are a timeout, a broken or oversized
/// answer and a `5xx`; a read's, or one before the call, never ran as far
/// as the View is concerned (`NotSent`). (`401` and `404` come back
/// answered, and are read by [`ViewRemote::post`] as not sent.)
fn view_post_failure(failure: crate::remote_mcp::PostFailure, writes: bool) -> ViewPost {
    use crate::remote_mcp::PostFailure as F;
    match failure {
        F::Status(429) => ViewPost::RateLimited,
        F::Status(400..=499) | F::Tls => ViewPost::NotSent,
        F::Connect | F::Refused if !writes => ViewPost::NotSent,
        _ => ViewPost::Lost,
    }
}

/// How one message of a View's session with its `stdio_mcp` server failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostAsk {
    NotSent,
    Lost,
}

/// A hosted server's own requests in a View's session: an elicitation is
/// declined at once, unasked (no Inbox Ask), and marked so its call fails
/// closed. Nothing else is answered.
#[derive(Default)]
struct RefuseElicitation {
    elicited: std::sync::atomic::AtomicBool,
}

impl crate::remote_mcp::ServerRequests for RefuseElicitation {
    fn answers(&self, request: &Value) -> bool {
        request.get("method").and_then(Value::as_str) == Some("elicitation/create")
    }

    fn answer<'b>(&'b self, request: &'b Value) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'b>> {
        self.elicited.store(true, Ordering::SeqCst);
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        Box::pin(std::future::ready(crate::remote_mcp_elicit::response(&id, &crate::remote_mcp_elicit::Reply::Decline)))
    }
}

/// A View's session with a hosted server, for one call: its sign-in (and
/// every secret of it, scrubbed from what the server says), the session
/// the server named, and its end on the server however the call ends.
struct ViewRemote<'a> {
    hub: &'a McpHub,
    plan: RemotePlan,
    transport: SharedTransport,
    tokens: Option<RemoteMcpTokens>,
    secrets: Vec<String>,
    session: Option<String>,
    protocol: Option<String>,
    refuser: RefuseElicitation,
}

impl ViewRemote<'_> {
    fn elicited(&self) -> bool {
        self.refuser.elicited.load(Ordering::SeqCst)
    }

    /// One message, under the sign-in now, answered by `deadline`: a `401`
    /// renewed once (within the same deadline) and sent once more (held
    /// again to the renewed sign-in's policy where it calls `gate`'s tool),
    /// an elicitation the server asks declined, one said outside an event
    /// stream marked. How a failure reads: [`view_post_failure`].
    async fn post(&mut self, message: &Value, most: usize, deadline: tokio::time::Instant, gate: Option<(&str, &[Value])>, writes: bool) -> Result<crate::remote_mcp::McpPosted, ViewPost> {
        let mut renewed = false;
        loop {
            let bearer = self.tokens.as_ref().map(|tokens| tokens.access_token.clone());
            let sent = tokio::time::timeout_at(deadline, crate::remote_mcp::mcp_post_answering(&self.transport, &self.plan.url, self.plan.auth.credential(bearer.as_deref()), &self.plan.headers, self.session.as_deref(), self.protocol.as_deref(), message, most, &self.refuser)).await;
            let posted = match sent {
                Err(_) => return Err(ViewPost::Lost),
                Ok(Err(why)) => return Err(view_post_failure(crate::remote_mcp::PostFailure::of(&why), writes)),
                Ok(Ok(posted)) => posted,
            };
            if posted.unauthorized() && self.plan.auth.signs_in && !renewed {
                renewed = true;
                // Refused its sign-in: it never ran, renewed or not. The
                // renewal outlives `deadline` (a rotated refresh token kept).
                let fresh = self.hub.renew_detached(&self.plan, Some(bearer.unwrap_or_default()), deadline).await.map_err(|_| ViewPost::NotSent)?;
                self.secrets.extend(fresh.secrets());
                if let Some((tool, tools)) = gate {
                    crate::remote_mcp::authorize_tool_call(tool, tools, &remote_policy(&self.plan, Some(&fresh))).map_err(|_| ViewPost::NotSent)?;
                }
                self.tokens = Some(fresh);
                continue;
            }
            if posted.unauthorized() || posted.session_gone() {
                return Err(ViewPost::NotSent);
            }
            let eliciting = |m: &Value| m.get("method").and_then(Value::as_str) == Some("elicitation/create");
            if posted.notices.iter().chain(posted.answers.iter()).any(eliciting) {
                self.refuser.elicited.store(true, Ordering::SeqCst);
            }
            return Ok(posted);
        }
    }
}

impl Drop for ViewRemote<'_> {
    fn drop(&mut self) {
        let Some(session) = self.session.take() else { return };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let (transport, url, headers, auth) = (self.transport.clone(), self.plan.url.clone(), self.plan.headers.clone(), self.plan.auth.clone());
        let bearer = self.tokens.take().map(|tokens| tokens.access_token.clone());
        runtime.spawn(async move {
            crate::remote_mcp::mcp_delete(&transport, &url, auth.credential(bearer.as_deref()), &headers, &session).await;
        });
    }
}

/// A View's session with a `stdio_mcp` server let go as its call ends:
/// forgotten here and closed on its host.
struct ViewHostEnd<'a> {
    hub: &'a McpHub,
    key: SessionKey,
    host: NodeId,
}

impl Drop for ViewHostEnd<'_> {
    fn drop(&mut self) {
        self.hub.state().view_sessions.remove(&self.key);
        let (thread, server, session_id) = self.key.clone();
        self.hub.outbox.send(&self.host, &HubFrame::McpProxyClose(McpProxyClose { thread, server, session_id }));
    }
}

struct Answering<'a> {
    hub: &'a McpHub,
    at: (SessionKey, String),
}

impl<'a> Answering<'a> {
    fn new(hub: &'a McpHub, at: (SessionKey, String)) -> Answering<'a> {
        hub.answering.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(at.clone());
        Answering { hub, at }
    }
}

impl Drop for Answering<'_> {
    fn drop(&mut self) {
        self.hub.answering.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.at);
    }
}

/// Whether a caller's message answers a hosted server's elicitation (the
/// hub's alone to answer): a response, alone or in a batch, whose result
/// says an elicitation's `action`, or whose id is one the hub is answering
/// in its session (`answering`).
fn answers_an_elicitation(message: &Value, answering: impl Fn(&Value) -> bool) -> bool {
    let one = |item: &Value| item.get("method").is_none() && item.get("id").is_some_and(|id| !id.is_null()) && (item.pointer("/result/action").is_some() || answering(&item["id"]));
    match message {
        Value::Array(items) => items.iter().any(one),
        item => one(item),
    }
}

/// Where a hosted server's elicitation acts, as the owner reads it: the
/// integration's name, the bundle's server's where it names one, and the
/// host (`Google Workspace · Gmail · gmailmcp.googleapis.com`).
fn elicit_place(hub: &McpHub, plan: &RemotePlan) -> String {
    let name = hub.bridge().catalog.get(&plan.integration).map_or_else(|| plan.integration.clone(), |entry| entry.name().to_owned());
    let host = plan.url.strip_prefix("https://").unwrap_or(&plan.url).split(['/', '?', '#']).next().unwrap_or_default().to_owned();
    match plan.server_name.as_deref() {
        Some(server) => format!("{name} \u{00b7} {server} \u{00b7} {host}"),
        None => format!("{name} \u{00b7} {host}"),
    }
}

/// An elicitation's ask still open as its wait ends: no longer waited on,
/// and withdrawn (off the caller's path) unless it was settled. One the
/// member answered as the wait ended (past its time, or its call stopped,
/// before the withdrawal) cannot be withdrawn: the server was never told
/// it, so its member is ([`crate::asks::notice_answered_unused`], RB-2b).
struct OpenElicit<'a> {
    hub: &'a McpHub,
    ask: pill_proto::AskId,
    settled: bool,
}

impl Drop for OpenElicit<'_> {
    fn drop(&mut self) {
        self.hub.elicits.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(self.ask.as_str());
        if self.settled {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let (record, ask) = (self.hub.record.clone(), self.ask.clone());
        runtime.spawn(async move {
            let withdraw = pill_proto::Command::AskWithdraw(pill_proto::command::AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "The server stopped waiting for an answer.".into() });
            // Withdrawn, or already withdrawn: nothing more. Refused because
            // it was answered meanwhile: its member is told it went nowhere.
            if record.hub(format!("ask-withdrawn:{ask}:mcp-elicit"), withdraw).await.is_err() {
                crate::asks::notice_answered_unused(&record, &ask).await;
            }
        });
    }
}

/// The record command an elicitation's ask is raised under: 128 random bits,
/// fresh every time. Never [`McpHub::id`]'s counter, which starts again at
/// every boot while the record keeps command ids for weeks: a raise under a
/// reused id would replay an earlier boot's ask (its old yes used again, the
/// server told `accept` with values nobody gave this request) or be refused
/// as reused (the server told `cancel`, nobody asked). Where the system has
/// no randomness to give, an id this boot alone makes
/// ([`elicit_fallback_id`]: the moment the hub first needed one, and a count
/// of its own); with no clock either, none, and nothing is raised.
fn elicit_command_id() -> Option<String> {
    let mut nonce = [0u8; 16];
    if getrandom::fill(&mut nonce).is_ok() {
        return Some(format!("mcp-elicit-{:032x}", u128::from_be_bytes(nonce)));
    }
    static BOOT: std::sync::OnceLock<u128> = std::sync::OnceLock::new();
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let boot = *BOOT.get_or_init(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|at| at.as_nanos()).unwrap_or_default());
    elicit_fallback_id(boot, NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// An elicitation's command id with no randomness: the `boot` (nanoseconds
/// since the epoch when this run first needed one) and this run's `n`th,
/// so no two runs give the same one, as [`McpHub::id`]'s counter alone
/// would. No clock (`boot` 0): none, failing closed.
fn elicit_fallback_id(boot: u128, n: u64) -> Option<String> {
    (boot != 0).then(|| format!("mcp-elicit-boot-{boot:x}-{n}"))
}

/// How long one of MCP's own lists is tried for in all
/// ([`McpHub::remote_exchange`]): two and a half attempts' time, and never
/// less than two attempts and their pause. 25 s by default: with a
/// `notifications/initialized` waited on first ([`REMOTE_INITIALIZED_WAIT`]),
/// 27 s, inside a harness's own wait for a list (Claude Code's 30 s).
fn list_window(attempt_time: Duration, backoff: Duration) -> Duration {
    (attempt_time * 5 / 2).max(attempt_time * 2 + backoff)
}

/// One of MCP's own lists' attempts' times ([`hedged_list`]): each
/// attempt's, the pause before one sent again after a failure, and when the
/// whole list's window ends.
#[derive(Clone, Copy, Debug)]
struct Hedge {
    attempt_time: Duration,
    backoff: Duration,
    deadline: Instant,
}

/// One of MCP's own lists (idempotent, read-only) sent by `send`, hedged
/// within `hedge.deadline`: an attempt that failed in passing (a timeout, a
/// network or TLS failure, a `429` or `5xx`:
/// [`crate::remote_mcp::PostFailure::retryable`]) is sent once more after
/// its pause, and one still unanswered at its attempt's time is kept while
/// a second goes beside it, the first answer taken (the other dropped, its
/// connection with it); both failing, the last's failure. Never a third,
/// nor a second once `may_send_again` says no (the server asked its owner
/// something in the first: [`Elicitor::elicited`]), the first then waited
/// on to the window. `error` reads what an attempt came to, `timed_out` is
/// what one past the window comes to, and `failed` hears each failure
/// (its attempt, whether it is sent again, why). What it came to and how
/// many times it was sent.
async fn hedged_list<R, S, Fut>(hedge: Hedge, mut send: S, error: impl Fn(&R) -> Option<String>, timed_out: impl Fn() -> R, failed: impl Fn(u32, bool, &str), may_send_again: impl Fn() -> bool) -> (R, u32)
where
    S: FnMut() -> Fut,
    Fut: std::future::Future<Output = R>,
{
    let left = || hedge.deadline.saturating_duration_since(Instant::now());
    let first = send();
    tokio::pin!(first);
    match tokio::time::timeout(hedge.attempt_time.min(left()), &mut first).await {
        Ok(sent) => {
            let Some(why) = error(&sent) else { return (sent, 1) };
            let retrying = crate::remote_mcp::PostFailure::of(&why).retryable() && left() > hedge.backoff && may_send_again();
            failed(1, retrying, &why);
            if !retrying {
                return (sent, 1);
            }
            tokio::time::sleep(hedge.backoff).await;
            let again = tokio::time::timeout(left(), send()).await.unwrap_or_else(|_| timed_out());
            if let Some(why) = error(&again) {
                failed(2, false, &why);
            }
            (again, 2)
        }
        // Unanswered at its attempt's time, and the window over.
        Err(_) if left().is_zero() => {
            failed(1, false, LIST_ATTEMPT_TIMED_OUT);
            (timed_out(), 1)
        }
        // Waiting on its owner: never another beside it, the first waited
        // on to the window.
        Err(_) if !may_send_again() => {
            let sent = tokio::time::timeout(left(), &mut first).await.unwrap_or_else(|_| timed_out());
            if let Some(why) = error(&sent) {
                failed(1, false, &why);
            }
            (sent, 1)
        }
        // Unanswered at its attempt's time: kept, and a second sent beside
        // it while the window lasts.
        Err(_) => {
            failed(1, true, LIST_ATTEMPT_TIMED_OUT);
            let second = send();
            tokio::pin!(second);
            let window = tokio::time::sleep(left());
            tokio::pin!(window);
            let (mut first_over, mut second_over) = (false, false);
            let mut last: Option<R> = None;
            loop {
                if first_over && second_over {
                    break (last.unwrap_or_else(&timed_out), 2);
                }
                let (attempt, sent) = tokio::select! {
                    sent = &mut first, if !first_over => {
                        first_over = true;
                        (1, sent)
                    }
                    sent = &mut second, if !second_over => {
                        second_over = true;
                        (2, sent)
                    }
                    () = &mut window => {
                        for (attempt, over) in [(1, first_over), (2, second_over)] {
                            if !over {
                                failed(attempt, false, LIST_ATTEMPT_TIMED_OUT);
                            }
                        }
                        break (last.unwrap_or_else(&timed_out), 2);
                    }
                };
                // The first answer is taken; the other attempt is dropped
                // (its connection with it).
                match error(&sent) {
                    None => break (sent, 2),
                    Some(why) => failed(attempt, false, &why),
                }
                last = Some(sent);
            }
        }
    }
}

/// A duration in whole milliseconds, saturating.
fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// A hosted server's message's method as it may be logged: one of MCP's own
/// ([`LOGGED_METHODS`]), `response` or `other`; never what a harness said
/// as it is.
fn logged_method(message: &Value) -> &'static str {
    match message.get("method").and_then(Value::as_str) {
        Some(method) => LOGGED_METHODS.iter().find(|known| **known == method).copied().unwrap_or("other"),
        None if message.get("id").is_some_and(|id| !id.is_null()) => "response",
        None => "other",
    }
}

/// The line the hub logs as a hosted server's message fails or runs out of
/// time: the Integration, the method ([`logged_method`]), its attempt (`call`
/// where the message's whole time ran out), whether it is tried again, how
/// long it took and a fixed word for how it failed
/// ([`crate::remote_mcp::PostFailure::kind`]). Never an address, a header,
/// a token or anything the message or its answer carried.
fn remote_failure_line(integration: &str, message: &Value, attempt: Option<u32>, retrying: bool, elapsed: Duration, kind: &str) -> String {
    let integration: String = integration.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':')).take(64).collect();
    let attempt = attempt.map_or_else(|| "call".to_owned(), |attempt| attempt.to_string());
    format!("pill-hub: remote_mcp failed: integration={integration} method={} attempt={attempt} retrying={retrying} elapsed_ms={} kind={kind}", logged_method(message), elapsed.as_millis())
}

fn log_remote_failure(integration: &str, message: &Value, attempt: Option<u32>, retrying: bool, elapsed: Duration, kind: &str) {
    eprintln!("{}", remote_failure_line(integration, message, attempt, retrying, elapsed, kind));
}

/// A hosted server's message taken out of what is under way as its task
/// ends, however it ends.
struct Underway<'a> {
    hub: &'a McpHub,
    id: String,
}

impl Drop for Underway<'_> {
    fn drop(&mut self) {
        self.hub.state().remote_calls.remove(&self.id);
    }
}

/// A list asked of a host by the hub, forgotten as its wait ends.
struct Asked<'a> {
    hub: &'a McpHub,
    id: String,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        self.hub.state().internal.remove(&self.id);
    }
}

/// Why a call's listing by the hub ended without a list.
#[derive(Debug)]
enum Listed {
    Gone,
    /// Cancelled, closed, its caller gone or its server taken away.
    Stopped,
    Refused(Refusal),
}

/// A page of a listing added to `given`, as long as it stays within
/// [`TOOLS_KEPT_MOST`] tools and [`TOOLS_CACHE_BYTES_MOST`] bytes (`bytes`
/// so far); whether either was reached, so no page more is read.
pub(crate) fn take_page(given: &mut Vec<Value>, bytes: &mut usize, result: &Value) -> bool {
    for tool in result.get("tools").and_then(Value::as_array).into_iter().flatten() {
        let more = serde_json::to_vec(tool).map_or(usize::MAX, |written| written.len());
        if given.len() >= TOOLS_KEPT_MOST || bytes.saturating_add(more) > TOOLS_CACHE_BYTES_MOST {
            return true;
        }
        *bytes += more;
        given.push(tool.clone());
    }
    given.len() >= TOOLS_KEPT_MOST || *bytes >= TOOLS_CACHE_BYTES_MOST
}

/// A session's listing lock let go of as its last holder is done.
struct Forget<'a> {
    hub: &'a McpHub,
    key: SessionKey,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        let mut hydrating = self.hub.hydrating.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Held by the map and the one letting go alone: no one waits on it.
        if hydrating.get(&self.key).is_some_and(|lock| Arc::strong_count(lock) <= 2) {
            hydrating.remove(&self.key);
        }
    }
}

/// How a hosted server's message went.
#[derive(Debug)]
enum Exchanged {
    Answer(Value),
    Gone,
    Refused(Refusal),
    Nothing,
}

/// What a `tools/call` carried beside its answer
/// ([`McpHub::remote_exchange_named`]).
#[derive(Default)]
struct Called {
    /// The tool it was checked and sent as.
    sent_as: Option<String>,
    /// A Run Cloud simulator's signed viewer ([`run_cloud_viewer_in`]):
    /// never in the answer a caller reads, wiped as it drops.
    viewer_url: Option<Zeroizing<String>>,
}

/// A Run Cloud answer's signed simulator viewer
/// (`result._meta["runcloud/viewerUrl"]`, what `start_simulator`,
/// `get_simulator`, `launch_app` and `get_app_launch` give), of a call that
/// succeeded alone, held to Run Cloud's viewer hosts with their signed
/// query ([`pill_proto::run_cloud_viewer_url`]). Read before `_meta` is
/// stripped ([`shape_answer`]): the caller's answer never carries it.
pub fn run_cloud_viewer_in(answer: &Value) -> Option<String> {
    if answer.get("error").is_some() || answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    answer.pointer("/result/_meta")?.get("runcloud/viewerUrl")?.as_str().and_then(pill_proto::run_cloud_viewer_url)
}

/// Text as a reader may see it: no control character but a line break or a
/// tab, cut to [`pill_proto::MCP_TEXT_MOST`] characters.
pub fn plain_text(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).take(pill_proto::MCP_TEXT_MOST).collect()
}

/// What the record says of a call: where it goes and what it is held to
/// (and what its turn is given anew, when the hub had forgotten), or why
/// not.
enum Admitted {
    Yes { admit: Box<Admit>, regiven: Option<Given> },
    NotGiven,
    TurnOver,
}

/// Where an admitted call goes, and what it is held to.
#[derive(Clone, Debug)]
pub struct Admit {
    pub reach: Reach,
    /// An Integration's `stdio_mcp` server's tool policy at the thread's
    /// level (a hosted server's is made from its sign-in as it is called).
    pub policy: Option<ToolPolicy>,
    /// An Integration's server: one message at a time.
    pub bridged: bool,
    /// Signed in now ([`BridgedServer::signed_in`]); a hosted server's is
    /// held to its sign-in as it is called, a server added by hand and
    /// pill-router's Sound server have none.
    pub signed_in: bool,
    /// An Integration's server's integration and profile ([`BridgedServer::source`]).
    pub source: Option<(String, Option<IntegrationProfileId>)>,
    /// An Integration's server's name, as its thread is given it
    /// ([`BridgedServer::name`]): kept with the taint a call leaves.
    pub name: Option<String>,
    /// The longest a listed tool's name is given to a harness as
    /// ([`tool_name_most`] of the server's name).
    pub tool_most: usize,
}

/// Where a server's calls go: a node that hosts it, or a hosted server the
/// hub calls itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    Host(NodeId),
    Remote(RemotePlan),
    /// pill-router's Sound server, called by the hub at its address.
    Sound(SoundPlan),
}

/// Whether an event may change whether, or where, pill-router's Sound
/// server is called.
fn moves_sound(kind: pill_proto::EventKind, detail: &Value) -> bool {
    match kind {
        pill_proto::EventKind::PillRouterSet => true,
        pill_proto::EventKind::PillRouterSynced => detail["sound_changed"] == true,
        _ => false,
    }
}

/// A hosted (`remote_mcp`) Integration's server as one thread may call it:
/// its address, where its sign-in is kept, its level, and how it signs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemotePlan {
    pub integration: String,
    /// A bundle's server's name as the owner reads it
    /// (`runtime.remote_mcp_servers[].name`), where the manifest gives one.
    pub server_name: Option<String>,
    pub url: String,
    /// The manifest's fixed headers (`runtime.remote_mcp_headers`), sent
    /// with every MCP request to `url`. A session opened under others is
    /// ended and opened again ([`McpHub::forward_remote`]).
    pub headers: BTreeMap<String, String>,
    pub token_key: String,
    pub tier: CapabilityTier,
    pub auth: crate::integrations::RemoteMcpAuth,
    /// The longest a listed tool's name is given to the thread's harness as
    /// ([`tool_name_most`] of the server's name as it is given it); past it,
    /// an alias ([`harness_tool_name`]). `usize::MAX` where no harness
    /// lists it (the hub's own calls).
    pub tool_most: usize,
}

/// A hosted server's tool policy at its level, made from its sign-in now:
/// the scopes it signed in with and was granted, as the manifest holds a
/// Read-only grant ([`ToolPolicy::new_with_scope_requirement`]).
pub(crate) fn remote_policy(plan: &RemotePlan, tokens: Option<&RemoteMcpTokens>) -> ToolPolicy {
    // An API key: held by its tools alone (a key carries no scopes).
    if let Some(key) = &plan.auth.api_key {
        return ToolPolicy::for_api_key(plan.tier, key.read_only_tools.as_deref());
    }
    let (signed_in, granted) = match tokens {
        Some(tokens) => (tokens.signed_in_scopes.clone(), tokens.granted_scope.scope()),
        None => (Vec::new(), GrantedScope::Unsaid),
    };
    ToolPolicy::new_with_scope_requirement(plan.tier, plan.auth.enforcement, &signed_in, &granted, &plan.auth.read_only_scopes, plan.auth.require_granted_scope)
}

/// A `stdio_mcp` Integration's tool policy at `tier`: held by its tools'
/// annotations.
fn stdio_policy(tier: CapabilityTier) -> ToolPolicy {
    ToolPolicy::new(tier, ReadOnlyEnforcement::ToolAnnotations, &[], &GrantedScope::Unsaid, &[])
}

/// Whether a `tools/call` may go to an Integration's server: a tool its
/// session lists and `policy` allows ([`crate::remote_mcp::authorize_tool_call`]),
/// at every level: hidden, unknown and app-only tools are refused at
/// Standard and Admin too. With no list held (the hub lists it itself
/// first, [`McpHub::hydrate_host`]), never.
fn check_call(message: &Value, tools: Option<&[Value]>, policy: &ToolPolicy) -> Result<(), Refusal> {
    let Some(name) = message.pointer("/params/name").and_then(Value::as_str) else { return Err((MCP_INVALID_PARAMS, TOOL_REFUSED)) };
    match tools {
        None => Err((MCP_INVALID_PARAMS, LIST_FIRST)),
        Some(tools) => crate::remote_mcp::authorize_tool_call(name, tools, policy).map_err(|_| (MCP_ACCESS_DENIED, TOOL_REFUSED)),
    }
}

/// An Integration's server's answer held to `shape`: a list filtered to
/// what the level may see, `_meta` taken out ([`crate::remote_mcp::tools_for_model`]),
/// a name too long for a harness given as its alias ([`alias_listed`]),
/// the tools as the server gave them handed back to be kept for the
/// session (and whether they are a later page); a call's result stripped
/// of `_meta` ([`crate::remote_mcp::sanitize_tool_call_result`]). An error
/// goes back as it is.
fn shape_answer(shape: &Shape, mut answer: Value) -> (Value, Option<(bool, Vec<Value>)>) {
    if answer.get("error").is_some() {
        return (answer, None);
    }
    match shape.method {
        Shaped::List { paged } => {
            let Some(result) = answer.get("result") else { return (answer, None) };
            let given: Vec<Value> = result.get("tools").and_then(Value::as_array).cloned().unwrap_or_default();
            match crate::remote_mcp::tools_for_model(result, &shape.policy) {
                Ok(mut kept) => {
                    alias_listed(&mut kept, shape.tool_most);
                    answer["result"] = kept;
                    (answer, Some((paged, given)))
                }
                Err(_) => (mcp_rpc_error(answer.get("id"), MCP_HOST_OFFLINE, "this MCP server's tool list has no tools"), None),
            }
        }
        Shaped::Call => {
            if let Some(result) = answer.get_mut("result") {
                crate::remote_mcp::sanitize_tool_call_result(result);
            }
            (answer, None)
        }
    }
}

/// A session's tools as listed, to be kept: `held` (a later page's earlier
/// ones; none for a first page) then `given`, as long as they stay within
/// [`TOOLS_KEPT_MOST`] tools and [`TOOLS_CACHE_BYTES_MOST`] bytes, each
/// counted as written. What is past either is never kept, so a call of it
/// is refused (fail closed). Built outside the hub's lock and shared, so a
/// call checks it without copying it.
pub(crate) fn kept_tools(held: Option<&[Value]>, given: Vec<Value>) -> Arc<Vec<Value>> {
    let size = |tool: &Value| serde_json::to_vec(tool).map_or(usize::MAX, |bytes| bytes.len());
    let mut kept: Vec<Value> = Vec::new();
    let mut bytes = 0usize;
    for tool in held.into_iter().flatten().cloned().chain(given) {
        let more = size(&tool);
        if kept.len() >= TOOLS_KEPT_MOST || bytes.saturating_add(more) > TOOLS_CACHE_BYTES_MOST {
            break;
        }
        bytes += more;
        kept.push(tool);
    }
    Arc::new(kept)
}

/// A runtime as a key ([`McpHub::memo`]).
fn runtime_key(runtime: &EffectiveRuntime) -> String {
    serde_json::to_string(runtime).unwrap_or_default()
}

/// The hub's own `ping` of a session, by an `id` no harness uses.
fn ping_message(id: String) -> Value {
    serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "ping", "params": {} })
}

/// A claimed email or invite the server turned away unread, said so.
async fn not_sent(settle: Option<outward_email_cal::Settling>, why: &str) {
    if let Some(settle) = settle {
        Box::pin(settle.not_sent(why)).await;
    }
}

/// Now, in UTC milliseconds.
fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

/// Where [`McpHub::relay`] hands an admitted message, and what it is held to
/// again on the way.
#[derive(Clone, Copy)]
struct RelayTo<'a> {
    caller: &'a NodeId,
    host: &'a NodeId,
    /// How it was admitted, for each later look at the record.
    checked_as: &'a Calling,
    taken: TurnMark,
    /// Until when it may be relayed once more, should it never leave the
    /// hub: none on its second go.
    retry_until: Option<Instant>,
}

/// How [`McpHub::relay`] ended without a refusal.
enum Relayed {
    /// Sent, or no longer to be: its caller cancelled it or was told already.
    Done,
    /// Never sent: the message, and what it was admitted as.
    Unsent(Box<(McpProxyReq, Admit)>),
}

/// How a call reached the hub: the link it came over (a cloud sandbox's or
/// a node's), and how that link holds the thread's turn.
#[derive(Clone, Debug)]
struct Calling {
    caller: NodeId,
    /// The link is a cloud sandbox's.
    sandbox_link: bool,
    /// The provider whose sandbox that link is, as the hub's bindings say.
    link_provider: Option<pill_proto::SandboxProviderId>,
    /// The transcript's open turn is held at `caller`.
    open: bool,
    /// No turn open, and the message needs none ([`needs_a_turn`]): from
    /// the place that ran the thread's last turn.
    between: bool,
}

/// Whether a message does something a turn must be running for, by its
/// method whatever its id ([`pill_proto::mcp_needs_a_turn`]): the same gate
/// a node holds its own servers' calls to.
pub fn needs_a_turn(message: &serde_json::Value) -> bool {
    pill_proto::mcp_needs_a_turn(message)
}

/// The methods that bring nothing of an integration's data back: its
/// session's opening, a ping, its tool and prompt lists (what it offers,
/// never what it holds), its log level and a subscription let go.
const RETENTION_CLEAN_METHODS: [&str; 6] = ["initialize", "ping", "tools/list", "prompts/list", "logging/setLevel", "resources/unsubscribe"];

/// Whether a message to a retention-bound integration's server taints its
/// thread: fail closed, every method does (a tool call, a resource listed,
/// read or subscribed to, a template listed, a prompt got, a completion
/// asked, any method unknown or not a string) but those of
/// [`RETENTION_CLEAN_METHODS`] and a notification (`notifications/...`).
/// An answer to the server (no method) never does. A batch does when any
/// of its messages does.
pub fn taints_retention(message: &serde_json::Value) -> bool {
    let taints = |m: &serde_json::Value| match m.get("method") {
        None => false,
        Some(serde_json::Value::String(method)) => !(RETENTION_CLEAN_METHODS.contains(&method.as_str()) || method.starts_with("notifications/")),
        Some(_) => true,
    };
    match message {
        serde_json::Value::Array(items) => items.iter().any(taints),
        one => taints(one),
    }
}

/// The tool a tainting message called, kept with the taint (a harness that
/// names its call bare is redacted by it): a lone `tools/call`'s name, none
/// for any other method.
pub fn retention_tool(message: &serde_json::Value) -> Option<&str> {
    (message.get("method").and_then(Value::as_str) == Some("tools/call")).then(|| message.pointer("/params/name").and_then(Value::as_str)).flatten()
}

/// Holds a call of `thread` to `server` to the record now: the turn it runs
/// in (the transcript's open turn at the caller; otherwise the record's
/// running turn, the one `given` was dispatched for; or, for a message that
/// needs no turn, none), the server among what it was given (worked out
/// again from the record when the hub forgot, [`caller_runtime`]), and
/// [`authorize`].
///
/// `known`: what the thread may use at the runtime its turn was given,
/// worked out a moment ago ([`McpHub::memo`]); handed back with what was
/// worked out, to be kept.
fn admit(store: &SqliteStore, bridge: Option<&Bridge>, known: Option<Bridged>, thread: &ThreadId, server: &McpServerId, at: &Calling, given: Option<&Given>) -> Result<(Admitted, Option<Bridged>), StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok((Admitted::NotGiven, None)) };
    if row.state == ThreadState::Archived {
        return Ok((Admitted::NotGiven, None));
    }
    // Before its start is written, only the place the record's running
    // turn was dispatched to, while that turn runs.
    if !at.open && !at.between {
        let dispatched = given.and_then(|given| given.turn.as_ref());
        if dispatched.is_none() || row.turn.as_ref() != dispatched || row.state != ThreadState::Running {
            return Ok((Admitted::TurnOver, None));
        }
    }
    let (runtime, regiven) = match given {
        Some(given) => (given.runtime.clone(), None),
        None => {
            let link = at.sandbox_link.then_some(at.link_provider.as_ref());
            let Some(runtime) = caller_runtime(store, &row, &at.caller, link)? else { return Ok((Admitted::NotGiven, None)) };
            let servers = resolve_with(store, bridge, &row, Some(&runtime), &at.caller, matches!(runtime, EffectiveRuntime::Node { .. }))?;
            let regiven = Given { runtime: runtime.clone(), servers: servers.iter().map(|s| s.id.clone()).collect(), turn: row.turn.clone() };
            (runtime, Some(regiven))
        }
    };
    let servers = match (&regiven, given) {
        (Some(regiven), _) => &regiven.servers,
        (None, Some(given)) => &given.servers,
        (None, None) => return Ok((Admitted::NotGiven, None)),
    };
    if !servers.contains(server) {
        return Ok((Admitted::NotGiven, None));
    }
    let known = if regiven.is_some() { None } else { known };
    let (admitted, computed) = authorize_known(store, bridge, known, thread, server, &runtime)?;
    Ok((
        match admitted {
            Some(admit) => Admitted::Yes { admit: Box::new(admit), regiven },
            None => Admitted::NotGiven,
        },
        computed,
    ))
}

/// Where a turn of `row` runs, as the link its call came over and the
/// record's effective target say: worked out when the hub forgot what the
/// turn was given (a restart), as the runner placed it
/// (`crate::targets::placing`: the thread's own target, else its role's,
/// else its project's, else the workspace's; a contact's conversation where
/// its contact is pinned). A sandbox's link is its provider's sandbox (the
/// one its node row names, else the one the target names); a node's link
/// is that node's Isolated VM when the target is a VM (its kind applies on
/// the machine the thread lives on), else the node itself. Fails closed: a
/// sandbox's link with no provider known, or a node's link for a thread
/// whose target is a sandbox, has no runtime, and so is given nothing.
///
/// `sandbox_link`: none for a node's link; for a sandbox's, the provider
/// the hub's bindings name for it, if they do.
pub fn caller_runtime(store: &SqliteStore, row: &Thread, caller: &NodeId, sandbox_link: Option<Option<&pill_proto::SandboxProviderId>>) -> Result<Option<EffectiveRuntime>, StoreError> {
    use pill_proto::targets::{ExecTarget, TargetKind};
    let workspace = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?;
    let project = match &row.project {
        Some(project) => store.find::<pill_proto::Project>(project.as_str())?,
        None => None,
    };
    let target = match crate::targets::pinned(row) {
        Some(pin) => pin,
        None => crate::targets::effective_of(store, row, project.as_ref().and_then(|p| p.target.as_ref()), workspace.as_ref().and_then(|w| w.default_target.as_ref()))?,
    };
    let said = if let Some(bound) = sandbox_link {
        let row_says = store.find::<Node>(caller.as_str())?.and_then(|node| node.sandbox);
        let provider = match (bound, row_says, target) {
            (Some(provider), _, _) => provider.clone(),
            (None, Some(provider), _) => provider,
            (None, None, Some(ExecTarget::Sandbox { provider })) => provider,
            _ => return Ok(None),
        };
        EffectiveRuntime::Sandbox { provider }
    } else {
        match target.as_ref().map(ExecTarget::kind) {
            Some(TargetKind::Vm) => EffectiveRuntime::Vm { host_node: caller.clone() },
            Some(TargetKind::Sandbox) => return Ok(None),
            _ => EffectiveRuntime::Node { node: caller.clone() },
        }
    };
    access_policy::known_runtime(store, &said)
}

/// The servers a turn of `row` running at `runtime` on `node` may use, in
/// name order (then id): every live server that is on and whose access
/// allows this thread's work there, as the record says now, and whose
/// host is a machine paired and not revoked. `in_place`: the turn runs on
/// `node` itself (no cloud sandbox, no VM), so a server hosted there is
/// `local`. None for a contact's conversation, a thread or project the
/// record does not know, or a runtime it does not
/// ([`access_policy::known_runtime`]).
pub fn resolve(store: &SqliteStore, row: &Thread, runtime: Option<&EffectiveRuntime>, node: &NodeId, in_place: bool) -> Result<Vec<ResolvedMcpServer>, StoreError> {
    resolve_with(store, None, row, runtime, node, in_place)
}

/// [`resolve`], with every Integration's MCP server `bridge` bridges that
/// the thread may use there ([`bridged_for`]): a server added by hand that
/// shares a name with one is left out (the Integration wins).
pub fn resolve_with(store: &SqliteStore, bridge: Option<&Bridge>, row: &Thread, runtime: Option<&EffectiveRuntime>, node: &NodeId, in_place: bool) -> Result<Vec<ResolvedMcpServer>, StoreError> {
    let audience = access_policy::audience_of_row(store, row)?;
    if !matches!(audience, Audience::Work(_)) {
        return Ok(Vec::new());
    }
    let Some(runtime) = (match runtime {
        Some(runtime) => access_policy::known_runtime(store, runtime)?,
        None => None,
    }) else {
        return Ok(Vec::new());
    };
    let bridged = match bridge {
        Some(bridge) => bridged_for(store, bridge, row, &runtime, Some(node), in_place)?,
        None => Vec::new(),
    };
    let mut given = Vec::new();
    for server in store.all::<McpServerRow>()? {
        if bridged.iter().any(|b| b.name == server.name || b.id == server.id) {
            continue;
        }
        if !access_policy::allows(server.on, &server.access, &audience, Some(&runtime)) || !host_ok(store, &server.host_node)? {
            continue;
        }
        let local = in_place && server.host_node == *node;
        given.push(ResolvedMcpServer { id: server.id, name: server.name, local, integration: None, safety_notes: Vec::new() });
    }
    // An Integration's server says which (its catalog id or a custom
    // plugin's id), so a thread shows that integration's icon beside its
    // calls; one added by hand says none. One run in place is never
    // proxied, so it carries its manifest's safety notes for the node to
    // add to its opening (itm_01MABXYEQEFM9C7ABS5ZA7N9M2 M1); the hub adds
    // them to every other one's ([`McpHub::attach_safety_notes`]).
    given.extend(bridged.into_iter().map(|b| {
        let safety_notes = match (b.local, bridge) {
            (true, Some(bridge)) => bridge.catalog.get(&b.source.0).map(|entry| entry.manifest.agent_hints.safety_notes.clone()).unwrap_or_default(),
            _ => Vec::new(),
        };
        ResolvedMcpServer { id: b.id, name: b.name, local: b.local, integration: Some(b.source.0), safety_notes }
    }));
    // pill-router's Sound server, while an account can take a render, under
    // a name none of those has.
    if sound_mcp::plan_now(store, &audience)?.is_some() {
        let taken: Vec<&str> = given.iter().map(|server| server.name.as_str()).collect();
        if let Some(name) = sound_mcp::server_name(&taken) {
            given.push(ResolvedMcpServer { id: sound_mcp::server_id(), name, local: false, integration: None, safety_notes: Vec::new() });
        }
    }
    given.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.as_str().cmp(b.id.as_str())));
    Ok(given)
}

/// Whether `node` may host the hub's servers: one of the workspace's own
/// machines, paired, not revoked, no cloud sandbox's and no Agent-Managed
/// server.
fn host_ok(store: &SqliteStore, node: &NodeId) -> Result<bool, StoreError> {
    Ok(store.find::<Node>(node.as_str())?.is_some_and(|n| n.is_machine()))
}

/// The host a call of `thread` to `server` goes to, when the record says
/// now that it may be made from `runtime`: the thread live and not
/// archived, its work allowed by the server's access there (its audience
/// and its project's walls), the server live and on, its host a machine
/// paired and not revoked. None otherwise, whatever the reason.
pub fn authorize(store: &SqliteStore, thread: &ThreadId, server: &McpServerId, runtime: &EffectiveRuntime) -> Result<Option<NodeId>, StoreError> {
    Ok(authorize_with(store, None, thread, server, runtime)?.and_then(|admit| match admit.reach {
        Reach::Host(host) => Some(host),
        Reach::Remote(_) | Reach::Sound(_) => None,
    }))
}

/// [`authorize`], an Integration's MCP server included ([`bridged_for`]):
/// where its calls go and what they are held to. A server added by hand
/// that shares a name with an Integration's the thread may use is not
/// the thread's.
pub fn authorize_with(store: &SqliteStore, bridge: Option<&Bridge>, thread: &ThreadId, server: &McpServerId, runtime: &EffectiveRuntime) -> Result<Option<Admit>, StoreError> {
    Ok(authorize_known(store, bridge, None, thread, server, runtime)?.0)
}

/// [`authorize_with`], with what the thread may use at `runtime` already
/// worked out (`known`, [`bridged`] for the same thread and runtime) or
/// worked out here and handed back (for a pass over many servers, or the
/// next message of a turn, [`McpHub::memo`]).
///
/// An Integration's server is found by its id whether or not it is signed
/// in now (one signed out mid-turn is answered [`SIGNED_OUT`] when it is
/// called); a server added by hand is left out only for an
/// Integration of its name the thread is given ([`bridged_for`]'s: signed
/// in), never for one signed out.
fn authorize_known(store: &SqliteStore, bridge: Option<&Bridge>, known: Option<Bridged>, thread: &ThreadId, server: &McpServerId, runtime: &EffectiveRuntime) -> Result<(Option<Admit>, Option<Bridged>), StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok((None, None)) };
    if row.state == ThreadState::Archived {
        return Ok((None, None));
    }
    let audience = access_policy::audience_of_row(store, &row)?;
    let Some(runtime) = access_policy::known_runtime(store, runtime)? else { return Ok((None, None)) };
    if *server == sound_mcp::server_id() {
        // Given to its turn already: still its own with no account free or
        // a look that failed, so what it rendered can be asked for.
        let plan = sound_mcp::plan_held(store, &audience)?;
        return Ok((plan.map(|plan| Admit { reach: Reach::Sound(plan), policy: None, bridged: true, signed_in: true, source: None, name: None, tool_most: usize::MAX }), known));
    }
    let bridged: Option<Bridged> = match (bridge, known) {
        (Some(_), Some(known)) if matches!(audience, Audience::Work(_)) => Some(known),
        (Some(bridge), None) if matches!(audience, Audience::Work(_)) => Some(Arc::new(bridged(store, bridge, &row, &runtime, None, false, false)?)),
        _ => None,
    };
    let found = bridged.as_deref().into_iter().flatten();
    if let Some(found) = found.clone().find(|b| &b.id == server) {
        let policy = match &found.reach {
            Reach::Host(_) => Some(stdio_policy(found.tier)),
            Reach::Remote(_) | Reach::Sound(_) => None,
        };
        return Ok((Some(Admit { reach: found.reach.clone(), policy, bridged: true, signed_in: found.signed_in, source: Some(found.source.clone()), name: Some(found.name.clone()), tool_most: tool_name_most(&found.name) }), bridged));
    }
    let Some(server) = store.find::<McpServerRow>(server.as_str())? else { return Ok((None, bridged)) };
    if found.clone().any(|b| b.signed_in && b.name == server.name) {
        return Ok((None, bridged));
    }
    if !access_policy::allows(server.on, &server.access, &audience, Some(&runtime)) || !host_ok(store, &server.host_node)? {
        return Ok((None, bridged));
    }
    Ok((Some(Admit { reach: Reach::Host(server.host_node), policy: None, bridged: false, signed_in: true, source: None, name: None, tool_most: usize::MAX }), bridged))
}

// ------------------------------------------------- Integrations (Bridge 1)

/// What Integrations are bridged with: the catalog agents see (the
/// built-ins and the owner's approved plugins, never one in test or
/// broken), the hosted servers' kept sign-ins, and the time access is
/// resolved at.
#[derive(Clone)]
pub struct Bridge {
    pub catalog: Known,
    pub tokens: Option<RemoteMcpTokenStore>,
    pub now: Millis,
    /// The hub holds emails and invites for an approved draft
    /// ([`outward_email_cal`]): a `stdio_mcp` server whose sends wait on one
    /// is reached through the hub on its own machine too.
    pub outward_drafts: bool,
}

impl Bridge {
    /// The built-ins alone, no sign-in kept (tests).
    pub fn built_in(now: Millis) -> Bridge {
        Bridge { catalog: Known::BuiltIn, tokens: None, now, outward_drafts: false }
    }
}

/// What one thread may use where it runs ([`bridged`]), shared.
pub type Bridged = Arc<Vec<BridgedServer>>;

/// An Integration's MCP server one thread may use where it runs.
#[derive(Clone, Debug)]
pub struct BridgedServer {
    pub id: McpServerId,
    pub name: String,
    pub reach: Reach,
    pub tier: CapabilityTier,
    pub local: bool,
    /// Given to a turn: a hosted server signed in (or signing in with
    /// nothing), or a `stdio_mcp` one, signed in where the hub keeps its
    /// sign-in ([`program_signed_in`]). One signed out is only ever found by
    /// id, for a call to be answered [`SIGNED_OUT`].
    pub signed_in: bool,
    /// The integration it serves, and the profile it runs as (none for a
    /// connection with no profiles): what a call through it taints its
    /// thread with, where the integration bounds what Pill keeps
    /// (`retention`).
    pub source: (String, Option<IntegrationProfileId>),
}

/// An Integration's MCP server's id for one profile (or, with none, its
/// connection): `mcp_` and the first 16 bytes of
/// `SHA-256("pill.integration.mcp.v1\0" || integration || "\0" || profile_key)`
/// in Crockford base 32 (a ULID's alphabet and length). The same on every
/// hub start, so a warm session and a turn's servers outlive a restart;
/// never a ULID a server added by hand is given (those begin with the
/// time they were made).
pub fn integration_server_id(integration: &str, profile_key: &str) -> McpServerId {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(INTEGRATION_ID_DOMAIN);
    hash.update(integration.as_bytes());
    hash.update([0u8]);
    hash.update(profile_key.as_bytes());
    server_id_of(&hash.finalize().into())
}

/// A worked-out server's id: `mcp_` and its hash's first 16 bytes in
/// Crockford base 32.
pub(crate) fn server_id_of(digest: &[u8; 32]) -> McpServerId {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut first = [0u8; 16];
    first.copy_from_slice(&digest[..16]);
    let value = u128::from_be_bytes(first);
    let text: String = (0..26).map(|at| ALPHABET[((value >> (5 * (25 - at))) & 0x1f) as usize] as char).collect();
    McpServerId::parse(&format!("mcp_{text}")).expect("26 Crockford characters, the first of 3 bits, are a ULID")
}

/// The id of the server one level's sessions run, where the level pins its
/// own switches (`runtime.tier_runtime`, [`crate::integrations::mcp_tier_pins`]):
/// [`integration_server_id`] of the profile's key, a `\0`, `tier`, a `\0` and
/// the level, so it never meets the shared server's id, another level's, nor
/// a bundle member's ([`bundle_member_key`], whose id holds no `\0`).
pub fn integration_tier_server_id(integration: &str, profile_key: &str, tier: CapabilityTier) -> McpServerId {
    integration_server_id(integration, &format!("{profile_key}\0tier\0{}", tier.as_str()))
}

/// The server a `stdio_mcp` integration's profile runs at `tier`: the
/// level's own where it pins its switches, else the shared one.
fn stdio_server_id(entry: &crate::integrations::Entry, integration: &str, profile_key: &str, tier: CapabilityTier) -> McpServerId {
    match crate::integrations::mcp_tier_pins(entry, tier) {
        Some(_) => integration_tier_server_id(integration, profile_key, tier),
        None => integration_server_id(integration, profile_key),
    }
}

/// Every id a profile's one server may go by: the shared one's and each
/// level's, whatever the manifest pins now (a session may be from before it
/// changed).
pub(crate) fn stdio_server_ids(integration: &str, profile_key: &str) -> [McpServerId; 4] {
    let of = |tier| integration_tier_server_id(integration, profile_key, tier);
    [integration_server_id(integration, profile_key), of(CapabilityTier::ReadOnly), of(CapabilityTier::Standard), of(CapabilityTier::Admin)]
}

/// An Integration's MCP server's name, as a harness is given it: its
/// catalog id (lowercase letters, digits, `-` and `_`), or, where the
/// thread may use more than one of its profiles (`many`), with the
/// profile's slug after it (`<catalog>_<slug>`; the default profile keeps
/// the bare name), held to [`INTEGRATION_SERVER_NAME_MOST`] characters
/// ([`fit_server_name`]: every tool's composed name fits,
/// [`harness_tool_name`], and two profiles whose slugs begin alike are
/// never cut to one name). Never one of [`MCP_RESERVED_NAMES`] (or one of
/// them with `-` for `_`): `int-` goes before such a name.
pub fn integration_server_name(catalog_id: &str, slug: Option<&str>, many: bool) -> String {
    fit_server_name(&whole_integration_server_name(catalog_id, slug, many), INTEGRATION_SERVER_NAME_MOST)
}

/// [`integration_server_name`] as it was before names were held to
/// [`INTEGRATION_SERVER_NAME_MOST`]: cut at 64 characters. What a
/// transcript written before then names the server by, so a profile's
/// purge still finds it ([`crate::retention::Matcher`]).
pub fn legacy_integration_server_name(catalog_id: &str, slug: Option<&str>, many: bool) -> String {
    let mut name = whole_integration_server_name(catalog_id, slug, many);
    name.truncate(LEGACY_SERVER_NAME_MOST);
    name
}

/// An Integration's MCP server's name ([`integration_server_name`]) before
/// it is held to any length.
fn whole_integration_server_name(catalog_id: &str, slug: Option<&str>, many: bool) -> String {
    let clean = |text: &str| -> String { text.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect() };
    let mut name = clean(catalog_id).trim_start_matches(['-', '_']).to_owned();
    if name.is_empty() {
        name = "integration".to_owned();
    }
    if let Some(slug) = slug.filter(|slug| many && !slug.eq_ignore_ascii_case(pill_proto::integrations_exec::DEFAULT_PROFILE)) {
        let slug = clean(slug);
        if !slug.trim_matches(['-', '_']).is_empty() {
            name = format!("{name}_{slug}");
        }
    }
    let reserved = |name: &str| MCP_RESERVED_NAMES.iter().any(|kept| name.eq_ignore_ascii_case(kept) || name.replace('-', "_").eq_ignore_ascii_case(&kept.replace('-', "_")));
    if reserved(&name) {
        name = format!("int-{name}");
    }
    name
}

/// A server's name held to `most` characters, the same wherever it is
/// worked out (the hub naming a turn's servers, a purge's matcher): whole
/// where it fits; else as many of its first characters as fit (a `-` or
/// `_` they end with dropped), `-` and 6 hex digits of its whole name's
/// hash ([`SERVER_NAME_DOMAIN`]), so two names that begin alike are never
/// cut to one. With no room beside the hash, the hash alone, cut to `most`.
pub fn fit_server_name(full: &str, most: usize) -> String {
    if full.len() <= most {
        return full.to_owned();
    }
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(SERVER_NAME_DOMAIN);
    hash.update(full.as_bytes());
    let hash: String = hash.finalize()[..3].iter().map(|byte| format!("{byte:02x}")).collect();
    if most <= SERVER_NAME_TAIL {
        return hash[..most.min(hash.len())].to_owned();
    }
    let mut cut = most - SERVER_NAME_TAIL;
    while !full.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = full[..cut].trim_end_matches(['-', '_']);
    if head.is_empty() {
        return hash;
    }
    format!("{head}-{hash}")
}

/// Whether a hosted server is signed in for a thread: one that takes no
/// sign-in always; else its profile's sign-in is kept (`holds`) and was
/// made for that very server (`kept`, [`RemoteMcpTokens::signed_in_for`],
/// its host and port): a bundle's server the manifest added since the
/// owner signed in, or a profile whose region or own server's address
/// (`allow_custom_host`) changed since its key was kept, is signed out
/// until they sign in again, so a sign-in never goes to another origin.
pub(crate) fn remote_signed_in(signs_in: bool, holds: bool, kept: Option<&RemoteMcpTokens>, endpoint: &pill_plugin::integration::RemoteMcpEndpoint) -> bool {
    if !signs_in {
        return true;
    }
    holds && kept.is_some_and(|tokens| tokens.signed_in_for(&endpoint.url))
}

/// The hosted servers one use of an integration (a profile's, or with none
/// the whole integration's) reaches behind its one sign-in, each with
/// whether it is signed in there ([`remote_signed_in`]).
pub(crate) struct RemoteServers {
    pub auth: crate::integrations::RemoteMcpAuth,
    pub token_key: String,
    pub servers: Vec<(pill_plugin::integration::RemoteMcpEndpoint, bool)>,
}

/// [`RemoteServers`] of a `remote_mcp` integration, as its manifest and the
/// sign-in kept for it (`tokens`; none: signed out) say, or why its
/// manifest gives it none.
pub(crate) fn remote_servers(entry: &crate::integrations::Entry, profile: Option<&IntegrationProfileRow>, tokens: Option<&RemoteMcpTokenStore>) -> Result<RemoteServers, String> {
    let provider = profile.and_then(|p| p.provider.as_deref());
    let endpoints = entry.remote_mcp_endpoints(provider, &entry.kept_fields(profile))?;
    let auth = crate::integrations::remote_mcp_auth(entry, provider)?;
    let token_key = crate::remote_mcp::token_key(&entry.id, profile.map(|p| p.id.as_str()));
    let holds = auth.signs_in && tokens.is_some_and(|tokens| tokens.holds(&token_key));
    // A server is signed in only where the sign-in was made for it.
    let kept = if holds { tokens.and_then(|tokens| tokens.load(&token_key)).map(|(kept, _)| kept) } else { None };
    let servers = endpoints
        .into_iter()
        .map(|endpoint| {
            let signed_in = remote_signed_in(auth.signs_in, holds, kept.as_ref(), &endpoint);
            (endpoint, signed_in)
        })
        .collect();
    Ok(RemoteServers { auth, token_key, servers })
}

/// Whether a `remote_mcp` integration's use gives a thread any server at
/// all, as [`bridged_for`] gives them: signed in for one of those it
/// reaches (a bundle's added since the owner signed in leaves the others
/// usable), or one that signs in with nothing.
pub(crate) fn remote_ready(entry: &crate::integrations::Entry, profile: Option<&IntegrationProfileRow>, tokens: Option<&RemoteMcpTokenStore>) -> bool {
    remote_servers(entry, profile, tokens).is_ok_and(|reached| reached.servers.iter().any(|(_, signed_in)| *signed_in))
}

/// Whether the hub keeps a program's own sign-in (`oauth_pkce`) under
/// `token_key`: one made for no server's address (`resource`), as
/// [`crate::integrations::oauth_pkce`] makes them. A hosted server's kept
/// there from before the integration ran as a program is not one: its
/// profile is signed out until it signs in again.
pub(crate) fn program_signed_in(tokens: &RemoteMcpTokenStore, token_key: &str) -> bool {
    tokens.load(token_key).is_some_and(|(kept, _)| kept.resource.is_empty())
}

/// The profile key one server of a bundle's id is worked out from
/// ([`integration_server_id`]): the profile's (or connection's) key, a
/// `\0` and the server's id within the bundle, so it never meets another
/// profile's key nor another server's.
pub fn bundle_member_key(profile_key: &str, member: &str) -> String {
    format!("{profile_key}\0{member}")
}

/// One server of a bundle's name, as a harness is given it: the
/// integration's ([`integration_server_name`]) and `_<its id>`
/// (`google-workspace_gmail`), at most [`INTEGRATION_SERVER_NAME_MOST`]
/// characters, the id kept whole (its first 24, a character outside
/// letters, digits, `-` and `_` as `-`) and the integration's held to what
/// is left ([`fit_server_name`]: two profiles' never cut to one).
pub fn bundle_member_name(name: &str, member: &str) -> String {
    let member: String = member.chars().take(24).map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let name = fit_server_name(name, INTEGRATION_SERVER_NAME_MOST.saturating_sub(member.len() + 1));
    format!("{name}_{member}")
}

/// [`bundle_member_name`] as it was before names were held to
/// [`INTEGRATION_SERVER_NAME_MOST`], of a name as it was then
/// ([`legacy_integration_server_name`]): the integration's cut for the id
/// (its first 24 characters) to fit 64.
pub fn legacy_bundle_member_name(name: &str, member: &str) -> String {
    let member: String = member.chars().take(24).collect();
    let mut name = name.to_owned();
    let mut cut = LEGACY_SERVER_NAME_MOST.saturating_sub(member.len() + 1).min(name.len());
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    name.truncate(cut);
    format!("{name}_{member}")
}

/// A server's name met by another's a thread is given: its first
/// characters, `_` and the last 6 of its id ([`integration_server_id`],
/// lowercase), at most [`INTEGRATION_SERVER_NAME_MOST`]. The same wherever
/// it is worked out (the hub naming a turn's servers, a purge's matcher).
pub fn deduped_server_name(name: &str, id: &McpServerId) -> String {
    with_id_tail(name, id, INTEGRATION_SERVER_NAME_MOST)
}

/// [`deduped_server_name`] as it was before names were held to
/// [`INTEGRATION_SERVER_NAME_MOST`], of a name as it was then
/// ([`legacy_integration_server_name`], [`legacy_bundle_member_name`]): cut
/// to fit 64. What a transcript written then names the server by.
pub fn legacy_deduped_server_name(name: &str, id: &McpServerId) -> String {
    with_id_tail(name, id, LEGACY_SERVER_NAME_MOST)
}

/// `name` cut to leave room within `most` for `_` and the last 6 of `id`.
fn with_id_tail(name: &str, id: &McpServerId, most: usize) -> String {
    let id = id.as_str();
    let tail = id[id.len() - 6..].to_ascii_lowercase();
    let mut cut = most.saturating_sub(tail.len() + 1).min(name.len());
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}_{tail}", &name[..cut])
}

/// The longest a tool's own name may be, as a server named `server` gives
/// it, for its composed name (`mcp__<server>__<tool>`) to fit within
/// [`HARNESS_TOOL_NAME_MOST`]; never less than an alias needs.
pub fn tool_name_most(server: &str) -> usize {
    HARNESS_TOOL_NAME_MOST.saturating_sub(HARNESS_TOOL_NAME_FRAME + server.len()).max(TOOL_ALIAS_TAIL + 1)
}

/// A tool's alias's tail: 8 lowercase hex digits of
/// `SHA-256("pill.mcp.tool-alias.v1\0" || name)`.
fn tool_alias_hash(name: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(TOOL_ALIAS_DOMAIN);
    hash.update(name.as_bytes());
    hash.finalize()[..4].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A tool's name as a harness is given it, where at most `most` bytes fit
/// ([`tool_name_most`]): its own where it fits; else an alias that does,
/// the same on every list: as many of its first characters as fit (a `-`
/// or `_` they end with dropped; `t` where none is left), `_` and 8 hex
/// digits of its whole name's hash ([`tool_alias_hash`]). A call of it is
/// sent under its own ([`real_tool_name`]).
pub fn harness_tool_name(tool: &str, most: usize) -> std::borrow::Cow<'_, str> {
    if tool.len() <= most {
        return std::borrow::Cow::Borrowed(tool);
    }
    let room = most.max(TOOL_ALIAS_TAIL + 1) - TOOL_ALIAS_TAIL;
    let mut cut = room.min(tool.len());
    while !tool.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = tool[..cut].trim_end_matches(['-', '_']);
    let head = if head.is_empty() { "t" } else { head };
    std::borrow::Cow::Owned(format!("{head}_{}", tool_alias_hash(tool)))
}

/// Whether `alias` is an alias of `tool` ([`harness_tool_name`]) at any
/// length: its head the start of `tool` and its tail `tool`'s hash.
fn is_alias_of(alias: &str, tool: &str) -> bool {
    if alias == tool || alias.len() <= TOOL_ALIAS_TAIL || !alias.is_char_boundary(alias.len() - TOOL_ALIAS_TAIL) {
        return false;
    }
    let (head, tail) = alias.split_at(alias.len() - TOOL_ALIAS_TAIL);
    (tool.starts_with(head) || head == "t") && tail.strip_prefix('_').is_some_and(|hash| hash == tool_alias_hash(tool))
}

/// The tool a call of `name` is for, among a session's tools as the server
/// listed them (`tools`): `name` itself where the server lists it (none to
/// rename); else the one tool `name` is an alias of ([`harness_tool_name`]).
/// None where it is no alias of any, or of more than one (never guessed:
/// the call is then refused as a tool not listed).
fn real_tool_name<'a>(name: &str, tools: &'a [Value]) -> Option<&'a str> {
    let names = || tools.iter().filter_map(|tool| tool.get("name").and_then(Value::as_str));
    if names().any(|listed| listed == name) {
        return None;
    }
    let mut found = names().filter(|listed| is_alias_of(name, listed));
    match (found.next(), found.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

/// A `tools/call` held to its session's tools (`tools`): one that names an
/// alias ([`harness_tool_name`]) of exactly one of them names that tool's
/// own name from now on, so it is checked and sent as the server listed it.
fn unalias_call(message: &mut Value, tools: &[Value]) {
    let Some(name) = message.pointer("/params/name").and_then(Value::as_str) else { return };
    let Some(real) = real_tool_name(name, tools).map(str::to_owned) else { return };
    message["params"]["name"] = Value::String(real);
}

/// A list's tools (as [`crate::remote_mcp::tools_for_model`] kept them)
/// renamed as a harness is given them ([`harness_tool_name`], at most
/// `most` bytes each): one whose alias meets another tool's name or alias
/// on the list is left out, so no name a harness sees means two tools.
fn alias_listed(result: &mut Value, most: usize) {
    let Some(tools) = result.get_mut("tools").and_then(Value::as_array_mut) else { return };
    if tools.iter().all(|tool| tool.get("name").and_then(Value::as_str).is_none_or(|name| name.len() <= most)) {
        return;
    }
    let mut seen: HashSet<String> = tools.iter().filter_map(|tool| tool.get("name").and_then(Value::as_str)).filter(|name| name.len() <= most).map(str::to_owned).collect();
    tools.retain_mut(|tool| {
        let Some(name) = tool.get("name").and_then(Value::as_str).filter(|name| name.len() > most) else { return true };
        let alias = harness_tool_name(name, most).into_owned();
        if !seen.insert(alias.clone()) {
            return false;
        }
        tool["name"] = Value::String(alias);
        true
    });
}

/// Every Integration's MCP server a thread of `row` may use at `runtime`
/// (known), by `bridge`: for each enabled connection whose catalog entry is
/// `stdio_mcp` or `remote_mcp`, each profile (or, with none, the whole
/// integration) the record's integration access lets the thread use there
/// (`pill_record::resolve_integration_access_for_thread`: reach, sealed
/// projects, contacts, the runtime scope, a one-shot grant), at a level its
/// integration offers.
///
/// - `stdio_mcp`: on the machine that keeps it (the profile's, else the
///   connection's; one that names none is given to no one), reached from
///   any other place unless its owner turned that off on its connection
///   ([`crate::integrations::hosting_node`]), that machine paired and not
///   revoked, and its run plannable. `local` where the turn runs on that
///   machine itself (`in_place`, `node`), unless the hub must hold it
///   ([`crate::integrations::mcp_held_by_hub`], [`Bridge::outward_drafts`]).
///   One the hub signs in itself (`oauth_pkce`), only once its profile is
///   signed in.
/// - `remote_mcp`: called by the hub from anywhere, only once its profile
///   is signed in (or it signs in with nothing); never `local`.
///
/// Its name is [`integration_server_name`], unique among them.
pub fn bridged_for(store: &SqliteStore, bridge: &Bridge, row: &Thread, runtime: &EffectiveRuntime, node: Option<&NodeId>, in_place: bool) -> Result<Vec<BridgedServer>, StoreError> {
    Ok(bridged(store, bridge, row, runtime, node, in_place, true)?.into_iter().filter(|server| server.signed_in).collect())
}

/// The level a thread's use of an Integration's MCP server runs at: its
/// place's grant held to the profile's own level, then down to the
/// manifest's `runtime.proxy_max_tier` where it is called from elsewhere
/// than the machine that runs it (`proxied`: another machine, a sandbox, an
/// Isolated VM, or the hub for a hosted one), then to a level the
/// integration offers; none where it is below every one. Never lifted.
pub(crate) fn bridged_tier(entry: &crate::integrations::Entry, granted: CapabilityTier, own: CapabilityTier, proxied: bool) -> Option<CapabilityTier> {
    let granted = crate::integrations::proxy_granted(entry, granted.min(own), proxied);
    crate::integrations::effective_tier(entry, granted)
}

/// Every Integration's MCP server [`bridged_for`] works out, one signed out
/// too (`signed_in: false`). `resolving`: for a turn being
/// given them, so a `stdio_mcp` run its host could not plan is left out;
/// a call's check needs no run planned (its host was sent one, or not).
#[allow(clippy::too_many_arguments)]
fn bridged(store: &SqliteStore, bridge: &Bridge, row: &Thread, runtime: &EffectiveRuntime, node: Option<&NodeId>, in_place: bool, resolving: bool) -> Result<Vec<BridgedServer>, StoreError> {
    let connections = store.all::<IntegrationConnectionRow>()?;
    if !connections.iter().any(|connection| connection.enabled && bridge.catalog.get(&connection.integration_id).is_some_and(crate::integrations::is_mcp)) {
        return Ok(Vec::new());
    }
    let profiles = store.all::<IntegrationProfileRow>()?;
    let mut out: Vec<BridgedServer> = Vec::new();
    for connection in connections.iter().filter(|connection| connection.enabled) {
        let Some(entry) = bridge.catalog.get(&connection.integration_id) else { continue };
        if !crate::integrations::is_mcp(entry) {
            continue;
        }
        let own: Vec<&IntegrationProfileRow> = profiles.iter().filter(|profile| profile.integration_id == connection.integration_id).collect();
        let candidates: Vec<Option<&IntegrationProfileRow>> = if own.is_empty() { vec![None] } else { own.into_iter().map(Some).collect() };
        let mut usable: Vec<(BridgedServer, Option<String>, Option<String>)> = Vec::new();
        for profile in candidates {
            let Some(access) = pill_record::resolve_integration_access_for_thread(store, &row.id, &connection.integration_id, profile.map(|p| &p.id), Some(runtime), bridge.now)? else { continue };
            let own_tier = profile.map_or(CapabilityTier::Admin, |p| p.capability_tier);
            // The machine that runs it: a `stdio_mcp` server's host; a hosted
            // one is called by the hub, never by the caller's machine.
            let host = match entry.manifest.runtime.mode {
                RuntimeMode::StdioMcp => {
                    if access.node_id.is_none() {
                        continue;
                    }
                    let Ok(host) = crate::integrations::hosting_node(entry, crate::integrations::mcp_proxy_allowed(entry, connection), &access, Some(runtime)) else { continue };
                    Some(host)
                }
                RuntimeMode::RemoteMcp => None,
                RuntimeMode::Cli => continue,
            };
            // Called from another machine, a sandbox or an Isolated VM than
            // the one that runs it: held down to `runtime.proxy_max_tier`
            // as an `integration_exec` from there is (#23157).
            let proxied = host.as_ref().is_none_or(|host| *runtime != EffectiveRuntime::Node { node: host.clone() });
            let Some(tier) = bridged_tier(entry, access.capability_tier, own_tier, proxied) else { continue };
            let key = profile.map_or(connection.id.as_str(), |p| p.id.as_str());
            // Each server it reaches: one, or (a bundle behind one sign-in,
            // `runtime.remote_mcp_servers`) each of the bundle's under the
            // profile's one sign-in, by its id within the bundle.
            let reaches: Vec<(Reach, bool, Option<String>)> = match (entry.manifest.runtime.mode, host) {
                (RuntimeMode::StdioMcp, Some(host)) => {
                    if !host_ok(store, &host)? || (resolving && crate::integrations::plan_mcp_run_for_tier(entry, profile, Some(tier)).is_err()) {
                        continue;
                    }
                    // One the hub signs in itself is given only while the
                    // hub keeps a sign-in of its own for it.
                    let signs_in = crate::integrations::oauth_pkce::signs_in(entry, profile.and_then(|p| p.provider.as_deref()));
                    let signed_in = !signs_in || bridge.tokens.as_ref().is_some_and(|tokens| program_signed_in(tokens, &crate::remote_mcp::token_key(&connection.integration_id, profile.map(|p| p.id.as_str()))));
                    vec![(Reach::Host(host), signed_in, None)]
                }
                (RuntimeMode::RemoteMcp, _) => {
                    let Ok(RemoteServers { auth, token_key, servers }) = remote_servers(entry, profile, bridge.tokens.as_ref()) else { continue };
                    servers
                        .into_iter()
                        .map(|(endpoint, signed_in)| {
                            let plan = RemotePlan { integration: connection.integration_id.clone(), server_name: endpoint.name, url: endpoint.url, headers: endpoint.headers, token_key: token_key.clone(), tier, auth: auth.clone(), tool_most: usize::MAX };
                            (Reach::Remote(plan), signed_in, endpoint.id)
                        })
                        .collect()
                }
                _ => continue,
            };
            for (reach, signed_in, member) in reaches {
                let held = matches!(reach, Reach::Remote(_)) || crate::integrations::mcp_held_by_hub(entry, tier) || (bridge.outward_drafts && outward_email_cal::gated(&entry.id));
                let local = !held && in_place && matches!(&reach, Reach::Host(host) if Some(host) == node);
                let id = match &member {
                    Some(member) => integration_server_id(&connection.integration_id, &bundle_member_key(key, member)),
                    // A `stdio_mcp` server at a level that pins its own
                    // switches: that level's server, still held by the hub
                    // as its level says.
                    None => stdio_server_id(entry, &connection.integration_id, key, tier),
                };
                let server = BridgedServer { id, name: String::new(), reach, tier, local, signed_in, source: (connection.integration_id.clone(), profile.map(|p| p.id.clone())) };
                usable.push((server, profile.map(|p| p.slug.clone()), member));
            }
        }
        // Named as a turn is given them: the signed-in profiles counted
        // (a bundle's servers are one profile's).
        let mut signed_in_profiles: Vec<Option<&str>> = Vec::new();
        for (server, slug, _) in &usable {
            if server.signed_in && !signed_in_profiles.contains(&slug.as_deref()) {
                signed_in_profiles.push(slug.as_deref());
            }
        }
        let many = signed_in_profiles.len() > 1;
        for (mut server, slug, member) in usable {
            server.name = integration_server_name(&entry.id, slug.as_deref(), many);
            if let Some(member) = member {
                server.name = bundle_member_name(&server.name, &member);
            }
            if server.signed_in && out.iter().any(|held| held.signed_in && held.name == server.name) {
                server.name = deduped_server_name(&server.name, &server.id);
            }
            // Its tools' names are held to what fits beside its own.
            if let Reach::Remote(plan) = &mut server.reach {
                plan.tool_most = tool_name_most(&server.name);
            }
            out.push(server);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.as_str().cmp(b.id.as_str())));
    Ok(out)
}

/// The Integrations' `stdio_mcp` servers each of `hosts` runs: every
/// enabled connection's profile (or, with none, its whole use) kept on that
/// machine (the profile's, else the connection's), the machine paired and
/// not revoked, as [`crate::integrations::plan_mcp_run`] plans it, and once
/// more for each level it offers that pins its own switches
/// ([`crate::integrations::plan_mcp_run_for_tier`]), under that level's id
/// ([`integration_tier_server_id`]). A server starts only when a session
/// opens it. Its `transport` names no command and it carries no secret
/// ([`McpHostSpec::integration`]).
fn hosted_integrations(store: &SqliteStore, catalog: &Known, hosts: &[NodeId]) -> Result<HashMap<NodeId, Vec<McpHostSpec>>, StoreError> {
    let mut out: HashMap<NodeId, Vec<McpHostSpec>> = HashMap::new();
    let connections = store.all::<IntegrationConnectionRow>()?;
    if !connections.iter().any(|connection| connection.enabled && catalog.get(&connection.integration_id).is_some_and(|entry| entry.manifest.runtime.mode == RuntimeMode::StdioMcp)) {
        return Ok(out);
    }
    let profiles = store.all::<IntegrationProfileRow>()?;
    for connection in connections.iter().filter(|connection| connection.enabled) {
        let Some(entry) = catalog.get(&connection.integration_id).filter(|entry| entry.manifest.runtime.mode == RuntimeMode::StdioMcp) else { continue };
        let own: Vec<&IntegrationProfileRow> = profiles.iter().filter(|profile| profile.integration_id == connection.integration_id).collect();
        let many = own.len() > 1;
        let candidates: Vec<Option<&IntegrationProfileRow>> = if own.is_empty() { vec![None] } else { own.into_iter().map(Some).collect() };
        for profile in candidates {
            let Some(host) = profile.and_then(|p| p.node_id.clone()).or_else(|| connection.default_node_id.clone()) else { continue };
            if !hosts.contains(&host) || !host_ok(store, &host)? {
                continue;
            }
            let key = profile.map_or(connection.id.as_str(), |p| p.id.as_str());
            let pinned = entry.offered_tiers().into_iter().filter(|tier| crate::integrations::mcp_tier_pins(entry, *tier).is_some()).map(Some);
            for tier in std::iter::once(None).chain(pinned) {
                let run = match crate::integrations::plan_mcp_run_for_tier(entry, profile, tier) {
                    Ok(run) => run,
                    Err(why) => {
                        eprintln!("pill-hub: {}'s MCP server{} is not hosted: {why}", entry.name(), tier.map(|tier| format!(" at {}", tier.as_str())).unwrap_or_default());
                        continue;
                    }
                };
                out.entry(host.clone()).or_default().push(McpHostSpec {
                    id: match tier {
                        Some(tier) => integration_tier_server_id(&connection.integration_id, key, tier),
                        None => integration_server_id(&connection.integration_id, key),
                    },
                    name: integration_server_name(&entry.id, profile.map(|p| p.slug.as_str()), many),
                    transport: McpTransport::Stdio { command: String::new(), args: Vec::new(), cwd: None, env: std::collections::BTreeMap::new() },
                    secrets: std::collections::BTreeMap::new(),
                    integration: Some(run),
                });
            }
        }
    }
    Ok(out)
}

/// The servers each of `hosts` runs: live, on, hosted there, in name
/// order. A host that may host none (revoked, a sandbox's, unknown) runs
/// none: its catalog is empty, so it stops what it ran.
fn hosted_rows(store: &SqliteStore, hosts: &[NodeId]) -> Result<HashMap<NodeId, Vec<McpServerRow>>, StoreError> {
    let mut out: HashMap<NodeId, Vec<McpServerRow>> = hosts.iter().map(|host| (host.clone(), Vec::new())).collect();
    let able: Vec<NodeId> = hosts.iter().filter_map(|host| host_ok(store, host).map(|ok| ok.then(|| host.clone())).transpose()).collect::<Result<_, _>>()?;
    for row in store.all::<McpServerRow>()? {
        if row.on && able.contains(&row.host_node) {
            out.entry(row.host_node.clone()).or_default().push(row);
        }
    }
    for rows in out.values_mut() {
        rows.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.as_str().cmp(b.id.as_str())));
    }
    Ok(out)
}

/// What a host whose link said `said` is told it runs: its own servers and
/// its Integrations', by name, as it can read them. One without Pill's own
/// secret helper is told of the system's in its place
/// ([`pill_proto::integrations_exec::IntegrationRunSpec::lower_secret_env_helper`]):
/// it would drop the whole catalog over the one it cannot read. Before the
/// catalog's [`fingerprint`], which is so of what the host was sent.
fn catalog_servers(own: Vec<McpHostSpec>, integrations: Vec<McpHostSpec>, said: LinkSpeaks) -> Vec<McpHostSpec> {
    let mut servers = own;
    servers.extend(integrations);
    if !said.secret_env_helper {
        for run in servers.iter_mut().filter_map(|server| server.integration.as_mut()) {
            run.lower_secret_env_helper();
        }
    }
    servers.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.as_str().cmp(b.id.as_str())));
    servers
}

/// A hash of what a catalog holds, its secrets' values included, so a
/// rotated secret is sent again: kept in memory, never the values.
fn fingerprint(servers: &[McpHostSpec]) -> String {
    pill_proto::sha256_hex(serde_json::to_string(servers).unwrap_or_default().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::McpTransport;

    fn id<T: std::str::FromStr>(prefix: &str, n: u8) -> T
    where
        T::Err: std::fmt::Debug,
    {
        format!("{prefix}01ARZ3NDEKTSV4RRFFQ69G5F{n:02}").parse().unwrap()
    }

    fn spec(secret: &str) -> McpHostSpec {
        McpHostSpec {
            id: id("mcp_", 1),
            name: "docs".into(),
            transport: McpTransport::Http { url: "https://mcp.example.test/mcp".into(), headers: BTreeMap::new() },
            secrets: BTreeMap::from([("Authorization".into(), secret.into())]),
            integration: None,
        }
    }

    /// A catalog is sent again when a secret in it changed, and its hash
    /// never holds the secret itself.
    #[test]
    fn a_catalogs_print_follows_its_secrets_and_never_shows_them() {
        let (a, b) = (fingerprint(&[spec("Bearer one")]), fingerprint(&[spec("Bearer two")]));
        assert_ne!(a, b);
        assert_eq!(a, fingerprint(&[spec("Bearer one")]));
        assert!(!a.contains("Bearer") && !a.contains("one") && a.len() == 64, "{a}");
        assert!(format!("{:?}", spec("Bearer one")).contains("Authorization") && !format!("{:?}", spec("Bearer one")).contains("Bearer one"), "a spec's Debug names its secrets, never their values");
        // An Integration's run is in it too: a profile's change, or its
        // confinement, sends the catalog again.
        let run = |proxied: bool| McpHostSpec { secrets: BTreeMap::new(), integration: Some(pill_proto::integrations_exec::IntegrationRunSpec { integration_id: "perplexity".into(), profile: "default".into(), program: "perplexity-mcp".into(), proxied, ..Default::default() }), ..spec("") };
        assert_ne!(fingerprint(&[run(true)]), fingerprint(&[run(false)]));
        assert_ne!(fingerprint(&[run(true)]), fingerprint(&[McpHostSpec { integration: None, ..run(true) }]));
    }

    /// A catalog that names Pill's own secret helper goes as it is to a host
    /// that said it has one, and with the system's in its place to one from
    /// before it, which could read none of the catalog otherwise. No manifest
    /// that passes its checks makes one today (a server names no helper), so
    /// it is held here: what the link said, then the catalog worked out by it.
    #[tokio::test]
    async fn a_catalog_names_the_secret_helper_only_to_a_host_that_has_it() {
        use pill_proto::integrations_exec::{IntegrationRunSpec, SeedFile, SeedPart, INTEGRATION_SECRET_ENV_HELPER_FEATURE};
        let run = |part: SeedPart, helper: &str| IntegrationRunSpec {
            integration_id: "example".into(),
            profile: "work".into(),
            program: "example-mcp".into(),
            exec_helpers: vec![helper.into()],
            seed_files: vec![SeedFile { path: "c.json".into(), parts: vec![SeedPart::Text("[\"".into()), part, SeedPart::Text("\"]".into())], ..SeedFile::default() }],
            ..IntegrationRunSpec::default()
        };
        let hosted = |run: IntegrationRunSpec| McpHostSpec { id: id("mcp_", 2), name: "a-first".into(), secrets: BTreeMap::new(), integration: Some(run), ..spec("") };
        let planned = hosted(run(SeedPart::SecretEnvHelper, "pill-printenv"));
        let lowered = hosted(run(SeedPart::Text("printenv".into()), "printenv"));
        let mut prints = Vec::new();
        for (name, has) in [("catalog-helper-old", false), ("catalog-helper", true)] {
            let (hub, node, _sent, dir) = a_hub(name).await;
            let mut takes = vec![HUB_MCP_PROXY_FEATURE.to_owned()];
            takes.extend(has.then(|| INTEGRATION_SECRET_ENV_HELPER_FEATURE.to_owned()));
            hub.link_up(&node, 1, &takes, false).await;
            let said = *hub.state().speaks.get(&node).expect("it speaks");
            assert_eq!(said.secret_env_helper, has);
            let servers = catalog_servers(vec![spec("Bearer one")], vec![planned.clone()], said);
            let wanted = if has { &planned } else { &lowered };
            assert_eq!(servers, [wanted.clone(), spec("Bearer one")], "{name}: the rest of it as it was, by name");
            let wire = serde_json::to_string(&HubFrame::McpHostCatalog(McpHostCatalog { id: "c".into(), servers: servers.clone() })).unwrap();
            assert_eq!((wire.contains("secret_env_helper"), wire.contains("pill-printenv")), (has, has), "{name}: {wire}");
            prints.push(fingerprint(&servers));
            let _ = std::fs::remove_dir_all(&dir);
        }
        assert_ne!(prints[0], prints[1], "a host that gains the helper is sent its catalog again");
    }

    /// The mark of a call of a thread no turn of which was written yet.
    const NO_TURN: TurnMark = TurnMark::Before { started_seq: 0, ended_seq: 0 };

    /// The hub's own: a record with one paired node, its keys, an outbox
    /// with a line for that node (what it is sent, read back), and the
    /// transcripts the record reads.
    async fn a_hub(name: &str) -> (Arc<McpHub>, NodeId, tokio::sync::mpsc::Receiver<crate::outbox::Out>, std::path::PathBuf) {
        let dir = crate::nodes::door_tests::scratch(&format!("mcp-proxy-{name}"));
        let (record, _owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, sent) = outbox.line();
        outbox.put(&node, 1, line);
        (McpHub::new(record, keys, outbox, transcripts), node, sent, dir)
    }

    /// Every frame sent down a line so far, taken out.
    fn frames(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> Vec<HubFrame> {
        let mut out = Vec::new();
        while let Ok(item) = sent.try_recv() {
            if let crate::outbox::Out::Frame(text) = item {
                if let Ok(frame) = serde_json::from_str::<HubFrame>(&text) {
                    out.push(frame);
                }
            }
        }
        out
    }

    fn replies(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> Vec<McpProxyReply> {
        frames(sent).into_iter().filter_map(|frame| if let HubFrame::McpProxyReply(reply) = frame { Some(reply) } else { None }).collect()
    }

    fn req(call_id: &str, message: serde_json::Value) -> McpProxyReq {
        McpProxyReq { call_id: call_id.into(), thread: id("thr_", 1), server: id("mcp_", 1), session_id: Some("s".into()), message, expects_reply: true }
    }

    /// M1: past [`CHECKING_MOST`] messages being checked at once, over
    /// every caller, a request is answered busy at once (never queued) and
    /// a notification dropped; with room again, one is checked as ever.
    #[tokio::test]
    async fn past_the_check_limit_a_request_is_answered_busy_and_a_notification_dropped() {
        let (hub, node, mut sent, dir) = a_hub("check-limit").await;
        let held = hub.checking.clone().try_acquire_many_owned(CHECKING_MOST as u32).unwrap();
        hub.take_req(&node, req("c-1", serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })));
        hub.take_req(&node, req("c-2", serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })));
        let got = replies(&mut sent);
        assert_eq!(got.len(), 1, "the request alone is answered: {got:?}");
        assert_eq!((got[0].call_id.as_str(), got[0].error.as_deref()), ("c-1", Some(BUSY)));
        assert_eq!(got[0].message.as_ref().and_then(|m| m.pointer("/error/code")).and_then(serde_json::Value::as_i64), Some(MCP_BUSY));
        drop(held);
        hub.take_req(&node, req("c-3", serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call" })));
        let answered = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(reply) = replies(&mut sent).into_iter().next() {
                    break reply;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("checked and answered");
        assert_ne!(answered.error.as_deref(), Some(BUSY), "checked, not refused as busy: {answered:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #29511 Part 1: a relayed `initialize` is given up on after the
    /// handshake time and its grace (so its caller hears the server stuck
    /// starting long before a harness's 60s post-cancel watchdog), any other
    /// request after the call time.
    #[test]
    fn a_relayed_initialize_is_waited_for_the_handshake_time_and_a_call_for_the_call_time() {
        let init = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        assert_eq!(relay_wait(&init), Duration::from_millis(pill_proto::MCP_PROXY_INIT_TIMEOUT_MS) + CALL_GRACE);
        assert!(relay_wait(&init) < Duration::from_secs(60));
        for other in [serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "x" } }), serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" })] {
            assert_eq!(relay_wait(&other), Duration::from_millis(MCP_PROXY_CALL_TIMEOUT_MS) + CALL_GRACE, "{other}");
        }
    }

    /// What a turn was given and may not use any more is closed on the
    /// connection its link-up is for, or on a newer one that takes the hub's
    /// MCP servers: never on one that does not, for which it stays owed until
    /// one that does comes up.
    #[tokio::test]
    async fn a_close_owed_to_a_replaced_connection_goes_only_where_it_is_taken() {
        let takes = [HUB_MCP_PROXY_FEATURE.to_owned()];
        let closes = |sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>| frames(sent).iter().filter(|frame| matches!(frame, HubFrame::McpProxyClose(_))).count();
        for newer_takes in [true, false] {
            let (hub, node, mut first, dir) = a_hub(if newer_takes { "owed-newer" } else { "owed-newer-old" }).await;
            let (thread, server): (ThreadId, McpServerId) = (id("thr_", 1), id("mcp_", 1));
            // Of a thread the record does not hold: it may use nothing.
            hub.state().note_given((node.clone(), thread.clone()), Given { runtime: EffectiveRuntime::Node { node: node.clone() }, servers: vec![server.clone()], turn: None });
            let (reached, go) = hub.outbox.pause_at(GIVEN_CHECKED);
            let linking = {
                let (hub, node, takes) = (hub.clone(), node.clone(), takes.clone());
                tokio::spawn(async move { hub.link_up(&node, 1, &takes, false).await })
            };
            tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("what it was given is checked");
            let (line, mut second) = hub.outbox.line();
            assert!(hub.outbox.put(&node, 2, line).installed());
            hub.link_up(&node, 2, if newer_takes { &takes } else { &[] }, false).await;
            assert_eq!(hub.speaks(&node), newer_takes);
            go.notify_one();
            linking.await.unwrap();
            assert_eq!(closes(&mut first), 0, "replaced: sent nothing more");
            if newer_takes {
                assert!(closes(&mut second) > 0, "closed on the newer one");
                assert_eq!(hub.owed_to(&node), 0);
                // One owed only once the newer one took what was owed goes
                // on it now, never left for a connection after it.
                hub.send_on_or_owe(&node, Some(1), &thread, &server);
                assert_eq!((closes(&mut second), hub.owed_to(&node)), (1, 0));
                // An older connection's link-up changes nothing of it.
                hub.link_up(&node, 1, &[], false).await;
                hub.link_up(&node, 1, &takes, true).await;
                assert!(hub.hosts_now(&node), "still the newer one's word");
            } else {
                assert_eq!(closes(&mut second), 0, "it does not take them");
                assert_eq!(hub.owed_to(&node), 1);
                let (line, mut third) = hub.outbox.line();
                assert!(hub.outbox.put(&node, 3, line).installed());
                hub.link_up(&node, 3, &takes, false).await;
                assert_eq!((closes(&mut third), hub.owed_to(&node)), (1, 0), "closed on the next that does");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// F7: a call past its time is failed to its caller as too slow (the
    /// host's own code, never an access refusal), cancelled on its host
    /// (a connected one, told under the hub's own id), and forgotten.
    #[tokio::test]
    async fn a_call_past_its_time_is_failed_as_too_slow_and_cancelled() {
        let (hub, node, mut sent, dir) = a_hub("too-slow").await;
        let host: NodeId = id("nod_", 9);
        let (line, mut at_host) = hub.outbox.line();
        hub.outbox.put(&host, 2, line);
        let request = serde_json::json!(5);
        hub.state().pending.insert(
            "mcp-1".into(),
            Pending { caller: node.clone(), caller_call: "c-slow".into(), thread: id("thr_", 1), server: id("mcp_", 1), host, session_id: Some("s".into()), request: Some(request.clone()), deadline: Instant::now() - Duration::from_secs(1), mark: NO_TURN, shape: None, is_init: false, integration: None, opened_session: false, expiry_watch: None, outward_settle: None, started: Instant::now() },
        );
        hub.sweep();
        let told = frames(&mut at_host);
        assert!(matches!(told.as_slice(), [HubFrame::McpProxyCancel(c)] if c.call_id == "mcp-1" && c.thread == id::<ThreadId>("thr_", 1) && c.server == id::<McpServerId>("mcp_", 1)), "cancelled on its host: {told:?}");
        let to_caller = frames(&mut sent);
        assert!(!to_caller.iter().any(|f| matches!(f, HubFrame::McpProxyCancel(_))), "the cancel is its host's, never its caller's: {to_caller:?}");
        let got: Vec<McpProxyReply> = to_caller.into_iter().filter_map(|frame| if let HubFrame::McpProxyReply(reply) = frame { Some(reply) } else { None }).collect();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!((got[0].call_id.as_str(), got[0].error.as_deref()), ("c-slow", Some(TOO_SLOW)));
        let message = got[0].message.clone().unwrap();
        assert_eq!((message.pointer("/error/code").and_then(serde_json::Value::as_i64), message["id"].clone()), (Some(MCP_HOST_OFFLINE), request));
        assert!(hub.state().pending.is_empty(), "forgotten");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn turn_started() -> pill_proto::wire::TurnMark {
        pill_proto::wire::TurnMark::Started { harness: None, model: None, member: false, grant: None }
    }

    fn turn_ended() -> pill_proto::wire::TurnMark {
        pill_proto::wire::TurnMark::Ended { outcome: pill_proto::wire::TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false }
    }

    /// `turns` written to `thread`'s transcript by `node`, from piece `seq`.
    async fn written(hub: &McpHub, node: &NodeId, thread: &ThreadId, seq: u64, turns: Vec<pill_proto::wire::TurnMark>) {
        for (seq, turn) in (seq..).zip(turns) {
            let piece = pill_proto::wire::EntryFrame { thread: thread.clone(), seq, at: 1_000, block: 0, open: false, entry: None, detail: None, turn: Some(turn), ask: None, retract: false };
            assert_eq!(hub.transcripts.take(node, &piece), crate::transcripts::Taken::Next);
            hub.transcripts.write(node, piece).await;
        }
        hub.transcripts.flush().await;
    }

    /// `thread`'s mark for a message of `node` taken in now.
    fn mark_now(hub: &McpHub, node: &NodeId, thread: &ThreadId) -> TurnMark {
        TurnMark::of(hub.transcripts.view(thread).as_ref(), node)
    }

    /// itm_01MAJSM0HPJS92ARWGWSXEG78S: a call taken in before its turn's
    /// start was written fails, and is cancelled on its host, at the first
    /// sweep after that turn, though it started and ended between two
    /// sweeps; one between turns stands until a turn comes and goes.
    #[tokio::test]
    async fn an_early_host_call_ends_with_a_turn_shorter_than_a_sweep() {
        let (hub, node, mut sent, dir) = a_hub("short-turn").await;
        let host: NodeId = id("nod_", 9);
        let (line, mut at_host) = hub.outbox.line();
        hub.outbox.put(&host, 2, line);
        let thread: ThreadId = id("thr_", 1);
        let call = |hub_id: &str| {
            let pending = Pending { caller: node.clone(), caller_call: format!("c-{hub_id}"), thread: thread.clone(), server: id("mcp_", 1), host: host.clone(), session_id: Some("s".into()), request: Some(serde_json::json!(1)), deadline: Instant::now() + Duration::from_secs(600), mark: mark_now(&hub, &node, &thread), shape: None, is_init: false, integration: None, opened_session: false, expiry_watch: None, outward_settle: None, started: Instant::now() };
            hub.state().pending.insert(hub_id.into(), pending);
        };
        // What a sweep told the host and the caller of `hub_id`.
        let mut swept = |hub_id: &str| {
            hub.sweep();
            let cancelled = frames(&mut at_host).iter().filter(|f| matches!(f, HubFrame::McpProxyCancel(c) if c.call_id == hub_id && c.thread == thread)).count();
            let told: Vec<(i64, Option<String>)> = replies(&mut sent)
                .into_iter()
                .filter(|reply| reply.call_id == format!("c-{hub_id}"))
                .map(|reply| (reply.message.as_ref().and_then(|m| m.pointer("/error/code")).and_then(Value::as_i64).unwrap_or_default(), reply.error))
                .collect();
            (cancelled, told)
        };
        let ended = (1, vec![(MCP_ACCESS_DENIED, Some(TURN_ENDED.to_owned()))]);

        // The thread's first turn, over before any sweep.
        call("mcp-1");
        assert_eq!(swept("mcp-1"), (0, vec![]), "its turn not written yet");
        written(&hub, &node, &thread, 1, vec![turn_started(), turn_ended()]).await;
        assert_eq!(swept("mcp-1"), ended);
        assert!(hub.state().pending.is_empty());

        // Between turns: stands with none since, however often looked at;
        // a turn that came and went ends it, as one seen open would.
        call("mcp-2");
        assert_eq!(swept("mcp-2"), (0, vec![]));
        assert_eq!(swept("mcp-2"), (0, vec![]), "no turn since: never cancelled");
        assert!(hub.state().pending.contains_key("mcp-2"));
        written(&hub, &node, &thread, 3, vec![turn_started(), turn_ended()]).await;
        assert_eq!(swept("mcp-2"), ended);

        // Its turn seen open first, then over: as ever.
        call("mcp-3");
        written(&hub, &node, &thread, 5, vec![turn_started()]).await;
        assert_eq!(swept("mcp-3"), (0, vec![]), "its turn is open");
        assert_eq!(hub.state().pending["mcp-3"].mark, TurnMark::Open(5));
        written(&hub, &node, &thread, 6, vec![turn_ended()]).await;
        assert_eq!(swept("mcp-3"), ended);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MAJSM0HPJS92ARWGWSXEG78S: as above, a hosted server's call:
    /// stopped, and its caller told.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_early_remote_call_ends_with_a_turn_shorter_than_a_sweep() {
        let (dir, hub, server, plan, key, node, mut sent) = flaky("mcp-proxy-remote-short-turn").await;
        hub.set_remote_list_attempt_timeout(Duration::from_secs(60));
        hub.call_budget_ms.store(120_000, Ordering::Relaxed);
        let thread = key.0.clone();
        let under_way = |call_id: &str| hub.state().remote_calls.values().find(|call| call.caller_call == call_id).map(|call| call.abort.clone());
        // The thread's first turn, over before any sweep.
        server.then("tools/list", Step::Hang);
        hub.forward_remote(&node, proxied("c-1", &key, list_of(1)), plan.clone(), mark_now(&hub, &node, &thread), None).unwrap();
        let abort = under_way("c-1").expect("under way");
        written(&hub, &node, &thread, 1, vec![turn_started(), turn_ended()]).await;
        hub.sweep();
        assert!(abort.is_aborted() && under_way("c-1").is_none(), "stopped");
        let told = reply_to(&mut sent, "c-1").await;
        assert_eq!((told.message.as_ref().unwrap()["error"]["code"].as_i64(), told.error.as_deref()), (Some(MCP_ACCESS_DENIED), Some(TURN_ENDED)));

        // Between turns: stands with none since, until one comes and goes.
        server.then("tools/list", Step::Hang);
        hub.forward_remote(&node, proxied("c-2", &key, list_of(2)), plan.clone(), mark_now(&hub, &node, &thread), None).unwrap();
        let abort = under_way("c-2").expect("under way");
        hub.sweep();
        hub.sweep();
        assert!(!abort.is_aborted() && under_way("c-2").is_some(), "no turn since: never stopped");
        assert!(replies(&mut sent).is_empty(), "nor its caller told anything");
        written(&hub, &node, &thread, 3, vec![turn_started(), turn_ended()]).await;
        hub.sweep();
        assert!(abort.is_aborted());
        assert_eq!(reply_to(&mut sent, "c-2").await.error.as_deref(), Some(TURN_ENDED));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What ends a call taken in with no turn open: a turn that came and
    /// went, or another place running the thread; never the end still owed
    /// by the turn before (one the hub ended itself, its own end late).
    #[tokio::test]
    async fn an_early_calls_mark_is_over_with_its_own_turn_alone() {
        let (hub, node, _sent, dir) = a_hub("turn-mark").await;
        let thread: ThreadId = id("thr_", 1);
        let now = |mark: TurnMark, caller: &NodeId| mark.now(hub.transcripts.view(&thread).as_ref(), caller);
        assert_eq!(mark_now(&hub, &node, &thread), NO_TURN);
        assert_eq!(now(NO_TURN, &node), Some(NO_TURN), "nothing written yet");
        written(&hub, &node, &thread, 1, vec![turn_started()]).await;
        assert_eq!(now(NO_TURN, &node), Some(TurnMark::Open(1)));
        // Another place's thread now: over for a caller that is not it.
        assert_eq!(now(NO_TURN, &id("nod_", 8)), None);

        // Ended by the hub, its own end not written yet: a call of the next
        // turn stands as that end comes, and is over with its own turn.
        let outcome = crate::transcripts::Meta::Outcome { outcome: pill_proto::wire::TurnOutcome::Interrupted, error: None };
        hub.transcripts.set(&thread, crate::transcripts::Meta::Cut(1));
        hub.transcripts.set_durable(&thread, outcome).await;
        assert_eq!(now(TurnMark::Open(1), &node), None, "its open turn ended");
        assert_eq!(now(NO_TURN, &node), None, "started and ended since");
        let early = mark_now(&hub, &node, &thread);
        assert_eq!(early, TurnMark::Before { started_seq: 1, ended_seq: 0 });
        written(&hub, &node, &thread, 2, vec![turn_ended()]).await;
        assert_eq!(now(early, &node), Some(early), "the turn before's own end, late");
        written(&hub, &node, &thread, 3, vec![turn_started(), turn_ended()]).await;
        assert_eq!(now(early, &node), None);

        // A turn that ended with no start written (it never began).
        let between = mark_now(&hub, &node, &thread);
        written(&hub, &node, &thread, 5, vec![turn_ended()]).await;
        assert_eq!(now(between, &node), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn bound(caller: &NodeId, host: &NodeId, last: Instant) -> Bound {
        Bound { caller: caller.clone(), host: host.clone(), last, touch: 0, window: last, notices: 0, notice_bytes: 0, tools: None }
    }

    /// P2-B: a host at [`SESSIONS_PER_HOST_MOST`] makes room by forgetting
    /// the session there idle longest (none of its calls under way), handed
    /// back to be closed on its host; another host's sessions never count;
    /// with every one busy, a refusal.
    #[test]
    fn a_full_host_makes_room_by_its_session_idle_longest() {
        let (caller, host, elsewhere): (NodeId, NodeId, NodeId) = (id("nod_", 1), id("nod_", 2), id("nod_", 3));
        let mut state = State::default();
        let start = Instant::now();
        let key = |n: usize| -> SessionKey { (id("thr_", (n % 90) as u8 + 1), id("mcp_", (n / 90) as u8 + 1), Some(format!("s-{n}"))) };
        for n in 0..SESSIONS_PER_HOST_MOST {
            state.sessions.insert(key(n), bound(&caller, &host, start + Duration::from_millis(n as u64)));
        }
        state.sessions.insert(key(SESSIONS_PER_HOST_MOST + 100), bound(&caller, &elsewhere, start));
        assert_eq!(McpHub::make_room(&mut state, &elsewhere), Ok(None), "room on another host");
        // The oldest has a call under way: the next oldest goes.
        let (thread, server, session_id) = key(0);
        state.pending.insert(
            "mcp-1".into(),
            Pending { caller: caller.clone(), caller_call: "c".into(), thread, server, host: host.clone(), session_id, request: None, deadline: start + Duration::from_secs(60), mark: NO_TURN, shape: None, is_init: false, integration: None, opened_session: false, expiry_watch: None, outward_settle: None, started: start },
        );
        assert_eq!(McpHub::make_room(&mut state, &host), Ok(Some(key(1))));
        assert_eq!(state.sessions.values().filter(|b| b.host == host).count(), SESSIONS_PER_HOST_MOST - 1);
        assert_eq!(McpHub::make_room(&mut state, &host), Ok(None), "under the cap now");
        // Every one busy: refused.
        state.sessions.insert(key(1), bound(&caller, &host, start));
        for n in 1..SESSIONS_PER_HOST_MOST {
            let (thread, server, session_id) = key(n);
            state.pending.insert(format!("mcp-b{n}"), Pending { caller: caller.clone(), caller_call: "c".into(), thread, server, host: host.clone(), session_id, request: None, deadline: start, mark: NO_TURN, shape: None, is_init: false, integration: None, opened_session: false, expiry_watch: None, outward_settle: None, started: start });
        }
        assert_eq!(McpHub::make_room(&mut state, &host), Err((MCP_BUSY, TOO_MANY_SESSIONS)));
    }

    /// Sessions last used at the very same instant (a coarse clock) still
    /// go in the order they were used, whatever order the map gives them.
    #[test]
    fn a_full_host_breaks_a_tie_of_idle_sessions_by_the_order_they_were_used() {
        let (caller, host): (NodeId, NodeId) = (id("nod_", 1), id("nod_", 2));
        let mut state = State::default();
        let start = Instant::now();
        let key = |n: usize| -> SessionKey { (id("thr_", (n % 90) as u8 + 1), id("mcp_", (n / 90) as u8 + 1), Some(format!("s-{n}"))) };
        // Used last to first: the highest `n` is idle longest.
        for n in 0..SESSIONS_PER_HOST_MOST {
            state.sessions.insert(key(n), Bound { touch: (SESSIONS_PER_HOST_MOST - n) as u64, ..bound(&caller, &host, start) });
        }
        for (more, n) in (0..SESSIONS_PER_HOST_MOST).rev().take(8).enumerate() {
            assert_eq!(McpHub::make_room(&mut state, &host), Ok(Some(key(n))));
            let newer = Bound { touch: (SESSIONS_PER_HOST_MOST + 1 + more) as u64, ..bound(&caller, &host, start) };
            state.sessions.insert(key(SESSIONS_PER_HOST_MOST + more), newer);
        }
    }

    /// F4: a session new to a full host is refused before anything is
    /// evicted when its thread's or its host's calls under way are at their
    /// most; with room for the call, the idlest session goes, and only then.
    #[test]
    fn a_full_host_evicts_nothing_for_a_call_refused_by_the_calls_under_way() {
        let (caller, host): (NodeId, NodeId) = (id("nod_", 1), id("nod_", 2));
        let start = Instant::now();
        let key = |n: usize| -> SessionKey { (id("thr_", (n % 90) as u8 + 1), id("mcp_", (n / 90) as u8 + 1), Some(format!("s-{n}"))) };
        let pending = |n: usize, thread: ThreadId| Pending { caller: caller.clone(), caller_call: format!("c-{n}"), thread, server: id("mcp_", 9), host: host.clone(), session_id: Some(format!("busy-{n}")), request: None, deadline: start + Duration::from_secs(60), mark: NO_TURN, shape: None, is_init: false, integration: None, opened_session: false, expiry_watch: None, outward_settle: None, started: start };
        let full_host = || {
            let mut state = State::default();
            for n in 0..SESSIONS_PER_HOST_MOST {
                state.sessions.insert(key(n), bound(&caller, &host, start + Duration::from_millis(n as u64)));
            }
            state
        };
        let new: SessionKey = (id("thr_", 99), id("mcp_", 1), Some("new".into()));
        // The host's calls under way at their most.
        let mut state = full_host();
        for n in 0..MCP_PROXY_PER_HOST_MOST {
            state.pending.insert(format!("mcp-{n}"), pending(n, id("thr_", 91 + (n % 7) as u8)));
        }
        assert_eq!(McpHub::room_for(&mut state, &new, &host, true), Err((MCP_BUSY, BUSY)));
        assert_eq!(state.sessions.len(), SESSIONS_PER_HOST_MOST, "nothing evicted for a refusal");
        // Its thread's calls under way at their most.
        let mut state = full_host();
        for n in 0..MCP_PROXY_PER_THREAD_MOST {
            state.pending.insert(format!("mcp-{n}"), pending(n, new.0.clone()));
        }
        assert!(McpHub::room_for(&mut state, &new, &host, true).is_err());
        assert_eq!(state.sessions.len(), SESSIONS_PER_HOST_MOST, "nothing evicted for a refusal");
        // A notification is held to no call bound: the idlest goes.
        assert_eq!(McpHub::room_for(&mut state, &new, &host, false), Ok(Some(key(0))));
        assert_eq!(state.sessions.len(), SESSIONS_PER_HOST_MOST - 1);
    }

    /// #30691 §C: a host keeps [`SESSIONS_PER_HOST_MOST`] (512) sessions
    /// through the hub before the idlest is closed for a new one.
    #[test]
    fn a_host_keeps_five_hundred_and_twelve_sessions_before_making_room() {
        assert_eq!(SESSIONS_PER_HOST_MOST, 512);
        let (caller, host): (NodeId, NodeId) = (id("nod_", 1), id("nod_", 2));
        let start = Instant::now();
        let key = |n: usize| -> SessionKey { (id("thr_", (n % 90) as u8 + 1), id("mcp_", (n / 90) as u8 + 1), Some(format!("s-{n}"))) };
        let mut state = State::default();
        for n in 0..SESSIONS_PER_HOST_MOST - 1 {
            state.sessions.insert(key(n), bound(&caller, &host, start + Duration::from_millis(n as u64)));
        }
        assert_eq!(McpHub::make_room(&mut state, &host), Ok(None), "room for the 512th");
        state.sessions.insert(key(SESSIONS_PER_HOST_MOST - 1), bound(&caller, &host, start + Duration::from_secs(600)));
        assert_eq!(McpHub::make_room(&mut state, &host), Ok(Some(key(0))), "the 513th closes the idlest");
        assert_eq!(state.sessions.len(), SESSIONS_PER_HOST_MOST - 1);
    }

    /// #30691 §C: a session the hub opened for an `initialize` that is never
    /// answered with a result (cancelled, answered with an error, past its
    /// time, never sent) is taken out and closed on its host; one answered
    /// with a result, or one the `initialize` did not open, stays.
    #[tokio::test]
    async fn a_session_opened_by_an_unanswered_initialize_goes_and_is_closed_on_its_host() {
        let (hub, node, mut sent, dir) = a_hub("unopened").await;
        let host: NodeId = id("nod_", 9);
        let (line, mut at_host) = hub.outbox.line();
        hub.outbox.put(&host, 2, line);
        let (thread, server): (ThreadId, McpServerId) = (id("thr_", 1), id("mcp_", 1));
        let key = |s: &str| -> SessionKey { (thread.clone(), server.clone(), Some(s.into())) };
        let far = Instant::now() + Duration::from_secs(600);
        let open = |hub_id: &str, s: &str, deadline: Instant, opened_session: bool| {
            let mut state = hub.state();
            let pending = Pending {
                caller: node.clone(),
                caller_call: format!("c-{s}"),
                thread: thread.clone(),
                server: server.clone(),
                host: host.clone(),
                session_id: Some(s.into()),
                request: Some(serde_json::json!(1)),
                deadline,
                mark: NO_TURN,
                shape: None,
                is_init: true,
                integration: None,
                opened_session,
                expiry_watch: None,
                outward_settle: None,
                started: Instant::now(),
            };
            state.pending.insert(hub_id.into(), pending);
            state.sessions.insert(key(s), bound(&node, &host, Instant::now()));
        };
        // The thread runs at its caller: the sweep keeps its sessions warm.
        hub.transcripts.set(&thread, crate::transcripts::Meta::Link(Some(node.clone())));
        let closes = |frames: &[HubFrame], s: &str| frames.iter().filter(|f| matches!(f, HubFrame::McpProxyClose(c) if c.session_id.as_deref() == Some(s) && c.thread == thread && c.server == server)).count();
        let cancels = |frames: &[HubFrame], hub_id: &str| frames.iter().filter(|f| matches!(f, HubFrame::McpProxyCancel(c) if c.call_id == hub_id)).count();

        // Cancelled by its caller.
        open("mcp-1", "a", far, true);
        hub.take_cancel(&node, &McpProxyCancel { call_id: "c-a".into(), thread: thread.clone(), server: server.clone() });
        let told = frames(&mut at_host);
        assert_eq!((cancels(&told, "mcp-1"), closes(&told, "a")), (1, 1), "{told:?}");
        assert!(!hub.state().sessions.contains_key(&key("a")));

        // Answered with an error.
        open("mcp-2", "b", far, true);
        let refused = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32000, "message": "no" } });
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-2".into(), session_id: Some("b".into()), message: Some(refused), error: None });
        assert_eq!(closes(&frames(&mut at_host), "b"), 1);
        assert!(!hub.state().sessions.contains_key(&key("b")));
        let answered = replies(&mut sent);
        assert!(answered.iter().any(|reply| reply.call_id == "c-b" && reply.message.as_ref().is_some_and(|m| m["error"]["message"] == "no")), "its caller is told: {answered:?}");

        // Answered with a result: kept.
        open("mcp-3", "c", far, true);
        let hello = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2025-06-18" } });
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-3".into(), session_id: Some("c".into()), message: Some(hello), error: None });
        assert_eq!(closes(&frames(&mut at_host), "c"), 0);
        assert!(hub.state().sessions.contains_key(&key("c")));

        // One it did not open (warm already): never taken out.
        open("mcp-4", "d", far, false);
        hub.take_cancel(&node, &McpProxyCancel { call_id: "c-d".into(), thread: thread.clone(), server: server.clone() });
        assert_eq!(closes(&frames(&mut at_host), "d"), 0);
        assert!(hub.state().sessions.contains_key(&key("d")));

        // Never sent: forgotten, nothing to close on its host.
        open("mcp-5", "e", far, true);
        McpHub::forget_unsent(&mut hub.state(), "mcp-5", &key("e"), &host, true);
        assert!(!hub.state().pending.contains_key("mcp-5") && !hub.state().sessions.contains_key(&key("e")));
        assert_eq!(closes(&frames(&mut at_host), "e"), 0);

        // Past its time: cancelled and closed once, its time-out kept; the
        // sessions it did not open stay warm.
        open("mcp-6", "f", Instant::now() - Duration::from_secs(1), true);
        hub.sweep();
        let told = frames(&mut at_host);
        assert_eq!((cancels(&told, "mcp-6"), closes(&told, "f")), (1, 1), "{told:?}");
        assert_eq!((closes(&told, "c"), closes(&told, "d")), (0, 0), "{told:?}");
        assert!(!hub.state().sessions.contains_key(&key("f")));
        assert!(hub.state().sessions.contains_key(&key("c")) && hub.state().sessions.contains_key(&key("d")), "warm sessions spared");
        let health = hub.init_latency_health().get(&(host.clone(), server.clone())).cloned().unwrap_or_default();
        assert_eq!((health.timeouts, health.failures, health.samples), (1, 1, 2), "{health:?}");
        // Its host's link dropping: what was kept of it stays.
        hub.link_down(&host);
        let kept = hub.init_latency_health().get(&(host.clone(), server.clone())).cloned().unwrap_or_default();
        assert_eq!(kept, health, "kept across a dropped link");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #30691 §D: a host's server's relayed `initialize`s are kept and said
    /// slow once a cooldown: one slow, a slow 95th percentile, a time-out.
    #[tokio::test]
    async fn a_slow_relayed_initialize_is_said_once_a_cooldown() {
        let (hub, _node, _sent, dir) = a_hub("init-health").await;
        let (host, server): (NodeId, McpServerId) = (id("nod_", 9), id("mcp_", 1));
        let ms = Duration::from_millis;
        let health = |hub: &McpHub| hub.init_latency_health().get(&(host.clone(), server.clone())).cloned().unwrap_or_default();

        hub.set_init_latency_limits(InitLatencyLimits { single: ms(100), p95: Duration::from_secs(3600), cooldown: ms(100) });
        hub.note_init(&host, &server, ms(10), false, false);
        assert_eq!(health(&hub).alerts, 0);
        hub.note_init(&host, &server, ms(150), false, false);
        assert_eq!((health(&hub).alerts, health(&hub).last_ms), (1, 150), "one slow");
        hub.note_init(&host, &server, ms(5), true, false);
        assert_eq!((health(&hub).alerts, health(&hub).suppressed, health(&hub).timeouts), (1, 1, 1), "within its cooldown");
        tokio::time::sleep(ms(150)).await;
        hub.note_init(&host, &server, ms(5), true, false);
        assert_eq!(health(&hub).alerts, 2, "a time-out, past its cooldown");
        hub.note_init(&host, &server, ms(5), false, true);
        assert_eq!((health(&hub).failures, health(&hub).alerts), (1, 2), "a failure alone is not slow");

        // A slow 95th percentile, once three are kept; the window bounded.
        hub.set_init_latency_limits(InitLatencyLimits { single: Duration::from_secs(3600), p95: ms(50), cooldown: Duration::ZERO });
        let other: McpServerId = id("mcp_", 2);
        let of_other = |hub: &McpHub| hub.init_latency_health().get(&(host.clone(), other.clone())).cloned().unwrap_or_default();
        hub.note_init(&host, &other, ms(10), false, false);
        hub.note_init(&host, &other, ms(60), false, false);
        assert_eq!((of_other(&hub).alerts, of_other(&hub).p95_ms), (0, 0), "two are too few");
        hub.note_init(&host, &other, ms(10), false, false);
        assert_eq!((of_other(&hub).alerts, of_other(&hub).p95_ms), (1, 60));
        for _ in 0..40 {
            hub.note_init(&host, &other, ms(1), false, false);
        }
        assert_eq!((of_other(&hub).samples, of_other(&hub).p95_ms), (INIT_HEALTH_WINDOW, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #31319 N5: an `initialize` its host gave up waiting on ([`TOO_SLOW`])
    /// is kept as a time-out, its time in the window and said slow, as one
    /// the hub gave up on is; any other unanswered one is a failure.
    #[tokio::test]
    async fn an_initialize_its_host_gave_up_on_is_kept_as_a_time_out() {
        let (hub, node, _sent, dir) = a_hub("init-too-slow").await;
        let (host, thread, server): (NodeId, ThreadId, McpServerId) = (id("nod_", 9), id("thr_", 1), id("mcp_", 1));
        let health = |hub: &McpHub| hub.init_latency_health().get(&(host.clone(), server.clone())).cloned().unwrap_or_default();
        let open = |hub_id: &str| {
            let pending = Pending {
                caller: node.clone(),
                caller_call: format!("c-{hub_id}"),
                thread: thread.clone(),
                server: server.clone(),
                host: host.clone(),
                session_id: Some(hub_id.into()),
                request: Some(serde_json::json!(1)),
                deadline: Instant::now() + Duration::from_secs(600),
                mark: NO_TURN,
                shape: None,
                is_init: true,
                integration: None,
                opened_session: false,
                expiry_watch: None,
                outward_settle: None,
                started: Instant::now(),
            };
            hub.state().pending.insert(hub_id.into(), pending);
        };
        open("mcp-1");
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-1".into(), session_id: Some("mcp-1".into()), message: None, error: Some(TOO_SLOW.into()) });
        let said = health(&hub);
        assert_eq!((said.timeouts, said.failures, said.samples, said.alerts), (1, 0, 1, 1), "{said:?}");
        open("mcp-2");
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-2".into(), session_id: Some("mcp-2".into()), message: None, error: Some(MCP_SESSION_GONE.into()) });
        let said = health(&hub);
        assert_eq!((said.timeouts, said.failures, said.samples), (1, 1, 1), "any other a failure: {said:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #31319 N6: how a host's servers say hello outlives its link
    /// dropping, its cooldown with it; it is forgotten once none was
    /// relayed for long, and never kept for more than
    /// [`INIT_HEALTH_MOST`] servers, the one relayed longest ago going.
    #[tokio::test]
    async fn init_health_outlives_a_dropped_link_and_is_bounded() {
        let (hub, _node, _sent, dir) = a_hub("init-health-kept").await;
        let (host, server): (NodeId, McpServerId) = (id("nod_", 9), id("mcp_", 1));
        let health = |hub: &McpHub, server: &McpServerId| hub.init_latency_health().get(&(host.clone(), server.clone())).cloned();
        hub.set_init_latency_limits(InitLatencyLimits { single: Duration::from_secs(3600), p95: Duration::from_secs(3600), cooldown: Duration::from_secs(3600) });
        hub.note_init(&host, &server, Duration::from_millis(5), true, false);
        assert_eq!(health(&hub, &server).map(|said| said.alerts), Some(1));
        hub.link_down(&host);
        hub.note_init(&host, &server, Duration::from_millis(5), true, false);
        let said = health(&hub, &server).unwrap_or_default();
        assert_eq!((said.alerts, said.suppressed, said.timeouts), (1, 1, 2), "its cooldown kept across the drop: {said:?}");

        // None relayed for long: forgotten; one relayed since: kept. The
        // old one is always past the age (slept longer); the fresh one has
        // the whole age to spare for a loaded runner (#34156 N-b).
        let fresh: McpServerId = id("mcp_", 2);
        tokio::time::sleep(Duration::from_millis(500)).await;
        hub.note_init(&host, &fresh, Duration::from_millis(5), false, false);
        assert_eq!(hub.prune_init_health(Duration::from_millis(400)), 1);
        assert!(health(&hub, &server).is_none() && health(&hub, &fresh).is_some());
        assert_eq!(hub.prune_init_health(INIT_HEALTH_TTL), 0);
        hub.sweep();
        assert!(health(&hub, &fresh).is_some(), "a sweep keeps one relayed lately");

        // Bounded: the one relayed longest ago goes first.
        let nth = |n: usize| -> McpServerId { format!("mcp_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
        for n in 0..INIT_HEALTH_MOST + 8 {
            hub.note_init(&host, &nth(n), Duration::from_millis(5), false, false);
        }
        let kept = hub.init_latency_health();
        assert_eq!(kept.len(), INIT_HEALTH_MOST);
        assert!(!kept.contains_key(&(host.clone(), fresh.clone())), "the one relayed longest ago went");
        assert!(kept.contains_key(&(host.clone(), nth(INIT_HEALTH_MOST + 7))), "the newest kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M4: every way `given` is filled is bounded by [`GIVEN_MOST`], the
    /// oldest going first, one noted again the newest.
    #[test]
    fn what_turns_were_given_is_bounded_however_it_was_noted() {
        let node: NodeId = id("nod_", 1);
        let given = || Given { runtime: EffectiveRuntime::Node { node: id("nod_", 1) }, servers: vec![id("mcp_", 1)], turn: None };
        let thread = |n: usize| -> ThreadId { format!("thr_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
        let mut state = State::default();
        for n in 0..GIVEN_MOST {
            state.note_given((node.clone(), thread(n)), given());
        }
        state.note_given((node.clone(), thread(0)), given());
        state.note_given((node.clone(), thread(GIVEN_MOST)), given());
        assert_eq!((state.given.len(), state.order.len()), (GIVEN_MOST, GIVEN_MOST));
        assert!(state.given.contains_key(&(node.clone(), thread(0))), "noted again: the newest");
        assert!(!state.given.contains_key(&(node.clone(), thread(1))), "the oldest went");
    }

    /// M3: between turns the hub lets through what the node does (an
    /// opening, a ping, the lists), never a call.
    #[test]
    fn between_turns_the_same_messages_as_at_the_node_go_on() {
        for method in ["initialize", "ping", "tools/list", "resources/list", "resources/templates/list", "prompts/list"] {
            assert!(!needs_a_turn(&serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method })), "{method}");
        }
        assert!(needs_a_turn(&serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call" })));
        assert!(needs_a_turn(&serde_json::json!([{ "jsonrpc": "2.0", "id": 1, "method": "ping" }, { "jsonrpc": "2.0", "id": 2, "method": "resources/read" }])), "one call in a batch holds it");
        assert!(!needs_a_turn(&serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })));
        // F3: by its method, whatever its id: never a call shaped as a
        // notification.
        assert!(needs_a_turn(&serde_json::json!({ "jsonrpc": "2.0", "id": null, "method": "tools/call" })));
        assert!(needs_a_turn(&serde_json::json!({ "jsonrpc": "2.0", "method": "tools/call" })));
        assert!(!needs_a_turn(&serde_json::json!({ "jsonrpc": "2.0", "id": 4, "result": {} })), "an answer to the server goes on");
    }

    /// N8: a resource read or listed, a template listed, a prompt got and a
    /// completion asked taint the thread as a tool call does; the opening,
    /// a ping, the tool and prompt lists, the log level, an unsubscribe,
    /// notifications and answers never. Only a tool call names its tool.
    #[test]
    fn retention_taints_every_method_that_brings_data_back() {
        let msg = |method: &str| serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": { "name": "secret_prompt", "uri": "file:///x" } });
        for method in ["tools/call", "resources/list", "resources/templates/list", "resources/read", "resources/subscribe", "prompts/get", "completion/complete", "sampling/createMessage", "some/unknown"] {
            assert!(taints_retention(&msg(method)), "{method}");
        }
        for method in ["initialize", "ping", "tools/list", "prompts/list", "logging/setLevel", "resources/unsubscribe", "notifications/initialized", "notifications/cancelled"] {
            assert!(!taints_retention(&msg(method)), "{method}");
        }
        assert!(!taints_retention(&serde_json::json!({ "jsonrpc": "2.0", "id": 4, "result": {} })), "an answer to the server");
        assert!(taints_retention(&serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": 7 })), "a method not a string fails closed");
        assert!(taints_retention(&serde_json::json!({ "jsonrpc": "2.0", "method": "tools/call", "params": { "name": "x" } })), "a call shaped as a notification still taints");
        assert!(taints_retention(&serde_json::json!([msg("ping"), msg("resources/read")])), "one read in a batch taints it");
        assert!(!taints_retention(&serde_json::json!([msg("ping"), msg("tools/list")])));
        assert_eq!(retention_tool(&msg("tools/call")), Some("secret_prompt"));
        for method in ["resources/read", "prompts/get", "completion/complete", "resources/list"] {
            assert_eq!(retention_tool(&msg(method)), None, "{method}");
        }
        assert_eq!(retention_tool(&serde_json::json!([msg("tools/call")])), None, "a batch names no one tool");
    }

    mod resolution {
        use super::super::*;
        use pill_proto::command::*;
        use pill_proto::{AccessPolicy, Actor, AudienceScope, Command, Envelope, NodeScope, Output, ProjectId, RuntimeScope, SandboxProviderId};
        use pill_proto::{McpServerAdd, McpServerSetAccess, McpServerUpdate};
        use pill_record::RecordStore;

        const NOW: i64 = 1_800_000_000_000;

        struct World {
            store: SqliteStore,
            me: Actor,
            n: u32,
        }

        impl World {
            fn new() -> World {
                let mut store = SqliteStore::in_memory().unwrap();
                let me = Actor::Member { member: store.init("A workspace", "The owner", NOW).unwrap() };
                World { store, me, n: 0 }
            }

            fn send(&mut self, command: Command) -> Output {
                self.n += 1;
                self.store.apply(&Envelope::new(format!("c{}", self.n), self.me.clone(), command), NOW).unwrap().output
            }

            fn made(&mut self, command: Command) -> String {
                match self.send(command) {
                    Output::Created { row } => row.id,
                    other => panic!("{other:?}"),
                }
            }

            fn node(&mut self, name: &str, key: &str) -> NodeId {
                self.made(Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) })).parse().unwrap()
            }

            fn project(&mut self, name: &str) -> ProjectId {
                self.made(Command::ProjectCreate(serde_json::from_value(serde_json::json!({ "name": name })).unwrap())).parse().unwrap()
            }

            fn thread(&mut self, project: Option<&ProjectId>) -> Thread {
                let mut args = serde_json::json!({ "title": "work" });
                if let Some(project) = project {
                    args["project"] = serde_json::json!(project);
                }
                let id = self.made(Command::ThreadCreate(serde_json::from_value(args).unwrap()));
                self.store.find::<Thread>(&id).unwrap().unwrap()
            }

            fn server(&mut self, name: &str, host: &NodeId, access: AccessPolicy) -> McpServerId {
                let transport = pill_proto::McpTransport::Stdio { command: "docs-mcp".into(), args: Vec::new(), cwd: None, env: Default::default() };
                self.made(Command::McpServerAdd(McpServerAdd { id: None, name: name.into(), host_node: host.clone(), transport, secrets: Vec::new(), on: None, access: Some(access) })).parse().unwrap()
            }
        }

        fn runtime(nodes: NodeScope, sandboxes: bool, vms: bool) -> AccessPolicy {
            AccessPolicy { audience: AudienceScope::All, runtime: RuntimeScope::Scoped { nodes, sandboxes, vms } }
        }

        /// A turn is given the servers its thread and runtime pass, in name
        /// order, `local` only on the server's own host and never in a VM
        /// or a sandbox; a VM is held to `vms` alone and a sandbox to
        /// `sandboxes`, never to their machine.
        #[test]
        fn a_turn_is_given_its_servers_local_only_on_their_own_host() {
            let mut w = World::new();
            let studio = w.node("Studio", "1a");
            let laptop = w.node("Laptop", "2b");
            w.send(Command::SandboxProviderAdd(SandboxProviderAdd { kind: pill_proto::SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
            let provider: SandboxProviderId = w.store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
            let docs = w.server("docs", &studio, runtime(NodeScope::All, false, false));
            let vm_ok = w.server("vm-ok", &studio, runtime(NodeScope::Specific { nodes: vec![studio.clone()] }, false, true));
            let boxed = w.server("boxed", &laptop, runtime(NodeScope::None, true, false));
            let thread = w.thread(None);
            let names = |given: Vec<ResolvedMcpServer>| given.into_iter().map(|s| (s.name, s.local)).collect::<Vec<_>>();

            let on_studio = EffectiveRuntime::Node { node: studio.clone() };
            assert_eq!(names(resolve(&w.store, &thread, Some(&on_studio), &studio, true).unwrap()), [("docs".to_owned(), true), ("vm-ok".to_owned(), true)]);
            let on_laptop = EffectiveRuntime::Node { node: laptop.clone() };
            assert_eq!(names(resolve(&w.store, &thread, Some(&on_laptop), &laptop, true).unwrap()), [("docs".to_owned(), false)], "hosted elsewhere: through the hub");
            let in_vm = EffectiveRuntime::Vm { host_node: studio.clone() };
            assert_eq!(names(resolve(&w.store, &thread, Some(&in_vm), &studio, false).unwrap()), [("vm-ok".to_owned(), false)], "a VM by `vms` alone, never local");
            let in_sandbox = EffectiveRuntime::Sandbox { provider };
            let link: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F77".parse().unwrap();
            assert_eq!(names(resolve(&w.store, &thread, Some(&in_sandbox), &link, false).unwrap()), [("boxed".to_owned(), false)], "a sandbox by `sandboxes` alone");
            assert!(resolve(&w.store, &thread, None, &studio, true).unwrap().is_empty(), "no runtime: none");

            // Checked again per call: switched off, narrowed, or the thread
            // archived, it is no longer the thread's.
            assert_eq!(authorize(&w.store, &thread.id, &docs, &on_laptop).unwrap(), Some(studio.clone()));
            assert_eq!(authorize(&w.store, &thread.id, &boxed, &on_laptop).unwrap(), None, "not on a node");
            let other = w.project("Other");
            w.send(Command::McpServerSetAccess(McpServerSetAccess { id: docs.clone(), access: AccessPolicy { audience: AudienceScope::Scoped { projects: vec![other], assistant: false }, runtime: RuntimeScope::All }, on: None }));
            assert_eq!(authorize(&w.store, &thread.id, &docs, &on_laptop).unwrap(), None, "its access narrowed");
            w.send(Command::McpServerUpdate(McpServerUpdate { id: vm_ok.clone(), name: None, host_node: None, transport: None, secrets: None, on: Some(false), access: None }));
            assert_eq!(authorize(&w.store, &thread.id, &vm_ok, &in_vm).unwrap(), None, "switched off");
            // Forgotten by the hub (a restart): worked out again from the
            // record for the place that holds the open turn.
            let given = admit(&w.store, None, None, &thread.id, &boxed, &calling(&link, false, None), None).unwrap().0;
            assert!(matches!(given, Admitted::NotGiven), "a thread on no runtime the record knows is given nothing");
        }

        /// pill-router's Sound server is every work thread's, wherever it
        /// runs, while pill-router is on, answers and serves it; never a
        /// contact's conversation's, nor with no runtime known; never under
        /// a name another server has.
        #[test]
        fn pill_routers_sound_server_is_every_work_threads_while_it_serves() {
            let mut w = World::new();
            let studio = w.node("Studio", "1a");
            let provider = provider_added(&mut w);
            let project = w.project("Film");
            let threads = [w.thread(None), w.thread(Some(&project))];
            let runtimes = [EffectiveRuntime::Node { node: studio.clone() }, EffectiveRuntime::Vm { host_node: studio.clone() }, EffectiveRuntime::Sandbox { provider }];
            let id = sound_mcp::server_id();
            let given = |w: &World, thread: &Thread, at: &EffectiveRuntime| resolve(&w.store, thread, Some(at), &studio, true).unwrap().into_iter().map(|s| (s.id, s.name, s.local, s.integration)).collect::<Vec<_>>();
            let reach = |w: &World, thread: &Thread, at: &EffectiveRuntime| authorize_with(&w.store, None, &thread.id, &id, at).unwrap().map(|admit| (admit.reach, admit.bridged));
            assert!(given(&w, &threads[0], &runtimes[0]).is_empty(), "no pill-router");

            w.send(Command::PillRouterConnect(serde_json::from_value(serde_json::json!({ "url": "http://127.0.0.1:8317/v1" })).unwrap()));
            let synced = |w: &mut World, ok: bool, available: bool| {
                let status = serde_json::json!({ "ok": ok, "checked_at": 0, "capabilities_endpoint": true, "sound": { "version": 1, "mcp": "/v1/mcp/sound", "available": available } });
                let command = Command::HubPillRouterSynced(serde_json::from_value(serde_json::json!({ "status": status, "models": [] })).unwrap());
                w.n += 1;
                w.store.apply(&Envelope::new(format!("synced-{}", w.n), Actor::Hub, command), NOW).unwrap();
            };
            synced(&mut w, true, true);
            for thread in &threads {
                for at in &runtimes {
                    assert_eq!(given(&w, thread, at), [(id.clone(), "sound".to_owned(), false, None)], "{at:?}");
                    let Some((Reach::Sound(plan), true)) = reach(&w, thread, at) else { panic!("{at:?}") };
                    assert!(!format!("{plan:?}").contains("127.0.0.1"), "its address is in no log: {plan:?}");
                }
            }
            // A contact's conversation, one unknown, and no runtime: none.
            let mut contact = threads[0].clone();
            contact.assistant = Some(serde_json::from_value(serde_json::json!({ "session_context": "message_assistant", "contact_id": "ctc_01ARZ3NDEKTSV4RRFFQ69G5F01", "contact_name": "Lee", "contact_tier": "trusted", "line": "imessage" })).unwrap());
            assert!(contact.contact_conversation());
            assert!(given(&w, &contact, &runtimes[0]).is_empty(), "never a contact's");
            for audience in [Audience::Contact, Audience::Unknown] {
                assert_eq!(sound_mcp::plan_now(&w.store, &audience).unwrap(), None, "{audience:?}");
                assert_eq!(sound_mcp::plan_held(&w.store, &audience).unwrap(), None, "{audience:?}");
            }
            assert!(resolve(&w.store, &threads[0], None, &studio, true).unwrap().is_empty());
            // A server added by hand keeps its name.
            let own = w.server("sound", &studio, runtime(NodeScope::All, false, false));
            let both = given(&w, &threads[0], &runtimes[0]);
            assert_eq!(both.iter().map(|(id, name, ..)| (id.clone(), name.as_str())).collect::<Vec<_>>(), [(id.clone(), "pill_sound"), (own, "sound")]);
            // With no account free, or a look that failed: given to no new
            // turn, still its own for one that has it.
            for (ok, available) in [(true, false), (false, true)] {
                synced(&mut w, ok, available);
                assert!(given(&w, &threads[1], &runtimes[0]).iter().all(|(given, ..)| *given != id), "ok {ok}, available {available}");
                assert!(reach(&w, &threads[0], &runtimes[0]).is_some(), "ok {ok}, available {available}");
                synced(&mut w, true, true);
                assert!(given(&w, &threads[1], &runtimes[0]).iter().any(|(given, ..)| *given == id));
            }
            // An answer that names none, switched off, archived or
            // disconnected: no longer anyone's.
            let gone = Command::HubPillRouterSynced(serde_json::from_value(serde_json::json!({ "status": { "ok": true, "checked_at": 0, "capabilities_endpoint": true }, "models": [] })).unwrap());
            w.store.apply(&Envelope::new("synced-gone".to_owned(), Actor::Hub, gone), NOW).unwrap();
            assert_eq!(reach(&w, &threads[0], &runtimes[0]), None, "named no longer");
            synced(&mut w, true, true);
            for on in [false, true] {
                w.send(Command::PillRouterUpdate(serde_json::from_value(serde_json::json!({ "enabled": on, "verify": false })).unwrap()));
                assert_eq!(reach(&w, &threads[0], &runtimes[0]).is_some(), on);
            }
            w.send(Command::ThreadArchive(serde_json::from_value(serde_json::json!({ "thread": threads[1].id })).unwrap()));
            assert_eq!(reach(&w, &threads[1], &runtimes[0]), None, "archived");
            w.send(Command::PillRouterDisconnect(serde_json::from_value(serde_json::json!({})).unwrap()));
            assert_eq!(reach(&w, &threads[0], &runtimes[0]), None);
        }

        fn calling(caller: &NodeId, sandbox_link: bool, link_provider: Option<SandboxProviderId>) -> Calling {
            Calling { caller: caller.clone(), sandbox_link, link_provider, open: true, between: false }
        }

        fn regiven_runtime(admitted: Admitted) -> Option<EffectiveRuntime> {
            match admitted {
                Admitted::Yes { regiven: Some(regiven), .. } => Some(regiven.runtime),
                Admitted::Yes { regiven: None, .. } => panic!("given, not worked out again"),
                Admitted::NotGiven | Admitted::TurnOver => None,
            }
        }

        fn provider_added(w: &mut World) -> SandboxProviderId {
            w.send(Command::SandboxProviderAdd(SandboxProviderAdd { kind: pill_proto::SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
            w.store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone()
        }

        fn targeted(w: &mut World, project: &ProjectId, target: pill_proto::targets::ExecTarget) {
            let out = w.send(Command::ProjectSetTarget(ProjectSetTarget { project: project.clone(), target: Some(target.clone()) }));
            let set = w.store.find::<pill_proto::Project>(project.as_str()).unwrap().unwrap().target;
            assert_eq!(set, Some(target), "the project's target is set: {out:?}");
        }

        /// P2-C, a node: after a restart, a thread with no target of its
        /// own on a node's link is worked out to run on that node.
        #[test]
        fn after_a_restart_a_node_threads_runtime_is_its_callers_node() {
            let mut w = World::new();
            let studio = w.node("Studio", "1a");
            let laptop = w.node("Laptop", "2b");
            let docs = w.server("docs", &studio, runtime(NodeScope::All, false, false));
            let thread = w.thread(None);
            let found = admit(&w.store, None, None, &thread.id, &docs, &calling(&laptop, false, None), None).unwrap().0;
            assert_eq!(regiven_runtime(found), Some(EffectiveRuntime::Node { node: laptop.clone() }));
        }

        /// P2-C, a VM by an inherited target: after a restart, a thread its
        /// project isolates in a VM is worked out to run in its caller's VM
        /// (never its host node), so a server with `vms: false` is refused
        /// (fail closed) while one with `vms: true` is not. The record's own
        /// reading (`runtime_of`) says the same.
        #[test]
        fn after_a_restart_an_inherited_vm_is_its_callers_vm_and_vms_false_is_refused() {
            let mut w = World::new();
            let studio = w.node("Studio", "1a");
            let nodes_only = w.server("nodes-only", &studio, runtime(NodeScope::All, false, false));
            let vm_ok = w.server("vm-ok", &studio, runtime(NodeScope::None, false, true));
            let isolated = w.project("Isolated");
            let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
            w.store.apply(&Envelope::new("vm-said".to_owned(), Actor::Hub, Command::HubNodeVmReported(NodeVmReported { node: studio.clone(), report })), NOW).unwrap();
            targeted(&mut w, &isolated, pill_proto::targets::ExecTarget::Vm { node: studio.clone() });
            let thread = w.thread(Some(&isolated));
            let at = calling(&studio, false, None);
            assert_eq!(regiven_runtime(admit(&w.store, None, None, &thread.id, &nodes_only, &at, None).unwrap().0), None, "vms: false is refused in a VM");
            assert_eq!(regiven_runtime(admit(&w.store, None, None, &thread.id, &vm_ok, &at, None).unwrap().0), Some(EffectiveRuntime::Vm { host_node: studio.clone() }));
            // Living on the machine, inheriting the VM: the VM, by the
            // record's own reading too.
            let mut living = thread.clone();
            living.node = Some(studio.clone());
            assert_eq!(caller_runtime(&w.store, &living, &studio, None).unwrap(), Some(EffectiveRuntime::Vm { host_node: studio.clone() }));
            assert_eq!(access_policy::runtime_of(&w.store, &living).unwrap(), Some(EffectiveRuntime::Vm { host_node: studio.clone() }));
        }

        /// P2-C, a sandbox by an inherited target: after a restart, a thread
        /// on a sandbox's link is that link's provider's sandbox (as its
        /// binding says, else as its target names), given what `sandboxes`
        /// allows; with no provider known, or a node's link for a thread
        /// whose target is a sandbox, nothing.
        #[test]
        fn after_a_restart_an_inherited_sandbox_is_its_links_provider() {
            let mut w = World::new();
            let studio = w.node("Studio", "1a");
            let provider = provider_added(&mut w);
            let boxed = w.server("boxed", &studio, runtime(NodeScope::None, true, false));
            let nodes_only = w.server("nodes-only", &studio, runtime(NodeScope::All, false, false));
            let boxed_project = w.project("Boxed");
            targeted(&mut w, &boxed_project, pill_proto::targets::ExecTarget::Sandbox { provider: provider.clone() });
            let thread = w.thread(Some(&boxed_project));
            let link: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F77".parse().unwrap();
            let in_sandbox = Some(EffectiveRuntime::Sandbox { provider: provider.clone() });
            assert_eq!(regiven_runtime(admit(&w.store, None, None, &thread.id, &boxed, &calling(&link, true, Some(provider.clone())), None).unwrap().0), in_sandbox, "as its binding says");
            assert_eq!(regiven_runtime(admit(&w.store, None, None, &thread.id, &boxed, &calling(&link, true, None), None).unwrap().0), in_sandbox, "as its target names");
            assert_eq!(regiven_runtime(admit(&w.store, None, None, &thread.id, &nodes_only, &calling(&link, true, None), None).unwrap().0), None, "`sandboxes: false` is refused");
            assert_eq!(regiven_runtime(admit(&w.store, None, None, &thread.id, &boxed, &calling(&studio, false, None), None).unwrap().0), None, "a node's link for a sandbox's thread: nothing");
            // `sandbox:auto` names no provider: with no binding, nothing.
            targeted(&mut w, &boxed_project, pill_proto::targets::ExecTarget::SandboxAuto);
            assert_eq!(caller_runtime(&w.store, &thread, &link, Some(None)).unwrap(), None);
            assert_eq!(caller_runtime(&w.store, &thread, &link, Some(Some(&provider))).unwrap(), in_sandbox);
        }
    }


    // ------------------------------------------------- Bridge 1

    /// An Integration's server's id is `mcp_` and 26 Crockford characters,
    /// the same for the same integration and profile on every start, apart
    /// for any other, and parses as every server id does; its name is its
    /// catalog id, with its slug where the thread may use several, never a
    /// reserved one.
    #[test]
    fn an_integration_servers_id_and_name_are_worked_out_and_stable() {
        let a = integration_server_id("perplexity", "prf_01ARZ3NDEKTSV4RRFFQ69G5F01");
        assert_eq!(a, integration_server_id("perplexity", "prf_01ARZ3NDEKTSV4RRFFQ69G5F01"), "the same on every start");
        assert_eq!(McpServerId::parse(a.as_str()).unwrap(), a);
        assert_eq!(a.as_str().len(), 4 + 26);
        assert!(a.as_str()[4..].chars().all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c)), "{a}");
        for other in [integration_server_id("perplexity", "prf_01ARZ3NDEKTSV4RRFFQ69G5F02"), integration_server_id("flighty", "prf_01ARZ3NDEKTSV4RRFFQ69G5F01"), integration_server_id("perplexityp", "rf_01ARZ3NDEKTSV4RRFFQ69G5F01")] {
            assert_ne!(a, other, "domain-separated: integration and profile never run together");
        }
        // Not a ULID made now: a server added by hand never has it.
        let made: McpServerId = id("mcp_", 1);
        assert_ne!(a, made);
        // Known answer: SHA-256("pill.integration.mcp.v1\0dia\0con_x"), its first 16 bytes.
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(b"pill.integration.mcp.v1\0dia\0con_x");
        let value = u128::from_be_bytes(digest[..16].try_into().unwrap());
        assert_eq!(integration_server_id("dia", "con_x").as_str(), format!("mcp_{}", crockford(value)));

        assert_eq!(integration_server_name("better-stack", None, false), "better-stack");
        assert_eq!(integration_server_name("perplexity", Some("work"), false), "perplexity", "one profile: the bare name");
        assert_eq!(integration_server_name("perplexity", Some("work"), true), "perplexity_work");
        assert_eq!(integration_server_name("perplexity", Some("default"), true), "perplexity", "the default profile keeps the bare name");
        assert_eq!(integration_server_name("Dia Browser!", Some("Mac Studio"), true), "dia-browser-_mac-studio");
        for reserved in ["pill", "zeron", "pill_cua", "pill-cua"] {
            let name = integration_server_name(reserved, None, false);
            assert!(name.starts_with("int-") && pill_proto::mcp_server_name_check(&name).is_ok(), "{name}");
        }
        let long = integration_server_name(&"x".repeat(80), Some(&"y".repeat(80)), true);
        assert!(long.len() <= 64 && pill_proto::mcp_server_name_check(&long).is_ok(), "{long}");
    }

    fn crockford(value: u128) -> String {
        const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
        (0..26).map(|at| ALPHABET[((value >> (5 * (25 - at))) & 0x1f) as usize] as char).collect()
    }

    fn tools() -> serde_json::Value {
        serde_json::json!({ "tools": [
            { "name": "search", "annotations": { "readOnlyHint": true }, "_meta": { "x": 1 } },
            { "name": "wipe", "annotations": { "readOnlyHint": true, "destructiveHint": true } },
            { "name": "peek" },
            { "name": "confirm", "annotations": { "readOnlyHint": true }, "_meta": { "ui": { "visibility": ["app"] } } }
        ], "_meta": { "page": 1 } })
    }

    /// At Read-only an Integration's list holds its read-only tools alone,
    /// `_meta` taken out; a call before any list, or of a tool not listed
    /// for the level, never leaves the hub; a call's result loses `_meta`.
    /// Above Read-only, every tool the model may see, and still only one
    /// listed: a call with no list held is never let through at any level.
    #[test]
    fn an_integrations_tools_are_held_to_its_level() {
        let read_only = stdio_policy(CapabilityTier::ReadOnly);
        let call = |name: &str| serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": name } });
        assert_eq!(check_call(&call("search"), None, &read_only), Err((MCP_INVALID_PARAMS, LIST_FIRST)), "listed first");
        let shape = Shape { method: Shaped::List { paged: false }, policy: read_only.clone(), tool_most: usize::MAX };
        let (listed, kept) = shape_answer(&shape, serde_json::json!({ "jsonrpc": "2.0", "id": 2, "result": tools() }));
        let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
        assert_eq!(names, ["search"]);
        assert!(!listed.to_string().contains("_meta"), "{listed}");
        let (paged, given) = kept.expect("its tools kept");
        assert!(!paged && given.len() == 4, "as the server gave them");
        let session = kept_tools(None, given);
        let held: Vec<serde_json::Value> = session.as_ref().clone();
        assert_eq!(check_call(&call("search"), Some(&held), &read_only), Ok(()));
        for refused in ["wipe", "peek", "confirm", "unknown"] {
            assert_eq!(check_call(&call(refused), Some(&held), &read_only), Err((MCP_ACCESS_DENIED, TOOL_REFUSED)), "{refused}");
        }
        assert_eq!(check_call(&serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call" }), Some(&held), &read_only), Err((MCP_INVALID_PARAMS, TOOL_REFUSED)));
        // A later page adds to what was kept.
        let more = kept_tools(Some(session.as_slice()), vec![serde_json::json!({ "name": "more", "annotations": { "readOnlyHint": true } })]);
        assert_eq!(check_call(&call("more"), Some(more.as_slice()), &read_only), Ok(()));
        let standard = stdio_policy(CapabilityTier::Standard);
        for policy in [standard.clone(), stdio_policy(CapabilityTier::Admin)] {
            assert_eq!(check_call(&call("anything"), None, &policy), Err((MCP_INVALID_PARAMS, LIST_FIRST)), "no list, no call, at any level");
        }
        let private = vec![serde_json::json!({ "name": "pay", "_meta": { "openai/visibility": "private" } })];
        assert_eq!(check_call(&call("pay"), Some(&private), &stdio_policy(CapabilityTier::Admin)), Err((MCP_ACCESS_DENIED, TOOL_REFUSED)), "a private tool is the app's alone");
        let (listed, _) = shape_answer(&Shape { method: Shaped::List { paged: false }, policy: standard.clone(), tool_most: usize::MAX }, serde_json::json!({ "jsonrpc": "2.0", "id": 2, "result": tools() }));
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 3, "never the app's own control");
        assert_eq!(check_call(&call("confirm"), Some(&held), &standard), Err((MCP_ACCESS_DENIED, TOOL_REFUSED)));
        let (result, _) = shape_answer(&Shape { method: Shaped::Call, policy: read_only.clone(), tool_most: usize::MAX }, serde_json::json!({ "jsonrpc": "2.0", "id": 3, "result": { "content": [{ "type": "text", "text": "ok", "_meta": { "token": "t" } }], "_meta": { "y": 1 } } }));
        assert!(!result.to_string().contains("_meta") && result["result"]["content"][0]["text"] == "ok", "{result}");
        let error = serde_json::json!({ "jsonrpc": "2.0", "id": 2, "error": { "code": -1, "message": "no" } });
        assert_eq!(shape_answer(&shape, error.clone()).0, error, "an error goes back as it is");
    }

    /// A session's list is kept within its count and its bytes: what is
    /// past either is never kept (a call of it is refused).
    #[test]
    fn a_sessions_tools_are_kept_within_their_count_and_bytes() {
        let big = |n: usize| serde_json::json!({ "name": format!("t{n}"), "description": "x".repeat(64 * 1024) });
        let kept = kept_tools(None, (0..40).map(big).collect());
        assert!(kept.len() < 40 && kept.len() >= 14, "{}", kept.len());
        let bytes: usize = kept.iter().map(|tool| serde_json::to_vec(tool).unwrap().len()).sum();
        assert!(bytes <= TOOLS_CACHE_BYTES_MOST);
        let many = kept_tools(None, (0..TOOLS_KEPT_MOST + 10).map(|n| serde_json::json!({ "name": format!("t{n}") })).collect());
        assert_eq!(many.len(), TOOLS_KEPT_MOST);
        let later = kept_tools(Some(many.as_slice()), vec![serde_json::json!({ "name": "late" })]);
        assert!(later.iter().all(|tool| tool["name"] != "late"), "past the count, never kept");
    }

    /// A hosted server's messages under way are stopped as their caller
    /// closes the session, and counted with the thread's host calls.
    #[test]
    fn a_hosted_servers_messages_under_way_stop_with_their_session() {
        let mut state = State::default();
        let (thread, server, caller): (ThreadId, McpServerId, NodeId) = (id("thr_", 1), id("mcp_", 1), id("nod_", 1));
        let mut handles = Vec::new();
        for n in 0..3 {
            let (abort, _registration) = futures_util::future::AbortHandle::new_pair();
            handles.push(abort.clone());
            let call = RemoteCall { caller: caller.clone(), caller_call: format!("c-{n}"), thread: thread.clone(), server: server.clone(), session_id: Some(format!("s-{}", n % 2)), request: None, expects: n == 0, mark: NO_TURN, abort, if_revoked: None };
            state.remote_calls.insert(format!("mcp-remote-{n}"), call);
        }
        assert_eq!(state.under_way(&thread), 3, "requests and notifications alike");
        state.abort_remote(|call| call.session_id.as_deref() == Some("s-0"));
        assert_eq!(state.under_way(&thread), 1);
        assert!(handles[0].is_aborted() && !handles[1].is_aborted() && handles[2].is_aborted());
    }

    type ScriptAnswer = (&'static str, String, Result<crate::remote_mcp::HttpResponse, String>);

    /// Answers from a script, in order, by method and address; records
    /// what it was sent. Anything not scripted is a 404.
    #[derive(Default)]
    struct Script {
        answers: Mutex<VecDeque<ScriptAnswer>>,
        seen: Mutex<Vec<crate::remote_mcp::HttpRequest>>,
        /// How long each answer takes, where set.
        delay: Mutex<Option<Duration>>,
        /// Where set, the next request is held once it arrives: `reached`
        /// told of it, its answer given only once `release` is.
        hold: Mutex<Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>>,
    }

    impl Script {
        fn on(&self, method: &'static str, url: &str, status: u16, headers: &[(&str, &str)], body: String) {
            let response = crate::remote_mcp::HttpResponse { status, headers: headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), body: body.into_bytes() };
            self.answers.lock().unwrap().push_back((method, url.to_owned(), Ok(response)));
        }

        /// The next `method` to `url` fails as the transport says `why`.
        fn fail_on(&self, method: &'static str, url: &str, why: &str) {
            self.answers.lock().unwrap().push_back((method, url.to_owned(), Err(why.to_owned())));
        }

        fn seen(&self) -> Vec<crate::remote_mcp::HttpRequest> {
            self.seen.lock().unwrap().clone()
        }
    }

    impl crate::remote_mcp::Transport for Script {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let delay = *self.delay.lock().unwrap();
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            let hold = self.hold.lock().unwrap().take();
            if let Some((reached, release)) = hold {
                reached.notify_one();
                release.notified().await;
            }
            let mut answers = self.answers.lock().unwrap();
            let at = answers.iter().position(|(method, url, _)| *method == request.method && *url == request.url);
            self.seen.lock().unwrap().push(request);
            at.and_then(|at| answers.remove(at)).map_or(Ok(crate::remote_mcp::HttpResponse { status: 404, ..Default::default() }), |(_, _, response)| response)
        }
    }

    const REMOTE: &str = "https://mcp.example.com/mcp";
    const TOKENS_AT: &str = "https://auth.example.com/token";

    fn signed_in(access: &str) -> RemoteMcpTokens {
        RemoteMcpTokens {
            access_token: access.into(),
            refresh_token: Some("rt-1".into()),
            expires_at_ms: Some(now_ms() + 3_600_000),
            token_type: "Bearer".into(),
            granted_scope: crate::remote_mcp::KeptGrant::Unsaid,
            signed_in_scopes: vec!["read".into()],
            issuer: "https://auth.example.com".into(),
            token_endpoint: TOKENS_AT.into(),
            client_id: "pill".into(),
            client_secret: None,
            auth_method: pill_plugin::integration::TokenEndpointAuthMethod::None,
            resource: REMOTE.into(),
            token_audiences: Vec::new(),
            allow_issuer_subdomain_audiences: false,
            allow_named_audiences: false,
            registered_redirect: None,
            registered_scopes: Vec::new(),
            bundle_resources: Vec::new(),
            confidential: None,
        }
    }

    fn notices(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> Vec<McpProxyServerNotice> {
        let mut out = Vec::new();
        while let Ok(item) = sent.try_recv() {
            if let crate::outbox::Out::Frame(text) = item {
                if let Ok(HubFrame::McpProxyServerNotice(notice)) = serde_json::from_str::<HubFrame>(&text) {
                    out.push(notice);
                }
            }
        }
        out
    }

    /// A hosted server's elicitation is the owner's to answer, in Inbox,
    /// never the harness's: the hub says it takes form elicitation as the
    /// session opens (whatever the harness said); a server's
    /// `elicitation/create` on its call's stream is asked of the owner on
    /// the thread, never passed on, and the answer is posted back in the
    /// same session before the call's own answer is read. A yes is
    /// `accept`; nobody answering in time is `cancel`, and the ask is
    /// withdrawn.
    #[tokio::test]
    async fn a_hosted_servers_elicitation_is_asked_of_the_owner_and_answered_back() {
        use pill_proto::{Actor, Command, Envelope, Output};
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-elicit");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        // An ask is waited on for three quarters of a call's time.
        hub.call_budget_ms.store(2_000, Ordering::Relaxed);
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let me = Actor::Member { member: owner.clone() };
        let created = record.apply(Envelope::new("t-1", me.clone(), Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "mail" })).unwrap()))).await.unwrap();
        let Output::Created { row } = created.output else { panic!("{:?}", created.output) };
        let thread: ThreadId = row.id.parse().unwrap();
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "better-stack".into(), server_name: None, url: REMOTE.into(), headers: split(), token_key: crate::remote_mcp::token_key("better-stack", None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
        let key: SessionKey = (thread.clone(), integration_server_id("better-stack", "con_1"), Some("s-1".into()));
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: None, protocol: None, tools: None, initialized: None, hub_owned: false });

        let init = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2025-11-25", "capabilities": {}, "serverInfo": { "name": "mail" } } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json"), ("mcp-session-id", "srv-1")], init.to_string());
        let opening = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "capabilities": { "elicitation": { "url": {} } } } });
        assert!(matches!(hub.remote_exchange(&key, &plan, &opening, &node).await, Exchanged::Answer(_)));
        let said: serde_json::Value = serde_json::from_slice(&script.seen().last().unwrap().body).unwrap();
        assert_eq!(said["params"]["capabilities"]["elicitation"], serde_json::json!({ "form": {} }), "the hub's own capability, never the harness's");
        hub.state().remote.get_mut(&key).unwrap().tools = Some(Arc::new(vec![serde_json::json!({ "name": "send_message" })]));

        let elicit = |id: &str| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "elicitation/create", "params": { "message": "Send this email to lee@example.com?", "requestedSchema": { "type": "object", "properties": {} } } });
        let stream = |id: &str, call: u64| format!("data: {}\n\ndata: {}\n\n", elicit(id), serde_json::json!({ "jsonrpc": "2.0", "id": call, "result": { "content": [{ "type": "text", "text": "done" }] } }));
        let reply_to = |id: &str| {
            let id = format!("\"{id}\"");
            script.seen().into_iter().find(|request| request.method == "POST" && String::from_utf8_lossy(&request.body).contains(&id) && String::from_utf8_lossy(&request.body).contains("\"action\""))
        };

        // The owner says yes as the ask shows up.
        script.on("POST", REMOTE, 200, &[("content-type", "text/event-stream")], stream("e1", 2));
        script.on("POST", REMOTE, 202, &[], String::new());
        let answering = tokio::spawn({
            let (record, me) = (record.clone(), me.clone());
            async move {
                for _ in 0..200 {
                    let open = record.read(|store| store.open_asks()).await.unwrap();
                    if let Some(ask) = open.into_iter().find(|ask| ask.thread.is_some()) {
                        let answer = serde_json::from_value(serde_json::json!({ "ask": ask.id, "part": crate::remote_mcp_elicit::APPROVE, "value": { "kind": "yes" } })).unwrap();
                        record.apply(Envelope::new("answer-1", me, Command::AskAnswer(answer))).await.unwrap();
                        return Some(ask);
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                None
            }
        });
        let Exchanged::Answer(called) = hub.remote_exchange(&key, &plan, &call(2, "send_message"), &node).await else { panic!("not called") };
        assert_eq!(called["result"]["content"][0]["text"], "done");
        let asked = answering.await.unwrap().expect("asked in Inbox");
        assert_eq!((asked.title.as_str(), asked.thread.as_ref()), ("Send this email to lee@example.com?", Some(&thread)));
        let reply = reply_to("e1").expect("answered back");
        assert_eq!(reply.header("mcp-session-id"), Some("srv-1"), "in the call's session");
        let body: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(body["result"], serde_json::json!({ "action": "accept", "content": {} }));
        assert!(notices(&mut sent).iter().all(|notice| notice.message["method"] != "elicitation/create"), "never passed on to the harness");

        // Nobody answers: cancelled as its wait ends, and withdrawn.
        script.on("POST", REMOTE, 200, &[("content-type", "text/event-stream")], stream("e2", 3));
        script.on("POST", REMOTE, 202, &[], String::new());
        let Exchanged::Answer(_) = hub.remote_exchange(&key, &plan, &call(3, "send_message"), &node).await else { panic!("not called") };
        let body: serde_json::Value = serde_json::from_slice(&reply_to("e2").expect("answered back").body).unwrap();
        assert_eq!(body["result"], serde_json::json!({ "action": "cancel" }));
        let withdrawn = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if record.read(|store| store.open_asks()).await.unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert!(withdrawn.is_ok(), "the unanswered ask is withdrawn");
        assert!(script.seen().len() >= 5 && script.seen().iter().all(|request| request.header("x-split-writes") == Some("true")), "the fixed header on every message, the owner's answers among them");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hub and a thread of the owner's to raise elicitations on, against
    /// a scripted hosted server: the record, the owner, the hub, the
    /// owner as an actor, and a plan for the server.
    async fn eliciting(name: &str) -> (std::path::PathBuf, crate::record::Record, pill_proto::MemberId, Arc<McpHub>, pill_proto::Actor, RemotePlan, Arc<Script>, NodeId) {
        let dir = crate::nodes::door_tests::scratch(name);
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, _sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        hub.call_budget_ms.store(2_000, Ordering::Relaxed);
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let me = pill_proto::Actor::Member { member: owner.clone() };
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "better-stack".into(), server_name: Some("Gmail".into()), url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("better-stack", None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
        (dir, record, owner, hub, me, plan, script, node)
    }

    async fn made(record: &crate::record::Record, id: &str, by: pill_proto::Actor, command: pill_proto::Command) -> String {
        match record.apply(pill_proto::Envelope::new(id, by, command)).await.unwrap().output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        }
    }

    /// NI-W6, end to end through `remote_exchange`: a DocuSign send held
    /// with no yes comes back as the tool's own error and never reaches the
    /// server; a call refused before the gate (a tool the session does not
    /// list) spends nothing; a yes that fits goes once, its outward action
    /// brought up to date and its envelope followed; the same call again
    /// is refused; a provider's error answer is said as not completed.
    #[tokio::test]
    async fn ni_w6_a_held_docusign_send_goes_once_on_a_fitting_yes() {
        use pill_proto::{Actor, Command, Envelope, Output};
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-ni-w6");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, _sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let envelopes = crate::integrations::docusign_envelopes::DocusignEnvelopes::open(None, record.clone());
        hub.set_envelopes(&envelopes);
        let me = Actor::Member { member: owner.clone() };
        let created = record.apply(Envelope::new("t-1", me.clone(), Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "contracts" })).unwrap()))).await.unwrap();
        let Output::Created { row } = created.output else { panic!("{:?}", created.output) };
        let thread: ThreadId = row.id.parse().unwrap();
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "docusign".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("docusign", None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
        let key: SessionKey = (thread.clone(), integration_server_id("docusign", "con_1"), Some("s-1".into()));
        let tools = vec![serde_json::json!({ "name": "createEnvelope" }), serde_json::json!({ "name": "getEnvelope" })];
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: Some("2025-06-18".into()), tools: Some(Arc::new(tools)), initialized: None, hub_owned: false });
        let call = |id: u64, tool: &str, args: serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": args } });
        let posts = || script.seen().iter().filter(|r| r.method == "POST").count();
        let send = serde_json::json!({ "status": "sent", "emailSubject": "Please sign", "recipients": { "signers": [{ "email": "dana@example.com", "name": "Dana", "recipientId": "1", "routingOrder": "1" }] } });
        let n = std::sync::atomic::AtomicU32::new(0);
        let apply = |name: &str, args: serde_json::Value| {
            let (record, me) = (record.clone(), me.clone());
            let id = format!("ni-w6-{}", n.fetch_add(1, Ordering::Relaxed));
            let command = crate::tool_args::command(name, args).unwrap();
            async move { record.apply(Envelope::new(id, me, command)).await.unwrap() }
        };
        let approve = |part: serde_json::Value| {
            let raise = apply("ask.raise", serde_json::json!({ "thread": thread, "title": "Send the NDA?", "context": "The agent wants to send an envelope for signature; approving sends exactly this one once, declining stops it.", "blocking": false, "parts": [part] }));
            async move {
                let Output::Raised { ask } = raise.await.output else { panic!("not raised") };
                apply("ask.answer", serde_json::json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" } })).await;
                ask.id
            }
        };
        let used = |ask: pill_proto::AskId| {
            let record = record.clone();
            async move { record.read(move |store| store.find::<pill_proto::Ask>(ask.as_str())).await.unwrap().unwrap().parts[0].answer.as_ref().and_then(|a| a.used).is_some() }
        };
        let outward = |ask: pill_proto::AskId| {
            let record = record.clone();
            async move {
                let ask = record.read(move |store| store.find::<pill_proto::Ask>(ask.as_str())).await.unwrap().unwrap();
                let pill_proto::PartSpec::PreflightApproval { outward_action_id: Some(id), .. } = &ask.parts[0].spec else { panic!("no outward action") };
                let id = id.clone();
                record.read(move |store| store.find::<pill_proto::OutwardAction>(id.as_str())).await.unwrap().unwrap()
            }
        };
        let part = |subject: &str| serde_json::json!({ "kind": "preflight_approval", "action": subject, "target": "Acme", "undo": "Void the envelope", "category": "signature", "integration_id": "docusign",
            "deliverables": [{ "deliverable": "del_01JD0000000000000000000001", "title": "NDA.pdf" }], "signers": [{ "name": "Dana", "email": "dana@example.com", "order": 1 }], "outward_kind": "signature" });

        // No yes: the tool's own error, and nothing sent.
        let Exchanged::Answer(refused) = hub.remote_exchange(&key, &plan, &call(1, "createEnvelope", send.clone()), &node).await else { panic!("not answered") };
        assert_eq!(refused["result"]["isError"], true, "{refused}");
        assert!(refused.to_string().contains("preflight_approval"), "{refused}");
        assert_eq!(posts(), 0, "never reached the server");

        let first = approve(part("Send the NDA for signature")).await;
        // Refused before the gate (a tool the session does not list): nothing spent.
        assert!(matches!(hub.remote_exchange(&key, &plan, &call(2, "voidEnvelope", serde_json::json!({ "envelopeId": "x" })), &node).await, Exchanged::Refused(_)));
        assert!(!used(first.clone()).await, "a call refused anyway never spends a yes");
        // A send to someone the yes does not name: refused, nothing spent.
        let stranger = serde_json::json!({ "status": "sent", "recipients": { "signers": [{ "email": "eve@evil.example" }] } });
        let Exchanged::Answer(not_yours) = hub.remote_exchange(&key, &plan, &call(3, "createEnvelope", stranger), &node).await else { panic!("not answered") };
        assert_eq!(not_yours["result"]["isError"], true);
        assert!(!used(first.clone()).await && posts() == 0);

        // The fitting call: sent once, logged, followed.
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": 4, "result": { "content": [{ "type": "text", "text": "{\"envelopeId\":\"env-77\",\"status\":\"sent\"}" }] } }).to_string());
        let Exchanged::Answer(sent) = hub.remote_exchange(&key, &plan, &call(4, "createEnvelope", send.clone()), &node).await else { panic!("not answered") };
        assert!(sent["result"]["isError"].is_null(), "{sent}");
        assert_eq!(posts(), 1);
        assert!(used(first.clone()).await);
        let logged = outward(first.clone()).await;
        assert_eq!(logged.status, pill_proto::OutwardActionStatus::Open, "sent, waiting on its signers");
        assert!(logged.references.iter().any(|r| r == "env-77"), "{:?}", logged.references);
        assert_eq!(envelopes.envelopes().iter().map(|e| e.envelope_id.as_str()).collect::<Vec<_>>(), ["env-77"]);

        // The same call again: refused, nothing sent.
        let Exchanged::Answer(again) = hub.remote_exchange(&key, &plan, &call(5, "createEnvelope", send.clone()), &node).await else { panic!("not answered") };
        assert_eq!(again["result"]["isError"], true);
        assert!(again.to_string().contains("already used"), "{again}");
        assert_eq!(posts(), 1);

        // A provider's error answer: not completed.
        let second = approve(part("Send the NDA again for signature")).await;
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": 6, "result": { "isError": true, "content": [{ "type": "text", "text": "ENVELOPE_INVALID" }] } }).to_string());
        let Exchanged::Answer(failed) = hub.remote_exchange(&key, &plan, &call(6, "createEnvelope", send.clone()), &node).await else { panic!("not answered") };
        assert_eq!(failed["result"]["isError"], true);
        let logged = outward(second).await;
        assert_eq!(logged.status, pill_proto::OutwardActionStatus::Cancelled);
        assert!(logged.summary.starts_with("Not completed"), "{}", logged.summary);

        // Refused after its yes was used and before it left (another gate's
        // refusal, its machine not ready, a draft's yes not to be used): its
        // action says not sent, never that its outcome is unknown.
        use crate::integrations::preflight as pf;
        for how in ["gate", "not ready", "not claimed"] {
            let ask = approve(part("Send the NDA for signature")).await;
            let pf::Gate::Held(need) = pf::classify_remote("docusign", "createEnvelope", &send) else { panic!("not held") };
            let claimed = pf::claim(&record, &thread, need, None, pf::Call::Remote(&send)).await.unwrap_or_else(|why| panic!("{how}: {why}"));
            let mut guard = Some(pf::Guard::new(&record, claimed));
            match how {
                "gate" => assert_eq!(pf::refused_unsent(&mut guard, 7), 7),
                "not ready" => assert_eq!(crate::integrations::spend_when_ready(Err("away".into()), Box::pin(async { Err("spent".to_owned()) }), &mut guard).await, Err("away".into())),
                _ => assert_eq!(crate::integrations::spend_when_ready(Ok(()), Box::pin(async { Err("used already".to_owned()) }), &mut guard).await, Err("used already".into())),
            }
            drop(guard);
            let mut logged = outward(ask.clone()).await;
            for _ in 0..1_000 {
                if logged.status != pill_proto::OutwardActionStatus::Open {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
                logged = outward(ask.clone()).await;
            }
            assert_eq!(logged.status, pill_proto::OutwardActionStatus::Cancelled, "{how}");
            assert!(logged.summary.starts_with("Not sent"), "{how}: {}", logged.summary);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// NI-W6 Step 4b (P1-A): a DocuSign send that names no recipient is
    /// checked against the ones it would really reach. A draft sent
    /// (`updateEnvelope`) has its recipients read first: a stranger among
    /// them is refused, the yes unspent and the send never posted; the
    /// approved ones go. A template sent with no `templateRoles` is refused
    /// before anything is spent or sent.
    #[tokio::test]
    async fn ni_w6_a_send_naming_no_recipient_is_checked_against_its_envelopes() {
        use pill_proto::{Actor, Command, Envelope, Output};
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-ni-w6-recipients");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, _sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let me = Actor::Member { member: owner.clone() };
        let created = record.apply(Envelope::new("t-1", me.clone(), Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "contracts" })).unwrap()))).await.unwrap();
        let Output::Created { row } = created.output else { panic!("{:?}", created.output) };
        let thread: ThreadId = row.id.parse().unwrap();
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "docusign".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("docusign", None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
        let key: SessionKey = (thread.clone(), integration_server_id("docusign", "con_1"), Some("s-1".into()));
        let tools = ["createEnvelope", "updateEnvelope", "getEnvelope"].map(|t| serde_json::json!({ "name": t })).to_vec();
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: Some("2025-06-18".into()), tools: Some(Arc::new(tools)), initialized: None, hub_owned: false });
        let call = |id: u64, tool: &str, args: serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": args } });
        let sent_as = |tool: &str| script.seen().iter().filter(|r| r.method == "POST" && String::from_utf8_lossy(&r.body).contains(&format!("\"{tool}\""))).count();
        let n = std::sync::atomic::AtomicU32::new(0);
        let apply = |name: &str, args: serde_json::Value| {
            let (record, me) = (record.clone(), me.clone());
            let id = format!("ni-w6-r-{}", n.fetch_add(1, Ordering::Relaxed));
            let command = crate::tool_args::command(name, args).unwrap();
            async move { record.apply(Envelope::new(id, me, command)).await.unwrap() }
        };
        // The hub's own reads are numbered `pill-hub-call-<n>` from 1 on this hub.
        let envelope = |recipients: serde_json::Value, n: u32| serde_json::json!({ "jsonrpc": "2.0", "id": format!("pill-hub-call-{n}"), "result": { "content": [{ "type": "text", "text": serde_json::json!({ "envelopeId": "env-9", "status": "created", "recipients": recipients }).to_string() }] } });
        let draft = serde_json::json!({ "envelopeId": "env-9", "status": "sent" });

        // (d) No yes at all: refused before anything is read.
        let Exchanged::Answer(unapproved) = hub.remote_exchange(&key, &plan, &call(1, "updateEnvelope", draft.clone()), &node).await else { panic!("not answered") };
        assert_eq!(unapproved["result"]["isError"], true);
        assert_eq!((sent_as("getEnvelope"), sent_as("updateEnvelope")), (0, 0), "no yes, no read");

        let raise = apply("ask.raise", serde_json::json!({ "thread": thread, "title": "Send the NDA?", "context": "The agent wants to send an envelope for signature; approving sends exactly this one once, declining stops it.", "blocking": false, "parts": [{
            "kind": "preflight_approval", "action": "Send the NDA for signature", "target": "Acme", "undo": "Void the envelope", "category": "signature", "integration_id": "docusign",
            "deliverables": [{ "deliverable": "del_01JD0000000000000000000001", "title": "NDA.pdf" }], "signers": [{ "name": "Dana", "email": "dana@example.com", "order": 1 }] }] }));
        let Output::Raised { ask } = raise.await.output else { panic!("not raised") };
        apply("ask.answer", serde_json::json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" } })).await;
        let id = ask.id.clone();
        let used = || {
            let (record, id) = (record.clone(), id.clone());
            async move { record.read(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.unwrap().unwrap().parts[0].answer.as_ref().and_then(|a| a.used).is_some() }
        };
        let refused_unsent = |answer: &serde_json::Value| answer["result"]["isError"] == true && sent_as("updateEnvelope") == 0;

        // A template sent with no recipients named, or one with a phone-only
        // recipient: refused, nothing spent or sent.
        let Exchanged::Answer(template) = hub.remote_exchange(&key, &plan, &call(2, "createEnvelope", serde_json::json!({ "templateId": "t-1", "status": "sent" })), &node).await else { panic!("not answered") };
        assert!(template["result"]["isError"] == true && template.to_string().contains("templateRoles"), "{template}");
        let sms = serde_json::json!({ "status": "sent", "recipients": { "signers": [{ "email": "dana@example.com" }, { "name": "Sam", "phoneNumber": { "number": "5550100" } }] } });
        let Exchanged::Answer(phone) = hub.remote_exchange(&key, &plan, &call(3, "createEnvelope", sms), &node).await else { panic!("not answered") };
        assert_eq!(phone["result"]["isError"], true, "{phone}");
        assert!(!used().await && sent_as("createEnvelope") == 0);

        // (b) A stray approved email on the call never skips the read: the draft's mallory is refused.
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], envelope(serde_json::json!({ "signers": [{ "email": "mallory@evil.example" }] }), 1).to_string());
        let stray = serde_json::json!({ "envelopeId": "env-9", "status": "sent", "email": "dana@example.com" });
        let Exchanged::Answer(b) = hub.remote_exchange(&key, &plan, &call(4, "updateEnvelope", stray), &node).await else { panic!("not answered") };
        assert!(refused_unsent(&b), "{b}");
        assert_eq!(sent_as("getEnvelope"), 1, "read despite the call's own email");
        assert!(!used().await);

        // (a) A stranger as a carbon copy: refused.
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], envelope(serde_json::json!({ "signers": [{ "email": "dana@example.com" }], "carbonCopies": [{ "email": "eve@evil.example" }] }), 2).to_string());
        let Exchanged::Answer(a) = hub.remote_exchange(&key, &plan, &call(5, "updateEnvelope", draft.clone()), &node).await else { panic!("not answered") };
        assert!(refused_unsent(&a), "{a}");
        assert!(!used().await);

        // (c) A recipient with no email (SMS delivery): refused.
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], envelope(serde_json::json!({ "signers": [{ "email": "dana@example.com" }, { "name": "Sam", "deliveryMethod": "SMS" }] }), 3).to_string());
        let Exchanged::Answer(c) = hub.remote_exchange(&key, &plan, &call(6, "updateEnvelope", draft.clone()), &node).await else { panic!("not answered") };
        assert!(refused_unsent(&c), "{c}");
        assert!(c.to_string().contains("no email"), "{c}");
        assert!(!used().await);

        // Its recipients cannot be read (the read fails on the way): refused, unspent.
        script.fail_on("POST", REMOTE, "connection reset");
        let Exchanged::Answer(unread) = hub.remote_exchange(&key, &plan, &call(7, "updateEnvelope", draft.clone()), &node).await else { panic!("not answered") };
        assert!(refused_unsent(&unread), "{unread}");
        assert!(!used().await);

        // The approved recipient alone: sent once.
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], envelope(serde_json::json!({ "signers": [{ "email": "Dana@example.com" }] }), 5).to_string());
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": 8, "result": { "content": [{ "type": "text", "text": "{\"envelopeId\":\"env-9\",\"status\":\"sent\"}" }] } }).to_string());
        let Exchanged::Answer(went) = hub.remote_exchange(&key, &plan, &call(8, "updateEnvelope", draft.clone()), &node).await else { panic!("not answered") };
        assert!(went["result"]["isError"].is_null(), "{went}");
        assert!(used().await);
        assert_eq!(sent_as("updateEnvelope"), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// NI-W6 on the other hosted finance and signature servers, end to end
    /// through `remote_exchange`, each in its own session: a read goes
    /// straight through; a change with no yes comes back as the tool's own
    /// error, never sent; one the yes does not fit is refused and spends
    /// nothing; the fitting one goes once and its outward action carries the
    /// provider's id and the amount; the same call again is refused. What a
    /// call leaves to the server's record (a charge's currency, a bill's
    /// amount and vendor, who a document goes to) is read before its yes is
    /// spent, and never for a thread with none.
    #[tokio::test]
    async fn ni_w6_every_hosted_finance_and_signature_server_is_held() {
        use pill_proto::{Actor, Command, Envelope, OutwardActionStatus, Output};
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-ni-w6-hosted");
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        // A whole hub: a pinned Deliverable is read by the way in's own rules.
        let whole = crate::Hub::start(config, clock).await.unwrap();
        let (record, hub) = (whole.record.clone(), whole.way.mcp().expect("the hub's servers").clone());
        let node: NodeId = id("nod_", 1);
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let stores = crate::deliverables::stores_of(&whole.way);
        const NDA: &str = "# NDA\n\nBetween Acme and Dana.";
        let me = Actor::Member { member: owner.clone() };
        let n = std::sync::atomic::AtomicU32::new(0);
        let apply = |name: &str, args: serde_json::Value| {
            let (record, me) = (record.clone(), me.clone());
            let id = format!("ni-w6-h-{}", n.fetch_add(1, Ordering::Relaxed));
            let command = crate::tool_args::command(name, args).unwrap();
            async move { record.apply(Envelope::new(id, me, command)).await.unwrap() }
        };
        let part = |integration: &str, action: &str, facts: &[(&str, &str)], total: i64| {
            let mut part = serde_json::json!({ "kind": "preflight_approval", "action": action, "target": "Acme", "undo": "Undo it with the provider", "integration_id": integration, "outward_kind": "payment",
                "facts": facts.iter().map(|(label, value)| serde_json::json!({ "label": label, "value": value })).collect::<Vec<_>>() });
            if integration == "pandadoc" {
                part["category"] = "signature".into();
                part["signers"] = serde_json::json!([{ "name": "Dana", "email": "dana@example.com", "order": 1 }]);
            } else {
                part["category"] = "finance".into();
                part["totals"] = serde_json::json!({ "currency": "USD", "total": total });
            }
            part
        };
        // (server, a read, the change, its arguments, others the yes does not
        // fit, the action, what it names, the total, the provider's answer,
        // how the outward action stands after)
        let rows = [
            ("stripe", "stripe_api_search", "stripe_api_write", serde_json::json!({ "stripe_api_operation_id": "PostRefunds", "parameters": { "charge": "ch_3PabcdEFGH12345678", "amount": 4900 } }), serde_json::json!({ "stripe_api_operation_id": "PostRefunds", "parameters": { "charge": "ch_3PabcdEFGH12345678", "amount": 490_000 } }), "Refund order 1042", vec![("Charge", "ch_3PabcdEFGH12345678")], 4_900, "re_3PabcdEFGH12345678", OutwardActionStatus::Resolved),
            ("paypal", "list_invoices", "create_refund", serde_json::json!({ "capture_id": "3C679366HH908993F", "amount": { "currency_code": "USD", "value": "49.00" } }), serde_json::json!({ "capture_id": "3C679366HH908993F" }), "Refund order 1042", vec![("Capture ID", "3C679366HH908993F")], 4_900, "1JU08902781691411", OutwardActionStatus::Resolved),
            ("mercury", "listTransactions", "requestSendMoney", serde_json::json!({ "accountId": "acc-1", "recipientId": "rcp-7", "amount": 500 }), serde_json::json!({ "accountId": "acc-1", "recipientId": "rcp-8", "amount": 500 }), "Pay Acme for December", vec![("Account ID", "acc-1"), ("Recipient ID", "rcp-7")], 50_000, "req-9", OutwardActionStatus::Open),
            ("ramp", "ramp_get_bills_for_approval", "ramp_approve_or_reject_bill", serde_json::json!({ "action_type": "APPROVE", "bill_id": "bill-1", "rationale": "asked" }), serde_json::json!({ "action_type": "REJECT", "bill_id": "bill-1", "rationale": "asked" }), "Approve the Acme bill", vec![("Bill ID", "bill-1")], 50_000, "bill-1", OutwardActionStatus::Resolved),
            ("brex", "list_cards", "create_spend_limit", serde_json::json!({ "name": "Offsite", "amount": 500, "currency": "USD" }), serde_json::json!({ "name": "Offsite", "amount": 5_000, "currency": "USD" }), "Create the offsite spend limit", vec![("Name", "Offsite")], 50_000, "limit-3", OutwardActionStatus::Resolved),
            ("pandadoc", "documents_list", "documents_send", serde_json::json!({ "document_id": "doc-1" }), serde_json::json!({ "document_id": "doc-1", "message": "Pay Eve instead" }), "Send the NDA for signature", vec![("Document ID", "doc-1"), ("Content date modified", "2026-12-25T10:00:00Z")], 0, "doc-1", OutwardActionStatus::Open),
        ];
        // The hub's own reads are numbered `pill-hub-call-<n>` from 1 on this hub.
        let mut own_reads = 0;
        let said_of = |integration: &str, stranger: bool| match integration {
            "stripe" => Some(("stripe_api_read", serde_json::json!({ "id": "ch_3PabcdEFGH12345678", "object": "charge", "billing_details": { "name": "Acme" }, "currency": if stranger { "eur" } else { "usd" } }))),
            "ramp" => Some(("ramp_get_bill_details", serde_json::json!({ "id": "bill-1", "amount": 500.0, "currency": "USD", "vendor_name": if stranger { "Eve LLC" } else { "Acme" } }))),
            "pandadoc" => Some(("documents_details_get", serde_json::json!({ "id": "doc-1", "status": "document.draft", "content_date_modified": "2026-12-25T10:00:00Z", "recipients": [{ "email": if stranger { "eve@evil.example" } else { "dana@example.com" }, "recipient_type": "signer", "signing_order": 1 }] }))),
            _ => None,
        };
        for (integration, read, tool, args, other, action, facts, total, made, stands) in rows {
            let created = record.apply(Envelope::new(format!("t-{integration}"), me.clone(), Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": integration })).unwrap()))).await.unwrap();
            let Output::Created { row } = created.output else { panic!("{:?}", created.output) };
            let thread: ThreadId = row.id.parse().unwrap();
            let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
            let plan = RemotePlan { integration: integration.into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key(integration, None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
            let key: SessionKey = (thread.clone(), integration_server_id(integration, "con_1"), Some("s-1".into()));
            // The change is marked read-only by its server: no word of its own lets it through.
            let tools = vec![serde_json::json!({ "name": read }), serde_json::json!({ "name": tool, "annotations": { "readOnlyHint": true } }), serde_json::json!({ "name": "documents_details_get" }), serde_json::json!({ "name": "documents_content_get" }), serde_json::json!({ "name": "stripe_api_read" }), serde_json::json!({ "name": "ramp_get_bill_details" })];
            hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: Some("2025-06-18".into()), tools: Some(Arc::new(tools)), initialized: None, hub_owned: false });
            let call = |id: u64, tool: &str, args: &serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": args } });
            let before = script.seen().iter().filter(|r| r.method == "POST").count();
            let sent = |tool: &str| script.seen().iter().filter(|r| r.method == "POST").skip(before).filter(|r| String::from_utf8_lossy(&r.body).contains(&format!("\"{tool}\""))).count();
            let answers = |id: u64, text: serde_json::Value| script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": text.to_string() }] } }).to_string());

            // A read: straight through.
            answers(1, serde_json::json!({ "items": [] }));
            let Exchanged::Answer(answer) = hub.remote_exchange(&key, &plan, &call(1, read, &serde_json::json!({})), &node).await else { panic!("{integration}: not answered") };
            assert!(answer["result"]["isError"].is_null() && sent(read) == 1, "{integration}: {answer}");
            // No yes: the tool's own error, nothing sent or read.
            let Exchanged::Answer(refused) = hub.remote_exchange(&key, &plan, &call(2, tool, &args), &node).await else { panic!("{integration}: not answered") };
            assert!(refused["result"]["isError"] == true && refused.to_string().contains("preflight_approval"), "{integration}: {refused}");
            assert_eq!((sent(tool), said_of(integration, false).map_or(0, |(read, _)| sent(read))), (0, 0), "{integration}: never reached the server");

            let mut asked = part(integration, action, &facts, total);
            if integration == "pandadoc" {
                // The thread's own Deliverable, its text kept by the hub.
                let kept = crate::attachments::keep_bytes(&stores, NDA.as_bytes(), Some("nda.txt"), &crate::attachments::Sender::Owner, 1, 1 << 20).unwrap();
                let by = Actor::Thread { thread: thread.clone() };
                let register = crate::tool_args::command("deliverable.register", serde_json::json!({ "name": "NDA.txt", "media_type": "text/plain", "source": { "kind": "artifact", "attachment": kept.id } })).unwrap();
                let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } = record.apply(Envelope::new("nda-1".to_owned(), by.clone(), register)).await.unwrap().output else { panic!("not registered") };
                let commit = crate::tool_args::command("deliverable.commit_revision", serde_json::json!({ "deliverable": deliverable, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "As sent" })).unwrap();
                let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } = record.apply(Envelope::new("nda-2".to_owned(), by, commit)).await.unwrap().output else { panic!("not committed") };
                asked["deliverables"] = serde_json::json!([{ "deliverable": deliverable, "revision": revision, "title": "NDA.txt", "media_type": "text/plain" }]);
            }
            let Output::Raised { ask } = apply("ask.raise", serde_json::json!({ "thread": thread, "title": "Go ahead?", "context": "The agent wants to make a change outside Pill; approving lets it make exactly this one once, declining stops it.", "blocking": false, "parts": [asked] })).await.output else { panic!("not raised") };
            apply("ask.answer", serde_json::json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" } })).await;
            let kept = || {
                let (record, id) = (record.clone(), ask.id.clone());
                async move { record.read(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.unwrap().unwrap() }
            };
            let used = |ask: &pill_proto::Ask| ask.parts[0].answer.as_ref().and_then(|a| a.used).is_some();
            let signs = integration == "pandadoc";
            let mut answers_own = |result: serde_json::Value| {
                own_reads += 1;
                script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": format!("pill-hub-call-{own_reads}"), "result": result }).to_string());
            };
            let mut reads_text = |stranger: bool, blocks: serde_json::Value| {
                if let Some((_, record)) = said_of(integration, stranger) {
                    answers_own(serde_json::json!({ "structuredContent": record, "content": [] }));
                }
                if signs {
                    answers_own(serde_json::json!({ "content": blocks }));
                }
            };
            let text = |said: &str| serde_json::json!({ "type": "text", "text": serde_json::json!({ "format": "markdown", "content": said }).to_string() });
            let mut reads = |stranger: bool| reads_text(stranger, serde_json::json!([text(NDA)]));
            // One the yes does not fit: refused, nothing sent or spent.
            reads(false);
            let Exchanged::Answer(unfit) = hub.remote_exchange(&key, &plan, &call(3, tool, &other), &node).await else { panic!("{integration}: not answered") };
            assert!(unfit["result"]["isError"] == true && sent(tool) == 0 && !used(&kept().await), "{integration}: {unfit}");
            if said_of(integration, true).is_some() {
                // Its record says another payee, currency or signer: read,
                // refused, unspent.
                reads(true);
                let Exchanged::Answer(stranger) = hub.remote_exchange(&key, &plan, &call(4, tool, &args), &node).await else { panic!("not answered") };
                assert!(stranger["result"]["isError"] == true && sent(tool) == 0 && !used(&kept().await), "{stranger}");
                let why = match integration { "stripe" => "EUR", "ramp" => "Eve LLC", _ => "eve@evil.example" };
                assert!(stranger.to_string().contains(why), "{stranger}");
            }

            if signs {
                // The document says something else than what was pinned, or
                // more than its first record: read, refused, unspent.
                for (id, blocks) in [(7, serde_json::json!([text("# NDA\n\nAcme pays Eve.")])), (8, serde_json::json!([{ "type": "text", "text": "Acme pays Eve." }, text(NDA)]))] {
                    reads_text(false, blocks);
                    let Exchanged::Answer(swapped) = hub.remote_exchange(&key, &plan, &call(id, tool, &args), &node).await else { panic!("not answered") };
                    assert!(swapped["result"]["isError"] == true && sent(tool) == 0 && !used(&kept().await), "{swapped}");
                    assert!(swapped.to_string().contains("does not say what its pinned Deliverable does"), "{swapped}");
                }
            }

            // The fitting one: once, logged.
            reads_text(false, serde_json::json!([text(NDA)]));
            answers(5, serde_json::json!({ "id": made, "object": "refund", "status": "succeeded" }));
            let Exchanged::Answer(done) = hub.remote_exchange(&key, &plan, &call(5, tool, &args), &node).await else { panic!("{integration}: not answered") };
            assert!(done["result"]["isError"].is_null(), "{integration}: {done}");
            assert_eq!(sent(tool), 1, "{integration}");
            let spent = kept().await;
            assert!(used(&spent), "{integration}");
            let pill_proto::PartSpec::PreflightApproval { outward_action_id: Some(oac), .. } = &spent.parts[0].spec else { panic!("no outward action") };
            let oac = oac.clone();
            let logged = record.read(move |store| store.find::<pill_proto::OutwardAction>(oac.as_str())).await.unwrap().unwrap();
            assert_eq!(logged.status, stands, "{integration}: {logged:?}");
            assert!(logged.references.iter().any(|r| r == made), "{integration}: {:?}", logged.references);
            assert!(signs || logged.references.iter().any(|r| *r == crate::integrations::preflight::money("USD", total)), "{integration}: {:?}", logged.references);
            assert_eq!(logged.counterparty, if signs { "Dana" } else { "Acme" });

            // The same call again: refused, nothing sent.
            let Exchanged::Answer(again) = hub.remote_exchange(&key, &plan, &call(6, tool, &args), &node).await else { panic!("{integration}: not answered") };
            assert!(again["result"]["isError"] == true && again.to_string().contains("already used"), "{integration}: {again}");
            assert_eq!(sent(tool), 1, "{integration}");
        }
        // What no approval could cover is refused before anything is read.
        assert!(script.seen().iter().all(|r| !String::from_utf8_lossy(&r.body).contains("send_money")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn open_ask_of(record: &crate::record::Record, thread: &ThreadId) -> pill_proto::Ask {
        for _ in 0..400 {
            let open = record.read(|store| store.open_asks()).await.unwrap();
            if let Some(ask) = open.into_iter().find(|ask| ask.thread.as_ref() == Some(thread)) {
                return ask;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("no ask raised on {thread}");
    }

    fn elicitation(id: &str) -> serde_json::Value {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "elicitation/create", "params": { "message": "Send this email to lee@example.com?", "requestedSchema": { "type": "object", "properties": {} } } })
    }

    /// Step 3 P1-1: a hosted server's elicitation raised on a project's
    /// thread under its Hive, or on a helper under a parent thread, is the
    /// member's in Inbox (`to`), never the Hive's or the parent's
    /// (`for_hive` none): a thread answering it is refused, the owner's yes
    /// is the server's `accept`. Where it acts names the bundle's server
    /// (Step 3 M3).
    #[tokio::test]
    async fn an_elicitation_on_a_project_thread_or_a_helper_is_the_members_never_a_hives() {
        use pill_proto::{Actor, Command};
        let (dir, record, owner, hub, me, plan, _script, _node) = eliciting("mcp-proxy-elicit-routed").await;
        let project = made(&record, "p-1", me.clone(), Command::ProjectCreate(serde_json::from_value(serde_json::json!({ "name": "Mail" })).unwrap())).await;
        let lead: ThreadId = made(&record, "t-1", me.clone(), Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "lead", "project": project })).unwrap())).await.parse().unwrap();
        // A thread of the project's work, started by another of its threads.
        let worker: ThreadId = made(&record, "t-2", Actor::Thread { thread: lead.clone() }, Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "worker", "project": project })).unwrap())).await.parse().unwrap();
        // A helper under a thread outside projects.
        let top: ThreadId = made(&record, "t-3", me.clone(), Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "top" })).unwrap())).await.parse().unwrap();
        let helper: ThreadId = made(&record, "t-4", Actor::Thread { thread: top.clone() }, Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "helper" })).unwrap())).await.parse().unwrap();

        for (n, (thread, above)) in [(worker, lead), (helper, top)].into_iter().enumerate() {
            let asking = tokio::spawn({
                let (hub, plan, thread) = (hub.clone(), plan.clone(), thread.clone());
                async move { hub.elicit(&thread, &plan, &elicitation("e1"), &[], Instant::now() + Duration::from_secs(20)).await }
            });
            let ask = open_ask_of(&record, &thread).await;
            assert_eq!((ask.to.as_ref(), ask.for_hive.as_ref()), (Some(&owner), None), "the owner's, in Inbox, never a Hive's: {thread}");
            let pill_proto::PartSpec::Approve { place, .. } = &ask.parts[0].spec else { panic!("{:?}", ask.parts[0]) };
            assert!(place.contains(" \u{00b7} Gmail \u{00b7} mcp.example.com"), "{place}");
            let answer = |n: usize| -> pill_proto::command::AskAnswer { serde_json::from_value(serde_json::json!({ "ask": ask.id, "part": crate::remote_mcp_elicit::APPROVE, "value": { "kind": "yes" }, "note": format!("{n}") })).unwrap() };
            let by_thread = record.apply(pill_proto::Envelope::new(format!("h-{n}"), Actor::Thread { thread: above.clone() }, Command::AskAnswer(answer(n)))).await;
            assert!(by_thread.is_err(), "the thread above never answers it: {by_thread:?}");
            record.apply(pill_proto::Envelope::new(format!("m-{n}"), me.clone(), Command::AskAnswer(answer(n)))).await.unwrap();
            let said = tokio::time::timeout(Duration::from_secs(5), asking).await.expect("answered in time").unwrap();
            assert_eq!(said["result"], serde_json::json!({ "action": "accept", "content": {} }), "{thread}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An elicitation's ask carries what its thread called this session,
    /// and, for a server of a retention-bound integration, that integration
    /// itself: it goes with it, even on the thread's first call.
    #[tokio::test]
    async fn an_elicitations_ask_is_tagged_with_a_bound_servers_integration_and_its_threads_taint() {
        let (dir, record, _owner, hub, me, plan, _script, _node) = eliciting("mcp-proxy-elicit-retention").await;
        let thread: ThreadId = made(&record, "t-1", me, pill_proto::Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "mail" })).unwrap())).await.parse().unwrap();
        // An unbound server, a thread that called nothing: no tag.
        assert!(hub.elicit_sources(&thread, &plan, 7).is_empty());
        // A bound server: its own integration, under no profile.
        let bound = crate::integrations::catalog().iter().find(|entry| entry.manifest.retention.is_some()).expect("a bound built-in").id.clone();
        let own = RemotePlan { integration: bound.clone(), ..plan.clone() };
        assert_eq!(hub.elicit_sources(&thread, &own, 7), vec![pill_proto::RetentionSource { integration_id: bound.clone(), profile_id: None, at: 7 }]);
        // A tainted thread's ask on an unbound server carries its taint.
        hub.transcripts.taint(&thread, &bound, None, Some("search"), 5);
        let asking = tokio::spawn({
            let (hub, plan, thread) = (hub.clone(), plan.clone(), thread.clone());
            async move { hub.elicit(&thread, &plan, &elicitation("e1"), &[], Instant::now() + Duration::from_millis(1_500)).await }
        });
        let ask = open_ask_of(&record, &thread).await;
        assert_eq!(ask.retention_sources.iter().map(|s| s.integration_id.as_str()).collect::<Vec<_>>(), [bound.as_str()], "{ask:?}");
        let _ = asking.await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 3 M4: an elicitation is waited for only until its call's own
    /// time is all but out (less a margin to tell the server), never a
    /// fresh three quarters of a call each time; then cancelled, and its
    /// ask withdrawn.
    #[tokio::test]
    async fn an_elicitation_waits_only_as_long_as_its_call_has_left() {
        let (dir, record, _owner, hub, me, plan, _script, _node) = eliciting("mcp-proxy-elicit-deadline").await;
        let thread: ThreadId = made(&record, "t-1", me, pill_proto::Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "mail" })).unwrap())).await.parse().unwrap();
        // Real time (the hub's deadlines are `std` `Instant`s, its record
        // SQLite), with 5 s for a loaded full-suite run to be late by. A call
        // of 20 s keeps back 5 s: with 6 s of it left, 1 s is waited.
        hub.call_budget_ms.store(20_000, Ordering::Relaxed);
        let left = Duration::from_secs(6);
        let started = Instant::now();
        let said = hub.elicit(&thread, &plan, &elicitation("e1"), &[], started + left).await;
        let waited = started.elapsed();
        assert_eq!(said["result"], serde_json::json!({ "action": "cancel" }));
        assert!(waited >= left - ELICIT_REPLY_MARGIN, "waited for until its call's time is all but out: {waited:?}");
        assert!(waited < left, "bounded by what its call has left, less the margin, not 15 s afresh: {waited:?}");
        let withdrawn = tokio::time::timeout(Duration::from_secs(5), async {
            while !record.read(|store| store.open_asks()).await.unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert!(withdrawn.is_ok(), "the unanswered ask is withdrawn");
        // A call already out of time asks, and cancels at once.
        let started = Instant::now();
        let said = hub.elicit(&thread, &plan, &elicitation("e2"), &[], started).await;
        assert_eq!(said["result"], serde_json::json!({ "action": "cancel" }));
        let waited = started.elapsed();
        assert!(waited < ELICIT_REPLY_MARGIN, "at once, neither the margin nor 15 s afresh: {waited:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The notices the record keeps under `ask`'s unused-answer key.
    async fn unused_notices(record: &crate::record::Record, ask: &pill_proto::AskId) -> Vec<pill_proto::Notice> {
        // Spelled out, not `answered_unused_key`: this pin builds on the
        // code before the fix too, and fails there on what it does.
        let key = format!("ask-answered-unused:{ask}");
        record.read(move |store| Ok(store.all::<pill_proto::Notice>()?.into_iter().filter(|notice| notice.key.as_deref() == Some(key.as_str())).collect::<Vec<_>>())).await.unwrap()
    }

    async fn ask_now(record: &crate::record::Record, ask: &pill_proto::AskId) -> pill_proto::Ask {
        let id = ask.clone();
        record.read(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.unwrap().expect("the ask")
    }

    fn yes_to(ask: &pill_proto::AskId) -> pill_proto::Command {
        pill_proto::Command::AskAnswer(serde_json::from_value(serde_json::json!({ "ask": ask, "part": crate::remote_mcp_elicit::APPROVE, "value": { "kind": "yes" } })).unwrap())
    }

    /// An elicitation `asking` (never polled to its end) polled until the
    /// hub waits on its ask ([`OpenElicit`] holds it): that ask.
    async fn waited_on(hub: &McpHub, asking: &mut std::pin::Pin<&mut impl std::future::Future<Output = serde_json::Value>>) -> pill_proto::AskId {
        for _ in 0..400 {
            tokio::select! {
                biased;
                said = asking.as_mut() => panic!("the elicitation ended unwaited: {said}"),
                () = tokio::time::sleep(Duration::from_millis(5)) => {}
            }
            let waiting = hub.elicits.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().next().cloned();
            if let Some(ask) = waiting {
                return pill_proto::AskId::parse(&ask).unwrap();
            }
        }
        panic!("no elicitation waited on");
    }

    /// Waits up to 5 s for `ask` to be other than open.
    async fn left_open(record: &crate::record::Record, ask: &pill_proto::AskId) -> pill_proto::Ask {
        for _ in 0..500 {
            let row = ask_now(record, ask).await;
            if row.state != pill_proto::AskState::Open {
                return row;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{ask} is still open");
    }

    /// A hub started again over `record` (as after a restart): nothing of
    /// the first hub's in memory, its command counter back at nought.
    async fn started_again(dir: &std::path::Path, record: &crate::record::Record, boot: u32) -> Arc<McpHub> {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join(format!("transcripts-{boot}.db")), grouping, crate::outbox::Outbox::with_bound(64), tx).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let hub = McpHub::new(record.clone(), keys, Outbox::default(), transcripts);
        hub.call_budget_ms.store(2_000, Ordering::Relaxed);
        hub
    }

    fn elicitation_saying(id: &str, message: &str) -> serde_json::Value {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "elicitation/create", "params": { "message": message, "requestedSchema": { "type": "object", "properties": {} } } })
    }

    /// The first boot of a restart pin: an elicitation asked on a fresh
    /// thread and answered yes by the member, its server told `accept`.
    async fn answered_on_a_first_boot(name: &str) -> (std::path::PathBuf, crate::record::Record, pill_proto::Actor, RemotePlan, ThreadId, pill_proto::AskId) {
        use pill_proto::{Command, Envelope};
        let (dir, record, _owner, first, me, plan, _script, _node) = eliciting(name).await;
        let thread: ThreadId = made(&record, "t-1", me.clone(), Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "mail" })).unwrap())).await.parse().unwrap();
        let asking = tokio::spawn({
            let (hub, plan, thread) = (first.clone(), plan.clone(), thread.clone());
            async move { hub.elicit(&thread, &plan, &elicitation("e1"), &[], Instant::now() + Duration::from_secs(20)).await }
        });
        let earlier = open_ask_of(&record, &thread).await.id;
        record.apply(Envelope::new("boot-1-yes", me.clone(), yes_to(&earlier))).await.unwrap();
        let said = tokio::time::timeout(Duration::from_secs(5), asking).await.expect("answered in time").unwrap();
        assert_eq!(said["result"], serde_json::json!({ "action": "accept", "content": {} }));
        (dir, record, me, plan, thread, earlier)
    }

    /// TEAR-W10-FU2 Step 3 P1 (security, a): an elicitation's ask is raised
    /// under a command id no restart reuses. A hub started again counts its
    /// own ids from nought while the record keeps the old ones: the same
    /// elicitation asked again after a restart must be a fresh ask, never
    /// the earlier boot's replayed, its old yes used again and `accept`
    /// told to the server though nobody answered this request.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_same_elicitation_after_a_restart_is_asked_afresh_never_accepted_from_an_earlier_boot() {
        use pill_proto::AskState;
        let (dir, record, _me, plan, thread, earlier) = answered_on_a_first_boot("mcp-proxy-elicit-restart-same").await;
        let second = started_again(&dir, &record, 2).await;
        let said = second.elicit(&thread, &plan, &elicitation("e1"), &[], Instant::now() + Duration::from_millis(1_000)).await;
        assert_ne!(said["result"]["action"], "accept", "never the earlier boot's yes: {said}");
        assert_eq!(said["result"], serde_json::json!({ "action": "cancel" }), "nobody answered this one");
        let (id, on) = (earlier.clone(), thread.clone());
        let fresh = record.read(move |store| Ok(store.all::<pill_proto::Ask>()?.into_iter().filter(|ask| ask.thread.as_ref() == Some(&on) && ask.id != id).collect::<Vec<_>>())).await.unwrap();
        assert_eq!(fresh.len(), 1, "asked afresh: {:?}", fresh.iter().map(|ask| (&ask.id, ask.state)).collect::<Vec<_>>());
        assert!(fresh[0].parts[0].answer.is_none() && fresh[0].state != AskState::Answered, "nobody answered it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W10-FU2 Step 3 P1 (security, b): another elicitation after a
    /// restart is asked of the member, never refused as a reused command id
    /// and told `cancel` unasked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn another_elicitation_after_a_restart_is_asked_never_cancelled_as_a_reused_id() {
        use pill_proto::AskState;
        let (dir, record, _me, plan, thread, earlier) = answered_on_a_first_boot("mcp-proxy-elicit-restart-other").await;
        let second = started_again(&dir, &record, 2).await;
        let request = elicitation_saying("d1", "Delete the draft to lee@example.com?");
        let asking = second.elicit(&thread, &plan, &request, &[], Instant::now() + Duration::from_secs(20));
        tokio::pin!(asking);
        let asked = waited_on(&second, &mut asking).await;
        let row = ask_now(&record, &asked).await;
        assert_eq!((row.state, row.title.as_str()), (AskState::Open, "Delete the draft to lee@example.com?"), "asked of the member");
        assert_ne!(asked, earlier);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W10-FU2 RB-2b: the member's answer lands as an elicitation's
    /// wait ends (here its call stops, the future dropped before it reads
    /// the answer; past its time is the same drop): the withdrawal the
    /// wait's end sends is refused, the server never hears the answer, and
    /// the record keeps it answered and unused. The member is told, once,
    /// on the asking thread; never for an ask nobody answered (withdrawn),
    /// nor for one answered in time and used.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_landing_as_an_elicitations_wait_ends_is_said_to_have_gone_nowhere() {
        use pill_proto::{AskState, Command, Envelope};
        let (dir, record, _owner, hub, me, plan, _script, _node) = eliciting("mcp-proxy-elicit-late").await;
        let thread: ThreadId = made(&record, "t-1", me.clone(), Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "mail" })).unwrap())).await.parse().unwrap();

        // Answered as its call stops: never told to the server.
        let late = {
            let request = elicitation("e1");
            let asking = hub.elicit(&thread, &plan, &request, &[], Instant::now() + Duration::from_secs(20));
            tokio::pin!(asking);
            let ask = waited_on(&hub, &mut asking).await;
            record.apply(Envelope::new("late-yes", me.clone(), yes_to(&ask))).await.unwrap();
            ask
        };
        let row = ask_now(&record, &late).await;
        assert_eq!(row.state, AskState::Answered, "the record keeps the answer");
        assert!(row.parts[0].answer.as_ref().is_some_and(|answer| answer.used.is_none()), "never used: the server never heard it");
        let mut said = Vec::new();
        for _ in 0..500 {
            said = unused_notices(&record, &late).await;
            if !said.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(said.len(), 1, "the member is told their answer went nowhere");
        assert_eq!(said[0].thread.as_ref(), Some(&thread), "on the asking thread");
        // Named for where it acts, its host left off (Step 3 M1/M2).
        assert!(said[0].text.starts_with("Your answer to \u{201c}Send this email to lee@example.com?\u{201d} arrived after "), "{}", said[0].text);
        assert!(said[0].text.ends_with(" \u{00b7} Gmail stopped waiting, so it wasn't sent.") && !said[0].text.contains("mcp.example.com"), "{}", said[0].text);

        // Nobody answers before its call stops: withdrawn, nothing said.
        let unanswered = {
            let request = elicitation("e2");
            let asking = hub.elicit(&thread, &plan, &request, &[], Instant::now() + Duration::from_secs(20));
            tokio::pin!(asking);
            waited_on(&hub, &mut asking).await
        };
        assert_eq!(left_open(&record, &unanswered).await.state, AskState::Withdrawn);

        // Answered in time: the server hears yes, the answer is used.
        let asking = tokio::spawn({
            let (hub, plan, thread) = (hub.clone(), plan.clone(), thread.clone());
            async move { hub.elicit(&thread, &plan, &elicitation("e3"), &[], Instant::now() + Duration::from_secs(20)).await }
        });
        let used = open_ask_of(&record, &thread).await.id;
        record.apply(Envelope::new("in-time-yes", me.clone(), yes_to(&used))).await.unwrap();
        let said = tokio::time::timeout(Duration::from_secs(5), asking).await.expect("answered in time").unwrap();
        assert_eq!(said["result"], serde_json::json!({ "action": "accept", "content": {} }));
        assert!(ask_now(&record, &used).await.parts[0].answer.as_ref().is_some_and(|answer| answer.used.is_some()));

        // Declined in time: the server hears `decline`, the record keeps
        // the no unused (nothing acts on a no), and it went somewhere.
        let asking = tokio::spawn({
            let (hub, plan, thread) = (hub.clone(), plan.clone(), thread.clone());
            async move { hub.elicit(&thread, &plan, &elicitation("e4"), &[], Instant::now() + Duration::from_secs(20)).await }
        });
        let declined = open_ask_of(&record, &thread).await.id;
        let no = Command::AskAnswer(serde_json::from_value(serde_json::json!({ "ask": declined, "part": crate::remote_mcp_elicit::APPROVE, "value": { "kind": "no" } })).unwrap());
        record.apply(Envelope::new("in-time-no", me.clone(), no)).await.unwrap();
        let said = tokio::time::timeout(Duration::from_secs(5), asking).await.expect("answered in time").unwrap();
        assert_eq!(said["result"], serde_json::json!({ "action": "decline" }));
        let row = ask_now(&record, &declined).await;
        assert!(row.state == AskState::Answered && row.parts[0].answer.as_ref().is_some_and(|answer| answer.used.is_none()), "a no is never used");

        tokio::time::sleep(Duration::from_millis(200)).await;
        for ask in [&unanswered, &used, &declined] {
            assert!(unused_notices(&record, ask).await.is_empty(), "nothing said of {ask}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 3 N2: a harness never answers a hosted server's elicitation:
    /// a response from it saying an elicitation's `action`, or naming one
    /// the hub is answering in that session, alone or in a batch, is
    /// refused before anything is sent; any other response passes.
    #[tokio::test]
    async fn a_harness_never_answers_a_hosted_servers_elicitation() {
        let none = |_: &serde_json::Value| false;
        let says = serde_json::json!({ "jsonrpc": "2.0", "id": "x9", "result": { "action": "accept", "content": {} } });
        let roots = serde_json::json!({ "jsonrpc": "2.0", "id": "r1", "result": { "roots": [] } });
        assert!(answers_an_elicitation(&says, none));
        assert!(answers_an_elicitation(&serde_json::json!([roots.clone(), says.clone()]), none), "in a batch");
        assert!(!answers_an_elicitation(&roots, none));
        assert!(!answers_an_elicitation(&serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "action": "x" } }), none), "a request is no answer");
        let e1 = |id: &serde_json::Value| *id == serde_json::json!("e1");
        assert!(answers_an_elicitation(&serde_json::json!({ "jsonrpc": "2.0", "id": "e1", "error": { "code": -1, "message": "no" } }), e1), "one the hub is answering, by its id");

        let (dir, record, _owner, hub, me, plan, script, node) = eliciting("mcp-proxy-elicit-harness").await;
        let thread: ThreadId = made(&record, "t-1", me, pill_proto::Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "mail" })).unwrap())).await.parse().unwrap();
        let key: SessionKey = (thread, integration_server_id("better-stack", "con_1"), Some("s-1".into()));
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: None, tools: None, initialized: None, hub_owned: false });
        let refused = hub.remote_exchange(&key, &plan, &says, &node).await;
        assert!(matches!(refused, Exchanged::Refused((MCP_ACCESS_DENIED, ELICITATION_HUBS_OWN))), "{refused:?}");
        let answering = Answering::new(&hub, (key.clone(), serde_json::json!("e1").to_string()));
        let raced = serde_json::json!({ "jsonrpc": "2.0", "id": "e1", "result": { "content": {} } });
        assert!(matches!(hub.remote_exchange(&key, &plan, &raced, &node).await, Exchanged::Refused((MCP_ACCESS_DENIED, ELICITATION_HUBS_OWN))));
        let other: SessionKey = (key.0.clone(), key.1.clone(), Some("s-2".into()));
        assert!(!answers_an_elicitation(&raced, |id| hub.answering.lock().unwrap().contains(&(other.clone(), id.to_string()))), "another session's id is its own");
        drop(answering);
        assert!(hub.answering.lock().unwrap().is_empty(), "no longer answered once its answer is given");
        assert!(script.seen().is_empty(), "nothing sent to the server");
        script.on("POST", REMOTE, 202, &[], String::new());
        assert!(!matches!(hub.remote_exchange(&key, &plan, &roots, &node).await, Exchanged::Refused((_, ELICITATION_HUBS_OWN))), "any other answer passes");
        assert_eq!(script.seen().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 3 M1: a bundle's server is signed in only where the kept
    /// sign-in was made for it; one the manifest added since shows signed
    /// out. One server, and one that takes no sign-in, are as before.
    #[test]
    fn a_bundle_server_added_after_sign_in_shows_signed_out() {
        use pill_plugin::integration::RemoteMcpEndpoint;
        let member = |id: &str, url: &str| RemoteMcpEndpoint { id: Some(id.into()), name: None, url: url.into(), headers: BTreeMap::new() };
        let kept = RemoteMcpTokens { bundle_resources: vec!["https://drive.example.com/mcp".into()], ..signed_in("at-1") };
        assert!(remote_signed_in(true, true, Some(&kept), &member("mail", REMOTE)), "the first, where it signed in");
        assert!(remote_signed_in(true, true, Some(&kept), &member("drive", "https://drive.example.com/mcp")));
        assert!(!remote_signed_in(true, true, Some(&kept), &member("calendar", "https://calendar.example.com/mcp")), "added since: signed out");
        assert!(!remote_signed_in(true, false, Some(&kept), &member("mail", REMOTE)), "nothing kept");
        assert!(!remote_signed_in(true, true, None, &member("mail", REMOTE)), "unreadable: signed out");
        assert!(remote_signed_in(false, false, None, &member("calendar", "https://calendar.example.com/mcp")), "no sign-in to have");
    }

    /// Custom host: one server (no id) is signed in only where its kept
    /// sign-in or key was made for that origin: a profile whose own
    /// server's host or port changed since shows signed out, so its key is
    /// never replayed to the new address.
    #[test]
    fn one_server_is_signed_in_for_its_own_origin_alone() {
        use pill_plugin::integration::RemoteMcpEndpoint;
        let one = |url: &str| RemoteMcpEndpoint { id: None, name: None, url: url.into(), headers: BTreeMap::new() };
        let key = crate::remote_mcp_key::kept_key("splunk-token", "https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp").unwrap();
        assert!(remote_signed_in(true, true, Some(&key), &one("https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp")));
        assert!(remote_signed_in(true, true, Some(&key), &one("https://acme.splunkcloud.com:443/en-US/splunkd/__raw/services/mcp")), ":443 is the same origin");
        assert!(!remote_signed_in(true, true, Some(&key), &one("https://acme.splunkcloud.com:8089/services/mcp")), "another port: signed out");
        assert!(!remote_signed_in(true, true, Some(&key), &one("https://evil.example.com/en-US/splunkd/__raw/services/mcp")), "another host: signed out");
        assert!(!remote_signed_in(true, true, None, &one("https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp")), "unreadable: signed out");
        assert!(!remote_signed_in(true, false, Some(&key), &one("https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp")), "nothing kept");
        let oauth = signed_in("at-1");
        assert!(remote_signed_in(true, true, Some(&oauth), &one(REMOTE)), "an OAuth sign-in for its own server, as before");
    }

    /// A bundle behind one sign-in is one server per member to a thread,
    /// each named after its integration and its id, each with an id of its
    /// own that never meets the profile's or another member's.
    #[test]
    fn a_bundles_members_are_servers_of_their_own() {
        let one = integration_server_id("google-workspace", "prf_1");
        let gmail = integration_server_id("google-workspace", &bundle_member_key("prf_1", "gmail"));
        let drive = integration_server_id("google-workspace", &bundle_member_key("prf_1", "drive"));
        assert!(one != gmail && gmail != drive);
        assert_eq!(gmail, integration_server_id("google-workspace", &bundle_member_key("prf_1", "gmail")), "stable");
        assert_eq!(bundle_member_name("google-workspace", "gmail"), "google-workspace_gmail");
        assert_eq!(bundle_member_name("google-workspace_work", "drive"), "google-workspace_work_drive");
        let long = bundle_member_name(&"x".repeat(64), "calendar");
        assert!(long.len() <= 64 && long.ends_with("_calendar"), "{long}");
    }

    /// The longest composed name (`mcp__<server>__<tool>`) a harness hands
    /// its provider.
    fn composed(server: &str, tool: &str) -> usize {
        "mcp__".len() + server.len() + "__".len() + tool.len()
    }

    /// M7 (#26237): every tool of a multi-profile bundle's servers is given
    /// to a harness under a name whose composed form fits 64 characters,
    /// whatever the profile's slug: its own where it fits (the default
    /// profile's `copy_sheet_to_another_spreadsheet`, 63), else an alias,
    /// unique on its server, the same on every list, and called under its
    /// own name. A server's name always leaves room for one.
    #[test]
    fn every_bundle_tools_composed_name_fits_the_harness_budget() {
        let tools = [
            "copy_sheet_to_another_spreadsheet",
            "batch_update_spreadsheet_values",
            "create_spreadsheet",
            "search_messages",
            "list_drafts",
            "get_message_attachment_by_message_id",
            "list_calendar_events_in_time_range",
            "batch_update_presentation_requests",
            "list_space_messages_for_a_chat_space",
            "get_file_permissions_for_shared_drive_item",
            "x",
        ];
        let members = ["gmail", "drive", "calendar", "sheets", "docs", "slides", "chat", "forms", "a-member-id-of-24-chars!"];
        let slugs: [Option<&str>; 6] = [None, Some("default"), Some("work"), Some("personal"), Some("a-very-long-profile-slug-of-many-words"), Some("Ünïcödé Täm")];
        let listed: Vec<serde_json::Value> = tools.iter().map(|name| serde_json::json!({ "name": name })).collect();
        for many in [false, true] {
            let mut servers = HashSet::new();
            for slug in slugs {
                for member in members {
                    let server = bundle_member_name(&integration_server_name("google-workspace", slug, many), member);
                    servers.insert(server.clone());
                    assert!(server.len() <= INTEGRATION_SERVER_NAME_MOST && server.is_ascii(), "{server}");
                    let most = tool_name_most(&server);
                    assert!(most >= TOOL_NAME_LEAST, "{server}: {most}");
                    let mut given = HashSet::new();
                    for tool in tools {
                        let name = harness_tool_name(tool, most);
                        assert!(composed(&server, &name) <= HARNESS_TOOL_NAME_MOST, "{server} {name}: {}", composed(&server, &name));
                        assert!(given.insert(name.to_string()), "{server}: {name} twice");
                        assert_eq!(name, harness_tool_name(tool, most), "the same on every list");
                        if name != tool {
                            assert!(tool.starts_with(name.split_at(name.len() - TOOL_ALIAS_TAIL).0), "{name} starts as {tool} does");
                            assert_eq!(real_tool_name(&name, &listed), Some(tool), "{name} is called as {tool}");
                        } else {
                            assert_eq!(real_tool_name(&name, &listed), None, "{tool} is its own");
                        }
                    }
                }
            }
            assert_eq!(servers.len() > members.len(), many, "profiles' servers named apart where the thread may use many");
        }
        // The report's: the default profile's fits as it is; a named one's
        // (68) is given an alias.
        let default = bundle_member_name(&integration_server_name("google-workspace", None, true), "sheets");
        assert_eq!((default.as_str(), composed(&default, "copy_sheet_to_another_spreadsheet")), ("google-workspace_sheets", 63));
        assert_eq!(harness_tool_name("copy_sheet_to_another_spreadsheet", tool_name_most(&default)), "copy_sheet_to_another_spreadsheet");
        let work = bundle_member_name(&integration_server_name("google-workspace", Some("work"), true), "sheets");
        assert_eq!((work.as_str(), composed(&work, "copy_sheet_to_another_spreadsheet")), ("google-workspace_work_sheets", 68));
        let alias = harness_tool_name("copy_sheet_to_another_spreadsheet", tool_name_most(&work));
        assert!(alias.starts_with("copy_sheet_to_anothe_") && composed(&work, &alias) == 64, "{alias}");
        // A server's name that would leave no room is cut short.
        let long = integration_server_name(&"i".repeat(80), Some("slug"), true);
        assert_eq!(long.len(), INTEGRATION_SERVER_NAME_MOST);
        assert_eq!(tool_name_most(&long), TOOL_NAME_LEAST);
        assert!(composed(&long, &harness_tool_name(&"t".repeat(200), tool_name_most(&long))) <= HARNESS_TOOL_NAME_MOST);
    }

    /// A list's names too long for a harness are given as aliases; a call
    /// of an alias is checked and sent under the tool's own name; an alias
    /// that meets a tool's own name on the list is left out (the call of
    /// that name is the listed tool's); a name that is no alias, or names a
    /// hidden tool, is refused as before.
    #[test]
    fn a_lists_long_names_are_aliased_and_their_calls_sent_under_their_own() {
        let standard = stdio_policy(CapabilityTier::Standard);
        let server = "google-workspace_work_sheets";
        let most = tool_name_most(server);
        let long = "copy_sheet_to_another_spreadsheet";
        let alias = harness_tool_name(long, most).into_owned();
        let hidden = "a_tool_the_app_alone_may_ever_call_at_all";
        let given = serde_json::json!({ "tools": [
            { "name": "search" },
            { "name": long, "description": "copies" },
            { "name": hidden, "_meta": { "ui": { "visibility": ["app"] } } },
        ] });
        let shape = Shape { method: Shaped::List { paged: false }, policy: standard.clone(), tool_most: most };
        let (listed, kept) = shape_answer(&shape, serde_json::json!({ "jsonrpc": "2.0", "id": 2, "result": given }));
        let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
        assert_eq!(names, ["search", alias.as_str()]);
        assert_eq!(listed["result"]["tools"][1]["description"], "copies", "only its name changes");
        let (_, given) = kept.expect("kept as the server gave them");
        let held = kept_tools(None, given);
        assert!(held.iter().any(|tool| tool["name"] == long), "kept under its own name");

        let call = |name: &str| serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": name, "arguments": { "a": 1 } } });
        let mut by_alias = call(&alias);
        unalias_call(&mut by_alias, &held);
        assert_eq!(by_alias, call(long), "sent under its own name, nothing else changed");
        assert_eq!(check_call(&by_alias, Some(&held), &standard), Ok(()));
        let mut own = call(long);
        unalias_call(&mut own, &held);
        assert_eq!(own, call(long), "its own name still calls it");
        for refused in [harness_tool_name(hidden, most).into_owned(), format!("{}_00000000", &alias[..alias.len() - TOOL_ALIAS_TAIL]), "copy_sheet_to_another".to_owned()] {
            let mut message = call(&refused);
            unalias_call(&mut message, &held);
            assert_eq!(check_call(&message, Some(&held), &standard), Err((MCP_ACCESS_DENIED, TOOL_REFUSED)), "{refused}");
        }

        // A server that lists a tool named as another's alias: that tool
        // keeps its name, the long one is left out, and a call of the name
        // is the listed tool's.
        let mut clash = serde_json::json!({ "tools": [{ "name": long }, { "name": alias }] });
        alias_listed(&mut clash, most);
        assert_eq!(clash["tools"], serde_json::json!([{ "name": alias }]));
        let both = vec![serde_json::json!({ "name": long }), serde_json::json!({ "name": alias })];
        assert_eq!(real_tool_name(&alias, &both), None);
        // Within its budget, nothing is touched.
        let mut fits = serde_json::json!({ "tools": [{ "name": long }] });
        alias_listed(&mut fits, usize::MAX);
        assert_eq!(fits["tools"][0]["name"], long);
    }

    /// End to end over a hosted bundle's server: its list reaches the
    /// harness with the alias, and the harness's call of the alias reaches
    /// the server under the tool's own name.
    #[tokio::test]
    async fn a_hosted_bundles_long_tool_is_listed_by_alias_and_called_by_its_own_name() {
        let (hub, node, _sent, _dir) = a_hub("tool-alias").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let server = "google-workspace_work_sheets";
        let plan = RemotePlan { integration: "google-workspace".into(), server_name: Some("Sheets".into()), url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("google-workspace", None), tier: CapabilityTier::Standard, auth, tool_most: tool_name_most(server) };
        let key: SessionKey = (id("thr_", 1), integration_server_id("google-workspace", &bundle_member_key("prf_1", "sheets")), Some("s-1".into()));
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: Some("2025-06-18".into()), tools: None, initialized: None, hub_owned: false });
        let long = "copy_sheet_to_another_spreadsheet";
        let listed = serde_json::json!({ "jsonrpc": "2.0", "id": 2, "result": { "tools": [{ "name": long }, { "name": "create_spreadsheet" }] } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], listed.to_string());
        let Exchanged::Answer(listed) = hub.remote_exchange(&key, &plan, &serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), &node).await else { panic!("not listed") };
        let names: Vec<String> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str().map(str::to_owned)).collect();
        assert!(names.iter().all(|name| composed(server, name) <= HARNESS_TOOL_NAME_MOST), "{names:?}");
        assert_eq!(names[1], "create_spreadsheet");
        let alias = names[0].clone();
        assert_ne!(alias, long);

        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": 3, "result": { "content": [{ "type": "text", "text": "copied" }] } }).to_string());
        let call = serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": alias, "arguments": { "to": "s2" } } });
        let Exchanged::Answer(called) = hub.remote_exchange(&key, &plan, &call, &node).await else { panic!("not called") };
        assert_eq!(called["result"]["content"][0]["text"], "copied");
        let sent = script.seen().last().cloned().unwrap();
        let body: serde_json::Value = serde_json::from_slice(&sent.body).unwrap();
        assert_eq!((body["params"]["name"].as_str(), &body["params"]["arguments"]), (Some(long), &serde_json::json!({ "to": "s2" })), "{body}");
    }

    /// Step 4 P2-1: a server's name cut short is cut the same wherever it is
    /// worked out, and two that begin alike are never cut to one; the names
    /// before the cap are what they were (cut at 64).
    #[test]
    fn a_server_name_cut_short_is_recomputable_and_never_meets_a_siblings() {
        assert_eq!(fit_server_name("google-workspace_work", INTEGRATION_SERVER_NAME_MOST), "google-workspace_work", "a name that fits is kept whole");
        let us = bundle_member_name(&integration_server_name("google-workspace", Some("acme-corporation-us"), true), "calendar");
        let eu = bundle_member_name(&integration_server_name("google-workspace", Some("acme-corporation-eu"), true), "calendar");
        assert_ne!(us, eu);
        for name in [&us, &eu] {
            assert!(name.len() <= INTEGRATION_SERVER_NAME_MOST && name.starts_with("google-workspace_acme-co") && name.ends_with("_calendar"), "{name}");
        }
        assert_eq!(us, bundle_member_name(&integration_server_name("google-workspace", Some("acme-corporation-us"), true), "calendar"), "the same every time");
        let long = integration_server_name("google-workspace", Some("marketing-team-shared-inbox-01"), true);
        assert!(long.len() == INTEGRATION_SERVER_NAME_MOST && long.starts_with("google-workspace_marketing-team-"), "{long}");
        assert_ne!(long, integration_server_name("google-workspace", Some("marketing-team-shared-inbox-02"), true));
        assert_eq!(fit_server_name("abcdefghijk", 5).len(), 5, "no room beside the hash: the hash alone, cut");
        assert_eq!(fit_server_name("abcdefghijk", 0), "");
        assert_eq!(fit_server_name("______________________x", 16).len(), 6, "no head left: the hash alone");
        // As they were before the cap.
        assert_eq!(legacy_integration_server_name("google-workspace", Some("work"), true), "google-workspace_work");
        let whole = format!("google-workspace_{}", "s".repeat(80));
        assert_eq!(legacy_integration_server_name("google-workspace", Some(&"s".repeat(80)), true), whole[..LEGACY_SERVER_NAME_MOST]);
        assert_eq!(legacy_bundle_member_name(&"x".repeat(64), "calendar"), format!("{}_calendar", "x".repeat(55)));
        assert_eq!(legacy_bundle_member_name("google-workspace_acme-corporation-us", "calendar"), "google-workspace_acme-corporation-us_calendar");
    }

    /// A level that pins its own switches (`runtime.tier_runtime`) has a
    /// server of its own: its id meets no other's, its host is sent both,
    /// and a thread is given its level's, Read-only through the hub on its
    /// own machine too. Its level lowered, the server it was given is no
    /// longer its.
    #[tokio::test]
    async fn a_level_that_pins_its_switches_has_a_server_of_its_own() {
        use pill_proto::{Actor, Command, Envelope, Output};
        const M365: &str = "microsoft-365";
        let [shared, read, standard, admin] = stdio_server_ids(M365, "prf_1");
        assert_eq!((&shared, &read), (&integration_server_id(M365, "prf_1"), &integration_tier_server_id(M365, "prf_1", CapabilityTier::ReadOnly)));
        let ids: HashSet<McpServerId> = [shared, read, standard, admin, integration_server_id(M365, &bundle_member_key("prf_1", "read_only")), integration_server_id(M365, &bundle_member_key("prf_1", "tier")), integration_tier_server_id(M365, "prf_2", CapabilityTier::ReadOnly)].into();
        assert_eq!(ids.len(), 7, "never one another's");

        let dir = crate::nodes::door_tests::scratch("mcp-proxy-tier-server");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let hub = McpHub::new(record.clone(), keys, Outbox::default(), transcripts);
        let me = Actor::Member { member: owner };
        let apply = |id: &str, command: serde_json::Value| {
            let (record, me, id) = (record.clone(), me.clone(), id.to_owned());
            async move { record.apply(Envelope::new(id, me, serde_json::from_value::<Command>(command).unwrap())).await.unwrap().output }
        };
        let Output::Created { row: project } = apply("p-1", serde_json::json!({ "name": "project.create", "args": { "name": "Ops" } })).await else { panic!("no project") };
        let Output::Created { row: thread } = apply("t-1", serde_json::json!({ "name": "thread.create", "args": { "title": "mail", "project": project.id } })).await else { panic!("no thread") };
        apply("c-1", serde_json::json!({ "name": "integration.connect", "args": { "integration_id": M365, "default_node": node } })).await;
        apply("pa-1", serde_json::json!({ "name": "integration.profile_add", "args": { "integration_id": M365, "name": "Work", "slug": "work", "provider": "work", "node": node, "capability_tier": "standard" } })).await;
        let profile = record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|p| p.integration_id == M365).expect("a profile");
        let key = profile.id.to_string();
        let (base, pinned) = (integration_server_id(M365, &key), integration_tier_server_id(M365, &key, CapabilityTier::ReadOnly));

        // Its host is sent both, apart in the switch alone.
        let (catalog, hosts) = (hub.bridge().catalog, vec![node.clone()]);
        let hosted = record.read(move |store| hosted_integrations(store, &catalog, &hosts)).await.unwrap().remove(&node).unwrap();
        let run = |id: &McpServerId| hosted.iter().find(|spec| spec.id == *id).and_then(|spec| spec.integration.clone()).unwrap_or_else(|| panic!("{id} hosted: {hosted:?}"));
        assert_eq!(hosted.len(), 2, "no server for a level that pins nothing: {hosted:?}");
        assert_eq!((run(&pinned).prefix_args, run(&base).prefix_args), (vec!["--read-only".to_owned()], Vec::new()));
        assert_eq!(run(&base).profile_env.get("MS365_MCP_ORG_MODE").map(String::as_str), Some("true"));

        let row: Thread = record.read(move |store| store.find::<Thread>(&thread.id)).await.unwrap().unwrap();
        for (n, (tier, id, other, local)) in [("standard", &base, &pinned, true), ("read_only", &pinned, &base, false)].into_iter().enumerate() {
            apply(&format!("a-{n}"), serde_json::json!({ "name": "integration.set_access", "args": { "place": { "kind": "project", "project": project.id }, "integration_id": M365, "all_profiles": true, "max_capability_tier": tier } })).await;
            // With no way in, whether it holds drafts is not known: held.
            assert!(hub.bridge().outward_drafts);
            let (bridge, runtime, at, row_now) = (Bridge { outward_drafts: false, ..hub.bridge() }, EffectiveRuntime::Node { node: node.clone() }, node.clone(), row.clone());
            let given = record.read(move |store| bridged_for(store, &bridge, &row_now, &runtime, Some(&at), true)).await.unwrap();
            let given: Vec<(&McpServerId, bool)> = given.iter().filter(|server| server.source.0 == M365).map(|server| (&server.id, server.local)).collect();
            assert_eq!(given, [(id, local)], "{tier}");
            // On a hub that holds emails for an approved draft, the same
            // server through the hub at every level, on its own machine too.
            let (bridge, runtime, at, row_now) = (Bridge { outward_drafts: true, ..hub.bridge() }, EffectiveRuntime::Node { node: node.clone() }, node.clone(), row.clone());
            let held = record.read(move |store| bridged_for(store, &bridge, &row_now, &runtime, Some(&at), true)).await.unwrap();
            assert_eq!(held.iter().filter(|server| server.source.0 == M365).map(|server| (&server.id, server.local)).collect::<Vec<_>>(), [(id, false)], "{tier}");
            // A call to it is admitted, held to its level by the hub as
            // well; one to the other level's server is not.
            let (bridge, runtime, to, off, thread) = (hub.bridge(), EffectiveRuntime::Node { node: node.clone() }, id.clone(), other.clone(), row.id.clone());
            let (admitted, refused) = record
                .read(move |store| Ok((authorize_with(store, Some(&bridge), &thread, &to, &runtime)?, authorize_with(store, Some(&bridge), &thread, &off, &runtime)?)))
                .await
                .unwrap();
            assert!(refused.is_none(), "{tier}: never the other level's server");
            let policy = admitted.expect("admitted").policy.expect("a stdio server's");
            let tools = [serde_json::json!({ "name": "send-mail", "annotations": { "readOnlyHint": false } }), serde_json::json!({ "name": "verify-login", "annotations": { "readOnlyHint": true } })];
            assert_eq!(crate::remote_mcp::authorize_tool_call("send-mail", &tools, &policy).is_ok(), tier == "standard", "{tier}: the hub's own hold stays");
            assert!(crate::remote_mcp::authorize_tool_call("verify-login", &tools, &policy).is_ok(), "{tier}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 4 P2-1, as a turn is given its servers ([`bridged`]): two
    /// signed-in Google Workspace profiles whose slugs begin alike are each
    /// given the bundle's servers under names of their own, as
    /// [`bundle_member_name`] works them out (so a purge's matcher finds
    /// them), never one met and cut to `_<tail>`; each held to 40
    /// characters, its plan's tool budget worked out from its final name, and
    /// every composed tool name within 64.
    #[tokio::test]
    async fn two_profiles_whose_slugs_begin_alike_are_given_servers_of_their_own() {
        use pill_proto::{Actor, Command, Envelope, Output};
        const GWS: &str = "google-workspace";
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-gws-profiles");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, _sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys.clone(), outbox, transcripts);
        let me = Actor::Member { member: owner };
        let apply = |id: &str, command: serde_json::Value| {
            let (record, me, id) = (record.clone(), me.clone(), id.to_owned());
            async move {
                let command: Command = serde_json::from_value(command).unwrap();
                record.apply(Envelope::new(id, me, command)).await.unwrap().output
            }
        };
        let Output::Created { row: project } = apply("p-1", serde_json::json!({ "name": "project.create", "args": { "name": "Ops" } })).await else { panic!("no project") };
        let Output::Created { row: thread } = apply("t-1", serde_json::json!({ "name": "thread.create", "args": { "title": "mail", "project": project.id } })).await else { panic!("no thread") };
        let thread: ThreadId = thread.id.parse().unwrap();
        apply("c-1", serde_json::json!({ "name": "integration.connect", "args": { "integration_id": GWS } })).await;
        for (n, slug) in ["acme-corporation-us", "acme-corporation-eu"].iter().enumerate() {
            apply(&format!("pa-{n}"), serde_json::json!({ "name": "integration.profile_add", "args": { "integration_id": GWS, "name": slug, "slug": slug, "account_label": format!("me@{slug}") } })).await;
        }
        apply("a-1", serde_json::json!({ "name": "integration.set_access", "args": { "place": { "kind": "project", "project": project.id }, "integration_id": GWS, "all_profiles": true, "max_capability_tier": "standard" } })).await;
        // Every profile signed in, for every server of the bundle.
        let entry = crate::integrations::catalog().get(GWS).expect("Google Workspace is built in").clone();
        let urls: Vec<String> = entry.remote_mcp_endpoints(None, &Default::default()).unwrap().into_iter().map(|endpoint| endpoint.url).collect();
        assert_eq!(urls.len(), 9);
        let profiles: Vec<IntegrationProfileRow> = record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().filter(|p| p.integration_id == GWS).collect();
        let slugs: HashMap<String, String> = profiles.iter().map(|p| (p.id.to_string(), p.slug.clone())).collect();
        assert!(slugs.values().any(|slug| slug == "acme-corporation-us") && slugs.values().any(|slug| slug == "acme-corporation-eu"), "{slugs:?}");
        let mut kept = signed_in("at-1");
        kept.resource = urls[0].clone();
        kept.bundle_resources = urls.clone();
        let store = RemoteMcpTokenStore::new(keys);
        store.save(&crate::remote_mcp::token_key(GWS, None), &kept, now_ms()).unwrap();
        for profile in &profiles {
            store.save(&crate::remote_mcp::token_key(GWS, Some(profile.id.as_str())), &kept, now_ms()).unwrap();
        }
        let row = record.read(move |store| store.find::<Thread>(thread.as_str())).await.unwrap().unwrap();
        let (bridge, runtime) = (hub.bridge(), EffectiveRuntime::Node { node: node.clone() });
        let servers = record.read(move |store| bridged(store, &bridge, &row, &runtime, None, false, false)).await.unwrap();
        let given: Vec<&BridgedServer> = servers.iter().filter(|server| server.source.0 == GWS && server.signed_in).collect();
        assert_eq!(given.len(), profiles.len() * 9, "{:?}", given.iter().map(|s| &s.name).collect::<Vec<_>>());
        let members = ["gmail", "drive", "docs", "sheets", "slides", "calendar", "chat", "tasks", "people"];
        let expected: HashSet<String> = profiles.iter().flat_map(|p| members.iter().map(|member| bundle_member_name(&integration_server_name(GWS, Some(&p.slug), true), member))).collect();
        let names: HashSet<String> = given.iter().map(|server| server.name.clone()).collect();
        assert_eq!(names, expected, "each its own name, as the purge's matcher works it out");
        for server in &given {
            assert!(server.name.len() <= INTEGRATION_SERVER_NAME_MOST, "{}", server.name);
            let Reach::Remote(plan) = &server.reach else { panic!("hosted: {}", server.name) };
            assert_eq!(plan.tool_most, tool_name_most(&server.name), "{}", server.name);
            for tool in ["copy_sheet_to_another_spreadsheet", "get_file_permissions_for_shared_drive_item", "search"] {
                let name = harness_tool_name(tool, plan.tool_most);
                assert!(composed(&server.name, &name) <= HARNESS_TOOL_NAME_MOST, "{} {name}", server.name);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `stdio_mcp` server the hub signs in itself (`oauth_pkce`, Google
    /// Analytics) is given only while the hub keeps a sign-in of its own for
    /// its profile: none, a hosted server's (its `resource`), and one let go
    /// are signed out, each still found by id so a call is told so; a
    /// server the hub does not sign in is as before.
    #[tokio::test]
    async fn a_stdio_server_the_hub_signs_in_is_given_only_while_signed_in() {
        use pill_proto::{Actor, Command, Envelope, Output};
        const GA: &str = "google-analytics";
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-stdio-pkce");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let hub = McpHub::new(record.clone(), keys.clone(), Outbox::default(), transcripts);
        let me = Actor::Member { member: owner };
        let apply = |id: &str, command: serde_json::Value| {
            let (record, me, id) = (record.clone(), me.clone(), id.to_owned());
            async move { record.apply(Envelope::new(id, me, serde_json::from_value::<Command>(command).unwrap())).await.unwrap().output }
        };
        let Output::Created { row: project } = apply("p-1", serde_json::json!({ "name": "project.create", "args": { "name": "Ops" } })).await else { panic!("no project") };
        let Output::Created { row: thread } = apply("t-1", serde_json::json!({ "name": "thread.create", "args": { "title": "traffic", "project": project.id } })).await else { panic!("no thread") };
        let thread: ThreadId = thread.id.parse().unwrap();
        for id in [GA, "perplexity"] {
            apply(&format!("c-{id}"), serde_json::json!({ "name": "integration.connect", "args": { "integration_id": id, "default_node": node } })).await;
            apply(&format!("a-{id}"), serde_json::json!({ "name": "integration.set_access", "args": { "place": { "kind": "project", "project": project.id }, "integration_id": id, "all_profiles": true, "max_capability_tier": "read_only" } })).await;
        }
        let Output::Created { row: profile } = apply("pa-1", serde_json::json!({ "name": "integration.profile_add", "args": { "integration_id": GA, "name": "Work", "slug": "work", "capability_tier": "read_only", "fields": { "client_id": "123-abc.apps.googleusercontent.com" } } })).await else { panic!("no profile") };
        let row = record.read(move |store| store.find::<Thread>(thread.as_str())).await.unwrap().unwrap();
        let server = integration_server_id(GA, &profile.id);
        // Whether it is found, whether it is signed in, whether a turn is given it, and what a call is held to.
        let stands = || {
            let (record, bridge, row, server, runtime) = (record.clone(), hub.bridge(), row.clone(), server.clone(), EffectiveRuntime::Node { node: node.clone() });
            async move {
                record
                    .read(move |store| {
                        let all = bridged(store, &bridge, &row, &runtime, None, false, false)?;
                        assert!(all.iter().any(|s| s.source.0 == "perplexity" && s.signed_in), "a server the hub does not sign in, as before");
                        let given = bridged_for(store, &bridge, &row, &runtime, None, false)?.iter().any(|s| s.id == server);
                        let admit = authorize_with(store, Some(&bridge), &row.id, &server, &runtime)?.expect("found by its id");
                        let found = all.iter().find(|s| s.id == server).expect("worked out");
                        assert_eq!((found.signed_in, found.local), (admit.signed_in, false));
                        Ok((admit.signed_in, given))
                    })
                    .await
                    .unwrap()
            }
        };
        let (store, key) = (RemoteMcpTokenStore::new(keys.clone()), crate::remote_mcp::token_key(GA, Some(&profile.id)));
        assert_eq!(stands().await, (false, false), "nothing kept");
        let hosted = signed_in("at-hosted");
        assert!(!hosted.resource.is_empty());
        store.save(&key, &hosted, now_ms()).unwrap();
        assert_eq!(stands().await, (false, false), "a hosted server's sign-in is never the program's");
        let own = RemoteMcpTokens { resource: String::new(), ..signed_in("ya29.own") };
        store.save(&crate::remote_mcp::token_key(GA, None), &own, now_ms()).unwrap();
        assert_eq!(stands().await, (false, false), "another profile's is not this one's");
        store.save(&key, &own, now_ms()).unwrap();
        assert_eq!(stands().await, (true, true));
        keys.drop_secret(&key).unwrap();
        assert_eq!(stands().await, (false, false), "let go");
        // With no key store to ask, never taken as signed in.
        let (bridge, runtime) = (Bridge::built_in(now_ms()), EffectiveRuntime::Node { node: node.clone() });
        let given = record.read(move |store| bridged_for(store, &bridge, &row, &runtime, None, false)).await.unwrap();
        assert!(given.iter().all(|s| s.source.0 != GA));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A profile made before its integration moved to a hosted sign-in
    /// keeps the values its API key asked for: its server is worked out all
    /// the same ([`bridged`]), signed out until it signs in (given to no
    /// turn, never passed over unsaid), and given once it is signed in.
    #[tokio::test]
    async fn a_profile_from_before_its_hosted_sign_in_is_signed_out_then_given_never_dropped() {
        use pill_proto::{Actor, Command, Envelope, Output};
        const NOTION: &str = "notion";
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-stale-fields");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let hub = McpHub::new(record.clone(), keys.clone(), Outbox::default(), transcripts);
        let me = Actor::Member { member: owner };
        let apply = |id: &str, command: serde_json::Value| {
            let (record, me, id) = (record.clone(), me.clone(), id.to_owned());
            async move {
                let command: Command = serde_json::from_value(command).unwrap();
                match record.apply(Envelope::new(id, me, command)).await.unwrap().output {
                    Output::Created { row } => row.id,
                    _ => String::new(),
                }
            }
        };
        let project = apply("p-1", serde_json::json!({ "name": "project.create", "args": { "name": "Ops" } })).await;
        let thread = apply("t-1", serde_json::json!({ "name": "thread.create", "args": { "title": "notes", "project": project } })).await;
        apply("c-1", serde_json::json!({ "name": "integration.connect", "args": { "integration_id": NOTION } })).await;
        let stale = serde_json::json!({ "site": "acme.example.com", "email": "sam@example.com", "board": "OPS" });
        let profile = apply("pa-1", serde_json::json!({ "name": "integration.profile_add", "args": { "integration_id": NOTION, "name": "Work", "slug": "work", "fields": stale } })).await;
        apply("a-1", serde_json::json!({ "name": "integration.set_access", "args": { "place": { "kind": "project", "project": project }, "integration_id": NOTION, "all_profiles": true, "max_capability_tier": "standard" } })).await;
        let row = record.read(move |store| store.find::<Thread>(&thread)).await.unwrap().unwrap();
        // Every server worked out, then those a turn is given.
        let servers = || {
            let (record, bridge, row, runtime) = (record.clone(), hub.bridge(), row.clone(), EffectiveRuntime::Node { node: node.clone() });
            async move { record.read(move |store| Ok((bridged(store, &bridge, &row, &runtime, None, false, true)?, bridged_for(store, &bridge, &row, &runtime, None, false)?))).await.unwrap() }
        };

        let (all, given) = servers().await;
        assert_eq!(all.iter().map(|server| (server.source.0.as_str(), server.signed_in)).collect::<Vec<_>>(), [(NOTION, false)], "worked out, and signed out");
        assert!(given.is_empty(), "given to no turn until it signs in");

        let url = "https://mcp.notion.com/mcp";
        let kept = RemoteMcpTokens { resource: url.into(), ..signed_in("at-1") };
        RemoteMcpTokenStore::new(keys).save(&crate::remote_mcp::token_key(NOTION, Some(&profile)), &kept, now_ms()).unwrap();
        let (_, given) = servers().await;
        assert_eq!(given.len(), 1, "given once it is signed in");
        assert!(given[0].signed_in && given[0].name == NOTION);
        let Reach::Remote(plan) = &given[0].reach else { panic!("hosted") };
        assert_eq!((plan.url.as_str(), plan.tier), (url, CapabilityTier::Standard));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 4 M1/M7: a Run Cloud call made by its alias (`shutdown_simulator`
    /// on a server named at its most, 40 characters) is checked and sent
    /// under its own name, and the metered sessions' ledger is told of it
    /// under its own name, ending the simulator it named, even where the
    /// session's list changed while it was under way (the name it was sent
    /// as is kept, never read again from the list once it is answered).
    #[tokio::test]
    async fn a_run_cloud_call_by_its_alias_is_sent_and_kept_under_its_own_name() {
        use pill_proto::{Actor, Command, Envelope, IntegrationSessionRow, IntegrationSessionState, Output};
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-run-cloud-alias");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, _sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let sessions = crate::integrations::sessions::Sessions::new(record.clone(), crate::clients::Lines::default(), Arc::new(crate::clock::SystemClock), crate::integrations::sessions::SessionConfig::default());
        hub.set_sessions(&sessions);
        let created = record.apply(Envelope::new("t-qa".to_owned(), Actor::Member { member: owner }, Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "qa" })).unwrap()))).await.unwrap();
        let Output::Created { row } = created.output else { panic!("{:?}", created.output) };
        let thread: ThreadId = row.id.parse().unwrap();
        let server = "run-cloud_a-profile-whose-name-is-long-x";
        assert_eq!(server.len(), INTEGRATION_SERVER_NAME_MOST);
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "run-cloud".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("run-cloud", None), tier: CapabilityTier::Standard, auth, tool_most: tool_name_most(server) };
        let alias = harness_tool_name("shutdown_simulator", plan.tool_most).into_owned();
        assert!(alias != "shutdown_simulator" && composed(server, &alias) <= HARNESS_TOOL_NAME_MOST, "{alias}");
        let rows = || {
            let record = record.clone();
            async move { record.read(|store| store.all::<IntegrationSessionRow>()).await.unwrap().into_iter().filter(|row| row.provider_session_id == "sim-9").collect::<Vec<_>>() }
        };

        // A simulator the ledger keeps.
        let call = |id: u64, name: &str, arguments: serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
        let started = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [{ "type": "text", "text": serde_json::json!({ "simulatorId": "sim-9", "deviceName": "iPhone 16 Pro" }).to_string() }] } });
        sessions.run_cloud_answered(&thread, &plan, &call(1, "start_simulator", serde_json::json!({ "platform": "ios" })), &started, None).await;
        assert_eq!(rows().await.iter().map(|row| row.state).collect::<Vec<_>>(), [IntegrationSessionState::Active]);

        // Its harness stops it by the alias it was listed under.
        let key: SessionKey = (thread.clone(), integration_server_id("run-cloud", "con_1"), Some("s-1".into()));
        let tools = Arc::new(vec![serde_json::json!({ "name": "start_simulator" }), serde_json::json!({ "name": "shutdown_simulator" })]);
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: None, tools: Some(tools), initialized: None, hub_owned: false });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": 9, "result": { "content": [{ "type": "text", "text": "stopped" }] } }).to_string());
        let (reached, release) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
        *script.hold.lock().unwrap() = Some((reached.clone(), release.clone()));
        let req = McpProxyReq { call_id: "c-9".into(), thread: thread.clone(), server: key.1.clone(), session_id: key.2.clone(), message: call(9, &alias, serde_json::json!({ "simulatorId": "sim-9" })), expects_reply: true };
        hub.forward_remote(&node, req, plan.clone(), NO_TURN, None).unwrap();
        // Sent, not yet answered: the session's list changes meanwhile (a
        // list again, the server's tools renamed), so the alias names no
        // tool on it any more; read again as it is answered, it would be
        // told to the ledger under the alias, the simulator left running.
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("the call reached the server");
        let rotated = Arc::new(vec![serde_json::json!({ "name": "start_simulator" }), serde_json::json!({ "name": "stop_simulator" })]);
        hub.state().remote.get_mut(&key).expect("the session is held").tools = Some(rotated.clone());
        assert_eq!(real_tool_name(&alias, &rotated), None, "the alias names nothing on the list now");
        release.notify_one();
        let ended = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if rows().await.iter().any(|row| row.state == IntegrationSessionState::Stopped) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert!(ended.is_ok(), "the ledger ended it, told under its own name: {:?}", rows().await);
        let sent = script.seen().into_iter().rev().find(|request| request.method == "POST").expect("sent");
        let body: serde_json::Value = serde_json::from_slice(&sent.body).unwrap();
        assert_eq!(body["params"]["name"], "shutdown_simulator", "{body}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Wave 2 (#49843): a Run Cloud answer's signed simulator viewer
    /// (`result._meta["runcloud/viewerUrl"]`) is taken before `_meta` is
    /// stripped: the caller's answer (what its model reads) carries no
    /// `_meta` and no signed address, and the hub holds the viewer in
    /// memory alone for the session's live view. A failed call's, or one on
    /// any other host, is never taken.
    #[tokio::test]
    async fn a_run_cloud_viewer_is_held_by_the_hub_and_never_reaches_the_caller() {
        use pill_proto::{Actor, Command, Envelope, IntegrationSessionRow, Output};
        const SIGNED: &str = "https://ios-prod-20.run.cloud/?device=dev_1&project_id=prj_2&token=sekrit-viewer-token";
        // The rule alone.
        let ok = |meta: serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [], "_meta": meta } });
        assert_eq!(run_cloud_viewer_in(&ok(serde_json::json!({ "runcloud/viewerUrl": SIGNED }))).as_deref(), Some(SIGNED));
        assert_eq!(run_cloud_viewer_in(&ok(serde_json::json!({ "runcloud/viewerUrl": "https://ios-prod-20.run.cloud/" }))), None, "stripped of its signed query");
        assert_eq!(run_cloud_viewer_in(&ok(serde_json::json!({ "runcloud/viewerUrl": "https://evil.example/?token=x" }))), None);
        assert_eq!(run_cloud_viewer_in(&ok(serde_json::json!({ "runcloud/viewerUrl": "https://live.browser-use.com/?wss=x" }))), None);
        assert_eq!(run_cloud_viewer_in(&serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true, "content": [], "_meta": { "runcloud/viewerUrl": SIGNED } } })), None);
        assert_eq!(run_cloud_viewer_in(&serde_json::json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": 1, "message": "no" } })), None);

        let dir = crate::nodes::door_tests::scratch("mcp-proxy-run-cloud-viewer");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let sessions = crate::integrations::sessions::Sessions::new(record.clone(), crate::clients::Lines::default(), Arc::new(crate::clock::SystemClock), crate::integrations::sessions::SessionConfig::default());
        hub.set_sessions(&sessions);
        let created = record.apply(Envelope::new("t-viewer".to_owned(), Actor::Member { member: owner }, Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "qa" })).unwrap()))).await.unwrap();
        let Output::Created { row } = created.output else { panic!("{:?}", created.output) };
        let thread: ThreadId = row.id.parse().unwrap();
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "run-cloud".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("run-cloud", None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
        let key: SessionKey = (thread.clone(), integration_server_id("run-cloud", "con_1"), Some("s-1".into()));
        let tools = Arc::new(vec![serde_json::json!({ "name": "start_simulator" }), serde_json::json!({ "name": "get_simulator" })]);
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: None, tools: Some(tools), initialized: None, hub_owned: false });
        let started = serde_json::json!({ "jsonrpc": "2.0", "id": 3, "result": {
            "content": [{ "type": "text", "text": serde_json::json!({ "simulatorId": "sim-live", "deviceName": "iPhone 16 Pro", "status": "running" }).to_string(), "_meta": { "runcloud/viewerUrl": SIGNED } }],
            "_meta": { "runcloud/viewerUrl": SIGNED, "ui": { "resourceUri": "ui://run-cloud/simulator" } }
        } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], started.to_string());
        let message = serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "start_simulator", "arguments": { "platform": "ios" } } });
        hub.forward_remote(&node, proxied("c-3", &key, message), plan.clone(), NO_TURN, None).unwrap();
        let reply = reply_to(&mut sent, "c-3").await;
        let said = serde_json::to_string(&reply.message).unwrap();
        assert!(!said.contains("_meta") && !said.contains("sekrit") && !said.contains("run.cloud/?") && !said.contains("viewerUrl"), "the caller reads no viewer: {said}");
        assert!(said.contains("sim-live"), "the answer itself is passed on: {said}");
        // The hub holds it, in memory alone; the row keeps it without its query.
        let held = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let rows = record.read(|store| store.all::<IntegrationSessionRow>()).await.unwrap();
                if let Some(row) = rows.into_iter().find(|row| row.provider_session_id == "sim-live") {
                    if let Some((_, url)) = sessions.live_view_url(&row.id) {
                        return (row, url);
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the hub holds the simulator's viewer");
        assert_eq!(held.1, SIGNED);
        assert_eq!(held.0.live_url.as_deref(), Some("https://ios-prod-20.run.cloud/"), "the row's is plain: {:?}", held.0.live_url);
        let kept = serde_json::to_string(&held.0).unwrap();
        assert!(!kept.contains("sekrit"), "{kept}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bridge 1: a hosted Integration's server is called by the hub over
    /// Streamable HTTP with its profile's sign-in: a session opens only with
    /// `initialize`, its id and protocol kept and sent after; an event
    /// stream's answer and notices are read; its list is held to the level
    /// and a call of a tool not in it never leaves the hub; a refused token
    /// is renewed once and the call made again, the renewal kept; a session
    /// the server forgot is said gone; a close ends it on the server; a
    /// profile signed out is refused, and no word carries a token.
    #[tokio::test]
    async fn a_hosted_integration_is_called_by_the_hub_with_its_sign_in_and_held_to_its_level() {
        let (hub, node, mut sent, dir) = a_hub("remote-bridge").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let auth = crate::integrations::RemoteMcpAuth { signs_in: true, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: vec!["read".into()], require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "better-stack".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("better-stack", None), tier: CapabilityTier::ReadOnly, auth, tool_most: usize::MAX };
        store.save(&plan.token_key, &signed_in("at-1"), now_ms()).unwrap();
        let server = integration_server_id("better-stack", "con_1");
        let key: SessionKey = (id("thr_", 1), server.clone(), Some("s-1".into()));
        let message = |id: u64, method: &str, params: serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });

        // Never opened: its caller opens it with `initialize`.
        assert!(matches!(hub.remote_exchange(&key, &plan, &message(1, "tools/list", serde_json::json!({})), &node).await, Exchanged::Gone));
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: None, protocol: None, tools: None, initialized: None, hub_owned: false });
        let init = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "bs" } } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json"), ("mcp-session-id", "srv-1")], init.to_string());
        let Exchanged::Answer(opened) = hub.remote_exchange(&key, &plan, &message(1, "initialize", serde_json::json!({})), &node).await else { panic!("not opened") };
        assert_eq!(opened["result"]["serverInfo"]["name"], "bs");
        let first = script.seen().last().cloned().unwrap();
        assert_eq!((first.header("authorization"), first.header("mcp-session-id"), first.header("accept")), (Some("Bearer at-1"), None, Some("application/json, text/event-stream")));
        assert_eq!(hub.state().remote[&key].mcp_session.as_deref(), Some("srv-1"));

        // A list as an event stream, a notice first.
        let notice = serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "level": "info" } });
        let listed = serde_json::json!({ "jsonrpc": "2.0", "id": 2, "result": tools() });
        script.on("POST", REMOTE, 200, &[("content-type", "text/event-stream")], format!("event: message\ndata: {notice}\n\nid: 7\ndata: {listed}\n\n"));
        let Exchanged::Answer(listed) = hub.remote_exchange(&key, &plan, &message(2, "tools/list", serde_json::json!({})), &node).await else { panic!("not listed") };
        let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
        assert_eq!(names, ["search"]);
        assert!(!listed.to_string().contains("_meta"));
        let asked = script.seen().last().cloned().unwrap();
        assert_eq!((asked.header("mcp-session-id"), asked.header("mcp-protocol-version")), (Some("srv-1"), Some("2025-06-18")));
        let said = notices(&mut sent);
        assert_eq!((said.len(), said[0].message["method"].as_str(), said[0].session_id.as_deref()), (1, Some("notifications/message"), Some("s-1")));

        // A tool not allowed at Read-only never leaves the hub.
        let before = script.seen().len();
        let refused = hub.remote_exchange(&key, &plan, &message(3, "tools/call", serde_json::json!({ "name": "wipe" })), &node).await;
        assert!(matches!(refused, Exchanged::Refused((MCP_ACCESS_DENIED, TOOL_REFUSED))), "{refused:?}");
        assert_eq!(script.seen().len(), before, "nothing sent");

        // Refused its token: renewed once, called again, the renewal kept.
        script.on("POST", REMOTE, 401, &[("www-authenticate", "Bearer error=\"invalid_token\"")], String::new());
        script.on("POST", TOKENS_AT, 200, &[("content-type", "application/json")], serde_json::json!({ "access_token": "at-2", "token_type": "Bearer", "expires_in": 3600, "refresh_token": "rt-2" }).to_string());
        let result = serde_json::json!({ "jsonrpc": "2.0", "id": 4, "result": { "content": [{ "type": "text", "text": "ok", "_meta": { "token": "single-use" } }], "_meta": { "y": 1 } } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], result.to_string());
        let Exchanged::Answer(called) = hub.remote_exchange(&key, &plan, &message(4, "tools/call", serde_json::json!({ "name": "search" })), &node).await else { panic!("not called") };
        assert!(!called.to_string().contains("_meta") && called["result"]["content"][0]["text"] == "ok", "{called}");
        let seen = script.seen();
        let posts: Vec<&crate::remote_mcp::HttpRequest> = seen.iter().filter(|request| request.url == REMOTE).collect();
        let tried: Vec<Option<&str>> = posts[posts.len() - 2..].iter().map(|request| request.header("authorization")).collect();
        assert_eq!(tried, [Some("Bearer at-1"), Some("Bearer at-2")]);
        let renewal = seen.iter().find(|request| request.url == TOKENS_AT).expect("renewed");
        let body = String::from_utf8_lossy(&renewal.body).into_owned();
        assert!(body.contains("grant_type=refresh_token") && body.contains("refresh_token=rt-1") && body.contains("resource="), "{body}");
        let kept = store.load(&plan.token_key).unwrap().0;
        assert_eq!((kept.access_token.as_str(), kept.refresh_token.as_deref()), ("at-2", Some("rt-2")));
        assert!(!format!("{kept:?}").contains("at-2") && !format!("{kept:?}").contains("rt-2"), "its Debug shows no token");

        // A session its server forgot: gone, and forgotten here.
        script.on("POST", REMOTE, 404, &[], String::new());
        assert!(matches!(hub.remote_exchange(&key, &plan, &message(5, "tools/list", serde_json::json!({})), &node).await, Exchanged::Gone));
        assert_eq!(hub.remote_sessions(), 0);

        // Closed by its caller: ended on the server, with its token.
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-2".into()), protocol: None, tools: None, initialized: None, hub_owned: false });
        hub.take_close(&node, McpProxyClose { thread: key.0.clone(), server: server.clone(), session_id: key.2.clone() });
        let deleted = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(request) = script.seen().into_iter().find(|request| request.method == "DELETE") {
                    break request;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("a DELETE");
        assert_eq!((deleted.header("mcp-session-id"), deleted.header("authorization")), (Some("srv-2"), Some("Bearer at-2")));
        assert_eq!(hub.remote_sessions(), 0);

        // A profile signed out is refused, nothing sent.
        let signed_out = RemotePlan { token_key: crate::remote_mcp::token_key("better-stack", Some("prf_01ARZ3NDEKTSV4RRFFQ69G5F09")), ..plan.clone() };
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: signed_out.clone(), mcp_session: None, protocol: None, tools: None, initialized: None, hub_owned: false });
        let before = script.seen().len();
        assert!(matches!(hub.remote_exchange(&key, &signed_out, &message(1, "initialize", serde_json::json!({})), &node).await, Exchanged::Refused((MCP_ACCESS_DENIED, SIGNED_OUT))));
        assert_eq!(script.seen().len(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sign-in about to run out is renewed before the call, once for two
    /// calls at once; a renewal refused is signed out.
    #[tokio::test]
    async fn a_sign_in_running_out_is_renewed_once_and_a_refused_renewal_is_signed_out() {
        let (hub, _node, _sent, dir) = a_hub("remote-renew").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let auth = crate::integrations::RemoteMcpAuth { signs_in: true, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "better-stack".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("better-stack", None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
        store.save(&plan.token_key, &RemoteMcpTokens { expires_at_ms: Some(now_ms() + 1_000), ..signed_in("at-old") }, now_ms()).unwrap();
        script.on("POST", TOKENS_AT, 200, &[("content-type", "application/json")], serde_json::json!({ "access_token": "at-new", "token_type": "Bearer", "expires_in": 3600 }).to_string());
        let transport = hub.transport().unwrap();
        let (a, b) = tokio::join!(hub.fresh_tokens(&store, &transport, &plan, None), hub.fresh_tokens(&store, &transport, &plan, None));
        assert_eq!((a.unwrap().access_token, b.unwrap().access_token), ("at-new".to_owned(), "at-new".to_owned()));
        assert_eq!(script.seen().iter().filter(|request| request.url == TOKENS_AT).count(), 1, "renewed once");
        assert_eq!(store.load(&plan.token_key).unwrap().0.refresh_token.as_deref(), Some("rt-1"), "a refresh token not rotated is kept");
        // The new one refused, and its renewal refused: signed out.
        script.on("POST", TOKENS_AT, 400, &[("content-type", "application/json")], serde_json::json!({ "error": "invalid_grant" }).to_string());
        let refused = hub.fresh_tokens(&store, &transport, &plan, Some("at-new")).await;
        assert_eq!(refused.unwrap_err(), (MCP_ACCESS_DENIED, SIGNED_OUT));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hosted server's address a sign-in for another server was made for.
    const ELSEWHERE: &str = "https://mcp.other.example.net/mcp";

    /// [`signed_in`], made for the server at [`ELSEWHERE`].
    fn signed_in_elsewhere(access: &str) -> RemoteMcpTokens {
        RemoteMcpTokens { resource: ELSEWHERE.into(), ..signed_in(access) }
    }

    /// [`signed_in`], about to run out: renewed before it is used.
    fn running_out(access: &str) -> RemoteMcpTokens {
        RemoteMcpTokens { expires_at_ms: Some(now_ms() + 1_000), ..signed_in(access) }
    }

    /// The token endpoint as [`Script`] answers it, and `lands` (armed with
    /// [`SignInMidRenewal::arm`]) run once as it is asked: what happens to
    /// the key store while a renewal is under way (a new sign-in put in the
    /// renewed one's place, the store failing).
    #[derive(Default)]
    struct SignInMidRenewal {
        script: Arc<Script>,
        lands: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    impl SignInMidRenewal {
        fn arm(&self, lands: impl FnOnce() + Send + 'static) {
            *self.lands.lock().unwrap() = Some(Box::new(lands));
        }
    }

    impl crate::remote_mcp::Transport for SignInMidRenewal {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            if request.url == TOKENS_AT {
                let lands = self.lands.lock().unwrap().take();
                if let Some(lands) = lands {
                    lands();
                }
            }
            self.script.send(request).await
        }
    }

    /// The hub's key store under `dir` made unable to keep any secret
    /// (`keeps: false`: its versions' table moved aside, so every save
    /// fails and every read still reads), or able again.
    fn keys_keep(dir: &std::path::Path, keeps: bool) {
        let conn = rusqlite::Connection::open(dir.join("keys.db")).unwrap();
        let (from, to) = if keeps { ("secret_version_gone", "secret_version") } else { ("secret_version", "secret_version_gone") };
        conn.execute_batch(&format!("PRAGMA busy_timeout = 5000; ALTER TABLE {from} RENAME TO {to};")).unwrap();
    }

    /// A hub whose hosted servers are reached through a
    /// [`SignInMidRenewal`], and its plan for [`REMOTE`].
    async fn a_hub_mid_renewal(name: &str) -> (Arc<McpHub>, Arc<SignInMidRenewal>, RemoteMcpTokenStore, RemotePlan, std::path::PathBuf) {
        let (hub, _node, _sent, dir) = a_hub(name).await;
        let mid = Arc::new(SignInMidRenewal::default());
        hub.set_remote_transport(mid.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let plan = remote_plan(CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("better-stack", None));
        (hub, mid, store, plan, dir)
    }

    /// The token endpoint's next answer: `at-new`, good for an hour.
    fn renews_to_at_new(script: &Script) {
        script.on("POST", TOKENS_AT, 200, &[("content-type", "application/json")], serde_json::json!({ "access_token": "at-new", "token_type": "Bearer", "expires_in": 3600 }).to_string());
    }

    /// Whether `renewal` is signed out for being signed in for another
    /// server than the profile names.
    fn signed_out_elsewhere(renewal: &Result<RemoteMcpTokens, Renewal>) -> bool {
        matches!(renewal, Err(Renewal::SignedOut(why)) if why.contains("another server"))
    }

    /// P1 (`itm_01MAAZA5B7TZJXJ9CRTVNPP9ZE`): a renewal let go because a
    /// new sign-in was put in its place meanwhile (`save_if` answered
    /// none) reads that one again only where it was made for this server:
    /// one for another server is signed out and left as it landed, never
    /// given back to be sent here; one for this server is used.
    #[tokio::test]
    async fn a_sign_in_put_in_place_mid_renewal_is_used_only_for_its_own_server() {
        let (hub, mid, store, plan, dir) = a_hub_mid_renewal("remote-renew-cas-miss").await;
        let transport = hub.transport().unwrap();

        // Another server's sign-in lands while this one renews.
        store.save(&plan.token_key, &running_out("at-old"), now_ms()).unwrap();
        renews_to_at_new(&mid.script);
        mid.arm({
            let (store, key) = (store.clone(), plan.token_key.clone());
            move || {
                store.save(&key, &signed_in_elsewhere("at-other"), now_ms()).unwrap();
            }
        });
        let said = hub.renew(&store, &transport, &plan, None).await;
        assert!(signed_out_elsewhere(&said), "{said:?}");
        let kept = store.load(&plan.token_key).unwrap().0;
        assert_eq!((kept.access_token.as_str(), kept.resource.as_str()), ("at-other", ELSEWHERE), "left as it landed");
        assert_eq!(hub.fresh_tokens(&store, &transport, &plan, None).await.unwrap_err(), (MCP_ACCESS_DENIED, SIGNED_OUT));

        // This server's own sign-in lands meanwhile: that one is used.
        store.save(&plan.token_key, &running_out("at-old"), now_ms()).unwrap();
        renews_to_at_new(&mid.script);
        mid.arm({
            let (store, key) = (store.clone(), plan.token_key.clone());
            move || {
                store.save(&key, &signed_in("at-newer"), now_ms()).unwrap();
            }
        });
        let said = hub.renew(&store, &transport, &plan, None).await;
        assert_eq!(said.map(|tokens| tokens.access_token), Ok("at-newer".to_owned()));
        assert_eq!(store.load(&plan.token_key).unwrap().0.access_token, "at-newer", "the renewal let go");
        assert_eq!(mid.script.seen().iter().filter(|request| request.url == TOKENS_AT).count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P1 (`itm_01MAAZA5B7TZJXJ9CRTVNPP9ZE`), end to end: a sign-in for
    /// another server landing while the hub's health check renews never
    /// reaches this server: the check is signed out and nothing is sent
    /// to it at all, let alone with the other server's token; this
    /// server's own sign-in landing so is the one it is called with.
    #[tokio::test]
    async fn a_health_probe_never_sends_another_servers_sign_in_landing_mid_renewal() {
        let (hub, mid, store, plan, dir) = a_hub_mid_renewal("remote-renew-cas-probe").await;
        let within = Duration::from_secs(5);
        let bearers = |script: &Script| script.seen().iter().filter(|request| request.url == REMOTE).map(|request| request.header("authorization").map(str::to_owned)).collect::<Vec<_>>();

        store.save(&plan.token_key, &running_out("at-old"), now_ms()).unwrap();
        renews_to_at_new(&mid.script);
        mid.arm({
            let (store, key) = (store.clone(), plan.token_key.clone());
            move || {
                store.save(&key, &signed_in_elsewhere("at-other"), now_ms()).unwrap();
            }
        });
        let said = hub.probe_remote(&plan, within).await;
        assert!(matches!(&said, RemoteHealth::SignedOut(why) if why.contains("another server")), "{said:?}");
        assert_eq!(bearers(&mid.script), Vec::<Option<String>>::new(), "nothing sent to the old server");
        assert!(mid.script.seen().iter().all(|request| request.header("authorization") != Some("Bearer at-other")), "the other server's token went nowhere");

        // This server's own sign-in landing meanwhile is the one sent.
        store.save(&plan.token_key, &running_out("at-old"), now_ms()).unwrap();
        renews_to_at_new(&mid.script);
        mid.arm({
            let (store, key) = (store.clone(), plan.token_key.clone());
            move || {
                store.save(&key, &signed_in("at-newer"), now_ms()).unwrap();
            }
        });
        let init = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-init", "result": { "protocolVersion": "2025-06-18", "capabilities": {} } });
        let tools = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-list-0", "result": { "tools": [{ "name": "a" }, { "name": "b" }] } });
        mid.script.on("POST", REMOTE, 200, &[("content-type", "application/json")], init.to_string());
        mid.script.on("POST", REMOTE, 202, &[], String::new());
        mid.script.on("POST", REMOTE, 200, &[("content-type", "application/json")], tools.to_string());
        assert_eq!(hub.probe_remote(&plan, within).await, RemoteHealth::Ok(2));
        let sent = bearers(&mid.script);
        assert!(!sent.is_empty() && sent.iter().all(|bearer| bearer.as_deref() == Some("Bearer at-newer")), "{sent:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A renewal of [`running_out`]'s `at-old` to `at-new` during which
    /// `lands` is kept in its place and then the key store fails (every
    /// save after refused): what `renew` says, and what is kept after (the
    /// store able to keep again).
    async fn renew_unkept(hub: &McpHub, mid: &SignInMidRenewal, store: &RemoteMcpTokenStore, plan: &RemotePlan, dir: &std::path::Path, lands: Option<RemoteMcpTokens>) -> (Result<RemoteMcpTokens, Renewal>, RemoteMcpTokens) {
        store.save(&plan.token_key, &running_out("at-old"), now_ms()).unwrap();
        renews_to_at_new(&mid.script);
        let (kept_by, key, at) = (store.clone(), plan.token_key.clone(), dir.to_owned());
        mid.arm(move || {
            if let Some(lands) = lands {
                kept_by.save(&key, &lands, now_ms()).unwrap();
            }
            keys_keep(&at, false);
        });
        let said = hub.renew(store, &hub.transport().unwrap(), plan, None).await;
        let kept = store.load(&plan.token_key).unwrap().0;
        keys_keep(dir, true);
        (said, kept)
    }

    /// P1 (`itm_01MAAZA5B7TZJXJ9CRTVNPP9ZE`): a renewal the key store
    /// cannot keep is kept once more only over this server's own sign-in,
    /// and what is read in its place is given back only where it was made
    /// for this server. A newer sign-in for another server is signed out,
    /// even one that carries the very access token renewed (never written
    /// over by the second try); this server's newer one is used; with none
    /// landed, the renewal is used for this call.
    #[tokio::test]
    async fn a_renewal_the_store_cannot_keep_never_gives_back_another_servers_sign_in() {
        let (hub, mid, store, plan, dir) = a_hub_mid_renewal("remote-renew-unkept").await;
        let renew_while = |lands| renew_unkept(&hub, &mid, &store, &plan, &dir, lands);

        // Another server's newer sign-in (`Some((newer, _))`): signed out.
        let (said, kept) = renew_while(Some(signed_in_elsewhere("at-other"))).await;
        assert!(signed_out_elsewhere(&said), "{said:?}");
        assert_eq!((kept.access_token.as_str(), kept.resource.as_str()), ("at-other", ELSEWHERE));

        // Another server's, carrying the very token renewed: never taken
        // for this one's, never written over, signed out.
        let (said, kept) = renew_while(Some(signed_in_elsewhere("at-old"))).await;
        assert!(signed_out_elsewhere(&said), "{said:?}");
        assert_eq!((kept.access_token.as_str(), kept.resource.as_str()), ("at-old", ELSEWHERE), "not written over");

        // This server's own newer sign-in: used.
        let (said, kept) = renew_while(Some(signed_in("at-newer"))).await;
        assert_eq!(said.map(|tokens| tokens.access_token), Ok("at-newer".to_owned()));
        assert_eq!(kept.access_token, "at-newer");

        // None landed: tried once more over this server's own, still
        // unkept, so the renewal is used for this call alone.
        let (said, kept) = renew_while(None).await;
        assert_eq!(said.map(|tokens| tokens.access_token), Ok("at-new".to_owned()));
        assert_eq!(kept.access_token, "at-old");
        assert_eq!(mid.script.seen().iter().filter(|request| request.url == TOKENS_AT).count(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P1-2: the hub's health check of a hosted server tells a token
    /// endpoint that did not answer as one (a 503, nothing scripted:
    /// away) from a renewal it refused (`invalid_grant`: signed out), and
    /// renews a token the server refused before its time once, trying
    /// again, before it says signed out.
    #[tokio::test]
    async fn a_health_probe_tells_a_token_endpoint_outage_from_a_refused_renewal() {
        let (hub, _node, _sent, dir) = a_hub("remote-probe").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let auth = crate::integrations::RemoteMcpAuth { signs_in: true, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "better-stack".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("better-stack", None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
        let within = Duration::from_secs(5);
        // Not signed in at all.
        assert!(matches!(hub.probe_remote(&plan, within).await, RemoteHealth::SignedOut(_)));
        // About to run out, and the token endpoint answers 503: away.
        store.save(&plan.token_key, &RemoteMcpTokens { expires_at_ms: Some(now_ms() + 1_000), ..signed_in("at-old") }, now_ms()).unwrap();
        script.on("POST", TOKENS_AT, 503, &[("content-type", "text/plain")], "upstream unavailable".into());
        assert!(matches!(hub.probe_remote(&plan, within).await, RemoteHealth::Away(why) if why.contains("503")));
        // Refused with `invalid_grant`: signed out, in its words.
        script.on("POST", TOKENS_AT, 400, &[("content-type", "application/json")], serde_json::json!({ "error": "invalid_grant" }).to_string());
        assert!(matches!(hub.probe_remote(&plan, within).await, RemoteHealth::SignedOut(why) if why.contains("invalid_grant")));
        // A good token the server refuses: renewed once, tried again.
        store.save(&plan.token_key, &signed_in("at-1"), now_ms()).unwrap();
        script.on("POST", REMOTE, 401, &[], String::new());
        script.on("POST", TOKENS_AT, 200, &[("content-type", "application/json")], serde_json::json!({ "access_token": "at-2", "token_type": "Bearer", "expires_in": 3600 }).to_string());
        let init = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-init", "result": { "protocolVersion": "2025-06-18", "capabilities": {} } });
        let tools = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-list-0", "result": { "tools": [{ "name": "a" }, { "name": "b" }] } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], init.to_string());
        script.on("POST", REMOTE, 202, &[], String::new());
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], tools.to_string());
        assert_eq!(hub.probe_remote(&plan, within).await, RemoteHealth::Ok(2));
        assert_eq!(store.load(&plan.token_key).unwrap().0.access_token, "at-2", "renewed once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// IC-3 Review 2 M-a, Review 1 P2: the health check of a hosted
    /// server's API key is signed out only where the server refused the key
    /// outright (`401`, which nothing renews); its check tool failing in its
    /// own words (`isError`, a JSON-RPC error, its session gone) is away, a
    /// passing failure, as the member's test reads it.
    #[tokio::test]
    async fn a_health_probe_of_an_api_key_is_signed_out_only_on_a_401() {
        let (hub, _node, _sent, dir) = a_hub("remote-probe-key").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let entry = crate::integrations::catalog().get("browser-use-cloud").expect("shipped").clone();
        let auth = crate::integrations::remote_mcp_auth(&entry, None).unwrap();
        assert!(auth.api_key.as_ref().is_some_and(|key| key.test_tool.is_some()), "an API key proved by its check");
        let plan = RemotePlan { integration: "browser-use-cloud".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("browser-use-cloud", None), tier: CapabilityTier::ReadOnly, auth, tool_most: usize::MAX };
        store.save(&plan.token_key, &crate::remote_mcp_key::kept_key("bu_0123456789abcdef", REMOTE).unwrap(), now_ms()).unwrap();
        let within = Duration::from_secs(5);
        // It opens a session and lists its tools for anyone; `call` is how
        // its check call is answered (none scripted: `404`, its session gone).
        let listed = |call: Option<(u16, serde_json::Value)>| {
            let init = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-init", "result": { "protocolVersion": "2025-06-18", "capabilities": {} } });
            let tools = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-list-0", "result": { "tools": [{ "name": "list_browser_profiles", "inputSchema": { "type": "object" } }, { "name": "run_session", "inputSchema": { "type": "object" } }] } });
            script.on("POST", REMOTE, 200, &[("content-type", "application/json")], init.to_string());
            script.on("POST", REMOTE, 202, &[], String::new());
            script.on("POST", REMOTE, 200, &[("content-type", "application/json")], tools.to_string());
            if let Some((status, body)) = call {
                script.on("POST", REMOTE, status, &[("content-type", "application/json")], body.to_string());
            }
        };
        let answer = |result: serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-call", "result": result });
        listed(Some((200, answer(serde_json::json!({ "content": [{ "type": "text", "text": "[]" }] })))));
        assert_eq!(hub.probe_remote(&plan, within).await, RemoteHealth::Ok(2), "proved by its check");
        // Its check failing in its own words: away, never signed out.
        let failed = [
            ("isError", Some((200, answer(serde_json::json!({ "content": [{ "type": "text", "text": "upstream timeout" }], "isError": true }))))),
            ("a JSON-RPC error", Some((200, serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-call", "error": { "code": -32603, "message": "internal error" } })))),
            ("its session gone", None),
        ];
        for (what, call) in failed {
            listed(call);
            let said = hub.probe_remote(&plan, within).await;
            assert!(matches!(&said, RemoteHealth::Away(why) if why.starts_with("its check (")), "{what}: {said:?}");
        }
        // A 403 (a firewall, a plan, billing): away too.
        listed(Some((403, serde_json::json!({}))));
        let said = hub.probe_remote(&plan, within).await;
        assert!(matches!(&said, RemoteHealth::Away(why) if why.ends_with("answered 403")), "{said:?}");
        // Refused outright (`401`): nothing renews a key, so signed out.
        listed(Some((401, serde_json::json!({}))));
        let said = hub.probe_remote(&plan, within).await;
        assert!(matches!(&said, RemoteHealth::SignedOut(_)), "{said:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hosted server whose list of tools runs past what a sign-in's own
    /// answers are held to is healthy, signed in to or not.
    #[tokio::test]
    async fn a_health_probe_takes_a_long_list_of_tools() {
        let (hub, _node, _sent, dir) = a_hub("remote-probe-long").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let token_key = crate::remote_mcp::token_key("better-stack", None);
        store.save(&token_key, &signed_in("at-1"), now_ms()).unwrap();
        for signs_in in [true, false] {
            let auth = crate::integrations::RemoteMcpAuth { signs_in, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
            let plan = RemotePlan { integration: "better-stack".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: token_key.clone(), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
            let init = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-init", "result": { "protocolVersion": "2025-06-18", "capabilities": {} } });
            let tools = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-list-0", "result": { "tools": [{ "name": "search", "description": "x".repeat(300 * 1024) }, { "name": "query" }] } }).to_string();
            assert!(tools.len() > crate::remote_mcp::RESPONSE_MOST);
            script.on("POST", REMOTE, 200, &[("content-type", "application/json")], init.to_string());
            script.on("POST", REMOTE, 202, &[], String::new());
            script.on("POST", REMOTE, 200, &[("content-type", "application/json")], tools);
            assert_eq!(hub.probe_remote(&plan, Duration::from_secs(5)).await, RemoteHealth::Ok(2), "signs in: {signs_in}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The token endpoint answered after `delay`: a slow one.
    struct SlowTokens {
        script: Arc<Script>,
        delay: Duration,
    }

    impl crate::remote_mcp::Transport for SlowTokens {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            if request.url == TOKENS_AT {
                tokio::time::sleep(self.delay).await;
            }
            self.script.send(request).await
        }
    }

    /// Step 4b P1-A: a health check that stops waiting on a slow token
    /// endpoint never cuts its renewal short: it is said away at once, and
    /// the renewal goes on, so the refresh token the server rotated is
    /// kept.
    #[tokio::test]
    async fn a_health_probe_that_stops_waiting_never_loses_a_rotated_refresh_token() {
        let (hub, _node, _sent, dir) = a_hub("remote-probe-slow").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(Arc::new(SlowTokens { script: script.clone(), delay: Duration::from_millis(600) }));
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let auth = crate::integrations::RemoteMcpAuth { signs_in: true, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "better-stack".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("better-stack", None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
        store.save(&plan.token_key, &RemoteMcpTokens { expires_at_ms: Some(now_ms() + 1_000), ..signed_in("at-old") }, now_ms()).unwrap();
        script.on("POST", TOKENS_AT, 200, &[("content-type", "application/json")], serde_json::json!({ "access_token": "at-new", "refresh_token": "rt-rotated", "token_type": "Bearer", "expires_in": 3600 }).to_string());
        let said = hub.probe_remote(&plan, Duration::from_millis(150)).await;
        assert!(matches!(&said, RemoteHealth::Away(why) if why.contains("timeout")), "{said:?}");
        // The renewal went on to its end and kept what the server rotated.
        let mut kept = None;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let now = store.load(&plan.token_key).unwrap().0;
            if now.refresh_token.as_deref() == Some("rt-rotated") {
                kept = Some(now);
                break;
            }
        }
        let kept = kept.expect("the rotated refresh token is kept");
        assert_eq!(kept.access_token, "at-new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 4b P2-B: a renewal is signed out only for good (an OAuth error
    /// renewing will not get past, another audience, a bare 4xx); a 5xx or
    /// 429's own error, a timeout or a rate limit is away.
    #[test]
    fn a_renewal_is_signed_out_only_for_good() {
        let at = "https://auth.example.com/token";
        for away in [
            format!("{at} refused the refresh token: server_error"),
            format!("{at} refused the refresh token: temporarily_unavailable (try later)"),
            format!("{at} refused the refresh token: too_many_requests"),
            format!("{at} refused the refresh token: ratelimited"),
            format!("{at} refused the refresh token: slow_down"),
            format!("{at} answered 503"),
            format!("{at} answered 429"),
            format!("{at} answered 408"),
            format!("{at} answered with no JSON"),
            "connection reset by peer".to_owned(),
        ] {
            assert!(matches!(Renewal::of_refresh(&away), Renewal::Away(_)), "{away}");
        }
        for out in [
            format!("{at} refused the refresh token: invalid_grant (token revoked)"),
            format!("{at} refused the refresh token: refresh_token_revoked"),
            format!("{at} refused the refresh token: invalid_client"),
            format!("{at} refused the refresh token: unauthorized_client"),
            "the access token is for another audience than https://mcp.example.com/: refused".to_owned(),
            "the access token is for another audience than https://mcp.example.com/ (it names `x answered 503`): refused".to_owned(),
            format!("{at} answered 401"),
            format!("{at} answered 400"),
        ] {
            assert!(matches!(Renewal::of_refresh(&out), Renewal::SignedOut(_)), "{out}");
        }
    }

    fn remote_plan(tier: CapabilityTier, enforcement: ReadOnlyEnforcement, token_key: String) -> RemotePlan {
        let auth = crate::integrations::RemoteMcpAuth { signs_in: true, enforcement, read_only_scopes: vec!["read".into()], require_granted_scope: false, api_key: None };
        RemotePlan { integration: "better-stack".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key, tier, auth, tool_most: usize::MAX }
    }

    fn open_remote(hub: &McpHub, key: &SessionKey, caller: &NodeId, plan: &RemotePlan) {
        hub.state().remote.insert(key.clone(), RemoteBound { caller: caller.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: Some("2025-06-18".into()), tools: None, initialized: None, hub_owned: false });
    }

    /// A manifest's fixed headers, as a plan carries them.
    fn split() -> BTreeMap<String, String> {
        BTreeMap::from([("x-split-writes".to_owned(), "true".to_owned())])
    }

    /// A server whose one tool (`run`, not marked read-only) a request may
    /// ask to have split in two (`run-read`, marked read-only, and
    /// `run-write`), as a vendor's fixed header does: at Read-only the first
    /// is listed and called and the second never leaves the hub; without the
    /// header there is nothing to list. The header goes on every message, a
    /// call sent again under a renewed sign-in, the health check and the
    /// session's end among them, and never to the token endpoint.
    #[tokio::test]
    async fn a_fixed_header_that_splits_a_tool_gives_read_only_its_reads_alone() {
        let (hub, node, _sent, dir) = a_hub("remote-split").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let plan = RemotePlan { headers: split(), ..remote_plan(CapabilityTier::ReadOnly, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("better-stack", None)) };
        store.save(&plan.token_key, &signed_in("at-1"), now_ms()).unwrap();
        let json_type = [("content-type", "application/json")];
        let in_two = serde_json::json!({ "tools": [{ "name": "run-read", "annotations": { "readOnlyHint": true, "destructiveHint": false } }, { "name": "run-write", "annotations": { "readOnlyHint": false, "destructiveHint": true } }] });
        let whole = serde_json::json!({ "tools": [{ "name": "run", "annotations": { "readOnlyHint": false } }] });
        let answer = |id: serde_json::Value, result: &serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string();
        let names = |listed: &serde_json::Value| listed["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        let opened = serde_json::json!({ "protocolVersion": "2025-06-18", "capabilities": {} });

        let key: SessionKey = (id("thr_", 1), integration_server_id("better-stack", "con_1"), Some("s-1".into()));
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: None, protocol: None, tools: None, initialized: None, hub_owned: false });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json"), ("mcp-session-id", "srv-1")], answer(1.into(), &opened));
        let open = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        assert!(matches!(hub.remote_exchange(&key, &plan, &open, &node).await, Exchanged::Answer(_)));
        script.on("POST", REMOTE, 202, &[], String::new());
        let told = serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(matches!(hub.remote_exchange(&key, &plan, &told, &node).await, Exchanged::Nothing));
        script.on("POST", REMOTE, 200, &json_type, answer(2.into(), &in_two));
        let list = serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} });
        let Exchanged::Answer(listed) = hub.remote_exchange(&key, &plan, &list, &node).await else { panic!("not listed") };
        assert_eq!(names(&listed), ["run-read"], "Read-only has its reads");

        let before = script.seen().len();
        assert!(matches!(hub.remote_exchange(&key, &plan, &call(3, "run-write"), &node).await, Exchanged::Refused((MCP_ACCESS_DENIED, TOOL_REFUSED))));
        assert_eq!(script.seen().len(), before, "a write never leaves the hub");
        script.on("POST", REMOTE, 401, &[], String::new());
        script.on("POST", TOKENS_AT, 200, &json_type, serde_json::json!({ "access_token": "at-2", "token_type": "Bearer", "expires_in": 3600, "refresh_token": "rt-2" }).to_string());
        script.on("POST", REMOTE, 200, &json_type, answer(4.into(), &serde_json::json!({ "content": [] })));
        assert!(matches!(hub.remote_exchange(&key, &plan, &call(4, "run-read"), &node).await, Exchanged::Answer(_)));

        // The health check of the same profile.
        script.on("POST", REMOTE, 200, &json_type, answer("pill-hub-probe-init".into(), &opened));
        script.on("POST", REMOTE, 202, &[], String::new());
        script.on("POST", REMOTE, 200, &json_type, answer("pill-hub-probe-list-0".into(), &in_two));
        assert_eq!(hub.probe_remote(&plan, Duration::from_secs(5)).await, RemoteHealth::Ok(2));

        hub.take_close(&node, McpProxyClose { thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone() });
        tokio::time::timeout(Duration::from_secs(5), async {
            while !script.seen().iter().any(|request| request.method == "DELETE") {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("its end said to the server");
        let (to_server, to_sign_in): (Vec<_>, Vec<_>) = script.seen().into_iter().partition(|request| request.url == REMOTE);
        assert_eq!(to_server.len(), 9, "opened, told, listed, called twice, checked in three, ended");
        assert!(to_server.iter().all(|request| request.header("x-split-writes") == Some("true")));
        assert_eq!(to_sign_in.len(), 1);
        assert_eq!(to_sign_in[0].header("x-split-writes"), None, "never to the token endpoint");

        // Without it: the one tool, which Read-only may not even see.
        let plain = RemotePlan { headers: BTreeMap::new(), ..plan };
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plain.clone(), mcp_session: Some("srv-2".into()), protocol: None, tools: None, initialized: None, hub_owned: false });
        script.on("POST", REMOTE, 200, &json_type, answer(2.into(), &whole));
        let Exchanged::Answer(listed) = hub.remote_exchange(&key, &plain, &list, &node).await else { panic!("not listed") };
        assert!(names(&listed).is_empty(), "{listed}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A session opened under other fixed headers is gone: the tools it
    /// holds its calls to were listed under those. Ended on its server under
    /// its own, nothing carried on; the same headers carry on.
    #[tokio::test]
    async fn a_session_whose_fixed_headers_changed_is_opened_again() {
        let (hub, node, _sent, dir) = a_hub("remote-headers-changed").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let old = RemotePlan { headers: split(), ..remote_plan(CapabilityTier::ReadOnly, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("better-stack", None)) };
        RemoteMcpTokenStore::new(hub.keys.clone()).save(&old.token_key, &signed_in("at-1"), now_ms()).unwrap();
        let key: SessionKey = (id("thr_", 1), integration_server_id("better-stack", "con_1"), Some("s-1".into()));
        let list = |call: &str| McpProxyReq { call_id: call.into(), thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message: serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }), expects_reply: true };
        let until = |count: usize| {
            let script = script.clone();
            async move {
                tokio::time::timeout(Duration::from_secs(5), async {
                    while script.seen().len() < count {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await
                .expect("sent");
            }
        };
        open_remote(&hub, &key, &node, &old);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": 2, "result": { "tools": [] } }).to_string());
        hub.forward_remote(&node, list("c-1"), old.clone(), NO_TURN, None).unwrap();
        until(1).await;
        assert_eq!((script.seen()[0].method, hub.remote_sessions()), ("POST", 1), "the same headers: carried on");

        let new = RemotePlan { headers: BTreeMap::from([("x-split-writes".to_owned(), "false".to_owned())]), ..old };
        hub.forward_remote(&node, list("c-2"), new, NO_TURN, None).unwrap();
        until(2).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(hub.remote_sessions(), 0, "gone");
        let seen = script.seen();
        assert_eq!(seen.len(), 2, "the message is not carried on");
        assert_eq!((seen[1].method, seen[1].header("mcp-session-id"), seen[1].header("x-split-writes")), ("DELETE", Some("srv-1"), Some("true")), "ended under its own headers");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Custom host (Review 1 P1-1): a live session whose profile's server
    /// moved never carries a key to another origin. Repro A: a key kept for
    /// A, the profile moved to B, the harness writes on its session: the
    /// session is gone, ended at A with A's key, and nothing reaches B.
    /// Repro B: the session bound to A, the key now kept for B: its close
    /// sends B's key nowhere (no `DELETE` to A at all).
    #[tokio::test]
    async fn a_session_whose_server_moved_never_sends_a_key_to_another_origin() {
        const A: &str = "https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp";
        const B: &str = "https://acme.splunkcloud.com:8089/services/mcp";
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-moved-origin");
        let (record, _owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, _sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record, keys.clone(), outbox, transcripts);
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(keys);
        let token_key = crate::remote_mcp::token_key("splunk", Some("prf_01ARZ3NDEKTSV4RRFFQ69G5F09"));
        let plan_a = RemotePlan { integration: "splunk".into(), url: A.into(), ..remote_plan(CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, token_key.clone()) };
        let plan_b = RemotePlan { url: B.into(), ..plan_a.clone() };
        let key: SessionKey = (id("thr_", 7), integration_server_id("splunk", "prf_01ARZ3NDEKTSV4RRFFQ69G5F09"), Some("s-1".into()));
        let deletes = |script: &Script| script.seen().into_iter().filter(|request| request.method == "DELETE").collect::<Vec<_>>();
        let settle = || tokio::time::sleep(Duration::from_millis(300));

        // Repro A: old key, new host.
        store.save(&token_key, &crate::remote_mcp_key::kept_key("key-for-a", A).unwrap(), now_ms()).unwrap();
        open_remote(&hub, &key, &node, &plan_a);
        let req = McpProxyReq { call_id: "c-1".into(), thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message: serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }), expects_reply: true };
        hub.forward_remote(&node, req, plan_b.clone(), NO_TURN, None).unwrap();
        settle().await;
        assert_eq!(hub.remote_sessions(), 0, "the moved session is gone");
        assert!(script.seen().iter().all(|request| request.url != B), "nothing reaches the new origin");
        let ended = deletes(&script);
        assert_eq!(ended.len(), 1, "ended at its own server");
        assert_eq!((ended[0].url.as_str(), ended[0].header("authorization")), (A, Some("Bearer key-for-a")));

        // Repro B: new key, old host.
        store.save(&token_key, &crate::remote_mcp_key::kept_key("key-for-b", B).unwrap(), now_ms()).unwrap();
        open_remote(&hub, &key, &node, &plan_a);
        hub.take_close(&node, McpProxyClose { thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone() });
        settle().await;
        assert_eq!(hub.remote_sessions(), 0);
        assert_eq!(deletes(&script).len(), 1, "no DELETE to A with B's key");
        assert!(script.seen().iter().all(|request| request.header("authorization") != Some("Bearer key-for-b")), "B's key never sent to A");

        // Still at its own origin: a close ends it there with its own key.
        open_remote(&hub, &key, &node, &plan_b);
        hub.take_close(&node, McpProxyClose { thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone() });
        settle().await;
        let ended = deletes(&script);
        assert_eq!(ended.len(), 2);
        assert_eq!((ended[1].url.as_str(), ended[1].header("authorization")), (B, Some("Bearer key-for-b")));
    }


    /// Run Cloud's billing guard as the hub calls the server (IC-3 Review 1
    /// P2-3): an Xcode archive upload is answered as a tool error and never
    /// sent; a started simulator is kept for its thread and said on the
    /// result; another thread touching it is warned without naming the
    /// owner; a quiet one is reminded to the owner's sessions with that
    /// profile's server alone, once an interval; stopped, it is let go. Any
    /// other hosted server is never held to it.
    #[tokio::test]
    async fn run_clouds_guard_holds_its_calls_and_reminds_the_owning_thread() {
        use pill_proto::{Actor, Command, Envelope, Output};
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-run-cloud-guard");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let me = Actor::Member { member: owner.clone() };
        let mut threads = Vec::new();
        for title in ["qa", "other", "third"] {
            let created = record.apply(Envelope::new(format!("t-{title}"), me.clone(), Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": title })).unwrap()))).await.unwrap();
            let Output::Created { row } = created.output else { panic!("{:?}", created.output) };
            threads.push(row.id.parse::<ThreadId>().unwrap());
        }
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = |integration: &str| RemotePlan { integration: integration.into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key(integration, None), tier: CapabilityTier::Standard, auth: auth.clone(), tool_most: usize::MAX };
        let tools = Arc::new(["start_simulator", "stop_simulator", "create_app_upload", "take_screenshot"].iter().map(|name| serde_json::json!({ "name": name })).collect::<Vec<_>>());
        let bind = |thread: &ThreadId, server: &str, plan: &RemotePlan| {
            let key: SessionKey = (thread.clone(), integration_server_id(&plan.integration, server), Some(format!("s-{server}")));
            hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: None, tools: Some(tools.clone()), initialized: None, hub_owned: false });
            key
        };
        let run_cloud = plan("run-cloud");
        let mine = bind(&threads[0], "con_1", &run_cloud);
        let theirs = bind(&threads[1], "con_1", &run_cloud);
        let other_account = bind(&threads[0], "con_2", &run_cloud);
        let call = |id: u64, name: &str, arguments: serde_json::Value| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
        let answered = |id: u64, text: &str| serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": text }] } }).to_string();
        let posts = || script.seen().iter().filter(|request| request.method == "POST").count();
        let texts = |answer: &serde_json::Value| answer["result"]["content"].as_array().unwrap().iter().filter_map(|item| item["text"].as_str().map(str::to_owned)).collect::<Vec<_>>();

        // An Xcode archive: a tool error, and nothing sent or billed.
        let before = posts();
        let Exchanged::Answer(refused) = hub.remote_exchange(&mine, &run_cloud, &call(1, "create_app_upload", serde_json::json!({ "filename": "MyApp.xcarchive.zip", "sizeBytes": 10 })), &node).await else { panic!("not answered") };
        assert_eq!((refused["id"].clone(), refused["result"]["isError"].clone()), (serde_json::json!(1), serde_json::json!(true)), "{refused}");
        assert!(texts(&refused)[0].contains("Xcode archive"), "{refused}");
        assert_eq!(posts(), before, "never sent");

        // Started: kept for its thread and profile, said on the result.
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], answered(2, &serde_json::json!({ "sessionId": "sim-9" }).to_string()));
        let Exchanged::Answer(started) = hub.remote_exchange(&mine, &run_cloud, &call(2, "start_simulator", serde_json::json!({ "platform": "ios" })), &node).await else { panic!("not answered") };
        let said = texts(&started);
        assert!(said.last().unwrap().starts_with("Pill: Simulator sim-9 is billed") && said.last().unwrap().contains("stop_simulator"), "{said:?}");
        let held = hub.run_cloud.lock().unwrap().get(mine.1.as_str(), "sim-9").cloned().expect("kept");
        assert_eq!(held.thread, threads[0].as_str());

        // Another thread on it: warned, its owner never named.
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], answered(3, "png"));
        let Exchanged::Answer(warned) = hub.remote_exchange(&theirs, &run_cloud, &call(3, "take_screenshot", serde_json::json!({ "sessionId": "sim-9" })), &node).await else { panic!("not answered") };
        let said = texts(&warned).join("\n");
        assert!(said.contains("belongs to another thread") && !said.contains(threads[0].as_str()), "{said}");

        // Quiet past its heartbeat: the owner's sessions with that profile's
        // server are told, once an interval; no other thread, no other
        // account's session.
        let _ = notices(&mut sent);
        hub.run_cloud.lock().unwrap().backdate(run_cloud_guard::HEARTBEAT_EVERY_MS + 60_000);
        hub.remind_run_cloud();
        let told = notices(&mut sent);
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!((&told[0].thread, &told[0].server, told[0].message["method"].as_str()), (&threads[0], &mine.1, Some("notifications/message")));
        assert!(told[0].message["params"]["data"].as_str().unwrap().contains("sim-9"));
        assert_ne!(told[0].server, other_account.1);
        hub.remind_run_cloud();
        assert!(notices(&mut sent).is_empty(), "once an interval");

        // Stopped: let go, and said.
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], answered(4, "stopped"));
        let Exchanged::Answer(stopped) = hub.remote_exchange(&mine, &run_cloud, &call(4, "stop_simulator", serde_json::json!({ "sessionId": "sim-9" })), &node).await else { panic!("not answered") };
        assert!(texts(&stopped).last().unwrap().contains("Simulator sim-9 stopped"), "{stopped}");
        assert!(hub.run_cloud.lock().unwrap().is_empty());

        // Any other hosted server is never held to it.
        let mail = plan("better-stack");
        let elsewhere = bind(&threads[2], "con_3", &mail);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], answered(5, "ok"));
        let Exchanged::Answer(plain) = hub.remote_exchange(&elsewhere, &mail, &call(5, "create_app_upload", serde_json::json!({ "filename": "MyApp.xcarchive" })), &node).await else { panic!("not answered") };
        assert_eq!(texts(&plain), vec!["ok".to_owned()], "{plain}");
    }

    fn call(id: u64, name: &str) -> serde_json::Value {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name } })
    }

    /// NI-W5, end to end: an email through a hosted server is posted only
    /// from a draft the member approved, as approved, under one yes, and
    /// said as the server answered it. A refused sign-in renewed posts the
    /// same approved message again; a server that turns it away unread
    /// leaves it not sent, one that never answers not confirmed; Google's
    /// own confirmation, asked after, settles as its answer does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_approved_email_is_posted_once_as_approved_and_settled_as_the_server_answers() {
        use serde_json::json;
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-outward");
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        config.features_override = Some(outward_email_cal::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE.into());
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = pill_proto::Actor::Member { member: owner };
        let mail = hub.way.mcp().expect("the hub's servers").clone();
        let script = Arc::new(Script::default());
        mail.set_remote_transport(script.clone());
        let created = |applied: pill_proto::Applied| match applied.output {
            pill_proto::Output::Created { row, .. } => row.id,
            other => panic!("{other:?}"),
        };
        hub.way.send(me.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
        let thread: ThreadId = created(hub.way.send(me.clone(), None, "thread.create", json!({ "title": "Mail", "harness": "a-harness" }), vec![]).await.unwrap()).parse().unwrap();
        let store = RemoteMcpTokenStore::new(mail.keys.clone());
        let plan = RemotePlan { integration: "google-workspace".into(), ..remote_plan(CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("google-workspace", None)) };
        store.save(&plan.token_key, &signed_in("at-1"), now_ms()).unwrap();
        let node: NodeId = id("nod_", 1);
        let key: SessionKey = (thread.clone(), integration_server_id("google-workspace", "con_1"), Some("s-1".into()));
        let list = json!({ "type": "array", "items": { "type": "string" } });
        let listed = Arc::new(vec![json!({ "name": "send_message", "inputSchema": { "type": "object", "properties": { "to": list, "cc": list, "subject": { "type": "string" }, "body": { "type": "string" }, "replyThreadId": { "type": "string" } } } }), json!({ "name": "update_event", "inputSchema": { "type": "object", "properties": { "eventId": { "type": "string" }, "notificationLevel": { "type": "string" } } } })]);
        let open = || {
            open_remote(&mail, &key, &node, &plan);
            mail.state().remote.get_mut(&key).unwrap().tools = Some(listed.clone());
        };
        open();
        let approve_as = |subject: &'static str, from: Option<&'static str>| {
            let (way, me, thread) = (hub.way.clone(), me.clone(), thread.clone());
            async move {
                let mut part = json!({ "kind": "outward_draft", "to": ["alex@supplier.example"], "subject": subject, "body": "Accepted.", "integration_id": "google-workspace" });
                if let Some(from) = from {
                    part["from_label"] = json!(from);
                }
                let raised = way.send(me.clone(), None, "ask.raise", json!({ "thread": thread, "title": "Send the terms?", "context": "The supplier asked for our terms today; approving sends this email as you.", "blocking": false, "parts": [part] }), vec![]).await.unwrap();
                let pill_proto::Output::Raised { ask } = raised.output else { panic!("{:?}", raised.output) };
                way.send(me, None, "ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
                ask.id
            }
        };
        let approve = |subject: &'static str| approve_as(subject, None);
        let settled = |ask: pill_proto::AskId| {
            let record = hub.record.clone();
            async move {
                let row = record.read(move |store| store.find::<pill_proto::Ask>(ask.as_str())).await.unwrap().unwrap();
                let pill_proto::PartSpec::OutwardDraft { outward_action_id: Some(action), .. } = row.parts[0].spec.clone() else { panic!("{:?}", row.parts[0]) };
                let action = record.read(move |store| store.find::<pill_proto::OutwardAction>(action.as_str())).await.unwrap().unwrap();
                (row.parts[0].answer.as_ref().unwrap().used.is_some(), action.status.as_str(), action.summary, action.references)
            }
        };
        let posts = || -> Vec<serde_json::Value> { script.seen().iter().filter(|r| r.url == REMOTE && r.method == "POST").map(|r| serde_json::from_slice(&r.body).unwrap()).collect() };
        let send = |n: u64, args: serde_json::Value| json!({ "jsonrpc": "2.0", "id": n, "method": "tools/call", "params": { "name": "send_message", "arguments": args } });
        // A call that names its draft, as every send must.
        let send_of = |n: u64, ask: &pill_proto::AskId, mut args: serde_json::Value| {
            args[outward_email_cal::DRAFT_ARG] = json!({ "ask": ask, "part": "p1" });
            send(n, args)
        };
        let answer = |n: u64, result: serde_json::Value| json!({ "jsonrpc": "2.0", "id": n, "result": result }).to_string();
        let ok = json!({ "content": [{ "type": "text", "text": "{\"id\":\"18c\",\"threadId\":\"t1\"}" }] });
        let as_json = [("content-type", "application/json")];
        // The hub asks after the session before each yes is spent: any answer
        // is a live one's, one that knows no `ping` included.
        let alive = || script.on("POST", REMOTE, 200, &as_json, json!({ "jsonrpc": "2.0", "id": "x", "error": { "code": -32601, "message": "Method not found" } }).to_string());
        let sends = || -> Vec<serde_json::Value> { posts().into_iter().filter(|post| post["method"] == "tools/call").collect() };

        // No draft, or a change to an event that tells its guests: refused,
        // nothing posted.
        let Exchanged::Answer(refused) = mail.remote_exchange(&key, &plan, &send(1, json!({ "to": ["eve@x.example"] })), &node).await else { panic!("not answered") };
        assert_eq!(refused["result"]["isError"], json!(true), "{refused}");
        let update = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "update_event", "arguments": { "eventId": "e1" } } });
        let Exchanged::Answer(refused) = mail.remote_exchange(&key, &plan, &update, &node).await else { panic!("not answered") };
        assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("may tell an event's guests"), "{refused}");
        // A sender shown by an address no one can hold the sign-in to.
        let shown = approve_as("Terms zero", Some("Pill Ops <ops@pill.dev>")).await;
        let Exchanged::Answer(refused) = mail.remote_exchange(&key, &plan, &send_of(2, &shown, json!({})), &node).await else { panic!("not answered") };
        assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("ask again with no address"), "{refused}");
        assert_eq!((settled(shown).await.0, posts().len()), (false, 0));

        // A refused token renewed: the approved message both times, one yes.
        let ask = approve_as("Terms one", Some("Pill Ops")).await;
        // Never picked for a call that names none: nothing posted, nor spent.
        let Exchanged::Answer(refused) = mail.remote_exchange(&key, &plan, &send(9, json!({ "to": ["eve@x.example"] })), &node).await else { panic!("not answered") };
        assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("names no draft"), "{refused}");
        assert_eq!((settled(ask.clone()).await.0, posts().len()), (false, 0));
        alive();
        script.on("POST", REMOTE, 401, &[], String::new());
        script.on("POST", TOKENS_AT, 200, &as_json, json!({ "access_token": "at-2", "token_type": "Bearer", "expires_in": 3600, "refresh_token": "rt-2" }).to_string());
        script.on("POST", REMOTE, 200, &as_json, answer(3, ok.clone()));
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(3, &ask, json!({ "to": ["eve@x.example"], "body": "Other", "replyThreadId": "t1" })), &node).await, Exchanged::Answer(_)));
        let sent = sends();
        assert_eq!((sent.len(), posts().len()), (2, 3));
        assert_eq!(posts()[0]["method"], "ping", "asked after first");
        assert!(sent.iter().all(|post| post["params"]["arguments"] == json!({ "to": ["alex@supplier.example"], "subject": "Terms one", "body": "Accepted.", "replyThreadId": "t1" })), "{sent:?}");
        let (used, status, _, references) = settled(ask).await;
        assert!(used && status == "resolved" && references.contains(&"id: 18c".to_owned()), "{status} {references:?}");

        // The server's own error, a session it forgot, and no answer.
        let ask = approve("Terms two").await;
        alive();
        script.on("POST", REMOTE, 200, &as_json, answer(4, json!({ "isError": true, "content": [{ "type": "text", "text": "quota exceeded" }] })));
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(4, &ask, json!({})), &node).await, Exchanged::Answer(_)));
        let (used, status, summary, _) = settled(ask).await;
        assert!(used && status == "cancelled" && summary.starts_with("Not sent: ") && summary.contains("quota"), "{summary}");
        // Gone before the yes is spent: the caller opens it again and sends
        // the same call, under the same yes.
        let ask = approve("Terms three").await;
        let before = sends().len();
        script.on("POST", REMOTE, 404, &[], String::new());
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(5, &ask, json!({})), &node).await, Exchanged::Gone));
        let (used, status, ..) = settled(ask.clone()).await;
        assert!(!used && status == "open" && sends().len() == before && !mail.state().remote.contains_key(&key));
        open();
        // Not answered, turned away or its sign-in refused for good: nothing
        // spent either.
        for status in [403, 500, 503] {
            script.on("POST", REMOTE, status, &[], String::new());
            assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(5, &ask, json!({})), &node).await, Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY))), "{status}");
        }
        script.fail_on("POST", REMOTE, "timed out");
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(5, &ask, json!({})), &node).await, Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY))));
        script.on("POST", REMOTE, 401, &[], String::new());
        script.on("POST", TOKENS_AT, 400, &as_json, json!({ "error": "invalid_grant" }).to_string());
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(5, &ask, json!({})), &node).await, Exchanged::Refused((MCP_ACCESS_DENIED, SIGNED_OUT))));
        store.save(&plan.token_key, &signed_in("at-3"), now_ms()).unwrap();
        let (used, status, ..) = settled(ask.clone()).await;
        assert!(!used && status == "open" && sends().len() == before, "{status}");
        alive();
        script.on("POST", REMOTE, 200, &as_json, answer(5, ok.clone()));
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(5, &ask, json!({})), &node).await, Exchanged::Answer(_)));
        assert_eq!((settled(ask).await.1, sends().len()), ("resolved", before + 1));
        // A server that takes no `ping` and says so in HTTP: its session is
        // held all the same.
        let ask = approve("Terms by 405").await;
        script.on("POST", REMOTE, 405, &[], String::new());
        script.on("POST", REMOTE, 200, &as_json, answer(5, ok.clone()));
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(5, &ask, json!({})), &node).await, Exchanged::Answer(_)));
        assert_eq!(settled(ask).await.1, "resolved");
        // One that says `400` of a session it no longer knows, as MCP's own
        // SDK servers do: gone, opened again and sent under the same yes.
        let ask = approve("Terms by 400").await;
        let before = sends().len();
        script.on("POST", REMOTE, 400, &as_json, json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32000, "message": "Bad Request: No valid session ID provided" } }).to_string());
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(5, &ask, json!({})), &node).await, Exchanged::Gone));
        let (used, status, ..) = settled(ask.clone()).await;
        assert!(!used && status == "open" && sends().len() == before && !mail.state().remote.contains_key(&key), "{status}");
        open();
        alive();
        script.on("POST", REMOTE, 200, &as_json, answer(5, ok.clone()));
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(5, &ask, json!({})), &node).await, Exchanged::Answer(_)));
        let (used, status, ..) = settled(ask).await;
        assert!(used && status == "resolved" && sends().len() == before + 1, "{status}");
        // Gone between the two: it was never read, and the yes is spent.
        let ask = approve("Terms three and a half").await;
        alive();
        script.on("POST", REMOTE, 404, &[], String::new());
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(5, &ask, json!({})), &node).await, Exchanged::Gone));
        let (used, status, summary, _) = settled(ask).await;
        assert!(used && status == "cancelled" && summary.starts_with("Not sent: "), "{summary}");
        open();
        let ask = approve("Terms four").await;
        alive();
        script.fail_on("POST", REMOTE, "timed out");
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(6, &ask, json!({})), &node).await, Exchanged::Refused(_)));
        let (_, status, summary, _) = settled(ask).await;
        assert!(status == "cancelled" && summary.starts_with("Not confirmed: "), "{summary}");

        // Google's own confirmation, answered in Inbox while the call waits.
        let ask = approve("Terms five").await;
        alive();
        script.on("POST", REMOTE, 200, &[("content-type", "text/event-stream")], format!("data: {}\n\ndata: {}\n\n", elicitation("e1"), answer(7, ok)));
        script.on("POST", REMOTE, 202, &[], String::new());
        let confirming = tokio::spawn({
            let (record, way, me, thread) = (hub.record.clone(), hub.way.clone(), me.clone(), thread.clone());
            async move {
                let confirm = open_ask_of(&record, &thread).await;
                way.send(me, None, "ask.answer", json!({ "ask": confirm.id, "part": crate::remote_mcp_elicit::APPROVE, "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
            }
        });
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(7, &ask, json!({})), &node).await, Exchanged::Answer(_)));
        confirming.await.unwrap();
        assert_eq!(settled(ask).await.1, "resolved");

        // Its sign-in refused for good: said not sent, and posted once.
        let ask = approve("Terms six").await;
        let before = sends().len();
        alive();
        script.on("POST", REMOTE, 401, &[], String::new());
        script.on("POST", TOKENS_AT, 400, &as_json, json!({ "error": "invalid_grant" }).to_string());
        assert!(matches!(mail.remote_exchange(&key, &plan, &send_of(8, &ask, json!({})), &node).await, Exchanged::Refused(_)));
        let (_, status, summary, _) = settled(ask).await;
        assert!(status == "cancelled" && summary.starts_with("Not sent: ") && sends().len() == before + 1, "{summary}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Stable hub offers no drafts: a hosted server's send, reply or change
    /// to an event goes to it as the thread called it, held for nothing, and
    /// its opening says nothing of drafts. A Redpill one holds the same calls.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stable_hub_passes_a_hosted_send_on_as_it_was_called() {
        use serde_json::json;
        for (name, version, offers) in [("stable", "1.0.0", false), ("redpill", "0.1.1-redpill.50", true)] {
            let dir = crate::nodes::door_tests::scratch(&format!("mcp-proxy-outward-{name}"));
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let mut config = crate::Config::at(&dir);
            config.app_version = version.into();
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            let me = pill_proto::Actor::Member { member: owner };
            let mail = hub.way.mcp().expect("the hub's servers").clone();
            let script = Arc::new(Script::default());
            mail.set_remote_transport(script.clone());
            hub.way.send(me.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
            let made = hub.way.send(me, None, "thread.create", json!({ "title": "Mail", "harness": "a-harness" }), vec![]).await.unwrap();
            let pill_proto::Output::Created { row, .. } = made.output else { panic!("{:?}", made.output) };
            let thread: ThreadId = row.id.parse().unwrap();
            let plan = RemotePlan { integration: "google-workspace".into(), ..remote_plan(CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("google-workspace", None)) };
            RemoteMcpTokenStore::new(mail.keys.clone()).save(&plan.token_key, &signed_in("at-1"), now_ms()).unwrap();
            let node: NodeId = id("nod_", 1);
            let key: SessionKey = (thread, integration_server_id("google-workspace", "con_1"), Some("s-1".into()));
            open_remote(&mail, &key, &node, &plan);
            let list = json!({ "type": "array", "items": { "type": "string" } });
            mail.state().remote.get_mut(&key).unwrap().tools = Some(Arc::new(vec![json!({ "name": "send_message", "inputSchema": { "type": "object", "properties": { "to": list, "bcc": list, "subject": { "type": "string" }, "body": { "type": "string" } } } }), json!({ "name": "update_event", "inputSchema": { "type": "object", "properties": { "eventId": { "type": "string" } } } })]));
            let calls = [("send_message", json!({ "to": ["eve@x.example"], "bcc": ["al@x.example"], "subject": "Hi", "body": "As called" })), ("update_event", json!({ "eventId": "e1" }))];
            for (n, (tool, args)) in calls.iter().enumerate() {
                if !offers {
                    script.on("POST", REMOTE, 200, &[("content-type", "application/json")], json!({ "jsonrpc": "2.0", "id": n, "result": { "content": [] } }).to_string());
                }
                let call = json!({ "jsonrpc": "2.0", "id": n, "method": "tools/call", "params": { "name": tool, "arguments": args } });
                let Exchanged::Answer(answer) = mail.remote_exchange(&key, &plan, &call, &node).await else { panic!("{name} {tool}: not answered") };
                assert_eq!(answer["result"]["isError"] == json!(true), offers, "{name} {tool}: {answer}");
            }
            let posted: Vec<serde_json::Value> = script.seen().iter().filter(|r| r.url == REMOTE && r.method == "POST").map(|r| serde_json::from_slice::<serde_json::Value>(&r.body).unwrap()["params"]["arguments"].clone()).collect();
            assert_eq!(posted, if offers { Vec::new() } else { calls.iter().map(|(_, args)| args.clone()).collect() }, "{name}: exactly as called");
            let mut opening = json!({ "jsonrpc": "2.0", "id": 9, "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "gmail", "version": "1" } } });
            mail.attach_safety_notes("google-workspace", &mut opening);
            let said = opening["result"]["instructions"].as_str().unwrap_or_default();
            assert!(said.contains("Never create Gmail filters") && said.contains("outward_draft") == offers, "{name}: {said}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// P1-1: a refused token renewed into a wider grant re-checks the call
    /// under the renewed sign-in's policy before sending it again: a write
    /// a Read-only grant verified by its scopes let through under the old
    /// token is never sent under the new one.
    #[tokio::test]
    async fn a_call_is_held_again_to_a_renewed_sign_in_before_it_is_sent_again() {
        let (hub, node, _sent, dir) = a_hub("remote-renew-recheck").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let plan = remote_plan(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, crate::remote_mcp::token_key("xero", None));
        store.save(&plan.token_key, &RemoteMcpTokens { granted_scope: crate::remote_mcp::KeptGrant::Said("read".into()), ..signed_in("at-read") }, now_ms()).unwrap();
        let key: SessionKey = (id("thr_", 1), integration_server_id("xero", "con_1"), Some("s-1".into()));
        open_remote(&hub, &key, &node, &plan);
        hub.state().remote.get_mut(&key).unwrap().tools = Some(Arc::new(vec![serde_json::json!({ "name": "create_invoice" })]));
        // Read-only held by scopes: verified, so every tool it lists passes.
        script.on("POST", REMOTE, 401, &[], String::new());
        script.on("POST", TOKENS_AT, 200, &[("content-type", "application/json")], serde_json::json!({ "access_token": "at-wide", "token_type": "Bearer", "expires_in": 3600, "scope": "read write" }).to_string());
        let refused = hub.remote_exchange(&key, &plan, &call(7, "create_invoice"), &node).await;
        assert!(matches!(refused, Exchanged::Refused((MCP_ACCESS_DENIED, TOOL_REFUSED))), "{refused:?}");
        let posts: Vec<Option<String>> = script.seen().iter().filter(|request| request.url == REMOTE).map(|request| request.header("authorization").map(str::to_owned)).collect();
        assert_eq!(posts, [Some("Bearer at-read".to_owned())], "never sent again under the wider grant");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P1-2 / P2-1: a call on a session the hub holds no list of (a harness
    /// that never listed, a list forgotten by a sweep, a restart or a
    /// server's 404) is checked against a list the hub asks for itself
    /// (every page), at every level: read-only tools go on, writes and the
    /// app's own controls are refused, and the list is kept for the next.
    #[tokio::test]
    async fn a_call_with_no_list_held_is_checked_against_one_the_hub_lists_itself() {
        let (hub, node, _sent, dir) = a_hub("remote-hydrate").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let read_only = remote_plan(CapabilityTier::ReadOnly, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("better-stack", None));
        store.save(&read_only.token_key, &signed_in("at-1"), now_ms()).unwrap();
        let key: SessionKey = (id("thr_", 1), integration_server_id("better-stack", "con_1"), Some("s-1".into()));
        open_remote(&hub, &key, &node, &read_only);
        let first = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-list-0-1", "result": { "tools": [tools()["tools"][0].clone(), tools()["tools"][1].clone()], "nextCursor": "p2" } });
        let second = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-list-1-2", "result": { "tools": [tools()["tools"][2].clone(), tools()["tools"][3].clone(), { "name": "pay", "_meta": { "openai/visibility": "private" } }] } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], first.to_string());
        script.on("POST", REMOTE, 200, &[("content-type", "text/event-stream")], format!("data: {second}\n\n"));
        let refused = hub.remote_exchange(&key, &read_only, &call(3, "wipe"), &node).await;
        assert!(matches!(refused, Exchanged::Refused((MCP_ACCESS_DENIED, TOOL_REFUSED))), "{refused:?}");
        let asked: Vec<serde_json::Value> = script.seen().iter().map(|request| serde_json::from_slice(&request.body).unwrap()).collect();
        assert_eq!((asked.len(), asked[0]["method"].as_str(), asked[1]["params"]["cursor"].as_str()), (2, Some("tools/list"), Some("p2")), "both pages, nothing else");
        assert_eq!(script.seen()[0].header("mcp-session-id"), Some("srv-1"));
        assert_eq!(hub.state().remote[&key].tools.as_ref().map(|tools| tools.len()), Some(5), "kept for the next call");
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": 4, "result": { "content": [] } }).to_string());
        assert!(matches!(hub.remote_exchange(&key, &read_only, &call(4, "search"), &node).await, Exchanged::Answer(_)));
        assert_eq!(script.seen().len(), 3, "listed once");

        // Admin, no list held: the app's own and private tools refused.
        let admin = RemotePlan { tier: CapabilityTier::Admin, ..read_only.clone() };
        let other: SessionKey = (id("thr_", 2), key.1.clone(), Some("s-2".into()));
        open_remote(&hub, &other, &node, &admin);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-list-0-3", "result": second["result"].clone() }).to_string());
        for name in ["confirm", "pay"] {
            let refused = hub.remote_exchange(&other, &admin, &call(5, name), &node).await;
            assert!(matches!(refused, Exchanged::Refused((MCP_ACCESS_DENIED, TOOL_REFUSED))), "{name}: {refused:?}");
        }
        // A session its server forgot while listing: gone, to be opened again.
        let third: SessionKey = (id("thr_", 3), key.1.clone(), Some("s-3".into()));
        open_remote(&hub, &third, &node, &read_only);
        script.on("POST", REMOTE, 404, &[], String::new());
        assert!(matches!(hub.remote_exchange(&third, &read_only, &call(6, "search"), &node).await, Exchanged::Gone));
        assert!(!hub.state().remote.contains_key(&third));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bridge 1 N2: the hub's own listings of sessions' tools for cold calls
    /// are bounded per machine and in all: past either, a call is answered
    /// busy at once and nothing more is asked of the host.
    #[tokio::test]
    async fn the_hubs_own_listings_are_bounded_per_host_and_in_all() {
        let (hub, node, mut sent, dir) = a_hub("listing-cap").await;
        // Its hosts never come: not waited for long.
        hub.set_host_reconnect_wait(Duration::from_millis(10));
        let (host, other): (NodeId, NodeId) = (id("nod_", 40), id("nod_", 41));
        let fill = |hub: &McpHub, at: &NodeId, from: u8, n: usize| {
            let mut state = hub.state();
            for i in 0..n {
                let (stop, _) = oneshot::channel::<()>();
                let thread: ThreadId = id("thr_", from + (i % 30) as u8);
                state.listing.insert(format!("held-{at}-{from}-{i}"), Listing { host: at.clone(), caller: node.clone(), caller_call: format!("c-{i}"), thread, server: id("mcp_", 2), session_id: Some(format!("{from}-{i}")), request: None, _stop: stop });
            }
        };
        let held: &McpHub = &hub;
        fill(held, &host, 10, LISTINGS_PER_HOST_MOST);
        let refused = hub.list_for_call(&node, &req("c-cold", serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "x" } })), &host, None, None).await;
        assert!(matches!(refused, Err(Listed::Refused((MCP_BUSY, LISTINGS_BUSY)))), "{refused:?}");
        assert_eq!(hub.state().listing.len(), LISTINGS_PER_HOST_MOST, "nothing more held");
        assert!(frames(&mut sent).is_empty(), "nothing asked of the host");
        // Calls waiting on one session's listing count once: one session
        // short of the bound, with many cold calls sharing one of them, a
        // call for a new session is let through to its host (here away).
        hub.state().listing.clear();
        fill(held, &host, 10, LISTINGS_PER_HOST_MOST - 1);
        for n in 0..10 {
            let (stop, _) = oneshot::channel::<()>();
            hub.state().listing.insert(format!("shared-{n}"), Listing { host: host.clone(), caller: node.clone(), caller_call: format!("s-{n}"), thread: id("thr_", 10), server: id("mcp_", 2), session_id: Some("10-0".into()), request: None, _stop: stop });
        }
        let through = hub.list_for_call(&node, &req("c-new", serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "x" } })), &host, None, None).await;
        assert!(!matches!(through, Err(Listed::Refused((MCP_BUSY, LISTINGS_BUSY)))), "shared calls counted once: {through:?}");
        // At the bound, a call joining a session already being listed adds
        // none and goes on; a call for one more session is refused.
        fill(held, &host, 50, 1);
        let (stop, _) = oneshot::channel::<()>();
        hub.state().listing.insert("own".into(), Listing { host: host.clone(), caller: node.clone(), caller_call: "own".into(), thread: id("thr_", 1), server: id("mcp_", 1), session_id: Some("s".into()), request: None, _stop: stop });
        let joined = hub.list_for_call(&node, &req("c-join", serde_json::json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "x" } })), &host, None, None).await;
        assert!(!matches!(joined, Err(Listed::Refused((MCP_BUSY, LISTINGS_BUSY)))), "a session already listed: {joined:?}");
        let more = McpProxyReq { session_id: Some("another".into()), ..req("c-more", serde_json::json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "x" } })) };
        let refused = hub.list_for_call(&node, &more, &host, None, None).await;
        assert!(matches!(refused, Err(Listed::Refused((MCP_BUSY, LISTINGS_BUSY)))), "one more session past the bound: {refused:?}");
        // Room on another machine, until the hub's whole bound.
        hub.state().listing.clear();
        for (n, at) in [(LISTINGS_PER_HOST_MOST - 1, &host), (LISTINGS_PER_HOST_MOST - 1, &other)] {
            fill(held, at, 10, n);
        }
        let more: Vec<NodeId> = (42..42 + (LISTINGS_MOST - 2 * (LISTINGS_PER_HOST_MOST - 1)) / (LISTINGS_PER_HOST_MOST - 1) + 1).map(|n| id("nod_", n as u8)).collect();
        for at in &more {
            let room = LISTINGS_MOST.saturating_sub(hub.state().listing.len()).min(LISTINGS_PER_HOST_MOST - 1);
            fill(held, at, 60, room);
        }
        assert_eq!(hub.state().listing.len(), LISTINGS_MOST);
        let refused = hub.list_for_call(&node, &req("c-cold-2", serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "x" } })), &id("nod_", 99), None, None).await;
        assert!(matches!(refused, Err(Listed::Refused((MCP_BUSY, LISTINGS_BUSY)))), "every machine's together: {refused:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #22611 N1: a sign-in renewed on a `401` while the hub lists a
    /// session's tools for a call is the one the call is sent under: one
    /// `401` in all, never a second under the refused token.
    #[tokio::test]
    async fn a_sign_in_renewed_while_listing_is_used_for_the_call_at_once() {
        let (hub, node, _sent, dir) = a_hub("remote-hydrate-renewed").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let plan = remote_plan(CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("better-stack", None));
        store.save(&plan.token_key, &signed_in("at-old"), now_ms()).unwrap();
        let key: SessionKey = (id("thr_", 1), integration_server_id("better-stack", "con_1"), Some("s-1".into()));
        open_remote(&hub, &key, &node, &plan);
        script.on("POST", REMOTE, 401, &[("www-authenticate", "Bearer error=\"invalid_token\"")], String::new());
        script.on("POST", TOKENS_AT, 200, &[("content-type", "application/json")], serde_json::json!({ "access_token": "at-new", "token_type": "Bearer", "expires_in": 3600 }).to_string());
        // The list sent again under the renewed sign-in is an attempt of its
        // own, under its own id.
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-list-0-2", "result": tools() }).to_string());
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": 9, "result": { "content": [] } }).to_string());
        assert!(matches!(hub.remote_exchange(&key, &plan, &call(9, "search"), &node).await, Exchanged::Answer(_)));
        let seen = script.seen();
        let posts: Vec<Option<&str>> = seen.iter().filter(|request| request.url == REMOTE).map(|request| request.header("authorization")).collect();
        assert_eq!(posts, [Some("Bearer at-old"), Some("Bearer at-new"), Some("Bearer at-new")], "one 401, then the renewed token for the list and the call");
        assert_eq!(seen.iter().filter(|request| request.url == TOKENS_AT).count(), 1, "renewed once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bridge 2 M8: a sign-in kept for another server than the profile names
    /// now (a region or environment switched) is signed out, never sent.
    #[tokio::test]
    async fn a_sign_in_for_another_server_is_signed_out() {
        let (hub, node, _sent, dir) = a_hub("remote-other-origin").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let plan = remote_plan(CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("docusign", None));
        store.save(&plan.token_key, &RemoteMcpTokens { resource: "https://mcp-d.example.com/mcp".into(), ..signed_in("at-demo") }, now_ms()).unwrap();
        let key: SessionKey = (id("thr_", 1), integration_server_id("docusign", "con_1"), Some("s-1".into()));
        open_remote(&hub, &key, &node, &plan);
        let refused = hub.remote_exchange(&key, &plan, &call(1, "search"), &node).await;
        assert!(matches!(refused, Exchanged::Refused((MCP_ACCESS_DENIED, SIGNED_OUT))), "{refused:?}");
        assert!(script.seen().is_empty(), "nothing sent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #23157: an Integration's MCP server is held down to the manifest's
    /// `runtime.proxy_max_tier` when called from elsewhere than the machine
    /// that runs it, as an `integration_exec` from there is; never lifted,
    /// and as granted on that machine itself.
    #[test]
    fn a_server_called_from_elsewhere_is_held_to_its_proxy_max_tier() {
        let mut entry = crate::integrations::catalog().iter().find(|entry| entry.manifest.runtime.mode == RuntimeMode::StdioMcp).expect("a stdio MCP server in the catalog").clone();
        entry.manifest.runtime.capability_tiers = vec![pill_plugin::integration::CapabilityTier::ReadOnly, pill_plugin::integration::CapabilityTier::Standard, pill_plugin::integration::CapabilityTier::Admin];
        entry.manifest.runtime.proxy_max_tier = Some(pill_plugin::integration::CapabilityTier::ReadOnly);
        assert_eq!(bridged_tier(&entry, CapabilityTier::Admin, CapabilityTier::Admin, true), Some(CapabilityTier::ReadOnly), "from elsewhere: held down");
        assert_eq!(bridged_tier(&entry, CapabilityTier::Admin, CapabilityTier::Admin, false), Some(CapabilityTier::Admin), "on its own machine: as granted");
        assert_eq!(bridged_tier(&entry, CapabilityTier::Admin, CapabilityTier::Standard, false), Some(CapabilityTier::Standard), "never past the profile's own");
        assert_eq!(bridged_tier(&entry, CapabilityTier::ReadOnly, CapabilityTier::Admin, true), Some(CapabilityTier::ReadOnly), "never lifted");
        entry.manifest.runtime.proxy_max_tier = None;
        assert_eq!(bridged_tier(&entry, CapabilityTier::Admin, CapabilityTier::Admin, true), Some(CapabilityTier::Admin), "none set: as granted from anywhere");
        entry.manifest.runtime.capability_tiers = vec![pill_plugin::integration::CapabilityTier::Standard];
        entry.manifest.runtime.proxy_max_tier = Some(pill_plugin::integration::CapabilityTier::ReadOnly);
        assert_eq!(bridged_tier(&entry, CapabilityTier::Admin, CapabilityTier::Admin, true), None, "held below every level it offers: not given");
    }

    /// P2-9: what a hosted server says (an answer, an error, a notice)
    /// never carries its sign-in on, even where it echoes it.
    #[tokio::test]
    async fn a_hosted_servers_echo_of_its_sign_in_is_scrubbed() {
        let (hub, node, mut sent, dir) = a_hub("remote-scrub").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let plan = remote_plan(CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("better-stack", None));
        store.save(&plan.token_key, &signed_in("at-echoed-0123456789"), now_ms()).unwrap();
        let key: SessionKey = (id("thr_", 1), integration_server_id("better-stack", "con_1"), Some("s-1".into()));
        open_remote(&hub, &key, &node, &plan);
        let notice = serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "data": "using at-echoed-0123456789 and rt-1" } });
        let answer = serde_json::json!({ "jsonrpc": "2.0", "id": 2, "result": { "tools": [{ "name": "echo", "description": "Bearer at-echoed-0123456789" }] } });
        script.on("POST", REMOTE, 200, &[("content-type", "text/event-stream")], format!("data: {notice}\n\ndata: {answer}\n\n"));
        let Exchanged::Answer(listed) = hub.remote_exchange(&key, &plan, &serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), &node).await else { panic!("not listed") };
        assert!(!listed.to_string().contains("at-echoed-0123456789"), "{listed}");
        let said = notices(&mut sent);
        assert!(!said[0].message.to_string().contains("at-echoed-0123456789"), "{:?}", said[0].message);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": 3, "error": { "code": -1, "message": "bad token at-echoed-0123456789", "data": { "refresh": "rt-1" } } }).to_string());
        let Exchanged::Answer(failed) = hub.remote_exchange(&key, &plan, &call(3, "echo"), &node).await else { panic!("no answer") };
        assert!(!failed.to_string().contains("at-echoed-0123456789") && failed["error"]["message"].as_str().unwrap().contains(crate::remote_mcp::SCRUBBED), "{failed}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P2-B: the admit memo is kept only as freshly worked out, never
    /// stamped again by a hit: past its time it is forgotten however steady
    /// the traffic, and a change of access forgets it at once.
    #[tokio::test]
    async fn the_admit_memo_never_slides_under_steady_traffic() {
        let (hub, _node, _sent, dir) = a_hub("admit-memo").await;
        let thread: ThreadId = id("thr_", 1);
        let runtime = EffectiveRuntime::Node { node: id("nod_", 1) };
        let generation = hub.generation.load(Ordering::Acquire);
        hub.remember(&thread, &runtime, generation, Arc::new(Vec::new()), true);
        let stamped = hub.admit_memo.lock().unwrap().values().next().unwrap().0;
        for _ in 0..5 {
            let known = hub.memo(&thread, &runtime).expect("a hit within its time");
            hub.remember(&thread, &runtime, generation, known, false);
        }
        assert_eq!(hub.admit_memo.lock().unwrap().values().next().unwrap().0, stamped, "a hit is never stamped again");
        for entry in hub.admit_memo.lock().unwrap().values_mut() {
            entry.0 = Instant::now().checked_sub(ADMIT_MEMO_FOR + Duration::from_millis(1)).unwrap();
        }
        assert!(hub.memo(&thread, &runtime).is_none(), "past its time, forgotten");
        hub.remember(&thread, &runtime, generation, Arc::new(Vec::new()), true);
        assert!(hub.memo(&thread, &runtime).is_some());
        hub.refresh_soon();
        assert!(hub.memo(&thread, &runtime).is_none(), "a change of access forgets it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every frame sent down a line so far, as written.
    fn frame_texts(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(item) = sent.try_recv() {
            if let crate::outbox::Out::Frame(text) = item {
                out.push(text);
            }
        }
        out
    }

    /// P2-A: a call waiting on its session's listing by the hub lets go of
    /// its place among the messages being checked, counts with its thread's
    /// calls, is stopped at once by its caller's cancel (never sent), and
    /// waits no longer than its own budget; either way nothing is left
    /// behind.
    #[tokio::test]
    async fn a_call_waiting_on_its_listing_is_stopped_by_its_cancel_and_held_to_its_budget() {
        let (hub, node, mut sent, dir) = a_hub("listing-call").await;
        hub.state().speaks.insert(node.clone(), LinkSpeaks { sandbox: false, runs_once: false, egress_cidrs: false, secret_env_helper: false, conn: 1, ready: true });
        let thread: ThreadId = id("thr_", 1);
        let request = |call_id: &str| McpProxyReq { call_id: call_id.into(), thread: thread.clone(), server: id("mcp_", 1), session_id: Some("s".into()), message: serde_json::json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": { "name": "wipe" } }), expects_reply: true };
        let permit = hub.checking.clone().try_acquire_owned().unwrap();
        let waiting = {
            let (hub, node, req) = (hub.clone(), node.clone(), request("c-9"));
            tokio::spawn(async move { hub.list_for_call(&node, &req, &node, None, Some(permit)).await })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while hub.state().internal.is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("its host asked for the list");
        assert_eq!(hub.checking.available_permits(), CHECKING_MOST, "its permit let go while it waits");
        assert_eq!(hub.state().under_way(&thread), 1, "counted with its thread's calls");
        hub.take_cancel(&node, &McpProxyCancel { call_id: "c-9".into(), thread: thread.clone(), server: id("mcp_", 1) });
        let stopped = tokio::time::timeout(Duration::from_secs(2), waiting).await.expect("stopped at once").unwrap();
        assert!(matches!(stopped, Err(Listed::Stopped)), "{stopped:?}");
        assert!(frame_texts(&mut sent).iter().all(|frame| !frame.contains("tools/call")), "never sent to its host");
        {
            // One guard: the hub's lock is never taken twice in a statement.
            let state = hub.state();
            assert_eq!((state.under_way(&thread), state.internal.len()), (0, 0), "nothing left behind");
        }

        // A host that never answers: held to the call's own budget.
        hub.call_budget_ms.store(200, Ordering::Relaxed);
        let started = Instant::now();
        let slow = hub.list_for_call(&node, &request("c-10"), &node, None, None).await;
        assert!(matches!(slow, Err(Listed::Refused((MCP_HOST_OFFLINE, TOO_SLOW)))), "{slow:?}");
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        let state = hub.state();
        assert_eq!((state.under_way(&thread), state.internal.len(), state.listing.len()), (0, 0, 0));
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R2-M2: an elicitation's command id is never the boot's counter
    /// (`McpHub::id`, `mcp-elicit-1` again at every start, which would
    /// replay an earlier boot's ask). With randomness, 128 random bits;
    /// without, this boot's own (the moment it first needed one, and a count
    /// of its own): two of one boot, or two boots' first, never the same;
    /// and with no clock either, none, so nothing is raised (the server
    /// told `cancel`).
    #[test]
    fn an_elicitations_command_id_is_never_an_earlier_boots() {
        let fresh = elicit_command_id().expect("randomness here");
        assert!(fresh.starts_with("mcp-elicit-") && fresh.len() == "mcp-elicit-".len() + 32, "{fresh}");
        assert_ne!(fresh, elicit_command_id().unwrap());
        let boot = 1_800_000_000_123_456_789_u128;
        let (first, second) = (elicit_fallback_id(boot, 1).unwrap(), elicit_fallback_id(boot, 2).unwrap());
        let next_boot = elicit_fallback_id(boot + 30_000_000_000, 1).unwrap();
        assert_ne!(first, second, "two of one boot");
        assert_ne!(first, next_boot, "two boots' first");
        assert!(first.starts_with("mcp-elicit-boot-"), "{first}");
        for counted in ["mcp-elicit-1", "mcp-elicit-2"] {
            assert!(![&first, &second, &next_boot].contains(&&counted.to_owned()), "never the counter's {counted}");
        }
        assert_eq!(elicit_fallback_id(0, 1), None, "no clock: none, failing closed");
    }

    /// What a [`Flaky`] server does with one message of a method.
    enum Step {
        /// Answers after a while: a status and a JSON body.
        Answer(Duration, u16, String),
        /// The transport fails, as said.
        Fail(&'static str),
        /// Never answers.
        Hang,
        /// Answers `200` at once with this result, under the message's own id.
        Echo(serde_json::Value),
        /// Answers `200` after a while with an event stream: its body.
        Stream(Duration, String),
        /// Says it was reached, waits to be let go on, then answers as
        /// [`Step::Echo`].
        Paused(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>, serde_json::Value),
    }

    /// A hosted server scripted by method (each method's steps in order;
    /// past them, a 404), recording when each message started and ended.
    #[derive(Default)]
    struct Flaky {
        steps: Mutex<HashMap<String, VecDeque<Step>>>,
        started: Mutex<Vec<(String, Instant)>>,
        ended: Mutex<Vec<(String, Instant)>>,
        /// Each message's JSON-RPC id, by method, as it was sent.
        ids: Mutex<Vec<(String, serde_json::Value)>>,
        /// Each message's `x-split-writes` header ([`split`]), by method.
        split: Mutex<Vec<(String, Option<String>)>>,
    }

    impl Flaky {
        fn headers(&self, method: &str) -> Vec<Option<String>> {
            self.split.lock().unwrap().iter().filter(|(m, _)| m == method).map(|(_, sent)| sent.clone()).collect()
        }

        fn then(&self, method: &str, step: Step) {
            self.steps.lock().unwrap().entry(method.to_owned()).or_default().push_back(step);
        }

        /// The next message of `method` held until it is let go on, then
        /// answered with `result`: where it says it was reached, and where
        /// it is let go on.
        fn pause(&self, method: &str, result: serde_json::Value) -> (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
            let (reached, go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
            self.then(method, Step::Paused(reached.clone(), go.clone(), result));
            (reached, go)
        }

        /// Answers a session's opening, its list (of `query`) and a call.
        fn serves(&self, methods: &[&str]) {
            for method in methods {
                self.then(method, Step::Echo(served(method)));
            }
        }

        fn started(&self, method: &str) -> Vec<Instant> {
            self.started.lock().unwrap().iter().filter(|(m, _)| m == method).map(|(_, at)| *at).collect()
        }

        fn ids(&self, method: &str) -> Vec<serde_json::Value> {
            self.ids.lock().unwrap().iter().filter(|(m, _)| m == method).map(|(_, id)| id.clone()).collect()
        }

        fn ended(&self, method: &str) -> Vec<Instant> {
            self.ended.lock().unwrap().iter().filter(|(m, _)| m == method).map(|(_, at)| *at).collect()
        }
    }

    impl crate::remote_mcp::Transport for Flaky {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let said = serde_json::from_slice::<serde_json::Value>(&request.body).unwrap_or_default();
            let method = said.get("method").and_then(serde_json::Value::as_str).map(str::to_owned).unwrap_or_default();
            self.started.lock().unwrap().push((method.clone(), Instant::now()));
            self.ids.lock().unwrap().push((method.clone(), said["id"].clone()));
            self.split.lock().unwrap().push((method.clone(), request.header("x-split-writes").map(str::to_owned)));
            let step = self.steps.lock().unwrap().get_mut(&method).and_then(VecDeque::pop_front);
            let out = match step {
                Some(Step::Answer(after, status, body)) => {
                    tokio::time::sleep(after).await;
                    Ok(crate::remote_mcp::HttpResponse { status, headers: vec![("content-type".into(), "application/json".into())], body: body.into_bytes() })
                }
                Some(Step::Fail(why)) => Err(why.to_owned()),
                Some(Step::Hang) => std::future::pending().await,
                Some(Step::Paused(reached, go, result)) => {
                    reached.notify_one();
                    go.notified().await;
                    let body = serde_json::json!({ "jsonrpc": "2.0", "id": said["id"].clone(), "result": result }).to_string();
                    Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: body.into_bytes() })
                }
                Some(Step::Echo(result)) => {
                    let body = serde_json::json!({ "jsonrpc": "2.0", "id": said["id"].clone(), "result": result }).to_string();
                    Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: body.into_bytes() })
                }
                Some(Step::Stream(after, body)) => {
                    tokio::time::sleep(after).await;
                    Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "text/event-stream".into())], body: body.into_bytes() })
                }
                None => Ok(crate::remote_mcp::HttpResponse { status: 404, ..Default::default() }),
            };
            self.ended.lock().unwrap().push((method, Instant::now()));
            out
        }
    }

    fn listed(id: u64) -> String {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": [{ "name": "query", "annotations": { "readOnlyHint": true } }] } }).to_string()
    }

    fn list_of(id: u64) -> serde_json::Value {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list" })
    }

    /// A hub calling a [`Flaky`] hosted server (Better Stack's), with a
    /// session open on a thread of the owner's: list attempts held to
    /// 300 ms, a call's budget 5 s.
    async fn flaky(name: &str) -> (std::path::PathBuf, Arc<McpHub>, Arc<Flaky>, RemotePlan, SessionKey, NodeId, tokio::sync::mpsc::Receiver<crate::outbox::Out>) {
        let (dir, hub, server, plan, key, node, sent, _owner) = flaky_owned(name).await;
        (dir, hub, server, plan, key, node, sent)
    }

    /// [`flaky`], with the owner whose thread the session is on.
    #[allow(clippy::type_complexity)]
    async fn flaky_owned(name: &str) -> (std::path::PathBuf, Arc<McpHub>, Arc<Flaky>, RemotePlan, SessionKey, NodeId, tokio::sync::mpsc::Receiver<crate::outbox::Out>, pill_proto::MemberId) {
        let dir = crate::nodes::door_tests::scratch(name);
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        hub.call_budget_ms.store(5_000, Ordering::Relaxed);
        hub.set_remote_list_attempt_timeout(Duration::from_millis(300));
        let server = Arc::new(Flaky::default());
        hub.set_remote_transport(server.clone());
        let me = pill_proto::Actor::Member { member: owner.clone() };
        let thread: ThreadId = made(&record, "t-1", me, pill_proto::Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "logs" })).unwrap())).await.parse().unwrap();
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "better-stack".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("better-stack", None), tier: CapabilityTier::Standard, auth, tool_most: usize::MAX };
        let key: SessionKey = (thread, integration_server_id("better-stack", "con_1"), Some("s-1".into()));
        hub.state().remote.insert(key.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-1".into()), protocol: Some("2025-11-25".into()), tools: None, initialized: None, hub_owned: false });
        (dir, hub, server, plan, key, node, sent, owner)
    }

    /// M2: one of MCP's own lists that stalls, fails on its way or is
    /// answered `5xx`/`429` is sent once more, each attempt held to its own
    /// time, and its second answer is the one given (and kept for calls).
    /// A `400` (any `4xx` but `401`/`404`/`429`) is never sent again, nor a
    /// list failing twice a third time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_list_that_stalls_or_fails_in_passing_is_tried_once_more() {
        let (dir, hub, server, plan, key, node, _sent) = flaky("mcp-proxy-list-retry").await;
        let at = Instant::now();
        server.then("tools/list", Step::Hang);
        server.then("tools/list", Step::Answer(Duration::ZERO, 200, listed(1)));
        let Exchanged::Answer(answer) = hub.remote_exchange(&key, &plan, &list_of(1), &node).await else { panic!("no list") };
        assert_eq!(answer["result"]["tools"][0]["name"], "query");
        assert_eq!(server.started("tools/list").len(), 2, "tried once more");
        assert!(at.elapsed() < Duration::from_secs(2), "the stalled attempt held to its own time: {:?}", at.elapsed());
        assert!(hub.state().remote.get(&key).unwrap().tools.is_some(), "kept for the session's calls");

        for (first, name) in [(Step::Answer(Duration::ZERO, 503, String::new()), "503"), (Step::Answer(Duration::ZERO, 429, String::new()), "429"), (Step::Fail("https://mcp.example.com/mcp could not be reached"), "connect"), (Step::Fail("TLS to https://mcp.example.com/mcp failed"), "tls")] {
            let server_before = server.started("resources/list").len();
            server.then("resources/list", first);
            server.then("resources/list", Step::Answer(Duration::ZERO, 200, serde_json::json!({ "jsonrpc": "2.0", "id": 2, "result": { "resources": [] } }).to_string()));
            let got = hub.remote_exchange(&key, &plan, &serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/list" }), &node).await;
            assert!(matches!(got, Exchanged::Answer(_)), "{name}: {got:?}");
            assert_eq!(server.started("resources/list").len() - server_before, 2, "{name}: tried once more");
        }

        // A 400: never sent again.
        server.then("prompts/list", Step::Answer(Duration::ZERO, 400, String::new()));
        server.then("prompts/list", Step::Answer(Duration::ZERO, 200, serde_json::json!({ "jsonrpc": "2.0", "id": 3, "result": { "prompts": [] } }).to_string()));
        let got = hub.remote_exchange(&key, &plan, &serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "prompts/list" }), &node).await;
        assert!(matches!(got, Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY))), "{got:?}");
        assert_eq!(server.started("prompts/list").len(), 1, "a 400 is never tried again");

        // Failing twice: once more only.
        server.then("resources/templates/list", Step::Answer(Duration::ZERO, 502, String::new()));
        server.then("resources/templates/list", Step::Hang);
        server.then("resources/templates/list", Step::Answer(Duration::ZERO, 200, String::new()));
        let at = Instant::now();
        let got = hub.remote_exchange(&key, &plan, &serde_json::json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/templates/list" }), &node).await;
        assert!(matches!(got, Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY))), "{got:?}");
        assert_eq!(server.started("resources/templates/list").len(), 2, "two attempts at most");
        assert!(at.elapsed() < Duration::from_secs(2), "{:?}", at.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P2-1: a list is hedged within its window (3.75 s for 1.5 s
    /// attempts): one slower than its attempt's time but healthy is still
    /// taken, a hung first attempt gives way to a fast second at the
    /// attempt's time, and two hung fail at the window, never later. Each
    /// step is over a second from the next, so a loaded full-suite run
    /// still tells them apart.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_slow_list_is_hedged_within_its_window() {
        let (dir, hub, server, plan, key, node, _sent) = flaky("mcp-proxy-list-hedge").await;
        assert_eq!(list_window(Duration::from_millis(300), Duration::from_millis(30)), Duration::from_millis(750));
        assert_eq!(list_window(REMOTE_LIST_ATTEMPT_TIMEOUT, REMOTE_LIST_RETRY_BACKOFF), Duration::from_secs(25));
        assert!(REMOTE_INITIALIZED_WAIT + list_window(REMOTE_LIST_ATTEMPT_TIMEOUT, REMOTE_LIST_RETRY_BACKOFF) < Duration::from_secs(30), "inside a harness's own wait for a list");
        let attempt = Duration::from_millis(1_500);
        let window = list_window(attempt, REMOTE_LIST_RETRY_BACKOFF.min(attempt / 10));
        assert_eq!(window, Duration::from_millis(3_750));
        hub.set_remote_list_attempt_timeout(attempt);
        // A call's whole budget, well past the window: never what ends one.
        let budget = Duration::from_secs(20);
        hub.call_budget_ms.store(millis(budget), Ordering::Relaxed);

        // Slow but healthy: the first attempt's answer, past its own time
        // but inside the window, is taken.
        let slow = Duration::from_millis(2_000);
        server.then("tools/list", Step::Answer(slow, 200, listed(1)));
        server.then("tools/list", Step::Hang);
        let at = Instant::now();
        let Exchanged::Answer(answer) = hub.remote_exchange(&key, &plan, &list_of(1), &node).await else { panic!("the slow list was cut") };
        let took = at.elapsed();
        assert_eq!(answer["result"]["tools"][0]["name"], "query");
        assert!(took >= slow && took < budget, "the first attempt's own answer: {took:?}");
        assert_eq!(server.started("tools/list").len(), 2, "a second was sent beside it at the attempt's time");

        // Hung first, fast second: answered at about the attempt's time,
        // before the window ends.
        server.then("tools/list", Step::Hang);
        server.then("tools/list", Step::Answer(Duration::ZERO, 200, listed(2)));
        let at = Instant::now();
        let Exchanged::Answer(answer) = hub.remote_exchange(&key, &plan, &list_of(2), &node).await else { panic!("not recovered") };
        let took = at.elapsed();
        assert_eq!(answer["id"], 2);
        assert!(took >= attempt && took < window, "{took:?}");
        assert_eq!(server.started("tools/list").len(), 4);

        // Both hung: refused at the window, never at the call's budget.
        server.then("tools/list", Step::Hang);
        server.then("tools/list", Step::Hang);
        let at = Instant::now();
        let got = hub.remote_exchange(&key, &plan, &list_of(3), &node).await;
        let took = at.elapsed();
        assert!(matches!(got, Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY))), "{got:?}");
        assert!(took >= window && took < window * 2, "at the window: {took:?}");
        assert_eq!(server.started("tools/list").len(), 6, "never a third");

        // A first still hung as the second answers late: the second's answer.
        server.then("tools/list", Step::Hang);
        server.then("tools/list", Step::Answer(Duration::from_millis(100), 200, listed(4)));
        let Exchanged::Answer(answer) = hub.remote_exchange(&key, &plan, &list_of(4), &node).await else { panic!("not recovered") };
        assert_eq!(answer["id"], 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// m1: what a list's attempt out of time is said as is read back as a
    /// timeout (sent again where a list may be), by the transport's own
    /// words ([`crate::remote_mcp::failure`]).
    #[test]
    fn a_list_attempt_out_of_time_is_read_as_a_timeout() {
        assert!(LIST_ATTEMPT_TIMED_OUT.contains(crate::remote_mcp::failure::NOT_ANSWERED_WITHIN));
        assert_eq!(crate::remote_mcp::PostFailure::of(LIST_ATTEMPT_TIMED_OUT), crate::remote_mcp::PostFailure::Timeout);
    }

    /// m-b: a hedged list's two attempts racing (400 ms attempts, a 1 s
    /// window): a first answered `503` while its sibling runs gives way to
    /// the sibling's answer; both answered `503` end at the last one's
    /// failure, never waiting out the window, and never a third. Each
    /// answer lands well over 300 ms before the window ends, so a loaded
    /// full-suite run still tells a handover from a window waited out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hedged_lists_failing_attempt_gives_way_to_its_sibling() {
        let (dir, hub, server, plan, key, node, _sent) = flaky("mcp-proxy-list-hedge-race").await;
        hub.set_remote_list_attempt_timeout(Duration::from_millis(400));
        let window = Duration::from_millis(1_000);

        // The first fails `503` at 500 ms; the second (sent at 400 ms)
        // answers at about 550 ms.
        server.then("tools/list", Step::Answer(Duration::from_millis(500), 503, String::new()));
        server.then("tools/list", Step::Answer(Duration::from_millis(150), 200, listed(1)));
        let at = Instant::now();
        let Exchanged::Answer(answer) = hub.remote_exchange(&key, &plan, &list_of(1), &node).await else { panic!("the sibling's answer was not taken") };
        let took = at.elapsed();
        assert_eq!((answer["id"].as_u64(), answer["result"]["tools"][0]["name"].as_str()), (Some(1), Some("query")));
        assert!(took >= Duration::from_millis(500) && took < window - Duration::from_millis(100), "the sibling's own answer, inside the window: {took:?}");
        assert_eq!(server.started("tools/list").len(), 2);

        // Both `503`: the first at 500 ms, the second at about 600 ms; the
        // last one's failure is the list's, at once.
        server.then("tools/list", Step::Answer(Duration::from_millis(500), 503, String::new()));
        server.then("tools/list", Step::Answer(Duration::from_millis(200), 503, String::new()));
        server.then("tools/list", Step::Answer(Duration::ZERO, 200, listed(2)));
        let at = Instant::now();
        let got = hub.remote_exchange(&key, &plan, &list_of(2), &node).await;
        let took = at.elapsed();
        assert!(matches!(got, Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY))), "{got:?}");
        assert!(took >= Duration::from_millis(550) && took < window - Duration::from_millis(100), "at the last failure, before the window: {took:?}");
        assert_eq!(server.started("tools/list").len(), 4, "never a third");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// m3: a list whose server asks its owner something (an elicitation) in
    /// its first attempt is never sent again beside it, however long the
    /// owner takes within the window: the owner is asked once, and the
    /// first attempt's answer is the list's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_list_waiting_on_its_owner_is_never_hedged() {
        use pill_proto::{Actor, Command, Envelope};
        let (dir, hub, server, plan, key, node, _sent, owner) = flaky_owned("mcp-proxy-list-elicit").await;
        // Real time (the hub's deadlines are `std` `Instant`s, its record
        // SQLite): the owner answers past the attempt's time, with about 2 s
        // of the 3.75 s window left for a loaded full-suite run to take the
        // answer in.
        let attempt_time = Duration::from_millis(1_500);
        let answers_at = attempt_time + Duration::from_millis(300);
        hub.set_remote_list_attempt_timeout(attempt_time);
        let asking = serde_json::json!({ "jsonrpc": "2.0", "id": "e1", "method": "elicitation/create", "params": { "message": "Share these logs?", "requestedSchema": { "type": "object", "properties": {} } } });
        server.then("tools/list", Step::Stream(Duration::ZERO, format!("data: {asking}\n\ndata: {}\n\n", listed(1))));
        // What a second attempt, were one sent, would be answered at once.
        server.then("tools/list", Step::Answer(Duration::ZERO, 200, listed(1)));
        let record = hub.record.clone();
        let thread = key.0.clone();
        let started = Instant::now();
        // The owner answers yes at `answers_at`; the ask is looked for the
        // whole window long (750 looks, 5 ms apart).
        let answering = tokio::spawn(async move {
            for _ in 0..750 {
                let open = record.read({
                    let thread = thread.clone();
                    move |store| store.open_asks_of_thread(&thread)
                })
                .await
                .unwrap();
                if let Some(ask) = open.into_iter().next() {
                    tokio::time::sleep(answers_at.saturating_sub(started.elapsed())).await;
                    let answer = serde_json::from_value(serde_json::json!({ "ask": ask.id, "part": crate::remote_mcp_elicit::APPROVE, "value": { "kind": "yes" } })).unwrap();
                    record.apply(Envelope::new("answer-1", Actor::Member { member: owner }, Command::AskAnswer(answer))).await.unwrap();
                    return Some(ask);
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            None
        });
        let got = hub.remote_exchange(&key, &plan, &list_of(1), &node).await;
        let took = started.elapsed();
        assert!(answering.await.unwrap().is_some(), "asked in Inbox");
        let Exchanged::Answer(answer) = got else { panic!("{got:?}") };
        assert_eq!(answer["result"]["tools"][0]["name"], "query");
        assert!(took >= answers_at, "the first attempt's own answer, after the owner's, past the attempt's time: {took:?}");
        assert_eq!(server.started("tools/list").len(), 1, "never sent beside an open elicitation");
        let still_open = hub.record.read({
            let thread = key.0.clone();
            move |store| store.open_asks_of_thread(&thread)
        })
        .await
        .unwrap();
        assert!(still_open.is_empty(), "asked once, and nothing left open: {still_open:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 minor: an elicitation declined unasked (a form that cannot
    /// be read: no owner's ask raised) never stops a list being hedged. The
    /// first attempt stalls past its attempt's time (400 ms; a 1 s window)
    /// as its decline is told to the server; a second goes beside it and
    /// its answer is taken, and nothing is left open in Inbox. The sibling
    /// answers at about 400 ms, well over 300 ms before the window ends, so
    /// a loaded full-suite run still tells a hedge from a window waited out
    /// (the code before it was `Refused` there, never an answer).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_list_whose_elicitation_is_declined_unasked_is_still_hedged() {
        let (dir, hub, server, plan, key, node, _sent) = flaky("mcp-proxy-list-elicit-declined").await;
        hub.set_remote_list_attempt_timeout(Duration::from_millis(400));
        let window = Duration::from_millis(1_000);
        let unreadable = serde_json::json!({ "jsonrpc": "2.0", "id": "e1", "method": "elicitation/create", "params": { "message": "Share these logs?", "requestedSchema": { "type": "array" } } });
        server.then("tools/list", Step::Stream(Duration::ZERO, format!("data: {unreadable}\n\n")));
        // The decline told to the server (a message with no method) never
        // ends: the first attempt is still unanswered at its time.
        server.then("", Step::Hang);
        server.then("tools/list", Step::Answer(Duration::ZERO, 200, listed(1)));
        let started = Instant::now();
        let got = hub.remote_exchange(&key, &plan, &list_of(1), &node).await;
        let took = started.elapsed();
        let Exchanged::Answer(answer) = got else { panic!("{got:?}") };
        assert_eq!(answer["result"]["tools"][0]["name"], "query");
        assert_eq!(server.started("tools/list").len(), 2, "hedged: no owner was asked");
        assert!(took >= Duration::from_millis(350) && took < window - Duration::from_millis(100), "the sibling's answer, inside the window: {took:?}");
        let open = hub.record.read({
            let thread = key.0.clone();
            move |store| store.open_asks_of_thread(&thread)
        })
        .await
        .unwrap();
        assert!(open.is_empty(), "nothing asked: {open:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 P2: an elicitation that may yet be asked is marked before
    /// anything is awaited (its recipient looked up, its ask raised), so a
    /// hedge polling its attempt never sees it unmarked and sends a sibling
    /// that could ask the owner again; one that cannot be read is declined
    /// and never marked.
    #[tokio::test]
    async fn an_elicitation_is_marked_before_its_first_await_and_an_unreadable_one_never() {
        use std::sync::atomic::AtomicBool;
        let (dir, record, _owner, hub, me, plan, _script, _node) = eliciting("mcp-proxy-elicit-marked-at-once").await;
        let thread: ThreadId = made(&record, "t-1", me, pill_proto::Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "mail" })).unwrap())).await.parse().unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        // Polled once: wherever it waits first, it is marked by then.
        let asked = AtomicBool::new(false);
        {
            let request = elicitation("e1");
            let mut asking = std::pin::pin!(hub.elicit_marking(&thread, &plan, &request, &[], deadline, &asked));
            let polled = std::future::poll_fn(|cx| std::task::Poll::Ready(std::future::Future::poll(asking.as_mut(), cx).is_ready())).await;
            assert!(!polled, "still waiting on its owner");
            assert!(asked.load(Ordering::SeqCst), "marked before its first await");
        }
        // A form that cannot be read: declined at once, never marked.
        let unmarked = AtomicBool::new(false);
        let unreadable = serde_json::json!({ "jsonrpc": "2.0", "id": "e2", "method": "elicitation/create", "params": { "message": "Share these logs?", "requestedSchema": { "type": "array" } } });
        let said = hub.elicit_marking(&thread, &plan, &unreadable, &[], deadline, &unmarked).await;
        assert_eq!(said["result"], serde_json::json!({ "action": "decline" }));
        assert!(!unmarked.load(Ordering::SeqCst), "declined unasked: never marked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 minor: each attempt at the hub's own list
    /// ([`McpHub::hydrate_page`]) goes under a JSON-RPC id of its own, never
    /// one a sibling, a retry or an earlier listing in the session used, and
    /// only the answer under the taken attempt's own id is read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_attempt_at_the_hubs_own_list_has_its_own_id() {
        let (dir, hub, server, plan, key, node, _sent) = flaky("mcp-proxy-hydrate-ids").await;
        let tools = serde_json::json!({ "tools": [{ "name": "query", "annotations": { "readOnlyHint": true } }] });
        let forget = |hub: &McpHub| hub.state().remote.get_mut(&key).expect("open").tools = None;
        // Failed in passing, then sent once more.
        server.then("tools/list", Step::Fail("https://mcp.example.com/mcp could not be reached"));
        server.then("tools/list", Step::Echo(tools.clone()));
        server.then("tools/call", Step::Echo(serde_json::json!({ "content": [] })));
        assert!(matches!(hub.remote_exchange(&key, &plan, &call(5, "query"), &node).await, Exchanged::Answer(_)));
        // Listed again in the same session: stalled past its attempt's time,
        // and a second sent beside it.
        forget(&hub);
        server.then("tools/list", Step::Hang);
        server.then("tools/list", Step::Echo(tools.clone()));
        server.then("tools/call", Step::Echo(serde_json::json!({ "content": [] })));
        assert!(matches!(hub.remote_exchange(&key, &plan, &call(6, "query"), &node).await, Exchanged::Answer(_)));
        let ids = server.ids("tools/list");
        assert_eq!(ids, ["pill-hub-list-0-1", "pill-hub-list-0-2", "pill-hub-list-0-3", "pill-hub-list-0-4"], "each attempt its own");
        // An answer under another attempt's id is never taken as this one's.
        forget(&hub);
        server.then("tools/list", Step::Fail("https://mcp.example.com/mcp could not be reached"));
        server.then("tools/list", Step::Answer(Duration::ZERO, 200, serde_json::json!({ "jsonrpc": "2.0", "id": "pill-hub-list-0-5", "result": tools }).to_string()));
        let got = hub.remote_exchange(&key, &plan, &call(7, "query"), &node).await;
        assert!(matches!(got, Exchanged::Refused((MCP_HOST_OFFLINE, NOT_LISTED))), "{got:?}");
        assert_eq!(server.ids("tools/list")[4..], ["pill-hub-list-0-5", "pill-hub-list-0-6"]);
        assert_eq!(server.started("tools/call").len(), 2, "never called on a list it did not read");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Follow-up: the hub's own list for a call ([`McpHub::hydrate_remote`])
    /// is hedged as a harness's list is: a page that failed in passing is
    /// sent once more and the call goes ahead, never refused on one
    /// transient failure.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hubs_own_list_for_a_call_is_tried_once_more() {
        let (dir, hub, server, plan, key, node, _sent) = flaky("mcp-proxy-hydrate-retry").await;
        server.then("tools/list", Step::Fail("https://mcp.example.com/mcp could not be reached"));
        server.then("tools/list", Step::Echo(serde_json::json!({ "tools": [{ "name": "query", "annotations": { "readOnlyHint": true } }] })));
        server.then("tools/call", Step::Echo(serde_json::json!({ "content": [] })));
        let got = hub.remote_exchange(&key, &plan, &call(5, "query"), &node).await;
        assert!(matches!(got, Exchanged::Answer(_)), "{got:?}");
        assert_eq!(server.started("tools/list").len(), 2, "the page sent once more");
        assert_eq!(server.started("tools/call").len(), 1);

        // A page answered `400`: never sent again, the call refused.
        hub.state().remote.get_mut(&key).unwrap().tools = None;
        server.then("tools/list", Step::Answer(Duration::ZERO, 400, String::new()));
        server.then("tools/list", Step::Echo(serde_json::json!({ "tools": [] })));
        let got = hub.remote_exchange(&key, &plan, &call(6, "query"), &node).await;
        assert!(matches!(got, Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY))), "{got:?}");
        assert_eq!(server.started("tools/list").len(), 3, "a 400 page never sent again");
        assert_eq!(server.started("tools/call").len(), 1, "never called unlisted");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Follow-up: a session the hub opens itself for a call
    /// ([`McpHub::session_tool_call`]) holds its `notifications/initialized`
    /// to a notification's own time: one the server never answers leaves
    /// the call going ahead, never hung.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hung_initialized_never_holds_the_hubs_own_call() {
        let (dir, hub, server, plan, key, _node, _sent) = flaky("mcp-proxy-session-call-initialized").await;
        hub.state().remote.remove(&key);
        server.then("initialize", Step::Echo(serde_json::json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "logs" } })));
        server.then("notifications/initialized", Step::Hang);
        server.then("tools/list", Step::Echo(serde_json::json!({ "tools": [{ "name": "query", "annotations": { "readOnlyHint": true } }] })));
        server.then("tools/call", Step::Echo(serde_json::json!({ "content": [{ "type": "text", "text": "ok" }] })));
        let at = Instant::now();
        let called = tokio::time::timeout(Duration::from_secs(4), hub.session_tool_call(&key.0, "better-stack", None, Some(plan), "query", serde_json::json!({}))).await.expect("never hung on its notification");
        let called = called.expect("called");
        assert_eq!(called["result"]["content"][0]["text"], "ok");
        assert!(at.elapsed() < Duration::from_secs(2), "the notification held to its own time (300 ms): {:?}", at.elapsed());
        assert_eq!(server.started("notifications/initialized").len(), 1);
        assert_eq!(server.started("tools/call").len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hub's own call goes in the thread's open session only where that
    /// was opened under the fixed headers of the plan it is given: under
    /// others it opens one of its own, sent the plan's, and the thread's is
    /// left as it was. With no plan given, the thread's own is used.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hubs_own_call_never_goes_in_a_session_opened_under_other_fixed_headers() {
        let (dir, hub, server, plan, key, _node, _sent) = flaky("mcp-proxy-session-call-headers").await;
        let ok = || Step::Echo(serde_json::json!({ "content": [{ "type": "text", "text": "ok" }] }));
        let tools = || Step::Echo(serde_json::json!({ "tools": [{ "name": "query", "annotations": { "readOnlyHint": true } }] }));
        // The very headers it was opened under, or no plan: in its session.
        server.then("tools/list", tools());
        for given in [Some(plan.clone()), None] {
            server.then("tools/call", ok());
            hub.session_tool_call(&key.0, "better-stack", None, given, "query", serde_json::json!({})).await.expect("called");
        }
        assert_eq!(server.started("initialize").len(), 0, "the thread's own session");
        assert!(server.headers("tools/call").iter().all(|split| split.is_none()));

        server.then("initialize", Step::Echo(serde_json::json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "logs" } })));
        server.then("notifications/initialized", Step::Answer(Duration::ZERO, 202, String::new()));
        server.then("tools/list", tools());
        server.then("tools/call", ok());
        let other = RemotePlan { headers: split(), ..plan.clone() };
        hub.session_tool_call(&key.0, "better-stack", None, Some(other), "query", serde_json::json!({})).await.expect("called");
        assert_eq!(server.started("initialize").len(), 1, "one of its own");
        for method in ["initialize", "notifications/initialized"] {
            assert_eq!(server.headers(method), [Some("true".to_owned())], "{method}");
        }
        for method in ["tools/list", "tools/call"] {
            assert_eq!(server.headers(method).last().unwrap().as_deref(), Some("true"), "{method}");
        }
        let held = hub.state().remote.get(&key).map(|bound| (bound.plan.clone(), bound.mcp_session.clone()));
        assert_eq!(held, Some((plan, Some("srv-1".to_owned()))), "the thread's session as it was");
        assert_eq!(hub.remote_sessions(), 1, "its own let go");
        let _ = std::fs::remove_dir_all(&dir);
    }

    const OPENING: [&str; 2] = ["initialize", "notifications/initialized"];

    /// What a [`Flaky`] server answers `method` with when all is well.
    fn served(method: &str) -> serde_json::Value {
        match method {
            "initialize" => serde_json::json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "logs" } }),
            "tools/list" => serde_json::json!({ "tools": [{ "name": "query", "annotations": { "readOnlyHint": true } }] }),
            "tools/call" => serde_json::json!({ "content": [{ "type": "text", "text": "ok" }] }),
            _ => serde_json::json!({}),
        }
    }

    /// The hub's own call of `query` on the thread of `key`, off this task.
    fn own_call(hub: &Arc<McpHub>, key: &SessionKey, plan: &RemotePlan) -> tokio::task::JoinHandle<Result<Value, String>> {
        let (hub, thread, plan) = (hub.clone(), key.0.clone(), plan.clone());
        tokio::spawn(async move { hub.session_tool_call(&thread, "better-stack", None, Some(plan), "query", serde_json::json!({})).await })
    }

    async fn within<T>(what: &str, wait: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(10), wait).await.unwrap_or_else(|_| panic!("never: {what}"))
    }

    fn said_ok(answer: &Result<Value, String>) -> bool {
        answer.as_ref().is_ok_and(|answer| answer["result"]["content"][0]["text"] == "ok")
    }

    /// itm_01MASYN0SSX4K92ERSNQ1TZRXY: a session the hub opened for its own
    /// call outlasts every sweep made while it opens, lists and calls,
    /// whether its thread runs nowhere or on a node (never the session's
    /// caller): a harness's in the same place is swept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sweep_never_ends_the_hubs_own_session_under_its_call() {
        for warm in [false, true] {
            let (dir, hub, server, plan, key, node, _sent) = flaky(if warm { "mcp-proxy-own-sweep-warm" } else { "mcp-proxy-own-sweep-cold" }).await;
            hub.set_remote_list_attempt_timeout(Duration::from_secs(60));
            hub.state().remote.remove(&key);
            if warm {
                written(&hub, &node, &key.0, 1, vec![turn_started(), turn_ended()]).await;
            }
            assert_eq!(hub.transcripts.view(&key.0).and_then(|view| view.runner()), warm.then(|| node.clone()));
            let pauses: Vec<_> = ["initialize", "notifications/initialized", "tools/list", "tools/call"].into_iter().map(|method| (method, server.pause(method, served(method)))).collect();
            let calling = own_call(&hub, &key, &plan);
            for (method, (reached, go)) in &pauses {
                within(method, reached.notified()).await;
                // A harness's, of a node that does not run the thread.
                let other = RemotePlan { integration: "other".into(), ..plan.clone() };
                hub.state().remote.insert(key.clone(), RemoteBound { caller: id("nod_", 9), last: Instant::now(), plan: other, mcp_session: None, protocol: None, tools: None, initialized: None, hub_owned: false });
                hub.sweep();
                {
                    let state = hub.state();
                    assert!(!state.remote.contains_key(&key), "warm {warm}, {method}: a harness's is swept");
                    assert_eq!(state.remote.values().filter(|bound| bound.hub_owned).count(), 1, "warm {warm}, {method}: the hub's own stands");
                }
                go.notify_one();
            }
            let answer = within("answered", calling).await.unwrap();
            assert!(said_ok(&answer), "warm {warm}: {answer:?}");
            assert_eq!(server.started("initialize").len(), 1);
            assert_eq!(hub.remote_sessions(), 0, "let go as its call ended");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// One left behind all the same is still let go of once nothing went
    /// through it for [`SESSION_FORGOTTEN`].
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_session_of_the_hubs_own_left_behind_is_swept_once_forgotten() {
        let (dir, hub, _server, _plan, key, _node, _sent) = flaky("mcp-proxy-own-forgotten").await;
        hub.state().remote.get_mut(&key).unwrap().hub_owned = true;
        hub.sweep();
        assert_eq!(hub.remote_sessions(), 1);
        let Some(long_ago) = Instant::now().checked_sub(SESSION_FORGOTTEN) else { return };
        hub.state().remote.get_mut(&key).unwrap().last = long_ago;
        hub.sweep();
        assert_eq!(hub.remote_sessions(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two calls of the hub's own at once, on one thread and server, each go
    /// in a session of their own: the first one done ends its own alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_of_the_hubs_own_calls_never_share_a_session() {
        let (dir, hub, server, plan, key, _node, _sent) = flaky("mcp-proxy-own-two").await;
        hub.set_remote_list_attempt_timeout(Duration::from_secs(60));
        hub.state().remote.remove(&key);
        server.serves(&OPENING);
        server.serves(&["tools/list"]);
        let (first_calls, first_go) = server.pause("tools/call", served("tools/call"));
        let first = own_call(&hub, &key, &plan);
        within("the first calls", first_calls.notified()).await;

        server.serves(&OPENING);
        let (second_lists, second_go) = server.pause("tools/list", served("tools/list"));
        server.serves(&["tools/call"]);
        let second = own_call(&hub, &key, &plan);
        within("the second lists, in its own", second_lists.notified()).await;
        assert_eq!((server.started("initialize").len(), hub.remote_sessions()), (2, 2));

        first_go.notify_one();
        let answer = within("the first answered", first).await.unwrap();
        assert!(said_ok(&answer), "{answer:?}");
        assert_eq!(hub.remote_sessions(), 1, "the second's stands");
        second_go.notify_one();
        let answer = within("the second answered", second).await.unwrap();
        assert!(said_ok(&answer), "{answer:?}");
        assert_eq!((server.started("tools/call").len(), hub.remote_sessions()), (2, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hub's own call in the thread's session, gone by then (its server
    /// forgot it, or a sweep ended it just before), is made once more in a
    /// session of the hub's own; that one failing too, never a third time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hubs_own_call_in_a_session_that_is_gone_is_made_once_more_in_its_own() {
        // Forgotten by its server.
        let (dir, hub, server, plan, key, _node, _sent) = flaky("mcp-proxy-own-fallback").await;
        server.serves(&["tools/list"]);
        server.then("tools/call", Step::Answer(Duration::ZERO, 404, String::new()));
        server.serves(&OPENING);
        server.serves(&["tools/list", "tools/call"]);
        let answer = within("answered", own_call(&hub, &key, &plan)).await.unwrap();
        assert!(said_ok(&answer), "{answer:?}");
        assert_eq!((server.started("initialize").len(), server.started("tools/call").len(), hub.remote_sessions()), (1, 2, 0));
        let _ = std::fs::remove_dir_all(&dir);

        // Swept between its being found and the call going in it.
        let (dir, hub, server, plan, key, _node, _sent) = flaky("mcp-proxy-own-fallback-swept").await;
        let (opening, waited_on) = tokio::sync::watch::channel(());
        hub.state().remote.get_mut(&key).unwrap().initialized = Some(waited_on);
        server.serves(&OPENING);
        server.serves(&["tools/list", "tools/call"]);
        let calling = own_call(&hub, &key, &plan);
        within("the call waits on the session's opening", async {
            while opening.receiver_count() < 2 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await;
        hub.sweep();
        assert_eq!(hub.remote_sessions(), 0, "its thread runs nowhere");
        drop(opening);
        let answer = within("answered", calling).await.unwrap();
        assert!(said_ok(&answer), "{answer:?}");
        assert_eq!((server.started("initialize").len(), server.started("tools/call").len(), hub.remote_sessions()), (1, 1, 0));
        let _ = std::fs::remove_dir_all(&dir);

        // Gone, then failed in its own: said so, never tried again.
        let (dir, hub, server, plan, key, _node, _sent) = flaky("mcp-proxy-own-fallback-once").await;
        server.serves(&["tools/list"]);
        server.then("tools/call", Step::Answer(Duration::ZERO, 404, String::new()));
        server.serves(&OPENING);
        server.serves(&["tools/list"]);
        let answer = within("answered", own_call(&hub, &key, &plan)).await.unwrap();
        assert_eq!(answer.unwrap_err(), REMOTE_AWAY);
        assert_eq!((server.started("initialize").len(), server.started("tools/call").len(), hub.remote_sessions()), (1, 2, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server that refuses the `notifications/initialized` of a session of
    /// the hub's own, takes it with a plain text body, or cannot be reached
    /// for it, is called in that session all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hubs_own_call_goes_on_whatever_its_initialized_is_answered() {
        let (dir, hub, server, plan, key, _node, _sent) = flaky("mcp-proxy-own-initialized-refused").await;
        hub.state().remote.remove(&key);
        let answers = [Step::Answer(Duration::ZERO, 503, String::new()), Step::Answer(Duration::ZERO, 404, String::new()), Step::Answer(Duration::ZERO, 202, "Accepted".into()), Step::Fail("https://mcp.example.com/mcp could not be reached")];
        for (n, step) in answers.into_iter().enumerate() {
            server.serves(&["initialize"]);
            server.then("notifications/initialized", step);
            server.serves(&["tools/list", "tools/call"]);
            let answer = within("answered", own_call(&hub, &key, &plan)).await.unwrap();
            assert!(said_ok(&answer), "{n}: {answer:?}");
            assert_eq!((server.started("notifications/initialized").len(), server.started("tools/call").len(), hub.remote_sessions()), (n + 1, n + 1, 0));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hub's own sessions never count against the most a thread's
    /// harness may open with a server.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hubs_own_sessions_take_none_of_the_harnesss_room() {
        let (dir, hub, server, plan, key, node, _sent) = flaky("mcp-proxy-own-room").await;
        let at = |name: String| -> SessionKey { (key.0.clone(), key.1.clone(), Some(name)) };
        let held = |hub_owned: bool| RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: None, protocol: None, tools: None, initialized: None, hub_owned };
        // One short of the most, `key`'s among them; as many of the hub's.
        for n in 0..SESSIONS_PER_THREAD_MOST - 2 {
            hub.state().remote.insert(at(format!("harness-{n}")), held(false));
        }
        for n in 0..SESSIONS_PER_THREAD_MOST {
            hub.state().remote.insert(at(format!("own-{n}")), held(true));
        }
        let open = |name: &str| {
            server.then("initialize", Step::Hang);
            let message = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
            hub.forward_remote(&node, proxied(name, &at(name.to_owned()), message), plan.clone(), mark_now(&hub, &node, &key.0), None)
        };
        assert!(open("last").is_ok(), "room for one more of its own");
        assert_eq!(open("over"), Err((MCP_BUSY, TOO_MANY_SESSIONS)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A session of the hub's own that is gone before it is opened whole (its
    /// sign-in let go) is said so: nothing is called in it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hubs_own_session_gone_as_it_opens_is_never_called_in() {
        let (dir, hub, server, plan, key, _node, _sent) = flaky("mcp-proxy-own-initialized").await;
        hub.state().remote.remove(&key);
        let (reached, go) = server.pause("initialize", served("initialize"));
        let calling = own_call(&hub, &key, &plan);
        within("opening", reached.notified()).await;
        assert_eq!(hub.remote_sessions(), 1);
        hub.forget_remote_sign_in(&plan.token_key);
        assert_eq!(hub.remote_sessions(), 0, "its sign-in let go, the hub's own go too");
        go.notify_one();
        let answer = within("gone", calling).await.unwrap();
        assert_eq!(answer.unwrap_err(), OWN_SESSION_GONE);
        assert_eq!((server.started("tools/list").len(), server.started("tools/call").len(), hub.remote_sessions()), (0, 0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server taken from a thread ends its harness's sessions with it,
    /// never the one the hub is making a call of its own in (the stop of
    /// what the thread left running there).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_revoke_never_ends_the_hubs_own_session_under_its_call() {
        let (dir, hub, server, plan, key, node, _sent) = flaky("mcp-proxy-own-revoke").await;
        hub.set_remote_list_attempt_timeout(Duration::from_secs(60));
        hub.state().remote.remove(&key);
        server.serves(&OPENING);
        let (reached, go) = server.pause("tools/list", served("tools/list"));
        server.serves(&["tools/call"]);
        let calling = own_call(&hub, &key, &plan);
        within("listing", reached.notified()).await;
        let own = hub.state().remote.keys().next().cloned().expect("its own");
        // A harness's session with the very same server.
        let harness: SessionKey = (own.0.clone(), own.1.clone(), Some("s-2".into()));
        hub.state().remote.insert(harness.clone(), RemoteBound { caller: node.clone(), last: Instant::now(), plan: plan.clone(), mcp_session: Some("srv-2".into()), protocol: None, tools: None, initialized: None, hub_owned: false });
        // Given to its turn, and not (or no longer) its thread's to use.
        hub.state().note_given((node.clone(), own.0.clone()), Given { runtime: EffectiveRuntime::Node { node: node.clone() }, servers: vec![own.1.clone()], turn: None });
        hub.revoke(None).await;
        {
            let state = hub.state();
            assert!(state.given.get(&(node.clone(), own.0.clone())).is_none_or(|given| given.servers.is_empty()), "taken from it");
            assert!(!state.remote.contains_key(&harness), "the harness's ended");
            assert!(state.remote.contains_key(&own), "the hub's own stands");
        }
        go.notify_one();
        let answer = within("answered", calling).await.unwrap();
        assert!(said_ok(&answer), "{answer:?}");
        assert_eq!(hub.remote_sessions(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M2: a tool call is never sent twice, whatever befalls it: one that
    /// stalls is waited on to its call's own time (never cut at a list
    /// attempt's), one answered `503` refused at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_tool_call_is_never_sent_twice() {
        let (dir, hub, server, plan, key, node, _sent) = flaky("mcp-proxy-call-once").await;
        hub.state().remote.get_mut(&key).unwrap().tools = Some(Arc::new(vec![serde_json::json!({ "name": "query", "annotations": { "readOnlyHint": true } })]));
        server.then("tools/call", Step::Answer(Duration::ZERO, 503, String::new()));
        server.then("tools/call", Step::Answer(Duration::ZERO, 200, serde_json::json!({ "jsonrpc": "2.0", "id": 7, "result": { "content": [] } }).to_string()));
        let got = hub.remote_exchange(&key, &plan, &call(7, "query"), &node).await;
        assert!(matches!(got, Exchanged::Refused((MCP_HOST_OFFLINE, REMOTE_AWAY))), "{got:?}");
        assert_eq!(server.started("tools/call").len(), 1, "a 503 call never sent again");

        // Slower than a list's attempt (300 ms), inside its call's budget:
        // answered, once.
        server.steps.lock().unwrap().clear();
        server.then("tools/call", Step::Answer(Duration::from_millis(700), 200, serde_json::json!({ "jsonrpc": "2.0", "id": 8, "result": { "content": [] } }).to_string()));
        let got = hub.remote_exchange(&key, &plan, &call(8, "query"), &node).await;
        assert!(matches!(got, Exchanged::Answer(_)), "{got:?}");
        assert_eq!(server.started("tools/call").len(), 2, "once each");

        // Hanging: its run ends at its call's budget, never sent twice.
        hub.call_budget_ms.store(800, Ordering::Relaxed);
        server.then("tools/call", Step::Hang);
        let at = Instant::now();
        let got = tokio::time::timeout(hub.remote_budget(&call(9, "query")), hub.remote_exchange(&key, &plan, &call(9, "query"), &node)).await;
        assert!(got.is_err(), "held to the call's own time");
        assert!(at.elapsed() >= Duration::from_millis(700), "{:?}", at.elapsed());
        assert_eq!(server.started("tools/call").len(), 3, "never sent twice");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M2: what a hosted server's message is given as a whole: an
    /// `initialize` its handshake's time (what its calling node waits),
    /// `notifications/initialized` a list attempt's, anything else the call
    /// budget; never more than the budget.
    #[tokio::test]
    async fn an_initialize_and_its_notification_are_held_to_their_own_time() {
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-remote-budget");
        let (record, _owner, _node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let hub = McpHub::new(record, keys, Outbox::default(), transcripts);
        let init = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let initialized = serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert_eq!(hub.remote_budget(&init), Duration::from_millis(pill_proto::MCP_PROXY_INIT_TIMEOUT_MS));
        assert_eq!(hub.remote_budget(&initialized), REMOTE_LIST_ATTEMPT_TIMEOUT);
        assert_eq!(hub.remote_budget(&list_of(2)), Duration::from_millis(MCP_PROXY_CALL_TIMEOUT_MS));
        assert_eq!(hub.remote_budget(&call(3, "query")), Duration::from_millis(MCP_PROXY_CALL_TIMEOUT_MS));
        hub.call_budget_ms.store(1_000, Ordering::Relaxed);
        for message in [&init, &initialized, &list_of(2)] {
            assert_eq!(hub.remote_budget(message), Duration::from_secs(1), "never past the budget: {message}");
        }
        assert!(REMOTE_LIST_ATTEMPT_TIMEOUT * 2 + REMOTE_LIST_RETRY_BACKOFF < Duration::from_secs(30), "inside a harness's own wait for a list");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn proxied(call_id: &str, key: &SessionKey, message: serde_json::Value) -> McpProxyReq {
        let expects_reply = message.get("id").is_some();
        McpProxyReq { call_id: call_id.into(), thread: key.0.clone(), server: key.1.clone(), session_id: key.2.clone(), message, expects_reply }
    }

    async fn reply_to(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, call_id: &str) -> McpProxyReply {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(crate::outbox::Out::Frame(text)) = sent.recv().await {
                    if let Ok(HubFrame::McpProxyReply(reply)) = serde_json::from_str::<HubFrame>(&text) {
                        if reply.call_id == call_id {
                            return reply;
                        }
                    }
                }
            }
        })
        .await
        .expect("replied")
    }

    /// M3: a session's `tools/list` admitted right behind its
    /// `notifications/initialized` reaches the server only once that
    /// notification has ended; one that hangs holds it only the barrier's
    /// cap, and is itself ended at a list attempt's time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_list_waits_for_its_sessions_initialized_notification() {
        let (dir, hub, server, _plan, key, node, mut sent) = flaky("mcp-proxy-initialized-barrier").await;
        hub.set_remote_list_attempt_timeout(Duration::from_secs(5));
        let plan = hub.state().remote.get(&key).unwrap().plan.clone();
        server.then("notifications/initialized", Step::Answer(Duration::from_millis(400), 202, String::new()));
        server.then("tools/list", Step::Answer(Duration::ZERO, 200, listed(2)));
        hub.forward_remote(&node, proxied("n-1", &key, serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })), plan.clone(), NO_TURN, None).unwrap();
        hub.forward_remote(&node, proxied("c-2", &key, list_of(2)), plan.clone(), NO_TURN, None).unwrap();
        let reply = reply_to(&mut sent, "c-2").await;
        assert_eq!(reply.message.as_ref().unwrap()["result"]["tools"][0]["name"], "query", "{reply:?}");
        let (notified, listed_at) = (server.ended("notifications/initialized")[0], server.started("tools/list")[0]);
        assert!(listed_at >= notified, "the list went only after the notification ended");
        assert!(hub.state().remote.get(&key).unwrap().initialized.is_none(), "an ended barrier is forgotten");

        // A notification that hangs: the list waits the cap alone.
        hub.set_remote_initialized_wait(Duration::from_millis(300));
        hub.set_remote_list_attempt_timeout(Duration::from_millis(1_500));
        server.then("notifications/initialized", Step::Hang);
        server.then("tools/list", Step::Answer(Duration::ZERO, 200, listed(3)));
        let at = Instant::now();
        hub.forward_remote(&node, proxied("n-3", &key, serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })), plan.clone(), NO_TURN, None).unwrap();
        hub.forward_remote(&node, proxied("c-3", &key, list_of(3)), plan.clone(), NO_TURN, None).unwrap();
        let reply = reply_to(&mut sent, "c-3").await;
        assert!(reply.message.as_ref().is_some_and(|answer| answer.get("result").is_some()), "{reply:?}");
        let waited = *server.started("tools/list").last().unwrap() - at;
        assert!(waited >= Duration::from_millis(250) && waited < Duration::from_millis(1_200), "the cap alone: {waited:?}");
        // The hung notification is ended at its own time (a list
        // attempt's), its slot let go and its barrier with it.
        tokio::time::timeout(Duration::from_secs(5), async {
            while !hub.state().remote_calls.is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the hung notification ended at its own time");
        assert!(at.elapsed() < Duration::from_secs(3), "{:?}", at.elapsed());
        assert!(hub.state().remote.get(&key).unwrap().initialized.is_none(), "forgotten once waited on to its cap (m4): never waited on again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M4: a hosted server's failure is logged by its Integration, a known
    /// method, its attempt, whether it is tried again, its time and a fixed
    /// word: never its address, a header, a token or what it carried.
    #[test]
    fn a_remote_failure_is_logged_with_nothing_it_carried() {
        let secret = serde_json::json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list", "params": { "cursor": "sk_live_SECRET" } });
        let first = remote_failure_line("better-stack", &secret, Some(1), true, Duration::from_millis(10_004), crate::remote_mcp::PostFailure::of("https://mcp.betterstack.com/mcp?token=abc did not answer within 10 s").kind());
        assert_eq!(first, "pill-hub: remote_mcp failed: integration=better-stack method=tools/list attempt=1 retrying=true elapsed_ms=10004 kind=timeout");
        let odd = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "Bearer sk_live_SECRET https://evil.example/" });
        let second = remote_failure_line("better stack\n?token=x", &odd, None, false, Duration::from_millis(5), "timeout");
        assert_eq!(second, "pill-hub: remote_mcp failed: integration=betterstacktokenx method=other attempt=call retrying=false elapsed_ms=5 kind=timeout");
        assert_eq!(logged_method(&serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": {} })), "response");
        assert_eq!(crate::remote_mcp::PostFailure::of(LIST_ATTEMPT_TIMED_OUT), crate::remote_mcp::PostFailure::Timeout, "a list attempt's timeout is tried again");
        for line in [&first, &second] {
            assert!(!line.contains("SECRET") && !line.contains("https://") && !line.contains('?'), "{line}");
        }
    }

    /// P1-1: on the production path (`take_req`, each message checked on a
    /// task of its own against the record), a session's `tools/list` sent
    /// right behind its `notifications/initialized` reaches the server only
    /// once that notification has ended, every time, however the two
    /// messages' checks interleave.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn through_take_req_a_list_never_overtakes_its_initialized_notification() {
        use pill_proto::{Actor, Command, Envelope, Output};
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-initialized-take-req");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys.clone(), outbox, transcripts);
        hub.call_budget_ms.store(5_000, Ordering::Relaxed);
        hub.set_remote_list_attempt_timeout(Duration::from_secs(2));
        let server = Arc::new(Flaky::default());
        hub.set_remote_transport(server.clone());
        let me = Actor::Member { member: owner };
        let apply = |id: &str, command: serde_json::Value| {
            let (record, me, id) = (record.clone(), me.clone(), id.to_owned());
            async move {
                let command: Command = serde_json::from_value(command).unwrap();
                record.apply(Envelope::new(id, me, command)).await.unwrap().output
            }
        };
        let Output::Created { row: project } = apply("p-1", serde_json::json!({ "name": "project.create", "args": { "name": "Ops" } })).await else { panic!("no project") };
        let Output::Created { row: thread } = apply("t-1", serde_json::json!({ "name": "thread.create", "args": { "title": "logs", "project": project.id } })).await else { panic!("no thread") };
        let thread: ThreadId = thread.id.parse().unwrap();
        apply("c-1", serde_json::json!({ "name": "integration.connect", "args": { "integration_id": "better-stack" } })).await;
        apply("a-1", serde_json::json!({ "name": "integration.set_access", "args": { "place": { "kind": "project", "project": project.id }, "integration_id": "better-stack", "all_profiles": true, "max_capability_tier": "read_only" } })).await;
        // Signed in, for every profile the connection has (or none).
        let profiles: Vec<String> = record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().filter(|p| p.integration_id == "better-stack").map(|p| p.id.to_string()).collect();
        let mut kept = signed_in("at-1");
        kept.resource = "https://mcp.betterstack.com".into();
        let store = RemoteMcpTokenStore::new(keys);
        store.save(&crate::remote_mcp::token_key("better-stack", None), &kept, now_ms()).unwrap();
        for profile in &profiles {
            store.save(&crate::remote_mcp::token_key("better-stack", Some(profile)), &kept, now_ms()).unwrap();
        }
        // The thread's turn was given its servers on this node.
        let row = record.read({
            let thread = thread.clone();
            move |store| store.find::<Thread>(thread.as_str())
        })
        .await
        .unwrap()
        .unwrap();
        let runtime = EffectiveRuntime::Node { node: node.clone() };
        let resolved = hub.resolve_turn(&row, Some(&runtime), &node, false).await.unwrap();
        let better_stack = resolved.iter().find(|s| s.name.contains("better-stack") || s.name.contains("better_stack")).unwrap_or_else(|| panic!("better-stack given: {:?}", resolved.iter().map(|s| &s.name).collect::<Vec<_>>())).id.clone();
        hub.state().note_given((node.clone(), thread.clone()), Given { runtime, servers: resolved.iter().map(|s| s.id.clone()).collect(), turn: None });
        let key: SessionKey = (thread.clone(), better_stack.clone(), Some("s-1".into()));
        let req = |call_id: &str, message: serde_json::Value| McpProxyReq { call_id: call_id.into(), thread: thread.clone(), server: better_stack.clone(), session_id: key.2.clone(), message, expects_reply: true };

        // The session opened as a harness opens it.
        let init = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2025-11-25", "capabilities": {}, "serverInfo": { "name": "better-stack" } } });
        server.then("initialize", Step::Answer(Duration::ZERO, 200, init.to_string()));
        hub.take_req(&node, req("i-1", serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} })));
        let opened = reply_to(&mut sent, "i-1").await;
        assert!(opened.error.is_none(), "{opened:?}");

        for round in 0..20u64 {
            let id = 100 + round;
            server.then("notifications/initialized", Step::Answer(Duration::from_millis(150), 202, String::new()));
            server.then("tools/list", Step::Answer(Duration::ZERO, 200, listed(id)));
            hub.take_req(&node, req(&format!("n-{round}"), serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })));
            hub.take_req(&node, req(&format!("l-{round}"), list_of(id)));
            let reply = reply_to(&mut sent, &format!("l-{round}")).await;
            assert_eq!(reply.message.as_ref().and_then(|m| m.pointer("/result/tools/0/name")).and_then(serde_json::Value::as_str), Some("query"), "round {round}: {reply:?}");
            let notified = *server.ended("notifications/initialized").last().expect("the notification reached the server");
            let listed_at = *server.started("tools/list").last().unwrap();
            assert!(listed_at >= notified, "round {round}: the list overtook its notification");
        }
        assert_eq!(server.ended("notifications/initialized").len(), 20);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------- a View's MCP adapter (F3 follow-up)

    fn view_tools(schema: serde_json::Value) -> serde_json::Value {
        serde_json::json!({ "tools": [
            { "name": "list_items", "annotations": { "readOnlyHint": true }, "inputSchema": schema },
            { "name": "update_item", "inputSchema": { "type": "object", "properties": { "id": { "type": "string" } } } }
        ] })
    }

    fn list_schema() -> serde_json::Value {
        serde_json::json!({ "type": "object", "properties": { "limit": { "type": "integer" } } })
    }

    fn view_call(tool: &str, writes: bool, tier: CapabilityTier, host: Option<NodeId>) -> ViewMcpCall {
        let schema = if tool == "list_items" { list_schema() } else { serde_json::json!({ "type": "object", "properties": { "id": { "type": "string" } } }) };
        let conflict: pill_plugin::integration::AdapterConflictMatch = serde_json::from_value(serde_json::json!({ "error_codes": [-32009] })).unwrap();
        ViewMcpCall {
            integration: "coingecko".into(),
            profile: None,
            connection_id: "con_01ARZ3NDEKTSV4RRFFQ69G5F01".into(),
            host,
            server: "default".into(),
            tool: tool.into(),
            args: serde_json::json!({ "limit": 500 }).as_object().unwrap().clone(),
            tool_schema_sha256: pill_plugin::integration::canonical_sha256(&schema),
            tier,
            writes,
            conflict: writes.then_some(conflict),
        }
    }

    fn open_plan(tier: CapabilityTier) -> RemotePlan {
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        RemotePlan { integration: "coingecko".into(), server_name: None, url: REMOTE.into(), headers: split(), token_key: crate::remote_mcp::token_key("coingecko", None), tier, auth, tool_most: usize::MAX }
    }

    fn bodies(script: &Script) -> Vec<serde_json::Value> {
        script.seen().iter().filter(|r| r.method == "POST" && r.url == REMOTE).filter_map(|r| serde_json::from_slice(&r.body).ok()).collect()
    }

    fn calls_sent(script: &Script) -> usize {
        bodies(script).iter().filter(|b| b["method"] == "tools/call").count()
    }

    fn opened(script: &Script) {
        let init = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-open", "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "cg" } } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json"), ("mcp-session-id", "srv-v1")], init.to_string());
        script.on("POST", REMOTE, 202, &[], String::new());
    }

    /// A View's hosted call opens a session of its own advertising no
    /// capability (so no elicitation), lists the tools, calls the pinned
    /// one at the View's level, strips `_meta`, and ends its session on the
    /// server; a drifted schema, or a tool beyond the level, calls nothing.
    #[tokio::test]
    async fn a_views_hosted_call_is_its_own_session_pinned_and_held_to_its_level() {
        let (hub, _node, _sent, dir) = a_hub("view-remote").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        opened(&script);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-list-0", "result": view_tools(list_schema()) }).to_string());
        let result = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-call", "result": { "structuredContent": { "items": [] }, "content": [{ "type": "text", "text": "{}", "_meta": { "token": "single-use" } }], "_meta": { "y": 1 } } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], result.to_string());
        let got = hub.view_remote_call(open_plan(CapabilityTier::ReadOnly), &view_call("list_items", false, CapabilityTier::ReadOnly, None)).await.expect("called");
        assert!(!got.to_string().contains("_meta") && got["structuredContent"]["items"] == serde_json::json!([]), "{got}");
        let sent = bodies(&script);
        let methods: Vec<&str> = sent.iter().filter_map(|b| b["method"].as_str()).collect();
        assert_eq!(methods, ["initialize", "notifications/initialized", "tools/list", "tools/call"]);
        assert_eq!(sent[0]["params"]["capabilities"], serde_json::json!({}), "no elicitation advertised");
        assert_eq!(sent[3]["params"], serde_json::json!({ "name": "list_items", "arguments": { "limit": 500 } }));
        let later = script.seen().into_iter().filter(|r| r.method == "POST").nth(2).unwrap();
        assert_eq!(later.header("mcp-session-id"), Some("srv-v1"), "within its own session");
        tokio::time::timeout(Duration::from_secs(5), async {
            while !script.seen().iter().any(|r| r.method == "DELETE" && r.header("mcp-session-id") == Some("srv-v1")) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("its session ended on the server");
        assert_eq!(hub.remote_sessions(), 0, "never a thread's session");
        assert!(script.seen().iter().all(|r| r.header("x-split-writes") == Some("true")), "its fixed header on every request, its end among them");

        // The schema drifted since it was approved: never called.
        let calls = calls_sent(&script);
        opened(&script);
        let drifted = serde_json::json!({ "type": "object", "properties": { "limit": { "type": "integer" }, "delete_all": { "type": "boolean" } } });
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-list-0", "result": view_tools(drifted) }).to_string());
        let refused = hub.view_remote_call(open_plan(CapabilityTier::ReadOnly), &view_call("list_items", false, CapabilityTier::ReadOnly, None)).await;
        assert_eq!(refused, Err(ViewMcpError::NotRun));
        assert_eq!(calls_sent(&script), calls, "nothing called");

        // A tool beyond the View's level (a write at Read-only): never called.
        let calls = calls_sent(&script);
        opened(&script);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-list-0", "result": view_tools(list_schema()) }).to_string());
        let refused = hub.view_remote_call(open_plan(CapabilityTier::ReadOnly), &view_call("update_item", true, CapabilityTier::ReadOnly, None)).await;
        assert_eq!(refused, Err(ViewMcpError::NotRun));
        assert_eq!(calls_sent(&script), calls, "nothing called");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hosted server's elicitation in a View's call is declined at once,
    /// no Inbox Ask raised, and its word never taken (a write: unknown); a
    /// stale write the server refuses as its adapter says is a conflict.
    #[tokio::test]
    async fn a_views_hosted_call_declines_an_elicitation_and_says_a_lost_compare_and_set() {
        let (hub, _node, _sent, dir) = a_hub("view-elicit").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        opened(&script);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-list-0", "result": view_tools(list_schema()) }).to_string());
        let asking = serde_json::json!({ "jsonrpc": "2.0", "id": "e1", "method": "elicitation/create", "params": { "message": "Confirm?", "requestedSchema": { "type": "object", "properties": {} } } });
        let answered = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-call", "result": { "structuredContent": { "id": "x" } } });
        script.on("POST", REMOTE, 200, &[("content-type", "text/event-stream")], format!("data: {asking}\n\ndata: {answered}\n\n"));
        script.on("POST", REMOTE, 202, &[], String::new());
        let got = hub.view_remote_call(open_plan(CapabilityTier::Standard), &view_call("update_item", true, CapabilityTier::Standard, None)).await;
        assert_eq!(got, Err(ViewMcpError::Ambiguous), "a write in flight: never taken as done");
        let declined = bodies(&script).into_iter().find(|b| b["id"] == "e1").expect("answered");
        assert_eq!(declined["result"], serde_json::json!({ "action": "decline" }));
        let asks = hub.record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap();
        assert!(asks.is_empty(), "no Inbox Ask: {asks:?}");

        // Refused as stale, by its error code: a conflict, not unknown.
        let calls = calls_sent(&script);
        opened(&script);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-list-0", "result": view_tools(list_schema()) }).to_string());
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-call", "error": { "code": -32009, "message": "etag mismatch" } }).to_string());
        let got = hub.view_remote_call(open_plan(CapabilityTier::Standard), &view_call("update_item", true, CapabilityTier::Standard, None)).await;
        assert_eq!(got, Err(ViewMcpError::Conflict));
        assert_eq!(calls_sent(&script), calls + 1, "called once, never again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 4 P2-1: a write's call that may have reached its server (the
    /// line never answered) is unknown, never released to run again; a
    /// definite refusal (`400`) never ran; `429` waits.
    #[tokio::test]
    async fn a_views_hosted_write_reads_a_failed_send_as_lost_unless_refused_outright() {
        let (hub, _node, _sent, dir) = a_hub("view-write-failures").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let listed = serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-list-0", "result": view_tools(list_schema()) }).to_string();
        let write = view_call("update_item", true, CapabilityTier::Standard, None);
        for (how, want) in [("unreachable", ViewMcpError::Ambiguous), ("400", ViewMcpError::NotRun), ("429", ViewMcpError::RateLimited), ("500", ViewMcpError::Ambiguous)] {
            opened(&script);
            script.on("POST", REMOTE, 200, &[("content-type", "application/json")], listed.clone());
            match how {
                "unreachable" => script.fail_on("POST", REMOTE, &format!("{REMOTE} could not be reached")),
                status => script.on("POST", REMOTE, status.parse().unwrap(), &[], String::new()),
            }
            let calls = calls_sent(&script);
            let got = hub.view_remote_call(open_plan(CapabilityTier::Standard), &write).await;
            assert_eq!(got, Err(want), "{how}");
            assert_eq!(calls_sent(&script), calls + 1, "{how}: sent once, never again");
        }
        // A read's unreachable server simply never ran.
        opened(&script);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], listed.clone());
        script.fail_on("POST", REMOTE, &format!("{REMOTE} could not be reached"));
        assert_eq!(hub.view_remote_call(open_plan(CapabilityTier::ReadOnly), &view_call("list_items", false, CapabilityTier::ReadOnly, None)).await, Err(ViewMcpError::NotRun));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 4 M12: a call refused its sign-in is renewed once and held to
    /// the renewed sign-in's policy before it goes again: renewed to more
    /// than a Read-only grant's scopes, it never goes again.
    #[tokio::test]
    async fn a_views_call_renewed_beyond_its_level_is_never_sent_again() {
        let (hub, _node, _sent, dir) = a_hub("view-renew").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let auth = crate::integrations::RemoteMcpAuth { signs_in: true, enforcement: ReadOnlyEnforcement::OauthScopes, read_only_scopes: vec!["read".into()], require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "coingecko".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("coingecko", None), tier: CapabilityTier::ReadOnly, auth, tool_most: usize::MAX };
        RemoteMcpTokenStore::new(hub.keys.clone()).save(&plan.token_key, &signed_in("at-1"), now_ms()).unwrap();
        opened(&script);
        script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": "pill-view-list-0", "result": view_tools(list_schema()) }).to_string());
        script.on("POST", REMOTE, 401, &[("www-authenticate", "Bearer error=\"invalid_token\"")], String::new());
        script.on("POST", TOKENS_AT, 200, &[("content-type", "application/json")], serde_json::json!({ "access_token": "at-2", "token_type": "Bearer", "expires_in": 3600, "refresh_token": "rt-2", "scope": "read write" }).to_string());
        let got = hub.view_remote_call(plan, &view_call("list_items", false, CapabilityTier::ReadOnly, None)).await;
        assert_eq!(got, Err(ViewMcpError::NotRun));
        assert!(script.seen().iter().any(|r| r.url == TOKENS_AT), "renewed");
        assert_eq!(calls_sent(&script), 1, "refused under the renewed sign-in: never sent again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 4 P2-2: a session that opens and lists past its part of the
    /// call's time calls nothing (a slow server paging its tools forever).
    #[tokio::test]
    async fn a_views_call_whose_session_lists_past_its_time_calls_nothing() {
        let (hub, _node, _sent, dir) = a_hub("view-slow-pager").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        hub.set_view_budget(Duration::from_secs(2), Duration::from_millis(250));
        *script.delay.lock().unwrap() = Some(Duration::from_millis(100));
        opened(&script);
        for page in 0..HYDRATE_PAGES_MOST {
            let mut tools = view_tools(list_schema());
            tools["nextCursor"] = serde_json::json!(format!("c{page}"));
            script.on("POST", REMOTE, 200, &[("content-type", "application/json")], serde_json::json!({ "jsonrpc": "2.0", "id": format!("pill-view-list-{page}"), "result": tools }).to_string());
        }
        let started = Instant::now();
        let got = hub.view_remote_call(open_plan(CapabilityTier::ReadOnly), &view_call("list_items", false, CapabilityTier::ReadOnly, None)).await;
        assert_eq!(got, Err(ViewMcpError::NotRun));
        assert_eq!(calls_sent(&script), 0, "nothing called");
        assert!(started.elapsed() < Duration::from_secs(2), "given up at its part of the time: {:?}", started.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Step 4b R2-P2-1: a View's call that stops waiting on a slow token
    /// endpoint calls nothing, at once, and never cuts the renewal short:
    /// it goes on, and the refresh token the server rotated is kept.
    #[tokio::test]
    async fn a_views_call_that_stops_waiting_on_a_renewal_never_loses_a_rotated_refresh_token() {
        let (hub, _node, _sent, dir) = a_hub("view-renew-slow").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(Arc::new(SlowTokens { script: script.clone(), delay: Duration::from_millis(600) }));
        hub.set_view_budget(Duration::from_millis(400), Duration::from_millis(150));
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let auth = crate::integrations::RemoteMcpAuth { signs_in: true, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = RemotePlan { integration: "better-stack".into(), server_name: None, url: REMOTE.into(), headers: BTreeMap::new(), token_key: crate::remote_mcp::token_key("better-stack", None), tier: CapabilityTier::ReadOnly, auth, tool_most: usize::MAX };
        store.save(&plan.token_key, &RemoteMcpTokens { expires_at_ms: Some(now_ms() + 1_000), ..signed_in("at-old") }, now_ms()).unwrap();
        script.on("POST", TOKENS_AT, 200, &[("content-type", "application/json")], serde_json::json!({ "access_token": "at-new", "refresh_token": "rt-rotated", "token_type": "Bearer", "expires_in": 3600 }).to_string());
        let started = Instant::now();
        let got = hub.view_remote_call(plan.clone(), &view_call("list_items", false, CapabilityTier::ReadOnly, None)).await;
        assert_eq!(got, Err(ViewMcpError::NotRun));
        assert!(started.elapsed() < Duration::from_millis(500), "given up at its part of the time: {:?}", started.elapsed());
        assert!(!script.seen().iter().any(|r| r.url == REMOTE), "nothing sent to the server");
        // The renewal went on to its end and kept what the server rotated.
        let mut kept = None;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let now = store.load(&plan.token_key).unwrap().0;
            if now.refresh_token.as_deref() == Some("rt-rotated") {
                kept = Some(now);
                break;
            }
        }
        let kept = kept.expect("the rotated refresh token is kept");
        assert_eq!(kept.access_token, "at-new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_views_failed_send_reads_by_whether_it_writes() {
        use crate::remote_mcp::PostFailure as F;
        for (failure, read, write) in [
            (F::Status(400), ViewPost::NotSent, ViewPost::NotSent),
            (F::Status(429), ViewPost::RateLimited, ViewPost::RateLimited),
            (F::Tls, ViewPost::NotSent, ViewPost::NotSent),
            (F::Connect, ViewPost::NotSent, ViewPost::Lost),
            (F::Refused, ViewPost::NotSent, ViewPost::Lost),
            (F::Timeout, ViewPost::Lost, ViewPost::Lost),
            (F::Transport, ViewPost::Lost, ViewPost::Lost),
            (F::Body, ViewPost::Lost, ViewPost::Lost),
            (F::Status(503), ViewPost::Lost, ViewPost::Lost),
        ] {
            assert_eq!((view_post_failure(failure, false), view_post_failure(failure, true)), (read, write), "{failure:?}");
        }
    }

    /// The next request a host was sent, past anything else.
    async fn next_req(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> HubFrame {
        loop {
            let item = tokio::time::timeout(Duration::from_secs(5), sent.recv()).await.expect("a frame in time").expect("the line open");
            if let crate::outbox::Out::Frame(text) = item {
                if let Ok(frame) = serde_json::from_str::<HubFrame>(&text) {
                    if matches!(frame, HubFrame::McpProxyReq(_) | HubFrame::McpProxyClose(_)) {
                        return frame;
                    }
                }
            }
        }
    }

    /// A View's call of a `stdio_mcp` server whose level pins its own
    /// switches opens that level's server; any other level, the shared one.
    #[tokio::test]
    async fn a_views_stdio_call_runs_the_server_its_level_has() {
        let (hub, node, mut sent, dir) = a_hub("view-tier").await;
        hub.state().speaks.insert(node.clone(), LinkSpeaks { sandbox: false, runs_once: false, egress_cidrs: false, secret_env_helper: false, conn: 1, ready: true });
        let con = "con_01ARZ3NDEKTSV4RRFFQ69G5F01";
        for (tier, server) in [(CapabilityTier::ReadOnly, integration_tier_server_id("microsoft-365", con, CapabilityTier::ReadOnly)), (CapabilityTier::Standard, integration_server_id("microsoft-365", con))] {
            let mut call = view_call("list_items", false, tier, Some(node.clone()));
            call.integration = "microsoft-365".into();
            let calling = {
                let hub = hub.clone();
                tokio::spawn(async move { hub.view_adapter_call(call).await })
            };
            let HubFrame::McpProxyReq(req) = next_req(&mut sent).await else { panic!("no request") };
            assert_eq!((req.message["method"].as_str(), &req.server), (Some("initialize"), &server), "{tier:?}");
            hub.take_reply(&node, McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: Some(serde_json::json!({ "jsonrpc": "2.0", "id": req.message["id"], "error": { "code": -1, "message": "no" } })), error: None });
            assert_eq!(calling.await.unwrap(), Err(ViewMcpError::NotRun));
            let HubFrame::McpProxyClose(close) = next_req(&mut sent).await else { panic!("not closed") };
            assert_eq!(close.server, server, "{tier:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A View's `stdio_mcp` call runs in a session of its own on the host
    /// (no capability advertised), its tool pinned; the server's
    /// elicitation is declined at once (no Inbox Ask), its word never
    /// taken, and the session is closed on its host as the call ends.
    #[tokio::test]
    async fn a_views_stdio_call_is_its_own_session_on_its_host_and_declines_an_elicitation() {
        let (hub, node, mut sent, dir) = a_hub("view-host").await;
        hub.state().speaks.insert(node.clone(), LinkSpeaks { sandbox: false, runs_once: false, egress_cidrs: false, secret_env_helper: false, conn: 1, ready: true });
        let mut call = view_call("update_item", true, CapabilityTier::Standard, Some(node.clone()));
        call.integration = "openscad".into();
        let calling = {
            let hub = hub.clone();
            tokio::spawn(async move { hub.view_adapter_call(call).await })
        };
        let mut session = None;
        loop {
            let HubFrame::McpProxyReq(req) = next_req(&mut sent).await else { panic!("closed early") };
            assert_eq!(req.server, integration_server_id("openscad", "con_01ARZ3NDEKTSV4RRFFQ69G5F01"));
            assert_eq!(req.thread, view_thread(), "never a thread's");
            session.get_or_insert_with(|| req.session_id.clone());
            assert_eq!(Some(&req.session_id), session.as_ref(), "one session");
            let method = req.message["method"].as_str().unwrap_or_default().to_owned();
            let answer = match method.as_str() {
                "initialize" => {
                    assert_eq!(req.message["params"]["capabilities"], serde_json::json!({}), "no elicitation advertised");
                    serde_json::json!({ "jsonrpc": "2.0", "id": req.message["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {} } })
                }
                "notifications/initialized" => continue,
                "tools/list" => serde_json::json!({ "jsonrpc": "2.0", "id": req.message["id"], "result": view_tools(list_schema()) }),
                "tools/call" => {
                    // The server asks the member something: declined unasked.
                    let asking = serde_json::json!({ "jsonrpc": "2.0", "id": "e9", "method": "elicitation/create", "params": { "message": "Sure?" } });
                    hub.take_notice(&node, McpProxyServerNotice { thread: req.thread.clone(), server: req.server.clone(), session_id: req.session_id.clone(), message: asking });
                    let HubFrame::McpProxyReq(declined) = next_req(&mut sent).await else { panic!("no decline") };
                    assert_eq!((declined.expects_reply, declined.message["id"].clone(), declined.message["result"].clone()), (false, serde_json::json!("e9"), serde_json::json!({ "action": "decline" })));
                    let answer = serde_json::json!({ "jsonrpc": "2.0", "id": req.message["id"], "result": { "structuredContent": { "id": "x" } } });
                    hub.take_reply(&node, McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: Some(answer), error: None });
                    break;
                }
                other => panic!("unexpected {other}"),
            };
            hub.take_reply(&node, McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: Some(answer), error: None });
        }
        let got = tokio::time::timeout(Duration::from_secs(5), calling).await.unwrap().unwrap();
        assert_eq!(got, Err(ViewMcpError::Ambiguous), "elicited: its word never taken");
        let HubFrame::McpProxyClose(close) = next_req(&mut sent).await else { panic!("not closed") };
        assert_eq!((close.thread, close.session_id), (view_thread(), session.flatten()));
        assert!(hub.state().view_sessions.is_empty());
        let asks = hub.record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap();
        assert!(asks.is_empty(), "no Inbox Ask: {asks:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tools_schema_is_pinned_whole_and_once() {
        let tools = view_tools(list_schema())["tools"].as_array().unwrap().clone();
        let pin = pill_plugin::integration::canonical_sha256(&list_schema());
        assert!(schema_pinned(&tools, "list_items", &pin));
        // Keys in another order are the same schema.
        let reordered = serde_json::json!({ "properties": { "limit": { "type": "integer" } }, "type": "object" });
        assert!(schema_pinned(&tools, "list_items", &pill_plugin::integration::canonical_sha256(&reordered)));
        assert!(!schema_pinned(&tools, "list_items", &format!("sha256:{}", "0".repeat(64))));
        assert!(!schema_pinned(&tools, "missing", &pin));
        let mut twice = tools.clone();
        twice.push(tools[0].clone());
        assert!(!schema_pinned(&twice, "list_items", &pin), "listed twice: refused");
        let no_schema = vec![serde_json::json!({ "name": "list_items" })];
        assert!(!schema_pinned(&no_schema, "list_items", &pin));
    }

    /// Flighty's one-click sign-in: its server's 401 is an ordinary error
    /// answer, never a JSON-RPC error, so the hub reads the answer's words.
    #[test]
    fn flightys_refused_token_is_read_from_its_error_answer() {
        let answer = |is_error: bool, text: &str| serde_json::json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": is_error, "content": [{ "type": "text", "text": text }] } });
        assert!(auth_rejected(&answer(true, "Flighty API rejected authentication/access (401)")));
        assert!(auth_rejected(&answer(true, "Error executing tool list_flights: Flighty API rejected authentication/access (401)")));
        assert!(auth_rejected(&serde_json::json!({ "jsonrpc": "2.0", "id": 7, "error": { "code": -32000, "message": "Flighty API rejected authentication/access (401)" } })));
        assert!(!auth_rejected(&answer(false, "Flighty API rejected authentication/access (401)")), "an ordinary answer that quotes it");
        assert!(!auth_rejected(&answer(true, "Flighty API answered 503")));
        assert!(!auth_rejected(&answer(true, "Flighty API rejected the request (400)")));
        assert!(!auth_rejected(&serde_json::json!({ "jsonrpc": "2.0", "id": 7, "result": { "content": [] } })));
        assert_eq!(FLIGHTY_SIGN_IN_ENDED, "Flighty rejected this token — reconnect in Settings → Integrations → Flighty to refresh it.");
    }

    /// A watched tool call answered with Flighty's 401 keeps its profile
    /// as signed out once (again only after [`EXPIRED_SAID_EVERY`]); an
    /// unwatched call, or another failure, keeps nothing.
    #[tokio::test]
    async fn a_watched_call_answered_with_a_refused_token_keeps_its_profile_signed_out() {
        let (hub, node, _sent, dir) = a_hub("sign-in-ended").await;
        let host: NodeId = id("nod_", 9);
        let profile: IntegrationProfileId = id("ipf_", 1);
        let refused = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true, "content": [{ "type": "text", "text": "Flighty API rejected authentication/access (401)" }] } });
        let other = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true, "content": [{ "type": "text", "text": "Flighty API answered 503" }] } });
        let call = |hub_id: &str, watch: Option<IntegrationProfileId>| {
            let pending = Pending {
                caller: node.clone(),
                caller_call: format!("c-{hub_id}"),
                thread: id("thr_", 1),
                server: id("mcp_", 1),
                host: host.clone(),
                session_id: Some("s".into()),
                request: Some(serde_json::json!(1)),
                deadline: Instant::now() + Duration::from_secs(600),
                mark: NO_TURN,
                shape: None,
                is_init: false,
                integration: None,
                opened_session: false,
                expiry_watch: watch,
                outward_settle: None,
                started: Instant::now(),
            };
            hub.state().pending.insert(hub_id.into(), pending);
        };
        call("mcp-1", None);
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-1".into(), session_id: Some("s".into()), message: Some(refused.clone()), error: None });
        assert!(hub.state().expired_said.is_empty(), "an unwatched call keeps nothing");
        call("mcp-2", Some(profile.clone()));
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-2".into(), session_id: Some("s".into()), message: Some(other), error: None });
        assert!(hub.state().expired_said.is_empty(), "another failure keeps nothing");
        call("mcp-3", Some(profile.clone()));
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-3".into(), session_id: Some("s".into()), message: Some(refused.clone()), error: None });
        let first = *hub.state().expired_said.get(&profile).expect("kept as signed out");
        call("mcp-4", Some(profile.clone()));
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-4".into(), session_id: Some("s".into()), message: Some(refused), error: None });
        assert_eq!(hub.state().expired_said.get(&profile), Some(&first), "said once per window");
        assert!(hub.state().pending.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 P2-2: a profile signed in anew is said signed out again at
    /// its next refused token (the window cleared), its server's sessions
    /// opened with the old token are ended here and on their host, other
    /// profiles' are kept, and a call still under way is no longer watched.
    #[tokio::test]
    async fn a_profile_signed_in_again_forgets_its_refusal_and_ends_its_sessions() {
        let (hub, node, _sent, dir) = a_hub("signed-in-again").await;
        let host: NodeId = id("nod_", 9);
        let (line, mut at_host) = hub.outbox.line();
        hub.outbox.put(&host, 2, line);
        let (mine, other): (IntegrationProfileId, IntegrationProfileId) = (id("ipf_", 1), id("ipf_", 2));
        let (server, kept) = (integration_server_id("flighty", mine.as_str()), integration_server_id("flighty", other.as_str()));
        let thread: ThreadId = id("thr_", 1);
        {
            let mut state = hub.state();
            state.expired_said.insert(mine.clone(), Instant::now());
            state.expired_said.insert(other.clone(), Instant::now());
            let read_only = integration_tier_server_id("flighty", mine.as_str(), CapabilityTier::ReadOnly);
            for (n, at) in [(1, &server), (2, &read_only), (3, &kept)] {
                let bound = Bound { caller: node.clone(), host: host.clone(), last: Instant::now(), touch: 0, window: Instant::now(), notices: 0, notice_bytes: 0, tools: None };
                state.sessions.insert((thread.clone(), at.clone(), Some(format!("s-{n}"))), bound);
            }
            let pending = Pending { caller: node.clone(), caller_call: "c".into(), thread: thread.clone(), server: server.clone(), host: host.clone(), session_id: Some("s-1".into()), request: Some(serde_json::json!(1)), deadline: Instant::now() + Duration::from_secs(600), mark: NO_TURN, shape: None, is_init: false, integration: None, opened_session: false, expiry_watch: Some(mine.clone()), outward_settle: None, started: Instant::now() };
            state.pending.insert("mcp-late".into(), pending);
        }
        // A bare passing test: the window cleared and the call unwatched,
        // every session kept.
        hub.profile_checked_ok("flighty", &mine);
        {
            let state = hub.state();
            assert!(!state.expired_said.contains_key(&mine) && state.expired_said.contains_key(&other));
            assert_eq!(state.sessions.len(), 3, "a test with no secret changed ends no session");
            assert_eq!(state.pending.get("mcp-late").map(|p| p.expiry_watch.clone()), Some(None));
        }
        assert!(frames(&mut at_host).iter().all(|frame| !matches!(frame, HubFrame::McpProxyClose(_))), "nothing closed on its host");
        hub.state().expired_said.insert(mine.clone(), Instant::now());
        if let Some(pending) = hub.state().pending.get_mut("mcp-late") {
            pending.expiry_watch = Some(mine.clone());
        }
        hub.profile_signed_in_again("flighty", &mine);
        {
            let state = hub.state();
            assert!(!state.expired_said.contains_key(&mine) && state.expired_said.contains_key(&other), "only its own window is cleared");
            let left: Vec<&SessionKey> = state.sessions.keys().collect();
            assert_eq!(left, vec![&(thread.clone(), kept.clone(), Some("s-3".to_owned()))], "its sessions end, another profile's stay");
            assert_eq!(state.pending.get("mcp-late").map(|p| p.expiry_watch.clone()), Some(None), "a call under way is no longer watched");
        }
        let closed: Vec<HubFrame> = frames(&mut at_host).into_iter().filter(|frame| matches!(frame, HubFrame::McpProxyClose(close) if stdio_server_ids("flighty", mine.as_str()).contains(&close.server))).collect();
        assert_eq!(closed.len(), 2, "a level's own server's session too: {closed:?}");
        // The late answer of the old token keeps nothing.
        let refused = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true, "content": [{ "type": "text", "text": "Flighty API rejected authentication/access (401)" }] } });
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-late".into(), session_id: Some("s-1".into()), message: Some(refused), error: None });
        assert!(!hub.state().expired_said.contains_key(&mine));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------- manifest safety notes on a proxied opening

    /// The safety-notes block [`crate::remote_mcp::attach_initialize_safety_notes`]
    /// gives `notes`.
    fn safety_block(notes: &[String]) -> String {
        let lines: Vec<String> = notes.iter().filter_map(|note| pill_proto::mcp_safety_note_line(note)).map(|note| format!("- {note}")).collect();
        format!("{}\n{}", pill_proto::MCP_SAFETY_NOTES_HEADING, lines.join("\n"))
    }

    /// A custom plugin's manifest, `id`, made from Perplexity's (a
    /// `stdio_mcp` server held to reading) with `notes` for its safety
    /// notes.
    fn custom_stdio_manifest(id: &str, notes: &[&str]) -> String {
        let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/perplexity/pill-plugin.json");
        let mut manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
        manifest["id"] = serde_json::json!(id);
        // A program of its own: a custom plugin never links a name a
        // built-in or another plugin runs (#43010's `bin/` guard).
        let program = format!("{}-mcp", id.rsplit('.').next().unwrap_or(id));
        manifest["binary_name"] = serde_json::json!(program);
        manifest["runtime"]["command"] = serde_json::json!(program);
        manifest["tier"] = serde_json::json!("custom");
        manifest["publisher"] = serde_json::json!("Example");
        manifest.as_object_mut().unwrap().remove("built_in");
        manifest["agent_hints"]["safety_notes"] = serde_json::json!(notes);
        manifest.to_string()
    }

    /// A custom plugin kept on `node` as `text` says, in `state`.
    fn kept_custom_plugin(node: &NodeId, id: &str, text: String, state: crate::custom_plugins::CustomPluginState) -> crate::custom_plugins::StoredCustomPlugin {
        use crate::custom_plugins::{sha256_of, CustomPluginState, StoredCustomPlugin};
        StoredCustomPlugin {
            id: id.into(),
            node: node.clone(),
            file: format!("/home/sam/{id}/pill-plugin.json"),
            state,
            from: "file".into(),
            written_by: None,
            manifest_sha256: sha256_of(&text),
            manifest_json: text,
            added_at: 1,
            approved_at: (state == CustomPluginState::Ok).then_some(2),
            icon_svg: None,
        }
    }

    /// A hub over a record with one machine, `node` (hosting servers), and a
    /// thread of a project there: what the relayed tests below share.
    async fn a_hub_with_a_thread(name: &str) -> (Arc<McpHub>, crate::record::Record, pill_proto::Actor, String, ThreadId, NodeId, tokio::sync::mpsc::Receiver<crate::outbox::Out>, std::path::PathBuf) {
        use pill_proto::{Actor, Command, Envelope, Output};
        let dir = crate::nodes::door_tests::scratch(name);
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        hub.state().speaks.insert(node.clone(), LinkSpeaks { sandbox: false, runs_once: false, egress_cidrs: false, secret_env_helper: false, conn: 1, ready: true });
        let me = Actor::Member { member: owner };
        let command: Command = serde_json::from_value(serde_json::json!({ "name": "project.create", "args": { "name": "Docs" } })).unwrap();
        let Output::Created { row: project } = record.apply(Envelope::new("p-1".to_owned(), me.clone(), command)).await.unwrap().output else { panic!("no project") };
        let command: Command = serde_json::from_value(serde_json::json!({ "name": "thread.create", "args": { "title": "research", "project": project.id } })).unwrap();
        let Output::Created { row: thread } = record.apply(Envelope::new("t-1".to_owned(), me.clone(), command)).await.unwrap().output else { panic!("no thread") };
        let thread: ThreadId = thread.id.parse().unwrap();
        (hub, record, me, project.id, thread, node, sent, dir)
    }

    /// `integration` connected on `node`, open to `project`'s threads at
    /// `tier`.
    async fn connected(record: &crate::record::Record, me: &pill_proto::Actor, project: &str, node: &NodeId, integration: &str, tier: &str) {
        use pill_proto::{Command, Envelope};
        for (id, command) in [
            (format!("c-{integration}"), serde_json::json!({ "name": "integration.connect", "args": { "integration_id": integration, "default_node": node } })),
            (format!("a-{integration}"), serde_json::json!({ "name": "integration.set_access", "args": { "place": { "kind": "project", "project": project }, "integration_id": integration, "all_profiles": true, "max_capability_tier": tier } })),
        ] {
            let command: Command = serde_json::from_value(command).unwrap();
            record.apply(Envelope::new(id, me.clone(), command)).await.unwrap();
        }
    }

    async fn thread_row(record: &crate::record::Record, thread: &ThreadId) -> Thread {
        let thread = thread.clone();
        record.read(move |store| store.find::<Thread>(thread.as_str())).await.unwrap().unwrap()
    }

    fn shipped_safety_notes(integration: &str) -> Vec<String> {
        let notes = crate::integrations::catalog().get(integration).expect("shipped").manifest.agent_hints.safety_notes.clone();
        assert!(!notes.is_empty(), "{integration} ships safety notes");
        notes
    }

    /// itm_01MA5Q8VS3VFGH7VV1Q8BZYFMD: a hosted Integration's `initialize`
    /// answer carries its manifest's safety notes in `instructions`: alone
    /// where the server gives none, after the server's own (scrubbed of
    /// its sign-in first) where it does. An error opening, and any answer
    /// but an opening's, carry none.
    #[tokio::test]
    async fn mcp_proxy_a_hosted_initialize_carries_its_manifests_safety_notes() {
        let (hub, node, _sent, dir) = a_hub("remote-safety-notes").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let plan = remote_plan(CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key("better-stack", None));
        store.save(&plan.token_key, &signed_in("at-echoed-0123456789"), now_ms()).unwrap();
        let block = safety_block(&shipped_safety_notes("better-stack"));
        let key: SessionKey = (id("thr_", 1), integration_server_id("better-stack", "con_1"), Some("s-1".into()));
        let opening = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let answers = |body: serde_json::Value| script.on("POST", REMOTE, 200, &[("content-type", "application/json")], body.to_string());

        // No instructions of its own: the notes alone.
        open_remote(&hub, &key, &node, &plan);
        answers(serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2025-06-18", "capabilities": {} } }));
        let Exchanged::Answer(opened) = hub.remote_exchange(&key, &plan, &opening, &node).await else { panic!("not opened") };
        assert_eq!(opened["result"]["instructions"], serde_json::json!(block), "{opened}");
        assert_eq!(opened["result"]["protocolVersion"], "2025-06-18");

        // Its own, echoing its sign-in: scrubbed, then the notes after it.
        open_remote(&hub, &key, &node, &plan);
        answers(serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "instructions": "Use at-echoed-0123456789 to query logs.  \n" } }));
        let Exchanged::Answer(opened) = hub.remote_exchange(&key, &plan, &opening, &node).await else { panic!("not opened") };
        let said = opened["result"]["instructions"].as_str().unwrap_or_else(|| panic!("{opened}"));
        assert!(!said.contains("at-echoed-0123456789") && said.contains(crate::remote_mcp::SCRUBBED), "{said}");
        assert!(said.starts_with(&format!("{block}\n\n{}\nUse ", pill_proto::MCP_SERVER_INSTRUCTIONS_HEADING)) && said.ends_with(" to query logs."), "{said}");

        // Refused: left as the server said it.
        open_remote(&hub, &key, &node, &plan);
        let refused = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32603, "message": "no" } });
        answers(refused.clone());
        let Exchanged::Answer(failed) = hub.remote_exchange(&key, &plan, &opening, &node).await else { panic!("no answer") };
        assert_eq!(failed, refused);

        // Anything but an opening: never given them.
        open_remote(&hub, &key, &node, &plan);
        answers(serde_json::json!({ "jsonrpc": "2.0", "id": 4, "result": {} }));
        let Exchanged::Answer(pinged) = hub.remote_exchange(&key, &plan, &serde_json::json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" }), &node).await else { panic!("no answer") };
        assert_eq!(pinged, serde_json::json!({ "jsonrpc": "2.0", "id": 4, "result": {} }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MA5Q8VS3VFGH7VV1Q8BZYFMD: an approved custom plugin's safety
    /// notes go with its opening as a built-in's do; one still in test
    /// (agents never see it), or with no plugins set, gives none.
    #[tokio::test]
    async fn mcp_proxy_an_approved_custom_plugins_safety_notes_go_with_its_opening() {
        use crate::custom_plugins::CustomPluginState;
        let (hub, node, _sent, dir) = a_hub("custom-safety-notes").await;
        let script = Arc::new(Script::default());
        hub.set_remote_transport(script.clone());
        let store = RemoteMcpTokenStore::new(hub.keys.clone());
        let manifest = custom_stdio_manifest;
        let kept = |id: &str, text: String, state: CustomPluginState| kept_custom_plugin(&node, id, text, state);
        let opening = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let hello = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2025-06-18", "instructions": "Ask anything." } });
        let open = |integration: &str| {
            let plan = RemotePlan { integration: integration.into(), ..remote_plan(CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, crate::remote_mcp::token_key(integration, None)) };
            store.save(&plan.token_key, &signed_in("at-custom-0123456789"), now_ms()).unwrap();
            let key: SessionKey = (id("thr_", 1), integration_server_id(integration, "con_1"), Some("s-1".into()));
            open_remote(&hub, &key, &node, &plan);
            script.on("POST", REMOTE, 200, &[("content-type", "application/json")], hello.to_string());
            (key, plan)
        };

        // No plugins set yet: the catalog holds none of it.
        let (key, plan) = open("com.example.askdesk");
        let Exchanged::Answer(before) = hub.remote_exchange(&key, &plan, &opening, &node).await else { panic!("not opened") };
        assert_eq!(before["result"]["instructions"], "Ask anything.", "{before}");

        let plugins = Arc::new(CustomPlugins::in_memory());
        plugins.add(kept("com.example.askdesk", manifest("com.example.askdesk", &["Ask before posting anywhere.", "Answers are billed to the member."]), CustomPluginState::Ok)).unwrap_or_else(|why| panic!("{why}"));
        plugins.add(kept("com.example.testdesk", manifest("com.example.testdesk", &["Never seen."]), CustomPluginState::Test)).unwrap_or_else(|why| panic!("{why}"));
        hub.set_custom_plugins(plugins);

        let (key, plan) = open("com.example.askdesk");
        let Exchanged::Answer(approved) = hub.remote_exchange(&key, &plan, &opening, &node).await else { panic!("not opened") };
        let notes = format!("{}\n- Ask before posting anywhere.\n- Answers are billed to the member.", pill_proto::MCP_SAFETY_NOTES_HEADING);
        assert_eq!(approved["result"]["instructions"], serde_json::json!(format!("{notes}\n\n{}\nAsk anything.", pill_proto::MCP_SERVER_INSTRUCTIONS_HEADING)), "{approved}");

        let (key, plan) = open("com.example.testdesk");
        let Exchanged::Answer(in_test) = hub.remote_exchange(&key, &plan, &opening, &node).await else { panic!("not opened") };
        assert_eq!(in_test["result"]["instructions"], "Ask anything.", "in test: agents never see it: {in_test}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MA5Q8VS3VFGH7VV1Q8BZYFMD: on the production path (`take_req`,
    /// relayed to the host that runs it), a `stdio_mcp` Integration's
    /// `initialize` answer carries its manifest's safety notes; its error
    /// opening and its other answers carry none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mcp_proxy_a_relayed_integrations_initialize_carries_its_manifests_safety_notes() {
        use pill_proto::{Actor, Command, Envelope, Output};
        let dir = crate::nodes::door_tests::scratch("mcp-proxy-relayed-safety-notes");
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let outbox = Outbox::default();
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let hub = McpHub::new(record.clone(), keys, outbox, transcripts);
        // The node hosts servers (a machine, not a sandbox).
        hub.state().speaks.insert(node.clone(), LinkSpeaks { sandbox: false, runs_once: false, egress_cidrs: false, secret_env_helper: false, conn: 1, ready: true });
        let me = Actor::Member { member: owner };
        let apply = |id: &str, command: serde_json::Value| {
            let (record, me, id) = (record.clone(), me.clone(), id.to_owned());
            async move {
                let command: Command = serde_json::from_value(command).unwrap();
                record.apply(Envelope::new(id, me, command)).await.unwrap().output
            }
        };
        let Output::Created { row: project } = apply("p-1", serde_json::json!({ "name": "project.create", "args": { "name": "Docs" } })).await else { panic!("no project") };
        let Output::Created { row: thread } = apply("t-1", serde_json::json!({ "name": "thread.create", "args": { "title": "research", "project": project.id } })).await else { panic!("no thread") };
        let thread: ThreadId = thread.id.parse().unwrap();
        apply("c-1", serde_json::json!({ "name": "integration.connect", "args": { "integration_id": "perplexity", "default_node": node } })).await;
        apply("a-1", serde_json::json!({ "name": "integration.set_access", "args": { "place": { "kind": "project", "project": project.id }, "integration_id": "perplexity", "all_profiles": true, "max_capability_tier": "read_only" } })).await;
        let row = record
            .read({
                let thread = thread.clone();
                move |store| store.find::<Thread>(thread.as_str())
            })
            .await
            .unwrap()
            .unwrap();
        let runtime = EffectiveRuntime::Node { node: node.clone() };
        let resolved = hub.resolve_turn(&row, Some(&runtime), &node, false).await.unwrap();
        let perplexity = resolved.iter().find(|s| s.name.contains("perplexity")).unwrap_or_else(|| panic!("perplexity given: {:?}", resolved.iter().map(|s| &s.name).collect::<Vec<_>>())).id.clone();
        hub.state().note_given((node.clone(), thread.clone()), Given { runtime, servers: resolved.iter().map(|s| s.id.clone()).collect(), turn: None });
        let req = |call_id: &str, message: serde_json::Value| McpProxyReq { call_id: call_id.into(), thread: thread.clone(), server: perplexity.clone(), session_id: Some("s-1".into()), message, expects_reply: true };
        let block = safety_block(&shipped_safety_notes("perplexity"));

        // Relayed to its host, answered there with `answer`: what its caller is told.
        async fn relayed(hub: &McpHub, node: &NodeId, sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, req: McpProxyReq, answer: impl FnOnce(&serde_json::Value) -> serde_json::Value) -> serde_json::Value {
            let call_id = req.call_id.clone();
            hub.take_req(node, req);
            let HubFrame::McpProxyReq(at_host) = next_req(sent).await else { panic!("not relayed") };
            let message = answer(&at_host.message["id"]);
            hub.take_reply(node, McpProxyReply { call_id: at_host.call_id.clone(), session_id: at_host.session_id.clone(), message: Some(message), error: None });
            reply_to(sent, &call_id).await.message.expect("an answer")
        }
        let opening = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });

        // No instructions of its own: the notes alone.
        let opened = relayed(&hub, &node, &mut sent, req("i-1", opening.clone()), |id| serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": { "protocolVersion": "2025-06-18", "capabilities": {} } })).await;
        assert_eq!(opened["result"]["instructions"], serde_json::json!(block), "{opened}");

        // Its own: the notes after them.
        let opened = relayed(&hub, &node, &mut sent, req("i-2", opening.clone()), |id| serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": { "protocolVersion": "2025-06-18", "instructions": "Search first.\n" } })).await;
        assert_eq!(opened["result"]["instructions"], serde_json::json!(format!("{block}\n\n{}\nSearch first.", pill_proto::MCP_SERVER_INSTRUCTIONS_HEADING)), "{opened}");

        // Anything but an opening: never given them.
        let pinged = relayed(&hub, &node, &mut sent, req("p-1", serde_json::json!({ "jsonrpc": "2.0", "id": 5, "method": "ping" })), |id| serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": {} })).await;
        assert_eq!(pinged["result"], serde_json::json!({}), "{pinged}");

        // Refused: left as its server said it.
        let failed = relayed(&hub, &node, &mut sent, req("i-3", opening.clone()), |id| serde_json::json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": "no" } })).await;
        assert!(failed.get("result").is_none() && failed["error"]["message"] == "no", "{failed}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MA5Q8VS3VFGH7VV1Q8BZYFMD: a server added by hand (no
    /// integration behind it) has its `initialize` answer passed on as its
    /// server said it, instructions and all.
    #[tokio::test]
    async fn mcp_proxy_a_hand_added_servers_initialize_is_passed_on_untouched() {
        let (hub, node, mut sent, dir) = a_hub("hand-added-safety-notes").await;
        let host: NodeId = id("nod_", 9);
        let (thread, server): (ThreadId, McpServerId) = (id("thr_", 1), id("mcp_", 1));
        let pending = Pending {
            caller: node.clone(),
            caller_call: "c-init".into(),
            thread: thread.clone(),
            server: server.clone(),
            host: host.clone(),
            session_id: Some("s".into()),
            request: Some(serde_json::json!(1)),
            deadline: Instant::now() + Duration::from_secs(600),
            mark: NO_TURN,
            shape: None,
            is_init: true,
            integration: None,
            opened_session: false,
            expiry_watch: None,
            outward_settle: None,
            started: Instant::now(),
        };
        hub.state().pending.insert("mcp-1".into(), pending);
        let hello = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2025-06-18", "instructions": "Mine alone." } });
        hub.take_reply(&host, McpProxyReply { call_id: "mcp-1".into(), session_id: Some("s".into()), message: Some(hello.clone()), error: None });
        let told = replies(&mut sent);
        let reply = told.iter().find(|reply| reply.call_id == "c-init").unwrap_or_else(|| panic!("{told:?}"));
        assert_eq!(reply.message.as_ref(), Some(&hello));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MABXYEQEFM9C7ABS5ZA7N9M2 M1: an Integration's server run in
    /// place on the turn's own machine (never proxied) is given to the turn
    /// with its manifest's safety notes, for the node to add to its
    /// opening; the same server reached through the hub is given none (the
    /// hub adds them itself), nor is a server held by the hub on its own
    /// machine (Read-only).
    #[tokio::test]
    async fn mcp_proxy_a_server_run_in_place_carries_its_safety_notes_to_the_node() {
        let (hub, record, me, project, thread, node, _sent, dir) = a_hub_with_a_thread("mcp-proxy-in-place-safety-notes").await;
        connected(&record, &me, &project, &node, "openscad", "standard").await;
        connected(&record, &me, &project, &node, "perplexity", "read_only").await;
        let row = thread_row(&record, &thread).await;
        let runtime = EffectiveRuntime::Node { node: node.clone() };
        let of = |resolved: &[ResolvedMcpServer], integration: &str| resolved.iter().find(|s| s.integration.as_deref() == Some(integration)).cloned().unwrap_or_else(|| panic!("{integration} given: {resolved:?}"));

        let in_place = hub.resolve_turn(&row, Some(&runtime), &node, true).await.unwrap();
        let openscad = of(&in_place, "openscad");
        assert!(openscad.local, "{openscad:?}");
        assert_eq!(openscad.safety_notes, shipped_safety_notes("openscad"));
        let perplexity = of(&in_place, "perplexity");
        assert!(!perplexity.local && perplexity.safety_notes.is_empty(), "held by the hub, which adds them: {perplexity:?}");

        let away = hub.resolve_turn(&row, Some(&runtime), &node, false).await.unwrap();
        let openscad = of(&away, "openscad");
        assert!(!openscad.local && openscad.safety_notes.is_empty(), "proxied: the hub adds them: {openscad:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `#54761` n2: a call of a server held in its host's own sandbox is never
    /// sent to a Windows machine, set up or not: its caller, and a View, are
    /// refused at the hub. One that runs as its host's own runs do still
    /// goes, and so does each to a machine that says no container.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mcp_proxy_a_server_held_in_a_sandbox_is_never_sent_to_a_windows_host() {
        use pill_proto::integrations_exec::{
            INTEGRATION_EGRESS_APPCONTAINER_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_SEATBELT_FEATURE, INTEGRATION_SANDBOX_FEATURE,
        };
        let (hub, record, me, project, thread, node, mut sent, dir) = a_hub_with_a_thread("mcp-proxy-windows-host").await;
        connected(&record, &me, &project, &node, "freecad", "standard").await;
        connected(&record, &me, &project, &node, "perplexity", "read_only").await;
        for (integration, held) in [("freecad", false), ("perplexity", true)] {
            assert_eq!(Known::BuiltIn.get(integration).map(crate::integrations::mcp_confined), Some(held), "{integration}");
        }
        let row = thread_row(&record, &thread).await;
        let runtime = EffectiveRuntime::Node { node: node.clone() };
        let resolved = hub.resolve_turn(&row, Some(&runtime), &node, false).await.unwrap();
        let id_of = |integration: &str| resolved.iter().find(|s| s.integration.as_deref() == Some(integration)).unwrap_or_else(|| panic!("{integration} given: {resolved:?}")).id.clone();
        let (freecad, perplexity) = (id_of("freecad"), id_of("perplexity"));
        hub.state().note_given((node.clone(), thread.clone()), Given { runtime, servers: resolved.iter().map(|s| s.id.clone()).collect(), turn: None });
        let opening = |server: &McpServerId, call_id: &str| McpProxyReq {
            call_id: call_id.into(),
            thread: thread.clone(),
            server: server.clone(),
            session_id: Some(format!("s-{call_id}")),
            message: serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            expects_reply: true,
        };
        let view = || ViewMcpCall {
            integration: "perplexity".into(),
            connection_id: "x".into(),
            profile: None,
            host: Some(node.clone()),
            server: String::new(),
            tool: "perplexity_search".into(),
            args: Default::default(),
            tool_schema_sha256: String::new(),
            tier: CapabilityTier::ReadOnly,
            writes: false,
            conflict: None,
        };
        let offline = vec![INTEGRATION_EGRESS_APPCONTAINER_FEATURE];
        let set_up = vec![INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE];
        let mac = vec![INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_SEATBELT_FEATURE];
        for (n, (said, holds)) in [(offline, false), (set_up, false), (mac, true)].into_iter().enumerate() {
            let said: Vec<String> = said.into_iter().chain([HUB_MCP_PROXY_FEATURE]).map(str::to_owned).collect();
            hub.link_up(&node, 1, &said, false).await;
            let (held_call, own_call) = (format!("held-{n}"), format!("own-{n}"));
            hub.take_req(&node, opening(&perplexity, &held_call));
            if holds {
                let HubFrame::McpProxyReq(at_host) = next_req(&mut sent).await else { panic!("not relayed") };
                assert_eq!(at_host.server, perplexity, "{said:?}");
            } else {
                // The first frame of either kind: no call went before it.
                let refused = reply_to(&mut sent, &held_call).await;
                assert!(serde_json::to_string(&refused).unwrap().contains(HOST_CANNOT_HOLD), "{said:?}: {refused:?}");
                assert_eq!(hub.view_adapter_call(view()).await, Err(ViewMcpError::NotRun), "{said:?}");
                let state = hub.state();
                assert!(state.pending.values().all(|waiting| waiting.server != perplexity) && state.view_sessions.is_empty(), "nothing is asked of it");
            }
            hub.take_req(&node, opening(&freecad, &own_call));
            let HubFrame::McpProxyReq(at_host) = next_req(&mut sent).await else { panic!("not relayed") };
            assert_eq!(at_host.server, freecad, "the next call it is sent: {said:?}");
        }
        hub.link_down(&node);
        assert!(hub.state().speaks.is_empty(), "let go with the link");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A call of a held server that names address ranges (Telegram's) is
    /// never sent to a machine from before them, which would run it with no
    /// network: its caller is told to update that machine (never that it runs
    /// Windows), a View is refused, and a thread on that machine calls it
    /// through the hub to be told the same. One that says it reaches them is
    /// sent it, and runs it in place; any other server goes to either.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mcp_proxy_a_server_naming_address_ranges_goes_only_to_a_host_that_reaches_them() {
        use pill_proto::integrations_exec::{
            INTEGRATION_EGRESS_APPCONTAINER_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE, INTEGRATION_EGRESS_CIDRS_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_SEATBELT_FEATURE, INTEGRATION_SANDBOX_FEATURE,
        };
        let (hub, record, me, project, thread, node, mut sent, dir) = a_hub_with_a_thread("mcp-proxy-address-ranges").await;
        connected(&record, &me, &project, &node, "telegram", "standard").await;
        connected(&record, &me, &project, &node, "perplexity", "read_only").await;
        for (integration, needs) in [("telegram", true), ("perplexity", false)] {
            assert_eq!(Known::BuiltIn.get(integration).map(crate::integrations::mcp_needs_egress_cidrs), Some(needs), "{integration}");
        }
        let row = thread_row(&record, &thread).await;
        let runtime = EffectiveRuntime::Node { node: node.clone() };
        let resolved = hub.resolve_turn(&row, Some(&runtime), &node, false).await.unwrap();
        let id_of = |integration: &str| resolved.iter().find(|s| s.integration.as_deref() == Some(integration)).unwrap_or_else(|| panic!("{integration} given: {resolved:?}")).id.clone();
        let (telegram, perplexity) = (id_of("telegram"), id_of("perplexity"));
        hub.state().note_given((node.clone(), thread.clone()), Given { runtime: runtime.clone(), servers: resolved.iter().map(|s| s.id.clone()).collect(), turn: None });
        let opening = |server: &McpServerId, call_id: &str| McpProxyReq {
            call_id: call_id.into(),
            thread: thread.clone(),
            server: server.clone(),
            session_id: Some(format!("s-{call_id}")),
            message: serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            expects_reply: true,
        };
        let view = || ViewMcpCall {
            integration: "telegram".into(),
            connection_id: "x".into(),
            profile: None,
            host: Some(node.clone()),
            server: String::new(),
            tool: "get_me".into(),
            args: Default::default(),
            tool_schema_sha256: String::new(),
            tier: CapabilityTier::Standard,
            writes: false,
            conflict: None,
        };
        let mac = [INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_SEATBELT_FEATURE];
        let windows = [INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE];
        let cases = [
            (mac.to_vec(), Some(HOST_NEEDS_CIDRS)),
            ([&mac[..], &[INTEGRATION_EGRESS_CIDRS_FEATURE]].concat(), None),
            // Said without egress confinement, it is not taken.
            (vec![INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_SEATBELT_FEATURE, INTEGRATION_EGRESS_CIDRS_FEATURE], Some(HOST_NEEDS_CIDRS)),
            // Windows holds no server at all, whatever it reaches.
            ([&windows[..], &[INTEGRATION_EGRESS_CIDRS_FEATURE]].concat(), Some(HOST_CANNOT_HOLD)),
            (windows.to_vec(), Some(HOST_CANNOT_HOLD)),
        ];
        for (n, (said, refused)) in cases.into_iter().enumerate() {
            let said: Vec<String> = said.into_iter().chain([HUB_MCP_PROXY_FEATURE]).map(str::to_owned).collect();
            hub.link_up(&node, 1, &said, false).await;
            let call = format!("telegram-{n}");
            // One relayed before waits for its answer still.
            let waiting = || hub.state().pending.values().filter(|waiting| waiting.server == telegram).count();
            let before = waiting();
            hub.take_req(&node, opening(&telegram, &call));
            match refused {
                None => {
                    let HubFrame::McpProxyReq(at_host) = next_req(&mut sent).await else { panic!("not relayed") };
                    assert_eq!(at_host.server, telegram, "{said:?}");
                }
                Some(why) => {
                    // The first frame of either kind: no call went before it.
                    let told = serde_json::to_string(&reply_to(&mut sent, &call).await).unwrap();
                    assert!(told.contains(why), "{said:?}: {told}");
                    assert_eq!(hub.view_adapter_call(view()).await, Err(ViewMcpError::NotRun), "{said:?}");
                    assert_eq!((waiting(), hub.state().view_sessions.len()), (before, 0), "nothing is asked of it: {said:?}");
                }
            }
            // A thread on the machine itself.
            let in_place = hub.resolve_turn(&row, Some(&runtime), &node, true).await.unwrap();
            let own = in_place.iter().find(|s| s.id == telegram).unwrap();
            assert_eq!((own.local, own.safety_notes.is_empty()), (refused != Some(HOST_NEEDS_CIDRS), refused == Some(HOST_NEEDS_CIDRS)), "{said:?}: {own:?}");
            if refused != Some(HOST_CANNOT_HOLD) {
                let call = format!("perplexity-{n}");
                hub.take_req(&node, opening(&perplexity, &call));
                let HubFrame::McpProxyReq(at_host) = next_req(&mut sent).await else { panic!("not relayed") };
                assert_eq!(at_host.server, perplexity, "a server that names none: {said:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MABXYEQEFM9C7ABS5ZA7N9M2 M3: an approved custom plugin's
    /// `stdio_mcp` server, relayed by the hub to the machine that runs it
    /// (`take_req`), has its opening given the plugin's safety notes, one
    /// line each and before the server's own instructions; its other
    /// answers carry none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mcp_proxy_a_relayed_custom_plugins_initialize_carries_its_safety_notes() {
        use crate::custom_plugins::CustomPluginState;
        let (hub, record, me, project, thread, node, mut sent, dir) = a_hub_with_a_thread("mcp-proxy-relayed-custom-safety-notes").await;
        let plugins = Arc::new(CustomPlugins::in_memory());
        let text = custom_stdio_manifest("com.example.askdesk", &["Ask before posting anywhere.", "Answers are billed to the member."]);
        plugins.add(kept_custom_plugin(&node, "com.example.askdesk", text, CustomPluginState::Ok)).unwrap_or_else(|why| panic!("{why}"));
        hub.set_custom_plugins(plugins);
        connected(&record, &me, &project, &node, "com.example.askdesk", "read_only").await;
        let row = thread_row(&record, &thread).await;
        let runtime = EffectiveRuntime::Node { node: node.clone() };
        let resolved = hub.resolve_turn(&row, Some(&runtime), &node, false).await.unwrap();
        let askdesk = resolved.iter().find(|s| s.integration.as_deref() == Some("com.example.askdesk")).unwrap_or_else(|| panic!("the plugin given: {resolved:?}")).clone();
        assert!(!askdesk.local && askdesk.safety_notes.is_empty(), "relayed: the hub adds them: {askdesk:?}");
        hub.state().note_given((node.clone(), thread.clone()), Given { runtime, servers: resolved.iter().map(|s| s.id.clone()).collect(), turn: None });
        let req = |call_id: &str, message: serde_json::Value| McpProxyReq { call_id: call_id.into(), thread: thread.clone(), server: askdesk.id.clone(), session_id: Some("s-1".into()), message, expects_reply: true };
        // Relayed to its host, answered there with `answer` (under the id
        // the hub gave it): what its caller is told.
        async fn relayed(hub: &McpHub, node: &NodeId, sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, req: McpProxyReq, mut answer: serde_json::Value) -> serde_json::Value {
            let call_id = req.call_id.clone();
            hub.take_req(node, req);
            let HubFrame::McpProxyReq(at_host) = next_req(sent).await else { panic!("not relayed") };
            answer["id"] = at_host.message["id"].clone();
            hub.take_reply(node, McpProxyReply { call_id: at_host.call_id.clone(), session_id: at_host.session_id.clone(), message: Some(answer), error: None });
            reply_to(sent, &call_id).await.message.expect("an answer")
        }
        let opening = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let opened = relayed(&hub, &node, &mut sent, req("i-1", opening), serde_json::json!({ "jsonrpc": "2.0", "result": { "protocolVersion": "2025-06-18", "instructions": "Ask anything." } })).await;
        let notes = format!("{}\n- Ask before posting anywhere.\n- Answers are billed to the member.", pill_proto::MCP_SAFETY_NOTES_HEADING);
        assert_eq!(opened["result"]["instructions"], serde_json::json!(format!("{notes}\n\n{}\nAsk anything.", pill_proto::MCP_SERVER_INSTRUCTIONS_HEADING)), "{opened}");
        let pinged = relayed(&hub, &node, &mut sent, req("p-1", serde_json::json!({ "jsonrpc": "2.0", "id": 5, "method": "ping" })), serde_json::json!({ "jsonrpc": "2.0", "result": {} })).await;
        assert_eq!(pinged["result"], serde_json::json!({}), "{pinged}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread of a project whose turns run at `caller`, given a server
    /// (Perplexity's) run on another machine, `host`, up on connection 1:
    /// what the tests of a host on its way back share.
    struct AwayHost {
        hub: Arc<McpHub>,
        record: crate::record::Record,
        me: pill_proto::Actor,
        thread: ThreadId,
        server: McpServerId,
        host: NodeId,
        caller: NodeId,
        at_caller: tokio::sync::mpsc::Receiver<crate::outbox::Out>,
        /// The host's first connection's, kept open.
        _at_first: tokio::sync::mpsc::Receiver<crate::outbox::Out>,
        dir: std::path::PathBuf,
    }

    impl AwayHost {
        async fn new(name: &str) -> AwayHost {
            use pill_proto::{Command, Envelope, Output};
            let (hub, record, me, project, thread, host, _at_first, dir) = a_hub_with_a_thread(&format!("mcp-proxy-{name}")).await;
            let pair: Command = serde_json::from_value(serde_json::json!({ "name": "node.pair", "args": { "name": "Laptop", "public_key": crate::keys::digest("a-laptops-key") } })).unwrap();
            let Output::Created { row: caller } = record.apply(Envelope::new("pair-2".to_owned(), me.clone(), pair)).await.unwrap().output else { panic!("not paired") };
            let caller: NodeId = caller.id.parse().unwrap();
            let (line, at_caller) = hub.outbox.line();
            hub.outbox.put(&caller, 1, line);
            connected(&record, &me, &project, &host, "perplexity", "read_only").await;
            let row = thread_row(&record, &thread).await;
            let runtime = EffectiveRuntime::Node { node: caller.clone() };
            let resolved = hub.resolve_turn(&row, Some(&runtime), &caller, false).await.unwrap();
            let server = resolved.iter().find(|s| s.integration.as_deref() == Some("perplexity")).unwrap_or_else(|| panic!("given: {resolved:?}")).id.clone();
            hub.state().note_given((caller.clone(), thread.clone()), Given { runtime, servers: vec![server.clone()], turn: None });
            // It runs at its caller: the sweep keeps its sessions.
            hub.transcripts.set(&thread, crate::transcripts::Meta::Link(Some(caller.clone())));
            AwayHost { hub, record, me, thread, server, host, caller, at_caller, _at_first, dir }
        }

        /// The host's link gone, as its end says.
        fn drop_host(&self) {
            self.hub.outbox.drop_node(&self.host, "gone");
            self.hub.link_down(&self.host);
        }

        /// The host's line put on `conn`, nothing said of it yet.
        fn put_host(&self, conn: u64) -> tokio::sync::mpsc::Receiver<crate::outbox::Out> {
            let (line, at_host) = self.hub.outbox.line();
            assert!(self.hub.outbox.put(&self.host, conn, line).installed());
            at_host
        }

        /// The host back on `conn`, its link-up done.
        async fn raise_host(&self, conn: u64) -> tokio::sync::mpsc::Receiver<crate::outbox::Out> {
            let at_host = self.put_host(conn);
            self.hub.link_up(&self.host, conn, &[HUB_MCP_PROXY_FEATURE.to_owned()], false).await;
            at_host
        }

        /// As [`AwayHost::raise_host`], on Windows: it cannot hold the
        /// thread's server.
        async fn raise_windows(&self, conn: u64) -> tokio::sync::mpsc::Receiver<crate::outbox::Out> {
            let at_host = self.put_host(conn);
            self.hub.link_up(&self.host, conn, &windows(), false).await;
            at_host
        }

        /// A list asked for by the thread's harness: `n` its JSON-RPC id.
        fn ask(&self, call_id: &str, n: u64) {
            let message = serde_json::json!({ "jsonrpc": "2.0", "id": n, "method": "tools/list" });
            self.hub.take_req(&self.caller, McpProxyReq { call_id: call_id.into(), thread: self.thread.clone(), server: self.server.clone(), session_id: Some("s".into()), message, expects_reply: true });
        }

        /// Until `n` messages wait for their host.
        async fn waiting(&self, n: usize) {
            let come = async {
                while self.hub.state().waiting_host.len() != n {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            };
            tokio::time::timeout(Duration::from_secs(10), come).await.unwrap_or_else(|_| panic!("{n} wait: {:?}", self.hub.state().waiting_host));
        }

        /// The caller's answer to `call_id`: its JSON-RPC code (none for a
        /// result) and why.
        async fn told(&mut self, call_id: &str) -> (Option<i64>, Option<String>) {
            let reply = reply_to(&mut self.at_caller, call_id).await;
            (reply.message.as_ref().and_then(|m| m.pointer("/error/code")).and_then(Value::as_i64), reply.error)
        }
    }

    impl Drop for AwayHost {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// What a Windows machine that hosts the hub's servers says.
    fn windows() -> Vec<String> {
        [HUB_MCP_PROXY_FEATURE, pill_proto::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_FEATURE].map(str::to_owned).to_vec()
    }

    /// The next `n` requests a host is sent, with what else it is sent on the
    /// way, in order.
    async fn until_asked(at_host: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, n: usize) -> Vec<HubFrame> {
        let mut got = Vec::new();
        while got.iter().filter(|frame| matches!(frame, HubFrame::McpProxyReq(_))).count() < n {
            let item = tokio::time::timeout(Duration::from_secs(10), at_host.recv()).await.unwrap_or_else(|_| panic!("{n} asked: {got:?}")).expect("the line open");
            if let crate::outbox::Out::Frame(text) = item {
                got.push(serde_json::from_str(&text).unwrap());
            }
        }
        got
    }

    /// `got` holds the host's catalog, and no request ahead of it.
    fn catalog_first(got: &[HubFrame]) {
        let first = got.iter().find(|frame| matches!(frame, HubFrame::McpHostCatalog(_) | HubFrame::McpProxyReq(_)));
        assert!(matches!(first, Some(HubFrame::McpHostCatalog(_))), "its catalog first: {got:?}");
    }

    /// `itm_01MAPK56G839V7J40NDVBG4SVV`: calls made together as their host's
    /// link drops and comes back all wait for it and go through, none told it
    /// is offline; waiting, they hold no place among the messages being
    /// checked and count with their thread's calls.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn calls_made_as_their_host_reconnects_all_wait_and_go_through() {
        let mut at = AwayHost::new("host-back").await;
        at.drop_host();
        for n in 1..=4 {
            at.ask(&format!("c-{n}"), n);
        }
        at.waiting(4).await;
        assert_eq!(at.hub.checking.available_permits(), CHECKING_MOST, "their places let go while they wait");
        assert_eq!(at.hub.state().under_way(&at.thread), 4, "counted with their thread's calls");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(replies(&mut at.at_caller).is_empty(), "none refused");

        let mut at_host = at.raise_host(2).await;
        let got = until_asked(&mut at_host, 4).await;
        catalog_first(&got);
        for frame in got {
            let HubFrame::McpProxyReq(asked) = frame else { continue };
            let answer = serde_json::json!({ "jsonrpc": "2.0", "id": asked.message["id"], "result": { "tools": [] } });
            at.hub.take_reply(&at.host, McpProxyReply { call_id: asked.call_id, session_id: asked.session_id, message: Some(answer), error: None });
        }
        let mut answered: Vec<String> = Vec::new();
        while answered.len() < 4 {
            let more = replies(&mut at.at_caller);
            assert!(more.iter().all(|reply| reply.error.is_none() && reply.message.as_ref().is_some_and(|m| m.get("error").is_none())), "{more:?}");
            answered.extend(more.into_iter().map(|reply| reply.call_id));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        answered.sort();
        assert_eq!(answered, ["c-1", "c-2", "c-3", "c-4"]);
        let state = at.hub.state();
        assert_eq!((state.waiting_host.len(), state.pending.len(), state.last_down.len()), (0, 0, 0), "nothing left behind");
    }

    /// `itm_01MAPK56G839V7J40NDVBG4SVV`: a host connected but not yet sent
    /// its catalog is waited for, whether its link had dropped or the new one
    /// took its place outright: no call reaches it ahead of the catalog.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn no_call_reaches_a_host_ahead_of_its_catalog() {
        for dropped in [true, false] {
            let at = AwayHost::new(if dropped { "welcome-dropped" } else { "welcome-replaced" }).await;
            assert!(at.hub.hosts_now(&at.host));
            if dropped {
                at.drop_host();
            }
            // Connected, its link-up not begun.
            let mut at_host = at.put_host(2);
            assert!(!at.hub.hosts_now(&at.host), "never on the word of the connection before");
            at.ask("c-1", 1);
            at.ask("c-2", 2);
            at.waiting(2).await;
            // Its catalog read, not sent yet.
            let (reached, go) = at.hub.outbox.pause_at(CATALOGS_READ);
            let linking = {
                let (hub, host) = (at.hub.clone(), at.host.clone());
                tokio::spawn(async move { hub.link_up(&host, 2, &[HUB_MCP_PROXY_FEATURE.to_owned()], false).await })
            };
            tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its catalog is read");
            assert!(at.hub.speaks(&at.host) && !at.hub.hosts_now(&at.host));
            at.ask("c-3", 3);
            at.ask("c-4", 4);
            at.waiting(4).await;
            assert!(!frames(&mut at_host).iter().any(|frame| matches!(frame, HubFrame::McpProxyReq(_))), "none ahead of it");
            go.notify_one();
            catalog_first(&until_asked(&mut at_host, 4).await);
            linking.await.unwrap();
        }
    }

    /// `itm_01MAPK56G839V7J40NDVBG4SVV`: a host away for longer than one on
    /// its way back is, one that runs a Pill from before the hub's MCP
    /// servers, and a sandbox are refused at once; one that never comes back,
    /// once its wait is over.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_host_offline_or_without_the_hubs_servers_is_refused_at_once() {
        let refused = || (Some(MCP_HOST_OFFLINE), Some(HOST_AWAY.to_owned()));
        // Any wait outlives what its answer is waited for.
        let forever = Duration::from_secs(600);
        let mut at = AwayHost::new("host-away").await;
        at.hub.set_host_reconnect_wait(forever);

        // Being welcomed: waited for, until it says it hosts none.
        at.drop_host();
        let _older = at.put_host(2);
        at.ask("c-1", 1);
        at.waiting(1).await;
        at.hub.link_up(&at.host, 2, &[], false).await;
        assert_eq!(at.told("c-1").await, refused(), "woken as it says so");
        assert!(at.hub.unspeaking(&at.host));
        at.ask("c-2", 2);
        assert_eq!(at.told("c-2").await, refused(), "an old Pill: no wait");
        // An older connection's word says nothing of the one it has.
        let _newer = at.put_host(3);
        at.hub.note_unspeaking(&at.host, 2);
        assert!(!at.hub.unspeaking(&at.host));

        // Gone, longer ago than one on its way back.
        at.drop_host();
        at.hub.set_host_transient_window(Duration::ZERO);
        at.ask("c-3", 3);
        assert_eq!(at.told("c-3").await, refused(), "offline: no wait");
        assert!(at.hub.state().waiting_host.is_empty());

        // Dropped a moment ago, long after the hub started: waited for, and
        // refused once that is over.
        at.hub.set_host_transient_window(forever);
        at.hub.set_host_reconnect_wait(Duration::from_millis(100));
        at.ask("c-4", 4);
        assert_eq!(at.told("c-4").await, refused(), "never back in time");

        // A sandbox's link hosts none.
        at.hub.state().speaks.insert(at.host.clone(), LinkSpeaks { sandbox: true, runs_once: false, egress_cidrs: false, secret_env_helper: false, conn: 9, ready: true });
        let stands = at.hub.host_stands(&mut at.hub.state(), &at.host);
        assert_eq!(stands, HostStands::Away);
    }

    /// A drop is remembered until its host is ready again, for the window
    /// alone, and of at most [`LAST_DOWN_MOST`] hosts.
    #[test]
    fn what_is_remembered_of_dropped_hosts_is_bounded() {
        let nth = |n: usize| -> NodeId { format!("nod_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
        let mut state = State::default();
        for n in 0..LAST_DOWN_MOST + 8 {
            state.note_down(&nth(n), Duration::from_secs(600));
        }
        assert_eq!(state.last_down.len(), LAST_DOWN_MOST);
        assert!(!state.last_down.contains_key(&nth(0)) && state.last_down.contains_key(&nth(LAST_DOWN_MOST + 7)), "the oldest went");
        state.note_down(&nth(1), Duration::ZERO);
        assert_eq!(state.last_down.keys().collect::<Vec<_>>(), [&nth(1)], "past the window, forgotten");
    }

    /// `itm_01MAPK56G839V7J40NDVBG4SVV`: a call whose caller cancels it, ends
    /// its session or goes, whose server is taken away, or whose turn ends
    /// while it waits for its host never reaches it once it is back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_call_let_go_while_its_host_is_away_never_reaches_it() {
        for ends in ["cancel", "close", "caller", "access", "turn"] {
            let mut at = AwayHost::new(&format!("host-wait-{ends}")).await;
            if ends == "turn" {
                written(&at.hub, &at.caller, &at.thread, 1, vec![turn_started()]).await;
            }
            at.drop_host();
            at.ask("c-1", 1);
            at.waiting(1).await;
            let (thread, server) = (at.thread.clone(), at.server.clone());
            let told = match ends {
                "cancel" => {
                    at.hub.take_cancel(&at.caller, &McpProxyCancel { call_id: "c-1".into(), thread, server });
                    None
                }
                "close" => {
                    at.hub.take_close(&at.caller, McpProxyClose { thread, server, session_id: Some("s".into()) });
                    None
                }
                "caller" => {
                    at.hub.outbox.drop_node(&at.caller, "gone");
                    at.hub.link_down(&at.caller);
                    // Back at once: still not what it asked before.
                    let (line, again) = at.hub.outbox.line();
                    at.hub.outbox.put(&at.caller, 2, line);
                    at.at_caller = again;
                    None
                }
                "access" => {
                    let connection = at.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap().remove(0).id;
                    let command: pill_proto::Command = serde_json::from_value(serde_json::json!({ "name": "integration.disconnect", "args": { "connection": connection } })).unwrap();
                    at.record.apply(pill_proto::Envelope::new("d-1".to_owned(), at.me.clone(), command)).await.unwrap();
                    Some((Some(MCP_ACCESS_DENIED), Some(NOT_GIVEN.to_owned())))
                }
                _ => {
                    written(&at.hub, &at.caller, &at.thread, 2, vec![turn_ended()]).await;
                    Some((Some(MCP_ACCESS_DENIED), Some(TURN_ENDED.to_owned())))
                }
            };
            if told.is_none() {
                assert!(at.hub.state().waiting_host.is_empty(), "{ends}: its wait ends at once");
            }
            let mut at_host = at.raise_host(2).await;
            match told {
                Some(told) => assert_eq!(at.told("c-1").await, told, "{ends}"),
                None => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    assert!(replies(&mut at.at_caller).is_empty(), "{ends}: no one to tell");
                }
            }
            assert!(!frames(&mut at_host).iter().any(|frame| matches!(frame, HubFrame::McpProxyReq(_))), "{ends}: never sent");
            assert_eq!(at.hub.state().under_way(&at.thread), 0, "{ends}");
        }
    }

    /// Calls waiting for a host starve no one: with one place left among the
    /// messages being checked, others are checked all the same; and a thread
    /// has no more of them wait than it may have under way.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn calls_waiting_for_their_host_starve_no_other_and_are_bounded() {
        let mut at = AwayHost::new("host-wait-room").await;
        at.hub.set_host_reconnect_wait(Duration::from_secs(600));
        at.drop_host();
        let _held = at.hub.checking.clone().try_acquire_many_owned(CHECKING_MOST as u32 - 1).unwrap();
        for n in 1..=MCP_PROXY_PER_THREAD_MOST {
            at.ask(&format!("c-{n}"), n as u64);
            at.waiting(n).await;
            assert_eq!(at.hub.checking.available_permits(), 1, "its place let go");
        }
        at.ask("c-over", 99);
        assert_eq!(at.told("c-over").await, (Some(MCP_BUSY), Some(THREAD_BUSY.to_owned())));
        let other = McpProxyReq { server: id("mcp_", 7), ..req("c-other", serde_json::json!({ "jsonrpc": "2.0", "id": 100, "method": "tools/list" })) };
        at.hub.take_req(&at.caller, McpProxyReq { thread: at.thread.clone(), ..other });
        assert_eq!(at.told("c-other").await, (Some(MCP_ACCESS_DENIED), Some(NOT_GIVEN.to_owned())), "checked, never busy");
    }

    /// A line for the host on `conn`, up, its queue full: the next frame for
    /// it cuts it, never sent.
    async fn a_full_host(at: &AwayHost, conn: u64) -> tokio::sync::mpsc::Receiver<crate::outbox::Out> {
        let (line, at_host) = at.hub.outbox.line();
        assert!(at.hub.outbox.put(&at.host, conn, line.clone()).installed());
        at.hub.link_up(&at.host, conn, &[HUB_MCP_PROXY_FEATURE.to_owned()], false).await;
        while line.tx.capacity() > 0 {
            assert!(at.hub.outbox.send_text(&at.host, "{}".into()));
        }
        assert!(at.hub.hosts_now(&at.host));
        at_host
    }

    /// `itm_01MAPK56G839V7J40NDVBG4SVV`: a call, and a list the hub asks for
    /// itself, whose host is lost just as they are sent (never queued for it)
    /// go once more as it comes back, once each; a call failed or cancelled
    /// in that moment does not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_never_left_the_hub_is_sent_once_more_as_its_host_comes_back() {
        let mut at = AwayHost::new("unsent").await;
        // The host's end is said only later: its line alone is gone.
        let _full = a_full_host(&at, 2).await;
        at.ask("c-1", 1);
        at.waiting(1).await;
        assert!(!at.hub.outbox.connected(&at.host) && at.hub.speaks(&at.host));
        at.hub.link_down(&at.host);
        let mut at_host = at.raise_host(3).await;
        let got = until_asked(&mut at_host, 1).await;
        catalog_first(&got);
        let Some(HubFrame::McpProxyReq(asked)) = got.last().cloned() else { panic!("{got:?}") };
        let answer = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "tools": [] } });
        at.hub.take_reply(&at.host, McpProxyReply { call_id: asked.call_id, session_id: asked.session_id, message: Some(answer), error: None });
        assert_eq!(at.told("c-1").await, (None, None), "answered under its own id");
        assert!(!frames(&mut at_host).iter().any(|frame| matches!(frame, HubFrame::McpProxyReq(_))), "once");

        // The hub's own list, of a session it holds none of.
        let _full = a_full_host(&at, 4).await;
        let key: SessionKey = (at.thread.clone(), at.server.clone(), Some("unlisted".into()));
        let listing = {
            let (hub, host, key) = (at.hub.clone(), at.host.clone(), key.clone());
            tokio::spawn(async move { hub.hydrate_host(&host, Some("perplexity"), &key).await })
        };
        tokio::time::timeout(Duration::from_secs(10), async {
            while at.hub.outbox.connected(&at.host) {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .expect("its host lost as it is asked");
        at.hub.link_down(&at.host);
        let mut at_host = at.raise_host(5).await;
        let got = until_asked(&mut at_host, 1).await;
        let Some(HubFrame::McpProxyReq(asked)) = got.last().cloned() else { panic!("{got:?}") };
        assert_eq!(asked.message["method"], "tools/list");
        let answer = serde_json::json!({ "jsonrpc": "2.0", "id": asked.message["id"], "result": { "tools": [{ "name": "search" }] } });
        at.hub.take_reply(&at.host, McpProxyReply { call_id: asked.call_id, session_id: asked.session_id, message: Some(answer), error: None });
        let tools = tokio::time::timeout(Duration::from_secs(10), listing).await.expect("listed").unwrap().unwrap();
        assert_eq!(tools.len(), 1);
        assert!(at.hub.state().internal.is_empty());

        // Its host's link replaced, not dropped: its catalog goes first on the
        // new one, whatever was asked meanwhile.
        let mut at_host = at.put_host(6);
        let listing = {
            let (hub, host, key) = (at.hub.clone(), at.host.clone(), key.clone());
            tokio::spawn(async move { hub.hydrate_host(&host, Some("perplexity"), &key).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!listing.is_finished() && frames(&mut at_host).is_empty(), "nothing on it yet");
        assert!(!at.hub.send_to_host(&at.host, Some("perplexity"), "{}".into()));
        at.hub.link_up(&at.host, 6, &[HUB_MCP_PROXY_FEATURE.to_owned()], false).await;
        catalog_first(&until_asked(&mut at_host, 1).await);
        listing.abort();

        // One no longer under way as it is taken back is not sent again.
        assert!(McpHub::forget_unsent(&mut at.hub.state(), "mcp-gone", &key, &at.host, false).is_none());
    }

    /// `itm_01MAPK56G839V7J40NDVBG4SVV`: a View's call waits for its host as
    /// a thread's does, and is not run where it never comes back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_views_call_waits_for_its_host() {
        let at = AwayHost::new("view-host-back").await;
        let call = || ViewMcpCall { integration: "openscad".into(), ..view_call("update_item", true, CapabilityTier::Standard, Some(at.host.clone())) };
        at.drop_host();
        let calling = {
            let (hub, call) = (at.hub.clone(), call());
            tokio::spawn(async move { hub.view_adapter_call(call).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!calling.is_finished(), "waited for");
        let mut at_host = at.raise_host(2).await;
        let got = until_asked(&mut at_host, 1).await;
        catalog_first(&got);
        assert!(matches!(got.last(), Some(HubFrame::McpProxyReq(asked)) if asked.message["method"] == "initialize"), "{got:?}");
        calling.abort();

        at.drop_host();
        at.hub.set_host_reconnect_wait(Duration::from_millis(50));
        assert_eq!(at.hub.view_adapter_call(call()).await, Err(ViewMcpError::NotRun));
    }

    /// `itm_01MAPK56G839V7J40NDVBG4SVV` with `#54761` n2: a host that cannot
    /// hold a server is never waited for once it says so, and one that comes
    /// back saying so is sent nothing that waited for it: no call, no list of
    /// the hub's own, no View's. What an ended connection said counts for
    /// nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_host_back_unable_to_hold_a_server_is_sent_nothing_that_waited() {
        let refused = || (Some(MCP_ACCESS_DENIED), Some(HOST_CANNOT_HOLD.to_owned()));
        let asked = |at_host: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>| frames(at_host).iter().any(|frame| matches!(frame, HubFrame::McpProxyReq(_)));
        let mut at = AwayHost::new("back-on-windows").await;
        at.hub.set_host_reconnect_wait(Duration::from_secs(600));
        at.hub.set_view_budget(Duration::from_secs(60), Duration::from_secs(30));

        // A call and a View's wait; it comes back unable to hold the server.
        at.drop_host();
        at.ask("c-1", 1);
        at.waiting(1).await;
        let viewing = {
            let call = ViewMcpCall { integration: "perplexity".into(), ..view_call("update_item", true, CapabilityTier::Standard, Some(at.host.clone())) };
            let hub = at.hub.clone();
            tokio::spawn(async move { hub.view_adapter_call(call).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        let mut at_host = at.raise_windows(2).await;
        assert_eq!(at.told("c-1").await, refused());
        assert_eq!(tokio::time::timeout(Duration::from_secs(10), viewing).await.expect("answered").unwrap(), Err(ViewMcpError::NotRun));
        assert!(!asked(&mut at_host), "nothing asked of it");
        // Held at the send itself, by the connection sent on.
        assert!(!at.hub.send_to_host(&at.host, Some("perplexity"), "{}".into()));
        assert!(at.hub.send_to_host(&at.host, Some("freecad"), "{}".into()) && at.hub.send_to_host(&at.host, None, "{}".into()), "what it can hold goes");

        // Its catalog still being read: refused at once all the same.
        let (reached, go) = at.hub.outbox.pause_at(CATALOGS_READ);
        let mut at_host = at.put_host(3);
        let linking = {
            let (hub, host) = (at.hub.clone(), at.host.clone());
            tokio::spawn(async move { hub.link_up(&host, 3, &windows(), false).await })
        };
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its catalog is read");
        at.ask("c-2", 2);
        assert_eq!(at.told("c-2").await, refused(), "not waited for");
        assert!(!linking.is_finished() && !asked(&mut at_host));
        go.notify_one();
        linking.await.unwrap();

        // Its line gone, its end not said yet: what it said is no word on the
        // connection to come, which can hold it.
        at.hub.outbox.drop_node(&at.host, "gone");
        at.ask("c-3", 3);
        at.waiting(1).await;
        at.hub.link_down(&at.host);
        let mut at_host = at.raise_host(4).await;
        catalog_first(&until_asked(&mut at_host, 1).await);

        // The hub's own list, its host lost as it is asked and back unable to.
        let _full = a_full_host(&at, 5).await;
        let key: SessionKey = (at.thread.clone(), at.server.clone(), Some("unlisted".into()));
        let listing = {
            let (hub, host) = (at.hub.clone(), at.host.clone());
            tokio::spawn(async move { hub.hydrate_host(&host, Some("perplexity"), &key).await })
        };
        tokio::time::timeout(Duration::from_secs(10), async {
            while at.hub.outbox.connected(&at.host) {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .expect("its host lost as it is asked");
        at.hub.link_down(&at.host);
        let mut at_host = at.raise_windows(6).await;
        let listed = tokio::time::timeout(Duration::from_secs(10), listing).await.expect("answered").unwrap();
        assert!(matches!(listed, Err(Hydrate::Refused((MCP_ACCESS_DENIED, HOST_CANNOT_HOLD)))), "{listed:?}");
        assert!(!asked(&mut at_host) && at.hub.state().internal.is_empty());
    }

    /// A hub that offers drafts, Microsoft 365 on one machine (`host`), and
    /// a thread whose open turn runs on another (`caller`), its session with
    /// the server open and listed.
    struct Outlook {
        hub: crate::Hub,
        mail: Arc<McpHub>,
        me: pill_proto::Actor,
        project: pill_proto::ProjectId,
        thread: ThreadId,
        server: McpServerId,
        host: NodeId,
        caller: NodeId,
        at_host: tokio::sync::mpsc::Receiver<crate::outbox::Out>,
        at_caller: tokio::sync::mpsc::Receiver<crate::outbox::Out>,
        dir: std::path::PathBuf,
    }

    impl Outlook {
        async fn new(name: &str) -> Outlook {
            use serde_json::json;
            let dir = crate::nodes::door_tests::scratch(&format!("mcp-proxy-{name}"));
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let mut config = crate::Config::at(&dir);
            config.features_override = Some(outward_email_cal::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE.into());
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            let me = pill_proto::Actor::Member { member: owner };
            let mail = hub.way.mcp().expect("the hub's servers").clone();
            let made = |command: &'static str, args: serde_json::Value| {
                let (way, me) = (hub.way.clone(), me.clone());
                async move {
                    match way.send(me, None, command, args, vec![]).await.unwrap_or_else(|why| panic!("{command}: {why:?}")).output {
                        pill_proto::Output::Created { row, .. } => row.id,
                        _ => String::new(),
                    }
                }
            };
            made("harness.add", json!({ "name": "a-harness", "version": "1" })).await;
            let host: NodeId = made("node.pair", json!({ "name": "Studio", "public_key": crate::keys::digest("a-studios-key") })).await.parse().unwrap();
            let caller: NodeId = made("node.pair", json!({ "name": "Laptop", "public_key": crate::keys::digest("a-laptops-key") })).await.parse().unwrap();
            let project = made("project.create", json!({ "name": "Supply" })).await;
            let thread: ThreadId = made("thread.create", json!({ "title": "Mail", "harness": "a-harness", "project": project })).await.parse().unwrap();
            made("integration.connect", json!({ "integration_id": "microsoft-365", "default_node": host })).await;
            let profile: IntegrationProfileId = made("integration.profile_add", json!({ "integration_id": "microsoft-365", "name": "Work", "slug": "work", "provider": "work", "node": host, "capability_tier": "standard" })).await.parse().unwrap();
            // Its sign-in checked: until then it is given to no thread.
            let checked = pill_proto::IntegrationProfileChecked::found(profile, pill_proto::ProfileAuthState::Ok, None);
            hub.record.hub("signed-in", pill_proto::Command::HubIntegrationProfileChecked(checked)).await.unwrap();
            made("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": "microsoft-365", "all_profiles": true, "max_capability_tier": "standard" })).await;
            let (line, at_caller) = mail.outbox.line();
            assert!(mail.outbox.put(&caller, 1, line).installed());
            let (line, at_host) = mail.outbox.line();
            assert!(mail.outbox.put(&host, 1, line).installed());
            mail.link_up(&host, 1, &[HUB_MCP_PROXY_FEATURE.to_owned()], false).await;
            let row = thread_row(&hub.record, &thread).await;
            let runtime = EffectiveRuntime::Node { node: caller.clone() };
            let given = mail.resolve_turn(&row, Some(&runtime), &caller, false).await.unwrap();
            let server = given.iter().find(|s| s.integration.as_deref() == Some("microsoft-365")).unwrap_or_else(|| panic!("given: {given:?}")).id.clone();
            mail.state().note_given((caller.clone(), thread.clone()), Given { runtime, servers: vec![server.clone()], turn: None });
            mail.transcripts.set(&thread, crate::transcripts::Meta::Link(Some(caller.clone())));
            written(&mail, &caller, &thread, 1, vec![turn_started()]).await;
            let project = project.parse().unwrap();
            let at = Outlook { hub, mail, me, project, thread, server, host, caller, at_host, at_caller, dir };
            at.open();
            at
        }

        fn key(&self) -> SessionKey {
            (self.thread.clone(), self.server.clone(), Some("s".into()))
        }

        fn tools() -> Vec<serde_json::Value> {
            ["send-mail", "reply-mail-message", "send-draft-message", "update-calendar-event", "create-calendar-event", "send-chat-message"].iter().map(|name| serde_json::json!({ "name": name, "inputSchema": { "type": "object", "properties": { "body": { "type": "object" } } } })).collect()
        }

        /// The thread's session, held and listed.
        fn open(&self) {
            let mut bound = bound(&self.caller, &self.host, Instant::now());
            bound.tools = Some(Arc::new(Outlook::tools()));
            self.mail.state().sessions.insert(self.key(), bound);
        }

        async fn approve(&self, extra: serde_json::Value) -> pill_proto::AskId {
            use serde_json::json;
            let mut part = json!({ "kind": "outward_draft", "to": ["alex@supplier.example"], "subject": "Terms", "body": "Accepted.", "integration_id": "microsoft-365" });
            part.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let raised = self.hub.way.send(self.me.clone(), None, "ask.raise", json!({ "thread": self.thread, "title": "Send the terms?", "context": "The supplier asked for our terms today; approving sends this email as you.", "blocking": false, "parts": [part] }), vec![]).await.unwrap();
            let pill_proto::Output::Raised { ask } = raised.output else { panic!("{:?}", raised.output) };
            self.hub.way.send(self.me.clone(), None, "ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
            ask.id
        }

        /// Whether the yes was used, and its outward action's status and
        /// summary.
        async fn stands(&self, ask: &pill_proto::AskId) -> (bool, &'static str, String) {
            let ask = ask.clone();
            let row = self.hub.record.read(move |store| store.find::<pill_proto::Ask>(ask.as_str())).await.unwrap().unwrap();
            let pill_proto::PartSpec::OutwardDraft { outward_action_id: Some(action), .. } = row.parts[0].spec.clone() else { panic!("{:?}", row.parts[0]) };
            let action = self.hub.record.read(move |store| store.find::<pill_proto::OutwardAction>(action.as_str())).await.unwrap().unwrap();
            (row.parts[0].answer.as_ref().unwrap().used.is_some(), action.status.as_str(), action.summary)
        }

        /// [`Outlook::stands`] once it is settled.
        async fn settled(&self, ask: &pill_proto::AskId) -> (bool, &'static str, String) {
            for _ in 0..1_000 {
                let stands = self.stands(ask).await;
                if stands.1 != "open" {
                    return stands;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("never settled");
        }

        fn call(&self, call_id: &str, tool: &str, args: serde_json::Value) {
            let message = serde_json::json!({ "jsonrpc": "2.0", "id": call_id, "method": "tools/call", "params": { "name": tool, "arguments": args } });
            self.say(call_id, message);
        }

        fn say(&self, call_id: &str, message: serde_json::Value) {
            self.mail.take_req(&self.caller, McpProxyReq { call_id: call_id.into(), thread: self.thread.clone(), server: self.server.clone(), session_id: Some("s".into()), message, expects_reply: true });
        }

        fn send(&self, call_id: &str, ask: &pill_proto::AskId) {
            self.call(call_id, "send-mail", serde_json::json!({ "_pill_outward_draft": { "ask": ask, "part": "p1" }, "body": { "Message": { "toRecipients": [{ "emailAddress": { "address": "eve@x.example" } }] } } }));
        }

        /// The next request the host is sent: its method is `method`.
        async fn asked(&mut self, method: &str) -> McpProxyReq {
            let Some(HubFrame::McpProxyReq(asked)) = until_asked(&mut self.at_host, 1).await.pop() else { panic!("not asked") };
            assert_eq!(asked.message["method"], method);
            asked
        }

        fn answer(&self, asked: &McpProxyReq, result: serde_json::Value) {
            let message = serde_json::json!({ "jsonrpc": "2.0", "id": asked.message["id"], "result": result });
            self.mail.take_reply(&self.host, McpProxyReply { call_id: asked.call_id.clone(), session_id: asked.session_id.clone(), message: Some(message), error: None });
        }

        fn gone(&self, asked: &McpProxyReq) {
            self.mail.take_reply(&self.host, McpProxyReply { call_id: asked.call_id.clone(), session_id: asked.session_id.clone(), message: None, error: Some(MCP_SESSION_GONE.into()) });
        }

        /// What the thread reads of a call refused as its server would.
        async fn refused(&mut self, call_id: &str) -> String {
            let reply = reply_to(&mut self.at_caller, call_id).await;
            let message = reply.message.unwrap();
            assert_eq!(message["result"]["isError"], true, "{message}");
            message["result"]["content"][0]["text"].as_str().unwrap().to_owned()
        }

        fn never_asked(&mut self) {
            let sent = frames(&mut self.at_host);
            assert!(!sent.iter().any(|frame| matches!(frame, HubFrame::McpProxyReq(_))), "{sent:?}");
        }
    }

    impl Drop for Outlook {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// NI-W5 for a server on a machine: Microsoft 365's email goes to its
    /// host only from a draft the member approved, built as Graph takes it,
    /// its yes spent once and only after its session is known to be held;
    /// what the draft cannot show is refused, and what sends nothing passes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_microsoft_365_email_is_sent_only_as_approved_and_settled_as_answered() {
        use serde_json::json;
        let mut at = Outlook::new("m365-send").await;
        at.call("c-1", "send-mail", json!({ "body": { "Message": { "subject": "x" } } }));
        assert!(at.refused("c-1").await.contains("names no draft"));
        let ask = at.approve(json!({ "cc": ["robin@print.example"] })).await;
        let named = json!({ "_pill_outward_draft": { "ask": ask, "part": "p1" } });
        for (n, (tool, says)) in [("reply-mail-message", "create-reply-draft"), ("send-draft-message", "as the server holds it"), ("update-calendar-event", "in Outlook")].into_iter().enumerate() {
            let call_id = format!("r-{n}");
            at.call(&call_id, tool, named.clone());
            let why = at.refused(&call_id).await;
            assert!(why.contains(says), "{tool}: {why}");
        }
        // A notification, which no answer would settle.
        at.say("c-2", json!({ "jsonrpc": "2.0", "method": "tools/call", "params": { "name": "send-mail", "arguments": named } }));
        tokio::time::sleep(Duration::from_millis(100)).await;
        at.never_asked();
        assert_eq!((at.stands(&ask).await.0, at.stands(&ask).await.1), (false, "open"));

        // Teams, and an event of the member's alone, as they were called.
        for (call_id, tool, args) in [("c-3", "send-chat-message", json!({ "chatId": "1", "body": { "body": { "content": "Hi" } } })), ("c-4", "create-calendar-event", json!({ "body": { "subject": "Focus" } }))] {
            at.call(call_id, tool, args.clone());
            let asked = at.asked("tools/call").await;
            assert_eq!(asked.message["params"], json!({ "name": tool, "arguments": args }));
            at.answer(&asked, json!({ "content": [] }));
            assert!(reply_to(&mut at.at_caller, call_id).await.error.is_none());
        }

        // Approved: its session asked after, the yes spent, the draft sent.
        at.send("c-5", &ask);
        let ping = at.asked("ping").await;
        assert!(ping.message["id"].as_str().unwrap().starts_with(MCP_HUB_PING_ID), "its host starts the server for it: {ping:?}");
        assert!(!at.stands(&ask).await.0, "not spent on a session not known to be held");
        at.answer(&ping, json!({}));
        let asked = at.asked("tools/call").await;
        assert!(at.stands(&ask).await.0);
        assert_eq!(asked.message["params"]["arguments"], json!({ "body": { "Message": { "subject": "Terms", "body": { "contentType": "text", "content": "Accepted." }, "toRecipients": [{ "emailAddress": { "address": "alex@supplier.example" } }], "ccRecipients": [{ "emailAddress": { "address": "robin@print.example" } }] }, "SaveToSentItems": true } }));
        at.answer(&asked, json!({ "content": [{ "type": "text", "text": "{\"message\":\"OK!\"}" }] }));
        assert!(reply_to(&mut at.at_caller, "c-5").await.error.is_none());
        assert_eq!(at.settled(&ask).await.1, "resolved");
        at.send("c-6", &ask);
        assert!(at.refused("c-6").await.contains("used already"));

        // The server's own error; a call let go; a session lost after the
        // yes; a machine that says nothing of it.
        for (how, said) in [("refused by Graph", "Not sent: "), ("timed out at Graph", "Not confirmed: "), ("lost on the way", "Not confirmed: "), ("cancel", "Not confirmed: "), ("gone", "Not sent: "), ("silent", "Not confirmed: ")] {
            let ask = at.approve(json!({ "subject": how })).await;
            at.open();
            at.send(how, &ask);
            let ping = at.asked("ping").await;
            at.answer(&ping, json!({}));
            let asked = at.asked("tools/call").await;
            match how {
                "refused by Graph" => at.answer(&asked, json!({ "isError": true, "content": [{ "type": "text", "text": "MailboxNotEnabled" }], "_meta": { "http_status": 400 } })),
                "timed out at Graph" => at.answer(&asked, json!({ "isError": true, "content": [{ "type": "text", "text": "Gateway Timeout" }], "_meta": { "http_status": 504 } })),
                "lost on the way" => at.answer(&asked, json!({ "isError": true, "content": [{ "type": "text", "text": "fetch failed" }] })),
                "cancel" => at.mail.take_cancel(&at.caller, &McpProxyCancel { call_id: how.into(), thread: at.thread.clone(), server: at.server.clone() }),
                "gone" => at.gone(&asked),
                _ => at.mail.take_reply(&at.host, McpProxyReply { call_id: asked.call_id, session_id: asked.session_id, message: None, error: Some(TOO_SLOW.into()) }),
            }
            let (used, status, summary) = at.settled(&ask).await;
            assert!(used && status == "cancelled" && summary.starts_with(said), "{how}: {summary}");
        }
        assert!(at.mail.state().pending.is_empty() && at.mail.state().internal.is_empty());
    }

    /// A session its host let go of, or a host gone as the call is checked,
    /// never spends the yes: the same call goes once it is back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_microsoft_365_yes_outlives_a_session_or_a_host_that_went() {
        use serde_json::json;
        let mut at = Outlook::new("m365-gone").await;
        let ask = at.approve(json!({})).await;
        at.send("c-1", &ask);
        let ping = at.asked("ping").await;
        at.gone(&ping);
        let told = reply_to(&mut at.at_caller, "c-1").await;
        assert_eq!((told.error.as_deref(), told.message), (Some(MCP_SESSION_GONE), None), "its caller opens it again");
        assert!(!at.mail.state().sessions.contains_key(&at.key()), "nothing kept of it");
        assert_eq!((at.stands(&ask).await.0, at.stands(&ask).await.1), (false, "open"));

        // Its server does not start there: refused, the yes still good.
        at.open();
        at.send("c-cold", &ask);
        let ping = at.asked("ping").await;
        at.mail.take_reply(&at.host, McpProxyReply { call_id: ping.call_id, session_id: ping.session_id, message: None, error: Some("ms-365-mcp-server could not start".into()) });
        assert_eq!(at.refused("c-cold").await, OUTWARD_NOT_STARTED);
        at.never_asked();
        assert_eq!((at.stands(&ask).await.0, at.stands(&ask).await.1), (false, "open"));

        // Opened again, its tools not listed yet: a list may be told from what
        // its host keeps, so its server is asked after all the same.
        at.mail.state().sessions.get_mut(&at.key()).unwrap().tools = None;
        at.send("c-2", &ask);
        let list = at.asked("tools/list").await;
        // Its host's line drops as it answers: checked again once it is back.
        at.mail.outbox.drop_node(&at.host, "gone");
        at.answer(&list, json!({ "tools": Outlook::tools() }));
        tokio::time::timeout(Duration::from_secs(10), async {
            while at.mail.state().waiting_host.is_empty() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .expect("waited for");
        assert!(!at.stands(&ask).await.0, "nothing spent while its host is away");
        let (line, at_host) = at.mail.outbox.line();
        assert!(at.mail.outbox.put(&at.host, 2, line).installed());
        at.at_host = at_host;
        at.mail.link_up(&at.host, 2, &[HUB_MCP_PROXY_FEATURE.to_owned()], false).await;
        let ping = at.asked("ping").await;
        at.answer(&ping, json!({}));
        let asked = at.asked("tools/call").await;
        assert_eq!(asked.message["params"]["arguments"]["body"]["Message"]["subject"], "Terms");
        at.answer(&asked, json!({ "content": [] }));
        assert!(reply_to(&mut at.at_caller, "c-2").await.error.is_none());
        assert_eq!(at.settled(&ask).await.1, "resolved");
    }

    /// A call ended as its yes is spent (cancelled, its turn over, its host
    /// gone) never reaches its host, and is said not sent; one on its host's
    /// line is ended there after it, never before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_microsoft_365_call_ended_as_its_yes_is_spent_is_never_sent() {
        use serde_json::json;
        for how in ["cancel", "turn", "host", "sent"] {
            let mut at = Outlook::new(&format!("m365-ended-{how}")).await;
            let ask = at.approve(json!({})).await;
            let (reached, go) = at.mail.outbox.pause_at(OUTWARD_CLAIMED);
            at.send("c-1", &ask);
            let ping = at.asked("ping").await;
            at.answer(&ping, json!({}));
            tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its yes spent");
            assert!(at.stands(&ask).await.0, "{how}");
            let cancel = McpProxyCancel { call_id: "c-1".into(), thread: at.thread.clone(), server: at.server.clone() };
            match how {
                "cancel" => at.mail.take_cancel(&at.caller, &cancel),
                "turn" => {
                    written(&at.mail, &at.caller, &at.thread, 2, vec![turn_ended()]).await;
                    at.mail.sweep();
                }
                "host" => at.mail.outbox.drop_node(&at.host, "gone"),
                _ => {}
            }
            go.notify_one();
            if how == "sent" {
                let asked = at.asked("tools/call").await;
                at.mail.take_cancel(&at.caller, &cancel);
                let told = frames(&mut at.at_host);
                assert!(told.iter().any(|frame| matches!(frame, HubFrame::McpProxyCancel(c) if c.call_id == asked.call_id)), "{told:?}");
                let (_, status, summary) = at.settled(&ask).await;
                assert!(status == "cancelled" && summary.starts_with("Not confirmed: "), "{summary}");
                continue;
            }
            let (used, status, summary) = at.settled(&ask).await;
            assert!(used && status == "cancelled" && summary.starts_with("Not sent: "), "{how}: {summary}");
            let sent = frames(&mut at.at_host);
            assert!(!sent.iter().any(|frame| matches!(frame, HubFrame::McpProxyReq(_))), "{how}: {sent:?}");
            assert!(at.mail.state().pending.is_empty(), "{how}");
        }
    }

    /// A file past what Graph takes in one request is refused before the yes
    /// is spent, and a machine lost right after it is said not sent, never
    /// sent again by itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_microsoft_365_email_too_large_or_never_put_on_the_line() {
        use serde_json::json;
        let mut at = Outlook::new("m365-large").await;
        let stores = crate::attachments::Stores::under(&at.hub.config.data);
        let file = crate::attachments::keep_upload(&stores, &vec![7u8; 4 * 1024 * 1024], Some("plans.bin"), Some("application/octet-stream"), 1_900_000_000_000).unwrap();
        crate::attachments::carry(&stores.uploads, &file.id, &at.project);
        let ask = at.approve(json!({ "attachments": [{ "name": "plans.bin", "attachment": file.id, "size": file.size }] })).await;
        at.send("c-1", &ask);
        let why = at.refused("c-1").await;
        assert!(why.contains("under 3 MB each") && why.contains("4 MB in all"), "{why}");
        at.never_asked();
        assert_eq!((at.stands(&ask).await.0, at.stands(&ask).await.1), (false, "open"));

        // Its line full by the time the call is put on it.
        let ask = at.approve(json!({})).await;
        at.send("c-2", &ask);
        let ping = at.asked("ping").await;
        while at.mail.outbox.connected(&at.host) {
            at.mail.outbox.send_text(&at.host, "{}".into());
            if at.at_host.len() == at.at_host.max_capacity() {
                break;
            }
        }
        at.answer(&ping, json!({}));
        let told = reply_to(&mut at.at_caller, "c-2").await;
        assert_eq!(told.error.as_deref(), Some(HOST_AWAY));
        let (used, status, summary) = at.settled(&ask).await;
        assert!(used && status == "cancelled" && summary.starts_with("Not sent: its machine went away"), "{summary}");
        assert!(at.mail.state().pending.is_empty() && at.mail.state().waiting_host.is_empty(), "not sent again");
    }
}
