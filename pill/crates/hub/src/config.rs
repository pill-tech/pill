//! How the hub was started.

use std::path::{Path, PathBuf};

/// The least `PILL_HUB_SANDBOX_IDLE_MS` is taken as: a thread's sandbox is
/// never stopped sooner after its last use.
pub const SANDBOX_IDLE_LEAST_MS: u64 = 60_000;

/// How often the `pill-hub` program looks for a release when
/// `PILL_HUB_RELEASE_CHECK_MS` is not set: every 6 hours.
pub const DEFAULT_RELEASE_CHECK_MS: u64 = 6 * 3_600_000;

/// What a thread is told, as the hub's own system message (never a
/// member's), when it is taken up again by itself after its harness
/// crashed under it (HC-R2 C4) or its hub, node or host restarted
/// mid-turn (C6). Nobody is asked, and nobody has to say "continue".
pub const RECOVERY_PICKUP_PROMPT: &str = "Continue where you left off. If you were editing local files or drafts, check what is already saved before continuing. If you were in the middle of an outside or irreversible action, double-check whether it already completed before repeating it.";

/// Everything the hub is told at start. A harness's, a model's and a
/// provider's name are data: none has a default here.
#[derive(Clone, Debug)]
pub struct Config {
    /// The hub's folder: the record, the transcripts, its own keys, and the
    /// local socket unless `socket` says otherwise.
    pub data: PathBuf,
    /// Where nodes dial in. Port 0 takes any free port.
    pub nodes: String,
    /// The local socket commands come in on.
    pub socket: PathBuf,
    /// How often the record's tick runs.
    pub tick_ms: u64,
    /// How often the Assistant's waiting notices (bundled, quiet hours)
    /// are let out once their window ends.
    pub assistant_flush_ms: u64,
    /// How often the hub looks for a password manager's source due, and does the
    /// vault's upkeep, beside at once as a machine that syncs comes back. None:
    /// never by itself, for a test that syncs by hand and would else meet a run
    /// of the hub's own.
    pub vault_sync_tick_ms: Option<u64>,
    /// The least time between two writes of the transcript store. Pieces
    /// that arrive in between are written together.
    pub group_ms: u64,
    /// The most pieces written together.
    pub group_max: usize,
    /// How many pieces may wait to be written before nodes are made to wait.
    pub backlog: usize,
    /// How long a new connection has to say hello.
    pub hello_ms: u64,
    /// How many frames may wait for one node's connection before the node
    /// is cut off as too slow and left to catch up when it dials again.
    pub node_queue: usize,
    /// How long a stopping hub waits for what it holds to be written and
    /// for its connections to be told, before it stops anyway.
    pub drain_ms: u64,
    /// When a drain runs out of time with this machine's node still up: how
    /// long the node has after a SIGTERM to exit cleanly before a SIGKILL.
    pub drain_grace_ms: u64,
    /// How often the program hands back to the system the memory it has
    /// freed and still holds (a burst of pieces leaves much of it). Zero
    /// never.
    pub trim_ms: u64,
    /// How often a running turn's row in the record is brought up to its
    /// last piece, at most. Zero never.
    pub progress_ms: u64,
    /// How often the runner's watch sends a canary down its queue
    /// ([`crate::runner::health`], `PILL_HUB_RUNNER_CANARY_MS`). Zero never.
    pub runner_canary_ms: u64,
    /// A runner lag this long is warned of in the log
    /// (`PILL_HUB_RUNNER_WARN_MS`). Zero never.
    pub runner_warn_ms: u64,
    /// A runner lag this long is a stall: said in the log, and `/healthz`
    /// fails (`PILL_HUB_RUNNER_STALL_MS`). Zero never, a bypass.
    pub runner_stall_ms: u64,
    /// While the runner is warned of or stalled, how often it is said again
    /// (`PILL_HUB_RUNNER_DIAG_EVERY_MS`).
    pub runner_diag_every_ms: u64,
    /// How long a node may be away before its running turns are called
    /// failed. The node keeps what it has not had acknowledged and sends it
    /// when it returns, so this is generous.
    pub node_away_ms: u64,
    /// Whether a high topic match alone wakes a thread at rest for stale
    /// work (`stale_work::ReactivePolicy::wake_idle_topic`). Off: only
    /// concrete overlap (the same deliverable, a path it works on, an item
    /// it holds) cold-wakes one; a topic match is told on its next turn,
    /// and a running thread is steered all the same. On, it is so in every
    /// project; off, in those whose policy asks for it
    /// (`CheckInPolicy::stale_work_idle_wakes`: `all`).
    pub stale_wake_idle_topic: bool,
    /// How long a turn may wait for a node to run it before it is called
    /// failed.
    pub no_node_ms: u64,
    /// The longest a new thread's better name, from the small model Naming
    /// runs on, waits behind its first turn: asked for once the turn says
    /// something or ends, else after this, so a harness's own start never
    /// shares the machine with Naming's (`Runner::hold_naming`). Tests set
    /// the field itself.
    pub naming_held_ms: u64,
    /// Cloud thread sandboxes: how long one may sit idle (no turn, nothing
    /// new) before it is stopped and snapshotted (`PILL_HUB_SANDBOX_IDLE_MS`),
    /// how often idle ones are looked for (`PILL_HUB_SANDBOX_CHECK_MS`), and
    /// how long a turn waits for its sandbox to be made or woken before it
    /// is called failed (`PILL_HUB_SANDBOX_WAKE_MS`, 420 s): longer than all
    /// the time its repositories may take to be seeded (`sandbox_seed`), so
    /// that there is time left to make, boot and reach it.
    pub sandbox_idle_ms: u64,
    pub sandbox_check_ms: u64,
    pub sandbox_wake_ms: u64,
    /// The first wait before a thread's cloud sandbox that could not be
    /// made or woken for now is woken again for what waits parked in its
    /// queue; each try since doubles it (15 s, 30 s, 60 s, 2 min, 4 min,
    /// 8 min, then 15 min), until `pending_recovery_ttl_ms` is out
    /// (`PILL_HUB_SANDBOX_WAKE_RETRY_MS`, 15 s). The first wait is never
    /// shorter than `crash_resume_ms`; no later one is past `retry_most_ms`,
    /// or past the first wait where that is the longer. Apart from
    /// `no_node_ms`, which is how long a turn waits for a node.
    pub sandbox_wake_retry_ms: u64,
    /// How long a sandbox going to sleep has to say it took back its grants
    /// (`PILL_HUB_SANDBOX_REVOKE_MS`; `sandbox_links::REVOKE_WITHIN` by
    /// default). Tests, whose stand-ins may never answer, set it smaller.
    pub sandbox_revoke_ms: u64,
    /// The most each provider has to answer a `sandboxes.list` that asks
    /// several at once (`board::LIST_EACH_WITHIN`, 20 s), kept under the
    /// hub's own deadline for a read whatever it is. Tests set it smaller.
    pub sandbox_list_each_ms: u64,
    /// The most each provider has to be counted as one is added or changed
    /// (`places::COUNT_WITHIN`, 10 s): the answer waits for no slower one,
    /// which the next round counts. Tests set it smaller.
    pub sandbox_count_within_ms: u64,
    /// Threads' sandboxes boot from a warm base the hub saves, where their
    /// provider keeps them (`PILL_HUB_SANDBOX_WARM_BASES`, on).
    pub sandbox_warm_bases: bool,
    /// What readies a warm base's staging sandbox before it is saved; None:
    /// the hub's own (`sandbox_warm::STAGING`). Tests alone.
    pub sandbox_warm_staging: Option<String>,
    /// How long a provider whose warm base failed waits before one is made
    /// again, doubled each failure up to six hours (15 minutes).
    pub sandbox_warm_backoff_ms: u64,
    /// Where a thread's fresh sandbox works, and its project's repositories
    /// are cloned (`PILL_HUB_SANDBOX_WORKSPACE`, `/workspace`).
    pub sandbox_workspace: String,
    /// How long and how large seeding a fresh sandbox with its project's
    /// repositories may be, and the `git` the hub clones them with.
    pub sandbox_seed: crate::sandbox_git::SeedLimits,
    /// The port the sandbox server listens on in a thread's sandbox.
    pub sandbox_port: u16,
    /// Take a plain `http://` endpoint on a loopback address from a
    /// sandbox plugin. Tests alone: never set in a shipped hub.
    pub sandbox_loopback_endpoints: bool,
    /// The `pill-node` put into a thread's sandbox that has none, or one of
    /// another release (`PILL_HUB_SANDBOX_NODE_BIN`). None: the one beside
    /// the hub's own program, else the release's, fetched and verified
    /// ([`crate::sandbox_bin`]).
    pub sandbox_node_bin: Option<PathBuf>,
    /// How long a node may hold a turn's message it took without showing
    /// the turn begin, sending nothing and saying the thread is not
    /// running, before the hub ends the turn (`PILL_HUB_GHOST_TURN_MS`).
    pub ghost_turn_ms: u64,
    /// Idle past this, a thread's prompt cache is cold and it may be
    /// compacted before its turn ([`crate::runner::compaction`]): five
    /// minutes. Only a debug build reads `PILL_HUB_COLD_BOUNDARY_MS`, for
    /// its tests: a released hub never compacts a hotter session.
    pub cold_boundary_ms: pill_proto::Millis,
    /// How long a Claude Code thread's prompt cache lasts once its role or
    /// thread opts into the 1-hour lifetime (`prompt_cache_ttl: 1h`): what
    /// a pre-expiry idle compaction is timed against for it
    /// ([`crate::runner::idle_compaction::LONG_CACHE_TTL_MS`], an hour). Only a
    /// debug build reads `PILL_HUB_LONG_CACHE_TTL_MS`, for its tests.
    pub long_cache_ttl_ms: pill_proto::Millis,
    /// How long before its prompt cache would go cold an idle thread is
    /// compacted where the workspace asks (`idle_compact`) and names no
    /// lead of its own. None: thirty seconds
    /// ([`pill_proto::IdleCompact::DEFAULT_LEAD_MS`]). Only a debug build
    /// reads `PILL_HUB_PRE_EXPIRY_LEAD_MS`, for its tests.
    pub pre_expiry_lead_ms: Option<pill_proto::Millis>,
    /// How long a compaction turn of the hub's own may run, or wait to
    /// begin, before it is stopped or let go and its message runs
    /// ([`crate::runner::compaction::COMPACT_DEADLINE`], fifteen minutes).
    /// Only a debug build reads `PILL_HUB_COMPACT_DEADLINE_MS`, for its tests.
    pub compact_deadline_ms: u64,
    /// How long after a wiki review's turn its discussion is compacted
    /// warm (`runner::idle_compaction::WIKI_COMPACT_AFTER`, fifteen
    /// seconds). Only a debug build reads `PILL_HUB_WIKI_COMPACT_AFTER_MS`,
    /// for its tests.
    pub wiki_compact_after_ms: u64,
    /// How long what the record tells a Hive thread gathers before a turn
    /// is asked for, so what comes close together is one turn.
    pub gather_ms: u64,
    /// How long a running turn may show nothing new before it is nudged, for
    /// a thread whose project sets no time of its own.
    pub quiet_after_ms: Option<u64>,
    /// How old a project or Hive thread's registration in the work registry
    /// gets before it is reminded: steered into its running turn, or told
    /// before its next one (`PILL_REGISTRY_NUDGE_MS`, an hour; at least a
    /// minute from the environment).
    pub registry_nudge_ms: i64,
    /// How often the record sweeps the board for lapsed leases and due
    /// schedules (`PILL_HUB_LEASE_SWEEP_MS`, 5 s). A lease is also seen
    /// lapsed the moment anyone touches its task.
    pub lease_sweep_ms: i64,
    /// What a nudge says.
    pub nudge: String,
    /// What a thread is told, as the hub's own system message, when it is
    /// taken up again by itself: its turn cut under it, its harness crashed
    /// (C4), or its hub, node or host restarted mid-turn (C6)
    /// (`PILL_HUB_CARRY_ON`, [`RECOVERY_PICKUP_PROMPT`]).
    pub carry_on: String,
    /// The first wait before a turn whose harness crashed is taken up
    /// again; each crash in a row with no progress since doubles it, never
    /// past `retry_most_ms` (`PILL_HUB_CRASH_RESUME_MS`, 2 s).
    pub crash_resume_ms: u64,
    /// How many crashes in a row with no progress between them a thread is
    /// taken up again after, by itself; past them it fails with why
    /// (`PILL_HUB_MAX_CRASH_RESUMES`, 3). Progress resets the count.
    pub max_crash_resumes: u8,
    /// How many times in all one chain of turns is taken up again by
    /// itself after crashes or boots, progress or not, before it fails
    /// with why (`PILL_HUB_MAX_TOTAL_CRASH_RESUMES`, 8): a crash that comes
    /// back the same way after a little work each time is never picked up
    /// for good. A member's message or the chain's end counts again from
    /// none.
    pub max_total_crash_resumes: u8,
    /// How long a turn ended while its node was away is kept to be taken
    /// up again once the node is back (`PILL_HUB_PENDING_RECOVERY_TTL_MS`,
    /// 4 h): past it, it is let go with one short note, never picked up
    /// days later.
    pub pending_recovery_ttl_ms: u64,
    /// How far apart the turns a node or hub that came back takes up again
    /// are handed, in Ranked Outcomes order, so a reboot never starts every
    /// harness at once (`PILL_HUB_RECOVERY_STAGGER_MS`, 1.5 s).
    pub recovery_stagger_ms: u64,
    /// What a turn its harness was refused a sign-in for is told when it
    /// runs once more, on a fresh process (`PILL_HUB_SIGNIN_AGAIN`).
    pub signin_again: String,
    /// How many times in all one turn refused a sign-in is run once more
    /// on a fresh process (`PILL_HUB_MAX_SIGNIN_RUNS`, 8; B110). A run once
    /// more refused again before its harness wrote anything fails at once
    /// (the sign-in itself is wrong); one that made progress first (a
    /// leased token that lapsed again in a long turn) runs once more again,
    /// up to this many in all, so a harness refused again after a little
    /// work each time never runs round for good.
    pub max_signin_runs: u8,
    /// What a turn that failed on a passing fault of its provider (a
    /// stream cut, a 5xx, Google's `Request contains an invalid argument`)
    /// is told when it runs again, on a fresh process
    /// (`PILL_HUB_TRANSIENT_AGAIN`, B69).
    pub transient_again: String,
    /// How long the second run again in a row after a passing fault of its
    /// provider waits, the first going at once
    /// (`PILL_HUB_TRANSIENT_RESUME_MS`): doubled for each one after it, never
    /// past `retry_most_ms`. At 30 s a turn's runs again span three and a
    /// half minutes ([`crate::runner::MAX_TRANSIENT_RESUMES`]), so an outage
    /// of a few minutes does not spend them all while it lasts. Apart from
    /// `retry_least_ms`, which floors a wait an error names, and which the
    /// faults of Pill's own (its gateway or relay away) wait.
    pub transient_resume_ms: u64,
    /// How long a turn that stopped at a usage or rate limit, or another
    /// error its provider says to try again after, waits before it is run
    /// again, when the error does not say how long. It holds its room
    /// meanwhile, and is tried again on this interval until it gets through.
    pub retry_ms: u64,
    /// The longest a `Retry-After` the error names is waited, at most.
    pub retry_most_ms: u64,
    /// The shortest wait before a held turn is run again, whatever the
    /// error says, so a limit that names no wait or a tiny one is never
    /// tried again in a hot loop.
    pub retry_least_ms: u64,
    /// How many times a turn is run again after limits before it fails
    /// with the error it last stopped at.
    pub retry_tries_most: u32,
    /// How long after its first limit a turn is still run again; past this
    /// it fails with the error it last stopped at.
    pub retry_for_most_ms: u64,
    /// How long a turn of Codex Security waits for its API provider to
    /// answer before the hub posts its one notice of the wait.
    pub provider_notice_after_ms: u64,
    /// What a thread is told when its turn is run again after a limit.
    pub retry_text: String,
    /// How often each harness's usage-limit watch looks whether the
    /// harness has capacity again (`PILL_HUB_LIMIT_WATCH_MS`, at least
    /// [`crate::limit_watch::LEAST_WATCH_MS`]): one look per harness, however
    /// many threads wait on it ([`crate::limit_watch`]).
    pub limit_watch_ms: u64,
    /// The step between one thread and the next woken when a harness's
    /// usage-limit watch sees capacity again, in priority order
    /// (`PILL_HUB_LIMIT_DRAIN_STEP_MS`, `0`: no step): a recovery never
    /// sends every waiting thread back at the same moment.
    pub limit_drain_step_ms: u64,
    /// Each woken thread's own bounded share of a moment on top of its
    /// step (`PILL_HUB_LIMIT_DRAIN_JITTER_MS`), fixed per thread and try.
    pub limit_drain_jitter_ms: u64,
    /// The latest any thread's step lands in a recovery drain
    /// (`PILL_HUB_LIMIT_DRAIN_MAX_DELAY_MS`): past it, the rest wake
    /// together, within their jitter.
    pub limit_drain_max_delay_ms: u64,
    /// The harness of a thread whose role names none and whose model
    /// does not decide it.
    pub harness: Option<String>,
    /// The one address for model requests, as a node reaches it. Every
    /// node is sent it with each harness's settings.
    pub models_address: Option<String>,
    /// The hub's own https address (`PILL_HUB_ADDRESS`). A hub that starts
    /// at the address a move was under way to finishes the move.
    pub address: Option<String>,
    /// The token of a move to this machine (`PILL_HUB_MOVE_TOKEN`): a hub
    /// started from a moved record with it finishes the move.
    pub move_token: Option<String>,
    /// How long a move's export gives running turns to finish
    /// (`PILL_HUB_MOVE_DRAIN_MS`).
    pub move_drain_ms: u64,
    /// The machine's address on the tailnet (`PILL_HUB_TAILSCALE_URL`):
    /// given, it is not looked for; `off`, there is none.
    pub tailscale_url: Option<String>,
    /// The hub's address on the local network (`PILL_HUB_LAN_URL`): given,
    /// it is not looked for; `off`, there is none. Left out, it is found
    /// from the clients' address and the machine's own address.
    pub lan_url: Option<String>,
    /// How long a screen that showed a pairing link waits for a member to
    /// approve it (`PILL_HUB_PAIRING_WAIT_MS`), at most three minutes.
    /// Left out: three minutes.
    pub pairing_wait_ms: Option<u64>,
    /// How long a screen's stream through the pill.link relay, or straight
    /// to the hub on `/e2e`, may say nothing before it is closed
    /// (`PILL_HUB_RELAY_UNAUTH_MS`): the WebSocket upgrade (on `/e2e`), the
    /// end-to-end handshake and the first `pair` or `hello`, together, by
    /// one deadline from when its slot is taken. Left out: 30 seconds.
    pub relay_unauth_ms: Option<u64>,
    /// How many screens may be proving themselves through the relay at
    /// once (`PILL_HUB_RELAY_UNAUTH_LIMIT`); more are turned away at once.
    /// Straight to the hub as many again, a quarter of them from one address,
    /// and as many from this machine ([`crate::e2e`]). Left out: 32.
    pub relay_unauth_limit: Option<u64>,
    /// The address a node on another machine dials (`PILL_HUB_NODES_URL`),
    /// as a join command names it. Left out: the tailnet's host and the
    /// nodes' port, or the address nodes are taken on.
    pub nodes_url: Option<String>,
    /// How pill.dev is installed on another machine (`PILL_HUB_INSTALL`),
    /// as a join command says it.
    pub install: String,
    /// How long an idle thread keeps its processes on a node, where the
    /// workspace sets it.
    pub idle_ms: Option<u64>,
    /// How long a node waits to hear whether a helper may start, where the
    /// workspace sets it.
    pub helper_wait_ms: Option<u64>,
    /// How long a node waits for the answer to a call of one of the hub's
    /// tools, where the workspace sets it.
    pub tool_wait_ms: Option<u64>,
    /// The longest one blocking `thread_ask_peer` call is held, lower than
    /// [`pill_proto::PEER_CALL_MOST`] only (a longer one is held to it):
    /// for tests, and harnesses with a shorter ceiling for a tool call.
    pub peer_call_most_ms: Option<u64>,
    /// The longest a call is held for a thread whose harness has a ceiling
    /// for a tool, lower than [`crate::call_hold::most_for`] only (a longer
    /// one is held to it): for tests.
    pub harness_hold_most_ms: Option<u64>,
    /// The longest a call of a thread's in flight spares its turn from
    /// quiet handling. It lowers both bounds of that sparing: how long the
    /// turn's oldest call has been held, and how long the turn itself has
    /// been quiet, whatever calls it is in (`on_quiet` and
    /// `on_quiet_decided`). Held to 1 ms at least and
    /// [`crate::tools::CALLING_MOST`] at most, so it only ever lowers it:
    /// for tests.
    pub calling_most_ms: Option<u64>,
    /// How long a caller waits for a node to answer a steer or an interrupt.
    pub order_ms: u64,
    /// Whether a commit of the record is forced to disk before its callers
    /// are answered. Off, a commit survives the hub stopping, but the last
    /// ones may be lost if the machine loses power.
    pub forced: bool,
    /// Whether the app offers the Redpill release track in Settings
    /// (`PILL_HUB_REDPILL`, off by default; read by [`redpill_flag`]). Off,
    /// a workspace on Stable never sees the track switcher, and one already
    /// on Redpill still sees it so it can switch back. Switching tracks
    /// (`workspace.set_release_channel`) and the release checks are the same
    /// either way: this only says what the app shows.
    pub redpill_enabled: bool,
    /// The parts of the app this hub offers its screens, set by hand over
    /// what its release track offers (`PILL_HUB_FEATURES`, else
    /// `PILL_FEATURES`; its words are
    /// [`pill_proto::features::resolve_features`]'s). None: its track's
    /// alone. Unfinished parts are on only where this names them, so it is
    /// for review and test hubs kept apart.
    pub features_override: Option<String>,
    /// A review hub's reviewer pairing link (`PILL_HUB_REVIEW_MODE`, off by
    /// default; read by [`review_hub_of`]). None on every hub but one run
    /// for app store reviewers: there a reviewer link is refused, a pairing
    /// link waits for a member's approval and lasts fifteen minutes, and
    /// any reviewer link left from a review run is revoked at start.
    pub review: Option<ReviewHub>,
    /// How often the hub looks for a release on its channel, in
    /// milliseconds. `Some(0)`: never. `None`: the program's default
    /// ([`DEFAULT_RELEASE_CHECK_MS`]). `Some(ms)`: every `ms`. `Some(0)` in
    /// [`Config::at`], so a hub started as a library (every test, every
    /// demo) never asks `releases.pill.dev`; [`Config::from_env`], the
    /// `pill-hub` program's, is `None` unless `PILL_HUB_RELEASE_CHECK_MS`
    /// names a number. A switch of tracks looks only while checks are on.
    pub release_check_ms: Option<u64>,
    /// The program of the gateway for model requests, which the hub starts
    /// and keeps running. None: the hub keeps no gateway.
    pub gateway: Option<PathBuf>,
    /// The node program the hub starts for this machine and keeps running,
    /// on a local socket. None: this machine runs no node of the hub's (a
    /// node elsewhere can still dial in).
    pub local_node: Option<PathBuf>,
    /// The name this machine's node is paired under.
    pub local_node_name: String,
    /// The harness defaults, one JSON file each. At start a harness with no
    /// row yet gets one from its file; a row is never overwritten. None:
    /// no harness is given a row.
    pub harnesses: Option<HarnessDefaults>,
    /// Where the gateway takes model requests. Port 0 takes a free port
    /// once, and keeps it for the hub's later starts, until it is found
    /// taken by another program, as the hub starts or before it starts the
    /// gateway again, and a new one is taken.
    pub models_listen: String,
    /// More of the gateway's own settings, as a JSON object in a file: its
    /// waits, its picker's set times.
    pub gateway_settings: Option<PathBuf>,
    /// The commands a thread is offered as tools, where not every command a
    /// thread may send: each by its name (`item.file`) or its group's with
    /// a star (`item.*`). None: all of them. An empty list: none.
    pub tools: Option<Vec<String>>,
    /// How each kind of thread is listed its tools (`PILL_HUB_TOOL_SURFACE`):
    /// every tool it may call, or its tier's core list and the two tools that
    /// reach the rest (`tool_find`, `tool_run`). Every kind is listed the
    /// tiered surface unless told otherwise ([`ToolSurfaces::default`]).
    pub tool_surface: ToolSurfaces,
    /// How many records of model requests are kept, and for how long.
    pub requests_keep: u64,
    pub requests_keep_ms: i64,
    /// Where clients dial in for the feed that keeps their copy current.
    /// Port 0 takes any free port. None: no client is let in.
    pub clients: Option<String>,
    /// How many pieces of a thread may wait for one listener before it is
    /// let go and listens again.
    pub clients_room: usize,
    /// The master key `pill-hub run` took out of its environment
    /// (`PILL_MASTER_KEY_HEX`) before its runtime started. None: found as
    /// [`crate::keys::kek`] says.
    pub master_key: Option<crate::keys::Kek>,
    /// The desktop app that runs this hub, as `pill-hub run` took it out of
    /// its environment ([`crate::desktop_control::take_env`]). None: no app
    /// does, or an older one that says nothing of its update.
    pub desktop_control: Option<crate::desktop_control::Access>,
    /// The version of the app this hub serves, said to every client in its
    /// welcome (`PILL_APP_VERSION`, else the hub's own version and the
    /// commit it was built from, so a rebuild changes it): a client that
    /// sees it change offers a reload.
    pub app_version: String,
    /// The small chat model that answers what only needs deciding when the
    /// workspace names no decision model, or its provider fails.
    pub decide_chat: Option<crate::decisions::ChatFallback>,
    /// Memory's fast planner and the enrichment of curated writes
    /// (`recall_plan`): on for a hub run from its environment unless
    /// `PILL_HUB_MEMORY_ASSIST` is `off`; off for one made in code (tests),
    /// which turns them on for its own decider where it wants them.
    pub memory_assist: bool,
    /// Connected built-in integrations kept at the versions this hub pins
    /// (`crate::integrations::reconcile`): on for a hub run from its
    /// environment unless `PILL_HUB_INTEGRATION_RECONCILE` is `off`; off for
    /// one made in code (tests, demos), which sends no machine an install it
    /// did not ask for.
    pub integration_reconcile: bool,
    /// A folder of forge tool shapes to use instead of those that ship.
    pub forges: Option<PathBuf>,
    /// Where the webhook listener for channels listens (`/hooks/<channel
    /// id>`). Port 0 takes any free port. None: no webhooks are taken.
    pub hooks: Option<String>,
    /// The public address that reaches the webhook listener, given to a
    /// channel's plugin as its webhook address.
    pub hooks_url: Option<String>,
    /// How often open pull requests are read again from their forges.
    pub prs_ms: u64,
    /// One interval every integration profile's health is checked at,
    /// unjittered, at least 1000 ms (`PILL_INTEGRATION_HEALTH_CHECK_MS`;
    /// tests and live E2E). None: each by its kind
    /// (`crate::integrations::health`).
    pub integration_health_ms: Option<u64>,
    /// The folder of built-in channel plugins, each in a folder of its
    /// own, installed in the record when the hub starts
    /// (`PILL_HUB_PLUGINS`; else the one beside the hub's program).
    pub plugins: Option<PathBuf>,
    /// How often each channel's plugin is asked how it is
    /// (`PILL_HUB_CHANNEL_CHECK_MS`): each answer reaches the record with
    /// when the next is due.
    pub channel_check_ms: u64,
    /// pill-router's grant broker (`PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL`,
    /// its key `PILL_HUB_ANTIGRAVITY_GRANT_BROKER_KEY`, else the hub secret
    /// [`crate::grant_broker::KEY_SECRET`]): where set, Antigravity on its
    /// own account runs on an account leased from the router's pool
    /// ([`crate::grant_broker`]).
    pub antigravity_grant_broker: Option<crate::grant_broker::BrokerSettings>,
    /// A shadow hub, on a copy of a workspace's folder (Memory's benchmark,
    /// `examples/recall_bench.rs`): the record (its schema steps and the
    /// curated tier's reconcile), keys, transcripts and the way in are
    /// opened, and nothing else is begun. No channel, routine, relay,
    /// direct screen line, gateway, local node, listener (nodes, clients,
    /// webhooks, the hub's socket), sandbox sweep or warm base, job sweep,
    /// pill-router sync or lease upkeep, update rollout, pull-request
    /// follow, record tick, background sweep or enricher; the runner hears
    /// nothing, so nothing is dispatched; a move's token or a demotion
    /// never changes the folder's files. A copy carries the live hub's
    /// keys, so any of those would act as the live hub. Set in code alone,
    /// never from the environment (false).
    pub shadow: bool,
    /// The most bytes the derived asset cache keeps
    /// (`PILL_DERIVED_CACHE_BYTES`, [`crate::derived_assets`]).
    pub derived_cache_bytes: u64,
    /// The optional Vault password is offered whatever the hub's track or
    /// [`Config::features_override`] says (`PILL_HUB_VAULT_PASSWORD=1`,
    /// off by default, read as [`redpill_flag`] reads its own): said to
    /// screens as `feat:vault_password`, and one may be set. Off, that is
    /// the track's and the override's to say; where they do not offer it
    /// none is set, and a vault locked already stays locked, and is still
    /// unlocked, changed and turned off.
    pub vault_password_enabled: bool,
}

/// The default of [`Config::derived_cache_bytes`]: 512 MiB.
pub const DERIVED_CACHE_BYTES: u64 = 512 << 20;

/// Where the harness defaults are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HarnessDefaults {
    /// Each JSON file in a folder.
    Folder(PathBuf),
    /// Those that ship inside the hub's program (`pill/harnesses/`).
    Shipped,
}

/// The harness defaults that ship inside the hub's program.
pub const SHIPPED_HARNESSES: &[(&str, &str)] = &[
    ("antigravity.json", include_str!("../../../harnesses/antigravity.json")),
    ("claude-code.json", include_str!("../../../harnesses/claude-code.json")),
    ("codex-security.json", include_str!("../../../harnesses/codex-security.json")),
    ("codex.json", include_str!("../../../harnesses/codex.json")),
    ("muse.json", include_str!("../../../harnesses/muse.json")),
    ("opencode.json", include_str!("../../../harnesses/opencode.json")),
    ("pi.json", include_str!("../../../harnesses/pi.json")),
];

/// Files the shipped defaults name as a file's body (`body_from`), by the
/// path they give, under `pill/harnesses/`: kept as files of their own in
/// the repository, put in the defaults when they are read.
pub const SHIPPED_ASSETS: &[(&str, &str)] = &[("pi/pill.ts", include_str!("../../../harnesses/pi/pill.ts"))];

/// A harness's defaults (JSON) with each file that names its body by where
/// it is (`"body_from": "pi/pill.ts"`) given that body, read with `read`,
/// marked to be written as it is ([`pill_proto::wire::VERBATIM`]): a name in
/// braces in it (`{token}`, `{model}`) is the file's own, never filled in by
/// the node. A body that cannot be read leaves the file without one, and the
/// defaults are then refused as a whole, as any other file with no body is.
pub fn with_bodies(text: &str, read: &dyn Fn(&str) -> Option<String>) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(text) else { return text.to_owned() };
    let mut changed = false;
    if let Some(files) = value.get_mut("files").and_then(serde_json::Value::as_array_mut) {
        for file in files.iter_mut() {
            let Some(from) = file.get("body_from").and_then(serde_json::Value::as_str).map(str::to_owned) else { continue };
            if let Some(object) = file.as_object_mut() {
                object.remove("body_from");
                if let Some(body) = read(&from) {
                    object.insert("body".into(), serde_json::Value::String(format!("{}{body}", pill_proto::wire::VERBATIM)));
                }
                changed = true;
            }
        }
    }
    if changed {
        serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_owned())
    } else {
        text.to_owned()
    }
}

/// A path a defaults file may name a body by: relative, within its folder.
fn plain_relative(path: &str) -> bool {
    let path = std::path::Path::new(path);
    !path.as_os_str().is_empty() && path.components().all(|part| matches!(part, std::path::Component::Normal(_)))
}

impl HarnessDefaults {
    /// Each file's name and text, in order of name. A folder that cannot be
    /// read gives none.
    pub fn files(&self) -> Result<Vec<(String, String)>, String> {
        match self {
            HarnessDefaults::Shipped => {
                let read = |from: &str| SHIPPED_ASSETS.iter().find(|(name, _)| *name == from).map(|(_, body)| (*body).to_owned());
                Ok(SHIPPED_HARNESSES.iter().map(|(name, text)| ((*name).to_owned(), with_bodies(text, &read))).collect())
            }
            HarnessDefaults::Folder(folder) => {
                let read = std::fs::read_dir(folder).map_err(|err| format!("no harness defaults at {}: {err}", folder.display()))?;
                let mut files: Vec<PathBuf> = read.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "json")).collect();
                files.sort();
                let read = |from: &str| plain_relative(from).then(|| std::fs::read_to_string(folder.join(from)).ok()).flatten();
                Ok(files.into_iter().filter_map(|path| Some((path.display().to_string(), with_bodies(&std::fs::read_to_string(&path).ok()?, &read)))).collect())
            }
        }
    }
}

/// The gateway's program where none is named: the one beside the hub's own.
/// A program installed beside the hub's own.
fn beside(name: &str) -> Option<PathBuf> {
    beside_in(std::env::current_exe().ok()?.parent()?, name)
}

/// The program `name` in `dir`, by its file's name on this system
/// (`pill-node.exe` on Windows), where it is a file.
pub(crate) fn beside_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let beside = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    beside.is_file().then_some(beside)
}

/// The built-in plugins: `plugins` beside the hub's program, `plugins`
/// beside its folder (a self-contained bundle: `bin/pill-hub` and
/// `plugins/`), `Resources/plugins` beside its folder (a macOS app), or
/// `share/pill/plugins` beside its folder.
fn plugins_beside() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    plugins_near(exe.as_deref().and_then(std::path::Path::parent)?)
}

/// The first folder of built-in plugins near a program's folder `dir`:
/// `plugins` beside it, `plugins` beside its folder, `Resources/plugins`
/// beside its folder (a macOS app bundle, the program in `Contents/MacOS`),
/// or `share/pill/plugins` beside its folder.
/// Pinned by `pill-watchdog`'s `SEARCH` (test `the_search_order_is_the_hubs`): change both.
pub(crate) fn plugins_near(dir: &std::path::Path) -> Option<PathBuf> {
    let up = dir.parent();
    let candidates = [
        Some(dir.join("plugins")),
        up.map(|up| up.join("plugins")),
        up.map(|up| up.join("Resources").join("plugins")),
        up.map(|up| up.join("share").join("pill").join("plugins")),
    ];
    candidates.into_iter().flatten().find(|folder| folder.is_dir())
}

/// This machine's name, as the system has it.
#[cfg(unix)]
pub(crate) fn host_name() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: the buffer is ours and its length is given.
    let done = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if done != 0 {
        return None;
    }
    let end = buf.iter().position(|byte| *byte == 0).unwrap_or(buf.len());
    let name = String::from_utf8_lossy(&buf[..end]).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// This machine's name, as Windows has it (`COMPUTERNAME`).
#[cfg(windows)]
pub(crate) fn host_name() -> Option<String> {
    let name = std::env::var("COMPUTERNAME").ok()?.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

fn gateway_beside() -> Option<PathBuf> {
    beside("pill-gateway")
}

/// `PILL_HUB_SANDBOX_NODE_BIN` as the hub takes it: a path, or none when
/// unset or blank.
pub fn sandbox_node_bin_of(value: Option<&str>) -> Option<PathBuf> {
    value.map(str::trim).filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// The version this hub reports (`--version`, `hub.status`): the one
/// `PILL_BUILD_VERSION` stamped it with (a Redpill build's
/// `0.1.1-redpill.1`), else the crate's own. Never names the commit.
pub const VERSION: &str = env!("PILL_STAMPED_VERSION");

/// The hub's own version and, when it was built from a git checkout, the
/// commit: `0.1.0-1a2b3c4d5e6f` as always, or `0.1.1-redpill.1+1a2b3c4d5e6f`
/// for a stamped or pre-release version (see [`format_built_version`]).
pub fn built_version() -> String {
    format_built_version(VERSION, env!("PILL_GIT_SHA"), !env!("PILL_BUILD_VERSION_SET").is_empty())
}

/// A version and the commit it was built from. A plain version unstamped
/// keeps its `-<sha12>` (`release::release_version` reads it as build
/// metadata). A stamped one, or any pre-release (`0.1.1-redpill.1`), takes
/// it as semver build metadata, `+<sha12>`, so the version still reads as
/// itself, not as a pre-release of something else. No commit: the version
/// alone.
pub fn format_built_version(base: &str, sha: &str, stamped: bool) -> String {
    match sha {
        "" => base.to_owned(),
        sha if stamped || base.contains('-') => format!("{base}+{sha}"),
        sha => format!("{base}-{sha}"),
    }
}

impl Config {
    /// The defaults, in a folder.
    pub fn at(data: impl AsRef<Path>) -> Config {
        let data = data.as_ref().to_path_buf();
        Config {
            socket: data.join("hub.sock"),
            data,
            nodes: "127.0.0.1:0".into(),
            tick_ms: 1_000,
            assistant_flush_ms: 60_000,
            vault_sync_tick_ms: Some(crate::vault_sync::VAULT_SYNC_TICK_EVERY.as_millis() as u64),
            group_ms: 50,
            group_max: 8_192,
            backlog: 65_536,
            hello_ms: 10_000,
            node_queue: crate::outbox::DEFAULT_BOUND,
            drain_ms: 10_000,
            drain_grace_ms: 2_000,
            trim_ms: 10_000,
            progress_ms: 1_000,
            runner_canary_ms: crate::runner::health::Thresholds::DEFAULT.canary_ms,
            runner_warn_ms: crate::runner::health::Thresholds::DEFAULT.warn_ms,
            runner_stall_ms: crate::runner::health::Thresholds::DEFAULT.stall_ms,
            runner_diag_every_ms: crate::runner::health::Thresholds::DEFAULT.diag_every_ms,
            node_away_ms: 120_000,
            stale_wake_idle_topic: false,
            no_node_ms: 120_000,
            naming_held_ms: 2_500,
            sandbox_idle_ms: 30 * 60_000,
            sandbox_check_ms: 60_000,
            sandbox_wake_ms: 420_000,
            sandbox_wake_retry_ms: 15_000,
            sandbox_revoke_ms: crate::sandbox_links::REVOKE_WITHIN.as_millis() as u64,
            sandbox_list_each_ms: crate::board::LIST_EACH_WITHIN.as_millis() as u64,
            sandbox_count_within_ms: crate::places::COUNT_WITHIN.as_millis() as u64,
            sandbox_warm_bases: true,
            sandbox_warm_staging: None,
            sandbox_warm_backoff_ms: 15 * 60_000,
            sandbox_workspace: "/workspace".into(),
            sandbox_seed: crate::sandbox_git::SeedLimits::default(),
            sandbox_port: 41932,
            sandbox_loopback_endpoints: false,
            sandbox_node_bin: None,
            ghost_turn_ms: 120_000,
            cold_boundary_ms: crate::runner::compaction::COLD_BOUNDARY_MS,
            long_cache_ttl_ms: crate::runner::idle_compaction::LONG_CACHE_TTL_MS,
            pre_expiry_lead_ms: None,
            compact_deadline_ms: crate::runner::compaction::COMPACT_DEADLINE.as_millis() as u64,
            wiki_compact_after_ms: crate::runner::idle_compaction::WIKI_COMPACT_AFTER.as_millis() as u64,
            gather_ms: 3_000,
            quiet_after_ms: Some(u64::from(pill_proto::DEFAULT_STUCK_IF_SILENT_MINS) * 60_000),
            registry_nudge_ms: pill_proto::DEFAULT_REGISTRY_NUDGE_MS,
            lease_sweep_ms: pill_record::DEFAULT_BOARD_SWEEP_MS,
            nudge: "Nothing new has been seen from this turn for a while. Say where things stand, or carry on.".into(),
            carry_on: RECOVERY_PICKUP_PROMPT.into(),
            crash_resume_ms: 2_000,
            max_crash_resumes: 3,
            max_total_crash_resumes: 8,
            pending_recovery_ttl_ms: 4 * 3_600_000,
            recovery_stagger_ms: 1_500,
            max_signin_runs: 8,
            signin_again: "Your last turn failed before it finished: its harness was refused a sign-in, and it now runs on a fresh process. Carry on from where it stopped. If you were waiting on background work, check how it ended; what you had already done is in your history, so do not do it again.".into(),
            transient_again: "Your last turn failed before it finished: its model's provider hit a passing error, and it now runs on a fresh process. Carry on from where it stopped. If you were waiting on background work, check how it ended; what you had already done is in your history, so do not do it again.".into(),
            transient_resume_ms: 30_000,
            retry_ms: 60_000,
            retry_most_ms: 15 * 60_000,
            retry_least_ms: 1_000,
            retry_tries_most: 40,
            retry_for_most_ms: 6 * 3_600_000,
            provider_notice_after_ms: 180_000,
            limit_watch_ms: 30_000,
            limit_drain_step_ms: 1_500,
            limit_drain_jitter_ms: 750,
            limit_drain_max_delay_ms: 60_000,
            retry_text: "Your last turn stopped at a usage or rate limit before it finished, and capacity is back. Carry on from where it stopped; what you had already done is in your history, so do not do it again.".into(),
            harness: None,
            models_address: None,
            address: None,
            move_token: None,
            move_drain_ms: crate::mobility::DRAIN.as_millis() as u64,
            tailscale_url: None,
            lan_url: None,
            pairing_wait_ms: None,
            relay_unauth_ms: None,
            relay_unauth_limit: None,
            nodes_url: None,
            // `--cli-only`: the bare line asks at a terminal what to
            // install, and the command pasted after it would be its answer.
            install: "curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --cli-only".into(),
            idle_ms: None,
            helper_wait_ms: None,
            tool_wait_ms: None,
            peer_call_most_ms: None,
            harness_hold_most_ms: None,
            calling_most_ms: None,
            order_ms: 30_000,
            forced: true,
            redpill_enabled: false,
            features_override: None,
            review: None,
            release_check_ms: Some(0),
            gateway: None,
            local_node: None,
            harnesses: None,
            local_node_name: "this machine".into(),
            models_listen: "127.0.0.1:0".into(),
            gateway_settings: None,
            tools: None,
            tool_surface: ToolSurfaces::default(),
            requests_keep: 1_000_000,
            requests_keep_ms: 90 * 24 * 3600 * 1000,
            clients: None,
            clients_room: 1_024,
            master_key: None,
            desktop_control: None,
            app_version: built_version(),
            decide_chat: None,
            memory_assist: false,
            integration_reconcile: false,
            forges: None,
            hooks: None,
            hooks_url: None,
            prs_ms: 120_000,
            integration_health_ms: None,
            plugins: plugins_beside(),
            channel_check_ms: pill_plugin::host::CHECK_EVERY.as_millis() as u64,
            antigravity_grant_broker: None,
            shadow: false,
            derived_cache_bytes: DERIVED_CACHE_BYTES,
            vault_password_enabled: false,
        }
    }

    /// The local socket this machine's node dials.
    pub fn local_socket(&self) -> PathBuf {
        self.data.join("run").join("node.sock")
    }

    /// The parts of the app this hub says it offers in every welcome: its
    /// release track's (a Redpill build, or `PILL_HUB_REDPILL`), then
    /// [`Config::features_override`] over them.
    pub fn resolve_advertised_features(&self) -> pill_proto::features::ResolvedFeatures {
        let channel = pill_proto::features::ReleaseChannel::for_hub(&self.app_version, self.redpill_enabled);
        pill_proto::features::resolve_features(channel, self.features_override.as_deref())
    }

    /// Whether a Vault password may be set on this hub (VP-1): its table's
    /// `vault_password` is on ([`Config::resolve_advertised_features`]), or
    /// it was turned on by itself ([`Config::vault_password_enabled`]).
    pub fn offers_vault_password(&self) -> bool {
        self.vault_password_enabled || self.resolve_advertised_features().tokens.iter().any(|token| token == pill_proto::vault::VAULT_PASSWORD_FEATURE)
    }

    /// The hub's own tools it offers no thread: those of a part of the app
    /// this hub does not say it offers, so no agent makes what no screen
    /// draws. A pull request's card (`git_forges_pr_card`) is the one such
    /// part with tools.
    pub fn withheld_tools(&self) -> &'static [&'static str] {
        let said = format!("{}{}", pill_proto::features::FEATURE_PREFIX, crate::integrations::git_forge::FEATURE);
        if self.resolve_advertised_features().tokens.contains(&said) {
            &[]
        } else {
            &crate::integrations::git_forge::TOOLS
        }
    }

    /// From the environment, the way the node is configured: the same
    /// binary serves any machine.
    pub fn from_env() -> Result<Config, String> {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
        let number = |name: &str| -> Result<Option<u64>, String> {
            match var(name) {
                Some(text) => text.trim().parse().map(Some).map_err(|_| format!("{name} is not a number: {text}")),
                None => Ok(None),
            }
        };
        let data = var("PILL_HUB_DATA").ok_or("PILL_HUB_DATA is not set: the hub's folder")?;
        let mut config = Config::at(data);
        if let Some(nodes) = var("PILL_HUB_NODES") {
            config.nodes = nodes;
        }
        if let Some(socket) = var("PILL_HUB_SOCKET") {
            config.socket = PathBuf::from(socket);
        }
        if let Some(ms) = number("PILL_HUB_TICK_MS")? {
            config.tick_ms = ms.max(1);
        }
        if let Some(ms) = number("PILL_HUB_ASSISTANT_FLUSH_MS")? {
            config.assistant_flush_ms = ms.max(1);
        }
        if let Some(ms) = number("PILL_HUB_GROUP_MS")? {
            config.group_ms = ms;
        }
        if let Some(ms) = number("PILL_HUB_TRIM_MS")? {
            config.trim_ms = ms;
        }
        if let Some(ms) = number("PILL_HUB_PROGRESS_MS")? {
            config.progress_ms = ms;
        }
        read_runner_watch(&mut config, &number)?;
        if let Some(most) = number("PILL_HUB_NODE_QUEUE")? {
            config.node_queue = most.max(1) as usize;
        }
        if let Some(ms) = number("PILL_HUB_DRAIN_MS")? {
            config.drain_ms = ms;
        }
        if let Some(ms) = number("PILL_HUB_DRAIN_GRACE_MS")? {
            config.drain_grace_ms = ms;
        }
        if let Some(most) = number("PILL_HUB_GROUP_MAX")? {
            config.group_max = most.max(1) as usize;
        }
        if let Some(ms) = number("PILL_HUB_NODE_AWAY_MS")? {
            config.node_away_ms = ms;
        }
        #[cfg(debug_assertions)]
        if let Some(ms) = number("PILL_HUB_COLD_BOUNDARY_MS")? {
            config.cold_boundary_ms = ms as pill_proto::Millis;
        }
        #[cfg(debug_assertions)]
        if let Some(ms) = number("PILL_HUB_LONG_CACHE_TTL_MS")? {
            config.long_cache_ttl_ms = ms as pill_proto::Millis;
        }
        #[cfg(debug_assertions)]
        if let Some(ms) = number("PILL_HUB_PRE_EXPIRY_LEAD_MS")? {
            config.pre_expiry_lead_ms = Some(ms as pill_proto::Millis);
        }
        #[cfg(debug_assertions)]
        if let Some(ms) = number("PILL_HUB_COMPACT_DEADLINE_MS")? {
            config.compact_deadline_ms = ms;
        }
        #[cfg(debug_assertions)]
        if let Some(ms) = number("PILL_HUB_WIKI_COMPACT_AFTER_MS")? {
            config.wiki_compact_after_ms = ms;
        }
        if let Some(ms) = number("PILL_HUB_NO_NODE_MS")? {
            config.no_node_ms = ms;
        }
        if let Some(ms) = number("PILL_HUB_SANDBOX_IDLE_MS")? {
            // Never so short that a sandbox is stopped between a turn's
            // messages: a minute at least. Tests set the field itself.
            config.sandbox_idle_ms = ms.max(SANDBOX_IDLE_LEAST_MS);
        }
        if let Some(ms) = number("PILL_HUB_SANDBOX_CHECK_MS")? {
            config.sandbox_check_ms = ms.max(1);
        }
        if let Some(ms) = number("PILL_HUB_SANDBOX_WAKE_MS")? {
            config.sandbox_wake_ms = ms.max(1);
        }
        read_sandbox_wake_retry(&mut config, &number)?;
        if let Some(ms) = number("PILL_HUB_SANDBOX_REVOKE_MS")? {
            config.sandbox_revoke_ms = ms.max(1);
        }
        if let Some(on) = number("PILL_HUB_SANDBOX_WARM_BASES")? {
            config.sandbox_warm_bases = on != 0;
        }
        if let Ok(folder) = std::env::var("PILL_HUB_SANDBOX_WORKSPACE") {
            let folder = folder.trim();
            if !folder.starts_with('/') || folder.contains(['\0', '\n']) {
                return Err("PILL_HUB_SANDBOX_WORKSPACE is a whole path".into());
            }
            config.sandbox_workspace = folder.to_owned();
        }
        config.sandbox_node_bin = sandbox_node_bin_of(std::env::var("PILL_HUB_SANDBOX_NODE_BIN").ok().as_deref());
        if let Some(ms) = number("PILL_HUB_GHOST_TURN_MS")? {
            config.ghost_turn_ms = ms.max(1);
        }
        if let Some(ms) = number("PILL_HUB_GATHER_MS")? {
            config.gather_ms = ms;
        }
        config.quiet_after_ms = quiet_after(number("PILL_HUB_QUIET_AFTER_MS")?, config.quiet_after_ms);
        if let Some(ms) = number("PILL_REGISTRY_NUDGE_MS")? {
            config.registry_nudge_ms = (ms.min(i64::MAX as u64) as i64).max(pill_proto::MIN_REGISTRY_NUDGE_MS);
        }
        if let Some(ms) = number("PILL_HUB_LEASE_SWEEP_MS")? {
            config.lease_sweep_ms = ms.min(i64::MAX as u64) as i64;
        }
        if let Some(text) = var("PILL_HUB_NUDGE") {
            config.nudge = text;
        }
        if let Some(text) = var("PILL_HUB_CARRY_ON") {
            config.carry_on = text;
        }
        if let Some(ms) = number("PILL_HUB_CRASH_RESUME_MS")? {
            config.crash_resume_ms = ms;
        }
        if let Some(most) = number("PILL_HUB_MAX_CRASH_RESUMES")? {
            config.max_crash_resumes = most.min(u8::MAX as u64) as u8;
        }
        if let Some(most) = number("PILL_HUB_MAX_TOTAL_CRASH_RESUMES")? {
            config.max_total_crash_resumes = most.min(u8::MAX as u64) as u8;
        }
        if let Some(most) = number("PILL_HUB_MAX_SIGNIN_RUNS")? {
            config.max_signin_runs = most.clamp(1, u8::MAX as u64) as u8;
        }
        if let Some(ms) = number("PILL_HUB_PENDING_RECOVERY_TTL_MS")? {
            config.pending_recovery_ttl_ms = ms;
        }
        if let Some(ms) = number("PILL_HUB_RECOVERY_STAGGER_MS")? {
            config.recovery_stagger_ms = ms;
        }
        if let Some(text) = var("PILL_HUB_SIGNIN_AGAIN") {
            config.signin_again = text;
        }
        if let Some(text) = var("PILL_HUB_TRANSIENT_AGAIN") {
            config.transient_again = text;
        }
        if let Some(ms) = number("PILL_HUB_TRANSIENT_RESUME_MS")? {
            config.transient_resume_ms = ms.max(1);
        }
        if let Some(ms) = number("PILL_HUB_RETRY_MS")? {
            config.retry_ms = ms.max(1);
        }
        if let Some(ms) = number("PILL_HUB_RETRY_MOST_MS")? {
            config.retry_most_ms = ms.max(1);
        }
        if let Some(ms) = number("PILL_HUB_RETRY_LEAST_MS")? {
            config.retry_least_ms = ms.max(1);
        }
        if let Some(most) = number("PILL_HUB_RETRY_TRIES")? {
            config.retry_tries_most = most.clamp(1, u32::MAX as u64) as u32;
        }
        if let Some(ms) = number("PILL_HUB_RETRY_FOR_MS")? {
            config.retry_for_most_ms = ms.max(1);
        }
        if let Some(ms) = number("PILL_HUB_LIMIT_WATCH_MS")? {
            config.limit_watch_ms = ms.max(crate::limit_watch::LEAST_WATCH_MS);
        }
        read_limit_drain(&mut config, &number)?;
        if let Some(text) = var("PILL_HUB_RETRY_TEXT") {
            config.retry_text = text;
        }
        if let Some(forced) = var("PILL_HUB_FORCED") {
            config.forced = !matches!(forced.trim(), "0" | "false" | "no" | "off");
        }
        config.redpill_enabled = redpill_flag(std::env::var("PILL_HUB_REDPILL").ok().as_deref());
        config.features_override = var("PILL_HUB_FEATURES").or_else(|| var("PILL_FEATURES"));
        config.vault_password_enabled = redpill_flag(std::env::var("PILL_HUB_VAULT_PASSWORD").ok().as_deref());
        config.review = review_hub_of(&|name| std::env::var(name).ok())?;
        // The program looks for releases at its default cadence unless told
        // otherwise (`0` never); a hub started from `Config::at` never does.
        config.release_check_ms = number("PILL_HUB_RELEASE_CHECK_MS")?;
        config.harness = var("PILL_HUB_HARNESS");
        config.forges = var("PILL_HUB_FORGES").map(PathBuf::from);
        config.hooks = var("PILL_HUB_HOOKS");
        config.hooks_url = var("PILL_HUB_HOOKS_URL");
        if let Some(ms) = number("PILL_HUB_PRS_MS")? {
            config.prs_ms = ms.max(100);
        }
        if let Some(ms) = number("PILL_INTEGRATION_HEALTH_CHECK_MS")? {
            config.integration_health_ms = Some(ms.max(crate::integrations::health::LEAST_EVERY_MS));
        }
        if let Some(ms) = number("PILL_HUB_CHANNEL_CHECK_MS")? {
            config.channel_check_ms = ms.max(100);
        }
        if let Some(folder) = var("PILL_HUB_PLUGINS") {
            // Whitespace around it dropped, as pill-watchdog reads it.
            config.plugins = Some(PathBuf::from(folder.trim()));
        }
        config.memory_assist = !var("PILL_HUB_MEMORY_ASSIST").is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no"));
        config.integration_reconcile = integration_reconcile_on(var("PILL_HUB_INTEGRATION_RECONCILE").as_deref());
        config.decide_chat = match var("PILL_HUB_DECIDE_CHAT") {
            Some(text) => Some(serde_json::from_str(&text).map_err(|err| format!("PILL_HUB_DECIDE_CHAT is not read: {err}"))?),
            None => None,
        };
        config.antigravity_grant_broker = match var("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL") {
            Some(url) => Some(crate::grant_broker::BrokerSettings { url: crate::grant_broker::broker_url(&url)?, key: var("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_KEY") }),
            // An address set but empty is a mistake, not "none": said so.
            None if std::env::var("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL").is_ok_and(|v| !v.is_empty()) => return Err("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL is empty".into()),
            None => None,
        };
        config.models_address = var("PILL_HUB_MODELS_ADDRESS");
        config.address = var("PILL_HUB_ADDRESS");
        config.move_token = var("PILL_HUB_MOVE_TOKEN");
        if let Some(ms) = var("PILL_HUB_MOVE_DRAIN_MS") {
            config.move_drain_ms = ms.parse().map_err(|_| format!("PILL_HUB_MOVE_DRAIN_MS is a number of milliseconds, not {ms}"))?;
        }
        config.tailscale_url = var("PILL_HUB_TAILSCALE_URL");
        config.lan_url = var("PILL_HUB_LAN_URL");
        config.pairing_wait_ms = number("PILL_HUB_PAIRING_WAIT_MS")?;
        config.relay_unauth_ms = number("PILL_HUB_RELAY_UNAUTH_MS")?;
        config.relay_unauth_limit = number("PILL_HUB_RELAY_UNAUTH_LIMIT")?;
        config.nodes_url = var("PILL_HUB_NODES_URL");
        if let Some(install) = var("PILL_HUB_INSTALL") {
            config.install = install;
        }
        config.idle_ms = number("PILL_HUB_IDLE_MS")?;
        config.helper_wait_ms = number("PILL_HUB_HELPER_WAIT_MS")?;
        config.tool_wait_ms = number("PILL_HUB_TOOL_WAIT_MS")?;
        config.peer_call_most_ms = number("PILL_HUB_PEER_CALL_MOST_MS")?;
        config.harness_hold_most_ms = number("PILL_HUB_HARNESS_HOLD_MOST_MS")?;
        config.calling_most_ms = number("PILL_HUB_CALLING_MOST_MS")?;
        config.gateway = match var("PILL_HUB_GATEWAY") {
            Some(off) if off.trim() == "off" => None,
            Some(path) => Some(PathBuf::from(path)),
            None => gateway_beside(),
        };
        config.local_node = match var("PILL_HUB_LOCAL_NODE") {
            Some(off) if off.trim() == "off" => None,
            Some(path) => Some(PathBuf::from(path)),
            None => beside("pill-node"),
        };
        // A folder named, else the one beside the hub's program, else those
        // that ship inside it: a hub installed as one program still offers
        // every harness.
        config.harnesses = match var("PILL_HUB_HARNESSES") {
            Some(off) if off.trim() == "off" => None,
            Some(path) => Some(HarnessDefaults::Folder(PathBuf::from(path))),
            None => Some(
                std::env::current_exe()
                    .ok()
                    .and_then(|exe| Some(exe.parent()?.join("harnesses")))
                    .filter(|dir| dir.is_dir())
                    .map_or(HarnessDefaults::Shipped, HarnessDefaults::Folder),
            ),
        };
        if let Some(name) = var("PILL_HUB_LOCAL_NODE_NAME") {
            config.local_node_name = name;
        } else if let Some(host) = host_name() {
            config.local_node_name = host;
        }
        if let Some(listen) = var("PILL_HUB_MODELS_LISTEN") {
            config.models_listen = listen;
        }
        config.gateway_settings = var("PILL_HUB_GATEWAY_SETTINGS").map(PathBuf::from);
        config.tools = var("PILL_HUB_TOOLS").map(|named| match named.trim() {
            "none" => Vec::new(),
            names => names.split(',').map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()).collect(),
        });
        if let Some(surface) = var("PILL_HUB_TOOL_SURFACE") {
            config.tool_surface = ToolSurfaces::parse(&surface).map_err(|why| format!("PILL_HUB_TOOL_SURFACE: {why}"))?;
        }
        config.clients = var("PILL_HUB_CLIENTS");
        if let Some(version) = var("PILL_APP_VERSION").filter(|version| !version.trim().is_empty()) {
            config.app_version = version.trim().to_owned();
        }
        if let Some(room) = number("PILL_HUB_CLIENTS_ROOM")? {
            config.clients_room = room.max(1) as usize;
        }
        if let Some(rows) = number("PILL_HUB_REQUESTS_KEEP")? {
            config.requests_keep = rows.max(1);
        }
        if let Some(days) = number("PILL_HUB_REQUESTS_KEEP_DAYS")? {
            config.requests_keep_ms = (days.max(1) as i64).saturating_mul(24 * 3600 * 1000);
        }
        if let Some(bytes) = number("PILL_DERIVED_CACHE_BYTES")? {
            config.derived_cache_bytes = bytes.max(1 << 20);
        }
        Ok(config)
    }

    pub fn record_path(&self) -> PathBuf {
        self.data.join("record.db")
    }

    pub fn transcripts_path(&self) -> PathBuf {
        self.data.join("transcripts.db")
    }

    pub fn keys_path(&self) -> PathBuf {
        self.data.join("keys.db")
    }

    /// What jobs printed, kept past a restart (`crate::job_output`).
    pub fn job_output_path(&self) -> PathBuf {
        self.data.join("job-output.db")
    }

    /// The records of model requests.
    pub fn requests_path(&self) -> PathBuf {
        self.data.join("usage.db")
    }

    /// The key a local caller shows to speak as a member.
    pub fn local_key_path(&self) -> PathBuf {
        self.data.join("local.key")
    }

    /// The workspace's first owner, written when the workspace is made, so
    /// the command line has a caller to speak as.
    pub fn owner_path(&self) -> PathBuf {
        self.data.join("owner")
    }
}

/// How a kind of thread is listed its tools. The hub's own choice for each
/// kind is [`ToolSurfaces::default`]; this type has no default of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolSurface {
    /// Every tool it may call, as it always was.
    Full,
    /// Its tier's core list, every flat-only tool it may call, and
    /// `tool_find` and `tool_run`, which find and run the rest. What it may
    /// call is the same either way: any tool it is allowed, called by its
    /// own name or through `tool_run`, is checked as it always was.
    Tiered,
}

impl ToolSurface {
    fn parse(text: &str) -> Option<ToolSurface> {
        match text.trim() {
            "full" => Some(ToolSurface::Full),
            "tiered" => Some(ToolSurface::Tiered),
            _ => None,
        }
    }
}

/// [`ToolSurface`] for each kind of thread: Home (the owner's own assistant
/// and every thread outside a project), a project's workers (a worker whose
/// role writes outside too) and a project's Hive. A contact's conversation
/// is always listed its few tools whole. Turned on kind by kind (Home, then
/// workers, then the Hive), each once a behavioural eval showed it does no
/// worse tiered than full ([`ToolSurfaces::default`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolSurfaces {
    pub home: ToolSurface,
    pub worker: ToolSurface,
    pub hive: ToolSurface,
}

impl Default for ToolSurfaces {
    /// Every kind, turned on Home, then workers, then the Hive. MCP Surface
    /// Phase 4's eval (`e2e/eval-tool-surface.mjs`: real hub lists, prompts
    /// and calls, a frontier and a small model) found each kind's tasks
    /// done at least as often tiered as full, with fewer failed calls and a
    /// quarter to a half of the prompt. `PILL_HUB_TOOL_SURFACE=hive=full`
    /// (or `home=full`, `worker=full`, or `full` for all) puts a kind back
    /// at once ([`ToolSurfaces::parse`]).
    fn default() -> ToolSurfaces {
        ToolSurfaces::all(ToolSurface::Tiered)
    }
}

impl ToolSurfaces {
    /// Every kind listed the same way.
    pub fn all(surface: ToolSurface) -> ToolSurfaces {
        ToolSurfaces { home: surface, worker: surface, hive: surface }
    }

    /// Read as `PILL_HUB_TOOL_SURFACE` says it: `full` or `tiered` for every
    /// kind, or kinds one by one, comma separated (`home=tiered,worker=full`),
    /// a kind not named staying as [`ToolSurfaces::default`] has it, so one
    /// kind is put back alone (`hive=full`). Anything else is refused, with
    /// why.
    pub fn parse(text: &str) -> Result<ToolSurfaces, String> {
        let text = text.trim();
        if let Some(surface) = ToolSurface::parse(text) {
            return Ok(ToolSurfaces::all(surface));
        }
        let mut surfaces = ToolSurfaces::default();
        let mut seen = Vec::new();
        for part in text.split(',').map(str::trim).filter(|part| !part.is_empty()) {
            let Some((kind, surface)) = part.split_once('=') else {
                return Err(format!("`{part}` is neither `full`, `tiered` nor `kind=full|tiered`"));
            };
            let kind = kind.trim();
            let surface = ToolSurface::parse(surface).ok_or_else(|| format!("`{part}`: a kind is `full` or `tiered`"))?;
            if seen.contains(&kind) {
                return Err(format!("`{kind}` is named twice"));
            }
            seen.push(kind);
            match kind {
                "home" => surfaces.home = surface,
                "worker" => surfaces.worker = surface,
                "hive" => surfaces.hive = surface,
                other => return Err(format!("`{other}` is no kind of thread: `home`, `worker` or `hive`")),
            }
        }
        if seen.is_empty() {
            return Err("name `full`, `tiered`, or kinds one by one (`home=tiered,worker=full,hive=full`)".into());
        }
        Ok(surfaces)
    }
}

/// The hub's own quiet time from `PILL_HUB_QUIET_AFTER_MS`: unset keeps
/// the default, `0` turns the hub's own nudge off.
fn quiet_after(given: Option<u64>, default: Option<u64>) -> Option<u64> {
    match given {
        Some(ms) => (ms > 0).then_some(ms),
        None => default,
    }
}

/// Whether `PILL_HUB_INTEGRATION_RECONCILE` (`raw`, unset or blank as
/// none) leaves a hub run from its environment keeping connected built-ins
/// at their pinned versions: on unless it says `off`, `0`, `false` or `no`.
pub fn integration_reconcile_on(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no"))
}

/// `PILL_HUB_REDPILL` as a switch: unset, empty or blank, `0`, `false`,
/// `no` or `off` in any case is off; anything else (`1`, `true`, `yes`,
/// `on`, ...) is on. A pure function of the text, so its tests never race
/// on the process's environment.
pub fn redpill_flag(raw: Option<&str>) -> bool {
    match raw.map(str::trim) {
        None | Some("") => false,
        Some(text) => !matches!(text.to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off"),
    }
}

/// A hub run for app store reviewers (`PILL_HUB_REVIEW_MODE`): one
/// reviewer pairing link, many screens over many days, each let in at once
/// as a member who is no owner. Only for a hub of made-up data kept apart
/// from any real workspace (`deploy/review-hub`).
#[derive(Clone, PartialEq, Eq)]
pub struct ReviewHub {
    /// The link's token (`PILL_HUB_REVIEW_TOKEN`): `pd_` and 32 to 128
    /// letters or digits. None: read from `<data>/review-token`, else made
    /// there once (mode 0600).
    pub token: Option<String>,
    /// The member its screens are paired as (`PILL_HUB_REVIEW_MEMBER`):
    /// `App Review` unless named.
    pub member: String,
    /// How many days the link lasts (`PILL_HUB_REVIEW_DAYS`), 1 to 90:
    /// 30 unless said.
    pub days: u32,
    /// How many screens it lets in (`PILL_HUB_REVIEW_MAX_USES`), 1 to 500:
    /// 50 unless said.
    pub max_uses: u32,
}

impl std::fmt::Debug for ReviewHub {
    /// The token never shown.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewHub").field("token", &self.token.as_ref().map(|_| "…")).field("member", &self.member).field("days", &self.days).field("max_uses", &self.max_uses).finish()
    }
}

/// The settings a review hub reads, beside `PILL_HUB_REVIEW_MODE` itself.
pub const REVIEW_SETTINGS: [&str; 4] = ["PILL_HUB_REVIEW_TOKEN", "PILL_HUB_REVIEW_MEMBER", "PILL_HUB_REVIEW_DAYS", "PILL_HUB_REVIEW_MAX_USES"];

/// Whether a reviewer link's token is one: `pd_` and 32 to 128 ASCII
/// letters or digits (at least 128 bits when made from hex).
pub fn review_token_ok(token: &str) -> bool {
    token.strip_prefix("pd_").is_some_and(|rest| (32..=128).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// `PILL_HUB_REVIEW_MODE` as a switch, read strictly: unset or blank,
/// `0`, `false`, `no` or `off` is off; `1`, `true`, `yes` or `on` is on (any
/// case); anything else is refused, so a review hub is never made by a
/// value that only looks like a no (`disabled`).
pub fn review_mode_flag(raw: Option<&str>) -> Result<bool, String> {
    match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "0" | "false" | "no" | "off") => Ok(false),
        Some("1" | "true" | "yes" | "on") => Ok(true),
        Some(other) => Err(format!("PILL_HUB_REVIEW_MODE is 1, true, yes or on (or 0, false, no, off), not {other:?}")),
    }
}

/// `PILL_HUB_REVIEW_MODE` and its settings, read through `var` (a pure
/// function of what it is given, so its tests never race on the process's
/// environment). Off (unset, blank, `0`, `false`, `no`, `off`): None, and a
/// review setting given anyway is refused, so a hub is never half a review
/// hub by mistake.
pub fn review_hub_of(var: &dyn Fn(&str) -> Option<String>) -> Result<Option<ReviewHub>, String> {
    let given = |name: &str| var(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    if !review_mode_flag(var("PILL_HUB_REVIEW_MODE").as_deref())? {
        if let Some(name) = REVIEW_SETTINGS.iter().find(|name| given(name).is_some()) {
            return Err(format!("{name} is set but PILL_HUB_REVIEW_MODE is off: a reviewer pairing link is only for a review hub"));
        }
        return Ok(None);
    }
    let token = given("PILL_HUB_REVIEW_TOKEN");
    if token.as_deref().is_some_and(|t| !review_token_ok(t)) {
        return Err("PILL_HUB_REVIEW_TOKEN is `pd_` and 32 to 128 letters or digits (e.g. `pd_` and `openssl rand -hex 24`)".into());
    }
    let member = given("PILL_HUB_REVIEW_MEMBER").unwrap_or_else(|| pill_proto::places::REVIEW_MEMBER_NAME.to_owned());
    if member.chars().count() > 80 {
        return Err("PILL_HUB_REVIEW_MEMBER is a name of at most 80 characters".into());
    }
    let bounded = |name: &str, default: u32, most: u32| -> Result<u32, String> {
        match given(name) {
            None => Ok(default),
            Some(text) => match text.parse::<u32>() {
                Ok(n) if (1..=most).contains(&n) => Ok(n),
                _ => Err(format!("{name} is a whole number from 1 to {most}, not {text}")),
            },
        }
    };
    let days = bounded("PILL_HUB_REVIEW_DAYS", pill_proto::places::REVIEW_LINK_DAYS, pill_proto::places::REVIEW_LINK_MOST_DAYS)?;
    let max_uses = bounded("PILL_HUB_REVIEW_MAX_USES", pill_proto::places::REVIEW_LINK_USES, pill_proto::places::REVIEW_LINK_MOST_USES)?;
    Ok(Some(ReviewHub { token, member, days, max_uses }))
}

/// The runner's watch's bounds ([`crate::runner::health`]), read by
/// `number` (`PILL_HUB_RUNNER_CANARY_MS`, `PILL_HUB_RUNNER_WARN_MS`,
/// `PILL_HUB_RUNNER_STALL_MS`, `PILL_HUB_RUNNER_DIAG_EVERY_MS`); each one
/// left out keeps its default, `0` turns a canary, warning or stall off,
/// and the log's repeat is a millisecond at least.
pub(crate) fn read_runner_watch(config: &mut Config, number: &dyn Fn(&str) -> Result<Option<u64>, String>) -> Result<(), String> {
    if let Some(ms) = number("PILL_HUB_RUNNER_CANARY_MS")? {
        config.runner_canary_ms = ms;
    }
    if let Some(ms) = number("PILL_HUB_RUNNER_WARN_MS")? {
        config.runner_warn_ms = ms;
    }
    if let Some(ms) = number("PILL_HUB_RUNNER_STALL_MS")? {
        config.runner_stall_ms = ms;
    }
    if let Some(ms) = number("PILL_HUB_RUNNER_DIAG_EVERY_MS")? {
        config.runner_diag_every_ms = ms.max(1);
    }
    Ok(())
}

/// The first wait before a parked cloud sandbox wake is tried again, read
/// by `number` (`PILL_HUB_SANDBOX_WAKE_RETRY_MS`): left out it keeps its
/// default, and it is a millisecond at least.
fn read_sandbox_wake_retry(config: &mut Config, number: &dyn Fn(&str) -> Result<Option<u64>, String>) -> Result<(), String> {
    if let Some(ms) = number("PILL_HUB_SANDBOX_WAKE_RETRY_MS")? {
        config.sandbox_wake_retry_ms = ms.max(1);
    }
    Ok(())
}

/// The pacing of a usage-limit watch's recovery drain, read by `number`
/// (`PILL_HUB_LIMIT_DRAIN_STEP_MS`, `PILL_HUB_LIMIT_DRAIN_JITTER_MS`,
/// `PILL_HUB_LIMIT_DRAIN_MAX_DELAY_MS`); each one left out keeps its default.
/// Each is held to at most [`LIMIT_DRAIN_MOST_MS`].
pub(crate) fn read_limit_drain(config: &mut Config, number: &dyn Fn(&str) -> Result<Option<u64>, String>) -> Result<(), String> {
    if let Some(ms) = number("PILL_HUB_LIMIT_DRAIN_STEP_MS")? {
        config.limit_drain_step_ms = ms.min(LIMIT_DRAIN_MOST_MS);
    }
    if let Some(ms) = number("PILL_HUB_LIMIT_DRAIN_JITTER_MS")? {
        config.limit_drain_jitter_ms = ms.min(LIMIT_DRAIN_MOST_MS);
    }
    if let Some(ms) = number("PILL_HUB_LIMIT_DRAIN_MAX_DELAY_MS")? {
        config.limit_drain_max_delay_ms = ms.min(LIMIT_DRAIN_MOST_MS);
    }
    Ok(())
}

/// The most any of a recovery drain's pacing knobs is taken as: a day.
pub(crate) const LIMIT_DRAIN_MOST_MS: u64 = 24 * 3_600_000;

#[cfg(test)]
mod tests {
    /// The gateway and the node beside the hub are found by their file's
    /// name on this system: `pill-gateway.exe` on Windows.
    #[test]
    fn a_program_beside_the_hub_is_found_by_its_systems_file_name() {
        let dir = std::env::temp_dir().join(format!("pill-hub-beside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(super::beside_in(&dir, "pill-gateway"), None);
        let file = dir.join(format!("pill-gateway{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&file, b"").unwrap();
        assert_eq!(super::beside_in(&dir, "pill-gateway"), Some(file.clone()));
        #[cfg(windows)]
        assert!(file.to_string_lossy().ends_with("pill-gateway.exe"));
        #[cfg(unix)]
        assert!(file.to_string_lossy().ends_with("pill-gateway"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    /// A recovery drain is paced by default (1.5s steps, 0.75s jitter, 60s
    /// at most); each knob is read on its own, `0` taken as said, and
    /// anything not a number refused.
    #[test]
    fn the_limit_drain_pacing_has_defaults_and_reads_each_override() {
        let config = Config::at("/nowhere");
        assert_eq!((config.limit_drain_step_ms, config.limit_drain_jitter_ms, config.limit_drain_max_delay_ms), (1_500, 750, 60_000));
        let numbers = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| -> Result<Option<u64>, String> {
                match pairs.iter().find(|(n, _)| *n == name) {
                    Some((_, text)) => text.trim().parse().map(Some).map_err(|_| format!("{name} is not a number: {text}")),
                    None => Ok(None),
                }
            }
        };
        let mut config = Config::at("/nowhere");
        read_limit_drain(&mut config, &numbers(&[])).unwrap();
        assert_eq!((config.limit_drain_step_ms, config.limit_drain_jitter_ms, config.limit_drain_max_delay_ms), (1_500, 750, 60_000), "nothing said: the defaults");
        read_limit_drain(&mut config, &numbers(&[("PILL_HUB_LIMIT_DRAIN_STEP_MS", "250"), ("PILL_HUB_LIMIT_DRAIN_JITTER_MS", "0"), ("PILL_HUB_LIMIT_DRAIN_MAX_DELAY_MS", " 9000 ")])).unwrap();
        assert_eq!((config.limit_drain_step_ms, config.limit_drain_jitter_ms, config.limit_drain_max_delay_ms), (250, 0, 9_000));
        let mut config = Config::at("/nowhere");
        read_limit_drain(&mut config, &numbers(&[("PILL_HUB_LIMIT_DRAIN_JITTER_MS", "10")])).unwrap();
        assert_eq!((config.limit_drain_step_ms, config.limit_drain_jitter_ms, config.limit_drain_max_delay_ms), (1_500, 10, 60_000), "one said: the others kept");
        let mut config = Config::at("/nowhere");
        read_limit_drain(&mut config, &numbers(&[("PILL_HUB_LIMIT_DRAIN_STEP_MS", "18446744073709551615"), ("PILL_HUB_LIMIT_DRAIN_JITTER_MS", "999999999999"), ("PILL_HUB_LIMIT_DRAIN_MAX_DELAY_MS", "86400001")])).unwrap();
        assert_eq!((config.limit_drain_step_ms, config.limit_drain_jitter_ms, config.limit_drain_max_delay_ms), (LIMIT_DRAIN_MOST_MS, LIMIT_DRAIN_MOST_MS, LIMIT_DRAIN_MOST_MS), "each held to a day");
        let err = read_limit_drain(&mut config, &numbers(&[("PILL_HUB_LIMIT_DRAIN_STEP_MS", "soon")])).unwrap_err();
        assert!(err.contains("PILL_HUB_LIMIT_DRAIN_STEP_MS"), "{err}");
    }

    /// The runner's watch has its defaults (5s canary, 15s warning, 60s
    /// stall, said again every 30s); each bound is read on its own, `0`
    /// taken as said (the stall's an operator's bypass), and anything not a
    /// number refused.
    #[test]
    fn the_runner_watch_has_defaults_and_reads_each_override() {
        let watched = |config: &Config| (config.runner_canary_ms, config.runner_warn_ms, config.runner_stall_ms, config.runner_diag_every_ms);
        let numbers = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| -> Result<Option<u64>, String> {
                match pairs.iter().find(|(n, _)| *n == name) {
                    Some((_, text)) => text.trim().parse().map(Some).map_err(|_| format!("{name} is not a number: {text}")),
                    None => Ok(None),
                }
            }
        };
        let mut config = Config::at("/nowhere");
        assert_eq!(watched(&config), (5_000, 15_000, 60_000, 30_000));
        assert_eq!(crate::runner::health::Thresholds::of(&config), crate::runner::health::Thresholds::DEFAULT);
        read_runner_watch(&mut config, &numbers(&[])).unwrap();
        assert_eq!(watched(&config), (5_000, 15_000, 60_000, 30_000), "nothing said: the defaults");
        read_runner_watch(&mut config, &numbers(&[("PILL_HUB_RUNNER_CANARY_MS", "250"), ("PILL_HUB_RUNNER_WARN_MS", " 2000 "), ("PILL_HUB_RUNNER_STALL_MS", "9000"), ("PILL_HUB_RUNNER_DIAG_EVERY_MS", "100")])).unwrap();
        assert_eq!(watched(&config), (250, 2_000, 9_000, 100));
        let mut config = Config::at("/nowhere");
        read_runner_watch(&mut config, &numbers(&[("PILL_HUB_RUNNER_STALL_MS", "0"), ("PILL_HUB_RUNNER_CANARY_MS", "0"), ("PILL_HUB_RUNNER_DIAG_EVERY_MS", "0")])).unwrap();
        assert_eq!(watched(&config), (0, 15_000, 0, 1), "0 bypasses the stall and the canary; the repeat is a millisecond at least");
        let err = read_runner_watch(&mut config, &numbers(&[("PILL_HUB_RUNNER_STALL_MS", "a minute")])).unwrap_err();
        assert!(err.contains("PILL_HUB_RUNNER_STALL_MS"), "{err}");
    }

    /// A turn waits for its cloud sandbox longer than its repositories may
    /// take to be seeded, with two minutes at least to make, boot and reach
    /// it: a slow seeding of a large one never ends the turn by itself.
    #[test]
    fn a_turn_outwaits_its_sandboxs_whole_seeding() {
        let config = Config::at("/nowhere");
        let (wake, seeding) = (std::time::Duration::from_millis(config.sandbox_wake_ms), config.sandbox_seed.total);
        assert!(wake >= seeding + std::time::Duration::from_secs(120), "{wake:?} for a seeding of {seeding:?}");
    }

    /// A parked cloud sandbox wake is tried again after 15 s at first,
    /// apart from how long a turn waits for a node; the environment sets
    /// it, a millisecond at least, and anything not a number is refused.
    #[test]
    fn the_sandbox_wake_retry_has_a_default_and_reads_its_override() {
        let said = |text: Option<&'static str>| {
            move |name: &str| -> Result<Option<u64>, String> {
                match text.filter(|_| name == "PILL_HUB_SANDBOX_WAKE_RETRY_MS") {
                    Some(text) => text.trim().parse().map(Some).map_err(|_| format!("{name} is not a number: {text}")),
                    None => Ok(None),
                }
            }
        };
        let mut config = Config::at("/nowhere");
        assert_eq!((config.sandbox_wake_retry_ms, config.no_node_ms), (15_000, 120_000));
        read_sandbox_wake_retry(&mut config, &said(None)).unwrap();
        assert_eq!(config.sandbox_wake_retry_ms, 15_000, "nothing said: the default");
        read_sandbox_wake_retry(&mut config, &said(Some(" 2500 "))).unwrap();
        assert_eq!((config.sandbox_wake_retry_ms, config.no_node_ms), (2_500, 120_000), "it alone");
        read_sandbox_wake_retry(&mut config, &said(Some("0"))).unwrap();
        assert_eq!(config.sandbox_wake_retry_ms, 1, "a millisecond at least");
        let err = read_sandbox_wake_retry(&mut config, &said(Some("soon"))).unwrap_err();
        assert!(err.contains("PILL_HUB_SANDBOX_WAKE_RETRY_MS"), "{err}");
    }

    /// The `pill-node` sent into sandboxes is the hub's to find unless a
    /// path is named: unset or blank names none.
    #[test]
    fn a_sandbox_node_bin_is_a_path_named_or_none() {
        assert_eq!(Config::at("/nowhere").sandbox_node_bin, None);
        assert_eq!(sandbox_node_bin_of(None), None);
        assert_eq!(sandbox_node_bin_of(Some("")), None);
        assert_eq!(sandbox_node_bin_of(Some("  \t")), None);
        assert_eq!(sandbox_node_bin_of(Some(" /opt/pill/pill-node ")), Some(PathBuf::from("/opt/pill/pill-node")));
    }

    /// Each kind of thread is listed as the rollout has it unless told
    /// otherwise; `full` and `tiered` say it of every kind, `kind=…` of one
    /// (the rest staying as the default has them, so one kind is put back
    /// alone), and anything else is refused, never read as a guess.
    #[test]
    fn the_tool_surface_is_the_rollouts_until_told_otherwise_kind_by_kind() {
        let rollout = ToolSurfaces::all(ToolSurface::Tiered);
        assert_eq!(ToolSurfaces::default(), rollout);
        assert_eq!(Config::at("/nowhere").tool_surface, rollout);
        assert_eq!(ToolSurfaces::parse("full").unwrap(), ToolSurfaces::all(ToolSurface::Full));
        assert_eq!(ToolSurfaces::parse(" tiered ").unwrap(), ToolSurfaces::all(ToolSurface::Tiered));
        assert_eq!(
            ToolSurfaces::parse("home=tiered,worker=full,hive=full").unwrap(),
            ToolSurfaces { home: ToolSurface::Tiered, worker: ToolSurface::Full, hive: ToolSurface::Full }
        );
        // A kind not named stays as the default has it: each kind is put
        // back, or turned on, alone.
        for (said, kind) in [("home", 0), ("worker", 1), ("hive", 2)] {
            for surface in [ToolSurface::Full, ToolSurface::Tiered] {
                let text = format!("{said}={}", if surface == ToolSurface::Full { "full" } else { "tiered" });
                let mut wanted = ToolSurfaces::default();
                *[&mut wanted.home, &mut wanted.worker, &mut wanted.hive].into_iter().nth(kind).unwrap() = surface;
                assert_eq!(ToolSurfaces::parse(&text).unwrap(), wanted, "{text}");
            }
        }
        assert_eq!(ToolSurfaces::parse(" hive = tiered , home=full ,").unwrap(), ToolSurfaces { home: ToolSurface::Full, hive: ToolSurface::Tiered, ..ToolSurfaces::default() });
        for wrong in ["", "Tiered", "lean", "home", "home=lean", "owner=tiered", "home=tiered,home=full", ",", "home=tiered;worker=tiered"] {
            assert!(ToolSurfaces::parse(wrong).is_err(), "{wrong:?} was read");
        }
    }

    /// A hub is a review hub only when told so in so many words: off by
    /// default and for the usual noes, on for the usual yeses, refused for
    /// anything else; a review setting without it stops the hub.
    #[test]
    fn a_hub_is_a_review_hub_only_when_told_so() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| (*v).to_owned());
        assert!(Config::at("/nowhere").review.is_none(), "off by default");
        assert_eq!(review_hub_of(&env(&[])), Ok(None));
        for off in ["", " ", "0", "false", "No", "OFF"] {
            let pairs: &'static [(&'static str, &'static str)] = Box::leak(Box::new([("PILL_HUB_REVIEW_MODE", off)]));
            assert_eq!(review_hub_of(&env(pairs)), Ok(None), "{off:?} is off");
        }
        // A review setting on a hub not in review mode is a mistake, said so.
        for name in REVIEW_SETTINGS {
            let pairs: &'static [(&'static str, &'static str)] = Box::leak(Box::new([(name, "pd_0123456789abcdef0123456789abcdef")]));
            let err = review_hub_of(&env(pairs)).unwrap_err();
            assert!(err.contains(name) && err.contains("PILL_HUB_REVIEW_MODE is off"), "{err}");
        }
        for yes in ["1", "true", " YES ", "On"] {
            assert_eq!(review_mode_flag(Some(yes)), Ok(true), "{yes:?}");
        }
        for unclear in ["disabled", "2", "enabled", "y"] {
            let pairs: &'static [(&'static str, &'static str)] = Box::leak(Box::new([("PILL_HUB_REVIEW_MODE", unclear)]));
            assert!(review_hub_of(&env(pairs)).unwrap_err().contains("PILL_HUB_REVIEW_MODE is 1, true"), "{unclear:?} is refused, never on");
        }
        let on = review_hub_of(&env(&[("PILL_HUB_REVIEW_MODE", "1")])).unwrap().unwrap();
        assert_eq!((on.token, on.member.as_str(), on.days, on.max_uses), (None, "App Review", 30, 50));
        let set = review_hub_of(&env(&[("PILL_HUB_REVIEW_MODE", "true"), ("PILL_HUB_REVIEW_TOKEN", " pd_0123456789abcdef0123456789abcdef "), ("PILL_HUB_REVIEW_MEMBER", "Reviewer"), ("PILL_HUB_REVIEW_DAYS", "90"), ("PILL_HUB_REVIEW_MAX_USES", "500")])).unwrap().unwrap();
        assert_eq!(set.token.as_deref(), Some("pd_0123456789abcdef0123456789abcdef"));
        assert_eq!((set.member.as_str(), set.days, set.max_uses), ("Reviewer", 90, 500));
        assert!(!format!("{set:?}").contains("0123456789abcdef"), "the token is never shown");
        for (name, bad) in [("PILL_HUB_REVIEW_TOKEN", "pd_short"), ("PILL_HUB_REVIEW_TOKEN", "pj_0123456789abcdef0123456789abcdef"), ("PILL_HUB_REVIEW_TOKEN", "pd_0123456789abcdef0123456789abcde!"), ("PILL_HUB_REVIEW_DAYS", "0"), ("PILL_HUB_REVIEW_DAYS", "91"), ("PILL_HUB_REVIEW_MAX_USES", "0"), ("PILL_HUB_REVIEW_MAX_USES", "501"), ("PILL_HUB_REVIEW_DAYS", "ten")] {
            let pairs: &'static [(&'static str, &'static str)] = Box::leak(Box::new([("PILL_HUB_REVIEW_MODE", "1"), (name, bad)]));
            assert!(review_hub_of(&env(pairs)).is_err(), "{name}={bad} is refused");
        }
    }

    /// The Redpill track is offered only when the hub is told so: off when
    /// unset, blank or any of the usual noes, in any case; on otherwise.
    #[test]
    fn the_redpill_track_is_offered_only_when_the_hub_is_told_so() {
        assert!(!Config::at("/nowhere").redpill_enabled, "off by default");
        assert!(!redpill_flag(None), "unset");
        for off in ["", "  ", "\t", "0", " 0 ", "false", "FALSE", "False", "no", "No", "NO", "off", "Off", "OFF"] {
            assert!(!redpill_flag(Some(off)), "{off:?} is off");
        }
        for on in ["1", "true", "TRUE", "True", "yes", "YES", "on", "On", " 1 ", "enabled"] {
            assert!(redpill_flag(Some(on)), "{on:?} is on");
        }
    }

    /// What a hub offers follows its build, then the Redpill switch, then
    /// what it is told by name; an unfinished part only by name.
    #[test]
    fn the_features_a_hub_offers_follow_its_track_and_what_it_is_told() {
        use pill_proto::features::{resolve_features, ReleaseChannel};
        let mut config = Config::at("/nowhere");
        assert_eq!(config.features_override, None, "nothing told by default");
        config.app_version = "0.1.1+abc123".into();
        assert_eq!(config.resolve_advertised_features(), resolve_features(ReleaseChannel::Stable, None));
        config.redpill_enabled = true;
        assert_eq!(config.resolve_advertised_features(), resolve_features(ReleaseChannel::Redpill, None));
        config.redpill_enabled = false;
        config.app_version = "0.1.1-redpill.46+abc123".into();
        assert_eq!(config.resolve_advertised_features(), resolve_features(ReleaseChannel::Redpill, None));
        config.features_override = Some("none, inbox_history, no_such_part".into());
        let told = config.resolve_advertised_features();
        assert_eq!(told.tokens, ["feat:inbox_history"]);
        assert_eq!(told.unknown, ["no_such_part"]);
    }

    /// The Vault password is a part of the table like any other: offered on
    /// either track, unless the hub is told to leave it out; and by itself,
    /// whatever else it is told.
    #[test]
    fn the_vault_password_is_offered_on_every_track_unless_it_is_left_out_by_name() {
        let mut config = Config::at("/nowhere");
        config.app_version = "0.1.1+abc123".into();
        assert!(config.offers_vault_password(), "Stable");
        config.features_override = Some("-vault_password".into());
        assert!(!config.offers_vault_password(), "left out by name on Stable");
        config.vault_password_enabled = true;
        assert!(config.offers_vault_password(), "PILL_HUB_VAULT_PASSWORD=1");
        config.features_override = None;
        config.vault_password_enabled = false;
        config.redpill_enabled = true;
        assert!(config.offers_vault_password(), "PILL_HUB_REDPILL=1");
        config.features_override = Some("-vault_password".into());
        assert!(!config.offers_vault_password(), "left out by name on Redpill");
        config.features_override = None;
        config.redpill_enabled = false;
        config.app_version = "0.1.1-redpill.46+abc123".into();
        assert!(config.offers_vault_password(), "a Redpill build");
        config.app_version = "0.1.1+abc123".into();
        config.features_override = Some("none".into());
        assert!(!config.offers_vault_password(), "told to offer nothing");
        config.features_override = Some("none,vault_password".into());
        assert!(config.offers_vault_password() && config.resolve_advertised_features().unknown.is_empty(), "the table has it");
        config.features_override = Some("all, -vault_password".into());
        assert!(!config.offers_vault_password());
        config.vault_password_enabled = true;
        assert!(config.offers_vault_password());
    }

    /// The pull request card's two tools go with its part of the app: on
    /// either track, unless the hub is told to leave it out.
    #[test]
    fn a_pull_request_cards_tools_are_withheld_where_its_part_is_not_offered() {
        let forge = crate::integrations::git_forge::TOOLS;
        let mut config = Config::at("/nowhere");
        config.app_version = "0.1.1+abc123".into();
        assert!(config.withheld_tools().is_empty(), "Stable");
        config.features_override = Some("-git_forges_pr_card".into());
        assert_eq!(config.withheld_tools(), forge, "turned off by name on Stable");
        config.features_override = Some("none".into());
        assert_eq!(config.withheld_tools(), forge, "told to offer nothing");
        config.features_override = Some("none,git_forges_pr_card".into());
        assert!(config.withheld_tools().is_empty(), "told by name");
        config.features_override = None;
        config.app_version = "0.1.1-redpill.46+abc123".into();
        assert!(config.withheld_tools().is_empty(), "Redpill");
        config.features_override = Some("-git_forges_pr_card".into());
        assert_eq!(config.withheld_tools(), forge, "turned off by name on Redpill");
    }

    /// A hub made in code (every test's, every demo's) sends no machine an
    /// install it did not ask for; one run from its environment keeps its
    /// connected built-ins at their pins unless told `off`.
    #[test]
    fn integration_reconcile_is_off_in_code_and_on_from_the_environment_unless_turned_off() {
        assert!(!Config::at("/nowhere").integration_reconcile, "off for a hub made in code");
        assert!(integration_reconcile_on(None), "on by default from the environment");
        for on in ["on", "1", "true", "yes", "anything"] {
            assert!(integration_reconcile_on(Some(on)), "{on:?} is on");
        }
        for off in ["off", "OFF", " Off ", "0", "false", "False", "no", "NO"] {
            assert!(!integration_reconcile_on(Some(off)), "{off:?} is off");
        }
    }

    /// A hub started from `Config::at` (every test's, every demo's) never
    /// asks the release mirror (`Some(0)`); the default cadence, which a
    /// hub left to it (`None`) uses, is 6 hours.
    #[test]
    fn a_library_hub_never_looks_for_releases_and_default_cadence_is_six_hours() {
        assert_eq!(Config::at("/nowhere").release_check_ms, Some(0), "off by default");
        assert_eq!(DEFAULT_RELEASE_CHECK_MS, 6 * 3_600_000);
    }

    /// A running turn silent for half an hour is nudged by default, the
    /// same 30 minutes the app shows; the environment may change it or, with
    /// `0`, turn it off, and leaving it unset keeps the default.
    #[test]
    fn a_quiet_turn_is_nudged_after_thirty_minutes_unless_set() {
        let default = Config::at("/nowhere").quiet_after_ms;
        assert_eq!(default, Some(30 * 60_000));
        assert_eq!(default, Some(u64::from(pill_proto::DEFAULT_STUCK_IF_SILENT_MINS) * 60_000));
        assert_eq!(quiet_after(None, default), default, "unset keeps the default");
        assert_eq!(quiet_after(Some(0), default), None, "0 turns it off");
        assert_eq!(quiet_after(Some(90_000), default), Some(90_000));
    }

    #[test]
    fn the_default_app_version_names_the_build() {
        let version = built_version();
        assert!(version.starts_with(VERSION), "{version}");
        if env!("PILL_BUILD_VERSION_SET").is_empty() {
            assert_eq!(VERSION, env!("CARGO_PKG_VERSION"), "unstamped, the crate's own version");
        }
        let sha = env!("PILL_GIT_SHA");
        if !sha.is_empty() {
            let stamped = !env!("PILL_BUILD_VERSION_SET").is_empty() || VERSION.contains('-');
            assert_eq!(version, format!("{VERSION}{}{sha}", if stamped { '+' } else { '-' }));
        }
        assert_eq!(Config::at("/nowhere").app_version, version);
    }

    /// A plain version keeps `-<sha12>`; a stamped or pre-release one takes
    /// `+<sha12>`; no commit, the version alone.
    #[test]
    fn a_built_version_names_its_commit_as_its_version_allows() {
        let sha = "1a2b3c4d5e6f";
        assert_eq!(format_built_version("0.1.0", sha, false), "0.1.0-1a2b3c4d5e6f");
        assert_eq!(format_built_version("0.1.0", sha, true), "0.1.0+1a2b3c4d5e6f");
        assert_eq!(format_built_version("0.1.1-redpill.1", sha, true), "0.1.1-redpill.1+1a2b3c4d5e6f");
        assert_eq!(format_built_version("0.1.1-redpill.1", sha, false), "0.1.1-redpill.1+1a2b3c4d5e6f");
        assert_eq!(format_built_version("0.1.0", "", false), "0.1.0");
        assert_eq!(format_built_version("0.1.1-redpill.1", "", true), "0.1.1-redpill.1");
    }

    /// A stamped Redpill build's version, commit and all, reads as its
    /// release in both readers (and through `release_version`, as the
    /// hub's updates and self-check read it), and above the release
    /// before it.
    #[test]
    fn a_stamped_redpill_build_reads_as_its_release() {
        let built = format_built_version("0.1.1-redpill.1", "1a2b3c4d5e6f", true);
        for text in [built.clone(), crate::release::release_version(&built)] {
            let ours = pill_release::Version::parse(&text).unwrap();
            assert_eq!(ours, pill_release::Version::parse("0.1.1-redpill.1").unwrap());
            assert!(ours > pill_release::Version::parse("0.1.0").unwrap());
            assert_eq!(ours.to_string(), "0.1.1-redpill.1");
            let proto = pill_proto::release_version::ReleaseVersion::parse(&text).unwrap();
            assert_eq!(proto, pill_proto::release_version::ReleaseVersion::parse("0.1.1-redpill.1").unwrap());
            assert!(proto > pill_proto::release_version::ReleaseVersion::parse("0.1.0").unwrap());
        }
        // An unstamped plain build's `-<sha12>` reads as build metadata too.
        let plain = crate::release::release_version(&format_built_version("0.1.0", "1a2b3c4d5e6f", false));
        assert_eq!(pill_release::Version::parse(&plain).unwrap(), pill_release::Version::parse("0.1.0").unwrap());
    }

    /// A body named by where it is comes marked to be written as it is: its
    /// own braces (a program's `{token}`, `${model}`) are no names of the
    /// node's. A body written in the defaults themselves stays one to fill.
    #[test]
    fn a_body_named_by_where_it_is_is_marked_to_be_written_as_it_is() {
        let text = r#"{"harness": "h", "files": [
            {"path": "{home}/x.ts", "body_from": "h/x.ts"},
            {"path": "{home}/config", "body": "base = \"{address}\"\n"}
        ]}"#;
        let read = |from: &str| (from == "h/x.ts").then(|| "const t = `${model}`; // {token}\n".to_owned());
        let value: serde_json::Value = serde_json::from_str(&with_bodies(text, &read)).unwrap();
        assert_eq!(value["files"][0]["body"], format!("{}const t = `${{model}}`; // {{token}}\n", pill_proto::wire::VERBATIM));
        assert!(value["files"][0].get("body_from").is_none());
        assert_eq!(value["files"][1]["body"], "base = \"{address}\"\n");
        // The shipped Pi extension too.
        let pi = HarnessDefaults::Shipped.files().unwrap().into_iter().find(|(name, _)| name == "pi.json").unwrap().1;
        let pi: serde_json::Value = serde_json::from_str(&pi).unwrap();
        assert!(pi["files"][0]["body"].as_str().unwrap().starts_with(&format!("{}// pill for Pi", pill_proto::wire::VERBATIM)));
    }

    #[test]
    fn a_bundles_plugins_are_found_beside_its_bin_folder() {
        let root = std::env::temp_dir().join(format!("pill-plugins-near-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(plugins_near(&bin), None, "no plugins anywhere");
        std::fs::create_dir_all(root.join("share/pill/plugins")).unwrap();
        assert_eq!(plugins_near(&bin), Some(root.join("share/pill/plugins")));
        std::fs::create_dir_all(root.join("Resources/plugins")).unwrap();
        assert_eq!(plugins_near(&bin), Some(root.join("Resources/plugins")), "a macOS bundle's Contents/Resources/plugins wins over share/");
        std::fs::create_dir_all(root.join("plugins")).unwrap();
        assert_eq!(plugins_near(&bin), Some(root.join("plugins")), "a bundle's own plugins/ wins over Resources/");
        std::fs::create_dir_all(bin.join("plugins")).unwrap();
        assert_eq!(plugins_near(&bin), Some(bin.join("plugins")), "beside the program wins");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The install line a hub hands out runs as written: it fetches over
    /// https only, pipes into `bash` (install.sh is a bash script), and every
    /// flag it passes after `-s --` is one the repo's own install.sh takes,
    /// checked by running that script with them and `--help` (no network).
    /// It says what to install, so install.sh never asks: the app gives it
    /// with the join (or move-in) command on the next line, pasted together.
    #[test]
    fn the_default_install_line_runs_the_real_install_script_as_written() {
        let install = Config::at("/nowhere").install;
        assert!(install.starts_with("curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | "), "{install}");
        assert!(!install.contains("| sh") && !install.contains("--verify"), "{install}");
        let (_, run) = install.rsplit_once('|').expect("a pipe into a shell");
        let words: Vec<&str> = run.split_whitespace().collect();
        assert_eq!(words.first(), Some(&"bash"), "{install}");
        let flags: Vec<&str> = match words.iter().position(|w| *w == "--") {
            Some(at) => {
                assert_eq!(&words[1..at], ["-s"], "{install}");
                words[at + 1..].to_vec()
            }
            None => {
                assert_eq!(words.len(), 1, "{install}");
                Vec::new()
            }
        };
        assert!(flags.contains(&"--cli-only"), "{install} would ask at a terminal what to install");
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/install.sh");
        let out = std::process::Command::new(words[0]).arg(&script).args(&flags).arg("--help").env_clear().env("PATH", std::env::var_os("PATH").unwrap_or_default()).output().unwrap();
        assert!(out.status.success(), "{install}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).contains("https://pill.dev/install.sh | bash"));
    }
}
