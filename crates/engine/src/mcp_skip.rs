//! Antigravity's optional MCP servers that failed to start, left out of
//! a message's runs again so its turn goes on without them.
//!
//! agy_acp_server (verified on 1.5.2, boat.dev `job_01MA4J44P5YKAGGTG3MBYMY3JY`)
//! starts every MCP server a session names before the turn's model call,
//! and when one fails `initialize` it streams its words for it as the whole
//! reply and settles `end_turn` (B97): it names the first such server alone,
//! fails every later turn on that process the same way, and spends no model
//! request. A fresh process that resumes the session (`session/resume`)
//! with that server left out of `mcpServers` runs the turn: the list is the
//! process's, never kept in the session. Claude Code, Codex, OpenCode and Pi
//! skip a broken server themselves, and so does google's CLI (1.5.32, same
//! probe).
//!
//! The ACP harness fails such a turn in words naming the server
//! ([`zeron_proto::mcp_init_failure_in_error`]) and retires the process; the
//! engine then runs the turn again ([`McpSkips::decide`]):
//!
//! - Pill's own servers (the run's `mcp`, `pill`, `zeron`) are never left
//!   out: the failure stands (B97's runs again, if it passes).
//! - A server the run did not give agy (its own configuration's) cannot be
//!   left out by Pill: the failure stands, never a completed reply.
//! - An optional server (any other of the run's `extra_mcp`) failing for
//!   good is left out at once; one failing for a passing reason gets one
//!   more try with it kept, and is left out if it fails again.
//!
//! - An optional server that hung (`this MCP server took too long to
//!   answer`, a timeout, Go's `context canceled`) is left out at once: one
//!   more try only hangs the turn again (#29511).
//!
//! Everything in [`McpSkips`] is the message's own: each server is left out
//! at most once and kept for one more try at most once, and the runs again
//! are capped by the optional servers the message's first run had
//! ([`MAX_RUNS_AGAIN`] at most). A new message starts clean; the chat's
//! entry goes as its turn settles without another run again.
//!
//! What spans messages, chats and threads is [`McpCooldowns`] (#29511): an
//! optional server left out cools down engine-wide, keyed by its name and
//! its spec ([`fingerprint`]), `60s`, then `120s`, then `300s` at most, so
//! no run (of any chat) starts it again until its cooldown is over; a run
//! that then gets past it clears it, and a changed spec is a server of its
//! own, never cooling.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use zeron_proto::McpInitFailure;

/// The most times one message is run again for its MCP servers, whatever
/// the run gave: a bound under the per-server one.
pub(crate) const MAX_RUNS_AGAIN: usize = 8;

/// What the engine does about a turn that failed on an MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum McpInitRetry {
    /// Run the turn again with every server kept: an optional one failed
    /// for a passing reason, its first time on this message.
    Keep { server: String },
    /// Run the turn again without `server`, which is left out of the
    /// message's later runs ([`McpSkips::retain`]) and named in their
    /// reply's notice.
    Skip { server: String },
}

/// How soon a failed optional server is left out ([`McpSkips::decide`]),
/// and what its reply is told of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkipUrgency {
    /// A passing cause gets one more try with it kept; left out, the reply
    /// says it failed to start ([`skip_notice`]).
    Normal,
    /// Left out at once, as a server that hung ([`slow_or_cancelled`]) or
    /// failed again right after its cooldown ([`McpCooldowns::on_probation`]);
    /// the reply says it failed to start ([`skip_notice`]).
    AtOnce,
    /// Left out at once, the hub it is reached through not reached
    /// ([`is_hub_unreachable_mcp_error`], #35512), or its line dropped while
    /// the server started ([`McpCooldowns::recently_cleared`], #36848): the
    /// reply says it could not be reached ([`host_omitted_notice`]), as for
    /// a server the host left out itself.
    HubUnreachable,
}

/// One chat's current message: its servers left out, and what it spent.
#[derive(Debug, Default, Clone)]
pub(crate) struct McpSkips {
    /// The message all of the below is for.
    message_id: String,
    /// The most runs again this message may spend: twice the optional
    /// servers its first run had, at most [`MAX_RUNS_AGAIN`]. Fixed as the
    /// message starts, so servers left out never shrink it.
    cap: usize,
    /// Optional servers kept once already after a passing failure.
    kept: HashSet<String>,
    /// Runs again spent.
    runs_again: usize,
    /// Servers left out of the message's runs.
    skipped: HashSet<String>,
    /// Notices owed to the next run's reply: the earlier runs' own (see
    /// [`Self::carry`]), then one per server left out.
    notices: Vec<String>,
    /// An earlier run of the message got as far as sending it to agy
    /// (`session/prompt`), which kept it in the session as the turn's
    /// request before its MCP servers started (#37502): the run again on
    /// that session is told it is a retry of that very request, never a
    /// second one ([`Self::note_prompt_sent`]).
    prompt_sent: bool,
}

/// How many of `names` are optional: neither the run's own (`core`) nor
/// Pill's ([`zeron_proto::is_core_mcp_server`]).
fn optional_count<'a>(core: Option<&str>, names: impl IntoIterator<Item = &'a str>) -> usize {
    names
        .into_iter()
        .filter(|name| core != Some(*name) && !zeron_proto::is_core_mcp_server(name))
        .count()
}

impl McpSkips {
    /// The entry as `message_id`'s: a message other than the one it was
    /// for starts clean, its cap set from `optional` servers.
    fn message(&mut self, message_id: &str, optional: usize) {
        if self.message_id != message_id {
            *self = Self {
                message_id: message_id.to_owned(),
                cap: MAX_RUNS_AGAIN.min(2 * optional),
                ..Self::default()
            };
        }
    }

    /// What to do about `failure`, a turn of `message_id` that was given
    /// `core` (the run's own `mcp`) and `optional` (its `extra_mcp`
    /// names). `None`: the failure stands.
    ///
    /// `urgency`: whether a passing cause gets one more try, and which
    /// notice the server is named in when left out ([`SkipUrgency`]).
    pub(crate) fn decide(
        &mut self,
        failure: &McpInitFailure,
        message_id: &str,
        core: Option<&str>,
        optional: &[String],
        urgency: SkipUrgency,
    ) -> Option<McpInitRetry> {
        self.message(message_id, optional_count(core, optional.iter().map(String::as_str)));
        let server = failure.server.as_str();
        let is_core = core == Some(server) || zeron_proto::is_core_mcp_server(server);
        let given = optional.iter().any(|name| name == server);
        if is_core || !given || self.runs_again >= self.cap {
            return None;
        }
        self.runs_again += 1;
        if failure.transient && urgency == SkipUrgency::Normal && self.kept.insert(server.to_owned()) {
            return Some(McpInitRetry::Keep { server: server.to_owned() });
        }
        self.skipped.insert(server.to_owned());
        self.notices.push(match urgency {
            SkipUrgency::HubUnreachable => host_omitted_notice(server),
            SkipUrgency::Normal | SkipUrgency::AtOnce => skip_notice(server),
        });
        Some(McpInitRetry::Skip { server: server.to_owned() })
    }

    /// `servers` (a run of `message_id`, its own server `core`) without
    /// those left out of the message's runs, and never one of Pill's own;
    /// the names it took out.
    pub(crate) fn retain(
        &mut self,
        servers: &mut Vec<zeron_proto::McpServer>,
        message_id: &str,
        core: Option<&str>,
    ) -> Vec<String> {
        self.message(message_id, optional_count(core, servers.iter().map(|s| s.name.as_str())));
        let mut left_out = Vec::new();
        servers.retain(|server| {
            let skip = !zeron_proto::is_core_mcp_server(&server.name) && self.skipped.contains(&server.name);
            if skip {
                left_out.push(server.name.clone());
            }
            !skip
        });
        left_out
    }

    /// A run of `message_id` sent it to agy before failing on an MCP
    /// server (#37502); nothing for another message.
    pub(crate) fn note_prompt_sent(&mut self, message_id: &str) {
        if self.message_id == message_id {
            self.prompt_sent = true;
        }
    }

    /// Whether an earlier run of `message_id` sent it to agy before failing
    /// on an MCP server ([`Self::note_prompt_sent`]).
    pub(crate) fn prompt_sent(&self, message_id: &str) -> bool {
        self.message_id == message_id && self.prompt_sent
    }

    /// The notices owed to `message_id`'s next run, taken; none for
    /// another message.
    pub(crate) fn take_notices(&mut self, message_id: &str) -> Vec<String> {
        if self.message_id != message_id {
            return Vec::new();
        }
        std::mem::take(&mut self.notices)
    }

    /// `notices`, which a run of `message_id` opened with and that run
    /// again before showing them, are owed to the next run's reply, ahead
    /// of any owed already.
    pub(crate) fn carry(&mut self, message_id: &str, mut notices: Vec<String>) {
        if self.message_id != message_id || notices.is_empty() {
            return;
        }
        notices.append(&mut self.notices);
        self.notices = notices;
    }
}

/// The note a reply opens with when `server` failed to start and the turn
/// ran without it.
pub(crate) fn skip_notice(server: &str) -> String {
    format!("The tool server {server} failed to start, so this reply runs without it")
}

/// The note a reply opens with when its run starts without `server`, which
/// failed to start a moment ago and is cooling down ([`McpCooldowns`]).
pub(crate) fn cooldown_notice(server: &str) -> String {
    format!("The tool server {server} failed to start recently, so this reply runs without it")
}

/// The note a reply opens with when its run starts without `server`, which
/// the host left out of it: the hub that reaches it is not reached now
/// (spec #35512, [`crate::registry::PreparedRun::omitted_mcp`]); and when
/// its turn failed because the hub that reaches it could not be reached
/// ([`SkipUrgency::HubUnreachable`], #36562 R2-N2), or dropped while the
/// server started (#36848), named the same way.
pub(crate) fn host_omitted_notice(server: &str) -> String {
    format!("The tool server {server} could not be reached, so this reply runs without it")
}

/// Whether `error`, the turn's error naming `server`'s MCP start failure,
/// says the server hung rather than refused: it took too long to answer,
/// timed out, or Go's context was cancelled while it started (#29511).
/// Such a server only hangs the next try too, so it is left out at once.
/// The server's own name is no cause.
pub(crate) fn slow_or_cancelled(error: &str, server: &str) -> bool {
    // A cut context in either spelling, as zeron-proto reads it as a
    // passing cause ([`zeron_proto::MCP_INIT_CONTEXT_CUT`]).
    const HUNG: &[&str] = &["took too long to answer", "deadline exceeded", "timed out", "timeout"];
    let cause = failure_cause(error, server);
    HUNG.iter()
        .chain(zeron_proto::MCP_INIT_CONTEXT_CUT)
        .any(|said| cause.contains(said))
}

/// Whether `error`, the turn's error naming `server`'s MCP start failure,
/// says Pill's hub could not be reached to open it (the node's `NO_HUB`,
/// spec #35512): the server itself is not at fault, so it is left out at
/// once and never cools down. The server's own name is no cause.
pub(crate) fn is_hub_unreachable_mcp_error(error: &str, server: &str) -> bool {
    // The node's MCP proxy's words (`pill-node`'s `mcp_proxy::NO_HUB`),
    // shared through zeron-proto so neither side's wording drifts.
    failure_cause(error, server).contains(zeron_proto::MCP_INIT_HUB_UNREACHABLE)
}

/// The headline of `error`, lowercase, with where it names `server`
/// (`for <name>:`, `'<name>'`) masked: a name like `time` elsewhere is a
/// word of the cause (#29511 M3).
fn failure_cause(error: &str, server: &str) -> String {
    let headline = error.lines().next().unwrap_or_default().to_ascii_lowercase();
    let server = server.to_ascii_lowercase();
    if server.is_empty() {
        headline
    } else {
        headline
            .replacen(&format!("for {server}:"), "for :", 1)
            .replacen(&format!("'{server}'"), "''", 1)
    }
}

/// How long an optional MCP server that failed cools down
/// ([`McpCooldowns`]): `base` after its first failure in a row, twice that
/// after its second, `cap` from its third on. A zero `base` keeps none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CooldownPolicy {
    pub(crate) base: Duration,
    pub(crate) cap: Duration,
}

/// The engine's own: `60s`, `120s`, then `300s`.
pub(crate) const DEFAULT_COOLDOWN: CooldownPolicy = CooldownPolicy {
    base: Duration::from_secs(60),
    cap: Duration::from_secs(300),
};

impl Default for CooldownPolicy {
    fn default() -> Self {
        DEFAULT_COOLDOWN
    }
}

impl CooldownPolicy {
    /// The cooldown after `failures` failures in a row (at least one).
    pub(crate) fn after(&self, failures: u32) -> Duration {
        match failures {
            0 => Duration::ZERO,
            1 => self.base.min(self.cap),
            2 => self.base.saturating_mul(2).min(self.cap),
            _ => self.cap,
        }
    }
}

/// The relay variable naming which hub MCP server a `pill-node tools`
/// relay reaches (`mcp:<id>`, or a built-in's name): not a secret.
const RELAY_SERVER_ENV: &str = "PILL_TOOLS_SERVER";

/// What identifies an MCP server's spec for its cooldown: how it is run
/// (`command`, `args`), reached (`url`), and, for a hub server reached
/// through the node's relay (every one Antigravity gets: the same command
/// and args for all), which server the relay names ([`RELAY_SERVER_ENV`]),
/// so a hub server replaced by another id cools down afresh (#29511 P2-2).
/// The rest of its environment and its headers, which may hold secrets
/// (the relay's per-thread `PILL_TOOLS_KEY` among them, which would also
/// keep the cooldown from spanning threads), are left out. A hub server
/// reconfigured in place under the same id keeps its print: the engine
/// cannot see that, and its cooldown lasts the cap at most.
pub(crate) fn fingerprint(server: &zeron_proto::McpServer) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    server.command.hash(&mut hasher);
    server.args.hash(&mut hasher);
    server.url.hash(&mut hasher);
    server.env.get(RELAY_SERVER_ENV).hash(&mut hasher);
    hasher.finish()
}

/// One optional server's cooldown ([`McpCooldowns`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cooldown {
    /// The spec it failed with ([`fingerprint`]).
    print: u64,
    /// Its failures in a row, never reset by its cooldown running out: only
    /// a run that gets past it ([`McpCooldowns::healed`]) does.
    failures: u32,
    /// When it may run again.
    until: Instant,
}

/// How long a server named to [`McpCooldowns::clear_servers`] is spared a
/// cooldown for hanging: a turn whose `initialize` went unanswered on the
/// line that dropped may end only after the hub's welcome cleared it
/// (#36848).
///
/// The node names a server only once its own wait for the answer is over, so
/// all that is left to outlast is the failure's way from the node's relay
/// through agy to the engine, a second or two.
///
/// Invariant: well under `pill-proto`'s `MCP_PROXY_INIT_TIMEOUT_MS` (15s),
/// the least a proxied `initialize` is waited for. One sent on the new line
/// that goes unanswered then fails only after the grace, and cools its
/// server down as ever. This crate cannot see that constant: lowering it
/// means looking at this one too.
pub(crate) const CLEAR_GRACE: Duration = Duration::from_secs(5);

/// The engine-wide cooldowns of optional MCP servers that failed to start
/// (#29511), one per server name: its spec ([`fingerprint`]) is part of its
/// key, so a server whose spec changed is another server, never cooling.
/// Never one of Pill's own servers ([`zeron_proto::is_core_mcp_server`]).
#[derive(Debug)]
pub(crate) struct McpCooldowns {
    policy: CooldownPolicy,
    /// [`CLEAR_GRACE`], unless a test set its own
    /// ([`Self::set_clear_grace`]).
    clear_grace: Duration,
    servers: HashMap<String, Cooldown>,
    /// How many times servers were named to [`Self::clear_servers`]: a run
    /// notes it as it leaves servers out ([`Self::clear_epoch`]).
    clear_epoch: u64,
    /// Each server named to [`Self::clear_servers`] (lowercase), with the
    /// [`Self::clear_epoch`] it was last named at: one per name.
    cleared_at: HashMap<String, u64>,
    /// Each server named to [`Self::clear_servers`] (lowercase) within
    /// the grace, with when ([`Self::recently_cleared`]).
    recently_cleared: HashMap<String, Instant>,
}

impl Default for McpCooldowns {
    fn default() -> Self {
        Self {
            policy: CooldownPolicy::default(),
            clear_grace: CLEAR_GRACE,
            servers: HashMap::new(),
            clear_epoch: 0,
            cleared_at: HashMap::new(),
            recently_cleared: HashMap::new(),
        }
    }
}

impl McpCooldowns {
    pub(crate) fn set_policy(&mut self, policy: CooldownPolicy) {
        self.policy = policy;
    }

    pub(crate) fn set_clear_grace(&mut self, grace: Duration) {
        self.clear_grace = grace;
    }

    /// `name` (spec `print`) failed to start at `now` and was left out: it
    /// cools down for longer each failure in a row. A failure while it
    /// still cools (another thread's, of the same incident) counts no more. What it cools down for,
    /// none for one of Pill's own or with no cooldown kept.
    pub(crate) fn failed(&mut self, name: &str, print: u64, now: Instant) -> Duration {
        if zeron_proto::is_core_mcp_server(name) || self.policy.base.is_zero() {
            return Duration::ZERO;
        }
        let (failures, until) = match self.servers.get(name) {
            // Still cooling: one incident however many threads hit it at
            // once (#29511 P2-1). Its count stays; its end only moves out.
            Some(cooldown) if cooldown.print == print && cooldown.until > now => {
                (cooldown.failures, cooldown.until.max(now + self.policy.after(cooldown.failures)))
            }
            Some(cooldown) if cooldown.print == print => {
                let failures = cooldown.failures.saturating_add(1);
                (failures, now + self.policy.after(failures))
            }
            _ => (1, now + self.policy.after(1)),
        };
        self.servers.insert(name.to_owned(), Cooldown { print, failures, until });
        self.policy.after(failures)
    }

    /// When `name` (spec `print`) may run again, while it is cooling down
    /// at `now`; `None` once it may.
    pub(crate) fn cooling(&self, name: &str, print: u64, now: Instant) -> Option<Instant> {
        self.servers
            .get(name)
            .filter(|cooldown| cooldown.print == print && cooldown.until > now)
            .map(|cooldown| cooldown.until)
    }

    /// Whether `name` (spec `print`) failed lately and has not been got past
    /// since: cooling still, or out of its cooldown on trial.
    pub(crate) fn on_probation(&self, name: &str, print: u64) -> bool {
        self.servers.get(name).is_some_and(|cooldown| cooldown.print == print)
    }

    /// A run with `name` (spec `print`) got past its start at `now`: its
    /// failures in a row are over. Not while it cools down again (another
    /// run failed on it meanwhile).
    pub(crate) fn healed(&mut self, name: &str, print: u64, now: Instant) {
        if self.servers.get(name).is_some_and(|cooldown| cooldown.print == print && cooldown.until <= now) {
            self.servers.remove(name);
        }
    }

    /// `names` (any ASCII case) may run again at once, `now`: their
    /// cooldowns and failures in a row are gone, every other server's kept.
    /// The names whose cooldown it cleared. For servers whose `initialize`
    /// only went unanswered because the node's line to the hub silently
    /// dropped (#36562 R1-N2): not the server's fault. Each named, cooling
    /// or not, is spared a cooldown for hanging for [`CLEAR_GRACE`]
    /// ([`Self::recently_cleared`]): a turn that hung on that line may fail
    /// only after this. A run that left one out is one with a stale list
    /// ([`Self::cleared_since`]).
    pub(crate) fn clear_servers(&mut self, names: &[String], now: Instant) -> Vec<String> {
        if names.is_empty() {
            return Vec::new();
        }
        self.clear_epoch = self.clear_epoch.saturating_add(1);
        let grace = self.clear_grace;
        self.recently_cleared.retain(|_, at| now.saturating_duration_since(*at) < grace);
        for name in names {
            let name = name.to_ascii_lowercase();
            self.cleared_at.insert(name.clone(), self.clear_epoch);
            self.recently_cleared.insert(name, now);
        }
        let mut cleared = Vec::new();
        self.servers.retain(|server, _| {
            let clear = names.iter().any(|name| name.eq_ignore_ascii_case(server));
            if clear {
                cleared.push(server.clone());
            }
            !clear
        });
        cleared.sort();
        cleared
    }

    /// Whether `name` (any ASCII case) was named to [`Self::clear_servers`]
    /// within [`CLEAR_GRACE`] of `now`: its hang then is the dropped line's,
    /// so it does not cool down for it (#36848). Kept for the whole grace,
    /// however many turns it spares.
    pub(crate) fn recently_cleared(&self, name: &str, now: Instant) -> bool {
        self.recently_cleared
            .get(&name.to_ascii_lowercase())
            .is_some_and(|at| now.saturating_duration_since(*at) < self.clear_grace)
    }

    /// How many times servers were named to [`Self::clear_servers`] so far:
    /// what a run that leaves servers out notes, for [`Self::cleared_since`].
    pub(crate) fn clear_epoch(&self) -> u64 {
        self.clear_epoch
    }

    /// Whether any of `names` (any ASCII case) was named to
    /// [`Self::clear_servers`] after `epoch` ([`Self::clear_epoch`]): a
    /// process started without it then would carry on without a server
    /// that may run again (#36848).
    pub(crate) fn cleared_since(&self, names: &[String], epoch: u64) -> bool {
        names.iter().any(|name| {
            self.cleared_at
                .get(&name.to_ascii_lowercase())
                .is_some_and(|at| *at > epoch)
        })
    }

    /// Its failures in a row (tests).
    #[cfg(test)]
    fn failures(&self, name: &str) -> u32 {
        self.servers.get(name).map_or(0, |cooldown| cooldown.failures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(server: &str, transient: bool) -> McpInitFailure {
        McpInitFailure { server: server.into(), transient }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| (*n).to_owned()).collect()
    }

    fn servers(list: &[&str]) -> Vec<zeron_proto::McpServer> {
        list.iter()
            .map(|name| zeron_proto::McpServer {
                name: (*name).into(),
                command: "x".into(),
                args: Vec::new(),
                env: Default::default(),
                url: None,
                headers: Default::default(),
                supports_parallel_tool_calls: false,
            })
            .collect()
    }

    fn run_names(run: &[zeron_proto::McpServer]) -> Vec<String> {
        run.iter().map(|s| s.name.clone()).collect()
    }

    #[test]
    fn a_permanent_failure_on_an_optional_server_leaves_it_out_at_once() {
        let mut skips = McpSkips::default();
        let optional = names(&["pill", "pill_cua", "me-rowan-dia", "perplexity"]);
        assert_eq!(
            skips.decide(&failure("me-rowan-dia", false), "m1", None, &optional, SkipUrgency::Normal),
            Some(McpInitRetry::Skip { server: "me-rowan-dia".into() })
        );
        assert_eq!(skips.take_notices("m1"), vec![skip_notice("me-rowan-dia")]);
        assert!(skips.take_notices("m1").is_empty(), "owed once");
        let mut run = servers(&["pill", "pill_cua", "me-rowan-dia", "perplexity"]);
        assert_eq!(skips.retain(&mut run, "m1", None), names(&["me-rowan-dia"]));
        assert_eq!(run_names(&run), names(&["pill", "pill_cua", "perplexity"]));
    }

    /// `run-cloud` signed out, as Antigravity said it live (2026-12-27):
    /// left out on the first try, never kept for one more that only fails
    /// the same way, and cooling at once.
    #[test]
    fn a_signed_out_server_is_left_out_on_its_first_failure() {
        const ERROR: &str = "Antigravity ended the turn on a provider error: The MCP server 'run-cloud' failed to initialize: connection closed: calling \"initialize\": this integration is signed out, or its sign-in expired: the owner signs in again in Settings, Integrations. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        let failed = zeron_proto::mcp_init_failure_in_error(ERROR).expect("an MCP start failure");
        assert_eq!(failed, failure("run-cloud", false));
        assert!(!slow_or_cancelled(ERROR, "run-cloud") && !is_hub_unreachable_mcp_error(ERROR, "run-cloud"));
        let mut skips = McpSkips::default();
        let optional = names(&["pill", "run-cloud", "exa"]);
        assert_eq!(
            skips.decide(&failed, "m1", Some("pill"), &optional, SkipUrgency::Normal),
            Some(McpInitRetry::Skip { server: "run-cloud".into() })
        );
        assert!(skips.kept.is_empty(), "no try with it kept");
        let mut run = servers(&["pill", "run-cloud", "exa"]);
        assert_eq!(skips.retain(&mut run, "m1", Some("pill")), names(&["run-cloud"]));
        assert_eq!(run_names(&run), names(&["pill", "exa"]));
        let mut cooldowns = McpCooldowns::default();
        assert_eq!(cooldowns.failed("run-cloud", 1, Instant::now()), DEFAULT_COOLDOWN.base);
    }

    /// #37502: a run that sent the message to agy before failing on an MCP
    /// server is noted for that message alone, kept across its runs again
    /// (`Keep` then `Skip`), and gone with a new message.
    #[test]
    fn a_sent_prompt_is_the_messages_own_and_kept_across_its_runs_again() {
        let mut skips = McpSkips::default();
        let optional = names(&["pill", "a", "b"]);
        assert!(!skips.prompt_sent("m1"), "nothing sent yet");
        skips.note_prompt_sent("m1");
        assert!(!skips.prompt_sent("m1"), "no entry for m1 yet: never noted");
        assert_eq!(
            skips.decide(&failure("a", true), "m1", None, &optional, SkipUrgency::Normal),
            Some(McpInitRetry::Keep { server: "a".into() })
        );
        assert!(!skips.prompt_sent("m1"), "noted only when a run sent it");
        skips.note_prompt_sent("m1");
        assert!(skips.prompt_sent("m1"));
        assert!(!skips.prompt_sent("m2"), "another message's own");
        skips.note_prompt_sent("m2");
        assert!(!skips.prompt_sent("m2"), "a note for another message is dropped");
        assert_eq!(
            skips.decide(&failure("a", true), "m1", None, &optional, SkipUrgency::Normal),
            Some(McpInitRetry::Skip { server: "a".into() })
        );
        let mut run = servers(&["pill", "a", "b"]);
        skips.retain(&mut run, "m1", None);
        assert!(skips.prompt_sent("m1"), "kept across the message's runs again");
        // A new message starts clean.
        assert_eq!(
            skips.decide(&failure("b", false), "m2", None, &optional, SkipUrgency::Normal),
            Some(McpInitRetry::Skip { server: "b".into() })
        );
        assert!(!skips.prompt_sent("m2"), "a new message starts clean");
        assert!(!skips.prompt_sent("m1"));
    }

    #[test]
    fn a_passing_failure_is_kept_once_then_left_out() {
        let mut skips = McpSkips::default();
        let optional = names(&["pill", "me-rowan-flighty"]);
        let eof = failure("me-rowan-flighty", true);
        assert_eq!(
            skips.decide(&eof, "m1", None, &optional, SkipUrgency::Normal),
            Some(McpInitRetry::Keep { server: "me-rowan-flighty".into() })
        );
        let mut run = servers(&["pill", "me-rowan-flighty"]);
        assert!(skips.retain(&mut run, "m1", None).is_empty(), "kept for its one more try");
        assert_eq!(run.len(), 2);
        assert_eq!(
            skips.decide(&eof, "m1", None, &optional, SkipUrgency::Normal),
            Some(McpInitRetry::Skip { server: "me-rowan-flighty".into() })
        );
        assert_eq!(skips.retain(&mut run, "m1", None), names(&["me-rowan-flighty"]));
    }

    #[test]
    fn two_broken_servers_are_left_out_one_after_the_other_and_bounded() {
        let mut skips = McpSkips::default();
        let optional = names(&["pill", "me-rowan-dia", "me-rowan-flighty"]);
        assert!(matches!(skips.decide(&failure("me-rowan-dia", false), "m1", None, &optional, SkipUrgency::Normal), Some(McpInitRetry::Skip { .. })));
        assert!(matches!(skips.decide(&failure("me-rowan-flighty", false), "m1", None, &optional, SkipUrgency::Normal), Some(McpInitRetry::Skip { .. })));
        let mut run = servers(&["pill", "me-rowan-dia", "me-rowan-flighty"]);
        assert_eq!(skips.retain(&mut run, "m1", None), names(&["me-rowan-dia", "me-rowan-flighty"]));
        assert_eq!(skips.take_notices("m1").len(), 2);
        // However the failures go on, the runs again stop: 2 per optional
        // server at most (here 2 servers, Pill's own not counted), never a
        // loop.
        let mut more = 0;
        while skips.decide(&failure("me-rowan-dia", true), "m1", None, &optional, SkipUrgency::Normal).is_some() {
            more += 1;
            assert!(more < 10, "bounded");
        }
        assert_eq!(skips.runs_again, 4);
    }

    /// #25324 Step 4 (P2-2): the cap is the message's first run's, so each
    /// of three servers failing for a passing reason gets its one more try
    /// and is then left out, however the run's list shrinks meanwhile.
    #[test]
    fn three_passing_failures_are_each_kept_once_then_left_out() {
        let mut skips = McpSkips::default();
        let mut run = servers(&["pill", "a", "b", "c"]);
        let core = Some("pill");
        assert!(skips.retain(&mut run, "m1", core).is_empty());
        for server in ["a", "b", "c"] {
            let optional = run_names(&run);
            assert_eq!(
                skips.decide(&failure(server, true), "m1", core, &optional, SkipUrgency::Normal),
                Some(McpInitRetry::Keep { server: server.into() }),
                "{server}"
            );
            assert_eq!(
                skips.decide(&failure(server, true), "m1", core, &optional, SkipUrgency::Normal),
                Some(McpInitRetry::Skip { server: server.into() }),
                "{server}"
            );
            let mut next = servers(&["pill", "a", "b", "c"]);
            skips.retain(&mut next, "m1", core);
            run = next;
        }
        assert_eq!(run_names(&run), names(&["pill"]));
        assert_eq!(skips.runs_again, 6);
        assert_eq!(skips.take_notices("m1").len(), 3);
        // Never past the hard cap, however many servers the run had.
        let many: Vec<String> = (0..20).map(|n| format!("s{n}")).collect();
        let mut skips = McpSkips::default();
        let spent = many
            .iter()
            .take_while(|server| skips.decide(&failure(server, false), "m1", None, &many, SkipUrgency::Normal).is_some())
            .count();
        assert_eq!(spent, MAX_RUNS_AGAIN);
    }

    #[test]
    fn pills_own_servers_and_ones_the_run_never_gave_are_never_left_out() {
        let mut skips = McpSkips::default();
        let optional = names(&["pill", "zeron", "pill_cua"]);
        for core in ["pill", "zeron"] {
            assert_eq!(skips.decide(&failure(core, false), "m1", None, &optional, SkipUrgency::Normal), None, "{core}");
            assert_eq!(skips.decide(&failure(core, true), "m1", None, &optional, SkipUrgency::Normal), None, "{core}");
        }
        // The run's own `mcp`, whatever it is named.
        assert_eq!(skips.decide(&failure("host-tools", false), "m1", Some("host-tools"), &names(&["host-tools"]), SkipUrgency::Normal), None);
        // From the agent's own configuration: Pill cannot leave it out.
        assert_eq!(skips.decide(&failure("from-mcp-config", false), "m1", None, &optional, SkipUrgency::Normal), None);
        assert!(skips.take_notices("m1").is_empty());
        // Even a mark left by mistake never takes Pill's own out of a run.
        skips.skipped.insert("pill".into());
        let mut run = servers(&["pill", "pill_cua"]);
        assert!(skips.retain(&mut run, "m1", None).is_empty());
        assert_eq!(run.len(), 2);
    }

    /// #25324 Step 4 (P2-3): what one message left out is its own; the
    /// next message tries every server fresh, with its own count.
    #[test]
    fn a_new_message_tries_a_server_left_out_before_fresh() {
        let mut skips = McpSkips::default();
        let optional = names(&["me-rowan-dia"]);
        skips.decide(&failure("me-rowan-dia", false), "m1", None, &optional, SkipUrgency::Normal);
        let mut run = servers(&["me-rowan-dia"]);
        assert_eq!(skips.retain(&mut run.clone(), "m1", None), names(&["me-rowan-dia"]));
        // Owed to m1 alone.
        assert!(skips.take_notices("m2").is_empty());
        assert!(skips.retain(&mut run, "m2", None).is_empty());
        assert_eq!(run.len(), 1);
        assert!(skips.take_notices("m2").is_empty());
        assert_eq!(
            skips.decide(&failure("me-rowan-dia", true), "m2", None, &optional, SkipUrgency::Normal),
            Some(McpInitRetry::Keep { server: "me-rowan-dia".into() })
        );
    }

    /// #25324 Step 4 (M3): what a run opened with and never showed is owed
    /// to the next run first, then the new server's notice.
    #[test]
    fn carried_notices_go_ahead_of_the_new_one() {
        let mut skips = McpSkips::default();
        let optional = names(&["a", "b"]);
        skips.decide(&failure("b", false), "m1", None, &optional, SkipUrgency::Normal);
        skips.carry("m1", vec!["Started over".into(), skip_notice("a")]);
        assert_eq!(
            skips.take_notices("m1"),
            vec!["Started over".to_owned(), skip_notice("a"), skip_notice("b")]
        );
        skips.carry("m2", vec!["other".into()]);
        assert!(skips.take_notices("m1").is_empty(), "never another message's");
    }

    /// #29511 Part 4: a server that hung (a timeout, `context canceled`) is
    /// left out at once, never kept for a try that hangs again; so is one
    /// that skips at once for its probation. A passing refusal still gets
    /// its one more try.
    #[test]
    fn a_server_that_hung_is_left_out_at_once() {
        const SLOW: &str = "MCP load failed for dia: calling \"initialize\": this MCP server took too long to answer";
        const CANCELED: &str = "The MCP server 'better-stack' failed to initialize: failed to get tools: context canceled. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        const EOF: &str = "MCP load failed for me-rowan-flighty: calling \"initialize\": this MCP server's session ended before it answered";
        assert!(slow_or_cancelled(SLOW, "dia"));
        assert!(slow_or_cancelled(CANCELED, "better-stack"));
        // Either spelling of a cut context (#21677 M4).
        assert!(slow_or_cancelled(&CANCELED.replace("context canceled", "context cancelled"), "better-stack"));
        assert!(slow_or_cancelled("MCP load failed for docs: Post \"http://x\": context deadline exceeded", "docs"));
        assert!(!slow_or_cancelled(EOF, "me-rowan-flighty"));
        assert!(!slow_or_cancelled("MCP load failed for timeout-proxy: read: EOF", "timeout-proxy"), "its name is no cause");
        assert!(!slow_or_cancelled("The MCP server 'timeout-proxy' failed to initialize: read: EOF", "timeout-proxy"));
        assert!(slow_or_cancelled("MCP load failed for time: calling \"initialize\": i/o timeout", "time"), "a name inside the cause masks nothing");
        let optional = names(&["pill", "dia", "better-stack", "me-rowan-flighty"]);
        let mut skips = McpSkips::default();
        assert_eq!(
            skips.decide(&failure("better-stack", true), "m1", None, &optional, SkipUrgency::AtOnce),
            Some(McpInitRetry::Skip { server: "better-stack".into() })
        );
        assert_eq!(
            skips.decide(&failure("dia", false), "m1", None, &optional, SkipUrgency::AtOnce),
            Some(McpInitRetry::Skip { server: "dia".into() })
        );
        assert_eq!(
            skips.decide(&failure("me-rowan-flighty", true), "m1", None, &optional, SkipUrgency::Normal),
            Some(McpInitRetry::Keep { server: "me-rowan-flighty".into() })
        );
        // Pill's own never, however it hung.
        assert_eq!(skips.decide(&failure("pill", true), "m1", None, &optional, SkipUrgency::AtOnce), None);
    }

    /// #35512: a server the node could not reach through Pill's hub (its
    /// `NO_HUB`) is told apart from one that hung, refused or ended; a
    /// server's own name is no cause.
    #[test]
    fn a_server_the_hub_could_not_reach_is_told_apart() {
        const NO_HUB: &str = "the hub cannot be reached now, or does not carry MCP servers: try again shortly";
        let said = format!("MCP load failed for perplexity: calling \"initialize\": {NO_HUB}");
        assert!(is_hub_unreachable_mcp_error(&said, "perplexity"));
        assert!(is_hub_unreachable_mcp_error(&format!("The MCP server 'docs' failed to initialize: {NO_HUB}. Fix the MCP server."), "docs"));
        assert!(is_hub_unreachable_mcp_error(&said.to_ascii_uppercase(), "perplexity"), "in any case");
        assert!(!slow_or_cancelled(&said, "perplexity"), "it never hung");
        // Its name is no cause.
        assert!(!is_hub_unreachable_mcp_error("MCP load failed for hub-cannot-be-reached: read: EOF", "hub-cannot-be-reached"));
        assert!(!is_hub_unreachable_mcp_error("The MCP server 'hub-cannot-be-reached' failed to initialize: read: EOF", "hub-cannot-be-reached"));
        // Other causes are not the hub's.
        for other in [
            "MCP load failed for dia: calling \"initialize\": this MCP server took too long to answer",
            "MCP load failed for docs: Post \"http://x\": context deadline exceeded",
            "MCP load failed for me-rowan-flighty: calling \"initialize\": this MCP server's session ended before it answered",
            "MCP load failed for github: calling \"initialize\": 401 Unauthorized",
        ] {
            assert!(!is_hub_unreachable_mcp_error(other, "x"), "{other}");
        }
        // Only the headline is read, as `slow_or_cancelled` reads it.
        assert!(!is_hub_unreachable_mcp_error(&format!("MCP load failed for docs: read: EOF\n{NO_HUB}"), "docs"));
    }

    /// #36562 R2-N2: a server whose hub was not reached is left out at once
    /// (never kept, however passing its cause), and its reply says it could
    /// not be reached, as for one the host left out itself; a server that
    /// hung, or failed for good, is still said to have failed to start.
    #[test]
    fn a_server_the_hub_could_not_reach_is_named_as_not_reached() {
        let optional = names(&["pill", "perplexity", "better-stack", "dia"]);
        let mut skips = McpSkips::default();
        assert_eq!(
            skips.decide(&failure("perplexity", true), "m1", None, &optional, SkipUrgency::HubUnreachable),
            Some(McpInitRetry::Skip { server: "perplexity".into() }),
            "never kept for one more try"
        );
        assert_eq!(
            skips.decide(&failure("better-stack", false), "m1", None, &optional, SkipUrgency::HubUnreachable),
            Some(McpInitRetry::Skip { server: "better-stack".into() })
        );
        assert_eq!(
            skips.decide(&failure("dia", true), "m1", None, &optional, SkipUrgency::AtOnce),
            Some(McpInitRetry::Skip { server: "dia".into() })
        );
        assert_eq!(
            skips.take_notices("m1"),
            vec![host_omitted_notice("perplexity"), host_omitted_notice("better-stack"), skip_notice("dia")]
        );
        let mut run = servers(&["pill", "perplexity", "better-stack", "dia"]);
        assert_eq!(skips.retain(&mut run, "m1", None), names(&["perplexity", "better-stack", "dia"]));
        // Pill's own never, its hub reached or not.
        assert_eq!(skips.decide(&failure("pill", true), "m1", None, &optional, SkipUrgency::HubUnreachable), None);
        assert!(skips.take_notices("m1").is_empty());
    }

    /// #36562 R1-N2: clearing servers whose `initialize` went unanswered on
    /// a dropped hub line takes their cooldowns and counts away, in any
    /// case, and keeps every other server's.
    #[test]
    fn clearing_named_servers_keeps_every_other_cooldown() {
        let mut cooldowns = McpCooldowns::default();
        let perplexity = fingerprint(&spec("perplexity", "/opt/pill-node"));
        let better_stack = fingerprint(&spec("better-stack", "/opt/better-stack"));
        let now = Instant::now();
        cooldowns.failed("perplexity", perplexity, now);
        cooldowns.failed("perplexity", perplexity, now + Duration::from_secs(60));
        cooldowns.failed("better-stack", better_stack, now);
        cooldowns.failed("better-stack", better_stack, now + Duration::from_secs(60));
        assert_eq!(cooldowns.failures("perplexity"), 2);
        assert_eq!(cooldowns.clear_servers(&names(&["Perplexity", "never-cooled"]), now), names(&["perplexity"]));
        assert_eq!(cooldowns.cooling("perplexity", perplexity, now), None, "runs again at once");
        assert!(!cooldowns.on_probation("perplexity", perplexity));
        assert_eq!(cooldowns.failures("perplexity"), 0, "its count starts over");
        assert_eq!(cooldowns.failed("perplexity", perplexity, now), Duration::from_secs(60));
        assert!(cooldowns.cooling("better-stack", better_stack, now + Duration::from_secs(61)).is_some(), "the other server still cools");
        assert_eq!(cooldowns.failures("better-stack"), 2);
        assert!(cooldowns.clear_servers(&[], now).is_empty());
        assert!(cooldowns.clear_servers(&names(&["dia"]), now).is_empty(), "nothing to clear");
    }

    /// #36848: a server named to `clear_servers` is spared a cooldown for
    /// hanging for `CLEAR_GRACE`, in any case, cooling when named or not;
    /// every other server is not, and the grace runs out.
    #[test]
    fn a_cleared_server_is_recently_cleared_for_the_grace_alone() {
        let mut cooldowns = McpCooldowns::default();
        let perplexity = fingerprint(&spec("perplexity", "/opt/pill-node"));
        let now = Instant::now();
        cooldowns.failed("perplexity", perplexity, now);
        assert!(!cooldowns.recently_cleared("perplexity", now), "never named");
        cooldowns.clear_servers(&names(&["Perplexity", "not-yet-cooling"]), now);
        for name in ["perplexity", "PERPLEXITY", "not-yet-cooling", "Not-Yet-Cooling"] {
            assert!(cooldowns.recently_cleared(name, now), "{name}");
            assert!(cooldowns.recently_cleared(name, now + CLEAR_GRACE - Duration::from_millis(1)), "{name}: within the grace");
            assert!(!cooldowns.recently_cleared(name, now + CLEAR_GRACE), "{name}: the grace ran out");
        }
        assert!(!cooldowns.recently_cleared("better-stack", now), "a server not named");
        // An instant read before the clear (another thread's) is within it.
        assert!(cooldowns.recently_cleared("perplexity", now.checked_sub(Duration::from_millis(5)).unwrap_or(now)));
        // Named again later: the grace starts over; an expired name goes.
        let later = now + CLEAR_GRACE + Duration::from_secs(1);
        cooldowns.clear_servers(&names(&["better-stack"]), later);
        assert!(cooldowns.recently_cleared("better-stack", later));
        assert!(!cooldowns.recently_cleared("perplexity", later));
        assert!(!cooldowns.recently_cleared.contains_key("perplexity"), "pruned");
        // Nothing named: no grace, no epoch.
        let epoch = cooldowns.clear_epoch();
        cooldowns.clear_servers(&[], later);
        assert_eq!(cooldowns.clear_epoch(), epoch);
        // Another grace (tests') takes the place of the engine's own.
        cooldowns.set_clear_grace(CLEAR_GRACE * 3);
        assert!(cooldowns.recently_cleared("better-stack", later + CLEAR_GRACE * 2));
        cooldowns.clear_servers(&names(&["dia"]), later + CLEAR_GRACE * 2);
        assert!(cooldowns.recently_cleared.contains_key("better-stack"), "not pruned within it");
    }

    /// #36848: a run notes the clear epoch as it leaves servers out; a
    /// server it left out named to `clear_servers` after (in any case) makes
    /// its list stale, one named before or another server does not.
    #[test]
    fn a_server_cleared_after_a_run_left_it_out_makes_its_list_stale() {
        let mut cooldowns = McpCooldowns::default();
        let now = Instant::now();
        cooldowns.clear_servers(&names(&["perplexity"]), now);
        let epoch = cooldowns.clear_epoch();
        let left_out = names(&["perplexity", "better-stack"]);
        assert!(!cooldowns.cleared_since(&left_out, epoch), "cleared before the run");
        cooldowns.clear_servers(&names(&["dia"]), now);
        assert!(!cooldowns.cleared_since(&left_out, epoch), "another server");
        assert!(!cooldowns.cleared_since(&[], epoch));
        cooldowns.clear_servers(&names(&["Better-Stack"]), now);
        assert!(cooldowns.cleared_since(&left_out, epoch));
        assert!(!cooldowns.cleared_since(&left_out, cooldowns.clear_epoch()), "a run started since");
    }

    fn spec(name: &str, command: &str) -> zeron_proto::McpServer {
        zeron_proto::McpServer {
            name: name.into(),
            command: command.into(),
            args: vec!["--port".into(), "1".into()],
            env: Default::default(),
            url: None,
            headers: Default::default(),
            supports_parallel_tool_calls: false,
        }
    }

    /// #29511 Part 4: each failure in a row cools a server down longer,
    /// 60s, 120s, then 300s at most; it may run again once its cooldown is
    /// over, keeps its count until a run gets past it, and starts over then.
    #[test]
    fn a_failed_server_cools_down_longer_each_time_and_heals_once_got_past() {
        let mut cooldowns = McpCooldowns::default();
        let dia = fingerprint(&spec("dia", "/opt/dia"));
        let t0 = Instant::now();
        let mut now = t0;
        for (n, span) in [60, 120, 300, 300].into_iter().enumerate() {
            assert_eq!(cooldowns.failed("dia", dia, now), Duration::from_secs(span), "failure {}", n + 1);
            assert_eq!(cooldowns.cooling("dia", dia, now), Some(now + Duration::from_secs(span)));
            assert_eq!(cooldowns.cooling("dia", dia, now + Duration::from_secs(span) - Duration::from_millis(1)), Some(now + Duration::from_secs(span)));
            assert_eq!(cooldowns.cooling("dia", dia, now + Duration::from_secs(span)), None, "re-included once over");
            assert!(cooldowns.on_probation("dia", dia));
            // A run that got past it while it still cooled (another failed
            // meanwhile) heals nothing.
            cooldowns.healed("dia", dia, now);
            assert_eq!(cooldowns.failures("dia"), n as u32 + 1);
            now += Duration::from_secs(span);
        }
        // Out of its cooldown and got past: its count starts over.
        cooldowns.healed("dia", dia, now);
        assert!(!cooldowns.on_probation("dia", dia));
        assert_eq!(cooldowns.failed("dia", dia, now), Duration::from_secs(60));
    }

    /// #29511 Part 4: a server whose spec changed is another server: never
    /// cooling for the old one's failures, and counted from its own first.
    /// Pill's own servers never cool down; a zero policy keeps none.
    #[test]
    fn a_changed_spec_or_pills_own_server_never_cools_down() {
        let mut cooldowns = McpCooldowns::default();
        let now = Instant::now();
        let old = fingerprint(&spec("dia", "/opt/dia"));
        let new = fingerprint(&spec("dia", "/opt/dia-2"));
        assert_ne!(old, new);
        assert_ne!(old, fingerprint(&zeron_proto::McpServer { url: Some("http://x".into()), ..spec("dia", "/opt/dia") }));
        let same_but_secrets = zeron_proto::McpServer { env: [("TOKEN".to_owned(), "secret".to_owned())].into_iter().collect(), ..spec("dia", "/opt/dia") };
        assert_eq!(old, fingerprint(&same_but_secrets), "secrets are no part of it");
        cooldowns.failed("dia", old, now);
        cooldowns.failed("dia", old, now);
        assert!(cooldowns.cooling("dia", old, now).is_some());
        assert_eq!(cooldowns.cooling("dia", new, now), None, "the changed spec runs at once");
        assert!(!cooldowns.on_probation("dia", new));
        assert_eq!(cooldowns.failed("dia", new, now), Duration::from_secs(60), "counted from its own first");
        assert_eq!(cooldowns.cooling("dia", old, now), None, "the old spec's is gone");
        for core in ["pill", "zeron"] {
            assert_eq!(cooldowns.failed(core, old, now), Duration::ZERO);
            assert_eq!(cooldowns.cooling(core, old, now), None);
        }
        let mut off = McpCooldowns::default();
        off.set_policy(CooldownPolicy { base: Duration::ZERO, cap: Duration::ZERO });
        assert_eq!(off.failed("dia", old, now), Duration::ZERO);
        assert_eq!(off.cooling("dia", old, now), None);
        assert!(!off.on_probation("dia", old));
    }

    /// #29511 P2-1: failures while a server still cools (a storm of threads
    /// hitting it at once) are one incident: the count stays, the cooldown
    /// stays the first span from the latest failure.
    #[test]
    fn failures_while_cooling_are_one_incident() {
        let mut cooldowns = McpCooldowns::default();
        let dia = fingerprint(&spec("dia", "/opt/dia"));
        let now = Instant::now();
        for _ in 0..3 {
            assert_eq!(cooldowns.failed("dia", dia, now), Duration::from_secs(60));
        }
        assert_eq!(cooldowns.failures("dia"), 1);
        assert_eq!(cooldowns.cooling("dia", dia, now), Some(now + Duration::from_secs(60)));
        let later = now + Duration::from_secs(30);
        cooldowns.failed("dia", dia, later);
        assert_eq!(cooldowns.failures("dia"), 1);
        assert_eq!(cooldowns.cooling("dia", dia, later), Some(later + Duration::from_secs(60)), "extended, never shortened");
        // Past it, a new failure is the next in a row.
        let after = later + Duration::from_secs(60);
        assert_eq!(cooldowns.failed("dia", dia, after), Duration::from_secs(120));
    }

    /// #29511 P2-2: hub servers all share the relay's command and args: the
    /// server the relay names tells them apart, its per-thread key never.
    #[test]
    fn a_relayed_hub_server_is_told_apart_by_the_server_it_names_alone() {
        let relay = |server: &str, key: &str| zeron_proto::McpServer {
            env: [("PILL_TOOLS_SERVER".to_owned(), server.to_owned()), ("PILL_TOOLS_KEY".to_owned(), key.to_owned())]
                .into_iter()
                .collect(),
            args: vec!["tools".into()],
            ..spec("dia", "/opt/pill-node")
        };
        let a = fingerprint(&relay("mcp:01AAA", "key-thread-1"));
        assert_eq!(a, fingerprint(&relay("mcp:01AAA", "key-thread-2")), "the same server in every thread");
        assert_ne!(a, fingerprint(&relay("mcp:01BBB", "key-thread-1")), "a replaced server is another");
        assert_ne!(a, fingerprint(&spec("dia", "/opt/pill-node")));
    }
}
