//! Antigravity's limits, as `retrieveUserQuotaSummary` gives them, made
//! into an account's windows.
//!
//! The summary has groups (Gemini, Gemini Argon, Claude & GPT), each with
//! buckets of a span (`5h`, `weekly`, `daily`) and the share left. Each
//! group is one family of the descriptor (`quota.families`), so a window's
//! name (`gemini-5h`, `3p-week`) is the same on every account of the
//! provider and "combined limits" can pool them. A window covers the
//! account's models whose names there the family takes. A 5h bucket that
//! is switched off means the week's limit was hit: it reads as used up. A
//! free account's 5h and per-model figures mean little, so only its weekly
//! buckets are kept.
//!
//! Where the summary cannot be had, `fetchAvailableModels` gives each
//! model's share left: one window per model.
//!
//! The summary also lists the account's banked resets (`bankedResets[]`),
//! each naming the buckets it refills: those are mapped to the windows
//! above, so a reset says which windows and models it clears.

use std::collections::BTreeMap;

use pill_proto::{Millis, ResetIneligibleReason, SavedReset, Window, WindowKind};
use serde_json::Value;

use crate::providers::Family;

fn rfc3339(value: Option<&Value>) -> Option<Millis> {
    value.and_then(Value::as_str).and_then(pill_gateway::pick::rfc3339)
}

fn used_of(left: Option<f64>) -> f64 {
    (1.0 - left.unwrap_or(0.0)).clamp(0.0, 1.0)
}

/// The account's models (by its names) whose names there a family takes.
fn models_of(family: &Family, models: &BTreeMap<String, String>) -> Vec<String> {
    models.iter().filter(|(_, there)| family.takes_model(there)).map(|(name, _)| name.clone()).collect()
}

/// The windows in a quota summary.
pub fn from_summary(summary: &Value, families: &[Family], models: &BTreeMap<String, String>, free: bool, now: Millis) -> Vec<Window> {
    let mut windows: Vec<Window> = Vec::new();
    let groups = summary.get("groups").and_then(Value::as_array).cloned().unwrap_or_default();
    for group in &groups {
        let name = group.get("displayName").or_else(|| group.get("name")).and_then(Value::as_str).unwrap_or_default();
        let Some(family) = families.iter().find(|f| f.takes_group(name)) else { continue };
        let covered = models_of(family, models);
        for bucket in group.get("buckets").and_then(Value::as_array).into_iter().flatten() {
            let span = bucket.get("window").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
            let suffix = match span.as_str() {
                "5h" => "5h",
                "weekly" | "week" | "7d" => "week",
                "daily" | "day" | "1d" => "day",
                _ => continue,
            };
            if free && suffix != "week" {
                continue;
            }
            let disabled = bucket.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            let used = if disabled && suffix == "5h" { 1.0 } else { used_of(bucket.get("remainingFraction").and_then(Value::as_f64)) };
            let window = Window {
                name: format!("{}-{suffix}", family.name),
                kind: WindowKind::Scoped { models: covered.clone() },
                used,
                resets_at: rfc3339(bucket.get("resetTime")),
                read_at: Some(now),
                error: None,
                allowance: None,
            };
            // Two groups of one family: the fuller one stands.
            match windows.iter_mut().find(|w| w.name == window.name) {
                Some(before) if before.used >= window.used => {}
                Some(before) => *before = window,
                None => windows.push(window),
            }
        }
    }
    windows
}

/// What a bucket id stands for: its window's name, and the family and
/// models of that window.
struct Bucket {
    window: String,
    family: String,
    models: Vec<String>,
}

/// Each bucket of the summary by its id, as its window is named.
fn buckets(summary: &Value, families: &[Family], models: &BTreeMap<String, String>) -> BTreeMap<String, Bucket> {
    let mut out = BTreeMap::new();
    for group in summary.get("groups").and_then(Value::as_array).into_iter().flatten() {
        let name = group.get("displayName").or_else(|| group.get("name")).and_then(Value::as_str).unwrap_or_default();
        let Some(family) = families.iter().find(|f| f.takes_group(name)) else { continue };
        for bucket in group.get("buckets").and_then(Value::as_array).into_iter().flatten() {
            let Some(id) = bucket.get("bucketId").and_then(Value::as_str) else { continue };
            let span = bucket.get("window").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
            let suffix = match span.as_str() {
                "5h" => "5h",
                "weekly" | "week" | "7d" => "week",
                "daily" | "day" | "1d" => "day",
                _ => continue,
            };
            out.insert(id.to_owned(), Bucket { window: format!("{}-{suffix}", family.name), family: family.name.clone(), models: models_of(family, models) });
        }
    }
    out
}

/// A count that a JSON answer may give as a number or as a string (proto's
/// 64-bit integers).
fn count(value: Option<&Value>) -> Option<u32> {
    match value? {
        Value::Number(n) => n.as_u64().map(|n| n.min(u32::MAX as u64) as u32),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// Why a banked reset cannot be claimed, as the summary says it: by name
/// or by number.
fn ineligible(value: Option<&Value>, claimable: bool) -> Option<ResetIneligibleReason> {
    if claimable {
        return None;
    }
    let below = match value {
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        Some(Value::String(s)) => s.ends_with("USAGE_BELOW_THRESHOLD") || s == "1",
        _ => false,
    };
    Some(if below { ResetIneligibleReason::UsageBelowThreshold } else { ResetIneligibleReason::Other("not claimable now".into()) })
}

/// The banked resets in a quota summary (`bankedResets[]`), each with the
/// windows its buckets are and the models they cover. One whose buckets
/// are all of one family is that family's (`gemini`, `3p`); one over more
/// is `all`. A reset is taken to keep its windows' clocks (`restarts_week`
/// false) unless the hub saw a claim move them (`restarts`).
pub fn banked_from_summary(summary: &Value, families: &[Family], models: &BTreeMap<String, String>, restarts: &dyn Fn(&str) -> bool, now: Millis) -> Vec<SavedReset> {
    let buckets = buckets(summary, families, models);
    let mut out = Vec::new();
    for banked in summary.get("bankedResets").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = banked.get("resetId").and_then(Value::as_str).filter(|id| !id.is_empty()) else { continue };
        // Proto's JSON leaves out a count of 0: none said is none left.
        let left = count(banked.get("remainingCount")).unwrap_or(0);
        let expires_at = rfc3339(banked.get("expireTime"));
        if left == 0 || expires_at.is_some_and(|at| at <= now) {
            continue;
        }
        let mut windows: Vec<String> = Vec::new();
        let mut covered: Vec<String> = Vec::new();
        let mut scopes: Vec<String> = Vec::new();
        let mut unknown: Vec<String> = Vec::new();
        for bucket in banked.get("bucketIds").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let Some(b) = buckets.get(bucket) else {
                unknown.push(bucket.to_owned());
                continue;
            };
            if !windows.contains(&b.window) {
                windows.push(b.window.clone());
            }
            covered.extend(b.models.iter().cloned());
            if !scopes.contains(&b.family) {
                scopes.push(b.family.clone());
            }
        }
        // The week's window first: it names the reset.
        windows.sort_by_key(|w| (!w.ends_with("-week"), w.clone()));
        covered.sort();
        covered.dedup();
        let scope = match scopes.as_slice() {
            // No bucket the hub knows: not every model, and no window it
            // clears. Its own bucket ids stand for what it covers, so
            // nothing takes it for an all-model reset.
            [] => "unknown".to_owned(),
            [one] => one.clone(),
            _ => "all".to_owned(),
        };
        if scope == "unknown" {
            covered = unknown;
        }
        let claimable = banked.get("claimable").and_then(Value::as_bool).unwrap_or(false);
        out.push(SavedReset {
            id: id.to_owned(),
            label: banked.get("displayLabel").and_then(Value::as_str).unwrap_or_default().to_owned(),
            clears: windows.first().cloned().unwrap_or_default(),
            clears_windows: windows,
            // Every family named: all of the account's models.
            models: if scope == "all" { Vec::new() } else { covered },
            restarts_week: restarts(&scope),
            scope,
            left,
            expires_at,
            usable: claimable,
            ineligible_reason: ineligible(banked.get("ineligibleReason"), claimable),
            ..SavedReset::default()
        });
    }
    out
}

/// The windows in a `fetchAvailableModels` answer: one per model of the
/// account's that has a share left. The account's models go by base name and
/// Cloud Code lists a slug per effort: each slug is its base name's, by what
/// the descriptor calls it (`known`), and the one with the least left says
/// the model's.
pub fn from_models(answer: &Value, models: &BTreeMap<String, String>, known: &BTreeMap<String, String>, now: Millis) -> Vec<Window> {
    let Some(listed) = answer.get("models").and_then(Value::as_object) else { return Vec::new() };
    let left = |info: &Value| info.get("remainingFraction").and_then(Value::as_f64).unwrap_or(0.0);
    let mut slugs: BTreeMap<String, &Value> = BTreeMap::new();
    for (id, info) in listed.iter().filter_map(|(id, m)| Some((id, m.get("quotaInfo")?))) {
        for (name, _) in super::discover::names_of(id, known) {
            let Some((base, _)) = crate::antigravity_base(&name) else { continue };
            let least = slugs.entry(base).or_insert(info);
            if left(info) < left(least) {
                *least = info;
            }
        }
    }
    let mut windows = Vec::new();
    for (name, there) in models {
        // By base name first: Cloud Code may list the bare name beside its
        // slugs, and it is one of those weighed there.
        let own = || listed.get(there).or_else(|| listed.get(name)).and_then(|m| m.get("quotaInfo"));
        let Some(info) = slugs.get(name).copied().or_else(own) else { continue };
        windows.push(Window {
            name: format!("{name}-quota"),
            kind: WindowKind::Scoped { models: vec![name.clone()] },
            used: used_of(info.get("remainingFraction").and_then(Value::as_f64)),
            resets_at: rfc3339(info.get("resetTime")),
            read_at: Some(now),
            error: None,
            allowance: None,
        });
    }
    windows
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn setup() -> (Vec<Family>, BTreeMap<String, String>) {
        let ag = crate::providers::registry().find("google-antigravity").unwrap();
        let families = ag.quota.as_ref().unwrap().families.clone();
        (families, ag.models.clone())
    }

    fn summary() -> Value {
        json!({"groups": [
            {"displayName": "Gemini", "buckets": [
                {"bucketId": "g5", "window": "5h", "remainingFraction": 0.75, "resetTime": "2026-11-26T15:00:00Z"},
                {"bucketId": "gw", "window": "weekly", "remainingFraction": 0.4, "resetTime": "2026-11-30T00:00:00Z"}]},
            {"displayName": "Gemini Argon", "buckets": [
                {"window": "5h", "remainingFraction": 0.9, "disabled": true},
                {"window": "weekly", "remainingFraction": 0.0}]},
            {"displayName": "Claude & GPT", "buckets": [
                {"window": "5h", "remainingFraction": 1.0},
                {"window": "weekly", "remainingFraction": 0.5}]},
            {"displayName": "Something new", "buckets": [{"window": "5h", "remainingFraction": 0.1}]}
        ]})
    }

    fn named<'a>(windows: &'a [Window], name: &str) -> &'a Window {
        windows.iter().find(|w| w.name == name).unwrap_or_else(|| panic!("no {name} in {windows:?}"))
    }

    fn covers(window: &Window, model: &str) -> bool {
        matches!(&window.kind, WindowKind::Scoped { models } if models.iter().any(|m| m == model))
    }

    #[test]
    fn each_family_has_a_5h_and_a_weekly_window_over_its_own_models() {
        let (families, models) = setup();
        let windows = from_summary(&summary(), &families, &models, false, 7);
        let names: Vec<&str> = windows.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["gemini-5h", "gemini-week", "gemini-argon-5h", "gemini-argon-week", "3p-5h", "3p-week"]);
        let g5 = named(&windows, "gemini-5h");
        assert!((g5.used - 0.25).abs() < 1e-9);
        assert_eq!(g5.resets_at, pill_gateway::pick::rfc3339("2026-11-26T15:00:00Z"));
        assert_eq!(g5.read_at, Some(7));
        assert!(covers(g5, "gemini-4-neon-high") && !covers(g5, "gemini-4-argon-high") && !covers(g5, "claude-opus-5-5"));
        let argon = named(&windows, "gemini-argon-5h");
        assert!(covers(argon, "gemini-4-argon-high") && !covers(argon, "gemini-4-neon-high"));
        // Switched off: the week's limit was hit.
        assert_eq!(argon.used, 1.0);
        assert_eq!(named(&windows, "gemini-argon-week").used, 1.0);
        let third = named(&windows, "3p-week");
        assert!(covers(third, "claude-opus-5-5") && covers(third, "gpt-oss-120b-medium") && !covers(third, "gemini-3.1-pro-high"));
    }

    fn banked() -> Value {
        let mut s = summary();
        s["bankedResets"] = json!([
            {"resetId": "rg", "displayLabel": "Gemini Quota Reset", "expireTime": "2026-12-01T00:00:00Z", "claimable": true,
             "ineligibleReason": "QUOTA_SUMMARY_BANKED_RESET_INELIGIBLE_REASON_UNSPECIFIED", "remainingCount": "2", "bucketIds": ["g5", "gw"]},
            {"resetId": "rt", "displayLabel": "Claude & GPT reset", "expireTime": "2026-11-28T00:00:00Z", "claimable": false,
             "ineligibleReason": 1, "remainingCount": 1, "bucketIds": ["t5", "tw"]},
            {"resetId": "ra", "displayLabel": "Every model", "claimable": false, "ineligibleReason": "QUOTA_SUMMARY_BANKED_RESET_INELIGIBLE_REASON_USAGE_BELOW_THRESHOLD",
             "remainingCount": 1, "bucketIds": ["gw", "tw"]},
            {"resetId": "gone", "expireTime": "2020-01-01T00:00:00Z", "claimable": true, "remainingCount": 1, "bucketIds": ["gw"]},
            {"resetId": "none-left", "claimable": true, "remainingCount": 0, "bucketIds": ["gw"]}
        ]);
        s["groups"][2]["buckets"][0]["bucketId"] = json!("t5");
        s["groups"][2]["buckets"][1]["bucketId"] = json!("tw");
        s
    }

    #[test]
    fn banked_resets_name_the_windows_and_models_their_buckets_are() {
        let (families, models) = setup();
        let now = pill_gateway::pick::rfc3339("2026-11-26T12:00:00Z").unwrap();
        let resets = banked_from_summary(&banked(), &families, &models, &|_| false, now);
        assert_eq!(resets.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["rg", "rt", "ra"], "lapsed and spent ones are left out");
        let g = &resets[0];
        assert_eq!((g.label.as_str(), g.clears.as_str(), g.scope.as_str(), g.left), ("Gemini Quota Reset", "gemini-week", "gemini", 2));
        assert_eq!(g.clears_windows, ["gemini-week", "gemini-5h"]);
        assert!(g.usable && g.ineligible_reason.is_none() && !g.restarts_week);
        assert!(g.models.iter().any(|m| m == "gemini-4-neon-high") && !g.models.iter().any(|m| m.contains("argon") || m.starts_with("claude")));
        assert_eq!(g.expires_at, pill_gateway::pick::rfc3339("2026-12-01T00:00:00Z"));
        let t = &resets[1];
        assert_eq!((t.scope.as_str(), t.usable), ("3p", false));
        assert_eq!(t.ineligible_reason, Some(ResetIneligibleReason::UsageBelowThreshold));
        assert!(t.models.iter().any(|m| m == "claude-opus-5-5") && t.models.iter().any(|m| m.starts_with("gpt-")));
        let a = &resets[2];
        assert_eq!((a.scope.as_str(), a.clears_windows.clone()), ("all", vec!["3p-week".to_string(), "gemini-week".to_string()]));
        assert!(a.models.is_empty(), "every family: all models");
        assert_eq!(a.ineligible_reason, Some(ResetIneligibleReason::UsageBelowThreshold));
        // A claim seen to move the clock marks the scope's resets so.
        let seen = banked_from_summary(&banked(), &families, &models, &|scope| scope == "gemini", now);
        assert!(seen[0].restarts_week && !seen[1].restarts_week);
        assert!(banked_from_summary(&summary(), &families, &models, &|_| false, now).is_empty());
    }

    #[test]
    fn a_reset_with_no_count_has_none_left_and_one_of_unknown_buckets_is_not_every_model() {
        let (families, models) = setup();
        let now = pill_gateway::pick::rfc3339("2026-11-26T12:00:00Z").unwrap();
        let mut s = summary();
        s["bankedResets"] = json!([
            // Spent: proto's JSON leaves its 0 out.
            {"resetId": "used-up", "claimable": false, "bucketIds": ["gw"]},
            {"resetId": "odd", "claimable": true, "remainingCount": 1, "bucketIds": ["zz-5h", "zz-week"]}
        ]);
        let resets = banked_from_summary(&s, &families, &models, &|_| false, now);
        assert_eq!(resets.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["odd"]);
        let odd = &resets[0];
        assert_eq!(odd.scope, "unknown");
        assert!(odd.clears_windows.is_empty() && odd.clears.is_empty(), "{odd:?}");
        assert_eq!(odd.models, ["zz-5h", "zz-week"], "its own buckets, never every model");
    }

    #[test]
    fn a_free_account_keeps_only_its_weekly_windows() {
        let (families, models) = setup();
        let windows = from_summary(&summary(), &families, &models, true, 0);
        assert!(windows.iter().all(|w| w.name.ends_with("-week")), "{windows:?}");
        assert_eq!(windows.len(), 3);
    }

    #[test]
    fn the_models_fallback_gives_one_window_per_model() {
        let (_, models) = setup();
        let answer = json!({"models": {
            "gemini-4-neon-high(high)": {"displayName": "x", "quotaInfo": {"remainingFraction": 0.2, "resetTime": "2026-11-26T15:00:00Z"}},
            "unknown-model": {"quotaInfo": {"remainingFraction": 0.5}},
            "gemini-pro-agent": {"isInternal": true}
        }});
        let windows = from_models(&answer, &models, &models, 1);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].name, "gemini-4-neon-high-quota");
        assert!((windows[0].used - 0.8).abs() < 1e-9);
        assert!(covers(&windows[0], "gemini-4-neon-high"));
        assert!(from_models(&json!({}), &models, &models, 1).is_empty());
        assert!(from_summary(&json!({"nope": 1}), &[], &models, false, 1).is_empty());
    }

    /// An account whose models go by base name still has its limits: a
    /// group's by its family, and, with no summary, each model's by the
    /// slugs Cloud Code lists of it.
    #[test]
    fn models_by_base_name_keep_their_limits() {
        let (families, known) = setup();
        let models: BTreeMap<String, String> = crate::antigravity_base_models(&known).0.into_keys().map(|name| (name.clone(), name)).collect();
        let windows = from_summary(&summary(), &families, &models, false, 7);
        assert!(covers(named(&windows, "gemini-5h"), "gemini-4-neon") && !covers(named(&windows, "gemini-5h"), "gemini-4-argon"));
        assert!(covers(named(&windows, "gemini-argon-week"), "gemini-4-argon"));

        let quota = |left: f64| json!({ "quotaInfo": { "remainingFraction": left } });
        let answer = json!({ "models": {
            "gemini-4-neon-high": quota(0.2), "gemini-4-neon-low": quota(0.6),
            "gemini-3.7-flash-tiered": quota(0.5), "gemini-pro-agent": quota(0.4),
            "claude-opus-5-5-high": quota(0.1), "gemini-3.8-flash-low": {}
        } });
        let windows = from_models(&answer, &models, &known, 1);
        let used: Vec<(&str, i64)> = windows.iter().map(|w| (w.name.as_str(), (w.used * 100.0).round() as i64)).collect();
        assert_eq!(used, [("gemini-3.1-pro-quota", 60), ("gemini-3.7-flash-quota", 50), ("gemini-4-neon-quota", 80)]);
        assert!(covers(named(&windows, "gemini-4-neon-quota"), "gemini-4-neon"));

        // Listed bare as well: the least left still says it, whichever has it.
        let helium = BTreeMap::from([("gemini-helium".to_owned(), "gemini-helium".to_owned())]);
        for (bare, high, used) in [(0.9, 0.1, 90), (0.3, 0.8, 70)] {
            let answer = json!({ "models": { "gemini-helium": quota(bare), "gemini-helium-high": quota(high), "gemini-helium-low": quota(0.95) } });
            let windows = from_models(&answer, &helium, &known, 1);
            assert_eq!(windows.len(), 1);
            assert_eq!((windows[0].used * 100.0).round() as i64, used);
        }
        // Still by its slug: that slug's own.
        let slug = BTreeMap::from([("gemini-4-neon-high".to_owned(), "gemini-4-neon-high".to_owned())]);
        let answer = json!({ "models": { "gemini-4-neon-high": quota(0.6), "gemini-4-neon-low": quota(0.1) } });
        assert_eq!((from_models(&answer, &slug, &known, 1)[0].used * 100.0).round() as i64, 40);
    }
}
