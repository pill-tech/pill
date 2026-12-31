//! Usage: the canonical token counts every path agrees on, and the shapes of
//! the usage dashboard on the wire.
//!
//! Providers count tokens differently. Anthropic's input leaves the cache
//! reads out; OpenAI's input still holds them; Gemini's output already holds
//! the thinking, and reports it again on its own. [`Tokens`] is the one
//! shape they are all brought to before anything is summed:
//!
//! - `input`: uncached prompt tokens, billed at the input rate;
//! - `cache_read`: prompt tokens served from a cache;
//! - `cache_write_short` / `cache_write_long`: cache writes at the short
//!   (Anthropic 5 m, OpenAI 30 m) and long (1 h, 12 h) lifetimes;
//! - `output`: every generated token, reasoning included;
//! - `reasoning`: the reasoning part of `output`, for the record only. It is
//!   never added to anything again.
//!
//! The gateway (live), and the node's importer (history, sessions run
//! outside Pill, and the runs of Pill's own threads on their harness's own
//! account, which the gateway never sees), both produce [`Tokens`] with the readers here, and both
//! name a request by [`dedupe_key`], so a request seen on both paths is
//! counted once.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Millis;

/// Token counts in the canonical shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub reasoning: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write_short: u64,
    #[serde(default)]
    pub cache_write_long: u64,
}

impl Tokens {
    /// Every token billed: prompt (fresh, read, written) and output.
    /// Reasoning is inside `output` and is not added again.
    pub fn total(&self) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write_short)
            .saturating_add(self.cache_write_long)
    }

    /// The whole prompt: what picks a long-context price tier.
    pub fn prompt(&self) -> u64 {
        self.input
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write_short)
            .saturating_add(self.cache_write_long)
    }

    pub fn is_empty(&self) -> bool {
        self.total() == 0
    }

    pub fn add(&mut self, other: &Tokens) {
        self.input += other.input;
        self.output += other.output;
        self.reasoning += other.reasoning;
        self.cache_read += other.cache_read;
        self.cache_write_short += other.cache_write_short;
        self.cache_write_long += other.cache_write_long;
    }
}

fn n(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn nn(value: &Value, outer: &str, key: &str) -> u64 {
    value.get(outer).map(|inner| n(inner, key)).unwrap_or(0)
}

/// Anthropic Messages `usage`: `input_tokens` already leaves the cache out.
/// `cache_creation.ephemeral_1h_input_tokens` is the long-lived part of the
/// writes; the rest of `cache_creation_input_tokens` is short-lived (all of
/// it where the breakdown is missing).
pub fn from_anthropic(usage: &Value) -> Tokens {
    let written = n(usage, "cache_creation_input_tokens");
    let long = nn(usage, "cache_creation", "ephemeral_1h_input_tokens");
    let short_given = usage.get("cache_creation").and_then(|c| c.get("ephemeral_5m_input_tokens")).and_then(Value::as_u64);
    // The total is the sum of the parts where both are given; take the
    // larger of the two readings so a total missing from a breakdown-only
    // answer is not read as nothing.
    let written = written.max(long + short_given.unwrap_or(0));
    Tokens {
        input: n(usage, "input_tokens"),
        output: n(usage, "output_tokens"),
        reasoning: 0,
        cache_read: n(usage, "cache_read_input_tokens"),
        cache_write_short: written.saturating_sub(long),
        cache_write_long: long.min(written),
    }
}

/// OpenAI Responses `usage`: `input_tokens` is the whole prompt, the cached
/// part and the cache writes in it, so the uncached input is what is left;
/// `output_tokens` holds the reasoning.
pub fn from_openai_responses(usage: &Value) -> Tokens {
    openai(usage, "input_tokens", "input_tokens_details", "output_tokens", "output_tokens_details")
}

/// OpenAI Chat Completions `usage`: the same rule under the older names.
pub fn from_openai_chat(usage: &Value) -> Tokens {
    openai(usage, "prompt_tokens", "prompt_tokens_details", "completion_tokens", "completion_tokens_details")
}

fn openai(usage: &Value, input: &str, input_details: &str, output: &str, output_details: &str) -> Tokens {
    let cached = nn(usage, input_details, "cached_tokens");
    let short = nn(usage, input_details, "cache_write_30m_tokens");
    let long = nn(usage, input_details, "cache_write_12h_tokens");
    let output_n = n(usage, output);
    Tokens {
        input: n(usage, input).saturating_sub(cached).saturating_sub(short + long),
        output: output_n,
        reasoning: nn(usage, output_details, "reasoning_tokens").min(output_n),
        cache_read: cached,
        cache_write_short: short,
        cache_write_long: long,
    }
}

/// Gemini `usageMetadata`: the prompt count holds the cached part; the
/// output is the candidates plus the thoughts, and the thoughts are the
/// reasoning part of it, never added a second time.
/// It names no cache write, so none is counted: the Gemini 4 write price
/// from 12 Jan 2027 (`providers/prices.json`) bills only the writes a
/// harness reports itself (OpenCode's `cache.write`).
pub fn from_gemini(usage: &Value) -> Tokens {
    let cached = n(usage, "cachedContentTokenCount");
    let thoughts = n(usage, "thoughtsTokenCount");
    Tokens {
        input: n(usage, "promptTokenCount").saturating_sub(cached),
        output: n(usage, "candidatesTokenCount") + thoughts,
        reasoning: thoughts,
        cache_read: cached,
        cache_write_short: 0,
        cache_write_long: 0,
    }
}

/// Codex's per-turn `last_token_usage` (never the running total): OpenAI's
/// convention, the input holding the cached part.
pub fn from_codex(usage: &Value) -> Tokens {
    let cached = n(usage, "cached_input_tokens");
    Tokens {
        input: n(usage, "input_tokens").saturating_sub(cached),
        output: n(usage, "output_tokens"),
        reasoning: n(usage, "reasoning_output_tokens"),
        cache_read: cached,
        cache_write_short: 0,
        cache_write_long: 0,
    }
}

/// OpenCode's `tokens` on a message: input is uncached already, and its
/// output leaves the reasoning out, so the reasoning is added to it here.
pub fn from_opencode(tokens: &Value) -> Tokens {
    let reasoning = n(tokens, "reasoning");
    Tokens {
        input: n(tokens, "input"),
        output: n(tokens, "output") + reasoning,
        reasoning,
        cache_read: nn(tokens, "cache", "read"),
        cache_write_short: nn(tokens, "cache", "write"),
        cache_write_long: 0,
    }
}

/// The provider family a request belongs to, for its dedupe key and its
/// price: from the model's name where it says, else the provider's.
pub fn family(provider: Option<&str>, model: Option<&str>) -> String {
    let model = model.map(normalise_model).unwrap_or_default();
    let by_model = if model.starts_with("claude") {
        Some("anthropic")
    } else if model.starts_with("gpt") || model.starts_with("codex") || is_o_series(&model) {
        Some("openai")
    } else if model.starts_with("gemini") || model.starts_with("gemma") {
        Some("google")
    } else {
        None
    };
    if let Some(family) = by_model {
        return family.to_owned();
    }
    match provider.map(str::to_ascii_lowercase).as_deref() {
        Some("claude") | Some("anthropic") => "anthropic".into(),
        Some("codex") | Some("openai") | Some("chatgpt") => "openai".into(),
        Some(p) if p.contains("gemini") || p.contains("google") || p.contains("antigravity") => "google".into(),
        Some(p) if !p.is_empty() => p.to_owned(),
        _ => "unknown".into(),
    }
}

fn is_o_series(model: &str) -> bool {
    let mut chars = model.chars();
    chars.next() == Some('o') && chars.next().is_some_and(|c| c.is_ascii_digit())
}

/// A model's name brought to its canonical id: lower case, routing prefixes
/// and suffixes off, dots in Anthropic version numbers as dashes.
///
/// `anthropic/claude-opus-5.5[1m]` and `claude-opus-5-5-20261101` are both
/// `claude-opus-5-5`.
pub fn normalise_model(raw: &str) -> String {
    let mut name = raw.trim().to_ascii_lowercase();
    for prefix in ["anthropic/", "openai/", "models/", "google/", "vertex_ai/", "bedrock/", "openrouter/", "gemini/"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            name = rest.to_owned();
        }
    }
    if let Some(at) = name.find('[') {
        name.truncate(at);
    }
    if let Some(at) = name.find('@') {
        name.truncate(at);
    }
    if let Some(rest) = name.strip_suffix("-latest") {
        name = rest.to_owned();
    }
    // A trailing date stamp: -20261101 or -2026-11-01.
    let bytes = name.as_bytes();
    if bytes.len() > 9 && bytes[bytes.len() - 9] == b'-' && bytes[bytes.len() - 8..].iter().all(u8::is_ascii_digit) {
        name.truncate(name.len() - 9);
    } else if bytes.len() > 11 {
        // Read as bytes, never sliced as text: a name with a character of
        // more than one byte near its end (`gpt\u{2011}5.4`, `modèle`) has
        // no character boundary there. The cut is made only after an ASCII
        // `-`, which always is one.
        let b = &bytes[bytes.len() - 11..];
        if b[0] == b'-' && b[5] == b'-' && b[8] == b'-' && b[1..5].iter().all(u8::is_ascii_digit) && b[6..8].iter().all(u8::is_ascii_digit) && b[9..].iter().all(u8::is_ascii_digit) {
            name.truncate(bytes.len() - 11);
        }
    }
    // Claude writes its versions with dashes: claude-opus-5.5 is claude-opus-5-5.
    if name.starts_with("claude") {
        name = name.replace('.', "-");
    }
    name.trim_end_matches('-').to_owned()
}

// ------------------------------------------------ long-context price cliffs

/// The bundled price book (`providers/prices.json`), read here only for
/// each model's long-context price cliff. The hub reads the whole of it
/// (`hub::usage::price`); this is the same file, so the two never differ.
const BUNDLED_PRICES: &str = include_str!("../../../providers/prices.json");

/// How hard a model thinks, as a router or harness spells it after its id:
/// no other model (as `hub::usage::price` reads it).
const EFFORT_SUFFIXES: &[&str] = &["-thinking", "-minimal", "-low", "-medium", "-high", "-xhigh", "-max", "-none", "-fast", "-ultra", "-persistent"];
/// A cloud's region before its vendor (`us.anthropic.…`).
const CLOUD_REGIONS: &[&str] = &["us.", "eu.", "apac.", "au.", "jp.", "ca.", "us-gov.", "global."];
/// A cloud's vendor before the provider's own id (`anthropic.…`).
const CLOUD_VENDORS: &[&str] = &["anthropic.", "openai.", "google.", "meta.", "amazon.", "mistral.", "deepseek."];

/// A model's name as a router, cloud or harness writes it brought to the
/// provider's own id, on top of [`normalise_model`]: the last path part
/// (`openrouter/anthropic/…`), no `:variant` (`:thinking`, Bedrock's `:0`),
/// no cloud region or vendor, no Bedrock `-v1`, spaces as dashes, then
/// normalised again. The same as `hub::usage::price::canonical`.
pub fn canonical_model(name: &str) -> String {
    let mut s = normalise_model(name).replace(' ', "-");
    if let Some(at) = s.rfind('/') {
        s = s[at + 1..].to_owned();
    }
    if let Some(at) = s.find(':') {
        s.truncate(at);
    }
    for region in CLOUD_REGIONS {
        if let Some(rest) = s.strip_prefix(region).filter(|rest| CLOUD_VENDORS.iter().any(|v| rest.starts_with(v))) {
            s = rest.to_owned();
            break;
        }
    }
    for vendor in CLOUD_VENDORS {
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

/// A price book's long-context cliffs: each name (every model's id as
/// written, then each id normalised, then each alias normalised: an earlier
/// kind of name is never taken by a later one) to its model's id, and each
/// model the book prices to the lowest prompt size its price rises past,
/// none when it prices flat. A model the book knows is known here, cliff or
/// not, so a name that reaches it stops there.
struct Cliffs {
    names: HashMap<String, String>,
    cliffs: HashMap<String, Option<u64>>,
}

/// The lowest prompt size a model's price rises past, from its rates as
/// they stand now (the latest `from` of each tier), as the hub's book bills
/// it (`Book::tier_on`): its standard rate's lowest context tier (tier 0)
/// when it has context tiers, which then take the place of its
/// long-context rate; else that rate's `tier_over` (tier 1). None when its
/// price has neither.
fn cliff_of(rates: &[Value]) -> Option<u64> {
    let latest = |tier: u64| {
        rates.iter().filter(|r| r["tier"].as_u64() == Some(tier)).max_by(|a, b| a["from"].as_str().unwrap_or("").cmp(b["from"].as_str().unwrap_or("")))
    };
    let tiered = latest(0)
        .and_then(|r| r["context_tiers"].as_array())
        .and_then(|tiers| tiers.iter().filter_map(|t| t["above_tokens"].as_u64()).min());
    tiered.or_else(|| latest(1).and_then(|r| r["tier_over"].as_u64()))
}

/// A price book (`providers/prices.json`'s shape) read for its cliffs.
fn cliffs_of(book: &Value) -> Cliffs {
    let models = book["models"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut found = Cliffs { names: HashMap::new(), cliffs: HashMap::new() };
    let ids = || models.iter().filter_map(|m| Some((m, m["id"].as_str()?)));
    for (model, id) in ids() {
        found.names.entry(id.to_ascii_lowercase()).or_insert_with(|| id.to_owned());
        found.cliffs.insert(id.to_owned(), cliff_of(model["rates"].as_array().map(Vec::as_slice).unwrap_or_default()));
    }
    for (_, id) in ids() {
        found.names.entry(normalise_model(id)).or_insert_with(|| id.to_owned());
    }
    for (model, id) in ids() {
        for alias in model["aliases"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            found.names.entry(normalise_model(alias)).or_insert_with(|| id.to_owned());
        }
    }
    found
}

fn bundled_cliffs() -> &'static Cliffs {
    static CLIFFS: OnceLock<Cliffs> = OnceLock::new();
    // A book that does not read is a fault in the build, caught by the
    // tests; here it leaves every model on the plain default.
    CLIFFS.get_or_init(|| cliffs_of(&serde_json::from_str(BUNDLED_PRICES).unwrap_or(Value::Null)))
}

/// The lowest prompt size, in tokens, past which the bundled price book
/// bills `model` at a higher (long-context) rate: none for a model it does
/// not know, or prices flat. The name is read as the hub's price book reads
/// it: as written, then as a router or cloud writes it ([`canonical_model`]),
/// then without how hard it thinks (`-high`, `-thinking`).
pub fn bundled_long_context_threshold(model: &str) -> Option<u64> {
    threshold_in(bundled_cliffs(), model)
}

/// [`bundled_long_context_threshold`] in `book`. The first name that is a
/// model the book knows decides, cliff or none: `-max` is never taken off
/// a model the book prices to reach another's cliff.
fn threshold_in(book: &Cliffs, model: &str) -> Option<u64> {
    // Every id and alias in a book is ASCII: no other name is one of them.
    if !model.is_ascii() {
        return None;
    }
    let known = |name: &str| book.names.get(name).and_then(|id| book.cliffs.get(id)).copied();
    let mut name = normalise_model(model);
    if let Some(at) = name.find('(') {
        name.truncate(at);
    }
    let name = name.trim().to_owned();
    if name.is_empty() {
        return None;
    }
    if let Some(found) = known(&name) {
        return found;
    }
    let mut name = match canonical_model(&name) {
        canon if canon.is_empty() => name,
        canon => canon,
    };
    if let Some(found) = known(&name) {
        return found;
    }
    while let Some(suffix) = EFFORT_SUFFIXES.iter().find(|suffix| name.ends_with(*suffix)) {
        name.truncate(name.len() - suffix.len());
        if let Some(found) = known(&name) {
            return found;
        }
    }
    None
}

/// The context a `same_thread` routine's thread may reach before its next
/// run clears it in place, when the routine sets none:
/// [`crate::ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT`], or 80% of the
/// model's long-context price cliff when that is lower (so a kept thread
/// never drifts into the dearer rate), never under
/// [`crate::ROUTINE_MAX_CONTEXT_MIN`].
pub fn routine_same_thread_max_context_default(model: Option<&str>) -> u64 {
    let default = crate::ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT;
    match model.and_then(bundled_long_context_threshold) {
        Some(over) => default.min(over.saturating_mul(4) / 5).max(crate::ROUTINE_MAX_CONTEXT_MIN),
        None => default,
    }
}

/// The one key a request is known by, whichever path saw it:
///
/// 1. `msg:{family}:{id}` when the provider gave the answer an id;
/// 2. else `gw:{rid}` for a gateway record;
/// 3. else the `imp:` key the importer makes from what it read.
pub fn dedupe_key(provider: Option<&str>, model: Option<&str>, message_id: Option<&str>, rid: Option<&str>, imported: impl FnOnce() -> String) -> String {
    if let Some(id) = message_id.map(str::trim).filter(|id| !id.is_empty()) {
        return format!("msg:{}:{id}", family(provider, model));
    }
    if let Some(rid) = rid.filter(|rid| !rid.is_empty()) {
        return format!("gw:{rid}");
    }
    imported()
}

/// One request read from a harness's own transcript on a node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportedUsage {
    /// Its [`dedupe_key`].
    pub key: String,
    /// When it ended, UTC.
    pub at: Millis,
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The project it ran in, where the transcript says (its folder's name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub tokens: Tokens,
    /// Generation time, where the transcript gives it.
    #[serde(default)]
    pub gen_ms: u64,
    /// `fast`, where the provider said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// The thread whose run made it, for a request a thread's harness made
    /// on the node outside the gateway (on its own account). None for
    /// history and for sessions run outside Pill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// The account that run was signed in with, as the hub names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

/// How far a harness's history import has come.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProgress {
    pub harness: String,
    pub done: u64,
    pub total: u64,
}

// ---------------------------------------------------------------- the ask

/// The window a dashboard covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum UsageRange {
    #[serde(rename = "24h")]
    H24,
    #[serde(rename = "7d")]
    D7,
    #[default]
    #[serde(rename = "30d")]
    D30,
    #[serde(rename = "90d")]
    D90,
    #[serde(rename = "all")]
    All,
    #[serde(rename = "custom")]
    Custom { from: Millis, to: Millis },
}

impl UsageRange {
    pub fn parse(text: &str) -> Option<UsageRange> {
        Some(match text {
            "24h" => UsageRange::H24,
            "7d" => UsageRange::D7,
            "30d" => UsageRange::D30,
            "90d" => UsageRange::D90,
            "all" => UsageRange::All,
            _ => return None,
        })
    }
}

/// What the over-time series is split by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UsageGroup {
    #[default]
    Model,
    Provider,
    Harness,
    Role,
    Project,
    // By thread, and by outcome (a thread's own, else one of the items it
    // claimed): read from the events, not the rollups. No doc comment, so
    // the schema stays a list of words.
    Thread,
    Outcome,
}

impl UsageGroup {
    pub fn parse(text: &str) -> Option<UsageGroup> {
        Some(match text {
            "model" => UsageGroup::Model,
            "provider" => UsageGroup::Provider,
            "harness" => UsageGroup::Harness,
            "role" => UsageGroup::Role,
            "project" => UsageGroup::Project,
            "thread" => UsageGroup::Thread,
            "outcome" => UsageGroup::Outcome,
            _ => return None,
        })
    }

    /// Whether the split is one the rollups cannot give: by thread or by
    /// outcome, read from the events.
    pub fn is_event_backed(self) -> bool {
        matches!(self, UsageGroup::Thread | UsageGroup::Outcome)
    }
}

/// Names of each kind, as the dims hold them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UsageSets {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub harnesses: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<String>,
    // Thread ids, and outcome ids (each with its sub-outcomes): read from
    // the events, not the rollups. No doc comment: the schema says them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<String>,
}

impl UsageSets {
    pub fn is_empty(&self) -> bool {
        self.models.is_empty() && self.providers.is_empty() && self.harnesses.is_empty() && self.roles.is_empty() && self.projects.is_empty() && !self.has_event_filters()
    }

    /// Whether it names threads or outcomes: what the rollups do not keep,
    /// so a read through it goes to the events.
    pub fn has_event_filters(&self) -> bool {
        !self.threads.is_empty() || !self.outcomes.is_empty()
    }
}

/// Only what `include` names (each kind it names), and none of `exclude`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UsageFilter {
    #[serde(default, skip_serializing_if = "UsageSets::is_empty")]
    pub include: UsageSets,
    #[serde(default, skip_serializing_if = "UsageSets::is_empty")]
    pub exclude: UsageSets,
}

impl UsageFilter {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }

    /// Whether either side names threads or outcomes
    /// ([`UsageSets::has_event_filters`]).
    pub fn has_event_filters(&self) -> bool {
        self.include.has_event_filters() || self.exclude.has_event_filters()
    }
}

// ------------------------------------------------------------- price rules

/// The most context tiers one price carries: the tier byte keeps the level
/// a request was billed at in three bits.
pub const MAX_CONTEXT_TIERS: usize = 7;
/// The most peak windows one price carries: two bits of the tier byte.
pub const MAX_PEAK_WINDOWS: usize = 3;
/// The highest rate taken, USD per million tokens.
pub const MAX_RATE: f64 = 100_000.0;
/// The highest peak multiplier taken.
pub const MAX_MULTIPLIER: f64 = 100.0;
/// The highest context threshold taken, in prompt tokens.
pub const MAX_ABOVE_TOKENS: u64 = 100_000_000;
/// The longest label a peak window may carry, in characters.
pub const MAX_LABEL: usize = 64;

/// A day of the week, Monday first. Written `"mon"` to `"sun"`; read from
/// those, the full English names (any case), or a number from 0 (Monday)
/// to 6 (Sunday).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WeekDay {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl WeekDay {
    pub const ALL: [WeekDay; 7] = [WeekDay::Mon, WeekDay::Tue, WeekDay::Wed, WeekDay::Thu, WeekDay::Fri, WeekDay::Sat, WeekDay::Sun];

    /// 0 for Monday to 6 for Sunday.
    pub fn index(self) -> u8 {
        self as u8
    }

    pub fn from_index(n: u64) -> Option<WeekDay> {
        WeekDay::ALL.get(usize::try_from(n).ok()?).copied()
    }

    pub fn name(self) -> &'static str {
        ["mon", "tue", "wed", "thu", "fri", "sat", "sun"][self as usize]
    }

    pub fn parse(text: &str) -> Option<WeekDay> {
        let t = text.trim().to_ascii_lowercase();
        if let Ok(n) = t.parse::<u64>() {
            return WeekDay::from_index(n);
        }
        const FULL: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
        WeekDay::ALL.into_iter().find(|day| t == day.name() || t == FULL[*day as usize])
    }
}

impl Serialize for WeekDay {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for WeekDay {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            N(u64),
            S(String),
        }
        let found = match Raw::deserialize(d)? {
            Raw::N(n) => WeekDay::from_index(n),
            Raw::S(s) => WeekDay::parse(&s),
        };
        found.ok_or_else(|| serde::de::Error::custom("a day of the week is mon, tue, wed, thu, fri, sat or sun (or 0 for Monday to 6 for Sunday)"))
    }
}

impl schemars::JsonSchema for WeekDay {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("WeekDay")
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "A day of the week: mon, tue, wed, thu, fri, sat or sun, or 0 (Monday) to 6 (Sunday).",
            "oneOf": [
                { "type": "string", "enum": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] },
                { "type": "integer", "minimum": 0, "maximum": 6 }
            ]
        })
    }
}

/// Rates for prompts above a size, USD per million tokens, instead of the price's own. A cache
/// rate left out is the price's own, scaled by the input rates.
///
/// Rates for prompts above a size, USD per million tokens: what a long
/// prompt is billed at instead of the price's own. A cache rate left out
/// is the price's own, scaled by the two input rates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ContextTier {
    /// The tier applies to a request whose whole prompt (uncached input,
    /// cache reads and cache writes) is above this many tokens.
    pub above_tokens: u64,
    #[serde(alias = "input")]
    pub usd_in: f64,
    #[serde(alias = "output")]
    pub usd_out: f64,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "cache_read")]
    pub usd_cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "cache_write")]
    pub usd_write_short: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "cache_write_1h")]
    pub usd_write_long: Option<f64>,
}

fn utc() -> String {
    "UTC".into()
}

/// A weekly window a price changes in: `days` (none: every day), `start_minute` to `end_minute`
/// in `tz` (may run past midnight); a `multiplier` or its own rates.
///
/// A time of the week a price changes in: on `days` (every day when none),
/// from `start_minute` to `end_minute` past midnight in `tz`. A window whose
/// end is before its start runs past midnight into the next day, and is
/// named by the day it starts on. Either a `multiplier` of every rate, or
/// rates of its own that take the place of the price's (each one left out
/// stays as it was).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PeakWindow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<WeekDay>,
    /// Minutes past local midnight it starts at, 0 to 1439.
    pub start_minute: u16,
    /// Minutes past local midnight it ends at (not included), 1 to 1440.
    pub end_minute: u16,
    /// IANA time zone the days and minutes are read in.
    #[serde(default = "utc", alias = "timezone")]
    pub tz: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplier: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "input")]
    pub usd_in: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "output")]
    pub usd_out: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "cache_read")]
    pub usd_cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "cache_write")]
    pub usd_write_short: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "cache_write_1h")]
    pub usd_write_long: Option<f64>,
}

impl PeakWindow {
    /// Whether its own rates are given (rather than a multiplier).
    pub fn has_rates(&self) -> bool {
        [self.usd_in, self.usd_out, self.usd_cache_read, self.usd_write_short, self.usd_write_long].iter().any(Option::is_some)
    }

    /// Whether minute `minute` (0 to 1439) of `day` falls in the window,
    /// both read in its zone.
    pub fn covers(&self, day: WeekDay, minute: u16) -> bool {
        let on = |d: WeekDay| self.days.is_empty() || self.days.contains(&d);
        let (start, end) = (self.start_minute, self.end_minute);
        if start < end {
            on(day) && minute >= start && minute < end
        } else {
            // Past midnight: the evening of the day it starts on, or the
            // morning after it.
            let before = WeekDay::ALL[(day.index() as usize + 6) % 7];
            (on(day) && minute >= start) || (on(before) && minute < end)
        }
    }
}

fn is_date(text: &str) -> bool {
    let b = text.trim().as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return false;
    }
    let n = |r: std::ops::Range<usize>| std::str::from_utf8(&b[r]).ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    (1..=12).contains(&n(5..7)) && (1..=31).contains(&n(8..10))
}

fn rate_ok(name: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() || v < 0.0 {
        return Err(format!("{name} must be a number of dollars, zero or more"));
    }
    if v > MAX_RATE {
        return Err(format!("{name} must be at most ${MAX_RATE} per million tokens"));
    }
    Ok(())
}

fn rates_ok(at: &str, rates: [(&str, Option<f64>); 5]) -> Result<(), String> {
    for (name, v) in rates {
        if let Some(v) = v {
            rate_ok(&format!("{at}{name}"), v)?;
        }
    }
    Ok(())
}

/// Checks a price change, its context tiers and peak windows with it:
/// rates finite, zero or more and at most [`MAX_RATE`]; thresholds above
/// nothing, at most [`MAX_ABOVE_TOKENS`] and each once; windows in the day,
/// not empty, in a zone `tz_known` takes, and either a multiplier or rates
/// of their own. Other changes pass. The record and the hub both ask it,
/// each with its own time zone database.
pub fn check_price(change: &UsageChange, tz_known: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let UsageChange::Price { model, tier, from, usd_in, usd_out, usd_cache_read, usd_write_short, usd_write_long, tier_over, context_tiers, peak_windows } = change else {
        return Ok(());
    };
    if model.trim().is_empty() || *tier > 3 || !is_date(from) {
        return Err("a price needs a model, a tier from 0 to 3 and a day written YYYY-MM-DD".into());
    }
    if [Some(*usd_in), Some(*usd_out), *usd_cache_read, *usd_write_short, *usd_write_long].iter().flatten().any(|v| !v.is_finite() || *v < 0.0) {
        return Err("a price is a number of dollars, zero or more".into());
    }
    rates_ok("", [("usd_in", Some(*usd_in)), ("usd_out", Some(*usd_out)), ("usd_cache_read", *usd_cache_read), ("usd_write_short", *usd_write_short), ("usd_write_long", *usd_write_long)])?;
    if let Some(over) = tier_over {
        if *over == 0 || *over > MAX_ABOVE_TOKENS {
            return Err(format!("tier_over must be from 1 to {MAX_ABOVE_TOKENS} tokens"));
        }
    }
    if !context_tiers.is_empty() && *tier == 1 {
        return Err("context tiers go on the standard price (tier 0), not on a long-context one".into());
    }
    if context_tiers.len() > MAX_CONTEXT_TIERS {
        return Err(format!("a price has at most {MAX_CONTEXT_TIERS} context tiers"));
    }
    let mut seen = Vec::new();
    for (i, ct) in context_tiers.iter().enumerate() {
        let at = format!("context tier {}: ", i + 1);
        if ct.above_tokens == 0 || ct.above_tokens > MAX_ABOVE_TOKENS {
            return Err(format!("{at}above_tokens must be from 1 to {MAX_ABOVE_TOKENS}"));
        }
        if seen.contains(&ct.above_tokens) {
            return Err(format!("{at}another tier starts above {} tokens too; each threshold once", ct.above_tokens));
        }
        seen.push(ct.above_tokens);
        rates_ok(&at, [("usd_in", Some(ct.usd_in)), ("usd_out", Some(ct.usd_out)), ("usd_cache_read", ct.usd_cache_read), ("usd_write_short", ct.usd_write_short), ("usd_write_long", ct.usd_write_long)])?;
    }
    if peak_windows.len() > MAX_PEAK_WINDOWS {
        return Err(format!("a price has at most {MAX_PEAK_WINDOWS} peak windows"));
    }
    for (i, w) in peak_windows.iter().enumerate() {
        let at = format!("peak window {}: ", i + 1);
        if w.label.as_deref().is_some_and(|l| l.chars().count() > MAX_LABEL) {
            return Err(format!("{at}a label is at most {MAX_LABEL} characters"));
        }
        if w.days.len() > 7 {
            return Err(format!("{at}at most 7 days"));
        }
        if w.start_minute > 1439 || w.end_minute == 0 || w.end_minute > 1440 {
            return Err(format!("{at}start_minute is 0 to 1439 and end_minute 1 to 1440, minutes past midnight"));
        }
        if w.start_minute == w.end_minute {
            return Err(format!("{at}it starts and ends at the same minute; a whole day is 0 to 1440"));
        }
        if w.tz.trim().is_empty() || !tz_known(w.tz.trim()) {
            return Err(format!("{at}`{}` is not a time zone the time zone database knows; use a name such as `UTC` or `America/Los_Angeles`", w.tz.trim()));
        }
        match (w.multiplier, w.has_rates()) {
            (Some(_), true) => return Err(format!("{at}give either a multiplier or rates of its own, not both")),
            (None, false) => return Err(format!("{at}give a multiplier (1.5 for half as much again) or rates of its own")),
            (Some(m), false) if !m.is_finite() || !(0.0..=MAX_MULTIPLIER).contains(&m) => return Err(format!("{at}the multiplier is a number from 0 to {MAX_MULTIPLIER}")),
            _ => {}
        }
        rates_ok(&at, [("usd_in", w.usd_in), ("usd_out", w.usd_out), ("usd_cache_read", w.usd_cache_read), ("usd_write_short", w.usd_write_short), ("usd_write_long", w.usd_write_long)])?;
    }
    Ok(())
}

/// A change to the usage settings: the time zone days are read in, a price
/// of the member's own, a plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum UsageChange {
    /// The usage time zone (IANA). Empty: the hub machine's own.
    Tz { tz: String },
    /// A price of the member's own for a model and tier from a day on
    /// (`YYYY-MM-DD`), USD per million tokens. It beats the bundled book.
    Price {
        model: String,
        #[serde(default)]
        tier: u8,
        from: String,
        usd_in: f64,
        usd_out: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usd_cache_read: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usd_write_short: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usd_write_long: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tier_over: Option<u64>,
        /// Rates for prompts above a size, on a standard, fast or batch price. With any, the
        /// long-context tier (1) is not picked for this price's requests.
        ///
        /// Rates for prompts above a size ([`ContextTier`]), on a standard,
        /// fast or batch price. With any, the long-context tier (1) is not
        /// picked for this price's requests: these are.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        context_tiers: Vec<ContextTier>,
        /// Times of the week the rates change in ([`PeakWindow`]); the first
        /// that covers a request applies.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        peak_windows: Vec<PeakWindow>,
    },
    DropPrice {
        model: String,
        #[serde(default)]
        tier: u8,
        from: String,
    },
    /// A monthly plan: what a subscription costs, so its leverage can be
    /// read. Without `id`, a new one.
    Plan {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        usd_month: f64,
    },
    DropPlan { id: i64 },
}

// ------------------------------------------------------------ live deltas

/// What was added to one rollup key since the last tick.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDelta {
    /// Unix hour, UTC.
    pub bucket_hour: i64,
    /// Local day number in the hub's usage time zone.
    pub day: i32,
    pub model: u32,
    pub harness: u32,
    pub role: u32,
    pub project: u32,
    pub provider: u32,
    #[serde(default)]
    pub tier: u8,
    pub events: u32,
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub reasoning: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write_short: u64,
    #[serde(default)]
    pub cache_write_long: u64,
    #[serde(default)]
    pub gen_ms: u64,
}

/// A dim a tick names that a reply may not have had: its id, kind
/// (1 provider, 2 model, 3 harness, 4 role, 5 project), name, and for a
/// model its display name and provider.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDim {
    pub id: u32,
    pub kind: u8,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<u32>,
}

/// New usage since the last tick, merged by rollup key: sent to clients
/// that asked for a live dashboard, at most four times a second.
/// `watermark` is the last event's number; `from` the one before the first
/// event this tick holds, so a client that missed a tick sees the gap.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageTick {
    pub from: u64,
    pub watermark: u64,
    pub at: Millis,
    pub deltas: Vec<UsageDelta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dims: Vec<UsageDim>,
    /// How each harness's history import stands, when that changed since
    /// the last tick: what a view's `importing` becomes (only the imports
    /// not yet done are shown). A tick may carry this alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub importing: Option<Vec<ImportProgress>>,
    /// The time zone, a price or a plan changed: every view is read again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub changed: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The reply to the dashboard ask: the columnar view the hub builds
/// (`docs/usage.md`), kept as JSON so its shape can grow without a frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageDashboardGot {
    pub req: u64,
    pub view: Value,
}

/// The usage settings: time zone, prices of the member's own, plans, and
/// the bundled book's models.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageSettingsGot {
    pub req: u64,
    pub settings: Value,
}

/// How each kind of dim is numbered in `usage_dim`.
pub mod dim {
    pub const PROVIDER: u8 = 1;
    pub const MODEL: u8 = 2;
    pub const HARNESS: u8 = 3;
    pub const ROLE: u8 = 4;
    pub const PROJECT: u8 = 5;
    pub const ACCOUNT: u8 = 6;
}

/// Sums by key, for a client or a test that folds ticks: the UTC hour and
/// the local day both, since in a half-hour zone one hour holds the end of
/// one day and the start of the next.
pub type DeltaKey = (i64, i32, u32, u32, u32, u32, u8);

/// Merges deltas by their rollup key.
pub fn merge_deltas(into: &mut BTreeMap<DeltaKey, UsageDelta>, delta: &UsageDelta) {
    let key = (delta.bucket_hour, delta.day, delta.model, delta.harness, delta.role, delta.project, delta.tier);
    let held = into.entry(key).or_insert_with(|| UsageDelta {
        events: 0,
        input: 0,
        output: 0,
        reasoning: 0,
        cache_read: 0,
        cache_write_short: 0,
        cache_write_long: 0,
        gen_ms: 0,
        ..delta.clone()
    });
    held.events += delta.events;
    held.input += delta.input;
    held.output += delta.output;
    held.reasoning += delta.reasoning;
    held.cache_read += delta.cache_read;
    held.cache_write_short += delta.cache_write_short;
    held.cache_write_long += delta.cache_write_long;
    held.gen_ms += delta.gen_ms;
}

// ------------------------------------------------------ router diagnostics

/// The header names pill-router's diagnostics come under: what the
/// gateway keeps of an answer's headers ([`router_said`]) and the hub
/// checks again before it keeps them.
pub const ROUTER_HEADER_PREFIX: &str = "x-pill-router-";

/// Most breakpoint hashes kept, and most characters of them.
pub const ROUTER_BREAKPOINTS_MOST: usize = 16;
pub const ROUTER_BREAKPOINTS_CHARS: usize = 512;

fn lower_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A cache cohort as the router names it: `c1_<16 lowercase hex>`.
pub fn valid_cache_cohort(text: &str) -> Option<String> {
    text.trim().strip_prefix("c1_").filter(|hex| lower_hex(hex, 16)).map(|hex| format!("c1_{hex}"))
}

/// A prompt prefix's hash: `p1_<16 lowercase hex>`.
pub fn valid_prefix_hash(text: &str) -> Option<String> {
    text.trim().strip_prefix("p1_").filter(|hex| lower_hex(hex, 16)).map(|hex| format!("p1_{hex}"))
}

fn breakpoint_part(part: &str) -> bool {
    (1..=24).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Cache breakpoint hashes: each `b1:<loc>:<ttl>:<12 lowercase hex>`, or
/// `auto:<ttl>:<12 lowercase hex>` for a provider's automatic top-level
/// cache point, the ones of any other shape dropped, 16 and 512 characters
/// at most. None when none is left.
pub fn valid_breakpoint_hashes(text: &str) -> Option<String> {
    let mut kept: Vec<&str> = Vec::new();
    let mut chars = 0;
    for token in text.split(',').map(str::trim) {
        if kept.len() >= ROUTER_BREAKPOINTS_MOST {
            break;
        }
        let parts: Vec<&str> = token.split(':').collect();
        let valid = match parts.as_slice() {
            ["b1", loc, ttl, hex] => breakpoint_part(loc) && breakpoint_part(ttl) && lower_hex(hex, 12),
            ["auto", ttl, hex] => breakpoint_part(ttl) && lower_hex(hex, 12),
            _ => false,
        };
        if !valid {
            continue;
        }
        let more = token.len() + usize::from(!kept.is_empty());
        if chars + more > ROUTER_BREAKPOINTS_CHARS {
            break;
        }
        chars += more;
        kept.push(token);
    }
    (!kept.is_empty()).then(|| kept.join(","))
}

/// A closed name as the router says one (`sticky_hit`, `http_oauth`,
/// `none`): one word of ASCII letters and `_`, 1 to 40 of them, brought to
/// lowercase. Which names there are is the reader's to say; anything not
/// of this shape is never one.
pub fn closed_name_shape(text: &str) -> Option<String> {
    let text = text.trim();
    ((1..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')).then(|| text.to_ascii_lowercase())
}

/// What pill-router said of one answer in its `x-pill-router-*` headers,
/// as the gateway keeps it on the request's record: each value a hash of
/// its fixed shape or a closed name's shape ([`router_said`]), never text
/// of a request, a prompt or a credential.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterSaid {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_cohort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_switch_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakpoint_hashes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_prefix_match: Option<String>,
    /// The speed (service tier) the answer ran at, as pill-router says on
    /// every committed answer to a request that asked for one
    /// (`x-pill-router-speed`): a canonical speed ([`valid_speed`]), so a
    /// request downgraded to `standard` (`route_switch_reason:
    /// speed_downgraded`) is told as `standard`, never as asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

/// A speed as pill-router says one in `x-pill-router-speed`: one of the
/// closed tokens `flex`, `standard`, `fast` and `ultrafast`
/// ([`crate::catalog::SPEED_ORDER`]), brought to lowercase; none for
/// anything else (`priority` and `default` are request words, never said
/// back).
pub fn valid_speed(text: &str) -> Option<String> {
    let text = closed_name_shape(text)?;
    crate::catalog::SPEED_ORDER.contains(&text.as_str()).then_some(text)
}

impl RouterSaid {
    pub fn is_empty(&self) -> bool {
        *self == RouterSaid::default()
    }
}

/// The router's seven `x-pill-router-*` headers of an answer, names in any
/// case: each value kept only when it is of its shape, the first such of
/// each; every other header and value is dropped. None when nothing is
/// left.
pub fn router_said<K: AsRef<str>, V: AsRef<str>>(headers: impl IntoIterator<Item = (K, V)>) -> Option<RouterSaid> {
    let mut out = RouterSaid::default();
    for (name, value) in headers {
        let name = name.as_ref().trim().to_ascii_lowercase().replace('_', "-");
        let Some(field) = name.strip_prefix(ROUTER_HEADER_PREFIX) else { continue };
        let value = value.as_ref();
        let (slot, kept) = match field {
            "cache-cohort" => (&mut out.cache_cohort, valid_cache_cohort(value)),
            "route-switch-reason" => (&mut out.route_switch_reason, closed_name_shape(value)),
            "transport" => (&mut out.transport, closed_name_shape(value)),
            "prefix-hash" => (&mut out.prefix_hash, valid_prefix_hash(value)),
            "breakpoint-hashes" => (&mut out.breakpoint_hashes, valid_breakpoint_hashes(value)),
            "prev-prefix-match" => (&mut out.prev_prefix_match, closed_name_shape(value)),
            "speed" => (&mut out.speed, valid_speed(value)),
            _ => continue,
        };
        if slot.is_none() {
            *slot = kept;
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn thread_and_outcome_filters_are_event_filters_and_left_out_when_empty() {
        let none = UsageFilter::default();
        assert!(none.is_empty() && !none.has_event_filters());
        assert_eq!(serde_json::to_value(&none).unwrap(), json!({}));
        // A rollup filter alone is no event filter.
        let projects = UsageFilter { include: UsageSets { projects: vec!["prj".into()], ..UsageSets::default() }, ..UsageFilter::default() };
        assert!(!projects.is_empty() && !projects.has_event_filters());
        assert_eq!(serde_json::to_value(&projects).unwrap(), json!({ "include": { "projects": ["prj"] } }));
        // Threads or outcomes, on either side, are.
        for sets in [UsageSets { threads: vec!["thr_a".into()], ..UsageSets::default() }, UsageSets { outcomes: vec!["out_a".into()], ..UsageSets::default() }] {
            assert!(!sets.is_empty() && sets.has_event_filters());
            let include = UsageFilter { include: sets.clone(), ..UsageFilter::default() };
            let exclude = UsageFilter { exclude: sets.clone(), ..UsageFilter::default() };
            assert!(include.has_event_filters() && exclude.has_event_filters() && !include.is_empty() && !exclude.is_empty());
            let back: UsageFilter = serde_json::from_value(serde_json::to_value(&include).unwrap()).unwrap();
            assert_eq!(back, include);
        }
        let read: UsageFilter = serde_json::from_value(json!({ "include": { "threads": ["thr_a"] }, "exclude": { "outcomes": ["out_b"] } })).unwrap();
        assert_eq!((read.include.threads.as_slice(), read.exclude.outcomes.as_slice()), (&["thr_a".to_owned()][..], &["out_b".to_owned()][..]));
        // A filter from before them still reads.
        let old: UsageFilter = serde_json::from_value(json!({ "include": { "models": ["m"] } })).unwrap();
        assert!(!old.has_event_filters());
    }

    #[test]
    fn a_split_by_thread_or_outcome_is_read_from_the_events() {
        for (text, group, events) in [
            ("model", UsageGroup::Model, false),
            ("provider", UsageGroup::Provider, false),
            ("harness", UsageGroup::Harness, false),
            ("role", UsageGroup::Role, false),
            ("project", UsageGroup::Project, false),
            ("thread", UsageGroup::Thread, true),
            ("outcome", UsageGroup::Outcome, true),
        ] {
            assert_eq!(UsageGroup::parse(text), Some(group));
            assert_eq!(serde_json::to_value(group).unwrap(), json!(text));
            assert_eq!(serde_json::from_value::<UsageGroup>(json!(text)).unwrap(), group);
            assert_eq!(group.is_event_backed(), events, "{text}");
        }
        assert_eq!(UsageGroup::parse("threads"), None);
    }

    #[test]
    fn anthropic_splits_its_writes_by_lifetime() {
        let usage = json!({"input_tokens": 12, "cache_read_input_tokens": 400, "cache_creation_input_tokens": 300,
            "cache_creation": {"ephemeral_5m_input_tokens": 200, "ephemeral_1h_input_tokens": 100}, "output_tokens": 55});
        let t = from_anthropic(&usage);
        assert_eq!(t, Tokens { input: 12, output: 55, reasoning: 0, cache_read: 400, cache_write_short: 200, cache_write_long: 100 });
        // No breakdown: every write is short-lived.
        let t = from_anthropic(&json!({"input_tokens": 1, "cache_creation_input_tokens": 30, "output_tokens": 2}));
        assert_eq!((t.cache_write_short, t.cache_write_long), (30, 0));
        assert_eq!(t.prompt(), 31);
    }

    #[test]
    fn openai_input_holds_the_cache_and_output_holds_the_reasoning() {
        let usage = json!({"input_tokens": 100, "input_tokens_details": {"cached_tokens": 80},
            "output_tokens": 30, "output_tokens_details": {"reasoning_tokens": 20}, "total_tokens": 130});
        let t = from_openai_responses(&usage);
        assert_eq!(t, Tokens { input: 20, output: 30, reasoning: 20, cache_read: 80, cache_write_short: 0, cache_write_long: 0 });
        // The double-count trap: the total is the provider's own total.
        assert_eq!(t.total(), 130);
        let chat = json!({"prompt_tokens": 50, "prompt_tokens_details": {"cached_tokens": 10}, "completion_tokens": 7,
            "completion_tokens_details": {"reasoning_tokens": 3}});
        assert_eq!(from_openai_chat(&chat), Tokens { input: 40, output: 7, reasoning: 3, cache_read: 10, ..Tokens::default() });
    }

    #[test]
    fn gemini_thinking_is_inside_output_once() {
        let usage = json!({"promptTokenCount": 1000, "cachedContentTokenCount": 600, "candidatesTokenCount": 40, "thoughtsTokenCount": 60, "totalTokenCount": 1100});
        let t = from_gemini(&usage);
        assert_eq!(t, Tokens { input: 400, output: 100, reasoning: 60, cache_read: 600, ..Tokens::default() });
        assert_eq!(t.total(), 1100, "the provider's total, not one with the thoughts twice");
    }

    #[test]
    fn codex_and_opencode() {
        let codex = json!({"input_tokens": 9000, "cached_input_tokens": 8000, "output_tokens": 300, "reasoning_output_tokens": 200, "total_tokens": 9300});
        let t = from_codex(&codex);
        assert_eq!((t.input, t.cache_read, t.output, t.reasoning, t.total()), (1000, 8000, 300, 200, 9300));
        let oc = json!({"input": 10, "output": 5, "reasoning": 4, "cache": {"read": 100, "write": 20}});
        let t = from_opencode(&oc);
        assert_eq!((t.input, t.output, t.reasoning, t.cache_read, t.cache_write_short), (10, 9, 4, 100, 20));
    }

    #[test]
    fn model_names_come_to_their_canonical_id() {
        assert_eq!(normalise_model("anthropic/claude-opus-5.5[1m]"), "claude-opus-5-5");
        assert_eq!(normalise_model("claude-opus-5-5-20261101"), "claude-opus-5-5");
        assert_eq!(normalise_model("Claude-Sonnet-4-5@20250929"), "claude-sonnet-4-5");
        assert_eq!(normalise_model("models/gemini-2.5-pro"), "gemini-2.5-pro");
        assert_eq!(normalise_model("gpt-6.2-astra-2026-11-01"), "gpt-6.2-astra");
        assert_eq!(normalise_model("gpt-6.1-sol-latest"), "gpt-6.1-sol");
        assert_eq!(normalise_model("o3"), "o3");
    }

    #[test]
    fn a_request_has_one_key_on_either_path() {
        let gw = dedupe_key(Some("claude"), Some("claude-opus-5-5"), Some("msg_01"), Some("req_1"), || unreachable!());
        let imp = dedupe_key(Some("anthropic"), Some("claude-opus-5-5-20261101"), Some("msg_01"), None, || unreachable!());
        assert_eq!(gw, imp);
        assert_eq!(gw, "msg:anthropic:msg_01");
        assert_eq!(dedupe_key(Some("codex"), None, None, Some("req_9"), || unreachable!()), "gw:req_9");
        assert_eq!(dedupe_key(None, None, None, None, || "imp:x".into()), "imp:x");
        assert_eq!(family(Some("codex"), Some("gpt-6.1-sol")), "openai");
        assert_eq!(family(Some("google-antigravity"), Some("claude-sonnet-4-5")), "anthropic");
        assert_eq!(family(Some("google-antigravity"), Some("gemini-4-neon")), "google");
    }

    #[test]
    fn openai_cache_writes_are_in_the_prompt_once() {
        let usage = json!({"input_tokens": 1000, "input_tokens_details": {"cached_tokens": 600, "cache_write_30m_tokens": 100, "cache_write_12h_tokens": 50}, "output_tokens": 10});
        let t = from_openai_responses(&usage);
        assert_eq!((t.input, t.cache_read, t.cache_write_short, t.cache_write_long), (250, 600, 100, 50));
        assert_eq!(t.prompt(), 1000, "the provider's prompt, nothing in it twice");
    }

    #[test]
    fn deltas_merge_by_hour_and_local_day() {
        // Kolkata: 18:00-19:00 UTC holds 23:30 of one day and 00:00 of the next.
        let a = UsageDelta { bucket_hour: 10, day: 100, model: 1, events: 1, input: 5, ..UsageDelta::default() };
        let b = UsageDelta { day: 101, ..a.clone() };
        let mut merged = BTreeMap::new();
        merge_deltas(&mut merged, &a);
        merge_deltas(&mut merged, &b);
        merge_deltas(&mut merged, &a);
        let days: Vec<(i32, u32)> = merged.values().map(|d| (d.day, d.events)).collect();
        assert_eq!(days, vec![(100, 2), (101, 1)]);
    }

    #[test]
    fn ranges_read_as_written() {
        assert_eq!(serde_json::to_value(UsageRange::H24).unwrap(), json!("24h"));
        assert_eq!(serde_json::from_value::<UsageRange>(json!("all")).unwrap(), UsageRange::All);
        assert_eq!(serde_json::to_value(UsageRange::Custom { from: 1, to: 2 }).unwrap(), json!({"custom": {"from": 1, "to": 2}}));
    }

    fn price(tiers: Vec<ContextTier>, windows: Vec<PeakWindow>) -> UsageChange {
        UsageChange::Price {
            model: "acme-1".into(),
            tier: 0,
            from: "2026-01-01".into(),
            usd_in: 3.0,
            usd_out: 15.0,
            usd_cache_read: Some(0.3),
            usd_write_short: Some(3.75),
            usd_write_long: Some(6.0),
            tier_over: None,
            context_tiers: tiers,
            peak_windows: windows,
        }
    }

    /// A price change with one field set.
    macro_rules! with {
        ($change:expr, $field:ident = $value:expr) => {{
            let mut change = $change;
            if let UsageChange::Price { $field, .. } = &mut change {
                *$field = $value;
            }
            change
        }};
    }

    fn tier(above: u64) -> ContextTier {
        ContextTier { above_tokens: above, usd_in: 6.0, usd_out: 22.5, usd_cache_read: None, usd_write_short: None, usd_write_long: None }
    }

    fn window(start: u16, end: u16) -> PeakWindow {
        PeakWindow { label: None, days: Vec::new(), start_minute: start, end_minute: end, tz: "UTC".into(), multiplier: Some(1.5), usd_in: None, usd_out: None, usd_cache_read: None, usd_write_short: None, usd_write_long: None }
    }

    fn known(tz: &str) -> bool {
        ["UTC", "America/Los_Angeles", "Asia/Dubai"].contains(&tz)
    }

    #[test]
    fn a_peak_window_names_at_most_seven_days() {
        let days = |n: usize| PeakWindow { days: WeekDay::ALL.iter().cycle().take(n).copied().collect(), ..window(540, 1020) };
        assert_eq!(check_price(&price(Vec::new(), vec![days(7)]), &known), Ok(()));
        assert_eq!(check_price(&price(Vec::new(), vec![window(0, 60), days(8)]), &known), Err("peak window 2: at most 7 days".into()));
    }

    #[test]
    fn a_price_written_before_rules_reads_and_writes_as_it_was() {
        let legacy = json!({"op": "price", "model": "kimi-k3", "tier": 0, "from": "2026-11-01", "usd_in": 0.6, "usd_out": 2.5, "usd_cache_read": 0.15});
        let change: UsageChange = serde_json::from_value(legacy.clone()).unwrap();
        let UsageChange::Price { context_tiers, peak_windows, usd_write_short, .. } = &change else { panic!("{change:?}") };
        assert!(context_tiers.is_empty() && peak_windows.is_empty() && usd_write_short.is_none());
        assert_eq!(serde_json::to_value(&change).unwrap(), legacy, "no new keys on an old price");
        // The oldest shape of all: input and output alone.
        let bare: UsageChange = serde_json::from_value(json!({"op": "price", "model": "m", "from": "2026-01-01", "usd_in": 1, "usd_out": 2})).unwrap();
        assert!(matches!(bare, UsageChange::Price { tier: 0, usd_cache_read: None, .. }));
        assert_eq!(check_price(&bare, &known), Ok(()));
    }

    #[test]
    fn rules_read_from_either_name_and_write_one_way() {
        let rich = json!({"op": "price", "model": "acme-1", "from": "2026-01-01", "usd_in": 3, "usd_out": 15, "usd_cache_read": 0.3, "usd_write_short": 3.75, "usd_write_long": 6,
            "context_tiers": [{"above_tokens": 200000, "input": 6, "output": 22.5, "cache_read": 0.6, "cache_write": 7.5, "cache_write_1h": 12}],
            "peak_windows": [{"label": "Weekday peak", "days": ["mon", 1, "Wednesday", "THU", 4], "start_minute": 540, "end_minute": 1020, "timezone": "America/Los_Angeles", "multiplier": 1.5},
                             {"start_minute": 1320, "end_minute": 360, "usd_in": 1.5}]});
        let change: UsageChange = serde_json::from_value(rich).unwrap();
        let UsageChange::Price { context_tiers, peak_windows, .. } = &change else { panic!() };
        assert_eq!(context_tiers[0], ContextTier { above_tokens: 200_000, usd_in: 6.0, usd_out: 22.5, usd_cache_read: Some(0.6), usd_write_short: Some(7.5), usd_write_long: Some(12.0) });
        assert_eq!(peak_windows[0].days, vec![WeekDay::Mon, WeekDay::Tue, WeekDay::Wed, WeekDay::Thu, WeekDay::Fri]);
        assert_eq!(peak_windows[1].tz, "UTC", "a window with no zone is read in UTC");
        assert_eq!(check_price(&change, &known), Ok(()));
        let written = serde_json::to_value(&change).unwrap();
        assert_eq!(written["context_tiers"][0], json!({"above_tokens": 200000, "usd_in": 6.0, "usd_out": 22.5, "usd_cache_read": 0.6, "usd_write_short": 7.5, "usd_write_long": 12.0}));
        assert_eq!(written["peak_windows"][0]["days"], json!(["mon", "tue", "wed", "thu", "fri"]));
        assert_eq!(written["peak_windows"][0]["tz"], "America/Los_Angeles");
        assert_eq!(written["peak_windows"][1], json!({"start_minute": 1320, "end_minute": 360, "tz": "UTC", "usd_in": 1.5}));
        let back: UsageChange = serde_json::from_value(written).unwrap();
        assert_eq!(back, change);
        // A day that is no day.
        for day in [json!(7), json!("mo"), json!("someday"), json!(-1)] {
            assert!(serde_json::from_value::<WeekDay>(day.clone()).is_err(), "{day}");
        }
    }

    #[test]
    fn a_window_covers_its_days_and_runs_past_midnight_into_the_next() {
        let day = PeakWindow { days: vec![WeekDay::Mon, WeekDay::Tue], ..window(9 * 60, 17 * 60) };
        assert!(day.covers(WeekDay::Mon, 9 * 60));
        assert!(day.covers(WeekDay::Tue, 17 * 60 - 1));
        assert!(!day.covers(WeekDay::Tue, 17 * 60), "the end is not in it");
        assert!(!day.covers(WeekDay::Mon, 9 * 60 - 1));
        assert!(!day.covers(WeekDay::Wed, 12 * 60), "another day");
        // Friday 22:00 to 06:00: Friday night and Saturday morning, not
        // Friday morning or Saturday night.
        let night = PeakWindow { days: vec![WeekDay::Fri], ..window(22 * 60, 6 * 60) };
        assert!(night.covers(WeekDay::Fri, 23 * 60));
        assert!(night.covers(WeekDay::Sat, 5 * 60 + 59));
        assert!(!night.covers(WeekDay::Sat, 6 * 60));
        assert!(!night.covers(WeekDay::Fri, 3 * 60), "Friday morning follows Thursday");
        assert!(!night.covers(WeekDay::Sat, 23 * 60));
        // Sunday night runs into Monday.
        let sunday = PeakWindow { days: vec![WeekDay::Sun], ..window(23 * 60, 60) };
        assert!(sunday.covers(WeekDay::Mon, 30));
        // No days: every day; the whole day.
        let always = window(0, 1440);
        assert!(WeekDay::ALL.iter().all(|d| always.covers(*d, 0) && always.covers(*d, 1439)));
    }

    #[test]
    fn a_price_with_rules_out_of_bounds_is_refused_with_its_reason() {
        let refused = |change: UsageChange, want: &str| {
            let why = check_price(&change, &known).expect_err(want);
            assert!(why.contains(want), "{why:?} should say {want:?}");
        };
        let rate = |v: f64| with!(price(Vec::new(), Vec::new()), usd_in = v);
        refused(rate(-1.0), "zero or more");
        refused(rate(f64::NAN), "zero or more");
        refused(rate(f64::INFINITY), "zero or more");
        refused(rate(MAX_RATE * 2.0), "at most");
        refused(with!(price(Vec::new(), Vec::new()), usd_write_long = Some(-0.1)), "zero or more");
        refused(with!(price(Vec::new(), Vec::new()), from = "2026-13-01".into()), "YYYY-MM-DD");
        refused(with!(price(Vec::new(), Vec::new()), tier = 4), "tier from 0 to 3");
        refused(with!(price(Vec::new(), Vec::new()), tier_over = Some(0)), "tier_over");
        // Context tiers.
        refused(price(vec![tier(0)], Vec::new()), "above_tokens");
        refused(price(vec![tier(MAX_ABOVE_TOKENS + 1)], Vec::new()), "above_tokens");
        refused(price(vec![tier(200_000), tier(100_000), tier(200_000)], Vec::new()), "each threshold once");
        refused(price((1..=8).map(|n| tier(n * 10_000)).collect(), Vec::new()), "at most 7 context tiers");
        refused(price(vec![ContextTier { usd_out: f64::NAN, ..tier(100_000) }], Vec::new()), "context tier 1: usd_out");
        refused(price(vec![ContextTier { usd_cache_read: Some(-1.0), ..tier(100_000) }], Vec::new()), "usd_cache_read");
        refused(with!(with!(price(vec![tier(200_000)], Vec::new()), tier = 1), tier_over = Some(100_000)), "standard price");
        // Peak windows.
        refused(price(Vec::new(), vec![window(60, 60)]), "same minute");
        refused(price(Vec::new(), vec![window(1440, 60)]), "start_minute");
        refused(price(Vec::new(), vec![window(0, 1441)]), "end_minute");
        refused(price(Vec::new(), vec![window(0, 0)]), "end_minute");
        refused(price(Vec::new(), vec![PeakWindow { tz: "Mars/Olympus".into(), ..window(0, 60) }]), "Mars/Olympus");
        refused(price(Vec::new(), vec![PeakWindow { tz: " ".into(), ..window(0, 60) }]), "time zone");
        refused(price(Vec::new(), vec![PeakWindow { usd_in: Some(1.0), ..window(0, 60) }]), "not both");
        refused(price(Vec::new(), vec![PeakWindow { multiplier: None, ..window(0, 60) }]), "a multiplier");
        refused(price(Vec::new(), vec![PeakWindow { multiplier: Some(-0.5), ..window(0, 60) }]), "multiplier is a number");
        refused(price(Vec::new(), vec![PeakWindow { multiplier: Some(f64::NAN), ..window(0, 60) }]), "multiplier is a number");
        refused(price(Vec::new(), vec![PeakWindow { multiplier: None, usd_out: Some(f64::INFINITY), ..window(0, 60) }]), "peak window 1: usd_out");
        refused(price(Vec::new(), vec![PeakWindow { label: Some("x".repeat(MAX_LABEL + 1)), ..window(0, 60) }]), "label");
        refused(price(Vec::new(), vec![window(0, 60); MAX_PEAK_WINDOWS + 1]), "at most 3 peak windows");
        // Within bounds: zero, a free off-peak window, the whole day.
        let fine = price(vec![tier(100_000), tier(200_000)], vec![PeakWindow { multiplier: Some(0.0), ..window(0, 1440) }, PeakWindow { multiplier: None, usd_in: Some(0.0), ..window(1320, 360) }]);
        assert_eq!(check_price(&fine, &known), Ok(()));
        assert_eq!(check_price(&UsageChange::Tz { tz: "nowhere".into() }, &known), Ok(()), "only prices are checked here");
    }

    /// The bundled book reads, and its long-context cliffs are found
    /// however a router, cloud or harness names the model.
    #[test]
    fn long_context_cliffs_come_from_the_bundled_book() {
        let book: Value = serde_json::from_str(BUNDLED_PRICES).expect("providers/prices.json reads");
        assert!(book["models"].as_array().is_some_and(|m| !m.is_empty()), "the book has models");
        assert!(bundled_cliffs().cliffs.values().any(Option::is_some), "some model has a long-context cliff");
        for name in ["claude-haiku-5-5", "haiku", "claude-haiku", "Claude-Haiku-5.5", "openrouter/anthropic/claude-haiku-5.5", "anthropic/claude-haiku-5-5", "claude-haiku-5-5:thinking", "claude-haiku-5-5-high", "claude-haiku-5-5[1m]"] {
            assert_eq!(bundled_long_context_threshold(name), Some(100_000), "{name}");
        }
        assert_eq!(bundled_long_context_threshold("claude-sonnet-4"), Some(200_000));
        assert_eq!(bundled_long_context_threshold("gemini-3.1-pro-preview"), Some(200_000));
        assert_eq!(bundled_long_context_threshold("gemini-3.1-pro"), Some(200_000), "an alias");
        assert_eq!(bundled_long_context_threshold("gpt-5.4"), Some(272_000));
        // Helium is known to the book and priced flat: its none is its own,
        // not a miss that would fall on to another model's cliff.
        let helium = bundled_cliffs();
        for name in ["gemini-helium", "gemini-4-helium", "google/gemini-helium"] {
            assert_eq!(helium.names.get(&normalise_model(name)).map(String::as_str), Some("gemini-helium"), "{name}");
        }
        for name in ["gemini-helium", "gemini-4-helium", "google/gemini-helium", "gemini-helium-high"] {
            assert_eq!(bundled_long_context_threshold(name), None, "{name}: a flat 1M window");
        }
        assert_eq!(helium.cliffs.get("gemini-helium"), Some(&None), "known, with no cliff");
        // The 12 Jan 2027 Gemini 4 cache-write rows move no cliff.
        for id in ["gemini-4-carbon", "gemini-4-argon", "gemini-4-neon", "gemini-4-neon-control", "gemini-4-hydrogen"] {
            assert_eq!(helium.cliffs.get(id), Some(&None), "{id}");
        }
        assert_eq!(bundled_long_context_threshold("no-such-model-anywhere"), None);
        assert_eq!(bundled_long_context_threshold(""), None);
        assert_eq!(canonical_model("us.anthropic.claude-haiku-5-5-20261101-v1:0"), "claude-haiku-5-5");
    }

    /// Meta's Muse and Z.ai's GLM 5.3 models are known to the bundled book
    /// with flat windows, and the harness spellings (`gemini-4-neon-c`,
    /// Muse's `-contributor` ids) reach their own models.
    #[test]
    fn muse_glm_5_3_and_the_neon_control_arm_are_known_flat() {
        for id in ["muse-wonder-1.0", "muse-spark-1.3", "muse-ember-1.1", "glm-5.3", "glm-5.3-flash", "glm-5.3-flashx"] {
            assert_eq!(bundled_cliffs().cliffs.get(id), Some(&None), "{id}");
            assert_eq!(bundled_long_context_threshold(id), None, "{id}");
        }
        for (alias, id) in [("gemini-4-neon-c", "gemini-4-neon-control"), ("muse-wonder-1.0-contributor", "muse-wonder-1.0"), ("muse-spark-1.3-contributor", "muse-spark-1.3")] {
            assert_eq!(bundled_cliffs().names.get(alias), Some(&id.to_owned()), "{alias}");
            assert_eq!(bundled_long_context_threshold(alias), None, "{alias}");
        }
    }

    /// A `same_thread` routine moves on at 120K tokens, or at 80% of a
    /// lower long-context cliff.
    #[test]
    fn a_same_thread_routines_default_ceiling_is_held_under_the_price_cliff() {
        for name in ["claude-haiku-5-5", "haiku", "openrouter/anthropic/claude-haiku-5.5"] {
            assert_eq!(routine_same_thread_max_context_default(Some(name)), 80_000, "{name}");
        }
        for name in ["claude-sonnet-4", "gemini-3.1-pro-preview", "gpt-5.4", "no-such-model-anywhere"] {
            assert_eq!(routine_same_thread_max_context_default(Some(name)), 120_000, "{name}");
        }
        assert_eq!(routine_same_thread_max_context_default(None), 120_000);
    }

    /// A name with characters of more than one byte near its end is read,
    /// never cut inside a character (the record's writer would panic): it
    /// is no model the book knows.
    #[test]
    fn a_name_with_characters_of_more_than_one_byte_is_read_whole() {
        for name in ["gpt\u{2011}5.4\u{2011}mini", "modèle-de-test", "a\u{2011}2026-11-01", "ünïcödé-2026-11-01", "é", "claude-haiku-5-5\u{2011}"] {
            let normalised = normalise_model(name);
            assert!(!normalised.is_empty(), "{name}");
            let _ = canonical_model(name);
            assert_eq!(bundled_long_context_threshold(name), None, "{name}");
            assert_eq!(routine_same_thread_max_context_default(Some(name)), 120_000, "{name}");
        }
        assert_eq!(normalise_model("a\u{2011}2026-11-01"), "a\u{2011}2026-11-01", "no date stamp after a non-ASCII dash");
        assert_eq!(normalise_model("model-x-2026-11-01"), "model-x", "an ASCII date stamp still goes");
        assert_eq!(normalise_model("claude-opus-5-5-20261101"), "claude-opus-5-5");
    }

    /// As the hub's book bills: a standard rate's context tiers take the
    /// place of a long-context rate's `tier_over`; and a model the book
    /// prices with no cliff stops the lookup, never reaching another's
    /// cliff by an effort suffix taken off.
    #[test]
    fn context_tiers_come_first_and_a_known_flat_model_stops_the_lookup() {
        let book = cliffs_of(&serde_json::json!({ "models": [
            { "id": "tiered", "rates": [
                { "tier": 0, "from": "2000-01-01", "context_tiers": [{ "above_tokens": 300_000 }, { "above_tokens": 250_000 }] },
                { "tier": 1, "from": "2000-01-01", "tier_over": 100_000 },
            ] },
            { "id": "coder", "rates": [{ "tier": 0, "from": "2000-01-01" }, { "tier": 1, "from": "2000-01-01", "tier_over": 50_000 }] },
            { "id": "coder-max", "rates": [{ "tier": 0, "from": "2000-01-01" }] },
            { "id": "cliffy", "aliases": ["coder-max-alias"], "rates": [{ "tier": 1, "from": "2000-01-01", "tier_over": 64_000 }] },
        ] }));
        assert_eq!(threshold_in(&book, "tiered"), Some(250_000), "the lowest context tier, not tier 1's 100K");
        assert_eq!(threshold_in(&book, "coder"), Some(50_000));
        assert_eq!(threshold_in(&book, "coder-max"), None, "priced flat: never `coder`'s cliff by `-max` taken off");
        assert_eq!(threshold_in(&book, "coder-max-high"), None, "`-high` off reaches `coder-max`, which stops it");
        assert_eq!(threshold_in(&book, "coder-high"), Some(50_000));
        assert_eq!(threshold_in(&book, "coder-max-alias"), Some(64_000), "an alias names its own model");
        assert_eq!(threshold_in(&book, "unknown-max"), None);
    }

    /// The gateway keeps only what is of its shape: hashes of their fixed
    /// shape and one-word closed names, never words of a prompt.
    #[test]
    fn router_said_keeps_only_shaped_values() {
        let said = router_said([
            ("X-Pill-Router-Cache-Cohort", "c1_0123456789abcdef"),
            ("x-pill-router-route-switch-reason", "Sticky_Hit"),
            ("x-pill-router-transport", "summarise my secret plan"),
            ("x-pill-router-prefix-hash", "p1_0123"),
            ("x-pill-router-breakpoint-hashes", "my prompt, b1:system:5m:0123456789ab"),
            ("x-pill-router-prev-prefix-match", "hit"),
            ("x-pill-router-prompt", "the whole prompt"),
            ("content-type", "application/json"),
        ])
        .unwrap();
        assert_eq!(said.cache_cohort.as_deref(), Some("c1_0123456789abcdef"));
        assert_eq!(said.route_switch_reason.as_deref(), Some("sticky_hit"));
        assert_eq!(said.transport, None, "words are never a closed name");
        assert_eq!(said.prefix_hash, None);
        assert_eq!(said.breakpoint_hashes.as_deref(), Some("b1:system:5m:0123456789ab"));
        assert_eq!(said.prev_prefix_match.as_deref(), Some("hit"));
        assert_eq!(router_said([("x-pill-router-transport", "acp"), ("x-pill-router-transport", "api")]).unwrap().transport.as_deref(), Some("acp"), "the first kept");
        assert_eq!(router_said([("x-pill-router-transport", "not one"), ("x-request-id", "r")]), None);
        assert_eq!(router_said(Vec::<(&str, &str)>::new()), None);
    }

    /// The speed an answer ran at, as pill-router says it: a closed token
    /// alone, a downgrade told with its reason.
    #[test]
    fn router_said_keeps_the_applied_speed() {
        let said = router_said([("X-Pill-Router-Speed", "Standard"), ("x-pill-router-route-switch-reason", "speed_downgraded")]).unwrap();
        assert_eq!((said.speed.as_deref(), said.route_switch_reason.as_deref()), (Some("standard"), Some("speed_downgraded")));
        assert_eq!(router_said([("x-pill-router-speed", "ultrafast")]).unwrap().speed.as_deref(), Some("ultrafast"));
        for odd in ["priority", "default", "very fast", "turbo", ""] {
            assert_eq!(router_said([("x-pill-router-speed", odd)]), None, "{odd}");
        }
        let back: RouterSaid = serde_json::from_value(json!({ "transport": "api" })).unwrap();
        assert_eq!(back.speed, None, "an older gateway's record says none");
    }
}
