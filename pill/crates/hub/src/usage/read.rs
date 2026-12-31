//! The read path: the usage dashboard, from the rollups alone.
//!
//! A read never touches the events or a transcript. It is one primary-key
//! range scan of the grain the window needs (hours for 24 h, days for 7 to
//! 90 days, weeks for all time), folded into dense per-bucket arrays and
//! valued at read time from the price book, on a read-only connection of its
//! own so it never waits on the writer. Its cost grows with buckets times
//! the key combinations active in them, never with turns or bytes. A reply
//! is kept, keyed by its window's bucket bounds, time zone, grouping,
//! filter, price book (its version and the hash of every price in full:
//! rates, context tiers, peak windows) and the last event's number, until an
//! event lands.
//!
//! Two reads go to the events themselves, each over at most a few days: a
//! custom window of 72 hours or less whose ends are not whole hours (read to
//! the millisecond), and the sliding 24 hours a 24 h dashboard is reconciled
//! against. Kept to a few projects they seek each one's events
//! (`usage_event_project_at`), else they are one range scan of
//! `usage_event_at` ([`scoped::each_event`]). The diagnostics
//! readout ([`Reader::diagnostics`]) reads a frozen window of events too,
//! and says only counts, sums and closed names of it.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

use pill_proto::usage::{dim, family, ImportProgress, Tokens, UsageFilter, UsageGroup, UsageRange, UsageSets};
use pill_proto::Millis;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction};
use serde_json::{json, Map, Value as Json};

use super::ingest::{PrevPrefixMatch, RouteSwitchReason, RouterTransport, WakeCause, EVENTS_CUT, HOURS_CUT};
use super::price::{cents, is_long_context_tier, plan_catalog, standard_context_tier, value, Book, Rate, Value};
use super::scope::EventScope;
use super::zone::{day_text, week_of, week_start, Zone, DAY_MS, HOUR_MS};

#[path = "scoped.rs"]
pub(crate) mod scoped;

/// How many replies are kept.
const MEMO_MOST: usize = 32;
/// Groups drawn as their own series; the rest are "other".
const SERIES_MOST: usize = 6;
/// How long hour rollups are kept, in days: days older than this asked for
/// in another time zone come from the day rollups, flagged approximate.
pub const HOUR_KEEP_DAYS: i64 = 400;
/// Weeks of the rhythm heatmap.
const RHYTHM_WEEKS: i32 = 13;

/// What a dashboard is asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub range: UsageRange,
    pub tz: Option<String>,
    pub group_by: UsageGroup,
    pub filter: UsageFilter,
    pub now: Millis,
    /// The threads a read through the events keeps ([`EventScope`]), as the
    /// record resolved them for the caller: set, the dashboard is read from
    /// the events ([`scoped`]); none, from the rollups. A filter or split by
    /// thread or outcome with none set is read through the filter alone
    /// ([`EventScope::of_filter_alone`]).
    pub scope: Option<Arc<EventScope>>,
}

impl Ask {
    /// Whether it is read from the events: through a scope, or a filter or
    /// split by thread or outcome.
    pub fn reads_events(&self) -> bool {
        self.scope.is_some() || self.filter.has_event_filters() || self.group_by.is_event_backed()
    }

    /// The scope it is read through: its own; one of the filter alone when
    /// it names threads or outcomes or is split by one with none given;
    /// else none, read from the rollups.
    fn event_scope(&self) -> Option<Arc<EventScope>> {
        match &self.scope {
            Some(scope) => Some(scope.clone()),
            None if self.filter.has_event_filters() || self.group_by.is_event_backed() => Some(Arc::new(EventScope::of_filter_alone(&self.filter))),
            None => None,
        }
    }
}

/// What a read of what threads spent is asked for ([`Reader::thread_usage`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadAsk {
    /// The threads, each once, in the order told back.
    pub threads: Vec<String>,
    pub range: UsageRange,
    pub tz: Option<String>,
    pub now: Millis,
    /// Only usage kept under these project keys (`usage_keys`), for a thread
    /// caller; none for the member.
    pub projects: Option<HashSet<String>>,
}

/// What the reader is given beside its connection.
pub struct Context<'a> {
    pub book: &'a Book,
    pub zone: &'a Zone,
    pub importing: Vec<ImportProgress>,
    /// Bypass the kept replies (the latency bench reads cold).
    pub cold: bool,
    /// `History`, as it stood before the reader's snapshot.
    pub history_rev: u64,
    pub newest_week: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Grain {
    Hour,
    Day,
    Week,
}

impl Grain {
    fn name(self) -> &'static str {
        match self {
            Grain::Hour => "hour",
            Grain::Day => "day",
            Grain::Week => "week",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Window {
    grain: Grain,
    /// First and last bucket, inclusive.
    from: i64,
    to: i64,
    from_ms: i64,
    to_ms: i64,
    partial_last: bool,
}

impl Window {
    fn len(&self) -> usize {
        (self.to - self.from + 1).max(0) as usize
    }

    /// The window of equal length just before.
    fn prior(&self, zone: &Zone) -> Window {
        let n = self.to - self.from + 1;
        let (from, to) = (self.from - n, self.from - 1);
        let (from_ms, to_ms) = bounds_ms(self.grain, from, to, zone);
        Window { grain: self.grain, from, to, from_ms, to_ms, partial_last: false }
    }
}

fn bounds_ms(grain: Grain, from: i64, to: i64, zone: &Zone) -> (i64, i64) {
    match grain {
        Grain::Hour => (from * HOUR_MS, (to + 1) * HOUR_MS),
        Grain::Day => (zone.day_start_ms(from as i32), zone.day_start_ms(to as i32 + 1)),
        Grain::Week => (zone.day_start_ms(week_start(from as i32)), zone.day_start_ms(week_start(to as i32 + 1))),
    }
}

fn window_of(range: UsageRange, zone: &Zone, now: Millis, first_week: Option<i64>) -> Window {
    let today = zone.day(now) as i64;
    let make = |grain: Grain, from: i64, to: i64, now: Millis| {
        let (from_ms, to_ms) = bounds_ms(grain, from, to, zone);
        Window { grain, from, to, from_ms, to_ms, partial_last: to_ms > now }
    };
    match range {
        UsageRange::H24 => {
            let hour = now.div_euclid(HOUR_MS);
            make(Grain::Hour, hour - 23, hour, now)
        }
        UsageRange::D7 => make(Grain::Day, today - 6, today, now),
        UsageRange::D30 => make(Grain::Day, today - 29, today, now),
        UsageRange::D90 => make(Grain::Day, today - 89, today, now),
        UsageRange::All => {
            let this = week_of(today as i32) as i64;
            let first = first_week.unwrap_or(this).min(this).max(this - 52 * 20);
            make(Grain::Week, first, this, now)
        }
        UsageRange::Custom { from, to } => {
            // Held to what a window can be: 1970 to 2200, twenty years at
            // most, so no bound overflows a day's number or makes a vast
            // window.
            let (from, to) = custom_bounds(from, to);
            let span = to - from;
            if span <= 72 * HOUR_MS {
                make(Grain::Hour, from.div_euclid(HOUR_MS), (to - 1).div_euclid(HOUR_MS), now)
            } else if span <= HOUR_KEEP_DAYS * DAY_MS {
                make(Grain::Day, zone.day(from) as i64, zone.day(to - 1) as i64, now)
            } else {
                make(Grain::Week, week_of(zone.day(from)) as i64, week_of(zone.day(to - 1)) as i64, now)
            }
        }
    }
}

/// The earliest and latest instant a custom window may name.
const CUSTOM_FIRST_MS: i64 = 0;
const CUSTOM_LAST_MS: i64 = 7_258_118_400_000; // 2200-01-01
/// The longest custom window.
const CUSTOM_MOST_MS: i64 = 20 * 366 * DAY_MS;

/// A custom window's bounds, held to those.
fn custom_bounds(from: Millis, to: Millis) -> (Millis, Millis) {
    let from = from.clamp(CUSTOM_FIRST_MS, CUSTOM_LAST_MS - 1);
    let to = to.clamp(from + 1, CUSTOM_LAST_MS);
    (from, to.min(from + CUSTOM_MOST_MS))
}

/// One rollup row as it is folded: its bucket's index in the window, the
/// day its price is read for, its keys and sums.
#[derive(Clone, Copy, Debug)]
struct Row {
    idx: usize,
    day: i32,
    model: u32,
    harness: u32,
    role: u32,
    project: u32,
    tier: u8,
    provider: u32,
    events: u64,
    tokens: Tokens,
    gen_ms: u64,
    /// An event's thread and the outcome it is told under, by the read's own
    /// numbering ([`scoped::Names`]): 0 for a rollup row.
    thread: u32,
    outcome: u32,
}

impl Row {
    fn key(&self, kind: u8) -> u32 {
        match kind {
            dim::MODEL => self.model,
            dim::PROVIDER => self.provider,
            dim::HARNESS => self.harness,
            dim::ROLE => self.role,
            THREAD => self.thread,
            OUTCOME => self.outcome,
            _ => self.project,
        }
    }
}

/// The kinds a read through the events splits by beside the dims': a
/// thread, an outcome. Numbered by the reply alone, never in `usage_dim`.
const THREAD: u8 = 7;
const OUTCOME: u8 = 8;
// Past every kind `usage_dim` numbers, so a kind added there never reads
// as a thread or an outcome.
const _: () = assert!(THREAD > dim::ACCOUNT && OUTCOME > THREAD);

fn group_kind(group: UsageGroup) -> u8 {
    match group {
        UsageGroup::Model => dim::MODEL,
        UsageGroup::Provider => dim::PROVIDER,
        UsageGroup::Harness => dim::HARNESS,
        UsageGroup::Role => dim::ROLE,
        UsageGroup::Project => dim::PROJECT,
        UsageGroup::Thread => THREAD,
        UsageGroup::Outcome => OUTCOME,
    }
}

/// A fast hasher for the small integer keys a fold sums by (dim ids, days).
#[derive(Clone, Copy, Default)]
struct Fx(u64);

impl std::hash::Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0.rotate_left(5) ^ *b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(n as u64);
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64);
    }
    fn write_i32(&mut self, n: i32) {
        self.write_u64(n as u32 as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type FxMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Fx>>;

const KINDS: [u8; 5] = [dim::MODEL, dim::PROVIDER, dim::HARNESS, dim::ROLE, dim::PROJECT];
/// The kinds a read through the events sums beside [`KINDS`].
const EVENT_KINDS: [u8; 2] = [THREAD, OUTCOME];

/// Where a kind's sums are in [`Fold::by`].
fn kind_at(kind: u8) -> usize {
    match kind {
        THREAD => 5,
        OUTCOME => 6,
        kind => (kind as usize).saturating_sub(1).min(4),
    }
}

fn kind_name(kind: u8) -> &'static str {
    match kind {
        dim::MODEL => "model",
        dim::PROVIDER => "provider",
        dim::HARNESS => "harness",
        dim::ROLE => "role",
        THREAD => "thread",
        OUTCOME => "outcome",
        _ => "project",
    }
}

/// The dims, by id.
struct Dims {
    by_id: HashMap<u32, (u8, String)>,
}

impl Dims {
    fn load(tx: &Transaction) -> rusqlite::Result<Dims> {
        let mut stmt = tx.prepare_cached("SELECT id, kind, name FROM usage_dim")?;
        let by_id = stmt.query_map([], |row| Ok((row.get::<_, u32>(0)?, (row.get::<_, u8>(1)?, row.get::<_, String>(2)?))))?.collect::<rusqlite::Result<_>>()?;
        Ok(Dims { by_id })
    }

    fn name(&self, id: u32) -> &str {
        self.by_id.get(&id).map(|(_, name)| name.as_str()).unwrap_or("")
    }

    fn ids(&self, kind: u8, names: &[String]) -> HashSet<u32> {
        self.by_id.iter().filter(|(_, (k, name))| *k == kind && names.iter().any(|n| n == name)).map(|(id, _)| *id).collect()
    }
}

/// The filter, by dim ids.
struct Allowed {
    include: Vec<(u8, HashSet<u32>)>,
    exclude: Vec<(u8, HashSet<u32>)>,
}

impl Allowed {
    fn of(filter: &UsageFilter, dims: &Dims) -> Allowed {
        let sets = |sets: &UsageSets| -> Vec<(u8, HashSet<u32>)> {
            [(dim::MODEL, &sets.models), (dim::PROVIDER, &sets.providers), (dim::HARNESS, &sets.harnesses), (dim::ROLE, &sets.roles), (dim::PROJECT, &sets.projects)]
                .into_iter()
                .filter(|(_, names)| !names.is_empty())
                .map(|(kind, names)| (kind, dims.ids(kind, names)))
                .collect()
        };
        Allowed { include: sets(&filter.include), exclude: sets(&filter.exclude) }
    }

    fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }

    /// Whether it keeps to, or leaves out, some of this kind.
    fn names(&self, kind: u8) -> bool {
        self.include.iter().chain(&self.exclude).any(|(named, _)| *named == kind)
    }

    /// The projects whose events may be let, sorted: those included less
    /// those left out (none left: no event is). `None` when no project is
    /// asked for, so an event of any may be.
    fn projects(&self) -> Option<Vec<u32>> {
        let (_, included) = self.include.iter().find(|(kind, _)| *kind == dim::PROJECT)?;
        let left_out = |id: &u32| self.exclude.iter().any(|(kind, ids)| *kind == dim::PROJECT && ids.contains(id));
        let mut ids: Vec<u32> = included.iter().copied().filter(|id| !left_out(id)).collect();
        ids.sort_unstable();
        Some(ids)
    }

    fn lets(&self, row: &Row) -> bool {
        self.include.iter().all(|(kind, ids)| ids.contains(&row.key(*kind))) && !self.exclude.iter().any(|(kind, ids)| ids.contains(&row.key(*kind)))
    }
}

/// Sums of one key.
#[derive(Clone, Copy, Debug, Default)]
struct Acc {
    events: u64,
    tokens: Tokens,
    gen_ms: u64,
    value: Value,
    unpriced: u64,
}

impl Acc {
    fn add(&mut self, row: &Row, priced: Option<&Value>) {
        self.events += row.events;
        self.tokens.add(&row.tokens);
        self.gen_ms += row.gen_ms;
        match priced {
            Some(v) => self.value.add(v),
            None => self.unpriced += row.tokens.total(),
        }
    }
}

/// Everything a window folds to.
#[derive(Clone)]
struct Fold {
    buckets: usize,
    group: u8,
    totals: Acc,
    /// Everything is summed; else only the totals, per-bucket sums and the
    /// rates seen (the window before, the rhythm).
    full: bool,
    /// Summed by thread and outcome too ([`EVENT_KINDS`]): a read through
    /// the events.
    scoped: bool,
    /// By kind of dim ([`kind_at`]).
    by: [FxMap<u32, Acc>; 7],
    usd: FxMap<u32, Vec<f64>>,
    tokens: FxMap<u32, Vec<f64>>,
    estimated_usd: f64,
    estimated: BTreeSet<u32>,
    seen: std::collections::HashSet<(u32, u8), std::hash::BuildHasherDefault<Fx>>,
    /// The lowest provider (its dim id, never 0) each model was folded
    /// with: a read held to what a thread sees names a model's provider
    /// from its own rows, never from usage it does not see.
    model_provider: FxMap<u32, u32>,
    /// The models with usage here whose provider cannot be told from what
    /// may be seen alone ([`scoped::Days`]): told as none, never as one some
    /// other usage was through.
    provider_untold: std::collections::HashSet<u32, std::hash::BuildHasherDefault<Fx>>,
    /// Per bucket, for the rhythm.
    bucket_events: Vec<u64>,
    bucket_usd: Vec<f64>,
    /// Usage billed above a context threshold, by model and threshold.
    crossings: Crossings,
}

/// Usage billed above one context threshold of one model: what it cost,
/// and what it would have cost below the threshold.
#[derive(Clone, Copy, Debug, Default)]
struct Crossing {
    events: u64,
    tokens: u64,
    usd: f64,
    baseline: f64,
}

type Crossings = FxMap<(u32, u64), Crossing>;

impl Fold {
    fn new(buckets: usize, group: u8) -> Fold {
        Fold {
            buckets,
            group,
            full: true,
            scoped: false,
            totals: Acc::default(),
            by: Default::default(),
            usd: FxMap::default(),
            tokens: FxMap::default(),
            estimated_usd: 0.0,
            estimated: BTreeSet::new(),
            seen: Default::default(),
            model_provider: FxMap::default(),
            provider_untold: Default::default(),
            bucket_events: vec![0; buckets],
            bucket_usd: vec![0.0; buckets],
            crossings: FxMap::default(),
        }
    }

    fn sums_only(buckets: usize, group: u8) -> Fold {
        Fold { full: false, ..Fold::new(buckets, group) }
    }
}

/// Values rows, one rate lookup per model, tier and day.
struct Pricer<'a> {
    book: &'a Book,
    dims: &'a Dims,
    rates: FxMap<(u32, u8, i32), Option<Rate>>,
    estimated: FxMap<u32, bool>,
    rated: FxMap<u32, Option<String>>,
    /// A long-context tier's threshold and the rate below it, by model,
    /// tier and day.
    cliffs: FxMap<(u32, u8, i32), Cliff>,
}

/// A long-context tier's threshold and the rate below it, where the book
/// has them.
type Cliff = Option<(u64, Option<Rate>)>;

impl<'a> Pricer<'a> {
    fn new(book: &'a Book, dims: &'a Dims) -> Pricer<'a> {
        Pricer { book, dims, rates: FxMap::default(), estimated: FxMap::default(), rated: FxMap::default(), cliffs: FxMap::default() }
    }

    fn value(&mut self, row: &Row) -> Option<Value> {
        let (book, dims) = (self.book, self.dims);
        let key = (row.model, row.tier, row.day);
        let rate = match self.rates.get(&key) {
            Some(rate) => *rate,
            None => {
                let rated = self.rated.entry(row.model).or_insert_with(|| book.rated_id(dims.name(row.model)));
                let rate = rated.as_deref().and_then(|id| book.rate(id, row.tier, row.day));
                self.rates.insert(key, rate);
                rate
            }
        };
        rate.map(|rate| value(&row.tokens, &rate))
    }

    /// For a row billed above a context threshold: the threshold, and what
    /// its tokens would have cost below it (what they cost, where the book
    /// has no rate below it). None for any other row.
    fn cliff(&mut self, row: &Row, usd: f64) -> Option<(u64, f64)> {
        if !is_long_context_tier(row.tier) {
            return None;
        }
        let (book, dims) = (self.book, self.dims);
        let key = (row.model, row.tier, row.day);
        let cliff = match self.cliffs.get(&key) {
            Some(cliff) => *cliff,
            None => {
                let rated = self.rated.entry(row.model).or_insert_with(|| book.rated_id(dims.name(row.model))).clone();
                let cliff = rated.and_then(|id| book.context_tier_threshold(&id, row.tier, row.day).map(|threshold| (threshold, book.rate(&id, standard_context_tier(row.tier), row.day))));
                self.cliffs.insert(key, cliff);
                cliff
            }
        };
        cliff.map(|(threshold, below)| (threshold, below.map_or(usd, |rate| value(&row.tokens, &rate).total())))
    }

    fn estimated(&mut self, model: u32) -> bool {
        let (book, dims) = (self.book, self.dims);
        *self.estimated.entry(model).or_insert_with(|| book.resolve(dims.name(model)).estimated_as.is_some())
    }
}

fn fold_row(fold: &mut Fold, pricer: &mut Pricer, row: &Row) {
    if row.idx >= fold.buckets {
        return;
    }
    let priced = pricer.value(row);
    fold.totals.add(row, priced.as_ref());
    fold.seen.insert((row.model, row.tier));
    if row.provider != 0 {
        fold.model_provider.entry(row.model).and_modify(|least| *least = (*least).min(row.provider)).or_insert(row.provider);
    }
    if !fold.full {
        let usd = priced.map(|v| v.total()).unwrap_or(0.0);
        fold.bucket_events[row.idx] += row.events;
        fold.bucket_usd[row.idx] += usd;
        return;
    }
    for kind in KINDS {
        fold.by[kind_at(kind)].entry(row.key(kind)).or_default().add(row, priced.as_ref());
    }
    if fold.scoped {
        for kind in EVENT_KINDS {
            fold.by[kind_at(kind)].entry(row.key(kind)).or_default().add(row, priced.as_ref());
        }
    }
    let usd = priced.map(|v| v.total()).unwrap_or(0.0);
    if priced.is_some() {
        add_crossing(&mut fold.crossings, pricer, row, usd);
    }
    if priced.is_some() && pricer.estimated(row.model) {
        fold.estimated_usd += usd;
        fold.estimated.insert(row.model);
    }
    let key = row.key(fold.group);
    let buckets = fold.buckets;
    fold.usd.entry(key).or_insert_with(|| vec![0.0; buckets])[row.idx] += usd;
    fold.tokens.entry(key).or_insert_with(|| vec![0.0; buckets])[row.idx] += row.tokens.total() as f64;
    fold.bucket_events[row.idx] += row.events;
    fold.bucket_usd[row.idx] += usd;
}

/// Adds a priced row billed above a context threshold to `crossings`.
fn add_crossing(crossings: &mut Crossings, pricer: &mut Pricer, row: &Row, usd: f64) {
    if let Some((threshold, baseline)) = pricer.cliff(row, usd) {
        let at = crossings.entry((row.model, threshold)).or_default();
        at.events += row.events;
        at.tokens += row.tokens.total();
        at.usd += usd;
        at.baseline += baseline;
    }
}

/// `tierCrossings`: the usage billed above each model's context threshold,
/// dearest first.
fn crossings_json(crossings: &Crossings, dims: &Dims) -> Vec<Json> {
    let mut rows: Vec<(&(u32, u64), &Crossing)> = crossings.iter().collect();
    rows.sort_by(|a, b| b.1.usd.total_cmp(&a.1.usd).then(b.1.events.cmp(&a.1.events)).then(dims.name(a.0 .0).cmp(dims.name(b.0 .0))).then(a.0.cmp(b.0)));
    rows.iter()
        .map(|((model, threshold), c)| {
            let multiplier = if c.baseline > 0.0 { (c.usd / c.baseline * 100.0).round() / 100.0 } else { 1.0 };
            json!({
                "model": model,
                "name": dims.name(*model),
                "thresholdTokens": threshold,
                "events": c.events,
                "tokens": c.tokens,
                "usd": cents(c.usd),
                "baselineUsd": cents(c.baseline),
                "cliffExtraUsd": cents(c.usd - c.baseline),
                "multiplier": multiplier,
            })
        })
        .collect()
}

/// The instant before which events were cut ([`EVENTS_CUT`]), as a read
/// sees it: none cut, the earliest instant.
fn events_cut(tx: &Transaction) -> rusqlite::Result<i64> {
    meta_i64(tx, EVENTS_CUT)
}

/// A number `usage_meta` keeps: none kept, the least there is.
fn meta_i64(tx: &Transaction, key: &str) -> rusqlite::Result<i64> {
    Ok(tx.query_row("SELECT value FROM usage_meta WHERE key = ?1", [key], |row| row.get::<_, String>(0)).optional()?.and_then(|v| v.parse().ok()).unwrap_or(i64::MIN))
}

/// The events `allowed` lets from `from` to before `to`, each a row of one
/// event in the order of [`COLUMNS`] with its instant as its bucket, priced
/// at the UTC day it is in, as the hour rollups are read.
fn scan_events(tx: &Transaction, from: i64, to: i64, allowed: &Allowed, f: &mut dyn FnMut(i64, Row)) -> rusqlite::Result<()> {
    scoped::each_event(tx, &[(from, to)], allowed.projects().as_deref(), &mut |row| {
        let (at_ms, mut row) = raw_row(row)?;
        if allowed.lets(&row) {
            row.day = at_ms.div_euclid(DAY_MS) as i32;
            f(at_ms, row);
        }
        Ok(())
    })
}

/// A custom window read from the events to the millisecond: 72 hours or
/// less, an end not on a whole hour, and every event of it still kept.
fn exact_custom(range: UsageRange, events_cut: i64) -> Option<(i64, i64)> {
    let UsageRange::Custom { from, to } = range else { return None };
    let (from, to) = custom_bounds(from, to);
    (to - from <= 72 * HOUR_MS && (from.rem_euclid(HOUR_MS) != 0 || to.rem_euclid(HOUR_MS) != 0) && from >= events_cut).then_some((from, to))
}

const COLUMNS: &str = "bucket, model, harness, role, project, tier, provider, events, input, output, reasoning, cache_read, cache_write_short, cache_write_long, gen_ms";

/// Hour rows summed into the local day they begin on, `?3` the zone's
/// offset in milliseconds, in the order of [`COLUMNS`].
const HOURS_BY_DAY: &str = "(bucket * 3600000 + ?3) / 86400000, model, harness, role, project, tier, MIN(provider), SUM(events), SUM(input), SUM(output), SUM(reasoning), \
     SUM(cache_read), SUM(cache_write_short), SUM(cache_write_long), SUM(gen_ms)";

/// The runs of hours from `first` to `last` in which `zone` keeps one
/// offset: (first hour, last hour, offset in ms). Hours before 1970 are
/// left out (the division is a floor only for instants after it).
fn offset_runs(zone: &Zone, first: i64, last: i64) -> Vec<(i64, i64, i64)> {
    let mut runs: Vec<(i64, i64, i64)> = Vec::new();
    for hour in first.max(1)..=last {
        let offset = zone.offset_ms(hour * HOUR_MS);
        match runs.last_mut() {
            Some(run) if run.2 == offset && run.1 + 1 == hour => run.1 = hour,
            _ => runs.push((hour, hour, offset)),
        }
    }
    runs.retain(|run| run.0 * HOUR_MS + run.2 >= 0);
    runs
}

/// The hours between local day `b`'s midnight in `zone` and the hub's day
/// `b`'s: (1, first, last) where the local day begins first, (-1, ...)
/// where the hub's does. None where either is not a whole hour, or where
/// the hub's day `b` was kept in an older zone (before the frontier).
fn fringe(zone: &Zone, hub: &Zone, frontier: (i64, i64), b: i64) -> Option<(i64, i64, i64)> {
    let (local, kept) = (zone.day_start_ms(b as i32), hub.day_start_ms(b as i32));
    if b <= frontier.1 || kept < frontier.0 || local.rem_euclid(HOUR_MS) != 0 || kept.rem_euclid(HOUR_MS) != 0 {
        return None;
    }
    Some(if local <= kept { (1, local / HOUR_MS, kept / HOUR_MS - 1) } else { (-1, kept / HOUR_MS, local / HOUR_MS - 1) })
}

/// Local days `from..=to` (between `from_ms` and `to_ms`) from the hours,
/// summed by day and key in SQL, placed from day `first`.
#[allow(clippy::too_many_arguments)]
fn days_from_hours(tx: &Transaction, from: i64, to: i64, from_ms: i64, to_ms: i64, zone: &Zone, first: i64, f: &mut dyn FnMut(Row)) -> rusqlite::Result<()> {
    let (first_hour, last_hour) = (from_ms.div_euclid(HOUR_MS), (to_ms - 1).div_euclid(HOUR_MS));
    // A row per key and day, as from the days, not one per hour: over each
    // run of hours the zone keeps one offset in.
    let mut stmt = tx.prepare_cached(&format!("SELECT {HOURS_BY_DAY} FROM usage_rollup_hour WHERE bucket BETWEEN ?1 AND ?2 GROUP BY 1, model, harness, role, project, tier"))?;
    for (lo, hi, offset) in offset_runs(zone, first_hour, last_hour) {
        let rows = stmt.query_map(params![lo, hi, offset], raw_row)?;
        for row in rows {
            let (day, mut row) = row?;
            if day < from || day > to {
                continue;
            }
            row.idx = (day - first) as usize;
            row.day = day as i32;
            f(row);
        }
    }
    Ok(())
}

/// The hour rows `lo..=hi`.
fn fringe_rows(tx: &Transaction, lo: i64, hi: i64) -> rusqlite::Result<Vec<Row>> {
    let mut stmt = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM usage_rollup_hour WHERE bucket BETWEEN ?1 AND ?2"))?;
    let rows = stmt.query_map(params![lo, hi], raw_row)?;
    rows.map(|row| row.map(|(_, row)| row)).collect()
}

fn key_of(row: &Row) -> (u32, u32, u32, u32, u8) {
    (row.model, row.harness, row.role, row.project, row.tier)
}

/// Adds a row's sums, `sign` times, to `sums`: events, the six token
/// counts, then generation time.
fn add_signed(sums: &mut [i64; 8], row: &Row, sign: i64) {
    let t = &row.tokens;
    for (sum, n) in sums.iter_mut().zip([row.events, t.input, t.output, t.reasoning, t.cache_read, t.cache_write_short, t.cache_write_long, row.gen_ms]) {
        *sum += sign * n as i64;
    }
}

/// Netted sums as day `day`'s row, placed from day `first`; none when
/// nothing is left.
fn netted(key: (u32, u32, u32, u32, u8), provider: u32, sums: [i64; 8], day: i64, first: i64) -> Option<Row> {
    let [events, input, output, reasoning, cache_read, cache_write_short, cache_write_long, gen_ms] = sums.map(|n| n.max(0) as u64);
    let tokens = Tokens { input, output, reasoning, cache_read, cache_write_short, cache_write_long };
    (events > 0 || gen_ms > 0 || tokens.total() > 0).then_some(Row { idx: (day - first) as usize, day: day as i32, model: key.0, harness: key.1, role: key.2, project: key.3, tier: key.4, provider, events, tokens, gen_ms, thread: 0, outcome: 0 })
}

/// Sums by local day and key that may be taken from as well as added to,
/// told once netted: a day's rows are priced once, at the day's rates.
#[derive(Default)]
struct Signed {
    #[allow(clippy::type_complexity)]
    sums: FxMap<(i32, u32, u32, u32, u32, u8), (u32, [i64; 8])>,
}

impl Signed {
    fn add(&mut self, day: i64, row: &Row, sign: i64) {
        let (provider, sums) = self.sums.entry((day as i32, row.model, row.harness, row.role, row.project, row.tier)).or_insert((row.provider, [0; 8]));
        if sign > 0 {
            *provider = row.provider;
        }
        add_signed(sums, row, sign);
    }

    fn day_rows(&mut self, tx: &Transaction, from: i64, to: i64) -> rusqlite::Result<()> {
        let mut stmt = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM usage_rollup_day WHERE bucket BETWEEN ?1 AND ?2"))?;
        for row in stmt.query_map(params![from, to], raw_row)? {
            let (day, row) = row?;
            self.add(day, &row, 1);
        }
        Ok(())
    }

    /// The hour rows `lo..=hi`, each given to `place` with a way to add it
    /// to a day with a sign.
    fn hours(&mut self, tx: &Transaction, lo: i64, hi: i64, mut place: impl FnMut(&mut dyn FnMut(i64, &Row, i64), &Row)) -> rusqlite::Result<()> {
        let mut stmt = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM usage_rollup_hour WHERE bucket BETWEEN ?1 AND ?2"))?;
        for row in stmt.query_map(params![lo, hi], raw_row)? {
            let (_, row) = row?;
            place(&mut |day, row, sign| self.add(day, row, sign), &row);
        }
        Ok(())
    }

    /// Each netted sum as a row, placed from day `first`.
    fn emit(self, first: i64, f: &mut dyn FnMut(Row)) {
        for ((day, model, harness, role, project, tier), (provider, sums)) in self.sums {
            if let Some(row) = netted((model, harness, role, project, tier), provider, sums, day as i64, first) {
                f(row);
            }
        }
    }
}

/// Day rows summed by day, model and tier alone: what a sums-only fold with
/// no filter needs (the rhythm).
const DAY_SUMS: &str = "SELECT bucket, model, 0, 0, 0, tier, MIN(provider), SUM(events), SUM(input), SUM(output), SUM(reasoning), \
     SUM(cache_read), SUM(cache_write_short), SUM(cache_write_long), SUM(gen_ms) \
     FROM usage_rollup_day WHERE bucket BETWEEN ?1 AND ?2 GROUP BY bucket, model, tier";

fn raw_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, Row)> {
    // Read by reference: every column is an integer, and the typed getters'
    // checks cost more than the rest of a row's fold.
    let n = |i: usize| -> rusqlite::Result<i64> { Ok(row.get_ref(i)?.as_i64().unwrap_or(0)) };
    let u = |i: usize| -> rusqlite::Result<u64> { Ok(n(i)?.max(0) as u64) };
    Ok((
        n(0)?,
        Row {
            idx: 0,
            day: 0,
            model: n(1)? as u32,
            harness: n(2)? as u32,
            role: n(3)? as u32,
            project: n(4)? as u32,
            tier: n(5)? as u8,
            provider: n(6)? as u32,
            events: u(7)?,
            tokens: Tokens { input: u(8)?, output: u(9)?, reasoning: u(10)?, cache_read: u(11)?, cache_write_short: u(12)?, cache_write_long: u(13)? },
            gen_ms: u(14)?,
            thread: 0,
            outcome: 0,
        },
    ))
}

/// Reads a window's rollup rows, each placed in its bucket, and says
/// whether the placing is approximate.
#[allow(clippy::too_many_arguments)]
fn scan(tx: &Transaction, window: &Window, zone: &Zone, hub: &Zone, book: &Book, dims: &Dims, now: Millis, f: &mut dyn FnMut(Row)) -> rusqlite::Result<bool> {
    scan_keeping(tx, window, zone, hub, book, dims, now, f, None)
}

/// The hub's own day rows a read in another zone read on its way, each on
/// its day: days `from..=to`, for the rhythm, which is in the hub's zone.
struct HubDays {
    rows: Vec<Row>,
    from: i64,
    to: i64,
}

/// [`scan`], keeping the hub's day rows it reads in `keep`.
#[allow(clippy::too_many_arguments)]
fn scan_keeping(tx: &Transaction, window: &Window, zone: &Zone, hub: &Zone, book: &Book, dims: &Dims, now: Millis, f: &mut dyn FnMut(Row), keep: Option<&mut HubDays>) -> rusqlite::Result<bool> {
    let mut approx = false;
    let same_zone = zone.name() == hub.name();
    match window.grain {
        Grain::Hour => {
            let mut stmt = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM usage_rollup_hour WHERE bucket BETWEEN ?1 AND ?2"))?;
            let rows = stmt.query_map(params![window.from, window.to], raw_row)?;
            for row in rows {
                let (bucket, mut row) = row?;
                row.idx = (bucket - window.from) as usize;
                row.day = (bucket * HOUR_MS).div_euclid(DAY_MS) as i32;
                f(row);
            }
        }
        Grain::Day => {
            let oldest_hour = now.div_euclid(HOUR_MS) - HOUR_KEEP_DAYS * 24;
            let first_hour = window.from_ms.div_euclid(HOUR_MS);
            if same_zone || first_hour < oldest_hour {
                approx |= !same_zone;
                let mut stmt = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM usage_rollup_day WHERE bucket BETWEEN ?1 AND ?2"))?;
                let rows = stmt.query_map(params![window.from, window.to], raw_row)?;
                for row in rows {
                    let (bucket, mut row) = row?;
                    row.idx = (bucket - window.from) as usize;
                    row.day = bucket as i32;
                    f(row);
                }
            } else {
                // Another zone than the rollups' days: exact where the
                // zone's offsets are whole hours.
                approx |= !zone.whole_hours_at(window.from_ms) || !zone.whole_hours_at(window.to_ms);
                let frontier = super::ingest::frontier(tx)?;
                // The days from `moved` on are the hub's days with the hours
                // between the two zones' midnights moved across; the days
                // before it (kept in an older zone, or met at a half hour)
                // are read from the hours.
                let mut boundary = window.to + 1;
                while boundary >= window.from && fringe(zone, hub, frontier, boundary).is_some() {
                    boundary -= 1;
                }
                let moved = if boundary < window.from { window.from } else { boundary + 1 };
                if moved > window.from {
                    let to = (moved - 1).min(window.to);
                    let to_ms = if moved <= window.to { zone.day_start_ms(moved as i32) } else { window.to_ms };
                    days_from_hours(tx, window.from, to, window.from_ms, to_ms, zone, window.from, f)?;
                }
                if moved <= window.to {
                    // The hours at each boundary.
                    let mut fringes = Vec::with_capacity((window.to + 2 - moved) as usize);
                    for boundary in moved..=window.to + 1 {
                        fringes.push(match fringe(zone, hub, frontier, boundary) {
                            Some((sign, lo, hi)) => (sign, fringe_rows(tx, lo, hi)?),
                            None => (0, Vec::new()),
                        });
                    }
                    let mut rows = Vec::with_capacity(4096);
                    let mut stmt = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM usage_rollup_day WHERE bucket BETWEEN ?1 AND ?2"))?;
                    for row in stmt.query_map(params![moved, window.to], raw_row)? {
                        let (day, mut row) = row?;
                        row.day = day as i32;
                        rows.push(row);
                    }
                    // Local day d: the hub's day d, the hours at boundary d
                    // with their sign, those at d + 1 against it, netted by
                    // key before the day is told.
                    let mut at = 0;
                    #[allow(clippy::type_complexity)]
                    let mut moved_in: FxMap<(u32, u32, u32, u32, u8), (u32, [i64; 8])> = FxMap::default();
                    for day in moved..=window.to {
                        moved_in.clear();
                        let (start, end) = (&fringes[(day - moved) as usize], &fringes[(day + 1 - moved) as usize]);
                        for (sign, hours) in [(start.0, &start.1), (-end.0, &end.1)] {
                            for row in hours {
                                let (provider, sums) = moved_in.entry(key_of(row)).or_insert((row.provider, [0; 8]));
                                if sign > 0 {
                                    *provider = row.provider;
                                }
                                add_signed(sums, row, sign);
                            }
                        }
                        while at < rows.len() && rows[at].day as i64 == day {
                            let mut row = rows[at];
                            at += 1;
                            row.idx = (day - window.from) as usize;
                            match moved_in.remove(&key_of(&row)) {
                                None => f(row),
                                Some((_, mut sums)) => {
                                    add_signed(&mut sums, &row, 1);
                                    if let Some(row) = netted(key_of(&row), row.provider, sums, day, window.from) {
                                        f(row);
                                    }
                                }
                            }
                        }
                        for (key, (provider, sums)) in moved_in.drain() {
                            if let Some(row) = netted(key, provider, sums, day, window.from) {
                                f(row);
                            }
                        }
                    }
                    if let Some(keep) = keep {
                        (keep.from, keep.to, keep.rows) = (moved, window.to, rows);
                    }
                }
            }
        }
        Grain::Week => {
            approx |= !same_zone;
            scan_weeks(tx, window, window.from, window.to, book, dims, f)?;
        }
    }
    Ok(approx)
}

/// Totals only, for the window before: in the rollups' own zone the whole
/// weeks come from the week rows and only the days at either end from the
/// days, all into the first bucket.
#[allow(clippy::too_many_arguments)]
fn scan_totals(tx: &Transaction, window: &Window, zone: &Zone, hub: &Zone, book: &Book, dims: &Dims, now: Millis, f: &mut dyn FnMut(Row)) -> rusqlite::Result<bool> {
    let first = week_of(window.from as i32) + i32::from(week_start(week_of(window.from as i32)) as i64 != window.from);
    let last = week_of(window.to as i32) - i32::from(week_start(week_of(window.to as i32)) as i64 + 6 != window.to);
    if window.grain == Grain::Day && zone.name() != hub.name() {
        // The hub's days over the same day numbers, with the hours between
        // the two zones' midnights at either end moved across: the days at
        // the ends are netted, the ones between read as the hub's.
        let frontier = super::ingest::frontier(tx)?;
        if let (Some(start), Some(end)) = (fringe(zone, hub, frontier, window.from), fringe(zone, hub, frontier, window.to + 1)) {
            let mut ends = Signed::default();
            ends.day_rows(tx, window.from, window.from)?;
            if window.to > window.from {
                ends.day_rows(tx, window.to, window.to)?;
            }
            for (sign, lo, hi, day) in [(start.0, start.1, start.2, window.from), (-end.0, end.1, end.2, window.to)] {
                ends.hours(tx, lo, hi, |add, row| add(day, row, sign))?;
            }
            ends.emit(window.from, &mut |mut row| {
                row.idx = 0;
                f(row)
            });
            if window.to - window.from >= 2 {
                let between = Window { grain: Grain::Day, from: window.from + 1, to: window.to - 1, from_ms: hub.day_start_ms(window.from as i32 + 1), to_ms: hub.day_start_ms(window.to as i32), partial_last: false };
                scan_totals(tx, &between, hub, hub, book, dims, now, f)?;
            }
            // Past the hours kept, the ends are the hub's days as they are.
            let oldest_hour = now.div_euclid(HOUR_MS) - HOUR_KEEP_DAYS * 24;
            return Ok(start.1.min(end.1) < oldest_hour);
        }
    }
    if window.grain != Grain::Day || zone.name() != hub.name() || first > last {
        return scan(tx, window, zone, hub, book, dims, now, &mut |mut row| {
            row.idx = 0;
            f(row)
        });
    }
    let days = |from: i64, to: i64| Window { grain: Grain::Day, from, to, from_ms: zone.day_start_ms(from as i32), to_ms: zone.day_start_ms(to as i32 + 1), partial_last: false };
    let mut approx = false;
    let mut at_first = |mut row: Row| {
        row.idx = 0;
        f(row)
    };
    let (monday, sunday) = (week_start(first) as i64, week_start(last) as i64 + 6);
    if window.from < monday {
        approx |= scan(tx, &days(window.from, monday - 1), zone, hub, book, dims, now, &mut at_first)?;
    }
    let weeks = Window { grain: Grain::Week, from: first as i64, to: last as i64, from_ms: zone.day_start_ms(monday as i32), to_ms: zone.day_start_ms(sunday as i32 + 1), partial_last: false };
    scan_weeks(tx, &weeks, weeks.from, weeks.to, book, dims, &mut at_first)?;
    if sunday < window.to {
        approx |= scan(tx, &days(sunday + 1, window.to), zone, hub, book, dims, now, &mut at_first)?;
    }
    Ok(approx)
}

/// Week rows from week `lo` to `hi`, placed in `window`'s buckets. Weeks
/// in which a model's rate for a tier changes are read by day, so each day
/// is valued at its own rate.
#[allow(clippy::too_many_arguments)]
fn scan_weeks(tx: &Transaction, window: &Window, lo: i64, hi: i64, book: &Book, dims: &Dims, f: &mut dyn FnMut(Row)) -> rusqlite::Result<()> {
    let mut split: HashSet<(i64, u32, u8)> = HashSet::new();
    let mut changes: FxMap<(u32, u8), Vec<i32>> = FxMap::default();
    {
        let mut stmt = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM usage_rollup_week WHERE bucket BETWEEN ?1 AND ?2"))?;
        let rows = stmt.query_map(params![lo, hi], raw_row)?;
        for row in rows {
            let (bucket, mut row) = row?;
            let monday = week_start(bucket as i32);
            let days = changes.entry((row.model, row.tier)).or_insert_with(|| book.change_days(dims.name(row.model), row.tier));
            if days.iter().any(|d| *d > monday && *d <= monday + 6) {
                split.insert((bucket, row.model, row.tier));
                continue;
            }
            row.idx = (bucket - window.from) as usize;
            row.day = monday;
            f(row);
        }
    }
    if !split.is_empty() {
        let mut stmt = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM usage_rollup_day WHERE bucket BETWEEN ?1 AND ?2 AND model = ?3 AND tier = ?4"))?;
        for (week, model, tier) in &split {
            let monday = week_start(*week as i32) as i64;
            let rows = stmt.query_map(params![monday, monday + 6, model, tier], raw_row)?;
            for row in rows {
                let (bucket, mut row) = row?;
                row.idx = (*week - window.from) as usize;
                row.day = bucket as i32;
                f(row);
            }
        }
    }
    Ok(())
}

/// A fold of the weeks before the newest, kept between asks: they change
/// only when an event lands in one of them, the rollups are built again or
/// the price book changes (`History`, and the key). The weeks of "All",
/// and the window before a 30 or 90 day range.
struct Closed {
    key: String,
    rev: u64,
    /// The first week not in the fold ("All").
    upto: i64,
    fold: Fold,
}

const CLOSED_MOST: usize = 16;

/// The usage reader: its own connection, and the replies it kept.
pub struct Reader {
    conn: Connection,
    memo: VecDeque<(String, Arc<Json>)>,
    /// The last 24 h reply, kept apart: its key holds the instant asked at,
    /// which each caller's clock moves, so it would only push the other
    /// kept replies out of `memo`.
    h24_memo: Option<(String, Arc<Json>)>,
    closed: VecDeque<Closed>,
}

impl Reader {
    pub fn open(path: &Path) -> rusqlite::Result<Reader> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI)?;
        super::schema::reader_pragmas(&conn)?;
        Ok(Reader { conn, memo: VecDeque::new(), h24_memo: None, closed: VecDeque::new() })
    }

    /// The dashboard for an ask. `pin` is called once the read's snapshot
    /// is taken, with its watermark.
    pub fn dashboard(&mut self, ask: &Ask, ctx: &Context, pin: &mut dyn FnMut(u64)) -> rusqlite::Result<Arc<Json>> {
        let tx = self.conn.transaction()?;
        let watermark = tx.query_row("SELECT seq FROM sqlite_sequence WHERE name = 'usage_event'", [], |row| row.get::<_, i64>(0)).optional();
        pin(watermark.as_ref().ok().copied().flatten().unwrap_or(0).max(0) as u64);
        let watermark: u64 = watermark?.unwrap_or(0).max(0) as u64;
        let zone = ask.tz.as_deref().and_then(Zone::parse).unwrap_or_else(|| ctx.zone.clone());
        // Through threads or outcomes: from the events, all of it beginning
        // where the oldest one kept is.
        let scope = ask.event_scope();
        let first_week: Option<i64> = match (ask.range, &scope) {
            (UsageRange::All, Some(_)) => scoped::first_event_week(&tx, &zone)?,
            (UsageRange::All, None) => tx.query_row("SELECT MIN(bucket) FROM usage_rollup_week", [], |row| row.get(0))?,
            _ => None,
        };
        let window = window_of(ask.range, &zone, ask.now, first_week);
        let today = zone.day(ask.now);
        let events_cut = events_cut(&tx)?;
        let hours_cut = meta_i64(&tx, HOURS_CUT)?;
        let exact = exact_custom(ask.range, events_cut);
        // The plans are read into the dashboard too: a plan added, changed
        // or dropped is a new reply, though no usage came in.
        let plans: String = tx.query_row(
            "SELECT COALESCE(group_concat(id || ':' || name || ':' || IFNULL(provider, '') || ':' || usd_month, '|'), '') FROM (SELECT * FROM usage_plan ORDER BY id)",
            [],
            |row| row.get(0),
        )?;
        // The history's revision too: a rebuild of the rollups (a re-tier
        // after a price change) moves no watermark, and its reply is a new
        // one though the book read is the same.
        // The range asked for too (two custom windows of the same hours are
        // other replies), the instant for 24 h (its sliding day and elapsed
        // time follow it), and where the events and hours were cut (what an
        // exact read holds).
        let h24 = ask.range == UsageRange::H24;
        let now_key = if h24 { ask.now } else { ask.now.div_euclid(HOUR_MS) };
        // Through a scope, what it keeps too: the threads it was resolved
        // to and the outcome each is told under, which the record moves
        // with no new event.
        let scoped_key = scope.as_ref().map_or(String::new(), |scope| format!("|s{}", if scope.fingerprint.is_empty() { scope.digest() } else { scope.fingerprint.clone() }));
        let key = format!(
            "{:?}|{:?}|{}|{}|{:?}|{:?}|{}#{}|{}|r{}|{}|{}|c{}|h{}|{:?}|{plans}{scoped_key}",
            ask.range, window, zone.name(), ctx.zone.name(), ask.group_by, ask.filter, ctx.book.version, ctx.book.hash, watermark, ctx.history_rev, today, now_key, events_cut, hours_cut, ctx.importing
        );
        if !ctx.cold {
            let kept = if h24 { self.h24_memo.as_ref().filter(|(k, _)| *k == key) } else { self.memo.iter().find(|(k, _)| *k == key) };
            if let Some((_, kept)) = kept {
                return Ok(kept.clone());
            }
        }
        let view = Arc::new(build(&tx, ask, ctx, &zone, window, watermark, &mut self.closed, Exact { span: exact, events_cut, hours_cut }, scope.as_deref())?);
        drop(tx);
        if !ctx.cold {
            if h24 {
                self.h24_memo = Some((key, view.clone()));
            } else {
                if self.memo.len() >= MEMO_MOST {
                    self.memo.pop_front();
                }
                self.memo.push_back((key, view.clone()));
            }
        }
        Ok(view)
    }
}

fn rounded(values: &[f64]) -> Vec<Json> {
    values.iter().map(|v| json!(cents(*v))).collect()
}

fn whole(values: &[f64]) -> Vec<Json> {
    values.iter().map(|v| json!(*v as u64)).collect()
}

/// How a dashboard's window is read beside the rollups: the exact custom
/// window when it is one ([`exact_custom`]), and where the events were cut.
#[derive(Clone, Copy, Debug)]
struct Exact {
    span: Option<(i64, i64)>,
    events_cut: i64,
    /// The hour before which the hour rollups were cut ([`HOURS_CUT`]).
    hours_cut: i64,
}

/// The rhythm's first day and its window: thirteen weeks of days, Monday
/// first, in the hub's zone.
fn rhythm_of(ctx: &Context, now: Millis) -> (i32, Window) {
    let hub_today = ctx.zone.day(now);
    let rhythm_from = week_start(week_of(hub_today)) - (RHYTHM_WEEKS - 1) * 7;
    let window = Window {
        grain: Grain::Day,
        from: rhythm_from as i64,
        to: (rhythm_from + RHYTHM_WEEKS * 7 - 1) as i64,
        from_ms: ctx.zone.day_start_ms(rhythm_from),
        to_ms: ctx.zone.day_start_ms(rhythm_from + RHYTHM_WEEKS * 7),
        partial_last: true,
    };
    (rhythm_from, window)
}

#[allow(clippy::too_many_arguments)]
fn build(tx: &Transaction, ask: &Ask, ctx: &Context, zone: &Zone, window: Window, watermark: u64, closed: &mut VecDeque<Closed>, exact: Exact, scope: Option<&EventScope>) -> rusqlite::Result<Json> {
    let book = ctx.book;
    let dims = Dims::load(tx)?;
    let allowed = Allowed::of(&ask.filter, &dims);
    let group = group_kind(ask.group_by);
    let mut pricer = Pricer::new(book, &dims);
    let (rhythm_from, rhythm_window) = rhythm_of(ctx, ask.now);

    // Through a scope, every part from the events, in one pass; a split
    // alone (a scope that keeps every event) only its window, the rest as
    // the rollups have it.
    let mut events = match scope {
        Some(scope) => Some(scoped::fold_events(tx, ask, ctx, zone, &window, &rhythm_window, scope, &allowed, &mut pricer, group, exact.events_cut)?),
        None => None,
    };
    let filtered = scope.is_some_and(|scope| !scope.is_unfiltered());

    let mut fold = Fold::new(window.len(), group);
    let mut hub_days = HubDays { rows: Vec::new(), from: 1, to: 0 };
    let approx = if let Some(scoped) = events.as_mut().and_then(|e| e.fold.take()) {
        fold = scoped;
        false
    } else if let Some((from, to)) = exact.span {
        // To the millisecond, from the events, into the window's hours.
        scan_events(tx, from, to, &allowed, &mut |at_ms, mut row| {
            row.idx = (at_ms.div_euclid(HOUR_MS) - window.from) as usize;
            fold_row(&mut fold, &mut pricer, &row);
        })?;
        false
    } else if window.grain == Grain::Week {
        // The weeks before the newest from the kept fold, when it holds;
        // then the rest.
        let upto = (window.to).min(ctx.newest_week).max(window.from);
        let key = format!("{:?}|{}|{}|{:?}|{:?}|{}#{}", window, zone.name(), ctx.zone.name(), ask.group_by, ask.filter, book.version, book.hash);
        let kept = closed.iter().position(|c| c.key == key && c.rev == ctx.history_rev && c.upto <= upto);
        let from = match kept {
            Some(at) => {
                fold = closed[at].fold.clone();
                closed[at].upto
            }
            None => {
                scan_weeks(tx, &window, window.from, upto - 1, book, &dims, &mut |row| {
                    if allowed.lets(&row) {
                        fold_row(&mut fold, &mut pricer, &row);
                    }
                })?;
                closed.retain(|c| c.key != key);
                if closed.len() >= CLOSED_MOST {
                    closed.pop_front();
                }
                closed.push_back(Closed { key, rev: ctx.history_rev, upto, fold: fold.clone() });
                upto
            }
        };
        scan_weeks(tx, &window, from, window.to, book, &dims, &mut |row| {
            if allowed.lets(&row) {
                fold_row(&mut fold, &mut pricer, &row);
            }
        })?;
        zone.name() != ctx.zone.name()
    } else {
        let keep = (window.grain == Grain::Day && zone.name() != ctx.zone.name()).then_some(&mut hub_days);
        scan_keeping(tx, &window, zone, ctx.zone, book, &dims, ask.now, &mut |row| {
            if allowed.lets(&row) {
                fold_row(&mut fold, &mut pricer, &row);
            }
        }, keep)?
    };

    // The window before, for the change: of an exact window, the same span
    // just before it, exactly, while its events are kept.
    let exact_prior = exact.span.map(|(from, to)| (from - (to - from), from)).filter(|(before, _)| *before >= exact.events_cut);
    let prior = if let Some(events) = events.as_mut().filter(|_| filtered) {
        events.prior.take()
    } else if ask.range == UsageRange::All {
        None
    } else if let Some((from, to)) = exact_prior {
        let mut prior = Fold::sums_only(1, group);
        scan_events(tx, from, to, &allowed, &mut |_, row| fold_row(&mut prior, &mut pricer, &row))?;
        Some(prior)
    } else {
        let before = window.prior(zone);
        // Kept between asks, as the weeks of "All" are, where every week
        // of the hub's it touches (a day either side, for another zone) is
        // before the newest.
        let kept_too = matches!(ask.range, UsageRange::D30 | UsageRange::D90) && (week_of(before.to as i32 + 1) as i64) < ctx.newest_week;
        let key = format!("before|{:?}|{}|{}|{:?}|{:?}|{}#{}", before, zone.name(), ctx.zone.name(), ask.group_by, ask.filter, book.version, book.hash);
        match closed.iter().find(|c| kept_too && c.key == key && c.rev == ctx.history_rev) {
            Some(kept) => Some(kept.fold.clone()),
            None => {
                let mut prior = Fold::sums_only(1, group);
                scan_totals(tx, &before, zone, ctx.zone, book, &dims, ask.now, &mut |row| {
                    if allowed.lets(&row) {
                        fold_row(&mut prior, &mut pricer, &row);
                    }
                })?;
                if kept_too {
                    closed.retain(|c| c.key != key);
                    if closed.len() >= CLOSED_MOST {
                        closed.pop_front();
                    }
                    closed.push_back(Closed { key, rev: ctx.history_rev, upto: 0, fold: prior.clone() });
                }
                Some(prior)
            }
        }
    };

    // Rhythm: thirteen weeks of days, Monday first, in the hub's zone.
    let hub_today = ctx.zone.day(ask.now);
    let mut rhythm = Fold::sums_only(rhythm_window.len(), group);
    // The days the window already read, in the same zone, are taken from it;
    // only the rest are read.
    let shared = (window.grain == Grain::Day && zone.name() == ctx.zone.name()).then(|| (window.from.max(rhythm_window.from), window.to.min(rhythm_window.to))).filter(|(a, b)| a <= b);
    // In another zone, the hub's own days it read on the way.
    let kept = (hub_days.from.max(rhythm_window.from), hub_days.to.min(rhythm_window.to));
    let read_days = |from: i64, to: i64, rhythm: &mut Fold, pricer: &mut Pricer| -> rusqlite::Result<()> {
        if from > to {
            return Ok(());
        }
        let part = Window { grain: Grain::Day, from, to, from_ms: ctx.zone.day_start_ms(from as i32), to_ms: ctx.zone.day_start_ms(to as i32 + 1), partial_last: true };
        let offset = (from - rhythm_window.from) as usize;
        if allowed.is_empty() {
            // Sums alone, by day, model and tier: summed in SQL.
            let mut stmt = tx.prepare_cached(DAY_SUMS)?;
            let rows = stmt.query_map(params![part.from, part.to], raw_row)?;
            for row in rows {
                let (bucket, mut row) = row?;
                row.idx = (bucket - rhythm_window.from) as usize;
                row.day = bucket as i32;
                fold_row(rhythm, pricer, &row);
            }
            return Ok(());
        }
        scan(tx, &part, ctx.zone, ctx.zone, book, &dims, ask.now, &mut |mut row| {
            if allowed.lets(&row) {
                row.idx += offset;
                fold_row(rhythm, pricer, &row);
            }
        })?;
        Ok(())
    };
    let from_events = events.as_mut().and_then(|e| e.rhythm.take());
    // A window read from the events is never shared: its days may be cut.
    let shared = if events.is_some() { None } else { shared };
    let kept = if from_events.is_some() { (1, 0) } else { kept };
    match shared {
        _ if from_events.is_some() => rhythm = from_events.expect("read from the events"),
        Some((a, b)) => {
            for day in a..=b {
                let (from, at) = ((day - window.from) as usize, (day - rhythm_window.from) as usize);
                rhythm.bucket_usd[at] = fold.bucket_usd[from];
                rhythm.bucket_events[at] = fold.bucket_events[from];
            }
            read_days(rhythm_window.from, a - 1, &mut rhythm, &mut pricer)?;
            // Days after today hold nothing.
            read_days(b + 1, rhythm_window.to.min(hub_today as i64), &mut rhythm, &mut pricer)?;
        }
        None if kept.0 <= kept.1 => {
            let (a, b) = kept;
            for mut row in hub_days.rows.drain(..) {
                if (a..=b).contains(&(row.day as i64)) && allowed.lets(&row) {
                    row.idx = (row.day as i64 - rhythm_window.from) as usize;
                    fold_row(&mut rhythm, &mut pricer, &row);
                }
            }
            read_days(rhythm_window.from, a - 1, &mut rhythm, &mut pricer)?;
            read_days(b + 1, rhythm_window.to.min(hub_today as i64), &mut rhythm, &mut pricer)?;
        }
        None => read_days(rhythm_window.from, rhythm_window.to, &mut rhythm, &mut pricer)?,
    }
    let mut rhythm_days = rhythm.bucket_events.clone();
    if allowed.is_empty() && !filtered {
        let mut stmt = tx.prepare_cached("SELECT day, events FROM usage_day_activity WHERE day BETWEEN ?1 AND ?2")?;
        let rows = stmt.query_map(params![rhythm_window.from, rhythm_window.to], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
        for row in rows {
            let (day, events) = row?;
            rhythm_days[(day - rhythm_window.from) as usize] = events.max(0) as u64;
        }
    }
    let streak = if filtered {
        // Through a scope, only the days it holds: from the rhythm's.
        let today = (hub_today - rhythm_from) as usize;
        let mut at = today.min(rhythm_days.len().saturating_sub(1));
        if rhythm_days.get(at).is_none_or(|n| *n == 0) && at > 0 {
            at -= 1;
        }
        rhythm_days[..=at].iter().rev().take_while(|n| **n > 0).count()
    } else {
        let mut stmt = tx.prepare_cached("SELECT day FROM usage_day_activity WHERE day <= ?1 AND events > 0 ORDER BY day DESC LIMIT 4000")?;
        let days: Vec<i64> = stmt.query_map([hub_today as i64], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut expect = hub_today as i64;
        if days.first() != Some(&expect) {
            expect -= 1;
        }
        let mut n = 0;
        for day in days {
            if day == expect {
                n += 1;
                expect -= 1;
            } else if day < expect {
                break;
            }
        }
        n
    };
    let peak = rhythm.bucket_usd.iter().enumerate().filter(|(_, usd)| **usd > 0.0).max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| rhythm_from + i as i32);

    // Series: the groups with the most of each measure, the rest as
    // "other". Each measure is ranked by itself: a model with no list
    // price (a custom API provider's) has no value, and is drawn by its
    // tokens where tokens are drawn.
    let sum = |of: &[f64]| of.iter().sum::<f64>();
    let rank = |first: &FxMap<u32, Vec<f64>>, then: &FxMap<u32, Vec<f64>>| {
        let mut ranked: Vec<u32> = first.keys().copied().collect();
        ranked.sort_by(|a, b| sum(&first[b]).total_cmp(&sum(&first[a])).then(sum(&then[b]).total_cmp(&sum(&then[a]))).then(a.cmp(b)));
        ranked
    };
    let series_of = |ranked: &[u32], of: &FxMap<u32, Vec<f64>>, out: fn(&[f64]) -> Vec<Json>| {
        let mut series = Map::new();
        let mut other = vec![0.0; fold.buckets];
        for (n, key) in ranked.iter().enumerate() {
            if n < SERIES_MOST {
                series.insert(key.to_string(), Json::Array(out(&of[key])));
            } else {
                for (i, v) in of[key].iter().enumerate() {
                    other[i] += v;
                }
            }
        }
        if ranked.len() > SERIES_MOST {
            series.insert("other".into(), Json::Array(out(&other)));
        }
        series
    };
    let series_usd = series_of(&rank(&fold.usd, &fold.tokens), &fold.usd, rounded);
    let series_tokens = series_of(&rank(&fold.tokens, &fold.usd), &fold.tokens, whole);

    // Breakdowns: [dim, events, input, output, cacheRead, cacheWrite, usd, unpricedTokens].
    let mut breakdown = Map::new();
    let mut model_usd = 0.0;
    let mut categories = Value::default();
    let kinds: &[u8] = if events.is_some() { &[dim::MODEL, dim::PROVIDER, dim::HARNESS, dim::ROLE, dim::PROJECT, THREAD, OUTCOME] } else { &KINDS };
    for &kind in kinds {
        let mut rows: Vec<(&u32, &Acc)> = fold.by[kind_at(kind)].iter().collect();
        rows.sort_by(|a, b| b.1.value.total().total_cmp(&a.1.value.total()).then(b.1.tokens.total().cmp(&a.1.tokens.total())).then(a.0.cmp(b.0)));
        let list: Vec<Json> = rows
            .iter()
            .map(|(id, acc)| {
                let usd = cents(acc.value.total());
                if kind == dim::MODEL {
                    model_usd += usd;
                    categories.add(&acc.value);
                }
                json!([id, acc.events, acc.tokens.input, acc.tokens.output, acc.tokens.cache_read,
                       acc.tokens.cache_write_short + acc.tokens.cache_write_long, usd, acc.unpriced])
            })
            .collect();
        breakdown.insert(kind_name(kind).into(), Json::Array(list));
    }
    // Where each model's money goes: [model, input, output, cacheRead, cacheWrite].
    let mut split: Vec<(&u32, &Acc)> = fold.by[kind_at(dim::MODEL)].iter().filter(|(_, acc)| acc.value.total() > 0.0).collect();
    split.sort_by(|a, b| b.1.value.total().total_cmp(&a.1.value.total()));
    let model_split: Vec<Json> = split
        .iter()
        .map(|(id, acc)| json!([id, cents(acc.value.input), cents(acc.value.output), cents(acc.value.cache_read), cents(acc.value.cache_write)]))
        .collect();

    let unpriced: Vec<Json> = fold.by[kind_at(dim::MODEL)]
        .iter()
        .filter(|(_, acc)| acc.unpriced > 0)
        .map(|(id, acc)| json!({ "model": id, "name": dims.name(*id), "tokens": acc.unpriced }))
        .collect();
    let estimated: Vec<Json> = fold
        .estimated
        .iter()
        .filter_map(|id| book.resolve(dims.name(*id)).estimated_as.map(|as_model| json!({ "model": id, "as": as_model, "asName": book.info(&as_model).0 })))
        .collect();

    // Each model the window used and whether its price is detected, from
    // the book or the member's own: a client asks for a price only for the
    // models in `unpricedModels`, those neither prices.
    let mut used: Vec<(&str, u32)> = fold.by[kind_at(dim::MODEL)].keys().map(|id| (dims.name(*id), *id)).collect();
    used.sort_unstable();
    let mut unpriced_models: Vec<&str> = Vec::new();
    let model_pricing: Vec<Json> = used
        .iter()
        .map(|(name, id)| {
            let resolved = book.resolve(name);
            if !resolved.priced {
                unpriced_models.push(*name);
            }
            json!({ "model": id, "name": name, "priceDetected": resolved.priced, "priceSource": book.price_source(name), "estimatedAs": resolved.estimated_as })
        })
        .collect();
    unpriced_models.dedup();

    // The used models whose effective rates cannot be right (a cache read
    // dearer than input or a write), the member's own prices included:
    // told, never changed.
    let price_warnings: Vec<Json> = used
        .iter()
        .filter_map(|(name, id)| {
            let warnings = book.rate_anomalies(name, hub_today);
            (!warnings.is_empty()).then(|| json!({ "model": id, "name": name, "source": book.price_source(name), "warnings": warnings }))
        })
        .collect();
    let tier_crossings = crossings_json(&fold.crossings, &dims);

    // What the window holds: its buckets' bounds, how far into them it is,
    // and whether those are the instants asked for.
    let custom = match ask.range {
        UsageRange::Custom { from, to } => Some(custom_bounds(from, to)),
        _ => None,
    };
    let (effective_to, elapsed) = match exact.span {
        Some((from, to)) => {
            let end = to.min(ask.now).max(from);
            (end, end - from)
        }
        None => {
            // A window that has not begun ends where it begins, as the
            // exact one does: never before its own start.
            let end = ask.now.min(window.to_ms).max(window.from_ms);
            (end, end - window.from_ms)
        }
    };
    let (effective_to, elapsed) = match &events {
        Some(events) => {
            let end = events.to.min(ask.now).max(events.from);
            (end, end - events.from)
        }
        None => (effective_to, elapsed),
    };
    // Through a scope, read from the events: to the millisecond for a
    // custom window whose events are all kept.
    let events_exact = events.as_ref().is_some_and(|e| custom.is_some() && e.from >= exact.events_cut);
    let alignment = match (exact.span, window.grain) {
        _ if events_exact => "exact_events",
        _ if events.is_some() => "events",
        (Some(_), _) => "exact_events",
        (None, Grain::Hour) => "hour_buckets",
        (None, Grain::Day) => "day_buckets",
        (None, Grain::Week) => "week_buckets",
    };
    // Whole hours read from the hour rollups are the window asked for only
    // where those hours are still kept.
    let exact_bounds = events_exact || (events.is_none() && exact.span.is_some()) || (events.is_none() && window.grain == Grain::Hour && window.from >= exact.hours_cut && custom.is_some_and(|(from, to)| from == window.from_ms && to == window.to_ms));
    let effective_from = match &events {
        Some(events) => events.from,
        None => exact.span.map_or(window.from_ms, |(from, _)| from),
    };
    // 24 h: the sliding day before now, from the events, against the hours
    // shown: what the partial hours at either end move.
    let sliding = if ask.range == UsageRange::H24 {
        let (from, to) = (ask.now - DAY_MS, ask.now);
        let day = match events.as_mut().and_then(|e| e.sliding.take()) {
            Some(day) => day,
            None => {
                let mut day = Fold::sums_only(1, group);
                scan_events(tx, from, to, &allowed, &mut |_, row| fold_row(&mut day, &mut pricer, &row))?;
                day
            }
        };
        let (shown, slid) = (fold.totals.value.total(), day.totals.value.total());
        json!({
            "from": from,
            "to": to,
            "complete": from >= exact.events_cut,
            "events": day.totals.events,
            "tokens": day.totals.tokens.total(),
            "usd": cents(slid),
            "driftEvents": fold.totals.events as i64 - day.totals.events as i64,
            "driftUsd": cents(shown - slid),
        })
    } else {
        Json::Null
    };

    // Plans: each plan's provider's value over what the plan costs for the
    // days of the window.
    let elapsed_ms = (ask.now.min(window.to_ms) - window.from_ms).max(DAY_MS);
    let days = elapsed_ms as f64 / DAY_MS as f64;
    let plans: Vec<Json> = {
        let mut stmt = tx.prepare_cached("SELECT id, name, provider, usd_month FROM usage_plan ORDER BY id")?;
        let rows = stmt.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?, row.get::<_, f64>(3)?)))?;
        let mut plans = Vec::new();
        for row in rows {
            let (id, name, provider, usd_month) = row?;
            let wanted = provider.as_deref().map(|p| family(Some(p), None));
            let usd: f64 = fold.by[kind_at(dim::PROVIDER)]
                .iter()
                .filter(|(pid, _)| wanted.as_deref().is_none_or(|w| family(Some(dims.name(**pid)), None) == w))
                .map(|(_, acc)| acc.value.total())
                .sum();
            let cost = usd_month * days / 30.4375;
            let x = if cost > 0.0 { (usd / cost * 10.0).round() / 10.0 } else { 0.0 };
            plans.push(json!({ "id": id, "name": name, "provider": provider, "usdMonth": usd_month, "usd": cents(usd), "x": x }));
        }
        plans
    };

    // The rates of each model and tier seen, from the first day the window
    // or the rhythm holds to today, so a client values live ticks without
    // asking, each at its own day's rate:
    // [model, tier, in, out, read, writeShort, writeLong, fromDay], fromDay
    // null for the first (in force since before), then one row for each
    // day the rate changes on, oldest first.
    let first_day = (window.from_ms.div_euclid(DAY_MS) as i32).min(rhythm_from) - 1;
    let mut seen: Vec<(u32, u8)> = fold.seen.iter().chain(rhythm.seen.iter()).copied().collect();
    seen.sort_unstable();
    seen.dedup();
    let mut price_rows: Vec<Json> = Vec::new();
    for (model, tier) in seen {
        let name = dims.name(model);
        let row = |day: i32, from: Option<i32>| match book.rate(name, tier, day) {
            Some(r) => json!([model, tier, r.usd_in, r.usd_out, r.usd_read, r.usd_write_short, r.usd_write_long, from]),
            None => json!([model, tier, null, null, null, null, null, from]),
        };
        price_rows.push(row(first_day, None));
        for day in book.change_days(name, tier).into_iter().filter(|day| *day > first_day && *day <= hub_today) {
            price_rows.push(row(day, Some(day)));
        }
    }

    // Every dim, so a tick naming one this window did not show still reads.
    let mut models = Vec::new();
    let mut others: HashMap<u8, Vec<Json>> = HashMap::new();
    let mut ids: Vec<(&u32, &(u8, String))> = dims.by_id.iter().collect();
    ids.sort_by_key(|(id, _)| **id);
    let providers_of = provider_of_models(tx)?;
    // A model's provider: in a read held to some usage (a filter, a
    // thread's sight), the lowest it was used through there (the window,
    // else the rhythm; none where the rhythm cannot say which of them was
    // through it), else the lowest it was ever used through; in a read of
    // all usage, the lowest it was ever used through.
    let held = !allowed.is_empty() || filtered;
    let provider_of = |id: &u32| -> Option<u32> {
        if held {
            match fold.model_provider.get(id) {
                Some(provider) => Some(*provider),
                None if rhythm.provider_untold.contains(id) => None,
                None => rhythm.model_provider.get(id).or_else(|| providers_of.get(id)).copied(),
            }
        } else {
            providers_of.get(id).copied()
        }
    };
    // An alias kept beside the model it names (usage from before the book
    // knew it, and after): shown as written, so the two stay told apart.
    let model_names: HashSet<&str> = ids.iter().filter(|(_, (kind, _))| *kind == dim::MODEL).map(|(_, (_, name))| name.as_str()).collect();
    for (id, (kind, name)) in ids {
        match *kind {
            dim::MODEL => {
                let resolved = book.resolve(name);
                let display = if resolved.id != *name && model_names.contains(resolved.id.as_str()) { name.clone() } else { book.info(name).0 };
                models.push(json!([id, name, display, provider_of(id), resolved.estimated_as, resolved.priced]));
            }
            dim::ACCOUNT => {}
            kind => others.entry(kind).or_default().push(json!([id, name])),
        }
    }

    let totals = &fold.totals;
    let mut importing: Vec<Json> = ctx.importing.iter().filter(|p| p.total > 0 && p.done < p.total).map(|p| json!({ "harness": p.harness, "done": p.done, "total": p.total })).collect();
    importing.sort_by(|a, b| a["harness"].as_str().cmp(&b["harness"].as_str()));

    let mut view = json!({
        "v": 1,
        "asOf": ask.now,
        "watermark": watermark,
        "priceBook": book.version,
        "pricesAsOf": book.fetched,
        "tz": zone.name(),
        "hubTz": ctx.zone.name(),
        "tzApprox": approx,
        "range": {
            "name": range_name(ask.range),
            "from": window.from_ms,
            "to": window.to_ms,
            "grain": window.grain.name(),
            "first": window.from,
            "buckets": window.len(),
            "partialLast": window.partial_last,
            "starts": bucket_starts(&window, zone),
            "effectiveFrom": effective_from,
            "effectiveTo": effective_to,
            "elapsedMs": elapsed,
            "alignment": alignment,
            "exact": exact_bounds,
            "sliding24h": sliding,
        },
        "groupBy": kind_name(group),
        "dims": {
            "models": models,
            "providers": others.remove(&dim::PROVIDER).unwrap_or_default(),
            "harnesses": others.remove(&dim::HARNESS).unwrap_or_default(),
            "roles": others.remove(&dim::ROLE).unwrap_or_default(),
            "projects": others.remove(&dim::PROJECT).unwrap_or_default(),
        },
        "totals": {
            "events": totals.events,
            "input": totals.tokens.input,
            "output": totals.tokens.output,
            "reasoning": totals.tokens.reasoning,
            "cacheRead": totals.tokens.cache_read,
            "cacheWriteShort": totals.tokens.cache_write_short,
            "cacheWriteLong": totals.tokens.cache_write_long,
            "genMs": totals.gen_ms,
            "usd": cents(model_usd),
            "usdSaved": cents(totals.value.saved),
            "unpricedTokens": totals.unpriced,
            "estimatedUsd": cents(fold.estimated_usd),
        },
        "prior": prior.as_ref().map(|p| json!({ "usd": cents(p.totals.value.total()), "tokens": p.totals.tokens.total(), "events": p.totals.events })),
        "series": { "usd": series_usd, "tokens": series_tokens },
        "breakdown": breakdown,
        "modelSplit": model_split,
        "categoryUsd": {
            "input": cents(categories.input),
            "output": cents(categories.output),
            "cacheRead": cents(categories.cache_read),
            "cacheWrite": cents(categories.cache_write),
        },
        "rhythm": {
            "fromDay": rhythm_from,
            "fromDate": day_text(rhythm_from),
            "today": hub_today,
            "days": rhythm_days,
            "usd": rounded(&rhythm.bucket_usd),
            "streak": streak,
            "peakDay": peak,
            "peakUsd": peak.map(|day| cents(rhythm.bucket_usd[(day - rhythm_from) as usize])),
        },
        "plans": plans,
        "unpriced": unpriced,
        "unpricedModels": unpriced_models,
        "modelPricing": model_pricing,
        "planCatalog": plan_catalog(),
        "estimated": estimated,
        "prices": price_rows,
        "geoUs": 1.1,
        "importing": importing,
        "priceWarnings": price_warnings,
        "tierCrossings": tier_crossings,
    });
    // Read from the events: the threads and outcomes it names, by its own
    // numbers, and how far back the events it was read from go.
    if let Some(events) = &events {
        view["dims"]["threads"] = Json::Array(events.threads.dims(&events.thread_order));
        view["dims"]["outcomes"] = Json::Array(events.outcomes.dims(&events.outcome_order));
        let cut = (exact.events_cut != i64::MIN).then_some(exact.events_cut);
        view["range"]["eventsCut"] = json!(cut);
        view["range"]["eventsComplete"] = json!(events.from >= exact.events_cut);
    }
    Ok(view)
}

/// Each model's provider, as the events gave it.
fn provider_of_models(tx: &Transaction) -> rusqlite::Result<HashMap<u32, u32>> {
    let mut stmt = tx.prepare_cached("SELECT model, MIN(provider) FROM usage_rollup_model_total GROUP BY model")?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, u32>(0)?, row.get::<_, u32>(1)?)))?;
    rows.collect()
}

fn range_name(range: UsageRange) -> &'static str {
    match range {
        UsageRange::H24 => "24h",
        UsageRange::D7 => "7d",
        UsageRange::D30 => "30d",
        UsageRange::D90 => "90d",
        UsageRange::All => "all",
        UsageRange::Custom { .. } => "custom",
    }
}

/// When each bucket begins, UTC milliseconds: the labels a client draws.
fn bucket_starts(window: &Window, zone: &Zone) -> Vec<i64> {
    (window.from..=window.to)
        .map(|bucket| match window.grain {
            Grain::Hour => bucket * HOUR_MS,
            Grain::Day => zone.day_start_ms(bucket as i32),
            Grain::Week => zone.day_start_ms(week_start(bucket as i32)),
        })
        .collect()
}

// ---------------------------------------------------------- diagnostics

/// What the wake and cache diagnostics readout is asked for: the events
/// from `from` to before `to`, UTC milliseconds, through a filter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiagnosticsAsk {
    pub from: Millis,
    pub to: Millis,
    pub filter: UsageFilter,
}

/// How long after its thread's last request an event came, by bucket:
/// none (its thread's first, or no thread), under 30 s, under 5 min, under
/// an hour, longer.
pub const GAP_BUCKETS: [&str; 5] = ["first", "lt_30s", "30s_to_5m", "5m_to_60m", "gt_60m"];

fn gap_bucket(gap: Option<i64>) -> usize {
    match gap {
        None => 0,
        Some(gap) if gap < 30_000 => 1,
        Some(gap) if gap < 300_000 => 2,
        Some(gap) if gap < HOUR_MS => 3,
        Some(_) => 4,
    }
}

/// Under 5 minutes: a cache written then is still warm, unless the
/// request went elsewhere.
fn short_gap(bucket: usize) -> bool {
    bucket == 1 || bucket == 2
}

/// Sums of one group of events.
#[derive(Clone, Copy, Debug, Default)]
struct DiagAcc {
    events: u64,
    tokens: Tokens,
    usd: f64,
    read_usd: f64,
    write_usd: f64,
    short_events: u64,
    short_write_usd: f64,
    long_events: u64,
    long_write_usd: f64,
}

impl DiagAcc {
    fn add(&mut self, row: &Row, priced: Option<&Value>, bucket: usize) {
        let (usd, read, write) = priced.map_or((0.0, 0.0, 0.0), |v| (v.total(), v.cache_read, v.cache_write));
        self.events += row.events;
        self.tokens.add(&row.tokens);
        self.usd += usd;
        self.read_usd += read;
        self.write_usd += write;
        if short_gap(bucket) {
            self.short_events += row.events;
            self.short_write_usd += write;
        }
        if bucket >= 3 {
            self.long_events += row.events;
            self.long_write_usd += write;
        }
    }

    /// Its sums, under `name` = `value` first.
    fn json(&self, name: &str, value: &str) -> Map<String, Json> {
        let mut out = Map::new();
        out.insert(name.into(), json!(value));
        for (key, v) in [
            ("events", json!(self.events)),
            ("input", json!(self.tokens.input)),
            ("output", json!(self.tokens.output)),
            ("cacheRead", json!(self.tokens.cache_read)),
            ("cacheWriteShort", json!(self.tokens.cache_write_short)),
            ("cacheWriteLong", json!(self.tokens.cache_write_long)),
            ("usd", json!(cents(self.usd))),
            ("cacheReadUsd", json!(cents(self.read_usd))),
            ("cacheWriteUsd", json!(cents(self.write_usd))),
        ] {
            out.insert(key.into(), v);
        }
        out
    }
}

/// Groups of events by a closed name, dearest first, then by name.
fn grouped(groups: &BTreeMapStr, name: &str, extra: impl Fn(&str, &DiagAcc, &mut Map<String, Json>)) -> Vec<Json> {
    let mut rows: Vec<(&String, &DiagAcc)> = groups.iter().collect();
    rows.sort_by(|a, b| b.1.usd.total_cmp(&a.1.usd).then(b.1.events.cmp(&a.1.events)).then(a.0.cmp(b.0)));
    rows.into_iter()
        .map(|(key, acc)| {
            let mut out = acc.json(name, key);
            extra(key, acc, &mut out);
            Json::Object(out)
        })
        .collect()
}

type BTreeMapStr = std::collections::BTreeMap<String, DiagAcc>;

/// What an event's row says of a closed name: its name when it is one,
/// else none (never text of any other kind).
fn closed<T: Copy>(text: Option<String>, parse: fn(&str) -> Option<T>, name: fn(T) -> &'static str) -> Option<&'static str> {
    text.as_deref().and_then(parse).map(name)
}

/// The group of events with no router diagnostics.
const UNCORRELATED: &str = "uncorrelated";

impl Reader {
    /// The wake and cache diagnostics of a frozen window of events: counts,
    /// token sums and their worth at the book, by gap since the thread's
    /// last request, by why the turn woke, and by what the router said of
    /// route and cache. Only closed names and sums: no thread, account,
    /// message id, hash or text of any request is in it.
    pub fn diagnostics(&mut self, ask: &DiagnosticsAsk, book: &Book) -> rusqlite::Result<Json> {
        let tx = self.conn.transaction()?;
        let dims = Dims::load(&tx)?;
        let allowed = Allowed::of(&ask.filter, &dims);
        let mut pricer = Pricer::new(book, &dims);
        let events_cut = events_cut(&tx)?;
        let (from, to) = custom_bounds(ask.from, ask.to);

        let mut total = DiagAcc::default();
        let mut unpriced = 0u64;
        let mut gaps = [DiagAcc::default(); 5];
        let mut short_by_category: std::collections::BTreeMap<&'static str, DiagAcc> = std::collections::BTreeMap::new();
        let (mut by_wake, mut by_reason, mut by_transport, mut by_prefix) = (BTreeMapStr::new(), BTreeMapStr::new(), BTreeMapStr::new(), BTreeMapStr::new());
        let (mut correlated, mut uncorrelated) = (0u64, 0u64);
        let mut cohorts: HashSet<String> = HashSet::new();
        let mut crossings = Crossings::default();

        let mut stmt = tx.prepare_cached(
            "SELECT at_ms, model, harness, role, project, tier, provider, 1, input, output, reasoning, cache_read, cache_write_short, cache_write_long, gen_ms, \
                    wake_cause, prev_gap_ms, cache_cohort, route_switch_reason, transport, prev_prefix_match \
             FROM usage_event WHERE at_ms >= ?1 AND at_ms < ?2",
        )?;
        let mut rows = stmt.query(params![from, to])?;
        while let Some(raw) = rows.next()? {
            let (at_ms, mut row) = raw_row(raw)?;
            row.day = at_ms.div_euclid(DAY_MS) as i32;
            if !allowed.lets(&row) {
                continue;
            }
            let wake = closed(raw.get(15)?, WakeCause::parse, WakeCause::as_str);
            let gap: Option<i64> = raw.get(16)?;
            let cohort: Option<String> = raw.get::<_, Option<String>>(17)?.as_deref().and_then(super::ingest::valid_cache_cohort);
            let reason = raw.get::<_, Option<String>>(18)?.as_deref().and_then(RouteSwitchReason::parse);
            let transport = closed(raw.get(19)?, RouterTransport::parse, RouterTransport::as_str);
            let prefix = closed(raw.get(20)?, PrevPrefixMatch::parse, PrevPrefixMatch::as_str);

            let priced = pricer.value(&row);
            if priced.is_none() {
                unpriced += row.tokens.total();
            }
            let bucket = gap_bucket(gap);
            let usd = priced.map_or(0.0, |v| v.total());
            if priced.is_some() {
                add_crossing(&mut crossings, &mut pricer, &row, usd);
            }
            total.add(&row, priced.as_ref(), bucket);
            gaps[bucket].add(&row, priced.as_ref(), bucket);
            if short_gap(bucket) {
                short_by_category.entry(reason.map_or(UNCORRELATED, RouteSwitchReason::category)).or_default().add(&row, priced.as_ref(), bucket);
            }
            by_wake.entry(wake.unwrap_or("unclassified").to_owned()).or_default().add(&row, priced.as_ref(), bucket);
            by_reason.entry(reason.map_or(UNCORRELATED, RouteSwitchReason::as_str).to_owned()).or_default().add(&row, priced.as_ref(), bucket);
            by_transport.entry(transport.unwrap_or(UNCORRELATED).to_owned()).or_default().add(&row, priced.as_ref(), bucket);
            by_prefix.entry(prefix.unwrap_or(UNCORRELATED).to_owned()).or_default().add(&row, priced.as_ref(), bucket);
            match cohort {
                Some(cohort) => {
                    correlated += row.events;
                    cohorts.insert(cohort);
                }
                None => uncorrelated += row.events,
            }
        }
        drop(rows);
        drop(stmt);

        let gap_buckets: Vec<Json> = GAP_BUCKETS.iter().zip(gaps.iter()).map(|(name, acc)| Json::Object(acc.json("bucket", name))).collect();
        let short_categories: Vec<Json> = ["sticky", "switched", "initial", UNCORRELATED]
            .iter()
            .map(|category| Json::Object(short_by_category.get(category).copied().unwrap_or_default().json("category", category)))
            .collect();
        let by_wake = grouped(&by_wake, "wakeCause", |_, acc, out| {
            out.insert("longGapEvents".into(), json!(acc.long_events));
            out.insert("longGapCacheWriteUsd".into(), json!(cents(acc.long_write_usd)));
        });
        let by_reason = grouped(&by_reason, "reason", |key, acc, out| {
            out.insert("category".into(), json!(RouteSwitchReason::parse(key).map_or(UNCORRELATED, RouteSwitchReason::category)));
            out.insert("shortGapEvents".into(), json!(acc.short_events));
            out.insert("shortGapCacheWriteUsd".into(), json!(cents(acc.short_write_usd)));
        });
        let by_transport = grouped(&by_transport, "transport", |_, _, _| {});
        let by_prefix = grouped(&by_prefix, "prevPrefixMatch", |_, _, _| {});
        let tier_crossings = crossings_json(&crossings, &dims);
        Ok(json!({
            "v": 1,
            "window": {
                "from": from,
                "to": to,
                "eventsCut": (events_cut != i64::MIN).then_some(events_cut),
                // A gap is from the previous event's end to this one's.
                "gapBasis": "event_at_ms",
                "complete": from >= events_cut,
                "totalEvents": total.events,
                "totalUsd": cents(total.usd),
                "unpricedTokens": unpriced,
                "priceBook": book.version,
                "priceHash": book.hash,
            },
            "gapBuckets": gap_buckets,
            "shortGapBySwitchCategory": short_categories,
            "byWakeCause": by_wake,
            "byRouteSwitchReason": by_reason,
            "byTransport": by_transport,
            "byPrevPrefixMatch": by_prefix,
            "cohortSummary": { "correlatedEvents": correlated, "uncorrelatedEvents": uncorrelated, "distinctCohorts": cohorts.len() },
            "tierCrossings": tier_crossings,
        }))
    }
}
