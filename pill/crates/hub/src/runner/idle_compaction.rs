//! Pre-expiry idle compaction (`workspace.set_idle_compact`, off by
//! default; one setting for every harness): an idle thread not settled is
//! compacted by a turn of the hub's own shortly before its prompt cache
//! would expire, while that cache is still warm, so a member who comes back
//! after the cache is gone continues on a compacted session rather than
//! one that re-reads its whole context cold.
//!
//! `idle` compacts every idle thread not settled; `waiting` only those
//! waiting on background work (a job, a helper, a blocking wait, a peer's
//! question, a wake: [`pill_record::SqliteStore::waiting_on_background_work`]).
//!
//! The compaction is standalone ([`Runner::send_standalone_compaction`]):
//! it runs in no turn of the record's ([`Compacting::turn`] is none), so
//! the thread stays idle, nothing is queued or taken from its queue, and
//! neither its `last_at` nor its auto-settle window moves. A message that
//! arrives meanwhile starts the record's turn as ever: it is attached to
//! the compaction ([`Runner::compaction_holds`]) and runs on the compacted
//! session once it ends. A settle or park stops it; a refusal, a lost node,
//! a deadline or a restart never wedges the thread. A thread is sent one
//! so at most once for each turn it ran ([`Runner::pre_expiry_tried_at`]),
//! and once more where a passing fault failed it
//! ([`Runner::pre_expiry_again`]): never a loop.
//!
//! Its cache lifetime, first to last: what its harness is seen writing
//! ([`ObservedTtls::now`], off its node's usage); its own or
//! its role's `prompt_cache_ttl`; else as Claude Code defaults it, an hour
//! on a subscription account and five minutes on an API key, pill-router
//! or the gateway ([`effective_cache_ttl`]). Every other harness: five
//! minutes. All as its last turn was handed ([`CacheRun`]), which is what
//! its cache is of: a setting changed while it is idle is its next turn's,
//! and one whose compaction would run in another harness, on another model
//! or signed in some other way is not compacted at all, as that cache cannot
//! be read from there. After a restart of the hub, until its next
//! turn, what the last one ran with is not known: as things are set then.
//!
//! Timed exactly, never polled: each clean end of a turn schedules one
//! look at the moment its window opens ([`Msg::PreExpiryCompactDue`]); the
//! hub's start and the setting turned on look at every idle thread once
//! ([`Msg::PreExpiryCompactSweep`]).

use super::*;

/// How long a Claude Code prompt cache opted into the one-hour lifetime
/// (`prompt_cache_ttl: 1h`) lives between requests.
pub(crate) const LONG_CACHE_TTL_MS: Millis = 60 * 60 * 1000;

/// When, idle this long, a thread whose cache lives `ttl_ms` is compacted:
/// `lead_ms` before it would expire, never at once (at least a millisecond
/// in).
pub(crate) fn pre_expiry_trigger_ms(ttl_ms: Millis, lead_ms: Millis) -> Millis {
    ttl_ms.saturating_sub(lead_ms).max(1)
}

/// When a thread's Claude Code requests were last seen writing its prompt
/// cache, for each lifetime ([`Msg::CacheTtlObserved`]). Both are kept, never
/// one over the other as they come: which one counts depends on what is asked
/// of it then ([`ObservedTtls::now`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ObservedTtls {
    /// The newest request that wrote for an hour ended then.
    pub long_at: Option<Millis>,
    /// The newest that wrote for five minutes alone.
    pub short_at: Option<Millis>,
}

impl ObservedTtls {
    /// A request that ended at `at` wrote for `ttl`: the newest of each kept,
    /// in whatever order they are heard.
    pub(crate) fn note(&mut self, ttl: pill_proto::PromptCacheTtl, at: Millis) {
        let newest = match ttl {
            pill_proto::PromptCacheTtl::Long1h => &mut self.long_at,
            pill_proto::PromptCacheTtl::Short5m => &mut self.short_at,
        };
        *newest = (*newest).max(Some(at));
    }

    /// The lifetime these say a cache last used at `last_active` has: an
    /// hour's write over any five-minute one beside it, as a subagent writes
    /// five minutes beside a session of an hour. Only writes from `since` on
    /// count (its session's start, or its first turn with what it runs with), and
    /// none `long_ms` or more before it was last used: a thread that writes
    /// for an hour does at every turn, so its usage is told no more (a run
    /// through the gateway tells none). None where neither counts.
    pub(crate) fn now(&self, since: Millis, last_active: Millis, long_ms: Millis) -> Option<pill_proto::PromptCacheTtl> {
        let counts = |at: Option<Millis>| at.is_some_and(|at| at >= since && last_active.saturating_sub(at) < long_ms);
        if counts(self.long_at) {
            return Some(pill_proto::PromptCacheTtl::Long1h);
        }
        counts(self.short_at).then_some(pill_proto::PromptCacheTtl::Short5m)
    }
}

/// What a thread's last turn was handed with, as far as its prompt cache
/// goes: the cache it left is of that, whatever its settings say since. A
/// change of its own lifetime, of its role's or of how its harness is signed
/// in is its next turn's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CacheRun {
    /// Handed then, or as far back as its turns were handed with the same
    /// ([`CacheRun::going_on`]): a write from before is of another cache,
    /// however late its usage is told (a node reads it every half minute).
    pub since: Millis,
    pub harness: String,
    pub model: Option<String>,
    /// Its own lifetime or its role's, as that turn was told it.
    pub set: Option<pill_proto::PromptCacheTtl>,
    /// How its harness was signed in for that turn.
    pub sign_in: pill_proto::api::EffectiveAuth,
}

impl CacheRun {
    /// This hand-off after `was`, the one before it: with the same lifetime
    /// and sign-in in the same harness, what was seen written since that one
    /// still counts.
    pub(crate) fn going_on(mut self, was: Option<&CacheRun>) -> CacheRun {
        if let Some(was) = was.filter(|was| same_harness(&was.harness, &self.harness) && (was.set, &was.sign_in) == (self.set, &self.sign_in)) {
            self.since = was.since;
        }
        self
    }

    /// Whether a compaction run now in `harness`, on `model` (`row`, the
    /// record's, where it has one) from `source`, reads the cache it left:
    /// in the same harness, on the same model and signed in as it was. Else
    /// it would re-read the whole context cold, which is what it is run to
    /// avoid.
    pub(crate) fn read_by(&self, harness: &str, row: Option<&pill_proto::Model>, model: Option<&str>, source: Option<&str>, workspace: Option<&Workspace>, accounts: &[pill_proto::Account]) -> bool {
        if !same_harness(&self.harness, harness) || self.model.as_deref() != model {
            return false;
        }
        let routing = workspace.map(|workspace| workspace.routing.clone()).unwrap_or_default();
        let pill_router = workspace.and_then(|workspace| workspace.pill_router.as_ref());
        let routing = pill_proto::api::routing_for_turn_of(harness, row, model, source, &routing, accounts, pill_router);
        pill_proto::api::harness_auth(harness, &routing, accounts) == self.sign_in
    }
}

/// Whether `a` and `b` name one harness, however each is written.
fn same_harness(a: &str, b: &str) -> bool {
    pill_proto::api::harness_id(a) == pill_proto::api::harness_id(b)
}

/// The prompt cache lifetimes each thread's Claude Code requests in a batch
/// of a node's usage wrote, its newest request of each: one-hour tokens
/// (`cache_write_long`) say an hour, five-minute ones (`cache_write_short`)
/// five minutes. Both are said, as a thread's usage holds its subagents'
/// too (their transcripts name its session). A request that wrote nothing
/// (all read) says nothing; history and sessions outside Pill name no
/// thread.
pub(crate) fn observed_cache_ttls(events: &[pill_proto::usage::ImportedUsage]) -> Vec<(ThreadId, pill_proto::PromptCacheTtl, Millis)> {
    use pill_proto::PromptCacheTtl::{Long1h, Short5m};
    let mut newest: std::collections::BTreeMap<(ThreadId, bool), Millis> = Default::default();
    for event in events {
        if pill_proto::api::harness_id(&event.harness) != "claude-code" {
            continue;
        }
        let long = event.tokens.cache_write_long > 0;
        if !long && event.tokens.cache_write_short == 0 {
            continue;
        }
        let Some(thread) = event.thread.as_deref().and_then(|thread| thread.parse::<ThreadId>().ok()) else { continue };
        let at = newest.entry((thread, long)).or_insert(event.at);
        *at = event.at.max(*at);
    }
    newest.into_iter().map(|((thread, long), at)| (thread, if long { Long1h } else { Short5m }, at)).collect()
}

/// The prompt cache lifetime a thread in `harness` runs with, first to
/// last: what it is seen writing (`seen`, [`ObservedTtls::now`]); its own or
/// its role's (`set`); else Claude Code's own default, an hour on its
/// subscription account (`on_account`) and five minutes on anything else
/// (an API key, pill-router, the gateway). Every other harness: five
/// minutes.
pub(crate) fn effective_cache_ttl(harness: &str, seen: Option<pill_proto::PromptCacheTtl>, set: Option<pill_proto::PromptCacheTtl>, on_account: bool) -> pill_proto::PromptCacheTtl {
    use pill_proto::PromptCacheTtl::{Long1h, Short5m};
    if pill_proto::api::harness_id(harness) != "claude-code" {
        return Short5m;
    }
    seen.or(set).unwrap_or(if on_account { Long1h } else { Short5m })
}

/// How long after a passing fault failed a pre-expiry compaction it is run
/// once more: past a gateway that is restarting or a connection lost.
pub(crate) const PRE_EXPIRY_AGAIN_AFTER: Duration = Duration::from_secs(3);

/// Whether a pre-expiry compaction that failed with `error` is run once
/// more, whatever its thread signs in through: for a limit or an overload
/// ([`retryable`]), or a passing fault of Pill's own relay or the provider,
/// which are never that ([`transient_resume_kind`]). Not for a session's
/// history refused: a second refusal retires the session. A sign-in refused
/// is judged by [`Runner::pre_expiry_again`], as it passes only through
/// Pill's gateway.
pub(crate) fn pre_expiry_runs_again(error: &str) -> bool {
    retryable(error) || matches!(transient_resume_kind(error), Some(ResumeKind::GatewayRelay | ResumeKind::Provider))
}

/// What a pre-expiry idle compaction is judged on, as it is due.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PreExpiryCheck {
    pub mode: pill_proto::IdleCompactMode,
    pub state: ThreadState,
    pub queued_empty: bool,
    /// Its harness runs background work of its own now: never compacted.
    pub holds_work: bool,
    /// A turn of it is handed, open or being compacted on its node.
    pub in_flight: bool,
    /// When its last turn ended, if it ran one.
    pub last_turn_at: Option<Millis>,
    /// The last turn's end it was compacted after already, if any.
    pub compacted_after: Option<Millis>,
    /// How long it has been idle: since its last piece or its last turn's
    /// end, the later.
    pub idle_ms: Millis,
    pub trigger_ms: Millis,
    pub ttl_ms: Millis,
    pub used: Option<u64>,
    pub min_tokens: u64,
    pub compact: pill_proto::Compact,
    /// It waits on background work.
    pub waiting: bool,
    /// It would be compacted in the harness, on the model and signed in as
    /// its last turn was ([`CacheRun::read_by`]).
    pub cache_readable: bool,
    /// The one run again after a passing fault: its window may have closed
    /// while the first ran.
    pub again: bool,
}

/// Whether a thread is compacted now, ahead of its cache's expiry: the
/// workspace asks, it is idle and not settled (warm or asleep, nothing
/// queued, nothing handed or holding work), it ran a turn not compacted
/// after yet, it is inside its warm window (idle at the trigger or past,
/// strictly before expiry, but for one run again), its cache can still be read, its context is
/// worth it, its role compacts `auto`, and `waiting` admits only one waiting
/// on background work.
pub(crate) fn pre_expiry_compact_due(check: &PreExpiryCheck) -> bool {
    use pill_proto::IdleCompactMode as Mode;
    let admitted = match check.mode {
        Mode::Off => false,
        Mode::Waiting => check.waiting,
        Mode::Idle => true,
    };
    let Some(last) = check.last_turn_at else { return false };
    admitted
        && matches!(check.state, ThreadState::Warm | ThreadState::Asleep)
        && check.queued_empty
        && !check.holds_work
        && !check.in_flight
        && check.compacted_after != Some(last)
        && check.idle_ms >= check.trigger_ms
        && (check.again || check.idle_ms < check.ttl_ms)
        && check.cache_readable
        && check.used.is_some_and(|used| used >= check.min_tokens)
        && check.compact == pill_proto::Compact::Auto
}

/// How long after a wiki review's turn its discussion is compacted: long
/// enough for a message right after it to come first, far inside the
/// shortest prompt cache lifetime.
pub(crate) const WIKI_COMPACT_AFTER: Duration = Duration::from_secs(15);

/// Whether the discussion `row` of a project's wiki reviews is compacted
/// warm after the turn it just ended: its schedule says so (on by default)
/// and its context is at its mark or over, the next review goes on in it
/// (it is the schedule's own, with reviews left in it), it is at rest after
/// a turn that completed, nothing queued nor held running, and its role
/// compacts `auto` in a `harness` that compacts natively.
pub(crate) fn wiki_warm_compact(row: &Thread, schedule: &pill_proto::wiki::WikiReviewSchedule, compact: pill_proto::Compact, harness: &str) -> bool {
    schedule.warm_compact
        && schedule.last_thread.as_ref() == Some(&row.id)
        && schedule.thread_runs < pill_proto::wiki::WIKI_REVIEW_THREAD_MOST
        && row.context.as_ref().is_some_and(|context| context.used >= schedule.warm_compact_over())
        && matches!(row.state, ThreadState::Warm | ThreadState::Asleep)
        && row.last_turn.as_ref().is_some_and(|last| last.how == HowEnded::Completed)
        && row.queued.is_empty()
        && !row.holds_work
        && compact == pill_proto::Compact::Auto
        && harness_compacts(harness)
}

impl Runner {
    /// How long `row`'s prompt cache lives in `harness`
    /// ([`effective_cache_ttl`]): its own or its role's lifetime `set`,
    /// `on_account` its harness's own subscription sign-in, both as its last
    /// turn had them. An hour is the hub's long lifetime, five minutes its
    /// cold boundary.
    pub(super) fn cache_ttl_ms(&self, row: &Thread, harness: &str, set: Option<pill_proto::PromptCacheTtl>, on_account: bool) -> Millis {
        let ran_since = self.cache_ran.get(&row.id).map_or(0, |ran| ran.since);
        let since = ran_since.max(row.rotation.session_started_at.unwrap_or(0));
        let seen = self.observed_cache_ttl.get(&row.id).and_then(|seen| seen.now(since, last_active(row).unwrap_or(0), self.config.long_cache_ttl_ms));
        match effective_cache_ttl(harness, seen, set, on_account) {
            pill_proto::PromptCacheTtl::Long1h => self.config.long_cache_ttl_ms,
            pill_proto::PromptCacheTtl::Short5m => self.config.cold_boundary_ms,
        }
    }

    /// `thread`'s harness was seen writing its prompt cache for `ttl` at `at`
    /// ([`Msg::CacheTtlObserved`]) on `node`: kept, only from the node its
    /// session runs on.
    pub(super) fn on_cache_ttl_observed(&mut self, node: &NodeId, thread: ThreadId, ttl: pill_proto::PromptCacheTtl, at: Millis) {
        if self.transcripts.view(&thread).and_then(|view| view.runner()).as_ref() != Some(node) {
            return;
        }
        self.observed_cache_ttl.entry(thread).or_default().note(ttl, at);
    }

    /// A turn of `thread` is handed with `run`: the prompt cache it leaves is
    /// of that ([`CacheRun`]).
    pub(super) fn note_cache_run(&mut self, thread: &ThreadId, run: CacheRun) {
        let run = run.going_on(self.cache_ran.get(thread));
        self.cache_ran.insert(thread.clone(), run);
    }

    /// Every idle thread looked at again as things are now, where the
    /// workspace asks: a look each still waited for was timed as they were.
    fn pre_expiry_look_again(&mut self) {
        if self.idle_compact.mode == pill_proto::IdleCompactMode::Off {
            return;
        }
        self.pre_expiry_due.clear();
        let _ = self.tx.send(Msg::PreExpiryCompactSweep);
    }

    /// How long before expiry an idle thread is compacted: the workspace's
    /// lead, else a debug hub's (`PILL_HUB_PRE_EXPIRY_LEAD_MS`), else thirty
    /// seconds.
    pub(super) fn pre_expiry_lead_ms(&self) -> Millis {
        self.idle_compact.lead_ms.or(self.config.pre_expiry_lead_ms).unwrap_or(pill_proto::IdleCompact::DEFAULT_LEAD_MS)
    }

    /// A look at `thread` `after` from now, for the turn that ended at
    /// `after_turn_at`: the latest asked for each thread alone counts, so a
    /// look scheduled for an earlier turn does nothing. Any caller may ask
    /// for its own delay.
    pub(super) fn schedule_pre_expiry(&mut self, thread: &ThreadId, after_turn_at: Millis, after: Duration) {
        if self.pre_expiry_due.get(thread) == Some(&after_turn_at) {
            return;
        }
        self.pre_expiry_due.insert(thread.clone(), after_turn_at);
        self.later(after, Msg::PreExpiryCompactDue { thread: thread.clone(), after_turn_at });
    }

    /// A turn of `row` ended: with the workspace asking, one look is
    /// scheduled for when its shortest window opens (a longer cache is
    /// looked at again then, [`Runner::on_pre_expiry_due`]). Only for a turn
    /// that completed, whoever asks: one stopped at a limit is carried on
    /// from what its node was handed last, which a compaction would write
    /// over ([`Runner::kept_stop_carries_on`]).
    pub(super) fn pre_expiry_after(&mut self, row: &Thread) {
        if self.idle_compact.mode == pill_proto::IdleCompactMode::Off || !matches!(row.state, ThreadState::Warm | ThreadState::Asleep) {
            return;
        }
        let Some(last) = row.last_turn.as_ref().filter(|last| last.how == HowEnded::Completed).map(|last| last.at) else { return };
        // One to run again has its own look, and no other: long after, it
        // would read the context cold.
        if self.pre_expiry_tried_at.get(&row.id) == Some(&last) || self.pre_expiry_again_at.get(&row.id) == Some(&last) {
            return;
        }
        let since = last_active(row).unwrap_or(last);
        let trigger = pre_expiry_trigger_ms(self.config.cold_boundary_ms.min(self.config.long_cache_ttl_ms), self.pre_expiry_lead_ms());
        let idle = self.clock.now().saturating_sub(since);
        self.schedule_pre_expiry(&row.id, last, Duration::from_millis(trigger.saturating_sub(idle).max(0) as u64));
    }

    /// The record's turn of `thread` ended: [`Runner::pre_expiry_after`]
    /// on its row as it is now, read only while the workspace asks.
    pub(super) async fn pre_expiry_after_turn(&mut self, thread: &ThreadId) {
        if self.idle_compact.mode == pill_proto::IdleCompactMode::Off {
            return;
        }
        if let Some(row) = self.thread(thread).await {
            self.pre_expiry_after(&row);
        }
    }

    /// `workspace.idle_compact_set`: the setting as it is now; on and any of
    /// it changed (turned on, `waiting` widened to `idle`, another floor or
    /// lead), every idle thread is looked at again.
    pub(super) fn on_idle_compact_set(&mut self, detail: &serde_json::Value) {
        let was = self.idle_compact;
        match serde_json::from_value::<pill_proto::IdleCompact>(detail.clone()) {
            Ok(now) => self.idle_compact = now,
            Err(err) => eprintln!("pill-hub: idle compaction's setting could not be read from its event ({err}); it is kept as it was"),
        }
        if self.idle_compact.mode == pill_proto::IdleCompactMode::Off {
            self.pre_expiry_due.clear();
        } else if was != self.idle_compact {
            self.pre_expiry_look_again();
        }
    }

    /// The workspace's setting, read as the hub starts; on, every idle
    /// thread is looked at once.
    pub(super) async fn seed_idle_compact(&mut self) {
        let read = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await;
        if let Ok(Some(workspace)) = read {
            self.idle_compact = workspace.idle_compact;
        }
        if self.idle_compact.mode != pill_proto::IdleCompactMode::Off {
            let _ = self.tx.send(Msg::PreExpiryCompactSweep);
        }
    }

    /// Every idle thread not settled that has run, scheduled as its last
    /// turn's end would have: one read of the record's idle threads.
    pub(super) async fn on_pre_expiry_sweep(&mut self) {
        if self.idle_compact.mode == pill_proto::IdleCompactMode::Off {
            return;
        }
        // Idle longer than the longest cache lives: never due again.
        let since = self.clock.now().saturating_sub(self.config.long_cache_ttl_ms.max(self.config.cold_boundary_ms));
        let read = self.record.read(move |store| store.idle_threads_that_ran(since)).await;
        match read {
            Ok(rows) => {
                for row in rows {
                    self.pre_expiry_after(&row);
                }
            }
            Err(err) => eprintln!("pill-hub: idle threads could not be read for idle compaction ({err}); each is looked at after its next turn"),
        }
    }

    /// A look scheduled for `thread`'s turn that ended at `after_turn_at`:
    /// one stale (a later look asked for) does nothing; inside its window
    /// and due ([`pre_expiry_compact_due`]), it is compacted standalone,
    /// telling `/compact` the handoff a member's `thread.compact` is
    /// waiting with, if any; early for a longer cache, looked at again as
    /// its window opens.
    pub(super) async fn on_pre_expiry_due(&mut self, thread: &ThreadId, after_turn_at: Millis) {
        if self.pre_expiry_due.get(thread) != Some(&after_turn_at) {
            return;
        }
        self.pre_expiry_due.remove(thread);
        if self.idle_compact.mode == pill_proto::IdleCompactMode::Off {
            return;
        }
        let (id, default_harness, ran) = (thread.clone(), self.config.harness.clone(), self.cache_ran.get(thread).cloned());
        let read = self
            .record
            .read_fast(move |store| {
                let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
                let role = match &row.role {
                    Some(role) => store.find::<Role>(role.as_str())?,
                    None => None,
                };
                let waiting = store.waiting_on_background_work(&row.id)?.unwrap_or(false);
                // What the compaction would run on: as its frame is made
                // ([`ready`], [`Runner::send_standalone_compaction`]).
                let harness = row.harness.clone().or(default_harness).unwrap_or_default();
                let source = pinned_source(&row, role.as_ref(), row.model.as_deref());
                // Signed in on its harness's own account (Claude Code's
                // subscription: an hour by default), or not; and told a
                // lifetime, or none: as its last turn was, where the hub
                // handed it since it started.
                let workspace = store.find::<Workspace>(WORKSPACE_KEY)?;
                let accounts = store.all::<pill_proto::Account>()?;
                let policy = ContextPolicy::of(role.as_ref());
                let (harness, set, sign_in, cache_readable) = match ran {
                    Some(ran) => {
                        let model_row = match &row.model {
                            Some(model) => store.find::<pill_proto::Model>(model)?,
                            None => None,
                        };
                        let readable = ran.read_by(&harness, model_row.as_ref(), row.model.as_deref(), source.as_deref(), workspace.as_ref(), &accounts);
                        (ran.harness, ran.set, ran.sign_in, readable)
                    }
                    None => {
                        let routing = workspace.map(|workspace| workspace.routing).unwrap_or_default();
                        let sign_in = pill_proto::api::harness_auth(&harness, &routing, &accounts);
                        (harness, policy.cache_ttl_for(&row), sign_in, true)
                    }
                };
                let on_account = matches!(sign_in, pill_proto::api::EffectiveAuth::Account { .. });
                Ok(Some((row, policy, waiting, harness, set, on_account, cache_readable)))
            })
            .await;
        let (row, policy, waiting, harness, set, on_account, cache_readable) = match read {
            Ok(Some(read)) => read,
            Ok(None) => return,
            Err(err) => {
                eprintln!("pill-hub: thread {thread} could not be read for idle compaction ({err}); it is not compacted");
                return;
            }
        };
        let Some(last) = row.last_turn.as_ref().map(|last| last.at) else { return };
        // A later turn ended since: its own look is scheduled.
        if last != after_turn_at {
            return;
        }
        let ttl_ms = self.cache_ttl_ms(&row, &harness, set, on_account);
        let trigger_ms = pre_expiry_trigger_ms(ttl_ms, self.pre_expiry_lead_ms());
        let since = last_active(&row).unwrap_or(last);
        let idle_ms = self.clock.now().saturating_sub(since);
        if idle_ms < trigger_ms {
            // A longer cache (or a piece since): looked at again as its
            // window opens.
            self.schedule_pre_expiry(thread, last, Duration::from_millis((trigger_ms - idle_ms).max(0) as u64));
            return;
        }
        let check = PreExpiryCheck {
            mode: self.idle_compact.mode,
            state: row.state,
            queued_empty: row.queued.is_empty(),
            holds_work: row.holds_work,
            in_flight: self.compaction_in_flight(thread),
            last_turn_at: Some(last),
            compacted_after: self.pre_expiry_tried_at.get(thread).copied(),
            idle_ms,
            trigger_ms,
            ttl_ms,
            used: row.context.as_ref().map(|context| context.used),
            min_tokens: self.idle_compact.min_tokens(),
            compact: policy.compact,
            waiting,
            cache_readable,
            again: self.pre_expiry_again_at.get(thread) == Some(&last),
        };
        if !pre_expiry_compact_due(&check) {
            return;
        }
        // A member's `thread.compact` waiting for its next turn: its
        // handoff is what this compaction keeps (and it stays asked until
        // one completes).
        let asked = self.compact_asked.get(thread).cloned();
        if Box::pin(self.send_standalone_compaction(thread, asked)).await {
            eprintln!("pill-hub: idle thread {thread} is compacted before its prompt cache expires");
            self.compacting.sent_ahead_of_expiry(thread);
        }
    }

    /// `thread`'s pre-expiry compaction failed with `error`: a passing fault
    /// ([`pre_expiry_runs_again`]), or a sign-in through Pill's gateway
    /// refused while it was away ([`gateway_transient_auth_refusal`]), has it
    /// looked at once more, a little after, and judged as the first was
    /// ([`Runner::on_pre_expiry_due`]). Once for each turn it ran, and only
    /// while it is still idle after that turn with nothing to run: a turn
    /// sent on its way as the compaction ended ([`Runner::dispatch`]) is
    /// still being prepared here, so its row says so before anything is
    /// handed.
    pub(super) async fn pre_expiry_again(&mut self, thread: &ThreadId, error: &str) {
        if self.idle_compact.mode == pill_proto::IdleCompactMode::Off {
            return;
        }
        let passing = pre_expiry_runs_again(error);
        if !passing && !gateway_transient_auth_refusal(error) {
            return;
        }
        let Some(last) = self.pre_expiry_tried_at.get(thread).copied() else { return };
        let Some(row) = self.thread(thread).await else { return };
        let idle = matches!(row.state, ThreadState::Warm | ThreadState::Asleep) && row.queued.is_empty() && row.last_turn.as_ref().is_some_and(|turn| turn.at == last);
        if !idle || self.compaction_in_flight(thread) {
            return;
        }
        if !passing && !self.thread_uses_gateway(thread, Some(&row)).await {
            return;
        }
        if self.pre_expiry_again_at.insert(thread.clone(), last) == Some(last) {
            return;
        }
        self.pre_expiry_tried_at.remove(thread);
        eprintln!("pill-hub: idle thread {thread}'s compaction is run once more in {} s", PRE_EXPIRY_AGAIN_AFTER.as_secs());
        self.schedule_pre_expiry(thread, last, PRE_EXPIRY_AGAIN_AFTER);
    }

    /// Whether a turn of `thread` is handed, open or being compacted on its
    /// node: nothing standalone is sent then.
    fn compaction_in_flight(&self, thread: &ThreadId) -> bool {
        self.busy.contains_key(thread) || self.compacting.contains_key(thread) || self.handed.contains_key(thread) || self.transcripts.view(thread).is_some_and(|view| view.turn_open)
    }

    /// A standalone compaction of `thread` asked for by a caller of its
    /// own, `after` from now, for its turn that ended at `after_turn_at`
    /// (a warm wiki thread compacted shortly after its turn, say): run
    /// whatever the workspace's idle compaction says, `instructions` told
    /// to `/compact` (none: the checkpoint). `wiki`: a wiki review's, run
    /// only while that review's settings still ask for it. Its own timer
    /// ([`Msg::StandaloneCompactDue`]), never a pre-expiry look's, so the
    /// two never cancel each other; a later turn's end makes it stale.
    pub(crate) fn schedule_standalone_compaction(&mut self, thread: &ThreadId, after_turn_at: Millis, after: Duration, instructions: Option<String>, wiki: bool) {
        self.later(after, Msg::StandaloneCompactDue { thread: thread.clone(), after_turn_at, instructions, wiki });
    }

    /// A turn of `thread` completed: a wiki review's discussion whose context
    /// is worth it ([`wiki_warm_compact`]) is compacted [`WIKI_COMPACT_AFTER`]
    /// on, its prompt cache still hot, so the next review reads a short
    /// checkpoint. Asked for once a turn; whatever comes to the thread
    /// meanwhile goes first ([`Runner::on_standalone_compact_due`]).
    pub(super) async fn wiki_compact_after_turn(&mut self, thread: &ThreadId) {
        let Some(last) = self.wiki_compact_worth(thread).await else { return };
        if self.wiki_compact_asked.insert(thread.clone(), last) == Some(last) {
            return;
        }
        self.schedule_standalone_compaction(thread, last, Duration::from_millis(self.config.wiki_compact_after_ms), Some(WIKI_CHECKPOINT.to_owned()), true);
    }

    /// When the last turn of `thread`, a wiki review's discussion, ended, if
    /// it is worth compacting now ([`wiki_warm_compact`]): judged on its
    /// row, role and schedule as they stand.
    async fn wiki_compact_worth(&self, thread: &ThreadId) -> Option<Millis> {
        let (id, default_harness) = (thread.clone(), self.config.harness.clone());
        let read = self
            .record
            .read_fast(move |store| {
                let Some(row) = store.find::<Thread>(id.as_str())?.filter(opened_for_wiki_review) else { return Ok(None) };
                let Some(project) = &row.project else { return Ok(None) };
                let schedule = store.find::<pill_proto::wiki::WikiReviewSchedule>(project.as_str())?;
                let role = match &row.role {
                    Some(role) => store.find::<Role>(role.as_str())?,
                    None => None,
                };
                let harness = row.harness.clone().or_else(|| role.as_ref().and_then(|role| role.harness.clone())).or(default_harness).unwrap_or_default();
                Ok(schedule.filter(|schedule| wiki_warm_compact(&row, schedule, ContextPolicy::of(role.as_ref()).compact, &harness)).and(row.last_turn).map(|last| last.at))
            })
            .await;
        read.unwrap_or_else(|err| {
            eprintln!("pill-hub: thread {thread} could not be read for its wiki review's compaction ({err}); it is not compacted");
            None
        })
    }

    /// [`Runner::schedule_standalone_compaction`]'s time come: compacted
    /// standalone where the thread is still idle after that very turn and
    /// nothing of it is in flight ([`Runner::send_standalone_compaction`]
    /// judges the rest); a wiki review's (`wiki`) only while it is still
    /// worth it: its schedule or role may have been changed since it was
    /// asked for. Sent, no pre-expiry one follows it for that turn;
    /// a member's `thread.compact` waiting is left waiting unless it is what
    /// this one is told ([`Compacting::carried_ask`]).
    pub(super) async fn on_standalone_compact_due(&mut self, thread: &ThreadId, after_turn_at: Millis, instructions: Option<String>, wiki: bool) {
        if self.compaction_in_flight(thread) {
            return;
        }
        let Some(row) = self.thread(thread).await else { return };
        if row.last_turn.as_ref().map(|last| last.at) != Some(after_turn_at) {
            return;
        }
        if wiki && self.wiki_compact_worth(thread).await != Some(after_turn_at) {
            return;
        }
        if Box::pin(self.send_standalone_compaction(thread, instructions)).await {
            eprintln!("pill-hub: idle thread {thread} is compacted standalone, as scheduled");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::{Compact, IdleCompactMode as Mode};

    fn check(mode: Mode) -> PreExpiryCheck {
        PreExpiryCheck {
            mode,
            state: ThreadState::Warm,
            queued_empty: true,
            holds_work: false,
            in_flight: false,
            last_turn_at: Some(1_000),
            compacted_after: None,
            idle_ms: 270_000,
            trigger_ms: 270_000,
            ttl_ms: 300_000,
            used: Some(40_000),
            min_tokens: 30_000,
            compact: Compact::Auto,
            waiting: false,
            cache_readable: true,
            again: false,
        }
    }

    /// A pre-expiry compaction is run again for a passing fault alone, a
    /// connection the gateway dropped too, which is no limit to wait out. A
    /// sign-in refused is none by its words: only its thread's sign-in says.
    #[test]
    fn a_pre_expiry_compaction_is_run_again_for_a_passing_fault_alone() {
        const DROPPED: &str = "Error running remote compact task: unexpected status 502 Bad Gateway: the gateway did not answer: client error (SendRequest): error writing a body to connection: Broken pipe (os error 32), url: http://127.0.0.1:41234/v1/responses";
        assert!(!retryable(DROPPED), "a dropped connection is no limit");
        assert_eq!(transient_resume_kind(DROPPED), Some(ResumeKind::Provider), "read by its `502 Bad Gateway`, as a provider's passing fault");
        for passing in [DROPPED, "Error running remote compact task: unexpected status 503 Service Unavailable: overloaded"] {
            assert!(pre_expiry_runs_again(passing), "{passing}");
        }
        for lasting in [
            "",
            "Error running remote compact task: unexpected status 401 Unauthorized: invalid api key",
            "Error running remote compact task: unexpected status 413 Payload Too Large",
            "Error running remote compact task: context_length_exceeded",
        ] {
            assert!(!pre_expiry_runs_again(lasting), "{lasting}");
        }
        assert!(gateway_transient_auth_refusal("Error running remote compact task: unexpected status 401 Unauthorized: invalid api key"), "one that passes through Pill's gateway");
    }

    /// A wiki review's discussion is compacted warm only where the next
    /// review goes on in it, its context is worth it, and it is at rest
    /// after a turn that completed.
    #[test]
    fn a_wiki_reviews_discussion_is_compacted_warm_where_the_next_review_goes_on_in_it() {
        const THREAD: &str = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1";
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": THREAD, "state": "warm", "rev": 1, "created_rev": 1,
            "origin": { "kind": "hub", "why": pill_proto::WIKI_REVIEW_WHY },
            "context": { "used": 40_000, "limit": 1_000_000 },
            "last_turn": { "turn": "trn_01ARZ3NDEKTSV4RRFFQ69G5FA2", "how": "completed", "at": 1_000 },
        }))
        .unwrap();
        let schedule: pill_proto::wiki::WikiReviewSchedule =
            serde_json::from_value(serde_json::json!({ "project": "prj_01ARZ3NDEKTSV4RRFFQ69G5FA3", "last_thread": THREAD, "thread_runs": 1, "rev": 1, "created_rev": 1 })).unwrap();
        let due = |row: &Thread, schedule: &pill_proto::wiki::WikiReviewSchedule| wiki_warm_compact(row, schedule, Compact::Auto, "claude-code");
        assert!(due(&thread, &schedule), "on by default, at forty thousand");
        assert!(wiki_warm_compact(&thread, &schedule, Compact::Auto, "codex"));
        assert!(!wiki_warm_compact(&thread, &schedule, Compact::Auto, "opencode"), "no native compaction");
        for compact in [Compact::Ask, Compact::Never] {
            assert!(!wiki_warm_compact(&thread, &schedule, compact, "claude-code"));
        }

        let row = |change: &dyn Fn(&mut Thread)| {
            let mut row = thread.clone();
            change(&mut row);
            due(&row, &schedule)
        };
        assert!(row(&|t| t.state = ThreadState::Asleep));
        assert!(!row(&|t| t.context.as_mut().unwrap().used = 39_999), "under its mark");
        assert!(!row(&|t| t.context = None));
        assert!(!row(&|t| t.last_turn.as_mut().unwrap().how = HowEnded::Failed));
        assert!(!row(&|t| t.last_turn.as_mut().unwrap().how = HowEnded::Interrupted));
        assert!(!row(&|t| t.last_turn = None));
        assert!(!row(&|t| t.holds_work = true));
        assert!(!row(&|t| t.state = ThreadState::Running));

        let on = |change: &dyn Fn(&mut pill_proto::wiki::WikiReviewSchedule)| {
            let mut on = schedule.clone();
            change(&mut on);
            due(&thread, &on)
        };
        assert!(!on(&|s| s.warm_compact = false), "turned off");
        assert!(!on(&|s| s.warm_compact_over = Some(40_001)) && on(&|s| s.warm_compact_over = Some(10_000)));
        assert!(!on(&|s| s.last_thread = None), "an earlier review's discussion");
        assert!(!on(&|s| s.thread_runs = pill_proto::wiki::WIKI_REVIEW_THREAD_MOST), "the next review opens another");
    }

    /// Fifteen seconds is far inside the shortest cache lifetime, and before
    /// any pre-expiry look can come.
    #[test]
    fn a_wiki_compaction_comes_while_the_cache_is_hot() {
        let after = WIKI_COMPACT_AFTER.as_millis() as Millis;
        assert!(after * 10 <= COLD_BOUNDARY_MS);
        assert!(after < pre_expiry_trigger_ms(COLD_BOUNDARY_MS, 180_000), "the longest lead");
    }

    const HOUR: Millis = LONG_CACHE_TTL_MS;

    fn seen(writes: &[(pill_proto::PromptCacheTtl, Millis)]) -> ObservedTtls {
        let mut seen = ObservedTtls::default();
        for (ttl, at) in writes {
            seen.note(*ttl, *at);
        }
        seen
    }

    /// Unset, Claude Code's own default by its sign-in (an hour on its
    /// subscription account, five minutes on anything else); a lifetime set
    /// wins over either; what it is seen writing wins over both; every other
    /// harness is five minutes.
    #[test]
    fn the_cache_lifetime_is_seen_then_set_then_claude_codes_own_by_sign_in() {
        use pill_proto::PromptCacheTtl::{Long1h, Short5m};
        assert_eq!(effective_cache_ttl("claude-code", None, None, true), Long1h, "a subscription account, unset: an hour, never compacted at 4m30s");
        assert_eq!(effective_cache_ttl("claude-code", None, None, false), Short5m, "an API key, pill-router or the gateway, unset: five minutes");
        assert_eq!(effective_cache_ttl("claude-code", None, Some(Short5m), true), Short5m, "an account told 5m");
        assert_eq!(effective_cache_ttl("claude-code", None, Some(Long1h), false), Long1h, "an API key told 1h");
        assert_eq!(effective_cache_ttl("claude-code", Some(Long1h), Some(Short5m), false), Long1h, "seen over set");
        assert_eq!(effective_cache_ttl("claude-code", Some(Short5m), Some(Long1h), true), Short5m, "seen over set");
        assert_eq!(effective_cache_ttl("codex", Some(Long1h), Some(Long1h), true), Short5m, "another harness: five minutes");
    }

    /// An hour's write no longer counts once the thread went on for an hour
    /// without another: its usage is told no more (it moved to an API key or
    /// the gateway), so its setting or its sign-in says.
    #[test]
    fn an_hour_seen_counts_no_more_once_its_thread_went_on_an_hour_without_one() {
        use pill_proto::PromptCacheTtl::{Long1h, Short5m};
        let long = seen(&[(Long1h, 10)]);
        assert_eq!(long.now(0, 10 + HOUR - 1, HOUR), Some(Long1h));
        assert_eq!(long.now(0, 10 + HOUR, HOUR), None, "an hour on: gone");
        assert_eq!(long.now(0, 5, HOUR), Some(Long1h), "a write told after its turn's last piece");
        assert_eq!(seen(&[(Short5m, 10)]).now(0, 10 + HOUR, HOUR), None, "five minutes' too");
        assert_eq!(seen(&[(Long1h, 10), (Short5m, 10 + HOUR)]).now(0, 10 + HOUR, HOUR), Some(Short5m), "a newer five minutes stays");
        assert_eq!(ObservedTtls::default().now(0, 0, HOUR), None);
    }

    /// Only writes since its session began, and since its first turn with
    /// the lifetime and sign-in it runs with, count: an older hour never hides
    /// the new session's five minutes, nor does its usage told late.
    #[test]
    fn a_new_session_or_a_turn_with_another_lifetime_lets_older_writes_go() {
        use pill_proto::PromptCacheTtl::{Long1h, Short5m};
        let turned = seen(&[(Long1h, 1_000), (Short5m, 2_500)]);
        assert_eq!(turned.now(0, 3_000, HOUR), Some(Long1h), "one session: an hour");
        assert_eq!(turned.now(2_000, 3_000, HOUR), Some(Short5m), "rotated at 2,000: the new session's five minutes");
        assert_eq!(seen(&[(Short5m, 2_500), (Long1h, 1_000)]).now(2_000, 3_000, HOUR), Some(Short5m), "the old hour told last");
        assert_eq!(seen(&[(Long1h, 1_000)]).now(2_000, 3_000, HOUR), None, "nothing since: its setting says");
        assert_eq!(seen(&[(Long1h, 2_000)]).now(2_000, 3_000, HOUR), Some(Long1h), "at the change itself: counts");
    }

    /// Turns handed with the same lifetime and sign-in go on from the first of
    /// them, another model or not; one handed with any other counts from
    /// itself, and so does going back.
    #[test]
    fn a_turn_handed_with_another_lifetime_or_sign_in_starts_its_cache_anew() {
        use pill_proto::api::EffectiveAuth;
        use pill_proto::PromptCacheTtl::{Long1h, Short5m};
        let account = || EffectiveAuth::Account { account: Some("Claude".into()) };
        let first = CacheRun { since: 100, harness: "claude-code".into(), model: Some("a".into()), set: Some(Long1h), sign_in: account() };
        assert_eq!(first.clone().going_on(None).since, 100, "the first known");
        let later = CacheRun { since: 200, ..first.clone() };
        assert_eq!(later.clone().going_on(Some(&first)).since, 100, "the same");
        assert_eq!(CacheRun { model: Some("b".into()), ..later.clone() }.going_on(Some(&first)).since, 100, "another model");
        assert_eq!(CacheRun { harness: "Claude Code".into(), ..later.clone() }.going_on(Some(&first)).since, 100, "the same harness, written another way");
        for other in [
            CacheRun { set: Some(Short5m), ..later.clone() },
            CacheRun { set: None, ..later.clone() },
            CacheRun { harness: "codex".into(), ..later.clone() },
            CacheRun { sign_in: EffectiveAuth::PillRouter, ..later.clone() },
            CacheRun { sign_in: EffectiveAuth::Account { account: Some("Other".into()) }, ..later.clone() },
        ] {
            let turned = other.going_on(Some(&first));
            assert_eq!(turned.since, 200, "{turned:?}");
            assert_eq!(CacheRun { since: 300, ..first.clone() }.going_on(Some(&turned)).since, 300, "back again: {turned:?}");
        }
    }

    /// A cache left under one sign-in is read under that one alone.
    #[test]
    fn a_cache_is_readable_only_while_its_harness_is_signed_in_as_it_was() {
        use pill_proto::api::EffectiveAuth;
        let run = |sign_in| CacheRun { since: 1, harness: "claude-code".into(), model: None, set: None, sign_in };
        let read = |run: CacheRun| run.read_by("claude-code", None, None, None, None, &[]);
        assert!(read(run(EffectiveAuth::NotSetUp)), "nothing set up, then and now");
        for was in [EffectiveAuth::PillRouter, EffectiveAuth::Account { account: Some("Claude".into()) }, EffectiveAuth::Api { provider: Some("Plain".into()) }] {
            assert!(!read(run(was.clone())), "{was:?}");
        }
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { cache_readable: false, ..check(Mode::Idle) }), "never compacted cold");
    }

    /// Nor by a compaction in another harness or on another model, signed in
    /// alike as those may be; the same harness written another way is the
    /// same.
    #[test]
    fn a_cache_is_readable_only_in_its_own_harness_and_on_its_own_model() {
        let sign_in = pill_proto::api::EffectiveAuth::NotSetUp;
        let ran = CacheRun { since: 1, harness: "claude-code".into(), model: Some("a".into()), set: None, sign_in };
        let read = |harness: &str, model: Option<&str>| ran.read_by(harness, None, model, None, None, &[]);
        assert!(read("claude-code", Some("a")) && read("Claude Code", Some("a")), "as it ran");
        assert!(!read("codex", Some("a")), "another harness");
        assert!(!read("claude-code", Some("b")) && !read("claude-code", None), "another model");
    }

    /// Nor from another of a multi-source harness's sources: the source a
    /// compaction would run from now counts, not the one it ran from.
    #[test]
    fn a_cache_is_readable_only_from_the_source_its_turn_ran_from() {
        let account = serde_json::json!({
            "name": "Plain", "provider": "api-custom", "kind": "key", "format": "chat", "address": "https://models.example/v1", "state": "ok", "rev": 1, "created_rev": 1,
            "api": { "preset": "custom", "label": "Plain", "wire": "openai_compatible" },
        });
        let accounts = [serde_json::from_value::<pill_proto::Account>(account).unwrap()];
        let mut workspace: Workspace = serde_json::from_value(serde_json::json!({ "name": "W", "rev": 1, "created_rev": 1 })).unwrap();
        let sources = pill_proto::api::MultiHarnessSources { account: true, pill_router: false, providers: vec!["Plain".into()] };
        workspace.routing.harness_sources.insert("opencode".into(), sources);
        let ran = CacheRun { since: 1, harness: "opencode".into(), model: None, set: None, sign_in: pill_proto::api::EffectiveAuth::Api { provider: Some("Plain".into()) } };
        let read = |source: &str| ran.read_by("opencode", None, None, Some(source), Some(&workspace), &accounts);
        assert!(read("api:Plain"), "the source it ran from");
        assert!(!read("account"), "moved to its own account since");
    }

    #[test]
    fn a_batch_of_usage_says_each_threads_newest_write_of_each_lifetime() {
        use pill_proto::usage::{ImportedUsage, Tokens};
        use pill_proto::PromptCacheTtl::{Long1h, Short5m};
        let (a, b) = ("thr_01M97EWDP5QCEZDEZM20FGYDE3", "thr_01M97EWDP5QCEZDEZM20FGYDE4");
        let event = |thread: Option<&str>, harness: &str, at: Millis, short: u64, long: u64| ImportedUsage {
            key: format!("k{at}"),
            at,
            harness: harness.into(),
            thread: thread.map(str::to_owned),
            tokens: Tokens { cache_write_short: short, cache_write_long: long, ..Tokens::default() },
            ..ImportedUsage::default()
        };
        let events = vec![
            event(Some(a), "claude-code", 10, 50, 0),
            event(Some(a), "claude-code", 30, 0, 80),
            event(Some(a), "claude-code", 40, 0, 0),
            event(Some(b), "claude-code", 20, 70, 0),
            event(Some(b), "codex", 50, 0, 90),
            event(None, "claude-code", 60, 0, 90),
            event(Some("not a thread"), "claude-code", 70, 0, 90),
        ];
        let seen = observed_cache_ttls(&events);
        let said = |thread: &str, ttl, at| (thread.parse::<ThreadId>().unwrap(), ttl, at);
        assert_eq!(seen, vec![said(a, Short5m, 10), said(a, Long1h, 30), said(b, Short5m, 20)], "the newest write of each, Claude Code's alone, a thread named");
    }

    /// A subagent's five-minute writes are its parent thread's usage too:
    /// they never turn a session of an hour into one of five minutes,
    /// whichever is heard first.
    #[test]
    fn a_subagents_five_minutes_never_hide_a_session_of_an_hour() {
        use pill_proto::PromptCacheTtl::{Long1h, Short5m};
        assert_eq!(seen(&[(Short5m, 5)]).now(0, 5, HOUR), Some(Short5m), "five minutes alone");
        assert_eq!(seen(&[(Long1h, 10), (Short5m, 20)]).now(0, 20, HOUR), Some(Long1h), "a subagent after it");
        assert_eq!(seen(&[(Short5m, 20), (Long1h, 10)]).now(0, 20, HOUR), Some(Long1h), "heard the other way round");
        assert_eq!(seen(&[(Long1h, 20), (Long1h, 10)]).long_at, Some(20), "a late older one");
    }

    #[test]
    fn the_trigger_is_the_lead_before_expiry_and_never_at_once() {
        assert_eq!(pre_expiry_trigger_ms(300_000, 30_000), 270_000, "4m30s into a 5m cache");
        assert_eq!(pre_expiry_trigger_ms(LONG_CACHE_TTL_MS, 30_000), 3_570_000, "59m30s into a 1h cache");
        assert_eq!(pre_expiry_trigger_ms(20_000, 30_000), 1, "a lead past the lifetime: at once, never before");
    }

    #[test]
    fn off_never_compacts_idle_compacts_any_idle_and_waiting_only_waiting_ones() {
        assert!(!pre_expiry_compact_due(&check(Mode::Off)));
        assert!(pre_expiry_compact_due(&check(Mode::Idle)));
        assert!(!pre_expiry_compact_due(&check(Mode::Waiting)), "plain idle is not waiting");
        let waiting = PreExpiryCheck { waiting: true, ..check(Mode::Waiting) };
        assert!(pre_expiry_compact_due(&waiting));
        assert!(pre_expiry_compact_due(&PreExpiryCheck { waiting: true, ..check(Mode::Idle) }), "idle includes waiting");
    }

    #[test]
    fn only_an_idle_thread_not_settled_inside_its_warm_window_is_compacted() {
        for state in [ThreadState::Archived, ThreadState::Running, ThreadState::Queued, ThreadState::Parked] {
            assert!(!pre_expiry_compact_due(&PreExpiryCheck { state, ..check(Mode::Idle) }), "{state:?}");
        }
        assert!(pre_expiry_compact_due(&PreExpiryCheck { state: ThreadState::Asleep, ..check(Mode::Idle) }));
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { idle_ms: 269_999, ..check(Mode::Idle) }), "never early");
        assert!(pre_expiry_compact_due(&PreExpiryCheck { idle_ms: 299_999, ..check(Mode::Idle) }));
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { idle_ms: 300_000, ..check(Mode::Idle) }), "never once it expired");
        let again = PreExpiryCheck { idle_ms: 316_000, again: true, ..check(Mode::Idle) };
        assert!(pre_expiry_compact_due(&again), "but for one run again");
        for left in [
            PreExpiryCheck { mode: Mode::Off, ..again },
            PreExpiryCheck { state: ThreadState::Archived, ..again },
            PreExpiryCheck { queued_empty: false, ..again },
            PreExpiryCheck { in_flight: true, ..again },
            PreExpiryCheck { compacted_after: Some(1_000), ..again },
            PreExpiryCheck { cache_readable: false, ..again },
        ] {
            assert!(!pre_expiry_compact_due(&left), "{left:?}");
        }
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { queued_empty: false, ..check(Mode::Idle) }));
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { holds_work: true, ..check(Mode::Idle) }));
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { in_flight: true, ..check(Mode::Idle) }));
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { last_turn_at: None, ..check(Mode::Idle) }), "never ran");
    }

    #[test]
    fn once_for_each_turn_over_its_floor_and_only_compacting_auto() {
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { compacted_after: Some(1_000), ..check(Mode::Idle) }), "never twice for a turn");
        assert!(pre_expiry_compact_due(&PreExpiryCheck { compacted_after: Some(500), ..check(Mode::Idle) }), "a later turn is compacted again");
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { used: Some(29_999), ..check(Mode::Idle) }));
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { used: None, ..check(Mode::Idle) }));
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { compact: Compact::Never, ..check(Mode::Idle) }));
        assert!(!pre_expiry_compact_due(&PreExpiryCheck { compact: Compact::Ask, ..check(Mode::Idle) }));
    }
}
