use std::collections::BTreeMap;
use std::time::Instant;

use pill_gateway::error::Origin;
use pill_gateway::hub::{Ended, Sizes};
use pill_proto::usage::{dedupe_key, ImportedUsage, Tokens, UsageFilter, UsageGroup, UsageRange, UsageSets};
use pill_proto::IdGen;
use proptest::prelude::*;

use super::read::Ask;
use super::zone::{week_of, week_start, Zone, DAY_MS, HOUR_MS};
use super::*;

/// Fri 27 Nov 2026, 10:00 UTC.
const NOW: i64 = 1_795_773_600_000;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("pill-hub-usage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn db(&self) -> PathBuf {
        self.0.join("usage.db")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn record(at: Millis, thread: Option<ThreadId>) -> RequestRecord {
    RequestRecord {
        id: format!("req_{at}"),
        at,
        thread,
        role: None,
        project: None,
        compartment: None,
        account: Some("an-account".into()),
        model: Some("a-model".into()),
        format: None,
        streamed: true,
        sizes: Sizes { input: Some(4), output: Some(9), ..Sizes::default() },
        bytes_in: 100,
        bytes_out: 200,
        queued_ms: 0,
        waited_ms: 0,
        first_byte_ms: Some(5),
        total_ms: 9,
        attempts: 1,
        status: 200,
        origin: Origin::Provider,
        ended: Ended::Done,
        moved_from: None,
        harness: None,
        provider: None,
        turn: None,
        provider_msg_id: None,
        speed: None,
        router: None,
        geo_us: false,
        reported_usd: None,
    }
}

fn opus(at: Millis, id: &str, msg: Option<&str>) -> RequestRecord {
    RequestRecord {
        id: id.into(),
        model: Some("claude-opus-5-5".into()),
        format: Some("messages".into()),
        harness: Some("claude-code".into()),
        provider: Some("claude".into()),
        provider_msg_id: msg.map(str::to_owned),
        sizes: Sizes { input: Some(1_000), output: Some(2_000), cache_read: Some(100_000), cache_write: Some(3_000), cache_write_long: Some(1_000), ..Sizes::default() },
        first_byte_ms: Some(1_000),
        total_ms: 21_000,
        ..record(at, None)
    }
}

fn ask(range: UsageRange) -> Ask {
    Ask { range, tz: Some("UTC".into()), group_by: UsageGroup::Model, filter: UsageFilter::default(), now: NOW, scope: None }
}

fn utc(requests: &Requests) {
    requests.settings(Some(&UsageChange::Tz { tz: "UTC".into() })).unwrap();
}

#[test]
fn records_are_kept_by_thread_and_cut_at_a_stated_size_and_age() {
    let dir = Scratch::new("records");
    let requests = Requests::open(&dir.db(), Keep { rows: 5, ms: 1_000 }).unwrap();
    let mut ids = IdGen::new();
    let (one, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
    // Old ones, then newer ones: more than are kept.
    requests.write(&[record(10, Some(one.clone())), record(11, Some(other.clone()))], 20);
    let batch: Vec<RequestRecord> = (0..6).map(|n| record(2_000 + n, Some(one.clone()))).collect();
    requests.write(&batch, 2_010);
    requests.write(&[record(2_020, None)], 2_020);
    assert_eq!(requests.read(None, 100).unwrap().len(), 9);
    // The two that are too old go, and of the rest the newest five stay.
    requests.cut(2_030);
    let all = requests.read(None, 100).unwrap();
    assert_eq!(all.len(), 5, "{all:?}");
    assert_eq!(all[0]["at"], 2_020);
    assert!(all[0]["thread"].is_null(), "a refused request with no thread is recorded too");
    let ones = requests.read(Some(&one), 100).unwrap();
    assert_eq!(ones.len(), 4);
    assert!(requests.read(Some(&other), 100).unwrap().is_empty());
    // A record has sizes, times and how it ended, and no text.
    assert_eq!((&ones[0]["status"], &ones[0]["ended"], &ones[0]["sizes"]["output"]), (&200.into(), &"done".into(), &9.into()));
    // Given twice, a record is kept once.
    requests.write(&[record(2_020, None)], 2_040);
    assert_eq!(requests.read(None, 100).unwrap().len(), 5);
    requests.lost(3);
    let view = requests.view();
    assert_eq!((view.lost, view.held), (3, 5));
}

#[test]
fn a_store_from_before_usage_is_taken_to_the_newest_step() {
    let dir = Scratch::new("migrate");
    {
        let conn = Connection::open(dir.db()).unwrap();
        conn.execute_batch(
            "CREATE TABLE request (id INTEGER PRIMARY KEY, rid TEXT UNIQUE, at INTEGER NOT NULL, thread TEXT, account TEXT, body TEXT NOT NULL);
             INSERT INTO request (rid, at, body) VALUES ('req_old', 1, '{}');",
        )
        .unwrap();
    }
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let version: i64 = requests.lock().conn.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
    assert_eq!(version, schema::VERSION);
    assert_eq!(requests.view().held, 1, "the old records stay");
    let priced: i64 = requests.lock().conn.query_row("SELECT COUNT(*) FROM usage_price WHERE origin = 1", [], |row| row.get(0)).unwrap();
    assert!(priced > 60);
    drop(requests);
    // Opened again: nothing is loaded twice.
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let again: i64 = requests.lock().conn.query_row("SELECT COUNT(*) FROM usage_price WHERE origin = 1", [], |row| row.get(0)).unwrap();
    assert_eq!(again, priced);
}

#[test]
fn a_refusal_with_no_tokens_is_no_turn() {
    let dir = Scratch::new("refusal");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let refused = RequestRecord { sizes: Sizes::default(), ended: Ended::Refused, status: 429, ..record(NOW - 1000, None) };
    requests.write(&[refused], NOW);
    let events: i64 = requests.lock().conn.query_row("SELECT COUNT(*) FROM usage_event", [], |row| row.get(0)).unwrap();
    assert_eq!(events, 0);
    assert!(requests.take_tick(NOW).is_empty());
}

/// The importer's event for a gateway record's request, as a transcript
/// gives it.
fn imported_like(record: &RequestRecord) -> ImportedUsage {
    ImportedUsage {
        key: dedupe_key(Some("anthropic"), Some("claude-opus-5-5-20261101"), record.provider_msg_id.as_deref(), None, || "imp:x".into()),
        at: record.at + record.total_ms as i64,
        harness: "claude-code".into(),
        provider: Some("anthropic".into()),
        model: Some("claude-opus-5-5-20261101".into()),
        session: Some("s".into()),
        project: Some("pill".into()),
        tokens: pill_gateway::usage::of_record(record),
        gen_ms: 20_000,
        speed: None,
        thread: None,
        account: None,
    }
}

#[test]
fn a_request_seen_by_the_gateway_and_the_importer_counts_once_in_either_order() {
    for gateway_first in [true, false] {
        let dir = Scratch::new(&format!("dedupe-{gateway_first}"));
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        let live = opus(NOW - 60_000, "req_1", Some("msg_01"));
        let frame = UsageFrame { epoch: String::new(), upto: 1, events: vec![imported_like(&live)], progress: vec![] };
        if gateway_first {
            requests.write(std::slice::from_ref(&live), NOW);
            assert_eq!(requests.import("nod_a", &frame, NOW).unwrap(), 1);
        } else {
            requests.import("nod_a", &frame, NOW).unwrap();
            requests.write(std::slice::from_ref(&live), NOW);
        }
        let conn = &requests.lock().conn;
        let events: i64 = conn.query_row("SELECT COUNT(*) FROM usage_event", [], |row| row.get(0)).unwrap();
        let rolled: i64 = conn.query_row("SELECT SUM(events) FROM usage_rollup_day", [], |row| row.get(0)).unwrap();
        assert_eq!((events, rolled), (1, 1), "gateway first: {gateway_first}");
    }
}

#[test]
fn an_import_batch_given_twice_is_kept_once() {
    let dir = Scratch::new("import-twice");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let mut events = Vec::new();
    for n in 0..3 {
        events.push(ImportedUsage {
            key: format!("imp:codex:s:{n}"),
            at: NOW - n * 1000,
            harness: "codex".into(),
            model: Some("gpt-6.1-sol".into()),
            tokens: Tokens { input: 10, output: 5, ..Tokens::default() },
            ..ImportedUsage::default()
        });
    }
    let frame = UsageFrame { epoch: String::new(), upto: 7, events, progress: vec![ImportProgress { harness: "codex".into(), done: 1, total: 4 }] };
    assert_eq!(requests.import("nod_a", &frame, NOW).unwrap(), 7);
    assert_eq!(requests.import("nod_a", &frame, NOW).unwrap(), 7);
    assert_eq!(requests.import_held("nod_a").0, 7);
    assert_eq!(requests.import_held("nod_b").0, 0);
    let n: i64 = requests.lock().conn.query_row("SELECT SUM(events) FROM usage_rollup_hour", [], |row| row.get(0)).unwrap();
    assert_eq!(n, 3);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(view["importing"][0]["harness"], "codex");
}

/// What the rollups would hold, worked out from the events kept.
#[allow(clippy::type_complexity)]
fn recompute(conn: &Connection, zone: &Zone) -> [BTreeMap<(i64, u32, u32, u32, u32, u8), [i64; 8]>; 3] {
    let mut out: [BTreeMap<_, [i64; 8]>; 3] = Default::default();
    let mut stmt = conn.prepare("SELECT at_ms, model, harness, role, project, tier, input, output, reasoning, cache_read, cache_write_short, cache_write_long, gen_ms FROM usage_event").unwrap();
    let rows = stmt
        .query_map([], |row| {
            let at: i64 = row.get(0)?;
            let key = |bucket: i64| -> rusqlite::Result<(i64, u32, u32, u32, u32, u8)> { Ok((bucket, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)) };
            let day = zone.day(at) as i64;
            let sums = [1, row.get(6)?, row.get(7)?, row.get(8)?, row.get(9)?, row.get(10)?, row.get(11)?, row.get(12)?];
            Ok([(key(at.div_euclid(HOUR_MS))?, sums), (key(day)?, sums), (key(week_of(day as i32) as i64)?, sums)])
        })
        .unwrap();
    for row in rows {
        for (grain, (key, sums)) in row.unwrap().into_iter().enumerate() {
            let held = out[grain].entry(key).or_insert([0; 8]);
            for (h, s) in held.iter_mut().zip(sums) {
                *h += s;
            }
        }
    }
    out
}

#[allow(clippy::type_complexity)]
fn rollups(conn: &Connection) -> [BTreeMap<(i64, u32, u32, u32, u32, u8), [i64; 8]>; 3] {
    let mut out: [BTreeMap<_, [i64; 8]>; 3] = Default::default();
    for (grain, table) in ["usage_rollup_hour", "usage_rollup_day", "usage_rollup_week"].iter().enumerate() {
        let mut stmt = conn
            .prepare(&format!("SELECT bucket, model, harness, role, project, tier, events, input, output, reasoning, cache_read, cache_write_short, cache_write_long, gen_ms FROM {table}"))
            .unwrap();
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?),
                    [row.get(6)?, row.get(7)?, row.get(8)?, row.get(9)?, row.get(10)?, row.get(11)?, row.get(12)?, row.get(13)?],
                ))
            })
            .unwrap();
        for row in rows {
            let (key, sums) = row.unwrap();
            out[grain].insert(key, sums);
        }
    }
    out
}

#[derive(Clone, Debug)]
struct Gen {
    key: u8,
    at: i64,
    model: u8,
    harness: u8,
    input: u32,
    output: u32,
    read: u32,
    imported: bool,
}

fn gen() -> impl Strategy<Value = Gen> {
    (0u8..40, 0i64..(40 * 24), 0u8..5, 0u8..3, 0u32..400_000, 0u32..5_000, 0u32..200_000, any::<bool>()).prop_map(|(key, hour, model, harness, input, output, read, imported)| Gen {
        key,
        at: NOW - hour * HOUR_MS - (key as i64) * 61_000,
        model,
        harness,
        input,
        output,
        read,
        imported,
    })
}

const MODELS: [&str; 5] = ["claude-opus-5-5", "claude-haiku-5-5", "gpt-6.2-astra", "gemini-4-carbon", "kimi-k3"];
const HARNESSES: [&str; 3] = ["claude-code", "codex", "opencode"];

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Streams with duplicates, arriving out of order, through both paths,
    /// with the hub restarted in the middle: the rollups always equal a
    /// recompute from the events kept, and every event is kept once.
    #[test]
    fn rollups_equal_a_recompute_from_the_events(stream in proptest::collection::vec(gen(), 1..120), cut in 0usize..120, tz in 0usize..3) {
        let dir = Scratch::new(&format!("prop-{}", std::thread::current().name().unwrap_or("t").len()));
        let zone_name = ["UTC", "Asia/Dubai", "Asia/Kolkata"][tz];
        let mut requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        requests.settings(Some(&UsageChange::Tz { tz: zone_name.into() })).unwrap();
        let mut upto = 0;
        for (n, g) in stream.iter().enumerate() {
            if n == cut.min(stream.len() - 1) {
                // A restart: the store is opened again.
                drop(requests);
                requests = Requests::open(&dir.db(), Keep::default()).unwrap();
            }
            let tokens = Tokens { input: g.input as u64, output: g.output as u64, cache_read: g.read as u64, ..Tokens::default() };
            if g.imported {
                upto += 1;
                let event = ImportedUsage {
                    key: dedupe_key(Some("x"), Some(MODELS[g.model as usize]), Some(&g.key.to_string()), None, || unreachable!()),
                    at: g.at,
                    harness: HARNESSES[g.harness as usize].into(),
                    model: Some(MODELS[g.model as usize].into()),
                    tokens,
                    ..ImportedUsage::default()
                };
                requests.import("nod_a", &UsageFrame { epoch: String::new(), upto, events: vec![event], progress: vec![] }, NOW).unwrap();
            } else {
                let mut r = record(g.at, None);
                r.id = format!("req_{}", g.key);
                r.provider_msg_id = Some(g.key.to_string());
                r.provider = Some("x".into());
                r.model = Some(MODELS[g.model as usize].into());
                r.harness = Some(HARNESSES[g.harness as usize].into());
                r.format = Some("messages".into());
                r.sizes = Sizes { input: Some(g.input as u64), output: Some(g.output as u64), cache_read: Some(g.read as u64), ..Sizes::default() };
                r.total_ms = 0;
                r.first_byte_ms = None;
                requests.write(&[r], NOW);
            }
        }
        let store = requests.lock();
        let zone = Zone::parse(zone_name).unwrap();
        let expect = recompute(&store.conn, &zone);
        let got = rollups(&store.conn);
        prop_assert_eq!(&got[0], &expect[0]);
        prop_assert_eq!(&got[1], &expect[1]);
        prop_assert_eq!(&got[2], &expect[2]);
        // Every request is kept once, whichever path saw it, however often.
        let keys: std::collections::BTreeSet<String> = stream
            .iter()
            .filter(|g| g.input as u64 + g.output as u64 + g.read as u64 > 0)
            .map(|g| dedupe_key(Some("x"), Some(MODELS[g.model as usize]), Some(&g.key.to_string()), None, || unreachable!()))
            .collect();
        let events: i64 = store.conn.query_row("SELECT COUNT(*) FROM usage_event", [], |row| row.get(0)).unwrap();
        prop_assert_eq!(events as usize, keys.len());
        let total: i64 = store.conn.query_row("SELECT COALESCE(SUM(events), 0) FROM usage_rollup_model_total", [], |row| row.get(0)).unwrap();
        prop_assert_eq!(total, events);
        let active: i64 = store.conn.query_row("SELECT COALESCE(SUM(events), 0) FROM usage_day_activity", [], |row| row.get(0)).unwrap();
        prop_assert_eq!(active, events);
        drop(store);
        // A change of zone keeps the days again, and they still agree.
        requests.settings(Some(&UsageChange::Tz { tz: "Pacific/Auckland".into() })).unwrap();
        let store = requests.lock();
        let expect = recompute(&store.conn, &Zone::parse("Pacific/Auckland").unwrap());
        let got = rollups(&store.conn);
        prop_assert_eq!(&got[1], &expect[1]);
        prop_assert_eq!(&got[2], &expect[2]);
        drop(store);
        // And a rebuild changes nothing.
        let before = rollups(&requests.lock().conn);
        requests.rebuild().unwrap();
        prop_assert_eq!(rollups(&requests.lock().conn), before);
    }
}

#[test]
fn the_dashboard_adds_up_and_is_honest_about_what_it_cannot_price() {
    let dir = Scratch::new("dashboard");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let mut batch = Vec::new();
    for n in 0..10 {
        batch.push(opus(NOW - n * HOUR_MS * 3, &format!("req_o{n}"), Some(&format!("msg_{n}"))));
    }
    let mut kimi = record(NOW - 2 * HOUR_MS, None);
    kimi.id = "req_k".into();
    kimi.model = Some("kimi-k3".into());
    kimi.harness = Some("opencode".into());
    kimi.sizes = Sizes { input: Some(1_000_000), output: Some(70_000_000), ..Sizes::default() };
    batch.push(kimi);
    requests.write(&batch, NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    let totals = &view["totals"];
    assert_eq!(totals["events"], 11);
    // One Opus 5.5 request: 1000 in at 4, 2000 out at 20, 100k read at 0.2,
    // 2000 short writes at 5 and 1000 long at 8, per million.
    let one = (1_000.0 * 4.0 + 2_000.0 * 20.0 + 100_000.0 * 0.2 + 2_000.0 * 5.0 + 1_000.0 * 8.0) / 1e6;
    assert_eq!(totals["usd"].as_f64().unwrap(), price::cents(one * 10.0));
    // Kimi has no price: its tokens are counted and left out of the value.
    assert_eq!(totals["unpricedTokens"], 71_000_000);
    assert_eq!(view["unpriced"][0]["name"], "kimi-k3");
    // The parts add to the whole: models, series, categories.
    let models: f64 = view["breakdown"]["model"].as_array().unwrap().iter().map(|row| row[6].as_f64().unwrap()).sum();
    assert!((models - totals["usd"].as_f64().unwrap()).abs() < 1e-9);
    let series: f64 = view["series"]["usd"].as_object().unwrap().values().flat_map(|s| s.as_array().unwrap().iter().map(|v| v.as_f64().unwrap())).sum();
    assert!((series - totals["usd"].as_f64().unwrap()).abs() < 0.05);
    let tokens: u64 = view["series"]["tokens"].as_object().unwrap().values().flat_map(|s| s.as_array().unwrap().iter().map(|v| v.as_u64().unwrap())).sum();
    let t = totals;
    assert_eq!(tokens, ["input", "output", "cacheRead", "cacheWriteShort", "cacheWriteLong"].iter().map(|k| t[*k].as_u64().unwrap()).sum::<u64>());
    assert_eq!(view["range"]["buckets"], 7);
    assert_eq!(view["range"]["partialLast"], true);
    assert_eq!(view["rhythm"]["streak"], 2, "today and yesterday");
    assert_eq!(view["rhythm"]["days"].as_array().unwrap().len(), 91);
    assert!(view["prior"]["usd"].as_f64().unwrap() == 0.0);
    // Reads are kept until an event lands.
    let again = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert!(Arc::ptr_eq(&view, &again));
    // Filtered to a harness: only its usage.
    let only = Ask { filter: UsageFilter { include: UsageSets { harnesses: vec!["opencode".into()], ..UsageSets::default() }, ..UsageFilter::default() }, ..ask(UsageRange::D7) };
    let view = requests.dashboard(&only).unwrap();
    assert_eq!(view["totals"]["events"], 1);
    assert_eq!(view["totals"]["usd"], 0.0);
    // A price of the member's own prices Kimi, and the book's version moves.
    let before = requests.book().version.clone();
    requests
        .settings(Some(&UsageChange::Price { model: "kimi-k3".into(), tier: 0, from: "2026-01-01".into(), usd_in: 1.0, usd_out: 2.0, usd_cache_read: None, usd_write_short: None, usd_write_long: None, tier_over: None, context_tiers: Vec::new(), peak_windows: Vec::new() }))
        .unwrap();
    assert_ne!(requests.book().version, before);
    let view = requests.dashboard(&only).unwrap();
    assert_eq!(view["totals"]["usd"], 141.0);
    assert_eq!(view["totals"]["unpricedTokens"], 0);
}

/// A custom API provider's model has no list price: in the value series it
/// has nothing to draw, and in the tokens series it is drawn by its tokens,
/// never folded into "other" behind the priced models.
#[test]
fn an_unpriced_models_tokens_are_drawn_whatever_the_priced_ones_are_worth() {
    let dir = Scratch::new("unpriced-series");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let priced = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-fable-5-1", "claude-opus-4-8", "claude-sonnet-4-6", "claude-haiku-4-5"];
    let mut batch = Vec::new();
    for (n, model) in priced.iter().enumerate() {
        let mut one = opus(NOW - HOUR_MS - n as i64 * 1000, &format!("req_p{n}"), None);
        one.model = Some((*model).into());
        batch.push(one);
    }
    let mut custom = record(NOW - 2 * HOUR_MS, None);
    custom.id = "req_custom".into();
    custom.model = Some("acme-mystery-1".into());
    custom.provider = Some("my-gateway".into());
    custom.sizes = Sizes { input: Some(5_000_000), output: Some(1_000_000), ..Sizes::default() };
    batch.push(custom);
    requests.write(&batch, NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    let id = view["unpriced"][0]["model"].as_u64().unwrap().to_string();
    let tokens = view["series"]["tokens"].as_object().unwrap();
    let usd = view["series"]["usd"].as_object().unwrap();
    assert!(tokens.contains_key(&id), "drawn by its tokens: {tokens:?}");
    assert!(!usd.contains_key(&id), "nothing to draw by value");
    assert!(usd.contains_key("other") && tokens.contains_key("other"));
    // Its row is in the breakdowns, its tokens there and said unpriced.
    let row = view["breakdown"]["model"].as_array().unwrap().iter().find(|row| row[0].as_u64().unwrap().to_string() == id).unwrap().clone();
    assert_eq!((row[6].as_f64().unwrap(), row[7].as_u64().unwrap()), (0.0, 6_000_000));
}

/// The read says which models it used have no price, so a client asks for
/// a price only for those, and carries the built-in plans of every
/// supported harness.
#[test]
fn the_read_names_only_the_used_models_it_cannot_price_and_carries_the_built_in_plans() {
    let dir = Scratch::new("unpriced-models");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let used = |n: i64, model: &str, harness: &str| RequestRecord {
        id: format!("req_u{n}"),
        model: Some(model.into()),
        harness: Some(harness.into()),
        sizes: Sizes { input: Some(10_000), output: Some(1_000), ..Sizes::default() },
        ..record(NOW - (n + 1) * HOUR_MS, None)
    };
    // Every major family, as harnesses and routers spell them: all priced.
    let known = [
        ("openrouter/anthropic/claude-sonnet-4.5", "opencode"),
        ("us.anthropic.claude-opus-4-1-20250805-v1:0", "claude-code"),
        ("claude-haiku-5-5", "claude-code"),
        ("opencode/gpt-5-codex", "opencode"),
        ("gpt-6-sol-xhigh", "codex"),
        ("o4-mini", "codex"),
        ("google/gemini-2.5-pro", "opencode"),
        ("ag/gemini-4-neon-high", "antigravity"),
    ];
    let batch: Vec<RequestRecord> = known.iter().enumerate().map(|(n, (model, harness))| used(n as i64, model, harness)).collect();
    requests.write(&batch, NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(view["unpricedModels"], serde_json::json!([]), "{}", view["modelPricing"]);
    assert_eq!(view["totals"]["unpricedTokens"], 0);
    let pricing = view["modelPricing"].as_array().unwrap();
    assert_eq!(pricing.len(), known.len(), "{pricing:?}");
    assert!(pricing.iter().all(|m| m["priceDetected"] == true && m["priceSource"] == "bundled"), "{pricing:?}");
    let names: Vec<&str> = pricing.iter().map(|m| m["name"].as_str().unwrap()).collect();
    for name in ["claude-sonnet-4-5", "claude-opus-4-1", "gpt-5-codex", "gpt-6-sol", "gemini-2.5-pro", "gemini-4-neon"] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    // The built-in plans, in the read and the settings alike.
    let catalog = view["planCatalog"].as_array().unwrap();
    let plan = |id: &str| catalog.iter().find(|p| p["id"] == id).cloned().unwrap_or_else(|| panic!("{id}"));
    assert_eq!(plan("claude-max-20x")["usdMonth"], 200.0);
    assert_eq!(plan("chatgpt-pro")["harness"], "codex");
    assert_eq!(plan("google-ai-pro")["provider"], "google");
    assert_eq!(plan("opencode-zen")["kind"], "payg");
    assert_eq!(requests.settings(None).unwrap()["planCatalog"], view["planCatalog"]);
    // The member's own plans are as they were: none.
    assert_eq!(view["plans"], serde_json::json!([]));

    // Two models nothing prices, one through a router: only they are named.
    requests.write(&[used(20, "acme-mystery-1", "opencode"), used(21, "openrouter/acme/zeta-9:free", "opencode"), used(22, "claude-opus-5-5", "claude-code")], NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(view["unpricedModels"], serde_json::json!(["acme-mystery-1", "zeta-9"]));
    let row = |name: &str| view["modelPricing"].as_array().unwrap().iter().find(|m| m["name"] == name).cloned().unwrap_or_else(|| panic!("{name}"));
    assert_eq!((row("acme-mystery-1")["priceDetected"].clone(), row("acme-mystery-1")["priceSource"].clone()), (serde_json::json!(false), Value::Null));
    assert_eq!(row("claude-opus-5-5")["priceDetected"], true);
    assert_eq!(view["totals"]["unpricedTokens"], 22_000);
    // Filtered to a harness, only what it used.
    let only = Ask { filter: UsageFilter { include: UsageSets { harnesses: vec!["claude-code".into()], ..UsageSets::default() }, ..UsageFilter::default() }, ..ask(UsageRange::D7) };
    assert_eq!(requests.dashboard(&only).unwrap()["unpricedModels"], serde_json::json!([]));

    // A price of the member's own makes it priced; the other stays asked for.
    requests
        .settings(Some(&UsageChange::Price { model: "acme-mystery-1".into(), tier: 0, from: "2026-01-01".into(), usd_in: 1.0, usd_out: 2.0, usd_cache_read: None, usd_write_short: None, usd_write_long: None, tier_over: None, context_tiers: Vec::new(), peak_windows: Vec::new() }))
        .unwrap();
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(view["unpricedModels"], serde_json::json!(["zeta-9"]));
    let acme = view["modelPricing"].as_array().unwrap().iter().find(|m| m["name"] == "acme-mystery-1").cloned().unwrap();
    assert_eq!((acme["priceDetected"].clone(), acme["priceSource"].clone()), (serde_json::json!(true), serde_json::json!("own")));
    assert_eq!(view["totals"]["unpricedTokens"], 11_000);
    assert_eq!(requests.settings(None).unwrap()["unpriced"], serde_json::json!(["zeta-9"]));
}

#[test]
fn a_dated_price_change_values_each_day_at_its_own_rate_in_every_grain() {
    let dir = Scratch::new("dated");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    // 30 Nov and 1 Dec 2026, a million in and a million out each.
    let nov30 = NOW - 10 * HOUR_MS + 3 * DAY_MS + 12 * HOUR_MS;
    let dec1 = nov30 + DAY_MS;
    let mut batch = Vec::new();
    for (n, at) in [nov30, dec1].into_iter().enumerate() {
        let mut r = record(at, None);
        r.id = format!("req_g{n}");
        r.model = Some("gemini-4-carbon".into());
        r.format = Some("gemini".into());
        r.sizes = Sizes { input: Some(1_000_000), output: Some(1_000_000), ..Sizes::default() };
        batch.push(r);
    }
    requests.write(&batch, NOW);
    let now = dec1 + HOUR_MS;
    for range in [UsageRange::D7, UsageRange::All] {
        let view = requests.dashboard(&Ask { now, ..ask(range) }).unwrap();
        // 2 + 10 on the 30th, 4 + 20 from the 1st.
        assert_eq!(view["totals"]["usd"], 36.0, "{range:?}");
    }
}

#[test]
fn the_window_before_read_by_weeks_is_what_reading_it_by_days_says() {
    let dir = Scratch::new("before");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    // A turn a day, around gemini-4-carbon's change of rate on 1 Dec 2026,
    // a Tuesday, so one week of the window before is read by its days.
    let dec1 = NOW - 10 * HOUR_MS + 4 * DAY_MS + 12 * HOUR_MS;
    assert_eq!((dec1 / DAY_MS) as i32, week_start(week_of((dec1 / DAY_MS) as i32)) + 1, "1 Dec is a Tuesday");
    let now = dec1 + 120 * DAY_MS;
    let batch: Vec<RequestRecord> = (-200..=120)
        .map(|n: i64| {
            let mut r = record(dec1 + n * DAY_MS, None);
            r.id = format!("req_b{n}");
            r.model = Some("gemini-4-carbon".into());
            r.format = Some("gemini".into());
            r.sizes = Sizes { input: Some(1_000_000 + n.unsigned_abs() * 1_000), output: Some(1_000_000), ..Sizes::default() };
            r
        })
        .collect();
    requests.write(&batch, now);
    for (range, days) in [(UsageRange::D7, 7), (UsageRange::D30, 30), (UsageRange::D90, 90)] {
        for shift in 0..7 {
            let at = now + shift * DAY_MS;
            let view = requests.dashboard(&Ask { now: at, ..ask(range) }).unwrap();
            let days_before = requests.dashboard(&Ask { now: at - days * DAY_MS, ..ask(range) }).unwrap();
            let (prior, then) = (&view["prior"], &days_before["totals"]);
            assert_eq!(prior["events"], then["events"], "{range:?} {shift}");
            assert_eq!(prior["tokens"].as_u64().unwrap(), then["input"].as_u64().unwrap() + then["output"].as_u64().unwrap(), "{range:?} {shift}");
            assert!((prior["usd"].as_f64().unwrap() - then["usd"].as_f64().unwrap()).abs() < 0.011, "{range:?} {shift}: {prior} {then}");
            assert!(prior["usd"].as_f64().unwrap() > 0.0, "{range:?} {shift}");
        }
    }
}

#[test]
fn ticks_bring_a_view_to_what_a_fresh_read_says() {
    let dir = Scratch::new("ticks");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.write(&[opus(NOW - HOUR_MS, "req_a", Some("msg_a"))], NOW);
    let first = requests.dashboard(&ask(UsageRange::D30)).unwrap();
    let _ = requests.take_tick(NOW);
    let watermark = first["watermark"].as_u64().unwrap();
    requests.write(&[opus(NOW - 60_000, "req_b", Some("msg_b")), opus(NOW - 30_000, "req_c", Some("msg_c"))], NOW);
    requests.write(&[opus(NOW - 30_000, "req_c", Some("msg_c"))], NOW);
    let tick = requests.take_tick(NOW).pop().unwrap();
    assert_eq!(tick.from, watermark, "the tick goes on from the view");
    assert!(requests.take_tick(NOW).is_empty());
    // Merged by key: one delta for the two.
    assert_eq!(tick.deltas.len(), 1);
    let fresh = requests.dashboard(&ask(UsageRange::D30)).unwrap();
    assert_eq!(fresh["watermark"].as_u64().unwrap(), tick.watermark);
    // Applied the way a client does: events, tokens and value add up.
    let rate = requests.book().rate("claude-opus-5-5", 0, (NOW / DAY_MS) as i32).unwrap();
    let mut events = first["totals"]["events"].as_u64().unwrap();
    let mut usd = first["totals"]["usd"].as_f64().unwrap();
    for delta in &tick.deltas {
        events += delta.events as u64;
        let t = Tokens { input: delta.input, output: delta.output, reasoning: delta.reasoning, cache_read: delta.cache_read, cache_write_short: delta.cache_write_short, cache_write_long: delta.cache_write_long };
        usd += price::value(&t, &rate).total();
    }
    assert_eq!(events, fresh["totals"]["events"].as_u64().unwrap());
    assert!((price::cents(usd) - fresh["totals"]["usd"].as_f64().unwrap()).abs() < 0.011);
}

/// Whether the CPU budgets of the two tests below, and the times of the
/// 250,000-piece Find test (`transcripts.rs`), are held to: in a build
/// without debug assertions, or when `PILL_PERF_TESTS` asks for them
/// (`1`, `true` or `yes`; `0`, `false` or `no` turns them off in any build).
/// Elsewhere, in a debug or unoptimised test build or on a box a whole test
/// run shares, the times measure the build and the box: they are printed,
/// and what each read and write returns is still checked.
///
/// The lane that holds them is a release run on an idle box, before a
/// change to `usage/`, or to Find or Memory's search in `transcripts.rs`,
/// merges, one test at a time so that none is timed beside another:
///
/// ```text
/// cd pill && cargo test --release -p pill-hub --lib -- usage::tests:: transcripts::tests::find::a_page_of --test-threads=1
/// ```
///
/// `PILL_PERF_TESTS=1` holds them in a test build too, where `pill-hub` is
/// not optimised: Find's times, most of them SQLite's (optimised there too),
/// pass on an idle box; the usage budgets are for optimised code, and may
/// not.
///
/// The budgets of the usage reads are written for the reference box and
/// scaled on a slower one by a calibration timed in the same run
/// ([`Calibration`]); the others are held to as written.
///
/// Any other value of `PILL_PERF_TESTS`, one that isn't UTF-8 too, fails
/// the run: a typo must not quietly hold, or quietly drop, the budgets.
pub(crate) fn budgets_held() -> bool {
    let var = std::env::var("PILL_PERF_TESTS");
    let asked = var.as_deref().unwrap_or_default().trim().to_ascii_lowercase();
    let held = parse_perf_env_var(var, cfg!(debug_assertions)).unwrap_or_else(|err| panic!("{err}"));
    eprintln!(
        "time budgets: {} (PILL_PERF_TESTS={asked:?}, debug assertions {})",
        if held { "held" } else { "not held, times printed only" },
        if cfg!(debug_assertions) { "on" } else { "off" }
    );
    held
}

/// What `std::env::var("PILL_PERF_TESTS")` says of the budgets: unset is
/// empty, a value that isn't UTF-8 an error, any other read by
/// [`parse_perf_env`].
fn parse_perf_env_var(var: Result<String, std::env::VarError>, debug_assertions: bool) -> Result<bool, String> {
    match var {
        Ok(raw) => parse_perf_env(&raw, debug_assertions),
        Err(std::env::VarError::NotPresent) => parse_perf_env("", debug_assertions),
        Err(std::env::VarError::NotUnicode(raw)) => Err(format!(
            "PILL_PERF_TESTS={raw:?} is not understood: it isn't UTF-8; use 1, true or yes to hold the time budgets, 0, false or no not to, or leave it unset"
        )),
    }
}

/// What `PILL_PERF_TESTS` (`raw`) says of the budgets in a build with or
/// without `debug_assertions`: empty leaves it to the build, `1`/`true`/`yes`
/// holds them, `0`/`false`/`no` doesn't, and anything else is an error.
fn parse_perf_env(raw: &str, debug_assertions: bool) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" => Ok(!debug_assertions),
        "1" | "true" | "yes" => Ok(true),
        "0" | "false" | "no" => Ok(false),
        _ => Err(format!(
            "PILL_PERF_TESTS={raw:?} is not understood: use 1, true or yes to hold the time budgets, 0, false or no not to, or leave it unset"
        )),
    }
}

#[test]
fn perf_env_values_are_read_or_refused() {
    for debug in [false, true] {
        assert_eq!(parse_perf_env("", debug), Ok(!debug));
        assert_eq!(parse_perf_env("  ", debug), Ok(!debug));
        for on in ["1", "true", "yes", "TRUE", "Yes", " 1 "] {
            assert_eq!(parse_perf_env(on, debug), Ok(true), "{on:?}");
        }
        for off in ["0", "false", "no", "FALSE", "No", " 0\n"] {
            assert_eq!(parse_perf_env(off, debug), Ok(false), "{off:?}");
        }
        for bad in ["2", "on", "off", "y", "n", "ture", "1 1", "-1"] {
            let err = parse_perf_env(bad, debug).unwrap_err();
            assert!(err.contains("PILL_PERF_TESTS") && err.contains(&format!("{bad:?}")), "{bad:?}: {err}");
            assert_eq!(parse_perf_env_var(Ok(bad.to_owned()), debug), Err(err));
        }
        assert_eq!(parse_perf_env_var(Err(std::env::VarError::NotPresent), debug), Ok(!debug));
        assert_eq!(parse_perf_env_var(Ok("yes".to_owned()), debug), Ok(true));
        assert_eq!(parse_perf_env_var(Ok(String::new()), debug), Ok(!debug));
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let raw = std::ffi::OsString::from_vec(vec![b'1', 0xff]);
            let err = parse_perf_env_var(Err(std::env::VarError::NotUnicode(raw)), debug).unwrap_err();
            assert!(err.contains("PILL_PERF_TESTS") && err.contains("UTF-8"), "{err}");
        }
    }
}

/// A fixed piece of work timed beside the reads below, so that their budgets
/// follow the box and not only the code: rows of a rollup's shape, scanned
/// by SQLite out of the test's own database and folded in Rust on one
/// thread, as a read is. Nothing here is the hub's: its table, its
/// connection and its fold are the test's own, so a slower read does not
/// slow what it is measured against.
#[cfg(unix)]
struct Calibration {
    conn: Connection,
    passes: Vec<f64>,
}

#[cfg(unix)]
impl Calibration {
    /// The days and the rows in each, as many as 90 days of the test's.
    const DAYS: i64 = 90;
    const IN_A_DAY: i64 = 120;
    /// A pass's CPU time on the box the budgets are written for. Worked out,
    /// not timed on such a box: on the three cloud boxes measured, all slower
    /// (a pass took 5.9 to 8.5 ms), anything from 3.6 to 4.3 passed each of
    /// 38 runs of the reads and failed each of 26 with the reads' work
    /// doubled. Lower lets a slower read through; higher fails a slow box.
    const REF_CAL_MS: f64 = 3.9;
    /// A box is never held to less than the budgets as written, and one
    /// this much slower than the reference is too slow to say anything.
    const MOST: f64 = 2.5;

    fn new(db: &Path) -> Calibration {
        let mut conn = Connection::open(db).unwrap();
        conn.execute_batch(
            "PRAGMA mmap_size = 268435456;
             CREATE TABLE calibration (
                 day INTEGER NOT NULL, a INTEGER NOT NULL, b INTEGER NOT NULL, c INTEGER NOT NULL, d INTEGER NOT NULL, e INTEGER NOT NULL,
                 f INTEGER NOT NULL, g INTEGER NOT NULL, h INTEGER NOT NULL, i INTEGER NOT NULL, j INTEGER NOT NULL,
                 k INTEGER NOT NULL, l INTEGER NOT NULL, m INTEGER NOT NULL, n INTEGER NOT NULL,
                 PRIMARY KEY (day, a, b, c, d, e)) WITHOUT ROWID;",
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx.prepare("INSERT INTO calibration VALUES (?1, ?2, ?3, ?4, ?5, 0, 1, 3, 1800, 1400, 100, 70000, 4500, 1200, 9000)").unwrap();
            for day in 0..Self::DAYS {
                for n in 0..Self::IN_A_DAY {
                    stmt.execute(params![day, n % 12, n / 12 % 4, n / 48, (n * 7 + day) % 8]).unwrap();
                }
            }
        }
        tx.commit().unwrap();
        Calibration { conn, passes: Vec::new() }
    }

    /// One scan and fold of every row, timed.
    fn pass(&mut self) {
        let on_cpu = thread_cpu_ms();
        let mut stmt = self.conn.prepare_cached("SELECT * FROM calibration WHERE day BETWEEN ?1 AND ?2").unwrap();
        let mut rows = stmt.query(params![0, Self::DAYS]).unwrap();
        let mut by: HashMap<(i64, i64), [f64; 8]> = HashMap::new();
        let (mut read, mut total) = (0, 0.0);
        while let Some(row) = rows.next().unwrap() {
            let mut cells = [0i64; 15];
            for (at, cell) in cells.iter_mut().enumerate() {
                *cell = row.get_ref(at).unwrap().as_i64().unwrap();
            }
            // By model and day, and by project and day, as a read's groups.
            for key in [(cells[1], cells[0]), (100 + cells[4], cells[0])] {
                let sums = by.entry(key).or_default();
                for (sum, cell) in sums.iter_mut().zip(&cells[7..]) {
                    *sum += *cell as f64;
                }
            }
            total += cells[8] as f64;
            read += 1;
        }
        assert_eq!((read, by.len() as i64), (Self::DAYS * Self::IN_A_DAY, Self::DAYS * 20));
        assert_eq!(std::hint::black_box(total), read as f64 * 1_800.0);
        drop(by);
        self.passes.push(thread_cpu_ms() - on_cpu);
    }

    /// The lower quartile of the passes so far, in milliseconds of CPU: what
    /// the box takes, less swayed than the median by a neighbour's bursts.
    fn cpu_ms(&self) -> f64 {
        let mut passes = self.passes.clone();
        passes.sort_by(f64::total_cmp);
        passes[passes.len() / 4]
    }

    /// What the budgets are multiplied by on a box where a pass takes
    /// `cal_cpu_ms`.
    fn scale(cal_cpu_ms: f64) -> f64 {
        (cal_cpu_ms / Self::REF_CAL_MS).clamp(1.0, Self::MOST)
    }
}

#[cfg(unix)]
#[test]
fn budgets_are_scaled_up_to_a_limit_and_never_down() {
    let on = |times: f64| Calibration::scale(Calibration::REF_CAL_MS * times);
    for (times, scale) in [(0.0, 1.0), (0.5, 1.0), (1.0, 1.0), (1.5, 1.5), (2.0, 2.0), (2.5, 2.5), (4.0, 2.5)] {
        assert!((on(times) - scale).abs() < 1e-9, "{times} times the reference: {}", on(times));
    }
    // The passes' lower quartile, whatever order they came in.
    let dir = Scratch::new("calibration");
    let mut calibration = Calibration::new(&dir.db());
    calibration.pass();
    assert!(calibration.cpu_ms() > 0.0);
    calibration.passes = vec![9.0, 3.0, 50.0, 1.0, 4.0, 2.0, 8.0, 7.0];
    assert_eq!(calibration.cpu_ms(), 3.0);
}

#[cfg(unix)]
/// Three years of a heavy swarm's rollups, written straight into the tables:
/// every range and grouping is read cold under 15 ms at the 99th percentile
/// on the reference box, and under as much more on a slower one as the
/// [`Calibration`] beside it took there (held to in an optimised run,
/// [`budgets_held`]), and every read of an ask says what its first did.
#[test]
fn every_range_reads_under_fifteen_milliseconds_over_three_years() {
    let held = budgets_held();
    // Each ask is read 100 times for its 99th percentile when that is held
    // to; a few reads check what it says otherwise.
    let reads = if held { 100 } else { 3 };
    let dir = Scratch::new("bench");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    {
        let mut store = requests.lock();
        let Store { conn, .. } = &mut *store;
        let tx = conn.transaction().unwrap();
        // Dims: 12 models, 4 harnesses, 5 roles, 8 projects.
        let models = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-fable-5-2", "gpt-6.2-astra", "gpt-6.1-sol", "gpt-6.1-terra", "gemini-4-neon", "gemini-4-carbon", "gemini-3.8-flash", "kimi-k3", "claude-opus-4-6"];
        let mut ids = Vec::new();
        for (kind, names) in [(pill_proto::usage::dim::MODEL, models.to_vec()), (3, vec!["claude-code", "codex", "opencode", "antigravity"]), (4, vec!["Implement", "Review", "Explore", "Watcher", "Plan"]), (5, vec!["p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"])] {
            let mut of_kind = Vec::new();
            for name in names {
                tx.execute("INSERT INTO usage_dim (kind, name) VALUES (?1, ?2)", params![kind, name]).unwrap();
                of_kind.push(tx.last_insert_rowid() as u32);
            }
            ids.push(of_kind);
        }
        let today = (NOW / DAY_MS) as i32;
        let t = Tokens { input: 1_800, output: 1_400, reasoning: 100, cache_read: 70_000, cache_write_short: 4_500, cache_write_long: 1_200 };
        // 120 combinations a day for 3 years; 40 of them in 6 hours of each
        // day for 400 days, so a day read in another zone than the hub's,
        // which reads the hours, has real hours to read.
        for day in (today - 3 * 365)..=today {
            for c in 0..120u32 {
                let k = ingest::Keyed { hour: 0, day, model: ids[0][(c % 12) as usize], harness: ids[1][(c / 12 % 4) as usize], role: ids[2][(c / 48 % 5) as usize], project: ids[3][((c * 7 + day as u32) % 8) as usize], provider: 1, tier: 0 };
                ingest::add_to(&tx, ingest::DAY, day as i64, &k, 3, &t, 9_000).unwrap();
                ingest::add_to(&tx, ingest::WEEK, week_of(day) as i64, &k, 3, &t, 9_000).unwrap();
                if day > today - 400 && c < 40 {
                    for h in [0i64, 4, 8, 12, 16, 20] {
                        ingest::add_to(&tx, ingest::HOUR, day as i64 * 24 + h + c as i64 % 4, &k, 1, &t, 3_000).unwrap();
                    }
                }
            }
            ingest::add_activity(&tx, day, 360).unwrap();
        }
        tx.commit().unwrap();
    }
    // Written past the write path: the newest week as a put would have said it.
    requests.history.newest_week.store(week_of((NOW / DAY_MS) as i32) as i64, std::sync::atomic::Ordering::Release);
    // Timed before the first read, and again before each ask, so that it sees
    // the box as the reads do. Not in a run that holds no budget.
    let mut calibration = held.then(|| Calibration::new(&dir.db()));
    let mut calibrate = |passes: usize| {
        if let Some(calibration) = &mut calibration {
            (0..passes).for_each(|_| calibration.pass());
        }
    };
    calibrate(20);
    // The first "All" folds every past week and keeps the fold; asks after
    // it read the weeks since. Told apart, not hidden in the percentile.
    // The first is bound too: 157 weeks of 840 rows each, folded once.
    let (first, on_cpu) = (Instant::now(), thread_cpu_ms());
    requests.dashboard_cold(&Ask { range: UsageRange::All, tz: Some("UTC".into()), group_by: UsageGroup::Model, filter: UsageFilter::default(), now: NOW, scope: None }).unwrap();
    let (first_cpu, first_wall) = (thread_cpu_ms() - on_cpu, first.elapsed().as_secs_f64() * 1000.0);
    eprintln!("usage dashboard: the first All, folding every past week: {first_cpu:.1} ms of CPU, {first_wall:.1} ms wall-clock");
    let mut worst = Vec::new();
    let mut walls = Vec::new();
    let mut asks: Vec<(f64, f64, String)> = Vec::new();
    let mut firsts: Vec<(f64, f64, f64, String)> = Vec::new();
    for range in [UsageRange::H24, UsageRange::D7, UsageRange::D30, UsageRange::D90, UsageRange::All] {
        for group_by in [UsageGroup::Model, UsageGroup::Project] {
            for tz in ["UTC", "Asia/Dubai"] {
                let ask = Ask { range, tz: Some(tz.into()), group_by, filter: UsageFilter::default(), now: NOW, scope: None };
                calibrate(5);
                // The read's own CPU time: on a shared box, wall-clock also counts
                // the run queue behind its neighbours. Wall-clock is reported too.
                let mut cpu: Vec<f64> = Vec::new();
                let mut wall: Vec<f64> = Vec::new();
                // The first ask of each folds the window before (or, for
                // "All", every past week), kept for the asks after it: told
                // apart and bound too.
                let (started, on_cpu) = (Instant::now(), thread_cpu_ms());
                let first = requests.dashboard_cold(&ask).unwrap();
                let bound = if range == UsageRange::All { 120.0 } else { 40.0 };
                firsts.push((thread_cpu_ms() - on_cpu, started.elapsed().as_secs_f64() * 1000.0, bound, format!("{range:?} {group_by:?} {tz}")));
                assert!(first["totals"]["events"].as_u64().unwrap() > 0, "{range:?}");
                for _ in 0..reads {
                    let (started, on_cpu) = (Instant::now(), thread_cpu_ms());
                    let view = requests.dashboard_cold(&ask).unwrap();
                    cpu.push(thread_cpu_ms() - on_cpu);
                    wall.push(started.elapsed().as_secs_f64() * 1000.0);
                    // Read from the fold the first one kept: the same answer.
                    assert_eq!(view, first, "{range:?} by {group_by:?} in {tz}: a read after the first");
                }
                // The 99th percentile of 100 reads; of the few reads a run
                // that does not hold the budgets makes, it is their median.
                let pct99 = |times: &mut Vec<f64>| {
                    times.sort_by(f64::total_cmp);
                    times[times.len() * 99 / 100 - 1]
                };
                let (p99, wall99) = (pct99(&mut cpu), pct99(&mut wall));
                walls.push((wall99, format!("{range:?} {group_by:?} {tz}")));
                worst.push((p99, format!("{range:?} {group_by:?} {tz}")));
                asks.push((p99, wall99, format!("{range:?} by {group_by:?} in {tz}")));
            }
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mark = if held { "p99" } else { "median of 3" };
    eprintln!("usage dashboard {mark}, slowest first: {worst:?}");
    walls.sort_by(|a, b| b.0.total_cmp(&a.0));
    eprintln!("usage dashboard {mark} wall-clock, slowest first: {walls:?}");
    firsts.sort_by(|a, b| b.0.total_cmp(&a.0));
    eprintln!("usage dashboard, the first ask of each, slowest first: {firsts:?}");
    // The budgets are the spec's, written for the reference box; a slower
    // one has them scaled by how much slower the calibration ran on it.
    let cal_cpu_ms = calibration.as_ref().map(Calibration::cpu_ms);
    let scale = cal_cpu_ms.map_or(1.0, Calibration::scale);
    if let Some(cal_cpu_ms) = cal_cpu_ms {
        eprintln!(
            "usage dashboard calibration: cal_cpu_ms {cal_cpu_ms:.2}, REF_CAL_MS {:.2}, scale {scale:.2}: held to {:.1} ms of CPU and {:.1} ms wall-clock at p99, {:.1} ms of CPU for a first ask, {:.1} ms for a first All",
            Calibration::REF_CAL_MS,
            15.0 * scale,
            60.0 * scale,
            40.0 * scale,
            120.0 * scale
        );
    }
    let mut over: Vec<String> = Vec::new();
    let mut hold = |what: &str, (cpu, cpu_most): (f64, f64), (wall, wall_most): (f64, f64)| {
        let (cpu_most, wall_most) = (cpu_most * scale, wall_most * scale);
        if !(cpu < cpu_most && wall < wall_most) {
            over.push(format!("{what}: {cpu:.2} ms of CPU (under {cpu_most:.1}), {wall:.2} ms wall-clock (under {wall_most:.1})"));
        }
    };
    hold("the first All", (first_cpu, 120.0), (first_wall, 400.0));
    for (cpu, wall, what) in &asks {
        // 15 ms of the read's own CPU, the spec's gate; and a loose bound on
        // the wall-clock, which a loaded shared box stretches.
        hold(what, (*cpu, 15.0), (*wall, 60.0));
    }
    for (cpu, wall, bound, what) in &firsts {
        hold(&format!("the first {what}"), (*cpu, *bound), (*wall, 3.0 * bound));
    }
    if held {
        assert!(over.is_empty(), "over the bounds at scale {scale:.2}: {over:?}");
    } else if !over.is_empty() {
        eprintln!("usage dashboard: not held to its budgets in this run; over them: {over:?}");
    }
}

#[cfg(unix)]
/// This thread's CPU time so far, in milliseconds.
fn thread_cpu_ms() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a valid timespec for the call to fill.
    let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    assert_eq!(ok, 0, "the thread's CPU clock");
    t.tv_sec as f64 * 1000.0 + t.tv_nsec as f64 / 1e6
}

/// Every request with tokens written is one usage event, and the write
/// costs tens of microseconds a request (held to in an optimised run,
/// [`budgets_held`]).
#[test]
fn the_write_path_is_tens_of_microseconds_a_request() {
    let dir = Scratch::new("write-bench");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    // The same requests with no tokens make no usage event: the record's
    // own cost, which the rollups' is measured against.
    let bare: Vec<RequestRecord> = (0..2_000).map(|n| RequestRecord { sizes: Sizes::default(), ..opus(NOW - n * 7_000, &format!("bare_{n}"), None) }).collect();
    let batch: Vec<RequestRecord> = (0..2_000).map(|n| opus(NOW - n * 7_000, &format!("req_{n}"), Some(&format!("msg_{n}")))).collect();
    let time = |records: &[RequestRecord]| {
        let started = Instant::now();
        for chunk in records.chunks(100) {
            requests.write(chunk, NOW);
        }
        started.elapsed().as_secs_f64() * 1e6 / records.len() as f64
    };
    let record_only = time(&bare);
    let per = time(&batch);
    let rollups = per - record_only;
    eprintln!("usage write path: {per:.1} µs a request, {record_only:.1} µs of it the request record, {rollups:.1} µs the event and its rollups");
    // The requests with no tokens made no event; each of the others, one.
    assert_eq!(requests.dashboard(&ask(UsageRange::D7)).unwrap()["totals"]["events"], 2_000);
    if budgets_held() {
        assert!(per < 100.0 && rollups < 60.0, "{per:.1} µs a request, {rollups:.1} µs of it the usage");
    }
}

fn gpt(at: Millis, id: &str) -> RequestRecord {
    RequestRecord {
        id: id.into(),
        model: Some("gpt-6.1-sol".into()),
        format: Some("responses".into()),
        harness: Some("codex".into()),
        provider: Some("openai".into()),
        provider_msg_id: Some(format!("resp_{id}")),
        sizes: Sizes { input: Some(50_000), output: Some(4_000), cache_read: Some(30_000), ..Sizes::default() },
        ..record(at, None)
    }
}

fn mystery(at: Millis, id: &str) -> RequestRecord {
    RequestRecord {
        id: id.into(),
        model: Some("mystery-model-9".into()),
        format: Some("chat".into()),
        harness: Some("opencode".into()),
        provider: Some("mystery".into()),
        sizes: Sizes { input: Some(7_000), output: Some(700), ..Sizes::default() },
        ..record(at, None)
    }
}

/// A view, a tick and the fresh read after it, for the client's own
/// application of ticks (`client/sync/test/usage.test.ts`): the client
/// applies the tick to the view and must come to the fresh read.
#[test]
fn the_client_tick_fixture_is_what_this_side_writes() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/sync/test/usage-ticks.json");
    let cases: [(&str, UsageRange, Option<&str>, UsageGroup, UsageFilter); 3] = [
        ("30d by model", UsageRange::D30, None, UsageGroup::Model, UsageFilter::default()),
        ("24h by harness without codex", UsageRange::H24, None, UsageGroup::Harness, UsageFilter { exclude: UsageSets { harnesses: vec!["codex".into()], ..UsageSets::default() }, ..UsageFilter::default() }),
        ("7d by provider in Dubai", UsageRange::D7, Some("Asia/Dubai"), UsageGroup::Provider, UsageFilter::default()),
    ];
    let mut out = Vec::new();
    for (n, (name, range, tz, group_by, filter)) in cases.into_iter().enumerate() {
        let dir = Scratch::new(&format!("fixture-{n}"));
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        requests.write(&[opus(NOW - 3 * DAY_MS, "a1", Some("m1")), gpt(NOW - 2 * HOUR_MS, "a2"), mystery(NOW - 5 * HOUR_MS, "a3"), opus(NOW - 3 * HOUR_MS, "a4", Some("m4"))], NOW);
        let ask = Ask { range, tz: Some(tz.unwrap_or("UTC").into()), group_by, filter: filter.clone(), now: NOW, scope: None };
        let before = requests.dashboard(&ask).unwrap();
        let _ = requests.take_tick(NOW);
        requests.write(&[opus(NOW - 50 * 60_000, "b1", Some("m5")), gpt(NOW - 40 * 60_000, "b2"), mystery(NOW - 30 * 60_000, "b3"), gpt(NOW - 20 * 60_000, "b4")], NOW);
        let ticks = requests.take_tick(NOW);
        assert_eq!(ticks.len(), 1, "one tick after the view");
        let tick = ticks.into_iter().next().unwrap();
        assert_eq!(tick.from, before["watermark"].as_u64().unwrap());
        let after = requests.dashboard(&ask).unwrap();
        assert_eq!(after["watermark"].as_u64(), Some(tick.watermark));
        out.push(serde_json::json!({ "name": name, "filter": filter, "before": *before, "tick": tick, "after": *after }));
    }
    let text = format!("{}\n", serde_json::to_string(&out).unwrap());
    if std::env::var("PILL_WRITE_FRAMES").is_ok_and(|v| v == "1") {
        std::fs::write(&path, &text).unwrap();
    } else {
        let on_disk = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}; write it with PILL_WRITE_FRAMES=1", path.display()));
        assert_eq!(on_disk, text, "{} is not what this side writes", path.display());
    }
}

/// "All" keeps a fold of the past weeks between asks: a turn that lands in
/// one of them, a rebuild or a new price is seen at the next ask.
#[test]
fn the_kept_fold_of_past_weeks_follows_every_change_to_them() {
    let dir = Scratch::new("closed");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.write(&[opus(NOW - 40 * DAY_MS, "c1", Some("k1")), opus(NOW - HOUR_MS, "c2", Some("k2"))], NOW);
    let events = |view: &Value| view["totals"]["events"].as_u64().unwrap();
    let all = ask(UsageRange::All);
    assert_eq!(events(&requests.dashboard(&all).unwrap()), 2);
    // A turn imported into a past week.
    requests.write(&[opus(NOW - 20 * DAY_MS, "c3", Some("k3"))], NOW);
    assert_eq!(events(&requests.dashboard(&all).unwrap()), 3);
    assert_eq!(events(&requests.dashboard_cold(&all).unwrap()), 3);
    // This week's turns, past the kept fold.
    requests.write(&[opus(NOW - 60_000, "c4", Some("k4"))], NOW);
    assert_eq!(events(&requests.dashboard(&all).unwrap()), 4);
    // A price of the member's own for the past.
    let before = requests.dashboard(&all).unwrap()["totals"]["usd"].as_f64().unwrap();
    requests
        .settings(Some(&UsageChange::Price { model: "claude-opus-5-5".into(), tier: 0, from: "2020-01-01".into(), usd_in: 100.0, usd_out: 100.0, usd_cache_read: Some(100.0), usd_write_short: Some(100.0), usd_write_long: Some(100.0), tier_over: None, context_tiers: Vec::new(), peak_windows: Vec::new() }))
        .unwrap();
    let after = requests.dashboard(&all).unwrap()["totals"]["usd"].as_f64().unwrap();
    assert!(after > before * 5.0, "{before} then {after}");
    // A rebuild, and the same again.
    requests.rebuild().unwrap();
    assert_eq!(events(&requests.dashboard(&all).unwrap()), 4);
    assert_eq!(requests.dashboard(&all).unwrap()["totals"], requests.dashboard_cold(&all).unwrap()["totals"]);
}

// ------------------------------------------------- the fix round's checks

/// Sums of every permanent rollup: day, week, model totals, activity.
fn permanent(conn: &Connection) -> [i64; 7] {
    let q = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get::<_, Option<i64>>(0)).unwrap().unwrap_or(0) };
    [
        q("SELECT SUM(events) FROM usage_rollup_day"),
        q("SELECT SUM(output) FROM usage_rollup_day"),
        q("SELECT SUM(events) FROM usage_rollup_week"),
        q("SELECT SUM(output) FROM usage_rollup_week"),
        q("SELECT SUM(events) FROM usage_rollup_model_total"),
        q("SELECT SUM(output) FROM usage_rollup_model_total"),
        q("SELECT SUM(events) FROM usage_day_activity"),
    ]
}

fn claude_import(key: &str, at: Millis, output: u64) -> ImportedUsage {
    ImportedUsage {
        key: key.into(),
        at,
        harness: "claude-code".into(),
        provider: Some("anthropic".into()),
        model: Some("claude-opus-5-5".into()),
        session: Some("s1".into()),
        project: Some("pill".into()),
        tokens: Tokens { input: 10, output, cache_read: 100, ..Tokens::default() },
        ..ImportedUsage::default()
    }
}

fn frame(upto: u64, events: Vec<ImportedUsage>) -> UsageFrame {
    UsageFrame { epoch: "e1".into(), upto, events, progress: vec![] }
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get::<_, Option<i64>>(0)).unwrap().unwrap_or(0)
}

/// Events a UTC day holds, in the days kept.
fn day_events(conn: &Connection, at: Millis) -> i64 {
    conn.query_row("SELECT COALESCE(SUM(events), 0) FROM usage_rollup_day WHERE bucket = ?1", [at.div_euclid(DAY_MS)], |row| row.get(0)).unwrap()
}

/// History read again after its events were cut at 90 days is not counted
/// again in the days, weeks, totals and activity kept for ever; history
/// older than the events kept, never seen before, is counted once, and
/// never again either.
#[test]
fn history_read_again_after_its_events_are_cut_is_not_counted_twice() {
    let dir = Scratch::new("reimport");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let old = claude_import("msg:anthropic:old", NOW - 30 * DAY_MS, 50);
    requests.import("nod_a", &frame(1, vec![old.clone()]), NOW).unwrap();
    let before = permanent(&requests.lock().conn);
    assert_eq!(before[0], 1);
    // Seventy days on, the event is past the ninety days kept and is cut.
    let later = NOW + 70 * DAY_MS;
    requests.cut(later);
    let held: i64 = requests.lock().conn.query_row("SELECT COUNT(*) FROM usage_event", [], |row| row.get(0)).unwrap();
    assert_eq!(held, 0, "the event is cut");
    // The node reads the transcript again from its start (a new queue).
    let again = UsageFrame { epoch: "e2".into(), upto: 1, events: vec![old.clone()], progress: vec![] };
    requests.import("nod_a", &again, later).unwrap();
    assert_eq!(permanent(&requests.lock().conn), before, "nothing counted twice");
    // An older event never seen before is counted, once, in every rollup
    // kept for ever and in its hour, but is not kept as an event.
    let older = claude_import("msg:anthropic:older", NOW - 200 * DAY_MS, 7);
    requests.import("nod_a", &frame(9, vec![older.clone()]), later).unwrap();
    let after = permanent(&requests.lock().conn);
    assert_eq!(after, [before[0] + 1, before[1] + 7, before[2] + 1, before[3] + 7, before[4] + 1, before[5] + 7, before[6] + 1]);
    {
        let store = requests.lock();
        assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM usage_event"), 0, "older than the events kept");
        assert_eq!(day_events(&store.conn, older.at), 1);
        let week = week_of(older.at.div_euclid(DAY_MS) as i32) as i64;
        assert_eq!(store.conn.query_row("SELECT SUM(events) FROM usage_rollup_week WHERE bucket = ?1", [week], |row| row.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(store.conn.query_row("SELECT SUM(events) FROM usage_rollup_hour WHERE bucket = ?1", [older.at.div_euclid(HOUR_MS)], |row| row.get::<_, i64>(0)).unwrap(), 1);
    }
    // Read again after another cut, from a new queue: nothing.
    let last = later + DAY_MS;
    requests.cut(last);
    let third = UsageFrame { epoch: "e3".into(), upto: 2, events: vec![older, old], progress: vec![] };
    requests.import("nod_a", &third, last).unwrap();
    assert_eq!(permanent(&requests.lock().conn), after, "nothing counted twice");
    // A gateway's record older than the events kept counts once too.
    let record = opus(NOW - 300 * DAY_MS, "req_old", Some("o1"));
    requests.write(std::slice::from_ref(&record), last);
    requests.write(&[record], last);
    assert_eq!(permanent(&requests.lock().conn)[4], after[4] + 1);
    let view = requests.dashboard(&Ask { now: last, ..ask(UsageRange::All) }).unwrap();
    assert_eq!((view["totals"]["events"].as_u64(), view["totals"]["output"].as_u64()), (Some(3), Some(50 + 7 + 2_000)));
}

/// A new hub given years of history keeps all of it through the cut that
/// follows and through every rebuild, and counts none of it again.
#[test]
fn history_from_before_the_hub_survives_the_cut_and_every_rebuild() {
    let dir = Scratch::new("pre-pill");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let ats = [NOW - 730 * DAY_MS, NOW - 200 * DAY_MS, NOW - HOUR_MS];
    let events: Vec<ImportedUsage> = ats.iter().enumerate().map(|(n, at)| claude_import(&format!("msg:anthropic:p{n}"), *at, 10 + n as u64)).collect();
    // The import cuts at its end: the two old events go, as events.
    requests.import("nod_a", &frame(1, events.clone()), NOW).unwrap();
    let before = permanent(&requests.lock().conn);
    assert_eq!((before[0], before[1], before[4], before[6]), (3, 33, 3, 3));
    assert_eq!(count(&requests.lock().conn, "SELECT COUNT(*) FROM usage_event"), 1);
    for tz in ["Asia/Kolkata", "UTC"] {
        requests.settings(Some(&UsageChange::Tz { tz: tz.into() })).unwrap();
        requests.rebuild().unwrap();
        assert_eq!(permanent(&requests.lock().conn), before, "rebuilt in {tz}");
    }
    for at in ats {
        assert_eq!(day_events(&requests.lock().conn, at), 1);
    }
    let again = UsageFrame { epoch: "e2".into(), upto: 1, events, progress: vec![] };
    requests.import("nod_a", &again, NOW).unwrap();
    assert_eq!(permanent(&requests.lock().conn), before, "nothing counted twice");
    let view = requests.dashboard(&ask(UsageRange::All)).unwrap();
    assert_eq!(view["totals"]["events"].as_u64(), Some(3));
    let first_week = view["range"]["first"].as_i64().unwrap();
    assert_eq!(first_week, week_of(ats[0].div_euclid(DAY_MS) as i32) as i64, "the window reaches back to the oldest history");
}

/// A hub that cut its events and hours long ago is given another node's
/// old history: it is counted once, the events kept stay every event from
/// the oldest on, and rebuilds (one with old history landing while it is
/// made) lose none of the hours or days past the events.
#[test]
fn old_history_on_a_hub_that_cut_long_ago_is_kept_through_every_rebuild() {
    let dir = Scratch::new("cut-then-old");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    // The hub's own history: 500 days (past the hours), 300 and 120 (past
    // the events, in the hours), and 30; the import cuts at its end.
    let own = [500i64, 300, 120, 30].map(|days| NOW - days * DAY_MS);
    requests.import("nod_a", &frame(1, own.iter().enumerate().map(|(n, at)| claude_import(&format!("msg:anthropic:a{n}"), *at, 10)).collect()), NOW).unwrap();
    let hours_sql = "SELECT COALESCE(SUM(events), 0) FROM usage_rollup_hour";
    {
        let store = requests.lock();
        assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM usage_event"), 1);
        assert_eq!(count(&store.conn, hours_sql), 3, "the hour 500 days ago is cut");
        assert!(store.ingest.hours_cut > own[0].div_euclid(HOUR_MS) && store.ingest.events_cut == NOW - Keep::default().ms);
    }
    // Another node's history from before them: 730, 200 and 95 days ago.
    let old = [730i64, 200, 95].map(|days| NOW - days * DAY_MS);
    requests.import("nod_b", &frame(1, old.iter().enumerate().map(|(n, at)| claude_import(&format!("msg:anthropic:b{n}"), *at, 5)).collect()), NOW).unwrap();
    let before = permanent(&requests.lock().conn);
    assert_eq!((before[0], before[1], before[4], before[6]), (7, 55, 7, 7));
    {
        let store = requests.lock();
        assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM usage_event"), 1, "none kept as an event: the events kept stay whole");
        assert_eq!(count(&store.conn, hours_sql), 5, "200 and 95 days ago in the hours, 730 not");
    }
    let check = |what: &str| {
        let store = requests.lock();
        assert_eq!(permanent(&store.conn), before, "{what}");
        assert_eq!(count(&store.conn, hours_sql), 5, "{what}: no hour past the events lost");
        for at in own.iter().chain(&old) {
            assert_eq!(day_events(&store.conn, *at), 1, "{what}: the day {} days ago", (NOW - at) / DAY_MS);
        }
    };
    requests.rebuild().unwrap();
    check("rebuilt");
    requests.settings(Some(&UsageChange::Tz { tz: "Asia/Kolkata".into() })).unwrap();
    utc(&requests);
    check("kept in Kolkata and back");
    // Old history landing while a rebuild is made off the lock: 650 days
    // (past the hours) and 150 (in them), counted once.
    requests
        .rebuild_with(Zone::utc(), true, Some("UTC".into()), None, || {
            requests.import("nod_c", &frame(1, vec![claude_import("msg:anthropic:c0", NOW - 650 * DAY_MS, 3), claude_import("msg:anthropic:c1", NOW - 150 * DAY_MS, 3)]), NOW).unwrap();
        })
        .unwrap();
    let store = requests.lock();
    let after = permanent(&store.conn);
    assert_eq!(after, [before[0] + 2, before[1] + 6, before[2] + 2, before[3] + 6, before[4] + 2, before[5] + 6, before[6] + 2]);
    assert_eq!(count(&store.conn, hours_sql), 6, "the one in the hours, once");
    assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM usage_event"), 1);
    for at in [NOW - 650 * DAY_MS, NOW - 150 * DAY_MS] {
        assert_eq!(day_events(&store.conn, at), 1);
    }
    drop(store);
    requests.rebuild().unwrap();
    assert_eq!(permanent(&requests.lock().conn), after, "and a rebuild after changes nothing");
}

/// A store from step three sees the keys of the events it holds, and takes
/// its events as cut before the oldest: what it counted is not counted
/// again once cut.
#[test]
fn a_store_from_step_three_sees_the_keys_of_its_events() {
    let dir = Scratch::new("seen-step");
    {
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        requests.import("nod_a", &frame(1, vec![claude_import("msg:anthropic:s0", NOW - 30 * DAY_MS, 5), claude_import("msg:anthropic:s1", NOW - HOUR_MS, 5)]), NOW).unwrap();
        let store = requests.lock();
        store.conn.execute_batch("DROP TABLE usage_seen; DELETE FROM usage_meta WHERE key = 'events_cut'; PRAGMA user_version = 3;").unwrap();
    }
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    {
        let store = requests.lock();
        assert_eq!(count(&store.conn, "PRAGMA user_version"), schema::VERSION);
        assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM usage_seen"), 2);
        assert_eq!(store.ingest.events_cut, NOW - 30 * DAY_MS, "cut before the oldest event kept");
    }
    let before = permanent(&requests.lock().conn);
    let later = NOW + 70 * DAY_MS;
    requests.cut(later);
    let again = UsageFrame { epoch: "e2".into(), upto: 1, events: vec![claude_import("msg:anthropic:s0", NOW - 30 * DAY_MS, 5)], progress: vec![] };
    requests.import("nod_a", &again, later).unwrap();
    assert_eq!(permanent(&requests.lock().conn), before, "nothing counted twice");
}

/// An answer Claude Code wrote a block at a time, read in two passes:
/// one event, with the answer's final counts everywhere.
#[test]
fn an_answer_read_in_two_passes_comes_to_its_final_counts_once() {
    let dir = Scratch::new("grown");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let at = NOW - HOUR_MS;
    requests.import("nod_a", &frame(1, vec![claude_import("msg:anthropic:m1", at, 5)]), NOW).unwrap();
    let first = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    let _ = requests.take_tick(NOW);
    requests.import("nod_a", &frame(2, vec![claude_import("msg:anthropic:m1", at + 900, 50)]), NOW).unwrap();
    // The same again, or a smaller part, changes nothing.
    requests.import("nod_a", &frame(3, vec![claude_import("msg:anthropic:m1", at + 900, 50), claude_import("msg:anthropic:m1", at, 20)]), NOW).unwrap();
    let conn_sums = {
        let store = requests.lock();
        let q = |sql: &str| -> (i64, i64) { store.conn.query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap() };
        [
            q("SELECT COUNT(*), SUM(output) FROM usage_event"),
            q("SELECT SUM(events), SUM(output) FROM usage_rollup_hour"),
            q("SELECT SUM(events), SUM(output) FROM usage_rollup_day"),
            q("SELECT SUM(events), SUM(output) FROM usage_rollup_week"),
            q("SELECT SUM(events), SUM(output) FROM usage_rollup_model_total"),
            q("SELECT SUM(events), 50 FROM usage_day_activity"),
        ]
    };
    assert!(conn_sums.iter().all(|s| *s == (1, 50)), "{conn_sums:?}");
    assert_eq!(count(&requests.lock().conn, "SELECT COUNT(*) FROM usage_seen"), 1, "seen once, grown in place");
    // The tick brings a view to the same: no new event, 45 more out.
    let ticks = requests.take_tick(NOW);
    assert_eq!(ticks.len(), 1);
    let tick = &ticks[0];
    assert_eq!(tick.from, first["watermark"].as_u64().unwrap());
    assert_eq!((tick.deltas.len(), tick.deltas[0].events, tick.deltas[0].output), (1, 0, 45));
    let fresh = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!((fresh["totals"]["events"].as_u64(), fresh["totals"]["output"].as_u64()), (Some(1), Some(50)));
    assert_eq!(fresh["watermark"].as_u64(), Some(tick.watermark));
    // A gateway's record of an answer is never changed by an import.
    requests.write(&[opus(NOW - 2 * HOUR_MS, "req_g", Some("g1"))], NOW);
    let gateway = Tokens { output: 99_999, ..pill_gateway::usage::of_record(&opus(NOW - 2 * HOUR_MS, "req_g", Some("g1"))) };
    let bigger = ImportedUsage { key: "msg:anthropic:g1".into(), tokens: gateway, ..claude_import("msg:anthropic:g1", NOW - 2 * HOUR_MS, 0) };
    requests.import("nod_a", &frame(4, vec![bigger]), NOW).unwrap();
    let out: i64 = requests.lock().conn.query_row("SELECT output FROM usage_event WHERE dedupe_key = 'msg:anthropic:g1'", [], |row| row.get(0)).unwrap();
    assert_eq!(out, 2_000);
}

/// A node whose store was made again starts its batches at one in a new
/// epoch: they are kept, never taken for batches the hub holds.
#[test]
fn a_new_queue_epoch_counts_its_batches_from_nothing() {
    let dir = Scratch::new("epoch");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let one = |key: &str| ImportedUsage { key: key.into(), at: NOW - 1000, harness: "codex".into(), model: Some("gpt-6.1-sol".into()), tokens: Tokens { input: 1, output: 1, ..Tokens::default() }, ..ImportedUsage::default() };
    assert_eq!(requests.import("nod_a", &UsageFrame { epoch: "old".into(), upto: 40, events: vec![one("imp:a")], progress: vec![] }, NOW).unwrap(), 40);
    assert_eq!(requests.import_held("nod_a"), (40, "old".into()));
    // The node's store wiped: batch 3 of a new queue.
    assert_eq!(requests.import("nod_a", &UsageFrame { epoch: "new".into(), upto: 3, events: vec![one("imp:b")], progress: vec![] }, NOW).unwrap(), 3);
    assert_eq!(requests.import_held("nod_a"), (3, "new".into()));
    let n: i64 = requests.lock().conn.query_row("SELECT COUNT(*) FROM usage_event", [], |row| row.get(0)).unwrap();
    assert_eq!(n, 2);
}

/// A hub with no gateway cuts what is too old from the import path.
#[test]
fn an_import_only_hub_cuts_old_events_too() {
    let dir = Scratch::new("import-cut");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    requests.import("nod_a", &frame(1, vec![claude_import("msg:anthropic:a", NOW - 80 * DAY_MS, 5)]), NOW).unwrap();
    let later = NOW + 20 * DAY_MS;
    requests.import("nod_a", &frame(2, vec![claude_import("msg:anthropic:b", later - 1000, 5)]), later).unwrap();
    let keys: Vec<String> = requests.lock().conn.prepare("SELECT dedupe_key FROM usage_event").unwrap().query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(keys, vec!["msg:anthropic:b".to_owned()]);
}

/// Days older than the hours kept survive a change of zone and a rebuild
/// whole, and every day still adds up to the totals.
#[test]
fn a_change_of_zone_and_a_rebuild_lose_no_day_past_the_hours() {
    let dir = Scratch::new("tz-keep");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    {
        let mut store = requests.lock();
        let Store { conn, ingest, .. } = &mut *store;
        let tx = conn.transaction().unwrap();
        // Demo-like history: 600, 401 and 399 days ago, at the end of a
        // UTC day, and now.
        for (n, days) in [600i64, 401, 399, 30, 0].iter().enumerate() {
            let at = NOW - days * DAY_MS - 9 * HOUR_MS + 23 * 60_000 + n as i64;
            let event = Event::from_import(&claude_import(&format!("msg:anthropic:h{n}"), at, 10 + n as u64)).unwrap();
            ingest::put(&tx, ingest, &event).unwrap();
        }
        tx.commit().unwrap();
        ingest.committed();
    }
    requests.cut(NOW);
    let day_of = |conn: &Connection, n: i64| -> i64 { conn.query_row("SELECT COALESCE(SUM(events), 0) FROM usage_rollup_day WHERE bucket = ?1", [n], |row| row.get(0)).unwrap() };
    let old_day = (NOW - 600 * DAY_MS - 9 * HOUR_MS).div_euclid(DAY_MS);
    let before = permanent(&requests.lock().conn);
    assert_eq!(before[0], 5);
    for tz in ["Asia/Kolkata", "America/St_Johns", "UTC", "Pacific/Kiritimati"] {
        requests.settings(Some(&UsageChange::Tz { tz: tz.into() })).unwrap();
        assert_eq!(permanent(&requests.lock().conn), before, "{tz}");
        assert_eq!(day_of(&requests.lock().conn, old_day), 1, "the day past the hours stays as it was kept ({tz})");
        requests.rebuild().unwrap();
        assert_eq!(permanent(&requests.lock().conn), before, "rebuilt in {tz}");
    }
    // What lands while a rebuild is made off the lock is in it.
    let zone = Zone::parse("Asia/Kolkata").unwrap();
    requests
        .rebuild_with(zone, true, Some("Asia/Kolkata".into()), None, || {
            requests.import("nod_a", &frame(1, vec![claude_import("msg:anthropic:during", NOW - 60_000, 3)]), NOW).unwrap();
        })
        .unwrap();
    let after = permanent(&requests.lock().conn);
    assert_eq!((after[0], after[1]), (before[0] + 1, before[1] + 3));
    assert_eq!((after[2], after[4], after[6]), (before[2] + 1, before[4] + 1, before[6] + 1));
    let hours: i64 = requests.lock().conn.query_row("SELECT SUM(events) FROM usage_rollup_hour WHERE bucket >= ?1", [(NOW - 31 * DAY_MS) / HOUR_MS], |row| row.get(0)).unwrap();
    assert_eq!(hours, 3, "the hours of the events window, and the one that landed meanwhile, once");
}

/// In a half-hour zone one UTC hour holds two days: a tick keeps them
/// apart, so a view's days come out as a fresh read's.
#[test]
fn ticks_keep_the_two_days_of_a_half_hour_zones_hour_apart() {
    let dir = Scratch::new("kolkata");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    requests.settings(Some(&UsageChange::Tz { tz: "Asia/Kolkata".into() })).unwrap();
    let _ = requests.take_tick(NOW);
    // 18:20 and 18:40 UTC: 23:50 and 00:10 in Kolkata.
    let hour = (NOW - 2 * DAY_MS).div_euclid(DAY_MS) * DAY_MS + 18 * HOUR_MS;
    requests.import("nod_a", &frame(1, vec![claude_import("msg:anthropic:k1", hour + 20 * 60_000, 5), claude_import("msg:anthropic:k2", hour + 40 * 60_000, 7)]), NOW).unwrap();
    let tick = requests.take_tick(NOW).pop().unwrap();
    let days: Vec<(i64, i32, u64)> = tick.deltas.iter().map(|d| (d.bucket_hour, d.day, d.output)).collect();
    let zone = Zone::parse("Asia/Kolkata").unwrap();
    let first = zone.day(hour + 20 * 60_000);
    assert_eq!(days, vec![(hour / HOUR_MS, first, 5), (hour / HOUR_MS, first + 1, 7)]);
}

/// A custom window's bounds are held to what a window can be.
#[test]
fn a_custom_window_of_any_bounds_reads_a_bounded_window() {
    let dir = Scratch::new("custom");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.write(&[opus(NOW - HOUR_MS, "req_c", Some("c1"))], NOW);
    for (from, to) in [(i64::MIN, i64::MAX), (i64::MAX, i64::MIN), (-5, 5), (NOW, NOW), (i64::MAX - 1, i64::MAX)] {
        let started = Instant::now();
        let view = requests.dashboard_cold(&Ask { range: UsageRange::Custom { from, to }, ..ask(UsageRange::D7) }).unwrap();
        let buckets = view["range"]["buckets"].as_u64().unwrap();
        assert!((1..=1100).contains(&buckets), "{from}..{to}: {buckets} buckets");
        assert!(started.elapsed().as_secs() < 5, "{from}..{to}");
    }
    let wide = requests.dashboard_cold(&Ask { range: UsageRange::Custom { from: i64::MIN, to: i64::MAX }, ..ask(UsageRange::D7) }).unwrap();
    assert_eq!(wide["range"]["grain"], "week");
}

/// Plans asked for twice with no id are one plan, and every change to the
/// settings tells live dashboards to read again.
#[test]
fn a_plan_asked_for_twice_is_one_and_changes_are_told() {
    let dir = Scratch::new("plans");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let _ = requests.take_tick(NOW);
    let plan = UsageChange::Plan { id: None, name: "Max".into(), provider: Some("anthropic".into()), usd_month: 200.0 };
    requests.settings(Some(&plan)).unwrap();
    let settings = requests.settings(Some(&plan)).unwrap();
    assert_eq!(settings["plans"].as_array().unwrap().len(), 1);
    let ticks = requests.take_tick(NOW);
    assert!(ticks.iter().any(|t| t.changed), "{ticks:?}");
    // Its import progress reaches a live dashboard by itself.
    requests.import("nod_a", &UsageFrame { epoch: "e".into(), upto: 0, events: vec![], progress: vec![ImportProgress { harness: "codex".into(), done: 3, total: 9 }] }, NOW).unwrap();
    let ticks = requests.take_tick(NOW);
    assert_eq!(ticks.len(), 1);
    assert_eq!(ticks[0].importing.as_ref().unwrap()[0].done, 3);
    assert_eq!(ticks[0].from, ticks[0].watermark);
    // The same progress again is not told again.
    requests.import("nod_a", &UsageFrame { epoch: "e".into(), upto: 0, events: vec![], progress: vec![ImportProgress { harness: "codex".into(), done: 3, total: 9 }] }, NOW).unwrap();
    assert!(requests.take_tick(NOW).is_empty());
}

/// A dashboard read cuts the tick at its snapshot: the ticks before end at
/// its watermark, the next starts there, with no gap and no overlap.
#[test]
fn a_read_between_writes_cuts_the_tick_at_its_watermark() {
    let dir = Scratch::new("cut-tick");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let _ = requests.take_tick(NOW);
    requests.write(&[opus(NOW - 50_000, "req_1", Some("t1"))], NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    requests.write(&[opus(NOW - 40_000, "req_2", Some("t2"))], NOW);
    let ticks = requests.take_tick(NOW);
    assert_eq!(ticks.len(), 2, "{ticks:?}");
    let w = view["watermark"].as_u64().unwrap();
    assert_eq!(ticks[0].watermark, w, "the first ends at the view");
    assert_eq!(ticks[1].from, w, "the next starts at the view");
    assert_eq!(ticks[1].deltas.iter().map(|d| d.events).sum::<u32>(), 1);
}

/// A day read in another zone than the hub's is the hub's days with the
/// hours between the two midnights moved across: each day, and the window
/// before, hold exactly the usage of its own local day.
#[test]
fn a_day_read_in_another_zone_holds_each_local_days_usage() {
    for hub in ["UTC", "Asia/Dubai"] {
        let dir = Scratch::new("zones");
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        requests.settings(Some(&UsageChange::Tz { tz: hub.into() })).unwrap();
        // Spread over 70 days and every hour of the day.
        let ats: Vec<Millis> = (0..600i64).map(|n| NOW - 60_000 - (n * 10_007_000) % (70 * DAY_MS)).collect();
        let records: Vec<RequestRecord> = ats.iter().enumerate().map(|(n, at)| opus(*at, &format!("req_{n}"), Some(&format!("m{n}")))).collect();
        requests.write(&records, NOW);
        let all = requests.dashboard_cold(&ask(UsageRange::D90)).unwrap();
        assert_eq!(all["totals"]["events"], 600, "{hub}");
        let per = all["totals"]["input"].as_u64().unwrap() + all["totals"]["output"].as_u64().unwrap() + all["totals"]["cacheRead"].as_u64().unwrap() + all["totals"]["cacheWriteShort"].as_u64().unwrap() + all["totals"]["cacheWriteLong"].as_u64().unwrap() + all["totals"]["reasoning"].as_u64().unwrap();
        let per = per / 600;
        for tz in ["UTC", "Asia/Dubai", "America/Los_Angeles", "Pacific/Kiritimati", "Pacific/Pago_Pago"] {
            let zone = Zone::parse(tz).unwrap();
            for range in [UsageRange::D7, UsageRange::D30] {
                let view = requests.dashboard_cold(&Ask { range, tz: Some(tz.into()), ..ask(range) }).unwrap();
                assert_eq!(view["tzApprox"], false, "{hub} {tz}");
                let first = view["range"]["first"].as_i64().unwrap();
                let buckets = view["range"]["buckets"].as_i64().unwrap();
                let count = |from: i64, to: i64| ats.iter().filter(|at| (from..=to).contains(&(zone.day(**at) as i64))).count() as u64;
                let series = view["series"]["tokens"].as_object().unwrap();
                for i in 0..buckets {
                    let got: u64 = series.values().map(|days| days[i as usize].as_u64().unwrap()).sum();
                    assert_eq!(got, count(first + i, first + i) * per, "{hub} hub, {tz}, {range:?}, day {}", first + i);
                }
                assert_eq!(view["totals"]["events"].as_u64().unwrap(), count(first, first + buckets - 1), "{hub} {tz} {range:?}");
                assert_eq!(view["prior"]["events"].as_u64().unwrap(), count(first - buckets, first - 1), "the window before: {hub} {tz} {range:?}");
                // The rhythm is the hub's days whichever zone is asked in.
                let base = requests.dashboard_cold(&Ask { range, tz: Some(hub.into()), ..ask(range) }).unwrap();
                let (got, want) = (view["rhythm"]["usd"].as_array().unwrap(), base["rhythm"]["usd"].as_array().unwrap());
                assert_eq!(got.len(), want.len());
                for (got, want) in got.iter().zip(want) {
                    assert!((got.as_f64().unwrap() - want.as_f64().unwrap()).abs() < 0.011, "the rhythm in {tz} on a {hub} hub: {got} against {want}");
                }
            }
        }
    }
}

/// The window before a 30 day range is kept between asks: an event that
/// lands in it (an import of history) is in the next ask's.
#[test]
fn the_window_before_kept_between_asks_takes_what_lands_in_it() {
    let dir = Scratch::new("before-kept");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    // Something today, so the weeks before it are closed.
    requests.write(&[opus(NOW - 60_000, "req_now", Some("now"))], NOW);
    let at = NOW - 45 * DAY_MS;
    requests.import("nod_a", &frame(1, vec![claude_import("msg:anthropic:old1", at, 10)]), NOW).unwrap();
    for tz in ["UTC", "Asia/Dubai"] {
        let ask = Ask { range: UsageRange::D30, tz: Some(tz.into()), ..ask(UsageRange::D30) };
        assert_eq!(requests.dashboard_cold(&ask).unwrap()["prior"]["events"], 1, "{tz}");
        assert_eq!(requests.dashboard_cold(&ask).unwrap()["prior"]["events"], 1, "kept ({tz})");
    }
    requests.import("nod_a", &frame(2, vec![claude_import("msg:anthropic:old2", at + HOUR_MS, 10)]), NOW).unwrap();
    for tz in ["UTC", "Asia/Dubai"] {
        let ask = Ask { range: UsageRange::D30, tz: Some(tz.into()), ..ask(UsageRange::D30) };
        assert_eq!(requests.dashboard_cold(&ask).unwrap()["prior"]["events"], 2, "what landed is in it ({tz})");
    }
    // And a price change reads it again.
    let before = requests.dashboard_cold(&ask(UsageRange::D30)).unwrap()["prior"]["usd"].as_f64().unwrap();
    requests.settings(Some(&UsageChange::Price { model: "claude-opus-5-5".into(), tier: 0, from: "2020-01-01".into(), usd_in: 500.0, usd_out: 2500.0, usd_cache_read: Some(50.0), usd_write_short: Some(600.0), usd_write_long: Some(1000.0), tier_over: None, context_tiers: Vec::new(), peak_windows: Vec::new() })).unwrap();
    let after = requests.dashboard_cold(&ask(UsageRange::D30)).unwrap()["prior"]["usd"].as_f64().unwrap();
    assert!(after > before, "{before} then {after}");
}

/// A request is fast where it ran fast: pill-router's word on the speed it
/// applied stands over the record's, so a request it downgraded to
/// `standard` is never priced as fast.
#[test]
fn a_downgraded_request_is_never_counted_fast() {
    let mut asked = opus(NOW - HOUR_MS, "req_fast", Some("msg_fast"));
    asked.speed = Some("fast".into());
    assert!(ingest::Event::from_record(&asked).unwrap().fast, "no router word: the record's own");
    asked.router = pill_proto::usage::router_said([("x-pill-router-speed", "standard"), ("x-pill-router-route-switch-reason", "speed_downgraded")]);
    let kept = ingest::Event::from_record(&asked).unwrap();
    assert!(!kept.fast, "downgraded: standard");
    assert_eq!(kept.router.route_switch_reason, Some(ingest::RouteSwitchReason::SpeedDowngraded));
    asked.router = pill_proto::usage::router_said([("x-pill-router-speed", "fast")]);
    assert!(ingest::Event::from_record(&asked).unwrap().fast);
    asked.router = pill_proto::usage::router_said([("x-pill-router-speed", "ultrafast")]);
    assert!(ingest::Event::from_record(&asked).unwrap().fast, "ultrafast is priced at least as fast");
    for (speed, premium) in [(Some("standard"), false), (Some("fast"), true), (Some("ultrafast"), true), (Some("flex"), false), (Some("priority"), true), (None, false), (Some("turbo"), false)] {
        assert_eq!(ingest::premium_speed(speed), premium, "{speed:?}");
    }
}

/// A sealed project's helper outside projects runs with its compartment on
/// its seat. Its usage is kept under that compartment, never under the
/// workspace's own usage outside projects, so a read kept to `""` (what an
/// open thread outside projects is let see) never adds it in.
#[test]
fn usage_outside_projects_under_a_compartment_is_kept_apart_from_the_workspaces() {
    let dir = Scratch::new("compartment-usage");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let sealed: pill_proto::CompartmentId = "cmp_01JD0000000000000000000000".parse().unwrap();
    let mut helper = opus(NOW - HOUR_MS, "req_sealed", Some("msg_sealed"));
    helper.compartment = Some(sealed.clone());
    let open = opus(NOW - 2 * HOUR_MS, "req_open", Some("msg_open"));
    let kept = ingest::Event::from_record(&helper).unwrap();
    assert_eq!(kept.project, format!("compartment:{sealed}"));
    assert_eq!(ingest::Event::from_record(&open).unwrap().project, "");
    requests.write(&[helper, open], NOW);
    let only = |projects: Vec<String>| Ask { filter: UsageFilter { include: UsageSets { projects, ..UsageSets::default() }, ..UsageFilter::default() }, ..ask(UsageRange::D7) };
    let outside = requests.dashboard(&only(vec![String::new()])).unwrap();
    assert_eq!(outside["totals"]["events"], 1, "the sealed helper's usage was read as the workspace's: {}", outside["totals"]);
    let theirs = requests.dashboard(&only(vec![ingest::project_key(None, Some(&sealed))])).unwrap();
    assert_eq!(theirs["totals"]["events"], 1);
    assert_eq!(requests.dashboard(&ask(UsageRange::D7)).unwrap()["totals"]["events"], 2, "the member reads both");
}

// ------------------------------------------------------ rich price rules

/// An Acme request at `at`: `input` fresh, `read` from the cache, `output`
/// generated.
fn acme(at: Millis, id: &str, input: u64, read: u64, output: u64) -> RequestRecord {
    RequestRecord {
        id: id.into(),
        model: Some("acme-1".into()),
        harness: Some("opencode".into()),
        sizes: Sizes { input: Some(input), output: Some(output), cache_read: Some(read), ..Sizes::default() },
        first_byte_ms: None,
        total_ms: 0,
        ..record(at, None)
    }
}

/// Acme's price: 3 in, 15 out, 0.30 read, 3.75 and 6 written; 6 / 22.50 /
/// 0.60 / 7.50 / 12 above `above` prompt tokens; twice as much on
/// weekdays from 09:00 to 17:00 UTC, when `peak`.
fn acme_price(above: u64, out_above: f64, peak: bool) -> UsageChange {
    use pill_proto::usage::{ContextTier, PeakWindow, WeekDay};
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
        context_tiers: vec![ContextTier { above_tokens: above, usd_in: 6.0, usd_out: out_above, usd_cache_read: Some(0.6), usd_write_short: Some(7.5), usd_write_long: Some(12.0) }],
        peak_windows: if peak {
            vec![PeakWindow {
                label: Some("Weekday peak".into()),
                days: vec![WeekDay::Fri, WeekDay::Mon, WeekDay::Tue, WeekDay::Wed, WeekDay::Thu, WeekDay::Mon],
                start_minute: 9 * 60,
                end_minute: 17 * 60,
                tz: "UTC".into(),
                multiplier: Some(2.0),
                usd_in: None,
                usd_out: None,
                usd_cache_read: None,
                usd_write_short: None,
                usd_write_long: None,
            }]
        } else {
            Vec::new()
        },
    }
}

/// Three Acme requests in the last week: a 0.1M-token prompt with 1M out
/// on Saturday 21 Nov (0.30 + 15 = 15.30 at base rates), the same on
/// Thursday 26 Nov at 10:00, in the peak (30.60), and one with a 1.1M-token
/// prompt on Saturday (0.1M fresh and 1M read): above the 200K tier,
/// 0.60 + 0.60 + 22.50 = 23.70.
fn acme_week() -> Vec<RequestRecord> {
    vec![
        acme(NOW - 6 * DAY_MS + 2 * HOUR_MS, "req_a1", 100_000, 0, 1_000_000),
        acme(NOW - DAY_MS, "req_a2", 100_000, 0, 1_000_000),
        acme(NOW - 6 * DAY_MS + 3 * HOUR_MS, "req_a3", 100_000, 1_000_000, 1_000_000),
    ]
}

fn usd(view: &Value) -> f64 {
    view["totals"]["usd"].as_f64().unwrap()
}

#[test]
fn a_price_with_context_tiers_and_peak_windows_values_each_request_by_its_prompt_and_instant() {
    let dir = Scratch::new("rules");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.settings(Some(&acme_price(200_000, 22.5, true))).unwrap();
    requests.write(&acme_week(), NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(usd(&view), 69.6, "15.30 + 30.60 + 23.70");
    assert_eq!(view["totals"]["unpricedTokens"], 0);
    // The categories: 0.1M fresh in three times, at 3, 6 and 6; 1M read at 0.60.
    assert_eq!(view["categoryUsd"]["input"].as_f64().unwrap(), 1.5);
    assert_eq!(view["categoryUsd"]["cacheRead"].as_f64().unwrap(), 0.6);
    // The rates sent for live ticks: one row for each tier seen.
    let tiers: std::collections::BTreeSet<u64> = view["prices"].as_array().unwrap().iter().map(|row| row[1].as_u64().unwrap()).collect();
    let (ctx, peak) = (1u64 << price::CTX_SHIFT, 1u64 << price::PEAK_SHIFT);
    assert_eq!(tiers, [0, ctx, peak].into_iter().collect());
    let row = view["prices"].as_array().unwrap().iter().find(|row| row[1] == peak).unwrap();
    assert_eq!(row[2].as_f64().unwrap(), 6.0, "input at twice 3");
    // The settings read shows the rules as kept: tiers lowest first, the
    // window's days in order and once.
    let settings = requests.settings(None).unwrap();
    let own = &settings["prices"][0];
    assert_eq!(own["contextTiers"], json!([{"aboveTokens": 200000, "usdIn": 6.0, "usdOut": 22.5, "usdCacheRead": 0.6, "usdWriteShort": 7.5, "usdWriteLong": 12.0}]));
    assert_eq!(own["peakWindows"][0]["days"], json!(["mon", "tue", "wed", "thu", "fri"]));
    assert_eq!((own["peakWindows"][0]["startMinute"].as_u64(), own["peakWindows"][0]["multiplier"].as_f64(), own["peakWindows"][0]["label"].as_str()), (Some(540), Some(2.0), Some("Weekday peak")));
    let model = settings["models"].as_array().unwrap().iter().find(|m| m[0] == "acme-1").unwrap();
    assert_eq!(model[3], json!([3.0, 15.0, 0.3, 3.75, 6.0]));
    assert_eq!(model[4]["contextTiers"][0]["aboveTokens"], 200_000);
    assert_eq!(settings["priceHash"].as_str(), Some(requests.book().hash.as_str()));
    // The book's own long-context tier is shown the same way.
    let sonnet = settings["models"].as_array().unwrap().iter().find(|m| m[0] == "claude-sonnet-4-5").unwrap();
    assert_eq!(sonnet[4]["contextTiers"], json!([{"aboveTokens": 200000, "usdIn": 6.0, "usdOut": 22.5, "usdCacheRead": 0.6, "usdWriteShort": 7.5, "usdWriteLong": 12.0}]));
    // A price the store would refuse is refused before the record takes it.
    let mut bad = acme_price(200_000, 22.5, true);
    if let UsageChange::Price { peak_windows, .. } = &mut bad {
        peak_windows[0].tz = "Mars/Olympus".into();
    }
    assert!(requests.check(&bad).unwrap_err().contains("Mars/Olympus"));
    assert!(requests.settings(Some(&bad)).is_err());
}

#[test]
fn a_price_edit_is_read_at_once_and_new_rules_give_the_events_held_their_tiers_again() {
    let dir = Scratch::new("rules-edit");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.settings(Some(&acme_price(200_000, 22.5, true))).unwrap();
    requests.write(&acme_week(), NOW);
    let first = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(usd(&first), 69.6);
    let kept = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert!(Arc::ptr_eq(&first, &kept), "kept until something changes");
    // A tier's output rate: the same rules, a new price, read at once.
    let (hash, rules) = (requests.book().hash.clone(), requests.book().rules.clone());
    requests.settings(Some(&acme_price(200_000, 30.0, true))).unwrap();
    assert_ne!(requests.book().hash, hash);
    assert_eq!(requests.book().rules, rules);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert!(!Arc::ptr_eq(&first, &view));
    assert_eq!(usd(&view), 77.1, "the big request's output at 30, not 22.50");
    // "All" reads the past weeks from a kept fold: it sees the price too.
    let all = requests.dashboard(&ask(UsageRange::All)).unwrap();
    assert_eq!(usd(&all), 77.1);
    // A threshold above the big prompt: it is billed at base rates again
    // (0.30 + 0.30 + 15).
    requests.settings(Some(&acme_price(2_000_000, 30.0, true))).unwrap();
    assert_ne!(requests.book().rules, rules);
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::D7)).unwrap()), 61.5);
    // No peak window: Thursday's request at base rates.
    requests.settings(Some(&acme_price(2_000_000, 30.0, false))).unwrap();
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::D7)).unwrap()), 46.2);
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::All)).unwrap()), 46.2);
    // Back to the first price: the first total.
    requests.settings(Some(&acme_price(200_000, 22.5, true))).unwrap();
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::D7)).unwrap()), 69.6);
    // The rollups are what the events say, tiers and all.
    let store = requests.lock();
    assert_eq!(rollups(&store.conn), recompute(&store.conn, &Zone::utc()));
    let tiers: Vec<i64> = store.conn.prepare("SELECT tier FROM usage_event ORDER BY dedupe_key").unwrap().query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(tiers, vec![0, 1 << price::PEAK_SHIFT, 1 << price::CTX_SHIFT]);
}

#[test]
fn the_tiers_are_given_again_when_a_store_opens_under_other_rules() {
    let dir = Scratch::new("rules-open");
    {
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        requests.settings(Some(&acme_price(200_000, 22.5, true))).unwrap();
        requests.write(&acme_week(), NOW);
        // As a hub of an older book left it: every event at the standard
        // tier, and no rules said.
        let store = requests.lock();
        store.conn.execute_batch("UPDATE usage_event SET tier = 0; DELETE FROM usage_meta WHERE key = 'tier_rules';").unwrap();
    }
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::D7)).unwrap()), 69.6);
    let store = requests.lock();
    assert_eq!(rollups(&store.conn), recompute(&store.conn, &Zone::utc()));
    assert_eq!(meta(&store.conn, TIER_RULES).unwrap().as_deref(), Some(requests.book().rules.as_str()));
}

/// Every event's tier, in key order.
fn event_tiers(conn: &Connection) -> Vec<i64> {
    conn.prepare("SELECT tier FROM usage_event ORDER BY dedupe_key").unwrap().query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn fail_rebuilds(on: bool) {
    FAIL_REBUILD.with(|fail| fail.set(on));
}

/// A store whose price changed to a 2M threshold and whose rebuild failed
/// after the events were given their new tiers: as a hub that died there
/// leaves it.
fn retier_cut_short(dir: &Scratch) {
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.settings(Some(&acme_price(200_000, 22.5, true))).unwrap();
    requests.write(&acme_week(), NOW);
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::D7)).unwrap()), 69.6);
    fail_rebuilds(true);
    // The price is kept, and the change not refused, though its rollups
    // could not be made again.
    requests.settings(Some(&acme_price(2_000_000, 30.0, true))).unwrap();
    fail_rebuilds(false);
    let store = requests.lock();
    assert_eq!(meta(&store.conn, ROLLUPS_STALE).unwrap().as_deref(), Some("1"));
    assert_ne!(meta(&store.conn, TIER_RULES).unwrap().as_deref(), Some(requests.book().rules.as_str()), "the rules are not said before the rollups");
    assert_eq!(event_tiers(&store.conn), vec![0, 1 << price::PEAK_SHIFT, 0], "the events have their new tiers");
    assert_ne!(rollups(&store.conn), recompute(&store.conn, &Zone::utc()), "the rollups are not made from them yet");
}

/// The rollups are made from the events, the rules said and nothing left
/// to finish.
fn retiered(requests: &Requests) {
    let store = requests.lock();
    assert_eq!(rollups(&store.conn), recompute(&store.conn, &Zone::utc()));
    assert_eq!(meta(&store.conn, ROLLUPS_STALE).unwrap(), None);
    assert_eq!(meta(&store.conn, TIER_RULES).unwrap().as_deref(), Some(requests.book().rules.as_str()));
}

#[test]
fn a_retier_cut_short_after_the_tiers_moved_is_finished_on_the_next_open() {
    let dir = Scratch::new("rules-crash");
    retier_cut_short(&dir);
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::D7)).unwrap()), 61.5);
    retiered(&requests);
    assert_eq!(event_tiers(&requests.lock().conn), vec![0, 1 << price::PEAK_SHIFT, 0]);
}

#[test]
fn a_retier_that_fails_on_open_does_not_keep_the_store_from_opening() {
    let dir = Scratch::new("rules-open-fails");
    retier_cut_short(&dir);
    fail_rebuilds(true);
    let requests = Requests::open(&dir.db(), Keep::default()).expect("opens though the rollups could not be made again");
    fail_rebuilds(false);
    assert_eq!(meta(&requests.lock().conn, ROLLUPS_STALE).unwrap().as_deref(), Some("1"), "left to be tried again");
    // The next price change finishes it, though its rules are the same.
    requests.settings(Some(&acme_price(2_000_000, 30.0, true))).unwrap();
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::D7)).unwrap()), 61.5);
    retiered(&requests);
}

#[test]
fn a_rules_edit_leaves_the_events_the_rollups_and_the_rules_said_together() {
    let dir = Scratch::new("rules-together");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.settings(Some(&acme_price(200_000, 22.5, true))).unwrap();
    requests.write(&acme_week(), NOW);
    retiered(&requests);
    for (change, tiers, total) in [
        (acme_price(2_000_000, 30.0, true), vec![0, 1 << price::PEAK_SHIFT, 0], 61.5),
        (acme_price(2_000_000, 30.0, false), vec![0, 0, 0], 46.2),
        (acme_price(200_000, 22.5, true), vec![0, 1 << price::PEAK_SHIFT, 1 << price::CTX_SHIFT], 69.6),
    ] {
        requests.settings(Some(&change)).unwrap();
        retiered(&requests);
        assert_eq!(event_tiers(&requests.lock().conn), tiers);
        assert_eq!(usd(&requests.dashboard(&ask(UsageRange::D7)).unwrap()), total);
    }
}

#[test]
fn a_dashboard_read_before_the_rollups_are_made_again_is_not_kept_after() {
    let dir = Scratch::new("rules-memo");
    retier_cut_short(&dir);
    fail_rebuilds(true);
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    fail_rebuilds(false);
    // Read while the rollups still hold the old tiers.
    let before = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_ne!(usd(&before), 61.5);
    assert!(Arc::ptr_eq(&before, &requests.dashboard(&ask(UsageRange::D7)).unwrap()), "kept while nothing changes");
    // Made again: the same watermark and book, a new reply.
    requests.retier().unwrap();
    let after = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert!(!Arc::ptr_eq(&before, &after));
    assert_eq!(usd(&after), 61.5);
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::All)).unwrap()), 61.5);
}

#[test]
fn api_cost_and_usage_are_the_same_whatever_plans_are_set() {
    let dir = Scratch::new("plans-apart");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.settings(Some(&acme_price(200_000, 22.5, true))).unwrap();
    requests.write(&acme_week(), NOW);
    requests.write(&[opus(NOW - 2 * HOUR_MS, "req_p1", Some("msg_p1"))], NOW);
    let strip = |view: &Value| {
        let mut view = view.clone();
        view.as_object_mut().unwrap().remove("plans");
        view
    };
    let before = requests.dashboard(&ask(UsageRange::D30)).unwrap();
    for plan in [UsageChange::Plan { id: None, name: "Max".into(), provider: Some("anthropic".into()), usd_month: 200.0 }, UsageChange::Plan { id: None, name: "Free".into(), provider: None, usd_month: 0.0 }] {
        requests.settings(Some(&plan)).unwrap();
    }
    let with_plans = requests.dashboard(&ask(UsageRange::D30)).unwrap();
    assert_eq!(strip(&with_plans), strip(&before), "only the plans part moves");
    assert_eq!(with_plans["plans"].as_array().unwrap().len(), 2);
    for id in [1, 2] {
        requests.settings(Some(&UsageChange::DropPlan { id })).unwrap();
    }
    assert_eq!(strip(&requests.dashboard(&ask(UsageRange::D30)).unwrap()), strip(&before));
}

#[test]
fn a_store_from_step_four_keeps_its_prices_and_reads_them_with_no_rules() {
    let dir = Scratch::new("rules-step");
    {
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        requests.write(&acme_week(), NOW);
        let store = requests.lock();
        store
            .conn
            .execute_batch(
                "ALTER TABLE usage_price DROP COLUMN context_tiers;
                 ALTER TABLE usage_price DROP COLUMN peak_windows;
                 INSERT INTO usage_price (model, tier, effective_from, tier_over, usd_in, usd_out, usd_cache_read, usd_write_short, usd_write_long, source, fetched, origin)
                   VALUES ('acme-1', 0, '2026-01-01', NULL, 3.0, 15.0, NULL, NULL, NULL, 'own', '2026-11-01', 2);
                 UPDATE usage_meta SET value = '1' WHERE key = 'own_rev';
                 PRAGMA user_version = 4;",
            )
            .unwrap();
    }
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    assert_eq!(count(&requests.lock().conn, "PRAGMA user_version"), schema::VERSION);
    // At 3 in and 15 out, a read billed as input: 15.30 twice, and
    // 0.30 + 3 + 15.
    assert_eq!(usd(&requests.dashboard(&ask(UsageRange::D7)).unwrap()), 48.9);
    let settings = requests.settings(None).unwrap();
    assert_eq!(settings["prices"][0]["model"], "acme-1");
    assert_eq!((settings["prices"][0]["contextTiers"].clone(), settings["prices"][0]["peakWindows"].clone()), (json!([]), json!([])));
}

/// What a node counted of its own thread's run on the harness's own
/// account: the provider's id for the request, its thread and its account.
fn native_run(msg: &str, at: Millis, thread: &ThreadId) -> ImportedUsage {
    ImportedUsage {
        thread: Some(thread.to_string()),
        account: Some("Claude Max".into()),
        project: Some("a-work-folder".into()),
        ..claude_import(&format!("msg:anthropic:{msg}"), at, 40)
    }
}

#[test]
fn a_threads_run_on_its_own_account_counts_under_the_thread_and_a_gateway_turn_counts_once() {
    let dir = Scratch::new("own-account");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let mut ids = IdGen::new();
    let (on_api, on_account, elsewhere): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
    // A turn through the gateway: its record, and the same request read
    // from the transcript again.
    let live = RequestRecord { thread: Some(on_api.clone()), ..opus(NOW - 60_000, "req_1", Some("msg_01")) };
    requests.write(std::slice::from_ref(&live), NOW);
    let mut again = imported_like(&live);
    again.thread = Some(on_api.to_string());
    // Two requests of a turn on the harness's own account, and one naming a
    // thread that is not the node's.
    let events = vec![again, native_run("msg_02", NOW - 30_000, &on_account), native_run("msg_03", NOW - 20_000, &on_account), native_run("msg_04", NOW - 10_000, &elsewhere)];
    let places = HashMap::from([
        (on_api.to_string(), Placed { role: "a-role".into(), project: "a-project".into() }),
        (on_account.to_string(), Placed { role: "a-role".into(), project: "a-project".into() }),
    ]);
    let frame = UsageFrame { epoch: "e1".into(), upto: 1, events, progress: vec![] };
    assert_eq!(requests.import_placed("nod_a", &frame, NOW, &places).unwrap(), 1);
    assert_eq!(requests.import_placed("nod_a", &frame, NOW, &places).unwrap(), 1, "a batch given again changes nothing");

    let conn = &requests.lock().conn;
    #[allow(clippy::type_complexity)]
    let rows: Vec<(String, Option<String>, String, String, Option<String>)> = conn
        .prepare(
            "SELECT e.dedupe_key, e.thread, p.name, r.name, a.name FROM usage_event e \
             JOIN usage_dim p ON p.id = e.project JOIN usage_dim r ON r.id = e.role LEFT JOIN usage_dim a ON a.id = e.account ORDER BY e.at_ms",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let (api, account, other) = (Some(on_api.to_string()), Some(on_account.to_string()), Some("Claude Max".to_owned()));
    assert_eq!(
        rows,
        vec![
            ("msg:anthropic:msg_01".into(), api, String::new(), String::new(), Some("an-account".into())),
            ("msg:anthropic:msg_02".into(), account.clone(), "a-project".into(), "a-role".into(), other.clone()),
            ("msg:anthropic:msg_03".into(), account, "a-project".into(), "a-role".into(), other.clone()),
            ("msg:anthropic:msg_04".into(), None, "a-work-folder".into(), String::new(), other),
        ],
        "the gateway's turn once, as the gateway kept it; the account's turns under their thread's project and role"
    );
    let rolled: i64 = conn.query_row("SELECT SUM(events) FROM usage_rollup_day", [], |row| row.get(0)).unwrap();
    assert_eq!(rolled, 4);
}

// ------------------------------------------- token efficiency fix 5

/// A request of `model` with these counts, ending at `at`, on a thread or
/// none, with the provider's id `msg` when given.
fn sized(at: Millis, id: &str, model: &str, input: u64, output: u64) -> RequestRecord {
    RequestRecord { id: id.into(), model: Some(model.into()), sizes: Sizes { input: Some(input), output: Some(output), ..Sizes::default() }, first_byte_ms: None, total_ms: 0, ..record(at, None) }
}

/// A Claude request on a thread, with a cache written: what the wake and
/// cache diagnostics read.
fn turn_on(at: Millis, id: &str, thread: &ThreadId, turn: &str) -> RequestRecord {
    RequestRecord {
        id: id.into(),
        thread: Some(thread.clone()),
        turn: Some(turn.into()),
        provider_msg_id: Some(format!("msg_{id}")),
        sizes: Sizes { input: Some(1_000), output: Some(1_000), cache_read: Some(0), cache_write: Some(1_000_000), ..Sizes::default() },
        first_byte_ms: None,
        total_ms: 0,
        model: Some("claude-opus-5-5".into()),
        format: None,
        ..record(at, None)
    }
}

fn sum_series(view: &Value, measure: &str) -> f64 {
    view["series"][measure].as_object().unwrap().values().flat_map(|v| v.as_array().unwrap().iter().map(|n| n.as_f64().unwrap())).sum()
}

fn breakdown_events(view: &Value, kind: &str) -> u64 {
    view["breakdown"][kind].as_array().unwrap().iter().map(|row| row[1].as_u64().unwrap()).sum()
}

#[test]
fn gpt_6_3_astra_and_its_effort_names_are_priced_and_never_asked_for() {
    let dir = Scratch::new("astra-63");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    // Prompts under the 272K threshold: the standard rate.
    requests.write(&[sized(NOW - HOUR_MS, "a1", "gpt-6.3-astra-ultra", 250_000, 0), sized(NOW - 2 * HOUR_MS, "a2", "openai/gpt-6.3-astra-persistent", 250_000, 0)], NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(view["unpricedModels"], json!([]), "{view}");
    assert_eq!(view["modelPricing"].as_array().unwrap().len(), 1, "one model, however spelt");
    assert_eq!((view["modelPricing"][0]["name"].as_str(), view["modelPricing"][0]["priceDetected"].as_bool()), (Some("gpt-6.3-astra"), Some(true)));
    assert_eq!(usd(&view), 4.0, "250K in at 8, twice");
    assert_eq!(view["tierCrossings"], json!([]));
    assert_eq!(view["priceBook"], "2026-12-21.3");
    assert_eq!(view["priceWarnings"], json!([]));
}

#[test]
fn gemini_helium_and_its_antigravity_effort_name_are_priced_with_their_cache_reads() {
    let dir = Scratch::new("helium");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let cached = |at: Millis, id: &str, model: &str, input: u64, output: u64, read: u64| RequestRecord {
        sizes: Sizes { input: Some(input), output: Some(output), cache_read: Some(read), ..Sizes::default() },
        ..sized(at, id, model, input, output)
    };
    requests.write(
        &[
            cached(NOW - HOUR_MS, "h1", "gemini-helium", 1_000_000, 100_000, 2_000_000),
            cached(NOW - 2 * HOUR_MS, "h2", "ag/gemini-helium-xhigh", 500_000, 200_000, 2_000_000),
        ],
        NOW,
    );
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(view["unpricedModels"], json!([]), "{view}");
    assert_eq!(view["priceWarnings"], json!([]));
    assert_eq!(view["modelPricing"].as_array().unwrap().len(), 1, "one model, however spelt");
    assert_eq!((view["modelPricing"][0]["name"].as_str(), view["modelPricing"][0]["priceDetected"].as_bool()), (Some("gemini-helium"), Some(true)));
    // 1.5M in at 1.5, 300K out at 7.5, 4M cache read at 0.075.
    assert_eq!(usd(&view), 4.8, "2.25 + 2.25 + 0.30");
    assert_eq!(view["categoryUsd"]["cacheRead"], json!(0.3));
    assert_eq!(view["tierCrossings"], json!([]));
    assert_eq!(view["priceBook"], "2026-12-21.3");
}

/// A request of `model` with a cache read, as the Muse, Antigravity and
/// GLM checks below send them.
fn cached(at: Millis, id: &str, model: &str, input: u64, output: u64, read: u64) -> RequestRecord {
    RequestRecord { sizes: Sizes { input: Some(input), output: Some(output), cache_read: Some(read), ..Sizes::default() }, ..sized(at, id, model, input, output) }
}

#[test]
fn the_neon_control_arm_muse_and_glm_5_3_are_priced_with_their_cache_reads() {
    let dir = Scratch::new("neon-c-muse-glm");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.write(
        &[
            cached(NOW - HOUR_MS, "c1", "gemini-4-neon-c", 1_000_000, 100_000, 2_000_000),
            cached(NOW - 2 * HOUR_MS, "c2", "muse-wonder-1.0-contributor", 1_000_000, 100_000, 1_000_000),
            cached(NOW - 3 * HOUR_MS, "c3", "muse-spark-1.3", 2_000_000, 1_000_000, 2_000_000),
            cached(NOW - 4 * HOUR_MS, "c4", "glm-5.3", 1_000_000, 500_000, 1_000_000),
        ],
        NOW,
    );
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(view["unpricedModels"], json!([]), "{view}");
    assert_eq!(view["priceWarnings"], json!([]));
    assert_eq!(view["totals"]["unpricedTokens"], 0);
    let names: Vec<&str> = view["modelPricing"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["gemini-4-neon-control", "glm-5.3", "muse-spark-1.3", "muse-wonder-1.0"], "kept under their own ids");
    assert!(view["modelPricing"].as_array().unwrap().iter().all(|m| m["priceDetected"] == true && m["priceSource"] == "bundled"), "{}", view["modelPricing"]);
    // Neon control: 3 + 1.50 + 0.30. Muse Wonder: 4 + 2 + 0.20. Muse Spark:
    // 2.50 + 4.25 + 0.30. GLM 5.3: 1.40 + 2.20 + 0.26.
    assert_eq!(usd(&view), 21.91);
    assert_eq!(view["categoryUsd"]["cacheRead"], json!(1.06));
    assert_eq!(view["tierCrossings"], json!([]));
    assert_eq!(view["priceBook"], "2026-12-21.3");
    assert_eq!(view["pricesAsOf"], "2026-12-21");
}

/// Usage kept under a harness's own spelling before the book knew it
/// (`gemini-4-neon-c`, Muse's `-contributor` ids, under the provider it was
/// then given) is priced by the new book as it stands, with no change to
/// the store. An alias kept beside the model it names, counted since, is
/// shown as written so the two are told apart; one alone is shown as its
/// model.
#[test]
fn usage_kept_under_an_alias_before_the_book_knew_it_is_priced_as_it_stands() {
    let dir = Scratch::new("alias-retro");
    {
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        requests.write(&[cached(NOW - HOUR_MS, "r1", "gemini-4-neon-c", 1_000_000, 100_000, 2_000_000), cached(NOW - 2 * HOUR_MS, "r2", "muse-wonder-1.0-contributor", 1_000_000, 100_000, 1_000_000)], NOW);
        // As a hub with the older book kept them: under the names as
        // written, and Muse's under the provider the harness named.
        let store = requests.lock();
        for (kind, kept, now) in [
            (pill_proto::usage::dim::MODEL, "gemini-4-neon-c", "gemini-4-neon-control"),
            (pill_proto::usage::dim::MODEL, "muse-wonder-1.0-contributor", "muse-wonder-1.0"),
            (pill_proto::usage::dim::PROVIDER, "muse", "meta"),
        ] {
            let n = store.conn.execute("UPDATE usage_dim SET name = ?1 WHERE kind = ?2 AND name = ?3", params![kept, kind, now]).unwrap();
            assert_eq!(n, 1, "{now}");
        }
    }
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    // Counted since, under the model the alias names.
    requests.write(&[cached(NOW - 3 * HOUR_MS, "r3", "gemini-4-neon-control", 1_000_000, 0, 0)], NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(view["unpricedModels"], json!([]), "{view}");
    assert_eq!(view["priceWarnings"], json!([]));
    assert_eq!(view["totals"]["unpricedTokens"], 0);
    let pricing = view["modelPricing"].as_array().unwrap();
    let names: Vec<&str> = pricing.iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["gemini-4-neon-c", "gemini-4-neon-control", "muse-wonder-1.0-contributor"], "the store is as it was");
    assert!(pricing.iter().all(|m| m["priceDetected"] == true && m["priceSource"] == "bundled" && m["estimatedAs"].is_null()), "{pricing:?}");
    // 3 + 1.50 + 0.30, 4 + 2 + 0.20, and 3.
    assert_eq!(usd(&view), 14.0);
    assert_eq!(view["categoryUsd"]["cacheRead"], json!(0.5));
    let providers: HashMap<u64, &str> = view["dims"]["providers"].as_array().unwrap().iter().map(|p| (p[0].as_u64().unwrap(), p[1].as_str().unwrap())).collect();
    let shown: Vec<(&str, &str, &str)> = view["dims"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m[1].as_str().unwrap(), m[2].as_str().unwrap(), m[3].as_u64().and_then(|p| providers.get(&p).copied()).unwrap_or("?")))
        .collect();
    // Beside its model: told apart. Alone: shown as its model, under the
    // provider it was kept with.
    assert!(shown.contains(&("gemini-4-neon-c", "gemini-4-neon-c", "google")), "{shown:?}");
    assert!(shown.contains(&("gemini-4-neon-control", "Gemini 4 Neon Control", "google")), "{shown:?}");
    assert!(shown.contains(&("muse-wonder-1.0-contributor", "Muse Wonder 1.0", "muse")), "{shown:?}");
}

#[test]
fn an_inverted_own_price_is_warned_of_and_kept() {
    let dir = Scratch::new("neon-control");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.write(&[sized(NOW - HOUR_MS, "n1", "gemini-4-neon-control", 1_000_000, 0), sized(NOW - HOUR_MS, "n2", "gemini-4-neon", 1_000_000, 0)], NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!(view["unpricedModels"], json!([]), "bundled now");
    assert_eq!(view["priceWarnings"], json!([]));
    assert_eq!(usd(&view), 6.0);
    // The override the live store held: no cache read of its own, both
    // writes at 0.15, a twentieth of the input.
    let change = |read: Option<f64>| UsageChange::Price {
        model: "gemini-4-neon-control".into(),
        tier: 0,
        from: "2026-01-01".into(),
        usd_in: 3.0,
        usd_out: 15.0,
        usd_cache_read: read,
        usd_write_short: Some(0.15),
        usd_write_long: Some(0.15),
        tier_over: None,
        context_tiers: Vec::new(),
        peak_windows: Vec::new(),
    };
    requests.settings(Some(&change(None))).unwrap();
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    let warnings = view["priceWarnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{view}");
    assert_eq!((warnings[0]["name"].as_str(), warnings[0]["source"].as_str()), (Some("gemini-4-neon-control"), Some("own")));
    assert_eq!(warnings[0]["warnings"], json!(["cache_write_short_below_input", "cache_write_long_below_input"]));
    // A cache read set above the input and the writes too.
    let before = requests.settings(Some(&change(Some(3.5)))).unwrap();
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    let warnings = view["priceWarnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{view}");
    assert_eq!(warnings[0]["name"], "gemini-4-neon-control");
    assert_eq!(warnings[0]["source"], "own");
    assert_eq!(
        warnings[0]["warnings"],
        json!(["cache_read_exceeds_input", "cache_read_exceeds_write_short", "cache_read_exceeds_write_long", "cache_write_short_below_input", "cache_write_long_below_input"])
    );
    // Told, never changed: the setting reads back as it was put.
    let after = requests.settings(None).unwrap();
    assert_eq!(before["prices"], after["prices"]);
    assert_eq!(after["prices"][0]["usdCacheRead"], 3.5);
    assert_eq!(after["prices"][0]["usdWriteShort"], 0.15);
    // Its own model's warning only: Gemini 4 Neon is sound.
    assert!(warnings.iter().all(|w| w["name"] != "gemini-4-neon"));
}

#[test]
fn usage_above_a_context_threshold_is_told_with_what_the_cliff_cost() {
    let dir = Scratch::new("crossings");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.write(
        &[
            // Haiku 5.5 above 100K: 0.50 in against 0.10, five times.
            sized(NOW - HOUR_MS, "h1", "claude-haiku-5-5", 1_000_000, 0),
            sized(NOW - HOUR_MS, "h2", "claude-haiku-5-5", 1_000_000, 0),
            // Below it: no crossing.
            sized(NOW - HOUR_MS, "h3", "claude-haiku-5-5", 50_000, 0),
            // GPT-6.3 Astra above 272K: 16 in against 8, twice.
            sized(NOW - 2 * HOUR_MS, "x1", "gpt-6.3-astra", 1_000_000, 0),
            // Opus 5.5 has no long-context price.
            sized(NOW - 2 * HOUR_MS, "o1", "claude-opus-5-5", 1_000_000, 0),
        ],
        NOW,
    );
    let check = |crossings: &Value| {
        let rows = crossings.as_array().unwrap();
        assert_eq!(rows.len(), 2, "{crossings}");
        let (astra, haiku) = (&rows[0], &rows[1]);
        assert_eq!((astra["name"].as_str(), astra["thresholdTokens"].as_u64(), astra["events"].as_u64(), astra["tokens"].as_u64()), (Some("gpt-6.3-astra"), Some(272_000), Some(1), Some(1_000_000)));
        assert_eq!((astra["usd"].as_f64(), astra["baselineUsd"].as_f64(), astra["cliffExtraUsd"].as_f64(), astra["multiplier"].as_f64()), (Some(16.0), Some(8.0), Some(8.0), Some(2.0)));
        assert_eq!((haiku["name"].as_str(), haiku["thresholdTokens"].as_u64(), haiku["events"].as_u64(), haiku["tokens"].as_u64()), (Some("claude-haiku-5-5"), Some(100_000), Some(2), Some(2_000_000)));
        assert_eq!((haiku["usd"].as_f64(), haiku["baselineUsd"].as_f64(), haiku["cliffExtraUsd"].as_f64(), haiku["multiplier"].as_f64()), (Some(1.0), Some(0.2), Some(0.8), Some(5.0)));
    };
    for range in [UsageRange::H24, UsageRange::D7, UsageRange::D30, UsageRange::All] {
        check(&requests.dashboard(&ask(range)).unwrap()["tierCrossings"]);
    }
    // In another zone, from the hours.
    check(&requests.dashboard(&Ask { tz: Some("Asia/Dubai".into()), ..ask(UsageRange::D7) }).unwrap()["tierCrossings"]);
    // And over a frozen window of the events.
    let diag = requests.diagnostics(&DiagnosticsAsk { from: NOW - DAY_MS, to: NOW, filter: UsageFilter::default() }).unwrap();
    check(&diag["tierCrossings"]);
    // Filtered to one model.
    let only = Ask { filter: UsageFilter { include: UsageSets { models: vec!["claude-haiku-5-5".into()], ..UsageSets::default() }, ..UsageFilter::default() }, ..ask(UsageRange::D7) };
    let view = requests.dashboard(&only).unwrap();
    assert_eq!(view["tierCrossings"].as_array().unwrap().len(), 1);
}

#[test]
fn the_24_hours_are_whole_hours_with_the_sliding_day_reconciled_against_them() {
    let dir = Scratch::new("h24");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    // NOW is a whole hour; the dashboard is read half past it.
    let now = NOW + 30 * 60_000;
    let first_hour = NOW - 23 * HOUR_MS;
    requests.write(
        &[
            // In the first hour shown and in the sliding day.
            sized(first_hour + 40 * 60_000, "s1", "claude-opus-5-5", 1_000_000, 0),
            // Before the first hour shown, in the sliding day.
            sized(first_hour - 10 * 60_000, "s2", "claude-opus-5-5", 2_000_000, 0),
            // In the hour now.
            sized(NOW + 10 * 60_000, "s3", "claude-opus-5-5", 1_000_000, 0),
            // Before both.
            sized(first_hour - 40 * 60_000, "s4", "claude-opus-5-5", 1_000_000, 0),
        ],
        now,
    );
    let h24 = Ask { now, ..ask(UsageRange::H24) };
    let view = requests.dashboard(&h24).unwrap();
    let range = &view["range"];
    assert_eq!((range["buckets"].as_u64(), range["partialLast"].as_bool(), range["grain"].as_str()), (Some(24), Some(true), Some("hour")));
    assert_eq!((range["from"].as_i64(), range["to"].as_i64()), (Some(first_hour), Some(NOW + HOUR_MS)));
    assert_eq!((range["effectiveFrom"].as_i64(), range["effectiveTo"].as_i64(), range["elapsedMs"].as_i64()), (Some(first_hour), Some(now), Some(now - first_hour)));
    assert_eq!((range["alignment"].as_str(), range["exact"].as_bool()), (Some("hour_buckets"), Some(false)));
    // The headline, the bars and the breakdowns say the same.
    let totals = &view["totals"];
    assert_eq!(totals["events"].as_u64(), Some(2));
    assert_eq!(breakdown_events(&view, "model"), 2);
    assert_eq!(breakdown_events(&view, "harness"), 2);
    assert_eq!(sum_series(&view, "tokens") as u64, totals["input"].as_u64().unwrap());
    assert!((sum_series(&view, "usd") - usd(&view)).abs() < 0.011, "{view}");
    assert_eq!(usd(&view), 8.0);
    // The sliding day: s1, s2 and s3, so one more event and 8 more.
    let sliding = &range["sliding24h"];
    assert_eq!((sliding["from"].as_i64(), sliding["to"].as_i64(), sliding["complete"].as_bool()), (Some(now - DAY_MS), Some(now), Some(true)));
    assert_eq!((sliding["events"].as_u64(), sliding["tokens"].as_u64(), sliding["usd"].as_f64()), (Some(3), Some(4_000_000), Some(16.0)));
    assert_eq!((sliding["driftEvents"].as_i64(), sliding["driftUsd"].as_f64()), (Some(-1), Some(-8.0)));
    // The same ask: the same reply. A later instant in the same hour: the
    // sliding day and elapsed time follow it.
    assert!(Arc::ptr_eq(&view, &requests.dashboard(&h24).unwrap()));
    let later = requests.dashboard(&Ask { now: now + 25 * 60_000, ..h24.clone() }).unwrap();
    assert!(!Arc::ptr_eq(&view, &later));
    assert_eq!(later["range"]["effectiveTo"].as_i64(), Some(now + 25 * 60_000));
    assert_eq!(later["range"]["sliding24h"]["events"].as_u64(), Some(2), "s2 has slid out");
    assert_eq!(later["range"]["sliding24h"]["driftEvents"].as_i64(), Some(0));
    assert_eq!(later["totals"], view["totals"], "the hours shown are the same");
    // Other ranges carry no sliding day; a past custom window's elapsed
    // time is the whole of it.
    let d7 = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    assert_eq!((d7["range"]["sliding24h"].clone(), d7["range"]["alignment"].as_str(), d7["range"]["exact"].as_bool()), (Value::Null, Some("day_buckets"), Some(false)));
    assert_eq!(d7["range"]["effectiveTo"].as_i64(), Some(NOW));
}

#[test]
fn a_custom_window_off_the_hour_is_read_to_the_millisecond() {
    let dir = Scratch::new("exact-custom");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let start = NOW - 2 * HOUR_MS;
    requests.write(
        &[
            sized(start + 5 * 60_000, "c1", "claude-opus-5-5", 1_000_000, 0),
            sized(start + 20 * 60_000, "c2", "claude-opus-5-5", 2_000_000, 0),
            sized(NOW - 20 * 60_000, "c3", "claude-opus-5-5", 3_000_000, 0),
            sized(NOW - 10 * 60_000, "c4", "claude-opus-5-5", 4_000_000, 0),
            // In the span just before the first window.
            sized(start - 30 * 60_000, "c0", "claude-opus-5-5", 5_000_000, 0),
        ],
        NOW,
    );
    let custom = |from: i64, to: i64| requests.dashboard(&ask(UsageRange::Custom { from, to })).unwrap();
    // 02:15 to 09:45 before NOW: c2 and c3 only, though their hours hold c1
    // and c4 too.
    let (from, to) = (start + 15 * 60_000, NOW - 15 * 60_000);
    let exact = custom(from, to);
    let range = &exact["range"];
    assert_eq!((range["alignment"].as_str(), range["exact"].as_bool(), range["grain"].as_str(), range["buckets"].as_u64()), (Some("exact_events"), Some(true), Some("hour"), Some(2)));
    assert_eq!((range["effectiveFrom"].as_i64(), range["effectiveTo"].as_i64(), range["elapsedMs"].as_i64()), (Some(from), Some(to), Some(to - from)));
    assert_ne!(range["from"].as_i64(), Some(from), "the buckets begin on the hour; the window where it was asked");
    assert_eq!((exact["totals"]["events"].as_u64(), exact["totals"]["input"].as_u64()), (Some(2), Some(5_000_000)));
    assert_eq!(breakdown_events(&exact, "model"), 2);
    assert_eq!(sum_series(&exact, "tokens") as u64, 5_000_000);
    assert_eq!(exact["series"]["tokens"].as_object().unwrap().values().next().unwrap(), &json!([2_000_000, 3_000_000]), "each in its hour");
    assert_eq!(exact["tzApprox"], false);
    // The span before it, exactly: c0 and c1, never c2.
    assert_eq!(exact["prior"]["events"].as_u64(), Some(2));
    assert_eq!(exact["prior"]["tokens"].as_u64(), Some(6_000_000));
    // The same hours, other minutes: another reply, never the one kept.
    let wider = custom(start + 60_000, NOW - 60_000);
    assert_eq!(wider["totals"]["events"].as_u64(), Some(4));
    assert_eq!(wider["range"]["first"], exact["range"]["first"]);
    // Whole hours: from the hours, and exact as asked.
    let hours = custom(start, NOW);
    assert_eq!((hours["range"]["alignment"].as_str(), hours["range"]["exact"].as_bool(), hours["totals"]["events"].as_u64()), (Some("hour_buckets"), Some(true), Some(4)));
    // Older than the events kept: from the hours, and not exact.
    requests.cut(NOW + 90 * DAY_MS - HOUR_MS);
    let cut = custom(from, to);
    assert_eq!((cut["range"]["alignment"].as_str(), cut["range"]["exact"].as_bool(), cut["totals"]["events"].as_u64()), (Some("hour_buckets"), Some(false), Some(4)));
}

#[test]
fn a_custom_window_not_yet_begun_ends_where_it_begins() {
    let dir = Scratch::new("future-custom");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.write(&[sized(NOW - HOUR_MS, "p1", "claude-opus-5-5", 1_000_000, 0)], NOW);
    // The reply's range, held to its own sums: never ending before it
    // begins, and as long as the time elapsed in it.
    let range = |from: i64, to: i64| {
        let view = requests.dashboard(&ask(UsageRange::Custom { from, to })).unwrap();
        let range = view["range"].clone();
        let (start, end, elapsed) = (range["effectiveFrom"].as_i64().unwrap(), range["effectiveTo"].as_i64().unwrap(), range["elapsedMs"].as_i64().unwrap());
        assert!(end >= start, "{range}");
        assert_eq!(end - start, elapsed, "{range}");
        range
    };
    let not_begun = |range: &Value, start: i64| {
        assert!(start > NOW, "{range}");
        assert_eq!((range["effectiveFrom"].as_i64(), range["effectiveTo"].as_i64(), range["elapsedMs"].as_i64()), (Some(start), Some(start), Some(0)), "{range}");
    };
    // Whole hours, 72 or fewer: the hour buckets, exact as asked.
    let (from, to) = (NOW + 2 * HOUR_MS, NOW + 5 * HOUR_MS);
    let hours = range(from, to);
    assert_eq!((hours["alignment"].as_str(), hours["exact"].as_bool(), hours["from"].as_i64()), (Some("hour_buckets"), Some(true), Some(from)));
    not_begun(&hours, from);
    // Past 72 hours: the day buckets, from the day the window begins on.
    let days = range(NOW + 2 * DAY_MS + 7 * HOUR_MS, NOW + 12 * DAY_MS);
    assert_eq!((days["alignment"].as_str(), days["exact"].as_bool()), (Some("day_buckets"), Some(false)));
    not_begun(&days, days["from"].as_i64().unwrap());
    // Past the hours kept: the week buckets.
    let weeks = range(NOW + 30 * DAY_MS, NOW + 30 * DAY_MS + (super::read::HOUR_KEEP_DAYS + 10) * DAY_MS);
    assert_eq!((weeks["alignment"].as_str(), weeks["exact"].as_bool()), (Some("week_buckets"), Some(false)));
    not_begun(&weeks, weeks["from"].as_i64().unwrap());
    // Off the hour: from the events, at the instant asked.
    let (from, to) = (NOW + HOUR_MS + 15 * 60_000, NOW + 2 * HOUR_MS + 45 * 60_000);
    let minutes = range(from, to);
    assert_eq!((minutes["alignment"].as_str(), minutes["exact"].as_bool()), (Some("exact_events"), Some(true)));
    not_begun(&minutes, from);
    // Begun and not over: from its first bucket to now.
    let straddling = range(NOW - 3 * DAY_MS - 5 * HOUR_MS, NOW + 4 * DAY_MS);
    let start = straddling["from"].as_i64().unwrap();
    assert_eq!(straddling["alignment"].as_str(), Some("day_buckets"));
    assert!(start < NOW, "{straddling}");
    assert_eq!((straddling["effectiveFrom"].as_i64(), straddling["effectiveTo"].as_i64(), straddling["elapsedMs"].as_i64()), (Some(start), Some(NOW), Some(NOW - start)));
    // Over: the whole of its buckets.
    let past = range(NOW - 10 * DAY_MS, NOW - 2 * DAY_MS);
    let (start, end) = (past["from"].as_i64().unwrap(), past["to"].as_i64().unwrap());
    assert_eq!(past["alignment"].as_str(), Some("day_buckets"));
    assert!(end < NOW, "{past}");
    assert_eq!((past["effectiveFrom"].as_i64(), past["effectiveTo"].as_i64(), past["elapsedMs"].as_i64()), (Some(start), Some(end), Some(end - start)));
    // Begun this instant: nothing elapsed yet.
    let begun = range(NOW, NOW + 3 * HOUR_MS);
    assert_eq!((begun["alignment"].as_str(), begun["exact"].as_bool()), (Some("hour_buckets"), Some(true)));
    assert_eq!((begun["effectiveFrom"].as_i64(), begun["effectiveTo"].as_i64(), begun["elapsedMs"].as_i64()), (Some(NOW), Some(NOW), Some(0)));
}

/// What `usage_event` and its indexes are, by name.
fn event_shape(conn: &Connection) -> (Vec<String>, Vec<String>) {
    let columns = conn.prepare("SELECT name FROM pragma_table_info('usage_event')").unwrap().query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    let indexes = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'usage_event' AND sql IS NOT NULL ORDER BY name").unwrap().query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    (columns, indexes)
}

fn has_diagnostics(conn: &Connection) {
    let (columns, indexes) = event_shape(conn);
    for (column, _) in schema::DIAGNOSTIC_COLUMNS {
        assert_eq!(columns.iter().filter(|c| *c == column).count(), 1, "{column} in {columns:?}");
    }
    for index in ["usage_event_thread_at", "usage_event_message_id", "usage_event_project_at", "usage_event_project_thread_at"] {
        assert!(indexes.contains(&index.to_owned()), "{index} in {indexes:?}");
    }
    let plan: String = conn
        .query_row("EXPLAIN QUERY PLAN SELECT MAX(at_ms) FROM usage_event WHERE thread = ?1 AND at_ms <= ?2", params!["thr_x", 1], |row| row.get(3))
        .unwrap();
    assert!(plan.contains("usage_event_thread_at"), "{plan}");
    // The successor `ingest::mend_next_gap` reads: every step of its plan,
    // so a sort after the seek cannot hide past the first row.
    let steps: Vec<String> = conn
        .prepare("EXPLAIN QUERY PLAN SELECT id, at_ms, prev_gap_ms FROM usage_event WHERE thread = ?1 AND at_ms > ?2 ORDER BY at_ms ASC, id ASC LIMIT 1")
        .unwrap()
        .query_map(params!["thr_x", 1], |row| row.get(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let plan = steps.join("\n");
    // A seek of the index, never a scan of it.
    assert!(plan.contains("SEARCH usage_event USING INDEX usage_event_thread_at"), "{plan}");
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}

#[test]
fn a_store_from_step_five_gains_the_diagnostics_once() {
    let dir = Scratch::new("step-six");
    let mut ids = IdGen::new();
    let thread: ThreadId = ids.id(1);
    {
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        requests.write(&[turn_on(NOW - HOUR_MS, "m1", &thread, "t1")], NOW);
        let store = requests.lock();
        let mut back = String::from("DROP INDEX usage_event_thread_at; DROP INDEX usage_event_message_id;");
        for (column, _) in schema::DIAGNOSTIC_COLUMNS {
            back.push_str(&format!("ALTER TABLE usage_event DROP COLUMN {column};"));
        }
        back.push_str("PRAGMA user_version = 5;");
        store.conn.execute_batch(&back).unwrap();
        assert!(event_shape(&store.conn).0.iter().all(|c| c != "wake_cause"));
    }
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    {
        let store = requests.lock();
        assert_eq!(count(&store.conn, "PRAGMA user_version"), schema::VERSION);
        assert_eq!(schema::VERSION, 7);
        has_diagnostics(&store.conn);
        assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM usage_event WHERE message_id IS NULL AND prev_gap_ms IS NULL"), 1, "an old event says nothing");
    }
    // A new request on the thread takes its gap from the old one.
    requests.write(&[turn_on(NOW - HOUR_MS + 45_000, "m2", &thread, "t1")], NOW);
    assert_eq!(count(&requests.lock().conn, "SELECT prev_gap_ms FROM usage_event WHERE message_id = 'msg_m2'"), 45_000);
    drop(requests);
    // Taken back to step 4 with every column there (a build rolled back and
    // forward again): opened again, nothing is added twice.
    {
        let conn = Connection::open(dir.db()).unwrap();
        conn.execute_batch("PRAGMA user_version = 4;").unwrap();
    }
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let store = requests.lock();
    assert_eq!(count(&store.conn, "PRAGMA user_version"), 7);
    has_diagnostics(&store.conn);
    assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM usage_event"), 2);
}

#[test]
fn a_store_from_step_four_without_either_steps_columns_is_taken_to_the_newest() {
    let dir = Scratch::new("step-four-six");
    {
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        requests.write(&acme_week(), NOW);
        let store = requests.lock();
        let mut back = String::from("DROP INDEX usage_event_thread_at; DROP INDEX usage_event_message_id; ALTER TABLE usage_price DROP COLUMN context_tiers; ALTER TABLE usage_price DROP COLUMN peak_windows;");
        for (column, _) in schema::DIAGNOSTIC_COLUMNS {
            back.push_str(&format!("ALTER TABLE usage_event DROP COLUMN {column};"));
        }
        back.push_str("PRAGMA user_version = 4;");
        store.conn.execute_batch(&back).unwrap();
    }
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let store = requests.lock();
    assert_eq!(count(&store.conn, "PRAGMA user_version"), 7);
    has_diagnostics(&store.conn);
    assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM pragma_table_info('usage_price') WHERE name IN ('context_tiers', 'peak_windows')"), 2);
    assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM usage_event"), 3);
}

/// Step 7 indexes the events a store already has, changing none; taken
/// back a step with the indexes there, or one of them, (a build rolled back and forward
/// again), it is opened again as it is.
#[test]
fn a_store_from_step_six_gains_the_indexes_by_project_once() {
    let dir = Scratch::new("step-seven");
    let before = {
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        requests.write(&acme_week(), NOW);
        let store = requests.lock();
        store.conn.execute_batch("DROP INDEX usage_event_project_at; DROP INDEX usage_event_project_thread_at; PRAGMA user_version = 6;").unwrap();
        assert!(event_shape(&store.conn).1.iter().all(|index| !index.starts_with("usage_event_project")));
        permanent(&store.conn)
    };
    for back in ["PRAGMA user_version = 6;", "DROP INDEX usage_event_project_thread_at; PRAGMA user_version = 6;", "DROP INDEX usage_event_project_at; PRAGMA user_version = 5;", ""] {
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        let store = requests.lock();
        assert_eq!(count(&store.conn, "PRAGMA user_version"), schema::VERSION);
        has_diagnostics(&store.conn);
        assert_eq!(count(&store.conn, "SELECT COUNT(*) FROM usage_event"), 3);
        assert_eq!(permanent(&store.conn), before);
        store.conn.execute_batch(back).unwrap();
    }
}

#[test]
fn each_request_on_a_thread_knows_how_long_after_the_last_it_came() {
    let dir = Scratch::new("gaps");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let mut ids = IdGen::new();
    let (one, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
    let t0 = NOW - 2 * HOUR_MS;
    requests.write(&[turn_on(t0, "g1", &one, "t1"), turn_on(t0 + 10_000, "g2", &one, "t1"), turn_on(t0 + 5_000, "h1", &other, "u1")], NOW);
    requests.write(&[turn_on(t0 + 10 * 60_000, "g3", &one, "t2")], NOW);
    // Read again later than it came: a request older than the thread's
    // newest takes its gap from the one before it.
    requests.write(&[turn_on(t0 + 4_000, "g0", &one, "t1")], NOW);
    // No thread: no gap.
    requests.write(&[sized(t0 + 20_000, "n1", "claude-opus-5-5", 10, 10)], NOW);
    let conn = &requests.lock().conn;
    let gap = |msg: &str| -> Option<i64> { conn.query_row("SELECT prev_gap_ms FROM usage_event WHERE message_id = ?1", [msg], |row| row.get(0)).unwrap() };
    // g0 came between g1 and g2: g2's gap is now to g0.
    assert_eq!((gap("msg_g1"), gap("msg_g2"), gap("msg_g3"), gap("msg_h1"), gap("msg_g0")), (None, Some(6_000), Some(590_000), None, Some(4_000)));
    let none: Option<i64> = conn.query_row("SELECT prev_gap_ms FROM usage_event WHERE dedupe_key = 'gw:n1'", [], |row| row.get(0)).unwrap();
    assert_eq!(none, None);
}

#[test]
fn a_threads_requests_in_any_order_come_to_the_gaps_of_their_order_in_time() {
    let dir = Scratch::new("gaps-reversed");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let mut ids = IdGen::new();
    let (forward, backward, scattered): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
    let t0 = NOW - 2 * HOUR_MS;
    let at = [t0, t0 + 20_000, t0 + 2 * 60_000, t0 + 70 * 60_000];
    let turns = |thread: &ThreadId, tag: &str, order: [usize; 4]| -> Vec<RequestRecord> { order.iter().map(|&n| turn_on(at[n], &format!("{tag}{n}"), thread, "t1")).collect() };
    // One batch in time order, one newest first, and one a request at a
    // time out of order.
    requests.write(&turns(&forward, "f", [0, 1, 2, 3]), NOW);
    requests.write(&turns(&backward, "b", [3, 2, 1, 0]), NOW);
    for record in turns(&scattered, "s", [2, 0, 3, 1]) {
        requests.write(&[record], NOW);
    }
    let conn = &requests.lock().conn;
    let gaps = |tag: &str| -> Vec<Option<i64>> {
        (0..4).map(|n| conn.query_row("SELECT prev_gap_ms FROM usage_event WHERE message_id = ?1", [format!("msg_{tag}{n}")], |row| row.get(0)).unwrap()).collect()
    };
    let want = vec![None, Some(20_000), Some(100_000), Some(68 * 60_000)];
    assert_eq!(gaps("f"), want);
    assert_eq!(gaps("b"), want);
    assert_eq!(gaps("s"), want);
}

#[test]
fn a_gap_given_is_kept_and_never_below_nothing() {
    let dir = Scratch::new("gap-given");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let mut store = requests.lock();
    let Store { conn, ingest, .. } = &mut *store;
    let tx = conn.transaction().unwrap();
    let event = |key: &str, gap: Option<i64>| Event {
        key: key.into(),
        at_ms: NOW,
        source: ingest::FROM_IMPORT,
        model_raw: Some("claude-opus-5-5".into()),
        harness: "claude-code".into(),
        thread: Some("thr_given".into()),
        tokens: Tokens { input: 1, output: 1, ..Tokens::default() },
        prev_gap_ms: gap,
        wake_cause: Some(ingest::WakeCause::CheckIn),
        router: ingest::RouterDiagnostics { cache_cohort: Some("c1_not-a-cohort".into()), transport: Some(ingest::RouterTransport::Api), ..Default::default() },
        ..Event::default()
    };
    ingest::put(&tx, ingest, &event("imp:a", Some(-5))).unwrap();
    ingest::put(&tx, ingest, &event("imp:b", Some(1_234))).unwrap();
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Option<i64>, Option<String>, Option<String>, Option<String>)> = tx
        .prepare("SELECT prev_gap_ms, wake_cause, cache_cohort, transport FROM usage_event ORDER BY dedupe_key")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows[0], (Some(0), Some("check_in".into()), None, Some("api".into())), "a cohort of no known shape is never kept");
    assert_eq!(rows[1].0, Some(1_234));
}

#[test]
fn the_routers_headers_are_kept_only_in_their_shapes() {
    use ingest::{PrevPrefixMatch, RouteSwitchReason, RouterDiagnostics, RouterTransport};
    let headers = [
        ("X-Pill-Router-Cache-Cohort", "c1_0123456789abcdef"),
        ("x-pill-router-route-switch-reason", "FAILOVER_BUSY"),
        ("X-PILL-ROUTER-TRANSPORT", " http_oauth "),
        ("x-pill-router-prefix-hash", "p1_fedcba9876543210"),
        ("x-pill-router-breakpoint-hashes", "b1:system:5m:0123456789ab, not one, auto:1h:00ff00ff00ff, b1:tools:1h:abcdefabcdef,b1:Tools:1h:abcdefabcdef,auto:5m:short"),
        ("x_pill_router_prev_prefix_match", "mutated"),
        // Not one of the six: the id comes with the request.
        ("x-pill-router-message-id", "msg_01ABCdef"),
        ("authorization", "Bearer sk-secret"),
        ("x-pill-router-prompt", "the whole prompt"),
    ];
    let d = RouterDiagnostics::from_headers(&headers);
    assert_eq!(
        d,
        RouterDiagnostics {
            message_id: None,
            cache_cohort: Some("c1_0123456789abcdef".into()),
            route_switch_reason: Some(RouteSwitchReason::FailoverBusy),
            transport: Some(RouterTransport::HttpOauth),
            prefix_hash: Some("p1_fedcba9876543210".into()),
            breakpoint_hashes: Some("b1:system:5m:0123456789ab,auto:1h:00ff00ff00ff,b1:tools:1h:abcdefabcdef".into()),
            prev_prefix_match: Some(PrevPrefixMatch::Mutated),
            speed: None,
        }
    );
    assert_eq!(RouteSwitchReason::FailoverBusy.category(), "switched");
    assert_eq!((RouteSwitchReason::StickyWaitHit.category(), RouteSwitchReason::NoSession.category(), RouteSwitchReason::ColdRotation.category()), ("sticky", "initial", "switched"));
    assert_eq!(RouteSwitchReason::ALL.len(), 13);
    // The speed a request ran at, and why it ran slower than asked.
    let slowed = RouterDiagnostics::from_headers(&[("x-pill-router-speed", "Standard"), ("x-pill-router-route-switch-reason", "speed_downgraded")]);
    assert_eq!((slowed.speed.as_deref(), slowed.route_switch_reason), (Some("standard"), Some(RouteSwitchReason::SpeedDowngraded)));
    assert_eq!(RouterDiagnostics::from_headers(&[("x-pill-router-speed", "priority")]).speed, None, "a request word is never said back");
    // Anything else: dropped, never kept as text.
    let long_id = "m".repeat(129);
    let many = (0..20).map(|n| format!("b1:loc{n}:5m:0123456789ab")).collect::<Vec<_>>().join(",");
    let bad = [
        ("x-pill-router-cache-cohort", "c1_0123456789ABCDEF"),
        ("x-pill-router-route-switch-reason", "sticky"),
        ("x-pill-router-transport", "carrier-pigeon"),
        ("x-pill-router-prefix-hash", "p1_0123"),
        ("x-pill-router-breakpoint-hashes", "summarise my secret plan, b1:x:y:zz"),
        ("x-pill-router-prev-prefix-match", "partly"),
        ("x-pill-router-message-id", "hello world"),
    ];
    assert_eq!(RouterDiagnostics::from_headers(&bad), RouterDiagnostics::default());
    assert_eq!(ingest::valid_message_id(&long_id), None);
    assert_eq!(ingest::valid_message_id(&long_id[..128]).as_deref(), Some(&long_id[..128]));
    assert_eq!(RouterDiagnostics::from_headers(&[("x-pill-router-breakpoint-hashes", "auto:1h:0123456789ab:extra, b1:a:b:0123456789a, auto::0123456789ab")]).breakpoint_hashes, None);
    assert_eq!(RouterDiagnostics::from_headers(&[("x-pill-router-cache-cohort", "please remember my password is hunter2")]).cache_cohort, None);
    let kept = RouterDiagnostics::from_headers(&[("x-pill-router-breakpoint-hashes", many.as_str())]).breakpoint_hashes.unwrap();
    assert_eq!(kept.split(',').count(), 16);
    assert!(kept.len() <= 512);
    // The first good value of each wins.
    let first = RouterDiagnostics::from_headers(&[("x-pill-router-transport", "acp"), ("x-pill-router-transport", "api")]);
    assert_eq!(first.transport, Some(RouterTransport::Acp));
}

#[test]
fn a_routers_cache_recent_row_goes_through_the_same_checks_as_its_headers() {
    use ingest::{RouteSwitchReason, RouterDiagnostics, RouterFields, RouterTransport};
    let rows: Vec<RouterFields> = serde_json::from_value(json!([
        { "message_id": "msg:anthropic:msg_r1", "cache_cohort": "c1_0123456789abcdef", "route_switch_reason": "sticky_hit", "transport": "acp",
          "prefix_hash": "p1_0123456789abcdef", "breakpoint_hashes": ["b1:system:5m:0123456789ab", "auto:1h:0123456789ab", "my prompt"], "prev_prefix_match": "shrunk",
          "cache_write_5m_tokens": 1200, "cache_write_1h_tokens": 0, "added_later": true },
        { "message_id": "msg_r2", "cache_cohort": "not a cohort", "route_switch_reason": "teleported", "breakpoint_hashes": "auto:5m:abcdefabcdef" },
        { "message_id": "two words" },
    ]))
    .unwrap();
    let d: Vec<RouterDiagnostics> = rows.iter().map(RouterDiagnostics::from_fields).collect();
    assert_eq!(d[0].message_id.as_deref(), Some("msg_r1"), "an imported event's key brought to its id");
    assert_eq!((d[0].route_switch_reason, d[0].transport), (Some(RouteSwitchReason::StickyHit), Some(RouterTransport::Acp)));
    assert_eq!(d[0].breakpoint_hashes.as_deref(), Some("b1:system:5m:0123456789ab,auto:1h:0123456789ab"));
    assert_eq!((d[1].message_id.as_deref(), d[1].cache_cohort.clone(), d[1].route_switch_reason, d[1].breakpoint_hashes.as_deref()), (Some("msg_r2"), None, None, Some("auto:5m:abcdefabcdef")));
    assert_eq!(d[2], RouterDiagnostics::default());
    // The same checks as the headers give the same values.
    let headers = RouterDiagnostics::from_headers(&[
        ("x-pill-router-cache-cohort", "c1_0123456789abcdef"),
        ("x-pill-router-route-switch-reason", "sticky_hit"),
        ("x-pill-router-transport", "acp"),
        ("x-pill-router-prefix-hash", "p1_0123456789abcdef"),
        ("x-pill-router-breakpoint-hashes", "b1:system:5m:0123456789ab,auto:1h:0123456789ab,my prompt"),
        ("x-pill-router-prev-prefix-match", "shrunk"),
    ]);
    assert_eq!(RouterDiagnostics { message_id: None, ..d[0].clone() }, headers);
    // Attached by the id each row carries, to a gateway event and an
    // imported one.
    let dir = Scratch::new("cache-recent");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let mut ids = IdGen::new();
    let thread: ThreadId = ids.id(1);
    requests.write(&[turn_on(NOW - HOUR_MS, "r2", &thread, "t1")], NOW);
    requests.import("nod_a", &frame(1, vec![claude_import("msg:anthropic:msg_r1", NOW - 2 * HOUR_MS, 5)]), NOW).unwrap();
    let batch: Vec<(String, RouterDiagnostics)> = d.into_iter().map(|d| (String::new(), d)).collect();
    assert_eq!(requests.attach_router_diagnostics_batch(&batch).unwrap(), 2);
    assert_eq!(requests.set_wake_cause_for_event("msg:anthropic:msg_r1", ingest::WakeCause::ScheduledWake).unwrap(), 1);
    let conn = &requests.lock().conn;
    let kept = |key: &str| -> (Option<String>, Option<String>, Option<String>) {
        conn.query_row("SELECT route_switch_reason, breakpoint_hashes, wake_cause FROM usage_event WHERE message_id = ?1", [key], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap()
    };
    assert_eq!(kept("msg_r1"), (Some("sticky_hit".into()), Some("b1:system:5m:0123456789ab,auto:1h:0123456789ab".into()), Some("scheduled_wake".into())));
    assert_eq!(kept("msg_r2"), (None, Some("auto:5m:abcdefabcdef".into()), None));
}

#[test]
fn the_routers_diagnostics_and_a_wake_cause_find_their_events_by_id() {
    use ingest::{RouteSwitchReason, RouterDiagnostics, WakeCause};
    let dir = Scratch::new("attach");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let mut ids = IdGen::new();
    let thread: ThreadId = ids.id(1);
    requests.write(&[turn_on(NOW - HOUR_MS, "a1", &thread, "t1"), turn_on(NOW - HOUR_MS + 1_000, "a2", &thread, "t1"), turn_on(NOW - HOUR_MS + 2_000, "a3", &thread, "t2")], NOW);
    let view = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    let sticky = RouterDiagnostics::from_headers(&[("x-pill-router-route-switch-reason", "sticky_hit"), ("x-pill-router-cache-cohort", "c1_aaaaaaaaaaaaaaaa")]);
    assert_eq!(requests.attach_router_diagnostics("msg_a1", &sticky).unwrap(), 1);
    assert_eq!(requests.attach_router_diagnostics("no such id", &sticky).unwrap(), 0, "not an id");
    assert_eq!(requests.attach_router_diagnostics("msg_none", &sticky).unwrap(), 0, "no such event");
    let switched = RouterDiagnostics::from_headers(&[("x-pill-router-route-switch-reason", "failover_hard_lock"), ("x-pill-router-transport", "api")]);
    // a1 says its route already: it takes nothing, and is not counted.
    assert_eq!(requests.attach_router_diagnostics_batch(&[("msg_a2".into(), switched.clone()), ("msg_a3".into(), switched.clone()), ("msg_a1".into(), RouterDiagnostics::from_headers(&[("x-pill-router-route-switch-reason", "cold_rotation")]))]).unwrap(), 2);
    // The same again: nothing new, nothing written, none counted.
    assert_eq!(requests.attach_router_diagnostics("msg_a2", &switched).unwrap(), 0);
    assert_eq!(requests.attach_router_diagnostics("msg_a1", &sticky).unwrap(), 0);
    // Something it left unsaid: taken, and counted.
    let hit = RouterDiagnostics::from_headers(&[("x-pill-router-route-switch-reason", "failover_busy"), ("x-pill-router-prev-prefix-match", "hit")]);
    assert_eq!(requests.attach_router_diagnostics("msg_a3", &hit).unwrap(), 1);
    assert_eq!(requests.attach_router_diagnostics("msg_a3", &hit).unwrap(), 0);
    assert_eq!(requests.set_wake_cause_for_event("msg_a1", WakeCause::Member).unwrap(), 1);
    assert_eq!(requests.set_wake_cause_for_turn(&thread, "t1", 0, WakeCause::JobEnded).unwrap(), 1, "only the event that said none");
    assert_eq!(requests.set_wake_cause_for_turn(&thread, "t2", 0, WakeCause::HelperDone).unwrap(), 1);
    #[allow(clippy::type_complexity)]
    let rows: Vec<(String, Option<String>, Option<String>, Option<String>, Option<String>)> = {
        let store = requests.lock();
        let mut stmt = store.conn.prepare("SELECT message_id, route_switch_reason, cache_cohort, transport, wake_cause FROM usage_event ORDER BY at_ms").unwrap();
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))).unwrap().collect::<Result<_, _>>().unwrap();
        rows
    };
    assert_eq!(
        rows,
        vec![
            ("msg_a1".into(), Some("sticky_hit".into()), Some("c1_aaaaaaaaaaaaaaaa".into()), None, Some("member".into())),
            ("msg_a2".into(), Some(RouteSwitchReason::FailoverHardLock.as_str().into()), None, Some("api".into()), Some("job_ended".into())),
            ("msg_a3".into(), Some("failover_hard_lock".into()), None, Some("api".into()), Some("helper_done".into())),
        ],
        "what an event said first stays"
    );
    // The usage read is what it was.
    let again = requests.dashboard_cold(&ask(UsageRange::D7)).unwrap();
    assert_eq!(again["totals"], view["totals"]);
}

/// N4: the hub says why a turn woke as it starts it (a job's end). Its
/// requests written before take it, those written after take it as they
/// are kept, one that said why already keeps that, and another turn's or
/// thread's say nothing.
#[test]
fn a_turns_wake_noted_at_its_start_reaches_its_requests_before_and_after() {
    use ingest::WakeCause;
    let dir = Scratch::new("turn-wake");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let mut ids = IdGen::new();
    let thread: ThreadId = ids.id(1);
    let other: ThreadId = ids.id(2);
    requests.write(&[turn_on(NOW - HOUR_MS, "b1", &thread, "t1")], NOW);
    assert_eq!(requests.note_turn_wake(&thread, "t1", NOW - HOUR_MS, WakeCause::JobEnded).unwrap(), 1, "the request written already takes it");
    requests.write(&[turn_on(NOW - HOUR_MS + 1_000, "b2", &thread, "t1"), turn_on(NOW - HOUR_MS + 2_000, "b3", &thread, "t2"), turn_on(NOW - HOUR_MS + 3_000, "b4", &other, "t1")], NOW);
    // Said again, or said of a turn with nothing unsaid: nothing changes.
    assert_eq!(requests.note_turn_wake(&thread, "t1", NOW - HOUR_MS, WakeCause::JobEnded).unwrap(), 0);
    let rows: Vec<(String, Option<String>)> = {
        let store = requests.lock();
        let mut stmt = store.conn.prepare("SELECT message_id, wake_cause FROM usage_event ORDER BY at_ms").unwrap();
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
        rows
    };
    assert_eq!(
        rows,
        vec![("msg_b1".into(), Some("job_ended".into())), ("msg_b2".into(), Some("job_ended".into())), ("msg_b3".into(), None), ("msg_b4".into(), None)],
        "only that thread's turn"
    );
    let diag = requests.diagnostics(&DiagnosticsAsk { from: NOW - DAY_MS, to: NOW, filter: UsageFilter::default() }).unwrap();
    let woke = diag["byWakeCause"].as_array().unwrap().iter().find(|w| w["wakeCause"] == "job_ended").cloned();
    assert!(woke.is_some(), "the readout counts job-ended wakes: {diag}");
}

/// A turn's wake reaches back only a little before the turn started: its
/// thread's older events, the same turn id or not, are never walked or
/// tagged (N4 backfill, bounded by time).
#[test]
fn a_turns_wake_reaches_back_only_a_little_before_it_started() {
    use ingest::WakeCause;
    let dir = Scratch::new("turn-wake-since");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let mut ids = IdGen::new();
    let thread: ThreadId = ids.id(1);
    let started = NOW - HOUR_MS;
    requests.write(
        &[
            turn_on(started - TURN_WAKE_SLACK_MS - 1_000, "old", &thread, "t1"),
            turn_on(started - TURN_WAKE_SLACK_MS + 1_000, "ahead", &thread, "t1"),
            turn_on(started + 1_000, "in", &thread, "t1"),
        ],
        NOW,
    );
    assert_eq!(requests.note_turn_wake(&thread, "t1", started, WakeCause::JobEnded).unwrap(), 2);
    let rows: Vec<(String, Option<String>)> = {
        let store = requests.lock();
        let mut stmt = store.conn.prepare("SELECT message_id, wake_cause FROM usage_event ORDER BY at_ms").unwrap();
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
        rows
    };
    assert_eq!(rows, vec![("msg_old".into(), None), ("msg_ahead".into(), Some("job_ended".into())), ("msg_in".into(), Some("job_ended".into()))]);
    // The update is a range of the thread's events by time.
    let plan: Vec<String> = {
        let store = requests.lock();
        let mut stmt = store
            .conn
            .prepare("EXPLAIN QUERY PLAN UPDATE usage_event SET wake_cause = ?3 WHERE thread = ?1 AND at_ms >= ?4 AND turn = ?2 AND wake_cause IS NULL")
            .unwrap();
        let rows = stmt.query_map(params![thread.to_string(), "t1", "job_ended", started], |row| row.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap();
        rows
    };
    assert!(plan.iter().any(|step| step.contains("usage_event_thread_at") && step.contains("at_ms")), "{plan:?}");
}

/// The turns whose wake is kept for requests still to come are bounded:
/// the oldest go first.
#[test]
fn the_turn_wakes_kept_are_bounded_oldest_first() {
    use ingest::WakeCause;
    use wakes::{TurnWakes, TURN_WAKES_KEPT};
    let mut kept = TurnWakes::default();
    for n in 0..TURN_WAKES_KEPT + 2 {
        kept.note("thr".into(), Some(format!("t{n}")), n as i64, WakeCause::JobEnded);
    }
    assert_eq!(kept.by_turn.len(), TURN_WAKES_KEPT);
    assert_eq!(kept.order.len(), TURN_WAKES_KEPT);
    assert_eq!(kept.of(Some("thr"), Some("t0"), 0), None, "the oldest went");
    assert_eq!(kept.of(Some("thr"), Some(&format!("t{}", TURN_WAKES_KEPT + 1)), 0), Some(WakeCause::JobEnded));
    assert_eq!(kept.of(None, Some("t5"), 0), None);
}

#[test]
fn an_answer_grown_keeps_its_diagnostics_and_its_gap() {
    use ingest::{RouterDiagnostics, WakeCause};
    let dir = Scratch::new("grown-diag");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let mut ids = IdGen::new();
    let thread: ThreadId = ids.id(1);
    let places = HashMap::from([(thread.to_string(), Placed { role: "a-role".into(), project: "a-project".into() })]);
    let at = NOW - HOUR_MS;
    let first = |key: &str, at: Millis, output: u64| ImportedUsage { thread: Some(thread.to_string()), ..claude_import(key, at, output) };
    requests.import_placed("nod_a", &frame(1, vec![first("msg:anthropic:p0", at - 20_000, 5), first("msg:anthropic:p1", at, 5)]), NOW, &places).unwrap();
    let d = RouterDiagnostics::from_headers(&[("x-pill-router-route-switch-reason", "sticky_wait_hit"), ("x-pill-router-cache-cohort", "c1_0000000000000001"), ("x-pill-router-prev-prefix-match", "hit")]);
    assert_eq!(requests.attach_router_diagnostics("p1", &d).unwrap(), 1);
    assert_eq!(requests.set_wake_cause_for_event("p1", WakeCause::Routine).unwrap(), 1);
    // A later event on the thread, then the answer read again, grown: its
    // gap is still the one it had when first kept.
    requests.import_placed("nod_a", &frame(2, vec![first("msg:anthropic:p2", at + 60_000, 5)]), NOW, &places).unwrap();
    requests.import_placed("nod_a", &frame(3, vec![first("msg:anthropic:p1", at + 900, 50)]), NOW, &places).unwrap();
    let conn = &requests.lock().conn;
    #[allow(clippy::type_complexity)]
    let row: (i64, Option<i64>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT output, prev_gap_ms, message_id, wake_cause, route_switch_reason, cache_cohort, prev_prefix_match FROM usage_event WHERE dedupe_key = 'msg:anthropic:p1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?)),
        )
        .unwrap();
    assert_eq!(row, (50, Some(20_000), Some("p1".into()), Some("routine".into()), Some("sticky_wait_hit".into()), Some("c1_0000000000000001".into()), Some("hit".into())));
    assert_eq!(count(conn, "SELECT prev_gap_ms FROM usage_event WHERE dedupe_key = 'msg:anthropic:p2'"), 60_000);
}

#[test]
fn the_diagnostics_of_a_frozen_window_part_sticky_from_switched_cache_misses() {
    use ingest::RouterDiagnostics;
    let dir = Scratch::new("diagnostics");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let mut ids = IdGen::new();
    let thread: ThreadId = ids.id(1);
    // Fri 27 Nov 2026, 06:00 UTC: a turn, then three requests under five
    // minutes after the one before, then one 70 minutes on.
    let t0 = NOW - 4 * HOUR_MS;
    requests.write(
        &[
            turn_on(t0 - DAY_MS, "old", &thread, "t0"),
            turn_on(t0, "d0", &thread, "t1"),
            turn_on(t0 + 20_000, "d1", &thread, "t1"),
            turn_on(t0 + 2 * 60_000, "d2", &thread, "t1"),
            turn_on(t0 + 3 * 60_000, "d3", &thread, "t1"),
            turn_on(t0 + 73 * 60_000, "d4", &thread, "t2"),
        ],
        NOW,
    );
    let header = |reason: &str, cohort: &str| RouterDiagnostics::from_headers(&[("x-pill-router-route-switch-reason", reason), ("x-pill-router-cache-cohort", cohort), ("x-pill-router-transport", "http_oauth")]);
    requests
        .attach_router_diagnostics_batch(&[
            ("msg_d0".into(), header("new_binding", "c1_00000000000000a0")),
            ("msg_d1".into(), header("sticky_hit", "c1_00000000000000a0")),
            ("msg_d2".into(), header("failover_busy", "c1_00000000000000b0")),
        ])
        .unwrap();
    requests.set_wake_cause_for_turn(&thread, "t1", 0, ingest::WakeCause::Member).unwrap();
    requests.set_wake_cause_for_turn(&thread, "t2", 0, ingest::WakeCause::Routine).unwrap();
    // The window: from the turn's start to an hour after the last request.
    let window = DiagnosticsAsk { from: t0 - 60_000, to: t0 + 2 * HOUR_MS, filter: UsageFilter::default() };
    let diag = requests.diagnostics(&window).unwrap();
    // A write of a million at 5 a million, input and output 0.004 and 0.02.
    let one_write = 5.0;
    let one_usd = 5.024;
    assert_eq!(diag["window"]["totalEvents"].as_u64(), Some(5));
    assert_eq!(diag["window"]["complete"].as_bool(), Some(true));
    assert_eq!(diag["window"]["priceBook"], "2026-12-21.3");
    assert_eq!(diag["window"]["gapBasis"], "event_at_ms");
    let bucket = |name: &str| diag["gapBuckets"].as_array().unwrap().iter().find(|b| b["bucket"] == name).unwrap().clone();
    assert_eq!(
        ["first", "lt_30s", "30s_to_5m", "5m_to_60m", "gt_60m"].map(|name| bucket(name)["events"].as_u64().unwrap()),
        [0, 1, 2, 0, 2],
        "d0 came a day after the turn before it; d4 70 minutes after d3: {diag}"
    );
    assert_eq!(bucket("30s_to_5m")["cacheWriteUsd"].as_f64(), Some(2.0 * one_write));
    assert_eq!(bucket("30s_to_5m")["cacheWriteShort"].as_u64(), Some(2_000_000));
    // Under five minutes: one on the bound account, one moved off it, one
    // the router said nothing of.
    let short: Vec<(String, u64, f64)> = diag["shortGapBySwitchCategory"].as_array().unwrap().iter().map(|c| (c["category"].as_str().unwrap().to_owned(), c["events"].as_u64().unwrap(), c["cacheWriteUsd"].as_f64().unwrap())).collect();
    assert_eq!(short, vec![("sticky".into(), 1, one_write), ("switched".into(), 1, one_write), ("initial".into(), 0, 0.0), ("uncorrelated".into(), 1, one_write)]);
    let wake = |cause: &str| diag["byWakeCause"].as_array().unwrap().iter().find(|w| w["wakeCause"] == cause).unwrap().clone();
    assert_eq!((wake("member")["events"].as_u64(), wake("member")["longGapEvents"].as_u64()), (Some(4), Some(1)));
    assert_eq!((wake("routine")["events"].as_u64(), wake("routine")["longGapEvents"].as_u64(), wake("routine")["longGapCacheWriteUsd"].as_f64()), (Some(1), Some(1), Some(one_write)));
    assert_eq!(wake("member")["usd"].as_f64(), Some(price::cents(4.0 * one_usd)));
    let reason = |name: &str| diag["byRouteSwitchReason"].as_array().unwrap().iter().find(|r| r["reason"] == name).unwrap().clone();
    assert_eq!((reason("failover_busy")["category"].as_str(), reason("failover_busy")["shortGapEvents"].as_u64(), reason("failover_busy")["shortGapCacheWriteUsd"].as_f64()), (Some("switched"), Some(1), Some(one_write)));
    assert_eq!((reason("new_binding")["category"].as_str(), reason("new_binding")["shortGapEvents"].as_u64()), (Some("initial"), Some(0)));
    assert_eq!((reason("uncorrelated")["events"].as_u64(), reason("uncorrelated")["category"].as_str()), (Some(2), Some("uncorrelated")));
    let transport: Vec<(String, u64)> = diag["byTransport"].as_array().unwrap().iter().map(|t| (t["transport"].as_str().unwrap().to_owned(), t["events"].as_u64().unwrap())).collect();
    assert_eq!(transport, vec![("http_oauth".into(), 3), ("uncorrelated".into(), 2)]);
    assert_eq!(diag["byPrevPrefixMatch"].as_array().unwrap().len(), 1);
    assert_eq!(diag["cohortSummary"], json!({ "correlatedEvents": 3, "uncorrelatedEvents": 2, "distinctCohorts": 2 }));
    // Before the switch: a window of d0 and d1 alone has no switched miss.
    let before = requests.diagnostics(&DiagnosticsAsk { from: t0 - 60_000, to: t0 + 60_000, filter: UsageFilter::default() }).unwrap();
    let switched = |d: &Value| d["shortGapBySwitchCategory"].as_array().unwrap().iter().find(|c| c["category"] == "switched").unwrap()["events"].as_u64();
    assert_eq!((switched(&before), switched(&diag)), (Some(0), Some(1)));
    // Filtered away: nothing.
    let none = requests.diagnostics(&DiagnosticsAsk { filter: UsageFilter { include: UsageSets { models: vec!["gpt-6.1-sol".into()], ..UsageSets::default() }, ..UsageFilter::default() }, ..window.clone() }).unwrap();
    assert_eq!(none["window"]["totalEvents"].as_u64(), Some(0));
    // Only closed names and sums: no thread, id, cohort, hash or account.
    let text = diag.to_string();
    for private in [thread.to_string().as_str(), "msg_d1", "c1_00000000000000a0", "an-account"] {
        assert!(!text.contains(private), "{private} in {text}");
    }
}

#[test]
fn a_routers_row_with_an_odd_field_keeps_what_it_says_well() {
    use ingest::{RouteSwitchReason, RouterDiagnostics, RouterFields};
    let rows: Vec<RouterFields> = serde_json::from_value(json!([
        { "message_id": "msg_x1", "cache_cohort": "c1_0123456789abcdef", "route_switch_reason": "sticky_hit", "cache_write_5m_tokens": "1200", "cache_write_1h_tokens": 1.5 },
        { "message_id": "msg_x2", "route_switch_reason": "failover_busy", "cache_write_5m_tokens": -3, "cache_write_1h_tokens": null },
        { "message_id": 42, "transport": ["api"], "breakpoint_hashes": 7, "prefix_hash": "p1_0123456789abcdef" },
        { "message_id": "msg_x4", "breakpoint_hashes": ["auto:5m:0123456789ab", 3, null], "cache_write_5m_tokens": 900 },
    ]))
    .expect("an odd field never fails the rows");
    assert_eq!(rows.len(), 4);
    assert_eq!((rows[0].cache_write_5m_tokens, rows[0].cache_write_1h_tokens, rows[1].cache_write_5m_tokens, rows[3].cache_write_5m_tokens), (None, None, None, Some(900)));
    let d: Vec<RouterDiagnostics> = rows.iter().map(RouterDiagnostics::from_fields).collect();
    assert_eq!((d[0].message_id.as_deref(), d[0].cache_cohort.as_deref(), d[0].route_switch_reason), (Some("msg_x1"), Some("c1_0123456789abcdef"), Some(RouteSwitchReason::StickyHit)));
    assert_eq!((d[1].message_id.as_deref(), d[1].route_switch_reason), (Some("msg_x2"), Some(RouteSwitchReason::FailoverBusy)));
    assert_eq!((d[2].message_id.clone(), d[2].transport, d[2].breakpoint_hashes.clone(), d[2].prefix_hash.as_deref()), (None, None, None, Some("p1_0123456789abcdef")));
    assert_eq!(d[3].breakpoint_hashes.as_deref(), Some("auto:5m:0123456789ab"));
}

#[test]
fn the_24_hours_read_at_every_instant_never_push_other_kept_replies_out() {
    let dir = Scratch::new("h24-memo");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.write(&[opus(NOW - HOUR_MS, "m1", Some("m1"))], NOW);
    let d7 = requests.dashboard(&ask(UsageRange::D7)).unwrap();
    let d30 = requests.dashboard(&ask(UsageRange::D30)).unwrap();
    // More 24 h reads than replies are kept, each at its own instant.
    let mut last = None;
    for n in 0..80 {
        let h24 = Ask { now: NOW + n * 1_000, ..ask(UsageRange::H24) };
        let view = requests.dashboard(&h24).unwrap();
        assert!(Arc::ptr_eq(&view, &requests.dashboard(&h24).unwrap()), "the same 24 h ask: the reply kept");
        if let Some(last) = &last {
            assert!(!Arc::ptr_eq(&view, last), "another instant: a fresh reply");
        }
        last = Some(view);
    }
    assert!(Arc::ptr_eq(&d7, &requests.dashboard(&ask(UsageRange::D7)).unwrap()), "7d still kept");
    assert!(Arc::ptr_eq(&d30, &requests.dashboard(&ask(UsageRange::D30)).unwrap()), "30d still kept");
}

#[test]
fn whole_hours_older_than_the_hours_kept_are_not_called_exact() {
    let dir = Scratch::new("hours-cut-exact");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    requests.write(&[sized(NOW - HOUR_MS, "o1", "claude-opus-5-5", 1_000, 0)], NOW);
    let custom = |from: i64, to: i64| requests.dashboard(&ask(UsageRange::Custom { from, to })).unwrap();
    let before = custom(NOW - 2 * HOUR_MS, NOW);
    assert_eq!((before["range"]["exact"].as_bool(), before["totals"]["events"].as_u64()), (Some(true), Some(1)));
    // 401 days on, the hours of that window are cut.
    let later = NOW + 401 * DAY_MS;
    requests.cut(later);
    let hours_cut = count(&requests.lock().conn, "SELECT CAST(value AS INTEGER) FROM usage_meta WHERE key = 'hours_cut'");
    assert_eq!(hours_cut, later.div_euclid(HOUR_MS) - read::HOUR_KEEP_DAYS * 24);
    let gone = custom(NOW - 2 * HOUR_MS, NOW);
    assert_eq!((gone["range"]["alignment"].as_str(), gone["range"]["exact"].as_bool(), gone["totals"]["events"].as_u64()), (Some("hour_buckets"), Some(false), Some(0)));
    // Whole hours from the first one kept on: exact.
    let kept_from = hours_cut * HOUR_MS;
    let kept = custom(kept_from, kept_from + 2 * HOUR_MS);
    assert_eq!(kept["range"]["exact"].as_bool(), Some(true));
}

/// What [`Requests::for_health`] read before it read the window apart.
const FOR_HEALTH_BEFORE: &str = "SELECT body FROM request WHERE at >= ?1 AND (\
       id IN (SELECT max(id) FROM request WHERE at >= ?1 GROUP BY thread) \
       OR (json_extract(body, '$.status') >= 400 AND json_extract(body, '$.origin') = 'provider')) \
     ORDER BY at DESC, id DESC";

#[test]
fn the_health_read_takes_the_window_by_time_and_says_what_it_said_before() {
    let dir = Scratch::new("for-health");
    let requests = Requests::open(&dir.db(), Keep { rows: 10_000, ms: 30 * DAY_MS }).unwrap();
    let mut ids = IdGen::new();
    let (one, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
    let since = NOW - HOUR_MS;
    let failed = |at: Millis, thread: Option<ThreadId>, status: u16, origin: Origin| RequestRecord { status, origin, ..record(at, thread) };
    requests.write(
        &[
            // Too old, even the provider's error.
            record(since - 10, Some(one.clone())),
            failed(since - 5, Some(other.clone()), 500, Origin::Provider),
            record(since - 4, None),
            // One's: an error the provider gave, one the gateway gave, its newest.
            failed(since + 1, Some(one.clone()), 400, Origin::Provider),
            failed(since + 2, Some(one.clone()), 429, Origin::Gateway),
            record(since + 3, Some(one.clone())),
            // The other's: its newest is an error.
            record(since + 4, Some(other.clone())),
            failed(since + 5, Some(other.clone()), 503, Origin::Provider),
            // No thread's.
            record(since + 6, None),
            failed(since + 7, None, 401, Origin::Gateway),
        ],
        NOW,
    );
    let rid = |bodies: &[serde_json::Value]| bodies.iter().map(|body| body["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let read = requests.for_health(since).unwrap();
    let want = [since + 7, since + 5, since + 3, since + 1].map(|at| format!("req_{at}"));
    assert_eq!(rid(&read), want, "each thread's newest, no thread's too, and the provider's errors, newest first");

    let store = requests.lock();
    let before: Vec<serde_json::Value> = store
        .conn
        .prepare(FOR_HEALTH_BEFORE)
        .unwrap()
        .query_map(params![since], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|body| serde_json::from_str(&body.unwrap()).unwrap())
        .collect();
    assert_eq!(read, before, "the same records as the old read, in the same order");

    let plan: Vec<String> = store
        .conn
        .prepare(&format!("EXPLAIN QUERY PLAN {FOR_HEALTH}"))
        .unwrap()
        .query_map(params![since], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(plan.iter().any(|step| step.contains("SEARCH request USING INDEX request_at")), "{plan:?}");
    assert!(!plan.iter().any(|step| step.contains("request_thread") || step.starts_with("SCAN request")), "never every record: {plan:?}");
}

/// An Antigravity request on a leased account (`pill-router:<id>`), as a
/// node reads it from the transcript of a run on its lease.
fn leased_import(key: &str, at: Millis, account: &str, model: &str, tokens: Tokens) -> ImportedUsage {
    ImportedUsage {
        key: key.into(),
        at,
        harness: "antigravity".into(),
        model: Some(model.into()),
        session: Some("ag-session".into()),
        tokens,
        account: Some(account.into()),
        ..ImportedUsage::default()
    }
}

fn lease_usage(input: u64, output: u64, cache_read: u64, cache_write: u64, reasoning: u64, requests: u64) -> crate::grant_broker::LeaseUsage {
    crate::grant_broker::LeaseUsage { input, output, cache_read, cache_write, reasoning, requests }
}

/// What a batch newly counted of the node's leased Antigravity accounts
/// comes back request by request, once committed, with the batch it came
/// in: the account without its `pill-router:`, the transcript's model,
/// reasoning never added to `output` again, both cache writes in
/// `cache_write`. Another harness, a sign-in of the hub's or no account at
/// all is none of it; nor is a batch given again, a request counted before
/// (kept, or cut since) or read again no larger.
#[test]
fn a_batch_says_what_its_leased_antigravity_requests_used() {
    let dir = Scratch::new("leased-batch");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let t = |input, output, reasoning, cache_read, short, long| Tokens { input, output, reasoning, cache_read, cache_write_short: short, cache_write_long: long };
    let events = vec![
        leased_import("msg:google:a1", NOW - 50_000, "pill-router:ag-1", "gemini-4-neon", t(100, 40, 30, 7, 3, 2)),
        leased_import("msg:google:b1", NOW - 20_000, "pill-router:ag-2", "unknown", t(1, 1, 0, 0, 0, 0)),
        // Not leased, or not Antigravity's: none of it.
        leased_import("msg:google:c1", NOW - 20_000, "antigravity-own", "gemini-4-neon", t(9, 9, 0, 0, 0, 0)),
        leased_import("msg:google:c2", NOW - 20_000, "pill-router:", "gemini-4-neon", t(9, 9, 0, 0, 0, 0)),
        ImportedUsage { account: None, ..leased_import("msg:google:c3", NOW - 20_000, "x", "gemini-4-neon", t(9, 9, 0, 0, 0, 0)) },
        ImportedUsage { harness: "claude-code".into(), ..leased_import("msg:anthropic:c4", NOW - 20_000, "pill-router:ag-1", "claude-opus-5-5", t(9, 9, 0, 0, 0, 0)) },
    ];
    let (upto, batch) = requests.import_leased("nod_a", &frame(4, events.clone()), NOW, &HashMap::new()).unwrap();
    assert_eq!(upto, 4);
    assert_eq!(
        batch,
        LeasedBatch {
            epoch: "e1".into(),
            upto: 4,
            events: vec![
                LeasedEvent { account_id: "ag-1".into(), model_raw: Some("gemini-4-neon".into()), at: NOW - 50_000, usage: lease_usage(100, 40, 7, 5, 30, 1) },
                LeasedEvent { account_id: "ag-2".into(), model_raw: Some("unknown".into()), at: NOW - 20_000, usage: lease_usage(1, 1, 0, 0, 0, 1) },
            ],
        }
    );
    // The batch given again (`upto` held): nothing.
    let (_, again) = requests.import_leased("nod_a", &frame(4, events.clone()), NOW, &HashMap::new()).unwrap();
    assert!(again.events.is_empty());
    // A later batch with the same requests in it, read no larger: nothing.
    let (_, later) = requests.import_leased("nod_a", &frame(5, events.clone()), NOW, &HashMap::new()).unwrap();
    assert!(later.events.is_empty());
    // The node's queue made again (another epoch), the same requests: still
    // nothing, kept or (cut since) only seen.
    let again = UsageFrame { epoch: "e2".into(), ..frame(1, events.clone()) };
    assert!(requests.import_leased("nod_a", &again, NOW, &HashMap::new()).unwrap().1.events.is_empty());
    requests.lock().conn.execute("DELETE FROM usage_event", []).unwrap();
    let cut = UsageFrame { epoch: "e3".into(), ..frame(1, events) };
    assert!(requests.import_leased("nod_a", &cut, NOW, &HashMap::new()).unwrap().1.events.is_empty(), "seen before, its event cut since");
    // `import_placed` stays as it was.
    assert_eq!(requests.import_placed("nod_a", &cut, NOW, &HashMap::new()).unwrap(), 1);
}

/// An answer read again grown is counted by what it grew alone, and as no
/// further request.
#[test]
fn a_leased_answer_that_grew_says_only_what_it_grew_by() {
    let dir = Scratch::new("leased-grown");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let first = leased_import("msg:google:g1", NOW - 5_000, "pill-router:ag-1", "gemini-4-neon", Tokens { input: 100, output: 10, ..Tokens::default() });
    let (_, batch) = requests.import_leased("nod_a", &frame(1, vec![first.clone()]), NOW, &HashMap::new()).unwrap();
    assert_eq!((batch.events[0].usage.requests, batch.events[0].usage.output), (1, 10));
    let grown = ImportedUsage { at: NOW - 4_000, tokens: Tokens { input: 100, output: 25, ..Tokens::default() }, ..first };
    let (_, batch) = requests.import_leased("nod_a", &frame(2, vec![grown]), NOW, &HashMap::new()).unwrap();
    assert_eq!(batch.events.len(), 1);
    assert_eq!(batch.events[0].usage, lease_usage(0, 15, 0, 0, 0, 0));
}

/// A leased request that ended more than seven days less an hour before
/// the batch came is counted in the hub's usage as any other, and never in
/// what pill-router is told (it would count it as of now); one that says it
/// ended after now (a node's clock ahead) is told as of now.
#[test]
fn a_leased_request_outside_the_routers_window_is_not_told() {
    let dir = Scratch::new("leased-window");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let one = Tokens { input: 1, output: 1, ..Tokens::default() };
    let edge = NOW - (LEASED_USAGE_OLDEST_MS - LEASED_USAGE_MARGIN_MS);
    let events = vec![
        leased_import("msg:google:w1", NOW - 7 * DAY_MS, "pill-router:ag-1", "gemini-4-neon", one),
        leased_import("msg:google:w2", edge - 1, "pill-router:ag-1", "gemini-4-neon", one),
        leased_import("msg:google:w3", edge, "pill-router:ag-1", "gemini-4-neon", one),
        leased_import("msg:google:w4", NOW + 6 * 60_000, "pill-router:ag-1", "gemini-4-neon", one),
        leased_import("msg:google:w5", NOW + DAY_MS, "pill-router:ag-1", "gemini-4-neon", one),
    ];
    let (_, batch) = requests.import_leased("nod_a", &frame(1, events), NOW, &HashMap::new()).unwrap();
    let ats: Vec<Millis> = batch.events.iter().map(|e| e.at).collect();
    assert_eq!(ats, [edge, NOW, NOW], "a fast clock told as of now");
    assert_eq!(count(&requests.lock().conn, "SELECT COUNT(*) FROM usage_seen"), 5, "every one counted in the hub's own usage");
    // The hub's own usage keeps the time the node said.
    assert_eq!(count(&requests.lock().conn, &format!("SELECT COUNT(*) FROM usage_event WHERE at_ms = {}", NOW + 6 * 60_000)), 1);
}

/// What pill-router said in an answer's headers, kept on its record, goes
/// on its event; and on the event of the same answer read first from its
/// harness's transcript. Words in a header are never kept.
#[test]
fn router_headers_on_a_record_reach_its_event_and_one_read_first_from_a_transcript() {
    let dir = Scratch::new("router-said");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let said = |reason: &str| pill_proto::usage::RouterSaid {
        cache_cohort: Some("c1_0123456789abcdef".into()),
        route_switch_reason: Some(reason.into()),
        transport: Some("http_oauth".into()),
        ..Default::default()
    };
    requests.import("nod_a", &frame(1, vec![claude_import("msg:anthropic:msg_h1", NOW - 60_000, 5)]), NOW).unwrap();
    requests.write(
        &[
            RequestRecord { router: Some(said("failover_busy")), ..opus(NOW - 50_000, "req_h1", Some("msg_h1")) },
            RequestRecord { router: Some(said("sticky_hit")), ..opus(NOW - 40_000, "req_h2", Some("msg_h2")) },
            RequestRecord { router: Some(said("summarise my secret plan")), ..opus(NOW - 30_000, "req_h3", Some("msg_h3")) },
        ],
        NOW,
    );
    let conn = &requests.lock().conn;
    let routes = |id: &str| -> Vec<(Option<String>, Option<String>, Option<String>)> {
        let mut stmt = conn.prepare("SELECT route_switch_reason, cache_cohort, transport FROM usage_event WHERE message_id = ?1").unwrap();
        stmt.query_map([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap().map(Result::unwrap).collect()
    };
    let h1 = routes("msg_h1");
    assert!(!h1.is_empty() && h1.iter().all(|r| r.0.as_deref() == Some("failover_busy") && r.2.as_deref() == Some("http_oauth")), "the transcript's event took it too: {h1:?}");
    assert_eq!(routes("msg_h2"), [(Some("sticky_hit".into()), Some("c1_0123456789abcdef".into()), Some("http_oauth".into()))]);
    assert_eq!(routes("msg_h3"), [(None, Some("c1_0123456789abcdef".into()), Some("http_oauth".into()))], "words are never a route");
}

/// A turn's wake cause, told as it began, goes on the events of its
/// thread that came after it and before the next: from the gateway and
/// from a transcript. A thread or a time it knows nothing of says none.
#[test]
fn a_turns_wake_cause_reaches_the_events_that_come_after_it_began() {
    let dir = Scratch::new("wakes");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let mut ids = IdGen::new();
    let (thread, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
    requests.note_wake(&thread, Some("t1"), NOW - 100_000, WakeCause::Member).unwrap();
    requests.note_wake(&thread, None, NOW - 50_000, WakeCause::JobEnded).unwrap();
    requests.write(
        &[
            RequestRecord { thread: Some(thread.clone()), ..opus(NOW - 200_000, "req_w0", Some("msg_w0")) },
            RequestRecord { thread: Some(thread.clone()), ..opus(NOW - 90_000, "req_w1", Some("msg_w1")) },
            RequestRecord { thread: Some(thread.clone()), ..opus(NOW - 40_000, "req_w2", Some("msg_w2")) },
            RequestRecord { thread: Some(other.clone()), ..opus(NOW - 40_000, "req_w3", Some("msg_w3")) },
            // Names its turn: that turn's, whenever it ended.
            RequestRecord { thread: Some(thread.clone()), turn: Some("t1".into()), ..opus(NOW - 30_000, "req_w5", Some("msg_w5")) },
            RequestRecord { thread: Some(thread.clone()), turn: Some("t0".into()), ..opus(NOW - 30_000, "req_w6", Some("msg_w6")) },
        ],
        NOW,
    );
    let places: HashMap<String, Placed> = [(thread.to_string(), Placed { role: "workhorse".into(), project: "pill".into() })].into();
    let mut from_transcript = claude_import("msg:anthropic:msg_w4", NOW - 95_000, 5);
    from_transcript.thread = Some(thread.to_string());
    requests.import_placed("nod_a", &frame(1, vec![from_transcript]), NOW, &places).unwrap();
    let conn = &requests.lock().conn;
    let cause = |id: &str| -> Option<String> { conn.query_row("SELECT wake_cause FROM usage_event WHERE message_id = ?1", [id], |row| row.get(0)).unwrap() };
    assert_eq!(cause("msg_w0"), None, "before any turn it knows");
    assert_eq!(cause("msg_w1").as_deref(), Some("member"));
    assert_eq!(cause("msg_w2").as_deref(), Some("job_ended"));
    assert_eq!(cause("msg_w3"), None, "another thread");
    assert_eq!(cause("msg_w4").as_deref(), Some("member"), "a transcript's event of the thread");
    assert_eq!(cause("msg_w5").as_deref(), Some("member"), "its own turn's, not the newest");
    assert_eq!(cause("msg_w6"), None, "a turn it does not know says none");
}

/// A turn its node began by itself is noted once the hub hears of it: the
/// requests of the thread written already from its start that name no turn
/// take its cause, and none before it nor one that names a turn.
#[test]
fn a_turn_noted_without_its_id_takes_the_turnless_requests_written_since_it_began() {
    let dir = Scratch::new("wakes-begun");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    let mut ids = IdGen::new();
    let thread: ThreadId = ids.id(1);
    requests.write(
        &[
            RequestRecord { thread: Some(thread.clone()), ..opus(NOW - 120_000, "req_b0", Some("msg_b0")) },
            RequestRecord { thread: Some(thread.clone()), ..opus(NOW - 40_000, "req_b1", Some("msg_b1")) },
            RequestRecord { thread: Some(thread.clone()), turn: Some("t1".into()), ..opus(NOW - 40_000, "req_b2", Some("msg_b2")) },
        ],
        NOW,
    );
    assert_eq!(requests.note_wake(&thread, None, NOW - 60_000, WakeCause::ClaudeBgTask).unwrap(), 1);
    let conn = &requests.lock().conn;
    let cause = |id: &str| -> Option<String> { conn.query_row("SELECT wake_cause FROM usage_event WHERE message_id = ?1", [id], |row| row.get(0)).unwrap() };
    assert_eq!(cause("msg_b0"), None, "ended before it began");
    assert_eq!(cause("msg_b1").as_deref(), Some("claude_bg_task"));
    assert_eq!(cause("msg_b2"), None, "named another turn");
}

// ------------------------------------------- by thread and outcome (events)

mod by_thread {
    use std::collections::HashSet;
    use std::sync::Arc;

    use pill_proto::usage::{UsageFilter, UsageGroup, UsageRange, UsageSets};
    use pill_proto::{Item, Outcome, ProjectId, Thread, ThreadId};
    use serde_json::{json, Value};

    use super::super::read::{Ask, ThreadAsk};
    use super::super::read::scoped::{self, rhythm_way};
    use super::super::scope::{projects_asked, resolve, EventScope, Links, Seen};
    use super::super::zone::{DAY_MS, HOUR_MS};
    use super::super::{Keep, Requests};
    #[cfg(unix)]
    use super::count;
    use super::{ask, opus, utc, Scratch, NOW};
    use pill_gateway::hub::RequestRecord;
    use pill_proto::usage::UsageChange;

    const P: &str = "prj_01JD0000000000000000000001";
    const Q: &str = "prj_01JD0000000000000000000002";

    fn out(n: u32) -> String {
        format!("out_01JD00000000000000000000{n:02}")
    }

    fn thr(n: u32) -> String {
        format!("thr_01JD00000000000000000000{n:02}")
    }

    fn outcome(n: u32, project: &str, parent: Option<u32>) -> Outcome {
        serde_json::from_value(json!({ "id": out(n), "project": project, "parent": parent.map(out), "title": format!("O{n}"), "rank": "a00000", "state": "open", "rev": 1, "created_rev": 1 })).unwrap()
    }

    fn thread(n: u32, project: &str, outcomes: &[u32]) -> Thread {
        let outcomes: Vec<String> = outcomes.iter().map(|o| out(*o)).collect();
        serde_json::from_value(json!({ "id": thr(n), "project": project, "title": format!("T{n}"), "state": "warm", "origin": { "kind": "member", "member": "mem_01JD0000000000000000000001" }, "outcomes": outcomes, "rev": 1, "created_rev": 1 })).unwrap()
    }

    fn item(n: u32, project: &str, outcome: u32, claim: Option<u32>, past: &[u32], state: &str) -> Item {
        let past: Vec<Value> = past.iter().map(|t| json!({ "thread": thr(*t), "ended_how": "finished", "ended_at": 1 })).collect();
        serde_json::from_value(json!({
            "id": format!("itm_01JD00000000000000000000{n:02}"),
            "project": project,
            "outcome": out(outcome),
            "title": format!("I{n}"),
            "body": "",
            "rank": "a00000",
            "holder": { "kind": "agent" },
            "closes_on": { "kind": "manual" },
            "state": state,
            "claim": claim.map(|t| json!({ "thread": thr(t), "lease_until": 9 })),
            "past_claims": past,
            "rev": 1,
            "created_rev": 1,
        }))
        .unwrap()
    }

    /// Outcomes 1 > 2 > 3 and 4 in P (5 <-> 6 a parent cycle), 9 in sealed
    /// Q. Threads: 1 names 2; 2 claimed an item of 1; 4 names 4 then 2;
    /// 5 claimed an item of 3 before (a closed one); 3 names 9; 6 claimed
    /// a dropped item of 9.
    fn links() -> Links {
        Links::of_rows(
            &[outcome(1, P, None), outcome(2, P, Some(1)), outcome(3, P, Some(2)), outcome(4, P, None), outcome(5, P, Some(6)), outcome(6, P, Some(5)), outcome(9, Q, None)],
            &[thread(1, P, &[2]), thread(2, P, &[]), thread(3, Q, &[9]), thread(4, P, &[4, 2]), thread(5, P, &[])],
            &[item(1, P, 1, Some(2), &[], "open"), item(2, P, 3, None, &[5], "closed"), item(3, Q, 9, Some(6), &[], "dropped")],
        )
    }

    fn member_resolves(filter: &UsageFilter) -> EventScope {
        let (all_projects, all_threads) = (|_: &ProjectId| true, |_: &ThreadId| true);
        resolve(filter, &links(), &Seen { project: &all_projects, thread: &all_threads, threads: None })
    }

    fn set(ns: &[u32]) -> HashSet<String> {
        ns.iter().map(|n| thr(*n)).collect()
    }

    fn including(threads: &[String], outcomes: &[String]) -> UsageFilter {
        UsageFilter { include: UsageSets { threads: threads.to_vec(), outcomes: outcomes.to_vec(), ..UsageSets::default() }, ..UsageFilter::default() }
    }

    fn excluding(threads: &[String], outcomes: &[String]) -> UsageFilter {
        UsageFilter { exclude: UsageSets { threads: threads.to_vec(), outcomes: outcomes.to_vec(), ..UsageSets::default() }, ..UsageFilter::default() }
    }

    /// An outcome holds the threads it names and that claimed its items
    /// (now or before, in any state), with every part's under it; the two
    /// includes are both kept to; excludes add up; a cycle ends; one not
    /// there or not seen matches nothing.
    #[test]
    fn an_outcome_holds_its_parts_named_and_claiming_threads() {
        assert_eq!(member_resolves(&including(&[], &[out(1)])).include_threads, Some(set(&[1, 2, 4, 5])));
        assert_eq!(member_resolves(&including(&[], &[out(3)])).include_threads, Some(set(&[5])));
        assert_eq!(member_resolves(&including(&[], &[out(9)])).include_threads, Some(set(&[3, 6])));
        assert_eq!(member_resolves(&including(&[], &[out(5)])).include_threads, Some(HashSet::new()), "a cycle ends, and holds no thread");
        assert_eq!(member_resolves(&including(&[], &["out_01M9XHG3RHWWYJYD7ST07SN000".into()])).include_threads, Some(HashSet::new()));
        assert_eq!(member_resolves(&including(&["junk".into()], &[])).include_threads, Some(HashSet::new()));
        assert_eq!(member_resolves(&including(&[thr(1), thr(2)], &[out(3)])).include_threads, Some(HashSet::new()), "AND");
        assert_eq!(member_resolves(&including(&[thr(4), thr(5)], &[out(1)])).include_threads, Some(set(&[4, 5])));
        let ex = member_resolves(&excluding(&[thr(3)], &[out(2)]));
        assert_eq!((ex.include_threads, ex.exclude_threads), (None, set(&[1, 3, 4, 5])));
        assert!(member_resolves(&UsageFilter::default()).include_threads.is_none());
        // A thread left out is read as a thread id is, its letters in any
        // case, as one included is; one that is no thread id leaves none out.
        let lower = format!("thr_{}", thr(3)["thr_".len()..].to_lowercase());
        assert_eq!(member_resolves(&excluding(&[lower, "junk".into()], &[])).exclude_threads, set(&[3]));
        assert_eq!(member_resolves(&including(&[format!("thr_{}", thr(3)["thr_".len()..].to_lowercase())], &[])).include_threads, Some(set(&[3])));
    }

    /// Each thread is told under one outcome: among those asked for first,
    /// then its first named, else the least it claimed for.
    #[test]
    fn each_thread_is_told_under_one_outcome() {
        let all = member_resolves(&UsageFilter::default());
        assert_eq!(all.outcome_of(Some(&thr(1))), out(2));
        assert_eq!(all.outcome_of(Some(&thr(2))), out(1));
        assert_eq!(all.outcome_of(Some(&thr(4))), out(4), "its first named");
        assert_eq!(all.outcome_of(Some(&thr(5))), out(3));
        assert_eq!(all.outcome_of(Some(&thr(7))), "");
        assert_eq!(all.outcome_of(None), "");
        let asked = member_resolves(&including(&[], &[out(1)]));
        assert_eq!(asked.outcome_of(Some(&thr(4))), out(2), "the one asked for, under 1");
        // The fingerprint follows what it keeps, and only that.
        assert_eq!(all.fingerprint, member_resolves(&UsageFilter::default()).fingerprint);
        assert_ne!(all.fingerprint, asked.fingerprint);
        assert_eq!(all.fingerprint, all.digest());
    }

    /// A thread caller resolves only through what it sees: a sealed
    /// project's outcome or thread matches nothing, its links name none, and
    /// an event of a thread it does not see is never read.
    #[test]
    fn a_thread_caller_resolves_only_through_what_it_sees() {
        let seen_threads: HashSet<ThreadId> = [1, 2, 4, 5].iter().map(|n| ThreadId::parse(&thr(*n)).unwrap()).collect();
        let (projects, threads) = (|p: &ProjectId| p.as_str() == P, |t: &ThreadId| seen_threads.contains(t));
        let seen = Seen { project: &projects, thread: &threads, threads: Some(&seen_threads) };
        let sealed = resolve(&including(&[], &[out(9)]), &links(), &seen);
        assert_eq!(sealed.include_threads, Some(HashSet::new()));
        assert_eq!(resolve(&including(&[thr(3)], &[]), &links(), &seen).include_threads, Some(HashSet::new()));
        let all = resolve(&UsageFilter::default(), &links(), &seen);
        assert!(!all.thread_outcome.contains_key(&thr(3)) && !all.thread_outcome.contains_key(&thr(6)));
        assert!(all.lets(Some(&thr(1))) && !all.lets(Some(&thr(3))) && !all.lets(Some(&thr(6))) && all.lets(None));
        assert_eq!(all.visible_threads, Some(set(&[1, 2, 4, 5])));
        // Kept to some threads, it holds none the caller does not see, so
        // what else it sees is not carried: nothing more is let through.
        for filter in [including(&[thr(1), thr(3), thr(7)], &[]), including(&[], &[out(1), out(9)]), including(&[thr(1), thr(3)], &[out(2), out(9)])] {
            let kept = resolve(&filter, &links(), &seen);
            assert!(kept.visible_threads.is_none() && !kept.is_unfiltered());
            assert!(kept.include_threads.as_ref().unwrap().is_subset(&set(&[1, 2, 4, 5])), "{kept:?}");
            assert!(kept.lets(Some(&thr(1))) && !kept.lets(Some(&thr(3))) && !kept.lets(Some(&thr(6))) && !kept.lets(Some(&thr(7))) && !kept.lets(None));
        }
    }

    /// The projects alone that a filter's links are read of: those included
    /// less those left out, real projects only; every one when none is asked
    /// for, or an outcome is.
    #[test]
    fn links_are_read_of_the_projects_asked_for_alone() {
        let asked = |include: &[&str], exclude: &[&str]| UsageFilter {
            include: UsageSets { projects: include.iter().map(|p| p.to_string()).collect(), ..UsageSets::default() },
            exclude: UsageSets { projects: exclude.iter().map(|p| p.to_string()).collect(), ..UsageSets::default() },
        };
        let of = |filter: &UsageFilter| projects_asked(filter).map(|projects| projects.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert_eq!(of(&asked(&[], &[])), None);
        assert_eq!(of(&asked(&[], &[Q])), None);
        assert_eq!(of(&asked(&[Q, P, P], &[])), Some(vec![P.into(), Q.into()]));
        assert_eq!(of(&asked(&[P, Q], &[Q])), Some(vec![P.into()]));
        for none in [asked(&["\u{0}none"], &[]), asked(&["", "compartment:unknown"], &[]), asked(&[P], &[P])] {
            assert_eq!(of(&none), Some(vec![]), "{none:?}");
        }
        for by_outcome in [including(&[], &[out(1)]), excluding(&[], &[out(1)])] {
            let mut filter = by_outcome;
            filter.include.projects = vec![P.into()];
            assert_eq!(of(&filter), None, "an outcome's threads may be anywhere");
        }
        let mut by_thread = including(&[thr(1)], &[]);
        by_thread.include.projects = vec![P.into()];
        assert_eq!(of(&by_thread), Some(vec![P.into()]));
    }

    /// Which events a scope reads: an include never lets an event of no
    /// thread through; an exclude alone does; with no record, an outcome
    /// named to include matches nothing.
    #[test]
    fn a_scope_lets_events_by_their_thread() {
        let only = EventScope { include_threads: Some(set(&[1])), ..EventScope::default() };
        assert!(only.lets(Some(&thr(1))) && !only.lets(Some(&thr(2))) && !only.lets(None));
        let but = EventScope { exclude_threads: set(&[1]), ..EventScope::default() };
        assert!(!but.lets(Some(&thr(1))) && but.lets(Some(&thr(2))) && but.lets(None));
        assert!(EventScope::of_filter_alone(&including(&[], &[out(1)])).matches_nothing());
        assert_eq!(EventScope::of_filter_alone(&including(&[thr(1)], &[])).include_threads, Some(set(&[1])));
        assert!(EventScope::of_filter_alone(&UsageFilter::default()).include_threads.is_none());
        // With no record, an outcome named to leave out matches nothing
        // too: what it holds cannot be told, so never everything is read.
        assert!(EventScope::of_filter_alone(&excluding(&[], &[out(1)])).matches_nothing());
        assert!(EventScope::of_filter_alone(&excluding(&[thr(2)], &[out(1)])).matches_nothing());
        assert_eq!(EventScope::of_filter_alone(&excluding(&[thr(2)], &[])).exclude_threads, set(&[2]));
        // Unfiltered: every event kept, none held from the caller.
        assert!(EventScope::of_filter_alone(&UsageFilter::default()).is_unfiltered());
        assert!(member_resolves(&UsageFilter::default()).is_unfiltered());
        assert!(!only.is_unfiltered() && !but.is_unfiltered());
        assert!(!EventScope { visible_threads: Some(set(&[1])), ..EventScope::default() }.is_unfiltered());
    }

    /// Usage of eight threads (and some of none) over the last 40 days.
    fn written(name: &str) -> (Scratch, Requests, Vec<ThreadId>) {
        let dir = Scratch::new(name);
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        let threads: Vec<ThreadId> = (1..=8).map(|n| ThreadId::parse(&thr(n)).unwrap()).collect();
        let mut batch = Vec::new();
        for day in 0..40_usize {
            for (n, thread) in threads.iter().enumerate() {
                if (day + n) % 3 == 0 {
                    let at = NOW - day as i64 * DAY_MS - (n as i64 + 1) * 7 * 60_000;
                    batch.push(pill_gateway::hub::RequestRecord { thread: Some(thread.clone()), ..opus(at, &format!("r{day}-{n}"), Some(&format!("m{day}-{n}"))) });
                }
            }
            let at = NOW - day as i64 * DAY_MS - 3 * HOUR_MS;
            batch.push(opus(at, &format!("none{day}"), Some(&format!("n{day}"))));
        }
        requests.write(&batch, NOW);
        (dir, requests, threads)
    }

    fn through(scope: EventScope, range: UsageRange, group_by: UsageGroup) -> Ask {
        Ask { group_by, scope: Some(Arc::new(scope)), ..ask(range) }
    }

    /// Read from the events with nothing held back, a dashboard says what
    /// the rollups say, in every range: totals, the window before, the
    /// rhythm and the sliding day.
    #[test]
    fn read_from_the_events_it_adds_up_to_what_the_rollups_say() {
        let (_dir, requests, _) = written("by-thread-same");
        for range in [UsageRange::H24, UsageRange::D7, UsageRange::D30, UsageRange::D90, UsageRange::All, UsageRange::Custom { from: (NOW / DAY_MS - 5) * DAY_MS, to: (NOW / DAY_MS - 1) * DAY_MS }] {
            let rollups = requests.dashboard_cold(&ask(range)).unwrap();
            let events = requests.dashboard_cold(&through(EventScope::default(), range, UsageGroup::Thread)).unwrap();
            for key in ["events", "input", "output", "cacheRead", "cacheWriteShort", "cacheWriteLong", "usd", "usdSaved"] {
                assert_eq!(events["totals"][key], rollups["totals"][key], "{range:?} {key}");
            }
            assert_eq!(events["prior"], rollups["prior"], "{range:?}");
            assert_eq!(events["rhythm"]["days"], rollups["rhythm"]["days"], "{range:?}");
            assert_eq!(events["rhythm"]["usd"], rollups["rhythm"]["usd"], "{range:?}");
            assert_eq!(events["range"]["sliding24h"]["events"], rollups["range"]["sliding24h"]["events"], "{range:?}");
            assert_eq!(events["groupBy"], "thread");
            assert_eq!(events["range"]["alignment"], if matches!(range, UsageRange::Custom { .. }) { "exact_events" } else { "events" }, "{range:?}");
            assert_eq!(events["range"]["eventsComplete"], true, "{range:?}");
            assert_eq!(events["range"]["eventsCut"].as_i64().is_some(), rollups["range"].get("eventsCut").is_none(), "said only by a read from the events");
            assert!(rollups["dims"].get("threads").is_none() && rollups["breakdown"].get("outcome").is_none());
        }
    }

    /// Kept to some threads, every part is: the window, the one before, the
    /// rhythm and the sliding day; the split names the threads by the
    /// reply's own numbers, in the order of their ids, six drawn and the
    /// rest "other"; an include that matched nothing reads nothing.
    #[test]
    fn kept_to_threads_every_part_of_the_dashboard_is() {
        let (_dir, requests, threads) = written("by-thread-kept");
        let one = || EventScope { include_threads: Some(set(&[1])), ..EventScope::default() };
        let total = |scope: EventScope, range: UsageRange| requests.dashboard_cold(&through(scope, range, UsageGroup::Model)).unwrap();
        let all = total(EventScope::default(), UsageRange::D30);
        let first = total(one(), UsageRange::D30);
        let rest = total(EventScope { exclude_threads: set(&[1]), ..EventScope::default() }, UsageRange::D30);
        assert_eq!(first["totals"]["events"].as_u64().unwrap() + rest["totals"]["events"].as_u64().unwrap(), all["totals"]["events"].as_u64().unwrap());
        assert!(first["totals"]["events"].as_u64().unwrap() > 0);
        let days = |v: &Value| v["rhythm"]["days"].as_array().unwrap().iter().map(|d| d.as_u64().unwrap()).sum::<u64>();
        assert!(days(&first) < days(&all) && days(&first) > 0);
        assert!(first["prior"]["events"].as_u64().unwrap() < all["prior"]["events"].as_u64().unwrap());
        let h24 = total(one(), UsageRange::H24);
        assert!(h24["range"]["sliding24h"]["events"].as_u64().unwrap() <= total(EventScope::default(), UsageRange::H24)["range"]["sliding24h"]["events"].as_u64().unwrap());
        assert_eq!(first["dims"]["threads"], json!([[1, thr(1)]]));
        // Nothing matched: nothing read.
        let none = total(EventScope { include_threads: Some(HashSet::new()), ..EventScope::default() }, UsageRange::D30);
        assert_eq!((none["totals"]["events"].as_u64(), none["prior"]["events"].as_u64(), days(&none)), (Some(0), Some(0), 0));
        // Split by thread: nine names ("" first), six drawn, the rest other.
        let split = requests.dashboard_cold(&through(EventScope::default(), UsageRange::D30, UsageGroup::Thread)).unwrap();
        let mut names: Vec<String> = threads.iter().map(ToString::to_string).collect();
        names.push(String::new());
        names.sort();
        let want: Vec<Value> = names.iter().enumerate().map(|(n, name)| json!([n + 1, name])).collect();
        assert_eq!(split["dims"]["threads"], json!(want));
        let series = split["series"]["usd"].as_object().unwrap();
        assert_eq!(series.len(), 7, "{series:?}");
        assert!(series.contains_key("other"));
        assert_eq!(split["breakdown"]["thread"].as_array().unwrap().len(), 9);
        assert_eq!(split["breakdown"]["outcome"], json!([[1, split["totals"]["events"], split["totals"]["input"], split["totals"]["output"], split["totals"]["cacheRead"], split["totals"]["cacheWriteShort"].as_u64().unwrap() + split["totals"]["cacheWriteLong"].as_u64().unwrap(), split["totals"]["usd"], 0]]));
        assert_eq!(split["dims"]["outcomes"], json!([[1, ""]]));
        // The sum of the split's lines is the totals' dollars.
        let cells: Vec<f64> = series.values().flat_map(|s| s.as_array().unwrap().iter().map(|v| v.as_f64().unwrap())).collect();
        let sum: f64 = cells.iter().sum();
        // Each cell rounded to the cent on its own.
        assert!((sum - split["totals"]["usd"].as_f64().unwrap()).abs() <= 0.005 * cells.len() as f64 + 0.01, "{sum} of {}", split["totals"]["usd"]);
        // Kept to the threads it sees: none of the rest.
        let seen = total(EventScope { visible_threads: Some(set(&[1])), ..EventScope::default() }, UsageRange::D30);
        let unthreaded = total(EventScope { exclude_threads: set(&[1, 2, 3, 4, 5, 6, 7, 8]), ..EventScope::default() }, UsageRange::D30);
        assert_eq!(seen["totals"]["events"].as_u64().unwrap(), first["totals"]["events"].as_u64().unwrap() + unthreaded["totals"]["events"].as_u64().unwrap());
    }

    /// A reply read through one scope is never given for another, though
    /// the events are the same: the scope's fingerprint keys it.
    #[test]
    fn a_reply_is_kept_by_its_scope() {
        let (_dir, requests, _) = written("by-thread-kept-reply");
        let a = requests.dashboard(&through(EventScope { include_threads: Some(set(&[1])), ..EventScope::default() }, UsageRange::D7, UsageGroup::Model)).unwrap();
        let b = requests.dashboard(&through(EventScope { include_threads: Some(set(&[2])), ..EventScope::default() }, UsageRange::D7, UsageGroup::Model)).unwrap();
        assert_ne!(a["dims"]["threads"], b["dims"]["threads"]);
        let mut moved = EventScope { include_threads: Some(set(&[1])), ..EventScope::default() };
        moved.thread_outcome.insert(thr(1), out(1));
        let c = requests.dashboard(&through(moved, UsageRange::D7, UsageGroup::Outcome)).unwrap();
        assert_eq!(c["dims"]["outcomes"], json!([[1, out(1)]]));
        // With no scope given, a filter by thread is still read from the
        // events, through the filter alone.
        let filtered = requests.dashboard(&Ask { filter: including(&[thr(1)], &[]), ..ask(UsageRange::D7) }).unwrap();
        assert_eq!(filtered["totals"], a["totals"]);
        let by_outcome = requests.dashboard(&Ask { filter: including(&[], &[out(1)]), ..ask(UsageRange::D7) }).unwrap();
        assert_eq!(by_outcome["totals"]["events"], 0, "an outcome with no record to resolve it matches nothing");
    }

    /// The reads go through the indexes they are written for.
    #[test]
    fn a_thread_is_read_through_its_index_and_a_range_through_its_own() {
        let (_dir, requests, _) = written("by-thread-plan");
        let conn = rusqlite::Connection::open(requests.path.clone()).unwrap();
        let plan = |sql: &str, n: usize| -> String {
            let explain = format!("EXPLAIN QUERY PLAN {sql}");
            let mut stmt = conn.prepare(&explain).unwrap();
            let params: Vec<rusqlite::types::Value> = (0..n).map(|_| rusqlite::types::Value::Integer(0)).collect();
            let rows = stmt.query_map(rusqlite::params_from_iter(params), |row| row.get::<_, String>(3)).unwrap();
            rows.map(Result::unwrap).collect::<Vec<_>>().join(" ")
        };
        assert!(plan(super::super::read::scoped::BY_THREAD, 3).contains("usage_event_thread_at"), "{}", plan(super::super::read::scoped::BY_THREAD, 3));
        assert!(plan(super::super::read::scoped::BY_RANGE, 2).contains("usage_event_at"), "{}", plan(super::super::read::scoped::BY_RANGE, 2));
        // A project's events, and only its events in the range.
        assert_eq!(plan(scoped::BY_PROJECT_RANGE, 3), "SEARCH usage_event USING INDEX usage_event_project_at (project=? AND at_ms>? AND at_ms<?)");
        // One thread's events in a project, and only those in the range.
        assert_eq!(plan(scoped::BY_PROJECT_THREAD, 4), "SEARCH usage_event USING INDEX usage_event_project_thread_at (project=? AND thread=? AND at_ms>? AND at_ms<?)");
        // The threads and the counts, from an index alone.
        for (sql, params, index) in [
            (scoped::FIRST_THREAD, 0, "usage_event_thread_at"),
            (scoped::NEXT_THREAD, 1, "usage_event_thread_at (thread>?)"),
            (scoped::COUNT_BY_THREAD, 3, "usage_event_thread_at (thread=? AND at_ms>? AND at_ms<?)"),
            (scoped::COUNT_BY_PROJECT, 3, "usage_event_project_at (project=? AND at_ms>? AND at_ms<?)"),
            (scoped::FIRST_THREAD_IN, 1, "usage_event_project_thread_at (project=?"),
            (scoped::NEXT_THREAD_IN, 2, "usage_event_project_thread_at (project=? AND thread>?)"),
            (scoped::COUNT_BY_PROJECT_THREAD, 4, "usage_event_project_thread_at (project=? AND thread=? AND at_ms>? AND at_ms<?)"),
            (scoped::COUNT_BY_RANGE, 2, "usage_event_at (at_ms>? AND at_ms<?)"),
        ] {
            let said = plan(sql, params);
            assert!(said.starts_with("SEARCH usage_event USING COVERING INDEX ") && said.contains(index), "{sql}: {said}");
        }
    }

    /// Usage over the last `days` days of threads 1 and 2 (seen) and 3 and 9
    /// (not: one across a wall, one no record holds), in P, in Q and outside
    /// projects, with some of no thread: each kept or not by `keep`, told its
    /// thread (0: none) and its project.
    fn mixed(name: &str, keep_ms: i64, days: i64, keep: impl Fn(u32, &str) -> bool) -> (Scratch, Requests) {
        let dir = Scratch::new(name);
        let requests = Requests::open(&dir.db(), Keep { rows: 1_000_000, ms: keep_ms }).unwrap();
        utc(&requests);
        let mut batch = Vec::new();
        for n in 0..days * 9 {
            // Every hour of the day in turn, a few minutes past it.
            let at = NOW - n * (DAY_MS / 9 + 11 * 60_000) - 60_000;
            let thread = [1, 2, 3, 0, 9, 1, 3][(n % 7) as usize];
            let project = [P, P, Q, ""][(n % 4) as usize];
            if at < NOW - days * DAY_MS || !keep(thread, project) {
                continue;
            }
            let mut record = RequestRecord { thread: (thread != 0).then(|| thr(thread).parse().unwrap()), project: project.parse().ok(), ..opus(at, &format!("x{n}"), Some(&format!("mx{n}"))) };
            // One model only the threads not seen use, and one all do.
            if n % 5 == 0 {
                record.model = Some(if matches!(thread, 3 | 9) { "claude-haiku-4-5" } else { "claude-sonnet-4-5" }.into());
            }
            batch.push(record);
        }
        requests.write(&batch, NOW);
        (dir, requests)
    }

    /// What one read says with the rhythm held to one way, and whether it
    /// was read from the days.
    fn held_to(requests: &Requests, ask: &Ask, days: Option<bool>) -> (Value, bool) {
        rhythm_way::HELD_TO.set(days);
        rhythm_way::FROM_DAYS.set(false);
        let view = requests.dashboard_cold(ask).unwrap();
        rhythm_way::HELD_TO.set(None);
        ((*view).clone(), rhythm_way::FROM_DAYS.get())
    }

    /// Holds two replies to the same words and counts, and their dollars to
    /// the cent they are rounded to: a sum that ends on half a cent is
    /// rounded either way by the order it was added in (and with it, which
    /// of two days as dear is the peak).
    fn same_to_the_cent(a: &Value, b: &Value, what: &str) {
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                assert_eq!(x.keys().collect::<Vec<_>>(), y.keys().collect::<Vec<_>>(), "{what}");
                x.iter().filter(|(key, _)| *key != "peakDay").for_each(|(key, value)| same_to_the_cent(value, &y[key], &format!("{what} /{key}")));
            }
            (Value::Array(x), Value::Array(y)) => {
                assert_eq!(x.len(), y.len(), "{what}");
                x.iter().zip(y).enumerate().for_each(|(n, (x, y))| same_to_the_cent(x, y, &format!("{what} /{n}")));
            }
            (Value::Number(x), Value::Number(y)) if x.is_f64() && y.is_f64() => assert!((x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 0.0101, "{what}: {x} against {y}"),
            _ => assert_eq!(a, b, "{what}"),
        }
    }

    fn in_projects(include: &[&str], exclude: &[&str]) -> UsageFilter {
        let of = |projects: &[&str]| UsageSets { projects: projects.iter().map(|p| p.to_string()).collect(), ..UsageSets::default() };
        UsageFilter { include: of(include), exclude: of(exclude) }
    }

    /// A thread caller's dashboard is the same, every count of it, with its
    /// rhythm read from the day rollups, less what the scope leaves out, as
    /// with every event of the thirteen weeks read and checked: in any zone,
    /// once events were cut, and across a change of the hub's zone.
    #[test]
    fn a_rhythm_from_the_days_is_the_one_from_the_events() {
        let visible = |ns: &[u32]| EventScope { visible_threads: Some(set(ns)), ..EventScope::default() };
        let mut told = 0;
        for (name, keep, zones) in [("whole", 100 * DAY_MS, &["UTC"][..]), ("cut", 40 * DAY_MS + 5 * HOUR_MS, &["UTC", "Asia/Kolkata"][..]), ("moved", 60 * DAY_MS, &["America/New_York", "Asia/Dubai"][..])] {
            let (_dir, requests) = mixed(&format!("rhythm-{name}"), keep, 95, |_, _| true);
            requests.cut(NOW);
            for tz in zones {
                requests.settings(Some(&UsageChange::Tz { tz: (*tz).into() })).unwrap();
                for scope in [visible(&[1, 2]), visible(&[]), visible(&[1, 2, 3, 9]), EventScope { exclude_threads: set(&[3]), ..EventScope::default() }] {
                    for filter in [UsageFilter::default(), in_projects(&[P], &[]), in_projects(&["", Q], &[]), in_projects(&[P, Q], &[Q]), in_projects(&[], &[P])] {
                        for (range, group_by) in [(UsageRange::H24, UsageGroup::Thread), (UsageRange::D30, UsageGroup::Outcome)] {
                            let ask = Ask { filter: filter.clone(), tz: None, ..through(scope.clone(), range, group_by) };
                            let what = format!("{name} {tz} {range:?} {filter:?} {scope:?}");
                            let (events, from_days) = held_to(&requests, &ask, Some(false));
                            assert!(!from_days, "{what}");
                            let (days, from_days) = held_to(&requests, &ask, Some(true));
                            told += usize::from(from_days);
                            assert!(from_days, "{what}");
                            same_to_the_cent(&days, &events, &what);
                        }
                    }
                }
            }
        }
        assert_eq!(told, 5 * 4 * 5 * 2, "each read both ways");
    }

    /// While the rollups do not hold an event left out as it is (they are
    /// being made again), the rhythm is read from the events: what is left
    /// out is never told.
    #[test]
    fn a_rhythm_the_days_cannot_tell_is_read_from_the_events() {
        let (_dir, requests) = mixed("rhythm-stale", 100 * DAY_MS, 95, |_, _| true);
        let ask = Ask { filter: in_projects(&[P], &[]), ..through(EventScope { visible_threads: Some(set(&[1, 2])), ..EventScope::default() }, UsageRange::H24, UsageGroup::Thread) };
        let (before, from_days) = held_to(&requests, &ask, Some(true));
        assert!(from_days);
        // Said to be stale, though every event is held as it is.
        requests.lock().conn.execute("INSERT INTO usage_meta (key, value) VALUES ('rollups_stale', '1')", []).unwrap();
        let (stale, from_days) = held_to(&requests, &ask, Some(true));
        assert!(!from_days);
        same_to_the_cent(&stale, &before, "said to be stale");
        requests.lock().conn.execute("DELETE FROM usage_meta WHERE key = 'rollups_stale'", []).unwrap();
        assert!(held_to(&requests, &ask, Some(true)).1, "whole again");
        // Its newest event (the first written), well within the rhythm.
        for spoiled in ["UPDATE usage_event SET tier = 7 WHERE id = (SELECT MIN(id) FROM usage_event WHERE thread = ?1 AND project = (SELECT id FROM usage_dim WHERE name = ?2))", "UPDATE usage_event SET input = input + 1000000 WHERE thread = ?1 AND project = (SELECT id FROM usage_dim WHERE name = ?2)"] {
            requests.lock().conn.execute(spoiled, rusqlite::params![thr(3), P]).unwrap();
            let (after, from_days) = held_to(&requests, &ask, Some(true));
            assert!(!from_days, "{spoiled}");
            same_to_the_cent(&after, &before, spoiled);
        }
    }

    /// Days kept in another zone than the hub's (a change of it that lands
    /// between the two being read) are not the days asked for: the rhythm is
    /// read from the events, and is the same.
    #[test]
    fn a_rhythm_whose_days_are_another_zones_is_read_from_the_events() {
        let (_dir, requests) = mixed("rhythm-zone", 100 * DAY_MS, 95, |_, _| true);
        let ask = Ask { filter: in_projects(&[P], &[]), ..through(EventScope { visible_threads: Some(set(&[1, 2])), ..EventScope::default() }, UsageRange::H24, UsageGroup::Thread) };
        let (truth, _) = held_to(&requests, &ask, Some(false));
        assert!(held_to(&requests, &ask, Some(true)).1, "the premise: told by the days");
        for spoiled in ["UPDATE usage_meta SET value = 'Asia/Dubai' WHERE key = 'rollup_tz'", "DELETE FROM usage_meta WHERE key = 'rollup_tz'"] {
            assert_eq!(requests.lock().conn.execute(spoiled, []).unwrap(), 1, "{spoiled}");
            let (view, from_days) = held_to(&requests, &ask, Some(true));
            assert!(!from_days, "{spoiled}");
            assert_eq!(view, truth, "{spoiled}");
        }
    }

    /// Eighty days of one model with no price, which providers alone tell
    /// apart: each day thread 3 (not seen) through `zeta` first, so the day's
    /// rollup is kept with that; then thread 1 through `acme`, and thread 2
    /// through both. Threads 1 and 2 stop two days ago.
    fn through_two_providers(name: &str) -> (Scratch, Requests) {
        let dir = Scratch::new(name);
        let requests = Requests::open(&dir.db(), Keep { rows: 1_000_000, ms: 100 * DAY_MS }).unwrap();
        utc(&requests);
        let mut batch = Vec::new();
        for day in (0..80_i64).rev() {
            let noon = (NOW / DAY_MS - 1 - day) * DAY_MS + 12 * HOUR_MS;
            for (n, (thread, provider)) in [(3, "zeta"), (1, "acme"), (2, "zeta"), (2, "acme")].into_iter().enumerate() {
                if thread != 3 && day < 2 {
                    continue;
                }
                batch.push(RequestRecord {
                    thread: Some(thr(thread).parse().unwrap()),
                    project: Some(P.parse().unwrap()),
                    model: Some("house-model".into()),
                    provider: Some(provider.into()),
                    ..opus(noon + n as i64 * 60_000, &format!("p{day}-{n}"), Some(&format!("mp{day}-{n}")))
                });
            }
        }
        requests.write(&batch, NOW);
        let kept_with: Vec<String> = {
            let store = requests.lock();
            let mut stmt = store.conn.prepare("SELECT DISTINCT d.name FROM usage_rollup_day r JOIN usage_dim d ON d.id = r.provider").unwrap();
            let names = stmt.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
            names
        };
        assert_eq!(kept_with, ["zeta"], "the premise: a rollup says the first provider alone");
        (dir, requests)
    }

    fn rhythm_events(view: &Value) -> u64 {
        view["rhythm"]["days"].as_array().unwrap().iter().filter_map(Value::as_u64).sum()
    }

    /// Kept to a provider or without one, the rhythm counts each event by
    /// its own provider, never by the one its day's rollup is kept with: no
    /// event of a thread not seen, and every one of a thread that used two.
    #[test]
    fn a_rhythm_kept_to_a_provider_counts_each_event_by_its_own() {
        let (_dir, requests) = through_two_providers("rhythm-providers");
        let by = |include: &[&str], exclude: &[&str], projects: &[&str]| {
            let of = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
            UsageFilter { include: UsageSets { providers: of(include), projects: of(projects), ..UsageSets::default() }, exclude: UsageSets { providers: of(exclude), ..UsageSets::default() } }
        };
        // Seventy-eight days: thread 1 once by acme, thread 2 once by each.
        #[allow(clippy::type_complexity)]
        let cases: [(&[u32], &[&str], &[&str], u64); 9] = [
            (&[1, 2], &["acme"], &[], 2),
            (&[1, 2], &[], &["zeta"], 2),
            (&[1, 2], &["zeta"], &[], 1),
            (&[1, 2], &[], &["acme"], 1),
            (&[1], &["acme"], &[], 1),
            (&[1], &["zeta"], &[], 0),
            (&[2], &["acme"], &[], 1),
            (&[2], &["zeta"], &[], 1),
            (&[1, 2], &["acme", "zeta"], &[], 3),
        ];
        for (visible, include, exclude, each_day) in cases {
            for projects in [&[P][..], &[]] {
                for range in [UsageRange::H24, UsageRange::D30] {
                    let ask = Ask { filter: by(include, exclude, projects), ..through(EventScope { visible_threads: Some(set(visible)), ..EventScope::default() }, range, UsageGroup::Thread) };
                    let (view, from_days) = held_to(&requests, &ask, Some(true));
                    let what = format!("{visible:?} +{include:?} -{exclude:?} {projects:?} {range:?}");
                    assert!(!from_days, "{what}");
                    assert_eq!(rhythm_events(&view), 78 * each_day, "{what}");
                    assert_eq!(view, held_to(&requests, &ask, Some(false)).0, "{what}");
                }
            }
        }
    }

    /// A model's provider is never told from usage left out: not by the
    /// rollup it is kept in, nor by the first it was ever used through. Used
    /// in the window it is what was used there; before it alone, none is
    /// told, though the counts are whole.
    #[test]
    fn a_models_provider_is_never_a_thread_left_outs() {
        let (_dir, requests) = through_two_providers("rhythm-provider-told");
        let told = |view: &Value| -> Value {
            let id = view["dims"]["models"].as_array().unwrap().iter().find(|model| model[1] == "house-model").expect("the model")[3].clone();
            let providers = view["dims"]["providers"].as_array().unwrap();
            providers.iter().find(|provider| provider[0] == id).map_or(Value::Null, |provider| provider[1].clone())
        };
        for filter in [in_projects(&[P], &[]), UsageFilter::default()] {
            for (range, by_days) in [(UsageRange::H24, Value::Null), (UsageRange::D30, json!("acme"))] {
                let ask = Ask { filter: filter.clone(), ..through(EventScope { visible_threads: Some(set(&[1])), ..EventScope::default() }, range, UsageGroup::Thread) };
                let (events, _) = held_to(&requests, &ask, Some(false));
                assert_eq!(told(&events), "acme", "{range:?}");
                let (days, from_days) = held_to(&requests, &ask, Some(true));
                assert!(from_days);
                assert_eq!(told(&days), by_days, "{range:?}");
                assert_eq!((rhythm_events(&days), &days["rhythm"]["days"], &days["totals"]), (78, &events["rhythm"]["days"], &events["totals"]), "{range:?}");
            }
        }
        // One whose provider its name alone tells is told it as before.
        let (_dir, requests) = mixed("rhythm-provider-named", 100 * DAY_MS, 95, |_, _| true);
        let ask = Ask { filter: in_projects(&[P], &[]), ..through(EventScope { visible_threads: Some(set(&[1, 2])), ..EventScope::default() }, UsageRange::H24, UsageGroup::Thread) };
        let ((days, from_days), (events, _)) = (held_to(&requests, &ask, Some(true)), held_to(&requests, &ask, Some(false)));
        assert!(from_days);
        assert_eq!(days["dims"], events["dims"]);
    }

    /// Kept to a project and to the threads the caller sees, every part of
    /// a dashboard is what a store that only ever held those events says:
    /// nothing of a thread it does not see, whether across a wall or that no
    /// record holds, and nothing of another project.
    #[test]
    fn kept_to_a_project_it_is_what_that_projects_events_alone_say() {
        let (_whole_dir, whole) = mixed("project-whole", 100 * DAY_MS, 95, |_, _| true);
        let (_seen_dir, seen) = mixed("project-seen", 100 * DAY_MS, 95, |thread, project| project == P && !matches!(thread, 3 | 9));
        let (_all_dir, all) = mixed("project-all", 100 * DAY_MS, 95, |_, project| project == P);
        let mut scope = EventScope { visible_threads: Some(set(&[1, 2])), ..EventScope::default() };
        scope.thread_outcome.insert(thr(1), out(1));
        let same = |a: &Value, b: &Value, what: &str| {
            // (A streak told by a split alone may be longer than the rhythm.)
            for part in ["/totals", "/prior", "/rhythm/days", "/rhythm/usd", "/range/sliding24h", "/dims/threads", "/dims/outcomes", "/breakdown/thread", "/breakdown/outcome"] {
                same_to_the_cent(a.pointer(part).unwrap(), b.pointer(part).unwrap(), &format!("{what} {part}"));
            }
            assert!(a["totals"]["events"].as_u64().unwrap() > 0, "{what}");
        };
        let exact = UsageRange::Custom { from: NOW - 2 * DAY_MS - 7 * 60_000, to: NOW - 9 * 60_000 };
        for range in [UsageRange::H24, UsageRange::D7, UsageRange::D30, exact, UsageRange::Custom { from: (NOW / DAY_MS - 20) * DAY_MS, to: (NOW / DAY_MS - 3) * DAY_MS }] {
            for group_by in [UsageGroup::Thread, UsageGroup::Outcome] {
                let plain = EventScope { thread_outcome: scope.thread_outcome.clone(), ..EventScope::default() };
                let alone = seen.dashboard_cold(&through(plain, range, group_by)).unwrap();
                for days in [None, Some(true)] {
                    let (kept, _) = held_to(&whole, &Ask { filter: in_projects(&[P], &[]), ..through(scope.clone(), range, group_by) }, days);
                    same(&kept, &alone, &format!("{range:?} by {group_by:?} {days:?}"));
                    let said = kept.to_string();
                    assert!(!said.contains(&thr(3)) && !said.contains(&thr(9)), "{said}");
                }
            }
            // With no scope: the exact window and the sliding day are read
            // through the project too.
            let kept = whole.dashboard_cold(&Ask { filter: in_projects(&[P], &[]), ..ask(range) }).unwrap();
            let alone = all.dashboard_cold(&ask(range)).unwrap();
            for part in ["/totals", "/prior", "/rhythm/days", "/range/sliding24h"] {
                same_to_the_cent(kept.pointer(part).unwrap(), alone.pointer(part).unwrap(), &format!("{range:?} {part}"));
            }
        }
        // No project left to read, or one never used: nothing, whole.
        for none in [in_projects(&[P], &[P]), in_projects(&["prj_01JD0000000000000000000009"], &[]), in_projects(&["\u{0}none"], &[])] {
            for ask in [through(scope.clone(), UsageRange::H24, UsageGroup::Thread), ask(exact)] {
                let view = whole.dashboard_cold(&Ask { filter: none.clone(), ..ask }).unwrap();
                assert_eq!((view["totals"]["events"].as_u64(), view["prior"]["events"].as_u64()), (Some(0), Some(0)), "{none:?}: {view}");
                assert!(view["rhythm"]["days"].as_array().unwrap().iter().all(|day| day == 0), "{none:?}");
            }
        }
        // More projects than are read one at a time: the same.
        let many: Vec<String> = (100..100 + scoped::PROJECTS_BY_INDEX_MOST as u32 + 6).map(|n| format!("prj_01JD000000000000000000{n:04}")).collect();
        let more: Vec<RequestRecord> = many.iter().enumerate().map(|(n, project)| RequestRecord { thread: Some(thr(1).parse().unwrap()), project: Some(project.parse().unwrap()), ..opus(NOW - HOUR_MS, &format!("many{n}"), Some(&format!("mm{n}"))) }).collect();
        whole.write(&more, NOW);
        let of = |projects: &[String]| {
            let projects: Vec<&str> = projects.iter().map(String::as_str).collect();
            whole.dashboard_cold(&Ask { filter: in_projects(&projects, &[]), ..through(scope.clone(), UsageRange::H24, UsageGroup::Thread) }).unwrap()["totals"]["events"].clone()
        };
        assert_eq!((of(&many), of(&many[..3])), (json!(many.len()), json!(3)));
    }

    #[cfg(unix)]
    /// A thread's split of its busy project's last day, among ten projects'
    /// events of thirteen weeks: read in tens of milliseconds, the rhythm
    /// from the days, and the same as reading every event.
    #[test]
    fn a_days_split_of_one_project_reads_no_thirteen_weeks_of_events() {
        const EVENTS: i64 = 60_000;
        let dir = Scratch::new("project-scale");
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        let project = |n: i64| -> ProjectId { format!("prj_01JD00000000000000000000{n:02}").parse().unwrap() };
        let mut batch = Vec::with_capacity(10_000);
        for n in 0..EVENTS {
            let at = NOW - 60_000 - n * (89 * DAY_MS / EVENTS);
            // Half of it in the one asked for; a thread in fifty not seen.
            let of = if n % 2 == 0 { 0 } else { n / 2 % 9 + 1 };
            let thread = format!("thr_01JD000000000000000000{:04}", n % 200);
            batch.push(RequestRecord { thread: Some(thread.parse().unwrap()), project: Some(project(of)), ..opus(at, &format!("s{n}"), Some(&format!("ms{n}"))) });
            if batch.len() == 10_000 {
                requests.write(&batch, NOW);
                batch.clear();
            }
        }
        requests.write(&batch, NOW);
        let visible: HashSet<String> = (0..200).filter(|n| n % 50 != 0).map(|n| format!("thr_01JD000000000000000000{n:04}")).collect();
        let ask = Ask { filter: in_projects(&[project(0).as_str()], &[]), ..through(EventScope { visible_threads: Some(visible), ..EventScope::default() }, UsageRange::H24, UsageGroup::Thread) };
        let timed = |days: Option<bool>| {
            let started = super::thread_cpu_ms();
            let (view, from_days) = held_to(&requests, &ask, days);
            (super::thread_cpu_ms() - started, view, from_days)
        };
        let (events_ms, events, _) = timed(Some(false));
        let (first_ms, view, from_days) = timed(None);
        let ms = (0..5).map(|_| timed(None).0).fold(first_ms, f64::min);
        eprintln!("usage: a day of one project by thread among {EVENTS} events: {ms:.1} ms of CPU (first {first_ms:.1}), {events_ms:.1} ms with the rhythm from the events");
        assert!(from_days, "the rhythm was read from {EVENTS} events");
        same_to_the_cent(&view, &events, "from the days");
        assert!(view["totals"]["events"].as_u64().unwrap() > 0);
        assert!(ms < 500.0, "{ms:.1} ms of CPU");
    }

    #[cfg(unix)]
    /// As a live workspace is: a project with a fifth of 120 000 events of
    /// some three thousand threads, and three fifths of them, in other projects,
    /// by threads the caller does not see. What is left out elsewhere is
    /// neither counted against the project's nor read: its rhythm still
    /// comes from the days, and is the same as from the events.
    #[test]
    fn what_is_left_out_in_other_projects_costs_one_projects_split_nothing() {
        const EVENTS: i64 = 120_000;
        let dir = Scratch::new("project-live");
        let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
        utc(&requests);
        let project = |n: i64| -> ProjectId { format!("prj_01JD00000000000000000000{n:02}").parse().unwrap() };
        let thread = |n: i64| format!("thr_01JD000000000000000000{n:04}");
        let mut visible: HashSet<String> = HashSet::new();
        let (mut batch, mut elsewhere) = (Vec::with_capacity(10_000), 0);
        for n in 0..EVENTS {
            let at = NOW - 60_000 - n * (89 * DAY_MS / EVENTS);
            // Of ten: two in the project asked for, two seen elsewhere, six
            // not seen elsewhere. A thread in forty of the project's own is
            // not seen either.
            let (of, who) = match n % 10 {
                0 | 1 => (0, n / 5 % 800),
                2 | 3 => (1 + n / 10 % 3, 800 + n / 5 % 800),
                _ => (4 + n / 10 % 6, 1_600 + (n / 10 * 6 + n % 10) % 2_400),
            };
            let seen = if of == 0 { who % 40 != 0 } else { who < 1_600 };
            if seen {
                visible.insert(thread(who));
            } else if of != 0 {
                elsewhere += 1;
            }
            batch.push(RequestRecord { thread: Some(thread(who).parse().unwrap()), project: Some(project(of)), ..opus(at, &format!("l{n}"), Some(&format!("ml{n}"))) });
            if batch.len() == 10_000 {
                requests.write(&batch, NOW);
                batch.clear();
            }
        }
        assert!(batch.is_empty() && elsewhere * 2 > EVENTS, "the premise: more than half of it is left out elsewhere");
        assert!(count(&requests.lock().conn, "SELECT COUNT(DISTINCT thread) FROM usage_event") >= 3_000, "the premise: thousands of threads");
        for group_by in [UsageGroup::Thread, UsageGroup::Outcome] {
            let ask = Ask { filter: in_projects(&[project(0).as_str()], &[]), ..through(EventScope { visible_threads: Some(visible.clone()), ..EventScope::default() }, UsageRange::H24, group_by) };
            let timed = |days: Option<bool>| {
                let started = super::thread_cpu_ms();
                let (view, from_days) = held_to(&requests, &ask, days);
                (super::thread_cpu_ms() - started, view, from_days)
            };
            let (events_ms, events, _) = timed(Some(false));
            let (first_ms, view, from_days) = timed(None);
            let ms = (0..5).map(|_| timed(None).0).fold(first_ms, f64::min);
            eprintln!("usage: a day of a fifth of {EVENTS} events, three fifths left out elsewhere, by {group_by:?}: {ms:.1} ms of CPU (first {first_ms:.1}), {events_ms:.1} ms with the rhythm from the events");
            assert!(from_days, "the rhythm was read from the events");
            same_to_the_cent(&view, &events, "from the days");
            assert!(view["totals"]["events"].as_u64().unwrap() > 0);
            assert!(ms < 500.0, "{ms:.1} ms of CPU");
        }
    }

    /// What threads spent: in the order asked, one with none among them, by
    /// model, valued as the dashboard values them, and only under the
    /// project keys given.
    #[test]
    fn what_threads_spent_is_what_the_dashboard_says_of_them() {
        let (_dir, requests, _) = written("by-thread-spent");
        let asked = ThreadAsk { threads: vec![thr(2), thr(1), thr(9)], range: UsageRange::D30, tz: Some("UTC".into()), now: NOW, projects: None };
        let spent = requests.thread_usage(&asked).unwrap();
        let told: Vec<&str> = spent["threads"].as_array().unwrap().iter().map(|t| t["thread"].as_str().unwrap()).collect();
        assert_eq!(told, [thr(2), thr(1), thr(9)]);
        assert_eq!((spent["threads"][2]["events"].as_u64(), spent["threads"][2]["firstAt"].is_null()), (Some(0), true));
        let one = &spent["threads"][1];
        assert!(one["firstAt"].as_i64().unwrap() <= one["lastAt"].as_i64().unwrap());
        assert_eq!(one["byModel"][0]["model"], "claude-opus-5-5");
        assert_eq!(one["byModel"][0]["events"], one["events"]);
        assert_eq!(one["cacheWrite"].as_u64().unwrap(), one["cacheWriteShort"].as_u64().unwrap() + one["cacheWriteLong"].as_u64().unwrap());
        let dashboard = requests.dashboard_cold(&through(EventScope { include_threads: Some(set(&[1, 2])), ..EventScope::default() }, UsageRange::D30, UsageGroup::Model)).unwrap();
        for key in ["events", "input", "output", "usd", "usdSaved"] {
            assert_eq!(spent["totals"][key], dashboard["totals"][key], "{key}");
        }
        assert_eq!((spent["range"]["name"].as_str(), spent["range"]["complete"].as_bool()), (Some("30d"), Some(true)));
        // All of it: no bounds told.
        let all = requests.thread_usage(&ThreadAsk { range: UsageRange::All, ..asked.clone() }).unwrap();
        assert!(all["range"]["from"].is_null() && all["range"]["to"].is_null());
        assert!(all["totals"]["events"].as_u64().unwrap() >= spent["totals"]["events"].as_u64().unwrap());
        // Under project keys none of its usage is kept under: none of it.
        let held = requests.thread_usage(&ThreadAsk { projects: Some(HashSet::from(["prj_01JD0000000000000000000009".to_owned()])), ..asked.clone() }).unwrap();
        assert_eq!(held["totals"]["events"], 0);
        let own = requests.thread_usage(&ThreadAsk { projects: Some(HashSet::from([String::new()])), ..asked }).unwrap();
        assert_eq!(own["totals"]["events"], spent["totals"]["events"], "its usage outside projects is the workspace's own");
    }

    /// The window before, kept to some threads, is read only while all of
    /// it is still kept: past where the events were cut it is none
    /// (`"prior": null`), never a smaller sum told as the change. A split
    /// alone takes the rollups' own window before, rhythm and streak, so
    /// they stay whole past the events kept.
    #[test]
    fn a_filtered_window_before_is_none_once_its_events_were_cut() {
        let dir = Scratch::new("by-thread-cut");
        let requests = Requests::open(&dir.db(), Keep { rows: 1_000_000, ms: 10 * DAY_MS }).unwrap();
        utc(&requests);
        let (one, two) = (ThreadId::parse(&thr(1)).unwrap(), ThreadId::parse(&thr(2)).unwrap());
        let mut batch = Vec::new();
        // Every six hours for twenty days, each thread.
        for n in 0..80_i64 {
            let at = NOW - n * 6 * HOUR_MS - 60_000;
            for thread in [&one, &two] {
                batch.push(pill_gateway::hub::RequestRecord { thread: Some(thread.clone()), ..opus(at, &format!("c{n}-{thread}"), Some(&format!("m{n}-{thread}"))) });
            }
        }
        requests.write(&batch, NOW);
        requests.cut(NOW);
        let kept_to_one = || EventScope { include_threads: Some(set(&[1])), ..EventScope::default() };
        // 7 d: the week before began 14 days ago, before the cut ten days ago.
        let week = requests.dashboard_cold(&through(kept_to_one(), UsageRange::D7, UsageGroup::Thread)).unwrap();
        assert!(week["totals"]["events"].as_u64().unwrap() > 0, "{week}");
        assert_eq!(week["prior"], Value::Null, "{}", week["prior"]);
        let left_out = requests.dashboard_cold(&through(EventScope { exclude_threads: set(&[2]), ..EventScope::default() }, UsageRange::D7, UsageGroup::Model)).unwrap();
        assert_eq!(left_out["prior"], Value::Null, "an exclude too: {}", left_out["prior"]);
        // 24 h: the day before is all kept, and read.
        let day = requests.dashboard_cold(&through(kept_to_one(), UsageRange::H24, UsageGroup::Thread)).unwrap();
        assert_eq!(day["prior"]["events"], 4, "{}", day["prior"]);
        let custom = UsageRange::Custom { from: NOW - 3 * DAY_MS, to: NOW - DAY_MS };
        let within = requests.dashboard_cold(&through(kept_to_one(), custom, UsageGroup::Model)).unwrap();
        assert_eq!(within["prior"]["events"], 8, "{}", within["prior"]);
        // A split alone: the rollups' own window before, rhythm and streak,
        // whole past the cut.
        for range in [UsageRange::H24, UsageRange::D7, UsageRange::D30] {
            let rollups = requests.dashboard_cold(&ask(range)).unwrap();
            let split = requests.dashboard_cold(&through(EventScope::default(), range, UsageGroup::Thread)).unwrap();
            assert!(!split["prior"].is_null(), "{range:?}");
            assert_eq!(split["prior"], rollups["prior"], "{range:?}");
            assert_eq!(split["rhythm"], rollups["rhythm"], "{range:?}");
            assert_eq!(split["groupBy"], "thread");
        }
        let rollups = requests.dashboard_cold(&ask(UsageRange::D7)).unwrap();
        // Seven whole days, four requests a day of each thread.
        assert_eq!(rollups["prior"]["events"].as_u64(), Some(7 * 4 * 2), "the rollups keep the week before the cut: {}", rollups["prior"]);
        let days = |v: &Value| v["rhythm"]["days"].as_array().unwrap().iter().filter(|d| d.as_u64().unwrap() > 0).count();
        assert!(days(&rollups) >= 20, "{}", rollups["rhythm"]);
    }

    #[cfg(unix)]
    /// A million events of 500 threads over 90 days, read cold through the
    /// events: a split alone, ten threads, ten threads' spend, and a read of
    /// the rollups while a slow read of the events runs, never held behind
    /// it. Wall-clock and the read's own CPU time are printed.
    ///
    /// `cargo test --release -p pill-hub --lib usage::tests::by_thread::a_million_events_read_through_the_events -- --ignored --nocapture`
    #[test]
    #[ignore = "a bench: a million events, run by hand in an optimised build"]
    fn a_million_events_read_through_the_events() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Instant;

        use super::thread_cpu_ms;

        const EVENTS: i64 = 1_000_000;
        const THREADS: i64 = 500;
        let dir = Scratch::new("by-thread-million");
        let requests = Requests::open(&dir.db(), Keep { rows: 2_000_000, ms: 100 * DAY_MS }).unwrap();
        utc(&requests);
        let name = |n: i64| format!("thr_01JD000000000000000000{n:04}");
        let threads: Vec<ThreadId> = (0..THREADS).map(|n| ThreadId::parse(&name(n)).unwrap()).collect();
        let started = Instant::now();
        let step = 90 * DAY_MS / EVENTS;
        let mut batch = Vec::with_capacity(10_000);
        for n in 0..EVENTS {
            let at = NOW - 60_000 - n * step;
            let thread = &threads[(n % THREADS) as usize];
            let mut record = pill_gateway::hub::RequestRecord { thread: Some(thread.clone()), ..opus(at, &format!("b{n}"), Some(&format!("mb{n}"))) };
            record.project = Some(format!("prj_01JD00000000000000000000{:02}", n % 8).parse().unwrap());
            batch.push(record);
            if batch.len() == 10_000 {
                requests.write(&batch, NOW);
                batch.clear();
            }
        }
        requests.write(&batch, NOW);
        eprintln!("usage 1M bench: wrote {EVENTS} events of {THREADS} threads over 90 days in {:.1} s", started.elapsed().as_secs_f64());
        let all = requests.dashboard_cold(&ask(UsageRange::All)).unwrap();
        assert_eq!(all["totals"]["events"].as_i64(), Some(EVENTS), "every event written");

        let timed = |label: &str, read: &dyn Fn() -> Value| -> (f64, Value) {
            let (wall, cpu) = (Instant::now(), thread_cpu_ms());
            let got = read();
            let (cpu, wall) = (thread_cpu_ms() - cpu, wall.elapsed().as_secs_f64() * 1000.0);
            eprintln!("usage 1M bench: {label}: {wall:.1} ms wall, {cpu:.1} ms CPU, {} events", got["totals"]["events"]);
            (wall, got)
        };
        let ten: HashSet<String> = threads.iter().take(10).map(ToString::to_string).collect();
        // (i) A split alone, by thread: the window's events alone, the
        // window before and the rhythm from the rollups.
        for range in [UsageRange::H24, UsageRange::D7] {
            let (_, got) = timed(&format!("unfiltered {range:?} group_by thread"), &|| (*requests.dashboard_cold(&through(EventScope::default(), range, UsageGroup::Thread)).unwrap()).clone());
            assert_eq!(got["dims"]["threads"].as_array().unwrap().len(), THREADS as usize, "{range:?}");
            assert!(!got["prior"].is_null());
        }
        // (ii) Ten threads, 7 d: one seek of each.
        let (_, got) = timed("10-thread filtered D7 group_by thread (BY_THREAD)", &|| {
            (*requests.dashboard_cold(&through(EventScope { include_threads: Some(ten.clone()), ..EventScope::default() }, UsageRange::D7, UsageGroup::Thread)).unwrap()).clone()
        });
        assert_eq!(got["dims"]["threads"].as_array().unwrap().len(), 10);
        // (iii) Ten threads' spend, all of it and 7 d.
        let asked = ThreadAsk { threads: ten.iter().cloned().collect(), range: UsageRange::All, tz: Some("UTC".into()), now: NOW, projects: None };
        let (_, got) = timed("10-thread usage_thread All", &|| requests.thread_usage(&asked).unwrap());
        assert_eq!(got["totals"]["events"].as_i64(), Some(EVENTS / THREADS * 10));
        timed("10-thread usage_thread D7", &|| requests.thread_usage(&ThreadAsk { range: UsageRange::D7, ..asked.clone() }).unwrap());
        // A slow read of the events: a split of all 90 days kept to 400
        // threads, read one event at a time.
        let many: HashSet<String> = threads.iter().take(400).map(ToString::to_string).collect();
        let slow = || requests.dashboard_cold(&through(EventScope { include_threads: Some(many.clone()), ..EventScope::default() }, UsageRange::D90, UsageGroup::Thread)).unwrap();
        let (slow_alone, _) = timed("slow scoped read alone (400 threads, D90)", &|| (*slow()).clone());
        let rollup_ask = Ask { group_by: UsageGroup::Model, ..ask(UsageRange::D7) };
        let (rollup_alone, _) = timed("rollup dashboard_cold D7 alone", &|| (*requests.dashboard_cold(&rollup_ask).unwrap()).clone());
        // (iv) The rollups read while the slow read runs: never behind it.
        let done = AtomicBool::new(false);
        let barrier = std::sync::Barrier::new(2);
        let (rollup_during, slow_during, rollup_finished_first) = std::thread::scope(|s| {
            let scanning = s.spawn(|| {
                barrier.wait();
                let started = Instant::now();
                slow();
                done.store(true, Ordering::Release);
                started.elapsed().as_secs_f64() * 1000.0
            });
            barrier.wait();
            // Let the slow read take its reader first.
            std::thread::sleep(std::time::Duration::from_millis(20));
            let (wall, cpu) = (Instant::now(), thread_cpu_ms());
            requests.dashboard_cold(&rollup_ask).unwrap();
            let (cpu, wall) = (thread_cpu_ms() - cpu, wall.elapsed().as_secs_f64() * 1000.0);
            let first = !done.load(Ordering::Acquire);
            eprintln!("usage 1M bench: rollup dashboard_cold D7 during the slow scoped read: {wall:.1} ms wall, {cpu:.1} ms CPU, finished first: {first}");
            (wall, scanning.join().unwrap(), first)
        });
        eprintln!("usage 1M bench: slow scoped read alone {slow_alone:.1} ms, during {slow_during:.1} ms; rollup alone {rollup_alone:.1} ms, during {rollup_during:.1} ms");
        assert!(rollup_finished_first, "the rollups' read waited on the events' read: {rollup_during:.1} ms against {slow_during:.1} ms");
    }
}

// ------------------------------------------- a check-in's token signal

/// A project's request at `at`: `input` fresh, `read` from the cache.
fn of_project(project: &pill_proto::ProjectId, at: Millis, id: &str, input: u64, read: u64) -> RequestRecord {
    RequestRecord { project: Some(project.clone()), ..acme(at, id, input, read, 1_000) }
}

/// A project's check-in hears of its token use only past the bar: a day
/// under half a million tokens, or one that reads its cache well and burns
/// no more than the day before did, says nothing at all.
#[test]
fn a_projects_token_signal_is_silent_when_healthy_and_says_a_cold_cache_or_a_spike() {
    let dir = Scratch::new("token-signal");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let project: pill_proto::ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let other: pill_proto::ProjectId = "prj_01JD0000000000000000000002".parse().unwrap();
    // Never used: nothing.
    assert_eq!(requests.project_token_signal(&project, NOW), None);
    // Under the bar, however cold its cache: nothing.
    requests.write(&[of_project(&project, NOW - HOUR_MS, "req_small", 300_000, 0)], NOW);
    assert_eq!(requests.project_token_signal(&project, NOW), None);
    // Over it, reading its cache well, nothing the day before: nothing.
    requests.write(&[of_project(&project, NOW - 2 * HOUR_MS, "req_warm", 10_000, 900_000)], NOW);
    assert_eq!(requests.project_token_signal(&project, NOW), None);
    // Another project's cold day is its own.
    requests.write(&[of_project(&other, NOW - HOUR_MS, "req_other", 2_000_000, 0)], NOW);
    assert_eq!(requests.project_token_signal(&project, NOW), None);
    let cold = requests.project_token_signal(&other, NOW).unwrap();
    assert!(cold.starts_with("Usage friction: 24h token cache hit 0% (2.0M tokens)"), "{cold}");
    // The day before, well cached, and a day now twice as large: a spike.
    requests.write(&[of_project(&project, NOW - 30 * HOUR_MS, "req_before", 10_000, 600_000)], NOW);
    let spike = requests.project_token_signal(&project, NOW).unwrap();
    assert!(spike.contains("24h token burn +"), "{spike}");
    assert!(!spike.contains("cache hit"), "a warm cache is not said: {spike}");
    // Past 48 hours is neither day.
    assert_eq!(requests.project_token_signal(&project, NOW + 3 * DAY_MS), None);
}

/// Reasoning is part of a request's output, never counted beside it: a day
/// whose output is as large as the day before's, however much more of it
/// was reasoning, burns no more.
#[test]
fn a_projects_token_burn_never_counts_reasoning_twice() {
    let dir = Scratch::new("token-signal-reasoning");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let project: pill_proto::ProjectId = "prj_01JD0000000000000000000003".parse().unwrap();
    let thinking = |at: Millis, id: &str, reasoning: u64| RequestRecord {
        project: Some(project.clone()),
        sizes: Sizes { input: Some(10_000), output: Some(600_000), reasoning: Some(reasoning), ..Sizes::default() },
        ..acme(at, id, 0, 0, 0)
    };
    requests.write(&[thinking(NOW - 30 * HOUR_MS, "req_plain", 0), thinking(NOW - HOUR_MS, "req_thinking", 500_000)], NOW);
    assert_eq!(requests.project_token_signal(&project, NOW), None, "a flat output with more reasoning in it is no spike");
}

#[test]
fn a_token_day_is_said_against_the_day_before_only_past_each_bar() {
    let day = |input, cache_read| TokenDay { input, cache_read, ..TokenDay::default() };
    assert_eq!(token_signal(&day(499_999, 0), &TokenDay::default()), None, "under the bar");
    assert_eq!(token_signal(&day(250_000, 250_000), &TokenDay::default()), None, "50% is not under 50%");
    assert_eq!(token_signal(&day(260_000, 240_000), &TokenDay::default()).as_deref(), Some("Usage friction: 24h token cache hit 48% (500k tokens)"));
    assert_eq!(token_signal(&day(100_000, 1_400_000), &day(100_000, 1_000_000)), None, "+36% is not said");
    assert_eq!(token_signal(&day(100_000, 1_400_000), &day(0, 1_000_000)).as_deref(), Some("Usage friction: 24h token burn +50% (1.5M vs 1.0M)"));
    assert_eq!(token_signal(&day(100_000, 1_400_000), &day(0, 400_000)), None, "a quiet day before is no base");
    assert_eq!(
        token_signal(&day(1_000_000, 200_000), &day(100_000, 600_000)).as_deref(),
        Some("Usage friction: 24h token cache hit 16% (1.2M tokens); 24h token burn +71% (1.2M vs 700k)")
    );
}

/// `#14206 R1`: usage of work behind a wall no one can see (a parent not in
/// the record, or past `ROOT_DEPTH`: `Reaching::unknown_wall`) is kept under
/// `UNKNOWN_WALL_KEY`, whatever project the thread names: never under the
/// workspace's own usage outside projects (`""`), an open project's, or a
/// real compartment's. So a read kept to any of those never adds it in.
#[test]
fn usage_behind_an_unknown_wall_is_kept_apart_from_every_project_and_compartment() {
    use pill_proto::{ReachCtx, Reaching};
    let open: pill_proto::ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let sealed_c: pill_proto::CompartmentId = "cmp_01JD0000000000000000000002".parse().unwrap();
    let missing = ReachCtx { sealed: true, root: Some("thr_01JD0000000000000000000003".parse().unwrap()), ..ReachCtx::default() };
    let behind = |own: ReachCtx| Reaching { own, root: missing.clone(), between: Vec::new() };
    let open_ctx = ReachCtx { project: Some(open.clone()), ..ReachCtx::default() };
    let sealed_ctx = ReachCtx { compartment: Some(sealed_c.clone()), sealed: true, ..ReachCtx::default() };

    // Behind the unknown wall: outside projects, and in an open project.
    assert_eq!(ingest::placed_key(None, &behind(ReachCtx::default())), ingest::UNKNOWN_WALL_KEY);
    assert_eq!(ingest::placed_key(Some(&open), &behind(open_ctx.clone())), ingest::UNKNOWN_WALL_KEY);
    // Beside a known sealed side too.
    assert_eq!(ingest::placed_key(None, &behind(sealed_ctx.clone())), ingest::UNKNOWN_WALL_KEY);
    // As before otherwise.
    assert_eq!(ingest::placed_key(None, &Reaching::work(ReachCtx::default())), "");
    assert_eq!(ingest::placed_key(Some(&open), &Reaching::work(open_ctx)), open.to_string());
    assert_eq!(ingest::placed_key(None, &Reaching { own: ReachCtx::default(), root: sealed_ctx, between: Vec::new() }), ingest::project_key(None, Some(&sealed_c)));
    // A compartment's key naming none: never any project's, nor a real one's.
    assert!(ingest::UNKNOWN_WALL_KEY.starts_with(ingest::COMPARTMENT_KEY));
    assert_ne!(ingest::UNKNOWN_WALL_KEY, ingest::project_key(None, Some(&sealed_c)));
    assert!(pill_proto::CompartmentId::parse(&ingest::UNKNOWN_WALL_KEY[ingest::COMPARTMENT_KEY.len()..]).is_err());

    // Kept so, it is read by no project's, no compartment's and not the
    // workspace's own usage outside projects; the member reads it.
    let dir = Scratch::new("unknown-wall-usage");
    let requests = Requests::open(&dir.db(), Keep::default()).unwrap();
    utc(&requests);
    let mut ids = IdGen::new();
    let (lost, home): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
    let places = HashMap::from([
        (lost.to_string(), Placed { role: "a-role".into(), project: ingest::UNKNOWN_WALL_KEY.into() }),
        (home.to_string(), Placed { role: "a-role".into(), project: String::new() }),
    ]);
    let at = NOW - HOUR_MS;
    let on = |thread: &ThreadId, key: &str, at: Millis| ImportedUsage { thread: Some(thread.to_string()), ..claude_import(key, at, 5) };
    requests.import_placed("nod_a", &frame(1, vec![on(&lost, "msg:anthropic:lost", at), on(&home, "msg:anthropic:home", at + 1_000)]), NOW, &places).unwrap();
    let only = |projects: Vec<String>| Ask { filter: UsageFilter { include: UsageSets { projects, ..UsageSets::default() }, ..UsageFilter::default() }, ..ask(UsageRange::D7) };
    for (what, keys) in [("outside projects", vec![String::new()]), ("the open project", vec![open.to_string()]), ("the sealed compartment", vec![ingest::project_key(None, Some(&sealed_c))])] {
        let read = requests.dashboard(&only(keys)).unwrap();
        let expected = if what == "outside projects" { 1 } else { 0 };
        assert_eq!(read["totals"]["events"], expected, "{what}: {}", read["totals"]);
    }
    assert_eq!(requests.dashboard(&ask(UsageRange::D7)).unwrap()["totals"]["events"], 2, "the member reads both");
}
