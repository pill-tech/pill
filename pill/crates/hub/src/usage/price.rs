//! The versioned API list-price book, and what a request is worth at it.
//!
//! Money is never stored: tokens are, and dollars are worked out when they
//! are read, from a book of rates each with the day it took effect. A dated
//! change (Gemini 4 Carbon from 1 Dec 2026) leaves the days before it at the
//! old rate, and a correction or a member's own price applies to the past
//! with nothing rewritten.
//!
//! The book is `providers/prices.json`, reviewed like code and loaded into
//! `usage_price` (origin 1) when its hash changes. A member's own prices are
//! origin 2: from their own day on they beat the bundled rows for the same
//! model and tier.
//!
//! Tiers: 0 standard, 1 long context (the prompt above `tier_over`), 2 fast,
//! 3 batch. Bit 2 of a stored tier (the value 4, [`GEO_US`]) marks a
//! US-only request, billed at the model's `geo_us` multiple.
//!
//! A price may also carry context tiers (rates for prompts above a size)
//! and peak windows (times of the week its rates change in). Which of them
//! a request falls in is decided when it is kept, from its prompt and its
//! instant, and kept in the rest of its stored tier: bits 3 to 5 the
//! context tier's level (1 the lowest, 0 none), bits 6 and 7 the peak
//! window's place (1 the first, 0 none). A rollup holds no instants, so the
//! choice cannot be made when it is read; a change to the rules is applied
//! to the events still held by choosing again ([`Book::tier_at`]).
//!
//! A name is found however a harness, router or cloud writes it
//! ([`canonical`]): `openrouter/anthropic/claude-sonnet-4.5:thinking`,
//! `us.anthropic.claude-sonnet-4-5-20250929-v1:0` and `claude-sonnet-4-5`
//! are one model. The book also carries the supported harnesses' built-in
//! plans ([`plan_catalog`]).

use std::collections::HashMap;
use std::sync::OnceLock;

use pill_proto::usage::{family, normalise_model, ContextTier, PeakWindow, Tokens, WeekDay};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::zone::{date_day, Zone, DAY_MS};

pub const BUNDLED: &str = include_str!("../../../../providers/prices.json");

/// The bit of a stored tier that marks a US-only request.
pub const GEO_US: u8 = 4;
/// Where a stored tier keeps its context tier's level: bits 3 to 5.
pub const CTX_SHIFT: u8 = 3;
pub const CTX_MASK: u8 = 0b0011_1000;
/// Where a stored tier keeps its peak window's place: bits 6 and 7.
pub const PEAK_SHIFT: u8 = 6;
pub const PEAK_MASK: u8 = 0b1100_0000;

/// The context tier level a stored tier was billed at, 0 for none.
pub fn tier_ctx(tier: u8) -> usize {
    ((tier & CTX_MASK) >> CTX_SHIFT) as usize
}

/// The peak window place a stored tier was billed at, 0 for none.
pub fn tier_peak(tier: u8) -> usize {
    ((tier & PEAK_MASK) >> PEAK_SHIFT) as usize
}

/// Whether a stored tier was billed above a context threshold: the long
/// context tier (base 1), or a context tier of its price.
pub fn is_long_context_tier(tier: u8) -> bool {
    (tier & 3) == 1 || tier_ctx(tier) > 0
}

/// The stored tier the same request would have had below every context
/// threshold: long context (base 1) back to standard, no context tier
/// level; fast, batch, US-only and the peak window kept as they are.
pub fn standard_context_tier(tier: u8) -> u8 {
    let base = match tier & 3 {
        1 => 0,
        base => base,
    };
    base | (tier & GEO_US) | (tier & PEAK_MASK)
}

/// What a price's effective rates say that cannot be right: a cache read
/// dearer than fresh input or than a cache write, or a cache write cheaper
/// than fresh input (a write is input kept, never less). Names in
/// [`ANOMALY_ORDER`].
pub fn anomalies_of(rate: &Rate) -> Vec<&'static str> {
    let mut out = Vec::new();
    if rate.usd_read > rate.usd_in {
        out.push(CACHE_READ_EXCEEDS_INPUT);
    }
    if rate.usd_read > rate.usd_write_short {
        out.push(CACHE_READ_EXCEEDS_WRITE_SHORT);
    }
    if rate.usd_read > rate.usd_write_long {
        out.push(CACHE_READ_EXCEEDS_WRITE_LONG);
    }
    if rate.usd_write_short < rate.usd_in {
        out.push(CACHE_WRITE_SHORT_BELOW_INPUT);
    }
    if rate.usd_write_long < rate.usd_in {
        out.push(CACHE_WRITE_LONG_BELOW_INPUT);
    }
    out
}

pub const CACHE_READ_EXCEEDS_INPUT: &str = "cache_read_exceeds_input";
pub const CACHE_READ_EXCEEDS_WRITE_SHORT: &str = "cache_read_exceeds_write_short";
pub const CACHE_READ_EXCEEDS_WRITE_LONG: &str = "cache_read_exceeds_write_long";
pub const CACHE_WRITE_SHORT_BELOW_INPUT: &str = "cache_write_short_below_input";
pub const CACHE_WRITE_LONG_BELOW_INPUT: &str = "cache_write_long_below_input";

/// The order rate anomalies are told in.
pub const ANOMALY_ORDER: [&str; 5] = [CACHE_READ_EXCEEDS_INPUT, CACHE_READ_EXCEEDS_WRITE_SHORT, CACHE_READ_EXCEEDS_WRITE_LONG, CACHE_WRITE_SHORT_BELOW_INPUT, CACHE_WRITE_LONG_BELOW_INPUT];

/// The level of the highest context tier a prompt is above, 0 for none:
/// the tiers taken lowest threshold first.
pub fn ctx_level(tiers: &[ContextTier], prompt: u64) -> usize {
    tiers.iter().filter(|tier| prompt > tier.above_tokens).count().min(pill_proto::usage::MAX_CONTEXT_TIERS)
}

/// The place of the first window that covers an instant, 0 for none,
/// each window read in its own zone (`zones`, one per window).
fn peak_place(windows: &[PeakWindow], zones: &[Option<Zone>], at_ms: i64) -> usize {
    for (i, (window, zone)) in windows.iter().zip(zones).enumerate().take(pill_proto::usage::MAX_PEAK_WINDOWS) {
        let Some(zone) = zone else { continue };
        let local = at_ms + zone.offset_ms(at_ms);
        let day = WeekDay::ALL[(local.div_euclid(DAY_MS) + 3).rem_euclid(7) as usize];
        let minute = (local.rem_euclid(DAY_MS) / 60_000) as u16;
        if window.covers(day, minute) {
            return i + 1;
        }
    }
    0
}

/// A price's rules as they are kept: context tiers lowest threshold first,
/// each window's days in order and once.
pub fn normalise_rules(tiers: &mut [ContextTier], windows: &mut [PeakWindow]) {
    tiers.sort_by_key(|tier| tier.above_tokens);
    for window in windows {
        window.days.sort_unstable();
        window.days.dedup();
        window.tz = window.tz.trim().to_owned();
        if window.label.as_deref().is_some_and(|label| label.trim().is_empty()) {
            window.label = None;
        }
    }
}

#[derive(Deserialize)]
struct File {
    version: String,
    fetched: String,
    models: Vec<FileModel>,
    #[serde(default)]
    plans: Vec<Plan>,
}

/// A built-in plan of a supported harness: a subscription, or pay as you
/// go at the list prices (`usd_month` 0).
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct Plan {
    pub id: String,
    pub name: String,
    /// The harness it is mainly used from.
    pub harness: String,
    /// Every harness it serves, `harness` first.
    #[serde(default)]
    pub harnesses: Vec<String>,
    pub provider: String,
    /// List price a month, per seat, USD.
    pub usd_month: f64,
    /// `subscription` or `payg`.
    pub kind: String,
}

/// The built-in plans, as the bundled book gives them.
pub fn plan_catalog() -> &'static [Plan] {
    static PLANS: OnceLock<Vec<Plan>> = OnceLock::new();
    PLANS.get_or_init(|| bundled().plans)
}

#[derive(Deserialize)]
struct FileModel {
    id: String,
    name: String,
    provider: String,
    #[serde(default)]
    geo_us: Option<f64>,
    #[serde(default)]
    aliases: Vec<String>,
    rates: Vec<FileRate>,
}

#[derive(Deserialize)]
struct FileRate {
    tier: u8,
    from: String,
    #[serde(default)]
    tier_over: Option<u64>,
    #[serde(rename = "in")]
    usd_in: f64,
    out: f64,
    #[serde(default)]
    read: Option<f64>,
    #[serde(default)]
    write_short: Option<f64>,
    #[serde(default)]
    write_long: Option<f64>,
    #[serde(default)]
    context_tiers: Vec<ContextTier>,
    #[serde(default)]
    peak_windows: Vec<PeakWindow>,
}

/// One row of `usage_price`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PriceRow {
    pub model: String,
    pub tier: u8,
    pub from: String,
    pub tier_over: Option<u64>,
    pub usd_in: f64,
    pub usd_out: f64,
    pub usd_cache_read: Option<f64>,
    pub usd_write_short: Option<f64>,
    pub usd_write_long: Option<f64>,
    /// Rates for prompts above a size, lowest threshold first.
    pub context_tiers: Vec<ContextTier>,
    /// Times of the week its rates change in; the first that covers a
    /// request applies.
    pub peak_windows: Vec<PeakWindow>,
    pub source: String,
    pub fetched: String,
    /// 1 bundled, 2 the member's own.
    pub origin: u8,
}

/// The bundled book's rows, and what it says of each model.
pub struct Bundled {
    pub version: String,
    pub fetched: String,
    pub rows: Vec<PriceRow>,
    pub models: Vec<ModelInfo>,
    pub aliases: Vec<(String, String)>,
    pub plans: Vec<Plan>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub geo_us: f64,
}

/// Reads the bundled book. It is part of the program: a book that does not
/// read is a fault in the build, caught by the tests.
pub fn bundled() -> Bundled {
    let file: File = serde_json::from_str(BUNDLED).expect("providers/prices.json reads");
    let mut rows = Vec::new();
    let mut models = Vec::new();
    let mut aliases = Vec::new();
    for model in file.models {
        for alias in &model.aliases {
            aliases.push((normalise_model(alias), model.id.clone()));
        }
        for rate in model.rates {
            rows.push(PriceRow {
                model: model.id.clone(),
                tier: rate.tier,
                from: rate.from,
                tier_over: rate.tier_over,
                usd_in: rate.usd_in,
                usd_out: rate.out,
                usd_cache_read: rate.read,
                usd_write_short: rate.write_short,
                usd_write_long: rate.write_long,
                context_tiers: rate.context_tiers,
                peak_windows: rate.peak_windows,
                source: model.provider.clone(),
                fetched: file.fetched.clone(),
                origin: 1,
            });
        }
        models.push(ModelInfo { id: model.id, name: model.name, provider: model.provider, geo_us: model.geo_us.unwrap_or(1.0) });
    }
    let plans = file
        .plans
        .into_iter()
        .map(|mut plan| {
            if !plan.harnesses.contains(&plan.harness) {
                plan.harnesses.insert(0, plan.harness.clone());
            }
            plan
        })
        .collect();
    Bundled { version: file.version, fetched: file.fetched, rows, models, aliases, plans }
}

/// A rate as it applies: every field filled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    pub usd_in: f64,
    pub usd_out: f64,
    pub usd_read: f64,
    pub usd_write_short: f64,
    pub usd_write_long: f64,
}

#[derive(Clone, Debug)]
struct Dated {
    from: i32,
    tier_over: Option<u64>,
    row: PriceRow,
    /// Each peak window's zone, none for one the database does not know.
    zones: Vec<Option<Zone>>,
}

#[derive(Clone, Debug, Default)]
struct Priced {
    info: Option<ModelInfo>,
    /// Bundled rows and the member's own, by tier, each oldest first.
    bundled: [Vec<Dated>; 4],
    own: [Vec<Dated>; 4],
}

/// What a model's name came to.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// The canonical id the usage is kept under.
    pub id: String,
    /// It has a price.
    pub priced: bool,
    /// Priced as another model of its family: shown with "≈".
    pub estimated_as: Option<String>,
}

/// The book in memory: bundled rows, the member's own, aliases.
#[derive(Clone, Debug, Default)]
pub struct Book {
    pub version: String,
    pub fetched: String,
    models: HashMap<String, Priced>,
    aliases: HashMap<String, (String, bool)>,
    /// Priced ids, longest first, for a family match.
    by_length: Vec<String>,
    /// A hash of every row in full (rates, context tiers, peak windows) and
    /// every alias: what a kept dashboard reply is keyed by, so any change to
    /// a price is read again.
    pub hash: String,
    /// A hash of what decides a request's stored tier (thresholds, windows,
    /// which tiers a model has): when it changes, the events held are given
    /// their tiers again.
    pub rules: String,
}

/// Whether what follows a known model's id names a snapshot of it: a date
/// or a build number (`20261101`, `2026-11-01`, `0925`), or a tag
/// (`latest`, `preview`, `exp`), alone or with a date after it.
fn is_snapshot_tag(rest: &str) -> bool {
    let dated = |text: &str| !text.is_empty() && text.split('-').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())) && text.bytes().filter(u8::is_ascii_digit).count() >= 4;
    if dated(rest) {
        return true;
    }
    ["latest", "preview", "exp", "experimental", "snapshot"].iter().any(|tag| rest == *tag || rest.strip_prefix(tag).and_then(|r| r.strip_prefix('-')).is_some_and(dated))
}

/// Suffixes that name how hard a model thinks, not another model.
const EFFORT: &[&str] = &["-thinking", "-minimal", "-low", "-medium", "-high", "-xhigh", "-max", "-none", "-fast", "-ultra", "-persistent"];

/// Cloud regions a Bedrock id may begin with, before its vendor.
const REGIONS: &[&str] = &["us.", "eu.", "apac.", "au.", "jp.", "ca.", "us-gov.", "global."];
/// Vendors a Bedrock id names before the model.
const VENDORS: &[&str] = &["anthropic.", "openai.", "google.", "meta.", "amazon.", "mistral.", "deepseek."];

/// A model's name as a router, cloud or harness writes it brought to the
/// provider's own id, on top of [`normalise_model`]: the last path part
/// (`openrouter/anthropic/…`, `opencode/…`, `ag/…`,
/// `publishers/google/models/…`), no `:variant` (`:thinking`, `:free`,
/// Bedrock's `:0`), no Bedrock region, vendor or `-v1`, spaces as dashes,
/// then normalised again (case, dates, `-latest`, `[1m]`, `@`, Claude's
/// dotted versions).
pub fn canonical(name: &str) -> String {
    let mut s = normalise_model(name).replace(' ', "-");
    if let Some(at) = s.rfind('/') {
        s = s[at + 1..].to_owned();
    }
    if let Some(at) = s.find(':') {
        s.truncate(at);
    }
    for region in REGIONS {
        if let Some(rest) = s.strip_prefix(region).filter(|rest| VENDORS.iter().any(|v| rest.starts_with(v))) {
            s = rest.to_owned();
            break;
        }
    }
    for vendor in VENDORS {
        if let Some(rest) = s.strip_prefix(vendor) {
            s = rest.to_owned();
            break;
        }
    }
    // Bedrock's model version: claude-…-20250929-v1.
    if s.starts_with("claude") {
        if let Some(at) = s.rfind("-v") {
            if s.len() > at + 2 && s[at + 2..].bytes().all(|b| b.is_ascii_digit()) {
                s.truncate(at);
            }
        }
    }
    normalise_model(&s)
}

impl Book {
    /// The book from `usage_price` rows, the bundled models' names and the
    /// aliases (the bundled ones and the member's own, `estimated` set on
    /// those that only estimate).
    pub fn new(version: String, fetched: String, rows: Vec<PriceRow>, infos: &[ModelInfo], aliases: Vec<(String, String, bool)>) -> Book {
        let mut models: HashMap<String, Priced> = HashMap::new();
        for info in infos {
            models.entry(info.id.clone()).or_default().info = Some(info.clone());
        }
        let (hash, rules) = book_hashes(&rows, &aliases);
        for mut row in rows {
            let Some(from) = date_day(&row.from) else { continue };
            normalise_rules(&mut row.context_tiers, &mut row.peak_windows);
            let tier = (row.tier & 3) as usize;
            let zones = row.peak_windows.iter().map(|window| Zone::parse(&window.tz)).collect();
            let priced = models.entry(row.model.clone()).or_default();
            let dated = Dated { from, tier_over: row.tier_over, row: row.clone(), zones };
            if row.origin == 2 {
                priced.own[tier].push(dated);
            } else {
                priced.bundled[tier].push(dated);
            }
        }
        for priced in models.values_mut() {
            for list in priced.bundled.iter_mut().chain(priced.own.iter_mut()) {
                list.sort_by_key(|dated| dated.from);
            }
        }
        let mut by_length: Vec<String> = models.iter().filter(|(_, p)| p.has_rates()).map(|(id, _)| id.clone()).collect();
        by_length.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
        let aliases = aliases.into_iter().map(|(raw, model, estimated)| (normalise_model(&raw), (model, estimated))).collect();
        Book { version, fetched, models, aliases, by_length, hash, rules }
    }

    /// The bundled book alone.
    pub fn bundled_only() -> Book {
        let b = bundled();
        Book::new(b.version, b.fetched, b.rows, &b.models, b.aliases.into_iter().map(|(raw, model)| (raw, model, false)).collect())
    }

    /// A model's name brought to its id, and how it is priced.
    pub fn resolve(&self, raw: &str) -> Resolved {
        let mut name = normalise_model(raw);
        if let Some(at) = name.find('(') {
            name.truncate(at);
        }
        let name = name.trim().to_owned();
        // As written first, so a member's own price for a name with a path
        // (`meta-llama/llama-4`) is found as they wrote it.
        if let Some(found) = self.known(&name) {
            return found;
        }
        // As a router, cloud or harness writes it.
        let name = match canonical(&name) {
            canon if canon.is_empty() => name,
            canon => canon,
        };
        if let Some(found) = self.known(&name) {
            return found;
        }
        // How hard it thinks is no other model.
        let mut bare = name.clone();
        while let Some(suffix) = EFFORT.iter().find(|suffix| bare.ends_with(*suffix)) {
            bare.truncate(bare.len() - suffix.len());
            if let Some(found) = self.known(&bare) {
                return found;
            }
        }
        // A dated snapshot or a snapshot tag of a known model (`-0925`,
        // `-2026-11`, `-preview`): priced as it, and said to be an estimate.
        // Another variant (`-pro`, `-mini`, `-codex`) is another model, with
        // its own price: unpriced until the book or the member says it.
        for id in [name.as_str(), bare.as_str()] {
            if let Some(known) = self.snapshot_of(id) {
                return Resolved { id: id.to_owned(), priced: true, estimated_as: Some(known) };
            }
        }
        Resolved { id: name, priced: false, estimated_as: None }
    }

    /// A name the book prices itself or by an alias.
    fn known(&self, name: &str) -> Option<Resolved> {
        if self.priced(name) {
            return Some(Resolved { id: name.to_owned(), priced: true, estimated_as: None });
        }
        let (model, estimated) = self.aliases.get(name)?;
        self.priced(model).then(|| Resolved { id: model.clone(), priced: true, estimated_as: estimated.then(|| model.clone()) })
    }

    /// The known model a name is a snapshot of.
    fn snapshot_of(&self, name: &str) -> Option<String> {
        self.by_length.iter().find(|id| name.starts_with(id.as_str()) && name.as_bytes().get(id.len()) == Some(&b'-') && is_snapshot_tag(&name[id.len() + 1..])).cloned()
    }

    /// Where a model's price comes from: `own` when the member priced it
    /// (or the model it is priced as), `bundled` when only the book does,
    /// none when nothing does.
    pub fn price_source(&self, id: &str) -> Option<&'static str> {
        let priced = self.rates_of(id)?;
        Some(if priced.own.iter().any(|list| !list.is_empty()) { "own" } else { "bundled" })
    }

    fn priced(&self, id: &str) -> bool {
        self.models.get(id).is_some_and(Priced::has_rates)
    }

    /// The model whose rates price `id`: itself, or what it is estimated as.
    fn rates_of(&self, id: &str) -> Option<&Priced> {
        if let Some(priced) = self.models.get(id).filter(|p| p.has_rates()) {
            return Some(priced);
        }
        let resolved = self.resolve(id);
        let as_id = resolved.estimated_as.unwrap_or(resolved.id);
        self.models.get(&as_id).filter(|p| p.has_rates())
    }

    /// The model's name for the screen, and its provider.
    pub fn info(&self, id: &str) -> (String, String) {
        if let Some(info) = self.models.get(id).and_then(|p| p.info.as_ref()) {
            return (info.name.clone(), info.provider.clone());
        }
        let resolved = self.resolve(id);
        if let Some(info) = resolved.estimated_as.as_ref().and_then(|as_id| self.models.get(as_id)).and_then(|p| p.info.as_ref()) {
            return (id.to_owned(), info.provider.clone());
        }
        // An alias kept as written (`gemini-4-neon-c`, Muse's
        // `-contributor` ids, stored before the book knew them): shown as
        // the model it names. A dated id of a known model keeps its own.
        let aliased = [normalise_model(id), canonical(id)].iter().any(|name| self.aliases.get(name).is_some_and(|(model, _)| *model == resolved.id));
        if let Some(info) = self.models.get(&resolved.id).filter(|_| aliased).and_then(|p| p.info.as_ref()) {
            return (info.name.clone(), info.provider.clone());
        }
        (id.to_owned(), family(None, Some(id)))
    }

    /// The tier a request is billed at, as [`Book::tier_at`] says, for one
    /// made at the start of UTC day `day`.
    pub fn tier_for(&self, id: &str, prompt: u64, fast: bool, batch: bool, geo_us: bool, day: i32) -> u8 {
        self.tier_at(id, prompt, fast, batch, geo_us, day as i64 * DAY_MS)
    }

    /// The tier a request made at `at_ms` is billed at: fast when it says so
    /// and the model has a fast rate, batch the same, long context when its
    /// prompt is above the model's threshold (unless its standard price has
    /// context tiers of its own), else standard. US-only adds [`GEO_US`].
    /// The price that bills it then adds the level of the highest context
    /// tier its prompt is above and the place of the first peak window its
    /// instant falls in.
    /// Its price is the one in force on the UTC day of `at_ms`; the hub
    /// keeps usage on local days, and asks [`Book::tier_on`] with the day.
    pub fn tier_at(&self, id: &str, prompt: u64, fast: bool, batch: bool, geo_us: bool, at_ms: i64) -> u8 {
        self.tier_on(id, prompt, fast, batch, geo_us, at_ms, at_ms.div_euclid(DAY_MS) as i32)
    }

    /// The same, the price chosen as in force on `day`: the local day the
    /// request is kept on, which [`Book::rate`] is asked with when its
    /// rollups are read. Peak windows are still read at `at_ms`, each in
    /// its own zone.
    #[allow(clippy::too_many_arguments)]
    pub fn tier_on(&self, id: &str, prompt: u64, fast: bool, batch: bool, geo_us: bool, at_ms: i64, day: i32) -> u8 {
        let geo = if geo_us { GEO_US } else { 0 };
        let Some(priced) = self.rates_of(id) else { return geo };
        let standard = priced.at(0, day);
        let mut base = if fast && priced.has_tier(2) {
            2
        } else if batch && priced.has_tier(3) {
            3
        } else {
            0
        };
        if base == 0 && standard.is_none_or(|std| std.row.context_tiers.is_empty()) {
            if let Some(over) = priced.at(1, day).and_then(|dated| dated.tier_over) {
                if prompt > over {
                    base = 1;
                }
            }
        }
        let Some(row) = priced.at(base as usize, day).or_else(|| standard.filter(|_| base != 0)) else { return base | geo };
        let ctx = ctx_level(&row.row.context_tiers, prompt) as u8;
        let peak = peak_place(&row.row.peak_windows, &row.zones, at_ms) as u8;
        base | geo | (ctx << CTX_SHIFT) | (peak << PEAK_SHIFT)
    }

    /// The rate in force for a model and stored tier on a day, or none
    /// where the model has no price.
    pub fn rate(&self, id: &str, tier: u8, day: i32) -> Option<Rate> {
        let priced = self.rates_of(id)?;
        let base = (tier & 3) as usize;
        let standard = priced.at(0, day);
        let own = priced.at(base, day).or_else(|| standard.filter(|_| base != 0));
        let dated = own?;
        let row = &dated.row;
        let geo = if tier & GEO_US != 0 { priced.info.as_ref().map_or(1.0, |info| info.geo_us) } else { 1.0 };
        // A row without a cache price takes it from the row it stands for,
        // scaled by the two input rates: a member's own price from the
        // bundled one of its tier, a tier from the standard one. A write
        // with no price anywhere is billed as input.
        let usd_read = priced.field(dated, base, day, |r| r.usd_cache_read).or_else(|| priced.scaled_from_standard(dated, standard, base, day, |r| r.usd_cache_read)).unwrap_or(row.usd_in);
        let usd_write_short = priced.field(dated, base, day, |r| r.usd_write_short).or_else(|| priced.scaled_from_standard(dated, standard, base, day, |r| r.usd_write_short)).unwrap_or(row.usd_in);
        let usd_write_long = priced.field(dated, base, day, |r| r.usd_write_long).or_else(|| priced.scaled_from_standard(dated, standard, base, day, |r| r.usd_write_long)).unwrap_or(row.usd_in);
        let mut rate = Rate { usd_in: row.usd_in, usd_out: row.usd_out, usd_read, usd_write_short, usd_write_long };
        // The context tier it was billed at: its own rates, a cache rate it
        // leaves out the price's own scaled by the two input rates. A level
        // past the tiers the price has now is its highest.
        let ctx = tier_ctx(tier).min(row.context_tiers.len());
        if ctx > 0 {
            let t = &row.context_tiers[ctx - 1];
            let scale = if row.usd_in > 0.0 { t.usd_in / row.usd_in } else { 1.0 };
            rate = Rate {
                usd_in: t.usd_in,
                usd_out: t.usd_out,
                usd_read: t.usd_cache_read.unwrap_or(rate.usd_read * scale),
                usd_write_short: t.usd_write_short.unwrap_or(rate.usd_write_short * scale),
                usd_write_long: t.usd_write_long.unwrap_or(rate.usd_write_long * scale),
            };
        }
        // The peak window it fell in: every rate times its multiplier, or
        // the rates it gives in place of those.
        if let Some(window) = tier_peak(tier).checked_sub(1).and_then(|at| row.peak_windows.get(at)) {
            rate = match window.multiplier {
                Some(m) => Rate { usd_in: rate.usd_in * m, usd_out: rate.usd_out * m, usd_read: rate.usd_read * m, usd_write_short: rate.usd_write_short * m, usd_write_long: rate.usd_write_long * m },
                None => Rate {
                    usd_in: window.usd_in.unwrap_or(rate.usd_in),
                    usd_out: window.usd_out.unwrap_or(rate.usd_out),
                    usd_read: window.usd_cache_read.unwrap_or(rate.usd_read),
                    usd_write_short: window.usd_write_short.unwrap_or(rate.usd_write_short),
                    usd_write_long: window.usd_write_long.unwrap_or(rate.usd_write_long),
                },
            };
        }
        Some(Rate {
            usd_in: rate.usd_in * geo,
            usd_out: rate.usd_out * geo,
            usd_read: rate.usd_read * geo,
            usd_write_short: rate.usd_write_short * geo,
            usd_write_long: rate.usd_write_long * geo,
        })
    }

    /// The prompt size a long-context stored tier is billed above, for a
    /// model on a day: the long-context tier's `tier_over`, or the
    /// threshold of the context tier its level names (the highest the
    /// price has, past them). None for a tier below every threshold, or a
    /// model with no such price.
    pub fn context_tier_threshold(&self, id: &str, tier: u8, day: i32) -> Option<u64> {
        if !is_long_context_tier(tier) {
            return None;
        }
        let priced = self.rates_of(id)?;
        let base = (tier & 3) as usize;
        if base == 1 {
            return priced.at(1, day).and_then(|dated| dated.tier_over);
        }
        let standard = priced.at(0, day);
        let row = priced.at(base, day).or_else(|| standard.filter(|_| base != 0))?;
        let ctx = tier_ctx(tier).min(row.row.context_tiers.len());
        ctx.checked_sub(1).and_then(|at| row.row.context_tiers.get(at)).map(|t| t.above_tokens)
    }

    /// The effective rates of a model on a day that cannot be right
    /// ([`anomalies_of`]), the member's own prices included, over every
    /// tier it has and every context tier and peak window of the price
    /// that bills its standard requests ([`Book::rules`]): each name once,
    /// in [`ANOMALY_ORDER`]. Nothing is changed: a member's own price is
    /// told about, never dropped.
    pub fn rate_anomalies(&self, id: &str, day: i32) -> Vec<&'static str> {
        let Some(priced) = self.rates_of(id) else { return Vec::new() };
        let mut tiers: Vec<u8> = (0..4u8).filter(|tier| *tier == 0 || priced.has_tier(*tier as usize)).collect();
        let (context, windows) = self.rules(id, day);
        let most_ctx = (CTX_MASK >> CTX_SHIFT) as usize;
        let most_peak = (PEAK_MASK >> PEAK_SHIFT) as usize;
        tiers.extend((1..=context.len().min(most_ctx)).map(|level| (level as u8) << CTX_SHIFT));
        tiers.extend((1..=windows.len().min(most_peak)).map(|place| (place as u8) << PEAK_SHIFT));
        let mut out: Vec<&'static str> = Vec::new();
        for tier in tiers {
            if let Some(rate) = self.rate(id, tier, day) {
                for name in anomalies_of(&rate) {
                    if !out.contains(&name) {
                        out.push(name);
                    }
                }
            }
        }
        out.sort_by_key(|name| ANOMALY_ORDER.iter().position(|o| o == name));
        out
    }

    /// The rules of the price that bills a model's standard requests on a
    /// day: its context tiers (the long-context tier as one, where it has
    /// none of its own) and its peak windows.
    pub fn rules(&self, id: &str, day: i32) -> (Vec<ContextTier>, Vec<PeakWindow>) {
        let Some(priced) = self.rates_of(id) else { return (Vec::new(), Vec::new()) };
        let Some(standard) = priced.at(0, day) else { return (Vec::new(), Vec::new()) };
        let mut tiers = standard.row.context_tiers.clone();
        if tiers.is_empty() {
            if let Some(long) = priced.at(1, day).filter(|long| long.tier_over.is_some()) {
                if let Some(rate) = self.rate(id, 1, day) {
                    tiers.push(ContextTier {
                        above_tokens: long.tier_over.unwrap_or_default(),
                        usd_in: rate.usd_in,
                        usd_out: rate.usd_out,
                        usd_cache_read: Some(rate.usd_read),
                        usd_write_short: Some(rate.usd_write_short),
                        usd_write_long: Some(rate.usd_write_long),
                    });
                }
            }
        }
        (tiers, standard.row.peak_windows.clone())
    }

    /// Whether a model's rate for a tier changes on some day after `d0` and
    /// up to `d1`.
    /// The id a model's rates are kept under (itself, or what it is
    /// priced as), or none when it has no price.
    pub fn rated_id(&self, id: &str) -> Option<String> {
        if self.models.get(id).is_some_and(|p| p.has_rates()) {
            return Some(id.to_owned());
        }
        let resolved = self.resolve(id);
        let as_id = resolved.estimated_as.unwrap_or(resolved.id);
        self.models.get(&as_id).filter(|p| p.has_rates()).map(|_| as_id)
    }

    /// The days a model's rate for a tier changes on, oldest first.
    pub fn change_days(&self, id: &str, tier: u8) -> Vec<i32> {
        let Some(priced) = self.rates_of(id) else { return Vec::new() };
        let base = (tier & 3) as usize;
        let mut days: Vec<i32> = [0, base].iter().flat_map(|&t| priced.bundled[t].iter().chain(priced.own[t].iter()).map(|dated| dated.from)).collect();
        days.sort_unstable();
        days.dedup();
        days
    }

    pub fn changes_within(&self, id: &str, tier: u8, d0: i32, d1: i32) -> bool {
        let Some(priced) = self.rates_of(id) else { return false };
        let base = (tier & 3) as usize;
        [0, base].iter().any(|&t| priced.bundled[t].iter().chain(priced.own[t].iter()).any(|dated| dated.from > d0 && dated.from <= d1))
    }

    /// The models the book prices, with their names and providers.
    pub fn models(&self) -> Vec<ModelInfo> {
        let mut out: Vec<ModelInfo> = self
            .models
            .iter()
            .filter(|(_, p)| p.has_rates())
            .map(|(id, p)| p.info.clone().unwrap_or_else(|| ModelInfo { id: id.clone(), name: id.clone(), provider: family(None, Some(id)), geo_us: 1.0 }))
            .collect();
        out.sort_by(|a, b| a.provider.cmp(&b.provider).then(a.id.cmp(&b.id)));
        out
    }
}

/// The book's two hashes ([`Book::hash`], [`Book::rules`]), the same for the
/// same rows in any order.
fn book_hashes(rows: &[PriceRow], aliases: &[(String, String, bool)]) -> (String, String) {
    let mut full: Vec<String> = rows.iter().map(|row| format!("{row:?}")).collect();
    full.extend(aliases.iter().map(|alias| format!("{alias:?}")));
    let mut rules: Vec<String> = rows
        .iter()
        .map(|row| {
            let mut tiers: Vec<u64> = row.context_tiers.iter().map(|tier| tier.above_tokens).collect();
            tiers.sort_unstable();
            let windows: Vec<(Vec<WeekDay>, u16, u16, &str)> = row.peak_windows.iter().map(|w| (w.days.clone(), w.start_minute, w.end_minute, w.tz.trim())).collect();
            format!("{}|{}|{}|{}|{:?}|{:?}|{:?}", row.model, row.tier, row.from, row.origin, row.tier_over, tiers, windows)
        })
        .collect();
    rules.extend(aliases.iter().map(|alias| format!("{alias:?}")));
    let digest = |mut list: Vec<String>| {
        list.sort_unstable();
        let mut hasher = Sha256::new();
        for item in &list {
            hasher.update(item.as_bytes());
            hasher.update([0]);
        }
        format!("{:x}", hasher.finalize())[..16].to_owned()
    };
    (digest(full), digest(rules))
}

impl Priced {
    fn has_rates(&self) -> bool {
        self.bundled.iter().chain(self.own.iter()).any(|list| !list.is_empty())
    }

    fn has_tier(&self, tier: usize) -> bool {
        !self.bundled[tier].is_empty() || !self.own[tier].is_empty()
    }

    /// A price of a row in force: its own, else (a member's own row) the
    /// bundled row of its tier on that day's, scaled by their input rates.
    fn field(&self, dated: &Dated, tier: usize, day: i32, pick: fn(&PriceRow) -> Option<f64>) -> Option<f64> {
        if let Some(v) = pick(&dated.row) {
            return Some(v);
        }
        if dated.row.origin != 2 {
            return None;
        }
        let bundled = self.bundled[tier].iter().rev().find(|b| b.from <= day)?;
        let v = pick(&bundled.row)?;
        Some(if bundled.row.usd_in > 0.0 { v * dated.row.usd_in / bundled.row.usd_in } else { v })
    }

    /// The same from the standard row, for a row of another tier, scaled
    /// by the two input rates.
    fn scaled_from_standard(&self, dated: &Dated, standard: Option<&Dated>, tier: usize, day: i32, pick: fn(&PriceRow) -> Option<f64>) -> Option<f64> {
        let std = standard.filter(|std| tier != 0 && !std::ptr::eq(*std, dated))?;
        let v = self.field(std, 0, day, pick)?;
        Some(if std.row.usd_in > 0.0 { v * dated.row.usd_in / std.row.usd_in } else { v })
    }

    /// The row in force: the member's own from its day on, else the
    /// bundled one.
    fn at(&self, tier: usize, day: i32) -> Option<&Dated> {
        fn latest(list: &[Dated], day: i32) -> Option<&Dated> {
            list.iter().rev().find(|dated| dated.from <= day)
        }
        latest(&self.own[tier], day).or_else(|| latest(&self.bundled[tier], day))
    }
}

/// What some tokens are worth at a rate, by category, and what their cache
/// reads saved against fresh input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Value {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub saved: f64,
}

impl Value {
    pub fn total(&self) -> f64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    pub fn add(&mut self, other: &Value) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        self.saved += other.saved;
    }
}

/// The formula: reasoning is inside output and never priced again.
pub fn value(tokens: &Tokens, rate: &Rate) -> Value {
    let m = 1e6;
    Value {
        input: tokens.input as f64 * rate.usd_in / m,
        output: tokens.output as f64 * rate.usd_out / m,
        cache_read: tokens.cache_read as f64 * rate.usd_read / m,
        cache_write: (tokens.cache_write_short as f64 * rate.usd_write_short + tokens.cache_write_long as f64 * rate.usd_write_long) / m,
        saved: tokens.cache_read as f64 * (rate.usd_in - rate.usd_read).max(0.0) / m,
    }
}

/// Rounded to cents.
pub fn cents(usd: f64) -> f64 {
    (usd * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> i32 {
        date_day(text).unwrap()
    }

    fn million(input: u64, output: u64) -> Tokens {
        Tokens { input: input * 1_000_000, output: output * 1_000_000, ..Tokens::default() }
    }

    #[test]
    fn the_bundled_book_reads_and_every_row_is_sound() {
        let b = bundled();
        assert!(b.rows.len() > 60, "{}", b.rows.len());
        for row in &b.rows {
            assert!(date_day(&row.from).is_some(), "{row:?}");
            assert!(row.usd_in >= 0.0 && row.usd_out >= row.usd_in, "{row:?}");
            assert!(row.tier <= 3);
            assert_eq!(row.tier == 1, row.tier_over.is_some(), "{row:?}");
        }
        let book = Book::bundled_only();
        for model in ["claude-opus-5-5", "claude-haiku-5-5", "gpt-6.2-astra", "gpt-6.1-terra", "gemini-4-carbon", "gemini-3.8-flash", "o3"] {
            assert!(book.resolve(model).priced, "{model}");
        }
        assert_eq!(book.info("claude-opus-5-5"), ("Claude Opus 5.5".into(), "anthropic".into()));
        // Every bundled row is a price the member could have set.
        for row in &b.rows {
            let change = pill_proto::usage::UsageChange::Price {
                model: row.model.clone(),
                tier: row.tier,
                from: row.from.clone(),
                usd_in: row.usd_in,
                usd_out: row.usd_out,
                usd_cache_read: row.usd_cache_read,
                usd_write_short: row.usd_write_short,
                usd_write_long: row.usd_write_long,
                tier_over: row.tier_over,
                context_tiers: row.context_tiers.clone(),
                peak_windows: row.peak_windows.clone(),
            };
            assert_eq!(pill_proto::usage::check_price(&change, &|tz| Zone::parse(tz).is_some()), Ok(()), "{row:?}");
        }
        // No bundled price reads a cache hit dearer than input or a write,
        // on any tier, on any day a row of it takes effect.
        for info in &b.models {
            let days: Vec<i32> = b.rows.iter().filter(|row| row.model == info.id).filter_map(|row| date_day(&row.from)).collect();
            for d in days {
                for tier in [0, 1, 2, 3, GEO_US] {
                    let Some(rate) = book.rate(&info.id, tier, d) else { continue };
                    assert!(rate.usd_read <= rate.usd_in, "{} tier {tier}: read {} > in {}", info.id, rate.usd_read, rate.usd_in);
                    assert!(rate.usd_read <= rate.usd_write_short, "{} tier {tier}: read {} > write_short {}", info.id, rate.usd_read, rate.usd_write_short);
                    assert!(rate.usd_read <= rate.usd_write_long, "{} tier {tier}: read {} > write_long {}", info.id, rate.usd_read, rate.usd_write_long);
                    assert!(rate.usd_write_short >= rate.usd_in, "{} tier {tier}: write_short {} < in {}", info.id, rate.usd_write_short, rate.usd_in);
                    assert!(rate.usd_write_long >= rate.usd_in, "{} tier {tier}: write_long {} < in {}", info.id, rate.usd_write_long, rate.usd_in);
                }
                assert!(book.rate_anomalies(&info.id, d).is_empty(), "{}: {:?}", info.id, book.rate_anomalies(&info.id, d));
            }
        }
    }

    #[test]
    fn gpt_6_3_astra_is_priced_on_every_tier_and_by_its_effort_names() {
        let book = Book::bundled_only();
        let d = day("2026-12-13");
        for raw in ["gpt-6.3-astra", "openai/gpt-6.3-astra", "gpt-6.3-astra-ultra", "gpt-6.3-astra-persistent", "gpt-6.3-astra-high"] {
            let r = book.resolve(raw);
            assert_eq!((r.id.as_str(), r.priced, r.estimated_as.as_deref()), ("gpt-6.3-astra", true, None), "{raw}");
        }
        assert_eq!(book.info("gpt-6.3-astra"), ("GPT-6.3 Astra".into(), "openai".into()));
        rate_is(book.rate("gpt-6.3-astra", 0, d).unwrap(), [8.0, 40.0, 0.40, 10.0, 20.0]);
        rate_is(book.rate("gpt-6.3-astra", 1, d).unwrap(), [16.0, 60.0, 0.80, 20.0, 40.0]);
        rate_is(book.rate("gpt-6.3-astra", 2, d).unwrap(), [16.0, 80.0, 0.80, 20.0, 40.0]);
        rate_is(book.rate("gpt-6.3-astra", 3, d).unwrap(), [4.0, 20.0, 0.20, 5.0, 10.0]);
        rate_is(book.rate("gpt-6.3-astra", GEO_US, d).unwrap(), [8.8, 44.0, 0.44, 11.0, 22.0]);
        // Above 272K is long context; fast and batch where asked.
        assert_eq!(book.tier_for("gpt-6.3-astra", 272_000, false, false, false, d), 0);
        assert_eq!(book.tier_for("gpt-6.3-astra", 272_001, false, false, false, d), 1);
        assert_eq!(book.tier_for("gpt-6.3-astra", 10, true, false, false, d), 2);
        assert_eq!(book.tier_for("gpt-6.3-astra", 10, false, true, false, d), 3);
        assert_eq!(book.context_tier_threshold("gpt-6.3-astra", 1, d), Some(272_000));
        assert_eq!(book.context_tier_threshold("gpt-6.3-astra", 0, d), None);
        // The new suffixes name no other model of the book's.
        assert!(!book.resolve("gpt-5.5-pro").priced);
    }

    #[test]
    fn gemini_helium_is_priced_on_every_tier_and_by_its_effort_and_alias_names() {
        let book = Book::bundled_only();
        let d = day("2026-12-20");
        for raw in [
            "gemini-helium",
            "google/gemini-helium",
            "ag/gemini-helium-high",
            "antigravity/gemini-helium-xhigh",
            "gemini-helium-minimal",
            "gemini-helium-low",
            "gemini-helium-medium",
            "openrouter/google/gemini-helium",
            "gemini-4-helium",
        ] {
            let r = book.resolve(raw);
            assert_eq!((r.id.as_str(), r.priced, r.estimated_as.as_deref()), ("gemini-helium", true, None), "{raw}");
        }
        assert_eq!(book.info("gemini-helium"), ("Gemini Helium".into(), "google".into()));
        assert_eq!(book.price_source("gemini-helium"), Some("bundled"));
        // Implicit caching only: a write with no price bills as its input.
        rate_is(book.rate("gemini-helium", 0, d).unwrap(), [1.5, 7.5, 0.075, 1.5, 1.5]);
        rate_is(book.rate("gemini-helium", 2, d).unwrap(), [2.7, 13.5, 0.135, 2.7, 2.7]);
        rate_is(book.rate("gemini-helium", 3, d).unwrap(), [0.75, 3.75, 0.0375, 0.75, 0.75]);
        // A flat 1M window: no long-context cliff. Fast and batch where asked.
        assert_eq!(book.tier_for("gemini-helium", 900_000, false, false, false, d), 0);
        assert_eq!(book.context_tier_threshold("gemini-helium", 1, d), None);
        assert_eq!(book.tier_for("gemini-helium", 10, true, false, false, d), 2);
        assert_eq!(book.tier_for("gemini-helium", 10, false, true, false, d), 3);
        assert!(book.rate_anomalies("gemini-helium", d).is_empty(), "{:?}", book.rate_anomalies("gemini-helium", d));
    }

    /// From 12 Jan 2027 Google bills a cache write on every Gemini 4 model
    /// at 1.25x its tier's input; the day before, a write is still billed
    /// as input. Gemini Helium is not named a Gemini 4 model, and keeps
    /// its implicit-caching price.
    #[test]
    fn gemini_4_cache_writes_cost_a_quarter_more_than_input_from_12_jan_2027() {
        let book = Book::bundled_only();
        let (before, on) = (day("2027-01-11"), day("2027-01-12"));
        for (id, [inp, out, read]) in [
            ("gemini-4-carbon", [4.0, 20.0, 0.20]),
            ("gemini-4-argon", [4.0, 20.0, 0.20]),
            ("gemini-4-neon", [3.0, 15.0, 0.15]),
            ("gemini-4-neon-control", [3.0, 15.0, 0.15]),
            ("gemini-4-hydrogen", [1.5, 7.5, 0.075]),
        ] {
            rate_is(book.rate(id, 0, before).unwrap(), [inp, out, read, inp, inp]);
            rate_is(book.rate(id, 0, on).unwrap(), [inp, out, read, inp * 1.25, inp * 1.25]);
            assert!(book.rate_anomalies(id, on).is_empty(), "{id}: {:?}", book.rate_anomalies(id, on));
            // A million tokens written costs a quarter more than read in.
            let written = Tokens { cache_write_short: 1_000_000, ..Tokens::default() };
            assert!(near(value(&written, &book.rate(id, 0, on).unwrap()).cache_write, inp * 1.25), "{id}");
        }
        assert!(near(book.rate("gemini-4-neon", 0, on).unwrap().usd_write_short, 3.75));
        // Carbon's 1 Dec 2026 rise still stands between the two.
        rate_is(book.rate("gemini-4-carbon", 0, day("2026-11-30")).unwrap(), [2.0, 10.0, 0.10, 2.0, 2.0]);
        // A name the router or a harness writes reaches the same price.
        rate_is(book.rate(&book.resolve("antigravity/gemini-4-neon-high").id, 0, on).unwrap(), [3.0, 15.0, 0.15, 3.75, 3.75]);
        for tier in [0, 2, 3] {
            let (b, o) = (book.rate("gemini-helium", tier, before).unwrap(), book.rate("gemini-helium", tier, on).unwrap());
            assert_eq!((b.usd_write_short, b.usd_write_long), (o.usd_write_short, o.usd_write_long), "tier {tier}");
            assert!(near(o.usd_write_short, o.usd_in), "tier {tier}: a Helium write bills as its input");
        }
    }

    #[test]
    fn gemini_4_neon_control_is_bundled_apart_from_gemini_4_neon() {
        let book = Book::bundled_only();
        let d = day("2026-12-13");
        let control = book.resolve("gemini-4-neon-control");
        assert_eq!((control.id.as_str(), control.priced, control.estimated_as.as_deref()), ("gemini-4-neon-control", true, None), "its own id, so A/B usage stays apart");
        assert_eq!(book.resolve("gemini-4-neon").id, "gemini-4-neon");
        assert_eq!(book.info("gemini-4-neon-control"), ("Gemini 4 Neon Control".into(), "google".into()));
        rate_is(book.rate("gemini-4-neon-control", 0, d).unwrap(), [3.0, 15.0, 0.15, 3.0, 3.0]);
        assert_eq!(book.price_source("gemini-4-neon-control"), Some("bundled"));
        assert!(book.rate_anomalies("gemini-4-neon-control", d).is_empty());
        // The override the live store held: no cache read of its own, writes
        // at 0.15. Its read now comes from the bundled row, but a write at a
        // twentieth of the input is not a price a provider bills: told.
        let own = |read: Option<f64>| PriceRow {
            model: "gemini-4-neon-control".into(),
            tier: 0,
            from: "2026-12-01".into(),
            usd_in: 3.0,
            usd_out: 15.0,
            usd_cache_read: read,
            usd_write_short: Some(0.15),
            usd_write_long: Some(0.15),
            source: "own".into(),
            fetched: "x".into(),
            origin: 2,
            ..PriceRow::default()
        };
        let book = with(vec![own(None)]);
        rate_is(book.rate("gemini-4-neon-control", 0, d).unwrap(), [3.0, 15.0, 0.15, 0.15, 0.15]);
        assert_eq!(book.rate_anomalies("gemini-4-neon-control", d), vec![CACHE_WRITE_SHORT_BELOW_INPUT, CACHE_WRITE_LONG_BELOW_INPUT]);
        assert_eq!(book.rate("gemini-4-neon-control", 0, d).unwrap().usd_write_short, 0.15, "kept as set");
        // A read set above the writes and the input too: every one told.
        let book = with(vec![own(Some(3.5))]);
        assert_eq!(
            book.rate_anomalies("gemini-4-neon-control", d),
            vec![CACHE_READ_EXCEEDS_INPUT, CACHE_READ_EXCEEDS_WRITE_SHORT, CACHE_READ_EXCEEDS_WRITE_LONG, CACHE_WRITE_SHORT_BELOW_INPUT, CACHE_WRITE_LONG_BELOW_INPUT]
        );
        assert_eq!(book.rate("gemini-4-neon-control", 0, d).unwrap().usd_read, 3.5, "the member's own price is not dropped");
        assert_eq!(book.price_source("gemini-4-neon-control"), Some("own"));
        // Before its day the bundled row bills, soundly.
        assert!(book.rate_anomalies("gemini-4-neon-control", day("2026-11-30")).is_empty());
    }

    #[test]
    fn the_neon_control_arm_muse_and_glm_5_3_are_priced_by_their_harness_names() {
        let book = Book::bundled_only();
        let d = day("2026-12-21");
        // [name, model, provider, display, in, out, read]
        let cases: [(&str, &str, &str, &str, f64, f64, f64); 9] = [
            ("gemini-4-neon-c", "gemini-4-neon-control", "google", "Gemini 4 Neon Control", 3.0, 15.0, 0.15),
            ("muse-wonder-1.0", "muse-wonder-1.0", "meta", "Muse Wonder 1.0", 4.0, 20.0, 0.20),
            ("muse-wonder-1.0-contributor", "muse-wonder-1.0", "meta", "Muse Wonder 1.0", 4.0, 20.0, 0.20),
            ("muse-spark-1.3", "muse-spark-1.3", "meta", "Muse Spark 1.3", 1.25, 4.25, 0.15),
            ("muse-spark-1.3-contributor", "muse-spark-1.3", "meta", "Muse Spark 1.3", 1.25, 4.25, 0.15),
            // No cache read of its own: billed as input.
            ("muse-ember-1.1", "muse-ember-1.1", "meta", "Muse Ember 1.1", 0.07, 0.35, 0.07),
            ("glm-5.3", "glm-5.3", "zhipu", "GLM 5.3", 1.40, 4.40, 0.26),
            ("glm-5.3-flash", "glm-5.3-flash", "zhipu", "GLM 5.3 Flash", 0.15, 0.50, 0.03),
            ("glm-5.3-flashx", "glm-5.3-flashx", "zhipu", "GLM 5.3 FlashX", 0.37, 1.25, 0.075),
        ];
        for (name, model, provider, display, usd_in, usd_out, usd_read) in cases {
            let r = book.resolve(name);
            assert_eq!((r.id.as_str(), r.priced, r.estimated_as.as_deref()), (model, true, None), "{name}");
            // No separate cache-write fee: a write is billed as input.
            rate_is(book.rate(name, 0, d).unwrap(), [usd_in, usd_out, usd_read, usd_in, usd_in]);
            assert_eq!(book.info(name), (display.into(), provider.into()), "{name}");
            assert_eq!(book.price_source(name), Some("bundled"), "{name}");
            assert!(book.rate_anomalies(name, d).is_empty(), "{name}: {:?}", book.rate_anomalies(name, d));
            assert_eq!(book.rated_id(name).as_deref(), Some(model), "{name}");
        }
        // The control arm stays apart from the model it is tested against.
        assert_eq!(book.resolve("gemini-4-neon").id, "gemini-4-neon");
        assert_eq!(book.resolve("ag/gemini-4-neon-c").id, "gemini-4-neon-control", "as Antigravity writes it");
        // A snapshot keeps its own name with its model's provider; so does a
        // dated id of a model, which is no alias.
        let preview = book.resolve("muse-wonder-1.0-preview");
        assert_eq!((preview.priced, preview.estimated_as.as_deref()), (true, Some("muse-wonder-1.0")));
        assert_eq!(book.info("muse-wonder-1.0-preview"), ("muse-wonder-1.0-preview".into(), "meta".into()));
        assert_eq!(book.info("claude-opus-5-5-20261221"), ("claude-opus-5-5-20261221".into(), "anthropic".into()));
        // A name nothing prices is shown as written.
        assert_eq!(book.info("muse-nova-9"), ("muse-nova-9".into(), "unknown".into()));
    }

    #[test]
    fn an_inverted_rate_in_a_context_tier_or_peak_window_is_told() {
        let d = day("2026-11-30");
        // Sound at its base rates; above 100K a cache read dearer than the
        // tier's input.
        let tiers = vec![ctier(100_000, [Some(6.0), Some(22.5), Some(9.0), Some(7.5), Some(12.0)])];
        let book = with(vec![acme_row("acme-1", tiers, Vec::new())]);
        rate_is(book.rate("acme-1", 0, d).unwrap(), [3.0, 15.0, 0.3, 3.75, 6.0]);
        assert_eq!(book.rate_anomalies("acme-1", d), vec![CACHE_READ_EXCEEDS_INPUT, CACHE_READ_EXCEEDS_WRITE_SHORT]);
        // A peak window that writes below its input.
        let windows = vec![pw(&WEEKDAYS, 540, 1020, "UTC", None, [Some(3.0), None, None, Some(1.0), None])];
        let book = with(vec![acme_row("acme-1", Vec::new(), windows)]);
        assert_eq!(book.rate_anomalies("acme-1", d), vec![CACHE_WRITE_SHORT_BELOW_INPUT]);
        // A sound context tier and window: nothing.
        let tiers = vec![ctier(100_000, [Some(6.0), Some(22.5), Some(0.6), Some(7.5), Some(12.0)])];
        let windows = vec![pw(&WEEKDAYS, 540, 1020, "UTC", Some(1.5), NONE)];
        assert!(with(vec![acme_row("acme-1", tiers, windows)]).rate_anomalies("acme-1", d).is_empty());
    }

    #[test]
    fn long_context_tiers_are_told_with_their_threshold_and_standard_tier() {
        let d = day("2026-12-13");
        let book = Book::bundled_only();
        assert!(!is_long_context_tier(0) && !is_long_context_tier(2) && !is_long_context_tier(3) && !is_long_context_tier(GEO_US | (1 << PEAK_SHIFT)));
        assert!(is_long_context_tier(1) && is_long_context_tier(1 | GEO_US) && is_long_context_tier(1 << CTX_SHIFT) && is_long_context_tier(2 | (2 << CTX_SHIFT)));
        assert_eq!(standard_context_tier(1), 0);
        assert_eq!(standard_context_tier(1 | GEO_US | (1 << PEAK_SHIFT)), GEO_US | (1 << PEAK_SHIFT));
        assert_eq!(standard_context_tier(2 | (3 << CTX_SHIFT) | (2 << PEAK_SHIFT)), 2 | (2 << PEAK_SHIFT));
        assert_eq!(standard_context_tier(3 | GEO_US), 3 | GEO_US);
        assert_eq!(book.context_tier_threshold("claude-haiku-5-5", 1, d), Some(100_000));
        assert_eq!(book.context_tier_threshold("claude-sonnet-4-5", 1 | GEO_US, d), Some(200_000));
        assert_eq!(book.context_tier_threshold("claude-opus-5-5", 1, d), None, "no long-context price");
        assert_eq!(book.context_tier_threshold("kimi-k3", 1, d), None, "unpriced");
        // A price's own context tiers: the level's threshold, the highest
        // past them.
        let tiers = vec![ctier(100_000, [Some(4.5), Some(18.0), None, None, None]), ctier(200_000, [Some(6.0), Some(22.5), None, None, None])];
        let book = with(vec![acme_row("acme-1", tiers, Vec::new())]);
        assert_eq!(book.context_tier_threshold("acme-1", 1 << CTX_SHIFT, d), Some(100_000));
        assert_eq!(book.context_tier_threshold("acme-1", 2 << CTX_SHIFT, d), Some(200_000));
        assert_eq!(book.context_tier_threshold("acme-1", 7 << CTX_SHIFT, d), Some(200_000));
        rate_is(book.rate("acme-1", standard_context_tier(2 << CTX_SHIFT), d).unwrap(), [3.0, 15.0, 0.3, 3.75, 6.0]);
    }

    #[test]
    fn a_dated_change_applies_from_its_day_only() {
        let book = Book::bundled_only();
        let before = book.rate("gemini-4-carbon", 0, day("2026-11-30")).unwrap();
        let after = book.rate("gemini-4-carbon", 0, day("2026-12-01")).unwrap();
        assert_eq!((before.usd_in, before.usd_out, before.usd_read), (2.0, 10.0, 0.10));
        assert_eq!((after.usd_in, after.usd_out, after.usd_read), (4.0, 20.0, 0.20));
        assert!(book.changes_within("gemini-4-carbon", 0, day("2026-11-29"), day("2026-12-05")));
        assert!(!book.changes_within("gemini-4-carbon", 0, day("2026-12-01"), day("2026-12-05")));
        let flash = |d: &str| book.rate("gemini-3.8-flash", 0, day(d)).unwrap().usd_in;
        assert_eq!((flash("2026-12-31"), flash("2027-01-01")), (0.75, 1.5));
        // Gemini writes no cache by request: a write is input.
        assert_eq!(before.usd_write_short, 2.0);
    }

    #[test]
    fn prompt_size_picks_the_long_context_tier() {
        let book = Book::bundled_only();
        let d = day("2026-11-27");
        // Haiku 5.5 above 100K.
        assert_eq!(book.tier_for("claude-haiku-5-5", 100_000, false, false, false, d), 0);
        assert_eq!(book.tier_for("claude-haiku-5-5", 100_001, false, false, false, d), 1);
        let long = book.rate("claude-haiku-5-5", 1, d).unwrap();
        assert_eq!((long.usd_in, long.usd_out, long.usd_read, long.usd_write_short, long.usd_write_long), (0.5, 2.5, 0.05, 0.625, 1.0));
        // OpenAI above 272K.
        assert_eq!(book.tier_for("gpt-6.2-astra", 272_000, false, false, false, d), 0);
        assert_eq!(book.tier_for("gpt-6.2-astra", 272_001, false, false, false, d), 1);
        assert_eq!(book.rate("gpt-6.2-astra", 1, d).unwrap().usd_out, 60.0);
        // Opus 5.5 bills the whole million at standard rates.
        assert_eq!(book.tier_for("claude-opus-5-5", 900_000, false, false, false, d), 0);
        // Fast mode where the model has a fast rate; its cache prices scale.
        assert_eq!(book.tier_for("claude-opus-5-5", 10, true, false, false, d), 2);
        let fast = book.rate("claude-opus-5-5", 2, d).unwrap();
        assert_eq!((fast.usd_in, fast.usd_out, fast.usd_read, fast.usd_write_short), (8.0, 40.0, 0.4, 10.0));
        assert_eq!(book.tier_for("claude-sonnet-4-5", 10, true, false, false, d), 0, "no fast rate: standard");
        // Batch is half.
        assert_eq!(book.rate("gpt-6.1-sol", 3, d).unwrap().usd_in, 1.0);
        // US-only: a tenth more on 4.6+ models, none on older ones.
        let geo = book.rate("claude-opus-5-5", GEO_US, d).unwrap();
        assert!((geo.usd_in - 4.4).abs() < 1e-9);
        assert_eq!(book.rate("claude-sonnet-4-5", GEO_US, d).unwrap().usd_in, 3.0);
    }

    /// Claude Opus 5.6 and Sonnet 5.6 at their list prices: standard rates
    /// over the whole million, no fast rate yet, a tenth more US-only.
    #[test]
    fn claude_5_6_is_priced_at_its_list_rates() {
        let book = Book::bundled_only();
        let d = day("2026-12-21");
        let rates = |id: &str, tier: u8| {
            let r = book.rate(id, tier, d).unwrap();
            (r.usd_in, r.usd_out, r.usd_read, r.usd_write_short, r.usd_write_long)
        };
        assert_eq!(rates("claude-opus-5-6", 0), (4.0, 20.0, 0.2, 5.0, 8.0));
        assert_eq!(rates("claude-sonnet-5-6", 0), (2.0, 10.0, 0.1, 2.5, 4.0));
        assert_eq!(book.info("claude-opus-5-6"), ("Claude Opus 5.6".into(), "anthropic".into()));
        assert_eq!(book.info("claude-sonnet-5-6"), ("Claude Sonnet 5.6".into(), "anthropic".into()));
        for id in ["claude-opus-5-6", "claude-sonnet-5-6"] {
            assert!(book.resolve(id).priced, "{id}");
            assert_eq!(book.tier_for(id, 900_000, false, false, false, d), 0, "{id}: no long-context price");
            assert_eq!(book.tier_for(id, 10, true, false, false, d), 0, "{id}: no fast rate: standard");
        }
        let (opus, sonnet) = (book.rate("claude-opus-5-6", GEO_US, d).unwrap(), book.rate("claude-sonnet-5-6", GEO_US, d).unwrap());
        assert!((opus.usd_in - 4.4).abs() < 1e-9 && (opus.usd_out - 22.0).abs() < 1e-9, "{opus:?}");
        assert!((sonnet.usd_in - 2.2).abs() < 1e-9 && (sonnet.usd_out - 11.0).abs() < 1e-9, "{sonnet:?}");
        for (raw, id) in [("anthropic/claude-opus-5.6", "claude-opus-5-6"), ("claude-opus-5-6[1m]", "claude-opus-5-6"), ("anthropic/claude-sonnet-5.6", "claude-sonnet-5-6"), ("claude-sonnet-5-6[1m]", "claude-sonnet-5-6")] {
            assert_eq!(book.resolve(raw).id, id, "{raw}");
        }
    }

    #[test]
    fn reasoning_is_priced_once_and_cache_reads_save() {
        let book = Book::bundled_only();
        let rate = book.rate("gpt-6.1-sol", 0, day("2026-11-27")).unwrap();
        let tokens = Tokens { input: 1_000_000, output: 1_000_000, reasoning: 600_000, cache_read: 10_000_000, ..Tokens::default() };
        let v = value(&tokens, &rate);
        assert_eq!((v.input, v.output, v.cache_read), (2.0, 10.0, 1.0));
        assert!((v.total() - 13.0).abs() < 1e-9, "reasoning is not added: {v:?}");
        assert!((v.saved - 19.0).abs() < 1e-9);
        let rate = book.rate("claude-opus-5-5", 0, day("2026-11-27")).unwrap();
        let writes = Tokens { cache_write_short: 1_000_000, cache_write_long: 1_000_000, ..Tokens::default() };
        assert_eq!(value(&writes, &rate).cache_write, 13.0);
        assert_eq!(value(&million(1, 1), &rate).total(), 24.0);
    }

    #[test]
    fn a_members_own_price_beats_the_book_from_its_day() {
        let b = bundled();
        let mut rows = b.rows.clone();
        rows.push(PriceRow {
            model: "claude-opus-5-5".into(),
            tier: 0,
            from: "2026-11-01".into(),
            tier_over: None,
            usd_in: 1.0,
            usd_out: 2.0,
            usd_cache_read: None,
            usd_write_short: None,
            usd_write_long: None,
            context_tiers: Vec::new(),
            peak_windows: Vec::new(),
            source: "own".into(),
            fetched: "2026-11-27".into(),
            origin: 2,
        });
        rows.push(PriceRow { model: "kimi-k3".into(), tier: 0, from: "2026-01-01".into(), tier_over: None, usd_in: 0.6, usd_out: 2.5, usd_cache_read: Some(0.15), usd_write_short: None, usd_write_long: None, context_tiers: Vec::new(), peak_windows: Vec::new(), source: "own".into(), fetched: "x".into(), origin: 2 });
        let book = Book::new("v".into(), "f".into(), rows, &b.models, Vec::new());
        assert_eq!(book.rate("claude-opus-5-5", 0, day("2026-10-31")).unwrap().usd_in, 4.0);
        let own = book.rate("claude-opus-5-5", 0, day("2026-11-01")).unwrap();
        // No cache prices of its own: the book's, scaled by the inputs
        // (4.00 → 1.00), so a cache read keeps its discount.
        assert_eq!((own.usd_in, own.usd_out), (1.0, 2.0));
        assert!((own.usd_read - 0.05).abs() < 1e-12 && (own.usd_write_short - 1.25).abs() < 1e-12 && (own.usd_write_long - 2.0).abs() < 1e-12, "{own:?}");
        // Its fast tier, with no row of the member's, scales the standard row in force.
        let fast = book.rate("claude-opus-5-5", 2, day("2026-11-01")).unwrap();
        assert_eq!(fast.usd_in, 8.0);
        assert!(book.resolve("kimi-k3").priced);
        assert_eq!(book.rate("kimi-k3", 0, day("2026-11-27")).unwrap().usd_read, 0.15);
    }

    #[test]
    fn names_resolve_exactly_by_estimate_or_not_at_all() {
        let book = Book::bundled_only();
        assert_eq!(book.resolve("anthropic/claude-opus-5.5[1m]"), Resolved { id: "claude-opus-5-5".into(), priced: true, estimated_as: None });
        assert_eq!(book.resolve("claude-opus-5-5-20261101").id, "claude-opus-5-5");
        assert_eq!(book.resolve("gemini-4-neon-high").id, "gemini-4-neon", "an effort level is the same model");
        assert_eq!(book.resolve("claude-sonnet-4-5-thinking").id, "claude-sonnet-4-5");
        assert_eq!(book.resolve("gemini-3.1-pro").id, "gemini-3.1-pro-preview", "an alias");
        let estimated = book.resolve("gpt-6.1-sol-preview");
        assert_eq!((estimated.priced, estimated.estimated_as.as_deref()), (true, Some("gpt-6.1-sol")));
        assert_eq!(book.rate("gpt-6.1-sol-preview", 0, day("2026-11-27")).unwrap().usd_in, 2.0);
        assert_eq!(book.resolve("gpt-6.1-sol-0925").estimated_as.as_deref(), Some("gpt-6.1-sol"));
        assert_eq!(book.resolve("gpt-6.1-sol-preview-2026-11").estimated_as.as_deref(), Some("gpt-6.1-sol"));
        // Another variant is another model: never priced as the base one.
        for variant in ["gpt-5.5-pro", "gpt-6.1-sol-pro", "gpt-6.1-sol-codex", "gpt-6.1-sol-mini", "gpt-6.1-sol-pro-2026"] {
            let r = book.resolve(variant);
            assert!(!r.priced && r.estimated_as.is_none(), "{variant}: {r:?}");
            assert!(book.rate(variant, 0, day("2026-11-27")).is_none(), "{variant}");
        }
        let unknown = book.resolve("kimi-k3");
        assert!(!unknown.priced && unknown.estimated_as.is_none());
        assert!(book.rate("kimi-k3", 0, day("2026-11-27")).is_none(), "never a silent $0");
    }

    /// Every major model of every supported harness is priced by the book
    /// however a harness, router or cloud spells it.
    #[test]
    fn every_major_family_resolves_through_prefixes_dates_and_aliases() {
        let book = Book::bundled_only();
        let d = day("2026-11-29");
        let table: &[(&str, &str)] = &[
            // Anthropic: current, earlier and 3.x, as the API, Claude Code,
            // OpenRouter, Bedrock, Vertex and OpenCode write them.
            ("claude-opus-5-5", "claude-opus-5-5"),
            ("anthropic/claude-opus-5.5", "claude-opus-5-5"),
            ("claude-opus-5-5[1m]", "claude-opus-5-5"),
            ("Claude-Opus-5-5-20261101", "claude-opus-5-5"),
            // The bare aliases name what Claude Code 2.1.354 resolves them to.
            ("opus", "claude-opus-5-6"),
            ("claude-opus", "claude-opus-5-6"),
            ("claude-opus-5-6", "claude-opus-5-6"),
            ("anthropic/claude-opus-5.6", "claude-opus-5-6"),
            ("claude-sonnet-5-5", "claude-sonnet-5-5"),
            ("sonnet", "claude-sonnet-5-6"),
            ("claude-sonnet", "claude-sonnet-5-6"),
            ("claude-sonnet-5-6", "claude-sonnet-5-6"),
            ("claude-haiku-5-5", "claude-haiku-5-5"),
            ("claude-fable-5-2", "claude-fable-5-2"),
            ("claude-fable-5", "claude-fable-5"),
            ("claude-mythos-5-2", "claude-mythos-5-2"),
            ("claude-opus-5", "claude-opus-5"),
            ("claude-opus-4-8", "claude-opus-4-8"),
            ("claude-opus-4-6", "claude-opus-4-6"),
            ("claude-opus-4-5@20251101", "claude-opus-4-5"),
            ("claude-opus-4-1-20250805", "claude-opus-4-1"),
            ("claude-opus-4-20250514", "claude-opus-4"),
            ("claude-sonnet-4-20250514", "claude-sonnet-4"),
            ("claude-sonnet-4-6", "claude-sonnet-4-6"),
            ("openrouter/anthropic/claude-sonnet-4.5", "claude-sonnet-4-5"),
            ("anthropic/claude-sonnet-4.5:thinking", "claude-sonnet-4-5"),
            ("us.anthropic.claude-sonnet-4-5-20250929-v1:0", "claude-sonnet-4-5"),
            ("anthropic.claude-haiku-4-5-20251001-v1:0", "claude-haiku-4-5"),
            ("opencode/claude-sonnet-4-5", "claude-sonnet-4-5"),
            ("claude-sonnet-4-5-thinking", "claude-sonnet-4-5"),
            ("Claude Opus 4.5", "claude-opus-4-5"),
            ("claude-3-7-sonnet-20250219", "claude-3-7-sonnet"),
            ("claude-sonnet-3-7", "claude-3-7-sonnet"),
            ("anthropic/claude-3.5-haiku", "claude-3-5-haiku"),
            ("anthropic.claude-3-5-sonnet-20241022-v2:0", "claude-3-5-sonnet"),
            ("claude-3-opus-20240229", "claude-3-opus"),
            ("claude-3-haiku-20240307", "claude-3-haiku"),
            // OpenAI: GPT-6, GPT-5.x, Codex, o-series, as Codex, OpenAI,
            // OpenRouter and OpenCode write them.
            ("gpt-6-sol", "gpt-6-sol"),
            ("gpt-6-luna-xhigh", "gpt-6-luna"),
            ("gpt-6-astra", "gpt-6-astra"),
            ("openai/gpt-6.1-terra", "gpt-6.1-terra"),
            ("gpt-6.1-sol-high", "gpt-6.1-sol"),
            ("gpt-6.2-astra", "gpt-6.2-astra"),
            ("gpt-5.5", "gpt-5.5"),
            ("gpt-5.4", "gpt-5.4"),
            ("gpt-5.3-codex", "gpt-5.3-codex"),
            ("gpt-5.2-codex", "gpt-5.2-codex"),
            ("gpt-5.1-codex-max", "gpt-5.1-codex-max"),
            ("gpt-5.1-codex-max-xhigh", "gpt-5.1-codex-max"),
            ("gpt-5.1-codex-mini", "gpt-5.1-codex-mini"),
            ("openai/gpt-5", "gpt-5"),
            ("gpt-5-2025-08-07", "gpt-5"),
            ("gpt-5-chat-latest", "gpt-5"),
            ("opencode/gpt-5-codex", "gpt-5-codex"),
            ("gpt-5-codex-high", "gpt-5-codex"),
            ("gpt-5-mini", "gpt-5-mini"),
            ("gpt-5-nano", "gpt-5-nano"),
            ("gpt-4.1-2025-04-14", "gpt-4.1"),
            ("gpt-4o-mini", "gpt-4o-mini"),
            ("o3-2025-04-16", "o3"),
            ("o3-pro", "o3-pro"),
            ("o4-mini", "o4-mini"),
            ("codex-mini-latest", "codex-mini"),
            ("openrouter/openai/gpt-oss-120b:free", "gpt-oss-120b"),
            ("gpt-oss-20b-medium", "gpt-oss-20b"),
            // Google: Gemini 4, 3.x, 2.5, 2.0, as Antigravity, Gemini CLI,
            // Vertex and OpenRouter write them.
            ("gemini-4-neon", "gemini-4-neon"),
            ("ag/gemini-4-neon-high", "gemini-4-neon"),
            ("antigravity/gemini-4-neon-low", "gemini-4-neon"),
            ("gemini-4-carbon", "gemini-4-carbon"),
            ("gemini-4-hydrogen", "gemini-4-hydrogen"),
            ("gemini-helium", "gemini-helium"),
            ("gemini-4-helium", "gemini-helium"),
            ("gemini-3.8-flash", "gemini-3.8-flash"),
            ("gemini-3.1-pro", "gemini-3.1-pro-preview"),
            ("gemini/gemini-3.1-pro-preview", "gemini-3.1-pro-preview"),
            ("gemini-3-pro-high", "gemini-3-pro-preview"),
            ("gemini-3-flash", "gemini-3-flash-preview"),
            ("google/gemini-2.5-pro", "gemini-2.5-pro"),
            ("models/gemini-2.5-flash", "gemini-2.5-flash"),
            ("publishers/google/models/gemini-2.5-flash-lite", "gemini-2.5-flash-lite"),
            ("vertex_ai/gemini-2.0-flash", "gemini-2.0-flash"),
            ("openrouter/google/gemini-2.5-pro-preview", "gemini-2.5-pro"),
            // OpenCode and OpenRouter's other models.
            ("opencode/grok-code-fast-1", "grok-code-fast-1"),
            ("opencode/grok-code", "grok-code-fast-1"),
            ("openrouter/moonshotai/kimi-k2", "kimi-k2"),
            ("opencode/qwen3-coder", "qwen3-coder"),
            ("deepseek/deepseek-chat", "deepseek-v3.2"),
        ];
        let mut wrong = Vec::new();
        for (raw, want) in table {
            let r = book.resolve(raw);
            let rated = book.rated_id(raw);
            if !r.priced || rated.as_deref() != Some(*want) || book.rate(raw, 0, d).is_none() || book.price_source(raw) != Some("bundled") {
                wrong.push(format!("{raw}: {r:?}, rated as {rated:?}, want {want}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        // A dated preview of a known model is an estimate of it.
        let preview = book.resolve("gemini-2.5-flash-preview-09-2025");
        assert_eq!((preview.priced, preview.estimated_as.as_deref()), (true, Some("gemini-2.5-flash")));
        // Truly unknown models stay unpriced, whatever their path.
        for raw in ["acme-mystery-1", "opencode/acme-mystery-1", "openrouter/acme/mystery-2:free", "kimi-k3", "gpt-5.5-pro", "deepseek-v3"] {
            let r = book.resolve(raw);
            assert!(!r.priced && book.rate(raw, 0, d).is_none() && book.price_source(raw).is_none(), "{raw}: {r:?}");
        }
        assert_eq!(book.resolve("opencode/acme-mystery-1").id, "acme-mystery-1", "kept under its own name, not the router's");
    }

    #[test]
    fn canonical_names_drop_router_and_cloud_spellings() {
        for (raw, want) in [
            ("openrouter/anthropic/claude-3.7-sonnet:thinking", "claude-3-7-sonnet"),
            ("eu.anthropic.claude-opus-4-1-20250805-v1:0", "claude-opus-4-1"),
            ("global.anthropic.claude-sonnet-4-5-20250929-v1:0", "claude-sonnet-4-5"),
            ("~anthropic/claude-sonnet-latest", "claude-sonnet"),
            ("ag/gemini-4-neon-high", "gemini-4-neon-high"),
            ("deepseek-v3.2", "deepseek-v3.2"),
            ("deepseek-v3", "deepseek-v3"),
            ("Claude Sonnet 4.5", "claude-sonnet-4-5"),
            ("gpt-5.1-codex", "gpt-5.1-codex"),
        ] {
            assert_eq!(canonical(raw), want, "{raw}");
        }
    }

    #[test]
    fn a_members_own_price_makes_an_unknown_model_priced_however_it_is_spelt() {
        let b = bundled();
        let mut rows = b.rows.clone();
        rows.push(PriceRow { model: "acme-mystery-1".into(), tier: 0, from: "2026-01-01".into(), tier_over: None, usd_in: 1.0, usd_out: 3.0, usd_cache_read: None, usd_write_short: None, usd_write_long: None, context_tiers: Vec::new(), peak_windows: Vec::new(), source: "own".into(), fetched: "x".into(), origin: 2 });
        let book = Book::new("v".into(), "f".into(), rows, &b.models, Vec::new());
        for raw in ["acme-mystery-1", "opencode/acme-mystery-1", "openrouter/acme/acme-mystery-1:free", "ACME-Mystery-1"] {
            let r = book.resolve(raw);
            assert!(r.priced, "{raw}: {r:?}");
            assert_eq!(book.price_source(raw), Some("own"), "{raw}");
            assert_eq!(book.rate(raw, 0, day("2026-11-29")).unwrap().usd_out, 3.0, "{raw}");
        }
        // The book's own models keep their source.
        assert_eq!(book.price_source("claude-opus-5-5"), Some("bundled"));
    }

    #[test]
    fn the_plan_catalog_covers_every_supported_harness() {
        let plans = plan_catalog();
        let get = |id: &str| plans.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!((get("claude-pro").usd_month, get("claude-max-5x").usd_month, get("claude-max-20x").usd_month), (20.0, 100.0, 200.0));
        assert_eq!((get("chatgpt-plus").usd_month, get("chatgpt-pro").usd_month), (20.0, 200.0));
        assert_eq!(get("google-ai-ultra").harnesses, vec!["antigravity".to_owned()]);
        assert!(plans.iter().all(|p| !p.harnesses.iter().any(|h| h == "gemini-cli" || h == "acp.gemini")), "Gemini CLI is retired");
        assert_eq!(get("opencode-zen").kind, "payg");
        assert_eq!(get("claude-max-20x").harnesses, vec!["claude-code".to_owned()], "harness is always among harnesses");
        for harness in ["claude-code", "codex", "opencode", "antigravity"] {
            assert!(plans.iter().any(|p| p.harnesses.iter().any(|h| h == harness)), "{harness}");
        }
        for plan in plans {
            assert!(plan.usd_month >= 0.0 && ["subscription", "payg"].contains(&plan.kind.as_str()), "{plan:?}");
            assert_eq!(plan.harnesses[0], plan.harness, "{plan:?}");
        }
        let json = serde_json::to_value(get("claude-max-20x")).unwrap();
        assert_eq!(json, serde_json::json!({ "id": "claude-max-20x", "name": "Claude Max 20x", "harness": "claude-code", "harnesses": ["claude-code"], "provider": "anthropic", "usdMonth": 200.0, "kind": "subscription" }));
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn rate_is(rate: Rate, want: [f64; 5]) {
        let got = [rate.usd_in, rate.usd_out, rate.usd_read, rate.usd_write_short, rate.usd_write_long];
        assert!(got.iter().zip(want).all(|(a, b)| near(*a, b)), "{got:?} is not {want:?}");
    }

    /// The UTC instant of a day at an hour and minute.
    fn at(date: &str, hour: i64, minute: i64) -> i64 {
        day(date) as i64 * DAY_MS + hour * 3_600_000 + minute * 60_000
    }

    fn ctier(above: u64, rates: [Option<f64>; 5]) -> ContextTier {
        ContextTier { above_tokens: above, usd_in: rates[0].unwrap(), usd_out: rates[1].unwrap(), usd_cache_read: rates[2], usd_write_short: rates[3], usd_write_long: rates[4] }
    }

    fn pw(days: &[WeekDay], start: u16, end: u16, tz: &str, multiplier: Option<f64>, rates: [Option<f64>; 5]) -> PeakWindow {
        PeakWindow {
            label: None,
            days: days.to_vec(),
            start_minute: start,
            end_minute: end,
            tz: tz.into(),
            multiplier,
            usd_in: rates[0],
            usd_out: rates[1],
            usd_cache_read: rates[2],
            usd_write_short: rates[3],
            usd_write_long: rates[4],
        }
    }

    fn acme_row(model: &str, tiers: Vec<ContextTier>, windows: Vec<PeakWindow>) -> PriceRow {
        PriceRow {
            model: model.into(),
            tier: 0,
            from: "2026-01-01".into(),
            usd_in: 3.0,
            usd_out: 15.0,
            usd_cache_read: Some(0.3),
            usd_write_short: Some(3.75),
            usd_write_long: Some(6.0),
            context_tiers: tiers,
            peak_windows: windows,
            source: "own".into(),
            fetched: "x".into(),
            origin: 2,
            ..PriceRow::default()
        }
    }

    fn with(rows: Vec<PriceRow>) -> Book {
        let b = bundled();
        let mut all = b.rows.clone();
        all.extend(rows);
        Book::new("v".into(), "f".into(), all, &b.models, Vec::new())
    }

    const NONE: [Option<f64>; 5] = [None; 5];
    const WEEKDAYS: [WeekDay; 5] = [WeekDay::Mon, WeekDay::Tue, WeekDay::Wed, WeekDay::Thu, WeekDay::Fri];

    #[test]
    fn cache_reads_and_both_cache_writes_are_priced_at_their_own_rates() {
        let book = with(vec![acme_row("acme-1", Vec::new(), Vec::new())]);
        let d = day("2026-11-30");
        let rate = book.rate("acme-1", 0, d).unwrap();
        rate_is(rate, [3.0, 15.0, 0.3, 3.75, 6.0]);
        let tokens = Tokens { input: 1_000_000, output: 1_000_000, reasoning: 400_000, cache_read: 1_000_000, cache_write_short: 1_000_000, cache_write_long: 1_000_000 };
        let v = value(&tokens, &rate);
        assert!(near(v.input, 3.0) && near(v.output, 15.0) && near(v.cache_read, 0.3) && near(v.cache_write, 9.75), "{v:?}");
        assert!(near(v.total(), 28.05) && near(v.saved, 2.7), "{v:?}");
        // A price with no cache rates: a read and a write are input.
        let mut bare = acme_row("acme-2", Vec::new(), Vec::new());
        (bare.usd_cache_read, bare.usd_write_short, bare.usd_write_long) = (None, None, None);
        let book = with(vec![bare]);
        rate_is(book.rate("acme-2", 0, d).unwrap(), [3.0, 15.0, 3.0, 3.0, 3.0]);
    }

    #[test]
    fn the_highest_context_tier_a_prompt_is_above_prices_it() {
        // Given highest first: kept lowest first.
        let tiers = vec![ctier(200_000, [Some(6.0), Some(22.5), Some(0.6), Some(7.5), Some(12.0)]), ctier(100_000, [Some(4.5), Some(18.0), None, None, None])];
        let book = with(vec![acme_row("acme-1", tiers, Vec::new())]);
        let t = at("2026-11-30", 12, 0);
        let tier = |prompt: u64| book.tier_at("acme-1", prompt, false, false, false, t);
        assert_eq!(tier(1_000), 0);
        assert_eq!(tier(100_000), 0, "at the threshold is not above it");
        assert_eq!(tier(100_001), 1 << CTX_SHIFT);
        assert_eq!(tier(200_000), 1 << CTX_SHIFT);
        assert_eq!(tier(200_001), 2 << CTX_SHIFT);
        assert_eq!(tier(5_000_000), 2 << CTX_SHIFT);
        assert_eq!((tier_ctx(tier(200_001)), tier_peak(tier(200_001))), (2, 0));
        let d = day("2026-11-30");
        // Above 100K: its own input and output, the cache rates scaled by
        // the inputs (4.5 / 3).
        rate_is(book.rate("acme-1", 1 << CTX_SHIFT, d).unwrap(), [4.5, 18.0, 0.45, 5.625, 9.0]);
        rate_is(book.rate("acme-1", 2 << CTX_SHIFT, d).unwrap(), [6.0, 22.5, 0.6, 7.5, 12.0]);
        // A level past the tiers a price has now is its highest.
        rate_is(book.rate("acme-1", 7 << CTX_SHIFT, d).unwrap(), [6.0, 22.5, 0.6, 7.5, 12.0]);
        // The whole request at the tier's rates.
        let tokens = Tokens { input: 10_000, cache_read: 230_000, cache_write_short: 5_000, cache_write_long: 5_000, output: 4_000, ..Tokens::default() };
        assert_eq!(tokens.prompt(), 250_000);
        let v = value(&tokens, &book.rate("acme-1", tier(tokens.prompt()), d).unwrap());
        assert!(near(v.total(), (10_000.0 * 6.0 + 230_000.0 * 0.6 + 5_000.0 * 7.5 + 5_000.0 * 12.0 + 4_000.0 * 22.5) / 1e6), "{v:?}");
        // Fast with a fast price of no context tiers: none.
        let mut fast = acme_row("acme-1", Vec::new(), Vec::new());
        (fast.tier, fast.usd_in, fast.usd_out) = (2, 6.0, 30.0);
        let mut standard = acme_row("acme-1", vec![ctier(100_000, [Some(4.5), Some(18.0), None, None, None])], Vec::new());
        standard.from = "2026-01-01".into();
        let book = with(vec![standard, fast]);
        assert_eq!(book.tier_at("acme-1", 150_000, true, false, false, t), 2);
        assert_eq!(book.tier_at("acme-1", 150_000, false, false, false, t), 1 << CTX_SHIFT);
    }

    #[test]
    fn context_tiers_of_a_members_own_take_the_place_of_the_books_long_context_tier() {
        let d = day("2026-11-30");
        let t = at("2026-11-30", 12, 0);
        let book = Book::bundled_only();
        // The book's own: Sonnet 4.5 above 200K.
        assert_eq!(book.tier_at("claude-sonnet-4-5", 200_000, false, false, false, t), 0);
        assert_eq!(book.tier_at("claude-sonnet-4-5", 200_001, false, false, false, t), 1);
        rate_is(book.rate("claude-sonnet-4-5", 1, d).unwrap(), [6.0, 22.5, 0.6, 7.5, 12.0]);
        let (tiers, windows) = book.rules("claude-sonnet-4-5", d);
        assert_eq!((tiers.len(), tiers[0].above_tokens, tiers[0].usd_in, windows.len()), (1, 200_000, 6.0, 0), "the long-context tier shown as a context tier");
        // Haiku 5.5's own price with tiers of its own: the book's 100K tier
        // is not picked, the member's 150K one is.
        let mut haiku = acme_row("claude-haiku-5-5", vec![ctier(150_000, [Some(0.4), Some(2.0), None, None, None])], Vec::new());
        (haiku.usd_in, haiku.usd_out, haiku.usd_cache_read, haiku.usd_write_short, haiku.usd_write_long) = (0.1, 0.5, None, None, None);
        let book = with(vec![haiku]);
        assert_eq!(book.tier_at("claude-haiku-5-5", 120_000, false, false, false, t), 0);
        assert_eq!(book.tier_at("claude-haiku-5-5", 160_000, false, false, false, t), 1 << CTX_SHIFT);
        // Its cache rates from the book's, scaled to its tier: 0.01 × 4.
        rate_is(book.rate("claude-haiku-5-5", 1 << CTX_SHIFT, d).unwrap(), [0.4, 2.0, 0.04, 0.5, 0.8]);
        // US-only on top of a context tier.
        let geo = book.rate("claude-haiku-5-5", GEO_US | (1 << CTX_SHIFT), d).unwrap();
        assert!(near(geo.usd_in, 0.44));
    }

    #[test]
    fn peak_windows_are_read_in_their_own_zone_on_their_own_days() {
        // Weekdays 09:00-17:00 in Los Angeles at half as much again; every
        // night 22:00-06:00 UTC at rates of its own.
        let windows = vec![
            pw(&WEEKDAYS, 9 * 60, 17 * 60, "America/Los_Angeles", Some(1.5), NONE),
            pw(&[], 22 * 60, 6 * 60, "UTC", None, [Some(1.0), Some(5.0), None, None, None]),
        ];
        let book = with(vec![acme_row("acme-1", Vec::new(), windows)]);
        let tier = |t: i64| book.tier_at("acme-1", 1_000, false, false, false, t);
        let peak = 1 << PEAK_SHIFT;
        let night = 2 << PEAK_SHIFT;
        // Monday 30 Nov 2026: Los Angeles is UTC-8.
        assert_eq!(tier(at("2026-11-30", 17, 30)), peak, "09:30 in Los Angeles");
        assert_eq!(tier(at("2026-11-30", 16, 30)), 0, "08:30 there, 16:30 here");
        assert_eq!(tier(at("2026-12-01", 0, 59)), peak, "Monday 16:59 there, Tuesday here: the first window that covers it");
        assert_eq!(tier(at("2026-12-01", 1, 0)), night, "17:00 there is past the peak; 01:00 here is night");
        // Summer: UTC-7.
        assert_eq!(tier(at("2026-07-06", 16, 30)), peak, "09:30 PDT");
        assert_eq!(tier(at("2026-07-06", 15, 59)), 0);
        // Saturday 5 Dec, 10:00 there: no weekday window.
        assert_eq!(tier(at("2026-12-05", 18, 0)), 0);
        // The night runs past midnight: Sunday 23:00 and Monday 05:59.
        assert_eq!(tier(at("2026-11-29", 23, 0)), night);
        assert_eq!(tier(at("2026-11-30", 5, 59)), night);
        assert_eq!(tier(at("2026-11-30", 6, 0)), 0);
        let d = day("2026-11-30");
        rate_is(book.rate("acme-1", peak, d).unwrap(), [4.5, 22.5, 0.45, 5.625, 9.0]);
        rate_is(book.rate("acme-1", night, d).unwrap(), [1.0, 5.0, 0.3, 3.75, 6.0]);
        // A window place past the windows a price has now: no change.
        rate_is(book.rate("acme-1", 3 << PEAK_SHIFT, d).unwrap(), [3.0, 15.0, 0.3, 3.75, 6.0]);
        // A night only on Fridays runs into Saturday morning, not Friday's.
        let friday = with(vec![acme_row("acme-1", Vec::new(), vec![pw(&[WeekDay::Fri], 22 * 60, 6 * 60, "UTC", Some(0.5), NONE)])]);
        let tier = |t: i64| friday.tier_at("acme-1", 1_000, false, false, false, t);
        assert_eq!(tier(at("2026-12-04", 23, 0)), peak, "Friday night");
        assert_eq!(tier(at("2026-12-05", 3, 0)), peak, "Saturday morning");
        assert_eq!(tier(at("2026-12-04", 3, 0)), 0, "Friday morning follows Thursday");
        assert_eq!(tier(at("2026-12-05", 23, 0)), 0, "Saturday night");
        rate_is(friday.rate("acme-1", peak, d).unwrap(), [1.5, 7.5, 0.15, 1.875, 3.0]);
    }

    #[test]
    fn the_tier_is_chosen_by_the_price_of_the_local_day_rate_reads() {
        // No context tiers until 1 Dec 2026; from then, prompts above 100K
        // at 6 in and 22.50 out.
        let mut later = acme_row("acme-1", vec![ctier(100_000, [Some(6.0), Some(22.5), None, None, None])], Vec::new());
        later.from = "2026-12-01".into();
        let book = with(vec![acme_row("acme-1", Vec::new(), Vec::new()), later]);
        // 21:30 UTC on Monday 30 Nov is 01:30 on Tuesday 1 Dec in Dubai.
        let t = at("2026-11-30", 21, 30);
        let dubai = Zone::parse("Asia/Dubai").unwrap();
        let local = dubai.day(t);
        assert_eq!(local, day("2026-12-01"));
        let tier = book.tier_on("acme-1", 150_000, false, false, false, t, local);
        assert_eq!(tier_ctx(tier), 1, "the price of 1 Dec, the day it is kept on");
        // What the rollup is read at: the same row, so its tier rate.
        rate_is(book.rate("acme-1", tier, local).unwrap(), [6.0, 22.5, 0.6, 7.5, 12.0]);
        // Kept in UTC it falls on 30 Nov: no context tier, and the base rate.
        let utc = Zone::utc();
        let tier = book.tier_on("acme-1", 150_000, false, false, false, t, utc.day(t));
        assert_eq!(tier_ctx(tier), 0);
        rate_is(book.rate("acme-1", tier, utc.day(t)).unwrap(), [3.0, 15.0, 0.3, 3.75, 6.0]);
    }

    #[test]
    fn a_peak_window_applies_on_top_of_the_context_tier() {
        let tiers = vec![ctier(200_000, [Some(6.0), Some(22.5), Some(0.6), Some(7.5), Some(12.0)])];
        let windows = vec![pw(&WEEKDAYS, 9 * 60, 17 * 60, "America/Los_Angeles", Some(1.5), NONE), pw(&[], 0, 1440, "UTC", None, [Some(2.0), None, None, None, None])];
        let book = with(vec![acme_row("acme-1", tiers, windows)]);
        let t = at("2026-11-30", 17, 30);
        let tier = book.tier_at("acme-1", 250_000, false, false, false, t);
        assert_eq!((tier_ctx(tier), tier_peak(tier)), (1, 1));
        rate_is(book.rate("acme-1", tier, day("2026-11-30")).unwrap(), [9.0, 33.75, 0.9, 11.25, 18.0]);
        // Rates of a window's own take the place of the tier's.
        let tier = book.tier_at("acme-1", 250_000, false, false, false, at("2026-12-05", 12, 0));
        assert_eq!((tier_ctx(tier), tier_peak(tier)), (1, 2));
        rate_is(book.rate("acme-1", tier, day("2026-12-05")).unwrap(), [2.0, 22.5, 0.6, 7.5, 12.0]);
    }

    #[test]
    fn the_books_hashes_follow_every_price_and_its_rules() {
        let tiers = || vec![ctier(200_000, [Some(6.0), Some(22.5), None, None, None])];
        let windows = || vec![pw(&WEEKDAYS, 540, 1020, "UTC", Some(1.5), NONE)];
        let base = with(vec![acme_row("acme-1", tiers(), windows())]);
        // The same rows in another order: the same book.
        let b = bundled();
        let mut rows = b.rows.clone();
        rows.push(acme_row("acme-1", tiers(), windows()));
        rows.reverse();
        let reversed = Book::new("v".into(), "f".into(), rows, &b.models, Vec::new());
        assert_eq!((&base.hash, &base.rules), (&reversed.hash, &reversed.rules));
        // A tier's rate: another price, the same rules.
        let mut t = tiers();
        t[0].usd_cache_read = Some(0.5);
        let rate = with(vec![acme_row("acme-1", t, windows())]);
        assert_ne!(rate.hash, base.hash);
        assert_eq!(rate.rules, base.rules);
        // A window's multiplier: the same.
        let mut w = windows();
        w[0].multiplier = Some(2.0);
        let multiplier = with(vec![acme_row("acme-1", tiers(), w)]);
        assert_ne!(multiplier.hash, base.hash);
        assert_eq!(multiplier.rules, base.rules);
        // A threshold, a window's hours, days or zone: other rules.
        let mut t = tiers();
        t[0].above_tokens = 100_000;
        assert_ne!(with(vec![acme_row("acme-1", t, windows())]).rules, base.rules);
        for change in [|w: &mut PeakWindow| w.end_minute = 1080, |w: &mut PeakWindow| w.days.pop().map(drop).unwrap_or(()), |w: &mut PeakWindow| w.tz = "Asia/Dubai".into()] {
            let mut w = windows();
            change(&mut w[0]);
            let other = with(vec![acme_row("acme-1", tiers(), w)]);
            assert_ne!(other.rules, base.rules);
            assert_ne!(other.hash, base.hash);
        }
        // No rules at all, and the book alone: other again.
        assert_ne!(with(vec![acme_row("acme-1", Vec::new(), Vec::new())]).rules, base.rules);
        assert_ne!(Book::bundled_only().hash, base.hash);
    }

    #[test]
    fn the_bundled_file_may_carry_rules() {
        let file: File = serde_json::from_str(
            r#"{"version": "t", "fetched": "2026-11-30", "models": [{"id": "acme-9", "name": "Acme 9", "provider": "acme", "rates": [
                {"tier": 0, "from": "2000-01-01", "in": 3, "out": 15, "read": 0.3,
                 "context_tiers": [{"above_tokens": 200000, "usd_in": 6, "usd_out": 22.5}],
                 "peak_windows": [{"days": ["sat", "sun"], "start_minute": 0, "end_minute": 1440, "multiplier": 0.5}]}]}]}"#,
        )
        .unwrap();
        let rate = &file.models[0].rates[0];
        assert_eq!((rate.context_tiers.len(), rate.peak_windows[0].days.len(), rate.peak_windows[0].tz.as_str()), (1, 2, "UTC"));
    }
}
