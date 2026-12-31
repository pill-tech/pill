//! Per-harness model toggles (`harness.set_model`, `harness.set_models`):
//! several harnesses share one provider (an API provider, pill-router, a
//! sign-in) and each turns models on or off for itself alone
//! (`Routing::harness_models`). The provider's own switch, catalog and
//! credentials stay shared and untouched; a harness with no word on a model
//! goes by the provider's switch, so records from before read as they did.

use crate::common;

use common::*;
use pill_proto::api::ApiWire;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore as _;
use std::collections::BTreeMap;

const URL: &str = "http://127.0.0.1:8317";

fn provider(name: &str, harnesses: &[&str], models: &[&str]) -> Command {
    Command::ApiProviderAdd(ApiProviderAdd {
        name: name.into(),
        preset: pill_proto::api::ApiPreset::Custom,
        label: None,
        base_url: Some("https://router.example".into()),
        wire: Some(ApiWire::OpenaiCompatible),
        models: models.iter().map(|m| ((*m).to_owned(), String::new())).collect::<BTreeMap<_, _>>(),
        caps: BTreeMap::new(),
        harnesses: Some(harnesses.iter().map(|h| (*h).to_owned()).collect()),
        verify: false,
        credential: format!("keys/{name}"),
        key: None,
        secret_ref: None,
    })
}

fn on_api(harness: &str, provider: &str) -> Command {
    Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode: AuthMode::Api, provider: Some(provider.into()) })
}

fn set_model(harness: &str, source: Option<&str>, model: &str, enabled: bool) -> Command {
    Command::HarnessSetModel(HarnessSetModel { harness: harness.into(), source: source.map(str::to_owned), model: model.into(), enabled: Some(enabled) })
}

fn clear_model(harness: &str, source: Option<&str>, model: &str) -> Command {
    Command::HarnessSetModel(HarnessSetModel { harness: harness.into(), source: source.map(str::to_owned), model: model.into(), enabled: None })
}

fn set_models(harness: &str, source: Option<&str>, models: &[(&str, bool)]) -> Command {
    Command::HarnessSetModels(HarnessSetModels { harness: harness.into(), source: source.map(str::to_owned), models: models.iter().map(|(m, on)| ((*m).to_owned(), Some(*on))).collect() })
}

fn account_set(account: &str, model: &str, enabled: bool) -> Command {
    Command::AccountSetModel(AccountSetModel { account: account.into(), model: model.into(), id: None, enabled: Some(enabled), caps: None, display_name: None })
}

fn thread_with(w: &mut World, model: &str, harness: &str) -> Result<Applied, Rejected> {
    let mut create = new_thread(None, "A thread");
    create.model = Some(model.into());
    create.harness = Some(harness.into());
    w.send(w.member(), Command::ThreadCreate(create))
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn account(w: &World, name: &str) -> Account {
    w.store.find::<Account>(name).unwrap().unwrap()
}

fn view(w: &World, name: &str) -> AccountView {
    w.store.accounts().unwrap().into_iter().find(|v| v.name == name).unwrap_or_else(|| panic!("no view {name}"))
}

fn invalid(rejected: Rejected) -> String {
    match rejected {
        Rejected::Invalid { reason } => reason,
        other => panic!("not refused as invalid: {other:?}"),
    }
}

/// OpenCode and Pi, both on one API provider serving three models of no
/// maker's family.
fn shared(w: &mut World) {
    for harness in ["opencode", "pi", "claude-code", "codex"] {
        w.harness(harness);
    }
    w.ok(w.member(), provider("shared", &["opencode", "pi"], &["glm-5.3", "kimi-k3", "qwen-4"]));
    w.ok(w.member(), on_api("opencode", "shared"));
    w.ok(w.member(), on_api("pi", "shared"));
}

#[test]
fn records_from_before_read_as_they_did_and_an_empty_choice_is_never_written() {
    let routing: Routing = serde_json::from_value(serde_json::json!({ "harnesses": { "opencode": { "mode": "api", "provider": "x" } } })).unwrap();
    assert!(routing.harness_models.is_empty());
    let written = serde_json::to_value(&routing).unwrap();
    assert!(written.get("harness_models").is_none(), "{written}");
    let routing: Routing = serde_json::from_value(serde_json::json!({ "harness_models": { "pi": { "api:x": { "glm-5.3": false } } } })).unwrap();
    assert_eq!(pill_proto::api::harness_model_override(&routing, "Pi", "api:x", " glm-5.3 "), Some(false));
    assert_eq!(pill_proto::api::harness_model_override(&routing, "opencode", "api:x", "glm-5.3"), None);
}

#[test]
fn harnesses_sharing_a_provider_each_keep_their_own_models() {
    let mut w = World::new();
    shared(&mut w);
    // Nothing chosen: both run every model, as ever.
    for harness in ["opencode", "pi"] {
        for model in ["glm-5.3", "kimi-k3", "qwen-4"] {
            thread_with(&mut w, model, harness).unwrap_or_else(|e| panic!("{model} in {harness}: {e}"));
        }
    }
    assert!(view(&w, "shared").withheld.is_empty());
    // OpenCode turns kimi off for itself, by the source it runs on now.
    let applied = w.ok(w.member(), set_model("opencode", None, "kimi-k3", false));
    assert_eq!(events_of(&applied.events, EventKind::WorkspaceRoutingSet).len(), 1);
    assert!(!workspace(&w).routing.harness_models["opencode"]["api:shared"]["kimi-k3"]);
    assert!(matches!(thread_with(&mut w, "kimi-k3", "opencode").unwrap_err(), Rejected::HarnessNeeded { .. }));
    thread_with(&mut w, "kimi-k3", "pi").expect("Pi keeps it");
    // The provider's own switch is untouched, and the gateway keeps it from OpenCode alone.
    let row = account(&w, "shared");
    assert!(row.catalog.models.get("kimi-k3").is_none_or(|m| m.enabled));
    assert!(row.models.contains_key("kimi-k3"));
    let v = view(&w, "shared");
    assert_eq!(v.withheld.get("opencode"), Some(&vec!["kimi-k3".to_owned()]));
    assert!(!v.withheld.contains_key("pi"));
    // Told again: nothing changes.
    assert!(matches!(w.ok(w.member(), set_model("opencode", None, "kimi-k3", false)).output, Output::Skipped { .. }));
    // On again for OpenCode.
    w.ok(w.member(), set_model("OpenCode", Some("api:shared"), "kimi-k3", true));
    thread_with(&mut w, "kimi-k3", "opencode").expect("on again");
    assert!(view(&w, "shared").withheld.get("opencode").is_none_or(|w| !w.contains(&"kimi-k3".to_owned())));
}

#[test]
fn a_harness_may_run_a_model_the_provider_has_off_for_the_rest() {
    let mut w = World::new();
    shared(&mut w);
    w.ok(w.member(), account_set("shared", "qwen-4", false));
    assert!(!account(&w, "shared").models.contains_key("qwen-4"));
    // Pi turns it on for itself alone: the provider serves it again, the
    // catalog's switch stays off, and OpenCode is kept from it.
    w.ok(w.member(), set_model("pi", None, "qwen-4", true));
    let row = account(&w, "shared");
    assert!(row.models.contains_key("qwen-4"), "served for Pi");
    assert!(!row.catalog.models["qwen-4"].enabled, "the shared switch is untouched");
    thread_with(&mut w, "qwen-4", "pi").expect("Pi runs it");
    assert!(matches!(thread_with(&mut w, "qwen-4", "opencode").unwrap_err(), Rejected::HarnessNeeded { .. }));
    assert!(view(&w, "shared").withheld["opencode"].contains(&"qwen-4".to_owned()));
    // A listing found again keeps Pi's choice.
    let found = |name: &str| FoundModel { name: name.into(), id: name.into(), ..Default::default() };
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "shared".into(), models: vec![found("glm-5.3"), found("kimi-k3"), found("qwen-4")], error: None, hidden: Vec::new() })).unwrap();
    assert!(account(&w, "shared").models.contains_key("qwen-4"));
    // Pi moves to another provider: what it alone turned on leaves the old one.
    w.ok(w.member(), provider("other", &["pi"], &["glm-5.3"]));
    w.ok(w.member(), on_api("pi", "other"));
    assert!(!account(&w, "shared").models.contains_key("qwen-4"));
    // ... and its choice there is kept, should it come back.
    assert!(workspace(&w).routing.harness_models["pi"]["api:shared"]["qwen-4"]);
    w.ok(w.member(), on_api("pi", "shared"));
    assert!(account(&w, "shared").models.contains_key("qwen-4"));
}

#[test]
fn a_batch_is_checked_whole_before_any_of_it_is_set() {
    let mut w = World::new();
    shared(&mut w);
    let why = invalid(w.refused(w.member(), set_models("opencode", None, &[("glm-5.3", false), ("no-such-model", false)])));
    assert!(why.contains("no-such-model"), "{why}");
    assert!(workspace(&w).routing.harness_models.is_empty(), "nothing set");
    assert!(invalid(w.refused(w.member(), set_models("opencode", None, &[]))).contains("at least one"));
    let many: Vec<(String, Option<bool>)> = (0..=pill_proto::api::HARNESS_MODELS_BATCH_MOST).map(|i| (format!("m{i}"), Some(false))).collect();
    let many = Command::HarnessSetModels(HarnessSetModels { harness: "opencode".into(), source: None, models: many.into_iter().collect() });
    assert!(invalid(w.refused(w.member(), many)).contains("at most"));
    w.ok(w.member(), set_models("opencode", None, &[("glm-5.3", false), ("qwen-4", false)]));
    assert_eq!(workspace(&w).routing.harness_models["opencode"]["api:shared"].len(), 2);
    assert!(matches!(w.ok(w.member(), set_models("opencode", None, &[("glm-5.3", false), ("qwen-4", false)])).output, Output::Skipped { .. }));
}

#[test]
fn the_harness_and_the_source_are_checked() {
    let mut w = World::new();
    shared(&mut w);
    // Not a harness pill runs, or one it no longer does.
    assert!(invalid(w.refused(w.member(), set_model("nope", None, "glm-5.3", false))).contains("no harness"));
    assert!(invalid(w.refused(w.member(), set_model("gemini-cli", None, "glm-5.3", false))).contains("no longer"));
    // Pi has no account of its own (OpenCode signs in at the hub now); a
    // source that is none.
    assert!(invalid(w.refused(w.member(), set_model("pi", Some("account"), "glm-5.3", false))).contains("no account"));
    assert!(invalid(w.refused(w.member(), set_model("opencode", Some("elsewhere"), "glm-5.3", false))).contains("a source is"));
    assert!(invalid(w.refused(w.member(), set_model("opencode", Some("api:gone"), "glm-5.3", false))).contains("no API provider"));
    // pill-router not connected.
    assert!(!invalid(w.refused(w.member(), set_model("opencode", Some("pill_router"), "glm-5.3", false))).is_empty());
    // Pi with nothing to run on, and no source named.
    let mut bare = World::new();
    bare.harness("pi");
    assert!(invalid(bare.refused(bare.member(), set_model("pi", None, "glm-5.3", false))).contains("runs on nothing"));
    // Turned on, a model must be one the harness can run there: Claude is
    // never Codex's.
    w.ok(w.member(), provider("mixed", &["codex"], &["claude-opus-5-5", "gpt-6-sol"]));
    w.ok(w.member(), on_api("codex", "mixed"));
    assert!(invalid(w.refused(w.member(), set_model("codex", None, "claude-opus-5-5", true))).contains("cannot run"));
    w.ok(w.member(), set_model("codex", None, "gpt-6-sol", false));
    // An agent cannot change it by itself: a member's alone (a Settings
    // command an agent calls is asked of the member, not made).
    let thread = w.thread(None, "An agent");
    let _ = w.send(World::agent(&thread), set_model("pi", None, "glm-5.3", false));
    assert!(!workspace(&w).routing.harness_models.contains_key("pi"), "an agent's call sets nothing");
}

#[test]
fn removing_the_provider_or_the_harness_drops_its_choices() {
    let mut w = World::new();
    shared(&mut w);
    w.ok(w.member(), set_model("opencode", None, "glm-5.3", false));
    w.ok(w.member(), set_model("pi", None, "kimi-k3", false));
    w.ok(w.member(), Command::ApiProviderRemove(OnApiProvider { name: "shared".into() }));
    assert!(workspace(&w).routing.harness_models.is_empty(), "{:?}", workspace(&w).routing.harness_models);

    let mut w = World::new();
    shared(&mut w);
    w.ok(w.member(), set_model("opencode", None, "glm-5.3", false));
    w.ok(w.member(), set_model("pi", None, "kimi-k3", false));
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "opencode".into() }));
    let left = workspace(&w).routing.harness_models;
    assert!(!left.contains_key("opencode"));
    assert!(left.contains_key("pi"));
}

fn routed(id: &str, enabled: bool) -> PillRouterModel {
    PillRouterModel { id: id.into(), aliases: Vec::new(), wires: vec![PillRouterWire::OpenaiChat], harnesses: Vec::new(), available: true, http_tools_supported: true, enabled, efforts: Vec::new(), tier_kinds: Vec::new(), speeds: Vec::new(), default_speed: None, input: None }
}

#[test]
fn harnesses_on_pill_router_each_keep_their_own_models() {
    let mut w = World::new();
    for harness in ["opencode", "pi"] {
        w.harness(harness);
    }
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: URL.into(), enabled: None, verify: false, has_key: true, key: None, secret_ref: None }));
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced {
        url: None,
        has_key: None,
        status: PillRouterStatus { ok: true, ..Default::default() },
        models: vec![routed("glm-5.3", true), routed("kimi-k3", true)],
    }))
    .unwrap();
    for harness in ["opencode", "pi"] {
        w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode: AuthMode::PillRouter, provider: None }));
    }
    // The member turns kimi off on pill-router: its row goes.
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "kimi-k3".into(), enabled: false }));
    assert!(w.store.find::<Model>("kimi-k3").unwrap().is_none());
    // Pi turns it on for itself: the row is back, served to Pi alone.
    w.ok(w.member(), set_model("pi", None, "kimi-k3", true));
    assert!(workspace(&w).routing.harness_models["pi"]["pill_router"]["kimi-k3"]);
    assert!(!workspace(&w).pill_router.unwrap().models["kimi-k3"].enabled, "the member's switch is untouched");
    assert!(w.store.find::<Model>("kimi-k3").unwrap().is_some());
    thread_with(&mut w, "kimi-k3", "pi").expect("Pi runs it");
    assert!(thread_with(&mut w, "kimi-k3", "opencode").is_err());
    let chat = view(&w, pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_CHAT);
    assert!(chat.models.contains_key("kimi-k3"));
    assert_eq!(chat.withheld.get("opencode"), Some(&vec!["kimi-k3".to_owned()]));
    assert!(!chat.withheld.contains_key("pi"));
    // OpenCode turns glm off for itself.
    w.ok(w.member(), set_model("opencode", None, "glm-5.3", false));
    assert!(thread_with(&mut w, "glm-5.3", "opencode").is_err());
    thread_with(&mut w, "glm-5.3", "pi").expect("Pi keeps it");
    // A model pill-router does not route is refused.
    assert!(invalid(w.refused(w.member(), set_model("pi", None, "nope", true))).contains("routes no model"));
    // Disconnected: every choice on it goes.
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    assert!(workspace(&w).routing.harness_models.is_empty());
}

#[test]
fn the_canonical_helpers_fall_back_to_each_sources_own_switch() {
    let mut w = World::new();
    shared(&mut w);
    w.ok(w.member(), account_set("shared", "qwen-4", false));
    let ws = workspace(&w);
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    let source = pill_proto::api::harness_source_key("opencode", &ws.routing, &accounts);
    assert_eq!(source.as_deref(), Some("api:shared"));
    assert_eq!(pill_proto::api::harness_source_key("claude-code", &ws.routing, &accounts).as_deref(), Some("account"));
    assert!(pill_proto::api::harness_model_enabled("opencode", "api:shared", "glm-5.3", &ws.routing, &accounts, None));
    assert!(!pill_proto::api::harness_model_enabled("opencode", "api:shared", "qwen-4", &ws.routing, &accounts, None));
    // With no choice kept at all, the source's own switch decides.
    assert!(!pill_proto::api::harness_allows_model_on_source("opencode", "qwen-4", &ws.routing, &accounts, None));
    assert!(pill_proto::api::harness_allows_model_on_source("opencode", "glm-5.3", &ws.routing, &accounts, None));
}

// ------------------------------------------------- Review 1 regressions

fn withheld(w: &World, name: &str) -> BTreeMap<String, Vec<String>> {
    w.store.accounts().unwrap().into_iter().find(|v| v.name == name).map(|v| v.withheld).unwrap_or_default()
}

fn runs(w: &mut World, model: &str, harness: &str) -> bool {
    thread_with(w, model, harness).is_ok()
}

fn provider_update(name: &str, models: BTreeMap<String, String>) -> Command {
    Command::ApiProviderUpdate(ApiProviderUpdate { name: name.into(), label: None, base_url: None, wire: None, models: Some(models), harnesses: None, verify: false, credential: None, key: None, secret_ref: None })
}

/// Pi alone runs `qwen-4`, which the provider's own switch has off.
fn pi_alone_runs_qwen(w: &mut World) {
    shared(w);
    w.ok(w.member(), account_set("shared", "qwen-4", false));
    w.ok(w.member(), set_model("pi", None, "qwen-4", true));
    assert!(!account(w, "shared").catalog.models["qwen-4"].enabled);
    assert!(runs(w, "qwen-4", "pi"));
    assert!(!runs(w, "qwen-4", "opencode"));
}

fn qwen_stays_pis_alone(w: &mut World) {
    assert!(!account(w, "shared").catalog.models["qwen-4"].enabled, "the shared switch stays off");
    assert!(account(w, "shared").models.contains_key("qwen-4"), "still served for Pi");
    assert!(runs(w, "qwen-4", "pi"), "Pi keeps it");
    assert!(!runs(w, "qwen-4", "opencode"), "OpenCode never gets it");
    assert!(withheld(w, "shared").get("opencode").is_some_and(|m| m.contains(&"qwen-4".to_owned())));
}

/// REPRO1: removing an unrelated model never switches a harness-only model
/// on for every harness.
#[test]
fn removing_a_providers_model_leaves_a_harness_only_model_to_that_harness() {
    let mut w = World::new();
    pi_alone_runs_qwen(&mut w);
    w.ok(w.member(), set_model("pi", None, "glm-5.3", false));
    w.ok(w.member(), Command::ApiProviderRemoveModel(ApiProviderRemoveModel { name: "shared".into(), model: "glm-5.3".into() }));
    let row = account(&w, "shared");
    assert!(!row.models.contains_key("glm-5.3") && !row.catalog.models.contains_key("glm-5.3"));
    qwen_stays_pis_alone(&mut w);
    // Pi's choice of the removed model went with it.
    assert!(!workspace(&w).routing.harness_models["pi"]["api:shared"].contains_key("glm-5.3"));
    assert!(matches!(w.ok(w.member(), Command::ApiProviderRemoveModel(ApiProviderRemoveModel { name: "shared".into(), model: "glm-5.3".into() })).output, Output::Skipped { .. }));
}

/// REPRO1b: a whole list, read back from what the provider serves or left
/// without the harness-only model, never flips it on for every harness nor
/// takes it from the harness that chose it.
#[test]
fn a_whole_model_list_keeps_harness_only_models_to_their_harness() {
    let mut w = World::new();
    pi_alone_runs_qwen(&mut w);
    // Without it, as the member's own switch has it: nothing changes.
    let without = BTreeMap::from([("glm-5.3".to_owned(), String::new()), ("kimi-k3".to_owned(), String::new())]);
    let _ = w.send(w.member(), provider_update("shared", without));
    qwen_stays_pis_alone(&mut w);
    // Read back from what it serves, one unrelated model taken out.
    let mut read_back = account(&w, "shared").models.clone();
    assert!(read_back.contains_key("qwen-4"));
    read_back.remove("glm-5.3");
    w.ok(w.member(), provider_update("shared", read_back));
    assert!(!account(&w, "shared").models.contains_key("glm-5.3"));
    qwen_stays_pis_alone(&mut w);
}

/// A whole list that leaves out a model a harness turned on for itself
/// still turns the provider's own switch off for every other harness: the
/// account serving it all the same (for that harness) never swallows the
/// member's change.
#[test]
fn a_whole_model_list_turns_the_shared_switch_off_though_a_harness_keeps_it() {
    let mut w = World::new();
    shared(&mut w);
    let found = |name: &str| FoundModel { name: name.into(), id: name.into(), ..Default::default() };
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "shared".into(), models: vec![found("glm-5.3"), found("kimi-k3"), found("qwen-4")], error: None, hidden: Vec::new() })).unwrap();
    w.ok(w.member(), set_model("pi", None, "kimi-k3", true));
    assert!(runs(&mut w, "kimi-k3", "opencode"));
    let without = BTreeMap::from([("glm-5.3".to_owned(), String::new()), ("qwen-4".to_owned(), String::new())]);
    assert!(matches!(w.ok(w.member(), provider_update("shared", without.clone())).output, Output::Done));
    let row = account(&w, "shared");
    assert!(row.catalog.models.get("kimi-k3").is_some_and(|m| !m.enabled), "the shared switch follows the member");
    assert!(row.models.contains_key("kimi-k3"), "still served for Pi");
    assert!(runs(&mut w, "kimi-k3", "pi"), "Pi keeps it");
    assert!(!runs(&mut w, "kimi-k3", "opencode"), "OpenCode goes by the shared switch");
    assert!(withheld(&w, "shared").get("opencode").is_some_and(|m| m.contains(&"kimi-k3".to_owned())));
    // The same list again changes nothing.
    assert!(matches!(w.ok(w.member(), provider_update("shared", without)).output, Output::Skipped { .. }));
}

fn codex_sign_in(w: &mut World) {
    for h in ["codex", "opencode"] {
        w.harness(h);
    }
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "Codex".into(),
            provider: "codex".into(),
            kind: AccountKind::SignIn,
            plan: "Plus".into(),
            format: "responses".into(),
            address: "https://chatgpt.com/backend-api/codex".into(),
            credential: String::new(),
            key_in: None,
            models: BTreeMap::new(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    let found = |name: &str| FoundModel { name: name.into(), id: name.into(), ..Default::default() };
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "Codex".into(), models: vec![found("gpt-6-sol"), found("gpt-6-luna")], error: None, hidden: Vec::new() })).unwrap();
}

/// REPRO6, and `account.update { models }` on a sign-in: its own catalog's
/// switch stays the member's.
#[test]
fn a_sign_ins_models_are_toggled_for_its_harness_alone() {
    let mut w = World::new();
    codex_sign_in(&mut w);
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    assert_eq!(pill_proto::api::harness_source_key("codex", &workspace(&w).routing, &accounts).as_deref(), Some("account"));
    assert!(runs(&mut w, "gpt-6-luna", "codex") && runs(&mut w, "gpt-6-sol", "codex"));
    w.ok(w.member(), set_model("codex", None, "gpt-6-luna", false));
    assert!(!runs(&mut w, "gpt-6-luna", "codex"));
    assert!(runs(&mut w, "gpt-6-sol", "codex"));
    // Off in the sign-in's catalog, on for Codex alone.
    w.ok(w.member(), account_set("Codex", "gpt-6-sol", false));
    assert!(!runs(&mut w, "gpt-6-sol", "codex"));
    w.ok(w.member(), set_model("codex", None, "gpt-6-sol", true));
    let row = account(&w, "Codex");
    assert!(row.models.contains_key("gpt-6-sol") && !row.catalog.models["gpt-6-sol"].enabled);
    assert!(runs(&mut w, "gpt-6-sol", "codex"));
    // A whole list read back, unchanged: the catalog's switch stays off.
    let read_back = account(&w, "Codex").models.clone();
    let _ = w.send(w.member(), Command::AccountUpdate(AccountUpdate { account: "Codex".into(), plan: None, format: None, address: None, credential: None, models: Some(read_back), billed_by_use: None }));
    assert!(!account(&w, "Codex").catalog.models["gpt-6-sol"].enabled);
    assert!(account(&w, "Codex").models.contains_key("gpt-6-sol"));
    // A list without it: Codex keeps it all the same.
    let without = BTreeMap::from([("gpt-6-luna".to_owned(), String::new())]);
    let _ = w.send(w.member(), Command::AccountUpdate(AccountUpdate { account: "Codex".into(), plan: None, format: None, address: None, credential: None, models: Some(without), billed_by_use: None }));
    assert!(!account(&w, "Codex").catalog.models["gpt-6-sol"].enabled);
    assert!(runs(&mut w, "gpt-6-sol", "codex"));
}

/// REPRO2: a model linked to a provider by hand stays every harness's once
/// some harness keeps a choice.
#[test]
fn a_model_linked_by_hand_stays_on_once_a_harness_keeps_a_choice() {
    let mut w = World::new();
    shared(&mut w);
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "mimo-2".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["shared".into()] }));
    let row = account(&w, "shared");
    assert!(row.models.contains_key("mimo-2") && !row.catalog.models.contains_key("mimo-2"));
    assert!(runs(&mut w, "mimo-2", "opencode"));
    w.ok(w.member(), set_model("pi", None, "glm-5.3", false));
    assert!(runs(&mut w, "mimo-2", "opencode"));
    assert!(runs(&mut w, "mimo-2", "pi"));
    assert!(withheld(&w, "shared").values().all(|m| !m.contains(&"mimo-2".to_owned())), "{:?}", withheld(&w, "shared"));
}

fn thread(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn fails(w: &mut World, id: &ThreadId, reason: &str) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: id.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let turn = thread(w, id).turn.expect("a turn runs");
    w.hub(Command::HubTurnEnd(TurnEnd { thread: id.clone(), turn: Some(turn), how: HowEnded::Failed, reason: Some(reason.into()) })).unwrap();
}

fn refusal(model: &str) -> String {
    format!("unexpected status 400 Bad Request: {{\"detail\":\"The '{model}' model is not supported when using Codex with a ChatGPT account.\"}}")
}

/// REPRO3: a provider refusing a model a harness turned on for itself is
/// learned, and it is served no more; turned on again by the member, it is
/// tried again, and only it is said to be.
#[test]
fn a_refused_harness_only_model_is_learned_and_tried_again_when_turned_on() {
    let mut w = World::new();
    w.place("The machine", 6);
    pi_alone_runs_qwen(&mut w);
    let t: ThreadId = made(&thread_with(&mut w, "qwen-4", "pi").unwrap());
    fails(&mut w, &t, &refusal("qwen-4"));
    let row = account(&w, "shared");
    let entry = &row.catalog.models["qwen-4"];
    assert!(entry.refused.is_some() && !entry.enabled && entry.refused_off);
    assert!(!row.models.contains_key("qwen-4"), "served no more");
    assert!(!runs(&mut w, "qwen-4", "pi"));
    // The member turns it on for Pi again: tried again, and the event names it alone.
    let applied = w.ok(w.member(), set_models("pi", None, &[("qwen-4", true), ("kimi-k3", true)]));
    let updated = events_of(&applied.events, EventKind::AccountUpdated);
    let tried: Vec<&serde_json::Value> = updated.iter().filter_map(|e| e.detail.pointer("/catalog/tried_again")).collect();
    assert_eq!(tried, vec![&serde_json::json!(["qwen-4"])]);
    let row = account(&w, "shared");
    assert!(row.catalog.models["qwen-4"].refused.is_none() && !row.catalog.models["qwen-4"].enabled);
    assert!(row.models.contains_key("qwen-4"));
    assert!(runs(&mut w, "qwen-4", "pi"));
}

/// The catalog's own refusals, signed in again: one refused while it was
/// off stays off.
#[test]
fn forgetting_refusals_keeps_a_model_refused_while_off_off() {
    let mut catalog = pill_proto::catalog::Catalog::seeded(&BTreeMap::from([("a".to_owned(), String::new()), ("b".to_owned(), String::new())]), ModelSource::Discovered, "responses");
    catalog.models.get_mut("b").unwrap().enabled = false;
    assert!(catalog.refuse("a", "no"));
    assert!(!catalog.refuse("b", "no"), "an off model is not refused by `refuse`");
    assert!(catalog.refuse_served_off("b", "no"));
    assert!(!catalog.refuse_served_off("b", "no"), "once");
    assert!(catalog.forget_refusals());
    assert!(catalog.models["a"].enabled && catalog.models["a"].refused.is_none());
    assert!(!catalog.models["b"].enabled && catalog.models["b"].refused.is_none() && !catalog.models["b"].refused_off);
}

/// REPRO4: a harness's auth moving by itself, then its last choice pruned,
/// never leaves what it chose served to every harness.
#[test]
fn a_harness_only_model_follows_its_harness_when_its_auth_moves_by_itself() {
    let mut w = World::new();
    for harness in ["opencode", "pi"] {
        w.harness(harness);
    }
    w.ok(w.member(), provider("shared", &["opencode", "pi"], &["glm-5.3", "kimi-k3", "qwen-4"]));
    w.ok(w.member(), on_api("pi", "shared"));
    w.ok(w.member(), account_set("shared", "qwen-4", false));
    w.ok(w.member(), set_model("opencode", None, "qwen-4", true));
    assert!(account(&w, "shared").models.contains_key("qwen-4"));
    assert!(!runs(&mut w, "qwen-4", "pi"));
    // A provider whose name comes first now names OpenCode: its default moves there.
    w.ok(w.member(), provider("a-first", &["opencode"], &["glm-5.3"]));
    assert!(!account(&w, "shared").models.contains_key("qwen-4"), "it left with OpenCode");
    assert!(!runs(&mut w, "qwen-4", "pi"));
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "opencode".into() }));
    assert!(workspace(&w).routing.harness_models.is_empty());
    let row = account(&w, "shared");
    assert!(!row.models.contains_key("qwen-4") && !row.catalog.models["qwen-4"].enabled);
    assert!(!runs(&mut w, "qwen-4", "pi"));
    assert!(withheld(&w, "shared").values().all(|m| !m.contains(&"qwen-4".to_owned())));
}

/// REPRO5: what a harness turns on never takes a provider past what it may
/// serve, so the member's and the hub's own changes are never refused for it.
#[test]
fn harness_choices_never_take_a_provider_past_what_it_may_serve() {
    let mut w = World::new();
    shared(&mut w);
    let found = |name: String| FoundModel { id: name.clone(), name, ..Default::default() };
    let listed: Vec<FoundModel> = (0..250).map(|i| found(format!("m{i:03}"))).collect();
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "shared".into(), models: listed.clone(), error: None, hidden: Vec::new() })).unwrap();
    let served = account(&w, "shared").models.len();
    let many = (0..220).map(|i| (format!("m{i:03}"), Some(true))).collect::<BTreeMap<_, _>>();
    let why = invalid(w.refused(w.member(), Command::HarnessSetModels(HarnessSetModels { harness: "pi".into(), source: None, models: many })));
    assert!(why.contains(&pill_proto::api::API_MODELS_MOST.to_string()), "{why}");
    assert!(workspace(&w).routing.harness_models.is_empty(), "nothing set");
    assert_eq!(account(&w, "shared").models.len(), served);
    // Within it: fine, and the member and the hub go on as before.
    let some = (0..50).map(|i| (format!("m{i:03}"), Some(true))).collect::<BTreeMap<_, _>>();
    w.ok(w.member(), Command::HarnessSetModels(HarnessSetModels { harness: "pi".into(), source: None, models: some }));
    w.ok(w.member(), account_set("shared", "kimi-k3", false));
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "shared".into(), models: listed, error: None, hidden: Vec::new() })).unwrap();
    assert!(account(&w, "shared").models.contains_key("m049"));
}

/// `enabled: null` clears a harness's word: the source's switch decides
/// again, and a harness or source left with nothing is dropped.
#[test]
fn clearing_a_choice_goes_back_to_the_sources_switch() {
    let mut w = World::new();
    shared(&mut w);
    w.ok(w.member(), set_model("pi", None, "kimi-k3", false));
    w.ok(w.member(), set_model("pi", None, "glm-5.3", false));
    assert!(!runs(&mut w, "kimi-k3", "pi"));
    w.ok(w.member(), clear_model("pi", None, "kimi-k3"));
    assert!(runs(&mut w, "kimi-k3", "pi"));
    assert_eq!(workspace(&w).routing.harness_models["pi"]["api:shared"].keys().collect::<Vec<_>>(), vec!["glm-5.3"]);
    assert!(matches!(w.ok(w.member(), clear_model("pi", None, "kimi-k3")).output, Output::Skipped { .. }));
    w.ok(w.member(), Command::HarnessSetModels(HarnessSetModels { harness: "pi".into(), source: None, models: BTreeMap::from([("glm-5.3".to_owned(), None)]) }));
    assert!(workspace(&w).routing.harness_models.is_empty(), "{:?}", workspace(&w).routing.harness_models);
    // As JSON: `null` reads as cleared, a bool as before.
    let wire: HarnessSetModel = serde_json::from_value(serde_json::json!({ "harness": "pi", "model": "glm-5.3", "enabled": null })).unwrap();
    assert_eq!(wire.enabled, None);
    let wire: HarnessSetModel = serde_json::from_value(serde_json::json!({ "harness": "pi", "model": "glm-5.3", "enabled": true })).unwrap();
    assert_eq!(wire.enabled, Some(true));
    // A choice left over for a model the source no longer lists can be cleared.
    w.ok(w.member(), set_model("pi", None, "qwen-4", false));
    w.ok(w.member(), Command::ApiProviderRemoveModel(ApiProviderRemoveModel { name: "shared".into(), model: "kimi-k3".into() }));
    w.ok(w.member(), clear_model("pi", None, "qwen-4"));
    assert!(workspace(&w).routing.harness_models.is_empty());
}

/// Put on pill-router and back: what a harness chose on each source is kept
/// apart, and served on the one it runs on now.
#[test]
fn a_harness_keeps_its_choice_on_each_source_as_it_moves() {
    let mut w = World::new();
    shared(&mut w);
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: URL.into(), enabled: None, verify: false, has_key: true, key: None, secret_ref: None }));
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None, status: PillRouterStatus { ok: true, ..Default::default() }, models: vec![routed("glm-5.3", true), routed("kimi-k3", true)] })).unwrap();
    w.ok(w.member(), set_model("pi", None, "kimi-k3", false));
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "pi".into(), mode: AuthMode::PillRouter, provider: None }));
    assert!(runs(&mut w, "kimi-k3", "pi"), "on pill-router, its choice on the provider does not hold");
    w.ok(w.member(), set_model("pi", None, "glm-5.3", false));
    assert!(!runs(&mut w, "glm-5.3", "pi"));
    w.ok(w.member(), on_api("pi", "shared"));
    assert!(!runs(&mut w, "kimi-k3", "pi"), "back on the provider, its choice there holds");
    assert!(runs(&mut w, "glm-5.3", "pi"));
    let kept = &workspace(&w).routing.harness_models["pi"];
    assert!(kept.contains_key("api:shared") && kept.contains_key("pill_router"));
    // A new address forgets every choice of pill-router's models.
    w.ok(w.member(), Command::PillRouterUpdate(PillRouterUpdate { url: Some("http://127.0.0.1:8318".into()), ..PillRouterUpdate::default() }));
    assert!(!workspace(&w).routing.harness_models["pi"].contains_key("pill_router"));
}

/// A role's model turned off for its harness: its threads run on the role's
/// fallback, as for a model that is down.
#[test]
fn a_model_turned_off_for_a_harness_falls_back_to_the_roles_fallback() {
    let mut w = World::new();
    w.place("The machine", 6);
    shared(&mut w);
    let p = w.project("Spring launch");
    let role = w.role("writer", |role| {
        role.model = Some("glm-5.3".into());
        role.harness = Some("pi".into());
        role.fallbacks = vec![Fallback { model: "kimi-k3".into(), harness: Some("pi".into()), effort: None, speed: None }];
    });
    let t = w.thread_in(&p, &role, "Writes");
    w.ok(w.member(), set_model("pi", None, "glm-5.3", false));
    let applied = w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let started = events_of(&applied.events, EventKind::TurnStarted);
    let started = started.first().unwrap_or_else(|| panic!("no turn started: {:?}", applied.output));
    assert_eq!((started.detail["model"].as_str(), started.detail["harness"].as_str()), (Some("kimi-k3"), Some("pi")));
}

/// Dictation's cleanup is never set on a model its harness turned off.
#[test]
fn dictation_cleanup_refuses_a_model_turned_off_for_its_harness() {
    let mut w = World::new();
    shared(&mut w);
    let cleanup = |model: &str| Command::DictationSetCleanup(pill_proto::dictation::SetCleanup { enabled: Some(true), harness: Some("pi".into()), model: Some(model.into()), effort: None, prompt: None, reset_prompt: false, ..Default::default() });
    w.ok(w.member(), cleanup("glm-5.3"));
    w.ok(w.member(), set_model("pi", None, "kimi-k3", false));
    let why = invalid(w.refused(w.member(), cleanup("kimi-k3")));
    assert!(why.contains("turned off"), "{why}");
}

/// The short-dictation setting (and the prompt) alone is saved though the
/// cleanup model was turned off for its harness since it was chosen: only a
/// write that chooses the model, or turns cleanup on, checks it again.
#[test]
fn dictation_short_setting_saves_while_its_cleanup_model_is_turned_off() {
    let mut w = World::new();
    shared(&mut w);
    let set = |args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": "dictation.set_cleanup", "args": args })).unwrap() };
    w.ok(w.member(), set(serde_json::json!({ "enabled": true, "harness": "pi", "model": "glm-5.3" })));
    w.ok(w.member(), set_model("pi", None, "glm-5.3", false));
    w.ok(w.member(), set(serde_json::json!({ "skip_short": false })));
    w.ok(w.member(), set(serde_json::json!({ "short_max_words": 12 })));
    w.ok(w.member(), set(serde_json::json!({ "prompt": "Only fix commas." })));
    let c = w.store.find::<Dictation>(DICTATION_KEY).unwrap().unwrap().cleanup;
    assert!(c.enabled && !c.skip_short && c.short_max_words == 12 && c.model == "glm-5.3", "{c:?}");
    // Choosing it again, or turning cleanup on again, still checks it.
    let why = invalid(w.refused(w.member(), set(serde_json::json!({ "model": "glm-5.3", "effort": "" }))));
    assert!(why.contains("turned off"), "{why}");
    w.ok(w.member(), set(serde_json::json!({ "enabled": false })));
    let why = invalid(w.refused(w.member(), set(serde_json::json!({ "enabled": true }))));
    assert!(why.contains("turned off"), "{why}");
}

/// What an earlier hub kept of a harness pill no longer runs goes when the
/// hub starts, its choice of models with it.
#[test]
fn a_retired_harnesss_choices_go_when_the_hub_starts() {
    let dir = std::env::temp_dir().join(format!("pill-harness-toggles-retired-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    shared(&mut w);
    w.ok(w.member(), set_model("pi", None, "kimi-k3", false));
    let raw = rusqlite::Connection::open(&path).unwrap();
    let body: String = raw.query_row("SELECT body FROM r_workspace WHERE id = ?", [WORKSPACE_KEY], |row| row.get(0)).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&body).unwrap();
    value["routing"]["harness_models"]["acp.gemini"] = serde_json::json!({ "account": { "gemini-2.5-pro": true } });
    raw.execute("UPDATE r_workspace SET body = ? WHERE id = ?", [value.to_string(), WORKSPACE_KEY.to_owned()]).unwrap();
    drop(raw);
    assert!(workspace(&w).routing.harness_models.contains_key("acp.gemini"));
    let found = ConnectionFound { host: None, local: String::new(), tailscale: None, tailscale_setup: None, ..Default::default() };
    w.hub(Command::HubConnectionFound(found)).unwrap();
    let left = workspace(&w).routing.harness_models;
    assert!(!left.contains_key("acp.gemini"), "{left:?}");
    assert!(left.contains_key("pi"));
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------- Review 2 regressions

/// A harness whose choices on a provider were kept while it ran elsewhere
/// moves onto it: what that provider then serves for it never wedges the
/// member's or the hub's own changes to its catalog.
#[test]
fn a_harness_moving_onto_a_provider_with_its_choices_never_wedges_its_catalog() {
    let mut w = World::new();
    for harness in ["opencode", "pi"] {
        w.harness(harness);
    }
    let on: Vec<String> = (0..190).map(|i| format!("m{i:03}")).collect();
    let on_refs: Vec<&str> = on.iter().map(String::as_str).collect();
    w.ok(w.member(), provider("big", &["opencode"], &on_refs));
    w.ok(w.member(), provider("small", &["pi"], &["glm-5.3"]));
    w.ok(w.member(), on_api("pi", "small"));
    let found = |name: String| FoundModel { id: name.clone(), name, ..Default::default() };
    let listed: Vec<FoundModel> = on.iter().cloned().chain((0..30).map(|i| format!("x{i:03}"))).map(found).collect();
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "big".into(), models: listed.clone(), error: None, hidden: Vec::new() })).unwrap();
    // Pi, on `small`, keeps 20 of `big`'s offered models on there.
    let twenty = (0..20).map(|i| (format!("x{i:03}"), Some(true))).collect::<BTreeMap<_, _>>();
    w.ok(w.member(), Command::HarnessSetModels(HarnessSetModels { harness: "pi".into(), source: Some("api:big".into()), models: twenty }));
    assert_eq!(account(&w, "big").models.len(), 190);
    // Pi moves onto `big`: it serves 210, 20 of them for Pi alone.
    w.ok(w.member(), on_api("pi", "big"));
    assert_eq!(account(&w, "big").models.len(), 210);
    // The hub's listing, the member's catalog switch and a model added: all taken.
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "big".into(), models: listed, error: None, hidden: Vec::new() })).unwrap();
    w.ok(w.member(), account_set("big", "m000", false));
    w.ok(w.member(), Command::ApiProviderSetModel(ApiProviderSetModel { name: "big".into(), model: "m000".into(), id: String::new(), caps: None }));
    // A whole list read back from what it serves (its 20 for Pi among them) is taken too.
    let read_back = account(&w, "big").models.clone();
    assert!(read_back.len() > pill_proto::api::API_MODELS_MOST);
    let _ = w.ok(w.member(), provider_update("big", read_back));
    assert!(account(&w, "big").models.contains_key("x019"));
    assert!(runs(&mut w, "x019", "pi") && !runs(&mut w, "x019", "opencode"));
}

/// A harness a member added, put back on its own sign-in from an API
/// provider (`own_sign_in`): what it turned on there for itself leaves the
/// provider, so a later whole list never takes it up for every harness.
#[test]
fn a_harness_back_on_its_own_sign_in_takes_its_choices_off_the_provider() {
    let mut w = World::new();
    shared(&mut w);
    w.harness("goose");
    w.ok(w.member(), on_api("goose", "shared"));
    w.ok(w.member(), account_set("shared", "qwen-4", false));
    w.ok(w.member(), set_model("goose", None, "qwen-4", true));
    assert!(account(&w, "shared").models.contains_key("qwen-4"));
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "goose".into(), mode: AuthMode::Account, provider: None }));
    assert!(!account(&w, "shared").models.contains_key("qwen-4"), "it left with Goose");
    let read_back = account(&w, "shared").models.clone();
    let _ = w.send(w.member(), provider_update("shared", read_back));
    assert!(!account(&w, "shared").catalog.models["qwen-4"].enabled);
    assert!(!runs(&mut w, "qwen-4", "opencode"));
}

/// Antigravity on an API provider by default, then given a leased account
/// by the grant broker: what it turned on for itself leaves the provider.
#[test]
fn antigravity_moved_by_its_leased_account_takes_its_choices_off_the_provider() {
    let mut w = World::new();
    w.harness("antigravity");
    w.ok(w.member(), provider("gw", &["antigravity"], &["gemini-4-flash", "gemini-4-argon"]));
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    assert_eq!(pill_proto::api::harness_source_key("antigravity", &workspace(&w).routing, &accounts).as_deref(), Some("api:gw"));
    w.ok(w.member(), account_set("gw", "gemini-4-argon", false));
    w.ok(w.member(), set_model("antigravity", None, "gemini-4-argon", true));
    assert!(account(&w, "gw").models.contains_key("gemini-4-argon"));
    let leased = BTreeMap::from([("gemini-4-neon-high".to_owned(), "gemini-4-neon-high(high)".to_owned())]);
    w.hub(Command::HubAntigravityBroker(AntigravityBroker { on: true, models: leased, efforts: Default::default() })).unwrap();
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    assert_eq!(pill_proto::api::harness_source_key("antigravity", &workspace(&w).routing, &accounts).as_deref(), Some("account"));
    assert!(!account(&w, "gw").models.contains_key("gemini-4-argon"), "it left with Antigravity");
}

/// `account.update { models }` on a sign-in takes each name as it names a
/// model, a stray space and all: never a new model, never the one named
/// switched off.
#[test]
fn a_sign_ins_whole_list_takes_names_trimmed() {
    let mut w = World::new();
    codex_sign_in(&mut w);
    let untrimmed = BTreeMap::from([(" gpt-6-sol".to_owned(), String::new())]);
    w.ok(w.member(), Command::AccountUpdate(AccountUpdate { account: "Codex".into(), plan: None, format: None, address: None, credential: None, models: Some(untrimmed), billed_by_use: None }));
    let row = account(&w, "Codex");
    assert!(row.catalog.models.keys().all(|m| m.trim() == m), "{:?}", row.catalog.models.keys());
    assert!(row.catalog.models["gpt-6-sol"].enabled);
    assert!(!row.catalog.models["gpt-6-luna"].enabled);
    assert_eq!(row.models.keys().collect::<Vec<_>>(), vec!["gpt-6-sol"]);
    assert_eq!(row.catalog.models["gpt-6-sol"].id, "gpt-6-sol");
}

/// Muse Code's `model/list` from a node's machine, each model with `efforts`.
fn muse_listed(ids: &[&str], efforts: &[&str]) -> Command {
    let efforts: Vec<String> = efforts.iter().map(|e| (*e).to_owned()).collect();
    Command::HubHarnessModelsDiscovered(HarnessModelsDiscovered {
        harness: "muse".into(),
        models: ids.iter().map(|id| pill_proto::wire::DiscoveredHarnessModel { id: (*id).into(), efforts: efforts.clone(), ..Default::default() }).collect(),
        keep_unlisted: false,
        none_listed: false,
    })
}

fn source_of(w: &World, harness: &str) -> Option<String> {
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    pill_proto::api::harness_source_key(harness, &workspace(w).routing, &accounts)
}

/// Muse Code on its own sign-in, the one its node keeps (models listed
/// from the node, `from_harness`) and then the hub's (Meta's device code):
/// one source, `account`, and one choice kept across both and across the
/// node listing again.
#[test]
fn muse_code_toggles_its_own_models_on_its_nodes_sign_in_and_the_hubs() {
    let mut w = World::new();
    w.harness("muse");
    w.hub(muse_listed(&["muse-spark-1.3", "muse-wonder-1.0"], &["low", "high"])).unwrap();
    assert_eq!(w.store.find::<Model>("muse-spark-1.3").unwrap().unwrap().from_harness.as_deref(), Some("muse"));
    assert_eq!(source_of(&w, "muse").as_deref(), Some("account"));
    assert!(runs(&mut w, "muse-spark-1.3", "muse") && runs(&mut w, "muse-wonder-1.0", "muse"));
    // The node's own sign-in: off for Muse Code, by the source it runs on now.
    w.ok(w.member(), set_model("Muse Code", None, "muse-spark-1.3", false));
    assert!(!workspace(&w).routing.harness_models["muse"]["account"]["muse-spark-1.3"]);
    assert!(!runs(&mut w, "muse-spark-1.3", "muse"));
    assert!(runs(&mut w, "muse-wonder-1.0", "muse"));
    // Listed again with other efforts: the row follows the list, the choice stays.
    w.hub(muse_listed(&["muse-spark-1.3", "muse-wonder-1.0"], &["low", "medium", "high"])).unwrap();
    assert_eq!(w.store.find::<Model>("muse-spark-1.3").unwrap().unwrap().efforts, vec!["low", "medium", "high"]);
    assert!(!workspace(&w).routing.harness_models["muse"]["account"]["muse-spark-1.3"]);
    assert!(!runs(&mut w, "muse-spark-1.3", "muse"));
    // A model it has no row of is refused.
    assert!(invalid(w.refused(w.member(), set_model("muse", Some("account"), "muse-nope", true))).contains("no model"));
    // Signed in at the hub: the same source, and the choice with it.
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "Muse".into(),
            provider: "muse".into(),
            kind: AccountKind::SignIn,
            plan: String::new(),
            format: "responses".into(),
            address: "https://api.meta.ai".into(),
            credential: String::new(),
            key_in: None,
            models: BTreeMap::new(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    assert_eq!(pill_proto::api::harness_auth("muse", &workspace(&w).routing, &accounts), pill_proto::api::EffectiveAuth::Account { account: Some("Muse".into()) });
    assert_eq!(source_of(&w, "muse").as_deref(), Some("account"));
    assert!(!runs(&mut w, "muse-spark-1.3", "muse"));
    assert!(runs(&mut w, "muse-wonder-1.0", "muse"));
    w.ok(w.member(), set_model("muse", Some("account"), "muse-spark-1.3", true));
    assert!(runs(&mut w, "muse-spark-1.3", "muse"));
    w.ok(w.member(), set_model("muse", None, "muse-wonder-1.0", false));
    assert!(!runs(&mut w, "muse-wonder-1.0", "muse"));
    // The hub's sign-in's own switch is never written for a harness's choice.
    assert!(account(&w, "Muse").catalog.models.is_empty());
    // Cleared: the sign-in's switch again, which has it on.
    w.ok(w.member(), clear_model("muse", None, "muse-wonder-1.0"));
    assert!(runs(&mut w, "muse-wonder-1.0", "muse"));
}

/// Muse Code's own sign-in is Meta's alone, a model its catalog lists with
/// no row of its own as much as one with: what an API provider may give
/// Muse Code never reaches it there.
#[test]
fn muse_code_on_its_own_sign_in_refuses_another_makers_model_with_no_row() {
    let mut w = World::new();
    w.harness("muse");
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "Muse".into(),
            provider: "muse".into(),
            kind: AccountKind::SignIn,
            plan: String::new(),
            format: "responses".into(),
            address: "https://api.meta.ai".into(),
            credential: String::new(),
            key_in: None,
            models: ["muse-spark-1.3", "gpt-6-sol", "claude-opus-5-5"].iter().map(|m| ((*m).to_owned(), String::new())).collect(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    // Each turned off there, then its row removed: the catalog lists it still.
    for model in ["muse-spark-1.3", "gpt-6-sol", "claude-opus-5-5"] {
        w.ok(w.member(), account_set("Muse", model, false));
        w.ok(w.member(), Command::ModelRemove(OnModel { model: model.into() }));
        assert!(w.store.find::<Model>(model).unwrap().is_none(), "{model}: no row");
        assert!(account(&w, "Muse").catalog.models.contains_key(model), "{model}: listed");
    }
    for model in ["gpt-6-sol", "claude-opus-5-5"] {
        assert!(invalid(w.refused(w.member(), set_model("muse", Some("account"), model, true))).contains("cannot run"), "{model}");
    }
    w.ok(w.member(), set_model("muse", Some("account"), "muse-spark-1.3", false));
    w.ok(w.member(), set_model("muse", Some("account"), "muse-spark-1.3", true));
}

fn responses(id: &str, enabled: bool) -> PillRouterModel {
    PillRouterModel { wires: vec![PillRouterWire::OpenaiResponses], ..routed(id, enabled) }
}

/// Muse Code on Meta's API (`api:Meta`, an OpenAI-compatible provider it
/// shares with OpenCode) and on pill-router (OpenAI's Responses API; the
/// member's switch there is `pill_router.set_model`, never the sync): its
/// choice on each source is its own, the provider's switch stays shared,
/// and a choice on one source is kept as it moves to the other.
#[test]
fn muse_code_toggles_models_on_metas_api_and_on_pill_router() {
    let mut w = World::new();
    for harness in ["muse", "opencode"] {
        w.harness(harness);
    }
    w.ok(
        w.member(),
        Command::ApiProviderAdd(ApiProviderAdd {
            name: "Meta".into(),
            preset: pill_proto::api::ApiPreset::Meta,
            label: None,
            base_url: None,
            wire: Some(ApiWire::OpenaiCompatible),
            models: ["muse-spark-1.3", "muse-wonder-1.0"].iter().map(|m| ((*m).to_owned(), String::new())).collect(),
            caps: BTreeMap::new(),
            harnesses: Some(vec!["muse".into(), "opencode".into()]),
            verify: false,
            credential: "keys/Meta".into(),
            key: None,
            secret_ref: None,
        }),
    );
    w.ok(w.member(), on_api("muse", "Meta"));
    w.ok(w.member(), on_api("opencode", "Meta"));
    assert_eq!(source_of(&w, "muse").as_deref(), Some("api:Meta"));
    assert!(runs(&mut w, "muse-spark-1.3", "muse") && runs(&mut w, "muse-wonder-1.0", "muse"));
    w.ok(w.member(), set_model("muse", None, "muse-spark-1.3", false));
    assert!(!workspace(&w).routing.harness_models["muse"]["api:Meta"]["muse-spark-1.3"]);
    assert!(!runs(&mut w, "muse-spark-1.3", "muse"));
    assert!(runs(&mut w, "muse-wonder-1.0", "muse"));
    // Shared: the provider's switch untouched, the gateway keeps it from Muse Code alone.
    assert!(account(&w, "Meta").models.contains_key("muse-spark-1.3"));
    let v = view(&w, "Meta");
    assert_eq!(v.withheld.get("muse"), Some(&vec!["muse-spark-1.3".to_owned()]));
    assert!(!v.withheld.contains_key("opencode"));
    // A choice on its own sign-in says nothing on Meta's API.
    w.ok(w.member(), set_model("muse", Some("account"), "muse-wonder-1.0", false));
    assert!(runs(&mut w, "muse-wonder-1.0", "muse"));
    // pill-router: the member has ember off there; Muse Code turns it on for itself.
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: URL.into(), enabled: None, verify: false, has_key: true, key: None, secret_ref: None }));
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced {
        url: None,
        has_key: None,
        status: PillRouterStatus { ok: true, ..Default::default() },
        models: vec![responses("muse-spark-1.3", true), responses("muse-ember-1.1", true)],
    }))
    .unwrap();
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "muse-ember-1.1".into(), enabled: false }));
    assert!(w.store.find::<Model>("muse-ember-1.1").unwrap().is_none());
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "muse".into(), mode: AuthMode::PillRouter, provider: None }));
    assert_eq!(source_of(&w, "muse").as_deref(), Some("pill_router"));
    assert!(runs(&mut w, "muse-spark-1.3", "muse"), "its choice on Meta's API says nothing on pill-router");
    assert!(!runs(&mut w, "muse-ember-1.1", "muse"));
    w.ok(w.member(), set_models("muse", None, &[("muse-ember-1.1", true), ("muse-spark-1.3", false)]));
    assert!(!workspace(&w).pill_router.unwrap().models["muse-ember-1.1"].enabled, "the member's switch is untouched");
    assert!(w.store.find::<Model>("muse-ember-1.1").unwrap().is_some());
    assert!(runs(&mut w, "muse-ember-1.1", "muse"));
    assert!(!runs(&mut w, "muse-spark-1.3", "muse"));
    let v = view(&w, pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_RESPONSES);
    assert!(v.withheld.get("muse").is_some_and(|m| m.contains(&"muse-spark-1.3".to_owned())), "{:?}", v.withheld);
    // Every source's choice is kept as it moves.
    let kept = &workspace(&w).routing.harness_models["muse"];
    assert!(!kept["api:Meta"]["muse-spark-1.3"] && kept["pill_router"]["muse-ember-1.1"] && !kept["account"]["muse-wonder-1.0"]);
    // A model of another maker pill-router routes is never turned on for it.
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced {
        url: None,
        has_key: None,
        status: PillRouterStatus { ok: true, ..Default::default() },
        models: vec![responses("muse-spark-1.3", true), responses("muse-ember-1.1", true), responses("claude-opus-5-5", true)],
    }))
    .unwrap();
    assert!(invalid(w.refused(w.member(), set_model("muse", None, "claude-opus-5-5", true))).contains("cannot run"));
    // Disconnected: its pill-router choices go, the rest stay.
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    let kept = &workspace(&w).routing.harness_models["muse"];
    assert!(!kept.contains_key("pill_router") && kept.contains_key("api:Meta") && kept.contains_key("account"));
}

/// Muse Code on an API provider runs whatever maker's models the provider
/// serves, though its node lists Meta's alone, each on or off for it by its
/// own switch, and the gateway withholds none of them; Codex there is held
/// to its own family.
#[test]
fn muse_code_on_an_api_provider_runs_any_makers_model_it_serves() {
    let mut w = World::new();
    for harness in ["muse", "codex"] {
        w.harness(harness);
    }
    w.hub(muse_listed(&["muse-spark-1.3"], &["low"])).unwrap();
    w.ok(w.member(), provider("Router", &["muse", "codex"], &["gpt-6-sol", "claude-opus-5-5", "glm-5.3"]));
    for harness in ["muse", "codex"] {
        w.ok(w.member(), on_api(harness, "Router"));
    }
    for model in ["gpt-6-sol", "claude-opus-5-5", "glm-5.3"] {
        assert!(runs(&mut w, model, "muse"), "{model}");
    }
    assert!(!runs(&mut w, "muse-spark-1.3", "muse"), "its own, which the provider does not serve");
    assert!(runs(&mut w, "gpt-6-sol", "codex") && !runs(&mut w, "claude-opus-5-5", "codex"));
    assert_eq!(withheld(&w, "Router"), BTreeMap::from([("codex".to_owned(), vec!["claude-opus-5-5".to_owned()])]));
    w.ok(w.member(), set_model("muse", None, "claude-opus-5-5", false));
    assert!(!runs(&mut w, "claude-opus-5-5", "muse"));
    w.ok(w.member(), set_model("muse", None, "claude-opus-5-5", true));
    assert!(runs(&mut w, "claude-opus-5-5", "muse"));
    assert!(invalid(w.refused(w.member(), set_model("codex", None, "claude-opus-5-5", true))).contains("cannot run"));
}

/// A catalog model's efforts (as its provider lists them) and its
/// `refused_off` (refused while off, served for a harness alone) are kept
/// side by side: through a listing, a refusal, a listing again and the
/// member turning it on for the harness again.
#[test]
fn a_catalog_models_efforts_and_refused_off_live_side_by_side() {
    let mut w = World::new();
    w.place("The machine", 6);
    codex_sign_in(&mut w);
    let found = |name: &str, efforts: &[&str]| FoundModel { name: name.into(), id: name.into(), efforts: efforts.iter().map(|e| (*e).to_owned()).collect(), ..Default::default() };
    let listing = |efforts: &[&str]| {
        Command::HubModelsDiscovered(ModelsDiscovered { account: "Codex".into(), models: vec![found("gpt-6-sol", efforts), found("gpt-6-luna", efforts)], error: None, hidden: Vec::new() })
    };
    w.hub(listing(&["low", "high"])).unwrap();
    let luna = |w: &World| account(w, "Codex").catalog.models["gpt-6-luna"].clone();
    assert_eq!(luna(&w).efforts, vec!["low", "high"]);
    assert!(!luna(&w).refused_off);
    // Off on the sign-in, on for Codex alone; then refused while off.
    w.ok(w.member(), account_set("Codex", "gpt-6-luna", false));
    w.ok(w.member(), set_model("codex", None, "gpt-6-luna", true));
    assert!(account(&w, "Codex").models.contains_key("gpt-6-luna"));
    let t: ThreadId = made(&thread_with(&mut w, "gpt-6-luna", "codex").unwrap());
    fails(&mut w, &t, &refusal("gpt-6-luna"));
    let entry = luna(&w);
    assert!(entry.refused.is_some() && entry.refused_off && !entry.enabled);
    assert_eq!(entry.efforts, vec!["low", "high"], "a refusal keeps its efforts");
    let said = serde_json::to_value(&entry).unwrap();
    assert_eq!((said["efforts"].clone(), said["refused_off"].clone()), (serde_json::json!(["low", "high"]), serde_json::json!(true)));
    let back: pill_proto::catalog::CatalogModel = serde_json::from_value(said).unwrap();
    assert_eq!(back, entry);
    // Listed again with other efforts: they follow; the refusal, off, stays.
    w.hub(listing(&["low", "medium", "high"])).unwrap();
    let entry = luna(&w);
    assert_eq!(entry.efforts, vec!["low", "medium", "high"]);
    assert!(entry.refused.is_some() && entry.refused_off && !entry.enabled);
    assert!(!account(&w, "Codex").models.contains_key("gpt-6-luna"), "still served no more");
    // Turned on for Codex again: tried again, off on the sign-in, efforts kept.
    w.ok(w.member(), set_model("codex", None, "gpt-6-luna", true));
    let entry = luna(&w);
    assert!(entry.refused.is_none() && !entry.refused_off && !entry.enabled);
    assert_eq!(entry.efforts, vec!["low", "medium", "high"]);
    assert!(account(&w, "Codex").models.contains_key("gpt-6-luna"));
    assert!(runs(&mut w, "gpt-6-luna", "codex"));
    // A record from before either reads both as none, and neither is written.
    let mut before = serde_json::to_value(&entry).unwrap();
    let fields = before.as_object_mut().unwrap();
    fields.remove("efforts");
    fields.remove("refused_off");
    let old: pill_proto::catalog::CatalogModel = serde_json::from_value(before).unwrap();
    assert!(old.efforts.is_empty() && !old.refused_off);
    let written = serde_json::to_value(&old).unwrap();
    assert!(written.get("efforts").is_none() && written.get("refused_off").is_none(), "{written}");
}

/// Claude Code on its own sign-in, serving `claude-opus-5-5` and
/// `claude-sonnet-5-5`; OpenCode and Pi added, with no provider yet.
fn claude_signed_in(w: &mut World) {
    w.place("The machine", 6);
    for harness in ["claude-code", "opencode", "pi"] {
        w.harness(harness);
    }
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "Claude".into(),
            provider: "claude".into(),
            kind: AccountKind::SignIn,
            plan: "Max".into(),
            format: "messages".into(),
            address: "https://models.example".into(),
            credential: String::new(),
            key_in: None,
            models: BTreeMap::from([("claude-opus-5-5".to_owned(), String::new()), ("claude-sonnet-5-5".to_owned(), String::new())]),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
}

/// OpenCode and Pi put on one API provider serving the same two models.
fn opus_on_a_provider_too(w: &mut World) {
    w.ok(w.member(), provider("router", &["opencode", "pi"], &["claude-opus-5-5", "claude-sonnet-5-5"]));
    w.ok(w.member(), on_api("opencode", "router"));
    w.ok(w.member(), on_api("pi", "router"));
}

/// A role naming `claude-opus-5-5` with no harness, `claude-sonnet-5-5`
/// (no harness) its fallback: made while one harness alone runs it, as
/// `role.create` asks for a harness where two or more do.
fn opus_role(w: &mut World) -> (ProjectId, RoleId) {
    let p = w.project("Spring launch");
    let role = w.role("writer", |role| {
        role.model = Some("claude-opus-5-5".into());
        role.harness = None;
        role.fallbacks = vec![Fallback { model: "claude-sonnet-5-5".into(), harness: None, effort: None, speed: None }];
    });
    (p, role)
}

/// [`opus_role`] and a thread in it.
fn opus_role_thread(w: &mut World) -> ThreadId {
    let (p, role) = opus_role(w);
    w.thread_in(&p, &role, "Writes")
}

/// The next turn of `t`: what it started on (model, harness), or `None`
/// where it started none. A turn started is ended again.
fn next_turn(w: &mut World, t: &ThreadId) -> Option<(Option<String>, Option<String>)> {
    let applied = w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let started = events_of(&applied.events, EventKind::TurnStarted);
    let started = started.first()?;
    let ran = (started.detail["model"].as_str().map(str::to_owned), started.detail["harness"].as_str().map(str::to_owned));
    let turn = thread(w, t).turn.expect("a turn runs");
    w.hub(Command::HubTurnEnd(TurnEnd { thread: t.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).unwrap();
    Some(ran)
}

fn on_opencode_or_pi(ran: &Option<(Option<String>, Option<String>)>, model: &str) -> bool {
    matches!(ran, Some((Some(m), Some(h))) if m == model && (h == "opencode" || h == "pi"))
}

/// Review 1 P2-1: a role's model named with no harness, which two or more
/// harnesses run, is never run in the harness its thread holds once that
/// harness turned it off for itself: the turn names a harness that runs it.
#[test]
fn a_role_model_with_no_harness_moves_off_the_threads_harness_that_turned_it_off() {
    let mut w = World::new();
    claude_signed_in(&mut w);
    let t = opus_role_thread(&mut w);
    // Claude Code alone runs it: the row holds Claude Code.
    let first = next_turn(&mut w, &t);
    assert_eq!(first, Some((Some("claude-opus-5-5".into()), Some("claude-code".into()))));
    assert_eq!(thread(&w, &t).harness.as_deref(), Some("claude-code"));
    // Two more harnesses run it; Claude Code turns it off for itself.
    opus_on_a_provider_too(&mut w);
    w.ok(w.member(), set_model("claude-code", None, "claude-opus-5-5", false));
    let ran = next_turn(&mut w, &t);
    assert!(on_opencode_or_pi(&ran, "claude-opus-5-5"), "{ran:?}");
}

/// P2-1 for a thread that holds no harness yet: where some harness turned
/// the model off, the turn names one that runs it, never none (which the
/// hub would fill with its own default).
#[test]
fn a_fresh_role_thread_names_a_harness_that_runs_a_model_another_turned_off() {
    let mut w = World::new();
    claude_signed_in(&mut w);
    let (p, role) = opus_role(&mut w);
    opus_on_a_provider_too(&mut w);
    w.ok(w.member(), set_model("claude-code", None, "claude-opus-5-5", false));
    let t = w.thread_in(&p, &role, "Writes");
    assert_eq!(thread(&w, &t).harness, None, "the premise: it holds no harness");
    let ran = next_turn(&mut w, &t);
    assert!(on_opencode_or_pi(&ran, "claude-opus-5-5"), "{ran:?}");
}

/// P2-1 for a role's fallback named with no harness: the primary turned
/// off everywhere, the fallback turned off in the harness the thread
/// holds, it runs in one that has it on; turned off everywhere too, the
/// turn waits rather than run either.
#[test]
fn a_role_fallback_with_no_harness_runs_where_it_is_on_or_the_turn_waits() {
    let mut w = World::new();
    claude_signed_in(&mut w);
    let t = opus_role_thread(&mut w);
    assert_eq!(next_turn(&mut w, &t), Some((Some("claude-opus-5-5".into()), Some("claude-code".into()))));
    opus_on_a_provider_too(&mut w);
    for harness in ["claude-code", "opencode", "pi"] {
        w.ok(w.member(), set_model(harness, None, "claude-opus-5-5", false));
    }
    w.ok(w.member(), set_model("claude-code", None, "claude-sonnet-5-5", false));
    let ran = next_turn(&mut w, &t);
    assert!(on_opencode_or_pi(&ran, "claude-sonnet-5-5"), "{ran:?}");
    for harness in ["opencode", "pi"] {
        w.ok(w.member(), set_model(harness, None, "claude-sonnet-5-5", false));
    }
    let waits = next_turn(&mut w, &t);
    assert_eq!(waits, None, "nothing runs either: it waits");
}
