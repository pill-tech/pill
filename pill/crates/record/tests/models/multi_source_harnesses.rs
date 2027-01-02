//! Multi-source harnesses (`harness.set_sources`): OpenCode on its own
//! account, several API providers and pill-router at once, Pi on several API
//! providers and pill-router, each source keeping its own models, and a
//! thread choosing among them (`source`). The AI labs' own harnesses run on
//! one source alone, only the models the harness itself lists, and no model
//! is ever added to their sign-ins by hand.

use crate::common;

use common::*;
use pill_proto::api::{ApiWire, EffectiveAuth, MultiHarnessSources};
use pill_proto::catalog::FoundModel;
use pill_proto::command::*;
use pill_proto::wire::DiscoveredHarnessModel;
use pill_proto::*;
use pill_record::RecordStore as _;
use std::collections::BTreeMap;

const URL: &str = "http://127.0.0.1:8317";

fn provider(name: &str, wire: ApiWire, harnesses: &[&str], models: &[&str]) -> Command {
    Command::ApiProviderAdd(ApiProviderAdd {
        name: name.into(),
        preset: pill_proto::api::ApiPreset::Custom,
        label: None,
        base_url: Some(format!("https://{}.example", name.to_ascii_lowercase())),
        wire: Some(wire),
        models: models.iter().map(|m| ((*m).to_owned(), String::new())).collect::<BTreeMap<_, _>>(),
        caps: BTreeMap::new(),
        harnesses: Some(harnesses.iter().map(|h| (*h).to_owned()).collect()),
        verify: false,
        credential: format!("keys/{name}"),
        key: None,
        secret_ref: None,
    })
}

fn sources(harness: &str, account: bool, pill_router: bool, providers: &[&str]) -> Command {
    Command::HarnessSetSources(HarnessSetSources { harness: harness.into(), account, pill_router, providers: providers.iter().map(|p| (*p).to_owned()).collect() })
}

fn set_model(harness: &str, source: &str, model: &str, enabled: bool) -> Command {
    Command::HarnessSetModel(HarnessSetModel { harness: harness.into(), source: Some(source.into()), model: model.into(), enabled: Some(enabled) })
}

fn routed(id: &str) -> PillRouterModel {
    PillRouterModel {
        id: id.into(),
        aliases: Vec::new(),
        wires: vec![PillRouterWire::OpenaiChat],
        harnesses: Vec::new(),
        available: true,
        http_tools_supported: true,
        enabled: true,
        efforts: Vec::new(),
        speeds: Vec::new(),
        default_speed: None,
        input: None,
        tier_kinds: Vec::new(),
    }
}

fn pill_router(w: &mut World, models: &[&str]) {
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: URL.into(), enabled: None, verify: false, has_key: true, key: None, secret_ref: None }));
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced {
        url: None,
        has_key: None,
        status: PillRouterStatus { ok: true, ..Default::default() },
        models: models.iter().map(|m| routed(m)).collect(),
    }))
    .unwrap();
}

fn sign_in(w: &mut World, name: &str, provider: &str, format: &str, models: &[&str]) {
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: name.into(),
            provider: provider.into(),
            kind: AccountKind::SignIn,
            plan: "Plan".into(),
            format: format.into(),
            address: format!("https://{provider}.example"),
            credential: String::new(),
            key_in: None,
            models: BTreeMap::new(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    let found = |name: &str| FoundModel { name: name.into(), id: name.into(), ..Default::default() };
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: name.into(), models: models.iter().map(|m| found(m)).collect(), error: None, hidden: Vec::new() })).unwrap();
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn accounts(w: &World) -> Vec<Account> {
    w.store.all::<Account>().unwrap()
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

fn thread_on(w: &mut World, model: &str, harness: &str, source: Option<&str>) -> Result<Applied, Rejected> {
    let mut create = new_thread(None, "A thread");
    create.model = Some(model.into());
    create.harness = Some(harness.into());
    create.source = source.map(str::to_owned);
    w.send(w.member(), Command::ThreadCreate(create))
}

fn thread(w: &World, applied: &Applied) -> Thread {
    let id: ThreadId = made(applied);
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// OpenCode on its own sign-in (listing `zen-1`), two API providers (one
/// serving `glm-5.3` and `claude-sonnet-4-6`, one `kimi-k3`) and pill-router
/// (routing `claude-sonnet-4-6` and `qwen-4`), all at once.
fn opencode_everywhere(w: &mut World) {
    for harness in ["opencode", "pi"] {
        w.harness(harness);
    }
    sign_in(w, "OpenCode", "opencode", "chat", &["zen-1"]);
    w.ok(w.member(), provider("Router", ApiWire::OpenaiCompatible, &[], &["glm-5.3", "claude-sonnet-4-6"]));
    w.ok(w.member(), provider("Moon", ApiWire::OpenaiCompatible, &[], &["kimi-k3"]));
    pill_router(w, &["claude-sonnet-4-6", "qwen-4"]);
    w.ok(w.member(), sources("opencode", true, true, &["Router", "Moon"]));
}

#[test]
fn opencode_runs_on_its_account_two_providers_and_pill_router_at_once() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    let ws = workspace(&w);
    let accounts = accounts(&w);
    assert_eq!(ws.routing.harness_sources["opencode"], MultiHarnessSources { account: true, pill_router: true, providers: vec!["Router".into(), "Moon".into()] });
    // Its one auth, for readers that know one, is its first source.
    assert_eq!(ws.routing.harnesses["opencode"].mode, AuthMode::Account);
    assert_eq!(pill_proto::api::harness_auth("opencode", &ws.routing, &accounts), EffectiveAuth::Account { account: Some("OpenCode".into()) });
    assert_eq!(pill_proto::api::active_source_keys("OpenCode", &ws.routing, &accounts), ["account", "pill_router", "api:Router", "api:Moon"]);
    // Each source's own models run in it.
    for model in ["zen-1", "glm-5.3", "kimi-k3", "qwen-4", "claude-sonnet-4-6"] {
        thread_on(&mut w, model, "opencode", None).unwrap_or_else(|e| panic!("{model}: {e}"));
    }
    // The gateway is told each provider serves OpenCode, the sign-in that
    // OpenCode runs on it, and pill-router's views that it is on them.
    assert!(view(&w, "Router").harnesses.contains(&"opencode".to_owned()));
    assert!(view(&w, "Moon").harnesses.contains(&"opencode".to_owned()));
    assert!(view(&w, "OpenCode").harnesses.contains(&"opencode".to_owned()));
    assert!(view(&w, pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_CHAT).harnesses.contains(&"opencode".to_owned()));
    assert_eq!(pill_proto::api::pill_router_gateway_harnesses(&ws.routing), ["opencode"]);
    assert!(pill_proto::api::auth_ready_with("opencode", &ws.routing, &accounts, ws.pill_router.as_ref()));
}

#[test]
fn a_turn_runs_on_the_source_its_thread_chose_else_the_first_that_serves_its_model() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    let ws = workspace(&w);
    let accounts = accounts(&w);
    let pr = ws.pill_router.as_ref();
    let resolve = |model: &str, preferred: Option<&str>| pill_proto::api::resolve_turn_auth("opencode", Some(model), preferred, &ws.routing, &accounts, pr);
    // None chosen: the first, in order, that serves it.
    assert_eq!(resolve("zen-1", None), EffectiveAuth::Account { account: Some("OpenCode".into()) });
    assert_eq!(resolve("claude-sonnet-4-6", None), EffectiveAuth::PillRouter, "pill-router before the providers");
    assert_eq!(resolve("glm-5.3", None), EffectiveAuth::Api { provider: Some("Router".into()) });
    assert_eq!(resolve("kimi-k3", None), EffectiveAuth::Api { provider: Some("Moon".into()) });
    // The same model on two sources: the one the thread chose.
    assert_eq!(resolve("claude-sonnet-4-6", Some("api:Router")), EffectiveAuth::Api { provider: Some("Router".into()) });
    assert_eq!(resolve("claude-sonnet-4-6", Some("pill_router")), EffectiveAuth::PillRouter);
    // One it does not run on is passed over.
    assert_eq!(resolve("claude-sonnet-4-6", Some("api:Gone")), EffectiveAuth::PillRouter);
    // The turn's routing reads that one source alone.
    let narrowed = pill_proto::api::routing_for_turn("opencode", Some("claude-sonnet-4-6"), Some("api:Router"), &ws.routing, &accounts, pr);
    assert!(narrowed.harness_sources.is_empty());
    assert_eq!(pill_proto::api::harness_auth("opencode", &narrowed, &accounts), EffectiveAuth::Api { provider: Some("Router".into()) });
    // A single-source harness's routing is read as it is.
    assert!(matches!(pill_proto::api::routing_for_turn("pi", Some("x"), None, &ws.routing, &accounts, pr), std::borrow::Cow::Borrowed(_)));
    // The thread keeps the source it chose.
    let router = thread_on(&mut w, "claude-sonnet-4-6", "opencode", Some("api:Router")).unwrap();
    assert_eq!(thread(&w, &router).source.as_deref(), Some("api:Router"));
    let routed = thread_on(&mut w, "claude-sonnet-4-6", "opencode", Some("pill_router")).unwrap();
    assert_eq!(thread(&w, &routed).source.as_deref(), Some("pill_router"));
    // A source it does not run on, or a harness that takes none, is refused.
    assert!(invalid(thread_on(&mut w, "claude-sonnet-4-6", "opencode", Some("api:Nope")).unwrap_err()).contains("does not run on"));
    assert!(invalid(thread_on(&mut w, "claude-sonnet-4-6", "opencode", Some("somewhere")).unwrap_err()).contains("a source is"));
}

#[test]
fn a_handoff_keeps_or_changes_the_source_and_drops_it_with_another_model() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    let applied = thread_on(&mut w, "claude-sonnet-4-6", "opencode", Some("api:Router")).unwrap();
    let id: ThreadId = made(&applied);
    let handoff = |model: Option<&str>, source: Option<&str>| {
        Command::ThreadHandoff(ThreadHandoff { thread: id.clone(), model: model.map(str::to_owned), harness: None, place: None, effort: None, speed: None, source: source.map(str::to_owned) })
    };
    w.ok(w.member(), handoff(None, Some("pill_router")));
    assert_eq!(w.store.find::<Thread>(id.as_str()).unwrap().unwrap().source.as_deref(), Some("pill_router"));
    w.ok(w.member(), handoff(Some("glm-5.3"), None));
    assert_eq!(w.store.find::<Thread>(id.as_str()).unwrap().unwrap().source, None, "another model: the first source that serves it");
}

/// `thread.handed_off` says the source a thread leaves beside the one it
/// goes to, for a source alone, a model with its source, and a model alone.
/// A thread that had chosen none says none in `from`, as the details written
/// before it was said do.
#[test]
fn a_handoff_says_the_source_it_leaves() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    let applied = thread_on(&mut w, "claude-sonnet-4-6", "opencode", None).unwrap();
    let id: ThreadId = made(&applied);
    let mut handed = |with: serde_json::Value| {
        let mut with = with;
        with["thread"] = serde_json::json!(id);
        let moved = w.ok(w.member(), Command::ThreadHandoff(serde_json::from_value(with).unwrap()));
        let said = events_of(&moved.events, EventKind::ThreadHandedOff);
        assert_eq!(said.len(), 1, "{:?}", moved.events);
        said[0].detail.clone()
    };

    // None chosen before: `from` has no `source` at all.
    let first = handed(serde_json::json!({ "source": "api:Router" }));
    assert!(first["from"].get("source").is_none(), "{first}");
    assert_eq!(first["to"]["source"], "api:Router");

    // The source alone.
    let alone = handed(serde_json::json!({ "source": "pill_router" }));
    assert_eq!((alone["from"]["source"].as_str(), alone["to"]["source"].as_str()), (Some("api:Router"), Some("pill_router")));
    assert_eq!((alone["from"]["model"].as_str(), alone["to"]["model"].as_str()), (Some("claude-sonnet-4-6"), Some("claude-sonnet-4-6")));

    // A model with its source.
    let both = handed(serde_json::json!({ "model": "kimi-k3", "source": "api:Moon" }));
    assert_eq!((both["from"]["source"].as_str(), both["to"]["source"].as_str()), (Some("pill_router"), Some("api:Moon")));
    assert_eq!((both["from"]["model"].as_str(), both["to"]["model"].as_str()), (Some("claude-sonnet-4-6"), Some("kimi-k3")));

    // A model alone: the source it had is left behind, and said.
    let model = handed(serde_json::json!({ "model": "glm-5.3" }));
    assert_eq!(model["from"]["source"], "api:Moon");
    assert!(model["to"]["source"].is_null(), "{model}");
}

/// A source picked for a thread on the default model applies: the model and
/// harness it runs on are its own from there. One refused chooses nothing.
#[test]
fn a_source_picked_on_an_inherited_model_applies() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(serde_json::from_value(serde_json::json!({ "model": "claude-sonnet-4-6", "harness": "opencode" })).unwrap()));
    let applied = w.ok(w.member(), Command::ThreadCreate(new_thread(None, "On the default")));
    let id: ThreadId = made(&applied);
    let row = |w: &World| w.store.find::<Thread>(id.as_str()).unwrap().unwrap();
    let pinned = |w: &World| pill_proto::api::pinned_source(&row(w), None, Some("claude-sonnet-4-6"));
    assert!(!row(&w).chosen);
    let source = |to: &str| Command::ThreadHandoff(serde_json::from_value(serde_json::json!({ "thread": id, "source": to })).unwrap());
    w.ok(w.member(), source("api:Router"));
    let now = row(&w);
    assert_eq!((now.chosen, now.model.as_deref(), now.harness.as_deref()), (true, Some("claude-sonnet-4-6"), Some("opencode")));
    assert_eq!(pinned(&w).as_deref(), Some("api:Router"));
    // Refused, it chooses nothing.
    let other = w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Another")));
    let other: ThreadId = made(&other);
    let bad = Command::ThreadHandoff(serde_json::from_value(serde_json::json!({ "thread": other, "source": "api:Moon" })).unwrap());
    assert!(invalid(w.refused(w.member(), bad)).contains("does not run"));
    assert!(!w.store.find::<Thread>(other.as_str()).unwrap().unwrap().chosen);
}

/// A role on OpenCode with no model runs it on OpenCode's own default. A
/// source alone never puts the workspace's default, Claude Code's here, in
/// its place: with no model of the thread's nor its role's it is refused, as
/// a harness alone is. Once its role has a model, the source is checked
/// against that one and applies to it.
#[test]
fn a_source_alone_never_takes_another_harness_default_model() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    w.harness("claude-code");
    sign_in(&mut w, "Claude", "anthropic", "messages", &["claude-opus-5-5"]);
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(serde_json::from_value(serde_json::json!({ "model": "claude-opus-5-5", "harness": "claude-code" })).unwrap()));
    let project = w.project("Open work");
    let role = w.role("Open", |r| {
        r.scope = Scope::Project { project: project.clone() };
        r.harness = Some("opencode".into());
    });
    let id = w.thread_in(&project, &role, "On OpenCode's own default");
    let row = |w: &World| w.store.find::<Thread>(id.as_str()).unwrap().unwrap();
    let before = row(&w);
    assert_eq!((before.model.as_deref(), before.harness.as_deref(), before.chosen), (None, Some("opencode"), false));
    let source = |to: &str| Command::ThreadHandoff(serde_json::from_value(serde_json::json!({ "thread": id, "source": to })).unwrap());
    for to in ["account", "pill_router", "api:Router"] {
        let refused = invalid(w.refused(w.member(), source(to)));
        assert!(refused.contains("name the model with its harness"), "{to}: {refused}");
        assert_eq!(row(&w), before, "{to}: nothing moved");
    }
    // Its role's model, once it has one: Moon does not run it, Router does.
    w.ok(w.member(), Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": role, "model": "claude-sonnet-4-6", "harness": "opencode" })).unwrap()));
    assert!(invalid(w.refused(w.member(), source("api:Moon"))).contains("does not run"));
    w.ok(w.member(), source("api:Router"));
    let now = row(&w);
    assert_eq!((now.model.as_deref(), now.harness.as_deref(), now.source.as_deref()), (Some("claude-sonnet-4-6"), Some("opencode"), Some("api:Router")));
    assert_eq!(pill_proto::api::pinned_source(&now, None, Some("claude-sonnet-4-6")).as_deref(), Some("api:Router"));
}

/// A new project's Hive and workhorse start on the source chosen with their
/// model: on the role as it is made, so its first turn runs there. One the
/// harness does not run on, or that does not run the model, makes nothing.
#[test]
fn a_new_projects_roles_start_on_the_source_chosen_for_their_model() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    let on = |model: &str, harness: Option<&str>, source: Option<&str>| {
        Some(RoleModel { model: model.into(), harness: harness.map(str::to_owned), effort: None, speed: None, source: source.map(str::to_owned) })
    };
    let create = |name: &str, hive: Option<RoleModel>, workhorse: Option<RoleModel>| {
        Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive, workhorse })
    };
    let applied = w.ok(w.member(), create("Launch", on("claude-sonnet-4-6", Some("opencode"), Some("api:Router")), on("claude-sonnet-4-6", Some("opencode"), None)));
    let project: ProjectId = made(&applied);
    let source = |w: &World, kind| w.store.find::<Role>(w.project_role(&project, kind).as_str()).unwrap().unwrap().source;
    assert_eq!(source(&w, ProjectRole::Hive).as_deref(), Some("api:Router"));
    assert_eq!(source(&w, ProjectRole::Workhorse), None, "none chosen: the first that runs it");
    let projects = w.store.all::<Project>().unwrap().len();
    for (hive, says) in [
        (on("claude-sonnet-4-6", Some("opencode"), Some("api:Nope")), "does not run on"),
        (on("kimi-k3", Some("opencode"), Some("api:Router")), "does not run `kimi-k3`"),
        (on("claude-sonnet-4-6", Some("opencode"), Some("somewhere")), "a source is"),
    ] {
        assert!(invalid(w.refused(w.member(), create("Not made", hive.clone(), None))).contains(says), "{says}");
        assert!(invalid(w.refused(w.member(), create("Not made", None, hive))).contains(says), "the workhorse's too: {says}");
    }
    assert_eq!(w.store.all::<Project>().unwrap().len(), projects, "nothing is made on a refusal");
    // Left out, it is not on the wire.
    let bare = serde_json::to_value(on("m", None, None)).unwrap();
    assert!(bare.get("source").is_none(), "{bare}");
}

#[test]
fn each_source_keeps_its_models_through_sources_switched_off_and_on() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    w.ok(w.member(), set_model("opencode", "api:Moon", "kimi-k3", false));
    w.ok(w.member(), set_model("opencode", "pill_router", "qwen-4", false));
    assert!(thread_on(&mut w, "kimi-k3", "opencode", None).is_err());
    assert!(thread_on(&mut w, "qwen-4", "opencode", None).is_err());
    // Moon taken off, then put back: its choice is as it was.
    w.ok(w.member(), sources("opencode", true, true, &["Router"]));
    assert!(!view(&w, "Moon").harnesses.contains(&"opencode".to_owned()));
    w.ok(w.member(), sources("opencode", true, true, &["Router", "Moon"]));
    let models = &workspace(&w).routing.harness_models["opencode"];
    assert!(!models["api:Moon"]["kimi-k3"]);
    assert!(!models["pill_router"]["qwen-4"]);
    // A model off on one source runs on another that has it on.
    w.ok(w.member(), set_model("opencode", "pill_router", "claude-sonnet-4-6", false));
    thread_on(&mut w, "claude-sonnet-4-6", "opencode", None).expect("Router still serves it");
    let ws = workspace(&w);
    assert_eq!(
        pill_proto::api::resolve_turn_auth("opencode", Some("claude-sonnet-4-6"), None, &ws.routing, &accounts(&w), ws.pill_router.as_ref()),
        EffectiveAuth::Api { provider: Some("Router".into()) }
    );
    // The same choice again changes nothing.
    assert!(matches!(w.ok(w.member(), sources("opencode", true, true, &["Router", "Moon"])).output, Output::Skipped { .. }));
}

#[test]
fn a_provider_removed_or_pill_router_disconnected_leaves_the_other_sources() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    w.ok(w.member(), Command::ApiProviderRemove(OnApiProvider { name: "Moon".into() }));
    assert_eq!(workspace(&w).routing.harness_sources["opencode"].providers, ["Router"]);
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    let ws = workspace(&w);
    assert_eq!(ws.routing.harness_sources["opencode"], MultiHarnessSources { account: true, pill_router: false, providers: vec!["Router".into()] });
    assert_eq!(ws.routing.harnesses["opencode"].mode, AuthMode::Account);
    thread_on(&mut w, "glm-5.3", "opencode", None).expect("Router still serves it");
    // `harness.set_auth` puts it back on one source.
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "opencode".into(), mode: AuthMode::Api, provider: Some("Router".into()) }));
    let ws = workspace(&w);
    assert!(ws.routing.harness_sources.is_empty());
    assert_eq!(pill_proto::api::active_source_keys("opencode", &ws.routing, &accounts(&w)), ["api:Router"]);
}

#[test]
fn pi_runs_on_several_providers_and_pill_router_and_never_an_account() {
    let mut w = World::new();
    w.harness("pi");
    w.ok(w.member(), provider("Router", ApiWire::OpenaiCompatible, &[], &["glm-5.3", "claude-sonnet-4-6"]));
    w.ok(w.member(), provider("Lab", ApiWire::Anthropic, &[], &["claude-sonnet-4-6"]));
    pill_router(&mut w, &["claude-sonnet-4-6", "qwen-4"]);
    assert!(invalid(w.refused(w.member(), sources("pi", true, true, &["Router"]))).contains("no account of its own"));
    assert!(invalid(w.refused(w.member(), sources("pi", false, false, &[]))).contains("at least one source"));
    assert!(invalid(w.refused(w.member(), sources("pi", false, false, &["Nobody"]))).contains("no API provider"));
    w.ok(w.member(), sources("pi", false, true, &["Router", "Lab", "Router"]));
    let ws = workspace(&w);
    assert_eq!(ws.routing.harness_sources["pi"].providers, ["Router", "Lab"], "each once, in order");
    assert_eq!(ws.routing.harnesses["pi"].mode, AuthMode::PillRouter);
    for model in ["glm-5.3", "qwen-4", "claude-sonnet-4-6"] {
        thread_on(&mut w, model, "pi", None).unwrap_or_else(|e| panic!("{model}: {e}"));
    }
    let lab = thread_on(&mut w, "claude-sonnet-4-6", "pi", Some("api:Lab")).unwrap();
    assert_eq!(thread(&w, &lab).source.as_deref(), Some("api:Lab"));
    let accounts = accounts(&w);
    assert_eq!(
        pill_proto::api::resolve_turn_auth("pi", Some("claude-sonnet-4-6"), Some("api:Lab"), &ws.routing, &accounts, ws.pill_router.as_ref()),
        EffectiveAuth::Api { provider: Some("Lab".into()) }
    );
    assert!(view(&w, "Lab").harnesses.contains(&"pi".to_owned()));
    assert!(view(&w, "Router").harnesses.contains(&"pi".to_owned()));
}

#[test]
fn the_ai_labs_harnesses_take_one_source_alone() {
    let mut w = World::new();
    for harness in ["claude-code", "codex", "codex-security", "muse", "antigravity", "my-harness"] {
        w.harness(harness);
    }
    w.ok(w.member(), provider("Router", ApiWire::OpenaiCompatible, &[], &["gpt-6-sol"]));
    for harness in ["claude-code", "codex", "codex-security", "muse", "antigravity"] {
        let why = invalid(w.refused(w.member(), sources(harness, false, false, &["Router"])));
        assert!(why.contains("one source at a time"), "{harness}: {why}");
    }
    assert!(invalid(w.refused(w.member(), sources("my-harness", false, false, &["Router"]))).contains("only OpenCode and Pi"));
    for harness in ["claude-code", "codex", "codex-security", "muse", "antigravity"] {
        assert!(pill_proto::api::is_ai_lab_harness(harness) && !pill_proto::api::is_multi_source_harness(harness));
    }
    // A source is chosen only for OpenCode or Pi.
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "codex".into(), mode: AuthMode::Api, provider: Some("Router".into()) }));
    assert!(invalid(thread_on(&mut w, "gpt-6-sol", "codex", Some("api:Router")).unwrap_err()).contains("only OpenCode and Pi"));
}

#[test]
fn records_from_before_read_as_they_did() {
    let routing: Routing = serde_json::from_value(serde_json::json!({ "harnesses": { "opencode": { "mode": "api", "provider": "Router" } } })).unwrap();
    assert!(routing.harness_sources.is_empty());
    assert!(serde_json::to_value(&routing).unwrap().get("harness_sources").is_none(), "nothing written while none is chosen");
    let mut w = World::new();
    w.harness("opencode");
    w.ok(w.member(), provider("Router", ApiWire::OpenaiCompatible, &[], &["glm-5.3"]));
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "opencode".into(), mode: AuthMode::Api, provider: Some("Router".into()) }));
    let ws = workspace(&w);
    let accounts = accounts(&w);
    assert_eq!(pill_proto::api::effective_sources("opencode", &ws.routing, &accounts), [EffectiveAuth::Api { provider: Some("Router".into()) }]);
    assert_eq!(
        pill_proto::api::resolve_turn_auth("opencode", Some("anything"), Some("pill_router"), &ws.routing, &accounts, None),
        EffectiveAuth::Api { provider: Some("Router".into()) }
    );
    // OpenCode signed in, with nothing chosen: its account, as ever.
    let mut w = World::new();
    w.harness("opencode");
    sign_in(&mut w, "OpenCode", "opencode", "chat", &["zen-1"]);
    let ws = workspace(&w);
    assert_eq!(pill_proto::api::effective_sources("opencode", &ws.routing, &w.store.all::<Account>().unwrap()), [EffectiveAuth::Account { account: Some("OpenCode".into()) }]);
    // Pi with nothing set up runs on nothing.
    assert!(pill_proto::api::effective_sources("pi", &Routing::default(), &[]).is_empty());
}

#[test]
fn no_model_is_added_by_hand_to_an_ai_labs_sign_in() {
    let mut w = World::new();
    w.harness("codex");
    sign_in(&mut w, "Codex", "codex", "responses", &["gpt-6-sol"]);
    let add = |model: &str, enabled: bool| Command::AccountSetModel(AccountSetModel { account: "Codex".into(), model: model.into(), id: None, enabled: Some(enabled), caps: None, display_name: None });
    assert!(invalid(w.refused(w.member(), add("my-model", true))).contains("none is added by hand"));
    // One it lists is still turned off and on.
    w.ok(w.member(), add("gpt-6-sol", false));
    w.ok(w.member(), add("gpt-6-sol", true));
    // An API provider still takes one by hand.
    w.ok(w.member(), provider("Router", ApiWire::OpenaiCompatible, &[], &["glm-5.3"]));
    w.ok(w.member(), Command::AccountSetModel(AccountSetModel { account: "Router".into(), model: "mine".into(), id: None, enabled: Some(true), caps: None, display_name: None }));
}

/// Codex on an API provider: what the provider serves, bounded by what
/// Codex itself lists. Its sign-in's list first, then its nodes' (which
/// then stand alone); with neither, nothing bounds it.
#[test]
fn an_ai_labs_harness_off_its_account_runs_only_what_it_lists() {
    let mut w = World::new();
    for harness in ["codex", "codex-security"] {
        w.harness(harness);
    }
    w.ok(w.member(), provider("OpenAI", ApiWire::OpenaiCompatible, &[], &["gpt-6-sol", "gpt-6-luna", "gpt-6-nova", "gemini-4-neon"]));
    for harness in ["codex", "codex-security"] {
        w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode: AuthMode::Api, provider: Some("OpenAI".into()) }));
    }
    // Nothing listed yet: every one of its maker's runs.
    for model in ["gpt-6-sol", "gpt-6-luna", "gpt-6-nova"] {
        thread_on(&mut w, model, "codex", None).unwrap_or_else(|e| panic!("{model}: {e}"));
    }
    // Its sign-in lists two: the third is held back.
    sign_in(&mut w, "Codex", "codex", "responses", &["gpt-6-sol", "gpt-6-luna"]);
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "codex".into(), mode: AuthMode::Api, provider: Some("OpenAI".into()) }));
    thread_on(&mut w, "gpt-6-sol", "codex", None).expect("listed");
    assert!(thread_on(&mut w, "gpt-6-nova", "codex", None).is_err(), "not listed by Codex");
    assert!(view(&w, "OpenAI").withheld["codex"].contains(&"gpt-6-nova".to_owned()));
    // Its nodes list one more: the two lists together, so neither a node's
    // list kept from before nor a sign-in's ever freezes it.
    let listed = |id: &str| DiscoveredHarnessModel { id: id.into(), ..DiscoveredHarnessModel::default() };
    w.hub(Command::HubHarnessModelsDiscovered(HarnessModelsDiscovered { harness: "codex".into(), models: vec![listed("gpt-6-nova")], keep_unlisted: false, none_listed: false })).unwrap();
    thread_on(&mut w, "gpt-6-nova", "codex", None).expect("its nodes list it");
    thread_on(&mut w, "gpt-6-luna", "codex", None).expect("its sign-in still lists it");
    // Codex Security reads Codex's list, and never a Gemini model whatever
    // lists it (the anti-ban rule stands).
    thread_on(&mut w, "gpt-6-nova", "codex-security", None).expect("Codex lists it");
    w.hub(Command::HubHarnessModelsDiscovered(HarnessModelsDiscovered { harness: "codex".into(), models: vec![listed("gpt-6-nova"), listed("gemini-4-neon")], keep_unlisted: false, none_listed: false })).unwrap();
    assert!(thread_on(&mut w, "gemini-4-neon", "codex-security", None).is_err());
    let withheld = &view(&w, "OpenAI").withheld["codex-security"];
    assert!(withheld.contains(&"gemini-4-neon".to_owned()) && !withheld.contains(&"gpt-6-nova".to_owned()), "{withheld:?}");
}

/// Codex on pill-router: what pill-router serves it, bounded by Codex's own
/// list, in the record and in what the gateway is told.
#[test]
fn an_ai_labs_harness_on_pill_router_runs_only_what_it_lists() {
    let mut w = World::new();
    w.harness("codex");
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: URL.into(), enabled: None, verify: false, has_key: true, key: None, secret_ref: None }));
    let responses = |id: &str| PillRouterModel { wires: vec![PillRouterWire::OpenaiResponses], ..routed(id) };
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced {
        url: None,
        has_key: None,
        status: PillRouterStatus { ok: true, ..Default::default() },
        models: vec![responses("gpt-6-sol"), responses("gpt-6-nova")],
    }))
    .unwrap();
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "codex".into(), mode: AuthMode::PillRouter, provider: None }));
    thread_on(&mut w, "gpt-6-nova", "codex", None).expect("nothing listed yet");
    let listed = DiscoveredHarnessModel { id: "gpt-6-sol".into(), ..DiscoveredHarnessModel::default() };
    w.hub(Command::HubHarnessModelsDiscovered(HarnessModelsDiscovered { harness: "codex".into(), models: vec![listed], keep_unlisted: false, none_listed: false })).unwrap();
    thread_on(&mut w, "gpt-6-sol", "codex", None).expect("listed");
    assert!(thread_on(&mut w, "gpt-6-nova", "codex", None).is_err());
    let view = view(&w, pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_RESPONSES);
    assert_eq!(view.withheld.get("codex"), Some(&vec!["gpt-6-nova".to_owned()]));
}

#[test]
fn a_role_keeps_the_source_it_chose_until_its_harness_moves() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    let project = w.project("Router work");
    let mut create = RoleCreate {
        stuck_if_silent: None,
        id: None,
        scope: Scope::Project { project },
        name: "Router work".into(),
        model: Some("claude-sonnet-4-6".into()),
        harness: Some("opencode".into()),
        effort: None,
        fallbacks: Vec::new(),
        picks_up: PicksUp::default(),
        may_decide: Vec::new(),
        may_use: MayUse::default(),
        drafts_outward: false,
        asks_first: None,
        at_once: None,
        compact: Compact::default(),
        text: String::new(),
        auto_dispatch: None,
        reads_only: false,
        target: None,
        context_window: None,
        auto_compact_cold_over: None,
        auto_rotate_over: None,
        prompt_cache_ttl: None,
        speed: None,
        source: Some("api:Router".into()),
    };
    let role: RoleId = made(&w.ok(w.member(), Command::RoleCreate(create.clone())));
    assert_eq!(w.store.find::<Role>(role.as_str()).unwrap().unwrap().source.as_deref(), Some("api:Router"));
    create.name = "Nowhere".into();
    create.source = Some("api:Nope".into());
    assert!(w.send(w.member(), Command::RoleCreate(create)).is_err());
    let mut update: RoleUpdate = serde_json::from_value(serde_json::json!({ "role": role })).unwrap();
    update.source = Some("pill_router".into());
    let applied = w.ok(w.member(), Command::RoleUpdate(update));
    assert_eq!(w.store.find::<Role>(role.as_str()).unwrap().unwrap().source.as_deref(), Some("pill_router"));
    assert_eq!(events_of(&applied.events, EventKind::RoleUpdated)[0].detail["source"], "pill_router");
    let mut update: RoleUpdate = serde_json::from_value(serde_json::json!({ "role": role })).unwrap();
    update.clear = vec![RoleField::Source];
    w.ok(w.member(), Command::RoleUpdate(update));
    assert_eq!(w.store.find::<Role>(role.as_str()).unwrap().unwrap().source, None);
}

// ------------------------------------------------------- Step 4 fix round

/// Off pill-router first (`off_pill_router_first`) is read for the model,
/// not for the harness: OpenCode on several sources is on pill-router for a
/// model only pill-router serves it, though its first source is its own
/// sign-in. A default stored with no harness then runs in Pi, off
/// pill-router for it; one OpenCode runs on a provider stays in OpenCode,
/// the older row.
#[test]
fn a_default_naming_no_harness_runs_off_pill_router_by_what_serves_that_model() {
    for (model, harness) in [("qwen-4", "pi"), ("glm-5.3", "opencode")] {
        let mut w = World::new();
        opencode_everywhere(&mut w);
        // OpenCode alone runs it: no harness named. Then Pi does too.
        w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: model.into(), harness: None, effort: None, speed: None }));
        w.ok(w.member(), provider("Both", ApiWire::OpenaiCompatible, &[], &["qwen-4", "glm-5.3"]));
        w.ok(w.member(), sources("pi", false, false, &["Both"]));
        for named in ["opencode", "pi"] {
            thread_on(&mut w, model, named, None).unwrap_or_else(|e| panic!("{model} in {named}: {e}"));
        }
        let made = w.ok(w.member(), Command::ThreadCreate(new_thread(None, "On the default model")));
        let row = thread(&w, &made);
        assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some(model), Some(harness)));
    }
}

/// P2-2: a turn with no source chosen goes to the first source that serves
/// its model and is ready, before one switched off.
#[test]
fn a_turn_passes_over_a_switched_off_source() {
    let mut w = World::new();
    w.harness("opencode");
    w.ok(w.member(), provider("Router", ApiWire::OpenaiCompatible, &[], &["glm-5.3"]));
    w.ok(w.member(), provider("Moon", ApiWire::OpenaiCompatible, &[], &["glm-5.3"]));
    w.ok(w.member(), sources("opencode", false, false, &["Router", "Moon"]));
    let resolve = |w: &World| {
        let ws = workspace(w);
        pill_proto::api::resolve_turn_auth("opencode", Some("glm-5.3"), None, &ws.routing, &accounts(w), ws.pill_router.as_ref())
    };
    assert_eq!(resolve(&w), EffectiveAuth::Api { provider: Some("Router".into()) });
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "Router".into() }));
    assert_eq!(resolve(&w), EffectiveAuth::Api { provider: Some("Moon".into()) }, "Router is switched off");
    thread_on(&mut w, "glm-5.3", "opencode", None).expect("Moon serves it");
}

/// OpenCode on its own sign-in, which is on and does not list the model,
/// and an API provider that serves it but is switched off. A model named for
/// OpenCode that another account serves runs on the sign-in: its thread is
/// accepted, and its turn resolves there. One the sign-in does not run, or
/// with the sign-in off too, still resolves to the provider switched off, so
/// the turn is refused naming it; so does a thread that chose that provider.
#[test]
fn a_turn_runs_on_the_harness_own_account_ahead_of_a_provider_switched_off() {
    let mut w = World::new();
    for harness in ["opencode", "pi"] {
        w.harness(harness);
    }
    for (name, harnesses) in [("named", &["opencode"][..]), ("only-off", &["opencode"]), ("for-pi", &["pi"]), ("bare", &[])] {
        w.ok(
            w.member(),
            Command::ModelAdd(ModelAdd {
                name: name.into(),
                names: ModelNames { harnesses: harnesses.iter().map(|h| HarnessName { harness: (*h).into(), name: name.into() }).collect(), providers: Vec::new() },
                efforts: Vec::new(),
                accounts: Vec::new(),
            }),
        );
    }
    sign_in(&mut w, "OpenCode", "opencode", "chat", &["zen-1"]);
    w.ok(w.member(), provider("Router", ApiWire::OpenaiCompatible, &[], &["named", "only-off", "for-pi", "bare"]));
    w.ok(w.member(), provider("Elsewhere", ApiWire::OpenaiCompatible, &["pi"], &["named", "for-pi", "bare"]));
    w.ok(w.member(), sources("opencode", true, false, &["Router"]));
    let resolves = |w: &World, model: &str, source: Option<&str>| {
        let ws = workspace(w);
        let row = w.store.find::<Model>(model).unwrap().unwrap();
        pill_proto::api::resolve_turn_auth_of("opencode", Some(&row), Some(model), source, &ws.routing, &accounts(w), ws.pill_router.as_ref())
    };
    let router = EffectiveAuth::Api { provider: Some("Router".into()) };
    let account = EffectiveAuth::Account { account: Some("OpenCode".into()) };
    let all = ["named", "only-off", "for-pi", "bare"];
    for model in all {
        assert_eq!(resolves(&w, model, None), router, "{model}: on and serving it");
    }

    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "Router".into() }));
    let made = thread_on(&mut w, "named", "opencode", None).unwrap();
    assert_eq!(thread(&w, &made).harness.as_deref(), Some("opencode"));
    assert_eq!(resolves(&w, "named", None), account, "its own account is on and runs it");
    assert_eq!(resolves(&w, "named", Some("api:Router")), router, "the source its thread chose, refused by name");
    for model in ["only-off", "for-pi", "bare"] {
        assert_eq!(resolves(&w, model, None), router, "{model}: its account does not run it");
        thread_on(&mut w, model, "opencode", None).unwrap_err();
    }

    // Turned off for its account, or the account off: the provider again.
    w.ok(w.member(), set_model("opencode", "account", "named", false));
    assert_eq!(resolves(&w, "named", None), router, "turned off for its account");
    w.ok(w.member(), set_model("opencode", "account", "named", true));
    assert_eq!(resolves(&w, "named", None), account);
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "OpenCode".into() }));
    assert_eq!(resolves(&w, "named", None), router, "every source off");
    thread_on(&mut w, "named", "opencode", None).unwrap_err();
}

/// An API provider that lists nothing serves what it is asked. Switched
/// off, it is no reason to accept a thread on a model no account serves and
/// OpenCode's own sign-in, which listed its models, leaves out.
#[test]
fn a_provider_switched_off_that_lists_nothing_lets_no_thread_onto_the_account() {
    let mut w = World::new();
    w.harness("opencode");
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "bare".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }));
    sign_in(&mut w, "OpenCode", "opencode", "chat", &["zen-1"]);
    w.ok(w.member(), provider("Open", ApiWire::OpenaiCompatible, &[], &[]));
    w.ok(w.member(), sources("opencode", true, false, &["Open"]));
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "Open".into() }));
    match thread_on(&mut w, "bare", "opencode", None) {
        Err(Rejected::HarnessNeeded { harnesses, .. }) => assert!(!harnesses.iter().any(|h| h == "opencode"), "{harnesses:?}"),
        other => panic!("not refused: {other:?}"),
    }
}

/// P2-1: a source is chosen only where it runs the model, a pinned source
/// that does not serve a turn's model is passed over, and a role's source
/// goes with its model.
#[test]
fn a_chosen_source_must_run_its_model() {
    let mut w = World::new();
    opencode_everywhere(&mut w);
    let why = invalid(thread_on(&mut w, "kimi-k3", "opencode", Some("api:Router")).unwrap_err());
    assert!(why.contains("does not run `kimi-k3`"), "{why}");
    thread_on(&mut w, "kimi-k3", "opencode", Some("api:Moon")).expect("Moon serves it");
    w.ok(w.member(), set_model("opencode", "api:Router", "glm-5.3", false));
    // Turned off on Router for OpenCode: refused there, by name or as a
    // model no added harness then runs.
    assert!(thread_on(&mut w, "glm-5.3", "opencode", Some("api:Router")).is_err(), "turned off there for OpenCode");
    let ws = workspace(&w);
    assert_eq!(
        pill_proto::api::resolve_turn_auth("opencode", Some("kimi-k3"), Some("api:Router"), &ws.routing, &accounts(&w), ws.pill_router.as_ref()),
        EffectiveAuth::Api { provider: Some("Moon".into()) },
        "a pin that does not serve the model is passed over"
    );
    // A role's source goes when its model changes without one.
    let project = w.project("Moon work");
    let role = w.project_role(&project, ProjectRole::Workhorse);
    let update = |json: serde_json::Value| Command::RoleUpdate(serde_json::from_value(json).unwrap());
    w.ok(w.member(), update(serde_json::json!({ "role": role, "model": "kimi-k3", "harness": "opencode", "source": "api:Moon" })));
    assert_eq!(w.store.find::<Role>(role.as_str()).unwrap().unwrap().source.as_deref(), Some("api:Moon"));
    w.ok(w.member(), update(serde_json::json!({ "role": role, "model": "qwen-4" })));
    assert_eq!(w.store.find::<Role>(role.as_str()).unwrap().unwrap().source, None, "chosen for the model before");
}

/// P2-4: `account.update { models }` adds no model by hand to an AI lab's
/// sign-in that has listed its own; one it lists is kept.
#[test]
fn no_model_is_added_by_hand_through_an_account_update() {
    let mut w = World::new();
    w.harness("codex");
    sign_in(&mut w, "Codex", "codex", "responses", &["gpt-6-sol", "gpt-6-luna"]);
    let update = |models: &[&str]| {
        Command::AccountUpdate(AccountUpdate { account: "Codex".into(), plan: None, format: None, address: None, credential: None, models: Some(models.iter().map(|m| ((*m).to_owned(), String::new())).collect()), billed_by_use: None })
    };
    assert!(invalid(w.refused(w.member(), update(&["gpt-6-sol", "my-model"]))).contains("none is added by hand"));
    assert!(!w.store.find::<Account>("Codex").unwrap().unwrap().catalog.models.contains_key("my-model"));
    w.ok(w.member(), update(&["gpt-6-sol"]));
}

/// P2-8: a model a member named by hand on a sign-in before it listed its
/// own is the member's still once it does, and survives every look; from
/// then, no more are named by hand.
#[test]
fn a_model_named_by_hand_before_a_sign_in_listed_its_own_survives_its_looks() {
    let mut w = World::new();
    w.harness("claude-code");
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "Claude Max".into(),
            provider: "claude".into(),
            kind: AccountKind::SignIn,
            plan: "Max".into(),
            format: "messages".into(),
            address: "https://api.anthropic.com".into(),
            credential: String::new(),
            key_in: None,
            models: BTreeMap::new(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    let set = |model: &str| Command::AccountSetModel(AccountSetModel { account: "Claude Max".into(), model: model.into(), id: Some("vendor/my-opus-x".into()), enabled: Some(true), caps: None, display_name: None });
    w.ok(w.member(), set("my-opus"));
    let found = |name: &str| FoundModel { name: name.into(), id: name.into(), ..Default::default() };
    for look in 0..2 {
        w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "Claude Max".into(), models: vec![found("claude-opus-5-5"), found("claude-haiku-5-5")], error: None, hidden: Vec::new() })).unwrap();
        let row = w.store.find::<Account>("Claude Max").unwrap().unwrap();
        let mine = row.catalog.models.get("my-opus").unwrap_or_else(|| panic!("look {look}: the member's model is kept"));
        assert_eq!((mine.source, mine.enabled, mine.id.as_str()), (pill_proto::ModelSource::Custom, true, "vendor/my-opus-x"));
    }
    assert!(invalid(w.refused(w.member(), set("my-sonnet"))).contains("none is added by hand"));
    w.ok(w.member(), Command::AccountSetModel(AccountSetModel { account: "Claude Max".into(), model: "my-opus".into(), id: None, enabled: Some(false), caps: None, display_name: None }));
}

/// A Pi thread on a source it chose, moved to Antigravity: by the member
/// (`thread.handoff`), or by the message that heads its queue. The source is
/// Pi's: none is left on Antigravity's turn.
#[test]
fn a_thread_moved_off_pi_leaves_pis_source_behind() {
    for queued in [false, true] {
        let mut w = World::new();
        for harness in ["pi", "antigravity"] {
            w.harness(harness);
        }
        w.place("The office machine", 4);
        w.ok(w.member(), provider("Router", ApiWire::OpenaiCompatible, &[], &["claude-sonnet-4-6"]));
        pill_router(&mut w, &["claude-sonnet-4-6"]);
        w.ok(w.member(), sources("pi", false, true, &["Router"]));
        sign_in(&mut w, "Antigravity", "google-antigravity", "gemini", &["gemini-4-neon"]);
        let applied = thread_on(&mut w, "claude-sonnet-4-6", "pi", Some("pill_router")).unwrap();
        let id: ThreadId = made(&applied);
        assert_eq!(thread(&w, &applied).source.as_deref(), Some("pill_router"));
        let moved = if queued {
            let to = ExecutionTarget { harness: Some("antigravity".into()), model: Some("gemini-4-neon".into()), effort: Some("high".into()), speed: None };
            w.ok(w.member(), Command::ThreadSend(ThreadText { thread: id.clone(), text: "Go on there".into(), mentions: Vec::new(), execution_target: Some(to), draft: None }));
            assert_eq!(thread(&w, &applied).source.as_deref(), Some("pill_router"), "queued: nothing moved yet");
            w.hub(Command::HubTurnWanted(TurnWanted { thread: id.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap()
        } else {
            w.ok(w.member(), Command::ThreadHandoff(ThreadHandoff { thread: id.clone(), model: Some("gemini-4-neon".into()), harness: Some("antigravity".into()), place: None, effort: Some("high".into()), speed: None, source: None }))
        };
        let now = thread(&w, &applied);
        assert_eq!((now.harness.as_deref(), now.model.as_deref(), now.effort.as_deref()), (Some("antigravity"), Some("gemini-4-neon"), Some("high")), "{queued}");
        assert_eq!(now.source, None, "queued: {queued}");
        let said = events_of(&moved.events, EventKind::ThreadHandedOff);
        assert_eq!(said.len(), 1, "queued: {queued}");
        assert_eq!(said[0].detail["from"]["source"], "pill_router", "queued: {queued}");
        assert!(said[0].detail["to"]["source"].is_null(), "queued: {queued}");
    }
}
