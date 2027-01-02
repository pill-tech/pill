//! A model found at a sign-in's subscription or an API provider's list has
//! no harness names of its own. The accounts that serve it decide which
//! harnesses run it, as the gateway routes them (`harness_auth`): a sign-in
//! the harnesses whose auth it is (its provider's own, unless switched to an
//! API provider), an API provider the harnesses routed or linked to it where
//! no sign-in comes first. An API provider no harness runs on serves none.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
use std::collections::BTreeMap;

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

fn api_provider(name: &str, wire: pill_proto::api::ApiWire, harnesses: Option<&[&str]>, models: &[&str]) -> Command {
    Command::ApiProviderAdd(ApiProviderAdd {
        name: name.into(),
        preset: pill_proto::api::ApiPreset::Custom,
        label: None,
        base_url: Some("https://router.example".into()),
        wire: Some(wire),
        models: models.iter().map(|m| ((*m).to_owned(), String::new())).collect::<BTreeMap<_, _>>(),
        caps: BTreeMap::new(),
        harnesses: harnesses.map(|hs| hs.iter().map(|h| (*h).to_owned()).collect()),
        verify: false,
        credential: format!("keys/{name}"),
        key: None,
        secret_ref: None,
    })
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

fn every_harness(w: &mut World) {
    for harness in ["claude-code", "codex", "antigravity", "opencode"] {
        w.harness(harness);
    }
}

#[test]
fn a_sign_ins_model_runs_in_its_providers_harness_alone() {
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), sign_in("Claude", "claude", &["claude-sonnet"]));
    w.ok(w.member(), sign_in("Codex", "codex", &["gpt-6"]));
    w.ok(w.member(), sign_in("Antigravity", "google-antigravity", &["gemini-neon"]));
    for (model, harness) in [("claude-sonnet", "claude-code"), ("gpt-6", "codex"), ("gemini-neon", "antigravity")] {
        let row = w.store.find::<Model>(model).unwrap().unwrap();
        assert!(row.names.harnesses.is_empty(), "{model} is found, with no names of its own");
        // Named or not, the thread runs in the one harness its sign-in serves.
        let named = thread_with(&mut w, model, Some(harness)).unwrap_or_else(|e| panic!("{model} in {harness}: {e}"));
        assert_eq!(harness_of(&w, &named).as_deref(), Some(harness));
        let unnamed = thread_with(&mut w, model, None).unwrap_or_else(|e| panic!("{model}: {e}"));
        assert_eq!(harness_of(&w, &unnamed).as_deref(), Some(harness), "{model} decides its harness");
        // Another harness cannot run a sign-in's model, and is told which can.
        let other = if harness == "opencode" { "codex" } else { "opencode" };
        assert_eq!(
            thread_with(&mut w, model, Some(other)).unwrap_err(),
            Rejected::HarnessNeeded { model: model.into(), harnesses: vec![harness.into()] },
        );
    }
    // A role takes the same.
    let role = w.role("writing", |r| r.model = Some("claude-sonnet".into()));
    assert!(w.store.find::<Role>(role.as_str()).unwrap().is_some());
    let refused = w
        .hub(Command::RoleCreate(RoleCreate {
            harness: Some("codex".into()),
            ..role_named("reviewing", "claude-sonnet")
        }))
        .unwrap_err();
    assert_eq!(refused, Rejected::HarnessNeeded { model: "claude-sonnet".into(), harnesses: vec!["claude-code".into()] });
    w.hub(Command::RoleCreate(RoleCreate { harness: Some("claude-code".into()), ..role_named("reviewing", "claude-sonnet") })).unwrap();
}

#[test]
fn an_api_providers_model_runs_in_the_harnesses_it_is_linked_to() {
    let mut w = World::new();
    every_harness(&mut w);
    // A router linked to Claude Code and OpenCode.
    w.ok(w.member(), api_provider("router-one", pill_proto::api::ApiWire::Anthropic, Some(&["claude-code", "opencode"]), &["kimi"]));
    for harness in ["claude-code", "opencode"] {
        let made = thread_with(&mut w, "kimi", Some(harness)).unwrap_or_else(|e| panic!("{harness}: {e}"));
        assert_eq!(harness_of(&w, &made).as_deref(), Some(harness));
    }
    // Two could: one is named, and the candidates are given.
    assert_eq!(
        thread_with(&mut w, "kimi", None).unwrap_err(),
        Rejected::HarnessNeeded { model: "kimi".into(), harnesses: vec!["claude-code".into(), "opencode".into()] },
    );
    assert!(matches!(thread_with(&mut w, "kimi", Some("codex")).unwrap_err(), Rejected::HarnessNeeded { .. }));
    assert!(matches!(thread_with(&mut w, "kimi", Some("antigravity")).unwrap_err(), Rejected::HarnessNeeded { .. }));

    // A provider linked to no harness serves none until one runs on it:
    // nothing runs its model, and nothing would once added.
    w.ok(w.member(), api_provider("open", pill_proto::api::ApiWire::OpenaiCompatible, Some(&[]), &["qwen"]));
    assert_eq!(thread_with(&mut w, "qwen", None).unwrap_err(), Rejected::HarnessNeeded { model: "qwen".into(), harnesses: Vec::new() });
    assert!(matches!(thread_with(&mut w, "qwen", Some("codex")).unwrap_err(), Rejected::HarnessNeeded { .. }));
    // Codex routed to it: it runs there, and there alone, named or not.
    w.ok(w.member(), set_auth("codex", AuthMode::Api, Some("open")));
    let made = thread_with(&mut w, "qwen", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("codex"));
    assert!(matches!(thread_with(&mut w, "qwen", Some("opencode")).unwrap_err(), Rejected::HarnessNeeded { .. }));
    assert!(matches!(thread_with(&mut w, "qwen", Some("claude-code")).unwrap_err(), Rejected::HarnessNeeded { .. }));
}

fn set_auth(harness: &str, mode: AuthMode, provider: Option<&str>) -> Command {
    Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode, provider: provider.map(str::to_owned) })
}

/// Case A: a Claude sign-in and a router linked to Claude Code. Claude Code
/// runs on the sign-in (an account comes before a link), so the router's
/// model has no harness until Claude Code is routed to the router.
#[test]
fn a_harness_on_its_sign_in_does_not_run_a_linked_providers_model() {
    let mut w = World::new();
    w.harness("claude-code");
    w.harness("opencode");
    w.ok(w.member(), sign_in("Claude", "claude", &["claude-sonnet"]));
    w.ok(w.member(), api_provider("router-one", pill_proto::api::ApiWire::Anthropic, Some(&["claude-code"]), &["kimi"]));
    assert_eq!(thread_with(&mut w, "kimi", None).unwrap_err(), Rejected::HarnessNeeded { model: "kimi".into(), harnesses: Vec::new() });
    for harness in ["claude-code", "opencode"] {
        assert!(matches!(thread_with(&mut w, "kimi", Some(harness)).unwrap_err(), Rejected::HarnessNeeded { .. }), "{harness}");
    }
    // The sign-in's own model runs in Claude Code.
    let made = thread_with(&mut w, "claude-sonnet", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("claude-code"));

    // Case C: Claude Code switched to the router while the sign-in stays.
    // The router's model runs there; the sign-in's runs nowhere now.
    w.ok(w.member(), set_auth("claude-code", AuthMode::Api, Some("router-one")));
    let made = thread_with(&mut w, "kimi", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("claude-code"));
    assert_eq!(
        thread_with(&mut w, "claude-sonnet", None).unwrap_err(),
        Rejected::HarnessNeeded { model: "claude-sonnet".into(), harnesses: Vec::new() },
    );
    assert!(matches!(thread_with(&mut w, "claude-sonnet", Some("claude-code")).unwrap_err(), Rejected::HarnessNeeded { .. }));
    // The gateway agrees: the sign-in serves no harness, so it keeps no model up.
    let views = w.store.accounts().unwrap();
    let signed = views.iter().find(|v| v.name == "Claude").unwrap();
    assert!(signed.only_harnesses && signed.harnesses.is_empty(), "{:?}", signed.harnesses);
    let router = views.iter().find(|v| v.name == "router-one").unwrap();
    assert_eq!(router.harnesses, vec!["claude-code".to_owned()]);

    // Back on the account: as before.
    w.ok(w.member(), set_auth("claude-code", AuthMode::Account, None));
    let made = thread_with(&mut w, "claude-sonnet", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("claude-code"));
    assert!(matches!(thread_with(&mut w, "kimi", None).unwrap_err(), Rejected::HarnessNeeded { .. }));
}

/// A sign-in's model with only another harness added: no added harness
/// runs it, so none is chosen for it, named or not, and the member is told
/// which to add.
#[test]
fn a_sign_ins_model_is_not_given_a_harness_that_cannot_run_it() {
    let mut w = World::new();
    w.harness("opencode");
    w.ok(w.member(), sign_in("Claude", "claude", &["claude-sonnet"]));
    let needed = Rejected::HarnessNeeded { model: "claude-sonnet".into(), harnesses: vec!["claude-code".into()] };
    assert_eq!(thread_with(&mut w, "claude-sonnet", Some("opencode")).unwrap_err(), needed);
    assert_eq!(thread_with(&mut w, "claude-sonnet", None).unwrap_err(), needed);
    let refused = w.hub(Command::RoleCreate(role_named("writing", "claude-sonnet"))).unwrap_err();
    assert_eq!(refused, needed);
    let refused = w.hub(Command::RoleCreate(RoleCreate { harness: Some("opencode".into()), ..role_named("writing", "claude-sonnet") })).unwrap_err();
    assert_eq!(refused, needed);
    // Once Claude Code is added, it runs there.
    w.harness("claude-code");
    let made = thread_with(&mut w, "claude-sonnet", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("claude-code"));
}

#[test]
fn a_model_with_one_harness_that_fits_needs_none_named() {
    let mut w = World::new();
    w.harness("claude-code");
    w.harness("opencode");
    w.ok(w.member(), api_provider("only-claude", pill_proto::api::ApiWire::Anthropic, Some(&["claude-code"]), &["haiku"]));
    let made = thread_with(&mut w, "haiku", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("claude-code"));
}

#[test]
fn a_model_nothing_narrows_runs_in_any_added_harness() {
    let mut w = World::new();
    w.harness("claude-code");
    w.harness("codex");
    w.harness("opencode");
    // No names, no accounts: any added harness with something to run on may
    // be named. OpenCode, an account harness, runs on the sign-in its node
    // keeps, as Codex does.
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd { name: "bare".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }),
    );
    for harness in ["claude-code", "codex", "opencode"] {
        let made = thread_with(&mut w, "bare", Some(harness)).unwrap_or_else(|e| panic!("{harness}: {e}"));
        assert_eq!(harness_of(&w, &made).as_deref(), Some(harness));
    }
    // One not added is still refused.
    assert!(matches!(thread_with(&mut w, "bare", Some("pi")).unwrap_err(), Rejected::Invalid { .. }));
}

#[test]
fn a_harness_given_names_still_decides() {
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), sign_in("Claude", "claude", &[]));
    // Named for Codex alone (on its node's sign-in), though a Claude sign-in
    // serves it: the names decide.
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "named".into(),
            names: ModelNames { harnesses: vec![HarnessName { harness: "codex".into(), name: "x".into() }], providers: Vec::new() },
            efforts: Vec::new(),
            accounts: vec!["Claude".into()],
        }),
    );
    let made = thread_with(&mut w, "named", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("codex"));
    assert_eq!(
        thread_with(&mut w, "named", Some("claude-code")).unwrap_err(),
        Rejected::HarnessNeeded { model: "named".into(), harnesses: vec!["codex".into()] },
    );
}

fn model_named(w: &mut World, name: &str, harnesses: &[&str]) {
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: name.into(),
            names: ModelNames {
                harnesses: harnesses.iter().map(|h| HarnessName { harness: (*h).into(), name: name.into() }).collect(),
                providers: Vec::new(),
            },
            efforts: Vec::new(),
            accounts: Vec::new(),
        }),
    );
}

/// A harness put on one API provider runs that provider's models and no
/// others: not another provider's, not one it has a name for, not one no
/// account serves. The gateway would send each of its turns to that
/// provider alone, which has none of them.
#[test]
fn a_harness_on_one_api_provider_runs_that_providers_models_alone() {
    let mut w = World::new();
    every_harness(&mut w);
    w.harness("pi");
    w.ok(w.member(), api_provider("lyber", pill_proto::api::ApiWire::Anthropic, Some(&[]), &["lyber-large", "shared"]));
    w.ok(w.member(), api_provider("zen", pill_proto::api::ApiWire::Anthropic, Some(&["claude-code"]), &["zen-small", "shared"]));
    w.ok(w.member(), api_provider("router-gemini", pill_proto::api::ApiWire::Gemini, Some(&[]), &["router/gemini-pro-high"]));
    w.ok(w.member(), sign_in("Antigravity", "google-antigravity", &["gemini-signed-in"]));
    model_named(&mut w, "opencode-own", &["opencode"]);
    model_named(&mut w, "antigravity-own", &["antigravity"]);
    model_named(&mut w, "pi-own", &["pi"]);
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd { name: "bare".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }),
    );

    // Before: Pi, with no provider at all, runs nothing (it runs on an API
    // provider alone), not even the model it has a name for. OpenCode, an
    // account harness, runs the one it has a name for on its node's sign-in.
    assert!(thread_with(&mut w, "pi-own", Some("pi")).is_err());
    assert!(thread_with(&mut w, "bare", Some("pi")).is_err());
    let made = thread_with(&mut w, "opencode-own", Some("opencode")).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("opencode"));

    w.ok(w.member(), set_auth("opencode", AuthMode::Api, Some("lyber")));
    w.ok(w.member(), set_auth("antigravity", AuthMode::Api, Some("router-gemini")));
    w.ok(w.member(), set_auth("pi", AuthMode::Api, Some("zen")));

    // OpenCode on lyber: lyber's models, named or not.
    for model in ["lyber-large", "shared"] {
        let made = thread_with(&mut w, model, Some("opencode")).unwrap_or_else(|e| panic!("{model}: {e}"));
        assert_eq!(harness_of(&w, &made).as_deref(), Some("opencode"));
    }
    let made = thread_with(&mut w, "lyber-large", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("opencode"));
    // Not zen's, not the one it has a name for, not the bare one.
    for model in ["zen-small", "opencode-own", "bare"] {
        assert!(thread_with(&mut w, model, Some("opencode")).is_err(), "{model} runs in OpenCode on lyber");
    }
    assert_eq!(
        thread_with(&mut w, "opencode-own", None).unwrap_err(),
        Rejected::HarnessNeeded { model: "opencode-own".into(), harnesses: Vec::new() },
    );

    // Antigravity on router-gemini: the router's model, not its own
    // sign-in's, not one it has a name for.
    let made = thread_with(&mut w, "router/gemini-pro-high", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("antigravity"));
    for model in ["gemini-signed-in", "antigravity-own", "bare"] {
        assert!(thread_with(&mut w, model, Some("antigravity")).is_err(), "{model} runs in Antigravity on the router");
    }

    // Pi on zen: zen's two, shared with Claude Code (linked to zen too).
    let made = thread_with(&mut w, "zen-small", Some("pi")).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("pi"));
    thread_with(&mut w, "shared", Some("pi")).unwrap();
    for model in ["pi-own", "lyber-large", "bare"] {
        assert!(thread_with(&mut w, model, Some("pi")).is_err(), "{model} runs in Pi on zen");
    }

    // The bare model still runs where no API provider is in the way.
    {
        let harness = "codex";
        thread_with(&mut w, "bare", Some(harness)).unwrap_or_else(|e| panic!("{harness}: {e}"));
    }

    // A role agrees.
    let refused = w
        .hub(Command::RoleCreate(RoleCreate { harness: Some("opencode".into()), ..role_named("writing", "opencode-own") }))
        .unwrap_err();
    assert!(matches!(refused, Rejected::HarnessNeeded { .. }), "{refused:?}");
    w.hub(Command::RoleCreate(RoleCreate { harness: Some("opencode".into()), ..role_named("writing", "lyber-large") })).unwrap();

    // Its provider gone, Pi stays on API with none it can run on: it runs
    // nothing, as the gateway would refuse its turns.
    w.ok(w.member(), Command::AccountRemove(OnAccount { account: "zen".into() }));
    assert_eq!(
        thread_with(&mut w, "pi-own", None).unwrap_err(),
        Rejected::HarnessNeeded { model: "pi-own".into(), harnesses: Vec::new() },
    );
    assert!(thread_with(&mut w, "bare", Some("pi")).is_err());
}

/// A switched-off account serves nothing, a harness whose account or
/// provider is switched off runs nothing, and a model that is off runs
/// nowhere: the hub refuses what the picker no longer shows, and never by
/// suggesting the harness that is switched off.
#[test]
fn what_is_switched_off_runs_nowhere() {
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), sign_in("Claude", "claude", &["claude-sonnet"]));
    w.ok(w.member(), api_provider("router-one", pill_proto::api::ApiWire::Anthropic, Some(&["opencode"]), &["kimi", "glm"]));
    thread_with(&mut w, "kimi", Some("opencode")).unwrap();
    thread_with(&mut w, "claude-sonnet", None).unwrap();

    // The provider switched off: OpenCode runs nothing, and its models run nowhere.
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "router-one".into() }));
    runs_nowhere(&mut w, "kimi", Some("opencode"));
    runs_nowhere(&mut w, "kimi", None);
    // Back on: as before.
    w.ok(w.member(), Command::AccountTurnOn(OnAccount { account: "router-one".into() }));
    thread_with(&mut w, "kimi", Some("opencode")).unwrap();

    // The sign-in switched off: Claude Code has nothing to run on.
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "Claude".into() }));
    runs_nowhere(&mut w, "claude-sonnet", Some("claude-code"));
    runs_nowhere(&mut w, "claude-sonnet", None);
    w.ok(w.member(), Command::AccountTurnOn(OnAccount { account: "Claude".into() }));
    thread_with(&mut w, "claude-sonnet", Some("claude-code")).unwrap();

    // A model switched off at its only account: off, and run nowhere.
    w.ok(w.member(), Command::AccountSetModel(AccountSetModel { account: "router-one".into(), model: "glm".into(), id: None, enabled: Some(false), caps: None, display_name: None }));
    assert_eq!(w.store.find::<Model>("glm").unwrap().unwrap().state, ModelState::Off);
    runs_nowhere(&mut w, "glm", Some("opencode"));
    runs_nowhere(&mut w, "glm", None);

    // A model of a harness that keeps its own sign-in (one a member added)
    // is served by no account, and runs there all the same.
    w.ok(w.member(), Command::HarnessAdd(HarnessAdd { name: "my-agent".into(), icon: None, version: "1".into(), from: "its maker".into(), settings: Default::default(), available: false }));
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "mine".into(), names: ModelNames { harnesses: vec![HarnessName { harness: "my-agent".into(), name: "mine-large".into() }], providers: Vec::new() }, efforts: Vec::new(), accounts: Vec::new() }));
    assert_eq!(w.store.find::<Model>("mine").unwrap().unwrap().state, ModelState::Off);
    thread_with(&mut w, "mine", Some("my-agent")).unwrap();
    assert!(thread_with(&mut w, "mine", Some("claude-code")).is_err());
}

/// `model` is refused with no harness to choose, and in words that do not
/// ask for one.
fn runs_nowhere(w: &mut World, model: &str, harness: Option<&str>) {
    let refused = thread_with(w, model, harness).unwrap_err();
    assert_eq!(refused, Rejected::HarnessNeeded { model: model.into(), harnesses: Vec::new() }, "{model} in {harness:?}");
    let said = refused.to_string();
    assert!(said.starts_with(&format!("no harness runs `{model}` now")), "{said}");
}

/// The demo's workspace (`demo/seed.mjs`): GPT-6 Sol, named for Codex alone,
/// is served by a key account that is on and by the provider Codex and
/// OpenCode run on. That provider switched off, Codex has nothing to run on:
/// the refusal names neither it, which was named already, nor OpenCode, which
/// the model has no name for.
#[test]
fn a_model_whose_harness_is_on_a_switched_off_provider_suggests_no_harness() {
    let mut w = World::new();
    w.harness("codex");
    let sol = "GPT-6 Sol";
    // Its name is not an id, so the provider says which of its models it is.
    let serves_sol = |name: &str, harnesses: &[&str]| {
        let Command::ApiProviderAdd(add) = api_provider(name, pill_proto::api::ApiWire::OpenaiCompatible, Some(harnesses), &[]) else { unreachable!() };
        Command::ApiProviderAdd(ApiProviderAdd { models: BTreeMap::from([(sol.to_owned(), "openai/gpt-6-sol".to_owned())]), ..add })
    };
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: sol.into(),
            names: ModelNames { harnesses: vec![HarnessName { harness: "codex".into(), name: sol.into() }], providers: Vec::new() },
            efforts: Vec::new(),
            accounts: Vec::new(),
        }),
    );
    w.ok(w.member(), serves_sol("OpenRouter", &["codex", "opencode"]));
    let Command::AccountAdd(openai) = sign_in("OpenAI", "openai", &[sol]) else { unreachable!() };
    w.ok(w.member(), Command::AccountAdd(AccountAdd { kind: AccountKind::Key, plan: String::new(), format: "openai".into(), credential: "keys/OpenAI".into(), ..openai }));
    thread_with(&mut w, sol, Some("codex")).unwrap();

    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "OpenRouter".into() }));
    let row = w.store.find::<Model>(sol).unwrap().unwrap();
    assert_ne!(row.state, ModelState::Off, "OpenAI, still on, serves it");
    runs_nowhere(&mut w, sol, Some("codex"));
    runs_nowhere(&mut w, sol, None);
    // Nor OpenCode once it is on a provider that is on and serves it: the
    // model's names leave it out, so adding it would not help.
    w.ok(w.member(), serves_sol("router-on", &["opencode"]));
    runs_nowhere(&mut w, sol, Some("codex"));

    w.ok(w.member(), Command::AccountTurnOn(OnAccount { account: "OpenRouter".into() }));
    let made = thread_with(&mut w, sol, Some("codex")).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("codex"));
}

/// A found model on two providers, the one OpenCode runs on switched off and
/// the other on: the harness to add is the one the live provider serves,
/// never the one left on the switched-off provider.
#[test]
fn a_harness_on_a_switched_off_provider_is_not_suggested_to_add() {
    let mut w = World::new();
    w.harness("codex");
    w.ok(w.member(), api_provider("router-off", pill_proto::api::ApiWire::Anthropic, Some(&["opencode"]), &["kimi"]));
    w.ok(w.member(), api_provider("router-on", pill_proto::api::ApiWire::Anthropic, Some(&["claude-code"]), &["kimi"]));
    let needed = |harnesses: &[&str]| Rejected::HarnessNeeded { model: "kimi".into(), harnesses: harnesses.iter().map(|h| (*h).to_owned()).collect() };
    assert_eq!(thread_with(&mut w, "kimi", Some("codex")).unwrap_err(), needed(&["claude-code", "opencode"]));
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "router-off".into() }));
    assert_eq!(thread_with(&mut w, "kimi", Some("codex")).unwrap_err(), needed(&["claude-code"]));
}

/// A model added by hand, with no names and no accounts, and harnesses whose
/// sign-ins have listed nothing yet: one switched off is never the one to
/// add, while one merely not set up still is.
#[test]
fn a_harness_on_a_switched_off_sign_in_is_not_suggested_to_add() {
    let mut w = World::new();
    w.harness("codex");
    w.ok(w.member(), sign_in("Codex", "codex", &[]));
    w.ok(w.member(), sign_in("Claude", "claude", &[]));
    model_named(&mut w, "bare", &[]);
    let suggested = |w: &mut World| match thread_with(w, "bare", Some("codex")).unwrap_err() {
        Rejected::HarnessNeeded { harnesses, .. } => harnesses,
        other => panic!("{other}"),
    };
    thread_with(&mut w, "bare", Some("codex")).unwrap();

    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "Codex".into() }));
    let codex_off = suggested(&mut w);
    assert!(!codex_off.iter().any(|h| h == "codex"), "Codex's sign-in is off: {codex_off:?}");
    for harness in ["claude-code", "opencode"] {
        assert!(codex_off.iter().any(|h| h == harness), "{harness} is on, or only not set up: {codex_off:?}");
    }
    // Claude Code's goes too once its sign-in is off, and nothing else does.
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "Claude".into() }));
    let both_off = suggested(&mut w);
    assert_eq!(both_off, codex_off.iter().filter(|h| *h != "claude-code").cloned().collect::<Vec<_>>());

    w.ok(w.member(), Command::AccountTurnOn(OnAccount { account: "Codex".into() }));
    let made = thread_with(&mut w, "bare", Some("codex")).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("codex"));
}

/// OpenCode on its own account and the API provider `router`, at once.
fn opencode_on_account_and_router(w: &mut World) {
    w.ok(w.member(), api_provider("router", pill_proto::api::ApiWire::OpenaiCompatible, Some(&["opencode"]), &["kimi"]));
    w.ok(
        w.member(),
        Command::HarnessSetSources(HarnessSetSources { harness: "opencode".into(), account: true, pill_router: false, providers: vec!["router".into()] }),
    );
}

/// OpenCode on its own account and a router is suggested for a model only
/// where a source that is on serves it: the router for what it serves, and
/// the account, on or not set up yet, for a model no account knows.
#[test]
fn a_harness_on_several_sources_is_suggested_only_where_one_that_is_on_serves_the_model() {
    let mut w = World::new();
    w.harness("codex");
    w.ok(w.member(), sign_in("Codex", "codex", &[]));
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "Codex".into() }));
    model_named(&mut w, "bare", &[]);
    opencode_on_account_and_router(&mut w);
    let suggested = |w: &mut World, model: &str| match thread_with(w, model, Some("codex")).unwrap_err() {
        Rejected::HarnessNeeded { harnesses, .. } => harnesses.iter().any(|h| h == "opencode"),
        other => panic!("{other}"),
    };
    assert!(suggested(&mut w, "bare"), "its account is only not set up yet");
    w.ok(w.member(), sign_in("OpenCode", "opencode", &[]));
    assert!(suggested(&mut w, "bare"), "its account is on");

    // The account off: the router, still on, serves `kimi` and not `bare`.
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "OpenCode".into() }));
    assert!(suggested(&mut w, "kimi"), "its router is on and serves it");
    assert!(!suggested(&mut w, "bare"), "its router is on but does not serve it");

    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "router".into() }));
    for model in ["kimi", "bare"] {
        assert!(!suggested(&mut w, model), "both its sources are off: {model}");
    }
    w.ok(w.member(), Command::AccountTurnOn(OnAccount { account: "OpenCode".into() }));
    assert!(suggested(&mut w, "bare"), "its account is on again");
}

/// A thread is refused where its turn would resolve to a source switched
/// off, though another of the harness's sources, which does not serve the
/// model, is on: its own account, or an API provider.
#[test]
fn a_harness_on_several_sources_never_runs_a_model_on_one_switched_off() {
    use pill_proto::api::EffectiveAuth;
    let mut w = World::new();
    w.harness("opencode");
    w.ok(w.member(), sign_in("OpenCode", "opencode", &[]));
    opencode_on_account_and_router(&mut w);
    // One with no harness names, and one named for OpenCode.
    model_named(&mut w, "bare", &[]);
    model_named(&mut w, "named", &["opencode"]);
    let resolves = |w: &World, model: &str| {
        let ws = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
        pill_proto::api::resolve_turn_auth("opencode", Some(model), None, &ws.routing, &w.store.all::<Account>().unwrap(), ws.pill_router.as_ref())
    };
    let refused = |w: &mut World, model: &str| match thread_with(w, model, Some("opencode")) {
        Err(Rejected::HarnessNeeded { harnesses, .. }) => assert!(!harnesses.iter().any(|h| h == "opencode"), "{model}: {harnesses:?}"),
        other => panic!("{model} is not refused: {other:?}"),
    };
    for model in ["bare", "named"] {
        thread_with(&mut w, model, Some("opencode")).unwrap_or_else(|e| panic!("{model}: {e}"));
    }

    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "OpenCode".into() }));
    for model in ["bare", "named"] {
        assert_eq!(resolves(&w, model), EffectiveAuth::Account { account: Some("OpenCode".into()) }, "{model}: the account switched off");
        refused(&mut w, model);
    }
    // What the router serves runs on it all the same.
    assert_eq!(resolves(&w, "kimi"), EffectiveAuth::Api { provider: Some("router".into()) });
    let made = thread_with(&mut w, "kimi", Some("opencode")).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("opencode"));

    // A provider switched off, its model served besides by one OpenCode is
    // not on.
    let serves_named = |name: &str, harnesses: &[&str]| api_provider(name, pill_proto::api::ApiWire::OpenaiCompatible, Some(harnesses), &["named"]);
    w.ok(w.member(), serves_named("router-off", &["opencode"]));
    w.ok(w.member(), serves_named("elsewhere", &[]));
    w.ok(
        w.member(),
        Command::HarnessSetSources(HarnessSetSources { harness: "opencode".into(), account: false, pill_router: false, providers: vec!["router".into(), "router-off".into()] }),
    );
    thread_with(&mut w, "named", Some("opencode")).unwrap();
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "router-off".into() }));
    assert_eq!(resolves(&w, "named"), EffectiveAuth::Api { provider: Some("router-off".into()) });
    refused(&mut w, "named");
}

fn role_named(name: &str, model: &str) -> RoleCreate {
    RoleCreate {
        stuck_if_silent: None,
        id: None,
        scope: Scope::Workspace,
        name: name.into(),
        model: Some(model.into()),
        harness: None,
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
    }
}

fn set_model(role: &RoleId, model: &str) -> Command {
    Command::RoleUpdate(RoleUpdate {
        role: role.clone(),
        name: None,
        model: Some(model.into()),
        harness: None,
        effort: None,
        fallbacks: None,
        picks_up: None,
        may_decide: None,
        may_use: None,
        drafts_outward: None,
        auto_dispatch: None,
        reads_only: None,
        asks_first: None,
        at_once: None,
        compact: None,
        text: None,
        stuck_if_silent: None,
        clear: Vec::new(),
        target: None,
        context_window: None,
        auto_compact_cold_over: None,
        auto_rotate_over: None,
        prompt_cache_ttl: None,
        speed: None,
        source: None,
    })
}

/// A built-in role's job (Naming, Memory, Summary) asks its model's account
/// directly through the gateway, not inside a harness: it may take a model
/// served only by an API key no harness runs on. A role that runs threads
/// still needs a harness that runs it.
#[test]
fn a_built_in_role_takes_a_model_on_a_key_no_harness_runs_on() {
    let mut w = World::new();
    w.harness("codex");
    w.ok(w.member(), api_provider("open", pill_proto::api::ApiWire::OpenaiCompatible, Some(&[]), &["qwen"]));
    let naming = w
        .store
        .all::<Role>()
        .unwrap()
        .into_iter()
        .find(|r| r.built_in == Some(SystemJob::Titles))
        .expect("the workspace has its naming role");
    w.ok(w.member(), set_model(&naming.id, "qwen"));
    let row = w.store.find::<Role>(naming.id.as_str()).unwrap().unwrap();
    assert_eq!(row.model.as_deref(), Some("qwen"));

    let writing = w.role("writing", |_| {});
    let refused = w.refused(w.member(), set_model(&writing, "qwen"));
    assert!(matches!(&refused, Rejected::HarnessNeeded { model, .. } if model == "qwen"), "{refused:?}");
    let row = w.store.find::<Role>(writing.as_str()).unwrap().unwrap();
    assert_ne!(row.model.as_deref(), Some("qwen"));
}

fn tag(model: &str, harness: Option<&str>) -> TurnMention {
    TurnMention::Model { model: model.into(), harness: harness.map(Into::into), effort: None, label: None }
}

/// A model tag in a message stands for a model some added harness runs. A
/// model served only by an API key no harness runs on is refused, whether
/// the tag names a harness or not, and the refusal says why.
#[test]
fn a_model_tag_on_a_model_no_added_harness_runs_is_refused() {
    let mut w = World::new();
    w.harness("codex");
    w.ok(w.member(), api_provider("open", pill_proto::api::ApiWire::OpenaiCompatible, Some(&[]), &["qwen"]));
    let home = w.thread(None, "Errands");
    let say = |mentions: Vec<TurnMention>| Command::ThreadSend(ThreadText { thread: home.clone(), text: "@qwen".into(), mentions, execution_target: None, draft: None });

    let refused = w.refused(w.member(), say(vec![tag("qwen", None)]));
    assert!(refused.to_string().contains("no added harness runs the model qwen"), "{refused}");
    let refused = w.refused(w.member(), say(vec![tag("qwen", Some("codex"))]));
    assert!(refused.to_string().contains("the harness codex does not run the model qwen"), "{refused}");

    // Codex routed to it: the tag stands, named or not.
    w.ok(w.member(), set_auth("codex", AuthMode::Api, Some("open")));
    w.ok(w.member(), say(vec![tag("qwen", None)]));
    w.ok(w.member(), say(vec![tag("qwen", Some("codex"))]));
}

/// A model an API provider is given to serve is offered its family's
/// efforts (Claude's `low` to `max`, GPT-5/6's and Codex's `low` to
/// `xhigh`) when its row names none: on `api_provider.add`, `update` and
/// `set_model` alike. An id that names its effort gets none, and efforts
/// already set are never changed.
#[test]
fn an_api_providers_new_models_are_offered_their_familys_efforts_and_set_ones_stay() {
    let mut w = World::new();
    let efforts = |w: &World, model: &str| w.store.find::<Model>(model).unwrap().unwrap().efforts;
    let claude = ["low", "medium", "high", "xhigh", "max"];
    let gpt = ["low", "medium", "high", "xhigh"];
    // A model the member already gave efforts of their own.
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "sonnet".into(), names: ModelNames::default(), efforts: vec!["high".into()], accounts: Vec::new() }));
    let mut add = api_provider("router", pill_proto::api::ApiWire::Anthropic, Some(&["claude-code"]), &["claude-opus-5-5", "sonnet", "kimi-k2"]);
    if let Command::ApiProviderAdd(add) = &mut add {
        add.models.insert("sonnet".into(), "anthropic/claude-sonnet-5.5".into());
    }
    w.ok(w.member(), add);
    assert_eq!(efforts(&w, "claude-opus-5-5"), claude);
    assert_eq!(efforts(&w, "sonnet"), ["high"], "the member's own stay");
    assert!(efforts(&w, "kimi-k2").is_empty(), "no family known");

    // update: the models it did not serve before.
    let mut models: BTreeMap<String, String> = w.store.find::<Account>("router").unwrap().unwrap().models;
    models.insert("gpt-6-sol".into(), String::new());
    models.insert("neon".into(), "router/gemini-pro-high".into());
    models.insert("opus-high".into(), "claude-opus-5-5-high".into());
    w.ok(w.member(), Command::ApiProviderUpdate(ApiProviderUpdate { name: "router".into(), models: Some(models), ..Default::default() }));
    assert_eq!(efforts(&w, "gpt-6-sol"), gpt);
    assert!(efforts(&w, "neon").is_empty() && efforts(&w, "opus-high").is_empty(), "an id that names its effort gets none");

    // set_model: one added by hand, by its id there.
    w.ok(w.member(), Command::ApiProviderSetModel(ApiProviderSetModel { name: "router".into(), model: "codex-big".into(), id: "gpt-5.1-codex-max".into(), caps: None }));
    assert_eq!(efforts(&w, "codex-big"), gpt);

    // Efforts the member sets later stay as they are, whatever the provider is told after.
    w.ok(w.member(), Command::ModelUpdate(ModelUpdate { model: "claude-opus-5-5".into(), names: None, efforts: Some(vec!["max".into()]), accounts: None }));
    w.ok(w.member(), Command::ApiProviderSetModel(ApiProviderSetModel { name: "router".into(), model: "claude-opus-5-5".into(), id: "claude-opus-5-5".into(), caps: None }));
    assert_eq!(efforts(&w, "claude-opus-5-5"), ["max"]);
    // And a second provider serving a model with efforts already: unchanged.
    w.ok(w.member(), api_provider("other", pill_proto::api::ApiWire::Anthropic, Some(&["claude-code"]), &["claude-opus-5-5", "kimi-k2"]));
    assert_eq!(efforts(&w, "claude-opus-5-5"), ["max"]);
    assert!(efforts(&w, "kimi-k2").is_empty());
}

/// How long a model's switch takes the record on a provider that lists as
/// many as a catalog holds, 199 of them on and two harnesses beside: read
/// with `--no-capture`. Bounded far above what it takes, so only a switch
/// that has come to depend on something it should not fails here.
#[test]
fn a_models_switch_on_a_400_model_provider_is_quick() {
    let mut w = World::new();
    every_harness(&mut w);
    let on: Vec<String> = (0..199).map(|n| format!("model-{n:03}")).collect();
    w.ok(w.member(), api_provider("Big", pill_proto::api::ApiWire::OpenaiCompatible, Some(&["opencode"]), &on.iter().map(String::as_str).collect::<Vec<_>>()));
    let found = (0..400).map(|n| FoundModel { name: format!("model-{n:03}"), id: format!("model-{n:03}"), context_window: Some(200_000), supports_tools: Some(true), ..Default::default() }).collect();
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "Big".into(), models: found, error: None, hidden: Vec::new() })).unwrap();
    assert_eq!(w.store.find::<Account>("Big").unwrap().unwrap().catalog.models.len(), 400);
    let mut took: Vec<std::time::Duration> = (0..40)
        .map(|n| {
            let set: Command = serde_json::from_value(serde_json::json!({ "name": "account.set_model", "args": { "account": "Big", "model": "model-399", "enabled": n % 2 == 0 } })).unwrap();
            let start = std::time::Instant::now();
            w.ok(w.member(), set);
            start.elapsed()
        })
        .collect();
    took.sort();
    eprintln!("account.set_model on 400 models: median {:?}, slowest {:?}", took[20], took[39]);
    assert!(took[20] < std::time::Duration::from_secs(2), "{:?}", took[20]);
}

fn account(w: &World, name: &str) -> Account {
    w.store.find::<Account>(name).unwrap().unwrap()
}

/// A provider's list told to the record.
fn lists(w: &mut World, name: &str, models: &[FoundModel]) {
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: name.into(), models: models.to_vec(), error: None, hidden: Vec::new() })).unwrap();
}

fn listing(n: usize) -> Vec<FoundModel> {
    (0..n).map(|n| format!("model-{n:04}")).map(|name| FoundModel { id: name.clone(), name, context_window: Some(200_000), supports_tools: Some(true), ..Default::default() }).collect()
}

fn account_set(name: &str, model: &str, enabled: bool) -> Command {
    Command::AccountSetModel(AccountSetModel { account: name.into(), model: model.into(), id: None, enabled: Some(enabled), caps: None, display_name: None })
}

fn harness_set(harness: &str, models: &[&str]) -> Command {
    Command::HarnessSetModels(HarnessSetModels { harness: harness.into(), source: None, models: models.iter().map(|m| ((*m).to_owned(), Some(true))).collect() })
}

/// A provider that lists more models than may be named by hand (OpenRouter's
/// 491): each is kept, the last ones too, and one turned on for a harness is
/// saved wherever the list has it.
#[test]
fn a_model_far_down_a_long_list_is_kept_and_saved() {
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), api_provider("Router", pill_proto::api::ApiWire::OpenaiCompatible, Some(&["opencode"]), &[]));
    let mut found = listing(491);
    for (at, id) in [(10, "deepseek/deepseek-v3.2"), (450, "openai/gpt-4.1-mini")] {
        found[at] = FoundModel { name: id.into(), id: id.into(), ..Default::default() };
    }
    lists(&mut w, "Router", &found);
    let row = account(&w, "Router");
    assert_eq!((row.catalog.models.len(), row.catalog.discovered_count()), (491, 491));
    let discovery = row.catalog.discovery.as_ref().unwrap();
    assert_eq!((discovery.ok, discovery.found, discovery.total), (true, 491, None));
    assert!(row.models.is_empty(), "offered, off");

    // As Add models saves them: each said to the provider first (off for every harness), then on for the harness.
    let both = ["openai/gpt-4.1-mini", "deepseek/deepseek-v3.2"];
    w.send(w.member(), account_set("Router", both[0], false)).unwrap();
    w.ok(w.member(), harness_set("opencode", &both));
    assert_eq!(account(&w, "Router").models.keys().map(String::as_str).collect::<Vec<_>>(), ["deepseek/deepseek-v3.2", "openai/gpt-4.1-mini"]);
    for model in both {
        let made = thread_with(&mut w, model, Some("opencode")).unwrap_or_else(|e| panic!("{model}: {e}"));
        assert_eq!(harness_of(&w, &made).as_deref(), Some("opencode"));
    }
}

/// A provider that lists more than a catalog keeps: how many it listed is
/// said, and what it lists never takes the place of a model named by hand,
/// however that is added, nor drops one at the next look.
#[test]
fn a_provider_past_the_bound_still_takes_models_named_by_hand() {
    use pill_proto::catalog::{CATALOG_MOST, DISCOVERED_MOST};
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), api_provider("Huge", pill_proto::api::ApiWire::OpenaiCompatible, Some(&["opencode"]), &[]));
    let found = listing(DISCOVERED_MOST + 150);
    lists(&mut w, "Huge", &found);
    let said = |w: &World| {
        let catalog = account(w, "Huge").catalog;
        let discovery = catalog.discovery.clone().unwrap();
        (catalog.discovered_count(), catalog.custom_count(), discovery.found, discovery.total)
    };
    let (most, listed) = (DISCOVERED_MOST as u32, DISCOVERED_MOST as u32 + 150);
    assert_eq!(said(&w), (DISCOVERED_MOST, 0, most, Some(listed)));

    // Add models: one named by hand and one listed, both on for the harness.
    w.ok(w.member(), account_set("Huge", "custom/my-model-v2", false));
    w.ok(w.member(), harness_set("opencode", &["custom/my-model-v2", "model-0010"]));
    let models = account(&w, "Huge").models;
    assert!(models.contains_key("custom/my-model-v2") && models.contains_key("model-0010"), "{models:?}");
    // The provider's own Add a model, either way it is asked.
    w.ok(w.member(), account_set("Huge", "custom/direct-model", true));
    w.ok(w.member(), Command::ApiProviderSetModel(ApiProviderSetModel { name: "Huge".into(), model: "custom/api-model".into(), id: String::new(), caps: None }));
    // The model's own row naming the provider.
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "unlisted".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }));
    w.ok(w.member(), Command::ModelUpdate(ModelUpdate { model: "unlisted".into(), names: None, efforts: None, accounts: Some(vec!["Huge".into()]) }));
    // One it lists past the bound, named by hand: enriched by the next look.
    let past = format!("model-{:04}", DISCOVERED_MOST + 100);
    w.ok(w.member(), account_set("Huge", &past, true));
    let on = ["custom/api-model", "custom/direct-model", "custom/my-model-v2", "model-0010", past.as_str(), "unlisted"];
    assert_eq!(account(&w, "Huge").models.keys().map(String::as_str).collect::<Vec<_>>(), on);

    // Looked at again: all still there, and on.
    lists(&mut w, "Huge", &found);
    assert_eq!(said(&w), (DISCOVERED_MOST, 5, most + 1, Some(listed)), "the one named by hand that it lists is taken too");
    let row = account(&w, "Huge");
    assert_eq!(row.models.keys().map(String::as_str).collect::<Vec<_>>(), on);
    assert_eq!((row.catalog.models[&past].source, row.catalog.models[&past].caps.context_window), (pill_proto::catalog::ModelSource::Custom, Some(200_000)));

    // As many named by hand as there may be, beside all it lists; not one more, whichever way.
    for n in 5..CATALOG_MOST {
        w.ok(w.member(), account_set("Huge", &format!("by-hand-{n:03}"), false));
    }
    assert_eq!((said(&w).0, said(&w).1), (DISCOVERED_MOST, CATALOG_MOST));
    let why = Rejected::Invalid { reason: "an account has at most 400 custom models".into() };
    assert_eq!(w.refused(w.member(), account_set("Huge", "one-more", false)), why);
    assert_eq!(w.refused(w.member(), Command::ApiProviderSetModel(ApiProviderSetModel { name: "Huge".into(), model: "one-more".into(), id: String::new(), caps: None })), why);
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "one-more".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }));
    w.ok(w.member(), Command::ModelUpdate(ModelUpdate { model: "one-more".into(), names: None, efforts: None, accounts: Some(vec!["Huge".into()]) }));
    assert!(!account(&w, "Huge").catalog.models.contains_key("one-more"));
    // One it has, listed or named by hand, is still changed.
    w.ok(w.member(), account_set("Huge", "model-0011", true));
    w.ok(w.member(), account_set("Huge", "by-hand-005", true));
}

/// The provider's `models` set, as `api_provider.update` or, the same,
/// `account.update`.
fn models_set(name: &str, models: &[&str]) -> [Command; 2] {
    let models: BTreeMap<String, String> = models.iter().map(|m| ((*m).to_owned(), String::new())).collect();
    [
        Command::ApiProviderUpdate(ApiProviderUpdate { name: name.into(), label: None, base_url: None, wire: None, models: Some(models.clone()), harnesses: None, verify: false, credential: None, key: None, secret_ref: None }),
        Command::AccountUpdate(AccountUpdate { account: name.into(), plan: None, format: None, address: None, credential: None, models: Some(models), billed_by_use: None }),
    ]
}

/// A provider's own list of models naming one more by hand than there may
/// be is refused, and nothing changes; so is one put in the place of a model
/// a harness turned on for itself, which stays.
#[test]
fn a_providers_models_never_name_more_by_hand_than_there_may_be() {
    use pill_proto::catalog::CATALOG_MOST;
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), api_provider("Router", pill_proto::api::ApiWire::OpenaiCompatible, Some(&["opencode"]), &[]));
    for n in 0..CATALOG_MOST {
        w.ok(w.member(), account_set("Router", &format!("by-hand-{n:03}"), false));
    }
    let too_many = Rejected::Invalid { reason: "an account has at most 400 custom models".into() };
    let was = account(&w, "Router");
    assert_eq!((was.catalog.custom_count(), was.models.len()), (CATALOG_MOST, 0));
    for set in models_set("Router", &["one-more"]) {
        assert_eq!(w.refused(w.member(), set), too_many);
        assert_eq!(account(&w, "Router"), was);
    }

    // On for every harness, and for OpenCode by its own choice.
    w.ok(w.member(), account_set("Router", "by-hand-000", true));
    w.ok(w.member(), harness_set("opencode", &["by-hand-000"]));
    let chosen = |w: &World| w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().routing.harness_models["opencode"].values().any(|models| models.get("by-hand-000") == Some(&true));
    assert!(chosen(&w));
    let was = account(&w, "Router");
    assert!(was.catalog.models["by-hand-000"].enabled);
    for set in models_set("Router", &["one-more"]) {
        assert_eq!(w.refused(w.member(), set), too_many, "OpenCode's keeps its place");
        assert_eq!(account(&w, "Router"), was);
    }

    // Room for one: it is added, and OpenCode's stays, off for the rest.
    w.ok(w.member(), Command::AccountRemoveModel(AccountRemoveModel { account: "Router".into(), model: "by-hand-001".into() }));
    let [set, _] = models_set("Router", &["one-more"]);
    w.ok(w.member(), set);
    let now = account(&w, "Router");
    assert_eq!(now.models.keys().map(String::as_str).collect::<Vec<_>>(), ["by-hand-000", "one-more"]);
    assert!(!now.catalog.models["by-hand-000"].enabled && now.catalog.models["one-more"].enabled);
    assert_eq!(now.catalog.custom_count(), CATALOG_MOST);
    assert!(chosen(&w));
}

/// `list` with each of `last` moved to the end, past the bound.
fn put_last(list: &[FoundModel], last: &[&str]) -> Vec<FoundModel> {
    let is_last = |f: &&FoundModel| last.contains(&f.name.as_str());
    list.iter().filter(|f| !is_last(f)).chain(list.iter().filter(is_last)).cloned().collect()
}

/// A provider that lists more than a catalog keeps, and then the same in
/// another order: a model turned on, one turned on for a harness alone and
/// one whose caps a member set stay, wherever they are listed.
#[test]
fn a_model_in_use_stays_when_its_provider_lists_it_past_the_bound() {
    use pill_proto::catalog::{ModelSource, DISCOVERED_MOST};
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), api_provider("Huge", pill_proto::api::ApiWire::OpenaiCompatible, Some(&["opencode"]), &[]));
    let found = listing(DISCOVERED_MOST + 150);
    lists(&mut w, "Huge", &found);
    w.ok(w.member(), account_set("Huge", "model-0001", true));
    w.ok(w.member(), harness_set("opencode", &["model-0002"]));
    let caps = ModelCapsPatch { context_window: Some(64_000), ..Default::default() };
    w.ok(w.member(), Command::AccountSetModel(AccountSetModel { account: "Huge".into(), model: "model-0003".into(), id: None, enabled: None, caps: Some(caps), display_name: None }));
    let served = ["model-0001", "model-0002"];
    assert_eq!(account(&w, "Huge").models.keys().map(String::as_str).collect::<Vec<_>>(), served);

    let mut moved = put_last(&found, &["model-0001", "model-0002", "model-0003"]);
    // Among those past the bound, not at the very end.
    moved[1_050..].rotate_right(40);
    let at = |name: &str| moved.iter().position(|f| f.name == name).unwrap();
    assert!(["model-0001", "model-0002", "model-0003"].iter().all(|name| (1_050..1_120).contains(&at(name))));
    lists(&mut w, "Huge", &moved);
    let row = account(&w, "Huge");
    let on = |name: &str| (row.catalog.models[name].source, row.catalog.models[name].enabled, row.catalog.models[name].caps.context_window);
    assert_eq!(on("model-0001"), (ModelSource::Discovered, true, Some(200_000)));
    assert_eq!(on("model-0002"), (ModelSource::Discovered, false, Some(200_000)));
    assert_eq!(on("model-0003"), (ModelSource::Discovered, false, Some(64_000)));
    assert_eq!(row.models.keys().map(String::as_str).collect::<Vec<_>>(), served);
    assert_eq!(row.catalog.discovered_count(), DISCOVERED_MOST);
    let discovery = row.catalog.discovery.as_ref().unwrap();
    assert_eq!((discovery.found, discovery.total), (DISCOVERED_MOST as u32, Some(DISCOVERED_MOST as u32 + 150)));
}

/// The same of a sign-in's subscription: what the harness signed in with it
/// turned on for itself stays, one only on as it was found does not.
#[test]
fn a_model_a_harness_chose_on_its_sign_in_stays_when_listed_past_the_bound() {
    use pill_proto::catalog::DISCOVERED_MOST;
    let mut w = World::new();
    every_harness(&mut w);
    w.ok(w.member(), sign_in("Codex", "codex", &["gpt-6-0001"]));
    let found: Vec<FoundModel> = (0..DISCOVERED_MOST).map(|n| FoundModel { name: format!("gpt-6-{n:04}"), ..Default::default() }).collect();
    lists(&mut w, "Codex", &found);
    // Off for the rest, on for Codex alone.
    w.ok(w.member(), account_set("Codex", "gpt-6-0002", false));
    w.ok(w.member(), harness_set("codex", &["gpt-6-0002"]));
    assert!(account(&w, "Codex").models.contains_key("gpt-6-0002"));
    let new = (0..50).map(|n| FoundModel { name: format!("gpt-7-{n:04}"), ..Default::default() });
    let moved: Vec<FoundModel> = new.chain(put_last(&found, &["gpt-6-0002", "gpt-6-0003"])).collect();
    lists(&mut w, "Codex", &moved);
    let row = account(&w, "Codex");
    assert!(row.catalog.models.contains_key("gpt-6-0002") && row.models.contains_key("gpt-6-0002"));
    assert!(!row.catalog.models.contains_key("gpt-6-0003"), "on as any found there is: listed past the bound, it goes");
    assert!((0..50).all(|n| row.models.contains_key(&format!("gpt-7-{n:04}"))), "each new one is taken");
    assert_eq!(row.catalog.discovered_count(), DISCOVERED_MOST);
}

/// [`a_models_switch_on_a_400_model_provider_is_quick`], of as many found
/// models as a catalog holds.
#[test]
fn a_models_switch_on_a_provider_at_the_bound_is_quick() {
    let mut w = World::new();
    every_harness(&mut w);
    let on: Vec<String> = (0..199).map(|n| format!("model-{n:04}")).collect();
    w.ok(w.member(), api_provider("Big", pill_proto::api::ApiWire::OpenaiCompatible, Some(&["opencode"]), &on.iter().map(String::as_str).collect::<Vec<_>>()));
    let found = listing(pill_proto::catalog::DISCOVERED_MOST);
    let start = std::time::Instant::now();
    lists(&mut w, "Big", &found);
    let looked = start.elapsed();
    let mut took: Vec<std::time::Duration> = (0..20)
        .map(|n| {
            let start = std::time::Instant::now();
            w.ok(w.member(), account_set("Big", "model-0999", n % 2 == 0));
            start.elapsed()
        })
        .collect();
    took.sort();
    eprintln!("{} models: listed in {looked:?}; account.set_model median {:?}, slowest {:?}", found.len(), took[10], took[19]);
    assert!(took[10] < std::time::Duration::from_secs(2), "{:?}", took[10]);
}
