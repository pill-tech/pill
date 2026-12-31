//! The health mark: whether the system is well, worked out by the hub as
//! one small answer with three parts.
//!
//! - **Recall**: live from Memory's index on the hub (`sessions.db`): how
//!   many sessions are indexed whole, waiting or failed, how long the
//!   oldest waiting one has waited since the hub saw it (`behind_s`, 0 when
//!   caught up), and whether Memory's search answers a probe query. In
//!   error past [`RECALL_BEHIND_ERROR_S`] behind, or when it does not
//!   answer. Unknown until the hub has looked once.
//! - **Harnesses**: each added harness, working or not, and its provider's
//!   errors in the last hour with the last one's reason.
//! - **Places**: this hub, and each node that is paired: up, or away since
//!   when.
//!
//! Beside them, **checks**: each thing the hub checks (a channel, a
//! connection...) as the record keeps its health: its state, when it was
//! last checked and is checked next, and its last day in 24 hourly cells
//! ([`pill_proto::Health::hours`]). Every check writes its row, which
//! moves the record's revision, so the mark shows it at its next second.
//!
//! `well` is false only for a fault: a harness not working, or a place
//! away. A harness only available, or a node revoked, is no fault; nor is
//! a node away while it restarts into its update
//! ([`crate::fleet::Fleet::restarting`]), or a harness only it has; nor,
//! while the hub starts and for [`STARTUP_GRACE_MS`] after it lets nodes in,
//! is a node paired before it that has yet to connect again, or a harness it
//! may have.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

pub use pill_proto::client::{CheckHealth, Diagnostic, HarnessHealth, Health, PlaceHealth, ProviderError, RecallHealth as Recall, RecallState, RECALL_BEHIND_ERROR_S};
use pill_proto::{Harness, Millis, NodeId, ThreadId};

use crate::nodes::NodeReport;
use crate::phase::Phase;

/// How far back provider errors are counted.
pub const HOUR_MS: i64 = 3_600_000;

/// How long after a hub that starts lets nodes in a node paired before it
/// may take to connect again before it is said to be away: past the longest
/// wait between a node's dials (5 s and its jitter) and the connecting
/// itself.
pub const STARTUP_GRACE_MS: u64 = 15_000;

/// The time nodes paired before the hub started have to connect again.
///
/// Counted from when the hub lets nodes in, not from its start: a plugin or
/// a channel slow to start before that is not time a node had to come back
/// in. Counted by the monotonic clock: the machine's clock set forward never
/// ends it early, nor does one set back bring it back.
struct StartupGrace {
    /// When the hub started, by its clock: a node paired since has none.
    started_at: Millis,
    /// When nodes were first seen let in.
    let_in: Option<Instant>,
}

impl StartupGrace {
    fn new(started_at: Millis) -> StartupGrace {
        StartupGrace { started_at, let_in: None }
    }

    /// The time a node must have been paired before to be waited for, at
    /// `at` with the hub in `phase`; `None` once the grace is over.
    ///
    /// Nodes are let in once the hub is past `booting` (a migration is part
    /// of it). A shadow, which listens for none, passes it too, so its grace
    /// ends as any hub's does.
    fn paired_before(&mut self, phase: &Phase, at: Instant) -> Option<Millis> {
        if self.let_in.is_none() && !matches!(phase, Phase::Booting { .. } | Phase::MigratingSchema { .. }) {
            self.let_in = Some(at);
        }
        let waited = self.let_in.map_or(Duration::ZERO, |let_in| at.saturating_duration_since(let_in));
        (waited < Duration::from_millis(STARTUP_GRACE_MS)).then_some(self.started_at)
    }
}

/// What a request record says of how it ended, when its provider answered
/// it with an error.
fn provider_error(record: &Value) -> Option<ProviderError> {
    let status = record["status"].as_u64()?;
    if status < 400 || record["origin"] != "provider" {
        return None;
    }
    let ended = record["ended"].as_str().unwrap_or_default();
    let reason = match ended {
        "" | "done" => format!("the provider answered {status}"),
        ended => format!("the provider answered {status} ({})", ended.replace('_', " ")),
    };
    Some(ProviderError { at: record["at"].as_i64().unwrap_or_default(), status, reason })
}

/// Works out the health mark.
///
/// `harnesses`: the record's harness rows. `harness_of`: a thread's harness,
/// for the request records. `requests`: the request records of the last
/// hour, newest first. `nodes`: the paired nodes as the hub has them now.
/// `restarting`: those away only while they restart into their update.
/// `paired_before`: while the hub waits for the nodes it had to connect
/// again ([`STARTUP_GRACE_MS`]), when a node must have been paired before to
/// be one of them; `None` once it does not.
#[allow(clippy::too_many_arguments)]
pub fn work_out(
    hub: &str,
    harnesses: &[Harness],
    harness_of: impl Fn(&ThreadId) -> Option<String>,
    requests: &[Value],
    nodes: &[NodeReport],
    restarting: &HashSet<NodeId>,
    paired_before: Option<Millis>,
    now: Millis,
) -> Health {
    let updating = |node: &NodeReport| !node.now.connected && restarting.contains(&node.id);
    let reconnecting = |node: &NodeReport| !updating(node) && paired_before.is_some_and(|at| yet_to_reconnect(node, at));
    let mut places = vec![PlaceHealth { kind: "hub".into(), name: hub.to_owned(), up: true, ..PlaceHealth::default() }];
    let mut place_away = false;
    for node in nodes.iter().filter(|node| !node.revoked) {
        let (updating, reconnecting) = (updating(node), reconnecting(node));
        let away = !node.now.connected && !updating && !reconnecting;
        place_away |= away;
        let away_since = if node.now.connected { None } else { node.now.away_since.or(node.now.last_seen) };
        let beat_at = node.now.connected.then(|| node.now.heartbeat.as_ref().map(|beat| beat.at).or(node.now.since)).flatten();
        let diagnostic = away.then(|| {
            Diagnostic::new(
                "place",
                &node.name,
                format!("{} is away", node.name),
                format!("The node {} is not connected to the hub, so no work runs on it.", node.name),
                vec![
                    ("Node", format!("{} ({})", node.name, node.id)),
                    ("Away since", away_since.map(when).unwrap_or_else(|| "it has not connected since the hub started".into())),
                    ("Version", if node.now.version.is_empty() { "unknown".into() } else { node.now.version.clone() }),
                ],
                vec!["whether the machine is on and awake".into(), "the pill-node service and its log on that machine".into(), "the network path from it to the hub (Tailscale, the hub's address)".into()],
            )
        });
        places.push(PlaceHealth {
            kind: "node".into(),
            id: Some(node.id.to_string()),
            name: node.name.clone(),
            up: node.now.connected,
            away_since,
            beat_at,
            updating,
            reconnecting,
            diagnostic,
        });
    }
    let mut added: Vec<&Harness> = harnesses.iter().filter(|harness| !crate::settings::is_available(harness)).collect();
    added.sort_by(|a, b| a.name.cmp(&b.name));
    let mut parts = Vec::new();
    for harness in added {
        let mine: Vec<&Value> = requests
            .iter()
            .filter(|record| now - record["at"].as_i64().unwrap_or_default() <= HOUR_MS)
            .filter(|record| {
                record["thread"].as_str().and_then(|id| ThreadId::parse(id).ok()).and_then(|thread| harness_of(&thread)).as_deref()
                    == Some(harness.name.as_str())
            })
            .collect();
        let errors: Vec<ProviderError> = mine.iter().filter_map(|record| provider_error(record)).collect();
        // Its newest request says whether its provider answers now.
        let failing = mine.first().is_some_and(|newest| provider_error(newest).is_some());
        let has = |node: &NodeReport| node.now.carries.harnesses.iter().any(|state| state.name == harness.name && state.installed);
        let installed = nodes.iter().any(|node| node.now.connected && has(node));
        // On a node about to be back: one that has it, or one not heard from
        // since the hub started, which has yet to say what it has.
        let coming_back = nodes.iter().any(|node| !node.revoked && (updating(node) || reconnecting(node)) && (has(node) || !heard_from(node)));
        let why = if failing {
            errors.first().map(|error| error.reason.clone())
        } else if !installed && !coming_back {
            Some("no node that is up has it installed".into())
        } else {
            None
        };
        let diagnostic = why.as_ref().map(|why| {
            let mut facts = vec![("Harness", harness.name.clone()), ("Why", why.clone()), ("Provider errors in the last hour", errors.len().to_string())];
            if let Some(last) = errors.first() {
                facts.push(("Last error", format!("{} at {}", last.reason, when(last.at))));
            }
            facts.push(("Installed on a node that is up", if installed { "yes".into() } else { "no".into() }));
            Diagnostic::new(
                "harness",
                &harness.name,
                format!("{} is not working", harness.name),
                format!("Threads that run in {} cannot run now: {why}.", harness.name),
                facts,
                vec!["the account and provider the harness's threads use (Settings, Accounts)".into(), "the gateway's request log for the failing requests".into(), "whether the harness is installed on the nodes (Settings, Harnesses)".into()],
            )
        });
        parts.push(HarnessHealth {
            name: harness.name.clone(),
            working: why.is_none(),
            why,
            errors_last_hour: errors.len() as u64,
            last_error: errors.first().cloned(),
            diagnostic,
        });
    }
    let well = !place_away && parts.iter().all(|part| part.working);
    Health { well, at: now, recall: Recall::default(), harnesses: parts, places, checks: Vec::new() }
}

/// Whether `node` has connected since the hub started: until it does, what
/// it carries is not known.
fn heard_from(node: &NodeReport) -> bool {
    node.now.connected || node.now.since.is_some() || node.now.away_since.is_some()
}

/// Whether `node` was paired before the hub started at `started_at` and has
/// not connected since: while the hub waits for such nodes, it may still be
/// about to. One that connected and dropped is away at once, as is one
/// paired since.
///
/// Paired when its id was made: the record keeps no other time of it, and
/// `NodeReport::paired_at` is 0 for every node read from the record.
fn yet_to_reconnect(node: &NodeReport, started_at: Millis) -> bool {
    !heard_from(node) && node.id.made_at() < started_at
}

/// A time as a Fix's brief says it: UTC, to the second.
fn when(at: Millis) -> String {
    chrono::DateTime::from_timestamp_millis(at).map(|t| t.format("%Y-%m-%d %H:%M:%S UTC").to_string()).unwrap_or_else(|| at.to_string())
}

/// `9 min` or `45 s`.
fn span(seconds: u64) -> String {
    match seconds {
        s if s >= 3600 => format!("{} h {} min", s / 3600, (s % 3600) / 60),
        s if s >= 60 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

/// What the hub read of Memory's index at one look.
#[derive(Clone, Debug, PartialEq)]
pub struct RecallLook {
    pub indexed: u64,
    pub pending: u64,
    pub failed: u64,
    /// Since when the oldest session still waiting has waited, as the hub
    /// first saw it waiting.
    pub oldest_waiting: Option<Millis>,
    /// Memory's search answered the probe, or why not.
    pub answered: Result<(), String>,
    pub last_answered: Option<Millis>,
}

impl Default for RecallLook {
    fn default() -> Self {
        RecallLook { indexed: 0, pending: 0, failed: 0, oldest_waiting: None, answered: Ok(()), last_answered: None }
    }
}

/// Recall's part of the mark from one look at `now`: `ok`, `behind`, or
/// `error` when it does not answer or has waited past the threshold.
pub fn recall_health(look: &RecallLook, now: Millis) -> Recall {
    let behind = match (look.pending, look.oldest_waiting) {
        (0, _) | (_, None) => 0,
        (_, Some(since)) => ((now - since).max(0) / 1000) as u64,
    };
    let state = match (&look.answered, behind) {
        (Err(_), _) => RecallState::Error,
        (Ok(()), b) if look.pending > 0 && b > RECALL_BEHIND_ERROR_S => RecallState::Error,
        (Ok(()), _) if look.pending > 0 => RecallState::Behind,
        (Ok(()), _) => RecallState::Ok,
    };
    let error = look.answered.clone().err();
    let diagnostic = (state == RecallState::Error).then(|| {
        let (title, summary) = match &error {
            Some(why) => ("Memory is not answering".to_owned(), format!("Memory's search did not answer the hub's probe: {why}. Agents' `recall_search` and Settings, Memory get nothing back.")),
            None => (
                format!("Memory is {} behind", span(behind)),
                format!("{} sessions are waiting to be indexed, the oldest for {}: Memory does not find what they hold yet.", look.pending, span(behind)),
            ),
        };
        Diagnostic::new(
            "recall",
            "Memory",
            title,
            summary,
            vec![
                ("Behind", span(behind)),
                ("Indexed sessions", look.indexed.to_string()),
                ("Waiting sessions", look.pending.to_string()),
                ("Sessions that failed to read", look.failed.to_string()),
                ("Answering", if error.is_none() { "yes".into() } else { "no".into() }),
                ("Last answered", look.last_answered.map(when).unwrap_or_else(|| "never since the hub started".into())),
                ("Threshold", format!("{RECALL_BEHIND_ERROR_S} s")),
            ],
            vec!["the hub's sessions.db (Memory's index) and the hub's log".into(), "the nodes that send sessions: are they connected and sending entries?".into(), "Settings, Memory: the imports and their state".into()],
        )
    });
    Recall {
        known: true,
        behind_s: Some(behind),
        answering: Some(error.is_none()),
        last_answered: look.last_answered,
        state: Some(state),
        indexed: Some(look.indexed),
        pending: Some(look.pending),
        failed: Some(look.failed),
        threads: None,
        error,
        diagnostic,
    }
}

/// Reads Memory's index (`sessions.db`) beside the store that writes it,
/// on a read-only connection of its own: never the writer's lock.
pub struct RecallProbe {
    path: std::path::PathBuf,
    conn: Option<rusqlite::Connection>,
    /// Each of the oldest waiting sessions (by its row, at most
    /// [`RECALL_TRACKED`]) and when the hub first saw it so.
    waiting: HashMap<i64, Millis>,
    /// All the sessions waiting at the last look that answered.
    last_pending: u64,
    last_answered: Option<Millis>,
}

/// How many of the oldest waiting sessions the hub keeps a first-seen time
/// for: the oldest is what `behind_s` is read from. The count of all of
/// them is read whole.
const RECALL_TRACKED: usize = 10_000;

impl RecallProbe {
    pub fn new(path: std::path::PathBuf) -> RecallProbe {
        RecallProbe { path, conn: None, waiting: HashMap::new(), last_pending: 0, last_answered: None }
    }

    /// One look at `now`. None while Memory's index is not there yet:
    /// unknown, which is no fault.
    pub fn look(&mut self, now: Millis) -> Option<RecallLook> {
        if self.conn.is_none() && !self.path.exists() {
            return None;
        }
        Some(match self.read() {
            Ok((indexed, failed, count, oldest)) => {
                let oldest: std::collections::HashSet<i64> = oldest.into_iter().collect();
                self.waiting.retain(|n, _| oldest.contains(n));
                for n in &oldest {
                    self.waiting.entry(*n).or_insert(now);
                }
                self.last_answered = Some(now);
                self.last_pending = count;
                RecallLook {
                    indexed,
                    pending: count,
                    failed,
                    oldest_waiting: self.waiting.values().min().copied(),
                    answered: Ok(()),
                    last_answered: self.last_answered,
                }
            }
            Err(why) => {
                self.conn = None;
                RecallLook { answered: Err(why), last_answered: self.last_answered, oldest_waiting: self.waiting.values().min().copied(), pending: self.last_pending, ..RecallLook::default() }
            }
        })
    }

    /// The counts (indexed, failed, waiting), the oldest waiting sessions,
    /// and Memory's search tried.
    fn read(&mut self) -> Result<(u64, u64, u64, Vec<i64>), String> {
        if self.conn.is_none() {
            let conn = rusqlite::Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
                .map_err(|err| format!("Memory's index cannot be opened: {err}"))?;
            conn.busy_timeout(Duration::from_secs(2)).map_err(|err| err.to_string())?;
            self.conn = Some(conn);
        }
        let conn = self.conn.as_ref().expect("opened");
        let sql = |err: rusqlite::Error| format!("Memory's index cannot be read: {err}");
        const WAITING: &str = "removed = 0 AND body_error IS NULL AND (body IS NULL OR (body <> version AND body <> -1))";
        // Every session counted in one pass: indexed whole, failed, and
        // waiting however many.
        let (indexed, failed, count): (u64, u64, u64) = conn
            .query_row(
                "SELECT coalesce(sum(body = version AND body_error IS NULL), 0), coalesce(sum(body_error IS NOT NULL), 0), \
                 coalesce(sum(body_error IS NULL AND (body IS NULL OR (body <> version AND body <> -1))), 0) FROM session WHERE removed = 0",
                [],
                |r| Ok((r.get::<_, i64>(0)?.max(0) as u64, r.get::<_, i64>(1)?.max(0) as u64, r.get::<_, i64>(2)?.max(0) as u64)),
            )
            .map_err(sql)?;
        // The oldest of them, in the order they came: the first is what
        // Memory is behind by. None waiting, none read.
        let oldest: Vec<i64> = if count == 0 {
            Vec::new()
        } else {
            conn.prepare_cached(&format!("SELECT n FROM session WHERE {WAITING} ORDER BY n LIMIT {RECALL_TRACKED}"))
                .map_err(sql)?
                .query_map([], |r| r.get(0))
                .map_err(sql)?
                .collect::<Result<_, _>>()
                .map_err(sql)?
        };
        // The search agents run, tried: an FTS query must answer, of the
        // index searches read now.
        let probe = |words: &str| conn.query_row(&format!("SELECT count(*) FROM (SELECT rowid FROM {words} WHERE {words} MATCH '\"pill\"*' LIMIT 1)"), [], |r| r.get::<_, i64>(0));
        let words = memory_words_table(conn);
        match probe(words) {
            // The index from before dropped between choosing it and
            // reading it (the move's last step): the new one, once more.
            Err(err) if err.to_string().contains("no such table") && memory_words_table(conn) != words => probe(memory_words_table(conn)),
            other => other,
        }
        .map_err(|err| format!("Memory's search does not answer: {err}"))?;
        Ok((indexed, failed, count, oldest))
    }
}

/// The index Memory's searches of past sessions read: the new one
/// (`session_words_v2`) once every session is in it (or where the one from
/// before is not there), else the one from before (`session_words`), as
/// before, during and after the move between them (`past::Past`).
fn memory_words_table(conn: &rusqlite::Connection) -> &'static str {
    let has = |name: &str| conn.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1").and_then(|mut q| q.exists([name])).unwrap_or(false);
    if !has("session_words_v2") {
        return "session_words";
    }
    // `'1'`: moved, the index from before still to be dropped; `'2'`: gone.
    let ready = conn.query_row("SELECT v IN ('1', '2') FROM past_meta WHERE k = 'v2_ready'", [], |r| r.get::<_, bool>(0)).unwrap_or(false);
    if ready || !has("session_words") {
        "session_words_v2"
    } else {
        "session_words"
    }
}

/// What the hub checks, as the record keeps it, at `now`: each with its
/// last day in hours ([`pill_proto::Health::hours`]), in the order of what
/// it is the health of.
pub fn checks(rows: &[pill_proto::Health], now: Millis) -> Vec<CheckHealth> {
    let mut checks: Vec<CheckHealth> = rows
        .iter()
        .map(|row| {
            let mut check = CheckHealth::of_row(row, now);
            if row.state != pill_proto::HealthState::Good {
                let what = row.of.key();
                check.diagnostic = Some(Diagnostic::new(
                    "check",
                    &what,
                    format!("{what} is {}", row.state.as_str().replace('_', " ")),
                    format!("The hub's check of {what} says it is {}: {}.", row.state.as_str().replace('_', " "), if row.reason.is_empty() { "no reason given" } else { &row.reason }),
                    vec![
                        ("Item", what.clone()),
                        ("State", row.state.as_str().to_owned()),
                        ("Reason", row.reason.clone()),
                        ("Since", when(row.since)),
                        ("Last checked", when(row.checked_at)),
                        ("Next check", row.next_check_at.map(when).unwrap_or_else(|| "none planned".into())),
                    ],
                    vec![format!("the settings of {what} and the secret it signs in with"), "the hub's log around the last check".into()],
                ));
            }
            check
        })
        .collect();
    checks.sort_by_key(|check| check.of.key());
    checks
}

/// How often the keeper looks: the feed sends at most one row a second.
const EVERY: Duration = Duration::from_secs(1);
/// How long what it read of the record and the requests is kept when
/// neither has changed: errors leave the hour as time passes.
const REREAD_MS: i64 = 30_000;
/// How soon after their last read a change to the request records is read
/// again: a busy hub writes them many times a second, each read is the
/// hour's records, and the mark need not follow each one.
const CHANGED_EVERY_MS: i64 = 2_000;

/// What the mark is worked out from of the record.
struct Inputs {
    harnesses: Vec<Harness>,
    /// The record's health rows.
    health: Vec<pill_proto::Health>,
    /// The harness of each thread the request records name.
    harness_of: HashMap<ThreadId, String>,
}

/// How often Memory's index is looked at: a look counts every session
/// Memory holds, and how far behind it is moves by seconds at the least.
const RECALL_EVERY_MS: i64 = 30_000;

/// Whether what was read at `read_at` (`None`: never) is read again at
/// `now`: when it has changed since, at most every [`CHANGED_EVERY_MS`],
/// every [`REREAD_MS`] whatever, and at once when the clock went back.
fn due(read_at: Option<Millis>, changed: bool, now: Millis) -> bool {
    match read_at {
        None => true,
        Some(at) => now < at || now - at >= REREAD_MS || (changed && now - at >= CHANGED_EVERY_MS),
    }
}

/// Whether Memory's index, last looked at `at` ([`Millis::MIN`]: never),
/// is looked at again at `now`: every [`RECALL_EVERY_MS`], and at once
/// when the clock went back.
fn recall_due(at: Millis, now: Millis) -> bool {
    now < at || now.saturating_sub(at) >= RECALL_EVERY_MS
}

/// Keeps the feed's health row: works the mark out each second from the
/// nodes as they are now, from the request records of the last hour when
/// they have changed (at most every two seconds), and from the record when
/// it has changed or the requests were read again (at the next second);
/// both every half minute whatever, and at once when the clock went back.
/// A row equal to the last keeps the last one's `at`, so the feed is sent
/// it only when it changes.
///
/// A node counts as paired before the hub started when it was paired before
/// this is called. Clients are served a little earlier, so one a client
/// pairs in between counts too: it is said to be reconnecting, not away,
/// until it connects or [`STARTUP_GRACE_MS`] is over.
pub fn keep(
    clock: Arc<dyn crate::clock::Clock>,
    record: crate::record::Record,
    gateway: Option<Arc<crate::gateway::Kept>>,
    nodes: crate::nodes::Nodes,
    fleet: Arc<crate::fleet::Fleet>,
    feed: pill_sync::Feed,
    sessions: Option<std::path::PathBuf>,
) -> tokio::task::JoinHandle<()> {
    let hub = crate::config::host_name().unwrap_or_else(|| "this hub".into());
    // Read here, not in the task: a node paired before the task first runs
    // is still paired after the start.
    let mut grace = StartupGrace::new(clock.now());
    tokio::spawn(async move {
        let probe = sessions.map(|path| Arc::new(std::sync::Mutex::new(RecallProbe::new(path))));
        let (mut recall, mut recall_at): (Recall, Millis) = (Recall::default(), Millis::MIN);
        let mut inputs: Option<Inputs> = None;
        let mut requests: Option<Vec<Value>> = None;
        let mut failed: Option<String> = None;
        let (mut seen_rev, mut record_read_at): (u64, Option<Millis>) = (u64::MAX, None);
        let (mut seen_written, mut requests_read_at): (u64, Option<Millis>) = (u64::MAX, None);
        let mut last: Option<Health> = None;
        let mut interval = tokio::time::interval(EVERY);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut fail = |err: String| {
            if failed.as_deref() != Some(err.as_str()) {
                eprintln!("pill-hub: the health mark could not be read: {err}");
                failed = Some(err);
            }
        };
        loop {
            interval.tick().await;
            let now = clock.now();
            // Asked at every look, so when nodes were let in is seen even
            // while the record cannot be read.
            let paired_before = grace.paired_before(&crate::phase::now(), Instant::now());
            let written = gateway.as_ref().map_or(0, |gateway| gateway.feed().requests().written());
            let mut fresh_requests = false;
            if requests.is_none() || due(requests_read_at, written != seen_written, now) {
                match read_requests(gateway.as_ref(), now).await {
                    Ok(read) => {
                        (requests, seen_written, requests_read_at, fresh_requests) = (Some(read), written, Some(now), true);
                    }
                    Err(err) => fail(err),
                }
            }
            let rev = record.revision().0;
            // What it reads of the record is a few small rows and the
            // named threads by key: read again at the next second a change
            // comes, as a check's row is written.
            if let Some(read) = requests.as_ref().filter(|_| inputs.is_none() || fresh_requests || rev != seen_rev || due(record_read_at, false, now)) {
                match read_record(&record, read).await {
                    Ok(read) => {
                        (inputs, seen_rev, record_read_at) = (Some(read), rev, Some(now));
                    }
                    Err(err) => fail(err),
                }
            }
            // Every half minute, and again at once when the clock went back.
            if let Some(p) = probe.as_ref().filter(|_| recall_due(recall_at, now)) {
                let p = p.clone();
                match tokio::task::spawn_blocking(move || p.lock().unwrap_or_else(std::sync::PoisonError::into_inner).look(now)).await {
                    Ok(Some(look)) => recall = recall_health(&look, now),
                    Ok(None) => recall = Recall::default(),
                    // The look itself failed (it panicked): Memory's health
                    // is not known to be well, so it is an error, never the
                    // last `ok` left standing. It is looked at again next time.
                    Err(err) => {
                        eprintln!("pill-hub: the look at Memory's index failed: {err}");
                        let look = RecallLook { answered: Err(format!("the hub's look at Memory's index failed: {err}")), last_answered: recall.last_answered, ..RecallLook::default() };
                        recall = recall_health(&look, now);
                    }
                }
                recall_at = now;
            }
            let (Some(inputs), Some(requests)) = (&inputs, &requests) else { continue };
            let paired = nodes.list();
            let restarting = fleet.restarting(&paired, now);
            let mut row = work_out(&hub, &inputs.harnesses, |thread| inputs.harness_of.get(thread).cloned(), requests, &paired, &restarting, paired_before, now);
            row.checks = checks(&inputs.health, now);
            // Memory in error is a fault of the system's.
            row.well &= recall.state != Some(RecallState::Error);
            row.recall = recall.clone();
            if let Some(last) = &last {
                if (Health { at: last.at, ..row.clone() }) == *last {
                    row.at = last.at;
                }
            }
            feed.health(row.clone());
            last = Some(row);
        }
    })
}

/// The request records of the last hour the mark reads, newest first.
async fn read_requests(gateway: Option<&Arc<crate::gateway::Kept>>, now: Millis) -> Result<Vec<Value>, String> {
    match gateway {
        Some(gateway) => {
            let feed = gateway.feed().clone();
            tokio::task::spawn_blocking(move || feed.requests().for_health(now - HOUR_MS)).await.map_err(|err| err.to_string())?
        }
        None => Ok(Vec::new()),
    }
}

/// The threads the request records name, each once.
fn threads_named(requests: &[Value]) -> Vec<ThreadId> {
    let mut named: Vec<ThreadId> = requests.iter().filter_map(|record| record["thread"].as_str()).filter(|id| !id.is_empty()).filter_map(|id| ThreadId::parse(id).ok()).collect();
    named.sort();
    named.dedup();
    named
}

/// What the mark reads of the record: the harnesses, the health rows, and
/// the harness of only the threads the request records name, by their key.
async fn read_record(record: &crate::record::Record, requests: &[Value]) -> Result<Inputs, String> {
    let named = threads_named(requests);
    let (harnesses, health, harness_of) = record
        .read(move |store| Ok((store.all::<Harness>()?, store.all::<pill_proto::Health>()?, store.thread_harnesses(&named)?)))
        .await
        .map_err(|err| err.to_string())?;
    Ok(Inputs { harnesses, health, harness_of })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_check_is_shown_with_when_it_is_next_and_its_last_day_in_hours() {
        use pill_proto::{HealthChange, HealthState, Needs, Revision, HEALTH_HOUR};
        let now: Millis = 100 * HEALTH_HOUR;
        let row = |channel: &str, state: HealthState, changes: Vec<HealthChange>| pill_proto::Health {
            of: Needs::Channel { channel: channel.into() },
            state,
            reason: format!("{channel} as it is"),
            since: changes.last().map_or(now, |change| change.at),
            good_in_a_row: 0,
            checked_at: now - 1_000,
            next_check_at: Some(now + 299_000),
            changes,
            tier: None,
            error_kind: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        // Good all day; down for its last three hours.
        let steady = row("Steady", HealthState::Good, vec![HealthChange { at: now - 30 * HEALTH_HOUR, state: HealthState::Good }]);
        let fell = row(
            "Fell",
            HealthState::Down,
            vec![HealthChange { at: now - 10 * HEALTH_HOUR, state: HealthState::Good }, HealthChange { at: now - 3 * HEALTH_HOUR + 1, state: HealthState::Down }],
        );
        let shown = checks(&[steady.clone(), fell.clone()], now);
        assert_eq!(shown.iter().map(|check| check.of.key()).collect::<Vec<_>>(), [fell.of.key(), steady.of.key()], "in the order of what they are of");
        let (fell_shown, steady_shown) = (&shown[0], &shown[1]);
        assert_eq!((fell_shown.state, fell_shown.checked_at, fell_shown.next_check_at), (HealthState::Down, now - 1_000, Some(now + 299_000)));
        assert_eq!(fell_shown.reason, "Fell as it is");
        assert_eq!(fell_shown.since, now - 3 * HEALTH_HOUR + 1);
        // The cells are the row's own hours.
        assert_eq!(steady_shown.hours, steady.hours(now));
        assert_eq!(fell_shown.hours, fell.hours(now));
        assert_eq!(steady_shown.hours, vec![Some(HealthState::Good); 24]);
        // Unknown before it was first checked, good, then down for the last three.
        assert_eq!(fell_shown.hours[..14], vec![None; 14]);
        assert!(fell_shown.hours[14..21].iter().all(|cell| *cell == Some(HealthState::Good)), "{:?}", fell_shown.hours);
        assert_eq!(fell_shown.hours[21..], vec![Some(HealthState::Down); 3]);
        assert!(checks(&[], now).is_empty());
    }
    #[test]
    fn memory_is_behind_while_sessions_wait_and_in_error_past_the_threshold() {
        let now: Millis = 1_000_000;
        let caught = recall_health(&RecallLook { indexed: 40, answered: Ok(()), last_answered: Some(now), ..RecallLook::default() }, now);
        assert_eq!((caught.known, caught.behind_s, caught.state, caught.answering), (true, Some(0), Some(RecallState::Ok), Some(true)));
        assert!(caught.diagnostic.is_none());
        let waiting = RecallLook { indexed: 40, pending: 3, oldest_waiting: Some(now - 30_000), answered: Ok(()), last_answered: Some(now), ..RecallLook::default() };
        let behind = recall_health(&waiting, now);
        assert_eq!((behind.behind_s, behind.state, behind.pending), (Some(30), Some(RecallState::Behind), Some(3)));
        assert!(behind.diagnostic.is_none(), "behind under the threshold is no fault");
        let late = recall_health(&RecallLook { oldest_waiting: Some(now - 9 * 60_000), ..waiting.clone() }, now);
        assert_eq!((late.behind_s, late.state), (Some(540), Some(RecallState::Error)));
        let d = late.diagnostic.expect("a Fix brief");
        assert_eq!((d.area.as_str(), d.title.as_str()), ("recall", "Memory is 9 min behind"));
        assert!(d.prompt.contains("Waiting sessions: 3") && d.prompt.contains("Threshold: 120 s"), "{}", d.prompt);
        let down = recall_health(&RecallLook { answered: Err("no such table: session_words".into()), ..RecallLook::default() }, now);
        assert_eq!((down.state, down.answering), (Some(RecallState::Error), Some(false)));
        assert!(down.diagnostic.unwrap().summary.contains("no such table"));
    }

    /// The probe tries the index Memory's searches read: the one from
    /// before while sessions move, the new one once they have.
    #[test]
    fn the_probe_answers_before_during_and_after_the_move_to_the_new_index() {
        let dir = std::env::temp_dir().join(format!("pill-health-recall-move-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sessions.db");
        let node: pill_proto::NodeId = pill_proto::IdGen::new().id(1);
        let sessions: Vec<crate::past::LegacySession> =
            (0..5).map(|n| crate::past::LegacySession::new(&format!("s{n}"), "pill notes", vec![pill_proto::wire::PastEntry { text: Some("pill".into()), ..Default::default() }])).collect();
        crate::past::legacy_store(&path, &node, &sessions);
        // Before: only the index from before.
        assert_eq!(memory_words_table(&rusqlite::Connection::open(&path).unwrap()), "session_words");
        assert_eq!(RecallProbe::new(path.clone()).look(1).expect("there").answered, Ok(()));
        // During: both there, the move not done.
        let past = crate::past::Past::open_without_background_migration(&path).unwrap();
        assert!(!past.migrate_v2_batch(2).unwrap().ready);
        assert_eq!(memory_words_table(&rusqlite::Connection::open(&path).unwrap()), "session_words");
        let mut probe = RecallProbe::new(path.clone());
        assert_eq!(probe.look(2).expect("there").answered, Ok(()));
        // After: the new one alone (and already while the one from before
        // waits to be dropped).
        while !past.migrate_v2_batch(2).unwrap().ready {}
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE session_words (x); UPDATE past_meta SET v = '1' WHERE k = 'v2_ready';").unwrap();
            assert_eq!(memory_words_table(&conn), "session_words_v2", "moved, the drop still to come");
            conn.execute_batch("DROP TABLE session_words; UPDATE past_meta SET v = '2' WHERE k = 'v2_ready';").unwrap();
        }
        assert_eq!(memory_words_table(&rusqlite::Connection::open(&path).unwrap()), "session_words_v2");
        let after = probe.look(3).expect("there");
        assert_eq!((after.answered, after.indexed), (Ok(()), 5));
        drop(past);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_probe_reads_memorys_index_and_times_what_waits_from_when_it_was_seen() {
        let dir = std::env::temp_dir().join(format!("pill-health-recall-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sessions.db");
        let past = crate::past::Past::open(&path).unwrap();
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO session (node, source, id, version, removed, row, changed, body) VALUES ('n', 's', 'whole', 2, 0, '{}', 1, 2);
             INSERT INTO session (node, source, id, version, removed, row, changed, body) VALUES ('n', 's', 'waiting', 3, 0, '{}', 1, NULL);
             INSERT INTO session (node, source, id, version, removed, row, changed, body, body_error) VALUES ('n', 's', 'bad', 1, 0, '{}', 1, 1, 'unreadable');",
        )
        .unwrap();
        let mut probe = RecallProbe::new(path.clone());
        let first = probe.look(10_000).expect("there");
        assert_eq!((first.indexed, first.pending, first.failed, first.oldest_waiting, first.answered.clone()), (1, 1, 1, Some(10_000), Ok(())));
        let later = probe.look(200_000).expect("there");
        assert_eq!(later.oldest_waiting, Some(10_000), "timed from when it was first seen");
        assert_eq!(recall_health(&later, 200_000).state, Some(RecallState::Error));
        conn.execute("UPDATE session SET body = version WHERE id = 'waiting'", []).unwrap();
        let caught = probe.look(205_000).expect("there");
        assert_eq!((caught.pending, caught.oldest_waiting), (0, None));
        assert_eq!(recall_health(&caught, 205_000).behind_s, Some(0));
        // More waiting than the hub keeps times for: every one is counted.
        let tx = rusqlite::Connection::open(&path).unwrap();
        tx.execute_batch("BEGIN").unwrap();
        for i in 0..(RECALL_TRACKED + 25) {
            tx.execute("INSERT INTO session (node, source, id, version, removed, row, changed, body) VALUES ('n', 'bulk', ?1, 1, 0, '{}', 1, NULL)", [format!("w{i}")]).unwrap();
        }
        tx.execute_batch("COMMIT").unwrap();
        let many = probe.look(210_000).expect("there");
        assert_eq!(many.pending, (RECALL_TRACKED + 25) as u64, "not capped");
        assert_eq!(many.oldest_waiting, Some(210_000));
        // Not answering keeps the last count it read.
        drop(past);
        let mut gone = RecallProbe::new(dir.join("missing.db"));
        // Not there yet: unknown, no fault.
        assert_eq!(gone.look(1), None);
        // There but not Memory's index: an error.
        std::fs::write(dir.join("other.db"), b"").unwrap();
        let mut other = RecallProbe::new(dir.join("other.db"));
        assert!(other.look(1).expect("there").answered.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_check_says_when_it_found_the_fault_and_not_once_one_was_good() {
        use pill_proto::{HealthState, Needs, Revision};
        let shown = |state: HealthState, good_in_a_row: u8, checked_at: Millis| {
            let row = pill_proto::Health {
                of: Needs::Channel { channel: "iMessage".into() },
                state,
                reason: "the key was refused".into(),
                since: 5,
                good_in_a_row,
                checked_at,
                next_check_at: None,
                changes: vec![],
                tier: None,
                error_kind: None,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            };
            checks(&[row], 100).remove(0)
        };
        assert_eq!(shown(HealthState::SignedOut, 0, 6).fault_at, Some(6));
        // Good once: the state is kept, and it was not found again.
        let once = shown(HealthState::SignedOut, 1, 7);
        assert_eq!((once.state, once.fault_at), (HealthState::SignedOut, None));
        assert!(serde_json::to_value(&once).unwrap().get("fault_at").is_none(), "left out, not null");
        // Found again, with nothing else changed.
        assert_eq!(shown(HealthState::SignedOut, 0, 8).fault_at, Some(8));
        assert_eq!(shown(HealthState::Degraded, 0, 9).fault_at, Some(9));
        assert_eq!(shown(HealthState::Good, 0, 10).fault_at, None);
    }

    #[test]
    fn a_check_in_error_carries_its_fix_brief() {
        use pill_proto::{HealthState, Needs, Revision};
        let row = pill_proto::Health {
            of: Needs::Channel { channel: "iMessage".into() },
            state: HealthState::Down,
            reason: "the webhook answered 401".into(),
            since: 5,
            good_in_a_row: 0,
            checked_at: 6,
            next_check_at: None,
            changes: vec![],
            tier: None,
            error_kind: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        let shown = checks(&[row.clone(), pill_proto::Health { state: HealthState::Good, of: Needs::Channel { channel: "Fine".into() }, ..row }], 10);
        let down = shown.iter().find(|c| c.state == HealthState::Down).unwrap();
        let d = down.diagnostic.as_ref().unwrap();
        assert!(d.title.contains("is down") && d.prompt.contains("the webhook answered 401"), "{d:?}");
        assert!(shown.iter().find(|c| c.state == HealthState::Good).unwrap().diagnostic.is_none());
    }

    use crate::nodes::NodeNow;
    use pill_proto::wire::{Carries, HarnessState};
    use pill_proto::{HarnessStatus, IdGen};
    use serde_json::json;

    fn harness(name: &str, state: HarnessStatus) -> Harness {
        serde_json::from_value(json!({ "name": name, "version": "1", "state": state, "rev": 1, "created_rev": 1 })).unwrap()
    }

    #[test]
    fn the_mark_is_quiet_when_all_is_well_and_says_each_fault() {
        let mut ids = IdGen::new();
        let (up, away): (NodeId, NodeId) = (ids.id(1), ids.id(1));
        let (one, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let carries = Carries { harnesses: vec![HarnessState { name: "a-harness".into(), installed: true, version: None }], ..Carries::default() };
        let node = |id: &NodeId, name: &str, connected: bool| NodeReport {
            id: id.clone(),
            name: name.into(),
            revoked: false,
            paired_at: 0,
            now: NodeNow { connected, away_since: (!connected).then_some(500), carries: carries.clone(), ..NodeNow::default() },
        };
        let harnesses = [harness("a-harness", HarnessStatus::Added), harness("b-harness", HarnessStatus::Added), harness("shipped", HarnessStatus::Available)];
        let harness_of = |thread: &ThreadId| Some(if *thread == one { "a-harness" } else { "b-harness" }.to_owned());
        let now = 10 * HOUR_MS;

        // All up, a-harness answering: only b-harness, installed nowhere, is a fault.
        let fine = vec![json!({ "at": now - 10, "thread": one, "status": 200, "origin": "provider", "ended": "done" })];
        let health = work_out("the hub", &harnesses, harness_of, &fine, &[node(&up, "desk", true)], &HashSet::new(), None, now);
        assert_eq!(health.harnesses.iter().map(|part| (part.name.as_str(), part.working)).collect::<Vec<_>>(), [("a-harness", true), ("b-harness", false)]);
        assert!(!health.well);
        assert!(!health.recall.known && health.recall.answering.is_none());
        let b = health.harnesses.iter().find(|h| h.name == "b-harness").unwrap();
        assert!(b.diagnostic.as_ref().is_some_and(|d| d.prompt.contains("no node that is up has it installed")), "{b:?}");
        assert!(health.harnesses[0].diagnostic.is_none(), "a working harness has no Fix");

        // Errors in the last hour are counted, older ones not; the newest
        // request failing makes it not working, with the reason.
        let records = vec![
            json!({ "at": now - 5, "thread": one, "status": 429, "origin": "provider", "ended": "done" }),
            json!({ "at": now - 50, "thread": one, "status": 200, "origin": "provider", "ended": "done" }),
            json!({ "at": now - 60, "thread": one, "status": 500, "origin": "provider", "ended": "cut" }),
            json!({ "at": now - 2 * HOUR_MS, "thread": one, "status": 500, "origin": "provider", "ended": "done" }),
            json!({ "at": now - 70, "thread": other, "status": 502, "origin": "gateway", "ended": "unreachable" }),
        ];
        let health = work_out("the hub", &harnesses, harness_of, &records, &[node(&up, "desk", true), node(&away, "laptop", false)], &HashSet::new(), None, now);
        let a = &health.harnesses[0];
        assert_eq!((a.working, a.errors_last_hour), (false, 2), "{a:?}");
        assert_eq!(a.last_error.as_ref().map(|error| (error.status, error.reason.as_str())), Some((429, "the provider answered 429")));
        assert_eq!(health.harnesses[1].errors_last_hour, 0, "an error of the gateway's own is not the provider's");
        let places: Vec<(&str, bool, Option<Millis>)> = health.places.iter().map(|place| (place.name.as_str(), place.up, place.away_since)).collect();
        assert_eq!(places, [("the hub", true, None), ("desk", true, None), ("laptop", false, Some(500))]);
        assert!(health.places[2].diagnostic.as_ref().is_some_and(|d| d.title == "laptop is away"));
        assert!(health.places[1].diagnostic.is_none());
        assert!(!health.well);
    }

    #[test]
    fn a_node_restarting_into_its_update_is_no_fault_nor_is_a_harness_only_it_has() {
        let mut ids = IdGen::new();
        let (laptop, desk): (NodeId, NodeId) = (ids.id(1), ids.id(1));
        let carries = Carries { harnesses: vec![HarnessState { name: "a-harness".into(), installed: true, version: None }], ..Carries::default() };
        let away = |id: &NodeId, name: &str| NodeReport { id: id.clone(), name: name.into(), revoked: false, paired_at: 0, now: NodeNow { away_since: Some(500), carries: carries.clone(), ..NodeNow::default() } };
        let harnesses = [harness("a-harness", HarnessStatus::Added)];
        let mark = |nodes: &[NodeReport], restarting: &[&NodeId]| work_out("the hub", &harnesses, |_| None, &[], nodes, &restarting.iter().map(|id| (*id).clone()).collect(), None, 1_000);

        let health = mark(&[away(&laptop, "laptop")], &[&laptop]);
        assert!(health.well && health.harnesses[0].working, "{health:?}");
        let place = &health.places[1];
        assert_eq!((place.up, place.away_since), (false, Some(500)), "it is still said to be away");
        assert_eq!((place.updating, place.reconnecting), (true, false), "and why");
        assert!(place.diagnostic.is_none(), "no Fix for it: {place:?}");
        // Its grace over, or another away beside it: a fault as before.
        let health = mark(&[away(&laptop, "laptop")], &[]);
        assert!(!health.well && !health.harnesses[0].working);
        assert!(!health.places[1].updating && health.places[1].diagnostic.is_some(), "{health:?}");
        let health = mark(&[away(&laptop, "laptop"), away(&desk, "desk")], &[&laptop]);
        assert!(!health.well);
        assert_eq!(health.places.iter().map(|place| (place.updating, place.diagnostic.is_some())).collect::<Vec<_>>(), [(false, false), (true, false), (false, true)]);
        // Back up, though still in the rollout's hands: up, not updating.
        let mut back = away(&laptop, "laptop");
        back.now = NodeNow { connected: true, since: Some(900), ..back.now };
        let health = mark(&[back], &[&laptop]);
        assert!(health.well && health.places[1].up && !health.places[1].updating, "{health:?}");
    }

    /// When the hub of the tests below started.
    const STARTED: Millis = 10_000;

    /// The mark at `now` with `a-harness` added and one node, paired at
    /// `paired_at` (as its id says: the hub's report of it is 0), as the hub
    /// has it.
    fn after_the_start(paired_at: Millis, node: NodeNow, requests: &[Value], restarting: bool, paired_before: Option<Millis>, now: Millis) -> Health {
        let id: NodeId = IdGen::new().id(paired_at);
        let restarting = restarting.then(|| id.clone()).into_iter().collect();
        let node = NodeReport { id, name: "laptop".into(), revoked: false, paired_at: 0, now: node };
        work_out("the hub", &[harness("a-harness", HarnessStatus::Added)], |_| Some("a-harness".into()), requests, &[node], &restarting, paired_before, now)
    }

    /// Said to be reconnecting: no fault, nor is a harness it may have, as
    /// what it carries is not known yet.
    fn is_reconnecting(health: &Health) {
        let place = &health.places[1];
        assert!(health.well && health.harnesses[0].working && health.harnesses[0].diagnostic.is_none(), "{health:?}");
        assert_eq!((place.up, place.updating, place.reconnecting, place.away_since), (false, false, true, None), "{health:?}");
        assert!(place.diagnostic.is_none(), "{place:?}");
    }

    /// Said to be offline: a fault with its Fix, and so is the harness.
    fn is_offline(health: &Health) {
        assert!(!health.well && !health.harnesses[0].working, "{health:?}");
        assert!(!health.places[1].reconnecting && health.places[1].diagnostic.is_some(), "{health:?}");
    }

    const GRACE: Duration = Duration::from_millis(STARTUP_GRACE_MS);
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_node_has_its_time_to_connect_again_from_when_nodes_are_let_in_however_slow_the_start() {
        let mut grace = StartupGrace::new(STARTED);
        let start = Instant::now();
        let mut mark = |phase: Phase, at: Instant| {
            let now = STARTED + at.duration_since(start).as_millis() as Millis;
            after_the_start(STARTED - 1, NodeNow::default(), &[], false, grace.paired_before(&phase, at), now)
        };
        // A plugin, a channel or a migration that takes a minute and more:
        // no node could have connected yet.
        is_reconnecting(&mark(Phase::Booting { part: "channels_install" }, start));
        is_reconnecting(&mark(Phase::Booting { part: "channels_start" }, start + GRACE));
        is_reconnecting(&mark(Phase::MigratingSchema { step: 1, total: 2 }, start + 3 * GRACE));
        is_reconnecting(&mark(Phase::Booting { part: "services" }, start + 5 * GRACE));
        // Let in: the whole of the grace from here, whatever comes after.
        let let_in = start + 6 * GRACE;
        is_reconnecting(&mark(Phase::Binding { part: "nodes" }, let_in));
        is_reconnecting(&mark(Phase::Healthy, let_in + GRACE - MS));
        is_offline(&mark(Phase::Healthy, let_in + GRACE));
        // Over for good, a migration said later among what comes.
        is_offline(&mark(Phase::MigratingSchema { step: 1, total: 1 }, let_in + 2 * GRACE));
        is_offline(&mark(Phase::Draining, let_in + 3 * GRACE));
    }

    /// The grace counts from the first look past the start, in whichever
    /// phase that finds the hub: a look a second may miss `binding` whole.
    #[test]
    fn the_grace_starts_in_any_phase_past_the_start_and_only_once() {
        let at = Instant::now();
        for phase in [Phase::Binding { part: "local_node" }, Phase::Healthy, Phase::Draining, Phase::Updating { to: "0.5.0".into() }] {
            let mut grace = StartupGrace::new(STARTED);
            assert_eq!(grace.paired_before(&phase, at), Some(STARTED), "{phase:?}");
            assert_eq!(grace.paired_before(&Phase::Healthy, at + GRACE - MS), Some(STARTED), "{phase:?}");
            assert_eq!(grace.paired_before(&Phase::Healthy, at + GRACE), None, "{phase:?}");
            assert_eq!(grace.paired_before(&Phase::Booting { part: "record" }, at + GRACE), None, "never again: {phase:?}");
        }
    }

    #[test]
    fn the_machines_clock_set_back_or_forward_neither_brings_the_grace_back_nor_ends_it() {
        let grace_ms = STARTUP_GRACE_MS as Millis;
        let mut grace = StartupGrace::new(STARTED);
        let let_in = Instant::now();
        let before = grace.paired_before(&Phase::Healthy, let_in + MS);
        let after = grace.paired_before(&Phase::Healthy, let_in + MS + GRACE);
        for now in [STARTED - 1, 0, STARTED, STARTED + grace_ms - 1, STARTED + grace_ms, STARTED + 100 * HOUR_MS] {
            is_reconnecting(&after_the_start(STARTED - 1, NodeNow::default(), &[], false, before, now));
            is_offline(&after_the_start(STARTED - 1, NodeNow::default(), &[], false, after, now));
        }
    }

    /// Updating, never reconnecting too; and what it has is not known until
    /// it is back, the hub still waiting for the others or not.
    #[test]
    fn a_node_restarting_into_its_update_as_the_hub_starts_is_updating() {
        for paired_before in [Some(STARTED), None] {
            let health = after_the_start(STARTED - 1, NodeNow::default(), &[], true, paired_before, 11_000);
            assert!(health.well && health.harnesses[0].working, "{health:?}");
            assert!(health.places[1].updating && !health.places[1].reconnecting, "{health:?}");
        }
        // Heard from since, and it has no such harness: that is a fault.
        let bare = NodeNow { since: Some(10_200), away_since: Some(10_500), ..NodeNow::default() };
        let health = after_the_start(STARTED - 1, bare, &[], true, Some(STARTED), 11_000);
        assert!(health.places[1].updating && !health.harnesses[0].working && !health.well, "{health:?}");
    }

    #[test]
    fn a_provider_error_is_a_fault_while_nodes_connect_again() {
        let failed = [json!({ "at": 10_500, "thread": IdGen::new().id::<ThreadId>(1), "status": 503, "origin": "provider", "ended": "done" })];
        let health = after_the_start(STARTED - 1, NodeNow::default(), &failed, false, Some(STARTED), 11_000);
        assert!(!health.well && health.places[1].reconnecting, "{health:?}");
        assert_eq!((health.harnesses[0].working, health.harnesses[0].why.as_deref()), (false, Some("the provider answered 503")));
    }

    #[test]
    fn a_node_paired_since_the_start_or_dropped_since_it_is_away_at_once() {
        let dropped = NodeNow { since: Some(10_500), away_since: Some(10_900), ..NodeNow::default() };
        let said_only_when = NodeNow { away_since: Some(10_900), ..NodeNow::default() };
        for (paired_at, node) in [(STARTED, NodeNow::default()), (10_500, NodeNow::default()), (9_000, dropped), (9_000, said_only_when)] {
            is_offline(&after_the_start(paired_at, node, &[], false, Some(STARTED), 11_000));
        }
        // One revoked is not waited for: nothing excuses the harness.
        let revoked = NodeReport { id: IdGen::new().id(1), name: "old".into(), revoked: true, paired_at: 0, now: NodeNow::default() };
        let health = work_out("the hub", &[harness("a-harness", HarnessStatus::Added)], |_| None, &[], &[revoked], &HashSet::new(), Some(STARTED), 11_000);
        assert!(!health.harnesses[0].working && health.places.len() == 1, "{health:?}");
    }

    #[test]
    fn why_a_place_is_away_is_on_the_wire_only_when_it_is_so() {
        let place = PlaceHealth { kind: "node".into(), name: "laptop".into(), ..PlaceHealth::default() };
        let said = serde_json::to_value(&place).unwrap();
        assert_eq!(said, json!({ "kind": "node", "id": null, "name": "laptop", "up": false, "away_since": null }), "as before");
        assert_eq!(serde_json::from_value::<PlaceHealth>(said).unwrap(), place, "from a hub from before them");
        for place in [PlaceHealth { updating: true, ..place.clone() }, PlaceHealth { reconnecting: true, ..place }] {
            let said = serde_json::to_value(&place).unwrap();
            assert_eq!((said.get("updating").is_some(), said.get("reconnecting").is_some()), (place.updating, place.reconnecting), "{said}");
            assert_eq!(serde_json::from_value::<PlaceHealth>(said).unwrap(), place);
        }
    }

    #[test]
    fn what_changed_is_read_again_at_most_every_two_seconds_and_all_every_half_minute() {
        let at = 1_000_000;
        assert!(due(None, false, at), "never read: read now");
        assert!(!due(Some(at), true, at + 1_999), "a change a moment after a read waits");
        assert!(due(Some(at), true, at + CHANGED_EVERY_MS), "and is read once it has waited");
        assert!(!due(Some(at), false, at + REREAD_MS - 1), "nothing changed: kept");
        assert!(due(Some(at), false, at + REREAD_MS), "errors leave the hour as time passes");
        assert!(due(Some(at), false, at - 1), "the clock went back: read again at once");
        assert!(due(Some(at), true, at - 1));
    }

    #[test]
    fn memory_is_looked_at_every_half_minute_and_at_once_when_the_clock_went_back() {
        let at = 1_000_000;
        assert!(recall_due(Millis::MIN, at), "never looked at: looked at now");
        assert!(!recall_due(at, at), "just looked at: kept");
        assert!(!recall_due(at, at + RECALL_EVERY_MS - 1), "inside the half minute: kept");
        assert!(recall_due(at, at + RECALL_EVERY_MS), "a half minute on: looked at again");
        assert!(recall_due(at, at - 1), "the clock went back: looked at again at once");
        assert!(recall_due(at, at - RECALL_EVERY_MS - 1), "however far back");
    }

    #[test]
    fn only_the_threads_the_requests_name_are_looked_up_each_once() {
        let mut ids = IdGen::new();
        let (one, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let records = vec![
            json!({ "at": 3, "thread": other }),
            json!({ "at": 2, "thread": null }),
            json!({ "at": 1, "thread": one }),
            json!({ "at": 0, "thread": other }),
            json!({ "at": 0, "thread": "" }),
            json!({ "at": 0, "thread": "not-a-thread" }),
        ];
        let mut want = vec![one, other];
        want.sort();
        assert_eq!(threads_named(&records), want);
        assert!(threads_named(&[]).is_empty());
    }
}
