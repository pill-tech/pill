//! The harnesses' contracts, offline and at no spend (ci.yml's
//! `harness-contracts` job; `harness_smoke_live.rs` is the live half):
//!
//! - `pill/packaging/harness-pins.json` lists every built-in harness and
//!   agrees with every pin the code carries (Antigravity's server and CLI
//!   archives, Grok's npm adapter, Cursor's SDK, pill-node's
//!   `ANTIGRAVITY_MIN_VERSION`), so a pin cannot move in one place alone;
//! - each harness's contract snapshot (`fixtures/contracts/<harness>.json`,
//!   captured from the pinned binary) parses, names its pin, and is its raw
//!   payload normalized;
//! - the comparator fails on upstream drift (Antigravity 1.3.0 against
//!   1.5.2, a removed effort, a removed `thinking_level`, a new auth method);
//! - the model/effort selection rules a run uses
//!   (`zeron_harness::acp::contract`) hold on those snapshots, including
//!   Antigravity 1.5.2's `thinking_level` split, and fail without it.
//!
//!   cargo test -p zeron-harness --test harness_contracts

#[path = "fixtures/contracts/shape.rs"]
mod shape;

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use zeron_harness::acp::contract;
use zeron_proto::{AccessMode, HarnessId, ReasoningLevel};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn pins() -> Value {
    let path = root().join("pill/packaging/harness-pins.json");
    serde_json::from_slice(&std::fs::read(&path).expect("pill/packaging/harness-pins.json")).expect("harness-pins.json is JSON")
}

fn fixture(name: &str) -> Value {
    let path = root().join("crates/harness/tests/fixtures/contracts").join(format!("{name}.json"));
    shape::Fixture::load(&path).unwrap_or_else(|e| panic!("{e}")).raw
}

fn builtin_slugs() -> Vec<&'static str> {
    HarnessId::ALL.iter().filter(|id| **id != HarnessId::Mock).map(|id| id.as_str()).collect()
}

/// This platform's key in the pins (`linux-x86_64`, `darwin-aarch64`).
fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    format!("{os}-{}", std::env::consts::ARCH)
}

fn pinned_step<'a>(pins: &'a Value, harness: &str, name: &str) -> &'a Value {
    pins["harnesses"][harness]["install"]["pinned"]
        .as_array()
        .and_then(|steps| steps.iter().find(|s| s["name"] == name))
        .unwrap_or_else(|| panic!("{harness} has no pinned install step {name}"))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

// ------------------------------------------------------------ the pins

#[test]
fn pins_list_every_builtin_harness_once() {
    let pins = pins();
    let listed: Vec<&str> = pins["harnesses"].as_object().expect("harnesses").keys().map(String::as_str).collect();
    let mut want = builtin_slugs();
    want.sort();
    let mut got = listed.clone();
    got.sort();
    assert_eq!(got, want, "harness-pins.json must list exactly HarnessId::ALL (less Mock)");
    assert_eq!(want.len(), 12, "twelve built-in harnesses");
    for name in listed {
        let pin = &pins["harnesses"][name];
        let mode = pin["mode"].as_str().unwrap_or_default();
        assert!(matches!(mode, "live-openrouter" | "handshake-contract"), "{name}: mode {mode}");
        assert!(pin["version"].as_str().is_some_and(|v| !v.is_empty()), "{name}: a version");
        assert!(matches!(pin["wire"].as_str(), Some("acp" | "native")), "{name}: wire");
        match mode {
            "live-openrouter" => assert!(pin["openrouter_model"].as_str().is_some_and(|m| m.contains('/')), "{name}: a live-openrouter harness names its OpenRouter plumbing model"),
            _ => {
                assert!(pin["mode_reason"].as_str().is_some_and(|r| r.len() > 40), "{name}: a handshake-contract harness says why it cannot run on OpenRouter");
                assert!(pin["openrouter_model"].is_null(), "{name}: a handshake-contract harness spends nothing");
            }
        }
        assert_eq!(
            pin["contract_fixture"].as_str(),
            Some(format!("crates/harness/tests/fixtures/contracts/{name}.json").as_str()),
            "{name}: its contract fixture"
        );
        assert!(root().join(pin["contract_fixture"].as_str().unwrap()).is_file(), "{name}: the fixture is checked in");
        for which in ["pinned", "latest"] {
            let steps = pin["install"][which].as_array().unwrap_or_else(|| panic!("{name}: install.{which}"));
            assert!(!steps.is_empty(), "{name}: install.{which} has steps");
        }
        // The first pinned step is the harness itself: its version is the pin.
        assert_eq!(pin["install"]["pinned"][0]["version"], pin["version"], "{name}: the first pinned step is the pinned version");
        for step in pin["install"]["pinned"].as_array().unwrap() {
            match step["kind"].as_str() {
                Some("npm") => {
                    assert!(step["version"].as_str().is_some_and(|v| v != "latest" && !v.is_empty()), "{name}: an exact version");
                    // The package tarball's own digest, checked before install
                    // (harness-smoke-install.sh): `npm view <pkg>@<ver> dist.integrity`.
                    let integrity = step["integrity"].as_str().unwrap_or_default();
                    let b64 = integrity.strip_prefix("sha512-").unwrap_or_default();
                    assert!(
                        b64.len() == 88 && b64.ends_with("==") && b64.trim_end_matches('=').chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/'),
                        "{name}/{}: a pinned npm step carries its sha512 integrity, not {integrity:?}",
                        step["name"]
                    );
                }
                Some("pypi") => {
                    let version = step["version"].as_str().unwrap_or_default();
                    assert!(version != "latest" && !version.is_empty(), "{name}: an exact version");
                    // The wheel itself, checked before install.
                    let wheel = step["wheel"].as_str().unwrap_or_default();
                    assert!(wheel.ends_with("-py3-none-any.whl") && wheel.contains(&format!("-{version}-")), "{name}: a pinned pure-Python wheel of {version}, not {wheel:?}");
                    let sum = step["sha256"].as_str().unwrap_or_default();
                    assert!(sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit()), "{name}: the wheel's sha256");
                }
                Some("archive" | "binary") => {
                    let digest = step["digest"].as_str().expect("a digest kind");
                    for p in ["linux-x86_64", "linux-aarch64", "darwin-aarch64", "darwin-x86_64"] {
                        let build = &step["platforms"][p];
                        assert!(build["url"].as_str().is_some_and(|u| u.starts_with("https://")), "{name}/{}: {p} url", step["name"]);
                        let sum = build[digest].as_str().unwrap_or_default();
                        let len = if digest == "sha512" { 128 } else { 64 };
                        assert!(sum.len() == len && sum.chars().all(|c| c.is_ascii_hexdigit()), "{name}/{}: {p} {digest}", step["name"]);
                    }
                }
                other => panic!("{name}: a pinned step of kind {other:?} is not deterministic"),
            }
        }
    }
}

#[test]
fn pins_match_the_codes_own_pins() {
    let pins = pins();
    let plat = platform();

    // Antigravity's server archive, as the engine installs it.
    let code = contract::archive(HarnessId::Antigravity).expect("an Antigravity build for this platform");
    let step = pinned_step(&pins, "antigravity", "agy_acp_server");
    assert_eq!(step["version"].as_str(), Some(code.version), "agy_acp_server: pins vs antigravity_archive()");
    assert_eq!(pins["harnesses"]["antigravity"]["version"].as_str(), Some(code.version));
    assert_eq!(step["platforms"][&plat]["url"].as_str(), Some(code.url), "agy_acp_server {plat} url");
    assert_eq!(step["platforms"][&plat]["sha512"].as_str(), Some(code.sha512), "agy_acp_server {plat} sha512");
    assert_eq!(step["platforms"][&plat]["entry"].as_str(), Some(code.entry), "agy_acp_server {plat} entry");

    // Its CLI, which every gateway turn runs on.
    let cli = contract::antigravity_cli_archive().expect("an Antigravity CLI build for this platform");
    let step = pinned_step(&pins, "antigravity", "antigravity-cli");
    assert_eq!(step["version"].as_str(), Some(cli.version), "antigravity-cli: pins vs antigravity_cli_archive()");
    assert_eq!(zeron_harness::acp::pinned_antigravity_cli_version(), Some(cli.version));
    assert_eq!(step["platforms"][&plat]["url"].as_str(), Some(cli.url), "antigravity-cli {plat} url");
    assert_eq!(step["platforms"][&plat]["sha512"].as_str(), Some(cli.sha512), "antigravity-cli {plat} sha512");

    // pill-node refuses an Antigravity older than the one the engine pins.
    let node = std::fs::read_to_string(root().join("pill/crates/node/src/node.rs")).expect("pill-node's node.rs");
    let min = node
        .lines()
        .find_map(|l| l.trim().strip_prefix("pub const ANTIGRAVITY_MIN_VERSION: &str = \""))
        .and_then(|rest| rest.strip_suffix("\";"))
        .expect("ANTIGRAVITY_MIN_VERSION in pill/crates/node/src/node.rs");
    assert_eq!(Some(min), pins["harnesses"]["antigravity"]["version"].as_str(), "ANTIGRAVITY_MIN_VERSION vs the pin");

    // Grok's npm adapter.
    let grok = contract::npm_package(HarnessId::Grok).expect("Grok's npm pin");
    let step = pinned_step(&pins, "grok", "grok");
    assert_eq!(format!("{}@{}", step["package"].as_str().unwrap(), step["version"].as_str().unwrap()), grok, "grok: pins vs the ACP spec's npm_package");

    // Cursor's SDK.
    if std::env::var_os("CURSOR_SDK_SHIM_EXECUTABLE").is_none() {
        assert_eq!(Some(zeron_harness::CursorHarness::sdk_version()), pins["harnesses"]["cursor"]["version"].as_str(), "cursor: pins vs CURSOR_SDK_PIN");
        let step = pinned_step(&pins, "cursor", "cursor-sdk");
        assert_eq!(step["package"], "@cursor/sdk");
    }

    // Every other ACP agent's pin is the fixture's (no code pin to agree with).
    for name in ["devin", "fx", "hermes"] {
        assert!(contract::npm_package(HarnessId::from_slug(name).unwrap()).is_none(), "{name}: a code pin appeared; check it here");
    }
}

// ----------------------------------------------------------- fixtures

#[test]
fn every_fixture_parses_and_names_its_pin() {
    let pins = pins();
    for name in builtin_slugs() {
        let f = fixture(name);
        let pin = &pins["harnesses"][name];
        assert_eq!(f["harness"].as_str(), Some(name), "{name}: fixture harness");
        assert_eq!(f["version"], pin["version"], "{name}: a fixture is captured from the pinned version (re-capture it when the pin moves)");
        assert_eq!(f["wire"], pin["wire"], "{name}: wire");
        assert!(f["source"].as_str().is_some_and(|s| !s.is_empty()), "{name}: where it was captured");
        match (name, pin["wire"].as_str()) {
            ("cursor", _) => {
                let exports = strings(&f["sdk"]["exports"]);
                for used in strings(&f["sdk"]["shim_imports"]) {
                    assert!(exports.contains(&used), "cursor: the shim imports {used}, which the pinned SDK does not export");
                }
                let shim = std::fs::read_to_string(root().join("crates/harness/src/cursor/shim.mjs")).unwrap();
                for used in strings(&f["sdk"]["shim_imports"]) {
                    assert!(shim.contains(&used), "cursor: the fixture's shim import {used} is no longer in shim.mjs");
                }
            }
            (_, Some("acp")) | ("muse", _) => {
                let init = &f["initialize"];
                assert!(init["protocolVersion"].is_number(), "{name}: initialize.protocolVersion");
                assert!(init["agentCapabilities"].is_array() && init["authMethods"].is_array(), "{name}: initialize shape");
                assert!(f["session_new"].is_object() || f["session_new_error"].is_i64(), "{name}: session/new, or the error it answers without a sign-in");
                if name == "muse" {
                    assert!(f["msp_methods"]["methods"].as_array().is_some_and(|m| m.len() > 5), "muse: the MSP schema's methods");
                }
            }
            (_, Some("native")) => {
                let native = &f["native"];
                assert!(native["reasoning_levels"].is_array(), "{name}: the driver's reasoning levels");
                let offered = strings(&native["reasoning_levels"]);
                for e in strings(&native["efforts"]) {
                    let level: ReasoningLevel = serde_json::from_value(json!(e)).unwrap_or_else(|_| panic!("{name}: effort {e} is no ReasoningLevel"));
                    assert!(offered.is_empty() || offered.contains(&e), "{name}: effort {e} ({level:?}) is not one the driver offers");
                }
                assert!(strings(&native["event_kinds"]).iter().any(|k| k == "done"), "{name}: a turn ends with done");
            }
            other => panic!("{name}: unknown wire {other:?}"),
        }
    }
}

/// A fixture's recorded shapes are exactly its raw payloads normalized: the
/// normalizer and the snapshot cannot drift apart.
#[test]
fn fixture_shapes_are_their_raw_payloads_normalized() {
    let mut checked = 0;
    for name in builtin_slugs() {
        let f = fixture(name);
        let mut docs = vec![(name.to_owned(), f.clone())];
        if let Some(companions) = f["companions"].as_object() {
            docs.extend(companions.iter().map(|(k, v)| (format!("{name}/{k}"), v.clone())));
        }
        if f["gateway_neon_session"].is_object() {
            docs.push((format!("{name}/gateway_neon_session"), f["gateway_neon_session"].clone()));
        }
        for (label, doc) in docs {
            if !doc["initialize_raw"].is_null() {
                let d = shape::diff(&doc["initialize"], &shape::initialize_shape(&doc["initialize_raw"]));
                assert!(d.is_empty(), "{label}: initialize is not initialize_raw normalized: {d:?}");
                checked += 1;
            }
            if !doc["session_new_raw"].is_null() {
                let d = shape::diff(&doc["session_new"], &shape::session_shape(&doc["session_new_raw"]));
                assert!(d.is_empty(), "{label}: session_new is not session_new_raw normalized: {d:?}");
                checked += 1;
            }
            if !doc["init_model_state"].is_null() {
                let d = shape::diff(&doc["init_model_state"], &shape::init_model_state(&doc["initialize_raw"]));
                assert!(d.is_empty(), "{label}: init_model_state: {d:?}");
            }
        }
    }
    assert!(checked >= 12, "raw payloads checked: {checked}");
}

// -------------------------------------------------------------- drift

#[test]
fn upstream_drift_fails_the_contract() {
    let f = fixture("antigravity");
    // Antigravity 1.3.0 (the build before the pin) against 1.5.2's contract:
    // no additionalDirectories, no `_meta.antigravity`, a different session.
    let old = shape::Fixture::load(&root().join("crates/harness/tests/fixtures/contracts/drift/antigravity-1.3.0.json")).unwrap().raw;
    assert_eq!(old["version"], "1.3.0");
    let d = shape::diff(&f["initialize"], &shape::initialize_shape(&old["initialize_raw"]));
    assert!(d.iter().any(|l| l.contains("sessionCapabilities.additionalDirectories")), "1.3.0's missing additionalDirectories is drift: {d:?}");
    let d = shape::diff(&f["session_new"], &shape::session_shape(&old["session_new_raw"]));
    assert!(!d.is_empty(), "1.3.0's session/new is drift against 1.5.2's: {d:?}");

    // An effort variant gone from the model select (the live shape's, and
    // the recorded gemini-4-neon one's).
    for (doc, gone) in [
        (&f, strings(&f["efforts"]["values"]).into_iter().find(|v| v.ends_with("-extra_high")).expect("the live shape lists an extra_high variant")),
        (&f["gateway_neon_session"], "gemini-4-neon-extra_high".to_owned()),
    ] {
        let mut raw = doc["session_new_raw"].clone();
        let model = raw["configOptions"].as_array_mut().unwrap().iter_mut().find(|o| o["id"] == "model").unwrap();
        model["options"].as_array_mut().unwrap().retain(|c| c["value"] != gone.as_str());
        let d = shape::diff(&doc["session_new"], &shape::session_shape(&raw));
        assert!(d.iter().any(|l| l.contains(&gone)), "{gone}: {d:?}");
    }

    // A new auth method.
    let mut init = f["initialize_raw"].clone();
    init["authMethods"].as_array_mut().unwrap().push(json!({"id": "new-method", "name": "New"}));
    let d = shape::diff(&f["initialize"], &shape::initialize_shape(&init));
    assert!(d.iter().any(|l| l.contains("new-method")), "{d:?}");

    // The signed-in 1.5.2 shape without its thinking_level select.
    let signed_in = &f["thinking_level_session"]["session_new_raw"];
    let want = shape::session_shape(signed_in);
    let mut raw = signed_in.clone();
    raw["configOptions"].as_array_mut().unwrap().retain(|o| o["id"] != "thinking_level");
    let d = shape::diff(&want, &shape::session_shape(&raw));
    assert!(!d.is_empty(), "a removed thinking_level is drift");

    // A changed effort ladder on fx (a handshake-contract agent).
    let fx = fixture("fx");
    let mut raw = fx["session_new_raw"].clone();
    for o in raw["configOptions"].as_array_mut().unwrap() {
        if o["category"] == "thought_level" {
            o["options"].as_array_mut().unwrap().push(json!({"value": "ultra", "name": "Ultra"}));
        }
    }
    let d = shape::diff(&fx["session_new"], &shape::session_shape(&raw));
    assert!(d.iter().any(|l| l.contains("ultra")), "{d:?}");

    // `*` takes any present value, never a missing one.
    assert!(shape::diff(&json!({"a": "*"}), &json!({"a": [1]})).is_empty());
    assert!(!shape::diff(&json!({"a": "*"}), &json!({})).is_empty());
}

// ------------------------------------------- Antigravity's effort rules

/// agy_acp_server 1.5.2 behind an API gateway (as the live smoke runs it):
/// effort rides in the model id (`gemini-4-neon-high`), each variant
/// advertised, selected as is and never split.
#[test]
fn antigravity_gateway_variants_select_as_listed() {
    let f = fixture("antigravity");
    for (session, variants) in [
        (&f["session_new_raw"], strings(&f["efforts"]["values"])),
        (&f["gateway_neon_session"]["session_new_raw"], strings(&f["gateway_neon_session"]["efforts"])),
    ] {
        assert!(variants.len() >= 4, "the gateway session lists effort variants, extra_high among them: {variants:?}");
        assert!(variants.iter().any(|v| v.ends_with("-extra_high")), "{variants:?}");
        gateway_variants_select_as_listed(session, &variants);
    }
    assert!(strings(&f["gateway_neon_session"]["efforts"]).contains(&"gemini-4-neon-extra_high".to_owned()), "gemini-4-neon's extra_high stays covered offline");
    assert!(contract::effort_in_model_id(HarnessId::Antigravity));
}

/// The same gateway sessions in the picker: each model's variants, Extra
/// High among them, fold into one row offering Low..XHigh, and every level
/// picked on that row runs as the variant the session lists for it. A saved
/// `-extra_high` id runs on the signed-in 1.5.2 shape as its base model at
/// `xhigh`.
#[test]
fn antigravity_gateway_variants_fold_into_one_row_extra_high_included() {
    let f = fixture("antigravity");
    let ladder = [ReasoningLevel::Low, ReasoningLevel::Medium, ReasoningLevel::High, ReasoningLevel::XHigh];
    for (session, variants) in [
        (&f["session_new_raw"], strings(&f["efforts"]["values"])),
        (&f["gateway_neon_session"]["session_new_raw"], strings(&f["gateway_neon_session"]["efforts"])),
    ] {
        let extra_high = variants.iter().find(|v| v.ends_with("-extra_high")).expect("an extra_high variant");
        let base = extra_high.strip_suffix("-extra_high").unwrap();
        let rows = contract::session_models(HarnessId::Antigravity, session);
        let row = rows.iter().find(|m| m.id == base).unwrap_or_else(|| panic!("{base}: one picker row ({rows:?})"));
        assert_eq!(row.reasoning_levels, ladder, "{base}: its row offers every level");
        for v in &variants {
            assert!(!rows.iter().any(|m| m.id == *v), "{v}: folded into {base}'s row, never a row of its own ({rows:?})");
        }
        for (level, suffix) in ladder.into_iter().zip(["-low", "-medium", "-high", "-extra_high"]) {
            let id = contract::effort_variant_id(session, base, Some(level));
            assert_eq!(id, format!("{base}{suffix}"), "{base} at {level:?}");
            assert!(variants.contains(&id), "{id}: a variant the session lists");
            contract::validate_config_model_selection(session, Some(&id), &Map::new()).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
        assert_eq!(contract::effort_variant_id(session, base, None), format!("{base}-high"), "{base}: no level picked runs High");
    }
    let signed_in = &f["thinking_level_session"]["session_new_raw"];
    assert_eq!(
        contract::split_thinking_level_variant(signed_in, "gemini-4-neon-extra_high"),
        Some(("gemini-4-neon".to_owned(), "xhigh")),
        "a saved extra_high variant runs at the signed-in session's xhigh"
    );
    let sets = contract::config_option_sets(signed_in, Some("gemini-4-neon"), &["xhigh"], &Map::new(), AccessMode::FullAccess);
    if shape::current_value(signed_in, "thinking_level").as_ref() != Some(&json!("xhigh")) {
        assert!(sets.contains(&("thinking_level".to_owned(), json!({"value": "xhigh"}))), "{sets:?}");
    }
}

fn gateway_variants_select_as_listed(session: &Value, variants: &[String]) {
    for v in variants {
        assert_eq!(contract::split_thinking_level_variant(session, v), None, "{v} is listed: never split");
        contract::validate_config_model_selection(session, Some(v), &Map::new()).unwrap_or_else(|e| panic!("{v}: {e}"));
        assert_eq!(contract::effort_variant_id(session, v, Some(ReasoningLevel::Low)), *v, "{v}: a listed id passes through");
        let sets = contract::config_option_sets(session, Some(v), &[], &Map::new(), AccessMode::FullAccess);
        let current = shape::current_value(session, "model");
        if current.as_ref() != Some(&json!(v)) {
            assert!(sets.contains(&("model".to_owned(), json!({"value": v}))), "{v}: {sets:?}");
        }
    }
}

/// Every effort a live fixture drives has the exact value its model request
/// carries pinned (`native.wire_efforts` at `native.wire_effort_path`;
/// Antigravity's `efforts.wire` at `efforts.wire_path`), as the live smoke
/// asserts per level, so a changed clamp is drift to review; and every
/// level a driver offers but the smoke does not drive is explained.
#[test]
fn live_fixtures_pin_every_effort_on_the_wire() {
    let pins = pins();
    let mut checked = Vec::new();
    for name in builtin_slugs() {
        if pins["harnesses"][name]["mode"] != "live-openrouter" {
            continue;
        }
        let f = fixture(name);
        let mut blocks = Vec::new();
        if f["native"].is_object() {
            blocks.push((name.to_owned(), &f["native"], strings(&f["native"]["efforts"]), "wire_effort_path", "wire_efforts"));
        } else {
            blocks.push((name.to_owned(), &f["efforts"], strings(&f["efforts"]["values"]), "wire_path", "wire"));
            if f["gateway_neon_session"].is_object() {
                let neon = &f["gateway_neon_session"];
                blocks.push((format!("{name}/gateway_neon_session"), neon, strings(&neon["efforts"]), "wire_path", "wire"));
            }
        }
        for (label, block, efforts, path_key, levels_key) in blocks {
            if efforts.is_empty() {
                // Hermes advertises no effort (efforts_none in the live smoke).
                assert!(block[levels_key].is_null(), "{label}: wire pins with no effort driven");
                continue;
            }
            let path = block[path_key].as_str().unwrap_or_else(|| panic!("{label}: {path_key}"));
            assert!(path.starts_with('/'), "{label}: {path_key} is a JSON pointer");
            let wire = block[levels_key].as_object().unwrap_or_else(|| panic!("{label}: {levels_key}"));
            for e in &efforts {
                assert!(wire.get(e).and_then(Value::as_str).is_some_and(|w| !w.is_empty()), "{label}: effort {e} has no pinned wire value in {levels_key}");
            }
            for k in wire.keys() {
                assert!(efforts.contains(k), "{label}: {levels_key} pins {k}, which the fixture does not drive");
            }
            checked.push(label);
        }
        if f["native"].is_object() {
            let efforts = strings(&f["native"]["efforts"]);
            let note = f["native"]["efforts_note"].as_str().unwrap_or_default();
            for undriven in strings(&f["native"]["reasoning_levels"]).into_iter().filter(|l| !efforts.contains(l)) {
                assert!(note.contains(&undriven), "{name}: the driver offers {undriven}, which the smoke does not drive; native.efforts_note must say why");
            }
        }
    }
    for want in ["antigravity", "antigravity/gateway_neon_session", "claude-code", "codex", "codex-security", "opencode", "pi"] {
        assert!(checked.iter().any(|c| c == want), "{want}: its wire efforts are checked ({checked:?})");
    }
}

/// agy_acp_server 1.5.2 signed in to Google: its model select lists base
/// ids and a `thinking_level` select carries the effort. A saved variant id
/// (`gemini-4-neon-high`, from before 1.5.2) runs as its base model at the
/// variant's level (7f1a94ce1e).
#[test]
fn antigravity_1_5_2_thinking_level_split_selects_base_and_level() {
    let f = fixture("antigravity");
    let session = &f["thinking_level_session"]["session_new_raw"];
    assert_eq!(f["thinking_level_session"]["version"], "1.5.2");
    let (id, levels) = shape::effort_option(session).expect("a thought_level select");
    assert_eq!(id, "thinking_level");
    for level in &levels {
        let saved = format!("gemini-4-neon-{level}");
        let (base, split_level) = contract::split_thinking_level_variant(session, &saved).unwrap_or_else(|| panic!("{saved} splits"));
        assert_eq!((base.as_str(), split_level), ("gemini-4-neon", level.as_str()));
        contract::validate_config_model_selection(session, Some(&base), &Map::new()).unwrap();
        // The run puts the saved level first (select_session_config).
        let mut efforts = contract::effort_values(HarnessId::Antigravity, Some(ReasoningLevel::High), Some(&saved));
        efforts.retain(|v| *v != split_level);
        efforts.insert(0, split_level);
        let sets = contract::config_option_sets(session, Some(&base), &efforts, &Map::new(), AccessMode::FullAccess);
        let current = shape::current_value(session, "thinking_level");
        if current.as_ref() != Some(&json!(level)) {
            assert!(sets.contains(&("thinking_level".to_owned(), json!({"value": level}))), "{saved}: {sets:?}");
        }
        assert!(!sets.iter().any(|(id, v)| id == "model" && v["value"] == json!(saved)), "{saved}: the variant id is never sent as a model");
    }
}

/// The failure the split exists for, on the shape alone: the saved variant
/// id is no model the 1.5.2 signed-in session advertises, so sent as a model
/// (as before 7f1a94ce1e, which kept the raw id) it is refused with `agent
/// does not advertise requested model`. This reads the shape, not the run,
/// so it passes with or without the split and does not guard it:
/// `a_saved_variant_runs_on_the_1_5_2_signed_in_shape` does (it fails with
/// the split reverted, job_01MA24ST7CRDC5KQEQ5REDPRPM).
#[test]
fn without_the_split_a_saved_variant_fails_on_1_5_2() {
    let f = fixture("antigravity");
    let session = &f["thinking_level_session"]["session_new_raw"];
    let error = contract::validate_config_model_selection(session, Some("gemini-4-neon-high"), &Map::new())
        .expect_err("the raw variant id is not advertised on 1.5.2");
    assert!(
        error.to_string().contains("agent does not advertise requested model gemini-4-neon-high"),
        "{error}"
    );
    // And the pre-split resolution (effort_variant_id) keeps the raw id.
    assert_eq!(contract::effort_variant_id(session, "gemini-4-neon-high", Some(ReasoningLevel::High)), "gemini-4-neon-high");
}

// ------------------------------------------- handshake-contract plumbing

#[test]
fn handshake_agents_take_their_efforts_and_full_access_mode() {
    // fx: its effort select takes each advertised level.
    let fx = fixture("fx");
    let session = &fx["session_new_raw"];
    let (id, levels) = shape::effort_option(session).expect("fx advertises an effort select");
    assert_eq!(strings(&fx["efforts"]["values"]), levels, "fx: the fixture's efforts are its select's");
    for level in &levels {
        let leaked: &'static str = Box::leak(level.clone().into_boxed_str());
        let sets = contract::config_option_sets(session, None, &[leaked], &Map::new(), AccessMode::FullAccess);
        if shape::current_value(session, &id).as_ref() != Some(&json!(level)) {
            assert!(sets.contains(&(id.clone(), json!({"value": level}))), "fx {level}: {sets:?}");
        }
    }
    // Every ReasoningLevel the composer can send maps to an fx effort.
    for level in [ReasoningLevel::Low, ReasoningLevel::Medium, ReasoningLevel::High, ReasoningLevel::XHigh] {
        let efforts = contract::effort_values(HarnessId::Fx, Some(level), None);
        assert!(efforts.iter().any(|e| levels.iter().any(|l| l == e)), "fx: {level:?} maps to none of {levels:?} ({efforts:?})");
    }
    // fx: a model its select lists passes the selection rule a run uses;
    // one it does not list is refused.
    let select = session["configOptions"].as_array().unwrap().iter().find(|o| o["id"] == "model").expect("fx's model select");
    let listed: Vec<&str> = select["options"].as_array().unwrap().iter().filter_map(|o| o["value"].as_str()).collect();
    assert!(listed.len() > 10, "fx lists its models: {}", listed.len());
    for model in [listed[0], listed[listed.len() / 2], listed[listed.len() - 1]] {
        contract::validate_config_model_selection(session, Some(model), &Map::new()).unwrap_or_else(|e| panic!("fx {model}: {e}"));
        let sets = contract::config_option_sets(session, Some(model), &[], &Map::new(), AccessMode::FullAccess);
        if select["currentValue"] != json!(model) {
            assert!(sets.contains(&("model".to_owned(), json!({"value": model}))), "fx {model}: {sets:?}");
        }
    }
    assert!(contract::validate_config_model_selection(session, Some("smoke/not-a-listed-model"), &Map::new()).is_err(), "fx: an unlisted model is refused");
    // Devin: full access takes its no-prompts mode. Without a sign-in its
    // model select lists nothing, so it has no model id to validate (a
    // fixture that lists some must check them, as fx's).
    let devin = fixture("devin");
    let devin_models = devin["session_new_raw"]["configOptions"].as_array().unwrap().iter().find(|o| o["id"] == "model").expect("devin's model select");
    assert!(devin_models["options"].as_array().is_none_or(Vec::is_empty), "devin now lists models signed out: validate them as fx's");
    let sets = contract::config_option_sets(&devin["session_new_raw"], None, &[], &Map::new(), AccessMode::FullAccess);
    assert!(sets.contains(&("mode".to_owned(), json!({"value": "bypass"}))), "devin: {sets:?}");
    // Grok: its catalog (in initialize) offers efforts the composer maps to.
    let grok = fixture("grok");
    let models = grok["init_model_state"].as_array().expect("grok's modelState");
    assert!(models.iter().any(|m| strings(&m["efforts"]).contains(&"high".to_owned())), "grok: {models:?}");
    // Its session/new is refused without a sign-in, so no model id can be
    // selected there; its catalog's ids are the initialize's.
    assert_eq!(grok["session_new_error"], -32000, "grok answers session/new only once signed in");
}

// ------------------------------------------------------------ wiring

#[test]
fn the_release_waits_on_the_live_smoke() {
    let release = std::fs::read_to_string(root().join(".github/workflows/release.yml")).unwrap();
    let sums = release.lines().skip_while(|l| !l.starts_with("  sums:")).find(|l| l.trim_start().starts_with("needs:")).expect("sums.needs");
    assert!(sums.contains("harness-smoke") && sums.contains("upgrade-rollback"), "{sums}");
    assert!(release.contains("uses: ./.github/workflows/harness-smoke.yml"));
    let smoke = std::fs::read_to_string(root().join(".github/workflows/harness-smoke.yml")).unwrap();
    for needle in ["workflow_call:", "workflow_dispatch:", "cron: \"0 4 * * *\"", "OPENROUTER_API_KEY", "name: harness-smoke-report", "GITHUB_STEP_SUMMARY", "--ignored", "cancel-in-progress: false"] {
        assert!(smoke.contains(needle), "harness-smoke.yml lacks {needle}");
    }
    // Live spend only on a release, nightly or by hand: never per push or
    // pull request.
    let on: Vec<&str> = smoke.lines().skip_while(|l| *l != "on:").skip(1).take_while(|l| l.is_empty() || l.starts_with(' ')).collect();
    let triggers: Vec<&str> = on.iter().filter(|l| l.starts_with("  ") && !l.starts_with("   ")).map(|l| l.trim().trim_end_matches(':')).collect();
    assert_eq!(triggers, ["workflow_call", "workflow_dispatch", "schedule"], "harness-smoke.yml's triggers");
    // The offline contracts run in the gate itself, before anything is
    // installed or spent.
    let contracts = smoke.find("--test harness_contracts").expect("harness-smoke.yml runs the offline contracts");
    let install = smoke.find("harness-smoke-install.sh").expect("harness-smoke.yml installs the harnesses");
    let live = smoke.find("--test harness_smoke_live --no-fail-fast").expect("harness-smoke.yml runs the live suite");
    assert!(contracts < install && contracts < live, "the contracts run before the install and the live suite");
    let ci = std::fs::read_to_string(root().join(".github/workflows/ci.yml")).unwrap();
    assert!(ci.contains("--test harness_contracts"), "ci.yml runs this test");
    let install = std::fs::read_to_string(root().join("pill/scripts/harness-smoke-install.sh")).unwrap();
    let pins = pins();
    for pin in pins["harnesses"].as_object().unwrap().values() {
        for which in ["pinned", "latest"] {
            for step in pin["install"][which].as_array().unwrap() {
                let kind = step["kind"].as_str().unwrap();
                assert!(install.contains(&format!("{kind})")) || install.contains(&format!("{kind} |")) || install.contains(&format!("| {kind})")), "the installer handles {kind}");
            }
        }
    }
}

// ------------------------------------- the run path on a replayed shape

/// One Antigravity run through zeron-harness's own driver against
/// `fixtures/contracts/replay_acp.py` replaying the fixture's session at
/// `session` (a JSON pointer), with `current`'s config options already set
/// so: the turn's end and the config calls the run made.
#[cfg(unix)]
async fn replay_run(session: &str, model: &str, current: &[(&str, &str)]) -> (Option<zeron_proto::DoneStatus>, String, Vec<Value>) {
    use futures::StreamExt;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("calls.jsonl");
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join(".gemini")).unwrap();
    let agent = root().join("crates/harness/tests/fixtures/contracts/replay_acp.py");
    let env = std::collections::BTreeMap::from([
        ("REPLAY_FIXTURE".to_owned(), root().join("crates/harness/tests/fixtures/contracts/antigravity.json").display().to_string()),
        ("REPLAY_SESSION".to_owned(), session.to_owned()),
        ("REPLAY_LOG".to_owned(), log.display().to_string()),
        ("HOME".to_owned(), home.display().to_string()),
        ("GEMINI_HOME".to_owned(), home.join(".gemini").display().to_string()),
        ("REPLAY_CURRENT".to_owned(), Value::Object(current.iter().map(|(id, v)| ((*id).to_owned(), json!(v))).collect()).to_string()),
    ]);
    let request = zeron_proto::RunRequest {
        prompt: "Reply with exactly OK and call no tools.".into(),
        prompt_prefix: None,
        harness: None,
        model: Some(model.into()),
        reasoning: None,
        model_options: Default::default(),
        cwd: dir.path().display().to_string(),
        sandbox: zeron_proto::SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: AccessMode::FullAccess,
        plan: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        env,
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    };
    let (_steer, steering) = tokio::sync::mpsc::channel(4);
    let controls = zeron_harness::RunControls {
        realtime: None,
        execution_lease: None,
        steering,
        interrupt: zeron_harness::CancellationToken::new(),
        request_input: Box::new(|_| {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let _ = tx.send(Vec::new());
            rx
        }),
        turn: Default::default(),
    };
    let harness = zeron_harness::AcpHarness::antigravity().with_executable(agent);
    let mut status = None;
    let mut said = String::new();
    match zeron_harness::Harness::run(&harness, request, controls).await {
        Err(e) => said = e.to_string(),
        Ok(mut stream) => {
            let read = async {
                while let Some(event) = stream.next().await {
                    match event {
                        Ok(zeron_proto::AgentEvent::TextDelta { text }) => said.push_str(&text),
                        Ok(zeron_proto::AgentEvent::Error { message }) => said.push_str(&format!("[error] {message}")),
                        Ok(zeron_proto::AgentEvent::Done { status: s, error, .. }) => {
                            status = Some(s);
                            if let Some(e) = error {
                                said.push_str(&format!("[done error] {e}"));
                            }
                            break;
                        }
                        Err(e) => said.push_str(&format!("[stream error] {e}")),
                        _ => {}
                    }
                }
            };
            tokio::time::timeout(std::time::Duration::from_secs(90), read).await.expect("the replayed run ends");
        }
    }
    let calls = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    (status, said, calls)
}

/// The negative proof's live half, offline: a saved `gemini-4-neon-high`
/// run through the driver on agy_acp_server 1.5.2's signed-in shape selects
/// base `gemini-4-neon` and `thinking_level` `high` and completes. Before
/// 7f1a94ce1e (no split) this run fails with `agent does not advertise
/// requested model gemini-4-neon-high`. Run from the recorded current
/// model and level (`gemini-4-neon` at `high`, which need no set) and from
/// `gemini-4-carbon` at `medium`, where the base and every level, `high`
/// among them, must be set. A gateway's `-extra_high` id runs at `xhigh`.
#[cfg(unix)]
#[tokio::test]
async fn a_saved_variant_runs_on_the_1_5_2_signed_in_shape() {
    const BASE: &str = "gemini-4-neon";
    for (initial_model, initial) in [(BASE, "high"), ("gemini-4-carbon", "medium")] {
        for (saved, level) in [
            ("gemini-4-neon-high", "high"),
            ("gemini-4-neon-low", "low"),
            ("gemini-4-neon-xhigh", "xhigh"),
            ("gemini-4-neon-extra_high", "xhigh"),
            ("gemini-4-neon-medium", "medium"),
        ] {
            let current = [("model", initial_model), ("thinking_level", initial)];
            let (status, said, calls) = replay_run("/thinking_level_session/session_new_raw", saved, &current).await;
            let case = format!("{saved} from {initial_model} at thinking_level {initial}");
            assert_eq!(status, Some(zeron_proto::DoneStatus::Completed), "{case}: {said}");
            assert!(said.contains("OK"), "{case}: {said}");
            let set = |id: &str| -> Vec<Value> { calls.iter().filter(|c| c["configId"] == id).map(|c| c["value"].clone()).collect() };
            // The level the turn ran at: the last one set, else the current.
            let levels = set("thinking_level");
            assert_eq!(levels.last().cloned().unwrap_or_else(|| json!(initial)), json!(level), "{case}: runs at thinking_level {level} ({calls:?})");
            if level == initial {
                assert!(levels.iter().all(|v| *v == json!(level)), "{case}: already current, no other thinking_level is sent ({calls:?})");
            }
            // The model the turn ran on: its base, never the saved id.
            let models = set("model");
            assert_eq!(models.last().cloned().unwrap_or_else(|| json!(initial_model)), json!(BASE), "{case}: runs on base {BASE} ({calls:?})");
            assert!(models.iter().all(|m| *m == json!(BASE)), "{case}: no model but its base is selected ({calls:?})");
        }
    }
}

/// The gateway shapes: the one the live smoke drives and the recorded
/// gemini-4-neon one (its extra_high kept covered offline). Each extra_high
/// variant is set as the model itself.
#[cfg(unix)]
#[tokio::test]
async fn a_listed_variant_runs_as_the_model_on_the_gateway_shape() {
    let f = fixture("antigravity");
    let live = strings(&f["efforts"]["values"]).into_iter().find(|v| v.ends_with("-extra_high")).expect("an extra_high variant");
    for (session, variant) in [("/session_new_raw", live.as_str()), ("/gateway_neon_session/session_new_raw", "gemini-4-neon-extra_high")] {
        let (status, said, calls) = replay_run(session, variant, &[]).await;
        assert_eq!(status, Some(zeron_proto::DoneStatus::Completed), "{variant}: {said}");
        assert!(calls.iter().any(|c| c["configId"] == "model" && c["value"] == variant), "{variant}: {calls:?}");
    }
}
