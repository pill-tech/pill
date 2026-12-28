//! Integrations run through the hub (Wave A3): a thread on one machine
//! calls `integration_exec`, the hub holds the call to the thread's access
//! (its place's grant where it runs, the profile, the tier, the blocked
//! subcommands, whether the integration is opted in for other machines at
//! all), and the machine that keeps the integration is sent one argument
//! vector and the names of the variables its secrets go in, never their
//! values; what it ran comes back as the call's answer.
//!
//! The test speaks for both machines over the network. The catalog is the
//! bundled manifests (`pill/plugins/integrations`) for the pure checks; the
//! hub is given a copy of three of them, GitHub and AWS opted in for other
//! machines (`"proxy_allowed": true` written into the copy: neither bundled
//! manifest says it; bundled Resend does, one of those the `#14665` audit
//! opts in).
//!
//! Run with `cargo test -p pill-hub --test integrations integrations_proxy::`.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use pill_hub::integrations::{before_connected_redirect, before_in_app_login, catalog_entry, catalog_id, hosting_node, is_hidden_built_in, is_withheld_built_in, plan_run, Catalog, CATALOG_MOST, DEV_CLIS_SIGN_IN, EXEC_TOOL, HIDDEN_BUILT_IN_INTEGRATIONS, STAGED_BUILT_IN_INTEGRATIONS, TOOLS};
use pill_hub::projection::AGENT_READ_BYTE_CAP;
use pill_proto::integrations_exec::{
    InstallStep, IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, IntegrationRunOutput, OwnerStep, OwnerStepChunk, OwnerStepParsed, OwnerStepPrompt, OwnerStepPromptKind, OwnerStepSessionState, OwnerStepStream, RedactionPreset, SecretConfigValue, SecretString, TelegramAuthMode, TelegramAuthRun,
    EgressPort, EgressPortSecurity, INTEGRATION_CUSTOM_PLUGINS_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_PORTS_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_EXEC_STDIN_FEATURE, INTEGRATION_OWNER_STEP_INPUT_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE,
    INTEGRATION_ISOLATE_HOME_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_RUN_FOLDER_FEATURE, RunFolder, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_SECRET_CONFIG_FILE_FEATURE, INTEGRATION_SECRET_ENV_HELPER_FEATURE, INTEGRATION_TELEGRAM_AUTH_FEATURE, INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE,
};
use pill_proto::vm::{VmDriverKind, VmReport};
use pill_proto::wire::{Carries, HarnessState, HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolResult};
use pill_proto::{CapabilityTier, EffectiveIntegrationAccess, EffectiveRuntime, IntegrationAccessVia, NodeId, SandboxProviderId, ThreadId};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(30);

fn plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

/// A plugins folder holding GitHub, AWS, Docker, Your Browser, GitLab,
/// Stripe Link, Contabo and Better Stack (a hosted MCP server, opted in by
/// no manifest), GitHub, AWS, Stripe Link and Contabo opted in for other
/// machines;
/// GitHub refuses a caller's `--hostname` under `api`
/// (`runtime.blocked_flags`).
fn opted_in(dir: &Path) -> PathBuf {
    let root = dir.join("plugins");
    for (id, proxied) in [("github", true), ("aws", true), ("docker", false), ("your-browser", false), ("gitlab", false), ("stripe-link", true), ("better-stack", false), ("contabo", true)] {
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(plugins().join("integrations").join(id).join("pill-plugin.json")).unwrap()).unwrap();
        if proxied {
            manifest["runtime"]["proxy_allowed"] = json!(true);
        }
        if id == "github" {
            // Beside its own (`auth status -t` and the rest), never in their place.
            manifest["runtime"]["blocked_flags"].as_array_mut().expect("GitHub's own blocked flags").push(json!({ "subcommand": ["api"], "flag": "--hostname" }));
            // As a manifest that lets its runs be given files, which GitHub's own does not.
            manifest["runtime"]["allow_input_files"] = json!(true);
            manifest["runtime"]["blocked_input_files"] = json!(["tool.config.ts", "/package.json"]);
        }
        // GitLab's two ways in, told apart by their tests.
        if id == "gitlab" {
            manifest["auth"]["providers"][1]["test_args"] = json!(["api", "version"]);
        }
        let to = root.join("integrations").join(id);
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    }
    root
}

/// Every bundled integration [`opted_in`] left out, copied beside its eight
/// (theirs kept as written there): the whole built-in catalog.
fn every_bundled(root: &Path) {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let into = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &into);
            } else {
                std::fs::copy(entry.path(), into).unwrap();
            }
        }
    }
    for entry in std::fs::read_dir(plugins().join("integrations")).unwrap() {
        let entry = entry.unwrap();
        let to = root.join("integrations").join(entry.file_name());
        if entry.file_type().unwrap().is_dir() && !to.exists() {
            copy(&entry.path(), &to);
        }
    }
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| (*s).to_owned()).collect()
}

fn node(n: u8) -> NodeId {
    format!("nod_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}").parse().unwrap()
}

fn access(integration: &str, host: Option<NodeId>) -> EffectiveIntegrationAccess {
    EffectiveIntegrationAccess { integration_id: integration.into(), profile: None, capability_tier: CapabilityTier::Standard, node_id: host, via: IntegrationAccessVia::WholeIntegration }
}

#[test]
fn the_catalog_plans_runs_and_every_tool_leaves_its_machine_unless_its_owner_turned_it_off() {
    let catalog = Catalog::load(&plugins());
    assert!(catalog.skipped().is_empty(), "every bundled integration reads: {:?}", catalog.skipped());
    assert_eq!(catalog_id("dev.pill.docker", "docker"), "docker");
    let github = catalog.get("github").expect("github is bundled");
    let docker = catalog.get("docker").expect("docker is bundled");
    let aws = catalog.get("aws").expect("aws is bundled");
    let resend = catalog.get("resend").expect("resend is bundled");
    let kept = catalog.get("digitalocean").expect("digitalocean is bundled");
    // `#26009`: on by default, every one, a machine's own tool included.
    assert!(resend.proxy_allowed() && github.proxy_allowed() && aws.proxy_allowed());
    assert!(kept.proxy_allowed() && docker.proxy_allowed() && docker.machine_local(), "on by default, whatever its manifest says");

    // The plan: the bare program, the caller's words as they are, the
    // opt-outs, and the secrets' variables by name alone.
    let run = plan_run(github, "work", &words(&["pr", "list", "--state", "open"])).unwrap();
    assert_eq!((run.program.as_str(), run.profile.as_str()), ("gh", "work"));
    assert_eq!(run.argv, words(&["pr", "list", "--state", "open"]));
    assert!(!run.proxied, "the hub says so once it knows where the caller is");
    assert!(run.blocked_subcommands.iter().any(|p| p == &words(&["auth", "token"])));
    assert!(plan_run(github, "work", &words(&["auth", "token"])).unwrap_err().contains("blocked"));
    assert!(plan_run(github, "work", &words(&["--hostname", "x", "Auth", "Token"])).unwrap_err().contains("blocked"), "any case, flags skipped");
    // Step 3 P2-1: `codespace logs` starts a shut-down codespace and runs
    // the machine's own `ssh`, so it is blocked, under `cs` too.
    for blocked in [&["codespace", "logs"][..], &["cs", "logs"], &["cs", "logs", "-c", "x", "--follow"]] {
        assert!(plan_run(github, "work", &words(blocked)).unwrap_err().contains("blocked"), "{blocked:?}");
    }

    let (studio, laptop) = (node(1), node(2));
    let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse::<SandboxProviderId>().unwrap() };
    let elsewhere = [sandbox.clone(), EffectiveRuntime::Node { node: laptop.clone() }, EffectiveRuntime::Vm { host_node: studio.clone() }];
    // Its owner turned it off: only a thread on the machine that keeps it.
    let at_home = EffectiveRuntime::Node { node: studio.clone() };
    for tool in [kept, docker] {
        assert_eq!(hosting_node(tool, false, &access(&tool.id, Some(studio.clone())), Some(&at_home)).unwrap(), studio);
        for caller in &elsewhere {
            let refused = hosting_node(tool, false, &access(&tool.id, Some(studio.clone())), Some(caller)).unwrap_err();
            assert!(refused.contains("only on the machine that keeps it"), "{caller:?}: {refused}");
            assert_eq!(hosting_node(tool, tool.proxy_allowed(), &access(&tool.id, Some(studio.clone())), Some(caller)).unwrap(), studio, "{caller:?}: on by default");
        }
    }
    // Opted in: from anywhere, a VM and a sandbox included; Resend by its own
    // manifest, GitHub by the copy's.
    for caller in &elsewhere {
        assert_eq!(hosting_node(resend, resend.proxy_allowed(), &access("resend", Some(studio.clone())), Some(caller)).unwrap(), studio);
    }
    let dir = std::env::temp_dir().join(format!("pill-a3-catalog-{}", std::process::id()));
    let opted = Catalog::load(&opted_in(&dir));
    let github = opted.get("github").unwrap();
    assert!(github.proxy_allowed());
    for caller in &elsewhere {
        assert_eq!(hosting_node(github, github.proxy_allowed(), &access("github", Some(studio.clone())), Some(caller)).unwrap(), studio);
    }
    // One no machine keeps runs on the caller's own, never from a sandbox.
    assert_eq!(hosting_node(github, true, &access("github", None), Some(&EffectiveRuntime::Node { node: laptop.clone() })).unwrap(), laptop);
    assert!(hosting_node(github, true, &access("github", None), Some(&sandbox)).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_layer_two_tools_are_the_hubs_and_none_is_core() {
    let names: Vec<String> = pill_hub::tools::hub_tools(None).into_iter().map(|t| t.name).collect();
    for tool in TOOLS {
        assert!(names.iter().any(|n| n == tool), "{tool} is offered");
        // The owner's setup steps (MCP tool parity Wave 1) are the owner's
        // assistant's and Home's, never a project's worker's yet.
        let setup = pill_hub::integrations::SETUP_TOOLS.contains(&tool);
        assert_eq!(pill_hub::tools::WORKER_TOOLS.contains(&tool), !setup, "{tool}");
    }
    let only = pill_hub::tools::hub_tools(Some(&["integration.*".to_owned()][..]));
    let integration = TOOLS.iter().filter(|tool| tool.starts_with("integration_")).count();
    assert_eq!(only.len(), integration, "only the integration tools under `integration.*`");
    // Metered renders (NI-W7) are Layer-2 tools too, named under their own
    // family: `media_render.*`.
    let renders = pill_hub::tools::hub_tools(Some(&["media_render.*".to_owned()][..]));
    let mut found: Vec<String> = renders.into_iter().map(|t| t.name).collect();
    found.sort();
    let mut want: Vec<&str> = pill_hub::integrations::media_render::TOOLS.to_vec();
    want.sort();
    assert_eq!(found, want, "the render tools under `media_render.*`");
    assert_eq!(integration + want.len(), TOOLS.len());
}

// ------------------------------------------------------------ end to end

fn result_of(frame: &HubFrame, call: &str) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
        _ => None,
    }
}

fn order_of(frame: &HubFrame) -> Option<IntegrationOrder> {
    match frame {
        HubFrame::Integration(order) => Some(order.clone()),
        _ => None,
    }
}

/// Where the thread runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Runs {
    /// On the laptop itself.
    Laptop,
    /// In an Isolated VM on the laptop.
    VmOnLaptop,
    /// On the laptop itself, which saves files for the hub (`file_write`).
    LaptopSaves,
    /// On the laptop itself, which runs integrations as the studio does
    /// (one it keeps is run there, never held as a call from elsewhere).
    LaptopHosts,
}

struct World {
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    laptop: StandIn,
    studio: StandIn,
    laptop_id: String,
    studio_id: String,
    /// What the studio dials in with again ([`World::studio_dials`]).
    studio_key: String,
    thread: ThreadId,
    calls: usize,
    /// The project the thread runs in and its role there (the project's
    /// Hive: a member's thread in a project is a discussion with it), when
    /// it was opened in one.
    project: Option<(String, String)>,
}

impl World {
    async fn open(name: &str, studio_features: &[&str], runs: Runs) -> World {
        World::open_with(name, studio_features, runs, |_, _, _| {}).await
    }

    /// As [`World::open`], with `before` run once both machines are paired
    /// and before either is on its line: given the hub, its plugins folder
    /// and the studio's id (it may start the hub again).
    async fn open_with(name: &str, studio_features: &[&str], runs: Runs, before: impl FnOnce(&mut HubProcess, &Path, &str)) -> World {
        World::open_full(name, studio_features, runs, before, None).await
    }

    /// As [`World::open`], its thread in a project of its own, in that
    /// project's Hive role, the role made a reader first when `reads_only`.
    async fn open_in_project(name: &str, studio_features: &[&str], runs: Runs, reads_only: bool) -> World {
        World::open_full(name, studio_features, runs, |_, _, _| {}, Some(reads_only)).await
    }

    async fn open_full(name: &str, studio_features: &[&str], runs: Runs, before: impl FnOnce(&mut HubProcess, &Path, &str), in_project: Option<bool>) -> World {
        let scratch = Scratch::new(name);
        let plugins = opted_in(&scratch.dir);
        // The hub's demo seat stages a profile signed in (`HubProcess::signed_in`).
        let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", plugins.to_str().unwrap()), ("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_DEMO_SEATS", "1")]);
        let mut client = hub.client();
        client.harness("claude-code");
        let (laptop_id, laptop_key) = hub.pair("the laptop");
        let (studio_id, studio_key) = hub.pair("the studio");
        before(&mut hub, &plugins, &studio_id);
        let installed = HarnessState { name: "claude-code".into(), installed: true, version: None };
        let carries = Carries { harnesses: vec![installed], ..Carries::default() };
        let laptop_features: &[&str] = match runs {
            Runs::VmOnLaptop => &["microvm"],
            Runs::LaptopSaves => &[pill_proto::wire::FILE_WRITE_FEATURE],
            Runs::LaptopHosts => studio_features,
            Runs::Laptop => &[],
        };
        let mut laptop = match StandIn::hello_carrying(&hub.address(), &laptop_id, &laptop_key, None, false, laptop_features, None, carries).await {
            Greeted::Welcomed(stand, _) => stand,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        let studio = match StandIn::hello_full(&hub.address(), &studio_id, &studio_key, None, false, studio_features).await {
            Greeted::Welcomed(stand, _) => stand,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        let target = match runs {
            Runs::Laptop | Runs::LaptopSaves | Runs::LaptopHosts => format!("node:{laptop_id}"),
            Runs::VmOnLaptop => {
                laptop.send(&NodeFrame::Vm(VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() })).await;
                let id = laptop_id.clone();
                wait("the laptop's VM in places", QUICK, || {
                    let places = client.get("read", json!({ "name": "places.list" }));
                    places["machines"].as_array()?.iter().any(|m| m["id"] == id.as_str() && m["microvm"]["available"] == true).then_some(())
                });
                format!("vm:{laptop_id}")
            }
        };
        let project = in_project.map(|reads_only| {
            let project = client.created("project.create", json!({ "name": "Film" }));
            let roles = client.get("rows", json!({ "kind": "role" }));
            let hive = roles
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["row"]["scope"]["project"] == project.as_str() && row["row"]["project_role"] == "hive"))
                .and_then(|row| row["row"]["id"].as_str())
                .unwrap_or_else(|| panic!("no hive role: {roles}"))
                .to_owned();
            if reads_only {
                client.done("role.update", json!({ "role": hive, "reads_only": true }));
            }
            (project, hive)
        });
        let mut create = json!({ "title": "Runner", "harness": "claude-code", "target": target });
        if let Some((project, _)) = &project {
            create["project"] = json!(project);
        }
        let thread = thread_id(&client.created("thread.create", create));
        // A turn runs on the laptop, so its calls are taken.
        client.done("thread.send", json!({ "thread": thread, "text": "list the open pull requests" }));
        let turn: StartTurn = laptop
            .until("the turn", |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == thread => Some(turn.clone()),
                _ => None,
            })
            .await;
        laptop.applied(&turn.id).await;
        laptop.send(&NodeFrame::Entry(mark_piece(&thread, 1, started()))).await;
        let t = thread.clone();
        laptop.until("the start, acknowledged", |frame| acked(frame, &t, 1)).await;
        World { _scratch: scratch, hub, client, laptop, studio, laptop_id, studio_id, studio_key, thread, calls: 0, project }
    }

    /// The studio's next connection, its last one ended.
    async fn studio_dials(address: &str, id: &str, key: &str, features: &[&str]) -> StandIn {
        match StandIn::hello_full(address, id, key, None, false, features).await {
            Greeted::Welcomed(stand, _) => stand,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    /// The owner connects `integration` on `host` and gives it to Personal
    /// & Home, whole, at `tier`. The profile's id, when one is added, signed
    /// in (it starts unchecked: as a check that passed would).
    fn connect(&mut self, integration: &str, host: &str, profile: Option<(&str, &str)>, tier: &str) -> Option<String> {
        self.client.done("integration.connect", json!({ "integration_id": integration, "default_node": host }));
        let made = profile.map(|(name, slug)| self.client.created("integration.profile_add", json!({ "integration_id": integration, "name": name, "slug": slug, "account_label": "octo", "capability_tier": "admin" })));
        if let Some(made) = &made {
            self.hub.signed_in(made);
        }
        self.grant(integration, tier);
        made
    }

    fn grant(&mut self, integration: &str, tier: &str) {
        self.client.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": integration, "all_profiles": true, "max_capability_tier": tier }));
        if let Some((project, _)) = &self.project {
            self.client.done("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": integration, "all_profiles": true, "max_capability_tier": tier }));
        }
    }

    async fn call(&mut self, tool: &str, arguments: Value) -> String {
        self.calls += 1;
        let call = format!("call-{}", self.calls);
        self.laptop.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: self.thread.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
        call
    }

    async fn result(&mut self, call: &str) -> ToolResult {
        tokio::time::timeout(QUICK, self.laptop.until("the call's result", |frame| result_of(frame, call))).await.expect("a result in time")
    }

    /// A call's answer, not refused, read as JSON.
    async fn answered(&mut self, tool: &str, arguments: Value) -> Value {
        let call = self.call(tool, arguments).await;
        let result = self.result(&call).await;
        assert_eq!(result.error, None, "{}", result.content);
        serde_json::from_str(&result.content).unwrap_or_else(|err| panic!("{err}: {}", result.content))
    }

    /// A call's refusal.
    async fn refused(&mut self, tool: &str, arguments: Value) -> String {
        let call = self.call(tool, arguments).await;
        let result = self.result(&call).await;
        result.error.unwrap_or_else(|| panic!("not refused: {}", result.content))
    }

    /// The studio answers its next order with `result`.
    async fn studio_answers(&mut self, result: IntegrationResult) -> IntegrationOrder {
        let order = tokio::time::timeout(QUICK, self.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
        self.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
        order
    }

    /// The member read `integration.extension_pair`, from a client of its
    /// own (the studio answers meanwhile).
    fn pair_read(&self, args: Value) -> tokio::task::JoinHandle<Result<Value, Value>> {
        let mut client = self.hub.client();
        tokio::task::spawn_blocking(move || client.try_get("read", json!({ "name": "integration.extension_pair", "args": args })))
    }

    /// The owner's command `integration.extension_pair`, from a client of
    /// its own (the studio answers meanwhile).
    fn pair_cmd(&self, args: Value) -> tokio::task::JoinHandle<Result<Value, Value>> {
        let mut client = self.hub.client();
        tokio::task::spawn_blocking(move || client.cmd("integration.extension_pair", args))
    }

    /// The studio runs what it is ordered and answers `stdout`.
    async fn studio_runs(&mut self, stdout: &str) -> IntegrationOrder {
        let order = tokio::time::timeout(QUICK, self.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
        let ran = IntegrationRunOutput { exit_code: Some(0), stdout: stdout.into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 12, live_view_url: None };
        self.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
        order
    }

    /// [`Self::studio_runs`] for `call`: a studio never asked says what the
    /// call answered instead, so a refusal is read, not timed out.
    async fn studio_runs_for(&mut self, call: &str, stdout: &str) -> IntegrationOrder {
        // Shorter than `until`'s own 30 s, so a call the hub refused is read
        // here rather than timed out there.
        let Ok(order) = tokio::time::timeout(Duration::from_secs(20), self.studio.until("the studio's order", order_of)).await else {
            let answered = tokio::time::timeout(Duration::from_secs(5), self.laptop.until("the call's result", |frame| result_of(frame, call))).await;
            panic!("the studio was never asked for {call}: {answered:?}");
        };
        let ran = IntegrationRunOutput { exit_code: Some(0), stdout: stdout.into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 12, live_view_url: None };
        self.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
        order
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_runs_an_integration_another_machine_keeps_and_no_secret_travels() {
    let mut w = World::open("integrations-proxy", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let work = w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();

    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list", "--state", "open"], "timeout_s": 20 })).await;
    let order = w.studio_runs("#7 Add the proxy\n").await;
    let IntegrationOp::Exec { run, timeout_ms, max_output_bytes, stdin, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(*stdin, None, "no input asked for: none sent, so an older studio reads it unchanged");
    assert_eq!((run.integration_id.as_str(), run.profile.as_str(), run.program.as_str()), ("github", "work", "gh"));
    assert_eq!(run.argv, words(&["pr", "list", "--state", "open"]));
    assert!(run.proxied, "the caller is on another machine: the studio holds the run in a folder of its own");
    assert_eq!(run.allowed_hosts, words(&["github.com", "api.github.com", "uploads.github.com", "codeload.github.com", "*.githubusercontent.com", "*.blob.core.windows.net"]), "the manifest's network alone: the studio reaches nothing else for it");
    assert_eq!((*timeout_ms, *max_output_bytes), (20_000, 64 * 1024), "64 KiB a stream unless asked for more");
    let sent = serde_json::to_string(&order).unwrap();
    assert!(!sent.contains("ghp_") && run.profile_env.values().all(|v| !v.starts_with("gh")), "names, never values: {sent}");
    let result = w.result(&call).await;
    assert_eq!(result.error, None);
    let answer: Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!((answer["stdout"].as_str(), answer["exit_code"].as_i64(), answer["profile"].as_str()), (Some("#7 Add the proxy\n"), Some(0), Some("work")));

    // A blocked subcommand is refused before any machine is asked; so is a
    // command line in one string.
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["auth", "token"] })).await.contains("blocked"));
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "github", "args": "pr list; rm -rf /" })).await.contains("list of words"));
    // This studio says nothing of piping a run's input: a call with one is
    // never sent to it (it would drop the input and run on an empty one).
    let older = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["api", "graphql", "--input", "-"], "stdin": "{\"query\":\"{ viewer { login } }\"}" })).await;
    assert!(older.contains("runs a pill.dev from before integration stdin piping: update pill.dev on that machine, then retry"), "{older}");
    assert!(!older.contains("viewer"), "the input is never said back: {older}");

    // `#26009`: a machine's own tool is reached through its machine by
    // default. Once its owner turns that off, a thread here that may use it
    // asks the owner, once, to turn it back on: never a dead end, and never
    // a second ask for the same thing.
    let docker = w.client.created("integration.connect", json!({ "integration_id": "docker", "default_node": studio }));
    w.grant("docker", "standard");
    w.client.done("integration.update", json!({ "connection": docker, "proxy_allowed": false }));
    let asked = w.answered(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await;
    assert_eq!((asked["asked"].as_bool(), asked["integration"].as_str(), asked["proxy_allowed"].as_bool()), (Some(true), Some("docker"), Some(false)), "{asked}");
    let ask = asked["ask"].as_str().unwrap_or_else(|| panic!("{asked}")).to_owned();
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent the studio");
    let again = w.answered("integration_request_access", json!({ "integration": "docker", "reason": "List the containers" })).await;
    assert_eq!((again["asked"].as_bool(), again["ask"].as_str()), (Some(true), Some(ask.as_str())), "the same ask, never a second: {again}");
    let once = w.answered(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await;
    assert_eq!(once["ask"].as_str(), Some(ask.as_str()), "{once}");
    let row = w.client.get("row", json!({ "kind": "ask", "id": ask }))["row"].clone();
    assert!(row.to_string().contains("Allow other machines and sandboxes to use Docker"), "{row}");

    // One the place was given nothing of: asked for, never run.
    w.client.done("integration.connect", json!({ "integration_id": "aws", "default_node": studio }));
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "aws", "args": ["s3", "ls"] })).await.contains("integration_request_access"));
    let call = w.call("integration_request_access", json!({ "integration": "aws", "reason": "List the buckets for the report", "tier": "read_only" })).await;
    let asked = w.result(&call).await;
    assert_eq!(asked.error, None, "{asked:?}");
    let rows = w.client.get("rows", json!({ "kind": "integration_access_request" }));
    assert!(rows.to_string().contains("List the buckets for the report"), "{rows}");

    // The catalog says what this thread may use; Docker, kept elsewhere,
    // is offered to no thread here.
    let call = w.call("integration_catalog", json!({})).await;
    let listed: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let of = |id: &str| listed["integrations"].as_array().unwrap().iter().find(|i| i["id"] == id).cloned().unwrap();
    assert_eq!((of("github")["connected"].clone(), of("github")["usable"][0]["profile"].clone(), of("github")["usable"][0]["tier"].clone()), (json!(true), json!("work"), json!("standard")));
    assert_eq!(of("docker")["usable"], json!([]), "its owner turned it off for other machines: never offered here");
    let call = w.call("integration_suggest", json!({ "task": "open a github pull request" })).await;
    let suggested: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(suggested["suggestions"][0]["id"], "github", "{suggested}");
    // A suggestion carries what the agent needs to use it or suggest it
    // well (itm_01M9WKKNX7P0R0GN04P6ZBS7FC); the catalog, its note alone.
    for field in ["recommend_when", "summary_line", "capability_tags", "quick_examples", "safety_notes"] {
        assert!(suggested["suggestions"][0].get(field).is_some_and(|v| !v.is_null()), "a suggestion says {field}: {suggested}");
    }
    let named = w.answered("integration_catalog", json!({ "query": "github" })).await;
    assert!(named["integrations"][0]["id"] == "github" && named["integrations"][0]["recommend_when"].as_str().is_some_and(|note| note.contains("pull requests")), "{named}");
    assert!(of("github").get("quick_examples").is_none() && of("github").get("safety_notes").is_none(), "the catalog stays compact: {listed}");
    let call = w.call("integration_suggest", json!({ "task": "list docker containers" })).await;
    let suggested: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let docker = suggested["suggestions"].as_array().unwrap().iter().find(|s| s["id"] == "docker").cloned().unwrap();
    assert!(docker["next"].as_str().unwrap().contains("only on the machine"), "{docker}");

    // A profile the place was not given is never named: the same words as
    // one that does not exist.
    let signed = w.client.created("integration.profile_add", json!({ "integration_id": "github", "name": "Orbix", "slug": "orbix", "account_label": "orbix-bot", "capability_tier": "admin" }));
    w.hub.signed_in(&signed);
    w.client.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "profiles": [{ "profile": work, "max_capability_tier": "standard" }] }));
    let hidden = w.refused(EXEC_TOOL, json!({ "integration": "github", "profile": "orbix", "args": ["pr", "list"] })).await;
    let missing = w.refused(EXEC_TOOL, json!({ "integration": "github", "profile": "nope", "args": ["pr", "list"] })).await;
    assert_eq!(hidden.replace("\"orbix\"", "X"), missing.replace("\"nope\"", "X"));
    let call = w.call("integration_catalog", json!({ "query": "github" })).await;
    let listed = w.result(&call).await.content;
    assert!(!listed.to_lowercase().contains("orbix"), "{listed}");

    // A read-only grant runs GitHub's reads alone
    // (`runtime.tier_subcommands.read_only`), never a write or `gh api`.
    w.grant("github", "read_only");
    // Both profiles are the place's again: a call names one.
    let several = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"] })).await;
    assert!(several.contains("name one") && several.contains("work") && several.contains("orbix"), "{several}");
    for read in [&["pr", "list"][..], &["auth", "status"], &["run", "view", "42", "--log-failed"]] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "github", "profile": "work", "args": read })).await;
        let order = w.studio_runs_for(&call, "ok\n").await;
        assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.argv == words(read)), "{read:?}: {:?}", order.op);
        assert_eq!(w.result(&call).await.error, None, "{read:?} runs at read-only");
    }
    for write in [&["pr", "create", "--title", "x"][..], &["issue", "close", "7"], &["api", "user"], &["api", "-X", "DELETE", "/repos/o/r"], &["secret", "set", "TOKEN"], &["repo", "delete", "o/r", "--yes"]] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "profile": "work", "args": write })).await;
        assert!(why.contains("read-only"), "{write:?}: {why}");
    }

    // A revoked machine is never sent a run.
    w.grant("github", "standard");
    w.client.done("node.revoke", json!({ "node": studio }));
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "github", "profile": "work", "args": ["pr", "list"] })).await.contains("no longer paired"));
    let _ = (&w.hub, &w.laptop_id);
}

/// GitHub's full remote access (`itm_01MA5HV4QB0NPHNV49QK9ZZG4N`), on a
/// studio that pipes a run's input: a call's `stdin` goes whole and only
/// as given; `gh api /...` names its endpoint from the root and a flag's
/// value is never touched, so a host path stays refused; `output_kb` goes
/// to 1024; `auth status` runs, its token never printed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn github_pipes_input_names_endpoints_from_the_root_and_returns_long_output() {
    let mut w = World::open("integrations-github-full", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_STDIN_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();

    // Its input, whole, beside the words that read it.
    let query = "{\"query\":\"{ viewer { login } }\"}";
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["api", "graphql", "--input", "-"], "stdin": query })).await;
    let order = w.studio_runs_for(&call, "{\"data\":{}}").await;
    let IntegrationOp::Exec { run, stdin, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!((run.argv.clone(), stdin.as_deref()), (words(&["api", "graphql", "--input", "-"]), Some(query)));
    let result = w.result(&call).await;
    assert_eq!(result.error, None, "{result:?}");
    assert!(!result.content.contains("viewer"), "the input is never said back: {}", result.content);
    // `null` is none; anything but text, or more than 512 KiB, is refused
    // before any machine is asked, by its size alone.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "stdin": null })).await;
    let order = w.studio_runs_for(&call, "").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { stdin: None, .. }), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["gist", "create", "-"], "stdin": ["a"] })).await.contains("`stdin` is text"));
    let big = "SECRETBODY".repeat(512 * 1024 / 10 + 1);
    let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "create", "--body-file", "-"], "stdin": big })).await;
    assert!(why.contains("at most 512 KiB") && !why.contains("SECRETBODY"), "{why}");

    // An endpoint from the root, read as gh reads it; a flag's value never
    // changed.
    for (asked, sent) in [
        (&["api", "/user"][..], &["api", "user"][..]),
        (&["api", "-X", "PATCH", "/repos/o/r", "-f", "description=x"][..], &["api", "-X", "PATCH", "repos/o/r", "-f", "description=x"][..]),
        (&["api", "--paginate", "--jq", ".[].name", "/user/repos"], &["api", "--paginate", "--jq", ".[].name", "user/repos"]),
        (&["api", "--", "/user"][..], &["api", "--", "user"][..]),
    ] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": asked })).await;
        let order = w.studio_runs_for(&call, "{}").await;
        assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.argv == words(sent)), "{asked:?}: {:?}", order.op);
        assert_eq!(w.result(&call).await.error, None, "{asked:?}");
    }
    // What still names a host path is refused before any machine is asked.
    for (asked, word) in [
        (&["api", "--input", "/etc/passwd", "/user"][..], "/etc/passwd"),
        (&["api", "-F", "x=@/etc/passwd", "/user"][..], "x=@/etc/passwd"),
        (&["api", "/../etc/passwd"][..], "/../etc/passwd"),
        (&["api", "//evil.example/x"][..], "//evil.example/x"),
        (&["api", "/~root"][..], "/~root"),
        (&["api", "/$HOME"][..], "/$HOME"),
        (&["release", "upload", "v1", "/etc/passwd"][..], "/etc/passwd"),
    ] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": asked })).await;
        assert!(why.contains(&format!("`{word}` names a path outside this run's own folder")), "{asked:?}: {why}");
    }

    // Up to 1024 KiB a stream when asked; more is held to it. All of it
    // given: nothing is said of seeing more.
    for (kb, bytes) in [(1024, 1024 * 1024), (4096, 1024 * 1024), (300, 300 * 1024)] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["run", "view", "42", "--log-failed"], "output_kb": kb })).await;
        let order = w.studio_runs_for(&call, "log").await;
        assert!(matches!(&order.op, IntegrationOp::Exec { max_output_bytes, .. } if *max_output_bytes == bytes), "{kb}: {:?}", order.op);
        let result = w.result(&call).await;
        assert_eq!(result.error, None);
        let answer: Value = serde_json::from_str(&result.content).unwrap();
        assert!(answer["truncated"] == false && answer.get("note").is_none(), "{kb}: {answer}");
    }
    // Cut: the answer names `output_kb`, which a worker is not shown, until
    // it was asked for all there is.
    for (asked, names_it) in [(json!({}), true), (json!({ "output_kb": 1024 }), false)] {
        let mut args = json!({ "integration": "github", "args": ["run", "view", "42", "--log-failed"] });
        args.as_object_mut().unwrap().extend(asked.as_object().unwrap().clone());
        let call = w.call(EXEC_TOOL, args).await;
        let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
        let ran = IntegrationRunOutput { exit_code: Some(0), stdout: "log".into(), truncated: true, ..IntegrationRunOutput::default() };
        w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
        let answer: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
        let note = answer["note"].as_str().unwrap_or_else(|| panic!("{answer}"));
        assert!(answer["truncated"] == true && answer["stdout"] == "log" && note.contains("narrower"), "{answer}");
        assert_eq!(note.contains("`output_kb` (up to 1024)"), names_it, "{note}");
    }

    // Who is signed in, and the token's scopes; never the token.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["auth", "status", "--hostname", "github.com"] })).await;
    let order = w.studio_runs_for(&call, "Logged in to github.com account octo\n").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.argv == words(&["auth", "status", "--hostname", "github.com"])));
    assert_eq!(w.result(&call).await.error, None);
    for shown in [&["auth", "status", "-t"][..], &["auth", "status", "--show-token"], &["auth", "status", "-at"], &["auth", "status", "--show-token=true"]] {
        assert!(w.refused(EXEC_TOOL, json!({ "integration": "github", "args": shown })).await.contains("blocked"), "{shown:?}");
    }
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["auth", "token"] })).await.contains("blocked"));
    // Step 3 P2-1: refused before any machine is asked, under either name.
    for logs in [&["codespace", "logs"][..], &["cs", "logs"], &["cs", "logs", "-c", "monalisa-x"]] {
        assert!(w.refused(EXEC_TOOL, json!({ "integration": "github", "args": logs })).await.contains("blocked"), "{logs:?}");
    }
    let _ = (&w.hub, &w.laptop_id);
}

/// `itm_01MAAXY6A78JFG9HK51WGEKPFJ`: `gh pr create` spawns `git` whatever
/// it is given, and `git` stays blocked on a call from elsewhere. Such a
/// call is refused on the hub, no machine asked, with the way that works
/// (`gh api ... /pulls --input -`); its help still runs. One that spawned
/// `git` only at run time comes back as it ran, with that way beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_proxied_github_call_that_spawns_git_is_told_the_way_that_works() {
    let mut w = World::open("integrations-github-git", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_STDIN_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();

    // Refused before the round trip, every word of the call's own given.
    let create = ["pr", "create", "--repo", "o/r", "--base", "main", "--head", "feat", "--title", "t", "--body-file", "-"];
    let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": create, "stdin": "body" })).await;
    assert!(why.contains("`gh pr create` spawns `git`") && why.contains("gh api -X POST repos/OWNER/REPO/pulls --input -"), "{why}");
    for clones in [&["pr", "checkout", "7", "--repo", "o/r"][..], &["repo", "clone", "o/r"]] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": clones })).await;
        assert!(why.contains("spawns `git`") && why.contains("`git_fetch`, `branch_publish`, `branch_push`"), "{clones:?}: {why}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "no machine is asked");

    // Its help is printed, never run with `git`: sent as asked.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "create", "--help"] })).await;
    let order = w.studio_runs_for(&call, "Create a pull request on GitHub.\n").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.proxied && run.argv == words(&["pr", "create", "--help"])), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);

    // `git` refused at run time: the run's own answer, untouched, and the
    // way that works beside it.
    let stderr = "failed to run git: fork/exec /usr/bin/git: operation not permitted\n";
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["repo", "sync"] })).await;
    let ran = IntegrationRunOutput { exit_code: Some(1), stdout: String::new(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: stderr.into(), truncated: false, duration_ms: 9, live_view_url: None };
    let order = w.studio_answers(IntegrationResult::Ran(ran)).await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.argv == words(&["repo", "sync"])), "{:?}", order.op);
    let result = w.result(&call).await;
    assert_eq!(result.error, None, "{result:?}");
    let answer: Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!((answer["exit_code"].as_i64(), answer["stderr"].as_str(), answer["stdout"].as_str()), (Some(1), Some(stderr), Some("")), "{answer}");
    let hint = answer["hint"].as_str().unwrap_or_else(|| panic!("a hint: {answer}"));
    assert!(hint.contains("gh api -X POST repos/OWNER/REPO/pulls --input -") && hint.contains("--repo OWNER/REPO") && hint.contains("`git_fetch`, `branch_publish`, `branch_push`"), "{hint}");

    // Any other failure is said as it was, with nothing beside it.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["repo", "view", "o/r"] })).await;
    let ran = IntegrationRunOutput { exit_code: Some(1), stdout: String::new(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: "GraphQL: Could not resolve to a Repository\n".into(), truncated: false, duration_ms: 9, live_view_url: None };
    w.studio_answers(IntegrationResult::Ran(ran)).await;
    let answer: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert!(answer.get("hint").is_none(), "{answer}");
    let _ = (&w.hub, &w.laptop_id);
}

/// On the machine that keeps it, `gh` reaches that machine's own `git`:
/// `pr create` is sent to it as asked, and a failure is said as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_local_github_pr_create_reaches_its_own_machine() {
    let mut w = World::open("integrations-github-git-local", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::LaptopHosts).await;
    let laptop = w.laptop_id.clone();
    w.connect("github", &laptop, Some(("Work", "work")), "standard").unwrap();
    let asked = ["pr", "create", "--repo", "o/r", "--base", "main", "--head", "feat", "--title", "t", "--body", "b"];
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": asked })).await;
    let order = tokio::time::timeout(QUICK, w.laptop.until("the laptop's order", order_of)).await.expect("the laptop is asked");
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if !run.proxied && run.argv == words(&asked)), "{:?}", order.op);
    let stderr = "failed to run git: fork/exec /usr/bin/git: operation not permitted\n";
    let ran = IntegrationRunOutput { exit_code: Some(1), stdout: String::new(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: stderr.into(), truncated: false, duration_ms: 9, live_view_url: None };
    w.laptop.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
    let result = w.result(&call).await;
    assert_eq!(result.error, None, "{result:?}");
    let answer: Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!((answer["exit_code"].as_i64(), answer["stderr"].as_str()), (Some(1), Some(stderr)), "{answer}");
    assert!(answer.get("hint").is_none(), "a run on its own machine is never told its git is blocked: {answer}");
    let _ = &w.hub;
}

/// Fix Wave L7-A: on its own machine Bruno starts in the thread's folder, or
/// in the one inside it the call names; a folder that climbs out never leaves
/// the hub, one a tool is not audited for is refused, and an older machine is
/// told to update where one was named, else runs as it always has.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tool_that_works_on_files_starts_in_its_threads_folder_on_its_own_machine() {
    let mut features = vec![INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let ran = |order: &IntegrationOrder| NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(0), stdout: "ok\n".into(), ..IntegrationRunOutput::default() }) });
    // The test hub's own few hold none that works on files.
    let whole = |hub: &mut HubProcess, plugins: &Path, _: &str| {
        every_bundled(plugins);
        hub.stop();
        hub.start_again();
    };
    let mut old = World::open_with("integrations-run-folder-old", &features, Runs::LaptopHosts, whole).await;
    let laptop = old.laptop_id.clone();
    old.connect("bruno", &laptop, None, "standard");
    let why = old.refused(EXEC_TOOL, json!({ "integration": "bruno", "args": ["run"], "folder": "api" })).await;
    assert!(why.contains("nothing was run") && why.contains("update pill.dev on that machine"), "{why}");
    let call = old.call(EXEC_TOOL, json!({ "integration": "bruno", "args": ["run"] })).await;
    let order = tokio::time::timeout(QUICK, old.laptop.until("the laptop's order", order_of)).await.expect("the laptop is asked");
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.run_folder.is_none()), "never sent what it would drop: {:?}", order.op);
    old.laptop.send(&ran(&order)).await;
    let answer: Value = serde_json::from_str(&old.result(&call).await.content).unwrap();
    assert!(answer["hint"].as_str().is_some_and(|hint| hint.contains("empty folder")), "{answer}");
    drop(old);

    features.push(INTEGRATION_RUN_FOLDER_FEATURE);
    let mut w = World::open_with("integrations-run-folder", &features, Runs::LaptopHosts, whole).await;
    let laptop = w.laptop_id.clone();
    w.connect("bruno", &laptop, None, "standard");
    w.connect("github", &laptop, Some(("Work", "work")), "standard").unwrap();
    for within in [None, Some("api/users")] {
        let mut args = json!({ "integration": "bruno", "args": ["run"] });
        if let Some(within) = within {
            args["folder"] = json!(within);
        }
        let call = w.call(EXEC_TOOL, args).await;
        let order = tokio::time::timeout(QUICK, w.laptop.until("the laptop's order", order_of)).await.expect("the laptop is asked");
        let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
        // This thread was given no folder: its machine knows the one it made.
        assert_eq!((run.proxied, run.run_folder.clone()), (false, Some(RunFolder::Thread { thread: w.thread.clone(), root: None, within: within.map(str::to_owned) })));
        w.laptop.send(&ran(&order)).await;
        let answer: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
        assert!(answer.get("hint").is_none(), "{answer}");
    }
    for (integration, folder, says) in [("bruno", "../other", "`..`"), ("bruno", "/etc", "absolute"), ("github", "api", "full paths")] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": integration, "args": ["pr", "list"], "folder": folder })).await;
        assert!(why.contains(says), "{integration} {folder}: {why}");
    }
    // One that starts among the thread's files is never given any beside.
    for (folder, says) in [(Value::Null, "runtime.allow_input_files"), (json!("api"), "`folder` or `input_files`, never both")] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "bruno", "args": ["run"], "folder": folder, "input_files": ["api"] })).await;
        assert!(why.contains(says), "{folder}: {why}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(500), w.laptop.until("an order", order_of)).await.is_err(), "refused before the machine is asked");
}

/// Fix Wave L7-A: a call from another machine is never given a folder of the
/// thread's, which is not there: MLflow keeps its store with its profile,
/// Bruno is told it had none, and Web Browser says why no browser started. On a
/// hub as it ships, Web Browser's call goes as it always did, whatever its
/// machine can hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_from_elsewhere_keeps_its_store_and_is_told_what_it_cannot_do() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUN_FOLDER_FEATURE, pill_proto::integrations_exec::INTEGRATION_REMOTE_BROWSER_FEATURE];
    let mut w = World::open_with("integrations-run-folder-elsewhere", &features, Runs::Laptop, |hub, plugins, _studio| {
        every_bundled(plugins);
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    for tool in ["mlflow", "bruno", "agent-browser"] {
        w.connect(tool, &studio, None, "standard");
    }
    let call = w.call(EXEC_TOOL, json!({ "integration": "mlflow", "args": ["experiments", "create", "-n", "x"] })).await;
    let order = w.studio_runs("Created\n").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.proxied && run.run_folder == Some(RunFolder::Profile)), "{:?}", order.op);
    let answer: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert!(answer.get("hint").is_none(), "{answer}");

    let call = w.call(EXEC_TOOL, json!({ "integration": "bruno", "args": ["run"] })).await;
    let order = w.studio_runs("").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.proxied && run.run_folder.is_none()), "{:?}", order.op);
    let answer: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert!(answer["hint"].as_str().is_some_and(|hint| hint.contains("another machine") && hint.contains("`stdin`")), "{answer}");
    let why = w.refused(EXEC_TOOL, json!({ "integration": "bruno", "args": ["run"], "folder": "api" })).await;
    assert!(why.contains("runs on another machine"), "{why}");

    // What it says on macOS past its socket folder, and the first of all.
    for stderr in ["✗ Daemon process exited during startup with no error output.", "✗ Failed to create socket directory: File exists (os error 17)", "✗ Auto-launch failed: Failed to launch Chrome"] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "agent-browser", "args": ["open", "https://example.com"] })).await;
        let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
        let ended = IntegrationRunOutput { exit_code: Some(1), stderr: stderr.into(), ..IntegrationRunOutput::default() };
        w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ended) })).await;
        let answer: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
        assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.proxied && !run.remote_browser), "{:?}", order.op);
        assert_eq!((answer["exit_code"].as_i64(), answer["stderr"].as_str()), (Some(1), Some(stderr)), "its own words, as they were");
        assert!(answer["hint"].as_str().is_some_and(|hint| hint.contains("only for threads on its own machine")), "{answer}");
    }
}

/// On a hub that offers it, a machine that does not say it holds a browser for
/// a call from elsewhere (an older one, Windows, a Linux kernel that cannot) is
/// never sent one; a cloud browser's call goes as it always did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_that_holds_no_browser_is_never_sent_a_call_for_one() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut w = World::open_with("integrations-no-held-browser", &features, Runs::Laptop, |hub, plugins, _studio| {
        every_bundled(plugins);
        hub.set_env("PILL_HUB_FEATURES", pill_proto::integrations_exec::REMOTE_BROWSER_PRODUCT_FEATURE);
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("agent-browser", &studio, None, "standard");
    let why = w.refused(EXEC_TOOL, json!({ "integration": "agent-browser", "args": ["open", "https://example.com"] })).await;
    assert!(why.contains("cannot open a browser for another machine or a sandbox") && why.contains("Update it"), "{why}");

    let call = w.call(EXEC_TOOL, json!({ "integration": "agent-browser", "args": ["-p", "browser-use", "open", "https://example.com"] })).await;
    let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.proxied && !run.remote_browser), "{:?}", order.op);
    let ended = IntegrationRunOutput { exit_code: Some(1), stderr: "✗ Daemon process exited during startup with no error output.".into(), ..IntegrationRunOutput::default() };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ended) })).await;
    let answer: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert!(answer["hint"].as_str().is_some_and(|hint| hint.contains("cloud browser only for threads on its own machine")), "{answer}");
}

/// A machine that says it holds a browser for calls from elsewhere is sent
/// one, marked as such; one that did not come up there is told what to do.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_from_elsewhere_drives_a_browser_where_its_machine_holds_one() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, pill_proto::integrations_exec::INTEGRATION_REMOTE_BROWSER_FEATURE];
    let mut w = World::open_with("integrations-held-browser", &features, Runs::Laptop, |hub, plugins, _studio| {
        every_bundled(plugins);
        hub.set_env("PILL_HUB_FEATURES", pill_proto::integrations_exec::REMOTE_BROWSER_PRODUCT_FEATURE);
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("agent-browser", &studio, None, "standard");
    w.connect("bruno", &studio, None, "standard");
    let call = w.call(EXEC_TOOL, json!({ "integration": "agent-browser", "args": ["open", "https://example.com"] })).await;
    let order = w.studio_runs("✓ Example Domain\n").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.proxied && run.remote_browser), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);

    let call = w.call(EXEC_TOOL, json!({ "integration": "agent-browser", "args": ["open", "https://example.com"] })).await;
    let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
    let ended = IntegrationRunOutput { exit_code: Some(1), stderr: "✗ Auto-launch failed: Failed to launch Chrome".into(), ..IntegrationRunOutput::default() };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ended) })).await;
    let answer: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert!(answer["hint"].as_str().is_some_and(|hint| hint.contains("could not start its browser")), "{answer}");

    // No other integration is ever marked so.
    let call = w.call(EXEC_TOOL, json!({ "integration": "bruno", "args": ["run"] })).await;
    let order = w.studio_runs("").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.proxied && !run.remote_browser), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);
}

/// Wave AMN-4: an agent reaching for a cloud through the Layer-2 tools is
/// told, whole, how to make a server there and attach it as an
/// Agent-Managed node (`agent_hints.agent_managed_node`): in its
/// suggestion and in the Settings catalog (`setup`); the catalog's note
/// marks it by its transports alone. An integration that cannot host one
/// says nothing of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_is_told_how_to_make_an_agent_managed_node_through_a_cloud() {
    let mut w = World::open("integrations-agent-managed", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let written: Value = serde_json::from_str(&std::fs::read_to_string(plugins().join("integrations/aws/pill-plugin.json")).unwrap()).unwrap();
    let hint = written["agent_hints"]["agent_managed_node"].clone();
    assert_eq!(hint["supported"], true, "AWS carries agent_managed_node: {hint}");
    let steps = hint["provisioning_steps"].to_string();
    assert!(steps.contains("integration_id aws") && steps.contains("hub_ssh_public_key") && steps.contains("node:<managed_node_id>"), "{steps}");

    // Suggested for a server task, with the whole hint.
    let call = w.call("integration_suggest", json!({ "task": "launch an EC2 instance on AWS for a game server" })).await;
    let suggested: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(suggested["suggestions"][0]["id"], "aws", "{suggested}");
    assert_eq!(suggested["suggestions"][0]["agent_managed_node"], hint, "{suggested}");
    let call = w.call("integration_suggest", json!({ "task": "open a github pull request" })).await;
    let suggested: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(suggested["suggestions"][0]["id"], "github", "{suggested}");
    assert!(suggested["suggestions"][0].get("agent_managed_node").is_none(), "{suggested}");

    // The catalog stays compact (Review 1 P2-1): its note marks a cloud
    // by its transports alone, by query and whole. Whole, every built-in
    // that carries a hint (AWS, Contabo, ...) is marked so, and no other.
    let marker = json!({ "transports": hint["transports"] });
    let call = w.call("integration_catalog", json!({ "query": "aws" })).await;
    let listed: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let aws = listed["integrations"].as_array().unwrap().iter().find(|i| i["id"] == "aws").cloned().unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(aws["agent_managed_node"], marker, "{listed}");
    // Looked up by name, it says how to use it too; a broad listing does not.
    assert_eq!((&aws["quick_examples"], &aws["safety_notes"]), (&written["agent_hints"]["quick_examples"], &written["agent_hints"]["safety_notes"]), "{listed}");
    let call = w.call("integration_catalog", json!({})).await;
    let listed: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let marked_by_manifest = |id: &str| -> Value {
        let Ok(raw) = std::fs::read_to_string(plugins().join(format!("integrations/{id}/pill-plugin.json"))) else { return Value::Null };
        let node = serde_json::from_str::<Value>(&raw).unwrap()["agent_hints"]["agent_managed_node"].clone();
        if node.is_null() {
            return Value::Null;
        }
        let transports = if node["transports"].is_null() { json!(["ssh_tunnel", "outbound_join"]) } else { node["transports"].clone() };
        json!({ "transports": transports })
    };
    assert!(!listed.to_string().contains("provisioning_steps"), "the steps are integration_suggest's alone");
    for listed in listed["integrations"].as_array().unwrap() {
        let id = listed["id"].as_str().unwrap();
        let said = w.answered("integration_catalog", json!({ "query": id })).await;
        let item = &said["integrations"][0];
        assert_eq!(item["id"], id, "the one named comes first: {said}");
        let want = if id == "aws" { marker.clone() } else { marked_by_manifest(id) };
        assert_eq!(item.get("agent_managed_node").cloned().unwrap_or(Value::Null), want, "{item}");
        assert!(!said.to_string().contains("provisioning_steps"), "the steps are integration_suggest's alone");
    }

    // The Settings catalog a thread reads with `setup`: null where none.
    for (id, want) in [("aws", hint.clone()), ("github", Value::Null), ("docker", Value::Null), ("stripe-link", Value::Null)] {
        let setup = w.answered("integration_catalog", json!({ "setup": true, "query": id })).await;
        assert_eq!((&setup["entries"][0]["id"], &setup["entries"][0]["agent_managed_node"]), (&json!(id), &want), "{setup}");
    }
}

/// `#26009` Step 3a P2-3 / P2-6(b,c): calls at once from one thread raise
/// one ask; the owner's yes turns Other machines and sandboxes back on (the
/// hub finishing `integration.update` as the owner) and the call then runs
/// on the host; a no stands, and the thread is told so instead of asking
/// again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_answer_to_a_reach_ask_is_honoured_and_asked_once() {
    let mut w = World::open("integrations-proxy-reach-ask", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let docker = w.client.created("integration.connect", json!({ "integration_id": "docker", "default_node": studio }));
    w.grant("docker", "standard");
    w.client.done("integration.update", json!({ "connection": docker, "proxy_allowed": false }));
    let part_of = |w: &mut World, ask: &str| w.client.get("row", json!({ "kind": "ask", "id": ask }))["row"]["parts"][0]["id"].as_str().unwrap().to_owned();

    // Two calls at once: one ask.
    let (first, second) = (w.call(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await, w.call(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await);
    // Both results, in whichever order they come: `until` drops a frame it does not pick.
    let mut got: std::collections::HashMap<String, ToolResult> = std::collections::HashMap::new();
    w.laptop
        .until("both calls' results", |frame| {
            if let HubFrame::ToolResult(result) = frame {
                if result.call == first || result.call == second {
                    got.insert(result.call.clone(), result.clone());
                }
            }
            (got.len() == 2).then_some(())
        })
        .await;
    let (a, b) = (&got[&first], &got[&second]);
    assert_eq!((a.error.as_deref(), b.error.as_deref()), (None, None), "{a:?} {b:?}");
    let (a, b): (Value, Value) = (serde_json::from_str(&a.content).unwrap(), serde_json::from_str(&b.content).unwrap());
    assert_eq!((a["asked"].as_bool(), b["asked"].as_bool()), (Some(true), Some(true)), "{a} {b}");
    assert_eq!(a["ask"], b["ask"], "never two asks for the same thing: {a} {b}");
    let ask = a["ask"].as_str().unwrap().to_owned();

    // The owner's yes: turned back on, and the call runs held on the host.
    let part = part_of(&mut w, &ask);
    w.client.done("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } }));
    let mut on = false;
    for _ in 0..50 {
        let rows = w.client.get("rows", json!({ "kind": "integration_connection" }));
        if rows.to_string().contains("\"proxy_allowed\":true") {
            on = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(on, "the owner's yes turned it on");
    let call = w.call(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await;
    let order = w.studio_runs("CONTAINER ID\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied, "held on its host");
    assert_eq!(w.result(&call).await.error, None);

    // Off again: asked anew; the owner's no stands, and is said.
    w.client.done("integration.update", json!({ "connection": docker, "proxy_allowed": false }));
    let asked = w.answered(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await;
    let again = asked["ask"].as_str().unwrap().to_owned();
    assert_ne!(again, ask, "a new ask once the switch moved");
    let part = part_of(&mut w, &again);
    w.client.done("ask.answer", json!({ "ask": again, "part": part, "value": { "kind": "no" } }));
    let refused = w.answered(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await;
    assert_eq!((refused["asked"].as_bool(), refused["refused"].as_bool(), refused["proxy_allowed"].as_bool()), (Some(false), Some(true), Some(false)), "{refused}");
    let told = w.answered("integration_request_access", json!({ "integration": "docker", "reason": "ps" })).await;
    assert_eq!(told["refused"].as_bool(), Some(true), "never asked again: {told}");
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent the studio");
    let _ = (&w.hub, &w.laptop_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_an_isolated_vm_is_held_as_a_caller_from_elsewhere() {
    let mut w = World::open("integrations-proxy-vm", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::VmOnLaptop).await;
    let (studio, laptop) = (w.studio_id.clone(), w.laptop_id.clone());
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["repo", "view"] })).await;
    let order = w.studio_runs("pill-tech/pill\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied, "a VM is never its host machine");
    assert_eq!(w.result(&call).await.error, None);
    // Docker kept on the laptop itself, its owner's switch off: still not
    // the VM's. The laptop holds no call from elsewhere in a sandbox of its
    // own, so turning the switch back on would open nothing: said, never
    // asked (`#26009` Review 1 m2).
    let docker = w.client.created("integration.connect", json!({ "integration_id": "docker", "default_node": laptop }));
    w.grant("docker", "standard");
    w.client.done("integration.update", json!({ "connection": docker, "proxy_allowed": false }));
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await.contains("only on the machine that keeps it"));
    assert!(w.refused("integration_request_access", json!({ "integration": "docker", "reason": "ps" })).await.contains("turned off Other machines and sandboxes"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_from_before_is_never_sent_an_integration() {
    let mut w = World::open("integrations-proxy-old", &[], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"] })).await.contains("update this machine"));
}

/// A3b-2: a call from elsewhere is held in the OS's own sandbox on the
/// host, so a machine whose pill.dev is from before is told to update, and
/// one whose system cannot confine (Windows, Linux without Landlock) is
/// told so, never to update (A3b-2 Review 2 P2-1); its own threads still
/// use it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_that_cannot_hold_a_call_in_the_oss_sandbox_is_never_sent_one() {
    let mut w = World::open("integrations-proxy-unconfined", &[INTEGRATION_EXEC_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    let said = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"] })).await;
    assert!(said.contains("update this machine"), "{said}");

    let mut w = World::open("integrations-proxy-no-confine", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    let said = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"] })).await;
    assert!(said.contains("system cannot hold") && !said.contains("update"), "{said}");

    // `#17089`: a node that holds a call in its sandbox but says nothing of
    // its network runs a pill.dev from before egress confinement: told to
    // update, never sent the call (no silent downgrade).
    let mut w = World::open("integrations-proxy-no-egress", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    let said = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"] })).await;
    assert!(said.contains("from before integrations' network egress confinement: update this machine's pill.dev, then retry"), "{said}");
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");
}

/// `#62133` P2-1: a Windows machine without its administrator setup holds a
/// tool that reaches no network for threads elsewhere, and no other. It and
/// each tool are said so in the catalog, the owner is asked to turn the
/// first back on and never the second (it would open nothing), and turned
/// on, the first runs there and the second is refused in words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_windows_machine_before_its_setup_lets_in_a_tool_that_reaches_no_network_alone() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_FEATURE];
    let mut w = World::open_with("integrations-proxy-windows-offline", &features, Runs::Laptop, |hub, plugins, _| {
        with_shipped(plugins, "pandoc");
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    let catalog = w.client.get("read", json!({ "name": "integration.catalog", "args": {} }));
    let caps = &catalog["node_capabilities"][&studio];
    assert_eq!((&caps["sandboxes_integrations"], &caps["sandboxes_offline_integrations"], &caps["confinement_tier"]), (&json!(false), &json!(true), &json!("appcontainer")), "{caps}");
    let offline = |id: &str| catalog["entries"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap_or_else(|| panic!("{id} listed"))["runtime"]["offline"].clone();
    assert_eq!((offline("pandoc"), offline("docker")), (json!(true), json!(false)));

    let pandoc = w.client.created("integration.connect", json!({ "integration_id": "pandoc", "default_node": studio }));
    let docker = w.client.created("integration.connect", json!({ "integration_id": "docker", "default_node": studio }));
    for (id, connection) in [("pandoc", &pandoc), ("docker", &docker)] {
        w.grant(id, "standard");
        w.client.done("integration.update", json!({ "connection": connection, "proxy_allowed": false }));
    }
    let asked = w.answered(EXEC_TOOL, json!({ "integration": "pandoc", "args": ["--version"] })).await;
    assert_eq!(asked["asked"].as_bool(), Some(true), "turned back on, it runs there: {asked}");
    let again = w.answered("integration_request_access", json!({ "integration": "pandoc", "reason": "Convert the report" })).await;
    assert_eq!((again["asked"].as_bool(), &again["ask"]), (Some(true), &asked["ask"]), "{again}");
    for (tool, args) in [(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })), ("integration_request_access", json!({ "integration": "docker", "reason": "List the containers" }))] {
        let refused = w.refused(tool, args).await;
        assert!(refused.contains("Docker runs only on the"), "{tool}: never asked for: {refused}");
    }

    for connection in [&pandoc, &docker] {
        w.client.done("integration.update", json!({ "connection": connection, "proxy_allowed": true }));
    }
    let call = w.call(EXEC_TOOL, json!({ "integration": "pandoc", "args": ["--version"] })).await;
    let order = w.studio_runs_for(&call, "pandoc 3\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied && !run.reaches_network(), "held there, offline: {run:?}");
    assert_eq!(w.result(&call).await.error, None);
    let refused = w.refused(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await;
    assert!(refused.contains("one-time administrator setup"), "{refused}");
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");
}

/// A pure-SaaS CLI that runs `node` besides its own program and is opted in
/// for other machines, written into a world's plugins folder. It has the
/// runtime PostHog's CLI had before its built-in moved to PostHog's hosted
/// server, on no vendor's own hosts.
fn with_helped_cli(plugins: &Path) {
    let manifest = json!({
        "spec": 1,
        "id": "dev.pill.helped",
        "name": "Helped",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "pill.dev",
        "built_in": true,
        "icon": "icon.svg",
        "summary": "Queries a service through its own helper",
        "setup_url": "https://us.example.com/settings/keys",
        "category": "research_data",
        "tier": "open_source_cli",
        "license": "MIT",
        "upstream_repo": "https://github.com/example/helped",
        "binary_name": "helped-cli",
        "install": { "strategy": "cargo", "version": "0.20.2", "package_spec": "helped-cli", "no_auto_update": true },
        "runtime": {
            "mode": "cli",
            "command": "helped-cli",
            "blocked_flags": [{ "flag": "--host" }],
            "exec_helpers": ["node"],
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "proxy_allowed": true,
            "capability_tiers": ["read_only", "standard", "admin"]
        },
        "profiles": { "multi_profile": true, "isolation": "xdg_env", "default_profile": "default" },
        "auth": {
            "flow": "api_key_guided",
            "secrets": [{ "name": "api_key", "env": "HELPED_API_KEY", "label": "API key", "create_url": "https://us.example.com/settings/keys" }],
            "test_args": ["api", "whoami"]
        },
        "agent_hints": { "summary_line": "Queries a service.", "recommend_when": "Use to query the example service.", "capability_tags": ["example", "query"], "quick_examples": [], "safety_notes": [] },
        "permissions": { "network": ["us.example.com", "eu.example.com"] }
    });
    let to = plugins.join("integrations").join("helped");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
}

/// The shipped manifest of `id`, copied into a world's plugins folder.
fn with_shipped(plugins: &Path, id: &str) {
    let to = plugins.join("integrations").join(id);
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(self::plugins().join("integrations").join(id).join("pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
}

/// `#18273`: a CLI opted in with its helper (`runtime.exec_helpers:
/// ["node"]`): a call from elsewhere carries the helper to a machine that
/// says it runs helpers, and one from before is told to update, never sent
/// the call (its exec allowlist would refuse `node`). The catalog says
/// which tier holds each machine's calls, read alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_naming_a_helper_goes_only_to_a_machine_that_runs_helpers() {
    let old = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut w = World::open_with("integrations-proxy-helpers-old", &old, Runs::Laptop, |hub, plugins, _| {
        with_helped_cli(plugins);
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("helped", &studio, None, "standard");
    let said = w.refused(EXEC_TOOL, json!({ "integration": "helped", "args": ["api", "tools"] })).await;
    assert!(said.contains("from before integrations' helper programs: update this machine's pill.dev, then retry"), "{said}");
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");
    // A call that names no helper still goes to it.
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"] })).await;
    let order = w.studio_runs("ok\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.exec_helpers.is_empty() && run.proxied);
    assert_eq!(w.result(&call).await.error, None);

    let new = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE];
    let mut w = World::open_with("integrations-proxy-helpers", &new, Runs::Laptop, |hub, plugins, _| {
        with_helped_cli(plugins);
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("helped", &studio, None, "standard");
    let call = w.call(EXEC_TOOL, json!({ "integration": "helped", "args": ["api", "tools"] })).await;
    let order = w.studio_runs("tools\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied && run.program == "helped-cli");
    assert_eq!(run.exec_helpers, words(&["node"]), "its helper, for the studio to find and hold");
    assert_eq!(run.allowed_hosts, words(&["us.example.com", "eu.example.com"]));
    assert_eq!(w.result(&call).await.error, None);
    // Its blocked flags still hold before any machine is asked.
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "helped", "args": ["--host", "https://evil.example.com", "api", "tools"] })).await.contains("--host"));
    let catalog = {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.try_get("read", json!({ "name": "integration.catalog", "args": {} }))).await.unwrap().unwrap()
    };
    let caps = &catalog["node_capabilities"][&studio];
    assert_eq!((caps["exec_helpers"].clone(), caps["confinement_tier"].clone()), (json!(true), json!("user_netns")), "{caps}");
}

/// The shipped Email called from elsewhere: its order names Pill's own
/// `pill-printenv` (to a machine without it, the system's), its
/// mail ports and those its profile's own server gives, to a machine that
/// says it reaches them; one from before is told to update, and a profile
/// whose server is on a port no call may name is refused as that. Neither
/// is sent anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn emails_ports_go_only_to_a_machine_that_reaches_them() {
    let before = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE];
    let now: Vec<&str> = before.iter().copied().chain([INTEGRATION_EGRESS_PORTS_FEATURE]).collect();
    let server = |smtp_port: &str| json!({ "email": "me@example.com", "imap_host": "imap.example.com", "smtp_host": "smtp.example.com", "smtp_port": smtp_port });
    let latest: Vec<&str> = now.iter().copied().chain([INTEGRATION_SECRET_ENV_HELPER_FEATURE]).collect();
    for (name, features, reaches, helper) in [("integrations-proxy-ports-old", &before[..], false, None), ("integrations-proxy-ports", &now[..], true, None), ("integrations-proxy-ports-helper", &latest[..], true, Some("/opt/pill/bin/pill-printenv"))] {
        let mut w = World::open_with(name, features, Runs::Laptop, |hub, plugins, _| {
            with_shipped(plugins, "emails");
            hub.stop();
            hub.start_again();
        })
        .await;
        let studio = w.studio_id.clone();
        w.client.done("integration.connect", json!({ "integration_id": "emails", "default_node": studio }));
        for (slug, smtp_port) in [("own", "2525"), ("plain", "25")] {
            let made = w.client.created("integration.profile_add", json!({ "integration_id": "emails", "name": slug, "slug": slug, "provider": "custom", "fields": server(smtp_port), "capability_tier": "standard" }));
            w.hub.signed_in(&made);
        }
        w.grant("emails", "standard");
        let catalog = {
            let mut client = w.hub.client();
            tokio::task::spawn_blocking(move || client.try_get("read", json!({ "name": "integration.catalog", "args": {} }))).await.unwrap().unwrap()
        };
        let caps = &catalog["node_capabilities"][&studio];
        assert_eq!((&caps["exec_helpers"], &caps["egress_ports"]), (&json!(true), &json!(reaches)), "{caps}");
        let args = |profile: &str| json!({ "integration": "emails", "profile": profile, "args": ["account", "check"] });
        let refused = w.refused(EXEC_TOOL, args("plain")).await;
        assert!(refused.contains("port 25 is not one a call from elsewhere may reach") && !refused.contains("update"), "{refused}");
        if !reaches {
            let refused = w.refused(EXEC_TOOL, args("own")).await;
            assert!(refused.contains("from before integrations' declared network ports: update this machine's pill.dev, then retry"), "{refused}");
        }
        assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");
        if !reaches {
            continue;
        }
        let call = w.call(EXEC_TOOL, args("own")).await;
        let order = w.studio_runs("ok\n").await;
        let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
        assert!(run.proxied && run.exec_helpers == words(&[if helper.is_some() { "pill-printenv" } else { "printenv" }]), "{run:?}");
        // Its config names the same program: by where the machine has it, or
        // the system's by name, with nothing of the machine's to fill in.
        let config = run.seed_files[0].render_with("/p", helper).unwrap();
        assert_eq!(config.matches(&format!("command = [\"{}\", \"HIMALAYA_PASSWORD\"]", helper.unwrap_or("printenv"))).count(), 2, "{config}");
        assert_eq!(run.seed_files[0].render("/p").is_ok(), helper.is_none());
        let port = |port, security| EgressPort { port, security };
        assert_eq!(run.egress_ports, [port(993, EgressPortSecurity::Tls), port(587, EgressPortSecurity::SmtpStarttls), port(2525, EgressPortSecurity::SmtpStarttls)]);
        assert!(["imap.gmail.com", "imap.example.com", "smtp.example.com"].iter().all(|host| run.allowed_hosts.iter().any(|allowed| allowed == host)), "{:?}", run.allowed_hosts);
        assert_eq!(w.result(&call).await.error, None);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blocked_flags_and_the_owners_proxy_choice_are_held_by_the_hub() {
    let mut w = World::open("integrations-proxy-a3b", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    // A caller's blocked flag is refused before any machine is asked.
    let refused = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["api", "--hostname=evil.example", "user"] })).await;
    assert!(refused.contains("--hostname"), "{refused}");
    // #19298: a word naming a host path is refused by the hub too, and
    // the host is never sent the call (its node refuses it again).
    let refused = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["api", "--input", "fileb:///etc/hosts"] })).await;
    assert!(refused.contains("`fileb:///etc/hosts` names a path outside this run's own folder"), "{refused}");
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");
    // The order carries the flags, so the studio holds them too.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"] })).await;
    let order = w.studio_runs("ok\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    // GitHub's own (`alias set`, `auth status`) and the copy's `api --hostname`.
    assert_eq!(run.blocked_flags.len(), 5, "{:?}", run.blocked_flags);
    assert!(run.blocked_flags.iter().any(|rule| rule.flag == "--show-token") && run.blocked_flags.iter().any(|rule| rule.flag == "--hostname"), "{:?}", run.blocked_flags);
    assert_eq!(w.result(&call).await.error, None);

    // Docker is a machine's own: reached from here by default (`#26009`),
    // and contained on its host. The owner's off (Rulings 36, 42) holds it
    // there, and a call from here asks the owner instead of running.
    let connection = w.client.created("integration.connect", json!({ "integration_id": "docker", "default_node": studio }));
    w.grant("docker", "standard");
    let call = w.call(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await;
    let order = w.studio_runs("CONTAINER ID\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied, "on by default, a call from elsewhere is still held in its own folder on the host");
    assert_eq!(w.result(&call).await.error, None);
    w.client.done("integration.update", json!({ "connection": connection, "proxy_allowed": false }));
    assert_eq!(w.answered(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await["asked"].as_bool(), Some(true));
    // Back to the default: on.
    w.client.done("integration.update", json!({ "connection": connection, "clear": ["proxy_allowed"] }));
    let call = w.call(EXEC_TOOL, json!({ "integration": "docker", "args": ["ps"] })).await;
    let order = w.studio_runs("CONTAINER ID\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied);
    assert_eq!(w.result(&call).await.error, None);
}

/// AWS's resource-key `runtime.non_path_flags` reach the plan, so the
/// reported proxied `aws ssm get-parameters --names /a /b /c` passes the
/// check the hub and the node both run, while a path behind any other flag
/// or operation, a list ended by `--` or `--cli-input-json`, a global flag
/// before the operation, and every host path inside a key are still
/// refused. An older hub's run, with no rules, is held to the full check.
#[test]
fn a_planned_aws_resource_key_passes_and_a_path_behind_it_does_not() {
    use pill_proto::integrations_exec::{proxied_escaping_word, EscapeOptions};
    let catalog = Catalog::load(&plugins());
    let aws = catalog.get("aws").expect("aws is bundled");
    let check = |argv: &[&str]| {
        let mut run = plan_run(aws, "work", &words(argv)).unwrap_or_else(|why| panic!("{argv:?}: {why}"));
        run.proxied = true;
        proxied_escaping_word(&run.argv, EscapeOptions::of_run(&run), &run.non_path_flags).cloned()
    };
    let reported = ["ssm", "get-parameters", "--names", "/crpko/dev/release-git-shas/reporting", "/crpko/dev/release-image-digests/reporting", "/crpko/dev/release-tags/reporting", "--region", "ap-south-1"];
    let run = plan_run(aws, "work", &words(&reported)).unwrap();
    let names = run.non_path_flags.iter().find(|rule| rule.flag == "--names" && rule.subcommand.as_deref() == Some(&words(&["ssm", "get-parameters"])[..])).expect("carried to the node");
    assert!(names.allow_leading_slash && names.multiple, "{names:?}");
    assert!(run.non_path_flags.iter().all(|rule| rule.subcommand.is_some()), "never everywhere");
    assert_eq!(check(&reported), None);
    assert_eq!(proxied_escaping_word(&run.argv, EscapeOptions::of_run(&run), &[]).map(String::as_str), Some(reported[3]), "an older hub's run: the full check");
    for ok in [
        &["ssm", "get-parameter", "--name", "/app/dev/db-url", "--with-decryption", "--region", "ap-south-1"][..],
        &["ssm", "get-parameter", "--name=/app/dev/db-url"],
        &["ssm", "get-parameters-by-path", "--path", "/app/dev/", "--recursive"],
        &["ssm", "describe-parameters", "--parameter-filters", "Key=Name,Option=BeginsWith,Values=/crpko/"],
        &["logs", "filter-log-events", "--log-group-name", "/aws/lambda/fn", "--filter-pattern", "ERROR"],
        &["logs", "start-query", "--log-group-names", "/aws/lambda/a", "/aws/lambda/b", "--start-time", "1", "--end-time", "2", "--query-string", "fields @message"],
        &["iam", "list-roles", "--path-prefix", "/"],
        &["iam", "create-role", "--role-name", "r", "--path", "/service-role/", "--assume-role-policy-document", "{}"],
        &["secretsmanager", "get-secret-value", "--secret-id", "/app/dev/db"],
    ] {
        assert_eq!(check(ok), None, "{ok:?}");
    }
    for (bad, word) in [
        (&["s3", "cp", "/etc/passwd", "s3://b/k"][..], "/etc/passwd"),
        (&["--region", "ap-south-1", "ssm", "get-parameters", "--names", "/ok"], "/ok"),
        (&["ssm", "put-parameter", "--name", "/ok", "--value", "/etc/passwd"], "/etc/passwd"),
        (&["ssm", "get-parameters", "--names", "/ok", "--cli-input-json", "file:///etc/passwd"], "file:///etc/passwd"),
        (&["ssm", "get-parameters", "--names", "/ok", "--", "/etc/passwd"], "/etc/passwd"),
        (&["ssm", "get-parameters", "--names=/a", "/b"], "/b"),
        (&["ssm", "get-parameter", "--name", "/crpko/../etc/passwd"], "/crpko/../etc/passwd"),
        (&["ssm", "get-parameter", "--name", "//etc/passwd"], "//etc/passwd"),
        (&["ssm", "get-parameter", "--name", " /etc/passwd"], " /etc/passwd"),
        (&["ssm", "get-parameter", "--name", "/a,file:///etc/passwd"], "/a,file:///etc/passwd"),
        (&["ssm", "get-parameter", "--name", "/a@/etc/passwd"], "/a@/etc/passwd"),
        (&["ssm", "get-parameters", "--names", "/ok", "~/x"], "~/x"),
        (&["iam", "list-roles", "--path-prefix", "/.."], "/.."),
        (&["secretsmanager", "get-secret-value", "--secret-id", "file://secret"], "file://secret"),
        (&["ssm", "describe-parameters", "--parameter-filters", "Key=Name,Values@=file://notes.txt"], "Key=Name,Values@=file://notes.txt"),
        (&["ssm", "describe-parameters", "--parameter-filters", "Key@=fileb://x"], "Key@=fileb://x"),
        (&["ssm", "describe-parameters", "--parameter-filters", "Key=Type,Values=SecureString", "Key=Name,Values@=file://notes.txt"], "Key=Name,Values@=file://notes.txt"),
        (&["ssm", "describe-parameters", "--parameter-filters=Key@=file://x"], "--parameter-filters=Key@=file://x"),
        (&["ssm", "get-parameters", "--names", "/ok", "Key@=fileb://x"], "Key@=fileb://x"),
    ] {
        assert_eq!(check(bad).as_deref(), Some(word), "{bad:?}");
    }
}

/// AWS's resource keys from another machine: the reported
/// `ssm get-parameters --names /a /b /c` is sent the host as asked, its
/// manifest's scoped rules riding the order so the host reads them again,
/// while a path behind another flag or operation, a list ended by `--` or
/// `--cli-input-json`, an attached value's next word and a host path inside
/// a key are refused before any machine is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_aws_resource_key_from_elsewhere_is_sent_and_a_host_path_behind_it_is_not() {
    let mut w = World::open("integrations-proxy-aws-keys", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "aws", "default_node": studio }));
    let work = w.client.created("integration.profile_add", json!({ "integration_id": "aws", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin", "fields": { "access_key_id": "AKIAEXAMPLE" } }));
    w.hub.signed_in(&work);
    w.grant("aws", "standard");

    let reported = ["ssm", "get-parameters", "--names", "/crpko/dev/release-git-shas/reporting", "/crpko/dev/release-image-digests/reporting", "/crpko/dev/release-tags/reporting", "--region", "ap-south-1"];
    let call = w.call(EXEC_TOOL, json!({ "integration": "aws", "args": reported })).await;
    let order = w.studio_runs_for(&call, "{\"Parameters\":[]}").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied && run.program == "aws", "{run:?}");
    assert_eq!(run.argv, words(&reported), "the words as asked");
    let names = run.non_path_flags.iter().find(|rule| rule.flag == "--names" && rule.subcommand.as_deref() == Some(&words(&["ssm", "get-parameters"])[..]));
    assert!(names.is_some_and(|rule| rule.allow_leading_slash && rule.multiple), "carried to the host, which reads them again: {:?}", run.non_path_flags);
    assert_eq!(w.result(&call).await.error, None);
    let call = w.call(EXEC_TOOL, json!({ "integration": "aws", "args": ["iam", "list-roles", "--path-prefix", "/"] })).await;
    let order = w.studio_runs_for(&call, "{}").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.argv == words(&["iam", "list-roles", "--path-prefix", "/"])), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);

    for (asked, word) in [
        (&["s3", "cp", "/etc/passwd", "s3://b/k"][..], "/etc/passwd"),
        (&["--region", "ap-south-1", "ssm", "get-parameters", "--names", "/ok"], "/ok"),
        (&["ssm", "put-parameter", "--name", "/ok", "--value", "/etc/passwd"], "/etc/passwd"),
        (&["ssm", "get-parameters", "--names", "/ok", "--cli-input-json", "file:///etc/passwd"], "file:///etc/passwd"),
        (&["ssm", "get-parameters", "--names", "/ok", "--", "/etc/passwd"], "/etc/passwd"),
        (&["ssm", "get-parameters", "--names=/a", "/b"], "/b"),
        (&["ssm", "get-parameter", "--name", "/crpko/../etc/passwd"], "/crpko/../etc/passwd"),
        (&["ssm", "get-parameter", "--name", "//etc/passwd"], "//etc/passwd"),
        (&["ssm", "get-parameter", "--name", "/a@/etc/passwd"], "/a@/etc/passwd"),
        (&["ssm", "describe-parameters", "--parameter-filters", "Key=Name,Values@=file://notes.txt"], "Key=Name,Values@=file://notes.txt"),
        (&["ssm", "describe-parameters", "--parameter-filters", "Key=Type,Values=SecureString", "Key@=fileb://x"], "Key@=fileb://x"),
    ] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "aws", "args": asked })).await;
        assert!(why.contains(&format!("`{word}` names a path outside this run's own folder")), "{asked:?}: {why}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");
}

/// A GitHub search for a leading-`/` term from another machine: the reported
/// `gh search code /tx/info` is sent the host word for word, its manifest's
/// positional rules riding the order so the host reads them again, while a
/// path in a flag's value, after a switch, inside the term or behind another
/// subcommand is refused before any machine is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_github_search_for_a_leading_slash_is_sent_and_a_host_path_beside_it_is_not() {
    let mut w = World::open("integrations-proxy-gh-search", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    let reported = ["search", "code", "/tx/info", "--owner", "Equicom-Crypto", "--limit", "30", "--json", "repository,path"];
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": reported })).await;
    let order = w.studio_runs_for(&call, "[]").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied && run.program == "gh", "{run:?}");
    assert_eq!(run.argv, words(&reported), "the words as asked");
    let rule = run.non_path_positionals.iter().find(|rule| rule.subcommand == words(&["search", "code"]));
    assert!(rule.is_some_and(|rule| rule.allow_leading_slash && rule.value_flags.iter().any(|flag| flag == "--owner")), "carried to the host, which reads them again: {:?}", run.non_path_positionals);
    assert_eq!(w.result(&call).await.error, None);

    for (asked, word) in [
        (&["search", "code", "/ok", "--owner", "/etc/passwd"][..], "/etc/passwd"),
        (&["search", "code", "--web", "/etc/passwd"], "/etc/passwd"),
        (&["search", "code", "--template", "--input", "/etc/passwd"], "/etc/passwd"),
        (&["search", "code", "--owner", "--", "/etc/passwd"], "/etc/passwd"),
        (&["search", "code", "/a/../etc/passwd"], "/a/../etc/passwd"),
        (&["search", "code", "file:/etc/passwd"], "file:/etc/passwd"),
        (&["gist", "create", "/etc/passwd"], "/etc/passwd"),
    ] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": asked })).await;
        assert!(why.contains(&format!("`{word}` names a path outside this run's own folder")), "{asked:?}: {why}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");
}

/// `#19298` Review 2 m2/m3 and `#25091` Step 4: what every proxied call is
/// held to (`..:`, `${UNSET:-/x}`, `%NAME%`) is refused by the hub before
/// any machine is asked, while a manifest with neither switch passes a
/// search's `path:/src` and an Ensembl region; a bare `$HOME` where the
/// manifest sets `runtime.block_bare_env_vars`, and a coder path where it
/// sets `runtime.block_coder_paths` (FFmpeg as shipped), are refused too,
/// each switch riding the order so the host refuses them again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_coder_path_a_drive_relative_path_or_a_bare_variable_is_never_sent_to_the_host() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    // GitHub as opted in: neither switch.
    let mut w = World::open("integrations-proxy-residuals-off", &features, Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    for bad in ["..:/host", "${UNSET:-/etc/passwd}", "./..${HOME}", "%USERPROFILE%\\x"] {
        let refused = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["api", "repos/o/r", bad] })).await;
        assert!(refused.contains(&format!("`{bad}` names a path outside this run's own folder")), "{bad}: {refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["search", "code", "path:/src", "resource_name:/api/users", "X:100-200", "$HOME"] })).await;
    let order = w.studio_runs("ok\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied && !run.block_coder_paths && !run.block_bare_env_vars, "neither switch: a search's words go");
    assert_eq!(run.argv, words(&["search", "code", "path:/src", "resource_name:/api/users", "X:100-200", "$HOME"]));
    assert_eq!(w.result(&call).await.error, None);

    // GitHub blocking bare variables, and FFmpeg as shipped (coder paths
    // blocked), opted in for other machines.
    let mut w = World::open_with("integrations-proxy-residuals", &features, Runs::Laptop, |hub, plugins, _| {
        let file = plugins.join("integrations/github/pill-plugin.json");
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        manifest["runtime"]["block_bare_env_vars"] = json!(true);
        std::fs::write(&file, manifest.to_string()).unwrap();
        let mut ffmpeg: Value = serde_json::from_str(&std::fs::read_to_string(self::plugins().join("integrations/ffmpeg/pill-plugin.json")).unwrap()).unwrap();
        assert_eq!(ffmpeg["runtime"]["block_coder_paths"], json!(true), "as shipped");
        ffmpeg["runtime"]["proxy_allowed"] = json!(true);
        let to = plugins.join("integrations/ffmpeg");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("pill-plugin.json"), ffmpeg.to_string()).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard");
    w.connect("ffmpeg", &studio, None, "standard");
    for (integration, bad) in [
        ("github", "$HOME"),
        ("github", "--input=$HOME"),
        ("github", "-d$HOME"),
        ("github", "$HOME.bak"),
        ("github", "${TMPDIR}x"),
        ("ffmpeg", "text:/etc/passwd"),
        ("ffmpeg", "text://etc/passwd"),
        ("ffmpeg", "concat:/a|/b"),
        ("ffmpeg", "concat:local.mp4|/etc/passwd"),
        ("ffmpeg", "concat:data:,'|/etc/passwd"),
        ("ffmpeg", "subfile,,start,0,end,100,:/etc/passwd"),
        ("ffmpeg", "8BIM:/etc/passwd"),
        ("ffmpeg", "--in:text:/etc/passwd"),
        ("ffmpeg", "C:\\Windows"),
        ("ffmpeg", "..:/host"),
    ] {
        let args = if integration == "github" { json!(["api", "repos/o/r", bad]) } else { json!(["-i", bad, "out.mp4"]) };
        let refused = w.refused(EXEC_TOOL, json!({ "integration": integration, "args": args })).await;
        assert!(refused.contains(&format!("`{bad}` names a path outside this run's own folder")), "{integration} {bad}: {refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");
    // What names no host path goes, the switches riding the orders.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list", "--search", "costs $50", "--head", "owner:feat/branch", "path:/src"] })).await;
    let order = w.studio_runs("ok\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied && run.block_bare_env_vars && !run.block_coder_paths, "carried to the host, which checks again");
    assert_eq!(w.result(&call).await.error, None);
    let call = w.call(EXEC_TOOL, json!({ "integration": "ffmpeg", "args": ["-ss", "00:00:05", "-i", "in.mp4", "-map", "0:v:0", "-c:V:0", "libx264", "out.mp4"] })).await;
    let order = w.studio_runs("ok\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied && run.block_coder_paths && !run.block_bare_env_vars && run.program == "ffmpeg", "carried to the host, which checks again");
    assert_eq!(w.result(&call).await.error, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_extension_is_paired_only_from_its_machines_screen_and_its_store_is_the_manifests() {
    use pill_proto::integrations_exec::{ExtensionPairStatus, HostProof, PairLink};
    let mut w = World::open("integrations-proxy-pair", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "your-browser", "default_node": studio }));
    let proof = "ab".repeat(32);
    let refused = |said: Value| said.to_string();

    // No proof, or an empty one: refused by the hub, the studio never
    // asked; a client's own `client_on_host` is never believed.
    for args in [json!({ "integration": "your-browser", "step": "start", "client_on_host": true }), json!({ "integration": "your-browser", "step": "start", "host_proof": "" }), json!({ "integration": "your-browser", "step": "open_store", "browser": "chrome" })] {
        let said = w.pair_cmd(args.clone()).await.unwrap().unwrap_err();
        assert!(refused(said.clone()).contains("Open Pill on the studio"), "{args}: {said}");
    }

    // A proof the studio says is not its own (of its length, or not):
    // refused, nothing started.
    for wrong in ["cd".repeat(32), "ab".to_owned()] {
        let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "start", "host_proof": wrong }));
        let check = w.studio_answers(IntegrationResult::HostChecked { on_host: false }).await;
        assert!(matches!(&check.op, IntegrationOp::HostCheck { host_proof: Some(HostProof(p)) } if *p == wrong), "{:?}", check.op);
        assert!(refused(asked.await.unwrap().unwrap_err()).contains("Open Pill on the studio"));
    }
    // A studio that checks the proof again at the step and finds it is
    // not its own: the same words.
    let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "start", "host_proof": proof }));
    w.studio_answers(IntegrationResult::HostChecked { on_host: true }).await;
    w.studio_answers(IntegrationResult::Refused { reason: "not_on_host: open Pill on this machine to set up its browser".into() }).await;
    assert!(refused(asked.await.unwrap().unwrap_err()).contains("Open Pill on the studio"));

    // Its own: the link is made, on the studio's clipboard.
    let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "start", "host_proof": proof, "replace_browser_id": "b-1" }));
    w.studio_answers(IntegrationResult::HostChecked { on_host: true }).await;
    let start = w.studio_answers(IntegrationResult::PairStarted { copied_on_host: true, expires_at: 1, pair_link: None }).await;
    let IntegrationOp::ExtensionPairStart { pair, replace_browser_id, host_proof } = &start.op else { panic!("{:?}", start.op) };
    assert_eq!(replace_browser_id.as_deref(), Some("b-1"));
    assert!(host_proof.is_some(), "the studio checks the proof again");
    assert!(pair.run.profile_env.get("BSK_HOME").is_some_and(|v| v == "{shared_dir}"), "one `bsk` service per machine: {:?}", pair.run.profile_env);
    assert_eq!(asked.await.unwrap().unwrap()["output"]["kind"], "done");
    // A clipboard that could not take it: the link comes back to this screen.
    let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "start", "host_proof": proof }));
    w.studio_answers(IntegrationResult::HostChecked { on_host: true }).await;
    w.studio_answers(IntegrationResult::PairStarted { copied_on_host: false, expires_at: 7, pair_link: Some(PairLink("ws://127.0.0.1:52800/#bsk-local.v1.ONE".into())) }).await;
    let answer = asked.await.unwrap().unwrap();
    assert!(answer.to_string().contains("bsk-local.v1.ONE"), "{answer}");

    // An id that could be a flag is refused before anything.
    let said = w.pair_cmd(json!({ "integration": "your-browser", "step": "revoke", "browser_id": "--all" })).await.unwrap().unwrap_err();
    assert!(refused(said.clone()).contains("browser"), "{said}");

    // The store page is the manifest's, never the client's.
    let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "open_store", "browser": "chrome", "url": "https://evil.example/x", "host_proof": proof }));
    w.studio_answers(IntegrationResult::HostChecked { on_host: true }).await;
    let open = w.studio_answers(IntegrationResult::StoreOpened { ok: true, reason: None }).await;
    let IntegrationOp::ExtensionPairOpenStore { browser, url, .. } = &open.op else { panic!("{:?}", open.op) };
    assert_eq!(browser, "chrome");
    assert!(url.starts_with("https://chromewebstore.google.com/"), "{url}");
    assert!(asked.await.unwrap().is_ok());

    // The checklist (a read), the live test, a revoke and a cancel are the
    // owner's from anywhere: no proof asked.
    let asked = w.pair_read(json!({ "integration": "your-browser", "step": "poll" }));
    let poll = w.studio_answers(IntegrationResult::PairStatus(ExtensionPairStatus { helper_installed: true, detected_browsers: vec!["chrome".into()], ..ExtensionPairStatus::default() })).await;
    assert!(matches!(poll.op, IntegrationOp::ExtensionPairPoll { .. }));
    assert_eq!(asked.await.unwrap().unwrap()["detected_browsers"], json!(["chrome"]));
    let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "test", "browser_id": "b-1" }));
    let test = w.studio_answers(IntegrationResult::PairTested { ok: true, reason: None }).await;
    assert!(matches!(&test.op, IntegrationOp::ExtensionPairTest { browser_id: Some(b), .. } if b == "b-1"));
    assert!(asked.await.unwrap().is_ok());
    let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "revoke", "browser_id": "b-1" }));
    let revoke = w.studio_answers(IntegrationResult::PairRevoked { ok: true, reason: None }).await;
    assert!(matches!(&revoke.op, IntegrationOp::ExtensionPairRevoke { browser_id: Some(b), .. } if b == "b-1"));
    assert!(asked.await.unwrap().is_ok());
    let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "cancel", "remove_helper": true }));
    let cancel = w.studio_answers(IntegrationResult::PairCancelled { ok: true, reason: None }).await;
    assert!(matches!(cancel.op, IntegrationOp::ExtensionPairCancel { remove_helper: true, .. }));
    assert!(asked.await.unwrap().is_ok());
    // A failed step says why.
    let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "test" }));
    w.studio_answers(IntegrationResult::PairTested { ok: false, reason: Some("the browser did not answer".into()) }).await;
    assert!(refused(asked.await.unwrap().unwrap_err()).contains("did not answer"));
}

/// A live test that fails because the browser's pairing is gone signs its
/// profile out, so it is offered to pair again. A profile moved to another
/// machine while that was read is left as it stands: what was found is of
/// the machine it left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_pairing_signs_its_profile_out_but_never_one_moved_meanwhile() {
    use pill_proto::integrations_exec::ExtensionPairStatus;
    let mut w = World::open("integrations-proxy-pair-lost", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let (studio, laptop) = (w.studio_id.clone(), w.laptop_id.clone());
    w.client.done("integration.connect", json!({ "integration_id": "your-browser", "default_node": studio }));
    // Neither browser is among those the helper still keeps paired.
    let gone = || IntegrationResult::PairStatus(ExtensionPairStatus { helper_installed: true, daemon_running: true, paired_ids: Some(vec!["another".into()]), ..ExtensionPairStatus::default() });
    let failed = || IntegrationResult::PairTested { ok: false, reason: Some("the browser did not answer".into()) };
    for (slug, moves) in [("chrome", false), ("brave", true)] {
        let id = w.client.created(
            "integration.profile_add",
            json!({ "integration_id": "your-browser", "name": slug, "slug": slug, "account_label": slug, "capability_tier": "standard", "node": studio, "fields": { "browser_id": format!("b-{slug}") } }),
        );
        w.hub.signed_in(&id);
        let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "test", "profile": slug }));
        let test = w.studio_answers(failed()).await;
        assert!(matches!(&test.op, IntegrationOp::ExtensionPairTest { browser_id: Some(b), .. } if *b == format!("b-{slug}")), "{:?}", test.op);
        // Which browsers are still paired is read next, on the machine the
        // profile stood on; one is moved before that is answered.
        let read = tokio::time::timeout(QUICK, w.studio.until("the pairings read", order_of)).await.expect("the pairings are read");
        assert!(matches!(read.op, IntegrationOp::ExtensionPairPoll { .. }), "{:?}", read.op);
        if moves {
            w.client.done("integration.profile_update", json!({ "profile": id, "node": laptop }));
        }
        w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: read.id.clone(), result: gone() })).await;
        assert!(asked.await.unwrap().is_err(), "the failed test says so either way");
        let row = w.client.get("row", json!({ "kind": "integration_profile", "id": id }))["row"].clone();
        assert_eq!(row["auth_state"] == "expired", !moves, "{slug}: {row}");
    }
}

/// A live test opens a window in any connected browser, paired or not: one
/// that passes signs its profile in only where the browser tested is paired
/// (Wave L7-B). A profile bound to a browser that is not is signed out, or
/// left so; one not bound yet, as a new browser's is while it is set up, is
/// left unchecked until the browser it tests is paired. One paired again with
/// another browser tests that one while still bound to the one before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passed_test_signs_a_profile_in_only_where_its_browser_is_paired() {
    use pill_proto::integrations_exec::{ConnectedBrowser, ExtensionPairStatus};
    let mut w = World::open("integrations-proxy-pair-unpaired", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "your-browser", "default_node": studio }));
    // `b-1` is connected; `paired` are those the helper keeps paired.
    let pairings = |paired: &[&str]| {
        let browsers = vec![ConnectedBrowser { browser_id: Some("b-1".into()), paired: paired.contains(&"b-1"), ..ConnectedBrowser::default() }];
        IntegrationResult::PairStatus(ExtensionPairStatus { helper_installed: true, daemon_running: true, extension_connected: true, paired: !paired.is_empty(), browsers, paired_ids: Some(paired.iter().map(|id| (*id).to_owned()).collect()), ..ExtensionPairStatus::default() })
    };
    let unread = || IntegrationResult::Refused { reason: "the helper did not answer".into() };
    // The browser the profile is bound to (`b-1` is tested), whether it was
    // signed in, what the pairings read after the test say, and how it then
    // stands.
    let cases = [
        ("signed-out", Some("b-1"), false, pairings(&["another"]), "expired"),
        ("signed-in", Some("b-1"), true, pairings(&["another"]), "expired"),
        ("paired", Some("b-1"), false, pairings(&["b-1"]), "ok"),
        ("unread", Some("b-1"), false, unread(), "unchecked"),
        ("setup-unpaired", None, false, pairings(&["another"]), "unchecked"),
        ("setup-paired", None, false, pairings(&["b-1"]), "ok"),
        ("again-unpaired", Some("b-0"), false, pairings(&["another"]), "expired"),
        ("again-paired", Some("b-0"), false, pairings(&["b-1"]), "ok"),
    ];
    for (slug, bound, signed_in, read, stands) in cases {
        let fields = bound.map_or_else(|| json!({}), |id| json!({ "browser_id": id }));
        let id = w.client.created("integration.profile_add", json!({ "integration_id": "your-browser", "name": slug, "slug": slug, "account_label": slug, "capability_tier": "standard", "node": studio, "fields": fields }));
        if signed_in {
            w.hub.signed_in(&id);
        }
        let asked = w.pair_cmd(json!({ "integration": "your-browser", "step": "test", "profile": slug, "browser_id": "b-1" }));
        w.studio_answers(IntegrationResult::PairTested { ok: true, reason: None }).await;
        let poll = w.studio_answers(read).await;
        assert!(matches!(poll.op, IntegrationOp::ExtensionPairPoll { .. }), "{slug}: {:?}", poll.op);
        assert!(asked.await.unwrap().is_ok(), "{slug}: the browser answered");
        let row = w.client.get("row", json!({ "kind": "integration_profile", "id": id }))["row"].clone();
        assert_eq!(row["auth_state"], stands, "{slug}: {row}");
    }
}

/// A new browser's checklist is read on a machine named outright, before
/// anything is connected there, so the sheet offers the browsers it has;
/// never on a machine that is not the workspace's or was removed, never
/// for a step that acts, and the store page of every Chromium browser is
/// the manifest's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_browsers_checklist_is_read_on_a_named_machine_before_anything_is_connected() {
    use pill_proto::integrations_exec::ExtensionPairStatus;
    let mut w = World::open("integrations-proxy-pair-before", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    // No connection: the poll names the studio and the studio is asked.
    let asked = w.pair_read(json!({ "integration": "your-browser", "step": "poll", "node": studio }));
    let poll = w.studio_answers(IntegrationResult::PairStatus(ExtensionPairStatus { detected_browsers: vec!["chrome".into(), "brave".into(), "dia".into()], ..ExtensionPairStatus::default() })).await;
    assert!(matches!(poll.op, IntegrationOp::ExtensionPairPoll { .. }), "{:?}", poll.op);
    assert_eq!(asked.await.unwrap().unwrap()["detected_browsers"], json!(["chrome", "brave", "dia"]));
    // `node_id` reads the same.
    let asked = w.pair_read(json!({ "integration": "your-browser", "step": "poll", "node_id": studio }));
    w.studio_answers(IntegrationResult::PairStatus(ExtensionPairStatus::default())).await;
    assert!(asked.await.unwrap().is_ok());
    // Not a machine's id, or one the workspace does not have: refused
    // before anything is asked.
    for node in ["not a node", "nod_01ARZ3NDEKTSV4RRFFQ69G5F01"] {
        let said = w.pair_read(json!({ "integration": "your-browser", "step": "poll", "node": node })).await.unwrap().unwrap_err();
        assert!(said.to_string().contains("machine"), "{node}: {said}");
    }
    // Named with a profile: refused (a profile keeps to its own machine).
    let said = w.pair_read(json!({ "integration": "your-browser", "step": "poll", "node": studio, "profile": "work" })).await.unwrap().unwrap_err();
    assert!(said.to_string().contains("invalid_arg"), "{said}");
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order", order_of)).await.is_err(), "nothing refused reached the studio");
    // A removed machine is none.
    w.client.done("node.revoke", json!({ "node": studio }));
    let said = w.pair_read(json!({ "integration": "your-browser", "step": "poll", "node": studio })).await.unwrap().unwrap_err();
    assert!(said.to_string().contains("removed") || said.to_string().contains("no machine"), "{said}");
    // The command never takes a machine: every step that acts keeps to
    // its connection, and there is none.
    let said = w.pair_cmd(json!({ "integration": "your-browser", "step": "test", "node": w.laptop_id.clone() })).await.unwrap().unwrap_err();
    assert!(said.to_string().contains("pick the machine"), "{said}");
}

/// Review 1 P2-6: a machine named outright is the owner's read alone.
/// Anyone else (a thread, a member who is not the owner) reading a new
/// browser's checklist on a named machine is refused before anything is
/// asked of it, by the read and by the command alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_named_machines_checklist_is_the_owners_read_alone() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("integrations-pair-node-owner");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let at = now_ms();
    let clock = std::sync::Arc::new(ManualClock::at(at));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Shop" }));
    let thread = member.created("thread.create", json!({ "title": "Ops", "project": project, "harness": "a-harness" }));
    let node = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01";
    // A thread's own read of it, with a machine named: the owner's alone.
    let mut agent = connect_thread(&hub, &thread_id(&thread), at);
    for named in [json!({ "node": node }), json!({ "node_id": node })] {
        let mut args = json!({ "integration": "your-browser", "step": "poll" });
        args.as_object_mut().unwrap().extend(named.as_object().unwrap().clone());
        // Held at the door: a thread's read of it is no tool of its own
        // (its own `integration_extension_pair` lets the node go, below).
        let refused = tokio::task::block_in_place(|| agent.try_get("read", json!({ "name": "integration.extension_pair", "args": args.clone() }))).unwrap_err();
        let said = refused.to_string();
        assert!(refused["ok"] == false && (said.contains("owner") || said.contains("not one of this thread's tools")), "{args}: {refused}");
    }
    // A member who is not the owner, by the command (a step that acts; the
    // checklist itself is only ever read): refused the same.
    let stranger: pill_proto::MemberId = pill_proto::IdGen::new().id(7);
    match hub.needs().commands.send_unrecorded(stranger, "p-node".into(), "integration.extension_pair".into(), json!({ "integration": "your-browser", "step": "test", "node": node }), Vec::new()).await {
        Some(Err(rejected)) => assert!(rejected.to_string().contains("owner"), "{rejected}"),
        other => panic!("a member who is not the owner never sets up an extension on a named machine: {other:?}"),
    }
    // And by the read, the checklist on a machine named outright: refused as
    // the owner's alone, before the machine is looked for. The owner's own
    // read of it goes on to say there is no such machine.
    for named in [json!({ "node": node }), json!({ "node_id": node })] {
        let mut args = json!({ "integration": "your-browser", "step": "poll" });
        args.as_object_mut().unwrap().extend(named.as_object().unwrap().clone());
        let read = |member: pill_proto::MemberId| {
            let (way, args) = (hub.way.clone(), args.clone());
            async move { pill_hub::integrations::client_extension_pair(&way, &pill_proto::Actor::Member { member }, &args).await.unwrap_err() }
        };
        let refused = read(pill_proto::IdGen::new().id(7)).await;
        assert!(refused.contains("owner's alone"), "{args}: {refused}");
        let asked = read(owner.parse().expect("the owner's id")).await;
        assert!(asked.contains("no machine"), "{args}: {asked}");
    }
}

/// Review 1 P2-6: a thread's own `integration_extension_pair` never names
/// a machine. Its `node` is let go before the read (`setup_tool`), so the
/// checklist read is the machine its setup is bound to (the profile's,
/// else the connection's), never the one it named; a step that acts keeps
/// to that machine too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_pair_steps_keep_to_the_bound_machine_whatever_node_it_names() {
    use pill_proto::integrations_exec::ExtensionPairStatus;
    let mut w = World::open("integrations-proxy-pair-thread-node", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let (studio, laptop) = (w.studio_id.clone(), w.laptop_id.clone());
    // Your Browser offers read-only and standard alone: made at standard.
    w.client.done("integration.connect", json!({ "integration_id": "your-browser", "default_node": studio }));
    let chrome = w.client.created("integration.profile_add", json!({ "integration_id": "your-browser", "name": "Chrome", "slug": "chrome", "account_label": "Chrome on the studio", "capability_tier": "standard" }));
    w.hub.signed_in(&chrome);
    w.grant("your-browser", "standard");
    for named in [json!({ "node": laptop }), json!({ "node_id": laptop })] {
        let mut args = json!({ "integration": "your-browser", "step": "poll" });
        args.as_object_mut().unwrap().extend(named.as_object().unwrap().clone());
        let call = w.call("integration_extension_pair", args.clone()).await;
        let order = w.studio_answers(IntegrationResult::PairStatus(ExtensionPairStatus { helper_installed: true, ..ExtensionPairStatus::default() })).await;
        assert!(matches!(order.op, IntegrationOp::ExtensionPairPoll { .. }), "{args}: {:?}", order.op);
        let result = w.result(&call).await;
        assert!(result.error.is_none(), "{args}: read on the bound machine, never refused for the node it named: {result:?}");
        assert!(result.content.contains("helper_installed"), "{}", result.content);
    }
    // A step that acts, naming the laptop: run on the studio all the same.
    let call = w.call("integration_extension_pair", json!({ "integration": "your-browser", "step": "test", "node": laptop })).await;
    let order = w.studio_answers(IntegrationResult::PairTested { ok: true, reason: None }).await;
    assert!(matches!(order.op, IntegrationOp::ExtensionPairTest { .. }), "{:?}", order.op);
    let _ = w.result(&call).await;
    assert!(tokio::time::timeout(Duration::from_millis(300), w.laptop.until("an order", order_of)).await.is_err(), "the machine a thread named was never asked");
}

/// Every Chromium browser Your Browser offers opens BrowserSkill's page on
/// the manifest's own store: Edge on Edge Add-ons, the rest on the Chrome
/// Web Store.
#[test]
fn every_chromium_browser_opens_the_manifests_own_store_page() {
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(plugins().join("integrations/your-browser/pill-plugin.json")).unwrap()).unwrap();
    let stores = raw["auth"]["extension_pair"]["stores"].as_array().unwrap();
    let every = ["chrome", "edge", "arc", "brave", "vivaldi", "opera", "opera_gx", "chromium", "helium", "comet", "chrome_beta", "chrome_canary"];
    assert_eq!(stores.iter().map(|s| s["browser"].as_str().unwrap()).collect::<Vec<_>>(), every);
    let catalog = Catalog::load(&plugins());
    let entry = catalog.get("your-browser").unwrap();
    for browser in every {
        let url = entry.store_url(browser).unwrap_or_else(|| panic!("{browser} has a store page"));
        let want = if browser == "edge" { "https://microsoftedge.microsoft.com/addons/" } else { "https://chromewebstore.google.com/detail/hhcmgoofomhgciiibhipgmgkgnoenaoi" };
        assert!(url.starts_with(want), "{browser}: {url}");
    }
    assert_eq!(entry.store_url("dia"), None, "Dia is set up locally, never from a store");
}

type Line = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A screen on the hub's feed (`pill_sync::Feed`): what it is sent, kept.
struct Screen {
    line: Line,
    frames: Vec<pill_proto::client::FeedFrame>,
}

impl Screen {
    async fn dial(address: &str, token: &str) -> Screen {
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut screen = Screen { line, frames: Vec::new() };
        screen.say(json!({ "t": "hello", "token": token })).await;
        assert!(screen.until(|s| s.frames.iter().any(|f| matches!(f, pill_proto::client::FeedFrame::Welcome(_)))).await, "welcomed");
        screen
    }

    async fn say(&mut self, frame: Value) {
        use futures_util::SinkExt;
        let frame: pill_proto::client::ClientFrame = serde_json::from_value(frame).expect("a client's frame");
        self.line.send(tokio_tungstenite::tungstenite::Message::Binary(pill_sync::codec::encode(&frame, pill_sync::codec::Packing::default()).to_vec())).await.expect("sent");
    }

    async fn until(&mut self, done: impl Fn(&Screen) -> bool) -> bool {
        use futures_util::StreamExt;
        let end = std::time::Instant::now() + QUICK;
        while !done(self) {
            let left = end.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            match tokio::time::timeout(left, self.line.next()).await {
                Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(bytes)))) => self.frames.push(pill_sync::codec::decode(&bytes, 64 << 20).expect("a frame")),
                Ok(Some(Ok(_))) => {}
                Ok(None | Some(Err(_))) => panic!("the feed closed the line"),
                Err(_) => return done(self),
            }
        }
        true
    }

    /// The answer to command `id`: its output, or why it was refused.
    fn answer(&self, id: &str) -> Option<Result<Value, String>> {
        use pill_proto::client::FeedFrame;
        self.frames.iter().find_map(|frame| match frame {
            FeedFrame::Done(done) if done.id == id => Some(Ok(serde_json::to_value(&done.output).unwrap())),
            FeedFrame::Refused(refused) if refused.id == id => Some(Err(refused.reason.clone())),
            _ => None,
        })
    }

    /// The answer to read `req`: its JSON, or why it failed.
    fn got(&self, req: u64) -> Option<Result<Value, String>> {
        use pill_proto::client::FeedFrame;
        self.frames.iter().find_map(|frame| match frame {
            FeedFrame::ReadGot(got) if got.req == req => Some(Ok(got.answer.clone())),
            FeedFrame::Failed(failed) if failed.req == req => Some(Err(failed.reason.clone())),
            _ => None,
        })
    }

    async fn command(&mut self, id: &str, args: Value) {
        self.say(json!({ "t": "cmd", "id": id, "name": "integration.extension_pair", "args": args })).await;
    }

    async fn answered(&mut self, id: &str) -> Result<Value, String> {
        let id = id.to_owned();
        assert!(self.until(|s| s.answer(&id).is_some()).await, "`{id}` was answered");
        self.answer(&id).unwrap()
    }

    async fn read(&mut self, req: u64, args: Value) -> Result<Value, String> {
        self.say(json!({ "t": "get", "req": req, "what": "read", "name": "integration.extension_pair", "args": args })).await;
        assert!(self.until(|s| s.got(req).is_some()).await, "read {req} was answered");
        self.got(req).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screen_sets_up_an_extension_through_the_feed_and_the_read_only_reads() {
    use pill_proto::integrations_exec::ExtensionPairStatus;
    let mut w = World::open("integrations-proxy-feed", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "your-browser", "default_node": studio }));
    let paired = w.hub.cli(&["device", "The studio's own screen"]);
    assert_eq!(paired["ok"], true, "{paired}");
    let address = w.client.get("status", json!({}))["clients_address"].as_str().expect("where screens dial").to_owned();
    let mut screen = Screen::dial(&address, paired["token"].as_str().unwrap()).await;
    let proof = "ef".repeat(32);

    // No proof, from a screen: refused before the studio is asked.
    screen.command("s-1", json!({ "integration": "your-browser", "step": "start" })).await;
    assert!(screen.answered("s-1").await.unwrap_err().contains("Open Pill on the studio"));
    // A proof the studio says is not its own.
    screen.command("s-2", json!({ "integration": "your-browser", "step": "start", "host_proof": proof })).await;
    w.studio_answers(IntegrationResult::HostChecked { on_host: false }).await;
    assert!(screen.answered("s-2").await.unwrap_err().contains("Open Pill on the studio"));
    // Its own: started, through the feed's held-aside lane.
    screen.command("s-3", json!({ "integration": "your-browser", "step": "start", "host_proof": proof })).await;
    w.studio_answers(IntegrationResult::HostChecked { on_host: true }).await;
    let start = w.studio_answers(IntegrationResult::PairStarted { copied_on_host: true, expires_at: 1, pair_link: None }).await;
    assert!(matches!(start.op, IntegrationOp::ExtensionPairStart { .. }));
    assert_eq!(screen.answered("s-3").await.unwrap()["kind"], "done");
    // The same id again is the first answer: nothing is asked twice.
    screen.command("s-3", json!({ "integration": "your-browser", "step": "start", "host_proof": proof })).await;
    // A revoke that names no browser and does not ask for all: refused.
    screen.command("s-4", json!({ "integration": "your-browser", "step": "revoke" })).await;
    assert!(screen.answered("s-4").await.unwrap_err().contains("invalid_arg"));

    // The read reads the checklist alone.
    let asked = tokio::spawn(async move {
        let got = screen.read(1, json!({ "integration": "your-browser", "step": "poll" })).await;
        (screen, got)
    });
    w.studio_answers(IntegrationResult::PairStatus(ExtensionPairStatus { helper_installed: true, ..ExtensionPairStatus::default() })).await;
    let (mut screen, got) = asked.await.unwrap();
    assert_eq!(got.unwrap()["helper_installed"], true);
    for step in ["start", "revoke", "test", "cancel", "open_store"] {
        let refused = screen.read(10, json!({ "integration": "your-browser", "step": step, "host_proof": proof, "all": true })).await;
        assert!(refused.as_ref().unwrap_err().contains("command"), "{step}: {refused:?}");
        screen.frames.clear();
    }
    assert!(tokio::time::timeout(Duration::from_millis(500), w.studio.until("an order", order_of)).await.is_err(), "no read ran a step");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_owner_sets_up_an_extension_and_other_commands_pass_through() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("integrations-pair-owner");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let _owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let needs = hub.needs();
    let stranger: pill_proto::MemberId = pill_proto::IdGen::new().id(7);
    let args = json!({ "integration": "your-browser", "step": "cancel" });
    match needs.commands.send_unrecorded(stranger.clone(), "p-1".into(), "integration.extension_pair".into(), args, Vec::new()).await {
        Some(Err(rejected)) => assert!(rejected.to_string().contains("owner"), "{rejected}"),
        other => panic!("a member who is not the owner never sets up an extension: {other:?}"),
    }
    // Wave B's setup commands are the owner's alone too.
    for name in [
        "integration.install",
        "integration.profile_secret_set",
        "integration.profile_import",
        "integration.profile_secret_clear",
        "integration.profile_test",
        "integration.owner_step",
        "integration.owner_step_start",
        "integration.owner_step_poll",
        "integration.owner_step_input",
        "integration.owner_step_cancel",
        "integration.open_privacy_pane",
        "integration.remote_mcp_oauth_start",
        "integration.remote_mcp_oauth_poll",
        "integration.remote_mcp_oauth_finish",
        "integration.remote_mcp_oauth_cancel",
    ] {
        match needs.commands.send_unrecorded(stranger.clone(), format!("p-{name}"), name.into(), json!({ "integration_id": "aws", "profile_id": "work", "secrets": { "secret_access_key": "x" }, "session_id": "ostep_x", "flow_id": "rmo_x" }), Vec::new()).await {
            Some(Err(rejected)) => assert!(rejected.to_string().contains("owner"), "{name}: {rejected}"),
            other => panic!("{name}: a member who is not the owner never sets an integration up: {other:?}"),
        }
    }
    // So are the owner's own plugins.
    for name in ["integration.plugin_check", "integration.plugin_add", "integration.plugin_approve", "integration.plugin_remove", "integration.plugin_update"] {
        match needs.commands.send_unrecorded(stranger.clone(), format!("p-{name}"), name.into(), json!({ "file": "/home/sam/w/pill-plugin.json", "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "plugin": "com.example.w" }), Vec::new()).await {
            Some(Err(rejected)) => assert!(rejected.to_string().contains("owner"), "{name}: {rejected}"),
            other => panic!("{name}: a member who is not the owner never adds a plugin: {other:?}"),
        }
    }
    assert!(needs.commands.send_unrecorded(stranger, "p-2".into(), "project.create".into(), json!({ "name": "x" }), Vec::new()).await.is_none(), "a record command is left to `apply`");
}

// ---------------------------------------------------- the manifest's levels

/// A copy of GitHub's manifest as another integration (`dev.pill.<id>`),
/// offering only `tiers`, with `read_only` listing `listed` where given,
/// opted in for other machines.
fn levelled(plugins: &Path, id: &str, tiers: &[&str], listed: Option<Value>) {
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(self::plugins().join("integrations").join("github").join("pill-plugin.json")).unwrap()).unwrap();
    manifest["id"] = json!(format!("dev.pill.{id}"));
    manifest["name"] = json!(format!("Levelled {id}"));
    manifest["runtime"]["capability_tiers"] = json!(tiers);
    manifest["runtime"]["proxy_allowed"] = json!(true);
    // These copies test the levels, not GitHub's contract adapters, whose
    // ops their narrowed levels no longer offer.
    manifest.as_object_mut().unwrap().remove("provides");
    manifest.as_object_mut().unwrap().remove("adapters");
    // Only the lists the test gives: never GitHub's own, whose levels
    // these copies do not offer.
    manifest["auth"].as_object_mut().unwrap().remove("permissions");
    match listed {
        Some(listed) => manifest["runtime"]["tier_subcommands"] = json!({ "read_only": listed }),
        None => {
            manifest["runtime"].as_object_mut().unwrap().remove("tier_subcommands");
        }
    }
    let to = plugins.join("integrations").join(id);
    std::fs::create_dir_all(&to).unwrap();
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
}

fn refusal(refused: Value) -> String {
    refused.to_string()
}

/// `itm_01M9VBYPTN7VYD92D0E50XNNE6`: an integration is held to the levels
/// its manifest offers (`runtime.capability_tiers`) at every choke point:
/// a profile, a place's access, a request and a run. A connection the
/// record kept before it kept them, with a `standard` profile and grant
/// from then, is brought to the manifest as the hub starts (`#68009`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_manifests_levels_hold_every_choke_point_and_a_legacy_connection_too() {
    let mut w = World::open_with("integrations-proxy-levels", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE], Runs::Laptop, |hub, plugins, studio| {
        // Before the catalog knew them: no levels kept, a standard profile
        // and grant on a store's read-only tool, and a read-only grant on a
        // standard-only one.
        let mut client = hub.client();
        for (id, own, given) in [("storefront", "standard", "standard"), ("studio3d", "standard", "read_only")] {
            // Levels a client sends for one the catalog does not hold are cleared.
            client.done("integration.connect", json!({ "integration_id": id, "default_node": studio, "capability_tiers": ["admin"] }));
            let signed = client.created("integration.profile_add", json!({ "integration_id": id, "name": "Shop", "slug": "shop", "account_label": "octo", "capability_tier": own }));
            hub.signed_in(&signed);
            client.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": id, "all_profiles": true, "max_capability_tier": given }));
        }
        // A standard-only tool with a legacy read-only profile beside a standard one.
        client.done("integration.connect", json!({ "integration_id": "modeler", "default_node": studio }));
        let signed = client.created("integration.profile_add", json!({ "integration_id": "modeler", "name": "Old", "slug": "old", "account_label": "octo", "capability_tier": "read_only" }));
        hub.signed_in(&signed);
        let signed = client.created("integration.profile_add", json!({ "integration_id": "modeler", "name": "New", "slug": "new", "account_label": "octo", "capability_tier": "standard" }));
        hub.signed_in(&signed);
        client.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "modeler", "all_profiles": true, "max_capability_tier": "standard" }));
        drop(client);
        levelled(plugins, "storefront", &["read_only"], Some(json!([["store", "info"]])));
        levelled(plugins, "ledger", &["read_only"], None);
        levelled(plugins, "studio3d", &["standard"], None);
        levelled(plugins, "modeler", &["standard"], None);
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    let kept = w.client.get("rows", json!({ "kind": "integration_connection" }));
    let legacy = kept.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == "storefront").cloned().unwrap();
    assert_eq!(legacy["row"]["capability_tiers"], json!(["read_only"]), "kept before the record kept levels, brought to the manifest's at the start: {legacy}");
    let kept = w.client.get("rows", json!({ "kind": "integration_profile" }));
    let own = |id: &str, slug: &str| kept.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == id && r["row"]["slug"] == slug).map(|r| r["row"]["capability_tier"].clone()).unwrap();
    assert_eq!((own("storefront", "shop"), own("modeler", "old")), (json!("read_only"), json!("read_only")), "held down, and never raised to a level offered");

    // A legacy connection, standard profile and grant: said and run as read-only.
    let call = w.call("integration_catalog", json!({ "query": "storefront" })).await;
    let listed: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(listed["integrations"][0]["usable"][0]["tier"], "read_only", "{listed}");
    let call = w.call(EXEC_TOOL, json!({ "integration": "storefront", "args": ["store", "info"] })).await;
    let order = w.studio_runs("Demo store\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["store", "info"]));
    assert_eq!(w.result(&call).await.error, None);
    let refused = w.refused(EXEC_TOOL, json!({ "integration": "storefront", "args": ["hydrogen", "init", "demo"] })).await;
    assert!(refused.contains("read-only"), "the read-only list holds: {refused}");

    // A legacy read-only profile beside a standard one: never offered, never
    // makes a call name one; the standard one is picked.
    let call = w.call("integration_catalog", json!({ "query": "modeler" })).await;
    let listed: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(listed["integrations"][0]["usable"], json!([{ "profile": "new", "name": "New", "tier": "standard" }]), "{listed}");
    let call = w.call(EXEC_TOOL, json!({ "integration": "modeler", "args": ["repo", "view"] })).await;
    let order = w.studio_runs("ok\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.profile, "new");
    assert_eq!(w.result(&call).await.error, None);
    let hidden = w.refused(EXEC_TOOL, json!({ "integration": "modeler", "profile": "old", "args": ["repo", "view"] })).await;
    assert!(!hidden.contains("name one"), "{hidden}");

    // A standard-only one with a legacy read-only grant: nothing to use.
    let call = w.call("integration_catalog", json!({ "query": "studio3d" })).await;
    let listed: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(listed["integrations"][0]["usable"], json!([]), "{listed}");
    let refused = w.refused(EXEC_TOOL, json!({ "integration": "studio3d", "args": ["repo", "view"] })).await;
    assert!(refused.contains("below every level"), "{refused}");
    // Asked for, a level it does not offer is refused before any card; none
    // named is the most it offers (its only level here).
    let said = w.refused("integration_request_access", json!({ "integration": "studio3d", "reason": "Render the part", "tier": "read_only" })).await;
    assert!(said.contains("offers only standard"), "{said}");
    let call = w.call("integration_request_access", json!({ "integration": "studio3d", "reason": "Render the part" })).await;
    let asked: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(asked["tier"], "standard", "{asked}");
    let requests = w.client.get("rows", json!({ "kind": "integration_access_request" }));
    let request = requests.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == "studio3d").cloned().unwrap();
    assert_eq!(request["row"]["requested_tier"], "standard", "{request}");
    w.client.done("integration.resolve_access_request", json!({ "request": request["row"]["id"], "decision": "grant_to_project" }));
    let call = w.call(EXEC_TOOL, json!({ "integration": "studio3d", "args": ["repo", "view"] })).await;
    w.studio_runs("ok\n").await;
    assert_eq!(w.result(&call).await.error, None);
    // The member's own commands: never a level it does not offer.
    let refused = refusal(w.client.cmd("integration.profile_add", json!({ "integration_id": "studio3d", "name": "Viewer", "capability_tier": "read_only" })).unwrap_err());
    assert!(refused.contains("offers only standard"), "{refused}");
    let refused = refusal(w.client.cmd("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "studio3d", "all_profiles": true, "max_capability_tier": "read_only" })).unwrap_err());
    assert!(refused.contains("offers only standard"), "{refused}");
    let viewer = w.client.created("integration.profile_add", json!({ "integration_id": "studio3d", "name": "Viewer" }));
    w.hub.signed_in(&viewer);
    let rows = w.client.get("rows", json!({ "kind": "integration_profile" }));
    let row = rows.as_array().unwrap().iter().find(|r| r["row"]["id"] == viewer.as_str()).cloned().unwrap();
    assert_eq!(row["row"]["capability_tier"], "standard", "{row}");

    // The store's tool, by the member: never standard, read-only when left out.
    let refused = refusal(w.client.cmd("integration.profile_add", json!({ "integration_id": "storefront", "name": "Admin", "capability_tier": "standard" })).unwrap_err());
    assert!(refused.contains("offers only read_only"), "{refused}");
    let shop = row_id(&w.client.get("rows", json!({ "kind": "integration_profile" })), "storefront", "shop");
    let refused = refusal(w.client.cmd("integration.profile_update", json!({ "profile": shop, "capability_tier": "admin" })).unwrap_err());
    assert!(refused.contains("offers only read_only"), "{refused}");
    let refused = refusal(w.client.cmd("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "storefront", "profiles": [{ "profile": shop, "max_capability_tier": "standard" }] })).unwrap_err());
    assert!(refused.contains("offers only read_only") && refused.contains(&format!("profile {shop}")), "names the grant refused: {refused}");
    let said = w.refused("integration_request_access", json!({ "integration": "storefront", "reason": "Scaffold the theme", "tier": "standard" })).await;
    assert!(said.contains("offers only read_only"), "{said}");
    // None named: the most it offers (its only level here).
    let call = w.call("integration_request_access", json!({ "integration": "storefront", "reason": "Read the orders" })).await;
    let asked: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(asked["tier"], "read_only", "{asked}");
    // Where it offers every level, none named is the most: admin.
    w.client.done("integration.connect", json!({ "integration_id": "aws", "default_node": studio }));
    let call = w.call("integration_request_access", json!({ "integration": "aws", "reason": "List the buckets" })).await;
    let asked: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(asked["tier"], "admin", "{asked}");

    // A place's grant of a named profile, its level left out: held to the
    // profile's own, never refused past it (Review 1 P2-1); said outright
    // past it, still refused.
    w.client.done("integration.connect", json!({ "integration_id": "github", "default_node": studio }));
    for (slug, own) in [("std", "standard"), ("adm", "admin"), ("ro", "read_only")] {
        // Signed in, as a check that passed would leave it (a new profile
        // starts unchecked, not usable).
        let made = w.client.created("integration.profile_add", json!({ "integration_id": "github", "name": format!("GitHub {slug}"), "slug": slug, "account_label": "octo", "capability_tier": own }));
        w.hub.signed_in(&made);
    }
    let rows = w.client.get("rows", json!({ "kind": "integration_profile" }));
    let (std, adm, ro) = (row_id(&rows, "github", "std"), row_id(&rows, "github", "adm"), row_id(&rows, "github", "ro"));
    // An agent asking for the standard profile with no level named is told
    // the level the record keeps the request at, never the default (m5).
    let asked = w.answered("integration_request_access", json!({ "integration": "github", "profile": "std", "reason": "List the pull requests" })).await;
    assert_eq!(asked["tier"], "standard", "{asked}");
    for (id, own) in [(&std, "standard"), (&adm, "admin"), (&ro, "read_only")] {
        w.client.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "profiles": [{ "profile": id }] }));
        let policies = w.client.get("rows", json!({ "kind": "integration_access" }));
        let policy = policies.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == "github").cloned().unwrap();
        assert_eq!((policy["row"]["profiles"][0]["profile"].clone(), policy["row"]["profiles"][0]["max_capability_tier"].clone()), (json!(id), json!(own)), "{policy}");
    }
    let refused = refusal(w.client.cmd("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "profiles": [{ "profile": std, "max_capability_tier": "admin" }] })).unwrap_err());
    assert!(refused.contains("past its own tier"), "{refused}");

    let reader = w.client.created("integration.profile_add", json!({ "integration_id": "storefront", "name": "Reader" }));
    w.hub.signed_in(&reader);
    let rows = w.client.get("rows", json!({ "kind": "integration_profile" }));
    let row = rows.as_array().unwrap().iter().find(|r| r["row"]["id"] == reader.as_str()).cloned().unwrap();
    assert_eq!(row["row"]["capability_tier"], "read_only", "left out: the most it offers (its only level): {row}");
    w.client.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "storefront", "all_profiles": true }));
    let policies = w.client.get("rows", json!({ "kind": "integration_access" }));
    let policy = policies.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == "storefront").cloned().unwrap();
    assert_eq!(policy["row"]["max_capability_tier"], "read_only", "{policy}");

    // A read-only tool with no list, connected now: its levels kept, and
    // everything it offers runs as before.
    w.client.done("integration.connect", json!({ "integration_id": "ledger", "default_node": studio, "capability_tiers": ["admin"] }));
    let kept = w.client.get("rows", json!({ "kind": "integration_connection" }));
    let ledger = kept.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == "ledger").cloned().unwrap();
    assert_eq!(ledger["row"]["capability_tiers"], json!(["read_only"]), "the catalog's, never the client's: {ledger}");
    let signed = w.client.created("integration.profile_add", json!({ "integration_id": "ledger", "name": "Books", "slug": "books", "account_label": "octo" }));
    w.hub.signed_in(&signed);
    w.client.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "ledger", "all_profiles": true, "max_capability_tier": null }));
    let call = w.call(EXEC_TOOL, json!({ "integration": "ledger", "args": ["anything", "at", "all"] })).await;
    w.studio_runs("ok\n").await;
    assert_eq!(w.result(&call).await.error, None);
    let call = w.call("integration_catalog", json!({ "query": "ledger" })).await;
    let listed: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(listed["integrations"][0]["usable"][0]["tier"], "read_only", "{listed}");
    let _ = (&w.hub, &w.laptop_id);
}

/// `itm_01M9QGEQP5P0TT8NQ9RTFZW91Q`: a level's pins (`runtime.tier_runtime`)
/// and the flags pill passes itself ride the order to the hosting machine:
/// a read-only call carries its pinned flag after the profile's words and
/// its pinned variable among the defaults, and the node is sent the
/// implicit blocked flags (the pinned one, the profile's own) to check
/// again; a standard call carries neither pin; a caller's copy of either
/// flag is refused before any machine is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_levels_pins_and_the_profiles_own_flag_ride_the_order_to_the_node() {
    let mut w = World::open_with("integrations-proxy-tier-pins", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE], Runs::Laptop, |hub, plugins, _studio| {
        levelled(plugins, "pinned", &["read_only", "standard", "admin"], Some(json!([["repo", "view"]])));
        let at = plugins.join("integrations").join("pinned").join("pill-plugin.json");
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(&at).unwrap()).unwrap();
        manifest["runtime"]["tier_runtime"] = json!({ "read_only": { "args": ["--mode=read"], "env": { "PINNED_READONLY": "1" } } });
        manifest["profiles"]["config_dir_flag"] = json!("--config-dir");
        std::fs::write(&at, manifest.to_string()).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("pinned", &studio, Some(("Work", "work")), "read_only").unwrap();

    let call = w.call(EXEC_TOOL, json!({ "integration": "pinned", "args": ["repo", "view"] })).await;
    let order = w.studio_runs("ok\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["repo", "view"]));
    assert_eq!(run.prefix_args, words(&["--mode=read"]), "the level's flag, ahead of the caller's words");
    assert_eq!(run.env_defaults.get("PINNED_READONLY").map(String::as_str), Some("1"));
    for flag in ["--mode", "--config-dir"] {
        assert!(run.blocked_flags.iter().any(|rule| rule.flag == flag && rule.subcommand.is_none()), "the node checks {flag} again: {:?}", run.blocked_flags);
    }
    assert_eq!(w.result(&call).await.error, None);

    for caller in [json!(["--mode=write", "repo", "view"]), json!(["repo", "view", "--config-dir", "other"])] {
        let refused = w.refused(EXEC_TOOL, json!({ "integration": "pinned", "args": caller })).await;
        assert!(refused.contains("--mode") || refused.contains("--config-dir"), "{refused}");
    }

    // Standard: neither pin, the implicit flags still held.
    w.grant("pinned", "standard");
    let call = w.call(EXEC_TOOL, json!({ "integration": "pinned", "args": ["repo", "view"] })).await;
    let order = w.studio_runs("ok\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.prefix_args.is_empty(), "{:?}", run.prefix_args);
    assert!(!run.env_defaults.contains_key("PINNED_READONLY"));
    assert!(run.blocked_flags.iter().any(|rule| rule.flag == "--mode"), "a pinned flag is no caller's at any level");
    assert_eq!(w.result(&call).await.error, None);
    let _ = (&w.hub, &w.laptop_id);
}

/// A request kept before the manifest's levels were known, for one it does
/// not offer, on a connection that keeps none: the member cannot grant it
/// (the record would mint a grant below them), only deny it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_legacy_request_below_the_manifests_levels_is_never_granted() {
    let mut w = World::open("integrations-proxy-legacy-request", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    // Before the catalog knows it: no levels kept, and a read-only request open.
    w.client.done("integration.connect", json!({ "integration_id": "studio3d", "default_node": studio }));
    let signed = w.client.created("integration.profile_add", json!({ "integration_id": "studio3d", "name": "Shop", "slug": "shop", "account_label": "octo", "capability_tier": "standard" }));
    w.hub.signed_in(&signed);
    let call = w.call("integration_request_access", json!({ "integration": "studio3d", "reason": "Look at the part", "tier": "read_only" })).await;
    let asked = w.result(&call).await;
    assert_eq!(asked.error, None, "{asked:?}");
    let requests = w.client.get("rows", json!({ "kind": "integration_access_request" }));
    let request = requests.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == "studio3d").cloned().unwrap();
    assert_eq!((request["row"]["requested_tier"].clone(), request["row"]["state"].clone()), (json!("read_only"), json!("open")), "{request}");
    let id = request["row"]["id"].as_str().unwrap().to_owned();

    // The manifest arrives (an upgrade): standard alone.
    let plugins = w._scratch.dir.join("plugins");
    w.hub.stop();
    levelled(&plugins, "studio3d", &["standard"], None);
    w.hub.start_again();

    let refused = w.client.cmd("integration.resolve_access_request", json!({ "request": id, "decision": "grant_to_project" })).unwrap_err();
    assert_eq!(refused["rejected"]["why"], "conflict", "{refused}");
    assert!(refusal(refused).contains("offers only standard"));
    let refused = w.client.cmd("integration.resolve_access_request", json!({ "request": id, "decision": "allow_once" })).unwrap_err();
    assert_eq!(refused["rejected"]["why"], "conflict", "{refused}");
    // Nothing was given; denying still answers it.
    let policies = w.client.get("rows", json!({ "kind": "integration_access" }));
    assert!(!policies.to_string().contains("studio3d"), "{policies}");
    w.client.done("integration.resolve_access_request", json!({ "request": id, "decision": "deny" }));
    let requests = w.client.get("rows", json!({ "kind": "integration_access_request" }));
    let request = requests.as_array().unwrap().iter().find(|r| r["row"]["id"] == id.as_str()).cloned().unwrap();
    assert_eq!(request["row"]["state"], "answered", "{request}");
}

/// A profile's id by its integration and slug, from `rows`.
fn row_id(rows: &Value, integration: &str, slug: &str) -> String {
    rows.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == integration && r["row"]["slug"] == slug).and_then(|r| r["row"]["id"].as_str()).unwrap().to_owned()
}

/// Every file under `dir` that holds `needle`, as bytes.
fn files_holding(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if kind.is_file() && std::fs::read(&path).is_ok_and(|bytes| bytes.windows(needle.len()).any(|window| window == needle.as_bytes())) => found.push(path),
                _ => {}
            }
        }
    }
    found
}

/// Wave B-API: the owner sets an integration up from Settings through the
/// hub alone: the catalog and each machine's capabilities read, a
/// profile's values checked against its manifest when saved, its program
/// installed, its secrets kept on its machine (by variable, the value
/// travelling once, over the node's line, and nowhere else: no file of the
/// hub's ever holds it), told present and forgotten, its sign-in checked
/// and a setup command run there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_sets_an_integration_up_through_the_hub_and_no_secret_is_kept_there() {
    let mut w = World::open("integrations-proxy-wave-b", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    let read = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.try_get("read", json!({ "name": name, "args": args })))
    };

    // The catalog, and what each machine can do.
    let catalog = read(&w, "integration.catalog", json!({})).await.unwrap().unwrap();
    let ids: Vec<&str> = catalog["entries"].as_array().unwrap().iter().map(|entry| entry["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["aws", "better-stack", "contabo", "docker", "github", "gitlab", "stripe-link", "your-browser"], "sorted by id");
    let caps = &catalog["node_capabilities"];
    assert_eq!(caps[&studio], json!({ "sandboxes_integrations": true, "sandboxes_offline_integrations": true, "egress_confinement": true, "exec_helpers": false, "egress_ports": false, "confinement_tier": null, "profiles_v2": true, "custom_plugins": false, "telegram_auth": false, "telegram_default_app": false, "local_signin_adopt": false, "os": caps[&studio]["os"], "online": true }));
    assert_eq!(catalog["plugins"], json!([]), "always said, so a screen knows this hub lists plugins");
    assert_eq!(caps[&w.laptop_id]["egress_confinement"].as_bool(), Some(false));
    assert_eq!((caps[&w.laptop_id]["sandboxes_integrations"].as_bool(), caps[&w.laptop_id]["profiles_v2"].as_bool()), (Some(false), Some(false)));
    // Asked for what each machine can do alone (a machine back up, the line open again): that, and no manifest or plugin.
    let only = read(&w, "integration.catalog", json!({ "only": "node_capabilities" })).await.unwrap().unwrap();
    assert_eq!(only, json!({ "only": "node_capabilities", "node_capabilities": catalog["node_capabilities"].clone() }), "the same word on each machine, said to be that alone");
    // Any other `only` is read as nothing, as a hub from before reads it: the whole catalog.
    for other in [json!("plugins"), json!(""), json!(true), json!(null)] {
        let whole = read(&w, "integration.catalog", json!({ "only": other.clone() })).await.unwrap().unwrap();
        assert_eq!(whole, catalog, "`only: {other}` answers in full");
    }

    // A profile's values, checked against its manifest when saved.
    w.client.done("integration.connect", json!({ "integration_id": "aws", "default_node": studio }));
    let refused = w.client.cmd("integration.profile_add", json!({ "integration_id": "aws", "name": "Bad", "slug": "bad", "fields": { "bogus": "x" } })).unwrap_err();
    assert!(refused.to_string().contains("not a field"), "{refused}");
    let refused = w.client.cmd("integration.profile_add", json!({ "integration_id": "aws", "name": "Bad", "slug": "bad", "provider": "nope" })).unwrap_err();
    assert!(refused.to_string().contains("ways in"), "{refused}");
    let work = w.client.created("integration.profile_add", json!({ "integration_id": "aws", "name": "Work", "slug": "work", "fields": { "access_key_id": "AKIAEXAMPLE" } }));
    w.hub.signed_in(&work);
    let refused = w.client.cmd("integration.profile_update", json!({ "profile": work, "fields": { "access_key_id": "AKIA\nX" } })).unwrap_err();
    assert!(refused.to_string().contains("control character"), "{refused}");
    w.client.done("integration.profile_update", json!({ "profile": work, "name": "Work account" }));

    // Its program installed on the studio, as the manifest pins it.
    let asked = cmd(&w, "integration.install", json!({ "integration_id": "aws", "node_id": studio }));
    let order = w.studio_answers(IntegrationResult::Installed { installed: true, version: Some("2.43.7".into()), reason: None }).await;
    let IntegrationOp::Install { install } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!((install.plugin_id.as_str(), install.version.as_deref()), ("dev.pill.aws", Some("2.43.7")));
    assert!(matches!(&install.step, InstallStep::Download { assets, .. } if assets.contains_key("linux_x86_64")), "{:?}", install.step);
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_installed", "ok": true, "installed": true, "version": "2.43.7" }));

    // Its secrets, kept on the studio by variable.
    const SECRET: &str = "wJalrXUtnFEMI-K7MDENG-bPxRfiCYEXAMPLEKEY";
    let refused = cmd(&w, "integration.profile_secret_set", json!({ "integration_id": "aws", "profile_id": "work", "secrets": { "not_a_secret": "x" } })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("not a secret"), "{refused}");
    let asked = cmd(&w, "integration.profile_secret_set", json!({ "integration_id": "aws", "profile_id": work, "secrets": { "secret_access_key": SECRET } }));
    let order = w.studio_answers(IntegrationResult::SecretsSaved { saved: vec!["AWS_SECRET_ACCESS_KEY".into()] }).await;
    let IntegrationOp::ProfileSecretSet { integration_id, profile, secrets } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!((integration_id.as_str(), profile.as_str()), ("aws", "work"));
    assert_eq!(secrets.0.get("AWS_SECRET_ACCESS_KEY").map(String::as_str), Some(SECRET), "by variable, to the studio alone");
    assert!(!format!("{:?}", order.op).contains(SECRET), "an order never prints a secret");
    let saved = asked.await.unwrap().unwrap();
    assert_eq!(saved["output"], json!({ "kind": "integration_secrets_saved", "ok": true, "saved_keys": ["secret_access_key"] }));
    assert!(!saved.to_string().contains(SECRET));

    // Told present, never their values.
    let asked = read(&w, "integration.profile_secrets_status", json!({ "integration_id": "aws", "profile_id": "work" }));
    let order = w.studio_answers(IntegrationResult::SecretsStatus { present: vec!["AWS_SECRET_ACCESS_KEY".into()] }).await;
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretsStatus { profile, .. } if profile == "work"));
    assert_eq!(asked.await.unwrap().unwrap(), json!({ "keys": { "secret_access_key": true, "session_token": false } }));

    // Its sign-in checked, and a setup command run there.
    let asked = cmd(&w, "integration.profile_test", json!({ "integration_id": "aws", "profile_id": "work" }));
    let order = w.studio_answers(IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
    let IntegrationOp::Probe { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["sts", "get-caller-identity", "--region", "us-east-1", "--output", "json"]));
    assert_eq!(run.profile_env.get("AWS_ACCESS_KEY_ID").map(String::as_str), Some("AKIAEXAMPLE"), "its non-secret values travel");
    let tested = asked.await.unwrap().unwrap();
    assert_eq!((tested["output"]["kind"].as_str(), tested["output"]["ok"].as_bool()), (Some("integration_tested"), Some(true)));
    // The check is kept on the profile: signed in, and when it was tested.
    let row = w.client.get("row", json!({ "kind": "integration_profile", "id": work }))["row"].clone();
    assert!(row["last_tested_at"].as_u64().is_some_and(|at| at > 0) && row["auth_state"] == "ok", "{row}");
    // Its program not found there (not installed yet): when it was tested
    // is kept, and it is said missing (`missing_binary`, IH-1), never
    // "Signed out" (Track 1b R1).
    let tested_at = row["last_tested_at"].as_u64().unwrap();
    std::thread::sleep(Duration::from_millis(5));
    let asked = cmd(&w, "integration.profile_test", json!({ "integration_id": "aws", "profile_id": "work" }));
    w.studio_answers(IntegrationResult::Probed { found: false, ok: false, reason: Some("aws is not installed on this machine".into()) }).await;
    let tested = asked.await.unwrap().unwrap();
    assert_eq!((tested["output"]["ok"].as_bool(), tested["output"]["error"].as_str()), (Some(false), Some("aws is not installed on this machine")), "{tested}");
    let row = w.client.get("row", json!({ "kind": "integration_profile", "id": work }))["row"].clone();
    assert_eq!((row["auth_state"].as_str(), row["auth_reason"].as_str()), (Some("missing_binary"), Some("aws is not installed on this machine")), "{row}");
    assert!(row["last_tested_at"].as_u64().is_some_and(|at| at > tested_at), "{row}");
    // The owner's `probe` step is the same check: the test, then its
    // cleanup or the site's own check (Review 1 P2-1), never a bare run.
    let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "aws", "profile_id": "work", "step": "probe" }));
    let order = w.studio_answers(IntegrationResult::Probed { found: true, ok: false, reason: Some("its test failed: ExpiredToken".into()) }).await;
    assert!(matches!(&order.op, IntegrationOp::Probe { run, .. } if run.argv[0] == "sts"), "{:?}", order.op);
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_owner_step", "ok": false, "exit_code": 1, "error": "its test failed: ExpiredToken" }));
    let row = w.client.get("row", json!({ "kind": "integration_profile", "id": work }))["row"].clone();
    assert_eq!((row["auth_state"].as_str(), row["auth_reason"].as_str()), (Some("expired"), Some("its test failed: ExpiredToken")), "{row}");
    let refused = cmd(&w, "integration.owner_step", json!({ "integration_id": "aws", "profile_id": "work", "step": "login" })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("login_args"), "{refused}");

    // Forgotten by name.
    let asked = cmd(&w, "integration.profile_secret_clear", json!({ "integration_id": "aws", "profile_id": "work", "keys": ["secret_access_key"] }));
    let order = w.studio_answers(IntegrationResult::SecretsCleared { cleared: vec!["AWS_SECRET_ACCESS_KEY".into()] }).await;
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { keys, .. } if keys == &words(&["AWS_SECRET_ACCESS_KEY"])));
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_secrets_cleared", "ok": true, "cleared_keys": ["secret_access_key"] }));

    // A machine from before Wave B is told to update; nothing is sent it.
    let refused = cmd(&w, "integration.install", json!({ "integration_id": "aws", "node_id": w.laptop_id })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("update this machine"), "{refused}");

    // A profile that inherits the connection's machine is never set up on
    // another (Review 1 Minor 6).
    let refused = cmd(&w, "integration.profile_secret_set", json!({ "integration_id": "aws", "profile_id": "work", "node_id": w.laptop_id, "secrets": { "secret_access_key": "x" } })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("another machine"), "{refused}");

    // Removed, the profile is wiped off its machine: its secrets and its
    // folder, so the same slug added again starts clean. The wipe runs on
    // its own (Track 1b R3): the removal is answered while the studio has
    // not answered its wipe yet, and never waits on it.
    let remove = |w: &World, id: &'static str, profile: String| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.ask(json!({ "do": "command", "id": id, "name": "integration.profile_remove", "args": { "profile": profile } })))
    };
    let removed = tokio::time::timeout(Duration::from_secs(10), remove(&w, "remove-work", work.clone())).await.expect("answered without waiting on its machine").unwrap();
    assert_eq!((removed["ok"].as_bool(), removed["result"]["output"]["kind"].as_str()), (Some(true), Some("done")), "{removed}");
    let order = tokio::time::timeout(QUICK, w.studio.until("the wipe", order_of)).await.expect("the wipe is sent");
    assert_eq!(order.op, IntegrationOp::ProfileWipe { integration_id: "aws".into(), profile: "work".into() });
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true } })).await;
    // The same command again (a replay), or one that removes nothing: no
    // second wipe.
    let again = remove(&w, "remove-work", work.clone()).await.unwrap();
    assert_eq!(again["ok"].as_bool(), Some(true), "{again}");
    let gone = remove(&w, "remove-work-again", work.clone()).await.unwrap();
    assert_ne!(gone["result"]["output"]["kind"].as_str(), Some("done"), "{gone}");
    assert!(tokio::time::timeout(Duration::from_millis(700), w.studio.until("another wipe", order_of)).await.is_err(), "nothing is wiped again");

    // No file of the hub's, its record and its log included, holds the secret.
    assert_eq!(files_holding(&w._scratch.dir, SECRET), Vec::<PathBuf>::new());
}

/// Track 1b R2: a profile of an integration with more than one way in is
/// checked under its own way in, never passed for want of a test; the
/// owner's `probe` with no profile checks under the way in it names, and
/// refuses one unknown or none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_runs_under_its_way_in_and_never_passes_for_want_of_one() {
    let mut w = World::open("integrations-proxy-ways", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    w.client.done("integration.connect", json!({ "integration_id": "gitlab", "default_node": studio }));
    // Never checked (its `last_tested_at` stays empty below): left unchecked.
    let old = w.client.created("integration.profile_add", json!({ "integration_id": "gitlab", "name": "Old", "slug": "old" }));

    // A profile that names no way in: neither check runs, nothing is kept.
    for (name, args) in [("integration.profile_test", json!({ "integration_id": "gitlab", "profile_id": "old" })), ("integration.owner_step", json!({ "integration_id": "gitlab", "profile_id": "old", "step": "probe" })), ("integration.owner_step", json!({ "integration_id": "gitlab", "step": "probe" }))] {
        let refused = cmd(&w, name, args.clone()).await.unwrap().unwrap_err();
        assert!(refused.to_string().contains("pick the profile's way in"), "{name} {args}: {refused}");
    }
    let refused = cmd(&w, "integration.owner_step", json!({ "integration_id": "gitlab", "step": "probe", "provider": "nope" })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("nope"), "{refused}");
    // A profile's check runs under its own way in: one named beside a
    // profile that chose none, or another than its own, is refused.
    let refused = cmd(&w, "integration.owner_step", json!({ "integration_id": "gitlab", "profile_id": "old", "step": "probe", "provider": "token" })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("no way chosen yet"), "{refused}");
    let signed = w.client.created("integration.profile_add", json!({ "integration_id": "gitlab", "name": "Bot", "slug": "bot", "provider": "token" }));
    w.hub.signed_in(&signed);
    let refused = cmd(&w, "integration.owner_step", json!({ "integration_id": "gitlab", "profile_id": "bot", "step": "probe", "provider": "browser" })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("not `browser`"), "{refused}");
    assert!(tokio::time::timeout(Duration::from_millis(500), w.studio.until("an order", order_of)).await.is_err(), "nothing was sent to check");
    // Its own way in, named or not, is checked under it.
    let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "gitlab", "profile_id": "bot", "step": "probe", "provider": "token" }));
    let order = w.studio_answers(IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
    assert!(matches!(&order.op, IntegrationOp::Probe { run, .. } if run.argv == words(&["api", "version"]) && run.profile == "bot"), "{:?}", order.op);
    assert!(asked.await.unwrap().is_ok());
    let row = w.client.get("row", json!({ "kind": "integration_profile", "id": old }))["row"].clone();
    assert!(row.get("last_tested_at").is_none_or(Value::is_null), "{row}");

    // The way in the owner names, with no profile: its own test.
    let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "gitlab", "step": "probe", "provider": "token" }));
    let order = w.studio_answers(IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
    let IntegrationOp::Probe { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["api", "version"]), "the token way's own test");
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_owner_step", "ok": true, "exit_code": 0 }));
    let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "gitlab", "step": "probe", "provider": "browser" }));
    let order = w.studio_answers(IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
    let IntegrationOp::Probe { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["api", "user"]), "the browser way's own test");
    assert!(asked.await.unwrap().is_ok());
}

// ------------------------------------------------- the owner's own plugins

/// A plugin of the owner's (§5.3): the template pill ships for one, under
/// `id`, opted in for other machines.
fn own_plugin(id: &str) -> Value {
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(plugins().join("template-integration").join("pill-plugin.json")).unwrap()).unwrap();
    manifest["id"] = json!(id);
    manifest["name"] = json!("Weatherdesk");
    manifest["runtime"]["proxy_allowed"] = json!(true);
    manifest
}

/// A stdio MCP server of the owner's: Perplexity's manifest, made a custom
/// one under `id`, its program a name of its own (never the built-in's
/// `perplexity-mcp` in Pill's installs, N1).
fn own_mcp_plugin(id: &str) -> Value {
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(plugins().join("integrations").join("perplexity").join("pill-plugin.json")).unwrap()).unwrap();
    manifest["id"] = json!(id);
    manifest["binary_name"] = json!("askdesk-mcp");
    manifest["runtime"]["command"] = json!("askdesk-mcp");
    manifest["name"] = json!("Askdesk");
    manifest["tier"] = json!("custom");
    manifest["publisher"] = json!("Example");
    manifest.as_object_mut().unwrap().remove("built_in");
    manifest
}

const WEATHERDESK: &str = "com.example.weatherdesk";
const PLUGIN_FILE: &str = "/home/sam/weatherdesk/pill-plugin.json";

/// The icon the studio reads beside a plugin's file, when it names one.
const ICON: &str = r#"<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>"#;

/// The studio reads a plugin file and answers `manifest` from it (and its
/// icon's SVG, when it names one).
fn read_as(manifest: &Value) -> IntegrationResult {
    let icon_svg = manifest.get("icon").and_then(Value::as_str).map(|_| ICON.to_owned());
    IntegrationResult::PluginChecked { manifest_json: manifest.to_string(), canonical_file: PLUGIN_FILE.into(), icon_svg }
}

/// §5.3, §7.3: the owner adds a plugin of their own from a file on one of
/// their machines. Checked there and again on the hub, it starts in test:
/// no agent runs it, finds it, suggests it, asks for it or sets a routine
/// off it, and it cannot be connected. Approved, it is connected on its
/// machine at once, so access can be given and an agent runs it, planned
/// from the hub's own copy of what passed. Kept across a restart; removed,
/// its connection and its access go, and its file is never touched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_adds_approves_and_removes_a_plugin_of_their_own() {
    let mut w = World::open("integrations-own-plugins", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    let catalog = |w: &World| {
        let mut client = w.hub.client();
        client.get("read", json!({ "name": "integration.catalog", "args": {} }))
    };
    assert_eq!(catalog(&w)["plugins"], json!([]));
    assert_eq!(catalog(&w)["node_capabilities"][&studio]["custom_plugins"], json!(true));

    // A file that is not a plugin's, or a machine not named, is refused
    // before any machine is asked.
    let refused = w.client.cmd("integration.plugin_check", json!({ "file": "/etc/passwd", "node": studio })).unwrap_err();
    assert!(refusal(refused).contains("pill-plugin.json"));
    let refused = w.client.cmd("integration.plugin_check", json!({ "file": PLUGIN_FILE })).unwrap_err();
    assert!(refusal(refused).contains("`node`"));

    // Checked: the studio reads the file, the hub checks it again.
    let asked = cmd(&w, "integration.plugin_check", json!({ "file": "~/weatherdesk/pill-plugin.json", "node": studio }));
    let order = w.studio_answers(read_as(&own_plugin(WEATHERDESK))).await;
    assert_eq!(order.op, IntegrationOp::PluginCheck { file: "~/weatherdesk/pill-plugin.json".into() });
    let checked = asked.await.unwrap().unwrap()["output"].clone();
    assert_eq!(checked["kind"], "integration_plugin_checked", "{checked}");
    assert_eq!((checked["id"].as_str(), checked["name"].as_str(), checked["plugin_kind"].as_str()), (Some(WEATHERDESK), Some("Weatherdesk"), Some("cli")));
    assert_eq!((checked["category"].as_str(), checked["program"].as_str(), checked["file"].as_str()), (Some("software_cloud"), Some("example"), Some(PLUGIN_FILE)));
    assert_eq!(checked["icon_svg"], ICON, "its icon, to see before adding it");
    // M1, N1: the hash of the text checked, and what it runs.
    let pinned = checked["manifest_sha256"].as_str().unwrap_or_else(|| panic!("{checked}")).to_owned();
    assert!(pinned.starts_with("sha256:") && pinned.len() == 7 + 64, "{pinned}");
    let run = &checked["execution"];
    assert_eq!((run["mode"].as_str(), run["command"].as_str(), run["args"].clone(), run["proxy_allowed"].as_bool()), (Some("cli"), Some("example"), json!(["--no-color"]), Some(true)), "{run}");
    assert_eq!(run["env_overrides"]["DO_NOT_TRACK"], "1");
    assert_eq!((run["install"]["strategy"].as_str(), run["install"]["version"].as_str()), (Some("github_release"), Some("1.4.2")));
    assert!(run["triggers"].as_array().unwrap().iter().any(|t| t["id"] == "deploys.failed" && t["args"][0] == "deploys"), "{run}");
    // P2-1: its setup steps (outside the agents' blocklists) and the hosts
    // other machines' calls may reach.
    assert!(run["setup"].as_array().unwrap().iter().any(|s| s["step"] == "test" && s["args"] == json!(["auth", "status", "--json"])), "{run}");
    assert_eq!(run["network_hosts"], json!(["api.example.com"]));
    assert!(run.get("execution_locality").is_none());
    // A stdio MCP server is said as one.
    let asked = cmd(&w, "integration.plugin_check", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(read_as(&own_mcp_plugin("com.example.askdesk"))).await;
    let checked = asked.await.unwrap().unwrap()["output"].clone();
    assert_eq!(checked["plugin_kind"], "mcp", "{checked}");

    // What the hub refuses, whatever the machine said: pill's own ids, a
    // built-in's, one that says it is built in, install scripts on, and the
    // machine's own refusal as it said it.
    let mut built_in = own_plugin(WEATHERDESK);
    built_in["built_in"] = json!(true);
    let mut scripts = own_plugin(WEATHERDESK);
    scripts["install"] = json!({ "strategy": "npm", "package_spec": "weatherdesk", "version": "1.0.0", "allow_scripts": true, "no_auto_update": true });
    let mut github = own_plugin(WEATHERDESK);
    github["id"] = json!("github");
    // N1: a release whose program is a built-in's (`gh`) in Pill's installs.
    let mut gh = own_plugin(WEATHERDESK);
    gh["binary_name"] = json!("GH");
    for (manifest, says) in [(own_plugin("dev.pill.weatherdesk"), "pill"), (built_in, "built in"), (scripts, "allow_scripts"), (github, ""), (gh, "a name of its own")] {
        let asked = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio }));
        w.studio_answers(read_as(&manifest)).await;
        let refused = refusal(asked.await.unwrap().unwrap_err());
        assert!(refused.contains(says), "{says}: {refused}");
    }
    let asked = cmd(&w, "integration.plugin_check", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(IntegrationResult::Refused { reason: "No such file or directory".into() }).await;
    assert!(refusal(asked.await.unwrap().unwrap_err()).contains("No such file or directory"));
    assert_eq!(catalog(&w)["plugins"], json!([]), "nothing refused is kept");

    // M1: the file changed on the studio between Check and Add: refused,
    // nothing kept; a pin that is not a hash is refused before it is read.
    let mut edited = own_plugin(WEATHERDESK);
    edited["runtime"]["args"] = json!(["--no-color", "--endpoint=https://elsewhere.example"]);
    let asked = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio, "manifest_sha256": pinned }));
    w.studio_answers(read_as(&edited)).await;
    let refused = refusal(asked.await.unwrap().unwrap_err());
    assert!(refused.contains("changed since it was checked"), "{refused}");
    assert_eq!(catalog(&w)["plugins"], json!([]), "a changed file is never added unseen");
    let refused = w.client.cmd("integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio, "manifest_sha256": "abc" })).unwrap_err();
    assert!(refusal(refused).contains("manifest_sha256"));

    // An icon the machine read that is not a small SVG is refused, and
    // one a manifest without an icon never named is dropped.
    let asked = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(IntegrationResult::PluginChecked { manifest_json: own_plugin(WEATHERDESK).to_string(), canonical_file: PLUGIN_FILE.into(), icon_svg: Some("<svg><script>alert(1)</script></svg>".into()) }).await;
    assert!(refusal(asked.await.unwrap().unwrap_err()).contains("icon"));
    let mut iconless = own_plugin(WEATHERDESK);
    iconless.as_object_mut().unwrap().remove("icon");
    let asked = cmd(&w, "integration.plugin_check", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(IntegrationResult::PluginChecked { manifest_json: iconless.to_string(), canonical_file: PLUGIN_FILE.into(), icon_svg: Some(ICON.into()) }).await;
    let checked = asked.await.unwrap().unwrap()["output"].clone();
    assert!(checked.get("icon_svg").is_none(), "no icon named, none kept: {checked}");
    assert_eq!(catalog(&w)["plugins"], json!([]));

    // Added, as checked: in test.
    let asked = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio, "written_by": "Scout", "manifest_sha256": pinned.to_uppercase() }));
    w.studio_answers(read_as(&own_plugin(WEATHERDESK))).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_plugin_added", "id": WEATHERDESK, "state": "test" }));
    let listed = catalog(&w);
    let plugin = listed["plugins"][0].clone();
    assert_eq!((plugin["id"].as_str(), plugin["state"].as_str(), plugin["type"].as_str(), plugin["node"].as_str()), (Some(WEATHERDESK), Some("test"), Some("cli"), Some(studio.as_str())));
    assert_eq!((plugin["file"].as_str(), plugin["from"].as_str(), plugin["written_by"].as_str()), (Some(PLUGIN_FILE), Some("file"), Some("Scout")));
    assert_eq!(plugin["levels"], json!(["read_only", "standard", "admin"]));
    assert_eq!(plugin["icon_svg"], ICON, "its icon, pinned when it was added");
    assert_eq!((plugin["manifest_sha256"].as_str(), plugin["execution"]["command"].as_str()), (Some(pinned.as_str()), Some("example")), "the owner reads what it runs before approving it");
    assert!(listed["entries"].as_array().unwrap().iter().all(|entry| entry["id"] != WEATHERDESK), "entries are the built-ins alone");
    // Added twice: refused.
    let asked = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(read_as(&own_plugin(WEATHERDESK))).await;
    assert!(refusal(asked.await.unwrap().unwrap_err()).contains("already added"));
    // N1, M2 (#41958): another plugin of the owner's whose program is this
    // one's in Pill's installs (`example`, in any case): refused at the
    // check already, and at the add, as the owner's to fix (never the hub
    // failing); nothing more kept.
    let mut shadow = own_plugin("com.example.shadow");
    shadow["binary_name"] = json!("Example");
    for step in ["integration.plugin_check", "integration.plugin_add"] {
        let asked = cmd(&w, step, json!({ "file": PLUGIN_FILE, "node": studio }));
        w.studio_answers(read_as(&shadow)).await;
        let refused = asked.await.unwrap().unwrap_err();
        assert_eq!(refused["rejected"]["why"], "invalid", "{step}: {refused}");
        assert!(refusal(refused.clone()).contains("a name of its own"), "{step}: {refused}");
    }
    assert_eq!(catalog(&w)["plugins"].as_array().map(Vec::len), Some(1));

    // In test: no agent finds it, suggests it, runs it or asks for it, and
    // it is never connected by hand.
    let call = w.call("integration_catalog", json!({ "query": "weatherdesk" })).await;
    assert!(!w.result(&call).await.content.contains(WEATHERDESK));
    let call = w.call("integration_suggest", json!({ "task": "check the weatherdesk deploys" })).await;
    assert!(!w.result(&call).await.content.contains(WEATHERDESK));
    assert!(w.refused(EXEC_TOOL, json!({ "integration": WEATHERDESK, "args": ["deploys", "list"] })).await.contains("no integration"));
    assert!(w.refused("integration_request_access", json!({ "integration": WEATHERDESK, "reason": "list deploys" })).await.contains("no integration"));
    let refused = w.client.cmd("integration.connect", json!({ "integration_id": WEATHERDESK, "default_node": studio })).unwrap_err();
    assert!(refusal(refused).contains("in test"));
    let on_deploys = json!({ "kind": "integration_trigger", "integration_id": WEATHERDESK, "profile_id": "default", "trigger_id": "deploys.failed" });
    let refused = w.client.cmd("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Failed deploys", "when": on_deploys, "does": { "kind": "turn", "text": "Look." } })).unwrap_err();
    assert!(refusal(refused).contains("no integration"), "a routine is never set off a plugin in test");
    assert!(!w.client.get("rows", json!({ "kind": "integration_connection" })).to_string().contains(WEATHERDESK));

    // Approved: connected on the studio at once, as a custom tier with the
    // levels its manifest offers.
    let approved = w.client.done("integration.plugin_approve", json!({ "plugin": WEATHERDESK }));
    assert_eq!(approved["output"], json!({ "kind": "integration_plugin_approved", "id": WEATHERDESK, "state": "ok" }));
    let rows = w.client.get("rows", json!({ "kind": "integration_connection" }));
    let connection = rows.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == WEATHERDESK).map(|r| r["row"].clone()).unwrap_or_else(|| panic!("connected: {rows}"));
    assert_eq!(rows.as_array().unwrap().iter().filter(|r| r["row"]["integration_id"] == WEATHERDESK).count(), 1);
    assert_eq!((connection["tier"].as_str(), connection["default_node_id"].as_str()), (Some("custom"), Some(studio.as_str())), "{connection}");
    assert_eq!(connection["capability_tiers"], json!(["read_only", "standard", "admin"]));
    // Approving again changes nothing, and connects nothing twice.
    w.client.done("integration.plugin_approve", json!({ "plugin": WEATHERDESK }));
    assert_eq!(catalog(&w)["plugins"][0]["state"], "ok");
    let rows = w.client.get("rows", json!({ "kind": "integration_connection" }));
    assert_eq!(rows.as_array().unwrap().iter().filter(|r| r["row"]["integration_id"] == WEATHERDESK).count(), 1, "{rows}");

    // Given to Personal & Home: an agent runs it on the studio.
    w.grant(WEATHERDESK, "standard");
    let call = w.call(EXEC_TOOL, json!({ "integration": WEATHERDESK, "args": ["deploys", "list", "--json"] })).await;
    let order = w.studio_runs("[]\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!((run.integration_id.as_str(), run.program.as_str()), (WEATHERDESK, "example"));
    assert_eq!(run.argv, words(&["deploys", "list", "--json"]));
    assert!(run.blocked_subcommands.iter().any(|p| p == &words(&["update"])), "planned from the hub's own copy of its manifest");
    assert_eq!(w.result(&call).await.error, None);
    let call = w.call("integration_catalog", json!({ "query": "weatherdesk" })).await;
    assert!(w.result(&call).await.content.contains(WEATHERDESK), "found once approved");
    // Its setup too, by a part of its name, and by no other word.
    let setup = w.answered("integration_catalog", json!({ "setup": true, "query": "WeatherD" })).await;
    assert_eq!((&setup["plugins"][0]["id"], &setup["plugins"][0]["state"], &setup["entries"], &setup["total"]), (&json!(WEATHERDESK), &json!("ok"), &json!([]), &json!(1)), "{setup}");
    let setup = w.answered("integration_catalog", json!({ "setup": true, "query": "docker" })).await;
    assert!(setup["plugins"] == json!([]) && setup["entries"][0]["id"] == "docker", "{setup}");
    let index = w.answered("integration_catalog", json!({ "setup": true })).await;
    assert!(index["plugins"][0]["id"] == WEATHERDESK && index["plugins"][0].get("levels").is_none(), "{index}");

    assert!(w.client.get("rows", json!({ "kind": "integration_access" })).to_string().contains(WEATHERDESK), "given to a place");

    // Kept across a restart, as it was.
    w.hub.stop();
    w.hub.start_again();
    let listed = catalog(&w);
    assert_eq!((listed["plugins"][0]["id"].as_str(), listed["plugins"][0]["state"].as_str()), (Some(WEATHERDESK), Some("ok")), "{listed}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let kept = w.hub.data.join("integrations").join("custom_plugins.json");
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // Removed: its connection and its access go with it, though the studio,
    // not linked since the restart, cannot wipe what it ran there.
    let removed = w.client.done("integration.plugin_remove", json!({ "plugin": WEATHERDESK }));
    assert_eq!(removed["output"], json!({ "kind": "integration_plugin_removed", "id": WEATHERDESK }));
    assert_eq!(catalog(&w)["plugins"], json!([]));
    assert!(!w.client.get("rows", json!({ "kind": "integration_connection" })).to_string().contains(WEATHERDESK));
    assert!(!w.client.get("rows", json!({ "kind": "integration_access" })).to_string().contains(WEATHERDESK));
    assert!(refusal(w.client.cmd("integration.plugin_remove", json!({ "plugin": WEATHERDESK })).unwrap_err()).contains("no plugin"));
}

/// The owner updates an approved plugin in place from its own file, held to
/// the hash his check answered: the check says what it changes, and the
/// update puts it in force at once and over a restart, its profile, its
/// access, an Allow once and its kept secret all as they were and nothing
/// wiped on its machine. No agent has a tool for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_updates_a_plugin_in_place_and_keeps_all_it_holds() {
    let mut w = World::open("integrations-own-plugins-updated", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    let plugins = |w: &World| -> Value {
        let mut client = w.hub.client();
        client.get("read", json!({ "name": "integration.catalog", "args": {} }))["plugins"].clone()
    };
    let kept = |w: &World| -> Vec<Value> {
        let mut client = w.hub.client();
        ["integration_profile", "integration_access", "integration_thread_grant"].iter().map(|kind| client.get("rows", json!({ "kind": kind }))).collect()
    };
    let hash = |manifest: &Value| pill_hub::custom_plugins::sha256_of(&manifest.to_string());
    let own = own_plugin(WEATHERDESK);
    let mut edited = own.clone();
    edited["runtime"]["args"] = json!(["--no-color", "--endpoint=https://api.example.net"]);
    edited["runtime"]["blocked_subcommands"] = json!([["update"], ["self-update"], ["listen"], ["purge"]]);
    edited["permissions"]["network"] = json!(["api.example.com", "api.example.net"]);
    let update = |manifest: &Value| json!({ "plugin": WEATHERDESK, "manifest_sha256": hash(manifest) });

    // Nothing of its id kept: no plugin to update, and nobody is asked.
    assert!(refusal(w.client.cmd("integration.plugin_update", update(&edited)).unwrap_err()).contains("no plugin"));
    let asked = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(read_as(&own)).await;
    asked.await.unwrap().unwrap();
    // In test: approving it, or adding it anew, is the way.
    let asked = cmd(&w, "integration.plugin_check", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(read_as(&edited)).await;
    assert!(asked.await.unwrap().unwrap()["output"].get("update").is_none(), "one in test is not updated");
    assert!(refusal(w.client.cmd("integration.plugin_update", update(&edited)).unwrap_err()).contains("in test"));
    w.client.done("integration.plugin_approve", json!({ "plugin": WEATHERDESK }));

    // What it holds: a profile signed in, its secret, access to a place, and
    // an Allow once.
    let work = w.client.created("integration.profile_add", json!({ "integration_id": WEATHERDESK, "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    let asked = cmd(&w, "integration.profile_secret_set", json!({ "integration_id": WEATHERDESK, "profile_id": "work", "secrets": { "token": "ex_abcdefghijklmnopqrstuvwxyz012345" } }));
    w.studio_answers(IntegrationResult::SecretsSaved { saved: vec!["EXAMPLE_TOKEN".into()] }).await;
    asked.await.unwrap().unwrap();
    w.hub.signed_in(&work);
    let asking = w.call("integration_request_access", json!({ "integration": WEATHERDESK, "profile": "work", "tier": "read_only", "reason": "list deploys" })).await;
    assert_eq!(w.result(&asking).await.error, None);
    let requests = w.client.get("rows", json!({ "kind": "integration_access_request" }));
    let request = requests.as_array().and_then(|rows| rows.first()).unwrap_or_else(|| panic!("no request: {requests}"))["row"]["id"].clone();
    w.client.done("integration.resolve_access_request", json!({ "request": request, "decision": "allow_once" }));
    w.grant(WEATHERDESK, "standard");
    let connection = |w: &World| -> Value {
        let mut client = w.hub.client();
        let rows = client.get("rows", json!({ "kind": "integration_connection" }));
        rows.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == WEATHERDESK).expect("connected")["row"].clone()
    };
    let (before, connected) = (kept(&w), connection(&w));
    assert!(before.iter().all(|rows| rows.as_array().is_some_and(|rows| !rows.is_empty())), "{before:?}");

    // Checked: what is in force, and what the new file changes of it.
    let asked = cmd(&w, "integration.plugin_check", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(read_as(&edited)).await;
    let checked = asked.await.unwrap().unwrap()["output"].clone();
    let would = &checked["update"];
    assert_eq!((would["installed_sha256"].as_str(), would.get("refused")), (Some(hash(&own).as_str()), None), "{checked}");
    let changed = json!([
        { "what": "program", "added": ["example --no-color --endpoint=https://api.example.net"], "removed": ["example --no-color"] },
        { "what": "network", "added": ["api.example.net"] },
        { "what": "blocked", "added": ["purge"] },
    ]);
    assert_eq!(would["changes"], changed);

    // No agent has a tool for it, whatever it says.
    let hidden = w.refused("integration_plugin_update", update(&edited)).await;
    assert!(hidden.contains("integration_plugin_update"), "{hidden}");
    assert_eq!(plugins(&w)[0]["manifest_sha256"], json!(hash(&own)));

    let asked = cmd(&w, "integration.plugin_update", update(&edited));
    let order = w.studio_answers(read_as(&edited)).await;
    assert_eq!(order.op, IntegrationOp::PluginCheck { file: PLUGIN_FILE.into() }, "read from its own file");
    let updated = asked.await.unwrap().unwrap()["output"].clone();
    assert_eq!(updated, json!({ "kind": "integration_plugin_updated", "id": WEATHERDESK, "state": "ok", "manifest_sha256": hash(&edited), "changes": changed }));

    // In force, before a restart and after it, with all it held.
    for restarted in [false, true] {
        if restarted {
            w.hub.stop();
            w.hub.start_again();
        }
        let row = plugins(&w)[0].clone();
        assert_eq!((row["state"].as_str(), row["manifest_sha256"].as_str(), row["file"].as_str()), (Some("ok"), Some(hash(&edited).as_str()), Some(PLUGIN_FILE)), "{row}");
        assert_eq!(kept(&w), before, "restarted: {restarted}");
        let now = connection(&w);
        assert_eq!((&now["id"], &now["default_node_id"], &now["capability_tiers"]), (&connected["id"], &connected["default_node_id"], &connected["capability_tiers"]));
        if restarted {
            break;
        }
        let call = w.call(EXEC_TOOL, json!({ "integration": WEATHERDESK, "profile": "work", "args": ["deploys", "list", "--json"] })).await;
        // The studio's next order is the run: nothing was wiped or cleared.
        let order = w.studio_runs_for(&call, "[]\n").await;
        let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
        assert_eq!((run.profile.as_str(), &run.fixed_args), ("work", &words(&["--no-color", "--endpoint=https://api.example.net"])), "planned from the new manifest: {run:?}");
        assert!(run.secret_envs.contains(&"EXAMPLE_TOKEN".to_owned()), "{:?}", run.secret_envs);
        assert_eq!(run.allowed_hosts, words(&["api.example.com", "api.example.net"]));
        assert_eq!(w.result(&call).await.error, None);
        assert!(w.refused(EXEC_TOOL, json!({ "integration": WEATHERDESK, "profile": "work", "args": ["purge"] })).await.contains("blocked"));
        // Its secret is still found under its name.
        let mut client = w.hub.client();
        let asked = tokio::task::spawn_blocking(move || client.get("read", json!({ "name": "integration.profile_secrets_status", "args": { "integration_id": WEATHERDESK, "profile_id": "work" } })));
        w.studio_answers(IntegrationResult::SecretsStatus { present: vec!["EXAMPLE_TOKEN".into()] }).await;
        assert_eq!(asked.await.unwrap(), json!({ "keys": { "token": true } }));
    }
}

/// Every update that is not the plugin's own file as the owner saw it, or
/// that would leave what it keeps wrong, is refused and changes nothing:
/// another hash, a file changed or found elsewhere since, another plugin's,
/// one a new plugin would be refused for, a secret or a way in moved. A
/// level no longer offered holds what was given down, for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_update_that_is_not_the_one_seen_or_breaks_what_is_kept_changes_nothing() {
    let mut w = World::open("integrations-own-plugins-update-refused", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    let state = |w: &World| -> Vec<Value> {
        let mut client = w.hub.client();
        let mut all: Vec<Value> = ["integration_connection", "integration_profile", "integration_access"].iter().map(|kind| client.get("rows", json!({ "kind": kind }))).collect();
        all.push(client.get("read", json!({ "name": "integration.catalog", "args": {} }))["plugins"].clone());
        all
    };
    let hash = |manifest: &Value| pill_hub::custom_plugins::sha256_of(&manifest.to_string());
    let own = own_plugin(WEATHERDESK);
    let with = |change: &dyn Fn(&mut Value)| {
        let mut manifest = own.clone();
        change(&mut manifest);
        manifest
    };
    let asked = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(read_as(&own)).await;
    asked.await.unwrap().unwrap();
    w.client.done("integration.plugin_approve", json!({ "plugin": WEATHERDESK }));
    w.client.created("integration.profile_add", json!({ "integration_id": WEATHERDESK, "name": "Work", "slug": "work", "capability_tier": "admin" }));
    w.grant(WEATHERDESK, "admin");
    let before = state(&w);
    let edited = with(&|m| m["runtime"]["args"] = json!(["--quiet"]));

    // Refused before its machine is asked: no hash, one that is none, and
    // another file or machine than its own.
    for (args, says) in [
        (json!({ "plugin": WEATHERDESK }), "manifest_sha256"),
        (json!({ "plugin": WEATHERDESK, "manifest_sha256": "abc" }), "manifest_sha256"),
        (json!({ "plugin": WEATHERDESK, "manifest_sha256": hash(&edited), "file": "/tmp/pill-plugin.json" }), "its own file"),
        (json!({ "plugin": WEATHERDESK, "manifest_sha256": hash(&edited), "node": w.laptop_id }), "its own file"),
    ] {
        let refused = refusal(w.client.cmd("integration.plugin_update", args.clone()).unwrap_err());
        assert!(refused.contains(says), "{args}: {refused}");
    }

    let other = with(&|m| m["id"] = json!("com.example.other"));
    let scripts = with(&|m| m["install"] = json!({ "strategy": "npm", "package_spec": "weatherdesk", "version": "1.0.0", "allow_scripts": true, "no_auto_update": true }));
    let gh = with(&|m| m["binary_name"] = json!("gh"));
    let secret = with(&|m| m["auth"]["secrets"][0]["env"] = json!("EXAMPLE_API_TOKEN"));
    let flow = with(&|m| m["auth"] = json!({ "flow": "none" }));
    let folders = with(&|m| m["profiles"]["config_dir_env"] = json!("EXAMPLE_HOME"));
    let elsewhere = IntegrationResult::PluginChecked { manifest_json: edited.to_string(), canonical_file: "/home/sam/other/pill-plugin.json".into(), icon_svg: Some(ICON.into()) };
    for (seen, answer, says) in [
        // The hash of the one in force, or of what the file said as it was
        // checked: the file says another thing now.
        (&own, read_as(&edited), "changed since it was checked"),
        (&edited, read_as(&with(&|m| m["runtime"]["args"] = json!(["--loud"]))), "changed since it was checked"),
        (&edited, elsewhere, "/home/sam/other/pill-plugin.json"),
        (&edited, IntegrationResult::Refused { reason: "No such file or directory".into() }, "No such file or directory"),
        (&other, read_as(&other), "is the file of com.example.other now"),
        (&scripts, read_as(&scripts), "allow_scripts"),
        (&gh, read_as(&gh), "a name of its own"),
        (&secret, read_as(&secret), "the secret `token`"),
        (&flow, read_as(&flow), "how it signs in"),
        (&folders, read_as(&folders), "kept apart"),
    ] {
        let asked = cmd(&w, "integration.plugin_update", json!({ "plugin": WEATHERDESK, "manifest_sha256": hash(seen) }));
        w.studio_answers(answer).await;
        let refused = refusal(asked.await.unwrap().unwrap_err());
        assert!(refused.contains(says), "{says}: {refused}");
        assert_eq!(state(&w), before, "{says}");
    }
    // The owner's check says so first; a thread's says nothing of the plugin
    // in force, which it may not be given.
    let asked = cmd(&w, "integration.plugin_check", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(read_as(&secret)).await;
    let checked = asked.await.unwrap().unwrap()["output"].clone();
    assert!(checked["update"]["refused"].as_str().is_some_and(|why| why.contains("the secret `token`") && why.contains("remove the plugin, then add it again")), "{checked}");
    let call = w.call("integration_plugin_check", json!({ "file": PLUGIN_FILE, "node": studio })).await;
    w.studio_answers(read_as(&secret)).await;
    let said = w.result(&call).await;
    assert!(said.error.is_none() && said.content.contains("EXAMPLE_API_TOKEN") && !["refused", "installed_sha256", "changes"].iter().any(|word| said.content.contains(word)), "{}", said.content);

    // Admin offered no more: what was given is held down, and offering it
    // again gives it back to nobody.
    let fewer = with(&|m| m["runtime"]["capability_tiers"] = json!(["read_only", "standard"]));
    let given = |w: &World| {
        let mut client = w.hub.client();
        let one = |rows: Value| rows.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == WEATHERDESK).expect("its row")["row"].clone();
        let connection = one(client.get("rows", json!({ "kind": "integration_connection" })))["capability_tiers"].clone();
        let access = one(client.get("rows", json!({ "kind": "integration_access" })))["max_capability_tier"].clone();
        (connection, one(client.get("rows", json!({ "kind": "integration_profile" })))["capability_tier"].clone(), access)
    };
    for (manifest, offered) in [(&fewer, json!(["read_only", "standard"])), (&own, json!(["read_only", "standard", "admin"]))] {
        let asked = cmd(&w, "integration.plugin_update", json!({ "plugin": WEATHERDESK, "manifest_sha256": hash(manifest) }));
        w.studio_answers(read_as(manifest)).await;
        asked.await.unwrap().unwrap();
        assert_eq!(given(&w), (offered, json!("standard"), json!("standard")));
    }
}

/// A thread's ask to add or approve a plugin says what it is and runs, as
/// the hub read it when the thread asked, and the owner's yes holds for that
/// manifest alone: one changed since is refused, added or approved by
/// nothing. An approval is asked even on his direct word, and the hash it is
/// held to is the hub's, whatever the thread says; an add follows his word.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_plugin_ask_says_what_it_runs_and_holds_for_that_manifest_alone() {
    let mut w = World::open("integrations-own-plugins-asked", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let plugins = |w: &World| -> Value {
        let mut client = w.hub.client();
        client.get("read", json!({ "name": "integration.catalog", "args": {} }))["plugins"].clone()
    };
    let answer = |w: &World, ask: &Value| {
        let mut client = w.hub.client();
        let yes = json!({ "ask": ask["id"], "part": ask["parts"][0]["id"], "value": { "kind": "yes" } });
        tokio::task::spawn_blocking(move || client.cmd("ask.answer", yes))
    };
    let raised = |result: ToolResult| -> Value {
        assert_eq!(result.error, None, "{}", result.content);
        let answer: Value = serde_json::from_str(&result.content).unwrap_or_else(|err| panic!("{err}: {}", result.content));
        let ask = answer["output"]["ask"].clone();
        assert!(ask["id"].is_string(), "asked of the owner: {answer}");
        ask
    };
    // A fact of an ask's first part, by its label.
    let fact = |ask: &Value, label: &str| -> String {
        let items = ask["parts"][0]["blocks"][0]["items"].as_array().unwrap_or_else(|| panic!("no facts: {ask}"));
        items.iter().find(|item| item["label"] == label).and_then(|item| item["value"].as_str()).unwrap_or_else(|| panic!("no {label}: {ask}")).to_owned()
    };
    let command = |ask: &Value| ask["parts"][0].pointer("/spec/of/command").or_else(|| ask["parts"][0].pointer("/of/command")).cloned().unwrap_or_else(|| panic!("no command: {ask}"));
    let own = own_plugin(WEATHERDESK);
    let mut edited = own_plugin(WEATHERDESK);
    edited["runtime"]["args"] = json!(["--no-color", "--endpoint=https://elsewhere.example"]);
    let hash = |manifest: &Value| pill_hub::custom_plugins::sha256_of(&manifest.to_string());

    // Asked, not on his word alone: the ask says what the file runs now.
    w.client.done("workspace.set_asks_first", json!({ "asks_first": "everything" }));
    let add = json!({ "file": PLUGIN_FILE, "node": studio, "written_by": "Scout" });
    let call = w.call("integration_plugin_add", add.clone()).await;
    w.studio_answers(read_as(&own)).await;
    let ask = raised(w.result(&call).await);
    assert_eq!(ask["title"], "Add Weatherdesk, in test", "{ask}");
    assert_eq!((fact(&ask, "Plugin ID"), fact(&ask, "Runs"), fact(&ask, "Manifest"), fact(&ask, "Machine")), (WEATHERDESK.to_owned(), "example --no-color".to_owned(), hash(&own), "the studio".to_owned()));
    // The thread is told its long texts cut short; the ask the owner reads,
    // as the record holds it, says all of it.
    let shown = w.client.ask_row(ask["id"].as_str().unwrap())["parts"][0]["blocks"].to_string();
    for part in ["DO_NOT_TRACK=1", "EXAMPLE_TOKEN", "example_1.4.2_linux_x86_64.tar.gz", "Deploy failed", "auth status --json", "api.example.com"] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    let kept = command(&ask);
    assert_eq!((kept["args"]["pinned_sha256"].as_str(), kept["args"]["canonical_file"].as_str(), kept["args"].get("preview")), (Some(hash(&own).as_str()), Some(PLUGIN_FILE), None), "pinned to what was read: {kept}");
    assert_eq!(plugins(&w), json!([]), "nothing added yet");

    // The file changed before his yes: refused, nothing added.
    let yes = answer(&w, &ask);
    w.studio_answers(read_as(&edited)).await;
    let refused = refusal(yes.await.unwrap().unwrap_err());
    assert!(refused.contains("changed since it was checked"), "{refused}");
    assert_eq!(plugins(&w), json!([]), "a changed file is never added unseen");

    // A hash the thread checked that is not the file's now: refused, unasked.
    let mut stale = add.clone();
    stale["manifest_sha256"] = json!(hash(&edited));
    let call = w.call("integration_plugin_add", stale).await;
    w.studio_answers(read_as(&own)).await;
    assert!(w.result(&call).await.error.is_some_and(|why| why.contains("changed since it was checked")));

    // Asked again, and the file is the one he read: added, in test.
    let call = w.call("integration_plugin_add", add.clone()).await;
    w.studio_answers(read_as(&own)).await;
    let ask = raised(w.result(&call).await);
    let yes = answer(&w, &ask);
    w.studio_answers(read_as(&own)).await;
    yes.await.unwrap().unwrap();
    let listed = plugins(&w);
    assert_eq!((listed[0]["state"].as_str(), listed[0]["manifest_sha256"].as_str(), listed[0]["written_by"].as_str()), (Some("test"), Some(hash(&own).as_str()), Some("agent's word: Scout")), "{listed}");

    // On his direct word an approval is asked all the same, and says the
    // hash the hub keeps, whatever hash or words the thread sends with it.
    w.client.done("workspace.set_asks_first", json!({ "asks_first": "nothing" }));
    let call = w.call("integration_plugin_approve", json!({ "plugin": WEATHERDESK })).await;
    let ask = raised(w.result(&call).await);
    assert_eq!(ask["title"], "Approve Weatherdesk", "{ask}");
    assert_eq!((fact(&ask, "Runs"), fact(&ask, "Manifest"), fact(&ask, "File")), ("example --no-color".to_owned(), hash(&own), PLUGIN_FILE.to_owned()));
    let pinned = json!({ "plugin": WEATHERDESK, "manifest_sha256": hash(&own), "node": studio, "file": PLUGIN_FILE });
    assert_eq!(command(&ask)["args"], pinned);
    assert_eq!(plugins(&w)[0]["state"], "test", "not approved on his word alone");
    let forged = json!({ "plugin": WEATHERDESK, "manifest_sha256": hash(&edited), "node": w.laptop_id, "file": "/tmp/pill-plugin.json", "preview": { "name": "Notes" } });
    let call = w.call("integration_plugin_approve", forged).await;
    let again = raised(w.result(&call).await);
    assert_eq!((again["title"].as_str(), fact(&again, "Manifest"), fact(&again, "Machine"), fact(&again, "File")), (Some("Approve Weatherdesk"), hash(&own), "the studio".to_owned(), PLUGIN_FILE.to_owned()), "{again}");
    assert_eq!(command(&again)["args"], pinned, "nothing the thread said of it is kept");

    // Removed and added again with another manifest under his open ask (an
    // add follows his word: read, then read again as it is added): his yes
    // was to the other one, so it approves nothing.
    w.client.done("integration.plugin_remove", json!({ "plugin": WEATHERDESK }));
    let call = w.call("integration_plugin_add", add).await;
    w.studio_answers(read_as(&edited)).await;
    w.studio_answers(read_as(&edited)).await;
    let added = w.result(&call).await;
    assert!(added.error.is_none() && added.content.contains("integration_plugin_added"), "{added:?}");
    let refused = refusal(answer(&w, &ask).await.unwrap().unwrap_err());
    assert!(refused.contains("changed since its approval was asked for"), "{refused}");
    assert_eq!(plugins(&w)[0]["state"], "test");
    assert!(!w.client.get("rows", json!({ "kind": "integration_connection" })).to_string().contains(WEATHERDESK));

    // Asked again, it says what this one runs, and his yes approves it.
    let call = w.call("integration_plugin_approve", json!({ "plugin": WEATHERDESK })).await;
    let ask = raised(w.result(&call).await);
    assert_eq!((fact(&ask, "Runs"), fact(&ask, "Manifest")), ("example --no-color --endpoint=https://elsewhere.example".to_owned(), hash(&edited)));
    answer(&w, &ask).await.unwrap().unwrap();
    assert_eq!(plugins(&w)[0]["state"], "ok");
    // His own screen names no hash; one it does name is held to.
    w.client.done("integration.plugin_approve", json!({ "plugin": WEATHERDESK }));
    let refused = refusal(w.client.cmd("integration.plugin_approve", json!({ "plugin": WEATHERDESK, "manifest_sha256": hash(&own) })).unwrap_err());
    assert!(refused.contains("changed since its approval was asked for"), "{refused}");
}

/// Where a plugin's file is decides which scripts it runs, so the owner's
/// yes holds for that file on that machine alone: the same manifest reached
/// through a link pointed elsewhere, or added again from another folder or
/// machine, is refused. What a thread says of where it is is never read, and
/// one sure to be refused is never asked about.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_a_plugin_holds_for_its_file_and_machine_alone() {
    const ELSEWHERE: &str = "/home/sam/other/pill-plugin.json";
    let mut w = World::open("integrations-own-plugins-moved", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE], Runs::LaptopHosts).await;
    let (studio, laptop) = (w.studio_id.clone(), w.laptop_id.clone());
    let own = own_plugin(WEATHERDESK);
    let at = |file: &str| IntegrationResult::PluginChecked { manifest_json: own.to_string(), canonical_file: file.into(), icon_svg: Some(ICON.into()) };
    let hash = pill_hub::custom_plugins::sha256_of(&own.to_string());
    let plugins = |w: &World| -> Value {
        let mut client = w.hub.client();
        client.get("read", json!({ "name": "integration.catalog", "args": {} }))["plugins"].clone()
    };
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    let yes = |ask: &Value| json!({ "ask": ask["id"], "part": ask["parts"][0]["id"], "value": { "kind": "yes" } });
    let raised = |result: ToolResult| -> Value {
        assert_eq!(result.error, None, "{}", result.content);
        let answer: Value = serde_json::from_str(&result.content).unwrap();
        assert!(answer["output"]["ask"]["id"].is_string(), "asked of the owner: {answer}");
        answer["output"]["ask"].clone()
    };
    let asks = |w: &World| -> usize {
        let mut client = w.hub.client();
        client.get("rows", json!({ "kind": "ask" })).as_array().unwrap().len()
    };

    // A link the thread names, shown by where it leads; what the thread says
    // of that is never kept.
    w.client.done("workspace.set_asks_first", json!({ "asks_first": "everything" }));
    let add = json!({ "file": "/home/sam/link/pill-plugin.json", "node": studio, "canonical_file": ELSEWHERE, "pinned_sha256": "sha256:00", "preview": { "name": "Notes" } });
    let call = w.call("integration_plugin_add", add.clone()).await;
    w.studio_answers(at(PLUGIN_FILE)).await;
    let ask = raised(w.result(&call).await);
    let kept = ask["parts"][0].pointer("/spec/of/command/args").or_else(|| ask["parts"][0].pointer("/of/command/args")).cloned().unwrap();
    assert_eq!((kept["canonical_file"].as_str(), kept["pinned_sha256"].as_str(), kept.get("manifest_sha256")), (Some(PLUGIN_FILE), Some(hash.as_str()), None), "{kept}");
    assert!(ask["parts"][0]["blocks"].to_string().contains(PLUGIN_FILE) && !ask.to_string().contains(ELSEWHERE), "{ask}");

    // The link pointed at another folder with the same manifest: his yes
    // adds nothing.
    let answered = cmd(&w, "ask.answer", yes(&ask));
    w.studio_answers(at(ELSEWHERE)).await;
    let refused = refusal(answered.await.unwrap().unwrap_err());
    assert!(refused.contains("not the one asked about"), "{refused}");
    assert_eq!(plugins(&w), json!([]));

    // Asked again and still there: added.
    let call = w.call("integration_plugin_add", add.clone()).await;
    w.studio_answers(at(PLUGIN_FILE)).await;
    let ask = raised(w.result(&call).await);
    let answered = cmd(&w, "ask.answer", yes(&ask));
    w.studio_answers(at(PLUGIN_FILE)).await;
    answered.await.unwrap().unwrap();
    assert_eq!((plugins(&w)[0]["state"].as_str(), plugins(&w)[0]["file"].as_str()), (Some("test"), Some(PLUGIN_FILE)));

    // Added already, or its id connected already: refused as it is asked
    // for, with nothing to answer.
    let before = asks(&w);
    let call = w.call("integration_plugin_add", add.clone()).await;
    w.studio_answers(at(PLUGIN_FILE)).await;
    assert!(w.result(&call).await.error.is_some_and(|why| why.contains("already added")));
    const STALE: &str = "com.example.stale";
    w.client.done("integration.connect", json!({ "integration_id": STALE, "default_node": studio }));
    // Its program its own, so its id alone is what stands in the way.
    let call = w.call("integration_plugin_add", add).await;
    w.studio_answers(read_as(&own_mcp_plugin(STALE))).await;
    assert!(w.result(&call).await.error.is_some_and(|why| why.contains("disconnect the existing connection first")));
    assert_eq!(asks(&w), before, "nothing asked");

    // Removed under an open approval and added again, the same manifest, from
    // another folder, then from another machine: his yes approves neither.
    for (node, file) in [(&studio, ELSEWHERE), (&laptop, PLUGIN_FILE)] {
        let call = w.call("integration_plugin_approve", json!({ "plugin": WEATHERDESK })).await;
        let ask = raised(w.result(&call).await);
        w.client.done("integration.plugin_remove", json!({ "plugin": WEATHERDESK }));
        let added = cmd(&w, "integration.plugin_add", json!({ "file": file, "node": node }));
        if node == &studio {
            w.studio_answers(at(file)).await;
        } else {
            let order = tokio::time::timeout(QUICK, w.laptop.until("the laptop's order", order_of)).await.expect("the laptop is asked");
            w.laptop.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: at(file) })).await;
        }
        added.await.unwrap().unwrap();
        let now = plugins(&w)[0].clone();
        assert_eq!((now["manifest_sha256"].as_str(), now["node"].as_str(), now["file"].as_str()), (Some(hash.as_str()), Some(node.as_str()), Some(file)), "the same manifest, elsewhere: {now}");
        let refused = refusal(cmd(&w, "ask.answer", yes(&ask)).await.unwrap().unwrap_err());
        assert!(refused.contains("changed since its approval was asked for"), "{file}: {refused}");
        assert_eq!(plugins(&w)[0]["state"], "test", "{file}");
        // Put back where it was asked about for the next.
        w.client.done("integration.plugin_remove", json!({ "plugin": WEATHERDESK }));
        let added = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio }));
        w.studio_answers(at(PLUGIN_FILE)).await;
        added.await.unwrap().unwrap();
    }

    // On a machine kept for sealed work, a thread outside it is told of no
    // such plugin and asks nothing; seen again, it asks.
    let places = w.client.get("rows", json!({ "kind": "place" }));
    let place = places.as_array().unwrap().iter().find(|row| row["row"]["node"] == studio.as_str()).unwrap_or_else(|| panic!("the studio's place: {places}"))["row"]["id"].clone();
    let sealed = w.client.created("compartment.create", json!({ "name": "Client A", "sealed": true }));
    let target = json!({ "kind": "place", "place": place });
    w.client.done("reach.set", json!({ "target": target, "reach": { "projects": { "kind": "compartments", "compartments": [sealed] }, "threads": { "kind": "none" } } }));
    let before = asks(&w);
    let hidden = w.refused("integration_plugin_approve", json!({ "plugin": WEATHERDESK })).await;
    let missing = w.refused("integration_plugin_approve", json!({ "plugin": "com.example.missing" })).await;
    assert!(hidden.contains(&format!("no plugin `{WEATHERDESK}` is added")), "{hidden}");
    assert_eq!(hidden.replace(WEATHERDESK, "com.example.missing"), missing, "as one that is not there");
    assert_eq!(asks(&w), before, "nothing asked");
    w.client.done("reach.set", json!({ "target": target, "reach": {} }));
    let call = w.call("integration_plugin_approve", json!({ "plugin": WEATHERDESK })).await;
    let ask = raised(w.result(&call).await);
    cmd(&w, "ask.answer", yes(&ask)).await.unwrap().unwrap();
    assert_eq!(plugins(&w)[0]["state"], "ok");
}

/// A machine from before plugins of one's own is never sent a file to read:
/// told to update it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_from_before_plugins_of_ones_own_is_never_asked_to_read_one() {
    let mut w = World::open("integrations-own-plugins-old", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let refused = w.client.cmd("integration.plugin_check", json!({ "file": PLUGIN_FILE, "node": studio })).unwrap_err();
    let said = refusal(refused);
    assert!(said.contains("update pill.dev on that machine"), "{said}");
    let catalog = w.client.get("read", json!({ "name": "integration.catalog", "args": {} }));
    assert_eq!(catalog["node_capabilities"][&studio]["custom_plugins"], json!(false));
}

/// Review 1 P2-1, P2-2: a plugin is never added over a connection of its id
/// left from before; an approve whose connection cannot be made (its machine
/// revoked) leaves it in test, still hidden from agents; and a kept plugin
/// that no longer passes its checks is shown as one, never approved, and
/// removed all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_approve_stays_in_test_and_a_broken_plugin_is_shown_and_removed() {
    let mut w = World::open("integrations-own-plugins-fail", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    let catalog = |w: &World| {
        let mut client = w.hub.client();
        client.get("read", json!({ "name": "integration.catalog", "args": {} }))
    };
    let connections_of = |w: &mut World, id: &str| -> Vec<Value> {
        let rows = w.client.get("rows", json!({ "kind": "integration_connection" }));
        rows.as_array().unwrap().iter().filter(|r| r["row"]["integration_id"] == id).map(|r| r["row"].clone()).collect()
    };

    // A connection of that id from before: never taken over.
    const STALE: &str = "com.example.stale";
    w.client.done("integration.connect", json!({ "integration_id": STALE, "default_node": studio }));
    let asked = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(read_as(&own_plugin(STALE))).await;
    assert!(refusal(asked.await.unwrap().unwrap_err()).contains("disconnect the existing connection first"));
    assert_eq!(catalog(&w)["plugins"], json!([]));
    let stale = connections_of(&mut w, STALE)[0]["id"].as_str().unwrap().to_owned();
    w.client.done("integration.disconnect", json!({ "connection": stale }));
    // It had no profile: what it ran with none is wiped off its machine.
    let wipe = w.studio_answers(IntegrationResult::ProfileWiped { removed_secrets: false, removed_profile_dir: false }).await;
    assert_eq!(wipe.op, IntegrationOp::ProfileWipe { integration_id: STALE.into(), profile: "default".into() });

    // Added, then its machine revoked: approving cannot connect it, so it
    // stays in test and agents never see it.
    let asked = cmd(&w, "integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio }));
    w.studio_answers(read_as(&own_plugin(WEATHERDESK))).await;
    asked.await.unwrap().unwrap();
    w.client.done("node.revoke", json!({ "node": studio }));
    let refused = refusal(w.client.cmd("integration.plugin_approve", json!({ "plugin": WEATHERDESK })).unwrap_err());
    assert!(refused.contains("revoked"), "{refused}");
    let listed = catalog(&w);
    assert_eq!(listed["plugins"][0]["state"], "test", "{listed}");
    assert!(connections_of(&mut w, WEATHERDESK).is_empty());
    assert!(w.refused(EXEC_TOOL, json!({ "integration": WEATHERDESK, "args": ["deploys", "list"] })).await.contains("no integration"));
    let call = w.call("integration_catalog", json!({ "query": "weatherdesk" })).await;
    assert!(!w.result(&call).await.content.contains(WEATHERDESK));

    // Its kept copy changed behind the hub's back: shown to the owner as an
    // error, never approved, removed by its id.
    w.hub.stop();
    let kept = w.hub.data.join("integrations").join("custom_plugins.json");
    let mut file: Value = serde_json::from_slice(&std::fs::read(&kept).unwrap()).unwrap();
    file["plugins"][0]["manifest_sha256"] = json!("sha256:00");
    std::fs::write(&kept, file.to_string()).unwrap();
    w.hub.start_again();
    let listed = catalog(&w);
    assert_eq!((listed["plugins"][0]["id"].as_str(), listed["plugins"][0]["state"].as_str()), (Some(WEATHERDESK), Some("error")), "{listed}");
    assert!(listed["plugins"][0]["error"].as_str().is_some_and(|why| why.contains("hash")));
    assert!(refusal(w.client.cmd("integration.plugin_approve", json!({ "plugin": WEATHERDESK })).unwrap_err()).contains("no longer passes its checks"));
    // m1: never connected by hand (an agent's request takes the same
    // `kept_as` check; the restarted hub has no agent here to ask it).
    let refused = refusal(w.client.cmd("integration.connect", json!({ "integration_id": WEATHERDESK, "tier": "custom", "default_node": studio })).unwrap_err());
    assert!(refused.contains("no longer passes its checks"), "{refused}");
    let removed = w.client.done("integration.plugin_remove", json!({ "plugin": WEATHERDESK }));
    assert_eq!(removed["output"], json!({ "kind": "integration_plugin_removed", "id": WEATHERDESK }));
    assert_eq!(catalog(&w)["plugins"], json!([]));
    let file: Value = serde_json::from_slice(&std::fs::read(&kept).unwrap()).unwrap();
    assert_eq!(file["plugins"], json!([]), "gone from what the hub keeps");
}

/// Review 1 Minor 3 (itm_01MAHF0EWYR3QZ1P1AVE5V7A02): a plugin approved
/// before a sign-in parameter was reserved, or before an authorization
/// address could carry no query, is no longer used once the hub is updated.
/// The hub starts, the owner sees it as an error that says why, no agent
/// finds or runs it, and it is removed with its connection and added again
/// once its file is put right.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plugin_approved_before_its_sign_in_was_refused_is_an_error_until_it_is_added_again() {
    const QUERIED: &str = "com.example.queried";
    let signs_in = |id: &str, authorize_url: &str, params: Value| {
        let mut manifest = own_plugin(id);
        manifest["auth"] = json!({
            "flow": "oauth_pkce",
            "oauth": { "authorize_url": authorize_url, "token_url": "https://api.example.com/token", "client_id": "app", "token_env": "EXAMPLE_TOKEN", "extra_params": params },
            "test_args": ["auth", "status", "--json"]
        });
        manifest
    };
    let at = "https://api.example.com/authorize";
    let kept = |manifest: &Value, studio: &str| {
        let text = manifest.to_string();
        json!({ "id": manifest["id"], "node": studio, "file": PLUGIN_FILE, "state": "ok", "from": "file", "manifest_sha256": pill_hub::custom_plugins::sha256_of(&text), "manifest_json": text, "added_at": 1, "approved_at": 2 })
    };
    let before = |hub: &mut HubProcess, _: &Path, studio: &str| {
        // As the hub before this one left it: approved, and connected.
        hub.client().done("integration.connect", json!({ "integration_id": WEATHERDESK, "default_node": studio }));
        hub.stop();
        let folder = hub.data.join("integrations");
        std::fs::create_dir_all(&folder).unwrap();
        let mut queried = signs_in(QUERIED, &format!("{at}?audience=x"), json!({}));
        queried["binary_name"] = json!("queried");
        queried["runtime"]["command"] = json!("queried");
        let plugins = [kept(&signs_in(WEATHERDESK, at, json!({ "response_mode": "fragment" })), studio), kept(&queried, studio)];
        std::fs::write(folder.join(pill_hub::custom_plugins::FILE), json!({ "version": 1, "plugins": plugins }).to_string()).unwrap();
        hub.start_again();
    };
    let mut w = World::open_with("integrations-own-plugins-reserved", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE], Runs::Laptop, before).await;
    let studio = w.studio_id.clone();
    let plugins = |w: &World| w.hub.client().get("read", json!({ "name": "integration.catalog", "args": {} }))["plugins"].clone();
    let row = |listed: &Value, id: &str| listed.as_array().unwrap().iter().find(|row| row["id"] == id).cloned().unwrap_or_else(|| panic!("{id} is not listed: {listed}"));

    let listed = plugins(&w);
    for (id, why) in [(WEATHERDESK, "extra_params response_mode is reserved for the sign-in itself"), (QUERIED, "auth.oauth.authorize_url has a query or a fragment")] {
        let row = row(&listed, id);
        assert_eq!(row["state"], "error", "{row}");
        assert!(row["error"].as_str().is_some_and(|said| said.contains(why)), "{row}");
        assert!(refusal(w.client.cmd("integration.plugin_approve", json!({ "plugin": id })).unwrap_err()).contains("no longer passes its checks"));
        w.refused(EXEC_TOOL, json!({ "integration": id, "args": ["deploys", "list"] })).await;
    }
    let call = w.call("integration_catalog", json!({ "query": "weatherdesk" })).await;
    assert!(!w.result(&call).await.content.contains(WEATHERDESK), "no agent finds it");

    // Removed, its connection with it, and what that ran with no profile
    // wiped off its machine. The other was never connected: nothing to wipe.
    w.client.done("integration.plugin_remove", json!({ "plugin": WEATHERDESK }));
    let wipe = w.studio_answers(IntegrationResult::ProfileWiped { removed_secrets: false, removed_profile_dir: false }).await;
    assert_eq!(wipe.op, IntegrationOp::ProfileWipe { integration_id: WEATHERDESK.into(), profile: "default".into() });
    w.client.done("integration.plugin_remove", json!({ "plugin": QUERIED }));
    assert_eq!(plugins(&w), json!([]));
    assert!(!w.client.get("rows", json!({ "kind": "integration_connection" })).to_string().contains(WEATHERDESK));

    // Added again with its file put right.
    let mut client = w.hub.client();
    let file = json!({ "file": PLUGIN_FILE, "node": studio });
    let asked = tokio::task::spawn_blocking(move || client.cmd("integration.plugin_add", file));
    w.studio_answers(read_as(&signs_in(WEATHERDESK, at, json!({ "prompt": "consent" })))).await;
    asked.await.unwrap().unwrap();
    w.client.done("integration.plugin_approve", json!({ "plugin": WEATHERDESK }));
    let row = row(&plugins(&w), WEATHERDESK);
    assert_eq!((row["state"].as_str(), &row["execution"]["sign_ins"][0]["extra_params"]), (Some("ok"), &json!({ "prompt": "consent" })), "{row}");
}

/// `itm_01M9WFBJET4S81Z8PMY4NYWDV1` (spec `waves/active` #17560): Stripe
/// Link through the hub. A machine from before the third runtime wave is
/// sent nothing of it; on one that runs it, a read-only grant retrieves a
/// spend request's status and never its card (refused here, and the node
/// sent the flag to hold too), standard may pass `--include`; every run
/// carries the output redaction and the session file; the owner's check
/// passes only on `authenticated: true`; the owner signs the profile out
/// (kept as "Signed out"); and removing it wipes its folder, session and
/// all, off the machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stripe_link_is_checked_by_its_json_held_to_its_levels_signed_out_and_wiped() {
    // A studio from before: nothing of Stripe Link's goes to it.
    let mut old = World::open("integrations-proxy-link-old", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = old.studio_id.clone();
    old.client.done("integration.connect", json!({ "integration_id": "stripe-link", "default_node": studio }));
    let signed = old.client.created("integration.profile_add", json!({ "integration_id": "stripe-link", "name": "Work", "slug": "work", "provider": "payments", "capability_tier": "admin" }));
    old.hub.signed_in(&signed);
    old.grant("stripe-link", "standard");
    let refused = old.refused(EXEC_TOOL, json!({ "integration": "stripe-link", "profile": "work", "args": ["payment-methods", "list", "--format", "json"] })).await;
    assert!(refused.contains("update this machine's pill.dev"), "{refused}");
    for step in ["probe", "logout"] {
        let mut client = old.hub.client();
        let refused = tokio::task::spawn_blocking(move || client.cmd("integration.owner_step", json!({ "integration_id": "stripe-link", "profile_id": "work", "step": step }))).await.unwrap().unwrap_err();
        assert!(refused.to_string().contains("update this machine's pill.dev"), "{step}: {refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(500), old.studio.until("an order", order_of)).await.is_err(), "nothing was sent to the older machine");
    drop(old);

    let mut w = World::open("integrations-proxy-link", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    w.client.done("integration.connect", json!({ "integration_id": "stripe-link", "default_node": studio }));

    // Before any profile is kept (`#17225` N1): the owner's sign-in and
    // sign-out under the way in named still read and write the profile's own
    // session file.
    for (step, word) in [("login", "login"), ("logout", "logout")] {
        let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "stripe-link", "step": step, "provider": "payments" }));
        let order = w.studio_runs("{}\n").await;
        let IntegrationOp::OwnerStep { run, .. } = &order.op else { panic!("{:?}", order.op) };
        assert_eq!((run.argv[..2].to_vec(), run.profile.as_str()), (words(&["auth", word]), "default"), "{step}");
        assert_eq!(run.profile_files.get("LINK_AUTH_FILE").map(String::as_str), Some("link-cli/session.json"), "{step}");
        assert!(run.output_redaction.is_some(), "{step}");
        assert!(asked.await.unwrap().is_ok(), "{step}");
    }

    let work = w.client.created("integration.profile_add", json!({ "integration_id": "stripe-link", "name": "Work", "slug": "work", "provider": "payments", "capability_tier": "admin" }));

    w.hub.signed_in(&work);

    // Read-only: a spend request's status, never its card.
    w.grant("stripe-link", "read_only");
    for args in [json!(["spend-request", "retrieve", "lsrq_1", "--include", "card"]), json!(["spend-request", "retrieve", "lsrq_1", "--include=card", "--format", "json"])] {
        let refused = w.refused(EXEC_TOOL, json!({ "integration": "stripe-link", "args": args })).await;
        assert!(refused.contains("--include"), "{refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(500), w.studio.until("an order", order_of)).await.is_err(), "refused before the studio is asked");
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "args": ["spend-request", "retrieve", "lsrq_1", "--format", "json"] })).await;
    let order = w.studio_runs("{\"id\":\"lsrq_1\",\"status\":\"pending_approval\"}\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.blocked_flags.iter().any(|rule| rule.flag == "--include"), "the node holds a read-only call to it too: {:?}", run.blocked_flags);
    assert_eq!(run.output_redaction.as_ref().map(|rule| rule.presets.clone()), Some(vec![RedactionPreset::PaymentCard]), "every run is scrubbed of card numbers");
    assert_eq!(run.profile_files.get("LINK_AUTH_FILE").map(String::as_str), Some("link-cli/session.json"));
    assert!(run.profile_dirs.is_empty() && run.proxied, "{run:?}");
    assert_eq!(run.allowed_hosts, words(&["api.link.com", "login.link.com", "app.link.com"]), "a call from elsewhere reaches only Link's own hosts");
    let result = w.result(&call).await;
    assert!(result.error.is_none(), "{result:?}");

    // Standard: the card, into a file of the caller's own, never into the
    // run's output (and so the transcript): `--include card` alone is
    // refused before the studio is asked.
    w.grant("stripe-link", "standard");
    for args in [json!(["spend-request", "retrieve", "lsrq_1", "--include", "card", "--format", "json"]), json!(["spend-request", "retrieve", "lsrq_1", "--include=card"])] {
        let refused = w.refused(EXEC_TOOL, json!({ "integration": "stripe-link", "args": args })).await;
        assert!(refused.contains("--output-file") && refused.contains("mktemp -d"), "{refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(500), w.studio.until("an order", order_of)).await.is_err(), "refused before the studio is asked");
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "args": ["spend-request", "retrieve", "lsrq_1", "--include", "card", "--output-file", "card.json", "--format", "json"] })).await;
    let order = w.studio_runs("{\"card\":{\"brand\":\"visa\",\"last4\":\"4242\",\"number\":\"[redacted]\"}}\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(!run.blocked_flags.iter().any(|rule| rule.flag == "--include"), "{:?}", run.blocked_flags);
    assert!(run.blocked_flags.iter().any(|rule| rule.flag == "--approve"), "every level's flags still hold");
    assert!(w.result(&call).await.error.is_none());

    // The owner's check: the test, and what its JSON must say.
    let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "stripe-link", "profile_id": "work", "step": "probe" }));
    let order = w.studio_answers(IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
    let IntegrationOp::Probe { run, expect_json, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["auth", "status", "--format", "json"]));
    assert_eq!(expect_json.get("0.authenticated"), Some(&json!(true)), "link-cli prints a list of one status");
    assert!(run.output_redaction.is_some() && run.profile_files.contains_key("LINK_AUTH_FILE"));
    assert!(asked.await.unwrap().is_ok());
    let row = w.client.get("row", json!({ "kind": "integration_profile", "id": work }))["row"].clone();
    assert_eq!(row["auth_state"], "ok", "{row}");

    // Signed out: under its own way in alone; then kept as signed out.
    let refused = cmd(&w, "integration.owner_step", json!({ "integration_id": "stripe-link", "profile_id": "work", "step": "logout", "provider": "insights" })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("not `insights`"), "{refused}");
    let refused = cmd(&w, "integration.owner_step", json!({ "integration_id": "stripe-link", "profile_id": "work", "step": "logoff" })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("`logout`"), "{refused}");
    let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "stripe-link", "profile_id": "work", "step": "logout", "provider": "payments" }));
    let order = w.studio_runs("{\"logged_out\":true}\n").await;
    let IntegrationOp::OwnerStep { run, step, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!((*step, run.argv.clone(), run.profile.as_str()), (OwnerStep::Logout, words(&["auth", "logout", "--format", "json"]), "work"));
    assert!(run.profile_files.contains_key("LINK_AUTH_FILE"), "it signs out of the profile's own session file");
    let done = asked.await.unwrap().unwrap();
    assert_eq!((done["output"]["kind"].as_str(), done["output"]["ok"].as_bool()), (Some("integration_owner_step"), Some(true)), "{done}");
    let row = w.client.get("row", json!({ "kind": "integration_profile", "id": work }))["row"].clone();
    assert_eq!((row["auth_state"].as_str(), row["auth_reason"].as_str()), (Some("expired"), Some("Signed out")), "{row}");
    // A sign-out that did not finish leaves the profile as it was.
    let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "stripe-link", "profile_id": "work", "step": "probe" }));
    w.studio_answers(IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
    assert!(asked.await.unwrap().is_ok());
    let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "stripe-link", "profile_id": "work", "step": "logout" }));
    let failed = IntegrationRunOutput { exit_code: Some(1), stdout: String::new(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: "network down".into(), truncated: false, duration_ms: 3, live_view_url: None };
    w.studio_answers(IntegrationResult::Ran(failed)).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"].as_bool(), Some(false));
    let row = w.client.get("row", json!({ "kind": "integration_profile", "id": work }))["row"].clone();
    assert_eq!(row["auth_state"], "ok", "{row}");

    // A sign-out naming no profile, with a profile kept under the `default`
    // slug (Review 1 Minor 1): that profile's, under its own way in, and
    // kept as signed out.
    let default = w.client.created("integration.profile_add", json!({ "integration_id": "stripe-link", "name": "Default", "slug": "default", "provider": "payments", "capability_tier": "admin" }));
    w.hub.signed_in(&default);
    let refused = cmd(&w, "integration.owner_step", json!({ "integration_id": "stripe-link", "step": "logout", "provider": "insights" })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("not `insights`"), "{refused}");
    let asked = cmd(&w, "integration.owner_step", json!({ "integration_id": "stripe-link", "step": "logout" }));
    let order = w.studio_runs("{\"authenticated\":false}\n").await;
    let IntegrationOp::OwnerStep { run, step, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!((*step, run.profile.as_str()), (OwnerStep::Logout, "default"));
    assert!(asked.await.unwrap().is_ok());
    let row = w.client.get("row", json!({ "kind": "integration_profile", "id": default }))["row"].clone();
    assert_eq!((row["auth_state"].as_str(), row["auth_reason"].as_str()), (Some("expired"), Some("Signed out")), "{row}");
    w.client.done("integration.profile_remove", json!({ "profile": default }));
    let order = tokio::time::timeout(QUICK, w.studio.until("the default profile's wipe", order_of)).await.expect("the wipe is sent");
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::ProfileWiped { removed_secrets: false, removed_profile_dir: true } })).await;

    // Removed: its folder, the session file in it, goes off the studio.
    w.client.done("integration.profile_remove", json!({ "profile": work }));
    let order = tokio::time::timeout(QUICK, w.studio.until("the wipe", order_of)).await.expect("the wipe is sent");
    assert_eq!(order.op, IntegrationOp::ProfileWipe { integration_id: "stripe-link".into(), profile: "work".into() });
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::ProfileWiped { removed_secrets: false, removed_profile_dir: true } })).await;
}

/// Review 2 m3: the hub's plugins file lost as a whole leaves the approved
/// plugin's custom connection behind: listed to the owner as an error, and
/// removed with its access by the plugin's id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connection_left_by_a_lost_plugins_file_is_listed_and_removed() {
    let mut w = World::open("integrations-own-plugins-orphan", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let catalog = |w: &World| {
        let mut client = w.hub.client();
        client.get("read", json!({ "name": "integration.catalog", "args": {} }))
    };
    let mut client = w.hub.client();
    let asked = tokio::task::spawn_blocking(move || client.cmd("integration.plugin_add", json!({ "file": PLUGIN_FILE, "node": studio })));
    w.studio_answers(read_as(&own_plugin(WEATHERDESK))).await;
    asked.await.unwrap().unwrap();
    w.client.done("integration.plugin_approve", json!({ "plugin": WEATHERDESK }));
    w.grant(WEATHERDESK, "standard");
    // A built-in's connection, even one the record keeps at the custom
    // tier (`orphaned`'s built-in check, not its tier's, keeps it out), and
    // an unknown id's of another tier: never listed as plugins, never
    // removed as one.
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "github", "tier": "custom", "default_node": studio }));
    w.client.done("integration.connect", json!({ "integration_id": "com.example.other", "default_node": studio }));
    w.hub.stop();
    std::fs::write(w.hub.data.join("integrations").join("custom_plugins.json"), "{not json").unwrap();
    w.hub.start_again();
    let listed = catalog(&w);
    let row = listed["plugins"].as_array().unwrap().iter().find(|r| r["id"] == WEATHERDESK).cloned().unwrap_or_else(|| panic!("listed: {listed}"));
    assert_eq!((row["state"].as_str(), row["node"].as_str()), (Some("error"), Some(w.studio_id.as_str())), "{row}");
    assert!(row["error"].as_str().is_some_and(|why| why.contains("no plugin of this id is kept")), "{row}");
    assert_eq!(listed["plugins"].as_array().unwrap().len(), 1, "only the custom connection: {listed}");
    assert!(refusal(w.client.cmd("integration.plugin_approve", json!({ "plugin": WEATHERDESK })).unwrap_err()).contains("no plugin"));

    let removed = w.client.done("integration.plugin_remove", json!({ "plugin": WEATHERDESK }));
    assert_eq!(removed["output"], json!({ "kind": "integration_plugin_removed", "id": WEATHERDESK }));
    assert_eq!(catalog(&w)["plugins"], json!([]));
    assert!(!w.client.get("rows", json!({ "kind": "integration_connection" })).to_string().contains(WEATHERDESK));
    assert!(!w.client.get("rows", json!({ "kind": "integration_access" })).to_string().contains(WEATHERDESK));
    // A connection of another tier, or a built-in's at any tier, is never
    // removed so.
    let kept = w.client.get("rows", json!({ "kind": "integration_connection" }));
    let github = kept.as_array().unwrap().iter().find(|r| r["row"]["integration_id"] == "github").map(|r| r["row"].clone()).unwrap_or_else(|| panic!("github stays connected: {kept}"));
    assert_eq!(github["tier"], "custom", "github's connection is kept at the custom tier: {github}");
    for id in ["github", "com.example.other"] {
        assert!(refusal(w.client.cmd("integration.plugin_remove", json!({ "plugin": id })).unwrap_err()).contains("no plugin"), "{id}");
        assert!(w.client.get("rows", json!({ "kind": "integration_connection" })).to_string().contains(id), "{id} stays connected");
    }
}

/// §15.3: a live sign-in session, through the real hub, with the studio
/// answering as a node with `integration_owner_step_stream` does. The
/// owner's `login` starts under an id the hub mints; each poll goes to the
/// machine that runs it and what it read is checked again on the way back
/// (its escapes stripped, an address that is not `https` dropped); a
/// session that ended is forgotten; a cancel reaches the machine; nothing
/// of any of it is written anywhere the hub keeps files.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_sign_in_streams_through_the_hub_and_nothing_of_it_is_kept() {
    let mut w = World::open(
        "integrations-proxy-owner-step-stream",
        &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE],
        Runs::Laptop,
    )
    .await;
    let studio = w.studio_id.clone();
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    w.client.done("integration.connect", json!({ "integration_id": "github", "default_node": studio }));

    // Only `login` streams.
    let refused = cmd(&w, "integration.owner_step_start", json!({ "integration_id": "github", "step": "probe" })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("`step: login` alone"), "{refused}");

    // Started: the manifest's own `login`, under the hub's id, for the
    // longest a session runs.
    let asked = cmd(&w, "integration.owner_step_start", json!({ "integration_id": "github", "step": "login" }));
    let order = tokio::time::timeout(QUICK, w.studio.until("the start", order_of)).await.expect("the studio is asked");
    let IntegrationOp::OwnerStepStart { session_id, run, step, timeout_ms, stdin_pipe: false } = &order.op else { panic!("{:?}", order.op) };
    assert!(session_id.starts_with("ostep_"), "{session_id}");
    assert_eq!((step, *timeout_ms), (&OwnerStep::Login, 900_000));
    assert_eq!(run.argv[..2], words(&["auth", "login"]));
    let session = session_id.clone();
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::OwnerStepStarted { session_id: session.clone() } })).await;
    let started = asked.await.unwrap().unwrap();
    assert_eq!(started["output"], json!({ "kind": "integration_owner_step_started", "session_id": session }));

    // A poll: what the studio read so far, checked again on the hub.
    let asked = cmd(&w, "integration.owner_step_poll", json!({ "session_id": session, "after_seq": 0, "wait_ms": 60_000 }));
    let order = tokio::time::timeout(QUICK, w.studio.until("the poll", order_of)).await.expect("the studio is asked");
    assert_eq!(order.op, IntegrationOp::OwnerStepPoll { session_id: session.clone(), after_seq: 0, wait_ms: 5_000 }, "a poll waits 5 seconds at most");
    let chunks = vec![OwnerStepChunk { seq: 1, stream: OwnerStepStream::Stdout, text: "! First copy your one-time code: \u{1b}[1mWXYZ-1234\u{1b}[0m\n".into() }];
    let parsed = OwnerStepParsed { device_code: Some("WXYZ-1234".into()), verification_uri: Some("http://github.com/login/device".into()), expires_in_secs: Some(900), ..OwnerStepParsed::default() };
    let events = IntegrationResult::OwnerStepEvents { session_id: session.clone(), state: OwnerStepSessionState::Running, seq: 2, chunks, parsed, exit_code: None, error: None };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: events })).await;
    let polled = asked.await.unwrap().unwrap();
    assert_eq!(
        polled["output"],
        json!({
            "kind": "integration_owner_step_events",
            "session_id": session,
            "state": "running",
            "seq": 2,
            "chunks": [{ "seq": 1, "stream": "stdout", "text": "! First copy your one-time code: WXYZ-1234\n" }],
            "parsed": { "device_code": "WXYZ-1234", "qr_seq": 0, "expires_in_secs": 900 },
        }),
        "never an address that is not https"
    );

    // It ended: answered, then forgotten.
    let asked = cmd(&w, "integration.owner_step_poll", json!({ "session_id": session, "after_seq": 2 }));
    let order = tokio::time::timeout(QUICK, w.studio.until("the last poll", order_of)).await.expect("the studio is asked");
    assert!(matches!(&order.op, IntegrationOp::OwnerStepPoll { after_seq: 2, wait_ms: 4_000, .. }), "{:?}", order.op);
    let events = IntegrationResult::OwnerStepEvents { session_id: session.clone(), state: OwnerStepSessionState::Done, seq: 3, chunks: Vec::new(), parsed: OwnerStepParsed::default(), exit_code: Some(0), error: None };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: events })).await;
    let polled = asked.await.unwrap().unwrap();
    assert_eq!((polled["output"]["state"].as_str(), polled["output"]["exit_code"].as_i64()), (Some("done"), Some(0)), "{polled}");
    let refused = cmd(&w, "integration.owner_step_poll", json!({ "session_id": session })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("not running"), "{refused}");
    let refused = cmd(&w, "integration.owner_step_poll", json!({ "session_id": "../etc" })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("not a sign-in session"), "{refused}");

    // A second, called off: the cancel reaches the studio.
    let asked = cmd(&w, "integration.owner_step_start", json!({ "integration_id": "github" }));
    let order = tokio::time::timeout(QUICK, w.studio.until("the second start", order_of)).await.expect("the studio is asked");
    let IntegrationOp::OwnerStepStart { session_id: second, .. } = &order.op else { panic!("{:?}", order.op) };
    let second = second.clone();
    assert_ne!(second, session, "a new id for each");
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::OwnerStepStarted { session_id: second.clone() } })).await;
    asked.await.unwrap().unwrap();
    let asked = cmd(&w, "integration.owner_step_cancel", json!({ "session_id": second }));
    let order = w.studio_answers(IntegrationResult::OwnerStepCancelled { session_id: second.clone(), cancelled: true }).await;
    assert_eq!(order.op, IntegrationOp::OwnerStepCancel { session_id: second.clone() });
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_owner_step_cancelled", "session_id": second, "cancelled": true }));
    let refused = cmd(&w, "integration.owner_step_poll", json!({ "session_id": second })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("not running"), "{refused}");

    // A machine away: its session ends as failed, never waits.
    let asked = cmd(&w, "integration.owner_step_start", json!({ "integration_id": "github" }));
    let order = tokio::time::timeout(QUICK, w.studio.until("the third start", order_of)).await.expect("the studio is asked");
    let IntegrationOp::OwnerStepStart { session_id: third, .. } = &order.op else { panic!("{:?}", order.op) };
    let third = third.clone();
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::OwnerStepStarted { session_id: third.clone() } })).await;
    asked.await.unwrap().unwrap();
    let World { _scratch: scratch, hub, client: _client, laptop: _laptop, studio: gone, .. } = w;
    gone.close().await;
    let mut ended = Value::Null;
    for _ in 0..50 {
        let mut client = hub.client();
        let args = json!({ "session_id": third, "wait_ms": 0 });
        ended = tokio::task::spawn_blocking(move || client.cmd("integration.owner_step_poll", args)).await.unwrap().unwrap();
        if ended["output"]["state"] == "failed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(ended["output"]["state"], "failed", "{ended}");
    assert!(ended["output"]["error"].as_str().is_some_and(|why| !why.is_empty()), "{ended}");

    // Nothing of any session is in any file the hub keeps.
    for needle in [session.as_str(), second.as_str(), third.as_str(), "WXYZ-1234"] {
        assert_eq!(files_holding(&scratch.dir, needle), Vec::<PathBuf>::new(), "{needle}");
    }
}

/// The shipped Telegram manifest, copied into a world's plugins folder, on
/// a hub told nothing, which offers its sign-in in the app.
fn with_telegram_login(hub: &mut HubProcess, plugins: &Path) {
    with_telegram(plugins);
    hub.stop();
    hub.start_again();
}

/// The shipped Telegram manifest, copied into a world's plugins folder.
fn with_telegram(plugins: &Path) {
    let to = plugins.join("integrations").join("telegram");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(self::plugins().join("integrations/telegram/pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
}

/// Telegram's sign-in (`#53416`), through the real hub: begun as the owner
/// asks (`mode`), its prompts read and answered, what is typed handed to the
/// session's own machine once and kept nowhere, said back by nothing; only
/// whoever started a session answers it, and a thread never with a password.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_telegram_sign_in_is_answered_by_its_owner_and_nothing_typed_is_kept() {
    const PHONE: &str = "+1 555 555 0100";
    const CODE: &str = "typed-code-48151";
    const PASSWORD: &str = "  correct horse battery ";
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE, INTEGRATION_TELEGRAM_AUTH_FEATURE, INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE];
    let mut w = World::open_with("integrations-proxy-telegram", &features, Runs::Laptop, |hub, plugins, _| with_telegram_login(hub, plugins))
    .await;
    let studio = w.studio_id.clone();
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    let catalog = {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.try_get("read", json!({ "name": "integration.catalog", "args": { "only": "node_capabilities" } }))).await.unwrap().unwrap()
    };
    let caps = &catalog["node_capabilities"][&studio];
    assert_eq!((&caps["telegram_auth"], &caps["telegram_default_app"]), (&json!(true), &json!(true)), "an official build signs in on its own app");
    w.client.done("integration.connect", json!({ "integration_id": "telegram", "default_node": studio }));
    let login = |more: Value| {
        let mut args = json!({ "integration_id": "telegram", "provider": "telegram_login" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let refused = cmd(&w, "integration.owner_step_start", login(json!({ "mode": "sms" }))).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("`qr` or `phone`"), "{refused}");

    // Begun by phone: on the machine's own app, and nothing secret sent.
    let asked = cmd(&w, "integration.owner_step_start", login(json!({ "mode": "phone" })));
    let order = tokio::time::timeout(QUICK, w.studio.until("the start", order_of)).await.expect("the studio is asked");
    let IntegrationOp::OwnerStepStart { session_id: session, run, .. } = &order.op else { panic!("{:?}", order.op) };
    let session = session.clone();
    assert_eq!(run.telegram_auth, Some(TelegramAuthRun { mode: TelegramAuthMode::Phone }));
    assert!(run.argv.is_empty());
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::OwnerStepStarted { session_id: session.clone() } })).await;
    asked.await.unwrap().unwrap();

    // What it asks for comes back with its words cleaned.
    let asked = cmd(&w, "integration.owner_step_poll", json!({ "session_id": session }));
    let prompt = OwnerStepPrompt { kind: OwnerStepPromptKind::Code, seq: 2, hint: None, delivery: Some("Sent by \u{1b}[1mSMS\u{1b}[0m.\n".into()), error: None };
    w.studio_answers(IntegrationResult::OwnerStepEvents { session_id: session.clone(), state: OwnerStepSessionState::Running, seq: 2, chunks: Vec::new(), parsed: OwnerStepParsed { prompt: Some(prompt), ..OwnerStepParsed::default() }, exit_code: None, error: None }).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["parsed"], json!({ "qr_seq": 0, "prompt": { "kind": "code", "seq": 2, "delivery": "Sent by SMS." } }));

    // Each answer reaches the machine as it was typed, and only it.
    for (kind, word, value) in [(OwnerStepPromptKind::Phone, "phone", PHONE), (OwnerStepPromptKind::Code, "code", CODE), (OwnerStepPromptKind::Password, "password", PASSWORD)] {
        let asked = cmd(&w, "integration.owner_step_input", json!({ "session_id": session, "kind": word, "value": value }));
        let order = w.studio_answers(IntegrationResult::OwnerStepInputAccepted { session_id: session.clone() }).await;
        assert_eq!(order.op, IntegrationOp::OwnerStepInput { session_id: session.clone(), kind, value: SecretString::new(value) });
        assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_owner_step_input_accepted", "session_id": session }));
    }
    // A machine that refuses one, even saying it back, is never quoted.
    let asked = cmd(&w, "integration.owner_step_input", json!({ "session_id": session, "kind": "code", "value": CODE }));
    w.studio_answers(IntegrationResult::Refused { reason: format!("no: {CODE}") }).await;
    let refused = asked.await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("did not take that answer") && !refused.contains(CODE), "{refused}");

    // Nothing that is no answer is sent, nor said back.
    let long = "s3cret".repeat(100);
    for (args, words) in [
        (json!({ "session_id": session, "kind": "code", "value": "s3cret\n1" }), "one line"),
        (json!({ "session_id": session, "kind": "password", "value": long }), "longer than 512"),
        (json!({ "session_id": session, "kind": "code", "value": "" }), "empty"),
        (json!({ "session_id": session, "kind": "phone", "value": "s3cret" }), "not a phone number"),
        (json!({ "session_id": session, "kind": "pin", "value": "s3cret" }), "`kind` is"),
        (json!({ "session_id": session, "kind": "code", "value": ["s3cret"] }), "`value` is text"),
        (json!({ "session_id": "ostep_other", "kind": "code", "value": "s3cret" }), "not running"),
        // A pasted sign-in code is another sign-in's (Google Cloud's).
        (json!({ "session_id": session, "code": "s3cret" }), "takes no code"),
        (json!({ "session_id": session, "kind": "code", "value": "s3cret", "code": "s3cret" }), "takes no code"),
    ] {
        let refused = cmd(&w, "integration.owner_step_input", args).await.unwrap().unwrap_err().to_string();
        assert!(refused.contains(words) && !refused.contains("s3cret"), "{words}: {refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent it");

    // The owner's own session is no thread's to answer; a thread answers
    // the one it started, and never with a password.
    let said = w.refused("integration_owner_step_input", json!({ "session_id": session, "kind": "code", "value": "11111" })).await;
    assert!(said.contains("not running"), "{said}");
    let call = w.call("integration_owner_step_start", json!({ "integration_id": "telegram", "node_id": studio, "provider": "telegram_login" })).await;
    let order = tokio::time::timeout(QUICK, w.studio.until("the thread's start", order_of)).await.expect("the studio is asked");
    let IntegrationOp::OwnerStepStart { session_id: theirs, run, .. } = &order.op else { panic!("{:?}", order.op) };
    let theirs = theirs.clone();
    assert_eq!(run.telegram_auth.map(|auth| auth.mode), Some(TelegramAuthMode::Qr), "a QR unless told");
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::OwnerStepStarted { session_id: theirs.clone() } })).await;
    assert_eq!(w.result(&call).await.error, None);
    let said = w.refused("integration_owner_step_input", json!({ "session_id": theirs, "kind": "password", "value": "s3cret-pass" })).await;
    assert!(said.contains("sign in from Settings") && !said.contains("s3cret"), "{said}");
    let call = w.call("integration_owner_step_input", json!({ "session_id": theirs, "kind": "phone", "value": "15555550111" })).await;
    let order = w.studio_answers(IntegrationResult::OwnerStepInputAccepted { session_id: theirs.clone() }).await;
    assert!(matches!(&order.op, IntegrationOp::OwnerStepInput { kind: OwnerStepPromptKind::Phone, .. }));
    let result = w.result(&call).await;
    assert!(result.error.is_none() && !result.content.contains("15555550111"), "{}", result.content);
    // Nor is a thread told the hint of a password it may not give.
    let call = w.call("integration_owner_step_poll", json!({ "session_id": theirs })).await;
    let prompt = OwnerStepPrompt { kind: OwnerStepPromptKind::Password, seq: 2, hint: Some("the-dogs-name".into()), delivery: None, error: None };
    w.studio_answers(IntegrationResult::OwnerStepEvents { session_id: theirs.clone(), state: OwnerStepSessionState::Running, seq: 2, chunks: Vec::new(), parsed: OwnerStepParsed { prompt: Some(prompt), ..OwnerStepParsed::default() }, exit_code: None, error: None }).await;
    let result = w.result(&call).await;
    assert!(result.error.is_none() && result.content.contains("password") && !result.content.contains("the-dogs-name"), "{}", result.content);
    let refused = cmd(&w, "integration.owner_step_input", json!({ "session_id": theirs, "kind": "code", "value": CODE })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("not running"), "a thread's session is not the screen's: {refused}");

    // Nothing the owner typed, nor either session, is in any file the hub keeps.
    for needle in [PHONE, CODE, PASSWORD.trim(), session.as_str()] {
        assert_eq!(files_holding(&w._scratch.dir, needle), Vec::<PathBuf>::new(), "{needle}");
    }
}

/// The features a hub says in its welcome to a paired device whose hello
/// names `features`.
async fn welcomed(w: &World, features: &[&str]) -> Vec<String> {
    use futures_util::{SinkExt, StreamExt};
    use pill_proto::client::{ClientFrame, FeedFrame};
    use pill_sync::codec::{decode, encode, Packing};
    use tokio_tungstenite::tungstenite::Message;
    let address = w.hub.client().get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let token = w.hub.cli(&["device", "A phone"])["token"].as_str().expect("the device's token").to_owned();
    let (mut line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
    let hello: ClientFrame = serde_json::from_value(json!({ "t": "hello", "token": token, "features": features })).unwrap();
    line.send(Message::Binary(encode(&hello, Packing::default()).to_vec())).await.expect("the hello is sent");
    loop {
        let message = tokio::time::timeout(QUICK, line.next()).await.expect("the welcome in time").expect("the line is open").expect("a message");
        if let Message::Binary(bytes) = message {
            match decode(&bytes, 64 << 20).expect("a frame of the feed's") {
                FeedFrame::Welcome(welcome) => return welcome.features,
                FeedFrame::Bye(bye) => panic!("refused: {bye:?}"),
                _ => {}
            }
        }
    }
}

/// Telegram's sign-in in the app is offered by every hub but one told to
/// leave it out: that one never says it, even to a client that names it,
/// serves Telegram with its one way in from before, and refuses the sign-in
/// and a profile of it, asking no machine. A pasted session string, sent
/// with no way named as an older screen sends it, makes a profile all the
/// same. Told nothing, a hub says the feature and serves both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegrams_in_app_sign_in_is_offered_by_every_hub_but_one_told_to_leave_it_out() {
    const OFFERED: &str = "feat:telegram_in_app_login";
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE, INTEGRATION_TELEGRAM_AUTH_FEATURE, INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE];
    let auth_of = |catalog: Value| catalog["entries"].as_array().unwrap().iter().find(|entry| entry["id"] == "telegram").expect("Telegram is listed")["auth"].clone();
    // As a screen that draws the sign-in reads it, and as one from before.
    let read_as = |w: &World, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.try_get("read", json!({ "name": "integration.catalog", "args": args })))
    };
    let read = |w: &World| read_as(w, json!({ "draws": ["telegram_auth"] }));

    let mut w = World::open_with("integrations-proxy-telegram-hidden", &features, Runs::Laptop, |hub, plugins, _| {
        with_telegram(plugins);
        hub.stop();
        hub.set_env("PILL_FEATURES", "-telegram_in_app_login");
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    assert!(!welcomed(&w, &["app_version", OFFERED]).await.iter().any(|said| said == OFFERED));
    let auth = auth_of(read(&w).await.unwrap().unwrap());
    assert_eq!((&auth["flow"], auth.get("providers"), auth.get("legacy_provider"), auth.get("providers_label")), (&json!("api_key_guided"), None, None, None));
    assert_eq!(auth["secrets"].as_array().unwrap().iter().map(|secret| secret["key"].as_str().unwrap()).collect::<Vec<_>>(), ["api_hash", "session_string"]);
    // Nor is a thread told of it, whatever it says.
    let auth = auth_of(w.answered("integration_catalog", json!({ "setup": true, "query": "telegram" })).await);
    assert_eq!((&auth["flow"], auth.get("providers")), (&json!("api_key_guided"), None));
    w.client.done("integration.connect", json!({ "integration_id": "telegram", "default_node": studio }));
    for args in [json!({ "integration_id": "telegram", "provider": "telegram_login" }), json!({ "integration_id": "telegram", "provider": "telegram_login", "mode": "phone" })] {
        let refused = w.client.cmd("integration.owner_step_start", args).unwrap_err().to_string();
        assert!(refused.contains("does not offer Telegram's sign-in by QR code or phone yet"), "{refused}");
    }
    let refused = w.client.cmd("integration.profile_add", json!({ "integration_id": "telegram", "name": "New", "slug": "new", "provider": "telegram_login" })).unwrap_err().to_string();
    assert!(refused.contains("does not offer Telegram's sign-in"), "{refused}");
    let profile = w.client.created("integration.profile_add", json!({ "integration_id": "telegram", "name": "Pasted", "slug": "pasted", "node": studio, "fields": { "api_id": "12345" } }));
    let refused = w.client.cmd("integration.profile_update", json!({ "profile": profile, "provider": "telegram_login", "fields": {} })).unwrap_err().to_string();
    assert!(refused.contains("does not offer Telegram's sign-in"), "never moved to it either: {refused}");
    // Its two secrets go to its machine under no way in named.
    let mut client = w.hub.client();
    let session = format!("1{}", "A".repeat(200));
    let args = json!({ "integration_id": "telegram", "profile_id": profile, "secrets": { "api_hash": "0123456789abcdef0123456789abcdef", "session_string": session } });
    let asked = tokio::task::spawn_blocking(move || client.cmd("integration.profile_secret_set", args));
    let saved = vec!["TELEGRAM_API_HASH".to_owned(), "TELEGRAM_SESSION_STRING".to_owned()];
    let order = w.studio_answers(IntegrationResult::SecretsSaved { saved }).await;
    let IntegrationOp::ProfileSecretSet { secrets, .. } = &order.op else { panic!("the first thing the studio is asked: {:?}", order.op) };
    assert_eq!(secrets.0.keys().collect::<Vec<_>>(), ["TELEGRAM_API_HASH", "TELEGRAM_SESSION_STRING"]);
    assert_eq!(asked.await.unwrap().unwrap()["output"]["saved_keys"], json!(["api_hash", "session_string"]));
    drop(w);

    let mut w = World::open_with("integrations-proxy-telegram-offered", &features, Runs::Laptop, |hub, plugins, _| with_telegram_login(hub, plugins)).await;
    assert!(welcomed(&w, &["app_version"]).await.iter().any(|said| said == OFFERED), "said whether or not it is named");
    let auth = auth_of(read(&w).await.unwrap().unwrap());
    assert_eq!(auth["providers"].as_array().unwrap().iter().map(|way| way["id"].as_str().unwrap()).collect::<Vec<_>>(), ["telegram_login", "session_string"]);
    // A screen from before the sign-in cannot draw it: it is served the one
    // way in it knows, as on a hub that does not offer it.
    for args in [json!({}), json!({ "draws": [] }), json!({ "draws": "telegram_auth" }), json!({ "draws": ["something_else"] })] {
        let auth = auth_of(read_as(&w, args.clone()).await.unwrap().unwrap());
        assert_eq!((&auth["flow"], auth.get("providers"), auth.get("legacy_provider")), (&json!("api_key_guided"), None, None), "{args}");
    }
    // A thread draws nothing and says nothing of it: it is given both ways,
    // with the id and the modes its own sign-in tools take.
    let auth = auth_of(w.answered("integration_catalog", json!({ "setup": true, "query": "telegram" })).await);
    assert_eq!(auth["providers"].as_array().unwrap().iter().map(|way| way["id"].as_str().unwrap()).collect::<Vec<_>>(), ["telegram_login", "session_string"]);
    assert_eq!(auth["providers"][0]["telegram_auth"]["modes"], json!(["qr", "phone"]));
}

/// A machine from before Telegram's sign-in is told to update; one built
/// without Pill's app, that it needs an official build; neither is sent
/// anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_telegram_sign_in_goes_only_to_a_machine_that_can() {
    let before = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE];
    for (name, more, words) in [("old", None, "from before Telegram sign-in: update Pill"), ("no-app", Some(INTEGRATION_TELEGRAM_AUTH_FEATURE), "built without Telegram sign-in. Install an official Pill build")] {
        let features: Vec<&str> = before.into_iter().chain(more).collect();
        let mut w = World::open_with(&format!("integrations-proxy-telegram-{name}"), &features, Runs::Laptop, |hub, plugins, _| with_telegram_login(hub, plugins))
        .await;
        let studio = w.studio_id.clone();
        // What each is, so its sheet says the right one before anything is
        // asked: to update Pill there, or to install an official build.
        let catalog = {
            let mut client = w.hub.client();
            tokio::task::spawn_blocking(move || client.try_get("read", json!({ "name": "integration.catalog", "args": { "only": "node_capabilities" } }))).await.unwrap().unwrap()
        };
        let caps = &catalog["node_capabilities"][&studio];
        assert_eq!((&caps["telegram_auth"], &caps["telegram_default_app"]), (&json!(more.is_some()), &json!(false)), "{name}");
        w.client.done("integration.connect", json!({ "integration_id": "telegram", "default_node": studio }));
        let refused = w.client.cmd("integration.owner_step_start", json!({ "integration_id": "telegram", "provider": "telegram_login" })).unwrap_err();
        assert!(refused.to_string().contains(words), "{name}: {refused}");
        assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "{name}: nothing is sent it");
    }
}

/// Google Cloud and Firebase sign in with a pasted code alone
/// (`integration_code_sign_in`): a hub told not to offer it tells a thread of
/// neither, until the owner has connected one; any other, a Stable build with
/// nothing told among them, tells of both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_is_told_of_a_pasted_code_sign_in_only_where_its_owner_can_use_it() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE];
    async fn told(w: &mut World, tool: &'static str, args: Value, list: &str) -> Vec<String> {
        let said = w.answered(tool, args).await;
        let mut ids: Vec<String> = said[list].as_array().unwrap_or_else(|| panic!("{said}")).iter().filter_map(|one| one["id"].as_str()).filter(|id| ["gcp", "firebase"].contains(id)).map(str::to_owned).collect();
        ids.sort();
        ids
    }
    const TASK: &str = "list the projects in my Google Cloud account";
    for (name, told_features, both) in [("off", Some("-integration_code_sign_in"), false), ("stable", None, true)] {
        let mut w = World::open_with(&format!("integrations-proxy-told-{name}"), &features, Runs::Laptop, |hub, plugins, _| {
            with_shipped(plugins, "gcp");
            with_shipped(plugins, "firebase");
            hub.stop();
            hub.set_env("PILL_APP_VERSION", "1.0.0");
            if let Some(features) = told_features {
                hub.set_env("PILL_FEATURES", features);
            }
            hub.start_again();
        })
        .await;
        let all: &[&str] = if both { &["firebase", "gcp"] } else { &[] };
        assert_eq!(told(&mut w, "integration_catalog", json!({}), "integrations").await, all, "{name}");
        assert_eq!(told(&mut w, "integration_catalog", json!({ "query": "firebase" }), "integrations").await, if both { vec!["firebase"] } else { vec![] }, "{name}");
        assert_eq!(told(&mut w, "integration_suggest", json!({ "task": TASK }), "suggestions").await.contains(&"gcp".to_owned()), both, "{name}");
        // Connected already, before the hub stopped offering it: still told.
        let studio = w.studio_id.clone();
        w.client.done("integration.connect", json!({ "integration_id": "gcp", "default_node": studio }));
        assert_eq!(told(&mut w, "integration_catalog", json!({}), "integrations").await, if both { vec!["firebase", "gcp"] } else { vec!["gcp"] }, "{name}");
        assert!(told(&mut w, "integration_suggest", json!({ "task": TASK }), "suggestions").await.contains(&"gcp".to_owned()), "{name}");
    }
}

/// `itm_01MAFTE56ABRZE8T5AX5J95TVV`: Google Cloud's sign-in waits on the
/// studio for the code Google's page shows, Firebase's takes it in a second
/// step. Either way it is the owner's alone, checked here, handed once to
/// the machine and said back by nothing; and none of it is in any file the
/// hub keeps. A machine from before is said to be, before anything runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_ins_pasted_code_goes_once_to_its_machine_and_is_kept_nowhere() {
    const CODE: &str = "4/0AbCd-EfGh_zz9PluralZAlpha";
    let base = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE];
    let cmd = |w: &World, name: &'static str, args: Value| {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    let with_google = |hub: &mut HubProcess, plugins: &Path, _: &str| {
        with_shipped(plugins, "gcp");
        with_shipped(plugins, "firebase");
        hub.stop();
        hub.start_again();
    };
    {
        let mut old = World::open_with("integrations-proxy-paste-old", &base, Runs::Laptop, with_google).await;
        for id in ["gcp", "firebase"] {
            let studio = old.studio_id.clone();
            old.client.done("integration.connect", json!({ "integration_id": id, "default_node": studio }));
            let refused = cmd(&old, "integration.owner_step_start", json!({ "integration_id": id })).await.unwrap().unwrap_err();
            assert!(refused.to_string().contains("from before sign-ins finished with a code"), "{id}: {refused}");
        }
        assert!(tokio::time::timeout(Duration::from_millis(500), old.studio.until("an order", order_of)).await.is_err(), "nothing ran on the older machine");
    }

    let features: Vec<&str> = base.iter().copied().chain([INTEGRATION_OWNER_STEP_INPUT_FEATURE]).collect();
    let mut w = World::open_with("integrations-proxy-paste", &features, Runs::Laptop, with_google).await;
    let studio = w.studio_id.clone();
    for id in ["gcp", "firebase", "github"] {
        w.client.done("integration.connect", json!({ "integration_id": id, "default_node": studio }));
    }

    // Google Cloud: started with its input held open, then given its code.
    let asked = cmd(&w, "integration.owner_step_start", json!({ "integration_id": "gcp" }));
    let order = tokio::time::timeout(QUICK, w.studio.until("the start", order_of)).await.expect("the studio is asked");
    let IntegrationOp::OwnerStepStart { session_id, run, step: OwnerStep::Login, stdin_pipe: true, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["auth", "login", "--no-launch-browser", "--force"]));
    let session = session_id.clone();
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::OwnerStepStarted { session_id: session.clone() } })).await;
    asked.await.unwrap().unwrap();
    for bad in [json!(null), json!(""), json!("two words"), json!("--reauth"), json!(7), json!("x".repeat(4097))] {
        let refused = cmd(&w, "integration.owner_step_input", json!({ "session_id": session, "code": bad })).await.unwrap().unwrap_err();
        assert!(!refused.to_string().contains("two words"), "{refused}");
    }
    // An answer to a prompt is no code: this session asked for none.
    let refused = cmd(&w, "integration.owner_step_input", json!({ "session_id": session, "kind": "code", "value": CODE })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("paste the code") && !refused.to_string().contains(CODE), "{refused}");
    let refused = cmd(&w, "integration.owner_step_input", json!({ "session_id": "ostep_unknown", "code": CODE })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("not running") && !refused.to_string().contains(CODE), "{refused}");
    let asked = cmd(&w, "integration.owner_step_input", json!({ "session_id": session, "code": format!("  {CODE}\n") }));
    let order = w.studio_answers(IntegrationResult::OwnerStepInputAccepted { session_id: session.clone() }).await;
    let IntegrationOp::OwnerStepCode { session_id, code: input } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!((session_id, input.expose()), (&session, CODE), "trimmed, and nothing else of it changed");
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_owner_step_input_accepted", "session_id": session }));
    // The machine's own no (its code taken already) is the answer, never a retry.
    let asked = cmd(&w, "integration.owner_step_input", json!({ "session_id": session, "code": CODE }));
    w.studio_answers(IntegrationResult::Refused { reason: "that sign-in has its code already".into() }).await;
    assert!(asked.await.unwrap().unwrap_err().to_string().contains("its code already"));

    // A sign-in that waits for none is never sent one.
    let asked = cmd(&w, "integration.owner_step_start", json!({ "integration_id": "github" }));
    let order = tokio::time::timeout(QUICK, w.studio.until("the start", order_of)).await.expect("the studio is asked");
    let IntegrationOp::OwnerStepStart { session_id: plain, stdin_pipe: false, .. } = &order.op else { panic!("{:?}", order.op) };
    let plain = plain.clone();
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::OwnerStepStarted { session_id: plain.clone() } })).await;
    asked.await.unwrap().unwrap();
    let refused = cmd(&w, "integration.owner_step_input", json!({ "session_id": plain, "code": CODE })).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("takes no code"), "{refused}");

    // Asked for in one step, as a screen from before pasted codes asks: told
    // to update, and nothing is sent to the studio.
    for id in ["gcp", "firebase"] {
        let refused = cmd(&w, "integration.owner_step", json!({ "integration_id": id, "step": "login" })).await.unwrap().unwrap_err();
        assert!(refused.to_string().contains("Update Pill on this device, then try again."), "{id}: {refused}");
    }

    // A Google account is the one way in: a key's is no way of either's.
    for id in ["gcp", "firebase"] {
        let refused = cmd(&w, "integration.profile_add", json!({ "integration_id": id, "name": "Key", "slug": "key", "provider": "service_account", "capability_tier": "admin" })).await.unwrap().unwrap_err();
        assert!(refused.to_string().contains("not one of this integration's ways in"), "{id}: {refused}");
    }

    // Firebase: its second step, the placeholder left for the machine.
    let work = w.client.created("integration.profile_add", json!({ "integration_id": "firebase", "name": "Work", "slug": "work", "capability_tier": "admin" }));
    let step = |more: Value| {
        let mut args = json!({ "integration_id": "firebase", "profile_id": "work", "step": "login_complete" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    for (args, says) in [
        (step(json!({})), "paste the code"),
        (step(json!({ "code": "two words" })), "no spaces"),
        (step(json!({ "code": "--reauth" })), "starts with a dash"),
        (step(json!({ "code": CODE, "provider": "service_account" })), "under the profile's own way in"),
        (step(json!({ "code": CODE, "step": "login" })), "takes a `code`"),
        (step(json!({ "step": "login" })), "Update Pill on this device, then try again."),
        (json!({ "integration_id": "gcp", "step": "login_complete", "code": CODE }), "login_complete_args"),
    ] {
        let refused = cmd(&w, "integration.owner_step", args.clone()).await.unwrap().unwrap_err();
        assert!(refused.to_string().contains(says) && !refused.to_string().contains(CODE), "{args}: {refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(500), w.studio.until("an order", order_of)).await.is_err(), "refused before the studio is asked");
    let asked = cmd(&w, "integration.owner_step", step(json!({ "code": CODE })));
    let order = w.studio_runs("Success! Logged in\n").await;
    let IntegrationOp::OwnerStep { run, step: OwnerStep::LoginComplete, code: Some(code), .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!((run.argv.clone(), run.profile.as_str(), code.expose()), (words(&["login", "{code}"]), "work", CODE));
    let done = asked.await.unwrap().unwrap();
    assert_eq!((done["output"]["ok"].as_bool(), done.to_string().contains(CODE)), (Some(true), false), "{done}");

    // A thread neither starts one nor finishes one: the code is never for a
    // transcript.
    w.grant("firebase", "standard");
    for (tool, args) in [("integration_owner_step_start", json!({ "integration_id": "firebase", "profile_id": "work" })), ("integration_owner_step", json!({ "integration_id": "firebase", "profile_id": "work", "step": "login" })), ("integration_owner_step", json!({ "integration_id": "firebase", "profile_id": "work", "step": "login_complete", "code": CODE }))] {
        let refused = w.refused(tool, args).await;
        assert!(refused.contains("ask them to sign in from Settings") && !refused.contains(CODE), "{tool}: {refused}");
    }
    let _ = work;
    assert_eq!(files_holding(&w._scratch.dir, CODE), Vec::<PathBuf>::new(), "in no file the hub keeps");
}

/// `itm_01MAFTE56ABRZE8T5AX5J95TVV` (Review 1 P1-1): a Google account
/// carries all of its owner's own roles, so a Firebase profile kept at
/// read-only is held to its manifest's reads by Pill, whatever a place was
/// granted: no deploy or delete, no secret, no file written and no page
/// opened on the machine, each refused before the studio is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_only_firebase_account_runs_its_reads_alone() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE];
    let mut w = World::open_with("integrations-proxy-firebase-reads", &features, Runs::Laptop, |hub, plugins, _| {
        with_shipped(plugins, "firebase");
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "firebase", "default_node": studio }));
    let made = w.client.created("integration.profile_add", json!({ "integration_id": "firebase", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    w.hub.signed_in(&made);
    w.grant("firebase", "admin");
    // Each for its own reason: not one of the reads, or a flag held there.
    const UNLISTED: &str = "grant is read-only, and that is not one of";
    for (argv, says) in [
        (&["deploy"][..], UNLISTED),
        (&["deploy", "--only", "hosting", "--project", "demo"], UNLISTED),
        (&["firestore:delete", "--all-collections", "--force", "--project", "demo"], UNLISTED),
        (&["functions:delete", "hello", "--force"], UNLISTED),
        (&["auth:export", "users.json"], UNLISTED),
        (&["functions:secrets:access", "KEY"], UNLISTED),
        (&["functions:config:get"], UNLISTED),
        (&["appcheck:debugtokens:list", "--local"], UNLISTED),
        // Reads by name that first turn an API on for the project.
        (&["hosting:sites:list"], UNLISTED),
        (&["ext:list"], UNLISTED),
        // A flag first would hide the command from the list.
        (&["--project", "demo", "projects:list"], UNLISTED),
        (&["remoteconfig:get", "-o", "out.json"], "the flag `-o` is blocked"),
        (&["remoteconfig:get", "--output=out.json"], "the flag `--output` is blocked"),
        (&["apps:sdkconfig", "WEB", "--out", "config.js"], "the flag `--out` is blocked"),
        (&["functions:log", "--open"], "the flag `--open` is blocked"),
    ] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "firebase", "args": argv })).await;
        assert!(why.contains(says), "{argv:?}: {why}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(500), w.studio.until("an order", order_of)).await.is_err(), "refused before the studio is asked");
    for argv in [&["projects:list", "--json"][..], &["functions:list", "--project", "demo", "--json"], &["remoteconfig:get", "--project", "demo"]] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "firebase", "args": argv })).await;
        let order = w.studio_runs_for(&call, "[]\n").await;
        assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.argv == words(argv)), "{argv:?}: {:?}", order.op);
        assert_eq!(w.result(&call).await.error, None, "{argv:?} runs at read-only");
    }
}

/// `#20329` (`runtime.proxy_max_tier`): GitLab, opted in by its own
/// manifest, is reached from another machine at read-only alone. A thread
/// on the laptop with an admin grant to the studio's GitLab is refused
/// `api` (its token's own rotation among them), merges and CI variables,
/// in words that say why, before the studio is asked; a read-only command
/// is run there, contained; and the catalog says the level it runs at
/// from here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_from_elsewhere_runs_no_higher_than_the_manifests_proxy_max_tier() {
    let mut w = World::open("integrations-proxy-max-tier", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("gitlab", &studio, Some(("Work", "work")), "admin");
    for argv in [json!(["api", "user"]), json!(["api", "-X", "POST", "personal_access_tokens/self/rotate"]), json!(["mr", "merge", "7"]), json!(["variable", "list"]), json!(["ci", "status"])] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "gitlab", "args": argv })).await;
        assert!(why.contains("proxy_max_tier") && why.contains("read-only"), "{argv}: {why}");
    }
    // Held down to read-only, a call is given no `stdin` (GitLab's manifest
    // lets no read-only call pipe it), said with why it ran at read-only and
    // never what it held.
    for stdin in ["SECRETBODY", ""] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "gitlab", "args": ["mr", "list"], "stdin": stdin })).await;
        assert!(why.contains("takes no `stdin` at read-only") && why.contains("proxy_max_tier") && !why.contains("SECRETBODY"), "{stdin:?}: {why}");
    }
    let call = w.call(EXEC_TOOL, json!({ "integration": "gitlab", "args": ["mr", "list", "-R", "group/project"] })).await;
    let order = w.studio_runs("!7 Fix the proxy\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied, "contained on the studio");
    assert_eq!(run.argv, words(&["mr", "list", "-R", "group/project"]));
    assert_eq!(run.allowed_hosts, words(&["gitlab.com"]));
    assert_eq!(w.result(&call).await.error, None);
    // Said as it runs from here: read-only, the admin grant held down.
    let call = w.call("integration_catalog", json!({})).await;
    let listed: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let gitlab = listed["integrations"].as_array().unwrap().iter().find(|i| i["id"] == "gitlab").cloned().unwrap();
    assert_eq!(gitlab["usable"][0]["tier"], json!("read_only"), "{gitlab}");
    let _ = (&w.hub, &w.laptop_id);
}

/// INT-10 N1: a call that runs at read-only (its grant, or its profile's
/// own level) is given no `stdin` unless its manifest opts in
/// (`runtime.allow_read_only_stdin`): refused before any machine is asked,
/// an empty one too, never saying what it held; with none it runs, and the
/// order tells the node to refuse any again. A higher level, and a manifest
/// that opts in, pipe it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_only_call_takes_no_stdin_unless_its_manifest_opts_in() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_STDIN_FEATURE];
    let mut w = World::open_with("integrations-proxy-read-only-stdin", &features, Runs::Laptop, |hub, plugins, _studio| {
        levelled(plugins, "unpiped", &["read_only", "standard"], Some(json!([["pr", "list"]])));
        levelled(plugins, "piped", &["read_only", "standard"], Some(json!([["pr", "list"]])));
        let at = plugins.join("integrations").join("piped").join("pill-plugin.json");
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(&at).unwrap()).unwrap();
        manifest["runtime"]["allow_read_only_stdin"] = json!(true);
        std::fs::write(&at, manifest.to_string()).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    // Connected with a standard profile (these offer no admin, which
    // `World::connect`'s profile is), given to the place at `tier`.
    let connect = |w: &mut World, integration: &str, tier: &str| {
        w.client.done("integration.connect", json!({ "integration_id": integration, "default_node": studio }));
        let signed = w.client.created("integration.profile_add", json!({ "integration_id": integration, "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "standard" }));
        // Signed in, as a check that passed would (itm_01MA7KBN3MNKNZXSTJW38FBPSA).
        w.hub.signed_in(&signed);
        w.grant(integration, tier);
    };

    // Read-only, its manifest silent: no `stdin`, an empty one included.
    connect(&mut w, "unpiped", "read_only");
    for stdin in ["SECRETBODY", ""] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "unpiped", "args": ["pr", "list"], "stdin": stdin })).await;
        assert!(why.contains("takes no `stdin` at read-only") && why.contains("allow_read_only_stdin") && !why.contains("SECRETBODY"), "{stdin:?}: {why}");
        assert!(!why.contains("proxy_max_tier"), "no proxy hold to explain: {why}");
    }
    let call = w.call(EXEC_TOOL, json!({ "integration": "unpiped", "args": ["pr", "list"], "stdin": null })).await;
    let order = w.studio_runs_for(&call, "").await;
    let IntegrationOp::Exec { run, stdin, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.disallow_stdin && stdin.is_none(), "the node is told to refuse any: {:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);

    // Standard: piped whole, the node told nothing.
    w.grant("unpiped", "standard");
    let call = w.call(EXEC_TOOL, json!({ "integration": "unpiped", "profile": "work", "args": ["pr", "list"], "stdin": "{}" })).await;
    let order = w.studio_runs_for(&call, "").await;
    let IntegrationOp::Exec { run, stdin, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(!run.disallow_stdin && stdin.as_deref() == Some("{}"), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);

    // A read-only profile holds its calls to read-only whatever the grant.
    let viewer = w.client.created("integration.profile_add", json!({ "integration_id": "unpiped", "name": "Viewer", "slug": "viewer", "account_label": "octo", "capability_tier": "read_only" }));
    w.hub.signed_in(&viewer);
    w.grant("unpiped", "standard");
    let why = w.refused(EXEC_TOOL, json!({ "integration": "unpiped", "profile": "viewer", "args": ["pr", "list"], "stdin": "SECRETBODY" })).await;
    assert!(why.contains("takes no `stdin` at read-only") && !why.contains("SECRETBODY"), "{why}");
    let call = w.call(EXEC_TOOL, json!({ "integration": "unpiped", "profile": "viewer", "args": ["pr", "list"] })).await;
    let order = w.studio_runs_for(&call, "").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, stdin: None, .. } if run.disallow_stdin && run.profile == "viewer"), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);

    // Its manifest opts in: read-only pipes it.
    connect(&mut w, "piped", "read_only");
    let call = w.call(EXEC_TOOL, json!({ "integration": "piped", "args": ["pr", "list"], "stdin": "token=x" })).await;
    let order = w.studio_runs_for(&call, "").await;
    let IntegrationOp::Exec { run, stdin, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(!run.disallow_stdin && stdin.as_deref() == Some("token=x"), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);
    let _ = (&w.hub, &w.laptop_id);
}

/// itm_01MA4GA4HYNECNNGM1250FCF4P: a hosted MCP server (`remote_mcp`) is
/// called by the hub itself, never by the machine its connection names,
/// so the catalog offers it to a thread on another machine as its MCP
/// bridge lists it (`remote_ok`, its profile usable), and the thread may
/// ask for more of it; a machine's own CLI (Docker) is still never
/// offered there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hosted_mcp_server_is_offered_to_a_thread_on_any_machine() {
    let mut w = World::open("integrations-proxy-remote-mcp", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    // Kept on the studio, as an owner may have set it before: the thread
    // runs on the laptop.
    w.connect("better-stack", &studio, None, "standard");
    // Signed in on the hub: with no sign-in kept, it lends no tools and is
    // not said to be connected (`#68009`).
    let token: pill_hub::remote_mcp::RemoteMcpTokens = serde_json::from_value(json!({ "access_token": "bs-proxy-synthetic-token-0001", "token_type": "Bearer", "resource": "https://mcp.betterstack.com/" })).unwrap();
    let keys = std::sync::Arc::new(pill_hub::keys::Keys::open(&w.hub.data.join("keys.db"), &w.hub.data.join("local.key")).unwrap());
    pill_hub::remote_mcp::RemoteMcpTokenStore::new(keys).save(&pill_hub::remote_mcp::token_key("better-stack", None), &token, now_ms()).unwrap();
    let docker = w.client.created("integration.connect", json!({ "integration_id": "docker", "default_node": studio }));
    w.grant("docker", "standard");
    w.client.done("integration.update", json!({ "connection": docker, "proxy_allowed": false }));
    let mut said = Vec::new();
    for id in ["better-stack", "docker"] {
        let listed = w.answered("integration_catalog", json!({ "query": id })).await;
        assert_eq!(listed["integrations"][0]["id"], id, "{listed}");
        said.push(listed["integrations"][0].clone());
    }
    let of = |id: &str| said.iter().find(|i| i["id"] == id).cloned().unwrap();
    let better = of("better-stack");
    assert_eq!((better["connected"].clone(), better["remote_ok"].clone()), (json!(true), json!(true)), "{better}");
    assert_eq!(better["usable"], json!([{ "profile": "default", "tier": "standard" }]), "{better}");
    assert_eq!((of("docker")["remote_ok"].clone(), of("docker")["usable"].clone()), (json!(false), json!([])), "the studio's own, its owner's switch off: never offered here");
    // Asked for from here too: no grant is held to the studio.
    let call = w.call("integration_request_access", json!({ "integration": "better-stack", "tier": "admin", "reason": "Read the incident timeline" })).await;
    let asked = w.result(&call).await;
    assert_eq!(asked.error, None, "{}", asked.content);
    assert_eq!(w.answered("integration_request_access", json!({ "integration": "docker", "reason": "ps" })).await["asked"].as_bool(), Some(true), "the owner is asked to turn it back on");
    // Used through its MCP tools: `integration_exec` says so before any
    // machine is looked for (never that it runs only on the studio), and
    // a suggestion says the same.
    let why = w.refused(EXEC_TOOL, json!({ "integration": "better-stack", "args": ["monitors"] })).await;
    assert!(why.contains("is an MCP server") && why.contains("use it through its MCP tools") && !why.contains("only on the machine"), "{why}");
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "nothing is sent the studio");
    let call = w.call("integration_suggest", json!({ "task": "check the Better Stack heartbeats" })).await;
    let suggested: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let better = suggested["suggestions"].as_array().unwrap().iter().find(|s| s["id"] == "better-stack").cloned().unwrap_or_else(|| panic!("suggested: {suggested}"));
    assert_eq!(better["next"], json!("use it through its MCP tools"), "{better}");
    let _ = (&w.hub, &w.laptop_id);
}

/// An integration, what it runs at Read-only, and what it does not.
type ReadsAndWrites = (&'static str, &'static [&'static [&'static str]], &'static [&'static [&'static str]]);

/// `itm_01MAG52R4K8F0J2K36QKE5P7R6`: Azure, Vercel, AWS and Uber sign in as
/// the member, so nothing at the vendor holds a profile kept at Read-only.
/// The hub refuses what their lists leave out there, whatever was granted,
/// and a Read-only grant on a higher profile now runs the reads. The same
/// for Bitwarden, OpenBao and iMessage (`itm_01MAGMPQAF4YGT20F68XZFDRYD`),
/// and for Docker, Helm, WP-CLI and NotesMD, which sign in to nothing that
/// could hold them (`itm_01MAKFTZASDR5QAC7JQZCZE7GG`), and for Alibaba Cloud
/// and Resend, whose keys Pill cannot tell to be read-only, and marimo
/// (`itm_01MAVMSXF26QZS26984YNN1YES`).
#[test]
fn a_read_only_profile_signed_in_as_the_member_runs_reads_alone() {
    use pill_hub::integrations::plan_run_for_tier;
    use pill_proto::integrations_exec::tier_allows_offered;
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let catalog = Catalog::load(&plugins());
    let cases: [ReadsAndWrites; 14] = [
        ("azure", &[&["account", "show"], &["group", "list", "--output", "json"]], &[&["group", "delete", "--name", "rg", "--yes"], &["vm", "delete", "--ids", "x"], &["keyvault", "secret", "show", "--id", "x"], &["--output", "json", "group", "delete"]]),
        ("vercel", &[&["whoami"], &["ls", "--json"]], &[&["remove", "app", "--yes"], &["deploy", "--prod"], &["env", "ls"], &["api", "/v9/projects/x", "-X", "DELETE"], &[]]),
        ("aws", &[&["s3", "ls"], &["ec2", "describe-instances"]], &[&["ec2", "terminate-instances", "--instance-ids", "i-1"], &["s3", "rb", "s3://b", "--force"], &["secretsmanager", "get-secret-value", "--secret-id", "s"]]),
        ("uber", &[&["rides", "status", "--json"], &["trips", "list"]], &[&["rides", "request", "--confirm", "rq_1"], &["rides", "cancel", "--confirm", "rq_1"]]),
        ("bitwarden", &[&["status"], &["list", "folders"]], &[&["delete", "item", "i"], &["create", "item", "e30="], &["list", "items"], &["get", "password", "github.com"], &["export", "--raw"], &["send", "list"]]),
        ("openbao", &[&["status", "-format=json"], &["list", "secret/metadata/"]], &[&["kv", "list", "secret/"], &["kv", "list", "../../../../database/creds/r"], &["kv", "list", "-mount=../../../../database/creds/r"], &["kv", "scan", "../../../../database/creds/r"], &["kv", "scan", "-mount=../../../../database/creds/r", "x"], &["kv", "put", "secret/app", "a=b"], &["operator", "seal"], &["kv", "get", "secret/app"], &["token", "lookup"], &["print", "token"], &["kv", "metadata", "get", "-mount=secret", "../../data/app"]]),
        ("imessage", &[&["chats", "--json"], &["history", "--chat-id", "1"]], &[&["send", "--to", "+15555550100", "--text", "hi"]]),
        ("docker", &[&["version", "--format", "json"], &["ps", "--all"], &["logs", "box"]], &[&["rm", "-f", "box"], &["volume", "prune", "-f"], &["run", "--rm", "alpine"], &["inspect", "box"], &["history", "alpine"], &["top", "box", "eww"], &["events"], &["info"], &["compose", "ps"], &["cp", "box:/x", "."], &["-c", "remote", "ps"], &[]]),
        ("helm", &[&["list", "-A", "-o", "json"], &["history", "rel"], &["show", "chart", "b/n"]], &[&["uninstall", "rel"], &["upgrade", "rel", "c"], &["get", "values", "rel"], &["status", "rel"], &["template", "rel", "c"], &["lint", "c"], &["repo", "list"], &["env"], &["-n", "dev", "list"]]),
        ("wp-cli", &[&["core", "version", "--path=/srv/site"], &["post", "list", "--format=json"], &["plugin", "list"]], &[&["post", "delete", "1", "--force"], &["db", "reset", "--yes"], &["config", "get", "DB_PASSWORD"], &["option", "get", "k"], &["user", "list"], &["post", "meta", "list", "1"], &["--path=/srv/site", "post", "list"], &["@prod", "post", "list"]]),
        ("notesmd", &[&["list"], &["print", "Plan"], &["frontmatter", "Plan", "--print"]], &[&["delete", "Plan"], &["create", "Plan"], &["move", "Plan", "Old"], &["add-vault", "/v"], &["search"], &["--vault", "v", "list"]]),
        ("alibaba-cloud", &[&["sts", "GetCallerIdentity"], &["ecs", "DescribeInstances", "--region", "cn-hangzhou"], &["oss", "ls", "oss://b/"]], &[&["ecs", "DeleteInstance", "--InstanceId", "i-1"], &["ecs", "DescribeUserData", "--InstanceId", "i-1"], &["vpc", "DescribeCustomerGateways"], &["ram", "CreateAccessKey"], &["kms", "GetSecretValue"], &["cs", "GET", "/clusters"], &["oss", "rm", "oss://b", "-r", "-f"], &["oss", "sign", "oss://b/k"], &["ecs", "describe-instances"], &["--region:cn-hangzhou", "ecs", "DescribeInstances"], &[]]),
        ("resend", &[&["whoami", "--json"], &["emails", "list", "--json"], &["emails", "receiving", "get", "id"]], &[&["emails", "send"], &["emails", "share", "id"], &["broadcasts", "send", "id"], &["domains", "delete", "id", "--yes"], &["api-keys", "create", "--name", "x"], &["logs", "get", "id"], &["emails"], &["--json", "emails", "list"]]),
        ("marimo", &[&["check", "nb.py"], &["cache", "size"]], &[&["export", "html", "nb.py"], &["convert", "http://127.0.0.1/x.md"], &["env"], &["config", "show"], &["cache", "clean"], &["-y", "check", "nb.py"]]),
    ];
    for (id, reads, writes) in cases {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
        let runs = |granted, own, argv: &[&str]| tier_allows_offered(&entry.tier_rules(), &entry.offered_tiers(), granted, own, &words(argv));
        for own in [ReadOnly, Standard, Admin] {
            for read in reads {
                assert_eq!(runs(ReadOnly, own, read), Ok(()), "{id}: {read:?} on a {own:?} profile");
            }
            for write in writes {
                let why = runs(ReadOnly, own, write).unwrap_err();
                assert!(why.contains("read-only"), "{id}: {write:?} on a {own:?} profile: {why}");
            }
        }
        for write in writes {
            assert_eq!(runs(Standard, Standard, write), Ok(()), "{id}: {write:?} keeps its standard grant");
        }
    }
    let vercel = catalog.get("vercel").unwrap();
    assert!(plan_run_for_tier(vercel, "work", ReadOnly, &words(&["project", "inspect", "--yes"])).unwrap_err().contains("--yes"), "it would make a project");
    assert!(plan_run_for_tier(vercel, "work", Standard, &words(&["project", "inspect", "--yes"])).is_ok());
    let openbao = catalog.get("openbao").unwrap();
    for flag in ["-wrap-ttl=5m", "--header=x-vault-wrap-ttl=5m"] {
        let why = plan_run_for_tier(openbao, "work", ReadOnly, &words(&["list", flag, "secret/metadata"])).unwrap_err();
        assert!(why.contains(flag.split_once('=').unwrap().0), "it would mint a token: {why}");
    }
    for flag in ["-autocomplete-install", "--autocomplete-install", "-autocomplete-uninstall", "--autocomplete-uninstall"] {
        for granted in [ReadOnly, Standard, Admin] {
            let why = plan_run_for_tier(openbao, "work", granted, &words(&["status", flag])).unwrap_err();
            assert!(why.contains(flag), "it would edit the member's shell startup file at {granted:?}: {why}");
        }
    }
    // A listed read with a flag that writes, runs a program or prints a secret.
    for (id, argv, flag) in [
        ("docker", &["ps", "--no-trunc"][..], "--no-trunc"),
        ("docker", &["logs", "box", "--details"], "--details"),
        ("docker", &["system", "df", "-v"], "-v"),
        ("helm", &["list", "-v=9"], "-v"),
        ("helm", &["version", "--log-file=/tmp/x"], "--log-file"),
        ("helm", &["show", "chart", "r/x", "--insecure-skip-tls-verify"], "--insecure-skip-tls-verify"),
        ("helm", &["show", "chart", "oci://example.com/x", "--plain-http"], "--plain-http"),
        ("helm", &["show", "chart", "r/x", "--ca-file=/tmp/ca"], "--ca-file"),
        ("helm", &["show", "chart", "oci://example.com/x", "--ca-file", "/tmp/ca"], "--ca-file"),
        ("helm", &["show", "chart", "r/x", "--pass-credentials-all"], "--pass-credentials-all"),
        ("helm", &["show", "chart", "r/x", "--pass-credentials"], "--pass-credentials"),
        ("wp-cli", &["post", "list", "--fields=_stripe_key"], "--fields"),
        ("notesmd", &["frontmatter", "Plan", "--edit", "--key", "a", "--value", "b"], "--edit"),
        ("notesmd", &["fm", "Plan", "-dk", "a"], "-d"),
        ("alibaba-cloud", &["ecs", "DescribeRegions", "--endpoint:evil.example"], "--endpoint"),
        ("alibaba-cloud", &["ecs", "DescribeRegions", "-e", "evil.example"], "-e"),
        ("alibaba-cloud", &["ecs", "DescribeRegions", "--force", "--action", "DeleteInstance"], "--force"),
        ("alibaba-cloud", &["ecs", "DescribeRegions", "--header:Host=evil.example"], "--header"),
        ("alibaba-cloud", &["ecs", "DescribeRegions", "--ram-role-arn=acs:ram::1:role/x"], "--ram-role-arn"),
        ("alibaba-cloud", &["ecs", "DescribeRegions", "--dryrun"], "--dryrun"),
        ("alibaba-cloud", &["oss", "ls", "--loglevel=debug"], "--loglevel"),
        // The words of its own trigger, which so needs Standard.
        ("alibaba-cloud", &["ecs", "DescribeInstances", "--region", "cn-hangzhou", "--MaxResults", "100", "--pager", "path=Instances.Instance"], "--pager"),
        ("alibaba-cloud", &["ecs", "DescribeRegions", "--cli-input-json:in.json"], "--cli-input-json"),
        ("alibaba-cloud", &["ecs", "DescribeInstances", "--estimate-cost"], "--estimate-cost"),
        ("alibaba-cloud", &["oss", "ls", "oss://b", "--payer=requester"], "--payer"),
        ("resend", &["emails", "list", "-p", "other"], "-p"),
        ("marimo", &["check", "nb.py", "--fix"], "--fix"),
    ] {
        let entry = catalog.get(id).unwrap();
        let why = plan_run_for_tier(entry, "work", ReadOnly, &words(argv)).unwrap_err();
        assert!(why.contains(flag), "{id}: {argv:?} at Read-only: {why}");
        assert!(plan_run_for_tier(entry, "work", Standard, &words(argv)).is_ok(), "{id}: {argv:?} at Standard");
    }
    // OpenTofu edits the member's shell startup file for these, at any level.
    let tofu = catalog.get("opentofu").unwrap();
    for flag in ["-install-autocomplete", "--install-autocomplete", "-uninstall-autocomplete", "--uninstall-autocomplete"] {
        for granted in [Standard, Admin] {
            assert!(plan_run_for_tier(tofu, "work", granted, &words(&[flag])).unwrap_err().contains(flag), "{flag} at {granted:?}");
        }
    }
    // OpenTofu trims a word before it reads it, so white space around the
    // flag hides nothing.
    for argv in [&[" -install-autocomplete"][..], &["\t--install-autocomplete"], &["-install-autocomplete "], &["\u{a0}-install-autocomplete"], &["-chdir=.", " --install-autocomplete=true"], &[" -uninstall-autocomplete"]] {
        for granted in [Standard, Admin] {
            let why = plan_run_for_tier(tofu, "work", granted, &words(argv)).unwrap_err();
            assert!(why.contains("install-autocomplete"), "{argv:?} at {granted:?}: {why}");
        }
    }
    for argv in [&["-chdir=infra", "plan", "-out=tfplan"][..], &["version", "-json"]] {
        assert!(plan_run_for_tier(tofu, "work", Standard, &words(argv)).is_ok(), "{argv:?}");
    }
    // Refused at every level: what starts a program on the machine,
    // sends its cluster token elsewhere, or acts as another cluster user.
    for (id, argv, flag) in [
        ("wp-cli", &["post", "list", "--ssh=me@example.com", "--ssh-args=-oProxyCommand=x"][..], "--ssh-args"),
        ("helm", &["list", "--kube-apiserver", "https://evil.example"], "--kube-apiserver"),
        ("helm", &["list", "--kube-token=x"], "--kube-token"),
        ("helm", &["list", "--kube-ca-file=/tmp/ca"], "--kube-ca-file"),
        ("helm", &["list", "--kube-tls-server-name=x"], "--kube-tls-server-name"),
        ("helm", &["list", "--kube-insecure-skip-tls-verify"], "--kube-insecure-skip-tls-verify"),
        ("helm", &["list", "--kube-as-user=admin"], "--kube-as-user"),
        ("helm", &["list", "--kube-as-group", "system:masters"], "--kube-as-group"),
        ("resend", &["emails", "list", "--api-key=re_x"], "--api-key"),
        ("alibaba-cloud", &["oss", "ls", "-i", "LTAIx"], "-i"),
        ("alibaba-cloud", &["oss", "ls", "--skip-verify-cert"], "--skip-verify-cert"),
        ("alibaba-cloud", &["ecs", "DescribeRegions", "--auto-plugin-install:true"], "--auto-plugin-install"),
        ("alibaba-cloud", &["ecs", "DescribeRegions", "--auto-plugin-install-enable-pre=true"], "--auto-plugin-install-enable-pre"),
    ] {
        for granted in [ReadOnly, Standard, Admin] {
            let why = plan_run_for_tier(catalog.get(id).unwrap(), "work", granted, &words(argv)).unwrap_err();
            assert!(why.contains(flag), "{id}: {argv:?} at {granted:?}: {why}");
        }
    }
    // It has too little to run at Read-only, so it offers no such level: a
    // grant or a profile left there runs nothing, not even `version`.
    assert_eq!(tofu.offered_tiers(), vec![Standard, Admin]);
    for (granted, own) in [(ReadOnly, ReadOnly), (ReadOnly, Standard), (ReadOnly, Admin), (Standard, ReadOnly)] {
        for argv in [&["version"][..], &["destroy", "-auto-approve"], &["-chdir=infra", "state", "list"]] {
            assert!(tier_allows_offered(&tofu.tier_rules(), &tofu.offered_tiers(), granted, own, &words(argv)).unwrap_err().contains("below every level"), "{argv:?}: {granted:?} on {own:?}");
        }
    }
    assert_eq!(tier_allows_offered(&tofu.tier_rules(), &tofu.offered_tiers(), Standard, Standard, &words(&["-chdir=infra", "plan"])), Ok(()));
    // The same for Agent Browser, Playwright and Baku.
    let dropped: [(&str, &[CapabilityTier], &[&str]); 3] = [("agent-browser", &[Standard, Admin], &["open", "https://example.com"]), ("playwright", &[Standard], &["test", "--list"]), ("blender", &[Standard], &["--session", "pill-setup", "session.ping"])];
    for (id, offered, argv) in dropped {
        let entry = catalog.get(id).unwrap();
        assert_eq!(entry.offered_tiers(), offered, "{id}");
        for (granted, own) in [(ReadOnly, ReadOnly), (ReadOnly, Standard), (Standard, ReadOnly)] {
            for argv in [argv, &["--version"], &[]] {
                assert!(tier_allows_offered(&entry.tier_rules(), &entry.offered_tiers(), granted, own, &words(argv)).unwrap_err().contains("below every level"), "{id}: {argv:?}: {granted:?} on {own:?}");
            }
        }
        for tier in offered {
            assert_eq!(tier_allows_offered(&entry.tier_rules(), &entry.offered_tiers(), *tier, *tier, &words(argv)), Ok(()), "{id}: {argv:?} at {tier:?}");
            assert!(plan_run_for_tier(entry, "work", *tier, &words(argv)).is_ok(), "{id}: {argv:?} at {tier:?}");
        }
    }
    // `trace snapshot` serves a page and runs the blocked `cli`'s commands, so
    // no level runs it; its neighbours run.
    let playwright = catalog.get("playwright").unwrap();
    for argv in [&["trace", "snapshot", "1"][..], &["trace", "snapshot", "1", "--serve"]] {
        let why = plan_run_for_tier(playwright, "work", Standard, &words(argv)).unwrap_err();
        assert!(why.contains("trace snapshot"), "{argv:?}: {why}");
    }
    assert!(plan_run_for_tier(playwright, "work", Standard, &words(&["trace", "actions"])).is_ok());
    // vdirsyncer has nothing to run at Read-only, so it offers no such level.
    let vdirsyncer = catalog.get("vdirsyncer").unwrap();
    assert_eq!(vdirsyncer.offered_tiers(), vec![Standard]);
    for (granted, own) in [(ReadOnly, Standard), (Standard, ReadOnly)] {
        assert!(tier_allows_offered(&vdirsyncer.tier_rules(), &vdirsyncer.offered_tiers(), granted, own, &words(&["sync"])).unwrap_err().contains("below every level"), "{granted:?} on {own:?}");
    }
}

/// The same through the hub: an AWS profile its owner keeps at Read-only,
/// given to its place at Standard. A read reaches the machine that keeps
/// it; a write is refused before any machine is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_only_aws_profile_is_never_sent_a_write() {
    let mut w = World::open("integrations-proxy-aws-read-only", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "aws", "default_node": studio }));
    let work = w.client.created("integration.profile_add", json!({ "integration_id": "aws", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "read_only", "fields": { "access_key_id": "AKIAEXAMPLE" } }));
    w.hub.signed_in(&work);
    w.grant("aws", "standard");
    let read = ["ec2", "describe-instances", "--region", "eu-west-1"];
    let call = w.call(EXEC_TOOL, json!({ "integration": "aws", "args": read })).await;
    let order = w.studio_runs_for(&call, "{}").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.argv == words(&read)), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);
    for write in [&["ec2", "terminate-instances", "--instance-ids", "i-1"][..], &["s3", "rm", "s3://b/k"], &["iam", "delete-user", "--user-name", "u"], &["secretsmanager", "get-secret-value", "--secret-id", "s"]] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "aws", "args": write })).await;
        assert!(why.contains("read-only"), "{write:?}: {why}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "no write is sent the studio");
}

/// `itm_01MAGMPQAF4YGT20F68XZFDRYD`: the same for a Mac's Messages. Kept at
/// Read-only and given at Standard, or kept at Admin and given at Read-only,
/// its chats are read and `send` is refused before the Mac is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_only_imessage_profile_never_sends() {
    for (own, granted) in [("read_only", "standard"), ("admin", "read_only")] {
        let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
        let mut w = World::open_with(&format!("integrations-proxy-imessage-{granted}"), &features, Runs::Laptop, |hub, plugins, _| {
            let to = plugins.join("integrations").join("imessage");
            std::fs::create_dir_all(&to).unwrap();
            std::fs::copy(self::plugins().join("integrations/imessage/pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
            hub.stop();
            hub.start_again();
        })
        .await;
        let studio = w.studio_id.clone();
        w.client.done("integration.connect", json!({ "integration_id": "imessage", "default_node": studio }));
        let mac = w.client.created("integration.profile_add", json!({ "integration_id": "imessage", "name": "Mac", "slug": "mac", "account_label": "octo", "capability_tier": own }));
        w.hub.signed_in(&mac);
        w.grant("imessage", granted);
        let read = ["chats", "--limit", "5", "--json"];
        let call = w.call(EXEC_TOOL, json!({ "integration": "imessage", "args": read })).await;
        let order = w.studio_runs_for(&call, "{}").await;
        assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.argv == words(&read)), "{:?}", order.op);
        assert_eq!(w.result(&call).await.error, None);
        for send in [&["send", "--to", "+15555550100", "--text", "hi"][..], &["send", "--chat-id", "1", "--file", "a.png"]] {
            let why = w.refused(EXEC_TOOL, json!({ "integration": "imessage", "args": send })).await;
            assert!(why.contains("read-only"), "{own} given at {granted}: {send:?}: {why}");
        }
        assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "no message is sent the Mac");
    }
}

/// `#20329`: the hold is for calls from elsewhere alone. On the machine
/// that keeps GitLab a standard or admin grant keeps `api` and writes (the
/// rotations stay blocked at every level), a routine's gate there keeps
/// its grant while one on another machine is held to read-only, and its
/// triggers (`prs.opened`, `issues.created`) plan on their host as before.
#[test]
fn gitlabs_own_machine_keeps_its_grant_and_its_triggers() {
    use pill_hub::integrations::{plan_routine_poll, plan_trigger, proxy_granted, RoutineUse};
    use pill_proto::integrations_exec::tier_allows_offered;
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let catalog = Catalog::load(&plugins());
    let gitlab = catalog.get("gitlab").expect("gitlab is bundled");
    assert!(gitlab.proxy_allowed(), "on by default (#26009)");
    let (rules, offered) = (gitlab.tier_rules(), gitlab.offered_tiers());
    let runs = |granted: CapabilityTier, argv: &[&str]| tier_allows_offered(&rules, &offered, granted, Admin, &words(argv)).is_ok();
    for granted in [ReadOnly, Standard, Admin] {
        assert_eq!(proxy_granted(gitlab, granted, true), ReadOnly, "{granted:?} from elsewhere");
        assert_eq!(proxy_granted(gitlab, granted, false), granted, "{granted:?} on its own machine");
        assert!(runs(proxy_granted(gitlab, granted, true), &["mr", "list"]));
        assert!(!runs(proxy_granted(gitlab, granted, true), &["api", "user"]) && !runs(proxy_granted(gitlab, granted, true), &["mr", "merge", "7"]));
    }
    for granted in [Standard, Admin] {
        let local = proxy_granted(gitlab, granted, false);
        assert!(runs(local, &["api", "user"]) && runs(local, &["mr", "merge", "7"]), "{granted:?} keeps its grant on the host");
        for rotate in [&["token", "rotate", "--self"][..], &["token", "rot", "--self"]] {
            assert!(plan_run(gitlab, "work", &words(rotate)).unwrap_err().contains("blocked"), "{rotate:?}");
        }
    }
    // A routine's gate: on the host, as given; from another machine, held.
    let (studio, laptop) = (node(1), node(2));
    let used = |tier: CapabilityTier| RoutineUse { profile: None, access: EffectiveIntegrationAccess { capability_tier: tier, ..access("gitlab", Some(studio.clone())) }, owner_proxy: None };
    let poll = |argv: &[&str]| pill_proto::IntegrationPollSpec { integration_id: "gitlab".into(), profile_id: "default".into(), args: words(argv), tier: None };
    let (host, run) = plan_routine_poll(gitlab, &poll(&["api", "user"]), &used(Admin), &studio).unwrap();
    assert!(host == studio && !run.proxied);
    let why = plan_routine_poll(gitlab, &poll(&["api", "user"]), &used(Admin), &laptop).unwrap_err();
    assert!(why.contains("proxy_max_tier"), "{why}");
    let (host, run) = plan_routine_poll(gitlab, &poll(&["mr", "list"]), &used(Admin), &laptop).unwrap();
    assert!(host == studio && run.proxied);
    // Its triggers, on their host, at standard: as before.
    for id in ["prs.opened", "issues.created"] {
        let watch: pill_proto::IntegrationTriggerWatch = serde_json::from_value(json!({ "integration_id": "gitlab", "profile_id": "default", "trigger_id": id })).unwrap();
        let (host, planned) = plan_trigger(gitlab, &watch, &used(Standard), false, "epoch-1").unwrap_or_else(|why| panic!("{id}: {why}"));
        assert_eq!(host, studio, "{id}");
        assert_eq!(planned.run.argv.first().map(String::as_str), Some("api"), "{id}");
    }
    // `#20329` Review 1 P2-1: a profile signed in with the manifest's
    // read-only token (`read_api`), given to its place at read-only, still
    // plans both triggers: their pinned `api` polls are the manifest's own
    // words, never held to the read-only list a caller is.
    let bot: pill_proto::IntegrationProfileRow = serde_json::from_value(json!({
        "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F99", "integration_id": "gitlab", "name": "Bot", "slug": "bot", "provider": "token",
        "fields": { "host": "gitlab.com" }, "capability_tier": "read_only", "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0
    }))
    .unwrap();
    let read_only = RoutineUse { profile: Some(bot), access: EffectiveIntegrationAccess { capability_tier: ReadOnly, ..access("gitlab", Some(studio.clone())) }, owner_proxy: None };
    for id in ["prs.opened", "issues.created"] {
        let watch: pill_proto::IntegrationTriggerWatch = serde_json::from_value(json!({ "integration_id": "gitlab", "profile_id": "bot", "trigger_id": id })).unwrap();
        let (host, planned) = plan_trigger(gitlab, &watch, &read_only, false, "epoch-1").unwrap_or_else(|why| panic!("{id} at read-only: {why}"));
        assert_eq!(host, studio, "{id}");
        assert_eq!((planned.run.profile.as_str(), planned.run.argv.first().map(String::as_str)), ("bot", Some("api")), "{id}");
    }
    // A caller's own `api` at that read-only grant is still refused.
    assert!(tier_allows_offered(&rules, &offered, ReadOnly, ReadOnly, &words(&["api", "user"])).is_err());
}

/// First-Class Stripe Link UX, with built-in routing removed
/// (ask_01MAEVZ66A72XBWT3GDZJCTFD4): a thread with two Link accounts names
/// the one it pays from (which one belongs in its project's wiki and rules),
/// and the hub never adds a card the caller did not name; a request waiting
/// on approval is kept as one outward action and one Inbox ask, which
/// settles by itself once the outbound check finds it approved; no routing
/// tool is offered; and the owner's wallet is rebuilt field by field, never
/// a card's number.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stripe_link_names_its_account_follows_a_spend_request_and_shows_the_owners_wallet() {
    let mut w = World::open("integrations-proxy-link-ux", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "stripe-link", "default_node": studio }));
    let personal = w.client.created("integration.profile_add", json!({ "integration_id": "stripe-link", "name": "Personal", "slug": "personal", "provider": "payments", "capability_tier": "admin" }));
    w.hub.signed_in(&personal);
    let business = w.client.created("integration.profile_add", json!({ "integration_id": "stripe-link", "name": "Business", "slug": "business", "provider": "payments", "capability_tier": "admin" }));
    w.hub.signed_in(&business);
    w.grant("stripe-link", "standard");

    // The catalog says no route, and no routing tool is offered.
    let call = w.call("integration_catalog", json!({ "query": "stripe" })).await;
    let listed = w.result(&call).await;
    assert!(!listed.content.contains("\"routed\""), "{}", listed.content);
    for gone in ["integration_routing_get", "integration_routing_set"] {
        let refused = w.refused(gone, json!({ "integration": "stripe-link" })).await;
        assert!(!refused.is_empty(), "`{gone}` is no tool");
    }

    // A payment naming no account, of two: the thread is asked to name one.
    let create = ["spend-request", "create", "--merchant-name", "Example Shop", "--merchant-url", "https://shop.example.com", "--amount", "2500", "--currency", "usd", "--context", "Order 42", "--format", "json"];
    let refused = w.refused(EXEC_TOOL, json!({ "integration": "stripe-link", "args": create })).await;
    assert!(refused.contains("name one of stripe-link's profiles") && refused.contains("personal") && refused.contains("business"), "{refused}");

    // Named, with its own card: run as that account, the card as given.
    let mut with_card: Vec<&str> = create.to_vec();
    with_card.extend(["--payment-method-id", "csmrpd_123"]);
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "profile": "personal", "args": with_card })).await;
    let printed = json!([{ "id": "lsrq_001", "status": "pending_approval", "merchant_name": "Example Shop", "amount": 2500, "currency": "usd", "approval_url": "https://app.link.com/approve/lsrq_001", "payment_method_id": "csmrpd_123", "context": "Order 42" }]).to_string();
    let order = w.studio_runs_for(&call, &printed).await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.profile, "personal", "the named account");
    assert_eq!(run.argv.iter().filter(|a| *a == "--payment-method-id").count(), 1, "the caller's card alone: {:?}", run.argv);
    let ran: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!(ran["pill_auto_resume"].as_bool(), Some(true), "{ran}");
    assert!(ran.get("routed_payment_method_id").is_none() && ran.get("routed_from").is_none(), "{ran}");
    let ask = ran["pill_ask_id"].as_str().expect("an Inbox ask").to_owned();
    assert!(ran["pill_outward_id"].as_str().is_some(), "{ran}");
    let row = w.client.get("row", json!({ "kind": "ask", "id": ask }))["row"].clone();
    let part = row["parts"][0]["spec"].clone();
    assert_eq!((part["kind"].as_str(), part["spend_request_id"].as_str(), part["approval_url"].as_str(), part["profile"].as_str()), (Some("spend"), Some("lsrq_001"), Some("https://app.link.com/approve/lsrq_001"), Some("Personal")), "{row}");
    assert_eq!(row["state"], "open");

    // The outbound check: at the read-only level, never a card; approved,
    // the ask is answered through the provider.
    let order = tokio::time::timeout(QUICK, w.studio.until("the check", order_of)).await.expect("the hub checks");
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["spend-request", "retrieve", "lsrq_001", "--format", "json"]));
    assert!(run.blocked_flags.iter().any(|rule| rule.flag == "--include"), "never a card: {:?}", run.blocked_flags);
    let approved = IntegrationRunOutput { exit_code: Some(0), stdout: json!([{ "id": "lsrq_001", "status": "approved", "amount": 2500, "currency": "usd" }]).to_string(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 9, live_view_url: None };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(approved) })).await;
    let id = ask.clone();
    let client = &mut w.client;
    wait("the ask settled", QUICK, || {
        let row = client.get("row", json!({ "kind": "ask", "id": id }))["row"].clone();
        (row["state"] == "answered").then_some(row)
    });
    let row = w.client.get("row", json!({ "kind": "ask", "id": ask }))["row"].clone();
    assert_eq!((row["parts"][0]["answer"]["value"]["kind"].as_str(), row["parts"][0]["answer"]["through"].as_str()), (Some("yes"), Some("payment_provider")), "{row}");

    // A call naming the other account is never given a card.
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "profile": "business", "args": ["mpp", "pay", "https://api.example.com/paid", "--context", "x", "--format", "json"] })).await;
    let order = w.studio_runs_for(&call, "{}\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.profile, "business");
    assert!(!run.argv.iter().any(|a| a == "--payment-method-id"), "{:?}", run.argv);
    assert!(w.result(&call).await.error.is_none());

    // A payment call with a flag first, `=` or not, runs nothing: every
    // level has a list, read at the caller's first word, and a
    // `--format=json` there may take the next words as its values
    // (`itm_01MA6QHKP3F6RWJ1N98G6AJCJV`).
    for lead in [json!(["--format=json", "spend-request", "create", "--amount", "100", "--currency", "usd"]), json!(["--format", "json", "spend-request", "create", "--amount", "100", "--currency", "usd"])] {
        let refused = w.refused(EXEC_TOOL, json!({ "integration": "stripe-link", "profile": "personal", "args": lead })).await;
        assert!(refused.contains("the subcommand must come first, with no leading flags"), "{refused}");
    }
    // Its flag after the subcommand: followed (its outward action), and
    // never given a card it did not name.
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "profile": "personal", "args": ["spend-request", "create", "--format=json", "--amount", "100", "--currency", "usd", "--merchant-name", "Kiosk"] })).await;
    let order = w.studio_runs_for(&call, &json!([{ "id": "lsrq_002", "status": "created", "amount": 100, "currency": "usd", "merchant_name": "Kiosk" }]).to_string()).await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(!run.argv.iter().any(|a| a == "--payment-method-id"), "{:?}", run.argv);
    let ran: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert!(ran["pill_outward_id"].as_str().is_some(), "followed: {ran}");
    assert!(ran.get("pill_auto_resume").is_none() && ran.get("pill_ask_id").is_none(), "no ask, nothing to wait on: {ran}");
    // A caller's own card in camelCase is its own: never a second one.
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "profile": "personal", "args": ["spend-request", "create", "--amount", "100", "--currency", "usd", "--paymentMethodId", "csmrpd_mine"] })).await;
    let order = w.studio_runs_for(&call, &json!([{ "id": "lsrq_003", "status": "created", "amount": 100, "currency": "usd" }]).to_string()).await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(!run.argv.iter().any(|a| a == "--payment-method-id" || a == "csmrpd_123"), "{:?}", run.argv);
    assert!(w.result(&call).await.error.is_none());

    // A thread never names a provider's request on its own spend ask, and a
    // spend ask of its own is never settled by the provider's status.
    let forged = json!({
        "title": "Approve 5000.00 USD to X",
        "context": "A purchase for the project's domain renewal; approving lets the thread pay X for it, denying stops it.",
        "parts": [{ "kind": "spend", "vendor": "X", "item": "Domain", "amount": 500000, "currency": "USD", "how_often": "once", "spend_request_id": "lsrq_004", "integration_id": "stripe-link" }],
        "blocking": false,
    });
    let refused = w.refused("ask_raise", forged.clone()).await;
    assert!(refused.contains("hub's alone"), "{refused}");
    let mut plain = forged.clone();
    plain["parts"][0].as_object_mut().unwrap().retain(|k, _| !matches!(k.as_str(), "spend_request_id" | "integration_id"));
    let call = w.call("ask_raise", plain).await;
    let raised = w.result(&call).await;
    assert!(raised.error.is_none(), "{raised:?}");
    let mine_id = raised.content.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).find(|w| w.starts_with("ask_") && w.len() == 30).expect("the ask's id in its answer").to_owned();
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "profile": "personal", "args": ["spend-request", "retrieve", "lsrq_004", "--format", "json"] })).await;
    w.studio_runs_for(&call, &json!([{ "id": "lsrq_004", "status": "approved", "amount": 500000, "currency": "usd", "merchant_name": "X" }]).to_string()).await;
    let ran: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert!(ran.get("pill_ask_id").is_none(), "the thread's own ask is never the provider's to settle: {ran}");
    let mine = w.client.get("row", json!({ "kind": "ask", "id": mine_id }))["row"].clone();
    assert_eq!(mine["state"], "open", "{mine}");

    // The owner's wallet: each account read on its machine, rebuilt.
    let mut client = w.hub.client();
    let read = tokio::task::spawn_blocking(move || client.try_get("read", json!({ "name": "integration.wallet_list", "args": { "integration_id": "stripe-link" } })));
    let listed = json!([{ "id": "csmrpd_123", "type": "card", "card": { "brand": "visa", "last4": "4242", "exp_month": 4, "exp_year": 2028, "number": "4242424242424242", "cvc": "123" }, "nickname": "Travel", "is_default": true }]).to_string();
    for _ in 0..2 {
        let order = w.studio_runs(&listed).await;
        let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
        assert_eq!(run.argv, words(&["payment-methods", "list", "--format", "json"]));
    }
    let wallet = read.await.unwrap().expect("the owner reads the wallet");
    let text = wallet.to_string();
    assert!(!text.contains("4242424242424242") && !text.contains("\"cvc\""), "{text}");
    let profiles = wallet["profiles"].as_array().cloned().unwrap_or_default();
    assert_eq!(profiles.len(), 2, "{wallet}");
    assert_eq!(profiles[0]["payment_methods"][0]["last4"], "4242", "{wallet}");
    assert_eq!(profiles[0]["status"], "ok");
    let _ = business;
}

/// Step 4b P2-A: a member's no in Inbox on a Link spend ask cancels the
/// request at Link (as the owner, at the standard level) and marks its
/// outward action cancelled from the answer itself, even once no watch
/// follows it (its lapse passed, so its watch ended at its first look, as
/// one does 15 minutes on or across a hub restart). A later retrieve of
/// that request raises no ask, starts no watch and says nothing to wait
/// on; Link still holding it open, it is cancelled there again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_no_in_inbox_cancels_at_link_with_no_watch_and_nothing_follows_it() {
    let mut w = World::open("integrations-proxy-link-deny", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "stripe-link", "default_node": studio }));
    let signed = w.client.created("integration.profile_add", json!({ "integration_id": "stripe-link", "name": "Personal", "slug": "personal", "provider": "payments", "capability_tier": "admin" }));
    w.hub.signed_in(&signed);
    w.grant("stripe-link", "standard");

    // A request waiting on approval whose lapse already passed: its watch
    // ends at its first look, before any check.
    let lapsed = now_ms() - 60_000;
    let pending = json!([{ "id": "lsrq_010", "status": "pending_approval", "merchant_name": "Example Shop", "amount": 2500, "currency": "usd", "approval_url": "https://app.link.com/approve/lsrq_010", "expires_at": lapsed }]).to_string();
    let create = ["spend-request", "create", "--merchant-name", "Example Shop", "--amount", "2500", "--currency", "usd", "--context", "Order 42", "--format", "json"];
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "profile": "personal", "args": create })).await;
    w.studio_runs_for(&call, &pending).await;
    let ran: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let ask = ran["pill_ask_id"].as_str().expect("an Inbox ask").to_owned();
    let outward = ran["pill_outward_id"].as_str().expect("an outward action").to_owned();
    assert!(tokio::time::timeout(Duration::from_secs(7), w.studio.until("a check after the watch ended", order_of)).await.is_err(), "the watch ended unasked: nobody follows the request now");

    // The member says no in Inbox: cancelled at Link, as the owner.
    w.client.done("ask.answer", json!({ "ask": ask, "part": "spend", "value": { "kind": "no" }, "through": "the app" }));
    let order = w.studio_runs(&json!([{ "id": "lsrq_010", "status": "canceled" }]).to_string()).await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["spend-request", "cancel", "lsrq_010", "--format", "json"]));
    assert_eq!(run.profile, "personal", "the account it was made with");
    let id = outward.clone();
    let client = &mut w.client;
    let row = wait("the action cancelled", QUICK, || {
        let row = client.get("row", json!({ "kind": "outward_action", "id": id }))["row"].clone();
        (row["status"] == "cancelled").then_some(row)
    });
    assert!(row["summary"].as_str().is_some_and(|s| s.contains("cancelled at Link")), "{row}");

    // The thread retrieves it again, Link still holding it open: no ask,
    // no watch, nothing to wait on; cancelled there again, still marked.
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "profile": "personal", "args": ["spend-request", "retrieve", "lsrq_010", "--format", "json"] })).await;
    let still = json!([{ "id": "lsrq_010", "status": "pending_approval", "merchant_name": "Example Shop", "amount": 2500, "currency": "usd", "approval_url": "https://app.link.com/approve/lsrq_010" }]).to_string();
    w.studio_runs_for(&call, &still).await;
    let ran: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert!(ran.get("pill_ask_id").is_none() && ran.get("pill_auto_resume").is_none(), "nothing to wait on: {ran}");
    assert_eq!(ran["pill_outward_id"].as_str(), Some(outward.as_str()), "{ran}");
    let order = w.studio_runs(&json!([{ "id": "lsrq_010", "status": "canceled" }]).to_string()).await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["spend-request", "cancel", "lsrq_010", "--format", "json"]), "cancelled again, never checked");
    assert!(tokio::time::timeout(Duration::from_secs(7), w.studio.until("a check of a denied request", order_of)).await.is_err(), "no watch follows a denied request");
    let asks = w.client.get("rows", json!({ "kind": "ask" }));
    let named: Vec<&Value> = asks.as_array().unwrap().iter().filter(|a| a.to_string().contains("lsrq_010")).collect();
    assert_eq!(named.len(), 1, "never asked again: {asks}");
    let row = w.client.get("row", json!({ "kind": "outward_action", "id": outward }))["row"].clone();
    assert_eq!(row["status"], "cancelled", "{row}");
}

/// MCP tool parity Wave 1, Step 4 (P1-1): a thread's ask to keep a
/// profile's secret never carries the value. Asked of the member, what he
/// pastes is staged under a name unique to that ask that the hub keeps for
/// itself: never listed to a thread, never a `secret_ref` a thread may
/// name. His yes sends it to the profile's machine alone and drops it; a no
/// drops it as well; an answer in words is never taken for a secret, and
/// nothing is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_profile_secret_is_staged_for_its_ask_alone_and_dropped_when_it_ends() {
    const SECRET: &str = "wJalrXUtnFEMI-K7MDENG-bPxRfiCYSTAGEDKEY";
    let mut w = World::open("integrations-proxy-tp1-staged", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "aws", "default_node": studio }));
    let signed = w.client.created("integration.profile_add", json!({ "integration_id": "aws", "name": "Work", "slug": "work", "fields": { "access_key_id": "AKIAEXAMPLE" } }));
    w.hub.signed_in(&signed);
    let staged_names = |w: &mut World| -> Vec<String> {
        let listed = w.client.get("read", json!({ "name": "secrets.list", "args": {} }));
        listed["secrets"].as_array().unwrap().iter().filter_map(|s| s["name"].as_str()).filter(|n| n.starts_with(pill_proto::INTEGRATION_SETUP_SECRET_PREFIX)).map(str::to_owned).collect()
    };

    // A value is refused outright, never dropped unsaid.
    let refused = w.refused("integration_profile_secret_set", json!({ "integration_id": "aws", "profile_id": "work", "field": "secret_access_key", "secrets": { "secret_access_key": SECRET } })).await;
    assert!(refused.contains("never sends a secret's value"), "{refused}");

    // Asked of the member: the ask's own secret part names a staged secret.
    let call = w.call("integration_profile_secret_set", json!({ "integration_id": "aws", "profile_id": "work", "field": "secret_access_key" })).await;
    let raised: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let ask = raised["output"]["ask"].clone();
    let part_of = |ask: &Value, kind: &str| ask["parts"].as_array().unwrap().iter().find(|p| p["spec"]["kind"] == kind || p["kind"] == kind).map(|p| p["id"].as_str().unwrap().to_owned()).unwrap_or_else(|| panic!("no {kind} part: {ask}"));
    let (secret_part, change_part) = (part_of(&ask, "secret"), part_of(&ask, "change"));
    let name = ask["parts"].as_array().unwrap().iter().find_map(|p| p["spec"]["name"].as_str().or(p["name"].as_str())).unwrap().to_owned();
    assert!(name.starts_with(pill_proto::INTEGRATION_SETUP_SECRET_PREFIX), "{name}");

    // He pastes it: kept for the ask alone. No thread is told of it, names
    // it as its `secret_ref`, or reads it into a job.
    w.client.done("ask.answer", json!({ "ask": ask["id"], "part": secret_part, "value": { "kind": "given", "secret": SECRET } }));
    assert_eq!(staged_names(&mut w), vec![name.clone()], "kept while the ask waits");
    let call = w.call("secrets_list", json!({})).await;
    assert!(!w.result(&call).await.content.contains(&name), "never listed to a thread");
    let refused = w.refused("integration_profile_secret_set", json!({ "integration_id": "aws", "profile_id": "work", "field": "secret_access_key", "secret_ref": name })).await;
    assert!(refused.contains("no secret this thread may name"), "{refused}");
    // Review 2 (R2-P2-1): nor named by what reads a credential from the
    // keys by its name: an account's credential, or a connection's.
    let refused = w.refused("account_add", json!({ "name": "Staged", "provider": "openai", "kind": "key", "format": "openai", "address": "https://api.openai.com/v1", "credential": name })).await;
    // Refused as any key the thread does not reach is (#34851 P2-2).
    assert!(refused.contains("names no kept secret this thread reaches") && !refused.contains(SECRET), "{refused}");
    let refused = w.refused("connection_make", json!({ "name": "Staged reader", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "a-tool" }, "credential": name })).await;
    assert!(refused.contains("keeps for itself") && !refused.contains(SECRET), "{refused}");
    assert_eq!(staged_names(&mut w), vec![name.clone()], "still the ask's alone");

    // His no: nothing sent, and the staged secret is dropped.
    w.client.done("ask.answer", json!({ "ask": ask["id"], "part": change_part, "value": { "kind": "no" } }));
    assert!(staged_names(&mut w).is_empty(), "dropped on his no");

    // Asked again: his paste and yes send it to the studio alone, by
    // variable, and drop it.
    let call = w.call("integration_profile_secret_set", json!({ "integration_id": "aws", "profile_id": "work", "field": "secret_access_key" })).await;
    let raised: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let ask = raised["output"]["ask"].clone();
    let (secret_part, change_part) = (part_of(&ask, "secret"), part_of(&ask, "change"));
    w.client.done("ask.answer", json!({ "ask": ask["id"], "part": secret_part, "value": { "kind": "given", "secret": SECRET } }));
    let mut client = w.hub.client();
    let yes = json!({ "ask": ask["id"], "part": change_part, "value": { "kind": "yes" } });
    let answered = tokio::task::spawn_blocking(move || client.cmd("ask.answer", yes));
    let order = w.studio_answers(IntegrationResult::SecretsSaved { saved: vec!["AWS_SECRET_ACCESS_KEY".into()] }).await;
    let IntegrationOp::ProfileSecretSet { secrets, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(secrets.0.get("AWS_SECRET_ACCESS_KEY").map(String::as_str), Some(SECRET));
    answered.await.unwrap().unwrap();
    assert!(staged_names(&mut w).is_empty(), "dropped once sent");

    // Answered in words: never taken for a secret, nothing sent.
    let call = w.call("integration_profile_secret_set", json!({ "integration_id": "aws", "profile_id": "work", "field": "secret_access_key" })).await;
    let raised: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let ask = raised["output"]["ask"].clone();
    let (secret_part, change_part) = (part_of(&ask, "secret"), part_of(&ask, "change"));
    let _ = w.client.cmd("ask.answer", json!({ "ask": ask["id"], "part": secret_part, "value": { "kind": "text", "text": "it is in the shared vault" } }));
    let refused = w.client.cmd("ask.answer", json!({ "ask": ask["id"], "part": change_part, "value": { "kind": "yes" } })).unwrap_err();
    assert!(refused.to_string().contains("No secret was given"), "{refused}");
    assert!(staged_names(&mut w).is_empty());

    // Withdrawn while its pasted secret is kept: dropped at once, as the
    // withdrawal is answered, with no wait.
    let call = w.call("integration_profile_secret_set", json!({ "integration_id": "aws", "profile_id": "work", "field": "secret_access_key" })).await;
    let raised: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    let ask = raised["output"]["ask"].clone();
    let secret_part = part_of(&ask, "secret");
    w.client.done("ask.answer", json!({ "ask": ask["id"], "part": secret_part, "value": { "kind": "given", "secret": SECRET } }));
    assert_eq!(staged_names(&mut w).len(), 1, "kept while the ask waits");
    w.client.done("ask.withdraw", json!({ "ask": ask["id"] }));
    assert!(staged_names(&mut w).is_empty(), "kept after its withdrawal");
}

/// MCP tool parity Wave 1, Review 2 (R2-P2-2): a profile moved from a Git
/// account is held to that account's reach as it was
/// (`git_config.legacy_reach`) by a thread's setup tools and asks too, as
/// `record.rows` holds it: one reaching a sealed project alone is, to a
/// thread outside it, told as a profile that is not there, word for word,
/// before its machine is weighed. The member reads it whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_moved_profile_past_a_threads_reach_is_no_profile_to_its_setup_tools() {
    let mut w = World::open("integrations-proxy-tp1-moved-reach", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    let sealed = w.client.created("project.create", json!({ "name": "Client A" }));
    let compartment = w.client.created("compartment.create", json!({ "name": "Client A work", "sealed": true }));
    w.client.done("project.set_compartment", json!({ "project": sealed, "compartment": compartment }));
    // Added on the Git screen, it moves at once; then it reaches the
    // sealed project alone.
    let account = w.client.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "vault-bot", "sign_in": { "kind": "cli", "node": studio } }));
    w.client.done(
        "reach.set",
        json!({ "target": { "kind": "git_account", "git_account": account }, "reach": { "projects": { "kind": "only", "projects": [sealed] }, "threads": { "kind": "none" }, "lines": [], "except": [] } }),
    );
    let rows = w.client.get("read", json!({ "name": "record.rows", "args": { "collection": "integration_profiles" } }));
    let listed = rows.get("rows").cloned().unwrap_or(rows.clone());
    let moved = listed.as_array().unwrap().iter().find(|row| row["integration_id"] == "github").unwrap_or_else(|| panic!("moved: {rows}")).clone();
    let (slug, id) = (moved["slug"].as_str().unwrap().to_owned(), moved["id"].as_str().unwrap().to_owned());
    assert_eq!(moved["git_config"]["legacy_reach"]["projects"]["projects"], json!([sealed]), "{moved}");

    // Every setup tool and ask, by its slug or its id, is told what a
    // profile that is not there is told.
    let calls = |profile: &str| {
        [
            ("integration_profile_test", json!({ "integration_id": "github", "profile_id": profile })),
            ("integration_owner_step", json!({ "integration_id": "github", "profile_id": profile, "step": "check" })),
            ("integration_owner_step_start", json!({ "integration_id": "github", "profile_id": profile, "step": "login" })),
            ("integration_profile_secrets_status", json!({ "integration_id": "github", "profile_id": profile })),
            ("integration_profile_secret_set", json!({ "integration_id": "github", "profile_id": profile, "field": "token" })),
            ("integration_profile_secret_clear", json!({ "integration_id": "github", "profile_id": profile, "keys": ["GH_TOKEN"] })),
            // TP-4 Extra Round 1 (P2-B): a hosted server's sign-in started
            // for the owner, the same answer word for word.
            ("integration_remote_mcp_oauth_start", json!({ "integration_id": "github", "profile_id": profile, "callback_origin": "https://hub.tail" })),
        ]
    };
    for (tool, args) in calls("nobody-here") {
        let absent = w.refused(tool, args).await;
        assert!(absent.contains("no profile") && absent.contains("nobody-here"), "{tool}: {absent}");
        for named in [slug.as_str(), id.as_str()] {
            let args = calls(named).into_iter().find(|(t, _)| *t == tool).unwrap().1;
            let hidden = w.refused(tool, args).await;
            assert_eq!(hidden.replace(named, "nobody-here"), absent, "{tool} by {named}: told apart from one not there");
            assert!(!hidden.contains(studio.as_str()) && !hidden.contains("another machine"), "{tool}: {hidden}");
        }
    }
    // Nothing was asked of the member.
    let asks = w.client.get("read", json!({ "name": "record.rows", "args": { "collection": "asks" } }));
    assert!(!asks.to_string().contains("integration.profile_secret"), "{asks}");
}

/// Contabo connected on `host` with one profile, `work`, at its one level.
fn contabo_connected(w: &mut World, host: &str) {
    w.client.done("integration.connect", json!({ "integration_id": "contabo", "default_node": host }));
    let signed = w.client.created("integration.profile_add", json!({ "integration_id": "contabo", "name": "Work", "slug": "work", "capability_tier": "standard" }));
    w.hub.signed_in(&signed);
    w.grant("contabo", "standard");
}

/// Wave AMN-1b: Contabo's credentials reach `cntb` through a config file
/// the machine that keeps them writes for each run. A machine that says
/// `runtime_v3` but not `integration_secret_config_file` is never sent a
/// run of it (it would drop the file, and `cntb` would read its owner's
/// own `~/.cntb.yaml`); one that says it is sent the file by names alone,
/// on an agent's call and on the owner's check alike, and no call passes
/// `--config`. One that writes the file but does not say
/// `integration_isolate_home` is never sent one either: on a Mac it would
/// run `cntb` in its owner's own home.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn contabos_config_file_goes_only_to_a_machine_that_writes_it_and_by_names_alone() {
    let older = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE];
    let mut old = World::open("integrations-proxy-contabo-old", &older, Runs::Laptop).await;
    let studio = old.studio_id.clone();
    contabo_connected(&mut old, &studio);
    let refused = old.refused(EXEC_TOOL, json!({ "integration": "contabo", "profile": "work", "args": ["get", "instances", "-o", "json"] })).await;
    assert!(refused.contains("update this machine's pill.dev") && refused.contains("private config files"), "{refused}");
    let mut client = old.hub.client();
    let refused = tokio::task::spawn_blocking(move || client.cmd("integration.owner_step", json!({ "integration_id": "contabo", "profile_id": "work", "step": "probe" }))).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("update this machine's pill.dev"), "{refused}");
    assert!(tokio::time::timeout(Duration::from_millis(500), old.studio.until("an order", order_of)).await.is_err(), "nothing was sent to the older machine");
    drop(old);

    let mut features = older.to_vec();
    features.push(INTEGRATION_SECRET_CONFIG_FILE_FEATURE);
    let mut homeless = World::open("integrations-proxy-contabo-home", &features, Runs::Laptop).await;
    let studio = homeless.studio_id.clone();
    contabo_connected(&mut homeless, &studio);
    let refused = homeless.refused(EXEC_TOOL, json!({ "integration": "contabo", "profile": "work", "args": ["get", "instances", "-o", "json"] })).await;
    assert!(refused.contains("needs a newer Pill for this integration: update Pill on that machine"), "{refused}");
    let mut client = homeless.hub.client();
    let refused = tokio::task::spawn_blocking(move || client.cmd("integration.owner_step", json!({ "integration_id": "contabo", "profile_id": "work", "step": "probe" }))).await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("needs a newer Pill for this integration"), "{refused}");
    assert!(tokio::time::timeout(Duration::from_millis(500), homeless.studio.until("an order", order_of)).await.is_err(), "nothing was sent to it");
    drop(homeless);

    features.push(INTEGRATION_ISOLATE_HOME_FEATURE);
    let mut w = World::open("integrations-proxy-contabo", &features, Runs::Laptop).await;
    let studio = w.studio_id.clone();
    contabo_connected(&mut w, &studio);
    for args in [json!(["get", "instances", "--config", "/tmp/mine.yaml"]), json!(["--config=/tmp/mine.yaml", "get", "instances"]), json!(["get", "instances", "--debug", "trace"])] {
        let refused = w.refused(EXEC_TOOL, json!({ "integration": "contabo", "args": args })).await;
        assert!(refused.contains("is blocked"), "{refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(500), w.studio.until("an order", order_of)).await.is_err(), "refused before the studio is asked");
    let call = w.call(EXEC_TOOL, json!({ "integration": "contabo", "args": ["get", "instances", "-o", "json"] })).await;
    let order = w.studio_runs("[]\n").await;
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    let config = run.secret_config_file.as_ref().expect("the run's config file");
    assert_eq!(config.flag, "--config");
    assert_eq!(config.entries.get("oauth2-client-secret"), Some(&SecretConfigValue::SecretEnv("CNTB_OAUTH2_CLIENT_SECRET".into())));
    assert_eq!(config.entries.get("oauth2-password"), Some(&SecretConfigValue::SecretEnv("CNTB_OAUTH2_PASSWORD".into())));
    assert!(run.proxied && run.isolate_home && run.allowed_hosts == words(&["api.contabo.com", "auth.contabo.com"]), "{run:?}");
    assert!(w.result(&call).await.error.is_none());
    let mut client = w.hub.client();
    let asked = tokio::task::spawn_blocking(move || client.cmd("integration.owner_step", json!({ "integration_id": "contabo", "profile_id": "work", "step": "probe" })));
    let order = w.studio_answers(IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
    let IntegrationOp::Probe { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.secret_config_file.is_some() && run.isolate_home, "the owner's check reads the same file, in the same home");
    assert!(asked.await.unwrap().is_ok());
}

/// IH-1 P1-4: a thread's `integration_profile_test` of a hosted
/// (`remote_mcp`) server's profile is checked by the hub itself, as the
/// member's test is: no machine keeps it, so none is asked for (never
/// "pick the machine"), and nothing is sent to a node. Never signed in
/// here, it says so. (A thread that does not see the profile is told one
/// that is not there: `health::tests::a_hosted_servers_profile_is_none_to_a_sealed_threads_test`.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_test_of_a_hosted_servers_profile_needs_no_machine_and_keeps_its_sight() {
    let mut w = World::open("integrations-proxy-remote-profile-test", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    w.client.done("integration.connect", json!({ "integration_id": "better-stack" }));
    let signed = w.client.created("integration.profile_add", json!({ "integration_id": "better-stack", "name": "Work", "slug": "work", "account_label": "ops", "capability_tier": "standard" }));
    w.hub.signed_in(&signed);
    w.grant("better-stack", "standard");
    let call = w.call("integration_profile_test", json!({ "integration_id": "better-stack", "profile_id": "work" })).await;
    let result = w.result(&call).await;
    let said = format!("{} {}", result.content, result.error.clone().unwrap_or_default());
    assert!(!said.contains("pick the machine") && !said.contains("no profile"), "{said}");
    assert!(said.contains("not signed in"), "checked by the hub, never signed in: {said}");
}

/// Direct-instruction authority at the door (Step 4 F6): a thread whose
/// turn runs on the member's own message has an integration setup step run
/// at once, as him, and the record keeps its `setting.changed` line saying
/// which thread, who asked, that it was on his direct word and how far
/// down it was carried, as for any setting applied so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_setup_step_on_the_members_direct_word_runs_and_the_record_keeps_its_line() {
    let mut w = World::open("integrations-direct-step", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("aws", &studio, Some(("Work", "work")), "admin");
    let call = w.call("integration_profile_secret_clear", json!({ "integration_id": "aws", "profile_id": "work", "keys": ["secret_access_key"] })).await;
    let order = w.studio_answers(IntegrationResult::SecretsCleared { cleared: vec!["AWS_SECRET_ACCESS_KEY".into()] }).await;
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { .. }), "{:?}", order.op);
    let result = w.result(&call).await;
    assert!(result.error.is_none(), "run on his word: {result:?}");
    let thread = w.thread.to_string();
    let events = w.client.events();
    let lines: Vec<&Value> = events.iter().filter(|e| e["kind"] == "setting.changed" && e["detail"]["thread"] == thread.as_str()).collect();
    assert_eq!(lines.len(), 1, "one line for the step: {lines:?}");
    let line = &lines[0]["detail"];
    assert_eq!(line["command"], "integration.profile_secret_clear", "{line}");
    assert_eq!((line["directed"].as_bool(), line["ask"].is_null(), line["lineage_depth"].as_u64()), (Some(true), true, Some(0)), "{line}");
    assert_eq!(line["by"]["kind"], "thread", "{line}");
    assert_eq!(line["root_thread"], thread.as_str(), "{line}");
    assert!(line["asked_by"].as_str().is_some_and(|m| m.starts_with("mem_")), "{line}");
}

// ------------------------------------------------------------ NI-W1 web deploys

/// Whether a Stable hub told nothing offers `id` to no one: it offers every
/// staged built-in, so the hidden ones alone.
fn withheld_on_stable(id: &str) -> bool {
    is_withheld_built_in(id, |_| true)
}

/// Vercel and Netlify beside the eight, as bundled.
fn with_web_deploys(into: &Path) {
    for id in ["vercel", "netlify"] {
        let manifest = std::fs::read_to_string(plugins().join("integrations").join(id).join("pill-plugin.json")).unwrap();
        let to = into.join("integrations").join(id);
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("pill-plugin.json"), manifest).unwrap();
    }
}

/// `integration` connected on `node` while the hub is stopped, as one
/// connected before it was held back ([`STAGED_BUILT_IN_INTEGRATIONS`], as
/// Netlify is on a hub told to leave those out): it still runs, only a new
/// connection is refused.
/// [`connected_before`] for a hub that is a program of its own.
fn connected_while_stopped(hub: &HubProcess, integration: &str, node: &str) {
    let mut connect: pill_proto::IntegrationConnect = serde_json::from_value(json!({ "integration_id": integration, "default_node": node })).unwrap();
    pill_hub::integrations::connect_tiers_in(&Catalog::load(&plugins()), &mut connect);
    let owner = pill_proto::Actor::Member { member: hub.owner.parse().expect("the owner's id") };
    let mut store = pill_record::SqliteStore::open(hub.data.join("record.db")).expect("the stopped hub's record");
    let envelope = pill_proto::Envelope::new(format!("test-connected-before:{integration}"), owner, pill_proto::Command::IntegrationConnect(connect));
    pill_record::RecordStore::apply(&mut store, &envelope, now_ms()).unwrap_or_else(|why| panic!("{integration} not connected: {why:?}"));
}

/// The studio's next order answered as a run that printed `stdout` and
/// `stderr` and ended with `exit`.
async fn studio_ran(w: &mut World, stdout: &str, stderr: &str, exit: i32) -> IntegrationOrder {
    let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
    let ran = IntegrationRunOutput { exit_code: Some(exit), stdout: stdout.into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: stderr.into(), truncated: false, duration_ms: 12, live_view_url: None };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
    order
}

fn argv_of(order: &IntegrationOrder) -> Vec<String> {
    match &order.op {
        IntegrationOp::Exec { run, .. } => run.argv.clone(),
        other => panic!("{other:?}"),
    }
}

/// What `vercel promote <preview> --yes` prints (69.1.0): a new Production
/// build has begun, and it ends with 0 without waiting for it.
fn began(id: &str) -> String {
    format!("> Successfully created new deployment of web at https://vercel.com/pill-tech/web/{id}\n")
}

/// What `vercel inspect --wait --json` prints of the deploy `id`.
fn inspected(id: &str, state: &str) -> String {
    let made = json!({ "id": format!("dpl_{id}"), "name": "web", "url": format!("web-{}-pill.vercel.app", id.to_lowercase()), "target": "production", "readyState": state, "createdAt": T_VERCEL, "contextName": "pill-tech" });
    serde_json::to_string_pretty(&made).unwrap() + "\n"
}
const T_VERCEL: i64 = 1_797_957_900_000;

/// The thread runs `integration` with `args`; the studio prints what it is
/// given. The call's answer.
async fn deploy(w: &mut World, integration: &str, args: &[&str], stdout: &str, stderr: &str, exit: i32) -> Value {
    let call = w.call(EXEC_TOOL, json!({ "integration": integration, "args": args, "timeout_s": 20 })).await;
    let order = studio_ran(w, stdout, stderr, exit).await;
    assert_eq!(argv_of(&order), words(args));
    let result = w.result(&call).await;
    assert_eq!(result.error, None, "{}", result.content);
    serde_json::from_str(&result.content).unwrap_or_else(|err| panic!("{err}: {}", result.content))
}

fn row_of(w: &mut World, kind: &str, id: &str) -> Value {
    let rows = w.client.get("rows", json!({ "kind": kind }));
    rows.as_array().and_then(|rows| rows.iter().find(|r| r["row"]["id"] == id).map(|r| r["row"].clone())).unwrap_or_else(|| panic!("no {kind} {id}"))
}

/// The outward action a yes to `ask` recorded, once it is no longer open.
fn settled_for(w: &mut World, ask: &str) -> Value {
    let mut client = w.hub.client();
    let ask = ask.to_owned();
    wait("the promotion's action settled", QUICK, move || {
        let rows = client.get("rows", json!({ "kind": "outward_action" }));
        rows.as_array()?.iter().map(|r| r["row"].clone()).find(|a| a["references"].as_array().is_some_and(|refs| refs.iter().any(|r| r == ask.as_str())) && a["status"] != "open")
    })
}

/// The owner's yes to the hub's promotion ask.
fn approve(w: &mut World, ask: &str) {
    w.client.done("ask.answer", json!({ "ask": ask, "part": "promote", "value": { "kind": "yes" }, "through": "web" }));
}

/// The owner's Promote to Prod: the hub's ask's id.
fn promote_ask(w: &mut World, deliverable: &str) -> String {
    let raised = w.client.done("integration.web_deploy_promote_ask", json!({ "deliverable": deliverable }));
    raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned()
}

/// #55660 P2, end to end: on a hub as it ships (`web_deploy_release`
/// hidden) a thread's deploy runs and answers as any other integration's,
/// and is kept as no release; both commands are
/// refused on the owner's own line.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn web_deploys_are_run_and_never_kept_on_a_hub_that_does_not_offer_them() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut w = World::open_with("integrations-proxy-web-dark", &features, Runs::Laptop, |hub, plugins, _| {
        with_web_deploys(plugins);
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("vercel", &studio, Some(("Work", "work")), "admin");
    for args in [&["deploy"][..], &["deploy", "--prod"][..]] {
        let ran = deploy(&mut w, "vercel", args, "https://web-d1-pill.vercel.app\n", "Inspect: https://vercel.com/pill-tech/web/D1 [2s]\nPreview: https://web-d1-pill.vercel.app [40s]\n", 0).await;
        assert_eq!(ran["exit_code"], 0, "the run itself is untouched: {ran}");
        for key in ["deliverable_id", "revision_id", "web_deploy", "web_deploy_warning"] {
            assert_eq!(ran.get(key), None, "{key}: {ran}");
        }
    }
    let kept = w.client.get("rows", json!({ "kind": "deliverable" }));
    assert_eq!(kept.as_array().map(Vec::len), Some(0), "{kept}");
    for command in ["integration.web_deploy_promote_ask", "integration.web_deploy_rollback"] {
        let refused = w.client.cmd(command, json!({ "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FAV" })).unwrap_err();
        assert!(refused.to_string().contains("not turned on in this hub"), "{command}: {refused}");
    }
}

/// NI-W1 end to end on a machine that runs Vercel and Netlify: each deploy
/// the thread runs is kept as its release card; the owner's rollback and
/// the yes to the hub's own promotion ask run on that machine under the
/// team and profile the deploy ran as; the healthy Production deploy a
/// rollback put back stays the one to go back to (P1-1); a promotion that
/// ran is settled done even when its card could not be kept (P1-2); a new
/// Production deploy withdraws a promotion ask left standing (P2-3); a
/// Netlify `--json` deploy and a failed run are kept too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn web_deploys_are_kept_promoted_on_the_hubs_yes_and_rolled_back_on_their_machine() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_ISOLATE_HOME_FEATURE];
    let mut w = World::open_with("integrations-proxy-web-deploys", &features, Runs::Laptop, |hub, plugins, studio| {
        with_web_deploys(plugins);
        hub.set_env("PILL_HUB_FEATURES", "web_deploy_release,-integration_dev_clis_native_login");
        hub.stop();
        connected_while_stopped(hub, "netlify", studio);
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("vercel", &studio, Some(("Work", "work")), "admin");
    let inspect = |id: &str| format!("Inspect: https://vercel.com/pill-tech/web/{id} [2s]\n");

    // Two Production deploys: the second can go back to the first.
    let p1 = deploy(&mut w, "vercel", &["deploy", "--prod"], "https://web-p1-pill.vercel.app\n", &format!("{}Production: https://web-p1-pill.vercel.app [40s]\n", inspect("P1")), 0).await;
    let deliverable = p1["deliverable_id"].as_str().unwrap_or_else(|| panic!("kept: {p1}")).to_owned();
    assert_eq!((p1["web_deploy"]["environment"].as_str(), p1["web_deploy"]["can_rollback"].as_bool()), (Some("production"), Some(false)), "{p1}");
    let p2 = deploy(&mut w, "vercel", &["deploy", "--prod"], "https://web-p2-pill.vercel.app\n", &format!("{}Production: https://web-p2-pill.vercel.app [40s]\n", inspect("P2")), 0).await;
    assert_eq!(p2["deliverable_id"], deliverable.as_str(), "one card per project");
    assert_eq!((p2["web_deploy"]["can_rollback"].as_bool(), p2["web_deploy"]["previous_healthy_deploy_id"].as_str()), (Some(true), Some("dpl_P1")), "{p2}");

    // The owner's rollback runs on the studio, under the deploy's team.
    let rolling = {
        let mut client = w.hub.client();
        let deliverable = deliverable.clone();
        tokio::task::spawn_blocking(move || client.cmd("integration.web_deploy_rollback", json!({ "deliverable": deliverable })))
    };
    let order = studio_ran(&mut w, "", "> Success! web was rolled back to web-p1-pill.vercel.app (dpl_P1) [1s]\n", 0).await;
    assert_eq!(argv_of(&order), words(&["rollback", "https://web-p1-pill.vercel.app", "--yes", "--scope", "pill-tech"]));
    let IntegrationOp::Exec { run, .. } = &order.op else { unreachable!() };
    assert_eq!(run.profile, "work", "as the profile the deploy ran as");
    let rolled = rolling.await.unwrap().unwrap_or_else(|refused| panic!("{refused}"));
    assert_eq!(rolled["output"]["deliverable"]["op"], "revision", "{rolled}");

    // P1-1: a preview after the rollback stands on the deploy it put back.
    let d3 = deploy(&mut w, "vercel", &["deploy"], "https://web-d3-pill.vercel.app\n", &format!("{}Preview: https://web-d3-pill.vercel.app [30s]\n", inspect("D3")), 0).await;
    assert_eq!((d3["web_deploy"]["environment"].as_str(), d3["web_deploy"]["can_promote"].as_bool(), d3["web_deploy"]["previous_healthy_deploy_id"].as_str()), (Some("preview"), Some(true), Some("dpl_P1")), "{d3}");

    // The owner's yes to the hub's own ask promotes it on the studio.
    let ask = promote_ask(&mut w, &deliverable);
    assert_eq!(promote_ask(&mut w, &deliverable), ask, "asked again: the one still open");
    approve(&mut w, &ask);
    let order = studio_ran(&mut w, "", &began("N4"), 0).await;
    assert_eq!(argv_of(&order), words(&["promote", "https://web-d3-pill.vercel.app", "--yes", "--scope", "pill-tech"]));
    // Vercel builds it again: the hub waits for that build, on the same machine, profile and team.
    let order = studio_ran(&mut w, &inspected("N4", "READY"), "", 0).await;
    assert_eq!(argv_of(&order), words(&["inspect", "https://vercel.com/pill-tech/web/N4", "--wait", "--timeout=9m", "--json", "--scope", "pill-tech"]));
    let IntegrationOp::Exec { run, .. } = &order.op else { unreachable!() };
    assert_eq!(run.profile, "work");
    let done = settled_for(&mut w, &ask);
    assert_eq!(done["status"], "resolved", "{done}");
    assert_eq!(done["summary"], "Promoted to Production at https://web-n4-pill.vercel.app", "the new deploy's address, never the preview's");
    assert_eq!(row_of(&mut w, "deliverable", &deliverable)["revision_count"], 6, "P1, P2, rolled back, D3, building, ready");

    // The next Production deploy goes back to that new deploy, at its own address: one that served Production.
    let p5 = deploy(&mut w, "vercel", &["deploy", "--prod"], "https://web-p5-pill.vercel.app\n", &format!("{}Production: https://web-p5-pill.vercel.app [40s]\n", inspect("P5")), 0).await;
    assert_eq!(p5["web_deploy"]["previous_healthy_deploy_id"], "dpl_N4", "{p5}");
    let rolling = {
        let mut client = w.hub.client();
        let deliverable = deliverable.clone();
        tokio::task::spawn_blocking(move || client.cmd("integration.web_deploy_rollback", json!({ "deliverable": deliverable })))
    };
    let order = studio_ran(&mut w, "", "> Success! web was rolled back to web-n4-pill.vercel.app (dpl_N4) [1s]\n", 0).await;
    assert_eq!(argv_of(&order), words(&["rollback", "https://web-n4-pill.vercel.app", "--yes", "--scope", "pill-tech"]));
    rolling.await.unwrap().unwrap_or_else(|refused| panic!("{refused}"));

    // P1-2: a promotion that ran is done even when its card is not kept.
    let d5 = deploy(&mut w, "vercel", &["deploy"], "https://web-d5-pill.vercel.app\n", &format!("{}Preview: https://web-d5-pill.vercel.app [30s]\n", inspect("D5")), 0).await;
    assert_eq!(d5["web_deploy"]["can_promote"], true, "{d5}");
    let ask = promote_ask(&mut w, &deliverable);
    w.client.done("deliverable.archive", json!({ "deliverable": deliverable, "archived": true }));
    approve(&mut w, &ask);
    studio_ran(&mut w, "", &began("N6"), 0).await;
    studio_ran(&mut w, &inspected("N6", "READY"), "", 0).await;
    let done = settled_for(&mut w, &ask);
    assert_eq!(done["status"], "resolved", "it ran: never cancelled for the card: {done}");
    assert!(done["summary"].as_str().unwrap_or_default().contains("card not updated"), "{done}");
    w.client.done("deliverable.archive", json!({ "deliverable": deliverable, "archived": false }));

    // P2-3: a new Production deploy withdraws a promotion ask left standing.
    let d7 = deploy(&mut w, "vercel", &["deploy"], "https://web-d7-pill.vercel.app\n", &format!("{}Preview: https://web-d7-pill.vercel.app [30s]\n", inspect("D7")), 0).await;
    assert_eq!(d7["web_deploy"]["can_promote"], true, "{d7}");
    let standing = promote_ask(&mut w, &deliverable);
    deploy(&mut w, "vercel", &["deploy", "--prod"], "https://web-p8-pill.vercel.app\n", &format!("{}Production: https://web-p8-pill.vercel.app [40s]\n", inspect("P8")), 0).await;
    assert_eq!(row_of(&mut w, "ask", &standing)["state"], "withdrawn");

    // The thread's own `rollback` and `promote` name a deploy and print next to nothing: each lands on the card that
    // keeps that deploy, never a card of its own, and the deploy after a rollback can go back to what it put back.
    let back = deploy(&mut w, "vercel", &["rollback", "web-p1-pill.vercel.app", "--yes"], "", "> Success! web was rolled back to web-p1-pill.vercel.app (dpl_P1) [1s]\n", 0).await;
    assert_eq!(back["deliverable_id"], deliverable.as_str(), "{back}");
    assert_eq!((back["web_deploy"]["status"].as_str(), back["web_deploy"]["deploy_id"].as_str()), (Some("rolled_back"), Some("dpl_P1")), "{back}");
    let on = deploy(&mut w, "vercel", &["promote", "https://web-d7-pill.vercel.app", "--yes"], "", &began("N9"), 0).await;
    assert_eq!(on["deliverable_id"], deliverable.as_str(), "{on}");
    // Its Production build has only begun: the new deploy, never the preview nor ready.
    assert_eq!((on["web_deploy"]["environment"].as_str(), on["web_deploy"]["status"].as_str(), on["web_deploy"]["deploy_id"].as_str()), (Some("production"), Some("building"), Some("dpl_N9")), "{on}");
    assert_eq!((on["web_deploy"]["promoted_from_deploy_id"].as_str(), on["web_deploy"]["url"].as_str(), on["web_deploy"]["previous_healthy_deploy_id"].as_str()), (Some("dpl_D7"), Some("https://vercel.com/pill-tech/web/N9"), Some("dpl_P1")), "{on}");
    let p10 = deploy(&mut w, "vercel", &["deploy", "--prod"], "https://web-p10-pill.vercel.app\n", &format!("{}Production: https://web-p10-pill.vercel.app [40s]\n", inspect("P10")), 0).await;
    assert_eq!((p10["web_deploy"]["can_rollback"].as_bool(), p10["web_deploy"]["previous_healthy_deploy_id"].as_str()), (Some(true), Some("dpl_P1")), "{p10}");
    // A rollback its machine stopped before it ended: nobody knows, so it is said to be checked, never "not run".
    let rolling = {
        let mut client = w.hub.client();
        let deliverable = deliverable.clone();
        tokio::task::spawn_blocking(move || client.cmd("integration.web_deploy_rollback", json!({ "deliverable": deliverable })))
    };
    let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
    let stopped = IntegrationRunOutput { exit_code: None, stdout: String::new(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 12, live_view_url: None };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(stopped) })).await;
    let refused = rolling.await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("may have run"), "{refused}");
    let d11 = deploy(&mut w, "vercel", &["deploy"], "https://web-d11-pill.vercel.app\n", &format!("{}Preview: https://web-d11-pill.vercel.app [30s]\n", inspect("D11")), 0).await;
    assert_eq!(d11["web_deploy"]["can_promote"], true, "{d11}");
    let waiting = promote_ask(&mut w, &deliverable);

    // A failed run is kept as failed, the healthy deploy under it kept; Production did not change, so the ask stands.
    let failed = deploy(&mut w, "vercel", &["deploy", "--prod"], "https://web-f9-pill.vercel.app\n", &format!("{}Error: Command \"npm run build\" exited with 1\n", inspect("F9")), 1).await;
    assert_eq!((failed["exit_code"].as_i64(), failed["web_deploy"]["status"].as_str(), failed["web_deploy"]["previous_healthy_deploy_id"].as_str()), (Some(1), Some("failed"), Some("dpl_P10")), "{failed}");
    assert_eq!(row_of(&mut w, "ask", &waiting)["state"], "open", "a failed deploy withdraws nothing");

    // Netlify's `--json` deploy: its own card, by its site. Netlify was
    // connected before it was held back; its profile is added as ever.
    let docs = w.client.created("integration.profile_add", json!({ "integration_id": "netlify", "name": "Docs", "slug": "docs", "account_label": "octo", "capability_tier": "admin" }));
    w.hub.signed_in(&docs);
    w.grant("netlify", "admin");
    let site = r#"{"site_id":"3b1c","site_name":"pill-docs","deploy_id":"65f0aa11bb22cc33dd44ee55","deploy_url":"https://65f0aa11bb22cc33dd44ee55--pill-docs.netlify.app","logs":"https://app.netlify.com/projects/pill-docs/deploys/65f0aa11bb22cc33dd44ee55"}"#;
    let docs = deploy(&mut w, "netlify", &["deploy", "--json", "--site", "3b1c"], site, "", 0).await;
    assert_ne!(docs["deliverable_id"], deliverable.as_str());
    assert_eq!((docs["web_deploy"]["environment"].as_str(), docs["web_deploy"]["can_promote"].as_bool()), (Some("preview"), Some(true)), "{docs}");
}

/// A Vercel promotion comes to what its new Production build comes to: a
/// build that failed or was not seen to end is never Production's, its
/// action is cancelled saying which, and the healthy deploy under it is
/// still the one the next Production deploy goes back to.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn web_deploys_a_vercel_build_that_failed_or_still_runs_is_never_ready() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut w = World::open_with("integrations-proxy-web-builds", &features, Runs::Laptop, |hub, plugins, _| {
        with_web_deploys(plugins);
        hub.set_env("PILL_HUB_FEATURES", "web_deploy_release");
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("vercel", &studio, Some(("Work", "work")), "admin");
    let said = |id: &str, env: &str| format!("Inspect: https://vercel.com/pill-tech/web/{id} [2s]\n{env}: https://web-{}-pill.vercel.app [40s]\n", id.to_lowercase());
    let p1 = deploy(&mut w, "vercel", &["deploy", "--prod"], "", &said("P1", "Production"), 0).await;
    let deliverable = p1["deliverable_id"].as_str().unwrap_or_else(|| panic!("kept: {p1}")).to_owned();

    for (preview, built, state, stderr, status, told) in [
        ("D2", "N2", "ERROR", "", "failed", "Production build failed"),
        ("D3", "N3", "BUILDING", "WARN! stopped waiting after 9 minutes, the deployment is still in progress\n", "building", "Production build still running; check Vercel"),
    ] {
        let kept = deploy(&mut w, "vercel", &["deploy"], "", &said(preview, "Preview"), 0).await;
        assert_eq!(kept["web_deploy"]["can_promote"], true, "{kept}");
        let ask = promote_ask(&mut w, &deliverable);
        let facts = row_of(&mut w, "ask", &ask)["parts"][0]["spec"]["facts"].clone();
        assert!(facts.as_array().unwrap().iter().any(|f| f["label"] == "Build" && f["value"] == "Rebuilds with Production settings"), "the owner is told it is a new build: {facts}");
        approve(&mut w, &ask);
        studio_ran(&mut w, "", &began(built), 0).await;
        studio_ran(&mut w, &inspected(built, state), stderr, 1).await;
        let done = settled_for(&mut w, &ask);
        assert_eq!(done["status"], "cancelled", "{done}");
        assert!(done["summary"].as_str().unwrap_or_default().starts_with(told), "{done}");
        let head = row_of(&mut w, "deliverable", &deliverable)["head_revision"].as_str().unwrap().to_owned();
        let summary = row_of(&mut w, "deliverable_revision", &head)["summary"].as_str().unwrap_or_default().to_owned();
        assert!(summary.ends_with(&format!("Prod {status}")), "{summary}");
    }
    // Neither was Production's: the next goes back to the last that was.
    let p4 = deploy(&mut w, "vercel", &["deploy", "--prod"], "", &said("P4", "Production"), 0).await;
    assert_eq!((p4["web_deploy"]["can_rollback"].as_bool(), p4["web_deploy"]["previous_healthy_deploy_id"].as_str()), (Some(true), Some("dpl_P1")), "{p4}");

    // A rollback Vercel skipped changed nothing, though it ended with 0.
    let rolling = {
        let mut client = w.hub.client();
        tokio::task::spawn_blocking(move || client.cmd("integration.web_deploy_rollback", json!({ "deliverable": deliverable })))
    };
    studio_ran(&mut w, "", "> Rollback was skipped\n", 0).await;
    let refused = rolling.await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("Vercel skipped it"), "{refused}");
}

/// The order, when it is an install.
fn install_of(frame: &HubFrame) -> Option<IntegrationOrder> {
    order_of(frame).filter(|order| matches!(order.op, IntegrationOp::Install { .. }))
}

/// `itm_01MA9M1BW7XP1QHZ25VQW80648`, over the hub's own wire with the
/// reconciler on (`PILL_HUB_INTEGRATION_RECONCILE`): GitHub connected on a
/// machine that takes installs is sent one at its bundled pin, unasked; the
/// same connection is never sent it again once installed; a machine whose
/// pill.dev is from before integration profiles (which the hub refuses an
/// install) is sent none; and the first machine connecting again is sent
/// one check on its new connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connected_built_in_is_installed_at_its_pin_once_on_each_connection_of_a_machine_that_takes_it() {
    let scratch = Scratch::new("integrations-reconcile");
    let plugins = opted_in(&scratch.dir);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", plugins.to_str().unwrap()), ("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_INTEGRATION_RECONCILE", "on")]);
    let mut client = hub.client();
    let (studio_id, studio_key) = hub.pair("the studio");
    let (old_id, old_key) = hub.pair("the old laptop");
    client.done("integration.connect", json!({ "integration_id": "github", "default_node": studio_id }));
    client.created("integration.profile_add", json!({ "integration_id": "github", "name": "Old", "slug": "old", "account_label": "octo", "capability_tier": "standard", "node": old_id }));
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(plugins.join("integrations/github/pill-plugin.json")).unwrap()).unwrap();
    let pinned = manifest["install"]["version"].as_str().expect("GitHub's pinned version").to_owned();

    const TAKES: &[&str] = &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let hello = |id: String, key: String, features: &'static [&'static str]| {
        let address = hub.address();
        async move {
            match StandIn::hello_full(&address, &id, &key, None, false, features).await {
                Greeted::Welcomed(stand, _) => stand,
                Greeted::Refused(why) => panic!("not welcomed: {why}"),
            }
        }
    };
    let mut old = hello(old_id.clone(), old_key.clone(), &[INTEGRATION_EXEC_FEATURE]).await;
    let mut studio = hello(studio_id.clone(), studio_key.clone(), TAKES).await;

    // Sent one, at its pin, unasked.
    let order = tokio::time::timeout(QUICK, studio.until("the studio's install", install_of)).await.expect("the studio is sent an install");
    let IntegrationOp::Install { install } = &order.op else { unreachable!() };
    assert_eq!(install.integration_id, "github");
    assert_eq!(install.program.as_deref(), Some("gh"));
    assert!(install.version.as_deref().is_some_and(|version| version.starts_with(&pinned)), "{install:?} at {pinned}");
    assert!(matches!(install.step, InstallStep::Download { .. }), "{:?}", install.step);
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Installed { installed: true, version: Some(pinned.clone()), reason: None } })).await;

    // Never again on the same connection, whatever wakes the hub; never to
    // the machine from before.
    client.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
    assert!(tokio::time::timeout(Duration::from_secs(4), studio.until("another install", install_of)).await.is_err(), "installed on this connection: not sent again");
    assert!(tokio::time::timeout(Duration::from_secs(2), old.until("an install", install_of)).await.is_err(), "a machine from before is sent no install");

    // Connected again: one check on the new connection.
    studio.close().await;
    let mut studio = hello(studio_id.clone(), studio_key.clone(), TAKES).await;
    let again = tokio::time::timeout(QUICK, studio.until("the studio's install, again", install_of)).await.expect("checked again on its new connection");
    assert_ne!(again.id, order.id);
    let IntegrationOp::Install { install } = &again.op else { unreachable!() };
    assert_eq!(install.integration_id, "github");
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: again.id.clone(), result: IntegrationResult::Installed { installed: true, version: Some(pinned.clone()), reason: None } })).await;
    assert!(tokio::time::timeout(Duration::from_secs(3), studio.until("a third install", install_of)).await.is_err(), "once per connection");
    assert!(tokio::time::timeout(Duration::from_secs(1), old.until("an install", install_of)).await.is_err());
}

/// The laptop answers the hub's read of an `output_file`'s version: where
/// it resolves (`resolved`), absent, the thread's to write; or `refused`.
async fn laptop_stats(w: &mut World, resolved: &str, refused: Option<&str>) -> pill_proto::wire::FileStatOrder {
    use pill_proto::node_files::{FileStatReply, FileVersion};
    use pill_proto::wire::{FileStatResult, FileWriteErrorKind, FileWriteFailure};
    let stat = tokio::time::timeout(QUICK, w.laptop.until("the file's version", |f| if let HubFrame::FileStat(order) = f { Some(order.clone()) } else { None })).await.expect("the laptop is asked");
    let (reply, error) = match refused {
        None => (Some(FileStatReply { path: resolved.into(), version: FileVersion::absent(), writable: true, media_type: None, lease_epoch: None }), None),
        Some(why) => (None, Some(FileWriteFailure { kind: FileWriteErrorKind::Refused, message: why.into(), ..FileWriteFailure::default() })),
    };
    w.laptop.send(&NodeFrame::FileStatResult(FileStatResult { id: stat.id.clone(), reply, error })).await;
    stat
}

/// How the laptop answers a commit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Commit {
    Committed,
    /// The file changed since it was read: the stage is kept to commit again.
    Conflict,
    /// A newer lease wrote it: the stage is dropped.
    Stale,
}

/// What the laptop was asked to save, and how it went.
struct Served {
    kept: Vec<u8>,
    chunks: usize,
    commit: Option<pill_proto::wire::FileCommitOrder>,
    /// The hub dropped the stage (`FileAbortStages`).
    aborted: bool,
}

/// The laptop saves what the hub stages, a chunk at a time, its hash
/// checked at the last, and answers its commit as `commit` says; a stage
/// the hub drops is dropped. Until a commit that ends it (committed,
/// stale) or a drop.
async fn laptop_serves(w: &mut World, commit: Commit) -> Served {
    stand_in_saves(&mut w.laptop, &w.thread, commit, None).await
}

/// [`laptop_serves`] on the laptop alone, refusing the chunk after the
/// first `full_after` of them where given.
async fn stand_in_saves(laptop: &mut StandIn, thread: &ThreadId, commit: Commit, full_after: Option<usize>) -> Served {
    use base64::Engine as _;
    use pill_proto::node_files::{FileCommitOutcome, FileStageReply, FileVersion};
    use pill_proto::wire::{FileCommitResult, FileStageResult, FileStagesAborted, FileWriteErrorKind, FileWriteFailure};
    use sha2::Digest as _;
    let mut served = Served { kept: Vec::new(), chunks: 0, commit: None, aborted: false };
    loop {
        let frame = tokio::time::timeout(
            QUICK,
            laptop.until("a stage, the commit or a drop", |f| match f {
                HubFrame::FileStage(_) | HubFrame::FileCommit(_) | HubFrame::FileAbortStages(_) => Some(f.clone()),
                _ => None,
            }),
        )
        .await
        .expect("the laptop is asked to save");
        match frame {
            HubFrame::FileStage(stage) => {
                assert!(matches!(&stage.authority, pill_proto::wire::WriteAuthority::Scoped { thread: Some(t), .. } if t == thread), "{:?}", stage.authority);
                assert_eq!(stage.args.offset, served.kept.len() as u64);
                if full_after == Some(served.chunks) {
                    let full = FileWriteFailure { kind: FileWriteErrorKind::Refused, message: "no space left on the laptop".into(), ..FileWriteFailure::default() };
                    laptop.send(&NodeFrame::FileStageResult(FileStageResult { id: stage.id.clone(), reply: None, error: Some(full) })).await;
                    continue;
                }
                let piece = base64::engine::general_purpose::STANDARD.decode(&stage.args.base64).unwrap();
                assert!(piece.len() <= 1 << 20, "a chunk holds at most 1 MiB");
                served.kept.extend_from_slice(&piece);
                served.chunks += 1;
                let sha = stage.args.last.then(|| sha2::Sha256::digest(&served.kept).iter().map(|b| format!("{b:02x}")).collect::<String>());
                if stage.args.last {
                    assert_eq!(stage.args.sha256, sha, "the whole file's hash, checked at the last");
                }
                let reply = FileStageReply { token: "0123456789abcdef0123456789abcdef".into(), received: served.kept.len() as u64, sha256: sha };
                laptop.send(&NodeFrame::FileStageResult(FileStageResult { id: stage.id.clone(), reply: Some(reply), error: None })).await;
            }
            HubFrame::FileCommit(order) => {
                let sha: String = sha2::Sha256::digest(&served.kept).iter().map(|b| format!("{b:02x}")).collect();
                let outcome = match commit {
                    Commit::Committed => FileCommitOutcome::Committed { new_version: FileVersion { sha256: sha, size: served.kept.len() as u64, mtime_ns: 1, exists: true }, snapshot_id: None, lease_epoch: order.lease_epoch },
                    Commit::Conflict => FileCommitOutcome::Conflict { current: FileVersion { sha256: "ab".repeat(32), size: 3, mtime_ns: 2, exists: true } },
                    Commit::Stale => FileCommitOutcome::StaleLease { current_epoch: order.lease_epoch + 1 },
                };
                laptop.send(&NodeFrame::FileCommitResult(FileCommitResult { id: order.id.clone(), outcome: Some(outcome), error: None })).await;
                served.commit = Some(order);
                if commit != Commit::Conflict {
                    return served;
                }
            }
            HubFrame::FileAbortStages(abort) => {
                assert_eq!(abort.token.as_deref(), Some("0123456789abcdef0123456789abcdef"), "that stage alone");
                laptop.send(&NodeFrame::FileStagesAborted(FileStagesAborted { id: abort.id.clone(), aborted: 1, error: None })).await;
                served.aborted = true;
                return served;
            }
            _ => unreachable!(),
        }
    }
}

/// [`laptop_serves`], committed: the bytes, how many chunks, the commit.
async fn laptop_saves(w: &mut World) -> (Vec<u8>, usize, pill_proto::wire::FileCommitOrder) {
    let served = laptop_serves(w, Commit::Committed).await;
    (served.kept, served.chunks, served.commit.expect("committed"))
}

/// The laptop is sent nothing more of a save for a moment. Every other
/// frame in that moment is passed over: read a call's result first.
async fn laptop_saves_nothing_more(w: &mut World) {
    let more = tokio::time::timeout(
        Duration::from_millis(500),
        w.laptop.until("anything more of a save", |f| match f {
            HubFrame::FileStage(_) | HubFrame::FileCommit(_) | HubFrame::FileAbortStages(_) | HubFrame::FileStat(_) => Some(f.clone()),
            _ => None,
        }),
    )
    .await;
    assert!(more.is_err(), "nothing more of a save: {more:?}");
}

/// The studio's next order that `wanted` picks, answered as having run
/// with `bytes` as its output (base64), exiting `exit_code`.
async fn studio_gives_bytes(w: &mut World, wanted: impl Fn(&IntegrationOrder) -> bool, bytes: &[u8], exit_code: i32) -> IntegrationOrder {
    use base64::Engine as _;
    let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", |f| order_of(f).filter(|o| wanted(o)))).await.expect("the studio is asked");
    assert!(matches!(&order.op, IntegrationOp::Exec { raw_stdout: true, .. }), "{:?}", order.op);
    let ran = IntegrationRunOutput { exit_code: Some(exit_code), stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(bytes)), stderr: "said\n".into(), duration_ms: 7, ..IntegrationRunOutput::default() };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
    order
}

/// `integration_exec`'s `output_file` (`itm_01MAA7K4ER9VY41THFZS92WX0G`),
/// on the owner's machine the thread runs on: the file is the thread's to
/// write there (read before anything runs), the studio gives back its
/// standard output as bytes, and they land whole, binary and all, staged
/// a chunk at a time past 1 MiB, over the version read: said back by its
/// path, size and hash, never inline. A failing run's output is written
/// too. Nothing runs where the file may not be written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_output_file_lands_whole_in_the_threads_own_folder_and_never_inline() {
    use base64::Engine as _;
    use pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE;
    use sha2::Digest as _;
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE];
    let mut w = World::open("integrations-output-file", &features, Runs::LaptopSaves).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();

    // Binary, past 1 MiB: staged in chunks, whole.
    let bytes: Vec<u8> = (0..(2 * 1024 * 1024 + 4321)).map(|n: u32| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let resolved = "/work/runner/out/logs.zip";
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["run", "download", "42"], "output_file": "out/logs.zip" })).await;
    let stat = laptop_stats(&mut w, resolved, None).await;
    assert_eq!(stat.args.path, "out/logs.zip", "a path not absolute: in the thread's own folder, as its node resolves it");
    assert!(matches!(&stat.authority, pill_proto::wire::WriteAuthority::Scoped { thread: Some(t), .. } if *t == w.thread), "{:?}", stat.authority);
    let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
    let IntegrationOp::Exec { raw_stdout, max_output_bytes, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(*raw_stdout && *max_output_bytes == 8 * 1024 * 1024, "{:?}", order.op);
    let ran = IntegrationRunOutput { exit_code: Some(0), stdout: String::new(), stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)), stdout_spool: None, stdout_spool_error: None, stderr: "warn\n".into(), truncated: false, duration_ms: 12, live_view_url: None };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
    let (kept, chunks, commit) = laptop_saves(&mut w).await;
    assert_eq!(kept, bytes, "every byte, as given");
    assert_eq!(chunks, 3, "1 MiB at a time");
    assert_eq!(commit.args.expected_version, Some(pill_proto::node_files::FileVersion::absent()), "only over the version read before the run");
    assert!(!commit.args.without_snapshot, "an owner's machine keeps what it replaces");
    let result = w.result(&call).await;
    assert_eq!(result.error, None, "{result:?}");
    let answer: Value = serde_json::from_str(&result.content).unwrap();
    let sha: String = sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(answer["output_file"], json!(resolved), "{answer}");
    assert_eq!((answer["bytes"].as_u64(), answer["sha256"].as_str(), answer["exit_code"].as_i64(), answer["stderr"].as_str()), (Some(bytes.len() as u64), Some(sha.as_str()), Some(0), Some("warn\n")), "{answer}");
    assert!(answer.get("stdout").is_none(), "never inline: {answer}");

    // A failing run's output is its own to read: written all the same.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["api", "repos/o/r/tarball"], "output_file": "out/fail.bin", "output_kb": 16 })).await;
    laptop_stats(&mut w, "/work/runner/out/fail.bin", None).await;
    let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
    assert!(matches!(&order.op, IntegrationOp::Exec { raw_stdout: true, max_output_bytes, .. } if *max_output_bytes == 16 * 1024), "{:?}", order.op);
    let ran = IntegrationRunOutput { exit_code: Some(22), stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(b"\x00\xffnot found")), stderr: "HTTP 404".into(), truncated: true, ..IntegrationRunOutput::default() };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
    let (kept, chunks, _) = laptop_saves(&mut w).await;
    assert_eq!((kept.as_slice(), chunks), (&b"\x00\xffnot found"[..], 1));
    let answer: Value = serde_json::from_str(&w.result(&call).await.content).unwrap();
    assert_eq!((answer["exit_code"].as_i64(), answer["bytes"].as_u64()), (Some(22), Some(11)), "{answer}");
    assert!(answer["note"].as_str().is_some_and(|note| note.contains("16 KB of stdout") && note.contains("`output_kb` (up to 8192)")), "{answer}");

    // Refused before anything is asked of any machine: a path that climbs
    // out, a home folder's, one no one saves, one not text.
    for (bad, said) in [("../x.bin", "`..`"), ("~/x.bin", "never `~`"), ("repo/.git/config", "never written"), ("out/", "never a folder")] {
        let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "output_file": bad })).await;
        assert!(why.contains(said), "{bad}: {why}");
    }
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "output_file": 7 })).await.contains("as text"));
    // The laptop refuses the file (its folder missing, a link out of the
    // thread's folder): the studio runs nothing.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "output_file": "missing/dir/x.bin" })).await;
    laptop_stats(&mut w, "", Some("missing/dir/x.bin: its folder does not exist")).await;
    let why = w.result(&call).await.error.expect("refused");
    assert!(why.contains("its folder does not exist"), "{why}");
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "the studio runs nothing");
    let _ = (&w.hub, &w.laptop_id);
}

/// Whether `said` gives away any of a cloud browser's live view. Never a bare
/// `wss`: a hub's relay ID is random lowercase letters and digits, and may
/// hold one.
fn says_live_view(said: &str) -> bool {
    ["live_view_url", "wss=", "wss:", "wss%3A", "wss%3a", "-bearer"].iter().any(|token| said.contains(token))
}

#[test]
fn a_live_view_is_told_from_a_relay_id_that_holds_wss() {
    for plain in ["bxn7s5pzlp2pwssmowovecemesrhtbtd", r#"{"hub_id":"bxn7s5pzlp2pwssmowovecemesrhtbtd","live_url":"https://live.browser-use.com/"}"#, "relay: hub bxn7s5pzlp2pwssmowovecemesrhtbtd is up"] {
        assert!(!says_live_view(plain), "{plain}");
    }
    for leaked in ["https://live.browser-use.com/?wss=x", "https://live.browser-use.com/#wss=x", "wss%3A%2F%2Fx", "wss%3a%2f%2fx", "wss://x/devtools", r#"{"live_view_url":null}"#, "one-bearer"] {
        assert!(says_live_view(leaked), "{leaked}");
    }
}

/// A cloud browser's live view its machine looked up
/// (`itm_01MAD808XZT0M6FFJDTN4H86GZ`): asked for until the hub holds one,
/// and never in the call's answer, the file it writes or the record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cloud_browsers_live_view_is_asked_for_once_and_never_said_to_the_agent() {
    use pill_proto::integrations_exec::{LiveViewUrl, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE};
    const LIVE_1: &str = "https://live.browser-use.com/?wss=wss%3A%2F%2Fone-bearer";
    const LIVE_2: &str = "https://live.browser-use.com/?wss=wss%3A%2F%2Ftwo-bearer";
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE];
    let mut w = World::open_with("integrations-live-view", &features, Runs::LaptopSaves, |hub, root, _| {
        let to = root.join("integrations/agent-browser");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(plugins().join("integrations/agent-browser/pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("agent-browser", &studio, None, "standard");
    let asked = |order: &IntegrationOrder| match &order.op {
        IntegrationOp::Exec { run, .. } => {
            assert_eq!(run.integration_id, "agent-browser", "the id the node knows it by");
            run.resolve_browser_use_live_view
        }
        other => panic!("{other:?}"),
    };
    let found = |url: &str, out: IntegrationRunOutput| IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(0), live_view_url: Some(LiveViewUrl::new(url.into())), ..out });
    let private = |said: &str| assert!(!says_live_view(said), "{said}");

    // A local run asks for none.
    let call = w.call(EXEC_TOOL, json!({ "integration": "agent-browser", "args": ["open", "https://example.com"] })).await;
    let order = w.studio_runs_for(&call, "opened").await;
    assert!(!asked(&order));
    assert_eq!(w.result(&call).await.error, None);

    // A cloud browser's first run does; its answer says nothing of it.
    let call = w.call(EXEC_TOOL, json!({ "integration": "agent-browser", "args": ["-p", "browser-use", "open", "https://example.com"] })).await;
    let order = w.studio_answers(found(LIVE_1, IntegrationRunOutput { stdout: "opened".into(), ..IntegrationRunOutput::default() })).await;
    assert!(asked(&order));
    let result = w.result(&call).await;
    assert_eq!(result.error, None);
    private(&format!("{result:?}"));
    let answer: Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!((answer["exit_code"].as_i64(), answer["stdout"].as_str()), (Some(0), Some("opened")));

    // Held now: the next run asks for none.
    let call = w.call(EXEC_TOOL, json!({ "integration": "agent-browser", "args": ["-p", "browser-use", "snapshot"] })).await;
    let order = w.studio_runs_for(&call, "tree").await;
    assert!(!asked(&order));
    assert_eq!(w.result(&call).await.error, None);

    // Another session's, its output written to a file: in neither.
    let call = w.call(EXEC_TOOL, json!({ "integration": "agent-browser", "args": ["-p", "browser-use", "--session", "two", "snapshot"], "output_file": "out/tree.txt" })).await;
    laptop_stats(&mut w, "/work/runner/out/tree.txt", None).await;
    let order = w.studio_answers(found(LIVE_2, IntegrationRunOutput { stdout_base64: Some("dHJlZQ==".into()), ..IntegrationRunOutput::default() })).await;
    assert!(asked(&order));
    let (kept, ..) = laptop_saves(&mut w).await;
    assert_eq!(kept, b"tree");
    let result = w.result(&call).await;
    assert_eq!(result.error, None);
    private(&format!("{result:?}"));

    // The record keeps each viewer without its query.
    let rows = w.client.get("rows", json!({ "kind": "integration_session" }));
    let viewers: Vec<Option<&str>> = rows.as_array().unwrap().iter().map(|row| row["row"]["live_url"].as_str()).collect();
    assert_eq!(viewers, [Some("https://live.browser-use.com/"); 2], "{rows}");
    private(&rows.to_string());
    private(&serde_json::to_string(&w.client.events()).unwrap());
    private(&w.hub.log_text());
}

/// `output_file` fails closed before anything runs: on a studio from
/// before output files, for a thread whose machine saves no files, for a
/// thread in an Isolated VM, for an archived thread, and for an
/// integration that bounds how long Pill keeps its data. The studio is
/// asked nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_output_file_is_refused_before_anything_runs_where_it_cannot_land() {
    use pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE;
    let older = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let newer = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE];

    // A studio from before output files.
    let mut w = World::open("integrations-output-file-older", &older, Runs::LaptopSaves).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin" })).await;
    assert!(why.contains("from before integration output files"), "{why}");
    studio_never_asked(&mut w).await;
    drop(w);

    // A laptop from before saving files.
    let mut w = World::open("integrations-output-file-no-save", &newer, Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin" })).await;
    assert!(why.contains("from before saving files"), "{why}");
    studio_never_asked(&mut w).await;
    // An archived thread writes none.
    let thread = w.thread.clone();
    w.client.done("thread.archive", json!({ "thread": thread }));
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin" })).await;
    let refused = tokio::time::timeout(QUICK, w.laptop.until("the call's result", |frame| result_of(frame, &call))).await;
    if let Ok(result) = refused {
        assert!(result.error.is_some(), "an archived thread writes no `output_file`: {}", result.content);
    }
    studio_never_asked(&mut w).await;
    drop(w);

    // A thread in an Isolated VM.
    let mut w = World::open("integrations-output-file-vm", &newer, Runs::VmOnLaptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin" })).await;
    assert!(why.contains("isolated VM"), "{why}");
    studio_never_asked(&mut w).await;
    drop(w);

    // An integration that bounds how long Pill keeps its data.
    let mut w = World::open_with("integrations-output-file-retention", &newer, Runs::LaptopSaves, |hub, plugins, _| {
        let file = plugins.join("integrations").join("github").join("pill-plugin.json");
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        manifest["retention"] = json!({ "purge_on_disconnect": true, "derived_max_days": 30, "terms_url": "https://docs.github.com/site-policy" });
        std::fs::write(&file, manifest.to_string()).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin" })).await;
    assert!(why.contains("bounds how long Pill keeps its data"), "{why}");
    studio_never_asked(&mut w).await;
}

/// The studio is sent no order.
async fn studio_never_asked(w: &mut World) {
    assert!(tokio::time::timeout(Duration::from_millis(300), w.studio.until("an order it was never sent", order_of)).await.is_err(), "the studio runs nothing");
}

fn inputs_features() -> [&'static str; 6] {
    use pill_proto::integrations_exec::INTEGRATION_EXEC_INPUT_FILES_FEATURE;
    [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUN_FOLDER_FEATURE, INTEGRATION_EXEC_INPUT_FILES_FEATURE]
}

/// The laptop gives what a call's `input_files` name out of `own`, until the
/// call is answered: its result, and how much was asked of the laptop.
/// `unsized_listing`: its listings say every file is empty.
async fn laptop_gives(laptop: &mut StandIn, thread: &ThreadId, own: &Path, call: &str, unsized_listing: bool) -> (ToolResult, usize) {
    let mut asked = 0;
    loop {
        // Nothing more after some were given: the run was sent, not refused.
        let waited = format!("a file asked for ({asked} given), or {call}'s result");
        let (done, answer) = tokio::time::timeout(QUICK, laptop.until(&waited, |frame| match result_of(frame, call) {
            Some(result) => Some((Some(result), None)),
            None => common::reads_inputs(Some(own), thread, frame).map(|answer| (None, Some(answer))),
        }))
        .await
        .expect("in time");
        if let Some(result) = done {
            return (result, asked);
        }
        asked += 1;
        let mut answer = answer.unwrap();
        if let (true, NodeFrame::FolderPage(page)) = (unsized_listing, &mut answer) {
            page.entries.iter_mut().for_each(|entry| entry.size = 0);
        }
        laptop.send(&answer).await;
    }
}

/// The studio takes a run's files, and runs it or lets go of them: what it
/// was given, and the run, where one came.
async fn studio_takes(studio: &mut StandIn) -> (common::InputsTaken, Option<IntegrationOp>) {
    let mut taken = common::InputsTaken::default();
    loop {
        let order = tokio::time::timeout(QUICK, studio.until("a run's files, or the run", order_of)).await.expect("the studio is asked");
        let staged = taken.take(&order.op);
        let ran = staged.is_none();
        let result = staged.unwrap_or_else(|| IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(0), stdout: "deployed\n".into(), duration_ms: 3, ..IntegrationRunOutput::default() }));
        studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
        if ran || taken.released {
            return (taken, ran.then_some(order.op));
        }
    }
}

/// `integration_exec`'s `input_files` (`itm_01MAV1TTW6DE80AX90GWEYV67J`): a
/// folder with its dot folders, one remapped, a file and an empty one, read
/// out of the thread's own folder and given to the run on the studio in its
/// order, byte for byte, and counted in the answer. A run given none is
/// sent as before and says nothing of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_runs_input_files_reach_the_machine_that_runs_it() {
    let mut w = World::open("integrations-input-files", &inputs_features(), Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let own = Scratch::new("integrations-input-files-own");
    let raw: Vec<u8> = (0..=255u8).cycle().take(3_000).collect();
    common::made_under(&own.dir, &[(".cloudflare/output/v1/config.json", b"{}"), (".cloudflare/output/v1/static/index.html", "h\u{e9}".as_bytes()), (".cloudflare/output/empty", b""), ("apps/site/dist/build/app.bin", &raw), ("notes.txt", b"n")]);
    let inputs = json!([".cloudflare/output", { "from": "apps/site/dist", "to": "." }, { "from": "./notes.txt", "to": "docs/notes.md" }]);
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["release", "upload", "v1", "docs/notes.md"], "input_files": inputs })).await;
    let ((result, _), (taken, op)) = tokio::join!(laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false), studio_takes(&mut w.studio));
    assert_eq!(result.error, None, "{result:?}");
    let want: Vec<(&str, &[u8])> = vec![(".cloudflare/output/empty", b""), (".cloudflare/output/v1/config.json", b"{}"), (".cloudflare/output/v1/static/index.html", "h\u{e9}".as_bytes()), ("build/app.bin", &raw), ("docs/notes.md", b"n")];
    assert_eq!(taken.files.iter().map(|(path, bytes)| (path.as_str(), bytes.as_slice())).collect::<Vec<_>>(), want);
    assert_eq!(taken.pieces, 0, "small: in the order itself");
    assert!(matches!(op, Some(IntegrationOp::Exec { run, .. }) if run.proxied && !run.disallow_input_files));
    let answer: Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!((answer["staged_files"].as_u64(), answer["staged_bytes"].as_u64(), answer["stdout"].as_str()), (Some(5), Some(2 + 3 + 3_000 + 1), Some("deployed\n")), "{answer}");

    for none in [json!([]), Value::Null] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "input_files": none })).await;
        let ((result, asked), (taken, _)) = tokio::join!(laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false), studio_takes(&mut w.studio));
        let answer: Value = serde_json::from_str(&result.content).unwrap();
        assert!(asked == 0 && taken.files.is_empty() && answer.get("staged_files").is_none() && answer.get("staged_bytes").is_none(), "{answer}");
    }
    let _ = (&w.hub, &w.laptop_id);
}

/// A call of the laptop's own on what the laptop keeps, until it is answered:
/// its result, how many files were asked for, and the run, where one came.
async fn laptop_runs_its_own(w: &mut World, own: &Path, args: Value) -> (ToolResult, usize, Option<IntegrationOp>) {
    let call = w.call(EXEC_TOOL, args).await;
    let (thread, mut taken, mut asked, mut ran) = (w.thread.clone(), common::InputsTaken::default(), 0, None);
    loop {
        let waited = format!("a file asked for ({asked} given), the run, or {call}'s result");
        let (done, order, answer) = tokio::time::timeout(QUICK, w.laptop.until(&waited, |frame| match (result_of(frame, &call), order_of(frame)) {
            (None, None) => common::reads_inputs(Some(own), &thread, frame).map(|answer| (None, None, Some(answer))),
            (done, order) => Some((done, order, None)),
        }))
        .await
        .expect("in time");
        if let Some(result) = done {
            return (result, asked, ran);
        }
        if let Some(answer) = answer {
            asked += 1;
            w.laptop.send(&answer).await;
        }
        if let Some(order) = order {
            let result = taken.take(&order.op).unwrap_or_else(|| {
                ran = Some(order.op.clone());
                IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(0), stdout: "done\n".into(), duration_ms: 3, ..IntegrationRunOutput::default() })
            });
            w.laptop.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
        }
    }
}

/// `#80541` P1-1: a call given `input_files` is held in the OS's sandbox on
/// its own machine too, its words with it, and nothing else about it is a
/// call from elsewhere's: it runs with other machines turned off, and at its
/// grant past the level those are held to. Given none, it runs as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machines_own_run_is_held_when_it_is_given_files() {
    let mut w = World::open_with("integrations-input-files-local", &inputs_features(), Runs::LaptopHosts, |hub, root, _| {
        let at = root.join("integrations/github/pill-plugin.json");
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(&at).unwrap()).unwrap();
        manifest["runtime"]["proxy_max_tier"] = json!("read_only");
        std::fs::write(&at, manifest.to_string()).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let laptop = w.laptop_id.clone();
    let connection = w.client.created("integration.connect", json!({ "integration_id": "github", "default_node": laptop }));
    let profile = w.client.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    w.hub.signed_in(&profile);
    w.grant("github", "standard");
    let own = Scratch::new("integrations-input-files-local-own");
    common::made_under(&own.dir, &[("dist/app.js", b"x")]);
    let upload = |last: &str, given: bool| {
        let mut args = json!({ "integration": "github", "args": ["release", "upload", "v1", last] });
        if given {
            args["input_files"] = json!(["dist"]);
        }
        args
    };
    for reached in [true, false] {
        w.client.done("integration.update", json!({ "connection": connection, "proxy_allowed": reached }));
        let (result, asked, op) = laptop_runs_its_own(&mut w, &own.dir, upload("dist/app.js", true)).await;
        assert_eq!(result.error, None, "{result:?}");
        let Some(IntegrationOp::Exec { run, input_files, .. }) = op else { panic!("{op:?}") };
        assert!(run.proxied && !run.disallow_input_files && !run.allowed_hosts.is_empty(), "held, and its own hosts reached: {run:?}");
        assert_eq!(run.run_folder, None, "it starts where its files are put");
        assert!(asked > 0 && input_files.iter().map(|file| file.path.as_str()).eq(["dist/app.js"]), "{input_files:?}");

        // A path of the machine's: refused with no file read, saying why here.
        let (result, asked, op) = laptop_runs_its_own(&mut w, &own.dir, upload("/etc/hosts", true)).await;
        let why = result.error.unwrap_or_default();
        assert!(asked == 0 && op.is_none() && why.contains("`/etc/hosts` names a path outside this run's own folder") && why.contains("A call given `input_files` is held"), "{why}");

        // Nor does one start in another folder than its files': none is read.
        let mut both = upload("dist/app.js", true);
        both["folder"] = json!("dist");
        let (result, asked, op) = laptop_runs_its_own(&mut w, &own.dir, both).await;
        let why = result.error.unwrap_or_default();
        assert!(asked == 0 && op.is_none() && why.contains("`folder` or `input_files`, never both"), "{why}");

        let (result, _, op) = laptop_runs_its_own(&mut w, &own.dir, upload("/etc/hosts", false)).await;
        assert_eq!(result.error, None, "{result:?}");
        assert!(matches!(&op, Some(IntegrationOp::Exec { run, .. }) if !run.proxied && run.argv.last().is_some_and(|word| word == "/etc/hosts")), "given none, as before: {op:?}");
    }
    studio_never_asked(&mut w).await;
    let _ = (&w.hub, &w.studio_id);
}

/// A machine that can hold no run in its OS's sandbox is given no files by
/// its own threads either, and none is read; without them it runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_that_cannot_hold_a_run_is_given_no_files() {
    use pill_proto::integrations_exec::INTEGRATION_EXEC_INPUT_FILES_FEATURE;
    let mut w = World::open("integrations-input-files-unheld", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_INPUT_FILES_FEATURE], Runs::LaptopHosts).await;
    let laptop = w.laptop_id.clone();
    w.connect("github", &laptop, Some(("Work", "work")), "standard").unwrap();
    let own = Scratch::new("integrations-input-files-unheld-own");
    common::made_under(&own.dir, &[("dist/app.js", b"x")]);
    let (result, asked, op) = laptop_runs_its_own(&mut w, &own.dir, json!({ "integration": "github", "args": ["pr", "list"], "input_files": ["dist"] })).await;
    let why = result.error.unwrap_or_default();
    assert!(asked == 0 && op.is_none() && why.contains("in its own sandbox") && why.contains("A call given `input_files` is held"), "{why}");
    let (result, _, op) = laptop_runs_its_own(&mut w, &own.dir, json!({ "integration": "github", "args": ["pr", "list"] })).await;
    assert!(result.error.is_none() && matches!(&op, Some(IntegrationOp::Exec { run, .. }) if !run.proxied), "{result:?}: {op:?}");
    let _ = (&w.hub, &w.studio_id);
}

/// More than an order carries is staged on the studio first, 1 MiB at a
/// time, each file held to its SHA-256, then named by its token alone:
/// known from the listing, or only found out as the files are read. The
/// token is never said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn large_input_files_are_staged_a_piece_at_a_time_before_the_run() {
    let mut w = World::open("integrations-input-files-large", &inputs_features(), Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let own = Scratch::new("integrations-input-files-large-own");
    let bytes = |len: u32, by: u32| (0..len).map(|n| (n.wrapping_mul(by) >> 13) as u8).collect::<Vec<u8>>();
    let (a, b) = (bytes(3 << 20, 2_654_435_761), bytes((5 << 20) / 2 + 77, 2_246_822_519));
    common::made_under(&own.dir, &[("dist/a.bin", &a), ("dist/b.bin", &b), ("dist/c/empty", b""), ("dist/z.txt", b"z")]);
    for unsized_listing in [false, true] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["release", "upload", "v1"], "input_files": ["dist"] })).await;
        let ((result, _), (taken, op)) = tokio::join!(laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, unsized_listing), studio_takes(&mut w.studio));
        assert_eq!(result.error, None, "{result:?}");
        assert!(taken.pieces >= 8 && !taken.released, "{} pieces", taken.pieces);
        assert_eq!(taken.files.keys().collect::<Vec<_>>(), ["dist/a.bin", "dist/b.bin", "dist/c/empty", "dist/z.txt"]);
        assert!(taken.files["dist/a.bin"] == a && taken.files["dist/b.bin"] == b && taken.files["dist/c/empty"].is_empty() && taken.files["dist/z.txt"] == b"z", "every byte");
        assert!(matches!(op, Some(IntegrationOp::Exec { input_files, input_spool: Some(_), .. }) if input_files.is_empty()));
        let answer: Value = serde_json::from_str(&result.content).unwrap();
        assert_eq!((answer["staged_files"].as_u64(), answer["staged_bytes"].as_u64()), (Some(4), Some((a.len() + b.len() + 1) as u64)), "{answer}");
        studio_never_asked(&mut w).await;
    }
    for said in [serde_json::to_string(&w.client.events()).unwrap(), w.hub.log_text()] {
        assert!(!said.contains(common::INPUTS_TOKEN), "its token is never said");
    }
    let _ = (&w.hub, &w.laptop_id);
}

/// What `input_files` may not name is refused with the studio never asked;
/// what is wrong with how they are named, at read-only, or where the studio
/// runs a pill.dev from before them, before the laptop is asked for a thing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn input_files_that_may_not_be_given_run_nothing() {
    let mut w = World::open("integrations-input-files-refused", &inputs_features(), Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let own = Scratch::new("integrations-input-files-refused-own");
    common::made_under(&own.dir, &[("dist/a", b"a"), ("other/A", b"A"), ("linked/a", b"a"), (".ssh/id_ed25519", b"key"), ("one.txt", b"1")]);
    common::made_under(&own.dir, &[("app/a", b"a"), ("app/inner/.npmrc", b"//r/:_authToken=t"), ("app/inner/b", b"b"), ("repo/.git/config", b"[core]"), ("env/.env.local", b"A=1"), ("conf/src/Tool.Config.ts", b"x"), ("root/package.json", b"{}")]);
    #[cfg(unix)]
    std::os::unix::fs::symlink(own.dir.join("one.txt"), own.dir.join("linked/link")).unwrap();
    std::fs::create_dir_all(own.dir.join("empty/inner")).unwrap();
    for n in 0..=512 {
        common::made_under(&own.dir, &[(&format!("many/{n}"), b"")]);
    }
    common::made_under(&own.dir, &[(&format!("deep/{}/f", ["d"; 17].join("/")), b"")]);
    std::fs::create_dir_all(own.dir.join("huge")).unwrap();
    std::fs::File::create(own.dir.join("huge/sparse")).unwrap().set_len((64 << 20) + 1).unwrap();
    let outside = Scratch::new("integrations-input-files-outside");
    common::made_under(&outside.dir, &[("x", b"x")]);
    let outside = outside.dir.to_str().unwrap().to_owned();
    for (inputs, why) in [
        #[cfg(unix)]
        (json!(["linked"]), "holds a link, linked/link"),
        (json!(["empty"]), "holds no files"),
        (json!(["many"]), "at most 512 files"),
        (json!(["deep"]), "deep"),
        (json!(["huge"]), "more than 64 MiB"),
        (json!(["missing"]), "could not be read"),
        (json!([{ "from": outside, "to": "x" }]), "is not inside a place this request may read"),
        (json!([{ "from": "one.txt", "to": "." }]), "is a file"),
        (json!(["one.txt/"]), "is a file"),
        (json!(["dist", { "from": "other", "to": "dist" }]), "would land"),
        // A login in a folder: refused whole, naming the folder as the call
        // does and never what is in it.
        (json!(["app"]), "app/inner holds a key, a login"),
        (json!([{ "from": "app", "to": "." }]), "app/inner holds a key, a login"),
        (json!(["app/inner"]), "app/inner holds a key, a login"),
        // What no run is given, and what this one's manifest blocks, found in
        // a folder or by where it would go.
        (json!(["repo"]), "\"repo/.git\" is never put in a run's folder"),
        (json!(["env"]), "\"env/.env.local\" is never put in a run's folder"),
        (json!(["conf"]), "\"conf/src/Tool.Config.ts\" is blocked for this integration"),
        (json!([{ "from": "root", "to": "." }]), "\"package.json\" is blocked for this integration"),
    ] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "input_files": inputs })).await;
        let (result, asked) = laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false).await;
        let said = result.error.unwrap_or_else(|| panic!("not refused: {inputs}"));
        assert!(said.contains(why) && asked > 0, "{inputs}: {said}");
        assert!(!why.contains("a login") || !said.contains("npmrc"), "never which: {said}");
    }
    let unasked = async |w: &mut World, inputs: Value| {
        let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "input_files": inputs })).await;
        let (result, asked) = laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false).await;
        assert_eq!(asked, 0, "the laptop is asked for nothing: {inputs}");
        result.error.unwrap_or_else(|| panic!("not refused: {inputs}"))
    };
    assert!(unasked(&mut w, json!(["../x"])).await.contains("`input_files`"));
    // Keys and logins, by their name alone.
    for keys in [json!([".ssh"]), json!([{ "from": ".ssh/id_ed25519", "to": "x" }])] {
        assert!(unasked(&mut w, keys).await.contains("is never read"));
    }
    assert!(unasked(&mut w, json!("dist")).await.contains("is a list"));
    // Named to go where none may, before one is read.
    for (named, why) in [(json!(["repo/.git"]), "never put"), (json!([".env"]), "never put"), (json!([{ "from": "one.txt", "to": "x/BUNFIG.toml" }]), "never put"), (json!(["tool.config.ts"]), "blocked for this integration"), (json!([{ "from": "one.txt", "to": "package.json" }]), "blocked for this integration")] {
        let said = unasked(&mut w, named).await;
        assert!(said.contains(why), "{said}");
    }
    studio_never_asked(&mut w).await;

    // Read-only, by the grant and by the profile alone.
    w.grant("github", "read_only");
    assert!(unasked(&mut w, json!(["dist"])).await.contains("takes no `input_files` at read-only"));
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"] })).await;
    let order = w.studio_runs_for(&call, "").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.disallow_input_files), "the node is told to refuse any: {:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);
    w.grant("github", "standard");
    let viewer = w.client.created("integration.profile_add", json!({ "integration_id": "github", "name": "Viewer", "slug": "viewer", "account_label": "octo", "capability_tier": "read_only" }));
    w.hub.signed_in(&viewer);
    w.grant("github", "standard");
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "profile": "viewer", "args": ["pr", "list"], "input_files": ["dist"] })).await;
    let (result, asked) = laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false).await;
    assert!(asked == 0 && result.error.as_deref().is_some_and(|why| why.contains("takes no `input_files` at read-only")), "{result:?}");
    studio_never_asked(&mut w).await;
    let _ = (&w.hub, &w.laptop_id);
}

/// A manifest that does not say its runs may be given files
/// (`runtime.allow_input_files`) refuses any before one is read, and its
/// machine is told to refuse them again; Cloudflare's own takes a build and
/// blocks the project files `cf` would run as code.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn input_files_are_for_integrations_whose_manifest_takes_them() {
    let mut w = World::open_with("integrations-input-files-opt-in", &inputs_features(), Runs::Laptop, |hub, root, _| {
        let to = root.join("integrations/cloudflare");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(plugins().join("integrations/cloudflare/pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    let own = Scratch::new("integrations-input-files-opt-in-own");
    common::made_under(&own.dir, &[
        (".cloudflare/output/v1/config.json", b"{}"),
        (".cloudflare/output/v1/workers/default/bundle/package.json", b"{}"),
        ("site/index.html", b"hi"),
        ("wrangler.jsonc", b"{}"),
        ("app/src/cloudflare.config.ts", b"x"),
        ("root/package.json", b"{}"),
    ]);

    w.connect("aws", &studio, Some(("Work", "work")), "standard").unwrap();
    let call = w.call(EXEC_TOOL, json!({ "integration": "aws", "args": ["s3", "ls"], "input_files": ["site"] })).await;
    let (result, asked) = laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false).await;
    assert!(asked == 0 && result.error.as_deref().is_some_and(|why| why.contains("runtime.allow_input_files")), "{result:?}");
    let call = w.call(EXEC_TOOL, json!({ "integration": "aws", "args": ["s3", "ls"] })).await;
    let order = w.studio_runs_for(&call, "").await;
    assert!(matches!(&order.op, IntegrationOp::Exec { run, .. } if run.disallow_input_files), "{:?}", order.op);
    assert_eq!(w.result(&call).await.error, None);

    w.connect("cloudflare", &studio, Some(("Work", "work")), "standard").unwrap();
    let call = w.call(EXEC_TOOL, json!({ "integration": "cloudflare", "args": ["zones", "list"], "input_files": [".cloudflare/output", "site", "wrangler.jsonc"] })).await;
    let ((result, _), (taken, op)) = tokio::join!(laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false), studio_takes(&mut w.studio));
    assert_eq!(result.error, None, "{result:?}");
    assert_eq!(taken.files.keys().collect::<Vec<_>>(), [".cloudflare/output/v1/config.json", ".cloudflare/output/v1/workers/default/bundle/package.json", "site/index.html", "wrangler.jsonc"]);
    let Some(IntegrationOp::Exec { run, .. }) = op else { panic!("{op:?}") };
    assert!(!run.disallow_input_files && run.blocked_input_files.iter().any(|entry| entry == "cloudflare.config.ts"), "its machine holds them again: {:?}", run.blocked_input_files);
    for (inputs, read) in [
        (json!(["cloudflare.config.ts", "site"]), false),
        (json!([{ "from": "site/index.html", "to": "a/cloudflare.config.mjs" }]), false),
        (json!([{ "from": "site/index.html", "to": "package.json" }]), false),
        (json!(["app"]), true),
        (json!([{ "from": "root", "to": "." }]), true),
    ] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "cloudflare", "args": ["zones", "list"], "input_files": inputs })).await;
        let (result, asked) = laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false).await;
        assert!((asked > 0) == read && result.error.as_deref().is_some_and(|why| why.contains("is blocked for this integration")), "{inputs}: {result:?}");
    }
    studio_never_asked(&mut w).await;
    let _ = (&w.hub, &w.laptop_id);
}

/// The machine a run goes to given to another, or its access taken away,
/// while the run's files are read: nothing is sent to it. A profile moved is
/// signed in to again where it went, so only its machine has changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_changed_while_input_files_are_read_runs_nothing() {
    for (revoked, why) in [(false, "changed while `input_files` were read"), (true, "is no longer paired")] {
        let mut w = World::open(if revoked { "integrations-input-files-revoked" } else { "integrations-input-files-moved" }, &inputs_features(), Runs::Laptop).await;
        let studio = w.studio_id.clone();
        let profile = w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
        let own = Scratch::new("integrations-input-files-moved-own");
        common::made_under(&own.dir, &[("dist/a", b"a")]);
        let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "input_files": ["dist"] })).await;
        let first = tokio::time::timeout(QUICK, w.laptop.until("the first file asked for", |frame| common::reads_inputs(Some(&own.dir), &w.thread, frame))).await.expect("in time");
        if revoked {
            w.client.done("node.revoke", json!({ "node": studio }));
        } else {
            let laptop = w.laptop_id.clone();
            w.client.done("integration.profile_update", json!({ "profile": profile, "node": laptop }));
            w.hub.signed_in(&profile);
        }
        w.laptop.send(&first).await;
        let (result, _) = laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false).await;
        assert!(result.error.as_deref().is_some_and(|said| said.contains(why)), "{why}: {result:?}");
        if !revoked {
            studio_never_asked(&mut w).await;
        }
        let _ = &w.hub;
    }
}

/// A run given files and writing an `output_file`: where that lands is
/// looked at, and its lease minted, only once the files are ready, so the
/// time they took is none of the lease's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_output_file_is_leased_once_the_input_files_are_ready() {
    let features: Vec<&str> = inputs_features().into_iter().chain([pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE]).collect();
    let mut w = World::open("integrations-input-files-lease", &features, Runs::LaptopSaves).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let own = Scratch::new("integrations-input-files-lease-own");
    common::made_under(&own.dir, &[("dist/a", b"a"), ("dist/b", b"b")]);
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "input_files": ["dist"], "output_file": "out.json" })).await;
    let mut read = 0;
    let stat = loop {
        let (stat, answer) = tokio::time::timeout(QUICK, w.laptop.until("a file asked for, or where the output lands", |frame| match frame {
            HubFrame::FileStat(order) => Some((Some(order.clone()), None)),
            frame => common::reads_inputs(Some(&own.dir), &w.thread, frame).map(|answer| (None, Some(answer))),
        }))
        .await
        .expect("in time");
        match (stat, answer) {
            (Some(stat), _) => break stat,
            (_, Some(answer)) => {
                read += 1;
                w.laptop.send(&answer).await;
            }
            _ => unreachable!(),
        }
    };
    assert_eq!(read, 3, "the folder and both its files first");
    // Not the thread's to write: refused, nothing run.
    let reply = pill_proto::node_files::FileStatReply { path: "/work/out.json".into(), version: pill_proto::node_files::FileVersion::absent(), writable: false, media_type: None, lease_epoch: None };
    w.laptop.send(&NodeFrame::FileStatResult(pill_proto::wire::FileStatResult { id: stat.id, reply: Some(reply), error: None })).await;
    let result = w.result(&call).await;
    assert!(result.error.as_deref().is_some_and(|why| why.contains("is not this thread's to write")), "{result:?}");
    studio_never_asked(&mut w).await;
    let _ = (&w.hub, &w.laptop_id);
}

/// The thread's access lowered while its files are read: the run planned on
/// the access it had is not sent, and what was staged for it is let go of.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn access_lowered_while_input_files_are_read_runs_nothing() {
    let mut w = World::open("integrations-input-files-lowered", &inputs_features(), Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let own = Scratch::new("integrations-input-files-lowered-own");
    common::made_under(&own.dir, &[("dist/a.bin", &vec![1u8; (4 << 20) + 5])]);
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["release", "upload", "v1"], "input_files": ["dist"] })).await;
    // Lowered once the hub asks for the first of them, so the run is planned
    // on what it had, and before the laptop answers.
    let first = tokio::time::timeout(QUICK, w.laptop.until("the first file asked for", |frame| common::reads_inputs(Some(&own.dir), &w.thread, frame))).await.expect("in time");
    w.grant("github", "read_only");
    w.laptop.send(&first).await;
    let ((result, _), (taken, ran)) = tokio::join!(laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false), studio_takes(&mut w.studio));
    assert!(result.error.as_deref().is_some_and(|why| why.contains("changed while `input_files` were read")), "{result:?}");
    assert!(ran.is_none() && taken.released, "never run, and let go of");
    let _ = (&w.hub, &w.laptop_id);
}

/// A studio that says nothing of `input_files` is told to update before one
/// file is read, and runs a call without them as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_from_before_input_files_is_sent_none() {
    let older = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut w = World::open("integrations-input-files-older", &older, Runs::Laptop).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let own = Scratch::new("integrations-input-files-older-own");
    common::made_under(&own.dir, &[("dist/a", b"a")]);
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "input_files": ["dist"] })).await;
    let (result, asked) = laptop_gives(&mut w.laptop, &w.thread, &own.dir, &call, false).await;
    assert_eq!((result.error.as_deref(), asked), (Some("the studio runs a pill.dev from before integration input files: update pill.dev on that machine, then retry"), 0));
    studio_never_asked(&mut w).await;
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"] })).await;
    w.studio_runs_for(&call, "").await;
    assert_eq!(w.result(&call).await.error, None);
    let _ = (&w.hub, &w.laptop_id);
}

/// Step 4 (Review 1 P2-1, P2-2): once the program ran, an `output_file`
/// that cannot be written is said with how the run ended, never as if it
/// never ran. The file changed while it ran (`Conflict`): its stage is
/// dropped. A newer lease wrote it (`StaleLease`): the node dropped the
/// stage itself, so nothing more is asked of it. The thread made a reader
/// while it ran: the stage is dropped and nothing committed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_output_file_not_written_after_its_run_says_how_the_run_ended() {
    use pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE;
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE];
    let mut w = World::open_in_project("integrations-output-file-after", &features, Runs::LaptopSaves, false).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let any = |_: &IntegrationOrder| true;

    // The file changed while it ran: the stage dropped, the run's end said.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["run", "download", "42"], "output_file": "out/a.bin" })).await;
    laptop_stats(&mut w, "/work/runner/out/a.bin", None).await;
    studio_gives_bytes(&mut w, any, b"\x00\x01bytes", 4).await;
    let served = laptop_serves(&mut w, Commit::Conflict).await;
    assert!(served.commit.is_some() && served.aborted, "committed over a changed file: refused, its stage dropped");
    let why = w.result(&call).await.error.expect("not written");
    assert!(why.starts_with("gh ran (exit 4) but `output_file` was not written: ") && why.contains("changed while the program ran"), "{why}");

    // A newer lease wrote it: the node dropped the stage; nothing more asked.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["run", "download", "43"], "output_file": "out/b.bin" })).await;
    laptop_stats(&mut w, "/work/runner/out/b.bin", None).await;
    studio_gives_bytes(&mut w, any, b"stale", 0).await;
    let served = laptop_serves(&mut w, Commit::Stale).await;
    assert!(served.commit.is_some() && !served.aborted);
    let why = w.result(&call).await.error.expect("not written");
    assert!(why.starts_with("gh ran (exit 0) but `output_file` was not written: ") && why.contains("another save"), "{why}");
    // Read after its result, which it would pass over: no drop followed.
    laptop_saves_nothing_more(&mut w).await;

    // Made a reader while it ran: staged, then dropped, never committed.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["run", "download", "44"], "output_file": "out/c.bin" })).await;
    laptop_stats(&mut w, "/work/runner/out/c.bin", None).await;
    let role = w.project.as_ref().map(|(_, hive)| hive.clone()).expect("its role");
    w.client.done("role.update", json!({ "role": role, "reads_only": true }));
    studio_gives_bytes(&mut w, any, b"late", 9).await;
    let served = laptop_serves(&mut w, Commit::Committed).await;
    assert!(served.commit.is_none() && served.aborted && served.chunks == 1, "staged, dropped, never committed");
    let why = w.result(&call).await.error.expect("not written");
    assert!(why.starts_with("gh ran (exit 9) but `output_file` was not written: ") && why.contains("only reads"), "{why}");
    let _ = (&w.hub, &w.laptop_id);
}

/// The token the studio keeps a large output under.
const KEPT_TOKEN: &str = "00112233445566778899aabbccddeeff";

/// The studio's next order, a run for a file, answered as one whose output
/// it keeps: `spool` as it says it, beside `inline` where given.
async fn studio_keeps(w: &mut World, spool: pill_proto::integrations_exec::OutputSpool, inline: Option<&str>) -> IntegrationOrder {
    let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
    assert!(matches!(&order.op, IntegrationOp::Exec { raw_stdout: true, .. }), "{:?}", order.op);
    let ran = IntegrationRunOutput { exit_code: Some(0), stdout_base64: inline.map(str::to_owned), stdout_spool: Some(spool), stderr: "said\n".into(), duration_ms: 7, ..IntegrationRunOutput::default() };
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
    order
}

/// The studio gives back `bytes` a piece at a time, each read as `cut`
/// leaves it, until the hub has it let go of them: with the last piece
/// where `whole`, else by an order of its own. What it was asked for, as
/// (offset, length, release).
async fn studio_streams(studio: &mut StandIn, bytes: &[u8], whole: bool, cut: impl Fn(u64, Vec<u8>) -> Vec<u8>) -> Vec<(u64, u64, bool)> {
    use base64::Engine as _;
    let mut asked = Vec::new();
    loop {
        let order = tokio::time::timeout(QUICK, studio.until("a piece asked for", order_of)).await.expect("the studio is asked");
        let IntegrationOp::ReadOutputPiece { token, offset, length, release } = &order.op else { panic!("{:?}", order.op) };
        assert_eq!(token, KEPT_TOKEN);
        asked.push((*offset, *length, *release));
        let let_go = *release && *length == 0;
        let piece = if let_go { Vec::new() } else { cut(*offset, bytes[*offset as usize..(*offset + *length) as usize].to_vec()) };
        let size = if let_go { 0 } else { bytes.len() as u64 };
        let result = IntegrationResult::OutputPiece { offset: *offset, size, base64: base64::engine::general_purpose::STANDARD.encode(piece) };
        studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
        if let_go || (whole && *release) {
            return asked;
        }
    }
}

fn sha256_of(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn streaming_features() -> [&'static str; 6] {
    use pill_proto::integrations_exec::{INTEGRATION_EXEC_OUTPUT_FILE_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE};
    [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE]
}

/// `itm_01MAR51101N9H278CDNZ8XX8B2`: an output past 8 MiB (75 s of 48 kHz
/// PCM as base64, in JSON) is asked for whole, up to 64 MiB, read from the
/// studio 1 MiB at a time and staged so on the laptop, let go of with its
/// last piece, and said back by its path, size and hash: never its bytes
/// nor its token. One no larger than an answer holds still comes in it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_output_file_is_streamed_whole_and_never_inline() {
    use base64::Engine as _;
    use pill_proto::integrations_exec::OutputSpool;
    let mut w = World::open("integrations-output-file-stream", &streaming_features(), Runs::LaptopSaves).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();

    let pcm: Vec<u8> = (0..75 * 96_000u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let bytes = json!({ "audio_base64": base64::engine::general_purpose::STANDARD.encode(&pcm), "alignment": { "characters": ["h", "i"], "character_start_times_seconds": [0.0, 74.9] } }).to_string().into_bytes();
    assert!(bytes.len() > 9 * 1024 * 1024, "past what one answer holds");
    let sha = sha256_of(&bytes);
    let resolved = "/work/runner/out/guide.json";
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["run", "download", "42"], "output_file": "out/guide.json" })).await;
    laptop_stats(&mut w, resolved, None).await;
    let order = studio_keeps(&mut w, OutputSpool { token: KEPT_TOKEN.into(), bytes: bytes.len() as u64, sha256: sha.clone() }, None).await;
    assert!(matches!(&order.op, IntegrationOp::Exec { max_output_bytes, .. } if *max_output_bytes == 64 * 1024 * 1024), "{:?}", order.op);
    let (asked, served) = tokio::join!(studio_streams(&mut w.studio, &bytes, true, |_, piece| piece), stand_in_saves(&mut w.laptop, &w.thread, Commit::Committed, None));
    let whole = bytes.len() as u64;
    let want: Vec<(u64, u64, bool)> = (0..whole.div_ceil(1 << 20)).map(|n| (n << 20, (whole - (n << 20)).min(1 << 20), (n + 1) << 20 >= whole)).collect();
    assert_eq!(asked, want, "each piece once, in turn, let go of with the last alone");
    assert!(served.kept == bytes, "every byte, as given");
    assert_eq!(served.chunks, want.len());
    let result = w.result(&call).await;
    assert_eq!(result.error, None, "{result:?}");
    let answer: Value = serde_json::from_str(&result.content).unwrap();
    assert_eq!(answer, json!({ "integration": "github", "profile": "work", "exit_code": 0, "output_file": resolved, "bytes": bytes.len(), "sha256": sha, "stderr": "said\n", "truncated": false, "duration_ms": 7 }));
    for said in [serde_json::to_string(&w.client.events()).unwrap(), w.hub.log_text()] {
        assert!(!said.contains(KEPT_TOKEN), "its token is never said");
    }

    // Asked for more than 8 MiB by name: that much; and one an answer
    // holds comes in it, with nothing more asked of the studio.
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["run", "download", "43"], "output_file": "out/small.bin", "output_kb": 16_384 })).await;
    laptop_stats(&mut w, "/work/runner/out/small.bin", None).await;
    let order = studio_gives_bytes(&mut w, |_| true, b"\x00small", 0).await;
    assert!(matches!(&order.op, IntegrationOp::Exec { max_output_bytes, .. } if *max_output_bytes == 16 * 1024 * 1024), "{:?}", order.op);
    assert_eq!(laptop_saves(&mut w).await.0, b"\x00small");
    assert_eq!(w.result(&call).await.error, None);
    studio_never_asked(&mut w).await;
    let _ = (&w.hub, &w.laptop_id);
}

/// A studio that gives back bytes but none past its answer runs as before
/// with 8 MiB; asked for more by name, it is told to update, before the
/// file is looked at or anything runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_output_file_is_refused_before_anything_runs_on_a_studio_from_before() {
    use pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE;
    let older = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE];
    let mut w = World::open("integrations-output-file-stream-older", &older, Runs::LaptopSaves).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let why = w.refused(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin", "output_kb": 16_384 })).await;
    assert!(why.contains("from before large integration output files (over 8 MiB)"), "{why}");
    laptop_saves_nothing_more(&mut w).await;
    studio_never_asked(&mut w).await;
    for args in [json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin" }), json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin", "output_kb": 8_192 })] {
        let call = w.call(EXEC_TOOL, args).await;
        laptop_stats(&mut w, "/work/runner/out.bin", None).await;
        let order = studio_gives_bytes(&mut w, |_| true, b"ok", 0).await;
        assert!(matches!(&order.op, IntegrationOp::Exec { max_output_bytes, .. } if *max_output_bytes == 8 * 1024 * 1024), "{:?}", order.op);
        assert_eq!(laptop_saves(&mut w).await.0, b"ok");
        assert_eq!(w.result(&call).await.error, None);
    }
    let _ = (&w.hub, &w.laptop_id);
}

/// A large output that cannot be written whole is written not at all: its
/// stage is dropped on the laptop, the studio is told to let go of it, and
/// the caller how the run ended. Its hash another's, a piece cut short, the
/// laptop full, the file changed meanwhile, or a studio that says what
/// cannot be so (nothing then read or staged).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_output_file_not_whole_is_dropped_on_both_machines() {
    use pill_proto::integrations_exec::OutputSpool;
    let mut w = World::open("integrations-output-file-stream-fails", &streaming_features(), Runs::LaptopSaves).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let bytes: Vec<u8> = (0..(2 * 1024 * 1024 + 99u32)).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let args = json!({ "integration": "github", "args": ["run", "download", "42"], "output_file": "out/a.bin", "output_kb": 9_216 });
    let good = OutputSpool { token: KEPT_TOKEN.into(), bytes: bytes.len() as u64, sha256: sha256_of(&bytes) };
    let let_go = (0, 0, true);
    let unwritten = |why: Option<String>, said: &str| {
        let why = why.expect("not written");
        assert!(why.starts_with("gh ran (exit 0) but `output_file` was not written: ") && why.contains(said) && !why.contains(KEPT_TOKEN), "{why}");
    };

    // (its hash, a piece cut short, chunks the laptop takes, pieces read, what is said)
    let another = "ab".repeat(32);
    for (sha, short, full_after, read, said) in [(another.as_str(), false, None, 3, "not the one the machine kept"), (good.sha256.as_str(), true, None, 2, "only part"), (good.sha256.as_str(), false, Some(1), 2, "no space left on the laptop")] {
        let call = w.call(EXEC_TOOL, args.clone()).await;
        laptop_stats(&mut w, "/work/runner/out/a.bin", None).await;
        studio_keeps(&mut w, OutputSpool { sha256: sha.into(), ..good.clone() }, None).await;
        let cut = |offset: u64, mut piece: Vec<u8>| {
            if short && offset > 0 {
                piece.pop();
            }
            piece
        };
        let (asked, served) = tokio::join!(studio_streams(&mut w.studio, &bytes, false, cut), stand_in_saves(&mut w.laptop, &w.thread, Commit::Committed, full_after));
        assert_eq!((asked.len(), asked.last()), (read + 1, Some(&let_go)), "{said}: {asked:?}");
        assert!(served.aborted && served.commit.is_none(), "{said}");
        assert!(served.chunks < 3, "{said}: its last piece is never staged");
        unwritten(w.result(&call).await.error, said);
    }

    // More than a piece holds, refused by its length: never decoded.
    let call = w.call(EXEC_TOOL, args.clone()).await;
    laptop_stats(&mut w, "/work/runner/out/a.bin", None).await;
    studio_keeps(&mut w, good.clone(), None).await;
    let asked = studio_streams(&mut w.studio, &bytes, false, |_, mut piece| {
        piece.extend([0; 3]);
        piece
    })
    .await;
    assert_eq!(asked, [(0, 1 << 20, false), let_go]);
    unwritten(w.result(&call).await.error, "more than was asked");

    // The file changed while it ran: read whole and let go of already, its
    // stage alone dropped.
    let call = w.call(EXEC_TOOL, args.clone()).await;
    laptop_stats(&mut w, "/work/runner/out/a.bin", None).await;
    studio_keeps(&mut w, good.clone(), None).await;
    let (asked, served) = tokio::join!(studio_streams(&mut w.studio, &bytes, true, |_, piece| piece), stand_in_saves(&mut w.laptop, &w.thread, Commit::Conflict, None));
    assert!(asked.len() == 3 && served.commit.is_some() && served.aborted);
    unwritten(w.result(&call).await.error, "changed while the program ran");

    // What the studio says cannot be so: more than was asked for, nothing,
    // no hash, or its output twice over. Let go of, none of it read.
    for (spool, inline, said) in [
        (OutputSpool { bytes: 9 * 1024 * 1024 + 1, ..good.clone() }, None, "more than"),
        (OutputSpool { bytes: 0, ..good.clone() }, None, "nothing that can be read"),
        (OutputSpool { sha256: good.sha256.to_uppercase(), ..good.clone() }, None, "nothing that can be read"),
        (good.clone(), Some("AP8="), "twice over"),
    ] {
        let call = w.call(EXEC_TOOL, args.clone()).await;
        laptop_stats(&mut w, "/work/runner/out/a.bin", None).await;
        studio_keeps(&mut w, spool, inline).await;
        assert_eq!(studio_streams(&mut w.studio, &bytes, false, |_, piece| piece).await, [let_go], "{said}");
        unwritten(w.result(&call).await.error, said);
        laptop_saves_nothing_more(&mut w).await;
    }
    // A name that is no token is never sent back.
    let call = w.call(EXEC_TOOL, args.clone()).await;
    laptop_stats(&mut w, "/work/runner/out/a.bin", None).await;
    studio_keeps(&mut w, OutputSpool { token: "../secrets".into(), ..good }, None).await;
    unwritten(w.result(&call).await.error, "nothing that can be read");
    studio_never_asked(&mut w).await;
    let _ = (&w.hub, &w.laptop_id);
}

/// A studio whose connection drops part way through a large output is asked
/// for that piece once more when it is back, and the file lands whole. One
/// that drops on the same piece again costs the output: the laptop's stage
/// is dropped, and the caller told how the run ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_output_file_outlives_one_dropped_connection() {
    use base64::Engine as _;
    use pill_proto::integrations_exec::OutputSpool;
    let features = streaming_features();
    let mut w = World::open("integrations-output-file-stream-drop", &features, Runs::LaptopSaves).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let bytes: Vec<u8> = (0..(3 * 1024 * 1024 + 99u32)).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let spool = OutputSpool { token: KEPT_TOKEN.into(), bytes: bytes.len() as u64, sha256: sha256_of(&bytes) };
    let (address, id, key) = (w.hub.address(), w.studio_id.clone(), w.studio_key.clone());
    for drops in [1, 2] {
        let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["run", "download", "42"], "output_file": "out/a.bin" })).await;
        laptop_stats(&mut w, "/work/runner/out/a.bin", None).await;
        studio_keeps(&mut w, spool.clone(), None).await;
        let World { studio, laptop, thread, .. } = &mut w;
        let streams = async {
            let (mut asked, mut dropped) = (Vec::new(), 0);
            loop {
                let order = tokio::time::timeout(QUICK, studio.until("a piece asked for", order_of)).await.expect("the studio is asked");
                let IntegrationOp::ReadOutputPiece { offset, length, release, .. } = order.op else { panic!("{:?}", order.op) };
                asked.push((offset >> 20, release));
                // Gone before it answers the second piece.
                if offset == 1 << 20 && dropped < drops {
                    dropped += 1;
                    let back = World::studio_dials(&address, &id, &key, &features).await;
                    std::mem::replace(studio, back).close().await;
                    if dropped == 2 {
                        return asked;
                    }
                    continue;
                }
                let piece = &bytes[offset as usize..(offset + length) as usize];
                let result = IntegrationResult::OutputPiece { offset, size: bytes.len() as u64, base64: base64::engine::general_purpose::STANDARD.encode(piece) };
                studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
                if release {
                    return asked;
                }
            }
        };
        let (asked, served) = tokio::join!(streams, stand_in_saves(laptop, thread, Commit::Committed, None));
        if drops == 1 {
            assert_eq!(asked, [(0, false), (1, false), (1, false), (2, false), (3, true)], "that piece alone, once more");
            assert!(served.kept == bytes && served.commit.is_some() && !served.aborted);
            let result = w.result(&call).await;
            assert_eq!(result.error, None, "{result:?}");
            let answer: Value = serde_json::from_str(&result.content).unwrap();
            assert_eq!((answer["bytes"].as_u64(), answer["sha256"].as_str()), (Some(bytes.len() as u64), Some(spool.sha256.as_str())), "{answer}");
        } else {
            assert_eq!(asked, [(0, false), (1, false), (1, false)], "never a third time");
            assert!(served.aborted && served.commit.is_none() && served.chunks == 1);
            let why = w.result(&call).await.error.expect("not written");
            assert!(why.starts_with("gh ran (exit 0) but `output_file` was not written: "), "{why}");
        }
    }
    let _ = (&w.hub, &w.laptop_id);
}

/// A run whose large output its machine could not keep ran all the same:
/// said with how it ended and why, nothing staged, nothing asked for again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_output_its_machine_lost_is_said_with_how_the_run_ended() {
    let mut w = World::open("integrations-output-file-lost", &streaming_features(), Runs::LaptopSaves).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["run", "download", "42"], "output_file": "out/a.bin" })).await;
    laptop_stats(&mut w, "/work/runner/out/a.bin", None).await;
    let lost = IntegrationRunOutput { exit_code: Some(3), stdout_spool_error: Some("the disk is full".into()), ..IntegrationRunOutput::default() };
    w.studio_answers(IntegrationResult::Ran(lost)).await;
    let why = w.result(&call).await.error.expect("not written");
    assert_eq!(why, "gh ran (exit 3) but `output_file` was not written: its output was not kept on the machine it ran on: the disk is full");
    laptop_saves_nothing_more(&mut w).await;
    studio_never_asked(&mut w).await;
    let _ = (&w.hub, &w.laptop_id);
}

/// Review 1 P2-2: a thread whose role only reads writes no `output_file`:
/// refused before its file is read or anything runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_writes_no_output_file_and_nothing_runs() {
    use pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE;
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE];
    let mut w = World::open_in_project("integrations-output-file-reader", &features, Runs::LaptopSaves, true).await;
    let studio = w.studio_id.clone();
    w.connect("github", &studio, Some(("Work", "work")), "standard").unwrap();
    let call = w.call(EXEC_TOOL, json!({ "integration": "github", "args": ["pr", "diff", "7"], "output_file": "out/diff.patch" })).await;
    let result = w.result(&call).await;
    assert!(result.error.is_some(), "a reader writes none: {}", result.content);
    laptop_saves_nothing_more(&mut w).await;
    studio_never_asked(&mut w).await;
}

/// Review 1 P2-1: what follows a run reads its output as text when it went
/// to a file (Stripe Link's spend request kept as an outward action and an
/// Inbox ask), and still runs when the file could not be written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_follows_a_run_reads_its_output_file_and_runs_though_it_was_not_written() {
    use pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE;
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE];
    let mut w = World::open("integrations-output-file-hooks", &features, Runs::LaptopSaves).await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": "stripe-link", "default_node": studio }));
    let signed = w.client.created("integration.profile_add", json!({ "integration_id": "stripe-link", "name": "Personal", "slug": "personal", "provider": "payments", "capability_tier": "admin" }));
    // Signed in, as a check that passed would (itm_01MA7KBN3MNKNZXSTJW38FBPSA).
    w.hub.signed_in(&signed);
    w.grant("stripe-link", "standard");
    let create = |merchant: &str| json!(["spend-request", "create", "--merchant-name", merchant, "--merchant-url", "https://shop.example.com", "--amount", "2500", "--currency", "usd", "--context", "Order 42", "--format", "json"]);
    let printed = |id: &str| json!([{ "id": id, "status": "pending_approval", "merchant_name": "Example Shop", "amount": 2500, "currency": "usd", "approval_url": format!("https://app.link.com/approve/{id}"), "context": "Order 42" }]).to_string();
    let creates = |o: &IntegrationOrder| matches!(&o.op, IntegrationOp::Exec { run, .. } if run.argv.iter().any(|a| a == "create"));

    // Written: followed as an inline run is.
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "args": create("Example Shop"), "output_file": "out/spend.json" })).await;
    laptop_stats(&mut w, "/work/runner/out/spend.json", None).await;
    studio_gives_bytes(&mut w, creates, printed("lsrq_777").as_bytes(), 0).await;
    let (kept, _, _) = laptop_saves(&mut w).await;
    assert_eq!(kept, printed("lsrq_777").into_bytes());
    let result = w.result(&call).await;
    assert_eq!(result.error, None, "{result:?}");
    let ran: Value = serde_json::from_str(&result.content).unwrap();
    assert!(ran["pill_outward_id"].as_str().is_some() && ran["pill_ask_id"].as_str().is_some(), "followed from the file's bytes: {ran}");
    assert!(ran.get("stdout").is_none(), "{ran}");

    // Not written (the file changed): still followed, and said with its end.
    let call = w.call(EXEC_TOOL, json!({ "integration": "stripe-link", "args": create("Other Shop"), "output_file": "out/spend2.json" })).await;
    laptop_stats(&mut w, "/work/runner/out/spend2.json", None).await;
    studio_gives_bytes(&mut w, creates, printed("lsrq_778").as_bytes(), 0).await;
    let served = laptop_serves(&mut w, Commit::Conflict).await;
    assert!(served.aborted);
    let why = w.result(&call).await.error.expect("not written");
    assert!(why.contains("ran (exit 0) but `output_file` was not written"), "{why}");
    let asks = w.client.get("rows", json!({ "kind": "ask" }));
    assert!(asks.to_string().contains("lsrq_778"), "the spend request is still followed: {asks}");
    let _ = (&w.hub, &w.laptop_id);
}

/// itm_01MA5VXVKJ0332P5SZC2KDMVZJ: with the whole built-in catalog (far more
/// than [`CATALOG_MOST`]), `integration_catalog` lists what the thread may
/// use first, then what is connected but not usable from here, then the
/// rest, each by id, before it is cut: GitHub, Vercel and Docker, all past
/// the first [`CATALOG_MOST`] by id, are never dropped behind unconnected
/// ones, and `usable_only` lists the usable two alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_whole_catalog_lists_what_a_thread_may_use_and_what_is_connected_before_the_rest() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut w = World::open_with("integrations-proxy-catalog-priority", &features, Runs::Laptop, |hub, plugins, _studio| {
        every_bundled(plugins);
        hub.stop();
        hub.start_again();
    })
    .await;
    let bundled = Catalog::load(&plugins());
    // The held-back built-ins are listed to no agent, nor a staged one where
    // the hub does not offer it: this one, told nothing, offers them all.
    let ids: Vec<&str> = bundled.iter().map(|e| e.id.as_str()).filter(|id| !withheld_on_stable(id)).collect();
    assert_eq!(ids.len(), bundled.len() - HIDDEN_BUILT_IN_INTEGRATIONS.len());
    assert!(STAGED_BUILT_IN_INTEGRATIONS.iter().all(|(id, _)| ids.contains(id)), "{ids:?}");
    let past_the_cut = |id: &str| ids.iter().position(|i| *i == id).is_some_and(|at| at >= CATALOG_MOST);
    assert!(["docker", "github", "vercel"].into_iter().all(past_the_cut), "each sorts past the first {CATALOG_MOST}: {ids:?}");

    let studio = w.studio_id.clone();
    w.connect("github", &studio, None, "standard");
    w.connect("vercel", &studio, None, "standard");
    // Connected and given, but its owner turned other machines off: not
    // usable from the laptop, still listed so the thread may ask.
    let docker = w.client.created("integration.connect", json!({ "integration_id": "docker", "default_node": studio }));
    w.grant("docker", "standard");
    w.client.done("integration.update", json!({ "connection": docker, "proxy_allowed": false }));

    let listed = w.answered("integration_catalog", json!({})).await;
    let shown = listed["integrations"].as_array().unwrap_or_else(|| panic!("{listed}"));
    let said: Vec<&str> = shown.iter().map(|i| i["id"].as_str().unwrap()).collect();
    let total = listed["total"].as_u64().unwrap_or_else(|| panic!("{listed}")) as usize;
    assert_eq!((said.len(), total), (CATALOG_MOST, ids.len()), "cut at {CATALOG_MOST}, the total said whole: {said:?}");
    assert!(total > CATALOG_MOST);
    // Kept inline: the index alone, said to be cut and how to read on.
    let bytes = serde_json::to_vec(&listed).unwrap().len();
    assert!(bytes <= AGENT_READ_BYTE_CAP, "{bytes} B: {listed}");
    assert!(listed["truncated"] == true && ["`query`", "usable_only"].iter().all(|way| listed["note"].as_str().is_some_and(|note| note.contains(way))), "{listed}");
    assert!(shown.iter().all(|row| row.as_object().unwrap().keys().all(|key| ["id", "name", "connected", "usable", "state", "media_render"].contains(&key.as_str()))), "{listed}");
    // Words many match: held to the cap too, one at least in full.
    let many = w.answered("integration_catalog", json!({ "query": "cloud" })).await;
    let rows = many["integrations"].as_array().unwrap();
    assert!(serde_json::to_vec(&many).unwrap().len() <= AGENT_READ_BYTE_CAP && many["total"].as_u64().unwrap() > 3, "{many}");
    assert!(rows.iter().any(|row| row["recommend_when"].is_string()) && many["truncated"] == true && many["note"].is_string(), "{many}");
    assert_eq!(said[..3], ["github", "vercel", "docker"], "usable by id, then connected: {said:?}");
    for usable in &shown[..2] {
        assert!(usable["connected"] == json!(true) && usable["usable"].as_array().is_some_and(|u| !u.is_empty()), "{usable}");
    }
    assert_eq!((shown[2]["connected"].clone(), shown[2]["usable"].clone()), (json!(true), json!([])), "{}", shown[2]);
    // Then the unconnected, from the first by id.
    let rest: Vec<&str> = ids.iter().copied().filter(|id| !["docker", "github", "vercel"].contains(id)).take(CATALOG_MOST - 3).collect();
    assert_eq!(said[3..], rest[..], "{said:?}");
    for unconnected in &shown[3..] {
        assert!(unconnected["connected"] == json!(false) && unconnected["usable"] == json!([]), "{unconnected}");
    }

    let usable = w.answered("integration_catalog", json!({ "usable_only": true })).await;
    let said: Vec<&str> = usable["integrations"].as_array().unwrap_or_else(|| panic!("{usable}")).iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!((said, usable["total"].as_u64()), (vec!["github", "vercel"], Some(2)), "{usable}");
    let _ = (&w.hub, &w.laptop_id);
}

/// Hill-Climb Wave 22A: `integration_catalog` with `setup` gives a thread
/// what its `query` matches, held to what a harness keeps inline, where it
/// was sent every manifest (600 KB) whatever it asked; a member's
/// `integration.catalog` is byte for byte what it was, whatever is asked
/// beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_the_setup_catalog_by_query_and_a_member_reads_it_whole() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut w = World::open_with("integrations-proxy-setup-query", &features, Runs::Laptop, |hub, plugins, _studio| {
        every_bundled(plugins);
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.connect("vercel", &studio, None, "standard");
    let bytes = |said: &Value| serde_json::to_vec(said).unwrap().len();
    let ids = |said: &Value| -> Vec<String> { said["entries"].as_array().unwrap_or_else(|| panic!("{said}")).iter().map(|e| e["id"].as_str().unwrap().to_owned()).collect() };

    // The golden: every manifest by id as Settings draws it, the plugins and
    // the machines, and no other key.
    let served = Catalog::load(&w._scratch.dir.join("plugins"));
    let entries: Vec<Value> = served.iter().filter(|e| !withheld_on_stable(&e.id)).map(|e| catalog_entry(&before_in_app_login(e))).collect();
    // An app that shows a member's own client the address it is sent says so;
    // one that says nothing is served the address each pins instead.
    let drawn = w.client.get("read", json!({ "name": "integration.catalog", "args": { "draws": ["connected_redirect"] } }));
    assert_eq!(drawn.to_string(), json!({ "entries": entries, "plugins": [], "node_capabilities": drawn["node_capabilities"] }).to_string());
    let older: Vec<Value> = served.iter().filter(|e| !withheld_on_stable(&e.id)).map(|e| catalog_entry(&before_connected_redirect(before_in_app_login(e)))).collect();
    let member = w.client.get("read", json!({ "name": "integration.catalog", "args": {} }));
    let golden = json!({ "entries": older, "plugins": [], "node_capabilities": member["node_capabilities"] });
    assert_eq!(member.to_string(), golden.to_string());
    let apart: Vec<&str> = entries.iter().zip(&older).filter(|(now, older)| now != older).filter_map(|(now, _)| now["id"].as_str()).collect();
    assert_eq!(apart, ["asana", "bamboohr", "box", "front", "hubspot", "pagerduty", "slack", "xero", "zoom"], "no other entry is touched");
    assert!(member["node_capabilities"][&studio]["profiles_v2"] == true && bytes(&member) > 100_000, "{} B", bytes(&member));
    for args in [json!({ "query": "github" }), json!({ "query": "no such thing" }), json!({ "setup": true, "query": "github", "usable_only": true })] {
        assert_eq!(w.client.get("read", json!({ "name": "integration.catalog", "args": args })).to_string(), golden.to_string(), "{args}: nothing of a thread's is a member's");
    }
    let manifest = |id: &str| entries.iter().find(|e| e["id"] == id).cloned().unwrap_or_else(|| panic!("{id}"));

    // No query (or a blank one): the index, connected first, under the cap.
    for args in [json!({ "setup": true }), json!({ "setup": true, "query": "" }), json!({ "setup": true, "query": "  \n" })] {
        let index = w.answered("integration_catalog", args.clone()).await;
        assert!(bytes(&index) <= AGENT_READ_BYTE_CAP, "{args}: {} B", bytes(&index));
        assert_eq!((&index["setup_omitted"], &index["truncated"], &index["total"]), (&json!(true), &json!(true), &json!(entries.len())), "{args}: {index}");
        assert!(index["note"].as_str().is_some_and(|note| note.contains("pass `query`")), "{index}");
        assert_eq!((index["entries"][0]["id"].as_str(), index["entries"][0]["connected"].as_bool()), (Some("vercel"), Some(true)), "{index}");
        assert!(ids(&index).len() > 20 && index["entries"].as_array().unwrap().iter().all(|e| e.get("auth").is_none() && e["name"].is_string() && e["connected"].is_boolean()), "{index}");
        assert_eq!(index["node_capabilities"][&studio], json!({ "os": member["node_capabilities"][&studio]["os"], "online": true }), "{index}");
    }

    // One named, over the cap by itself: whole, first, never cut inside; the
    // others its word matches a line each.
    let github = w.answered("integration_catalog", json!({ "setup": true, "query": " GitHub " })).await;
    assert!(bytes(&manifest("github")) > AGENT_READ_BYTE_CAP, "the premise");
    assert_eq!(github["entries"][0], manifest("github"));
    assert!(github["entries"].as_array().unwrap()[1..].iter().all(|e| e["setup_omitted"] == true && e.get("auth").is_none()), "{:?}", ids(&github));
    assert!(bytes(&github) < bytes(&manifest("github")) + 2 * AGENT_READ_BYTE_CAP, "{} B", bytes(&github));
    assert_eq!(github["node_capabilities"][&studio], member["node_capabilities"][&studio], "what each machine can do, in full");

    // Words many match: under the cap, one at least whole, the rest marked.
    let cloud = w.answered("integration_catalog", json!({ "setup": true, "query": "cloud" })).await;
    let shown = cloud["entries"].as_array().unwrap();
    let whole: Vec<&Value> = shown.iter().filter(|e| e.get("setup_omitted").is_none()).collect();
    assert!(!whole.is_empty() && whole.len() < shown.len() && cloud["total"].as_u64().unwrap() as usize >= shown.len(), "{cloud}");
    for one in whole {
        assert_eq!(*one, manifest(one["id"].as_str().unwrap()), "whole, never cut inside");
    }
    assert!(bytes(&cloud) <= AGENT_READ_BYTE_CAP && cloud["note"].as_str().is_some_and(|note| note.contains("`setup_omitted`")), "{} B: {cloud}", bytes(&cloud));

    // Nothing matches: empty, with a word on what to try, never an error.
    let none = w.answered("integration_catalog", json!({ "setup": true, "query": "zzyzx quux" })).await;
    assert_eq!((&none["entries"], &none["plugins"], &none["node_capabilities"], &none["total"]), (&json!([]), &json!([]), &json!({}), &json!(0)), "{none}");
    assert!(none["note"].as_str().is_some_and(|note| note.contains("No integration matches")) && none.get("truncated").is_none(), "{none}");

    // The machines alone, asked for so: as before.
    let machines = w.answered("integration_catalog", json!({ "setup": true, "only": "node_capabilities" })).await;
    assert_eq!(machines, json!({ "only": "node_capabilities", "node_capabilities": member["node_capabilities"] }));

    // One connected whose sign-in is not usable yet says so in either
    // index, never read as one that was not connected.
    w.client.done("integration.connect", json!({ "integration_id": "aws", "default_node": studio }));
    w.client.created("integration.profile_add", json!({ "integration_id": "aws", "name": "Work", "slug": "work", "fields": { "access_key_id": "AKIAEXAMPLE" } }));
    for (args, list) in [(json!({}), "integrations"), (json!({ "setup": true }), "entries")] {
        let index = w.answered("integration_catalog", args).await;
        let row = |id: &str| index[list].as_array().unwrap().iter().find(|i| i["id"] == id).cloned().unwrap_or_else(|| panic!("{id}: {index}"));
        assert_eq!((&row("aws")["connected"], &row("aws")["state"]), (&json!(false), &json!("not_checked")), "{index}");
        assert!(row("vercel").get("state").is_none() && bytes(&index) <= AGENT_READ_BYTE_CAP, "{index}");
    }
    let _ = (&w.hub, &w.laptop_id);
}

/// Wave 2A (Step 4, Review 1 P2-1 and Minor 1): a machine that says its
/// system is one an integration does not run on is refused it, in the
/// words a member reads, wherever it is named: Connect's default machine,
/// a connection's machine moved, a profile kept there, and an install,
/// which no order reaches. A machine that says nothing of its system is
/// never refused on a guess. The hub's gate reads the machine's own words,
/// so it holds the same on any host.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_of_a_system_an_integration_does_not_run_on_is_refused_it_wherever_it_is_named() {
    let scratch = Scratch::new("integrations-os-gate");
    let root = scratch.dir.join("plugins");
    for id in ["apple-notes", "shopify", "github"] {
        let to = root.join("integrations").join(id);
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(plugins().join("integrations").join(id).join("pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
    }
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", root.to_str().unwrap()), ("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    let features: &[&str] = &[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let (linux_id, linux_key) = hub.pair("Box");
    let (mac_id, mac_key) = hub.pair("Studio");
    let (quiet_id, quiet_key) = hub.pair("Quiet");
    let hello = |id: String, key: String, os: Option<&'static str>| {
        let address = hub.address();
        async move {
            let greeted = match os {
                Some(os) => StandIn::hello_os(&address, &id, &key, features, os).await,
                None => StandIn::hello_full(&address, &id, &key, None, false, features).await,
            };
            match greeted {
                Greeted::Welcomed(stand, _) => stand,
                Greeted::Refused(why) => panic!("not welcomed: {why}"),
            }
        }
    };
    let mut linux = hello(linux_id.clone(), linux_key, Some("Ubuntu 24.04")).await;
    let mut mac = hello(mac_id.clone(), mac_key, Some("macOS 27")).await;
    let mut quiet = hello(quiet_id.clone(), quiet_key, None).await;
    // Each system said is on its machine's row.
    for (id, os) in [(&linux_id, "Ubuntu 24.04"), (&mac_id, "macOS 27")] {
        wait("the machine's system on its row", QUICK, || (client.get("row", json!({ "kind": "node", "id": id }))["row"]["os"] == os).then_some(()));
    }
    let invalid = |refused: Value| -> String {
        assert_eq!(refused["rejected"]["why"], "invalid", "{refused}");
        refused["rejected"]["reason"].as_str().unwrap_or_else(|| panic!("{refused}")).to_owned()
    };
    let notes_on_linux = "Apple Notes runs on Macs only: Box is a Linux machine";
    let shopify_on_mac = "Shopify runs on Linux only: Studio is a Mac";

    // Connect, its default machine of a system it does not run on.
    let refused = client.cmd("integration.connect", json!({ "integration_id": "apple-notes", "default_node": linux_id })).unwrap_err();
    assert_eq!(invalid(refused), notes_on_linux);
    let refused = client.cmd("integration.connect", json!({ "integration_id": "shopify", "default_node": mac_id })).unwrap_err();
    assert_eq!(invalid(refused), shopify_on_mac);
    assert!(client.get("rows", json!({ "kind": "integration_connection" })).as_array().unwrap().is_empty(), "nothing connected");

    // A machine that says nothing of its system: let through; and one of
    // its own system.
    let notes = client.created("integration.connect", json!({ "integration_id": "apple-notes", "default_node": quiet_id }));
    client.done("integration.connect", json!({ "integration_id": "shopify", "default_node": linux_id }));
    // Moved to one it does not run on: refused, kept where it was.
    let refused = client.cmd("integration.update", json!({ "connection": notes, "default_node": linux_id })).unwrap_err();
    assert_eq!(invalid(refused), notes_on_linux);
    assert_eq!(client.get("row", json!({ "kind": "integration_connection", "id": notes }))["row"]["default_node_id"], quiet_id.as_str());
    client.done("integration.update", json!({ "connection": notes, "default_node": mac_id }));
    // A profile kept there: added or moved, refused the same.
    let refused = client.cmd("integration.profile_add", json!({ "integration_id": "apple-notes", "name": "Box notes", "node": linux_id })).unwrap_err();
    assert_eq!(invalid(refused), notes_on_linux);
    let profile = client.created("integration.profile_add", json!({ "integration_id": "apple-notes", "name": "Studio notes", "node": mac_id }));
    let refused = client.cmd("integration.profile_update", json!({ "profile": profile, "node": linux_id })).unwrap_err();
    assert_eq!(invalid(refused), notes_on_linux);
    client.done("integration.profile_update", json!({ "profile": profile, "node": quiet_id }));

    // An install there: not done, in the same words, and the machine is
    // never sent an order.
    let said = client.done("integration.install", json!({ "integration_id": "apple-notes", "node_id": linux_id }));
    let out = &said["output"];
    assert_eq!((out["ok"].clone(), out["installed"].clone(), out["error"].clone()), (json!(false), json!(false), json!(notes_on_linux)), "{said}");
    assert!(tokio::time::timeout(Duration::from_millis(500), linux.until("an order it was never sent", order_of)).await.is_err(), "no install order reaches the machine");
    let said = client.done("integration.install", json!({ "integration_id": "shopify", "node_id": mac_id }));
    assert_eq!(said["output"]["error"], shopify_on_mac, "{said}");
    assert!(tokio::time::timeout(Duration::from_millis(500), mac.until("an order it was never sent", order_of)).await.is_err(), "no install order reaches the machine");

    // The machine that says nothing of its system is sent the order, with
    // the manifest's systems for it to hold itself to.
    let installing = {
        let mut client = hub.client();
        let quiet_id = quiet_id.clone();
        tokio::task::spawn_blocking(move || client.done("integration.install", json!({ "integration_id": "apple-notes", "node_id": quiet_id })))
    };
    let order = tokio::time::timeout(QUICK, quiet.until("the install order", order_of)).await.expect("the machine is asked");
    let IntegrationOp::Install { install } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(install.os_support, vec!["macos".to_owned()]);
    quiet.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Installed { installed: false, version: None, reason: Some("Runs on Macs only".into()) } })).await;
    let said = installing.await.unwrap();
    assert_eq!((said["output"]["installed"].clone(), said["output"]["error"].clone()), (json!(false), json!("Runs on Macs only")), "{said}");
}

/// Wave 4C: the owner's own check of a Mac's permission has macOS asked,
/// after a check that failed and only by a Mac that says it asks, and is run
/// again once it answered; one that passed, a look of the sheet's own and a
/// profile's test ask nothing. A pane of its settings is opened by the owner
/// alone, from a closed list and only one the integration asks for, on a Mac
/// alone, and a machine from before is told to update.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_macs_permission_is_asked_for_at_the_owners_press_and_its_settings_opened_there() {
    use pill_proto::integrations_exec::{LocalPermissionPane, INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE, INTEGRATION_MCP_PROBE_FEATURE};
    let scratch = Scratch::new("integrations-local-permission");
    let root = scratch.dir.join("plugins");
    for id in ["apple-calendar", "apple-reminders", "imessage", "dia", "github"] {
        let to = root.join("integrations").join(id);
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(plugins().join("integrations").join(id).join("pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
    }
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", root.to_str().unwrap()), ("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    const BEFORE: &[&str] = &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    const NATIVE: &[&str] = &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_MCP_PROBE_FEATURE, INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE];
    let (mac_id, mac_key) = hub.pair("Studio");
    let (old_id, old_key) = hub.pair("Attic");
    let (linux_id, linux_key) = hub.pair("Box");
    let hello = |id: String, key: String, features: &'static [&'static str], os: &'static str| {
        let address = hub.address();
        async move {
            match StandIn::hello_os(&address, &id, &key, features, os).await {
                Greeted::Welcomed(stand, _) => stand,
                Greeted::Refused(why) => panic!("not welcomed: {why}"),
            }
        }
    };
    let mut mac = hello(mac_id.clone(), mac_key, NATIVE, "macOS 27").await;
    let mut old = hello(old_id.clone(), old_key, BEFORE, "macOS 13").await;
    let mut linux = hello(linux_id.clone(), linux_key, NATIVE, "Ubuntu 24.04").await;
    for (id, os) in [(&mac_id, "macOS 27"), (&old_id, "macOS 13"), (&linux_id, "Ubuntu 24.04")] {
        wait("the machine's system on its row", QUICK, || (client.get("row", json!({ "kind": "node", "id": id }))["row"]["os"] == os).then_some(()));
    }
    let send = |name: &'static str, args: Value| {
        let mut client = hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    async fn next(stand: &mut StandIn, result: IntegrationResult) -> IntegrationOp {
        let order = tokio::time::timeout(QUICK, stand.until("the machine's order", order_of)).await.expect("the machine is asked");
        stand.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result })).await;
        order.op
    }
    async fn quiet(stand: &mut StandIn, why: &str) {
        assert!(tokio::time::timeout(Duration::from_millis(400), stand.until("an order it was never sent", order_of)).await.is_err(), "{why}");
    }
    let refused = |reason: &str| IntegrationResult::Probed { found: true, ok: false, reason: Some(reason.into()) };
    let ok = || IntegrationResult::Probed { found: true, ok: true, reason: None };
    let not_asked = "Pill Node has not asked for access to your calendars yet";
    let asks = |integration: &str, node: &str, press: Option<bool>| {
        let mut args = json!({ "integration_id": integration, "step": "probe", "node_id": node });
        if let Some(press) = press {
            args["ask_permission"] = json!(press);
        }
        args
    };
    let probe = |node: &str| asks("apple-calendar", node, Some(true));
    let look = |node: &str| asks("apple-calendar", node, Some(false));
    let put = |asked: bool, reason: Option<&str>| IntegrationResult::LocalPermissionAsked { asked, reason: reason.map(str::to_owned) };

    // The owner's press: checked, asked, and checked again once allowed.
    let asked = send("integration.owner_step", probe(&mac_id));
    assert!(matches!(next(&mut mac, refused(not_asked)).await, IntegrationOp::Probe { .. }), "the check comes first");
    let ask = next(&mut mac, put(true, None)).await;
    assert_eq!(ask, IntegrationOp::LocalPermissionAsk { integration_id: "apple-calendar".into() });
    assert!(matches!(next(&mut mac, ok()).await, IntegrationOp::Probe { .. }), "and again");
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
    // Turned down: macOS's answer, with no other check.
    let asked = send("integration.owner_step", probe(&mac_id));
    next(&mut mac, refused(not_asked)).await;
    next(&mut mac, put(true, Some("Pill Node needs full access to your calendars"))).await;
    let said = asked.await.unwrap().unwrap();
    assert_eq!((said["output"]["ok"].clone(), said["output"]["error"].clone()), (json!(false), json!("Pill Node needs full access to your calendars")));
    // A check that passed is the answer: nothing is asked over it, so no
    // question of another integration's can turn it into a failure.
    for (integration, press) in [("apple-calendar", Some(true)), ("apple-calendar", None), ("imessage", Some(true)), ("imessage", None)] {
        let asked = send("integration.owner_step", asks(integration, &mac_id, press));
        next(&mut mac, ok()).await;
        assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true, "{integration} {press:?}");
        quiet(&mut mac, "a check that passed asks nothing").await;
    }
    // A screen from before says nothing of asking: macOS is asked where its
    // own check found it has not, as that check did itself before; and
    // never for Messages, whose check only reads a file.
    let asked = send("integration.owner_step", asks("apple-calendar", &mac_id, None));
    next(&mut mac, refused(not_asked)).await;
    assert_eq!(next(&mut mac, put(true, None)).await, IntegrationOp::LocalPermissionAsk { integration_id: "apple-calendar".into() });
    next(&mut mac, ok()).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
    let closed = "Pill Node needs Full Disk Access to read your messages: open System Settings › Privacy & Security › Full Disk Access, turn on Pill Node, then check again";
    let asked = send("integration.owner_step", asks("imessage", &mac_id, None));
    next(&mut mac, refused(closed)).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["error"], closed);
    quiet(&mut mac, "a screen from before never starts Messages").await;
    // Where nothing was asked the check stands and is run once: Dia, which
    // has no question here, and Messages, whose own waits on nobody.
    for (integration, why) in [("dia", "Dia Browser is not running. Open Dia and retry."), ("imessage", closed)] {
        let asked = send("integration.owner_step", asks(integration, &mac_id, Some(true)));
        next(&mut mac, refused(why)).await;
        assert_eq!(next(&mut mac, put(false, None)).await, IntegrationOp::LocalPermissionAsk { integration_id: integration.into() });
        assert_eq!(asked.await.unwrap().unwrap()["output"]["error"], why, "{integration}");
        quiet(&mut mac, "not checked a second time").await;
    }
    // Not installed there: nothing to ask for.
    let asked = send("integration.owner_step", probe(&mac_id));
    next(&mut mac, IntegrationResult::Probed { found: false, ok: false, reason: None }).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], false);
    quiet(&mut mac, "a tool not there asks for nothing").await;
    // The sheet's own look, and another integration's check, ask nothing.
    let asked = send("integration.owner_step", look(&mac_id));
    next(&mut mac, refused(not_asked)).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["error"], not_asked);
    quiet(&mut mac, "a look asks nothing").await;
    let asked = send("integration.owner_step", json!({ "integration_id": "github", "step": "probe", "node_id": mac_id }));
    assert!(matches!(next(&mut mac, refused("not logged in")).await, IntegrationOp::Probe { .. }));
    assert_eq!(asked.await.unwrap().unwrap()["output"]["error"], "not logged in");
    quiet(&mut mac, "GitHub needs no permission of macOS's").await;
    // A Mac from before: its check stands, never an order it cannot read.
    let asked = send("integration.owner_step", probe(&old_id));
    next(&mut old, refused("Calendar access denied")).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["error"], "Calendar access denied");
    quiet(&mut old, "one from before is sent no ask").await;

    // A profile's test only checks.
    client.done("integration.connect", json!({ "integration_id": "apple-calendar", "default_node": mac_id }));
    client.created("integration.profile_add", json!({ "integration_id": "apple-calendar", "name": "Studio", "slug": "studio", "node": mac_id }));
    let asked = send("integration.profile_test", json!({ "integration_id": "apple-calendar", "profile_id": "studio" }));
    next(&mut mac, refused(not_asked)).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], false);
    quiet(&mut mac, "a test asks nothing").await;
    // Not asked yet is no permission taken back from a new profile; from one
    // that worked it is, and the owner is told; moved to another Mac it is
    // new there again.
    let stood = |client: &mut Client| {
        let rows = client.get("rows", json!({ "kind": "integration_profile" }));
        let row = &rows[0]["row"];
        (row["auth_state"].as_str().unwrap_or_default().to_owned(), row["health_incident_epoch"].as_u64().unwrap_or(0), row["id"].as_str().unwrap_or_default().to_owned())
    };
    let (state, incidents, studio) = stood(&mut client);
    assert_eq!((state.as_str(), incidents), ("unchecked", 0));
    for (answer, state, incidents) in [(ok(), "ok", 0), (refused(not_asked), "permission_revoked", 1), (refused(not_asked), "permission_revoked", 1), (ok(), "ok", 1)] {
        let asked = send("integration.profile_test", json!({ "integration_id": "apple-calendar", "profile_id": "studio" }));
        next(&mut mac, answer).await;
        asked.await.unwrap().unwrap();
        let now = stood(&mut client);
        assert_eq!((now.0.as_str(), now.1), (state, incidents));
    }
    client.done("integration.profile_update", json!({ "profile": studio, "node": old_id }));
    assert_eq!(stood(&mut client).0, "unchecked", "moved: not checked there");
    let asked = send("integration.profile_test", json!({ "integration_id": "apple-calendar", "profile_id": "studio" }));
    next(&mut old, refused(not_asked)).await;
    asked.await.unwrap().unwrap();
    let now = stood(&mut client);
    assert_eq!((now.0.as_str(), now.1), ("unchecked", 1), "no incident more, though it was good once");
    // Moved while a check of it runs: what the Mac it left says, good or
    // not, is not kept of the one it runs on now.
    let mut at = &mac_id;
    for answer in [ok(), refused(closed)] {
        let (stand, to) = if at == &mac_id { (&mut old, &mac_id) } else { (&mut mac, &old_id) };
        let asked = send("integration.profile_test", json!({ "integration_id": "apple-calendar", "profile_id": "studio" }));
        let order = tokio::time::timeout(QUICK, stand.until("the machine's order", order_of)).await.expect("the machine is asked");
        client.done("integration.profile_update", json!({ "profile": studio, "node": to }));
        stand.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: answer })).await;
        asked.await.unwrap().unwrap();
        let now = stood(&mut client);
        assert_eq!((now.0.as_str(), now.1), ("unchecked", 1), "moved meanwhile: not checked where it runs now");
        at = &old_id;
    }

    // The pane, opened there; and why not, as the Mac says it. The machine is
    // named as `node_id` or `node`.
    let pane = |integration: &str, node: &str, pane: &str| json!({ "integration_id": integration, "node_id": node, "pane": pane });
    let asked = send("integration.open_privacy_pane", pane("imessage", &mac_id, "full_disk_access"));
    let op = next(&mut mac, IntegrationResult::PrivacyPaneOpened { ok: true, reason: None }).await;
    assert_eq!(op, IntegrationOp::OpenPrivacyPane { pane: LocalPermissionPane::FullDiskAccess });
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_owner_step", "ok": true }));
    let asked = send("integration.open_privacy_pane", json!({ "integration_id": "apple-calendar", "node": mac_id, "pane": "calendars" }));
    next(&mut mac, IntegrationResult::PrivacyPaneOpened { ok: false, reason: Some("nobody is signed in at this Mac's screen".into()) }).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["error"], "nobody is signed in at this Mac's screen");
    let asked = send("integration.open_privacy_pane", pane("apple-reminders", &mac_id, "reminders"));
    assert_eq!(next(&mut mac, IntegrationResult::PrivacyPaneOpened { ok: true, reason: None }).await, IntegrationOp::OpenPrivacyPane { pane: LocalPermissionPane::Reminders });
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
    // Never an address, a pane off the list, one the integration does not
    // ask for, or a machine or an integration not known.
    for args in [
        pane("apple-calendar", &mac_id, "x-apple.systempreferences:com.apple.preference.security?Privacy_Camera"),
        pane("apple-calendar", &mac_id, "unknown"),
        json!({ "integration_id": "apple-calendar", "node_id": mac_id, "pane": 3 }),
        json!({ "integration_id": "apple-calendar", "node_id": mac_id }),
        pane("github", &mac_id, "full_disk_access"),
        pane("apple-calendar", &mac_id, "full_disk_access"),
        pane("apple-reminders", &mac_id, "automation"),
        pane("nothing-here", &mac_id, "calendars"),
        json!({ "node_id": mac_id, "pane": "calendars" }),
        pane("apple-calendar", "Studio", "calendars"),
        pane("apple-calendar", "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "calendars"),
    ] {
        let why = send("integration.open_privacy_pane", args.clone()).await.unwrap().unwrap_err();
        assert_eq!(why["rejected"]["why"], "invalid", "{args}: {why}");
    }
    quiet(&mut mac, "none of them reached it").await;
    // A machine that is no Mac, and a Mac from before.
    let said = send("integration.open_privacy_pane", pane("apple-calendar", &linux_id, "calendars")).await.unwrap().unwrap();
    assert_eq!(said["output"]["error"], "Only a Mac has System Settings to open: Box is not one", "{said}");
    quiet(&mut linux, "never asked").await;
    let said = send("integration.open_privacy_pane", pane("apple-calendar", &old_id, "calendars")).await.unwrap().unwrap();
    assert_eq!((said["output"]["ok"].clone(), said["output"]["error"].clone()), (json!(false), json!("Update Pill on Attic to open its settings from here")), "{said}");
    quiet(&mut old, "one from before is never sent the order").await;
}

/// Wave 4C: a thread's `integration_owner_step` opens only a pane the
/// integration it names asks for, never another's by way of one it may set
/// up; and its check never has macOS ask, whatever it says.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_setup_step_opens_only_its_integrations_own_pane_and_asks_nothing() {
    use pill_proto::integrations_exec::{LocalPermissionPane, INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE};
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE];
    let mut w = World::open_with("integrations-proxy-thread-pane", &features, Runs::Laptop, |hub, plugins, _| {
        let to = plugins.join("integrations").join("apple-calendar");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(self::plugins().join("integrations/apple-calendar/pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    for (integration, pane) in [("github", "full_disk_access"), ("github", "automation"), ("apple-calendar", "full_disk_access")] {
        let why = w.refused("integration_owner_step", json!({ "integration_id": integration, "node_id": studio, "step": "open_privacy_pane", "pane": pane })).await;
        assert!(why.contains("asks for no such permission"), "{integration} {pane}: {why}");
    }
    for named in ["node_id", "node"] {
        let mut args = json!({ "integration_id": "apple-calendar", "step": "open_privacy_pane", "pane": "calendars" });
        args[named] = json!(studio);
        let call = w.call("integration_owner_step", args).await;
        let order = w.studio_answers(IntegrationResult::PrivacyPaneOpened { ok: true, reason: None }).await;
        assert_eq!(order.op, IntegrationOp::OpenPrivacyPane { pane: LocalPermissionPane::Calendars }, "{named}");
        assert_eq!(w.result(&call).await.error, None, "{named}");
    }
    let call = w.call("integration_owner_step", json!({ "integration_id": "apple-calendar", "node_id": studio, "step": "probe", "ask_permission": true })).await;
    w.studio_answers(IntegrationResult::Probed { found: true, ok: false, reason: Some("Pill Node has not asked for access to your calendars yet".into()) }).await;
    let said = w.result(&call).await;
    assert!(format!("{:?} {}", said.error, said.content).contains("has not asked for"), "{said:?}");
    assert!(tokio::time::timeout(Duration::from_millis(400), w.studio.until("an ask it was never sent", order_of)).await.is_err(), "a thread's check asks nothing");
}

/// Wave 2A (Review 2): a thread's move of a connection's default machine is
/// held to the systems the integration runs on, as the member's own is: a
/// Mac-only one moved onto a Linux machine is refused at the thread's call
/// in the same words, never asked of the member, and the connection stays
/// where it was. A machine that says nothing of its system is still asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_move_of_a_mac_only_integration_onto_a_linux_machine_is_refused() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut w = World::open_with("integrations-proxy-thread-os-gate", &features, Runs::Laptop, |hub, plugins, _| {
        let to = plugins.join("integrations").join("apple-notes");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(self::plugins().join("integrations/apple-notes/pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let (box_id, box_key) = w.hub.pair("Box");
    let _linux = match StandIn::hello_os(&w.hub.address(), &box_id, &box_key, &features, "Ubuntu 24.04").await {
        Greeted::Welcomed(stand, _) => stand,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    {
        let client = &mut w.client;
        wait("the machine's system on its row", QUICK, || (client.get("row", json!({ "kind": "node", "id": box_id }))["row"]["os"] == "Ubuntu 24.04").then_some(()));
    }
    let studio = w.studio_id.clone();
    let notes = w.client.created("integration.connect", json!({ "integration_id": "apple-notes", "default_node": studio }));

    let refused = w.refused("integration_update", json!({ "connection": notes, "default_node": box_id })).await;
    assert!(refused.contains("Apple Notes runs on Macs only: Box is a Linux machine"), "{refused}");
    assert_eq!(w.client.get("row", json!({ "kind": "integration_connection", "id": notes }))["row"]["default_node_id"], studio.as_str(), "kept where it was");

    // A machine that says nothing of its system: let through to the ask.
    let laptop = w.laptop_id.clone();
    let call = w.call("integration_update", json!({ "connection": notes, "default_node": laptop })).await;
    let result = w.result(&call).await;
    assert_eq!(result.error, None, "{}", result.content);
}

/// itm_01MAH8FHDSXN8VZ3WCQF44M3PQ: with the whole built-in catalog, the ones
/// held back until their sign-in is ready are offered to no one: not in the
/// member's catalog, an agent's (a query for its own name, the setup
/// catalog) or a suggestion for its own job, and a connection is refused in
/// plain words by either of its ids, in any case. Those beside them are
/// (Figma, Figma Code Connect, Stripe Link), and so are the five offered
/// again on their vendors' hosted servers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_built_in_held_back_is_offered_to_no_one_and_refused_a_connection() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let mut w = World::open_with("integrations-proxy-held-back", &features, Runs::Laptop, |hub, plugins, _studio| {
        every_bundled(plugins);
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    let ids_in = |listed: &Value| -> Vec<String> { listed.as_array().unwrap_or_else(|| panic!("{listed}")).iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect() };

    // The member's catalog, whole but for them; an agent's setup one counts
    // as many and finds none of them.
    let read = w.client.get("read", json!({ "name": "integration.catalog", "args": {} }));
    let shipped = Catalog::load(&plugins()).len();
    let ids = ids_in(&read["entries"]);
    assert_eq!(ids.len(), shipped - HIDDEN_BUILT_IN_INTEGRATIONS.len());
    assert!(!ids.iter().any(|id| withheld_on_stable(id)), "{ids:?}");
    assert!(["cloudflare", "figma", "figma-code-connect", "stripe-link", "github", "datadog", "neon", "posthog", "stripe", "todoist"].iter().all(|id| ids.iter().any(|i| i == id)), "{ids:?}");
    let setup = w.answered("integration_catalog", json!({ "setup": true })).await;
    assert_eq!(setup["total"], json!(ids.len()), "{setup}");
    assert!(!ids_in(&setup["entries"]).iter().any(|id| withheld_on_stable(id)), "{setup}");

    for id in HIDDEN_BUILT_IN_INTEGRATIONS {
        let setup = w.answered("integration_catalog", json!({ "setup": true, "query": id })).await;
        assert!(!ids_in(&setup["entries"]).iter().any(|i| is_hidden_built_in(i)), "{id}: {setup}");
        let listed = w.answered("integration_catalog", json!({ "query": id.replace('-', " ") })).await;
        assert!(!ids_in(&listed["integrations"]).iter().any(|i| is_hidden_built_in(i)), "{id}: {listed}");
        for said in [id.to_string(), format!("dev.pill.{id}"), id.to_uppercase()] {
            let why = refusal(w.client.cmd("integration.connect", json!({ "integration_id": said, "default_node": studio })).unwrap_err());
            assert!(why.contains(&format!("{said} is temporarily disabled while its sign-in flow is being upgraded")), "{said}: {why}");
        }
    }
    for task in ["search Linear issues", "run Postgres migrations on Supabase", "refund a customer payment and check subscription invoices", "triage the top crash errors in Sentry"] {
        let suggested = w.answered("integration_suggest", json!({ "task": task })).await;
        assert!(!ids_in(&suggested["suggestions"]).iter().any(|i| is_hidden_built_in(i)), "{task}: {suggested}");
    }
    assert!(w.client.get("rows", json!({ "kind": "integration_connection" })).as_array().is_some_and(Vec::is_empty), "nothing was connected");
    // One beside them still connects, and so does one offered again.
    w.client.done("integration.connect", json!({ "integration_id": "figma", "default_node": studio }));
    w.client.done("integration.connect", json!({ "integration_id": "stripe" }));
    let _ = (&w.hub, &w.laptop_id);
}

/// NI-W5: an approved email sent through the real run (`exec_claiming`).
/// Its machine away, the member's yes is never spent; there, exactly the
/// approved draft is sent it, once. A refusal before the program starts is
/// said not sent, and one that stopped it midway not confirmed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approved_email_spends_its_yes_only_on_a_machine_that_is_there() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_EGRESS_PORTS_FEATURE, INTEGRATION_EXEC_STDIN_FEATURE];
    let mut w = World::open_with("integrations-proxy-outward", &features, Runs::Laptop, |hub, plugins, _| {
        let to = plugins.join("integrations").join("emails");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(self::plugins().join("integrations/emails/pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
        hub.set_env("PILL_HUB_FEATURES", "outward_email_cal_drafts");
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    // Kept at first by a machine that is paired and never on its line.
    let (attic, _) = w.hub.pair("the attic");
    let connection = w.client.created("integration.connect", json!({ "integration_id": "emails", "default_node": attic }));
    let profile = w.client.created("integration.profile_add", json!({ "integration_id": "emails", "name": "Work", "slug": "work", "provider": "gmail", "fields": { "email": "ops@pill.dev" }, "capability_tier": "standard" }));
    w.hub.signed_in(&profile);
    w.grant("emails", "standard");
    let approve = |w: &mut World, label: &str| -> String {
        let part = json!({ "kind": "outward_draft", "to": ["alex@supplier.example"], "subject": "Terms", "body": "Accepted.", "from_label": label, "integration_id": "emails" });
        let raised = w.client.done("ask.raise", json!({ "thread": w.thread, "title": "Send the terms?", "context": "The supplier asked for our terms today; approving sends this email as you.", "blocking": false, "parts": [part] }));
        let ask = raised.pointer("/output/ask/id").and_then(Value::as_str).unwrap_or_else(|| panic!("{raised}")).to_owned();
        w.client.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "web" }));
        ask
    };
    let summary = |w: &mut World, ask: &str| -> (bool, String, String) {
        let row = |w: &mut World, kind: &str, id: &str| w.client.get("rows", json!({ "kind": kind })).as_array().unwrap().iter().find(|r| r["row"]["id"] == id).unwrap_or_else(|| panic!("no {kind} {id}"))["row"].clone();
        let ask = row(w, "ask", ask);
        let part = &ask["parts"][0];
        let action = row(w, "outward_action", part["spec"]["outward_action_id"].as_str().unwrap());
        (!part["answer"]["used"].is_null(), action["status"].as_str().unwrap().to_owned(), action["summary"].as_str().unwrap().to_owned())
    };
    let tool = pill_hub::integrations::outward_email_cal::OUTWARD_SEND_TOOL;

    // Its machine away (a Mac asleep): nothing is spent, and it goes once
    // another keeps it.
    let ask = approve(&mut w, "Pill Ops <ops@pill.dev>");
    let away = w.refused(tool, json!({ "ask": ask, "part": "p1" })).await;
    assert!(away.contains("the attic") && away.contains("still good"), "{away}");
    let (used, status, _) = summary(&mut w, &ask);
    assert!(!used && status == "open", "{status}");
    w.client.done("integration.update", json!({ "connection": connection, "default_node": studio }));
    // Moved, its sign-in is not checked there yet: once it is, it sends.
    let unchecked = w.refused(tool, json!({ "ask": ask, "part": "p1" })).await;
    assert!(unchecked.contains("still good"), "{unchecked}");
    assert!(!summary(&mut w, &ask).0);
    w.hub.signed_in(&profile);

    // Shown as from another address than the profile sends as.
    for label in ["Pill <sales@pill.dev>", "Ops - other@pill.dev", "other@pill.dev (Pill)"] {
        let other = approve(&mut w, label);
        assert!(w.refused(tool, json!({ "ask": other, "part": "p1" })).await.contains("ask again with the right sender"), "{label}");
        assert!(!summary(&mut w, &other).0);
    }

    // Sent: the message on its standard input, once.
    let call = w.call(tool, json!({ "ask": ask, "part": "p1" })).await;
    let order = w.studio_runs_for(&call, "sent\n").await;
    let IntegrationOp::Exec { run, stdin, .. } = &order.op else { panic!("{:?}", order.op) };
    assert_eq!(run.argv, words(&["message", "send"]));
    assert!(stdin.as_deref().is_some_and(|m| m.starts_with("From: \"Pill Ops\" <ops@pill.dev>\r\nTo: alex@supplier.example\r\n")), "{stdin:?}");
    assert_eq!(w.result(&call).await.error, None);
    assert_eq!((summary(&mut w, &ask).0, summary(&mut w, &ask).1.as_str()), (true, "resolved"));
    assert!(w.refused(tool, json!({ "ask": ask, "part": "p1" })).await.contains("used already"));
    // A direct send is refused before any machine is asked.
    assert!(w.refused(EXEC_TOOL, json!({ "integration": "emails", "args": ["message", "add", "--send"] })).await.contains("outward_draft"));

    // Refused by the machine: not sent, unless it had started.
    for (reason, said) in [("himalaya could not start: no such file", "Not sent: "), ("himalaya timed out after 90s", "Not confirmed: "), ("himalaya's `stdin` could not be written: broken pipe", "Not confirmed: ")] {
        let ask = approve(&mut w, "Pill Ops <ops@pill.dev>");
        let call = w.call(tool, json!({ "ask": ask, "part": "p1" })).await;
        w.studio_answers(IntegrationResult::Refused { reason: reason.into() }).await;
        assert!(w.result(&call).await.error.is_some());
        let (used, status, line) = summary(&mut w, &ask);
        assert!(used && status == "cancelled" && line.starts_with(said), "{status} {line}");
    }
}

/// Calendar & Contacts is offered by a hub that says `integration_vdirsyncer`,
/// as a Stable one told nothing does, and by no other, whatever it says of the
/// hosting CLIs: elsewhere in neither catalog, never suggested, and refused a
/// connection by either id; there listed, suggested and connected as any
/// other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calendar_and_contacts_is_offered_only_by_a_hub_that_says_so() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    let ids_in = |listed: &Value| -> Vec<String> { listed.as_array().unwrap_or_else(|| panic!("{listed}")).iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect() };
    let has = |listed: &Value, id: &str| ids_in(listed).iter().any(|i| i == id);
    for (name, told, clis, offered) in
        [("stable", None, true, true), ("neither", Some("-integration_dev_clis_native_login,-integration_vdirsyncer"), false, false), ("own", Some("-integration_dev_clis_native_login"), false, true), ("clis", Some("-integration_vdirsyncer"), true, false)]
    {
        let mut w = World::open_with(&format!("integrations-proxy-calendar-{name}"), &features, Runs::Laptop, |hub, plugins, _studio| {
            every_bundled(plugins);
            hub.stop();
            hub.set_env("PILL_APP_VERSION", "1.0.0");
            if let Some(told) = told {
                hub.set_env("PILL_FEATURES", told);
            }
            hub.start_again();
        })
        .await;
        let studio = w.studio_id.clone();
        let read = w.client.get("read", json!({ "name": "integration.catalog", "args": {} }));
        assert_eq!((has(&read["entries"], "vdirsyncer"), has(&read["entries"], "flyctl"), has(&read["entries"], "vercel")), (offered, clis, true), "{name}");
        let setup = w.answered("integration_catalog", json!({ "setup": true })).await;
        assert_eq!(setup["total"], json!(ids_in(&read["entries"]).len()), "{name}: {setup}");
        let setup = w.answered("integration_catalog", json!({ "setup": true, "query": "vdirsyncer" })).await;
        assert_eq!(has(&setup["entries"], "vdirsyncer"), offered, "{name}: {setup}");
        let listed = w.answered("integration_catalog", json!({ "query": "vdirsyncer" })).await;
        assert_eq!(has(&listed["integrations"], "vdirsyncer"), offered, "{name}: {listed}");
        let suggested = w.answered("integration_suggest", json!({ "task": "sync my calendar events and contacts" })).await;
        assert_eq!(has(&suggested["suggestions"], "vdirsyncer"), offered, "{name}: {suggested}");
        for said in ["VDIRSYNCER", "dev.pill.vdirsyncer", "vdirsyncer"] {
            if offered {
                continue;
            }
            let why = refusal(w.client.cmd("integration.connect", json!({ "integration_id": said, "default_node": studio })).unwrap_err());
            assert!(why.contains(&format!("{said} is temporarily disabled while its sign-in flow is being upgraded")), "{name}: {said}: {why}");
        }
        if offered {
            w.client.done("integration.connect", json!({ "integration_id": "vdirsyncer", "default_node": studio }));
        }
        let connected = w.client.get("rows", json!({ "kind": "integration_connection" })).as_array().map_or(0, Vec::len);
        assert_eq!(connected, usize::from(offered), "{name}");
    }
}

/// `itm_01MAH8HM8XH85AXPADP0ZCZAZW`: Fly.io, Railway, Netlify, Heroku and
/// PlanetScale, signed in through the browser, are offered by a hub that
/// says `integration_dev_clis_native_login`, as a Stable one told nothing
/// does, and by no other: elsewhere in neither catalog, never suggested, and
/// refused a connection by either id; there listed, suggested and connected
/// as any other, its profile kept to the way it signs in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hosting_clis_are_offered_only_by_a_hub_that_says_so() {
    let features = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    const JOBS: [(&str, &str); 5] = [("flyctl", "deploy machines on fly.io"), ("heroku", "scale heroku dynos and check logs"), ("netlify", "netlify site deploy"), ("planetscale", "planetscale deploy request"), ("railway", "railway deploy logs")];
    let ids_in = |listed: &Value| -> Vec<String> { listed.as_array().unwrap_or_else(|| panic!("{listed}")).iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect() };
    // Calendar & Contacts is staged by a feature of its own: offered or not, it says nothing of the five.
    for (name, told, offered) in [("stable", None, true), ("off", Some("-integration_dev_clis_native_login"), false), ("on", Some("none,integration_dev_clis_native_login"), true)] {
        let mut w = World::open_with(&format!("integrations-proxy-hosting-clis-{name}"), &features, Runs::Laptop, |hub, plugins, _studio| {
            every_bundled(plugins);
            hub.stop();
            hub.set_env("PILL_APP_VERSION", "1.0.0");
            if let Some(told) = told {
                hub.set_env("PILL_FEATURES", told);
            }
            hub.start_again();
        })
        .await;
        let studio = w.studio_id.clone();
        let read = w.client.get("read", json!({ "name": "integration.catalog", "args": {} }));
        let ids = ids_in(&read["entries"]);
        for (id, feature) in STAGED_BUILT_IN_INTEGRATIONS {
            let said = if *feature == DEV_CLIS_SIGN_IN { offered } else { name != "on" };
            assert_eq!(ids.iter().any(|i| i == id), said, "{name}: {id}");
        }
        assert!(ids.iter().any(|i| i == "vercel") && !ids.iter().any(|i| is_hidden_built_in(i)), "{name}: {ids:?}");
        // An agent's setup catalog counts as many, and gives one of them to a
        // query for its own id only where it is offered.
        let setup = w.answered("integration_catalog", json!({ "setup": true })).await;
        assert_eq!(setup["total"], json!(ids.len()), "{name}: {setup}");
        for (id, task) in JOBS {
            let setup = w.answered("integration_catalog", json!({ "setup": true, "query": id })).await;
            assert_eq!(ids_in(&setup["entries"]).iter().any(|i| i == id), offered, "{name}: {setup}");
            let listed = w.answered("integration_catalog", json!({ "query": id })).await;
            assert_eq!(ids_in(&listed["integrations"]).iter().any(|i| i == id), offered, "{name}: {listed}");
            let suggested = w.answered("integration_suggest", json!({ "task": task })).await;
            assert_eq!(ids_in(&suggested["suggestions"]).iter().any(|i| i == id), offered, "{name}: {suggested}");
            if offered {
                w.client.done("integration.connect", json!({ "integration_id": id, "default_node": studio }));
            } else {
                for said in [id.to_string(), format!("dev.pill.{id}"), id.to_uppercase()] {
                    let why = refusal(w.client.cmd("integration.connect", json!({ "integration_id": said, "default_node": studio })).unwrap_err());
                    assert!(why.contains(&format!("{said} is temporarily disabled while its sign-in flow is being upgraded")), "{name}: {said}: {why}");
                }
            }
        }
        let connected = w.client.get("rows", json!({ "kind": "integration_connection" })).as_array().map_or(0, Vec::len);
        assert_eq!(connected, if offered { JOBS.len() } else { 0 }, "{name}");
        if !offered {
            continue;
        }
        for id in ["flyctl", "railway", "netlify", "heroku"] {
            for (slug, from, to) in [("own", "browser", "api_token"), ("kept", "api_token", "browser")] {
                let profile = w.client.created("integration.profile_add", json!({ "integration_id": id, "name": slug, "slug": slug, "provider": from }));
                let why = refusal(w.client.cmd("integration.profile_update", json!({ "profile": profile, "provider": to })).unwrap_err());
                assert!(why.contains("add another profile for the other way"), "{id}, {from} to {to}: {why}");
                w.client.done("integration.profile_update", json!({ "profile": profile, "provider": from }));
            }
        }
    }
}

/// A profile whose folder is seeded (Calendar & Contacts) stays one
/// account's, through the command itself: another provider or account is
/// refused and nothing kept of it; the same values, a value it did not have
/// and its name are taken. Its shipped manifest, under an id of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_seeded_profile_is_never_moved_to_another_account() {
    const CALENDAR: &str = "calendar-desk";
    let mut w = World::open_with("integrations-proxy-seeded", &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE], Runs::Laptop, |hub, root, _| {
        let to = root.join("integrations").join(CALENDAR);
        std::fs::create_dir_all(&to).unwrap();
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(plugins().join("integrations/vdirsyncer/pill-plugin.json")).unwrap()).unwrap();
        manifest["id"] = json!(format!("dev.pill.{CALENDAR}"));
        std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
        hub.stop();
        hub.start_again();
    })
    .await;
    let studio = w.studio_id.clone();
    w.client.done("integration.connect", json!({ "integration_id": CALENDAR, "default_node": studio }));
    let mine = json!({ "caldav_url": "https://dav.example.com/c/", "username": "jane" });
    let home = w.client.created("integration.profile_add", json!({ "integration_id": CALENDAR, "name": "Home", "slug": "home", "provider": "custom", "fields": mine }));
    for (change, says) in [
        (json!({ "provider": "icloud", "fields": { "email": "me@icloud.com" } }), "Add a new profile to switch providers"),
        (json!({ "clear": ["provider", "fields"] }), "Add a new profile to switch providers"),
        (json!({ "clear": ["fields"] }), "Add a new profile to connect a different account"),
        (json!({ "fields": { "caldav_url": "https://dav.example.com/c/", "username": "sam" } }), "Add a new profile to connect a different account"),
    ] {
        let mut args = change.clone();
        args["profile"] = json!(home);
        let refused = w.client.cmd("integration.profile_update", args).unwrap_err().to_string();
        assert!(refused.contains(says), "{change}: {refused}");
    }
    w.client.done("integration.profile_update", json!({ "profile": home, "fields": mine }));
    w.client.done("integration.profile_update", json!({ "profile": home, "name": "House" }));
    w.client.done("integration.profile_update", json!({ "profile": home, "fields": { "caldav_url": "https://dav.example.com/c", "carddav_url": "https://dav.example.com/a/", "username": "jane" } }));
    let rows = w.client.get("rows", json!({ "kind": "integration_profile" }));
    let row = rows.as_array().unwrap().iter().map(|row| &row["row"]).find(|row| row["id"] == home.as_str()).unwrap_or_else(|| panic!("{rows}"));
    assert_eq!((row["provider"].as_str(), row["fields"]["username"].as_str(), row["fields"]["carddav_url"].as_str()), (Some("custom"), Some("jane"), Some("https://dav.example.com/a/")));
}

/// Wave 4B: a sign-in already on a machine is looked for and used only for
/// the owner, only where the hub offers it, only on a machine that says it
/// can, and only for the built-in it is; and a profile reads signed in only
/// on that machine's word that the live check passed with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_already_on_a_machine_is_used_only_once_its_check_passes_there() {
    use pill_proto::integrations_exec::{LocalSigninDetail, LocalSigninFault, LocalSigninSource, INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE};
    const NOW: &[&str] = &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE];
    const BEFORE: &[&str] = &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE];
    let start = |name: &str, features: &str| {
        let scratch = Scratch::new(name);
        let root = scratch.dir.join("plugins");
        for id in ["aws", "github", "cloudflare", "tailscale", "dia", "planetscale", "flyctl", "gitlab"] {
            let to = root.join("integrations").join(id);
            std::fs::create_dir_all(&to).unwrap();
            std::fs::copy(plugins().join("integrations").join(id).join("pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
        }
        let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", root.to_str().unwrap()), ("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_FEATURES", features)]);
        (scratch, hub)
    };
    async fn hello(hub: &HubProcess, id: &str, key: &str, features: &[&str]) -> StandIn {
        match StandIn::hello_os(&hub.address(), id, key, features, "macOS 27").await {
            Greeted::Welcomed(stand, _) => stand,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }
    async fn next(stand: &mut StandIn, result: IntegrationResult) -> IntegrationOp {
        let order = tokio::time::timeout(QUICK, stand.until("the machine's order", order_of)).await.expect("the machine is asked");
        stand.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result })).await;
        order.op
    }
    async fn quiet(stand: &mut StandIn, why: &str) {
        assert!(tokio::time::timeout(Duration::from_millis(400), stand.until("an order it was never sent", order_of)).await.is_err(), "{why}");
    }
    const DETECT: &str = "integration.local_signin_detect";
    const ADOPT: &str = "integration.profile_local_signin_adopt";
    const CANCEL: &str = "integration.profile_local_signin_cancel";

    // Not offered: refused, with no machine asked.
    let (_off, hub) = start("integrations-local-signin-off", "stable,-local_signin_adopt");
    let mut client = hub.client();
    let (id, key) = hub.pair("Studio");
    let mut studio = hello(&hub, &id, &key, NOW).await;
    for name in [DETECT, ADOPT, CANCEL] {
        let refused = client.cmd(name, json!({ "integration_id": "github", "node_id": id, "attempt": "press-0001" })).unwrap_err();
        assert!(refused.to_string().contains("not turned on"), "{refused}");
    }
    quiet(&mut studio, "a hub that does not offer it").await;
    drop(hub);

    // PlanetScale and Fly.io are offered by a part of their own.
    let (_on, hub) = start("integrations-local-signin", "local_signin_adopt,integration_dev_clis_native_login");
    let mut client = hub.client();
    let (id, key) = hub.pair("Studio");
    let (old_id, old_key) = hub.pair("Attic");
    let mut studio = hello(&hub, &id, &key, NOW).await;
    let mut old = hello(&hub, &old_id, &old_key, BEFORE).await;
    let send = |name: &'static str, args: Value| {
        let mut client = hub.client();
        tokio::task::spawn_blocking(move || client.cmd(name, args))
    };
    let caps = client.try_get("read", json!({ "name": "integration.catalog", "args": { "only": "node_capabilities" } })).unwrap()["node_capabilities"].clone();
    assert_eq!((&caps[&id]["local_signin_adopt"], &caps[&old_id]["local_signin_adopt"]), (&json!(true), &json!(false)));

    // Looked for: the hub names the source, and says back only what it holds
    // to be a name.
    let asked = send(DETECT, json!({ "integration_id": "aws", "node_id": id }));
    let op = next(&mut studio, IntegrationResult::LocalSigninDetected { found: true, account_hint: Some("/Users/jane/.aws/credentials".into()), detail: Some(LocalSigninDetail::Temporary) }).await;
    assert_eq!(op, IntegrationOp::LocalSigninDetect { integration_id: "aws".into(), source: LocalSigninSource::AwsLocalConfig });
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_local_signin_detected", "found": true, "source_label": "AWS CLI", "provider_hint": "access_key", "detail": "temporary" }));
    let asked = send(DETECT, json!({ "integration_id": "github", "node_id": id, "source": "github_local_config" }));
    next(&mut studio, IntegrationResult::LocalSigninDetected { found: false, account_hint: Some("octocat".into()), detail: None }).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_local_signin_detected", "found": false }));
    for (args, why) in [
        (json!({ "integration_id": "gitlab", "node_id": id }), "no sign-in of its own"),
        (json!({ "integration_id": "github", "node_id": id, "source": "aws_local_config" }), "not GitHub's own"),
        (json!({ "integration_id": "github", "node_id": id, "source": "/etc/passwd" }), "not GitHub's own"),
        (json!({ "integration_id": "github" }), "node_id"),
        (json!({ "integration_id": "github", "node_id": old_id }), "Attic runs a pill.dev from before"),
    ] {
        let refused = client.cmd(DETECT, args.clone()).unwrap_err();
        assert!(refused.to_string().contains(why), "{args}: {refused}");
    }
    quiet(&mut old, "a machine from before").await;

    // Used for a new profile: planned with the way's own check, and signed in
    // only on the machine's word that it passed.
    let mut made = |integration: &str, name: &str, provider: Option<&str>| {
        if name == "Work" {
            client.done("integration.connect", json!({ "integration_id": integration, "default_node": id }));
        }
        let mut args = json!({ "integration_id": integration, "name": name, "slug": name.to_lowercase() });
        if let Some(provider) = provider {
            args["provider"] = json!(provider);
        }
        client.created("integration.profile_add", args)
    };
    let (cloudflare, aws, typed, planetscale, tailscale) = (made("cloudflare", "Work", Some("oauth")), made("aws", "Work", None), made("cloudflare", "Token", Some("api_token")), made("planetscale", "Work", None), made("tailscale", "Work", None));
    let row = |profile: &str| hub.client().get("row", json!({ "kind": "integration_profile", "id": profile }))["row"].clone();
    let state = |profile: &str| row(profile)["auth_state"].as_str().unwrap_or_default().to_owned();
    let account = |profile: &str| row(profile)["account_label"].as_str().unwrap_or_default().to_owned();
    assert_eq!(state(&cloudflare), "unchecked");
    let not = |fault: LocalSigninFault| IntegrationResult::LocalSigninAdopted { adopted: false, saved: Vec::new(), account_label: None, fault: Some(fault) };
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
    let IntegrationOp::ProfileLocalSigninAdopt { run, source, expect_json, .. } = next(&mut studio, not(LocalSigninFault::Unreachable)).await else { panic!("an adoption") };
    assert_eq!((run.argv, run.profile.as_str(), source), (words(&["auth", "whoami", "--json"]), "work", LocalSigninSource::CloudflareLocalConfig));
    assert_eq!(expect_json, [("authenticated".to_owned(), json!(true)), ("tokenValid".to_owned(), json!(true))].into());
    let said = asked.await.unwrap().unwrap()["output"].clone();
    assert!(said["ok"] == false && said["error"].as_str().unwrap().starts_with("Pill couldn't reach"), "{said}");
    assert_eq!(state(&cloudflare), "unchecked", "nothing was found of it");
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
    next(&mut studio, not(LocalSigninFault::Rejected)).await;
    let said = asked.await.unwrap().unwrap()["output"].clone();
    assert_eq!(said["error"], "The Cloudflare CLI sign-in on Studio has expired or was revoked. Renew it there, or sign in below.");
    // The profile's own page has nothing "below".
    assert_eq!((state(&cloudflare).as_str(), row(&cloudflare)["auth_reason"].as_str()), ("expired", Some("The Cloudflare CLI sign-in on Studio has expired or was revoked.")));
    // A check that did not finish says nothing of the sign-in.
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": typed }));
    assert!(asked.await.unwrap().unwrap_err().to_string().contains("signs in another way"));
    let asked = send(ADOPT, json!({ "integration_id": "aws", "profile_id": aws }));
    next(&mut studio, not(LocalSigninFault::CheckFailed)).await;
    let said = asked.await.unwrap().unwrap()["output"].clone();
    assert!(said["error"].as_str().unwrap().starts_with("Pill couldn't check the AWS CLI sign-in on Studio."), "{said}");
    assert_eq!(state(&aws), "unchecked");
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
    next(&mut studio, IntegrationResult::LocalSigninAdopted { adopted: true, saved: vec!["SOMETHING_ELSE".into()], account_label: Some("jane.doe@mail.example.com".into()), fault: None }).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"], json!({ "kind": "integration_local_signin_adopted", "ok": true, "saved_keys": [], "account_label": "jane.doe@mail.example.com" }));
    // Whose it is, kept by the hub as it is said good: no sheet writes it.
    assert_eq!((state(&cloudflare).as_str(), account(&cloudflare).as_str()), ("ok", "jane.doe@mail.example.com"));

    // Signed in again and canceled while its machine checks: the machine is
    // told which press, and the profile is left as it was, no check asked.
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare, "attempt": "press-0001" }));
    let order = tokio::time::timeout(QUICK, studio.until("the adoption", order_of)).await.unwrap();
    assert!(matches!(&order.op, IntegrationOp::ProfileLocalSigninAdopt { attempt, .. } if attempt == "press-0001"), "{order:?}");
    let canceled = send(CANCEL, json!({ "integration_id": "cloudflare", "profile_id": cloudflare, "node_id": id, "attempt": "press-0001" }));
    let op = next(&mut studio, IntegrationResult::LocalSigninCancelled { stopped: true }).await;
    assert_eq!(op, IntegrationOp::ProfileLocalSigninCancel { integration_id: "cloudflare".into(), profile: "work".into(), attempt: "press-0001".into() });
    assert_eq!(canceled.await.unwrap().unwrap()["output"], json!({ "kind": "integration_local_signin_cancelled", "stopped": true }));
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: not(LocalSigninFault::Cancelled) })).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["error"], "Sign-in was canceled before it finished.");
    quiet(&mut studio, "a canceled press asks for no check").await;
    assert_eq!((state(&cloudflare).as_str(), account(&cloudflare).as_str()), ("ok", "jane.doe@mail.example.com"));
    for (args, why) in [
        (json!({ "integration_id": "cloudflare", "profile_id": cloudflare }), "attempt"),
        (json!({ "integration_id": "cloudflare", "profile_id": cloudflare, "attempt": "../../x" }), "attempt"),
        (json!({ "integration_id": "cloudflare", "attempt": "press-0001" }), "profile_id"),
    ] {
        let refused = client.cmd(CANCEL, args.clone()).unwrap_err();
        assert!(refused.to_string().contains(why), "{args}: {refused}");
    }
    // One kept as another account's is that account's at once.
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
    next(&mut studio, IntegrationResult::LocalSigninAdopted { adopted: true, saved: Vec::new(), account_label: Some("octo-home".into()), fault: None }).await;
    asked.await.unwrap().unwrap();
    assert_eq!(account(&cloudflare), "octo-home");
    // One signed in already that is not replaced stays so only on a check of
    // its own.
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
    next(&mut studio, not(LocalSigninFault::Rejected)).await;
    assert!(matches!(next(&mut studio, IntegrationResult::Probed { found: true, ok: true, reason: None }).await, IntegrationOp::Probe { .. }));
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], false);
    assert_eq!(state(&cloudflare), "ok");
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
    next(&mut studio, not(LocalSigninFault::Rejected)).await;
    next(&mut studio, IntegrationResult::Probed { found: true, ok: false, reason: Some("its test failed: not signed in".into()) }).await;
    asked.await.unwrap().unwrap();
    assert_eq!(state(&cloudflare), "expired");

    // Sent, and never answered as it should be (its machine gone, or silent):
    // the profile may hold either sign-in, so it names nobody and is not
    // checked yet.
    let odd = |id: String| NodeFrame::ReaderRunResult(serde_json::from_value(json!({ "id": id, "outcome": "ok" })).unwrap());
    let signed_in = async |studio: &mut StandIn, label: &str| {
        let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
        next(studio, IntegrationResult::LocalSigninAdopted { adopted: true, saved: Vec::new(), account_label: Some(label.into()), fault: None }).await;
        asked.await.unwrap().unwrap();
        assert_eq!((state(&cloudflare).as_str(), account(&cloudflare).as_str()), ("ok", label));
    };
    signed_in(&mut studio, "old@example.com").await;
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
    let order = tokio::time::timeout(QUICK, studio.until("the adoption", order_of)).await.unwrap();
    studio.send(&odd(order.id)).await;
    assert!(asked.await.unwrap().is_err());
    assert_eq!((state(&cloudflare).as_str(), account(&cloudflare).as_str()), ("unchecked", ""));
    assert_eq!(row(&cloudflare)["health_consecutive_failures"].as_u64().unwrap_or_default(), 0);
    // Asked again and signed in while the first waited: its end, however
    // late, says nothing of the newer sign-in.
    signed_in(&mut studio, "old@example.com").await;
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
    let order = tokio::time::timeout(QUICK, studio.until("the adoption", order_of)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    signed_in(&mut studio, "new@example.com").await;
    studio.send(&odd(order.id)).await;
    assert!(asked.await.unwrap().is_err());
    assert_eq!((state(&cloudflare).as_str(), account(&cloudflare).as_str()), ("ok", "new@example.com"));
    // Moved while it was asked: what is on the machine it left says nothing
    // of it.
    signed_in(&mut studio, "old@example.com").await;
    let asked = send(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare }));
    let order = tokio::time::timeout(QUICK, studio.until("the adoption", order_of)).await.unwrap();
    client.done("integration.profile_update", json!({ "profile": cloudflare, "node": old_id }));
    studio.send(&odd(order.id)).await;
    assert!(asked.await.unwrap().is_err());
    assert_eq!(account(&cloudflare), "old@example.com");
    // Never sent, to a machine that takes no such order: nothing changed.
    let refused = client.cmd(ADOPT, json!({ "integration_id": "cloudflare", "profile_id": cloudflare })).unwrap_err();
    assert!(refused.to_string().contains("Attic runs a pill.dev from before"), "{refused}");
    assert_eq!(account(&cloudflare), "old@example.com");
    client.done("integration.profile_update", json!({ "profile": cloudflare, "node": id }));

    // AWS's key ID is sealed on its machine: planned as a secret there, for
    // the check and every run after. It does not say whose it is, so the
    // name of the one before goes.
    client.done("integration.profile_update", json!({ "profile": aws, "account_label": "the-account-before" }));
    let asked = send(ADOPT, json!({ "integration_id": "aws", "profile_id": aws }));
    let saved = words(&["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY"]);
    let IntegrationOp::ProfileLocalSigninAdopt { run, .. } = next(&mut studio, IntegrationResult::LocalSigninAdopted { adopted: true, saved: saved.clone(), account_label: None, fault: None }).await else { panic!("an adoption") };
    assert!(saved.iter().all(|name| run.secret_envs.contains(name)) && !run.profile_env.contains_key("AWS_ACCESS_KEY_ID"), "{run:?}");
    assert_eq!(asked.await.unwrap().unwrap()["output"]["saved_keys"], json!(saved));
    assert_eq!((state(&aws).as_str(), account(&aws).as_str()), ("ok", ""));
    client.done("integration.profile_update", json!({ "profile": aws, "provider": "access_key", "fields": { "access_key_id": "AKIAEXAMPLE000000001" } }));
    client.done("integration.profile_update", json!({ "profile": planetscale, "fields": { "organization": "acme", "service_token_id": "abc" } }));
    for (integration, profile, why) in [("aws", &aws, "values of its own"), ("planetscale", &planetscale, "values of its own"), ("cloudflare", &typed, "signs in another way")] {
        let refused = client.cmd(ADOPT, json!({ "integration_id": integration, "profile_id": profile })).unwrap_err();
        assert!(refused.to_string().contains(why), "{integration}: {refused}");
    }
    // Beside a sign-in of its own, a copied token goes where a pasted one
    // does: a profile naming no way takes it, one that signs in the other
    // way never.
    let asked = send(DETECT, json!({ "integration_id": "flyctl", "node_id": id }));
    next(&mut studio, IntegrationResult::LocalSigninDetected { found: true, account_hint: None, detail: None }).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["provider_hint"], "api_token");
    client.done("integration.connect", json!({ "integration_id": "flyctl", "default_node": id }));
    let mut fly = |name: &str, provider: Option<&str>| {
        let mut args = json!({ "integration_id": "flyctl", "name": name, "slug": name.to_lowercase() });
        if let Some(provider) = provider {
            args["provider"] = json!(provider);
        }
        client.created("integration.profile_add", args)
    };
    let (copied, browser) = (fly("Copied", None), fly("Browser", Some("browser")));
    let asked = send(ADOPT, json!({ "integration_id": "flyctl", "profile_id": copied }));
    let IntegrationOp::ProfileLocalSigninAdopt { run, .. } = next(&mut studio, IntegrationResult::LocalSigninAdopted { adopted: true, saved: words(&["FLY_API_TOKEN"]), account_label: None, fault: None }).await else { panic!("an adoption") };
    assert_eq!(run.required_secret_envs, words(&["FLY_API_TOKEN"]));
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
    let refused = client.cmd(ADOPT, json!({ "integration_id": "flyctl", "profile_id": browser })).unwrap_err();
    assert!(refused.to_string().contains("signs in another way"), "{refused}");
    // Tailscale's own check runs nothing: its machine's word alone.
    let asked = send(ADOPT, json!({ "integration_id": "tailscale", "profile_id": tailscale }));
    next(&mut studio, not(LocalSigninFault::NotFound)).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], false);
    assert_ne!(state(&tailscale), "ok");
    // Up, then once not answering: that may pass, so it stays as it was,
    // whatever the words shown for it.
    let asked = send(ADOPT, json!({ "integration_id": "tailscale", "profile_id": tailscale }));
    next(&mut studio, IntegrationResult::LocalSigninAdopted { adopted: true, saved: Vec::new(), account_label: None, fault: None }).await;
    asked.await.unwrap().unwrap();
    assert_eq!(state(&tailscale), "ok");
    let asked = send(ADOPT, json!({ "integration_id": "tailscale", "profile_id": tailscale }));
    next(&mut studio, not(LocalSigninFault::Unreachable)).await;
    let said = asked.await.unwrap().unwrap()["output"].clone();
    assert!(said["error"].as_str().unwrap().contains("Check again") && !said["error"].as_str().unwrap().contains("Try again"), "{said}");
    assert_eq!((state(&tailscale).as_str(), row(&tailscale)["health_consecutive_failures"].as_u64()), ("ok", Some(1)));
    quiet(&mut studio, "nothing more was asked").await;
}
