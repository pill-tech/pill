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
