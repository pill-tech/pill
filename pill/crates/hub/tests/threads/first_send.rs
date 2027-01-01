//! A message sent from Home before anything is set up makes no thread that
//! can never run: `thread.create` is refused with what is missing
//! (`not_set_up`, `needs: [harness, account]`, in words for the banner),
//! `hub.status` says the same under `setup`, and once a harness and an
//! account are there the same send makes its thread. pill-router is a
//! provider of its own: an added harness on it, connected and on, needs no
//! account; switched off or disconnected, one is needed again.
//!
//! Run with `cargo test -p pill-hub --test threads first_send::`.

use crate::common;

use common::*;
use serde_json::json;

#[test]
fn a_home_send_before_setup_is_refused_with_what_is_missing_and_runs_once_set_up() {
    let scratch = Scratch::new("first-send");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    let status = |client: &mut Client| {
        let answer = client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"]["setup"].clone()
    };
    let setup = status(&mut client);
    assert_eq!(setup, json!({ "ready": false, "needs": ["harness", "account"] }));

    let send = json!({ "do": "command", "name": "thread.create", "args": { "title": "Plan my week" } });
    let refused = client.ask(send.clone());
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["rejected"]["why"], "not_set_up", "{refused}");
    assert_eq!(refused["rejected"]["needs"], json!(["harness", "account"]), "{refused}");
    assert_eq!(refused["rejected"]["reason"], "Connect a harness and a provider or account to run this", "{refused}");
    assert!(client.get("rows", json!({ "kind": "thread" })).as_array().unwrap().is_empty(), "no thread was made");

    // A harness: only the account is missing.
    client.harness("a-harness");
    assert_eq!(status(&mut client)["needs"], json!(["account"]));
    let refused = client.ask(send.clone());
    assert_eq!(refused["rejected"]["reason"], "Connect a provider or account to run this", "{refused}");

    // An account too: ready, and the same send makes its thread.
    client.done("account.add", json!({ "name": "mine", "provider": "a-provider", "kind": "key", "format": "messages", "address": "https://models.invalid", "credential": "a-key", "models": { "everyday": "everyday" } }));
    assert_eq!(status(&mut client), json!({ "ready": true, "needs": [] }));
    let made = client.ask(send);
    assert_eq!(made["ok"], true, "{made}");
}

/// A hub given a harness of its own (`PILL_HUB_HARNESS`) still needs an
/// account: `hub.status` says so, rather than ready, and a bare Home send
/// is refused with the same need.
#[test]
fn a_hub_with_its_own_harness_and_no_account_is_not_ready() {
    let scratch = Scratch::new("first-send-harness");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100"), ("PILL_HUB_HARNESS", "a-harness")]);
    let mut client = hub.client();
    let answer = client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }));
    assert_eq!(answer["result"]["setup"], json!({ "ready": false, "needs": ["account"] }), "{answer}");
    let refused = client.ask(json!({ "do": "command", "name": "thread.create", "args": { "title": "Plan my week" } }));
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["rejected"]["why"], "not_set_up", "{refused}");
    assert_eq!(refused["rejected"]["needs"], json!(["account"]), "{refused}");
    assert_eq!(refused["rejected"]["reason"], "Connect a provider or account to run this", "{refused}");
    assert!(client.get("rows", json!({ "kind": "thread" })).as_array().unwrap().is_empty(), "no thread was made");
}

/// No account at all: an added harness put on pill-router, connected and
/// on, is ready and a bare Home send makes its thread. Switched off, or
/// disconnected, a provider or an account is needed again, and the send is
/// refused in those words.
#[test]
fn a_harness_on_pill_router_needs_no_account_until_it_is_switched_off_or_disconnected() {
    let scratch = Scratch::new("first-send-pill-router");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    let status = |client: &mut Client| {
        let answer = client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"]["setup"].clone()
    };
    let send = json!({ "do": "command", "name": "thread.create", "args": { "title": "Plan my week" } });
    let refused_for_account = |client: &mut Client| {
        let refused = client.ask(send.clone());
        assert_eq!(refused["ok"], false, "{refused}");
        assert_eq!(refused["rejected"]["why"], "not_set_up", "{refused}");
        assert_eq!(refused["rejected"]["needs"], json!(["account"]), "{refused}");
        assert_eq!(refused["rejected"]["reason"], "Connect a provider or account to run this", "{refused}");
    };

    client.harness("opencode");
    client.done("pill_router.connect", json!({ "url": "http://127.0.0.1:9", "verify": false }));
    // Connected, with nothing put on it yet: an account is still needed.
    assert_eq!(status(&mut client), json!({ "ready": false, "needs": ["account"] }));
    refused_for_account(&mut client);

    client.done("harness.set_auth", json!({ "harness": "opencode", "mode": "pill_router" }));
    assert_eq!(status(&mut client), json!({ "ready": true, "needs": [] }));
    let made = client.ask(send.clone());
    assert_eq!(made["ok"], true, "{made}");

    client.done("pill_router.update", json!({ "enabled": false, "verify": false }));
    assert_eq!(status(&mut client), json!({ "ready": false, "needs": ["account"] }));
    refused_for_account(&mut client);

    client.done("pill_router.update", json!({ "enabled": true, "verify": false }));
    assert_eq!(status(&mut client), json!({ "ready": true, "needs": [] }));
    client.done("pill_router.disconnect", json!({}));
    assert_eq!(status(&mut client), json!({ "ready": false, "needs": ["account"] }));
    refused_for_account(&mut client);
    let threads = client.get("rows", json!({ "kind": "thread" }));
    assert_eq!(threads.as_array().unwrap().len(), 1, "only the send made while ready: {threads}");
}

/// What the app is told new work runs on (`settings.defaults` `runs_on`)
/// names its harness where two run the model: Home sends back what it is
/// told, and a thread made on the model alone has no harness to start in.
#[test]
fn what_new_work_runs_on_names_its_harness_where_two_run_it() {
    let scratch = Scratch::new("first-send-runs-on");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("model.add", json!({ "name": "everyday", "names": { "harnesses": [], "providers": [] }, "efforts": [], "accounts": [] }));
    // Set while one harness runs it, so the default names none; then two do.
    client.done("workspace.set_default_model", json!({ "model": "everyday" }));
    client.harness("b-harness");
    let answer = client.ask(json!({ "do": "read", "name": "settings.defaults", "args": {} }));
    assert_eq!(answer["ok"], true, "{answer}");
    let on = &answer["result"]["runs_on"];
    assert_eq!((&on["model"], &on["harness"]), (&json!("everyday"), &json!("a-harness")), "{answer}");
}
