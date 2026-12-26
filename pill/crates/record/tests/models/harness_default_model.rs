//! A thread or helper started in a harness that runs nothing without a
//! model (Claude Code, Pi and OpenCode fill `{model}` into every run's
//! variables; Antigravity only on an API provider), and named none, is
//! given one someone chose: its role's where that harness runs it, a
//! helper's parent's where the parent runs there, or the workspace's
//! default where it runs there. Nothing is picked by its name's order: with
//! none of those it is refused when it is made, naming the models that
//! harness runs (or saying none is up now, or none is set up), never made
//! to fail as it starts. A row made before its harness needed a model gets
//! one the same way as its next turn starts. A harness that runs with none
//! (Antigravity on its own sign-in leaves its model variables out) is left
//! as it was.
//!
//! Run with `cargo test -p pill-record --test models harness_default_model::`.

use crate::common;

use common::*;
use pill_proto::api::ApiWire;
use pill_proto::command::*;
use pill_proto::*;
use std::collections::BTreeMap;

/// A harness added with the settings its row keeps.
fn harness(w: &mut World, name: &str, settings: &[(&str, &str)]) {
    w.ok(
        w.member(),
        Command::HarnessAdd(HarnessAdd {
            name: name.into(),
            icon: None,
            version: "1".into(),
            from: String::new(),
            settings: settings.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            available: false,
        }),
    );
}

const CLAUDE_CODE: &[(&str, &str)] = &[
    ("env.ANTHROPIC_BASE_URL", "{address}"),
    ("env.ANTHROPIC_MODEL", "{model}"),
    ("account", r#"{"drop_env":["ANTHROPIC_BASE_URL","ANTHROPIC_AUTH_TOKEN"]}"#),
];

/// Claude Code as it ships: `{model}` in its variables, kept on its own
/// account.
fn claude_code(w: &mut World) {
    harness(w, "claude-code", CLAUDE_CODE);
}

/// Pi as it ships: `{model}` in its variables, on an API provider alone.
fn pi(w: &mut World) {
    harness(w, "pi", &[("env.PILL_MODEL", "{model}"), ("model_in_run_as", "pill/{model}")]);
}

/// OpenCode as it ships: `{model}` in its variables, on an API provider
/// alone.
fn opencode(w: &mut World) {
    harness(w, "opencode", &[("env.PILL_MODEL", "{model}")]);
}

/// Antigravity as it ships: its model variables left out on its own
/// sign-in.
fn antigravity(w: &mut World) {
    harness(
        w,
        "antigravity",
        &[
            ("env.AGY_LLM_GATEWAY_TIER_PRO", "{model}"),
            ("account", r#"{"drop_env":["AGY_LLM_GATEWAY_TIER_PRO"]}"#),
        ],
    );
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

fn api_provider(name: &str, wire: ApiWire, models: &[&str]) -> Command {
    Command::ApiProviderAdd(ApiProviderAdd {
        name: name.into(),
        preset: pill_proto::api::ApiPreset::Custom,
        label: None,
        base_url: Some("https://router.example".into()),
        wire: Some(wire),
        models: models.iter().map(|m| ((*m).to_owned(), String::new())).collect::<BTreeMap<_, _>>(),
        caps: BTreeMap::new(),
        harnesses: Some(Vec::new()),
        verify: false,
        credential: format!("keys/{name}"),
        key: None,
        secret_ref: None,
    })
}

/// `harness` runs on the API provider `provider`.
fn on_provider(w: &mut World, harness: &str, provider: &str) {
    w.ok(
        w.member(),
        Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode: AuthMode::Api, provider: Some(provider.into()) }),
    );
}

fn default_model(w: &mut World, model: &str, harness: &str) {
    w.ok(
        w.member(),
        Command::WorkspaceSetDefaultModel(SetDefaultModel { model: model.into(), harness: Some(harness.into()), effort: None, speed: None }),
    );
}

/// Claude Code on a Claude sign-in that serves two models, and Antigravity
/// on its own sign-in, whose model sorts ahead of them.
fn signed_in() -> World {
    let mut w = World::new();
    signs_in(&mut w);
    w
}

fn signs_in(w: &mut World) {
    w.place("The machine", 6);
    claude_code(w);
    antigravity(w);
    w.ok(w.member(), sign_in("Claude", "claude", &["claude-zeta", "claude-alpha"]));
    w.ok(w.member(), sign_in("Antigravity", "google-antigravity", &["a-gemini"]));
}

/// Pi and OpenCode on one API provider that serves two models, beside
/// [`signed_in`].
fn with_zen(w: &mut World) {
    pi(w);
    opencode(w);
    w.ok(w.member(), api_provider("zen", ApiWire::Anthropic, &["zen-small", "zen-large"]));
    on_provider(w, "pi", "zen");
    on_provider(w, "opencode", "zen");
}

fn create(w: &mut World, harness: Option<&str>, model: Option<&str>, role: Option<&RoleId>) -> Result<Applied, Rejected> {
    let mut create = new_thread(None, "A thread");
    create.harness = harness.map(str::to_owned);
    create.model = model.map(str::to_owned);
    create.role = role.cloned();
    w.send(w.member(), Command::ThreadCreate(create))
}

/// A thread the hub starts in `role`, on `harness`: a member names no
/// role, and a thread names a harness only as a member's tag allowed.
fn create_in_role(w: &mut World, harness: &str, role: &RoleId) -> Result<Applied, Rejected> {
    let mut create = new_thread(None, "A thread");
    create.harness = Some(harness.into());
    create.role = Some(role.clone());
    create.origin = Some(match w.member() {
        Actor::Member { member } => ThreadOrigin::Member { member },
        other => panic!("not a member: {other:?}"),
    });
    w.hub(Command::ThreadCreate(create))
}

fn row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// The model and harness a new thread's row says it runs on.
fn runs_on(w: &World, applied: &Applied) -> (Option<String>, Option<String>) {
    let thread = row(w, &made(applied));
    (thread.model, thread.harness)
}

fn on(model: Option<&str>, harness: &str) -> (Option<String>, Option<String>) {
    (model.map(str::to_owned), Some(harness.to_owned()))
}

fn threads(w: &World) -> usize {
    w.store.all::<Thread>().unwrap().len()
}

fn refused(result: Result<Applied, Rejected>, why: &str) {
    match result {
        Err(Rejected::Invalid { reason }) => assert_eq!(reason, why),
        other => panic!("not refused for want of a model: {other:?}"),
    }
}

const CLAUDE_MODELS: &str = "`claude-code` needs a model: name one of claude-alpha, claude-zeta";
const ZEN_MODELS: &str = "name one of zen-large, zen-small";

// ------------------------------------------------------------ thread.create

#[test]
fn a_harness_chosen_alone_with_no_default_there_is_refused_naming_what_it_runs() {
    let mut w = signed_in();
    let before = threads(&w);
    // Never the first by name: no model is picked that nobody chose. Not
    // Antigravity's, which Claude Code does not run.
    refused(create(&mut w, Some("claude-code"), None, None), CLAUDE_MODELS);
    assert_eq!(threads(&w), before, "a refused thread was made");
}

#[test]
fn the_workspace_default_applies_where_it_runs_in_that_harness() {
    let mut w = signed_in();
    // A default in another harness does not apply.
    default_model(&mut w, "a-gemini", "antigravity");
    refused(create(&mut w, Some("claude-code"), None, None), CLAUDE_MODELS);
    // One in that harness does.
    default_model(&mut w, "claude-zeta", "claude-code");
    let made = create(&mut w, Some("claude-code"), None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-zeta"), "claude-code"));
}

#[test]
fn a_roles_model_applies_only_where_the_harness_chosen_runs_it() {
    let mut w = signed_in();
    let zeta = w.role("zeta", |role| role.model = Some("claude-zeta".into()));
    let made = create_in_role(&mut w, "claude-code", &zeta).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-zeta"), "claude-code"));
    // A role on a model Claude Code does not run gives it none: refused
    // with no default there, the default where there is one.
    let gemini = w.role("gemini", |role| role.model = Some("a-gemini".into()));
    refused(create_in_role(&mut w, "claude-code", &gemini), CLAUDE_MODELS);
    default_model(&mut w, "claude-alpha", "claude-code");
    let made = create_in_role(&mut w, "claude-code", &gemini).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-alpha"), "claude-code"));
}

#[test]
fn a_role_that_names_only_a_templated_harness_takes_the_default_there() {
    let mut w = signed_in();
    let launch = w.project("Launch");
    let claude = w.role("claude", |role| {
        role.scope = Scope::Project { project: launch.clone() };
        role.harness = Some("claude-code".into());
    });
    // Its project's Hive starts it in that role: refused with no default.
    let hive = w.hive(&launch);
    let mut create = new_thread(Some(&launch), "A thread");
    create.role = Some(claude.clone());
    refused(w.send(World::agent(&hive), Command::ThreadCreate(create)), CLAUDE_MODELS);
    default_model(&mut w, "claude-zeta", "claude-code");
    let thread = w.thread_in(&launch, &claude, "A thread");
    let row = row(&w, &thread);
    assert_eq!((row.model, row.harness), on(Some("claude-zeta"), "claude-code"));
}

#[test]
fn a_model_named_is_kept() {
    let mut w = signed_in();
    let made = create(&mut w, Some("claude-code"), Some("claude-zeta"), None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-zeta"), "claude-code"));
}

#[test]
fn pi_and_opencode_name_their_providers_models_alone() {
    let mut w = signed_in();
    with_zen(&mut w);
    // Not Claude's, which sort first: they run their provider's alone.
    refused(create(&mut w, Some("pi"), None, None), &format!("`pi` needs a model: {ZEN_MODELS}"));
    refused(create(&mut w, Some("opencode"), None, None), &format!("`opencode` needs a model: {ZEN_MODELS}"));
    let made = create(&mut w, Some("opencode"), Some("zen-large"), None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-large"), "opencode"));
    default_model(&mut w, "zen-small", "pi");
    let made = create(&mut w, Some("pi"), None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "pi"));
    // The default is Pi's: OpenCode still names its own.
    refused(create(&mut w, Some("opencode"), None, None), &format!("`opencode` needs a model: {ZEN_MODELS}"));
}

#[test]
fn a_templated_harness_with_no_model_it_runs_says_none_is_set_up() {
    let mut w = World::new();
    claude_code(&mut w);
    pi(&mut w);
    antigravity(&mut w);
    w.ok(w.member(), sign_in("Antigravity", "google-antigravity", &["a-gemini"]));
    let before = threads(&w);
    refused(
        create(&mut w, Some("claude-code"), None, None),
        "`claude-code` needs a model, and none it runs is set up: set one up for it first",
    );
    // Pi with no API provider runs nothing at all.
    refused(create(&mut w, Some("pi"), None, None), "`pi` needs a model, and none it runs is set up: set one up for it first");
    assert_eq!(threads(&w), before, "a refused thread was made");
}

#[test]
fn with_none_it_runs_up_now_it_says_so_and_a_model_named_waits() {
    let mut w = signed_in();
    for model in ["claude-alpha", "claude-zeta"] {
        w.hub(Command::HubModelState(ModelStateSet { model: model.into(), state: ModelState::Limited { until: None } })).unwrap();
    }
    refused(
        create(&mut w, Some("claude-code"), None, None),
        "`claude-code` needs a model, and none it runs is up right now (claude-alpha, claude-zeta): name one to wait for it",
    );
    // Named, it is made, and waits for that model.
    let made = create(&mut w, Some("claude-code"), Some("claude-zeta"), None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-zeta"), "claude-code"));
}

#[test]
fn a_harness_that_runs_with_no_model_is_left_to_its_own_default() {
    // Antigravity on its own sign-in, and with nothing set up.
    let mut w = signed_in();
    let made = create(&mut w, Some("antigravity"), None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(None, "antigravity"));
    let mut w = World::new();
    antigravity(&mut w);
    // With `{model}` and a default of its own, the node fills in that one.
    harness(&mut w, "own-default", &[("env.MODEL", "{model}"), ("models.default", "big")]);
    harness(&mut w, "plain", &[("env.X", "1")]);
    for name in ["antigravity", "own-default", "plain"] {
        let made = create(&mut w, Some(name), None, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(runs_on(&w, &made), on(None, name), "{name}");
    }
}

#[test]
fn antigravity_on_an_api_provider_needs_a_model() {
    let mut w = signed_in();
    w.ok(w.member(), api_provider("router-gemini", ApiWire::Gemini, &["router/gemini-pro"]));
    on_provider(&mut w, "antigravity", "router-gemini");
    // Its model variables are filled in there: it runs nothing without one.
    refused(create(&mut w, Some("antigravity"), None, None), "`antigravity` needs a model: name one of router/gemini-pro");
    default_model(&mut w, "router/gemini-pro", "antigravity");
    let made = create(&mut w, Some("antigravity"), None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("router/gemini-pro"), "antigravity"));
}

// ---------------------------------------------------------------- helpers

/// A thread the member starts on `model` in `harness`, running.
fn running(w: &mut World, harness: &str, model: Option<&str>) -> ThreadId {
    let parent: ThreadId = made(&create(w, Some(harness), model, None).unwrap());
    wants(w, &parent);
    parent
}

/// A turn of `thread` is asked for, and starts.
fn wants(w: &mut World, thread: &ThreadId) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
}

fn helper(parent: &ThreadId, harness: Option<&str>, model: Option<&str>) -> Command {
    Command::HubHelperWanted(HelperWanted {
        id: None,
        parent: parent.clone(),
        title: "A helper".into(),
        role: None,
        role_name: None,
        harness: harness.map(str::to_owned),
        model: model.map(str::to_owned),
        item: None,
        no_queue: false,
        wait_mode: None,
    })
}

/// A later task for the helper `id` of `parent`.
fn again(parent: &ThreadId, id: &ThreadId) -> Command {
    Command::HubHelperWanted(HelperWanted {
        id: Some(id.clone()),
        parent: parent.clone(),
        title: "A helper".into(),
        role: None,
        role_name: None,
        harness: None,
        model: None,
        item: None,
        no_queue: false,
        wait_mode: None,
    })
}

#[test]
fn a_helper_in_its_parents_harness_runs_on_its_parents_model() {
    let mut w = signed_in();
    let parent = running(&mut w, "claude-code", Some("claude-zeta"));
    let made = w.hub(helper(&parent, Some("claude-code"), None)).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-zeta"), "claude-code"));
}

#[test]
fn a_helper_in_another_harness_takes_the_default_there_or_is_refused() {
    let mut w = signed_in();
    let parent = running(&mut w, "antigravity", Some("a-gemini"));
    let before = threads(&w);
    refused(w.hub(helper(&parent, Some("claude-code"), None)), CLAUDE_MODELS);
    assert_eq!(threads(&w), before, "a refused helper left a row");
    default_model(&mut w, "claude-zeta", "claude-code");
    let made = w.hub(helper(&parent, Some("claude-code"), None)).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-zeta"), "claude-code"));
}

#[test]
fn a_helpers_model_named_is_kept() {
    let mut w = signed_in();
    let parent = running(&mut w, "claude-code", Some("claude-zeta"));
    let made = w.hub(helper(&parent, Some("claude-code"), Some("claude-alpha"))).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-alpha"), "claude-code"));
}

#[test]
fn a_pi_helper_runs_on_its_pi_parents_model_and_names_its_providers_otherwise() {
    let mut w = signed_in();
    with_zen(&mut w);
    let pi_parent = running(&mut w, "pi", Some("zen-large"));
    let made = w.hub(helper(&pi_parent, Some("pi"), None)).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-large"), "pi"));
    // A Claude Code parent's model is not Pi's to run.
    let claude_parent = running(&mut w, "claude-code", Some("claude-zeta"));
    refused(w.hub(helper(&claude_parent, Some("pi"), None)), &format!("`pi` needs a model: {ZEN_MODELS}"));
}

#[test]
fn a_helper_whose_role_has_a_model_runs_on_it() {
    let mut w = signed_in();
    let zeta = w.role("zeta", |role| role.model = Some("claude-zeta".into()));
    let parent = running(&mut w, "antigravity", Some("a-gemini"));
    let mut wanted = helper(&parent, Some("claude-code"), None);
    if let Command::HubHelperWanted(h) = &mut wanted {
        h.role = Some(zeta);
    }
    // Not refused for want of a default: its role's model is the one.
    let made = w.hub(wanted).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-zeta"), "claude-code"));
}

#[test]
fn a_helper_with_no_model_it_runs_is_refused_and_leaves_no_row() {
    let mut w = World::new();
    w.place("The machine", 6);
    claude_code(&mut w);
    antigravity(&mut w);
    let parent = running(&mut w, "antigravity", None);
    let before = threads(&w);
    refused(
        w.hub(helper(&parent, Some("claude-code"), None)),
        "`claude-code` needs a model, and none it runs is set up: set one up for it first",
    );
    assert_eq!(threads(&w), before, "a refused helper left a row");
    // One in Antigravity, which runs with none, starts as it did.
    let made = w.hub(helper(&parent, Some("antigravity"), None)).unwrap();
    assert_eq!(runs_on(&w, &made), on(None, "antigravity"));
}

// ------------------------------------------------- rows made before (backstop)

/// [`signed_in`], with Claude Code not yet filling in a model: threads made
/// in it now have none.
fn before_it_needed_one() -> World {
    let mut w = World::new();
    w.place("The machine", 6);
    harness(&mut w, "claude-code", &[("env.ANTHROPIC_BASE_URL", "{address}")]);
    antigravity(&mut w);
    w.ok(w.member(), sign_in("Claude", "claude", &["claude-zeta", "claude-alpha"]));
    w.ok(w.member(), sign_in("Antigravity", "google-antigravity", &["a-gemini"]));
    w
}

/// Claude Code fills in a model from now on.
fn now_it_needs_one(w: &mut World) {
    let settings = CLAUDE_CODE.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    w.ok(w.member(), Command::HarnessSet(HarnessSet { harness: "claude-code".into(), settings }));
}

#[test]
fn a_thread_left_with_no_model_gets_one_as_its_next_turn_starts() {
    let mut w = before_it_needed_one();
    let thread: ThreadId = made(&create(&mut w, Some("claude-code"), None, None).unwrap());
    assert_eq!(row(&w, &thread).model, None);
    now_it_needs_one(&mut w);
    default_model(&mut w, "claude-zeta", "claude-code");
    wants(&mut w, &thread);
    let row = row(&w, &thread);
    assert_eq!((row.model, row.harness), on(Some("claude-zeta"), "claude-code"));
}

#[test]
fn a_helper_left_with_no_model_is_refused_or_given_one_on_its_next_task() {
    let mut w = before_it_needed_one();
    let parent = running(&mut w, "antigravity", Some("a-gemini"));
    let helper_id: ThreadId = made(&w.hub(helper(&parent, Some("claude-code"), None)).unwrap());
    assert_eq!(row(&w, &helper_id).model, None);
    w.hub(Command::HubTurnEnded(OnThread { thread: helper_id.clone() })).unwrap();
    now_it_needs_one(&mut w);
    // Its next task, with no model to give it: refused, saying why, not
    // started to fail.
    refused(w.hub(again(&parent, &helper_id)), CLAUDE_MODELS);
    assert_ne!(row(&w, &helper_id).state, ThreadState::Running);
    // With a default there, it starts on it, and its row says so.
    default_model(&mut w, "claude-zeta", "claude-code");
    let applied = w.hub(again(&parent, &helper_id)).unwrap();
    assert_eq!(applied.output, Output::Started);
    let row = row(&w, &helper_id);
    assert_eq!((row.model, row.harness), on(Some("claude-zeta"), "claude-code"));
}

// ------------------------------- a default model two or more harnesses run

/// Sets the workspace's default model, naming `harness` or none.
fn set_default(w: &mut World, model: &str, harness: Option<&str>) -> Result<Applied, Rejected> {
    set_default_at(w, model, harness, None)
}

fn set_default_at(w: &mut World, model: &str, harness: Option<&str>, effort: Option<&str>) -> Result<Applied, Rejected> {
    w.send(
        w.member(),
        Command::WorkspaceSetDefaultModel(SetDefaultModel { model: model.into(), harness: harness.map(str::to_owned), effort: effort.map(str::to_owned), speed: None }),
    )
}

fn set_assistant(w: &mut World, model: &str, harness: Option<&str>, effort: Option<&str>) -> Result<Applied, Rejected> {
    w.send(
        w.member(),
        Command::WorkspaceSetAssistantModel(SetDefaultModel { model: model.into(), harness: harness.map(str::to_owned), effort: effort.map(str::to_owned), speed: None }),
    )
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn needs_harness(result: Result<Applied, Rejected>, harnesses: &[&str]) {
    match result {
        Err(Rejected::HarnessNeeded { model, harnesses: named }) => {
            assert_eq!(model, "zen-small");
            assert_eq!(named, harnesses.iter().map(|h| (*h).to_owned()).collect::<Vec<_>>());
        }
        other => panic!("not refused for want of a harness: {other:?}"),
    }
}

/// [`signed_in`], with Pi (its row made first) and then OpenCode, and the
/// API provider `zen` that Pi alone runs on yet.
fn zen_on_pi_alone() -> World {
    let mut w = signed_in();
    zen_goes_on_pi(&mut w);
    w
}

fn zen_goes_on_pi(w: &mut World) {
    pi(w);
    opencode(w);
    w.ok(w.member(), api_provider("zen", ApiWire::Anthropic, &["zen-small", "zen-large"]));
    on_provider(w, "pi", "zen");
}

/// A workspace whose default model names no harness, set while Pi alone
/// ran it; OpenCode runs it too now (zen routed to it): a state today's
/// commands reach, not only an old record's.
fn ambiguous_default() -> World {
    let mut w = zen_on_pi_alone();
    set_default(&mut w, "zen-small", None).unwrap();
    on_provider(&mut w, "opencode", "zen");
    let default = workspace(&w).default_model.unwrap();
    assert_eq!((default.model.as_str(), default.harness), ("zen-small", None), "the record keeps what was set");
    w
}

#[test]
fn a_default_that_names_no_harness_runs_in_the_oldest_row_of_those_that_run_it() {
    let mut w = ambiguous_default();
    // Pi's row is older than OpenCode's: Pi, though OpenCode sorts first by
    // name. Never (no model, no harness).
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "pi"));
    // A harness chosen alone takes the default where it runs it there:
    // either of them.
    let made = create(&mut w, Some("pi"), None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "pi"));
    let made = create(&mut w, Some("opencode"), None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "opencode"));
}

#[test]
fn the_oldest_row_decides_not_the_name() {
    // OpenCode's row made first this time: it is OpenCode.
    let mut w = signed_in();
    opencode(&mut w);
    pi(&mut w);
    w.ok(w.member(), api_provider("zen", ApiWire::Anthropic, &["zen-small"]));
    on_provider(&mut w, "opencode", "zen");
    set_default(&mut w, "zen-small", None).unwrap();
    on_provider(&mut w, "pi", "zen");
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "opencode"));
}

/// A harness shipped as a default: the hub makes its row only available,
/// before any is added.
fn shipped(w: &mut World, name: &str) {
    w.ok(
        w.member(),
        Command::HarnessAdd(HarnessAdd { name: name.into(), icon: None, version: "1".into(), from: String::new(), settings: BTreeMap::new(), available: true }),
    );
    assert_eq!(w.store.find::<Harness>(name).unwrap().unwrap().state, HarnessStatus::Available);
}

#[test]
fn shipped_harnesses_go_in_the_order_they_ship_whichever_was_added_first() {
    // As on a real hub: every shipped harness's row is made at its start,
    // in the order they ship (by name), and adding one keeps its row.
    let mut w = signed_in();
    shipped(&mut w, "opencode");
    shipped(&mut w, "pi");
    // Pi added, and routed to zen, first; OpenCode after.
    pi(&mut w);
    w.ok(w.member(), api_provider("zen", ApiWire::Anthropic, &["zen-small"]));
    on_provider(&mut w, "pi", "zen");
    set_default(&mut w, "zen-small", None).unwrap();
    opencode(&mut w);
    on_provider(&mut w, "opencode", "zen");
    assert_eq!(w.store.find::<Harness>("opencode").unwrap().unwrap().state, HarnessStatus::Added);
    // OpenCode's row is the older: OpenCode, though Pi was added first.
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "opencode"));
}

#[test]
fn a_thread_left_with_no_model_and_no_harness_runs_on_the_default_at_its_next_turn() {
    // Made while nothing ran: no model, no harness.
    let mut w = World::new();
    let thread: ThreadId = made(&create(&mut w, None, None, None).unwrap());
    assert_eq!((row(&w, &thread).model, row(&w, &thread).harness), (None, None));
    signs_in(&mut w);
    zen_goes_on_pi(&mut w);
    // A default naming no harness, set while Pi alone ran it; two run it
    // now.
    set_default(&mut w, "zen-small", None).unwrap();
    on_provider(&mut w, "opencode", "zen");
    wants(&mut w, &thread);
    let row = row(&w, &thread);
    assert_eq!((row.model, row.harness), on(Some("zen-small"), "pi"));
}

#[test]
fn a_default_naming_no_harness_is_refused_where_two_or_more_run_it() {
    let mut w = zen_on_pi_alone();
    on_provider(&mut w, "opencode", "zen");
    needs_harness(set_default(&mut w, "zen-small", None), &["opencode", "pi"]);
    assert_eq!(workspace(&w).default_model, None, "a refused default was kept");
    // The Assistant's model is chosen the same way.
    needs_harness(set_assistant(&mut w, "zen-small", None, None), &["opencode", "pi"]);
    assert_eq!(workspace(&w).assistant_model, None);
    // Named, either is taken, and threads run there.
    set_default(&mut w, "zen-small", Some("opencode")).unwrap();
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "opencode"));
    // Switching to the other one named is taken too.
    set_default(&mut w, "zen-small", Some("pi")).unwrap();
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "pi"));
}

#[test]
fn a_stored_default_naming_no_harness_may_be_sent_again_to_change_its_effort() {
    let mut w = ambiguous_default();
    // The same again: as it is.
    let same = set_default(&mut w, "zen-small", None).unwrap();
    assert!(matches!(same.output, Output::Skipped { .. }), "{same:?}");
    // Its effort alone: taken, still naming no harness, still run in Pi.
    set_default_at(&mut w, "zen-small", None, Some("high")).unwrap();
    let default = workspace(&w).default_model.unwrap();
    assert_eq!((default.model.as_str(), default.harness, default.effort.as_deref()), ("zen-small", None, Some("high")));
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "pi"));
    // Another model two harnesses run, naming none: refused.
    match set_default(&mut w, "zen-large", None) {
        Err(Rejected::HarnessNeeded { model, .. }) => assert_eq!(model, "zen-large"),
        other => panic!("not refused for want of a harness: {other:?}"),
    }
    // The Assistant, with no model of its own, runs on the default, which
    // its picker shows: its effort may be set on it with no harness named.
    set_assistant(&mut w, "zen-small", None, Some("low")).unwrap();
    let assistant = workspace(&w).assistant_model.unwrap();
    assert_eq!((assistant.harness, assistant.effort.as_deref()), (None, Some("low")));
    let again = set_assistant(&mut w, "zen-small", None, Some("low")).unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }), "{again:?}");
    set_assistant(&mut w, "zen-small", None, Some("high")).unwrap();
    assert_eq!(workspace(&w).assistant_model.unwrap().effort.as_deref(), Some("high"));
}

#[test]
fn a_default_one_harness_runs_needs_none_named() {
    let mut w = zen_on_pi_alone();
    // Claude Code alone runs Claude's: no harness named, it is Claude Code.
    set_default(&mut w, "claude-zeta", None).unwrap();
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-zeta"), "claude-code"));
    // Pi alone runs zen's yet: Pi.
    set_default(&mut w, "zen-small", None).unwrap();
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "pi"));
}

#[test]
fn a_default_naming_its_harness_is_kept_whatever_else_runs_it() {
    let mut w = zen_on_pi_alone();
    set_default(&mut w, "zen-small", Some("pi")).unwrap();
    on_provider(&mut w, "opencode", "zen");
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "pi"));
    // One the harness named does not run is refused, as before.
    match set_default(&mut w, "zen-small", Some("claude-code")) {
        Err(Rejected::Invalid { reason }) => assert_eq!(reason, "the harness `claude-code` does not run `zen-small`"),
        other => panic!("not refused: {other:?}"),
    }
}

// ------------------------------------------- a new project's Hive and workhorse

fn project_on(w: &mut World, hive: Option<RoleModel>, workhorse: Option<RoleModel>) -> Result<Applied, Rejected> {
    w.send(w.member(), Command::ProjectCreate(ProjectCreate { id: None, name: "Launch".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive, workhorse }))
}

fn role_model(model: &str, harness: Option<&str>) -> Option<RoleModel> {
    Some(RoleModel { model: model.into(), harness: harness.map(str::to_owned), effort: None, speed: None, source: None })
}

/// The model and harness of the project's role `kind`.
fn role_on(w: &World, project: &ProjectId, kind: ProjectRole) -> (Option<String>, Option<String>) {
    let role: Role = w.store.find(w.project_role(project, kind).as_str()).unwrap().unwrap();
    (role.model, role.harness)
}

#[test]
fn a_project_given_the_stored_default_runs_its_roles_where_threads_would() {
    let mut w = ambiguous_default();
    // As the New Project dialog and a member's `project.create` with no
    // roles pass it: as stored, naming no harness.
    let default = workspace(&w).default_model.unwrap();
    let as_stored = role_model(&default.model, default.harness.as_deref());
    let project: ProjectId = made(&project_on(&mut w, as_stored.clone(), as_stored).unwrap());
    assert_eq!(role_on(&w, &project, ProjectRole::Hive), on(Some("zen-small"), "pi"));
    assert_eq!(role_on(&w, &project, ProjectRole::Workhorse), on(Some("zen-small"), "pi"));
    // One that names its harness keeps it.
    let project: ProjectId = made(&project_on(&mut w, role_model("zen-small", Some("opencode")), None).unwrap());
    assert_eq!(role_on(&w, &project, ProjectRole::Hive), on(Some("zen-small"), "opencode"));
    assert_eq!(role_on(&w, &project, ProjectRole::Workhorse), (None, None));
    // One harness alone runs Claude's: the role names none, as before (its
    // threads run in that one).
    let project: ProjectId = made(&project_on(&mut w, role_model("claude-zeta", None), None).unwrap());
    assert_eq!(role_on(&w, &project, ProjectRole::Hive), (Some("claude-zeta".to_owned()), None));
}

#[test]
fn a_project_role_on_a_model_one_added_and_one_only_available_harness_name_runs_in_the_added() {
    let mut w = World::new();
    w.place("The machine", 6);
    w.harness("kept");
    shipped(&mut w, "parked");
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "mixed".into(),
            names: ModelNames {
                harnesses: ["kept", "parked"].iter().map(|h| HarnessName { harness: (*h).into(), name: format!("mixed-in-{h}") }).collect(),
                providers: Vec::new(),
            },
            efforts: Vec::new(),
            accounts: Vec::new(),
        }),
    );
    // One added harness runs it: a default naming none is taken.
    set_default(&mut w, "mixed", None).unwrap();
    let default = workspace(&w).default_model.unwrap();
    let project: ProjectId = made(&project_on(&mut w, role_model(&default.model, None), role_model(&default.model, None)).unwrap());
    assert_eq!(role_on(&w, &project, ProjectRole::Hive), on(Some("mixed"), "kept"));
    assert_eq!(role_on(&w, &project, ProjectRole::Workhorse), on(Some("mixed"), "kept"));
}

/// The last account serving a Hive's model goes: the model goes with it, and
/// the role keeps its harness alone. Its next turn stays in that harness
/// with no model, never put on one nobody chose; and the app is told that
/// harness runs nothing so, to hold the send back and offer a model.
#[test]
fn a_hive_left_with_its_harness_alone_is_said_to_need_a_model() {
    let mut w = signed_in();
    let launch: ProjectId = made(&project_on(&mut w, role_model("claude-zeta", Some("claude-code")), None).unwrap());
    let talk = w.discussion(&launch, "Plan");
    w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
    assert_eq!(role_on(&w, &launch, ProjectRole::Hive), on(None, "claude-code"), "the premise");
    assert!(w.store.workspace_default().unwrap().is_some(), "the premise: Antigravity's still runs");
    assert!(w.store.harnesses_needing_a_model().unwrap().contains(&"claude-code".to_owned()));
    assert!(!w.store.harnesses_needing_a_model().unwrap().contains(&"antigravity".to_owned()), "it brings its own");
    wants(&mut w, &talk);
    let ran = row(&w, &talk);
    assert_eq!((ran.model, ran.harness), on(None, "claude-code"));
}

// ------------------------------------------------------------- the Assistant

fn assistant_line(w: &mut World) -> ThreadId {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some("dev.pill.sendblue".into()),
            assistant: true,
            member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
            ..ChannelAdd::default()
        }),
    );
    workspace(w).assistant_thread.unwrap()
}

#[test]
fn the_assistant_on_a_default_that_names_no_harness_runs_in_the_oldest_row() {
    let mut w = ambiguous_default();
    let mine = assistant_line(&mut w);
    wants(&mut w, &mine);
    let row = row(&w, &mine);
    assert_eq!((row.model, row.harness), on(Some("zen-small"), "pi"));
}

#[test]
fn a_live_assistant_conversation_keeps_its_harness_when_another_comes_to_run_its_model() {
    // OpenCode alone runs zen's when the default is set: the Assistant's
    // thread starts there.
    let mut w = signed_in();
    pi(&mut w);
    opencode(&mut w);
    w.ok(w.member(), api_provider("zen", ApiWire::Anthropic, &["zen-small"]));
    on_provider(&mut w, "opencode", "zen");
    set_default(&mut w, "zen-small", None).unwrap();
    let mine = assistant_line(&mut w);
    wants(&mut w, &mine);
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("zen-small"), "opencode"));
    w.hub(Command::HubTurnEnded(OnThread { thread: mine.clone() })).unwrap();
    // Pi, an older row, runs it too now: new threads go there, but the
    // conversation stays in OpenCode, which still runs it.
    on_provider(&mut w, "pi", "zen");
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "pi"));
    wants(&mut w, &mine);
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("zen-small"), "opencode"));
    w.hub(Command::HubTurnEnded(OnThread { thread: mine.clone() })).unwrap();
    // Its effort changed alone moves nothing either.
    set_default_at(&mut w, "zen-small", None, Some("high")).unwrap();
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("zen-small"), "opencode"));
    // Once OpenCode no longer runs it, it goes on in the one that does.
    w.ok(w.member(), api_provider("other", ApiWire::Anthropic, &["other-model"]));
    on_provider(&mut w, "opencode", "other");
    wants(&mut w, &mine);
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("zen-small"), "pi"));
}

/// `itm_01MACYFYMJ6NHAJXGQQYK3QRFM` (`#44681` n-2): the Assistant's model
/// names no harness and two or more run it (`AssistantPick::Running`, read
/// once for every thread `move_assistant` moves): a following conversation
/// already on it, in one of them that still runs it, keeps its own harness
/// when the Assistant comes back to that model from another, though a new
/// thread goes to the oldest row's.
#[test]
fn a_conversation_on_the_assistants_model_keeps_its_harness_as_the_assistant_comes_back_to_it() {
    // OpenCode alone runs zen's when the default is set; Pi, an older
    // row, then too: the conversation is in OpenCode, new threads in Pi.
    let mut w = signed_in();
    pi(&mut w);
    opencode(&mut w);
    w.ok(w.member(), api_provider("zen", ApiWire::Anthropic, &["zen-small"]));
    on_provider(&mut w, "opencode", "zen");
    set_default(&mut w, "zen-small", None).unwrap();
    let mine = assistant_line(&mut w);
    wants(&mut w, &mine);
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("zen-small"), "opencode"));
    on_provider(&mut w, "pi", "zen");
    // The Assistant goes onto Claude's model while a turn runs: its row
    // moves at the next turn, not now, so it is still on zen in OpenCode.
    set_assistant(&mut w, "claude-zeta", Some("claude-code"), None).unwrap();
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("zen-small"), "opencode"), "a turn runs: not moved");
    w.hub(Command::HubTurnEnded(OnThread { thread: mine.clone() })).unwrap();
    // Back to the default before its next turn: what it ran on moves
    // (Claude's to zen's), but the conversation, on zen's in OpenCode,
    // which still runs it, stays there, never moved to Pi.
    set_assistant(&mut w, "", None, None).unwrap();
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("zen-small"), "opencode"), "kept its own harness");
    wants(&mut w, &mine);
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("zen-small"), "opencode"));
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("zen-small"), "pi"), "a new thread: the oldest row's");
}

/// `itm_01MACYFYMJ6NHAJXGQQYK3QRFM` (`#44681` n-3): a default stored with
/// no harness (set while Claude Code alone ran it) that two harnesses run
/// now, one of them on pill-router (Antigravity, leased it by the grant
/// broker), runs in the one off it, Claude Code, for the Assistant as for a
/// thread made on it: never no model for there being two.
#[test]
fn the_assistant_on_a_default_two_run_one_off_pill_router_runs_in_that_one() {
    use pill_proto::api::PillRouterWire::{Anthropic, AntigravityGrant};
    let mut w = World::new();
    w.place("The machine", 6);
    for harness in ["antigravity", "claude-code"] {
        w.harness(harness);
    }
    w.account("main");
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "claude-code".into(), mode: AuthMode::Api, provider: Some("main".into()) }));
    for model in ["claude-opus-5-5", "claude-haiku-5-5"] {
        w.ok(w.member(), Command::ModelAdd(ModelAdd { name: model.into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["main".into()] }));
    }
    // Claude Code alone runs it: no harness named.
    set_default(&mut w, "claude-opus-5-5", None).unwrap();
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: "http://127.0.0.1:8317".into(), enabled: None, verify: true, has_key: false, key: None, secret_ref: None }));
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "antigravity".into(), mode: AuthMode::PillRouter, provider: None }));
    let leased = PillRouterModel {
        id: "claude-opus-5-5".into(),
        aliases: Vec::new(),
        wires: vec![Anthropic, AntigravityGrant],
        harnesses: Vec::new(),
        available: true,
        http_tools_supported: true,
        enabled: true,
        efforts: Vec::new(),
        tier_kinds: Vec::new(),
        speeds: Vec::new(),
        default_speed: None,
        input: None,
    };
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None, status: PillRouterStatus { ok: true, ..Default::default() }, models: vec![leased] })).unwrap();
    // Both run it now; a thread made on the default runs off pill-router.
    let made = create(&mut w, None, None, None).unwrap();
    assert_eq!(runs_on(&w, &made), on(Some("claude-opus-5-5"), "claude-code"));
    // The Assistant on another model, then back on the default: its
    // conversation moves onto the default in Claude Code.
    let mine = assistant_line(&mut w);
    set_assistant(&mut w, "claude-haiku-5-5", Some("claude-code"), None).unwrap();
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("claude-haiku-5-5"), "claude-code"));
    set_assistant(&mut w, "", None, None).unwrap();
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("claude-opus-5-5"), "claude-code"), "moved onto the default");
    wants(&mut w, &mine);
    assert_eq!((row(&w, &mine).model, row(&w, &mine).harness), on(Some("claude-opus-5-5"), "claude-code"));
}

// ------------------------------------------- the default, of what runs now

/// Antigravity's models as pill-router's grant broker leases them, by base
/// name: one that only makes pictures sorts first.
const BROKERED: &[&str] = &["gemini-3.1-flash-image", "gemini-3.1-pro", "gemini-4-neon"];

fn broker(models: &[&str]) -> Command {
    Command::HubAntigravityBroker(AntigravityBroker {
        on: !models.is_empty(),
        models: models.iter().map(|m| ((*m).to_owned(), (*m).to_owned())).collect(),
        efforts: Default::default(),
    })
}

/// A hub told of the grant broker before any harness is added: its models
/// are up, the earliest the record has, and no harness runs them yet.
fn brokered(models: &[&str]) -> World {
    let mut w = World::new();
    w.place("The machine", 6);
    w.hub(broker(models)).unwrap();
    for name in models {
        let row = w.store.find::<Model>(name).unwrap().unwrap_or_else(|| panic!("{name} is made"));
        assert_eq!(row.state, ModelState::Up, "{name}");
    }
    w
}

fn workspace_default(w: &World) -> Option<(String, Option<String>)> {
    w.store.workspace_default().unwrap().map(|d| (d.model, d.harness))
}

/// Claude Code on a Claude sign-in, after the broker's models came up.
fn with_claude(w: &mut World) {
    claude_code(w);
    w.ok(w.member(), sign_in("Claude", "claude", &["claude-zeta"]));
}

#[test]
fn with_no_harness_added_the_brokers_models_are_no_default() {
    let w = brokered(BROKERED);
    assert_eq!(workspace_default(&w), None, "no added harness runs the broker's models");
}

#[test]
fn with_claude_code_alone_the_default_is_its_model_never_the_brokers() {
    let mut w = brokered(BROKERED);
    with_claude(&mut w);
    let (model, harness) = workspace_default(&w).expect("Claude Code's model");
    assert_eq!(model, "claude-zeta");
    assert!(matches!(harness.as_deref(), None | Some("claude-code")), "{harness:?}");
}

#[test]
fn with_antigravity_added_the_default_is_a_gemini_that_chats() {
    let mut w = brokered(BROKERED);
    w.harness("antigravity");
    let (model, harness) = workspace_default(&w).expect("a Gemini that runs");
    assert_ne!(model, "gemini-3.1-flash-image", "a model that only makes pictures is never a default");
    assert!(["gemini-3.1-pro", "gemini-4-neon"].contains(&model.as_str()), "{model}");
    assert!(matches!(harness.as_deref(), None | Some("antigravity")), "{harness:?}");
}

#[test]
fn with_only_a_picture_model_brokered_there_is_no_default() {
    let mut w = brokered(&["gemini-3.1-flash-image"]);
    w.harness("antigravity");
    assert_eq!(workspace_default(&w), None);
}

#[test]
fn a_members_default_that_no_longer_runs_gives_none_never_another_model() {
    let mut w = brokered(BROKERED);
    w.harness("antigravity");
    default_model(&mut w, "gemini-3.1-pro", "antigravity");
    assert_eq!(workspace_default(&w), Some(("gemini-3.1-pro".into(), Some("antigravity".into()))));
    // Claude Code comes to run a model of its own; Antigravity, which ran
    // the member's choice, is removed.
    with_claude(&mut w);
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "antigravity".into() }));
    let kept = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().and_then(|ws| ws.default_model).map(|d| d.model);
    assert_eq!(kept.as_deref(), Some("gemini-3.1-pro"), "the member's choice is kept");
    assert_eq!(workspace_default(&w), None, "never Claude Code's in its place");
}

/// One of the Assistant's threads that follows its model, made while no
/// added harness runs the broker's models, has none. Once Claude Code comes
/// to run a model, its next turn starts there (`model_for`); once
/// Antigravity is added, on a Gemini that chats, never the broker's picture
/// model. Once the member then makes Claude's the default, it moves between
/// turns at once (`move_assistant`).
#[test]
fn a_following_assistant_thread_moves_onto_what_runs_once_its_harness_is_added() {
    let mut w = brokered(BROKERED);
    let mine = assistant_line(&mut w);
    let made = row(&w, &mine);
    assert_eq!(made.follows_assistant, Some(true), "{made:?}");
    assert_eq!((made.model.as_deref(), made.harness.as_deref()), (None, None), "no added harness runs the broker's models");
    with_claude(&mut w);
    wants(&mut w, &mine);
    let started = row(&w, &mine);
    assert_eq!((started.model, started.harness), on(Some("claude-zeta"), "claude-code"), "never gemini-3.1-flash-image");
    w.hub(Command::HubTurnEnded(OnThread { thread: mine.clone() })).unwrap();
    w.harness("antigravity");
    wants(&mut w, &mine);
    let gemini = row(&w, &mine);
    let model = gemini.model.clone().expect("a model");
    assert_ne!(model, "gemini-3.1-flash-image", "a model that only makes pictures is never the Assistant's");
    assert!(["gemini-3.1-pro", "gemini-4-neon"].contains(&model.as_str()), "{model}");
    assert_eq!(gemini.harness.as_deref(), Some("antigravity"));
    w.hub(Command::HubTurnEnded(OnThread { thread: mine.clone() })).unwrap();
    default_model(&mut w, "claude-zeta", "claude-code");
    let moved = row(&w, &mine);
    assert_eq!((moved.model, moved.harness), on(Some("claude-zeta"), "claude-code"), "moved between turns");
    assert_eq!(moved.follows_assistant, Some(true));
}

fn in_app_plugin() -> PluginInstall {
    let words = |all: &[&str]| all.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    PluginInstall {
        id: IN_APP_PLUGIN_ID.into(),
        name: "In-app".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:in-app".into(),
        source: PluginSource::BuiltIn,
        package: "in-process://dev.pill.inapp".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers {
            audience: Audience::SelfOnly,
            addresses: words(&["user_id"]),
            voices: false,
            direct_features: words(&["reaction", "typing", "read_receipt", "reply_to", "edit", "delete"]),
            group_features: Vec::new(),
            send_parts: words(&["text", "image", "file", "reaction", "typing", "read_receipt"]),
        },
    }
}

#[test]
fn the_assistant_thread_runs_claude_codes_model_never_one_no_added_harness_runs() {
    let mut w = brokered(BROKERED);
    with_claude(&mut w);
    w.hub(Command::HubPluginBuiltIn(in_app_plugin())).unwrap();
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "In-app".into(), plugin: Some(IN_APP_PLUGIN_ID.into()), ..ChannelAdd::default() }));
    w.ok(
        w.member(),
        Command::ChannelInAppSend(ChannelInAppSend { channel: "In-app".into(), text: "Hello".into(), attachments: Vec::new(), reply_to: None, client_msg_id: None, stored: Vec::new() }),
    );
    let thread = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the member's assistant thread");
    let row = row(&w, &thread);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("claude-zeta"), Some("claude-code")), "{row:?}");
}
