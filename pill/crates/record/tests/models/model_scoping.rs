//! A shared router serves every maker's models side by side (Claude, GPT,
//! Gemini, Muse, and others) to several harnesses at once. Where no harness
//! has a name for a model, what the model is decides too: a maker's model
//! runs in its maker's harness (Claude in Claude Code, GPT in Codex, Gemini
//! in Antigravity, Muse in Muse Code) and in a harness of no maker's
//! (OpenCode, Pi, one a member added), never in another maker's. A model of
//! no maker's family runs anywhere its provider serves. A name a harness
//! gives a model is the member's word, and always wins.

use crate::common;

use common::*;
use pill_proto::api::ApiWire;
use pill_record::RecordStore;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;
use std::collections::BTreeMap;

fn router(name: &str, wire: ApiWire, harnesses: &[&str], models: &[(&str, &str)]) -> Command {
    Command::ApiProviderAdd(ApiProviderAdd {
        name: name.into(),
        preset: pill_proto::api::ApiPreset::Custom,
        label: None,
        base_url: Some("https://router.example".into()),
        wire: Some(wire),
        models: models.iter().map(|(m, id)| ((*m).to_owned(), (*id).to_owned())).collect::<BTreeMap<_, _>>(),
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

fn thread_with(w: &mut World, model: &str, harness: Option<&str>) -> Result<Applied, Rejected> {
    let mut create = new_thread(None, "A thread");
    create.model = Some(model.into());
    create.harness = harness.map(str::to_owned);
    w.send(w.member(), Command::ThreadCreate(create))
}

fn harness_of(w: &World, applied: &Applied) -> Option<String> {
    let thread: ThreadId = made(applied);
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().harness
}

fn role(name: &str, model: &str, harness: Option<&str>) -> Command {
    Command::RoleCreate(RoleCreate {
        stuck_if_silent: None,
        id: None,
        scope: Scope::Workspace,
        name: name.into(),
        model: Some(model.into()),
        harness: harness.map(str::to_owned),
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
        source: None,
    })
}

fn cmd(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// Every harness pill ships, added.
fn every_harness(w: &mut World) {
    for harness in ["claude-code", "codex", "antigravity", "opencode", "pi", "muse"] {
        w.harness(harness);
    }
}

/// One OpenAI-compatible router serving every family, linked to OpenCode,
/// Pi and Codex (a maker's harness that reaches the gateway; Muse Code is
/// left on its own sign-in, not linked to it), and each of them routed to it.
fn shared_router(w: &mut World) {
    every_harness(w);
    w.ok(
        w.member(),
        router(
            "shared-router",
            ApiWire::OpenaiCompatible,
            &["opencode", "pi", "codex"],
            &[("claude-opus-5-5", ""), ("gpt-6-sol", ""), ("gemini-4-neon", ""), ("muse-spark-1.3", ""), ("glm-5.3", ""), ("house-large", "anthropic/claude-opus-5.5")],
        ),
    );
    for harness in ["opencode", "pi", "codex"] {
        w.ok(w.member(), on_api(harness, "shared-router"));
    }
}

#[test]
fn a_shared_router_never_puts_another_makers_model_in_codex() {
    let mut w = World::new();
    shared_router(&mut w);
    // Claude, Gemini and Muse: OpenCode and Pi run them; Codex does not,
    // and is told which harnesses do.
    for model in ["claude-opus-5-5", "gemini-4-neon", "muse-spark-1.3"] {
        assert!(w.store.find::<Model>(model).unwrap().unwrap().names.harnesses.is_empty(), "{model} has no names");
        assert_eq!(
            thread_with(&mut w, model, Some("codex")).unwrap_err(),
            Rejected::HarnessNeeded { model: model.into(), harnesses: vec!["opencode".into(), "pi".into()] },
            "{model} in Codex",
        );
        for harness in ["opencode", "pi"] {
            let made = thread_with(&mut w, model, Some(harness)).unwrap_or_else(|e| panic!("{model} in {harness}: {e}"));
            assert_eq!(harness_of(&w, &made).as_deref(), Some(harness));
        }
    }
    // OpenAI's own model runs in Codex, and in OpenCode and Pi; Muse Code,
    // on its own sign-in, runs nothing the router serves.
    for harness in ["codex", "opencode", "pi"] {
        let made = thread_with(&mut w, "gpt-6-sol", Some(harness)).unwrap_or_else(|e| panic!("gpt-6-sol in {harness}: {e}"));
        assert_eq!(harness_of(&w, &made).as_deref(), Some(harness));
    }
    assert!(matches!(thread_with(&mut w, "muse-spark-1.3", Some("muse")).unwrap_err(), Rejected::HarnessNeeded { .. }));
    // A model of no maker's family runs in every harness on the router.
    for harness in ["codex", "opencode", "pi"] {
        thread_with(&mut w, "glm-5.3", Some(harness)).unwrap_or_else(|e| panic!("glm in {harness}: {e}"));
    }
    assert_eq!(
        thread_with(&mut w, "glm-5.3", None).unwrap_err(),
        Rejected::HarnessNeeded { model: "glm-5.3".into(), harnesses: vec!["codex".into(), "opencode".into(), "pi".into()] },
    );
    // A model whose name says nothing is known by the id the router serves
    // it as: `anthropic/claude-opus-5.5` is Claude.
    assert!(matches!(thread_with(&mut w, "house-large", Some("codex")).unwrap_err(), Rejected::HarnessNeeded { .. }));
    thread_with(&mut w, "house-large", Some("opencode")).unwrap();
}

#[test]
fn roles_defaults_and_cleanup_take_the_same_scoping() {
    let mut w = World::new();
    shared_router(&mut w);
    // A role.
    assert!(matches!(w.hub(role("codex-opus", "claude-opus-5-5", Some("codex"))).unwrap_err(), Rejected::HarnessNeeded { .. }));
    w.hub(role("opencode-opus", "claude-opus-5-5", Some("opencode"))).unwrap();
    w.hub(role("codex-glm", "glm-5.3", Some("codex"))).unwrap();
    // The workspace's default model.
    let default = |harness: &str| Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "gemini-4-neon".into(), harness: Some(harness.into()), effort: None, speed: None });
    assert!(matches!(w.refused(w.member(), default("codex")), Rejected::Invalid { .. }));
    w.ok(w.member(), default("pi"));
    // Dictation's cleanup.
    let cleanup = |harness: &str, model: &str| cmd("dictation.set_cleanup", json!({ "enabled": true, "harness": harness, "model": model }));
    assert!(matches!(w.refused(w.member(), cleanup("codex", "claude-opus-5-5")), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(w.member(), cleanup("codex", "house-large")), Rejected::Invalid { .. }));
    w.ok(w.member(), cleanup("codex", "glm-5.3"));
    w.ok(w.member(), cleanup("opencode", "claude-opus-5-5"));
}

#[test]
fn a_makers_harness_on_a_shared_router_runs_its_own_family_alone() {
    let mut w = World::new();
    every_harness(&mut w);
    // Codex on a router that serves GPT and Gemini: GPT, never Gemini.
    w.ok(w.member(), router("codex-router", ApiWire::OpenaiCompatible, &["codex"], &[("gpt-6-sol", ""), ("gemini-4-neon", ""), ("kimi-k3", "")]));
    w.ok(w.member(), on_api("codex", "codex-router"));
    let made = thread_with(&mut w, "gpt-6-sol", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("codex"));
    assert_eq!(
        thread_with(&mut w, "gemini-4-neon", Some("codex")).unwrap_err(),
        Rejected::HarnessNeeded { model: "gemini-4-neon".into(), harnesses: Vec::new() },
        "no added harness runs it on the accounts that serve it",
    );
    thread_with(&mut w, "kimi-k3", Some("codex")).unwrap();
    // Claude Code on an Anthropic-wire router that serves Claude and GPT
    // by their router names: Claude, never GPT.
    w.ok(w.member(), router("claude-router", ApiWire::Anthropic, &["claude-code"], &[("anthropic/claude-sonnet-5.5", ""), ("openai/gpt-6-luna", "")]));
    w.ok(w.member(), on_api("claude-code", "claude-router"));
    thread_with(&mut w, "anthropic/claude-sonnet-5.5", Some("claude-code")).unwrap();
    assert!(matches!(thread_with(&mut w, "openai/gpt-6-luna", Some("claude-code")).unwrap_err(), Rejected::HarnessNeeded { .. }));
    // Antigravity on a router: Gemini, never Claude.
    w.ok(w.member(), router("gemini-router", ApiWire::Gemini, &["antigravity"], &[("gemini-4-carbon", ""), ("claude-haiku-5-5", "")]));
    w.ok(w.member(), on_api("antigravity", "gemini-router"));
    thread_with(&mut w, "gemini-4-carbon", Some("antigravity")).unwrap();
    assert!(matches!(thread_with(&mut w, "claude-haiku-5-5", Some("antigravity")).unwrap_err(), Rejected::HarnessNeeded { .. }));
}

#[test]
fn a_harnesss_own_name_for_a_model_always_wins() {
    let mut w = World::new();
    w.harness("muse");
    w.harness("a harness");
    // A model added by hand that names Muse Code runs there (Muse Code
    // keeps its own sign-in), whatever family its name reads as.
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "claude-for-muse".into(),
            names: ModelNames { harnesses: vec![HarnessName { harness: "muse".into(), name: "claude-for-muse".into() }], providers: Vec::new() },
            efforts: Vec::new(),
            accounts: Vec::new(),
        }),
    );
    let made = thread_with(&mut w, "claude-for-muse", Some("muse")).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("muse"));
    // One with no names and no account: any added harness but another
    // maker's.
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd { name: "claude-by-hand".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }),
    );
    assert!(matches!(thread_with(&mut w, "claude-by-hand", Some("muse")).unwrap_err(), Rejected::HarnessNeeded { .. }));
    let made = thread_with(&mut w, "claude-by-hand", Some("a harness")).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("a harness"));
}

fn sign_in(name: &str, provider: &str, models: &[&str]) -> Command {
    Command::AccountAdd(AccountAdd {
        name: name.into(),
        provider: provider.into(),
        kind: AccountKind::SignIn,
        plan: "Pro".into(),
        format: "messages".into(),
        address: "https://models.example".into(),
        credential: String::new(),
        key_in: None,
        models: models.iter().map(|m| ((*m).to_owned(), String::new())).collect(),
        billed_by_use: false,
        serves: Serves::Any,
        key: None,
    })
}

/// The subscription path is scoped too: an Antigravity sign-in whose
/// subscription lists Claude models (its provider maps them, as its quota's
/// "Claude & GPT" group) runs its Gemini in Antigravity, never its Claude,
/// and no harness is offered for it: Claude runs in Claude Code alone, on a
/// Claude sign-in or an API provider.
#[test]
fn an_antigravity_sign_in_never_runs_its_subscriptions_claude() {
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), sign_in("Antigravity", "google-antigravity", &["gemini-4-neon", "claude-sonnet-5-5", "gpt-oss-120b"]));
    let made = thread_with(&mut w, "gemini-4-neon", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("antigravity"));
    // Open weights are no maker's: Antigravity runs them.
    let made = thread_with(&mut w, "gpt-oss-120b", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("antigravity"));
    for harness in [Some("antigravity"), None] {
        assert_eq!(
            thread_with(&mut w, "claude-sonnet-5-5", harness).unwrap_err(),
            Rejected::HarnessNeeded { model: "claude-sonnet-5-5".into(), harnesses: Vec::new() },
            "{harness:?}",
        );
    }
    assert!(matches!(w.hub(role("ag-sonnet", "claude-sonnet-5-5", Some("antigravity"))).unwrap_err(), Rejected::HarnessNeeded { .. }));
    // A Claude sign-in serving the same model: Claude Code runs it.
    w.ok(w.member(), sign_in("Claude", "claude", &["claude-sonnet-5-5"]));
    let made = thread_with(&mut w, "claude-sonnet-5-5", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("claude-code"));
    assert!(matches!(thread_with(&mut w, "claude-sonnet-5-5", Some("antigravity")).unwrap_err(), Rejected::HarnessNeeded { .. }));
}

/// What the gateway is told matches what turns are told: of a shared
/// router's models, each harness it serves is withheld another maker's, so
/// the gateway sends none of them from that harness, whatever the harness
/// asks for.
#[test]
fn the_gateway_is_told_what_each_harness_on_a_provider_may_not_run() {
    let mut w = World::new();
    shared_router(&mut w);
    let views = w.store.accounts().unwrap();
    let shared = views.iter().find(|v| v.name == "shared-router").expect("the router's view");
    assert_eq!(shared.harnesses, ["codex", "opencode", "pi"]);
    let withheld: BTreeMap<String, Vec<String>> = BTreeMap::from([(
        "codex".to_owned(),
        ["claude-opus-5-5", "gemini-4-neon", "house-large", "muse-spark-1.3"].map(str::to_owned).to_vec(),
    )]);
    assert_eq!(shared.withheld, withheld, "OpenCode and Pi run every family; Codex only its own and no maker's");

    // A maker's harness on a mixed router: Antigravity is withheld Claude.
    w.ok(w.member(), router("gemini-router", ApiWire::Gemini, &["antigravity"], &[("gemini-4-carbon", ""), ("claude-haiku-5-5", "")]));
    w.ok(w.member(), on_api("antigravity", "gemini-router"));
    let views = w.store.accounts().unwrap();
    let gemini = views.iter().find(|v| v.name == "gemini-router").expect("the router's view");
    assert_eq!(gemini.withheld, BTreeMap::from([("antigravity".to_owned(), vec!["claude-haiku-5-5".to_owned()])]));
    // A provider that withholds nothing says nothing.
    let json = serde_json::to_value(views.iter().find(|v| v.name == "shared-router").unwrap()).unwrap();
    assert!(json.get("withheld").is_some());
    w.ok(w.member(), router("open-router", ApiWire::OpenaiCompatible, &["opencode"], &[("glm-5.3", "")]));
    let views = w.store.accounts().unwrap();
    let open = serde_json::to_value(views.iter().find(|v| v.name == "open-router").unwrap()).unwrap();
    assert!(open.get("withheld").is_none(), "{open}");
}

/// A model no harness has a name for and no account serves, where every
/// added harness is another maker's (a GPT model, only Claude Code and
/// Antigravity added), is refused with no harness named as with one:
/// before, a thread was made on it that nothing could ever run. The refusal
/// names the harnesses that would run it once added (Codex, and OpenCode on
/// the sign-in its node keeps). One added that is only not ready yet (Pi
/// with no provider) still takes it, as before.
#[test]
fn a_model_no_added_harness_may_run_is_refused_unnamed_too() {
    let mut w = World::new();
    w.harness("claude-code");
    w.harness("antigravity");
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd { name: "gpt-by-hand".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }),
    );
    for harness in [None, Some("claude-code")] {
        assert_eq!(
            thread_with(&mut w, "gpt-by-hand", harness).unwrap_err(),
            Rejected::HarnessNeeded { model: "gpt-by-hand".into(), harnesses: vec!["codex".into(), "opencode".into()] },
            "{harness:?}",
        );
    }
    assert!(matches!(w.hub(role("gpt-role", "gpt-by-hand", None)).unwrap_err(), Rejected::HarnessNeeded { .. }));
    // A harness of no maker's that is not ready yet: it will run it once it
    // is, so the thread is made and waits for it.
    w.harness("pi");
    let made = thread_with(&mut w, "gpt-by-hand", None).unwrap();
    assert_eq!(harness_of(&w, &made), None);
    assert!(matches!(thread_with(&mut w, "gpt-by-hand", Some("claude-code")).unwrap_err(), Rejected::HarnessNeeded { .. }));
    // One that is ready: it runs there.
    w.harness("a harness");
    let made = thread_with(&mut w, "gpt-by-hand", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("a harness"));
}

/// Memory and Naming (built-in roles) run their job in the harness the
/// member names for it, so the record holds that pairing to the same rule:
/// never another maker's model in a maker's harness. Left unnamed, or on a
/// model no harness runs (a key no harness runs on), they are as before.
#[test]
fn a_built_in_role_never_runs_another_makers_model_in_a_makers_harness() {
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), sign_in("Claude", "claude", &["claude-sonnet-5-5"]));
    let built_in = |w: &World, job: SystemJob| w.store.all::<Role>().unwrap().into_iter().find(|r| r.built_in == Some(job)).unwrap().id;
    for job in [SystemJob::Recall, SystemJob::Titles] {
        let id = built_in(&w, job);
        let update = |args: serde_json::Value| {
            let mut args = args;
            args["role"] = json!(id);
            cmd("role.update", args)
        };
        assert_eq!(
            w.refused(w.member(), update(json!({ "harness": "antigravity", "model": "claude-sonnet-5-5" }))),
            Rejected::HarnessNeeded { model: "claude-sonnet-5-5".into(), harnesses: vec!["claude-code".into(), "opencode".into(), "pi".into()] },
            "{job:?}",
        );
        // A fallback is held to it too.
        assert!(matches!(
            w.refused(w.member(), update(json!({ "fallbacks": [{ "model": "claude-sonnet-5-5", "harness": "codex" }] }))),
            Rejected::HarnessNeeded { .. }
        ));
        w.ok(w.member(), update(json!({ "harness": "claude-code", "model": "claude-sonnet-5-5" })));
        // Named on its own later: held against the model it has.
        assert!(matches!(w.refused(w.member(), update(json!({ "harness": "antigravity" }))), Rejected::HarnessNeeded { .. }));
        w.ok(w.member(), update(json!({ "harness": "opencode" })));
        let row = w.store.find::<Role>(id.as_str()).unwrap().unwrap();
        assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("claude-sonnet-5-5"), Some("opencode")));
    }
}

fn handoff(thread: &ThreadId, model: Option<&str>, harness: Option<&str>, effort: Option<&str>) -> Command {
    Command::ThreadHandoff(ThreadHandoff {
        thread: thread.clone(),
        model: model.map(str::to_owned),
        harness: harness.map(str::to_owned),
        effort: effort.map(str::to_owned),
        place: None,
        speed: None,
        source: None,
    })
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A model two harnesses run is handed off with its harness, as a thread
/// is made with one: named alone it is refused with both, named with one
/// it goes on there. The same model in the other harness is a handoff too,
/// and keeps its effort; a harness named alone runs the model it has.
#[test]
fn a_handoff_names_the_harness_of_a_model_two_harnesses_run() {
    let mut w = World::new();
    shared_router(&mut w);
    let mut create = new_thread(None, "A thread");
    create.model = Some("gpt-6-sol".into());
    create.harness = Some("pi".into());
    create.effort = Some("high".into());
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    assert_eq!(thread_row(&w, &thread).effort.as_deref(), Some("high"));

    // No harness named: refused, with both that run it (N1 kept).
    assert_eq!(
        w.refused(w.member(), handoff(&thread, Some("claude-opus-5-5"), None, None)),
        Rejected::HarnessNeeded { model: "claude-opus-5-5".into(), harnesses: vec!["opencode".into(), "pi".into()] },
    );
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("gpt-6-sol"), Some("pi")), "nothing moved");

    // Named with its harness: it goes on there.
    let moved = w.ok(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some("pi"), None));
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref(), row.chosen), (Some("claude-opus-5-5"), Some("pi"), true));
    let said = events_of(&moved.events, EventKind::ThreadHandedOff);
    assert_eq!(said.len(), 1);
    assert_eq!((said[0].detail["from"]["model"].as_str(), said[0].detail["to"]["model"].as_str()), (Some("gpt-6-sol"), Some("claude-opus-5-5")));
    assert_eq!((said[0].detail["from"]["harness"].as_str(), said[0].detail["to"]["harness"].as_str()), (Some("pi"), Some("pi")));
    // It says no efforts of its own: the thread's is kept where it is one.
    w.ok(w.member(), handoff(&thread, None, None, Some("high")));
    assert_eq!(thread_row(&w, &thread).effort.as_deref(), Some("high"));

    // The same model in the other harness: moved, its effort kept.
    let moved = w.ok(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some("opencode"), None));
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref(), row.effort.as_deref()), (Some("claude-opus-5-5"), Some("opencode"), Some("high")));
    let said = events_of(&moved.events, EventKind::ThreadHandedOff);
    assert_eq!((said[0].detail["from"]["harness"].as_str(), said[0].detail["to"]["harness"].as_str()), (Some("pi"), Some("opencode")));
    assert_eq!(said[0].detail["to"]["effort"].as_str(), Some("high"));

    // Again to the same model and harness, however the harness is spelled:
    // nothing to do.
    for again in [handoff(&thread, Some("claude-opus-5-5"), Some("opencode"), None), handoff(&thread, Some("claude-opus-5-5"), Some("OpenCode"), None), handoff(&thread, None, Some("opencode"), None)] {
        assert!(matches!(w.ok(w.member(), again).output, Output::Skipped { .. }));
    }

    // A harness named alone runs the model it has, there.
    let moved = w.ok(w.member(), handoff(&thread, None, Some("pi"), None));
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref(), row.effort.as_deref()), (Some("claude-opus-5-5"), Some("pi"), Some("high")));
    assert_eq!(events_of(&moved.events, EventKind::ThreadHandedOff)[0].detail["to"]["harness"].as_str(), Some("pi"));

    // A harness that does not run it, or one never added: refused, and
    // nothing moved.
    assert!(matches!(
        w.refused(w.member(), handoff(&thread, None, Some("codex"), None)),
        Rejected::HarnessNeeded { harnesses, .. } if harnesses == vec!["opencode".to_owned(), "pi".to_owned()]
    ));
    assert!(matches!(w.refused(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some("codex"), None)), Rejected::HarnessNeeded { .. }));
    assert!(matches!(w.refused(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some("no such harness"), None)), Rejected::Invalid { .. }));
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("pi"));

    // The thread itself moves to another harness too, checked as the
    // member's choice is (itm_01M9FBT71B51DMVZ7Q2BDF7PQ3).
    assert!(matches!(w.refused(World::agent(&thread), handoff(&thread, None, Some("muse"), None)), Rejected::HarnessNeeded { .. }));
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("pi"));
    w.ok(World::agent(&thread), handoff(&thread, None, Some("opencode"), None));
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("opencode"));
    w.ok(World::agent(&thread), handoff(&thread, Some("claude-opus-5-5"), Some("pi"), None));
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("pi"));
}

/// A harness named alone, for a thread that runs on no model at all: there
/// is none to run there, and the member is asked to name it.
#[test]
fn a_harness_alone_needs_a_model_to_run() {
    // Made while nothing ran, so it is left with none.
    let mut w = World::new();
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "A thread"))));
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (None, None), "it runs on none");
    shared_router(&mut w);
    let refused = w.refused(w.member(), handoff(&thread, None, Some("opencode"), None));
    assert!(matches!(&refused, Rejected::Invalid { .. }) && refused.to_string().contains("name the model with its harness"), "{refused}");
    // With the model: as a thread is made.
    w.ok(w.member(), handoff(&thread, Some("glm-5.3"), Some("codex"), None));
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref(), row.chosen), (Some("glm-5.3"), Some("codex"), true));
}

/// A turn, let in, started (on `node`, where one is given) and ended.
fn run_a_turn(w: &mut World, thread: &ThreadId, node: Option<NodeId>) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let row = thread_row(w, thread);
    let turn = row.turn.clone().unwrap_or_else(|| panic!("a turn is let in: {row:?}"));
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node, harness: row.harness.clone(), model: row.model.clone(), after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false })).unwrap();
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

fn made_on(w: &mut World, model: &str, harness: &str) -> ThreadId {
    let mut create = new_thread(None, "A thread");
    create.model = Some(model.into());
    create.harness = Some(harness.into());
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A thread that has run goes on in another harness too (NH-1): the hub
/// carries its conversation over, between turns only. Never mid-turn, and
/// never onto a pair the record refuses (a maker's model in another maker's
/// harness: Claude in Codex). One that has not run yet moves freely.
#[test]
fn a_thread_that_has_run_goes_on_in_another_harness_between_turns() {
    let mut w = World::new();
    shared_router(&mut w);
    w.place("The office machine", 4);
    let thread = made_on(&mut w, "claude-opus-5-5", "pi");
    // Not run yet: it moves to the other harness and back.
    w.ok(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some("opencode"), None));
    w.ok(w.member(), handoff(&thread, None, Some("pi"), None));
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("pi"));

    run_a_turn(&mut w, &thread, None);
    let row = thread_row(&w, &thread);
    assert!(row.last_turn.is_some() && row.turn.is_none(), "{row:?}");
    // Another model in the same harness: handed off.
    w.ok(w.member(), handoff(&thread, Some("gpt-6-sol"), Some("pi"), None));
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("gpt-6-sol"), Some("pi")));
    // Another harness, however it is named: handed off too, and said.
    let applied = w.ok(w.member(), handoff(&thread, None, Some("opencode"), None));
    assert_eq!(events_of(&applied.events, EventKind::ThreadHandedOff).len(), 1);
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("gpt-6-sol"), Some("opencode")));
    // And on: pi, codex (GPT runs there), and back where it began.
    w.ok(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some("pi"), None));
    w.ok(w.member(), handoff(&thread, Some("gpt-6-sol"), Some("codex"), None));
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("codex"));
    // Never a maker's model in another maker's harness: Claude in Codex is
    // refused, nothing moved.
    let why = w.refused(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some("codex"), None));
    assert!(!matches!(why, Rejected::Conflict { .. }), "refused as a pair, not as a turn running: {why}");
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("gpt-6-sol"), Some("codex")), "nothing moved");
    w.ok(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some("pi"), None));

    // One whose turn ran on a node: the same.
    let other = made_on(&mut w, "claude-opus-5-5", "pi");
    run_a_turn(&mut w, &other, Some(NodeId::parse("nod_01JD00000000000000000000ZZ").unwrap()));
    assert!(thread_row(&w, &other).node.is_some());
    w.ok(w.member(), handoff(&other, None, Some("opencode"), None));
    assert_eq!(thread_row(&w, &other).harness.as_deref(), Some("opencode"));

    // Mid-turn: never, whatever is named; nothing moved.
    w.hub(Command::HubTurnWanted(TurnWanted { thread: other.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert!(thread_row(&w, &other).turn.is_some());
    for refused in [handoff(&other, None, Some("pi"), None), handoff(&other, Some("claude-opus-5-5"), Some("pi"), None)] {
        let why = w.refused(w.member(), refused);
        assert!(matches!(why, Rejected::Conflict { .. }), "{why}");
        assert_eq!(thread_row(&w, &other).harness.as_deref(), Some("opencode"), "never switched mid-turn");
    }

    // A fresh thread still moves.
    let fresh = made_on(&mut w, "claude-opus-5-5", "pi");
    w.ok(w.member(), handoff(&fresh, None, Some("opencode"), None));
    assert_eq!(thread_row(&w, &fresh).harness.as_deref(), Some("opencode"));
}

fn target(harness: Option<&str>, model: Option<&str>, effort: Option<&str>) -> ExecutionTarget {
    ExecutionTarget { harness: harness.map(str::to_owned), model: model.map(str::to_owned), effort: effort.map(str::to_owned), speed: None }
}

fn send_to(thread: &ThreadId, text: &str, to: Option<ExecutionTarget>) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: to, draft: None })
}

fn steer_to(thread: &ThreadId, text: &str, to: Option<ExecutionTarget>) -> Command {
    Command::ThreadSteer(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: to, draft: None })
}

fn want(w: &mut World, thread: &ThreadId) -> Applied {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap()
}

/// The turn that took the head of the queue is over: the node had it, and
/// the turn ended.
fn take_head_and_end(w: &mut World, thread: &ThreadId) {
    let row = thread_row(w, thread);
    let head = row.queued.first().map(|m| m.id.clone()).expect("a message heads the queue");
    w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// A message queued with a target is checked as a handoff is when it is
/// queued, and moves the thread there only as the turn that takes it
/// starts: the thread runs where it was until then. Messages run strictly
/// in order: one queued after it with no target runs where the thread is
/// by then, and one naming the first harness again moves it back.
#[test]
fn a_queued_messages_target_moves_the_thread_as_its_turn_starts_in_order() {
    let mut w = World::new();
    shared_router(&mut w);
    w.place("The office machine", 4);
    let thread = made_on(&mut w, "claude-opus-5-5", "pi");
    run_a_turn(&mut w, &thread, None);

    w.ok(w.member(), send_to(&thread, "Go on in OpenCode", Some(target(Some("opencode"), None, None))));
    w.ok(w.member(), send_to(&thread, "And then this", None));
    w.ok(w.member(), send_to(&thread, "Back to Pi on GPT", Some(target(Some("pi"), Some("gpt-6-sol"), None))));
    let row = thread_row(&w, &thread);
    assert_eq!(row.harness.as_deref(), Some("pi"), "queued: nothing moved yet");
    assert_eq!(row.queued[0].execution_target, Some(target(Some("opencode"), None, None)));
    assert_eq!(row.queued[1].execution_target, None);
    assert!(!ExecutionTarget::same_batch(row.queued[0].execution_target.as_ref(), row.queued[1].execution_target.as_ref()), "a target change is a batch boundary");

    // The first turn takes the first message: it runs in OpenCode, said.
    let applied = want(&mut w, &thread);
    let handed = events_of(&applied.events, EventKind::ThreadHandedOff);
    assert_eq!(handed.len(), 1, "{:?}", applied.events);
    assert_eq!(handed[0].detail["to"]["harness"], "opencode");
    assert_eq!(handed[0].detail["message"], json!(row.queued[0].id));
    let row = thread_row(&w, &thread);
    assert_eq!((row.state, row.harness.as_deref(), row.model.as_deref()), (ThreadState::Running, Some("opencode"), Some("claude-opus-5-5")));

    // Mid-turn: a steer naming another harness is refused (never into a
    // turn running elsewhere); one naming the running harness goes in.
    let why = w.refused(w.member(), steer_to(&thread, "Now in Pi", Some(target(Some("pi"), None, None))));
    assert!(matches!(why, Rejected::Conflict { .. }), "{why}");
    w.ok(w.member(), steer_to(&thread, "Still OpenCode", Some(target(Some("opencode"), None, None))));
    w.ok(w.member(), steer_to(&thread, "No target at all", None));

    // The next takes no target: it runs where the thread is now.
    take_head_and_end(&mut w, &thread);
    let applied = want(&mut w, &thread);
    assert!(events_of(&applied.events, EventKind::ThreadHandedOff).is_empty());
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("opencode"));

    // The last moves it back to Pi, on GPT.
    take_head_and_end(&mut w, &thread);
    let applied = want(&mut w, &thread);
    assert_eq!(events_of(&applied.events, EventKind::ThreadHandedOff).len(), 1);
    let row = thread_row(&w, &thread);
    assert_eq!((row.harness.as_deref(), row.model.as_deref()), (Some("pi"), Some("gpt-6-sol")));
}

/// A target the record would never run is refused as the message is
/// queued, and nothing is queued: Claude in Codex, a harness never added,
/// an effort the model does not offer.
#[test]
fn a_queued_target_that_cannot_run_is_refused_as_it_is_queued() {
    let mut w = World::new();
    shared_router(&mut w);
    let thread = made_on(&mut w, "claude-opus-5-5", "pi");
    run_a_turn(&mut w, &thread, None);
    for refused in [
        send_to(&thread, "Claude in Codex", Some(target(Some("codex"), None, None))),
        send_to(&thread, "Nowhere", Some(target(Some("no-such-harness"), None, None))),
        send_to(&thread, "Too hard", Some(target(None, None, Some("not-an-effort")))),
    ] {
        w.refused(w.member(), refused);
    }
    assert!(thread_row(&w, &thread).queued.is_empty(), "nothing queued");
    // A target naming nothing is no target.
    w.ok(w.member(), send_to(&thread, "Plain", Some(ExecutionTarget::default())));
    assert_eq!(thread_row(&w, &thread).queued[0].execution_target, None);
}

fn edit_target(thread: &ThreadId, message: &str, text: &str, to: Option<Option<ExecutionTarget>>) -> Command {
    Command::ThreadQueuedEdit(QueuedEdit { thread: thread.clone(), message: message.into(), text: text.into(), mentions: None, execution_target: to })
}

/// NH-4b: a queued message's target is edited as it waits: set (checked
/// as `thread.send` checks it, a target the record would never run
/// refused and the one it had kept), cleared with `null`, or kept when
/// left out. Its words, its place in line and the rest of the queue are
/// left as they were, and the turn that takes it goes on where it says
/// now.
#[test]
fn a_queued_messages_target_is_set_cleared_or_kept_as_it_waits() {
    let mut w = World::new();
    shared_router(&mut w);
    w.place("The office machine", 4);
    let thread = made_on(&mut w, "claude-opus-5-5", "pi");
    run_a_turn(&mut w, &thread, None);
    w.ok(w.member(), send_to(&thread, "First", None));
    w.ok(w.member(), send_to(&thread, "Second", Some(target(Some("opencode"), None, None))));
    let ids: Vec<String> = thread_row(&w, &thread).queued.iter().map(|m| m.id.clone()).collect();
    assert_eq!(ids.len(), 2, "two messages queued apart");

    // Set: checked, then kept on the message.
    let opencode = target(Some("opencode"), None, Some("high"));
    w.ok(w.member(), edit_target(&thread, &ids[0], "First", Some(Some(opencode.clone()))));
    assert_eq!(thread_row(&w, &thread).queued[0].execution_target, Some(opencode.clone()));
    // Left out: the words change, the target stays.
    w.ok(w.member(), cmd("thread.queued_edit", json!({ "thread": thread, "message": ids[0], "text": "First, reworded" })));
    let row = thread_row(&w, &thread);
    assert_eq!((row.queued[0].text.as_str(), row.queued[0].execution_target.as_ref()), ("First, reworded", Some(&opencode)));
    // One the record would never run is refused, and nothing changes.
    for refused in [target(Some("codex"), None, None), target(Some("no-such-harness"), None, None), target(None, None, Some("not-an-effort"))] {
        w.refused(w.member(), edit_target(&thread, &ids[0], "Elsewhere", Some(Some(refused))));
    }
    let row = thread_row(&w, &thread);
    assert_eq!((row.queued[0].text.as_str(), row.queued[0].execution_target.as_ref()), ("First, reworded", Some(&opencode)));
    // `null` clears it; a target naming nothing clears it too.
    w.ok(w.member(), cmd("thread.queued_edit", json!({ "thread": thread, "message": ids[0], "text": "First", "execution_target": null })));
    w.ok(w.member(), edit_target(&thread, &ids[1], "Second", Some(Some(ExecutionTarget::default()))));
    let row = thread_row(&w, &thread);
    assert_eq!(row.queued.iter().map(|m| (m.id.clone(), m.execution_target.clone())).collect::<Vec<_>>(), vec![(ids[0].clone(), None), (ids[1].clone(), None)], "cleared, in the same order");

    // Retargeted again as it heads the queue: its turn goes on there.
    w.ok(w.member(), edit_target(&thread, &ids[0], "First", Some(Some(target(Some("opencode"), None, None)))));
    let applied = want(&mut w, &thread);
    let handed = events_of(&applied.events, EventKind::ThreadHandedOff);
    assert_eq!(handed.len(), 1, "{:?}", applied.events);
    assert_eq!((handed[0].detail["to"]["harness"].clone(), handed[0].detail["message"].clone()), (json!("opencode"), json!(ids[0])));
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("opencode"));
}

fn attached_to(thread: &ThreadId, text: &str, steer: bool, to: Option<ExecutionTarget>) -> Command {
    Command::ThreadSendAttached(pill_proto::attach::SendAttached {
        thread: thread.clone(),
        text: text.into(),
        notes: Vec::new(),
        refs: Vec::new(),
        events: Vec::new(),
        steer,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: to,
        draft: None,
    })
}

/// NH-4b: a message sent with what it carries names a target as
/// `thread.send` and `thread.steer` do: queued, it is checked and kept on
/// the message (one the record would never run refused); steered, one
/// naming another harness than the turn running is refused, and one
/// naming the running harness goes in.
#[test]
fn a_message_carrying_files_keeps_its_target_sent_or_steered() {
    let mut w = World::new();
    shared_router(&mut w);
    w.place("The office machine", 4);
    let thread = made_on(&mut w, "claude-opus-5-5", "pi");
    run_a_turn(&mut w, &thread, None);
    w.refused(w.member(), attached_to(&thread, "Claude in Codex", false, Some(target(Some("codex"), None, None))));
    assert!(thread_row(&w, &thread).queued.is_empty(), "nothing queued");
    w.ok(w.member(), attached_to(&thread, "Go on in OpenCode", false, Some(target(Some("opencode"), None, None))));
    let row = thread_row(&w, &thread);
    assert_eq!(row.queued[0].execution_target, Some(target(Some("opencode"), None, None)));
    assert_eq!(row.harness.as_deref(), Some("pi"), "queued: nothing moved yet");

    let applied = want(&mut w, &thread);
    assert_eq!(events_of(&applied.events, EventKind::ThreadHandedOff).len(), 1, "{:?}", applied.events);
    let row = thread_row(&w, &thread);
    assert_eq!((row.state, row.harness.as_deref()), (ThreadState::Running, Some("opencode")));
    let why = w.refused(w.member(), attached_to(&thread, "Now in Pi", true, Some(target(Some("pi"), None, None))));
    assert!(matches!(why, Rejected::Conflict { .. }), "{why}");
    w.ok(w.member(), attached_to(&thread, "Still OpenCode", true, Some(target(Some("opencode"), None, None))));
}

/// n2 (NH-4b Review 2 residual): a target refused to the thread sending
/// is refused in the name of the command it sent with: `thread.send_attached`
/// for a message carrying files, `thread.send` for one that does not.
#[test]
fn a_refused_target_names_the_command_it_came_with() {
    let mut w = World::new();
    shared_router(&mut w);
    let thread = made_on(&mut w, "claude-opus-5-5", "pi");
    let other = made_on(&mut w, "claude-opus-5-5", "pi");
    let opencode = || Some(target(Some("opencode"), None, None));
    let why = w.refused(World::agent(&other), attached_to(&thread, "Go on in OpenCode", false, opencode()));
    assert!(matches!(why, Rejected::NotAllowed { .. }) && why.to_string().contains("`thread.send_attached`"), "{why}");
    let why = w.refused(World::agent(&other), send_to(&thread, "Go on in OpenCode", opencode()));
    assert!(matches!(why, Rejected::NotAllowed { .. }) && why.to_string().contains("`thread.send`") && !why.to_string().contains("send_attached"), "{why}");
    assert!(thread_row(&w, &thread).queued.is_empty(), "nothing queued");
    // Its own thread names one, by either command.
    w.ok(World::agent(&thread), attached_to(&thread, "Go on in OpenCode", false, opencode()));
    w.ok(World::agent(&thread), send_to(&thread, "And on in OpenCode", opencode()));
    let queued = thread_row(&w, &thread).queued;
    assert_eq!(queued.iter().map(|m| m.execution_target.clone()).collect::<Vec<_>>(), vec![opencode(), opencode()]);
}

/// NH-4b Review 2 residual m3, settled at Step 3 (P2-2): a target edited
/// onto a cut turn's carry-on applies. A member's turn waiting for a
/// resource is cut short; the hub keeps its carry-on at the head of the
/// queue, and the member retargets it. Once the resource is free, the turn
/// that carries the cut one on takes the head as any turn does: it moves
/// the thread where the carry-on says (`thread.handed_off`), is still the
/// member's, and uses what the cut turn kept once.
#[test]
fn a_target_edited_onto_a_cut_turns_carry_on_moves_the_turn_that_carries_it_on() {
    let mut w = World::new();
    shared_router(&mut w);
    w.place("The office machine", 4);
    let printer = w.resource("The printer", 1);
    let errands = w.thread(None, "Errands");
    w.ok(World::agent(&errands), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    let thread = made_on(&mut w, "claude-opus-5-5", "pi");
    w.ok(w.member(), send_to(&thread, "Write it", None));
    want(&mut w, &thread);
    let took = thread_row(&w, &thread).queued[0].id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    w.ok(World::agent(&thread), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    let turn = thread_row(&w, &thread).turn.clone().expect("its turn runs");
    let cut = w.hub(Command::HubTurnCut(TurnCut { thread: thread.clone(), turn, reason: "its node went down".into() })).unwrap();
    assert!(matches!(&cut.output, Output::Queued { waits_for: Capacity::Resource { .. }, .. }), "{:?}", cut.output);
    let kept = w
        .hub(Command::HubSteerFolded(SteerFolded { front: true, ..SteerFolded::plain(thread.clone(), "Carry on.".into(), Actor::Hub, Vec::new(), None) }))
        .unwrap();
    let carry = events_of(&kept.events, EventKind::ThreadMessageQueued)[0].detail["message"].as_str().unwrap().to_owned();
    assert_eq!(thread_row(&w, &thread).cut_for.and_then(|cut| cut.message).as_deref(), Some(carry.as_str()), "the carry-on is the cut turn's");

    let opencode = target(Some("opencode"), None, None);
    w.ok(w.member(), edit_target(&thread, &carry, "Carry on.", Some(Some(opencode.clone()))));
    let edited = thread_row(&w, &thread);
    assert_eq!(edited.queued[0].execution_target.as_ref(), Some(&opencode), "kept on the carry-on");
    assert_eq!(edited.harness.as_deref(), Some("pi"), "nothing moved yet");

    let freed = w.ok(World::agent(&errands), Command::ResourceGiveBack(ResourceGiveBack { resource: printer.clone(), by: None }));
    let handed = events_of(&freed.events, EventKind::ThreadHandedOff);
    assert_eq!(handed.len(), 1, "{:?}", freed.events);
    assert_eq!((handed[0].detail["to"]["harness"].clone(), handed[0].detail["message"].clone()), (json!("opencode"), json!(carry)));
    let again = thread_row(&w, &thread);
    assert_eq!(again.state, ThreadState::Running);
    assert_eq!((again.harness.as_deref(), again.model.as_deref()), (Some("opencode"), Some("claude-opus-5-5")), "moved where the carry-on says");
    assert!(matches!(again.turn_by, Some(Actor::Member { .. })), "the cut turn's: {:?}", again.turn_by);
    assert!(again.cut_for.is_none(), "used once, by the turn that carries it on");
}

fn queue_why(w: &World, thread: &ThreadId) -> Option<String> {
    let key = Runner::Thread { thread: thread.clone() }.key();
    w.store.find::<QueueEntry>(&key).unwrap().and_then(|entry| entry.why)
}

fn holds_work(w: &mut World, thread: &ThreadId, holds: bool) -> Applied {
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: holds, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap()
}

/// A target whose harness is gone when its turn would start never fails
/// what wanted the turn: the thread waits in the queue, its entry saying
/// why, its message at the head, never run on the harness it was on.
/// Other commands on it go on (a later message taken off the queue), and
/// taking the held message off lets the next run where the thread is.
#[test]
fn a_target_gone_by_its_turn_keeps_the_message_queued_and_fails_nothing() {
    let mut w = World::new();
    shared_router(&mut w);
    w.place("The office machine", 4);
    let thread = made_on(&mut w, "gpt-6-sol", "pi");
    run_a_turn(&mut w, &thread, None);
    w.ok(w.member(), send_to(&thread, "Go on in Codex", Some(target(Some("codex"), None, None))));
    w.ok(w.member(), send_to(&thread, "And this after", None));
    // Codex is removed from the workspace: the target cannot run now.
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "codex".into() }));
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }));
    assert!(wanted.is_ok(), "wanting the turn never fails: {wanted:?}");
    let row = thread_row(&w, &thread);
    assert_eq!(row.state, ThreadState::Queued, "it waits, never started where it was: {row:?}");
    assert_eq!(row.harness.as_deref(), Some("pi"), "the thread did not move");
    assert_eq!(row.queued[0].execution_target, Some(target(Some("codex"), None, None)), "the message waits at the head");
    let why = queue_why(&w, &thread).expect("its entry says why");
    assert!(why.contains("change its target"), "{why}");
    // Wanted again (a wake, a helper's end): still nothing fails.
    assert!(w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).is_ok());
    // Another message taken off the queue: done, whatever heads it.
    let later = row.queued[1].id.clone();
    w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.clone(), message: later }));
    // The held message taken off: the thread is free of it.
    let head = row.queued[0].id.clone();
    w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.clone(), message: head }));
    let row = thread_row(&w, &thread);
    assert!(row.queued.is_empty() && row.harness.as_deref() == Some("pi"), "{row:?}");
}

/// A head held because its target's harness was gone is weighed again as
/// soon as that harness is added back: it runs there, never waiting for an
/// unrelated event (NH-1 Review 2 #4).
#[test]
fn a_target_held_for_a_gone_harness_runs_once_the_harness_is_back() {
    let mut w = World::new();
    shared_router(&mut w);
    w.place("The office machine", 4);
    let thread = made_on(&mut w, "gpt-6-sol", "pi");
    run_a_turn(&mut w, &thread, None);
    w.ok(w.member(), send_to(&thread, "Go on in Codex", Some(target(Some("codex"), None, None))));
    // Codex is removed before the turn: its head is held.
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "codex".into() }));
    want(&mut w, &thread);
    let row = thread_row(&w, &thread);
    assert_eq!((row.state, row.harness.as_deref()), (ThreadState::Queued, Some("pi")), "held: {row:?}");
    // Codex is added back (its routing kept): the held head runs there at
    // once, the harness's own addition the only event to wake it.
    w.harness("codex");
    let row = thread_row(&w, &thread);
    assert_eq!((row.state, row.harness.as_deref()), (ThreadState::Running, Some("codex")), "{row:?}");
}

/// NH-4b Review 1 P2-1: a head held because its target cannot run is
/// weighed again by the edit that fixes or clears that target: it runs in
/// the same command, never waiting for an unrelated event.
#[test]
fn a_held_head_runs_as_soon_as_its_target_is_cleared_or_fixed() {
    let mut w = World::new();
    shared_router(&mut w);
    w.place("The office machine", 4);
    let cleared = made_on(&mut w, "gpt-6-sol", "pi");
    let fixed = made_on(&mut w, "gpt-6-sol", "pi");
    let mut heads = Vec::new();
    for thread in [&cleared, &fixed] {
        run_a_turn(&mut w, thread, None);
        w.ok(w.member(), send_to(thread, "Go on in Codex", Some(target(Some("codex"), None, None))));
        heads.push(thread_row(&w, thread).queued[0].id.clone());
    }
    // Codex is removed before their turns: each head is held.
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "codex".into() }));
    for thread in [&cleared, &fixed] {
        want(&mut w, thread);
        let row = thread_row(&w, thread);
        assert_eq!((row.state, row.harness.as_deref()), (ThreadState::Queued, Some("pi")), "held: {row:?}");
    }
    let (one, two) = (heads[0].clone(), heads[1].clone());

    // Cleared: it runs where the thread is, at once.
    w.ok(w.member(), edit_target(&cleared, &one, "Go on here", Some(None)));
    let row = thread_row(&w, &cleared);
    assert_eq!((row.state, row.harness.as_deref()), (ThreadState::Running, Some("pi")), "{row:?}");
    // Fixed to a harness that runs it: it moves there, at once.
    w.ok(w.member(), edit_target(&fixed, &two, "Go on in OpenCode", Some(Some(target(Some("opencode"), None, None)))));
    let row = thread_row(&w, &fixed);
    assert_eq!((row.state, row.harness.as_deref()), (ThreadState::Running, Some("opencode")), "{row:?}");
}

/// A thread with no model of its own nor its role's runs on its harness's
/// own default (Codex's): handed to another harness by its name alone, it
/// would take the workspace's default, another harness's model nobody
/// chose. Refused, by `thread.handoff` and by a queued target alike, and
/// the member asked to name the model.
#[test]
fn a_harness_alone_never_takes_another_harness_default_model() {
    let mut w = World::new();
    every_harness(&mut w);
    // A router for Pi and OpenCode alone: Codex stays on its own sign-in,
    // running its own default.
    w.ok(w.member(), router("pi-router", ApiWire::OpenaiCompatible, &["opencode", "pi"], &[("claude-opus-5-5", "")]));
    for harness in ["opencode", "pi"] {
        w.ok(w.member(), on_api(harness, "pi-router"));
    }
    w.ok(w.member(), cmd("workspace.set_default_model", json!({ "model": "claude-opus-5-5", "harness": "pi" })));
    let mut create = new_thread(None, "On Codex's own default");
    create.harness = Some("codex".into());
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (None, Some("codex")), "{row:?}");
    let refused = w.refused(w.member(), handoff(&thread, None, Some("opencode"), None));
    assert!(matches!(&refused, Rejected::Invalid { .. }) && refused.to_string().contains("name the model with its harness"), "{refused}");
    let refused = w.refused(w.member(), send_to(&thread, "Go on in OpenCode", Some(target(Some("opencode"), None, None))));
    assert!(refused.to_string().contains("name the model with its harness"), "{refused}");
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (None, Some("codex")), "nothing moved");
    assert!(row.queued.is_empty(), "nothing queued");
    // Named with its model: it goes on there.
    w.ok(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some("pi"), None));
    let row = thread_row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("claude-opus-5-5"), Some("pi")));
}

/// While the harness a thread runs in still works in the background, the
/// gateway serves that work as that harness's: the thread never moves to
/// another harness under it. A handoff is refused; a queued message that
/// moves it waits (its entry saying why), and runs there once the work is
/// done. Another model in the same harness moves at once.
#[test]
fn background_work_holds_a_thread_in_its_harness_until_it_is_done() {
    let mut w = World::new();
    shared_router(&mut w);
    w.place("The office machine", 4);
    let thread = made_on(&mut w, "claude-opus-5-5", "pi");
    run_a_turn(&mut w, &thread, None);
    holds_work(&mut w, &thread, true);
    let why = w.refused(w.member(), handoff(&thread, None, Some("opencode"), None));
    assert!(matches!(why, Rejected::Conflict { .. }) && why.to_string().contains("background"), "{why}");
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("pi"));
    w.ok(w.member(), handoff(&thread, Some("gpt-6-sol"), Some("pi"), None));
    assert_eq!(thread_row(&w, &thread).model.as_deref(), Some("gpt-6-sol"), "the same harness: moved at once");

    w.ok(w.member(), send_to(&thread, "Go on in OpenCode", Some(target(Some("opencode"), Some("claude-opus-5-5"), None))));
    let applied = want(&mut w, &thread);
    assert!(events_of(&applied.events, EventKind::ThreadHandedOff).is_empty());
    let row = thread_row(&w, &thread);
    assert_eq!((row.state, row.harness.as_deref()), (ThreadState::Queued, Some("pi")), "deferred, not moved");
    assert!(queue_why(&w, &thread).is_some_and(|why| why.contains("background")), "{:?}", queue_why(&w, &thread));

    // The work is done: the turn is let in, and moves the thread.
    let applied = holds_work(&mut w, &thread, false);
    assert_eq!(events_of(&applied.events, EventKind::ThreadHandedOff).len(), 1, "{:?}", applied.events);
    let row = thread_row(&w, &thread);
    assert_eq!((row.state, row.harness.as_deref()), (ThreadState::Running, Some("opencode")));
}

/// An empty harness is said to be empty, not looked up.
#[test]
fn an_empty_harness_is_refused_as_empty() {
    let mut w = World::new();
    shared_router(&mut w);
    let thread = made_on(&mut w, "claude-opus-5-5", "pi");
    for empty in ["", "  "] {
        let why = w.refused(w.member(), handoff(&thread, None, Some(empty), None));
        assert!(matches!(&why, Rejected::Invalid { .. }) && why.to_string().contains("the harness cannot be empty"), "{empty:?}: {why}");
        let why = w.refused(w.member(), handoff(&thread, Some("claude-opus-5-5"), Some(empty), None));
        assert!(why.to_string().contains("the harness cannot be empty"), "{empty:?}: {why}");
    }
    assert_eq!(thread_row(&w, &thread).harness.as_deref(), Some("pi"));
}

/// CS-1 Review 2 Minor #1: shipping Codex Security's defaults makes an
/// available row for it, and that row never puts it among the harnesses a
/// member is told would run a model (an OpenAI model is Codex's; Codex
/// Security is chosen by name for a security review), even routed to a
/// provider that serves the model. Once a member adds it, it is told of as
/// any other harness that runs it.
#[test]
fn an_available_codex_security_is_never_suggested_and_an_added_one_is_told_of() {
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(
        w.member(),
        Command::HarnessAdd(HarnessAdd { name: "codex-security".into(), icon: None, version: "1".into(), from: String::new(), settings: BTreeMap::new(), available: true }),
    );
    assert_eq!(w.store.find::<Harness>("codex-security").unwrap().unwrap().state, HarnessStatus::Available);
    w.ok(w.member(), router("shared-router", ApiWire::OpenaiCompatible, &["opencode", "pi", "codex", "codex-security"], &[("gpt-6-sol", ""), ("glm-5.3", "")]));
    for harness in ["opencode", "pi", "codex", "codex-security"] {
        w.ok(w.member(), on_api(harness, "shared-router"));
    }
    assert_eq!(
        thread_with(&mut w, "glm-5.3", None).unwrap_err(),
        Rejected::HarnessNeeded { model: "glm-5.3".into(), harnesses: vec!["codex".into(), "opencode".into(), "pi".into()] },
        "an available Codex Security is never suggested",
    );
    // Added by a member: told of as any other that runs it.
    w.ok(
        w.member(),
        Command::HarnessAdd(HarnessAdd { name: "codex-security".into(), icon: None, version: "1".into(), from: String::new(), settings: BTreeMap::new(), available: false }),
    );
    assert_eq!(w.store.find::<Harness>("codex-security").unwrap().unwrap().state, HarnessStatus::Added);
    match thread_with(&mut w, "glm-5.3", None).unwrap_err() {
        Rejected::HarnessNeeded { harnesses, .. } => assert!(harnesses.iter().any(|h| h == "codex-security"), "an added Codex Security is told of: {harnesses:?}"),
        other => panic!("{other:?}"),
    }
    let made = thread_with(&mut w, "gpt-6-sol", Some("codex-security")).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("codex-security"));
}
