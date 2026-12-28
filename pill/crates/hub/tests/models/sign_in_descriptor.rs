//! Wave M-Store-2 (B1): a provider's own endpoints live in the hub's
//! descriptors (`pill/providers/<id>.json`) alone. Settings' static list
//! keeps no address, so a sign-in added with none (an Antigravity one, a
//! Codex one by its `openai` alias) is given its descriptor's address and
//! format by the hub; a sign-in sent to any other address is refused.
//!
//! Run with `cargo test -p pill-hub --test models sign_in_descriptor::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use serde_json::{json, Value};

/// A descriptor's `address` and `format`, as the repository keeps it.
fn descriptor(id: &str) -> (String, String) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../providers").join(format!("{id}.json"));
    let d: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    (d["address"].as_str().unwrap().to_owned(), d["format"].as_str().unwrap().to_owned())
}

fn account(member: &mut Client, name: &str) -> Value {
    let rows = member.get("rows", json!({ "kind": "account" }));
    rows.as_array().unwrap().iter().map(|r| r["row"].clone()).find(|r| r["name"] == name).unwrap_or_else(|| panic!("no account {name}: {rows}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_with_no_address_is_given_its_descriptors_and_another_address_is_refused() {
    let scratch = Scratch::new("sign-in-descriptor");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    // Antigravity, as Settings' static list adds it now: no address, no format.
    let (address, format) = descriptor("google-antigravity");
    assert!(address.starts_with("https://"), "{address}");
    member.done("account.add", json!({ "name": "Antigravity", "provider": "google-antigravity", "kind": "sign_in", "format": "", "address": "", "models": {} }));
    let row = account(&mut member, "Antigravity");
    assert_eq!(row["address"], json!(address), "{row}");
    assert_eq!(row["format"], json!(format), "{row}");
    // Its models by base name alone, each with its efforts at once: no slug,
    // wire id, other maker's model or one that draws.
    let served = row["models"].as_object().unwrap();
    assert_eq!(
        served.keys().map(String::as_str).collect::<Vec<_>>(),
        ["gemini-3.1-pro", "gemini-3.6-flash", "gemini-3.7-flash", "gemini-3.8-flash", "gemini-4-argon", "gemini-4-carbon", "gemini-4-hydrogen", "gemini-4-neon", "gemini-helium"],
        "{row}"
    );
    assert!(served.iter().all(|(name, there)| there == name), "{row}");
    let models = member.get("rows", json!({ "kind": "model" }));
    let efforts = |name: &str| models.as_array().unwrap().iter().map(|r| &r["row"]).find(|r| r["name"] == name).unwrap_or_else(|| panic!("no model {name}"))["efforts"].clone();
    assert_eq!(efforts("gemini-4-neon"), json!(["low", "medium", "high", "xhigh"]));
    assert_eq!(efforts("gemini-3.1-pro"), json!(["low", "high"]));
    assert_eq!(row["catalog"]["models"]["gemini-4-neon"]["efforts"], json!(["low", "medium", "high", "xhigh"]), "{row}");

    // Codex by its `openai` alias, its address left out the same way; a format given is kept.
    let (codex, _) = descriptor("codex");
    member.done("account.add", json!({ "name": "codex", "provider": "openai", "kind": "sign_in", "format": "responses", "address": "   ", "models": {} }));
    assert_eq!(account(&mut member, "codex")["address"], json!(codex));

    // A sign-in sent anywhere but its provider: refused, nothing added.
    let refused = member.cmd("account.add", json!({ "name": "Elsewhere", "provider": "claude", "kind": "sign_in", "format": "", "address": "https://example.com", "models": {} }));
    assert!(refused.is_err(), "{refused:?}");
    let rows = member.get("rows", json!({ "kind": "account" }));
    assert!(!rows.as_array().unwrap().iter().any(|r| r["row"]["name"] == "Elsewhere"), "{rows}");
}
