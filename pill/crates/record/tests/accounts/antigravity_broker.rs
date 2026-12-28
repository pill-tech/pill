//! Antigravity's account leased from pill-router's grant broker
//! (`hub.antigravity_broker`): with the hub told of one, a sign-in row marked
//! `leased`, with no credential, serves Antigravity's Gemini models, so they
//! are up and run in Antigravity like any sign-in's; without one, the row
//! goes as an account removed does, but its models stay, off, with every
//! role and default naming them. It is the hub's alone: no member signs it
//! in, changes or removes it.

use crate::common;

use std::collections::BTreeMap;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const LEASED: &str = "pill-router-antigravity";

fn models() -> BTreeMap<String, String> {
    [("gemini-4-neon-high", "gemini-4-neon-high(high)"), ("gemini-4-neon-xhigh", "gemini-4-neon-xhigh(xhigh)"), ("gemini-3.8-flash-low", "gemini-3.8-flash-low(low)")]
        .into_iter()
        .map(|(m, t)| (m.to_owned(), t.to_owned()))
        .collect()
}

fn broker(on: bool) -> Command {
    Command::HubAntigravityBroker(AntigravityBroker { on, models: if on { models() } else { BTreeMap::new() }, efforts: Default::default() })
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

fn model(w: &World, name: &str) -> Option<Model> {
    w.store.find::<Model>(name).unwrap()
}

fn leased(w: &World) -> Option<Account> {
    w.store.find::<Account>(LEASED).unwrap()
}

fn sign_in(name: &str) -> Command {
    Command::AccountAdd(AccountAdd {
        name: name.into(),
        provider: "google-antigravity".into(),
        kind: AccountKind::SignIn,
        plan: String::new(),
        format: "gemini".into(),
        address: ANTIGRAVITY_ADDRESS.into(),
        credential: String::new(),
        key_in: None,
        models: [("gemini-4-neon-high".to_owned(), String::new())].into(),
        billed_by_use: false,
        serves: Serves::Any,
        key: None,
    })
}

fn harnesses(w: &mut World) {
    for harness in ["antigravity", "claude-code"] {
        w.harness(harness);
    }
}

/// A fresh hub: told of the broker, Antigravity's models are made, up and
/// served by the leased account, and run in Antigravity. Told again, nothing
/// changes; told it is gone, the account goes and its models stay, off.
#[test]
fn a_fresh_hub_told_of_the_broker_runs_antigravitys_models_and_keeps_them_after() {
    let mut w = World::new();
    harnesses(&mut w);
    assert!(model(&w, "gemini-4-neon-high").is_none());
    assert!(matches!(w.hub(broker(false)).unwrap().output, Output::Skipped { .. }), "nothing leased yet");
    w.hub(broker(true)).unwrap();
    let row = leased(&w).expect("the leased account");
    assert!(row.leased);
    assert_eq!((row.kind, row.state, row.provider.as_str(), row.credential.as_str()), (AccountKind::SignIn, AccountState::Ok, "google-antigravity", ""));
    assert_eq!(row.models, models(), "each model, by its name there");
    assert_eq!(row.catalog.models.len(), 3);
    for name in models().keys() {
        let m = model(&w, name).unwrap();
        assert_eq!((m.state.clone(), m.accounts.clone()), (ModelState::Up, vec![LEASED.to_owned()]), "{name}");
        let made = thread_with(&mut w, name, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(harness_of(&w, &made).as_deref(), Some("antigravity"));
    }
    // Claude Code never runs them.
    assert!(thread_with(&mut w, "gemini-4-neon-high", Some("claude-code")).is_err());
    let routing = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().map(|w| w.routing).unwrap_or_default();
    let accounts = w.store.all::<Account>().unwrap();
    assert!(pill_proto::api::auth_ready("antigravity", &routing, &accounts));
    assert_eq!(pill_proto::api::harness_auth("antigravity", &routing, &accounts).account(), Some(LEASED));
    // Told again at the next start: as it was.
    assert!(matches!(w.hub(broker(true)).unwrap().output, Output::Skipped { .. }));
    // The broker unset: the account goes, and the models only it served
    // stay, off, served by none.
    w.hub(broker(false)).unwrap();
    assert!(leased(&w).is_none());
    for name in models().keys() {
        let m = model(&w, name).unwrap_or_else(|| panic!("{name} is kept"));
        assert_eq!((m.state, m.accounts), (ModelState::Off, Vec::<String>::new()), "{name}");
    }
    let accounts = w.store.all::<Account>().unwrap();
    assert_eq!(pill_proto::api::harness_auth("antigravity", &routing, &accounts), EffectiveAuth::NotSetUp);
    // Only the hub says it.
    let refused = w.refused(w.member(), broker(true));
    assert!(leased(&w).is_none(), "{refused}");
}

/// An existing hub whose Antigravity models were left off with no account
/// serving them: told of the broker, they are up again, served by it.
#[test]
fn an_existing_hubs_models_left_off_are_up_again() {
    let mut w = World::new();
    harnesses(&mut w);
    for name in ["gemini-4-neon-high", "gemini-4-neon-xhigh", "gemini-4-carbon-high"] {
        w.ok(w.member(), Command::ModelAdd(ModelAdd { name: name.into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }));
        assert_eq!(model(&w, name).unwrap().state, ModelState::Off);
    }
    w.hub(broker(true)).unwrap();
    for name in ["gemini-4-neon-high", "gemini-4-neon-xhigh"] {
        let m = model(&w, name).unwrap();
        assert_eq!((m.state, m.accounts), (ModelState::Up, vec![LEASED.to_owned()]), "{name}");
    }
    // Not on the list: left as it was.
    assert_eq!(model(&w, "gemini-4-carbon-high").unwrap().state, ModelState::Off);
    // A model the member turns off stays off when the hub says the same again.
    w.ok(w.member(), Command::AccountSetModel(AccountSetModel { account: LEASED.into(), model: "gemini-4-neon-xhigh".into(), id: None, enabled: Some(false), caps: None, display_name: None }));
    assert!(!leased(&w).unwrap().models.contains_key("gemini-4-neon-xhigh"));
    w.hub(broker(true)).unwrap();
    assert!(!leased(&w).unwrap().models.contains_key("gemini-4-neon-xhigh"), "kept off");
    assert!(leased(&w).unwrap().models.contains_key("gemini-4-neon-high"));
    // An id there a member gave a model is kept across starts.
    w.ok(w.member(), Command::AccountSetModel(AccountSetModel { account: LEASED.into(), model: "gemini-4-neon-high".into(), id: Some("gemini-4-neon-high-preview".into()), enabled: None, caps: None, display_name: None }));
    w.hub(broker(true)).unwrap();
    let row = leased(&w).unwrap();
    assert_eq!(row.catalog.models["gemini-4-neon-high"].id, "gemini-4-neon-high-preview");
    assert_eq!(row.models["gemini-4-neon-high"], "gemini-4-neon-high-preview");
    // A model dropped from the provider's list is no longer served.
    let fewer: BTreeMap<String, String> = [("gemini-4-neon-high".to_owned(), "gemini-4-neon-high(high)".to_owned())].into();
    w.hub(Command::HubAntigravityBroker(AntigravityBroker { on: true, models: fewer, efforts: Default::default() })).unwrap();
    let row = leased(&w).unwrap();
    assert_eq!(row.models.keys().collect::<Vec<_>>(), ["gemini-4-neon-high"]);
    assert!(!row.catalog.models.contains_key("gemini-3.8-flash-low"));
}

/// The leased account is the hub's alone: a member cannot sign it in,
/// change, remove or ask it for models, nor add another Antigravity sign-in
/// beside it. Switching it off and on works, and on it needs no sign-in.
#[test]
fn the_leased_account_is_the_hubs_alone() {
    let mut w = World::new();
    harnesses(&mut w);
    w.hub(broker(true)).unwrap();
    let says = |r: Rejected| assert!(r.to_string().contains("grant broker"), "{r}");
    says(w.refused(w.member(), Command::AccountSignIn(AccountSignIn { account: LEASED.into(), shape: None, helper: None, redirect_port: None })));
    says(w.refused(w.member(), Command::AccountRemove(OnAccount { account: LEASED.into() })));
    says(w.refused(w.member(), Command::AccountDiscoverModels(OnAccount { account: LEASED.into() })));
    says(w.refused(
        w.member(),
        Command::AccountUpdate(AccountUpdate { account: LEASED.into(), plan: None, format: None, address: None, credential: Some("account:mine".into()), models: None, billed_by_use: None }),
    ));
    says(w.refused(w.member(), sign_in("google-antigravity")));
    assert!(leased(&w).is_some());
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: LEASED.into() }));
    assert_eq!(leased(&w).unwrap().state, AccountState::Off);
    assert!(thread_with(&mut w, "gemini-4-neon-high", Some("antigravity")).is_err(), "switched off, it serves nothing");
    w.ok(w.member(), Command::AccountTurnOn(OnAccount { account: LEASED.into() }));
    assert_eq!(leased(&w).unwrap().state, AccountState::Ok, "no sign-in needed");
    thread_with(&mut w, "gemini-4-neon-high", Some("antigravity")).unwrap();
    // The hub saying it again never undoes the member's switch.
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: LEASED.into() }));
    w.hub(broker(true)).unwrap();
    assert_eq!(leased(&w).unwrap().state, AccountState::Off);
}

/// A sign-in the hub held before the broker: the leased account comes
/// first while it is there (that is what turns run on), and the sign-in is
/// Antigravity's again once the broker is gone. A name taken is not reused.
#[test]
fn a_sign_in_held_before_stays_and_comes_back() {
    let mut w = World::new();
    harnesses(&mut w);
    // An account already named as the leased one would be.
    w.account(LEASED);
    w.ok(w.member(), sign_in("google-antigravity"));
    assert_eq!(w.store.find::<Account>("google-antigravity").unwrap().unwrap().state, AccountState::SignIn);
    w.hub(broker(true)).unwrap();
    let name = format!("{LEASED}-2");
    let row = w.store.find::<Account>(&name).unwrap().expect("made under the next free name");
    assert!(row.leased);
    let routing = Routing::default();
    let accounts = w.store.all::<Account>().unwrap();
    assert_eq!(pill_proto::api::harness_auth("antigravity", &routing, &accounts).account(), Some(name.as_str()));
    assert!(pill_proto::api::auth_ready("antigravity", &routing, &accounts));
    let made = thread_with(&mut w, "gemini-4-neon-high", None).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("antigravity"));
    w.hub(broker(false)).unwrap();
    assert!(w.store.find::<Account>(&name).unwrap().is_none());
    assert!(w.store.find::<Account>(LEASED).unwrap().is_some(), "the member's own account is never taken");
    let accounts = w.store.all::<Account>().unwrap();
    assert_eq!(pill_proto::api::harness_auth("antigravity", &routing, &accounts).account(), Some("google-antigravity"));
    // Still served by the sign-in held before: kept.
    let m = model(&w, "gemini-4-neon-high").unwrap();
    assert_eq!(m.accounts, vec!["google-antigravity".to_owned()]);
}

/// Antigravity put on a Gemini API provider: the provider wins, as ever.
/// The leased account's models no longer run in Antigravity; the
/// provider's do. Back on Account, the lease again.
#[test]
fn an_api_provider_chosen_for_antigravity_still_wins() {
    let mut w = World::new();
    harnesses(&mut w);
    w.hub(broker(true)).unwrap();
    w.ok(
        w.member(),
        Command::ApiProviderAdd(ApiProviderAdd {
            name: "surplus".into(),
            preset: pill_proto::api::ApiPreset::Custom,
            label: None,
            base_url: Some("https://router.example".into()),
            wire: Some(pill_proto::api::ApiWire::Gemini),
            models: [("gemini-api-pro".to_owned(), String::new())].into(),
            caps: BTreeMap::new(),
            harnesses: None,
            verify: false,
            credential: "keys/surplus".into(),
            key: None,
            secret_ref: None,
        }),
    );
    let set = |mode, provider: Option<&str>| Command::HarnessSetAuth(HarnessSetAuth { harness: "antigravity".into(), mode, provider: provider.map(str::to_owned) });
    w.ok(w.member(), set(pill_proto::AuthMode::Api, Some("surplus")));
    assert!(thread_with(&mut w, "gemini-4-neon-high", Some("antigravity")).is_err());
    let made = thread_with(&mut w, "gemini-api-pro", Some("antigravity")).unwrap();
    assert_eq!(harness_of(&w, &made).as_deref(), Some("antigravity"));
    w.ok(w.member(), set(pill_proto::AuthMode::Account, None));
    thread_with(&mut w, "gemini-4-neon-high", Some("antigravity")).unwrap();
}

/// The models Antigravity's own subscription lists, as its provider
/// descriptor has them: the Gemini ones the hub hands the leased account
/// (`antigravity_broker_command`), and all of them.
fn descriptor_models() -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let descriptor: serde_json::Value = serde_json::from_str(include_str!("../../../../providers/google-antigravity.json")).unwrap();
    let all: BTreeMap<String, String> = descriptor["models"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned())).collect();
    let gemini = all.iter().filter(|(name, _)| name.starts_with("gemini-")).map(|(k, v)| (k.clone(), v.clone())).collect();
    (gemini, all)
}

fn claude_sign_in() -> Command {
    Command::AccountAdd(AccountAdd {
        name: "claude".into(),
        provider: "claude".into(),
        kind: AccountKind::SignIn,
        plan: "Max".into(),
        format: "messages".into(),
        address: "https://api.anthropic.com".into(),
        credential: String::new(),
        key_in: None,
        models: [("claude-opus-5-5".to_owned(), String::new()), ("claude-sonnet-5-5".to_owned(), String::new())].into(),
        billed_by_use: false,
        serves: Serves::Any,
        key: None,
    })
}

/// M1: with Claude Code signed in and the broker set (its Gemini models
/// alone, as the hub sends them), Claude's models stay Claude Code's alone:
/// a thread made on one with no harness named runs there, and one handed
/// off to another runs there too. Antigravity's are up in Antigravity.
#[test]
fn claude_models_stay_claude_codes_with_the_broker_set() {
    let mut w = World::new();
    harnesses(&mut w);
    w.ok(w.member(), claude_sign_in());
    let (gemini, all) = descriptor_models();
    assert!(all.keys().any(|m| m.starts_with("claude-")), "the descriptor lists Claude models too");
    assert!(gemini.contains_key("gemini-4-neon-high") && !gemini.keys().any(|m| m.starts_with("claude-") || m.starts_with("gpt-")));
    w.hub(Command::HubAntigravityBroker(AntigravityBroker { on: true, models: gemini, efforts: Default::default() })).unwrap();
    for name in ["claude-opus-5-5", "claude-sonnet-5-5"] {
        let m = model(&w, name).unwrap();
        assert_eq!(m.accounts, vec!["claude".to_owned()], "{name} is served by Claude's sign-in alone");
    }
    let row = leased(&w).unwrap();
    assert!(row.models.keys().all(|m| m.starts_with("gemini-")), "{:?}", row.models.keys());
    assert_eq!(model(&w, "gemini-4-neon-high").unwrap().state, ModelState::Up);
    // No harness named: Claude Code, alone.
    let opus = thread_with(&mut w, "claude-opus-5-5", None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(harness_of(&w, &opus).as_deref(), Some("claude-code"));
    let thread: ThreadId = made(&opus);
    w.ok(w.member(), Command::ThreadHandoff(ThreadHandoff { thread: thread.clone(), model: Some("claude-sonnet-5-5".into()), harness: None, place: None, effort: None, source: None, speed: None }));
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.harness.as_deref(), Some("claude-code"));
    // Antigravity's run in Antigravity, with no harness named.
    let neon = thread_with(&mut w, "gemini-4-neon-high", None).unwrap();
    assert_eq!(harness_of(&w, &neon).as_deref(), Some("antigravity"));
    // A role and the default on Claude's, with no harness named: as ever.
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "claude-sonnet-5-5".into(), harness: None, effort: None, speed: None }));
    w.role("writer", |r| r.model = Some("claude-opus-5-5".into()));
}

/// M3: the broker unset (a start without it, by mistake or for a while)
/// keeps every model the lease served, off, and every role, default and
/// thread naming one as it was; set again, they are up again at once.
#[test]
fn unsetting_the_broker_keeps_models_roles_and_defaults() {
    let mut w = World::new();
    harnesses(&mut w);
    w.hub(broker(true)).unwrap();
    let role = w.role("researcher", |r| {
        r.model = Some("gemini-4-neon-high".into());
        r.fallbacks = vec![Fallback::from("gemini-3.8-flash-low")];
    });
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "gemini-4-neon-high".into(), harness: Some("antigravity".into()), effort: None, speed: None }));
    let xhigh = thread_with(&mut w, "gemini-4-neon-xhigh", None).unwrap();
    let thread: ThreadId = made(&xhigh);
    w.hub(broker(false)).unwrap();
    for name in models().keys() {
        let m = model(&w, name).unwrap_or_else(|| panic!("{name} is kept"));
        assert_eq!((m.state, m.accounts), (ModelState::Off, Vec::<String>::new()), "{name}");
    }
    let row = w.store.find::<Role>(role.as_str()).unwrap().unwrap();
    assert_eq!(row.model.as_deref(), Some("gemini-4-neon-high"));
    assert_eq!(row.fallbacks.iter().map(|f| f.model.as_str()).collect::<Vec<_>>(), ["gemini-3.8-flash-low"]);
    let ws = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    assert_eq!(ws.default_model.map(|d| d.model).as_deref(), Some("gemini-4-neon-high"));
    let t = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!((t.model.as_deref(), t.harness.as_deref()), (Some("gemini-4-neon-xhigh"), Some("antigravity")));
    // Set again: up at once, served by the lease again.
    w.hub(broker(true)).unwrap();
    for name in models().keys() {
        let m = model(&w, name).unwrap();
        assert_eq!((m.state, m.accounts), (ModelState::Up, vec![LEASED.to_owned()]), "{name}");
    }
    thread_with(&mut w, "gemini-4-neon-high", None).unwrap();
}

/// Antigravity's models by base name, with the efforts each offers beside
/// it: the broker puts them on the models' rows, and an existing hub whose
/// rows had none gains them on its next start; told again, nothing changes.
/// A thread on one takes an effort it offers, and a member's turning one off
/// still holds.
#[test]
fn the_broker_gives_each_base_model_its_efforts() {
    let mut w = World::new();
    harnesses(&mut w);
    let base: BTreeMap<String, String> = ["gemini-4-neon", "gemini-3.1-pro", "gemini-3.1-flash-image"].into_iter().map(|m| (m.to_owned(), m.to_owned())).collect();
    let efforts: BTreeMap<String, Vec<String>> = [
        ("gemini-4-neon".to_owned(), vec!["xhigh".to_owned(), "low".to_owned(), "high".to_owned(), "medium".to_owned(), "high".to_owned(), "bogus".to_owned()]),
        ("gemini-3.1-pro".to_owned(), vec!["low".to_owned(), "high".to_owned()]),
        ("not-served".to_owned(), vec!["low".to_owned()]),
    ]
    .into();
    let with = |efforts: BTreeMap<String, Vec<String>>| Command::HubAntigravityBroker(AntigravityBroker { on: true, models: base.clone(), efforts });
    // An existing hub: told of the base models with no efforts first.
    w.hub(with(BTreeMap::new())).unwrap();
    assert!(model(&w, "gemini-4-neon").unwrap().efforts.is_empty());
    // Upgraded: the next start gives them their efforts, in order, each once.
    let applied = w.hub(with(efforts.clone())).unwrap();
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    assert_eq!(model(&w, "gemini-4-neon").unwrap().efforts, ["low", "medium", "high", "xhigh"]);
    assert_eq!(model(&w, "gemini-3.1-pro").unwrap().efforts, ["low", "high"]);
    assert!(model(&w, "gemini-3.1-flash-image").unwrap().efforts.is_empty());
    assert!(model(&w, "not-served").is_none(), "a model it does not serve is not made");
    assert_eq!(events_of(&applied.events, EventKind::ModelUpdated).into_iter().filter(|e| e.detail.get("efforts").is_some()).count(), 2);
    // Told again: as it was.
    assert!(matches!(w.hub(with(efforts.clone())).unwrap().output, Output::Skipped { .. }));
    // A thread on the base model takes one of its efforts.
    let mut create = new_thread(None, "On neon");
    create.model = Some("gemini-4-neon".into());
    create.effort = Some("xhigh".into());
    let made_it = w.ok(w.member(), Command::ThreadCreate(create));
    let thread: ThreadId = made(&made_it);
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!((row.harness.as_deref(), row.effort.as_deref()), (Some("antigravity"), Some("xhigh")));
    let mut bad = new_thread(None, "On pro");
    bad.model = Some("gemini-3.1-pro".into());
    bad.effort = Some("medium".into());
    assert!(matches!(w.refused(w.member(), Command::ThreadCreate(bad)), Rejected::Invalid { .. }));
    // A model the member turns off stays off across starts.
    w.ok(w.member(), Command::AccountSetModel(AccountSetModel { account: LEASED.into(), model: "gemini-3.1-pro".into(), id: None, enabled: Some(false), caps: None, display_name: None }));
    w.hub(with(efforts)).unwrap();
    assert!(!leased(&w).unwrap().models.contains_key("gemini-3.1-pro"), "kept off");
    assert!(leased(&w).unwrap().models.contains_key("gemini-4-neon"));
}

/// B1: a hub whose threads, roles, defaults and routines name Antigravity's
/// models as they went before models went by base name
/// (`gemini-4-neon-high`, `gemini-pro-agent`): told of the base names, every
/// one goes on the base name with that effort as its own where it had none
/// (one it had stays), so none waits for good on a model no longer served.
/// Told again, nothing changes.
#[test]
fn names_from_before_base_names_go_on_the_base_name_and_its_effort() {
    let mut w = World::new();
    harnesses(&mut w);
    let legacy: BTreeMap<String, String> = [
        ("gemini-4-neon-high", "gemini-4-neon-high(high)"),
        ("gemini-4-neon-xhigh", "gemini-4-neon-xhigh(xhigh)"),
        ("gemini-3.6-flash-low", "gemini-3.6-flash-low(low)"),
        ("gemini-3.1-pro-high", "gemini-pro-agent"),
        ("gemini-pro-agent", "gemini-pro-agent"),
    ]
    .into_iter()
    .map(|(m, t)| (m.to_owned(), t.to_owned()))
    .collect();
    w.hub(Command::HubAntigravityBroker(AntigravityBroker { on: true, models: legacy, efforts: Default::default() })).unwrap();
    // As the hub had them: a thread on each name, a role with a fallback,
    // the default and Assistant models, and a routine.
    let neon: ThreadId = made(&thread_with(&mut w, "gemini-4-neon-high", None).unwrap());
    let agent: ThreadId = made(&thread_with(&mut w, "gemini-pro-agent", None).unwrap());
    let mut own = new_thread(None, "Its own effort");
    own.model = Some("gemini-4-neon-xhigh".into());
    own.effort = Some("low".into());
    let kept: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(own)));
    let role = w.role("Workhorse", |r| {
        r.model = Some("gemini-4-neon-high".into());
        r.fallbacks = vec![Fallback::from("gemini-3.6-flash-low"), Fallback::from("claude-opus-5-5")];
    });
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "gemini-4-neon-xhigh".into(), harness: None, effort: None, speed: None }));
    w.ok(w.member(), Command::WorkspaceSetAssistantModel(SetDefaultModel { model: "gemini-4-neon-high".into(), harness: None, effort: Some("medium".into()), speed: None }));
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Workspace,
            name: "Morning".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Go".into(), thread: None, role: None, to: Default::default(), model: Some("gemini-4-neon-high".into()), harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));

    // Upgraded: the broker serves base names alone.
    let base: BTreeMap<String, String> = ["gemini-4-neon", "gemini-3.6-flash", "gemini-3.1-pro"].into_iter().map(|m| (m.to_owned(), m.to_owned())).collect();
    let efforts: BTreeMap<String, Vec<String>> = [
        ("gemini-4-neon", vec!["low", "medium", "high", "xhigh"]),
        ("gemini-3.6-flash", vec!["low", "medium", "high"]),
        ("gemini-3.1-pro", vec!["low", "high"]),
    ]
    .into_iter()
    .map(|(m, e)| (m.to_owned(), e.into_iter().map(str::to_owned).collect()))
    .collect();
    let upgraded = || Command::HubAntigravityBroker(AntigravityBroker { on: true, models: base.clone(), efforts: efforts.clone() });
    let applied = w.hub(upgraded()).unwrap();
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    assert_eq!(model(&w, "gemini-4-neon-high").unwrap().state, ModelState::Off, "the old name is no longer served");

    let thread = |w: &World, id: &ThreadId| w.store.find::<Thread>(id.as_str()).unwrap().unwrap();
    let t = thread(&w, &neon);
    assert_eq!((t.model.as_deref(), t.effort.as_deref(), t.harness.as_deref()), (Some("gemini-4-neon"), Some("high"), Some("antigravity")));
    let t = thread(&w, &agent);
    assert_eq!((t.model.as_deref(), t.effort.as_deref()), (Some("gemini-3.1-pro"), Some("high")), "gemini-pro-agent was gemini-3.1-pro at high");
    let t = thread(&w, &kept);
    assert_eq!((t.model.as_deref(), t.effort.as_deref()), (Some("gemini-4-neon"), Some("low")), "an effort it had stays");
    let r = w.store.find::<Role>(role.as_str()).unwrap().unwrap();
    assert_eq!((r.model.as_deref(), r.effort.as_deref()), (Some("gemini-4-neon"), Some("high")));
    // A fallback moved off its old name takes that name's effort; one that named none keeps none.
    assert_eq!(
        r.fallbacks.iter().map(|f| (f.model.as_str(), f.effort.as_deref())).collect::<Vec<_>>(),
        [("gemini-3.6-flash", Some("low")), ("claude-opus-5-5", None)]
    );
    let ws = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    let d = ws.default_model.unwrap();
    assert_eq!((d.model.as_str(), d.effort.as_deref()), ("gemini-4-neon", Some("xhigh")));
    let a = ws.assistant_model.unwrap();
    assert_eq!((a.model.as_str(), a.effort.as_deref()), ("gemini-4-neon", Some("medium")), "the Assistant's own effort stays");
    let Routine { does: RoutineDoes::Turn { model: routine_model, effort: routine_effort, .. }, .. } = w.store.find::<Routine>(routine.as_str()).unwrap().unwrap() else { panic!("a turn routine") };
    assert_eq!((routine_model.as_deref(), routine_effort.as_deref()), (Some("gemini-4-neon"), Some("high")));
    assert!(!events_of(&applied.events, EventKind::ThreadHandedOff).is_empty(), "the threads moved are said");

    // Each thread starts: none waits on a model no longer served.
    for id in [&neon, &agent, &kept] {
        let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: id.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert!(!matches!(wanted.output, Output::Queued { waits_for: Capacity::Model { .. }, .. }), "{id}: {:?}", wanted.output);
        assert_eq!(wanted.output, Output::Started, "{id}");
    }

    // The next start: as it was.
    assert!(matches!(w.hub(upgraded()).unwrap().output, Output::Skipped { .. }));
}

/// The workspace's pill-router leasing Antigravity's account itself, with
/// Antigravity put on it: the hub told of the broker makes no account
/// beside it, and told it is gone has none to take away.
#[test]
fn a_hub_told_of_the_broker_makes_none_beside_a_pill_router_that_leases_antigravity() {
    let mut w = World::new();
    harnesses(&mut w);
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: "http://127.0.0.1:8317".into(), enabled: None, verify: false, has_key: true, key: None, secret_ref: None }));
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "antigravity".into(), mode: pill_proto::api::AuthMode::PillRouter, provider: None }));
    let grant = PillRouterModel { id: "gemini-4-neon".into(), aliases: Vec::new(), wires: vec![PillRouterWire::AntigravityGrant], harnesses: Vec::new(), available: true, http_tools_supported: false, enabled: true, efforts: Vec::new(), tier_kinds: Vec::new(), speeds: Vec::new(), default_speed: None, input: None };
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None, status: PillRouterStatus { ok: true, antigravity_broker: true, ..Default::default() }, models: vec![grant] })).unwrap();
    let on = w.hub(broker(true)).unwrap();
    assert!(matches!(on.output, Output::Skipped { .. }), "{:?}", on.output);
    assert!(leased(&w).is_none());
    assert!(events_of(&on.events, EventKind::AccountAdded).is_empty());
    let off = w.hub(broker(false)).unwrap();
    assert!(matches!(off.output, Output::Skipped { .. }), "{:?}", off.output);
}

/// A model the leased account serves that also carries a context window or
/// output ceiling (here as Muse Code's node listed it, then changed by a
/// member, so it is no harness's own any more) is the member's, not the
/// leased account's alone: once pill-router takes the leased account's
/// place it stays up as pill-router carries it, but never becomes
/// pill-router's own (`from_pill_router`), so pill-router's efforts never
/// overwrite it and a look that drops it never removes it. One the leased
/// account alone brought is handed to pill-router. (`input` is set by no
/// command, so only the window and the ceiling are shown here.)
#[test]
fn a_leased_model_with_a_window_or_ceiling_is_never_handed_to_pill_router() {
    let mut w = World::new();
    harnesses(&mut w);
    w.harness("muse");
    let listed = |id: &str, window: Option<u64>, most: Option<u64>| pill_proto::wire::DiscoveredHarnessModel { id: id.into(), context_window: window, max_output_tokens: most, ..Default::default() };
    w.hub(Command::HubHarnessModelsDiscovered(HarnessModelsDiscovered {
        harness: "muse".into(),
        models: vec![listed("muse-spark-1.3", Some(200_000), None), listed("muse-wonder-1.0", None, Some(32_000))],
        keep_unlisted: false,
    }))
    .unwrap();
    let broker = BTreeMap::from([("gemini-4-neon".to_owned(), String::new()), ("muse-spark-1.3".to_owned(), String::new()), ("muse-wonder-1.0".to_owned(), String::new())]);
    w.hub(Command::HubAntigravityBroker(AntigravityBroker { on: true, models: broker, efforts: Default::default() })).unwrap();
    // A member's change makes each the member's, no harness's: its window
    // and ceiling stay.
    for id in ["muse-spark-1.3", "muse-wonder-1.0"] {
        w.ok(w.member(), Command::ModelUpdate(serde_json::from_value(serde_json::json!({ "model": id, "efforts": ["low", "high"] })).unwrap()));
        let row = model(&w, id).unwrap();
        assert!(row.from_harness.is_none() && row.names.harnesses.is_empty() && row.names.providers.is_empty() && row.accounts == [LEASED], "{row:?}");
    }
    assert_eq!(model(&w, "muse-spark-1.3").unwrap().context_window, Some(200_000));
    assert_eq!(model(&w, "muse-wonder-1.0").unwrap().max_output_tokens, Some(32_000));
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: "http://127.0.0.1:8317".into(), enabled: None, verify: false, has_key: true, key: None, secret_ref: None }));
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "antigravity".into(), mode: pill_proto::api::AuthMode::PillRouter, provider: None }));
    let grant = |id: &str| PillRouterModel { id: id.into(), aliases: Vec::new(), wires: vec![PillRouterWire::AntigravityGrant], harnesses: Vec::new(), available: true, http_tools_supported: false, enabled: true, efforts: pill_proto::api::known_efforts(["low", "medium", "high"]), tier_kinds: Vec::new(), speeds: Vec::new(), default_speed: None, input: None };
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced {
        url: None,
        has_key: None,
        status: PillRouterStatus { ok: true, antigravity_broker: true, ..Default::default() },
        models: vec![grant("gemini-4-neon"), grant("muse-spark-1.3"), grant("muse-wonder-1.0")],
    }))
    .unwrap();
    assert!(leased(&w).is_none());
    let neon = model(&w, "gemini-4-neon").unwrap();
    assert!(neon.from_pill_router && neon.accounts.is_empty() && neon.state == ModelState::Up, "handed to pill-router: {neon:?}");
    for id in ["muse-spark-1.3", "muse-wonder-1.0"] {
        let row = model(&w, id).unwrap();
        assert!(!row.from_pill_router && row.accounts.is_empty() && row.state == ModelState::Up, "carried, never pill-router's own: {row:?}");
        assert_eq!(row.efforts, ["low", "high"], "pill-router's efforts never overwrite it");
    }
    assert_eq!(model(&w, "muse-spark-1.3").unwrap().context_window, Some(200_000));
    assert_eq!(model(&w, "muse-wonder-1.0").unwrap().max_output_tokens, Some(32_000));
}

/// Antigravity's own sign-in, as the hub adds it: its models by base name,
/// each under its own name there.
fn direct(models: &[&str]) -> Command {
    let Command::AccountAdd(mut add) = sign_in("Antigravity") else { unreachable!() };
    add.models = models.iter().map(|m| ((*m).to_owned(), String::new())).collect();
    Command::AccountAdd(add)
}

fn listed(w: &mut World, account: &str, models: &[(&str, &[&str])]) -> Applied {
    let models = models
        .iter()
        .map(|(name, efforts)| pill_proto::catalog::FoundModel { name: (*name).into(), efforts: efforts.iter().map(|e| (*e).to_owned()).collect(), ..Default::default() })
        .collect();
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: account.into(), models, error: None, hidden: Vec::new() })).unwrap()
}

fn account(w: &World, name: &str) -> Account {
    w.store.find::<Account>(name).unwrap().unwrap()
}

fn runs(w: &World, thread: &ThreadId) -> (Option<String>, Option<String>, Option<String>) {
    let t = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    (t.harness, t.model, t.effort)
}

fn on(harness: &str, model: &str, effort: Option<&str>) -> (Option<String>, Option<String>, Option<String>) {
    (Some(harness.into()), Some(model.into()), effort.map(str::to_owned))
}

/// A direct sign-in has its models' efforts in its catalog and on their rows
/// from its first moment, and what Cloud Code lists takes their place.
#[test]
fn a_direct_sign_ins_models_have_their_efforts_at_once() {
    let mut w = World::new();
    harnesses(&mut w);
    w.ok(w.member(), direct(&["gemini-4-neon", "gemini-3.1-pro", "gemini-2.5-flash"]));
    let row = account(&w, "Antigravity");
    for (name, efforts) in [("gemini-4-neon", vec!["low", "medium", "high", "xhigh"]), ("gemini-3.1-pro", vec!["low", "high"]), ("gemini-2.5-flash", vec![])] {
        assert_eq!(row.models[name], name, "its own name there: no wire id");
        assert_eq!(row.catalog.models[name].efforts, efforts, "{name}'s in the catalog");
        assert!(row.catalog.models[name].enabled);
        assert_eq!(model(&w, name).unwrap().efforts, efforts, "{name}'s on its row");
    }
    // Cloud Code serves this account Neon at two efforts alone.
    listed(&mut w, "Antigravity", &[("gemini-4-neon", &["low", "high"]), ("gemini-3.1-pro", &["low", "high"])]);
    assert_eq!(account(&w, "Antigravity").catalog.models["gemini-4-neon"].efforts, ["low", "high"]);
    assert_eq!(model(&w, "gemini-4-neon").unwrap().efforts, ["low", "high"]);
}

/// A sign-in from before its models went by base name: Cloud Code's next
/// list leaves none of the old slugs, aliases or other makers' models, a
/// model whose every slug was off stays off, and work naming a slug goes on
/// the base name at that effort. Listed again, nothing moves.
#[test]
fn a_listing_clears_a_direct_sign_ins_slugs_and_other_makers_models() {
    let mut w = World::new();
    harnesses(&mut w);
    w.ok(
        w.member(),
        direct(&["gemini-4-neon-high", "gemini-4-neon-low", "gemini-3.6-flash-high", "gemini-3.6-flash-low", "gemini-3.1-pro-high", "gemini-pro-agent", "gemini-3.1-flash-image", "claude-opus-5-5-high", "gpt-oss-120b-medium"]),
    );
    let off = |model: &str| Command::AccountSetModel(serde_json::from_value(serde_json::json!({ "account": "Antigravity", "model": model, "enabled": false })).unwrap());
    for model in ["gemini-3.6-flash-high", "gemini-3.6-flash-low", "gemini-4-neon-low"] {
        w.ok(w.member(), off(model));
    }
    // Named by hand before anything was listed.
    w.ok(w.member(), Command::AccountSetModel(serde_json::from_value(serde_json::json!({ "account": "Antigravity", "model": "claude-by-hand", "enabled": true })).unwrap()));
    let neon: ThreadId = made(&thread_with(&mut w, "gemini-4-neon-high", Some("antigravity")).unwrap());
    let agent: ThreadId = made(&thread_with(&mut w, "gemini-pro-agent", Some("antigravity")).unwrap());

    let now: &[(&str, &[&str])] = &[("gemini-4-neon", &["low", "high"]), ("gemini-3.6-flash", &["low", "medium", "high"]), ("gemini-3.1-pro", &["low", "high"])];
    listed(&mut w, "Antigravity", now);
    let row = account(&w, "Antigravity");
    assert_eq!(row.catalog.models.keys().map(String::as_str).collect::<Vec<_>>(), ["gemini-3.1-pro", "gemini-3.6-flash", "gemini-4-neon"]);
    assert_eq!(row.models.keys().map(String::as_str).collect::<Vec<_>>(), ["gemini-3.1-pro", "gemini-4-neon"], "every slug of 3.6 Flash was off");
    assert_eq!(row.models["gemini-4-neon"], "gemini-4-neon", "no wire id");
    assert_eq!(runs(&w, &neon), on("antigravity", "gemini-4-neon", Some("high")));
    assert_eq!(runs(&w, &agent), on("antigravity", "gemini-3.1-pro", Some("high")));

    let again = listed(&mut w, "Antigravity", now);
    assert!(events_of(&again.events, EventKind::ThreadHandedOff).is_empty(), "nothing left to move");
}

/// Review 1 P2-1 (#84620): a sign-in listed both by base name and by slug
/// (Carbon was), its base off and a slug of it on, keeps the model on, with
/// what a member said that slug can do, and the thread that runs it goes on.
/// Off in every form it stays off. What a member named by hand that draws or
/// is internal goes too.
#[test]
fn a_slug_that_was_on_turns_on_the_base_name_listed_beside_it() {
    let mut w = World::new();
    harnesses(&mut w);
    w.ok(w.member(), direct(&["gemini-4-carbon", "gemini-4-carbon-high", "gemini-4-carbon-low", "gemini-3.8-flash", "gemini-3.8-flash-high"]));
    let set = |model: &str, more: serde_json::Value| {
        let mut args = serde_json::json!({ "account": "Antigravity", "model": model });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Command::AccountSetModel(serde_json::from_value(args).unwrap())
    };
    for model in ["gemini-4-carbon", "gemini-4-carbon-low", "gemini-3.8-flash", "gemini-3.8-flash-high"] {
        w.ok(w.member(), set(model, serde_json::json!({ "enabled": false })));
    }
    for model in ["gemini-3.1-flash-image", "imagen-4", "gemini-nano-banana-3", "tab_flash_lite_preview"] {
        w.ok(w.member(), set(model, serde_json::json!({ "enabled": true })));
    }
    w.ok(w.member(), set("gemini-4-carbon-high", serde_json::json!({ "caps": { "supports_vision": false } })));
    let carbon: ThreadId = made(&thread_with(&mut w, "gemini-4-carbon-high", Some("antigravity")).unwrap());

    listed(&mut w, "Antigravity", &[("gemini-4-carbon", &["low", "medium", "high"]), ("gemini-3.8-flash", &["low", "medium", "high"])]);
    let row = account(&w, "Antigravity");
    assert_eq!(row.catalog.models.keys().map(String::as_str).collect::<Vec<_>>(), ["gemini-3.8-flash", "gemini-4-carbon"]);
    assert_eq!(row.models.keys().map(String::as_str).collect::<Vec<_>>(), ["gemini-4-carbon"], "on, as its slug was; 3.8 Flash off in both");
    let kept = &row.catalog.models["gemini-4-carbon"];
    assert!(kept.caps_set && !kept.caps.supports_vision, "as the member said of its slug: {kept:?}");
    assert_eq!(runs(&w, &carbon), on("antigravity", "gemini-4-carbon", Some("high")));
    assert_eq!(model(&w, "gemini-4-carbon").unwrap().accounts, ["Antigravity"], "served");
}

/// A slug another source serves as a model of its own keeps the work that
/// runs it there: only Antigravity's own goes on the base name.
#[test]
fn a_slug_another_source_serves_is_moved_for_antigravity_alone() {
    let mut w = World::new();
    harnesses(&mut w);
    w.harness("pi");
    w.ok(w.member(), direct(&["gemini-4-neon-high"]));
    w.ok(
        w.member(),
        Command::ApiProviderAdd(
            serde_json::from_value(serde_json::json!({
                "name": "Router", "preset": "custom", "base_url": "https://router.example", "wire": "openai_compatible",
                "models": { "gemini-4-neon-high": "" }, "harnesses": ["pi"], "verify": false, "credential": "keys/Router",
            }))
            .unwrap(),
        ),
    );
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "pi".into(), mode: pill_proto::AuthMode::Api, provider: Some("Router".into()) }));
    let pi: ThreadId = made(&thread_with(&mut w, "gemini-4-neon-high", Some("pi")).unwrap());
    let own: ThreadId = made(&thread_with(&mut w, "gemini-4-neon-high", Some("antigravity")).unwrap());
    listed(&mut w, "Antigravity", &[("gemini-4-neon", &["low", "high"])]);
    assert_eq!(runs(&w, &pi), on("pi", "gemini-4-neon-high", None), "Router's own model, still served");
    assert_eq!(runs(&w, &own), on("antigravity", "gemini-4-neon", Some("high")));
}
