//! A model's speeds (service tiers) and the speed a thread, a role or the
//! default model is picked at: Codex's `service_tiers` land on the rows its
//! sign-in serves and pill-router's `/v1/capabilities` speeds on its own
//! rows (its `default_speed` never anywhere a pick reads); a pick is one the
//! model offers, canonical, `standard` on a model whose speeds are not
//! known; and a speed faster than `standard` is the member's alone to pick.

use crate::common;

use common::*;
use pill_proto::api::*;
use pill_proto::catalog::FoundModel;
use pill_proto::command::*;
use pill_proto::*;

fn world() -> World {
    let mut w = World::new();
    w.place("The machine", 6);
    w.harness("codex");
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "Codex".into(),
            provider: "codex".into(),
            kind: AccountKind::SignIn,
            plan: "Pro".into(),
            format: "responses".into(),
            address: "https://chatgpt.com/backend-api/codex".into(),
            credential: String::new(),
            key_in: None,
            models: Default::default(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    discovered(&mut w, vec![found("gpt-6-sol", &["standard", "fast", "ultrafast"]), found("gpt-6-luna", &["standard"]), found("mystery-model", &[])]);
    w
}

fn found(name: &str, speeds: &[&str]) -> FoundModel {
    FoundModel { name: name.into(), speeds: speeds.iter().map(|s| (*s).to_owned()).collect(), ..FoundModel::default() }
}

fn discovered(w: &mut World, models: Vec<FoundModel>) {
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "Codex".into(), models, error: None, hidden: Vec::new() })).unwrap();
}

fn model_row(w: &World, name: &str) -> Model {
    w.store.find::<Model>(name).unwrap().unwrap_or_else(|| panic!("no row for {name}"))
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn on(model: &str, speed: Option<&str>) -> ThreadCreate {
    let mut create = new_thread(None, "A thread");
    create.model = Some(model.into());
    create.harness = Some("codex".into());
    create.speed = speed.map(str::to_owned);
    create
}

fn handoff(thread: &ThreadId, model: Option<&str>, speed: Option<&str>) -> Command {
    Command::ThreadHandoff(ThreadHandoff { thread: thread.clone(), model: model.map(str::to_owned), harness: None, place: None, effort: None, speed: speed.map(str::to_owned), source: None })
}

/// Codex's service tiers go on the rows its sign-in serves, canonical and
/// in order; `standard` alone is kept as known; none listed is not known.
/// A later listing that narrows narrows the row.
#[test]
fn codexs_listed_speeds_go_on_the_model_rows_it_serves() {
    let mut w = world();
    assert_eq!(model_row(&w, "gpt-6-sol").speeds, ["standard", "fast", "ultrafast"]);
    assert_eq!(model_row(&w, "gpt-6-luna").speeds, ["standard"]);
    assert!(model_row(&w, "mystery-model").speeds.is_empty(), "none listed, no family: not known");
    discovered(&mut w, vec![found("gpt-6-sol", &["standard", "fast"]), found("gpt-6-luna", &["standard"]), found("mystery-model", &[])]);
    assert_eq!(model_row(&w, "gpt-6-sol").speeds, ["standard", "fast"], "a plan that no longer serves ultrafast");
}

/// A thread is made at a speed its model offers, canonical; `standard` on
/// any model; one its model does not offer, or any faster than `standard`
/// on a model whose speeds are not known, is refused; none is none.
#[test]
fn a_member_picks_a_speed_the_model_offers() {
    let mut w = world();
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-sol", Some(" Priority ")))));
    assert_eq!(row(&w, &thread).speed.as_deref(), Some("fast"), "canonical");
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-sol", Some("ultrafast")))));
    assert_eq!(row(&w, &thread).speed.as_deref(), Some("ultrafast"));
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-luna", Some("standard")))));
    assert_eq!(row(&w, &thread).speed.as_deref(), Some("standard"));
    assert!(matches!(w.refused(w.member(), Command::ThreadCreate(on("gpt-6-luna", Some("fast")))), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(w.member(), Command::ThreadCreate(on("mystery-model", Some("fast")))), Rejected::Invalid { .. }), "not known: standard alone");
    assert!(matches!(w.refused(w.member(), Command::ThreadCreate(on("gpt-6-sol", Some("turbo")))), Rejected::Invalid { .. }));
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-sol", None))));
    assert_eq!(row(&w, &thread).speed, None, "left out: none of its own (standard)");
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-sol", Some("")))));
    assert_eq!(row(&w, &thread).speed, None, "empty is none");
}

/// Nothing but the member ever picks a speed faster than `standard`: a
/// thread making another, handing itself off or queueing a message to run
/// faster is refused; `standard` it may name.
#[test]
fn only_the_member_picks_a_faster_speed() {
    let mut w = world();
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-sol", None))));
    let agent = World::agent(&thread);
    assert!(matches!(w.refused(agent.clone(), Command::ThreadCreate(on("gpt-6-sol", Some("fast")))), Rejected::MembersOnly { .. }));
    assert!(matches!(w.refused(agent.clone(), handoff(&thread, None, Some("ultrafast"))), Rejected::MembersOnly { .. }));
    assert_eq!(row(&w, &thread).speed, None);
    let faster = ExecutionTarget { speed: Some("fast".into()), ..ExecutionTarget::default() };
    let send = |target: ExecutionTarget| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Go on".into(), mentions: Vec::new(), execution_target: Some(target), draft: None });
    assert!(matches!(w.refused(agent.clone(), send(faster.clone())), Rejected::MembersOnly { .. }));
    // `standard` is anyone's.
    w.ok(agent.clone(), Command::ThreadCreate(on("gpt-6-sol", Some("standard"))));
    // The member may.
    w.ok(w.member(), handoff(&thread, None, Some("fast")));
    assert_eq!(row(&w, &thread).speed.as_deref(), Some("fast"));
    // And the thread may go back to standard by itself.
    w.ok(agent, handoff(&thread, None, Some("")));
    assert_eq!(row(&w, &thread).speed, None);
}

/// Handed to another model, a thread keeps its speed only where that model
/// offers it.
#[test]
fn a_speed_goes_with_its_model() {
    let mut w = world();
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-sol", Some("fast")))));
    w.ok(w.member(), handoff(&thread, Some("gpt-6-luna"), None));
    assert_eq!(row(&w, &thread).speed, None, "gpt-6-luna runs at standard alone");
    w.ok(w.member(), handoff(&thread, Some("gpt-6-sol"), Some("ultrafast")));
    assert_eq!(row(&w, &thread).speed.as_deref(), Some("ultrafast"));
}

/// A role's speed and the default model's: one the model offers, canonical;
/// empty clears it; nothing is set by default.
#[test]
fn a_roles_and_the_default_models_speed_are_the_members_picks() {
    let mut w = world();
    let role = w.role("Writer", |r| r.model = Some("gpt-6-sol".into()));
    let read = |w: &World| w.store.find::<Role>(role.as_str()).unwrap().unwrap();
    assert_eq!(read(&w).speed, None, "made with none: standard");
    let update = |speed: &str| Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": role, "speed": speed })).unwrap());
    w.ok(w.member(), update("PRIORITY"));
    assert_eq!(read(&w).speed.as_deref(), Some("fast"));
    assert!(matches!(w.refused(w.member(), update("flex")), Rejected::Invalid { .. }), "gpt-6-sol offers no flex");
    w.ok(w.member(), update(""));
    assert_eq!(read(&w).speed, None);

    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "gpt-6-sol".into(), harness: Some("codex".into()), effort: None, speed: None }));
    let default = |w: &World| w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().default_model.unwrap();
    assert_eq!(default(&w).speed, None);
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "gpt-6-sol".into(), harness: Some("codex".into()), effort: None, speed: Some("ultrafast".into()) }));
    assert_eq!(default(&w).speed.as_deref(), Some("ultrafast"));
    assert!(matches!(
        w.refused(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "gpt-6-luna".into(), harness: Some("codex".into()), effort: None, speed: Some("fast".into()) })),
        Rejected::Invalid { .. }
    ));
}

/// `flex` is no thread's to pick either: every speed but `standard` is the
/// member's alone.
#[test]
fn a_thread_never_picks_flex() {
    let mut w = world();
    discovered(&mut w, vec![found("gpt-6-sol", &["flex", "standard", "fast", "ultrafast"]), found("gpt-6-luna", &["standard"]), found("mystery-model", &[])]);
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-sol", None))));
    let agent = World::agent(&thread);
    assert!(matches!(w.refused(agent.clone(), handoff(&thread, None, Some("flex"))), Rejected::MembersOnly { .. }));
    assert!(matches!(w.refused(agent, Command::ThreadCreate(on("gpt-6-sol", Some("flex")))), Rejected::MembersOnly { .. }));
    w.ok(w.member(), handoff(&thread, None, Some("flex")));
    assert_eq!(row(&w, &thread).speed.as_deref(), Some("flex"));
}

/// A speed goes with the model it was picked for: a role's model emptied
/// or changed with no speed named takes it back to standard (never left to
/// reach every model), as a thread handed to another model does.
#[test]
fn a_roles_speed_goes_with_its_model() {
    let mut w = world();
    discovered(&mut w, vec![found("gpt-6-sol", &["standard", "fast", "ultrafast"]), found("gpt-6-luna", &["standard", "fast"]), found("mystery-model", &[])]);
    let role = w.role("Writer", |r| r.model = Some("gpt-6-sol".into()));
    let read = |w: &World| w.store.find::<Role>(role.as_str()).unwrap().unwrap();
    let update = |json: serde_json::Value| {
        let mut base = serde_json::json!({ "role": role });
        base.as_object_mut().unwrap().extend(json.as_object().unwrap().clone());
        Command::RoleUpdate(serde_json::from_value(base).unwrap())
    };
    w.ok(w.member(), update(serde_json::json!({ "speed": "fast" })));
    assert_eq!(read(&w).speed.as_deref(), Some("fast"));
    w.ok(w.member(), update(serde_json::json!({ "clear": ["model"] })));
    assert_eq!((read(&w).model, read(&w).speed), (None, None), "model emptied: standard again");
    w.ok(w.member(), update(serde_json::json!({ "model": "gpt-6-sol", "speed": "ultrafast" })));
    assert_eq!(read(&w).speed.as_deref(), Some("ultrafast"), "named with the model: kept");
    w.ok(w.member(), update(serde_json::json!({ "model": "gpt-6-luna" })));
    assert_eq!(read(&w).speed, None, "another model with no speed named: standard, even where it offers one");
    // A thread handed to another model the same way.
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-sol", Some("fast")))));
    w.ok(w.member(), handoff(&thread, Some("gpt-6-luna"), None));
    assert_eq!(row(&w, &thread).speed, None, "gpt-6-luna offers fast, but the pick was gpt-6-sol's");
}

/// Claude's fast mode is seeded by family on Anthropic's own API alone:
/// the same model through OpenRouter (or any other proxy) is not known
/// to run fast, so it runs at standard.
#[test]
fn claudes_family_speeds_are_seeded_on_anthropics_own_api_alone() {
    use std::collections::BTreeMap;
    let mut w = World::new();
    let provider = |name: &str, preset: pill_proto::api::ApiPreset, models: &[(&str, &str)]| {
        Command::ApiProviderAdd(ApiProviderAdd {
            name: name.into(),
            preset,
            label: None,
            base_url: None,
            wire: None,
            models: models.iter().map(|(m, id)| ((*m).to_owned(), (*id).to_owned())).collect::<BTreeMap<_, _>>(),
            caps: BTreeMap::new(),
            harnesses: None,
            verify: false,
            credential: format!("keys/{name}"),
            key: None,
            secret_ref: None,
        })
    };
    w.ok(w.member(), provider("Anthropic", pill_proto::api::ApiPreset::Anthropic, &[("claude-opus-5-5", "")]));
    w.ok(w.member(), provider("OpenRouter", pill_proto::api::ApiPreset::Openrouter, &[("opus-via-router", "anthropic/claude-opus-5.5")]));
    assert_eq!(model_row(&w, "claude-opus-5-5").speeds, ["standard", "fast"], "Anthropic's own API: its family's");
    assert!(model_row(&w, "opus-via-router").speeds.is_empty(), "through OpenRouter: not known");
    assert!(!model_row(&w, "opus-via-router").efforts.is_empty(), "its efforts are still its family's");
}

fn new_project(name: &str, hive: Option<RoleModel>, workhorse: Option<RoleModel>) -> Command {
    Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive, workhorse })
}

fn sol(speed: Option<&str>) -> RoleModel {
    RoleModel { model: "gpt-6-sol".into(), harness: Some("codex".into()), effort: None, speed: speed.map(str::to_owned), source: None }
}

fn project_role(w: &World, name: &str, kind: ProjectRole) -> Role {
    let project = w.store.all::<Project>().unwrap().into_iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no project {name}"));
    w.store
        .all::<Role>()
        .unwrap()
        .into_iter()
        .find(|r| r.project_role == Some(kind) && matches!(&r.scope, Scope::Project { project: of } if *of == project.id))
        .expect("the role")
}

/// A new project's Hive and workhorse run at the speed the member names
/// for them, one their model offers, canonical; named none, at
/// `standard`, never at the workspace default's speed. No thread names
/// one: not making it, nor proposing it for his yes.
#[test]
fn a_new_projects_roles_run_at_the_speed_the_member_names() {
    let mut w = world();
    // (a) Named by the member: kept, canonical, on the role it was named for.
    w.ok(w.member(), new_project("Launch", Some(sol(Some("PRIORITY"))), Some(sol(None))));
    assert_eq!(project_role(&w, "Launch", ProjectRole::Hive).speed.as_deref(), Some("fast"));
    assert_eq!(project_role(&w, "Launch", ProjectRole::Workhorse).speed, None);
    w.ok(w.member(), new_project("Empty", Some(sol(Some("  "))), None));
    assert_eq!(project_role(&w, "Empty", ProjectRole::Hive).speed, None, "empty is none");
    let luna = RoleModel { model: "gpt-6-luna".into(), harness: Some("codex".into()), effort: None, speed: Some("fast".into()), source: None };
    assert!(matches!(w.refused(w.member(), new_project("Slow", Some(luna), None)), Rejected::Invalid { .. }), "gpt-6-luna offers no fast");

    // (b) Named none: standard, even with a fast workspace default, and
    // the default passed on as it is stored carries no speed.
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "gpt-6-sol".into(), harness: Some("codex".into()), effort: None, speed: Some("fast".into()) }));
    let workspace = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap();
    let passed_on = RoleModel::workspace_default(workspace.as_ref(), &[], &[]).expect("the default model");
    assert_eq!((passed_on.model.as_str(), passed_on.speed.as_deref()), ("gpt-6-sol", None));
    w.ok(w.member(), new_project("Default", Some(passed_on), Some(sol(None))));
    assert_eq!(project_role(&w, "Default", ProjectRole::Hive).speed, None, "the default's fast is not the role's pick");
    assert_eq!(project_role(&w, "Default", ProjectRole::Workhorse).speed, None);

    // (c) No thread names one.
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(on("gpt-6-sol", None))));
    let agent = World::agent(&thread);
    for speed in ["fast", "ultrafast", "flex"] {
        assert!(matches!(w.refused(agent.clone(), new_project(&format!("By a thread {speed}"), Some(sol(Some(speed))), None)), Rejected::MembersOnly { .. }), "{speed}");
    }
    let proposal = |speed: Option<&str>| {
        let mut hive = serde_json::json!({ "model": { "model": "gpt-6-sol", "harness": "codex" } });
        if let Some(speed) = speed {
            hive["model"]["speed"] = serde_json::json!(speed);
        }
        Command::ProjectPropose(serde_json::from_value(serde_json::json!({ "name": "Proposed", "context": "The member asked for a project for the launch.", "hive": hive })).unwrap())
    };
    assert!(matches!(w.refused(agent.clone(), proposal(Some("fast"))), Rejected::MembersOnly { .. }), "never a speed his yes would apply unseen");
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing was asked");
    w.ok(agent, proposal(Some("standard")));
    assert!(w.store.all::<Project>().unwrap().iter().all(|p| !p.name.starts_with("By a thread") && p.name != "Proposed"), "nothing made");
}

/// A built-in role's system jobs run at `standard` alone: no other speed on
/// it, nor on any of its fallbacks; `standard` and empty are fine.
#[test]
fn a_built_in_role_runs_at_the_standard_speed_on_its_fallbacks_too() {
    let mut w = world();
    let job = w.store.all::<Role>().unwrap().into_iter().find(|r| r.built_in.is_some()).expect("the workspace has its system roles");
    let update = |json: serde_json::Value| {
        let mut base = serde_json::json!({ "role": job.id });
        base.as_object_mut().unwrap().extend(json.as_object().unwrap().clone());
        Command::RoleUpdate(serde_json::from_value(base).unwrap())
    };
    for speed in ["fast", "ultrafast", "flex"] {
        let refused = w.refused(w.member(), update(serde_json::json!({ "speed": speed })));
        assert!(refused.to_string().contains("standard speed"), "{speed}: {refused}");
        let refused = w.refused(w.member(), update(serde_json::json!({ "fallbacks": [{ "model": "gpt-6-sol", "harness": "codex", "speed": speed }] })));
        assert!(refused.to_string().contains("standard speed, on its fallbacks too"), "{speed} fallback: {refused}");
    }
    let read = |w: &World| w.store.find::<Role>(job.id.as_str()).unwrap().unwrap();
    assert_eq!(read(&w).speed, None);
    assert!(read(&w).fallbacks.iter().all(|f| f.speed.is_none()));
    w.ok(w.member(), update(serde_json::json!({ "speed": "" })));
    assert_eq!(read(&w).speed, None);
}

/// Codex, Claude Code and OpenCode on the workspace's pill-router, which
/// offers `gpt-6-sol` and `claude-opus-5-5` at every speed: OpenCode runs
/// both, and takes no speed.
fn routed() -> World {
    routed_in(World::new())
}

fn routed_in(mut w: World) -> World {
    w.place("The machine", 6);
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: "http://127.0.0.1:8317".into(), enabled: None, verify: true, has_key: false, key: None, secret_ref: None }));
    for harness in ["codex", "claude-code", "opencode"] {
        w.harness(harness);
        w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode: AuthMode::PillRouter, provider: None }));
    }
    let routes = |id: &str, wires: Vec<PillRouterWire>| PillRouterModel {
        id: id.into(),
        aliases: Vec::new(),
        wires,
        harnesses: Vec::new(),
        available: true,
        http_tools_supported: true,
        enabled: true,
        efforts: Vec::new(),
        speeds: ["flex", "standard", "fast", "ultrafast"].map(str::to_owned).to_vec(),
        default_speed: None,
        input: None,
        tier_kinds: Vec::new(),
    };
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced {
        url: None,
        has_key: None,
        status: PillRouterStatus { ok: true, capabilities_endpoint: true, ..Default::default() },
        models: vec![routes("gpt-6-sol", vec![PillRouterWire::OpenaiResponses, PillRouterWire::OpenaiChat]), routes("claude-opus-5-5", vec![PillRouterWire::Anthropic])],
    }))
    .unwrap();
    for model in ["gpt-6-sol", "claude-opus-5-5"] {
        assert_eq!(model_row(&w, model).speeds, ["flex", "standard", "fast", "ultrafast"], "{model}");
    }
    w
}

fn in_harness(model: &str, harness: &str, speed: Option<&str>) -> ThreadCreate {
    ThreadCreate { harness: Some(harness.into()), ..on(model, speed) }
}

fn moved(thread: &ThreadId, harness: &str, speed: Option<&str>) -> Command {
    Command::ThreadHandoff(ThreadHandoff { thread: thread.clone(), model: None, harness: Some(harness.into()), place: None, effort: None, speed: speed.map(str::to_owned), source: None })
}

/// A speed the model offers but the harness cannot send is refused wherever
/// one is written, saying what the harness runs: never saved to run at
/// `standard` unseen. `standard` is any harness's.
#[test]
fn a_speed_its_harness_cannot_send_is_refused_as_it_is_written() {
    let mut w = routed();
    let refused = |w: &mut World, command: Command, why: &str| {
        let member = w.member();
        match w.refused(member, command) {
            Rejected::Invalid { reason: said, .. } => assert!(said.contains(why), "{said}"),
            other => panic!("{other:?}"),
        }
    };
    // A thread, made and handed off.
    for (model, harness, takes, refuses) in [
        ("gpt-6-sol", "codex", &["flex", "standard", "fast", "ultrafast"][..], &[][..]),
        ("claude-opus-5-5", "claude-code", &["standard", "fast"], &["flex", "ultrafast"]),
        ("gpt-6-sol", "opencode", &["standard"], &["flex", "fast", "ultrafast"]),
    ] {
        for speed in takes {
            let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(in_harness(model, harness, Some(speed)))));
            assert_eq!(row(&w, &thread).speed.as_deref(), Some(*speed), "{harness}");
        }
        let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(in_harness(model, harness, None))));
        for speed in refuses {
            let why = format!("`{harness}` runs no speed `{speed}`: it runs {}", takes.join(", "));
            refused(&mut w, Command::ThreadCreate(in_harness(model, harness, Some(speed))), &why);
            refused(&mut w, handoff(&thread, None, Some(speed)), &why);
        }
        assert_eq!(row(&w, &thread).speed, None);
    }
    // One queued for another harness.
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(in_harness("gpt-6-sol", "codex", Some("fast")))));
    let target = ExecutionTarget { harness: Some("opencode".into()), speed: Some("fast".into()), ..ExecutionTarget::default() };
    refused(&mut w, Command::ThreadSend(ThreadText { thread, text: "Go on".into(), mentions: Vec::new(), execution_target: Some(target), draft: None }), "runs no speed `fast`: it runs standard");
    // The default model and the Assistant's.
    let ultra = || SetDefaultModel { model: "claude-opus-5-5".into(), harness: Some("claude-code".into()), effort: None, speed: Some("ultrafast".into()) };
    refused(&mut w, Command::WorkspaceSetDefaultModel(ultra()), "runs no speed `ultrafast`");
    refused(&mut w, Command::WorkspaceSetAssistantModel(ultra()), "runs no speed `ultrafast`");
    // A new project's roles.
    let hive = RoleModel { model: "claude-opus-5-5".into(), harness: Some("claude-code".into()), effort: None, speed: Some("ultrafast".into()), source: None };
    refused(&mut w, new_project("Launch", Some(hive), None), "runs no speed `ultrafast`");
    // A role and its fallbacks.
    let role = w.role("Writer", |r| {
        r.model = Some("claude-opus-5-5".into());
        r.harness = Some("claude-code".into());
    });
    let update = |json: serde_json::Value| {
        let mut base = serde_json::json!({ "role": role });
        base.as_object_mut().unwrap().extend(json.as_object().unwrap().clone());
        Command::RoleUpdate(serde_json::from_value(base).unwrap())
    };
    refused(&mut w, update(serde_json::json!({ "speed": "ultrafast" })), "runs no speed `ultrafast`");
    refused(&mut w, update(serde_json::json!({ "fallbacks": [{ "model": "gpt-6-sol", "harness": "opencode", "speed": "fast" }] })), "runs no speed `fast`");
    // A routine.
    let routine = |harness: &str, speed: &str| {
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Workspace,
            name: format!("{harness} at {speed}"),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Go".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: Some("gpt-6-sol".into()), harness: Some(harness.into()), effort: None, speed: Some(speed.into()) },
            settings: RoutineSettings::default(),
            gate: None,
        })
    };
    refused(&mut w, routine("opencode", "fast"), "runs no speed `fast`");
    w.ok(w.member(), routine("codex", "fast"));
}

/// The same model moved to another harness with no speed named keeps its
/// speed only where that harness can send it, else runs at `standard`
/// again: never one waiting there to come back unseen.
#[test]
fn a_speed_goes_on_in_another_harness_only_where_it_can_send_it() {
    let mut w = routed();
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(in_harness("gpt-6-sol", "codex", Some("fast")))));
    w.ok(w.member(), moved(&thread, "opencode", None));
    assert_eq!((row(&w, &thread).harness.as_deref(), row(&w, &thread).speed), (Some("opencode"), None), "OpenCode takes none");
    w.ok(w.member(), moved(&thread, "codex", None));
    assert_eq!(row(&w, &thread).speed, None, "back in Codex: never upgraded unasked");
    // Named with the move: checked against the harness it moves to.
    w.ok(w.member(), moved(&thread, "opencode", Some("standard")));
    w.ok(w.member(), moved(&thread, "codex", Some("ultrafast")));
    assert_eq!(row(&w, &thread).speed.as_deref(), Some("ultrafast"));

    let role = w.role("Writer", |r| {
        r.model = Some("gpt-6-sol".into());
        r.harness = Some("codex".into());
    });
    let read = |w: &World| w.store.find::<Role>(role.as_str()).unwrap().unwrap();
    let update = |json: serde_json::Value| {
        let mut base = serde_json::json!({ "role": role });
        base.as_object_mut().unwrap().extend(json.as_object().unwrap().clone());
        Command::RoleUpdate(serde_json::from_value(base).unwrap())
    };
    w.ok(w.member(), update(serde_json::json!({ "speed": "fast", "fallbacks": [{ "model": "claude-opus-5-5", "harness": "claude-code", "speed": "fast" }] })));
    w.ok(w.member(), update(serde_json::json!({ "text": "Write." })));
    assert_eq!(read(&w).speed.as_deref(), Some("fast"), "another field changed: kept");
    // Named with the harness it moves to: a new pick, refused there, for the role and a fallback alike.
    for swap in [
        serde_json::json!({ "harness": "opencode", "speed": "fast" }),
        serde_json::json!({ "fallbacks": [{ "model": "claude-opus-5-5", "harness": "opencode", "speed": "fast" }] }),
    ] {
        let refused = w.refused(w.member(), update(swap));
        assert!(refused.to_string().contains("`opencode` runs no speed `fast`: it runs standard"), "{refused}");
    }
    assert_eq!((read(&w).speed.as_deref(), read(&w).fallbacks[0].speed.as_deref()), (Some("fast"), Some("fast")), "refused whole");
    w.ok(w.member(), update(serde_json::json!({ "harness": "opencode", "fallbacks": [{ "model": "claude-opus-5-5", "harness": "opencode" }] })));
    assert_eq!((read(&w).speed, read(&w).fallbacks[0].speed.clone()), (None, None), "OpenCode takes none, for either");
}

/// A store on a file, so a row can be written as an older hub kept it: a
/// speed saved before its harness was looked at.
struct Older {
    w: World,
    path: std::path::PathBuf,
}

impl Older {
    fn new(name: &str) -> Older {
        let path = std::env::temp_dir().join(format!("pill-model-speeds-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Older { w: routed_in(World::with(pill_record::SqliteStore::open(&path).expect("a store on a file opens"))), path }
    }

    /// Writes `value` at `at` in the body of one row of `table`.
    fn wrote(&self, table: &str, id: &str, at: &str, value: &str) {
        let raw = rusqlite::Connection::open(&self.path).expect("the store's file opens");
        let changed = raw.execute(&format!("UPDATE {table} SET body = json_set(body, ?1, ?2) WHERE id = ?3"), [at, value, id]).expect("the row is rewritten");
        assert_eq!(changed, 1, "{table} {id}");
    }
}

impl Drop for Older {
    fn drop(&mut self) {
        for tail in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{tail}", self.path.display()));
        }
    }
}

fn says_no_speed(refused: Rejected, harness: &str, speed: &str) {
    assert!(refused.to_string().contains(&format!("the harness `{harness}` runs no speed `{speed}`")), "{refused}");
}

/// A role saved at a speed its harness cannot send, before that was looked
/// at: a change to its text alone goes through (its sheet sends every
/// field) and clears the speed. Named again after, it is refused.
#[test]
fn a_role_saved_at_a_speed_its_harness_cannot_send_is_still_edited() {
    let mut old = Older::new("role");
    let role = old.w.role("Writer", |r| {
        r.model = Some("gpt-6-sol".into());
        r.harness = Some("opencode".into());
    });
    let read = |w: &World| w.store.find::<Role>(role.as_str()).unwrap().unwrap();
    let sheet = |harness: &str, text: &str| {
        let json = serde_json::json!({ "role": role, "model": "gpt-6-sol", "harness": harness, "speed": "fast", "text": text });
        Command::RoleUpdate(serde_json::from_value(json).unwrap())
    };
    old.wrote("r_role", role.as_str(), "$.speed", "fast");
    old.wrote("r_role", role.as_str(), "$.harness", "OpenCode");
    let was = read(&old.w);
    assert_eq!((was.harness.as_deref(), was.speed.as_deref()), (Some("OpenCode"), Some("fast")), "the premise: a row from before, its harness by another name");
    let w = &mut old.w;
    w.ok(w.member(), sheet("opencode", "Write."));
    assert_eq!((read(w).text.as_str(), read(w).speed), ("Write.", None));
    says_no_speed(w.refused(w.member(), sheet("opencode", "Write more.")), "opencode", "fast");
    // Moved to a harness that sends it, it is a pick of its own; moved back with it, refused.
    w.ok(w.member(), sheet("codex", "Write."));
    assert_eq!(read(w).speed.as_deref(), Some("fast"));
    says_no_speed(w.refused(w.member(), sheet("opencode", "Write.")), "opencode", "fast");
    assert_eq!((read(w).harness.as_deref(), read(w).speed.as_deref()), (Some("codex"), Some("fast")));
}

/// A role's fallbacks the same way, each by its model and its harness: one
/// saved from before is cleared as the others change, and two on one model
/// never stand in for each other.
#[test]
fn a_fallbacks_speed_is_kept_by_its_model_and_its_harness() {
    let mut old = Older::new("fallbacks");
    let role = old.w.role("Writer", |r| r.model = Some("claude-opus-5-5".into()));
    let read = |w: &World| -> Vec<(Option<String>, Option<String>)> { w.store.find::<Role>(role.as_str()).unwrap().unwrap().fallbacks.into_iter().map(|f| (f.harness, f.speed)).collect() };
    let update = |fallbacks: serde_json::Value| Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": role, "fallbacks": fallbacks })).unwrap());
    let on = |harness: &str, speed: Option<&str>| match speed {
        Some(speed) => serde_json::json!({ "model": "gpt-6-sol", "harness": harness, "speed": speed }),
        None => serde_json::json!({ "model": "gpt-6-sol", "harness": harness }),
    };
    let is = |harness: &str, speed: Option<&str>| (Some(harness.to_owned()), speed.map(str::to_owned));
    let member = old.w.member();
    old.w.ok(member.clone(), update(serde_json::json!([on("opencode", None)])));
    old.wrote("r_role", role.as_str(), "$.fallbacks[0].speed", "fast");
    let w = &mut old.w;
    assert_eq!(read(w), [is("opencode", Some("fast"))], "the premise: a row from before");
    w.ok(member.clone(), update(serde_json::json!([on("opencode", Some("fast")), on("codex", Some("fast"))])));
    assert_eq!(read(w), [is("opencode", None), is("codex", Some("fast"))], "cleared, as another is added");
    // Codex's Fast is no word for OpenCode's, on the same model.
    says_no_speed(w.refused(member.clone(), update(serde_json::json!([on("opencode", Some("fast")), on("codex", Some("fast"))]))), "opencode", "fast");
    says_no_speed(w.refused(member.clone(), update(serde_json::json!([on("opencode", Some("fast"))]))), "opencode", "fast");
    assert_eq!(read(w), [is("opencode", None), is("codex", Some("fast"))]);
    w.ok(member, update(serde_json::json!([on("codex", Some("fast"))])));
    assert_eq!(read(w), [is("codex", Some("fast"))], "kept in its own");
}

fn sol_turn(text: &str, harness: &str, speed: Option<&str>) -> RoutineDoes {
    RoutineDoes::Turn { text: text.into(), thread: None, role: None, to: RoutineTarget::NewThread, model: Some("gpt-6-sol".into()), harness: Some(harness.into()), effort: None, speed: speed.map(str::to_owned) }
}

fn sol_routine(harness: &str, speed: Option<&str>) -> Command {
    Command::RoutineCreate(RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Nightly".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: sol_turn("Go", harness, speed),
        settings: RoutineSettings::default(),
        gate: None,
    })
}

fn routine_changed(routine: &RoutineId, note: Option<&str>, does: Option<RoutineDoes>) -> Command {
    Command::RoutineUpdate(RoutineUpdate { routine: routine.clone(), name: None, note: note.map(str::to_owned), reads: None, when: None, does, settings: None, gate: None })
}

/// What a routine's turns say, in which harness and at which speed.
fn turns(w: &World, routine: &RoutineId) -> (String, Option<String>, Option<String>) {
    match w.store.find::<Routine>(routine.as_str()).unwrap().unwrap().does {
        RoutineDoes::Turn { text, harness, speed, .. } => (text, harness, speed),
        other => panic!("{other:?}"),
    }
}

/// A routine the same way: a change to its note, or to its text with its
/// speed said again, clears a speed its harness cannot send; one named with
/// another harness is refused.
#[test]
fn a_routine_saved_at_a_speed_its_harness_cannot_send_is_still_edited() {
    let mut old = Older::new("routine");
    let member = old.w.member();
    let routine: RoutineId = made(&old.w.ok(member.clone(), sol_routine("opencode", None)));
    let is = |text: &str, harness: &str, speed: Option<&str>| (text.to_owned(), Some(harness.to_owned()), speed.map(str::to_owned));
    for (note, does, text) in [(Some("Each night"), None, "Go"), (None, Some(sol_turn("Go on", "opencode", Some("fast"))), "Go on")] {
        old.wrote("r_routine", routine.as_str(), "$.does.speed", "fast");
        assert_eq!(turns(&old.w, &routine).2.as_deref(), Some("fast"), "the premise: a row from before");
        old.w.ok(member.clone(), routine_changed(&routine, note, does));
        assert_eq!(turns(&old.w, &routine), is(text, "opencode", None));
    }
    let w = &mut old.w;
    says_no_speed(w.refused(member.clone(), routine_changed(&routine, None, Some(sol_turn("Go", "opencode", Some("fast"))))), "opencode", "fast");
    w.ok(member.clone(), routine_changed(&routine, None, Some(sol_turn("Go", "codex", Some("fast")))));
    says_no_speed(w.refused(member, routine_changed(&routine, None, Some(sol_turn("Go", "opencode", Some("fast"))))), "opencode", "fast");
    assert_eq!(turns(w, &routine), is("Go", "codex", Some("fast")));
}

/// The assistant's own routine, changed by the command that sends all of it.
#[test]
fn an_assistants_routine_saved_at_a_speed_its_harness_cannot_send_is_still_edited() {
    let mut old = Older::new("assistant");
    let member = old.w.member();
    old.w
        .hub(Command::HubPluginBuiltIn(PluginInstall {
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
    let owner = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    old.w.ok(member.clone(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(owner), ..ChannelAdd::default() }));
    let upsert = |routine: Option<&RoutineId>, text: &str, harness: &str, speed: Option<&str>| {
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: routine.cloned(),
            name: "Morning brief".into(),
            owner: None,
            line: "imessage".into(),
            when: RoutineWhen::Manual,
            text: text.into(),
            on: true,
            model: Some("gpt-6-sol".into()),
            harness: Some(harness.into()),
            effort: None,
            target: None,
            to: None,
            speed: speed.map(str::to_owned),
        })
    };
    old.w.ok(member.clone(), upsert(None, "Send the plan", "opencode", None));
    let routine = old.w.store.all::<Routine>().unwrap().into_iter().find(|r| r.assistant.is_some()).expect("its routine").id;
    old.wrote("r_routine", routine.as_str(), "$.does.speed", "fast");
    let w = &mut old.w;
    w.ok(member.clone(), upsert(Some(&routine), "Send the day's plan", "opencode", Some("fast")));
    assert_eq!(turns(w, &routine), ("Send the day's plan".into(), Some("opencode".into()), None));
    says_no_speed(w.refused(member, upsert(Some(&routine), "Send the plan", "opencode", Some("fast"))), "opencode", "fast");
}

/// A speed its model stopped offering never blocks another change either: a
/// role and a routine keep it as it was, and each turn runs as clamped.
#[test]
fn a_speed_its_model_no_longer_offers_never_blocks_another_change() {
    let mut w = world();
    let member = w.member();
    let role = w.role("Writer", |r| {
        r.model = Some("gpt-6-sol".into());
        r.harness = Some("codex".into());
    });
    let update = |text: &str, speed: &str| Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": role, "model": "gpt-6-sol", "harness": "codex", "speed": speed, "text": text })).unwrap());
    w.ok(member.clone(), update("Write.", "ultrafast"));
    let routine: RoutineId = made(&w.ok(member.clone(), sol_routine("codex", Some("ultrafast"))));
    discovered(&mut w, vec![found("gpt-6-sol", &["standard", "fast"]), found("gpt-6-luna", &["standard"]), found("mystery-model", &[])]);
    w.ok(member.clone(), update("Write more.", "ultrafast"));
    let read = w.store.find::<Role>(role.as_str()).unwrap().unwrap();
    assert_eq!((read.text.as_str(), read.speed.as_deref()), ("Write more.", Some("ultrafast")));
    w.ok(member.clone(), routine_changed(&routine, Some("Each night"), None));
    assert_eq!(turns(&w, &routine).2.as_deref(), Some("ultrafast"));
    // A new pick is still one the model offers.
    assert!(matches!(w.refused(member.clone(), update("Write.", "flex")), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(member, sol_routine("codex", Some("ultrafast"))), Rejected::Invalid { .. }));
}

/// A role is made, and an ask for a model answered, only at a speed the
/// harness named can send.
#[test]
fn a_role_made_and_a_model_answered_name_a_speed_their_harness_sends() {
    let mut w = routed();
    let member = w.member();
    let project = w.project("Spring launch");
    let role = |name: &str, harness: &str, speed: Option<&str>, fallback: Option<&str>| {
        let fallbacks: Vec<_> = fallback.iter().map(|speed| serde_json::json!({ "model": "gpt-6-sol", "harness": "opencode", "speed": speed })).collect();
        let json = serde_json::json!({ "scope": { "kind": "project", "project": project }, "name": name, "model": "gpt-6-sol", "harness": harness, "speed": speed, "fallbacks": fallbacks });
        Command::RoleCreate(serde_json::from_value(json).unwrap())
    };
    says_no_speed(w.refused(member.clone(), role("Writer", "opencode", Some("fast"), None)), "opencode", "fast");
    says_no_speed(w.refused(member.clone(), role("Writer", "codex", Some("fast"), Some("fast"))), "opencode", "fast");
    let made_role: RoleId = made(&w.ok(member.clone(), role("Writer", "codex", Some("fast"), Some("standard"))));
    assert_eq!(w.store.find::<Role>(made_role.as_str()).unwrap().unwrap().speed.as_deref(), Some("fast"));

    let asker = w.thread(None, "Research");
    let raise = serde_json::json!({
        "thread": asker,
        "title": "Pick a model",
        "parts": [{ "id": "m", "kind": "model", "question": "Which model for research?" }],
        "context": "Research starts once a model is picked.",
    });
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(serde_json::from_value(raise).unwrap())));
    let answer = |harness: &str, speed: &str| {
        let value = AnswerValue::Model { model: Some(RoleModel { model: "gpt-6-sol".into(), harness: Some(harness.into()), effort: None, speed: Some(speed.into()), source: None }) };
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "m".into(), value, through: "web".into(), note: String::new(), expect_rev: None })
    };
    says_no_speed(w.refused(member.clone(), answer("opencode", "fast")), "opencode", "fast");
    assert_eq!(w.ask(&ask).state, AskState::Open);
    w.ok(member, answer("codex", "fast"));
    let Some(AnswerValue::Model { model: Some(picked) }) = w.ask(&ask).parts[0].answer.as_ref().map(|a| a.value.clone()) else { panic!("answered with a model") };
    assert_eq!((picked.harness.as_deref(), picked.speed.as_deref()), (Some("codex"), Some("fast")));
}

/// A routine's run never fails on its speed: one saved, from before, at a
/// speed its harness cannot send starts its thread at `standard`, where the
/// member naming the same is refused. One its harness sends is passed on.
#[test]
fn a_routines_thread_runs_at_standard_where_its_harness_sends_no_such_speed() {
    let mut old = Older::new("routine-run");
    let member = old.w.member();
    for (harness, runs) in [("opencode", None), ("codex", Some("fast"))] {
        let routine: RoutineId = made(&old.w.ok(member.clone(), sol_routine(harness, None)));
        old.wrote("r_routine", routine.as_str(), "$.does.speed", "fast");
        let w = &mut old.w;
        w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
        let thread: ThreadId = made(&w.ok(Actor::Routine { routine }, Command::ThreadCreate(in_harness("gpt-6-sol", harness, Some("fast")))));
        assert_eq!((row(w, &thread).harness.as_deref(), row(w, &thread).speed.as_deref()), (Some(harness), runs));
    }
    says_no_speed(old.w.refused(member, Command::ThreadCreate(in_harness("gpt-6-sol", "opencode", Some("fast")))), "opencode", "fast");
}

/// The member's yes to a project a thread asked for never fails on a speed
/// kept on the ask: one its Hive's harness cannot send, named or the one
/// picked for it, is left out, and one it sends is the role's.
#[test]
fn a_yes_to_an_asked_project_leaves_out_a_speed_its_harness_cannot_send() {
    let mut old = Older::new("asked-project");
    let member = old.w.member();
    let asker: ThreadId = made(&old.w.ok(member.clone(), Command::ThreadCreate(in_harness("claude-opus-5-5", "claude-code", None))));
    // On the member's own word: a thread names a team's models no other way.
    old.w.ok(member.clone(), Command::ThreadSend(ThreadText { thread: asker.clone(), text: "Make the projects".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    old.w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: true, move_up_only_if_queued: false }));
    assert_eq!(row(&old.w, &asker).state, ThreadState::Running, "the premise: his turn runs");
    for (name, harness, runs) in [("Kept", Some("codex"), Some("fast")), ("Named", Some("opencode"), None), ("Picked", None, None)] {
        if harness.is_none() {
            // Named in two harnesses, neither sending a speed: a role that
            // says none is put in the first.
            old.w.harness("pi");
            old.w.ok(member.clone(), Command::HarnessSetAuth(HarnessSetAuth { harness: "pi".into(), mode: AuthMode::PillRouter, provider: None }));
            let names = serde_json::from_value(serde_json::json!({ "harnesses": [{ "harness": "opencode", "name": "gpt-6-sol" }, { "harness": "pi", "name": "gpt-6-sol" }] })).unwrap();
            old.w.ok(member.clone(), Command::ModelUpdate(ModelUpdate { model: "gpt-6-sol".into(), names: Some(names), efforts: None, accounts: None }));
        }
        let create = serde_json::json!({ "name": "project.create", "args": { "name": name, "hive": { "model": "gpt-6-sol", "harness": harness } } });
        let ask = match old.w.ok(World::agent(&asker), serde_json::from_value(create).unwrap()).output {
            Output::Raised { ask } => ask,
            other => panic!("not asked: {other:?}"),
        };
        old.wrote("r_ask", ask.id.as_str(), "$.parts[0].spec.of.command.args.hive.speed", "fast");
        let yes = serde_json::json!({ "name": "ask.answer", "args": { "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": "yes" }, "through": "the app" } });
        old.w.ok(member.clone(), serde_json::from_value(yes).unwrap());
        let hive = project_role(&old.w, name, ProjectRole::Hive);
        assert_eq!(hive.speed.as_deref(), runs, "{name}");
        assert_eq!(hive.harness.as_deref(), harness.or(Some("opencode")), "{name}");
    }
}
