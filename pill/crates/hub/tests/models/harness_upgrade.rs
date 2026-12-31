//! A hub seeded harness rows from the defaults an earlier version shipped.
//! Started on today's, it brings those rows up to them: Codex's config no
//! longer names the model (it is given on each run) and switches its remote
//! feature gates off, Antigravity is given
//! the thread's model and its API route, Muse installs with bash, and OpenCode installs and
//! reads its sessions as 2.x (the only OpenCode pill runs). What a member
//! changed stays as it is, but for Codex's remote feature gates, switched
//! off where their config says nothing of them (as it is saved, too). A Gemini CLI (`acp.gemini`) table an earlier hub shipped
//! is no longer taken: pill no longer runs it.
//!
//! Run with `cargo test -p pill-hub --test models harness_upgrade::`.

use crate::common;

use common::*;
use serde_json::{json, Value};

const CODEX: &str = include_str!("../../../../harnesses/codex.json");
const ANTIGRAVITY: &str = include_str!("../../../../harnesses/antigravity.json");
const MUSE: &str = include_str!("../../../../harnesses/muse.json");
const OPENCODE: &str = include_str!("../../../../harnesses/opencode.json");
const OPENCODE_CONFIG: &str = "file.{home}/xdg/config/opencode/opencode.json";
const OPENCODE_1_SESSIONS: &str = include_str!("../../src/opencode_sessions_1x.json");
const OPENCODE_1_RUN: &str = "curl -fsSL https://opencode.ai/install | bash";
const OPENCODE_1_RUN_VERSION: &str = "curl -fsSL https://opencode.ai/install | bash -s -- --version {version}";
const MUSE_SH: &str = "curl -fsSL https://dev.meta.ai/install.sh | sh";
const CONFIG: &str = "file.{home}/config.toml";
const MODEL_LINE: &str = "model = \"{models.default}\"\n";

/// Codex's defaults as they shipped before `model_in_run`.
fn codex_before() -> Value {
    let mut file: Value = serde_json::from_str(CODEX).unwrap();
    file.as_object_mut().unwrap().remove("model_in_run");
    let prefix = |files: &mut Value| {
        for one in files.as_array_mut().unwrap() {
            if one["path"] == "{home}/config.toml" {
                one["body"] = Value::String(format!("{MODEL_LINE}{}", one["body"].as_str().unwrap()));
            }
        }
    };
    prefix(&mut file["files"]);
    prefix(&mut file["account"]["files"]);
    file
}

/// The `[features]` Codex 0.177 turned on that compete with pill, as
/// today's config switches them off.
const CODEX_PETS_OFF: &str = "pets = false\npets_creation = false\nexternal_agent_memory_import = false\n";

/// Codex's defaults as they shipped before its pets, pet creation and
/// import of another agent's memories were switched off: today's without
/// those lines in its config and its account's.
fn codex_pets_on() -> Value {
    let mut file: Value = serde_json::from_str(CODEX).unwrap();
    let strip = |files: &mut Value| {
        for one in files.as_array_mut().unwrap() {
            if one["path"] == "{home}/config.toml" {
                let body = one["body"].as_str().unwrap();
                assert_eq!(body.matches(CODEX_PETS_OFF).count(), 1, "{body}");
                one["body"] = Value::String(body.replacen(CODEX_PETS_OFF, "", 1));
            }
        }
    };
    strip(&mut file["files"]);
    strip(&mut file["account"]["files"]);
    file
}

/// A Codex `config.toml` body as it was before its remote feature gates
/// were switched off: without the one `[features]` line that does it.
fn without_gates_off(body: &str) -> String {
    let kept: Vec<&str> = body.lines().filter(|line| !line.ends_with("_gates = false")).collect();
    assert_eq!(kept.len() + 1, body.lines().count(), "one line switches the gates off: {body}");
    format!("{}\n", kept.join("\n"))
}

/// The line that switches Codex's remote feature gates off, as shipped.
fn gates_off_line() -> String {
    let today = shipped(CODEX);
    let body = today["files"][0]["body"].as_str().unwrap();
    format!("{}\n", body.lines().find(|line| line.ends_with("_gates = false")).unwrap())
}

/// The `config.toml` a Codex row's account holds.
fn account_config(codex: &serde_json::Map<String, Value>) -> String {
    let account: Value = serde_json::from_str(codex["account"].as_str().unwrap()).unwrap();
    account["files"][0]["body"].as_str().unwrap().to_owned()
}

/// Codex's defaults as they shipped before its remote feature gates were
/// switched off: those from before its pets were ([`codex_pets_on`]) without
/// that line, in its config and its account's.
fn codex_gates_on() -> Value {
    let mut file = codex_pets_on();
    let take = |files: &mut Value| {
        for one in files.as_array_mut().unwrap() {
            if one["path"] == "{home}/config.toml" {
                one["body"] = Value::String(without_gates_off(one["body"].as_str().unwrap()));
            }
        }
    };
    take(&mut file["files"]);
    take(&mut file["account"]["files"]);
    file
}

/// Codex's defaults as they shipped with every thread at `low` effort:
/// those from before its remote feature gates were switched off with
/// `model_reasoning_effort = "low"` back in its config and its account's,
/// and without its config's `request_max_retries = 0` (added after the
/// effort was taken out).
fn codex_effort_low() -> Value {
    let mut file = codex_gates_on();
    for one in file["files"].as_array_mut().unwrap() {
        if one["path"] == "{home}/config.toml" {
            let body = one["body"].as_str().unwrap();
            assert!(body.contains("request_max_retries = 0\n"), "{body}");
            one["body"] = Value::String(body.replacen("request_max_retries = 0\n", "", 1));
        }
    }
    let put = |files: &mut Value, after: &str| {
        for one in files.as_array_mut().unwrap() {
            if one["path"] == "{home}/config.toml" {
                let body = one["body"].as_str().unwrap();
                assert!(body.contains(after) && !body.contains("model_reasoning_effort"), "{body}");
                one["body"] = Value::String(body.replacen(after, &format!("{after}model_reasoning_effort = \"low\"\n"), 1));
            }
        }
    };
    put(&mut file["files"], "model_provider = \"pill\"\n");
    put(&mut file["account"]["files"], "forced_login_method = \"chatgpt\"\n");
    file
}

/// The Gemini CLI's defaults as an earlier hub shipped them.
fn gemini_before() -> Value {
    json!({ "harness": "acp.gemini", "env": { "GEMINI_MODEL": "{model}", "DO_NOT_TRACK": "1" }, "home": { "env": { "GEMINI_CLI_HOME": "{home}" }, "dirs": [".gemini/skills"] } })
}

/// agy's own skills folder in its home, shipped later than the rest: the
/// default working folder of its commands.
const AGY_CLI_SKILLS: &str = ".gemini/antigravity-cli/skills";

/// Antigravity's defaults as they shipped before `model_in_run`, its API
/// route and agy's own skills folder: no gateway sign-in, no
/// `settings.json`, an empty account, and a home made with no
/// `antigravity-cli/skills` and agy's updater switched off with the `"1"`
/// agy 1.6.1 and earlier ignore.
fn antigravity_before() -> Value {
    let mut file: Value = serde_json::from_str(ANTIGRAVITY).unwrap();
    let object = file.as_object_mut().unwrap();
    object.remove("model_in_run");
    object.remove("files");
    object.insert("account".into(), json!({}));
    let env = object["env"].as_object_mut().unwrap();
    for name in ["AGY_ACP_ENABLE_GATEWAY_AUTH", "AGY_LLM_GATEWAY_URL", "AGY_LLM_GATEWAY_API_KEY", "AGY_LLM_GATEWAY_MODELS"] {
        env.remove(name);
    }
    let no_update = &mut object["home"]["env"]["AGY_CLI_DISABLE_AUTO_UPDATE"];
    assert_eq!(*no_update, "true", "today's home switches agy's updater off as agy reads it");
    *no_update = json!("1");
    let dirs = object["home"]["dirs"].as_array_mut().unwrap();
    let shipped = dirs.len();
    dirs.retain(|dir| dir != AGY_CLI_SKILLS);
    assert_eq!(dirs.len(), shipped - 1, "today's home makes {AGY_CLI_SKILLS}");
    file
}

/// A harness row's `home`, read.
fn home_of(settings: &serde_json::Map<String, Value>) -> Value {
    serde_json::from_str(settings["home"].as_str().unwrap()).unwrap()
}

/// Muse's variables shipped after its first defaults: its own telemetry and
/// contributor mode off.
const MUSE_LATER_ENV: [(&str, &str); 2] = [("TBH_DISABLE_TELEMETRY", "1"), ("MUSE_CONTRIBUTOR_MODE", "0")];

/// Muse's defaults as they shipped, installing with `sh`, before its API
/// route (the gateway in its `settings.json`, the thread's token as
/// `META_API_KEY`, and the account that drops both) and its telemetry
/// switches.
fn muse_before() -> Value {
    let mut file: Value = serde_json::from_str(MUSE).unwrap();
    file["setup"]["install"]["run"] = Value::String(MUSE_SH.into());
    let env = file["env"].as_object_mut().unwrap();
    env.remove("META_API_KEY");
    env.remove("MUSE_WEB_SEARCH_MODE");
    for (name, _) in MUSE_LATER_ENV {
        assert!(env.remove(name).is_some(), "today's Muse ships {name}");
    }
    file.as_object_mut().unwrap().remove("files");
    file.as_object_mut().unwrap().remove("account");
    file
}

/// What hubs told of an OpenCode 1 before 2.3.1 was needed: first naming
/// its installer script, then `pill-node install-harness`.
const OPENCODE_1_WHYS: [&str; 2] = [
    "OpenCode 2.x is required, and {path} is OpenCode {version}. Install 2.x with `curl -fsSL https://opencode.ai/v2/install | bash`, or remove the OpenCode 1 found first.",
    "OpenCode 2.x is required, and {path} is OpenCode {version}. Install 2.x from Settings (`pill-node install-harness opencode`), or remove the OpenCode 1 found first.",
];

/// The versions OpenCode's runs passed over as hubs shipped them before
/// 2.3.1 (and its `compaction.background`) was needed: OpenCode 1 alone,
/// told of as `why`.
fn opencode_1_unsupported(why: &str) -> Value {
    json!({
        "versions": ["0.*", "1.*"],
        "except": ["0.0.0-*"],
        "why": why,
        "homebrew": "That one is Homebrew's: `brew upgrade opencode` (or `brew uninstall opencode`)."
    })
}

/// OpenCode's defaults as they shipped before 2.3.1 was needed and before it
/// was kept from reading Claude Code's `CLAUDE.md`: OpenCode 1 alone passed
/// over, no `OPENCODE_DISABLE_CLAUDE_CODE`, and every provider it is signed
/// in to on offer through the gateway.
fn opencode_before_isolation(why: &str) -> Value {
    let mut file: Value = serde_json::from_str(OPENCODE).unwrap();
    assert!(file["env"].as_object_mut().unwrap().remove("OPENCODE_DISABLE_CLAUDE_CODE").is_some(), "today's isolates CLAUDE.md");
    file["setup"]["unsupported"] = opencode_1_unsupported(why);
    // Nor were its runs through the gateway kept to the gateway's providers.
    let mut config: Value = serde_json::from_str(file["files"][0]["body"].as_str().unwrap()).unwrap();
    assert!(config.as_object_mut().unwrap().remove("enabled_providers").is_some(), "today's names the gateway's providers");
    file["files"][0]["body"] = Value::String(format!("{config}\n"));
    file
}

/// OpenCode's defaults as they shipped for 1.x: its 1.x installer, and its
/// sessions read through 1.x's commands.
fn opencode_before() -> Value {
    let mut file: Value = serde_json::from_str(OPENCODE).unwrap();
    file["setup"]["install"]["run"] = Value::String(OPENCODE_1_RUN.into());
    file["setup"]["install"]["run_version"] = Value::String(OPENCODE_1_RUN_VERSION.into());
    file["setup"].as_object_mut().unwrap().remove("unsupported");
    file["sessions"] = serde_json::from_str(OPENCODE_1_SESSIONS).unwrap();
    file
}

fn write_defaults(folder: &std::path::Path, codex: &str) {
    write_all(folder, codex, &antigravity_before().to_string(), &muse_before().to_string());
    std::fs::write(folder.join("opencode.json"), opencode_before().to_string()).unwrap();
}

fn write_all(folder: &std::path::Path, codex: &str, antigravity: &str, muse: &str) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("opencode.json"), OPENCODE).unwrap();
    std::fs::write(folder.join("codex.json"), codex).unwrap();
    // A Gemini CLI table an earlier hub shipped, left in an operator's folder.
    std::fs::write(folder.join("acp.gemini.json"), gemini_before().to_string()).unwrap();
    std::fs::write(folder.join("antigravity.json"), antigravity).unwrap();
    std::fs::write(folder.join("muse.json"), muse).unwrap();
}

fn install_run(settings: &serde_json::Map<String, Value>) -> String {
    let setup: Value = serde_json::from_str(settings["setup"].as_str().unwrap()).unwrap();
    setup["install"]["run"].as_str().unwrap().to_owned()
}

fn harness_names(client: &mut Client) -> Vec<String> {
    let rows = client.get("rows", json!({ "kind": "harness" }));
    rows.as_array().unwrap().iter().filter_map(|row| row["row"]["name"].as_str().map(str::to_owned)).collect()
}

fn settings_of(client: &mut Client, harness: &str) -> serde_json::Map<String, Value> {
    let rows = client.get("rows", json!({ "kind": "harness" }));
    let row = rows.as_array().unwrap().iter().map(|row| &row["row"]).find(|row| row["name"] == harness).unwrap_or_else(|| panic!("{harness}: {rows}"));
    row["settings"].as_object().cloned().unwrap_or_default()
}

fn shipped(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn rows_an_earlier_hub_seeded_are_brought_up_to_todays_defaults() {
    let scratch = Scratch::new("harness-upgrade");
    let folder = scratch.dir.join("defaults");
    write_defaults(&folder, &codex_before().to_string());
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let codex = settings_of(&mut client, "codex");
    assert!(codex[CONFIG].as_str().unwrap().starts_with(MODEL_LINE), "{codex:?}");
    assert!(!codex.contains_key("model_in_run"));
    assert!(!harness_names(&mut client).iter().any(|name| name == "acp.gemini"), "Gemini CLI is no longer offered");
    let antigravity = settings_of(&mut client, "antigravity");
    assert!(!antigravity.contains_key("model_in_run"));
    assert_eq!(home_of(&antigravity), antigravity_before()["home"], "seeded with no {AGY_CLI_SKILLS}");
    let muse = settings_of(&mut client, "muse");
    assert_eq!(install_run(&muse), MUSE_SH);
    assert!(!muse.contains_key("env.META_API_KEY") && !muse.contains_key("account"), "{muse:?}");
    assert!(MUSE_LATER_ENV.iter().all(|(name, _)| !muse.contains_key(&format!("env.{name}"))), "{muse:?}");
    assert_eq!(install_run(&settings_of(&mut client, "opencode")), OPENCODE_1_RUN);
    drop(client);
    hub.stop();

    // Today's defaults: the rows are brought up to them.
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    hub.start_again();
    let mut client = hub.client();
    let codex = settings_of(&mut client, "codex");
    let today = shipped(CODEX);
    assert_eq!(codex[CONFIG].as_str(), today["files"][0]["body"].as_str(), "{codex:?}");
    assert_eq!(codex["model_in_run"].as_str(), Some("true"));
    let account: Value = serde_json::from_str(codex["account"].as_str().unwrap()).unwrap();
    assert_eq!(account, today["account"]);
    let antigravity = settings_of(&mut client, "antigravity");
    assert_eq!(antigravity["model_in_run"].as_str(), Some("true"), "{antigravity:?}");
    // Its API route: agy's gateway sign-in at the gateway, with the thread's token and its provider's models, and the account that drops it.
    let today_ag = shipped(ANTIGRAVITY);
    assert_eq!(antigravity["env.AGY_ACP_ENABLE_GATEWAY_AUTH"].as_str(), Some("1"), "{antigravity:?}");
    assert_eq!(antigravity["env.AGY_LLM_GATEWAY_URL"].as_str(), Some("{address}"));
    assert_eq!(antigravity["env.AGY_LLM_GATEWAY_API_KEY"].as_str(), Some("{token}"));
    assert_eq!(antigravity["env.AGY_LLM_GATEWAY_MODELS"].as_str(), Some("{api_models}"));
    assert!(!antigravity.contains_key("env.GEMINI_API_KEY") && !antigravity.contains_key("env.GOOGLE_GEMINI_BASE_URL"));
    assert_eq!(antigravity["file.{home}/.gemini/antigravity-acp/settings.json"].as_str(), today_ag["files"][0]["body"].as_str());
    let account: Value = serde_json::from_str(antigravity["account"].as_str().unwrap()).unwrap();
    assert_eq!(account, today_ag["account"]);
    // Its home: made with agy's own skills folder too, and agy's updater
    // switched off with the "true" it reads, as today's is.
    assert_eq!(home_of(&antigravity), today_ag["home"], "{antigravity:?}");
    let muse = settings_of(&mut client, "muse");
    assert_eq!(install_run(&muse), shipped(MUSE)["setup"]["install"]["run"].as_str().unwrap());
    assert_eq!(install_run(&muse), "\"${PILL_NODE:-pill-node}\" install-harness muse", "pinned and digest-checked, no `curl | sh`");
    // Its API route, all of it at once: the gateway in its `settings.json`,
    // the thread's token, Meta's hosted web tools off, and the account that
    // drops them.
    let today_muse = shipped(MUSE);
    assert_eq!(muse["env.META_API_KEY"].as_str(), Some("{token}"), "{muse:?}");
    assert_eq!(muse["env.MUSE_WEB_SEARCH_MODE"].as_str(), Some("off"));
    assert_eq!(muse["file.{home}/xdg/config/muse/settings.json"].as_str(), today_muse["files"][0]["body"].as_str());
    let account: Value = serde_json::from_str(muse["account"].as_str().unwrap()).unwrap();
    assert_eq!(account, today_muse["account"]);
    // Its telemetry and contributor mode off, shipped since.
    for (name, value) in MUSE_LATER_ENV {
        assert_eq!(muse[&format!("env.{name}")].as_str(), Some(value), "{name}: {muse:?}");
        assert_eq!(today_muse["env"][name].as_str(), Some(value));
    }
    // OpenCode: 2.x's installer for the newest and for a given version, and
    // its sessions read through 2.x's commands.
    let opencode = settings_of(&mut client, "opencode");
    let setup: Value = serde_json::from_str(opencode["setup"].as_str().unwrap()).unwrap();
    assert_eq!(setup, shipped(OPENCODE)["setup"], "{setup}");
    assert_eq!(setup["install"]["run"].as_str(), Some("\"${PILL_NODE:-pill-node}\" install-harness opencode"));
    assert_eq!(setup["install"]["run_version"].as_str(), Some("\"${PILL_NODE:-pill-node}\" install-harness opencode --version {version}"));
    let sessions: Value = serde_json::from_str(opencode["sessions"].as_str().unwrap()).unwrap();
    assert_eq!(sessions, shipped(OPENCODE)["sessions"]);
    assert!(std::fs::read_to_string(scratch.dir.join("hub.log")).unwrap().contains("harness codex's shipped defaults refreshed"));
    assert!(std::fs::read_to_string(scratch.dir.join("hub.log")).unwrap().contains("harness opencode's shipped defaults refreshed"));
    // Antigravity's refresh names `home` among the keys it changed.
    let log = std::fs::read_to_string(scratch.dir.join("hub.log")).unwrap();
    let refreshed = log.lines().find_map(|line| line.split_once("harness antigravity's shipped defaults refreshed (")).map(|(_, keys)| keys.trim_end_matches(')'));
    let keys: Vec<&str> = refreshed.unwrap_or_else(|| panic!("{log}")).split(", ").collect();
    assert!(keys.contains(&"home"), "{keys:?}");

    // Started again, nothing more changes.
    drop(client);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    assert_eq!(settings_of(&mut client, "codex"), codex);
    assert!(!harness_names(&mut client).iter().any(|name| name == "acp.gemini"));
    assert_eq!(settings_of(&mut client, "antigravity"), antigravity);
    assert_eq!(settings_of(&mut client, "muse"), muse);
    assert_eq!(settings_of(&mut client, "opencode"), opencode);
}

#[test]
fn what_a_member_changed_in_those_rows_stays() {
    let scratch = Scratch::new("harness-upgrade-kept");
    let folder = scratch.dir.join("defaults");
    write_defaults(&folder, &codex_before().to_string());
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let mine = format!("{MODEL_LINE}model_provider = \"mine\"\n");
    let custom_codex_account = r#"{"files":[{"path":"{home}/config.toml","body":"model = \"o9\"\n"}]}"#;
    client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: mine, "account": custom_codex_account } }));
    client.done("harness.set", json!({ "harness": "antigravity", "settings": { "model_in_run": "false" } }));
    let my_muse = r#"{"command":"muse","install":{"run":"curl -fsSL https://example.com/muse.sh | sh"}}"#;
    // Their own install, and contributor mode on: their own value.
    client.done("harness.set", json!({ "harness": "muse", "settings": { "setup": my_muse, "env.MUSE_CONTRIBUTOR_MODE": "1" } }));
    // An OpenCode install of their own, its run_version still the 1.x one,
    // and sessions of their own.
    let my_opencode = json!({ "command": "opencode", "install": { "run": "brew install sst/tap/opencode", "run_version": OPENCODE_1_RUN_VERSION } }).to_string();
    let my_sessions = r#"{"folder":"~/my-sessions","files":"*/{id}.json"}"#;
    client.done("harness.set", json!({ "harness": "opencode", "settings": { "setup": my_opencode, "sessions": my_sessions } }));
    let codex_before = settings_of(&mut client, "codex");
    let antigravity_before = settings_of(&mut client, "antigravity");
    let muse_before = settings_of(&mut client, "muse");
    drop(client);
    hub.stop();

    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    hub.start_again();
    let mut client = hub.client();
    let codex = settings_of(&mut client, "codex");
    // Codex: the member's config and account stay, but for its remote
    // feature gates, of which they say nothing: switched off.
    let gates_off = gates_off_line();
    assert_eq!(codex[CONFIG].as_str(), Some(format!("{mine}\n[features]\n{gates_off}").as_str()));
    assert!(!codex.contains_key("model_in_run"));
    assert_eq!(account_config(&codex), format!("model = \"o9\"\n\n[features]\n{gates_off}"));
    let mut others = codex.clone();
    for key in [CONFIG, "account"] {
        others.insert(key.to_owned(), codex_before[key].clone());
    }
    assert_eq!(others, codex_before, "nothing else changes");
    // Antigravity: the member's `model_in_run` stays; its account was still the empty one shipped
    // before, so its API route is added; its home gets agy's own skills
    // folder; and nothing else changes.
    let mut antigravity = settings_of(&mut client, "antigravity");
    assert_eq!(antigravity["model_in_run"].as_str(), Some("false"));
    let account: Value = serde_json::from_str(antigravity["account"].as_str().unwrap()).unwrap();
    assert_eq!(account, shipped(ANTIGRAVITY)["account"]);
    assert_eq!(home_of(&antigravity), shipped(ANTIGRAVITY)["home"]);
    for key in ["account", "home", "env.AGY_ACP_ENABLE_GATEWAY_AUTH", "env.AGY_LLM_GATEWAY_URL", "env.AGY_LLM_GATEWAY_API_KEY", "env.AGY_LLM_GATEWAY_MODELS", "file.{home}/.gemini/antigravity-acp/settings.json"] {
        assert!(antigravity.remove(key).is_some(), "{key}");
    }
    let mut was = antigravity_before.clone();
    was.remove("account");
    was.remove("home");
    assert_eq!(antigravity, was);
    // Muse: the member's own install and contributor mode stay; it held
    // none of its API route, so all of it is added at once, as is the
    // telemetry switch it lacked; and nothing else changes.
    let mut muse = settings_of(&mut client, "muse");
    assert_eq!(muse["setup"].as_str(), Some(my_muse));
    assert_eq!(muse["env.MUSE_CONTRIBUTOR_MODE"].as_str(), Some("1"), "a member's own value stays");
    assert_eq!(muse["env.TBH_DISABLE_TELEMETRY"].as_str(), Some("1"));
    for key in ["env.META_API_KEY", "env.MUSE_WEB_SEARCH_MODE", "file.{home}/xdg/config/muse/settings.json", "account", "env.TBH_DISABLE_TELEMETRY"] {
        assert!(muse.remove(key).is_some(), "{key}");
    }
    assert_eq!(muse, muse_before);
    // Their own install run stays; the run_version still the 1.x one is 2.x's now.
    let opencode = settings_of(&mut client, "opencode");
    let setup: Value = serde_json::from_str(opencode["setup"].as_str().unwrap()).unwrap();
    assert_eq!(setup["install"]["run"], "brew install sst/tap/opencode");
    assert_eq!(setup["install"]["run_version"], shipped(OPENCODE)["setup"]["install"]["run_version"]);
    assert_eq!(setup["unsupported"], shipped(OPENCODE)["setup"]["unsupported"], "OpenCode 1 is passed over");
    assert_eq!(opencode["sessions"].as_str(), Some(my_sessions));
}

/// A hub that seeded Codex with every thread at `low` effort, started on
/// today's: the effort goes from its config and its account's, whether the
/// model is given on each run or named in the config; once. A member's own
/// effort stays.
#[test]
fn a_codex_row_seeded_at_low_effort_loses_it_and_a_members_own_stays() {
    let low = codex_effort_low();
    let low_config = low["files"][0]["body"].as_str().unwrap().to_owned();
    let today = shipped(CODEX);
    for model_in_run in [true, false] {
        let scratch = Scratch::new(if model_in_run { "harness-upgrade-effort" } else { "harness-upgrade-effort-line" });
        let folder = scratch.dir.join("defaults");
        let mut seeded = low.clone();
        if !model_in_run {
            // As shipped before `model_in_run`: the model named in the config.
            seeded.as_object_mut().unwrap().remove("model_in_run");
            let prefix = |files: &mut Value| {
                for one in files.as_array_mut().unwrap() {
                    one["body"] = Value::String(format!("{MODEL_LINE}{}", one["body"].as_str().unwrap()));
                }
            };
            prefix(&mut seeded["files"]);
            prefix(&mut seeded["account"]["files"]);
        }
        write_defaults(&folder, &seeded.to_string());
        let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
        let mut client = hub.client();
        let codex = settings_of(&mut client, "codex");
        assert!(codex[CONFIG].as_str().unwrap().contains("model_reasoning_effort = \"low\""), "{codex:?}");
        drop(client);
        hub.stop();

        write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
        hub.start_again();
        let mut client = hub.client();
        let codex = settings_of(&mut client, "codex");
        assert_eq!(codex[CONFIG].as_str(), today["files"][0]["body"].as_str(), "{codex:?}");
        assert_eq!(codex["model_in_run"].as_str(), Some("true"));
        let account: Value = serde_json::from_str(codex["account"].as_str().unwrap()).unwrap();
        assert_eq!(account, today["account"]);
        assert!(!codex.values().any(|v| v.as_str().is_some_and(|v| v.contains("model_reasoning_effort"))), "{codex:?}");
        drop(client);
        hub.stop();
        hub.start_again();
        let mut client = hub.client();
        assert_eq!(settings_of(&mut client, "codex"), codex, "once is enough");
    }

    // A member who set their own effort keeps it.
    let scratch = Scratch::new("harness-upgrade-effort-mine");
    let folder = scratch.dir.join("defaults");
    write_defaults(&folder, &low.to_string());
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let mine = low_config.replace("model_reasoning_effort = \"low\"", "model_reasoning_effort = \"high\"");
    let my_account = r#"{"files":[{"path":"{home}/config.toml","body":"model_reasoning_effort = \"xhigh\"\n"}]}"#;
    client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: mine, "account": my_account } }));
    let before = settings_of(&mut client, "codex");
    drop(client);
    hub.stop();
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    hub.start_again();
    let mut client = hub.client();
    let codex = settings_of(&mut client, "codex");
    // Their effort stays, and with it only the gates are switched off.
    let gates_off = gates_off_line();
    assert_eq!(codex[CONFIG].as_str(), Some(mine.replacen("tool_suggest = false\n", &format!("tool_suggest = false\n{gates_off}"), 1).as_str()));
    assert_eq!(account_config(&codex), format!("model_reasoning_effort = \"xhigh\"\n\n[features]\n{gates_off}"));
    assert_eq!(codex.keys().collect::<Vec<_>>(), before.keys().collect::<Vec<_>>());
}

/// A hub that seeded Codex before its remote feature gates were switched
/// off (on by default from Codex 0.180.0), started on today's: its config
/// and its account's switch them off; once. A member's own `[features]`
/// stays, with the gates switched off where it says nothing of them; one
/// that turns them on stays as it is.
#[test]
fn a_codex_row_seeded_with_its_remote_feature_gates_on_switches_them_off_and_a_members_own_stays() {
    let before = codex_gates_on();
    let before_config = before["files"][0]["body"].as_str().unwrap().to_owned();
    let today = shipped(CODEX);
    assert_ne!(before_config, today["files"][0]["body"].as_str().unwrap(), "today's differs");
    let scratch = Scratch::new("harness-upgrade-gates");
    let folder = scratch.dir.join("defaults");
    write_defaults(&folder, &before.to_string());
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    assert_eq!(settings_of(&mut client, "codex")[CONFIG].as_str(), Some(before_config.as_str()));
    drop(client);
    hub.stop();

    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    hub.start_again();
    let mut client = hub.client();
    let codex = settings_of(&mut client, "codex");
    assert_eq!(codex[CONFIG].as_str(), today["files"][0]["body"].as_str(), "{codex:?}");
    assert_eq!(codex["model_in_run"].as_str(), Some("true"));
    let account: Value = serde_json::from_str(codex["account"].as_str().unwrap()).unwrap();
    assert_eq!(account, today["account"]);
    drop(client);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    assert_eq!(settings_of(&mut client, "codex"), codex, "once is enough");
    drop(client);
    hub.stop();

    // A member who wrote their own `[features]` keeps them.
    let scratch = Scratch::new("harness-upgrade-gates-mine");
    let folder = scratch.dir.join("defaults");
    write_defaults(&folder, &before.to_string());
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let mine = before_config.replace("tool_suggest = false\n", "tool_suggest = false\nfast_mode = true\n");
    let my_account = r#"{"files":[{"path":"{home}/config.toml","body":"[features]\nfast_mode = true\n"}]}"#;
    client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: mine, "account": my_account } }));
    let mine_before = settings_of(&mut client, "codex");
    drop(client);
    hub.stop();
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    hub.start_again();
    let mut client = hub.client();
    let codex = settings_of(&mut client, "codex");
    let gates_off = gates_off_line();
    assert_eq!(codex[CONFIG].as_str(), Some(mine.replacen("fast_mode = true\n", &format!("fast_mode = true\n{gates_off}"), 1).as_str()));
    assert_eq!(account_config(&codex), format!("[features]\nfast_mode = true\n{gates_off}"));
    assert_eq!(codex.keys().collect::<Vec<_>>(), mine_before.keys().collect::<Vec<_>>());
    // Turned on by their own hand, they stay on.
    let on = gates_off.replace("= false", "= true");
    let mine = mine.replacen("fast_mode = true\n", &format!("fast_mode = true\n{on}"), 1);
    let my_account = json!({ "files": [{ "path": "{home}/config.toml", "body": format!("[features]\n{on}") }] }).to_string();
    client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: mine, "account": my_account } }));
    drop(client);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let codex = settings_of(&mut client, "codex");
    assert_eq!(codex[CONFIG].as_str(), Some(mine.as_str()));
    assert_eq!(codex["account"].as_str(), Some(my_account.as_str()));
}

/// A member's config and account that say nothing of Codex's remote feature
/// gates have them switched off at every start that finds them so, not the
/// first alone: the very same text saved again (or the line taken out) is
/// the same change to make, and is made again. The log says so each time it
/// was done, and only then. Each is saved while the hub's defaults name no
/// switch, as an earlier hub's did not, so the save leaves it silent.
#[test]
fn a_codex_config_saved_again_without_its_gates_has_them_switched_off_again() {
    let refreshed = |hub: &HubProcess| hub.log_text().matches("harness codex's shipped defaults refreshed").count();
    let gates_off = gates_off_line();
    let scratch = Scratch::new("harness-upgrade-gates-again");
    let folder = scratch.dir.join("defaults");
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let silent = "[features]\nfast_mode = true\n";
    let silent_account = json!({ "files": [{ "path": "{home}/config.toml", "body": silent }] }).to_string();
    let switched_off = format!("{silent}{gates_off}");
    let earlier = codex_gates_on().to_string();
    // Config and account together, then each alone.
    let saves = [
        json!({ CONFIG: silent, "account": silent_account }),
        json!({ CONFIG: silent, "account": silent_account }),
        json!({ CONFIG: silent }),
        json!({ CONFIG: silent }),
        json!({ "account": silent_account }),
        json!({ "account": silent_account }),
    ];
    let before = refreshed(&hub);
    for (n, settings) in saves.iter().enumerate() {
        write_defaults(&folder, &earlier);
        let mut client = hub.client();
        client.done("harness.set", json!({ "harness": "codex", "settings": settings }));
        let saved = settings_of(&mut client, "codex");
        for (key, value) in settings.as_object().unwrap() {
            assert_eq!(&saved[key], value, "silent until the start: {key}, save {}", n + 1);
        }
        drop(client);
        hub.stop();
        write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
        hub.start_again();
        let codex = settings_of(&mut hub.client(), "codex");
        assert_eq!(codex[CONFIG].as_str(), Some(switched_off.as_str()), "the config, start {}", n + 1);
        assert_eq!(account_config(&codex), switched_off, "the account, start {}", n + 1);
        assert_eq!(refreshed(&hub), before + n + 1, "said once per start that did it: {}", hub.log_tail());
    }
    // Nothing left to do: nothing done, and nothing said.
    let codex = settings_of(&mut hub.client(), "codex");
    hub.stop();
    hub.start_again();
    assert_eq!(settings_of(&mut hub.client(), "codex"), codex);
    assert_eq!(refreshed(&hub), before + saves.len(), "{}", hub.log_tail());
}

/// A member's save of Codex's config or its account's that says nothing of
/// its remote feature gates has them switched off as it is saved, with no
/// restart, and the rest as they wrote it. Their own word on them, on or
/// off, a setting taken out, and any other harness's are saved as given.
#[test]
fn a_codex_config_saved_silent_on_its_gates_has_them_switched_off_at_once() {
    let gates_off = gates_off_line();
    let scratch = Scratch::new("harness-set-gates");
    let folder = scratch.dir.join("defaults");
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let account_of = |body: &str| json!({ "drop_env": ["MINE"], "files": [{ "path": "{home}/config.toml", "body": body }] }).to_string();
    let silent = "# mine\nmodel = \"o9\" # why\n\n[otel]\nexporter = \"none\"\n# end\n";
    let switched_off = format!("{silent}\n[features]\n{gates_off}");
    let before = settings_of(&mut client, "codex");

    // The config alone, then the account alone.
    client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: silent } }));
    let codex = settings_of(&mut client, "codex");
    assert_eq!(codex[CONFIG].as_str(), Some(switched_off.as_str()));
    assert_eq!(codex["account"], before["account"], "not saved, not changed");
    client.done("harness.set", json!({ "harness": "codex", "settings": { "account": account_of(silent) } }));
    let codex = settings_of(&mut client, "codex");
    assert_eq!(account_config(&codex), switched_off);
    let account: Value = serde_json::from_str(codex["account"].as_str().unwrap()).unwrap();
    assert_eq!(account["drop_env"], json!(["MINE"]));
    let mut others = codex.clone();
    others.insert(CONFIG.to_owned(), before[CONFIG].clone());
    others.insert("account".to_owned(), before["account"].clone());
    assert_eq!(others, before, "nothing else changes");

    // Nothing is left for the next start.
    drop(client);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    assert_eq!(settings_of(&mut client, "codex"), codex);

    // Their own word, on or off, each file on its own.
    for said in [gates_off.replace("= false", "= true"), gates_off.clone()] {
        let mine = format!("[features]\n{said}# mine\n");
        client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: mine, "account": account_of(&mine) } }));
        let codex = settings_of(&mut client, "codex");
        assert_eq!(codex[CONFIG].as_str(), Some(mine.as_str()));
        assert_eq!(codex["account"].as_str(), Some(account_of(&mine).as_str()));
        client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: silent } }));
        let codex = settings_of(&mut client, "codex");
        assert_eq!(codex[CONFIG].as_str(), Some(switched_off.as_str()));
        assert_eq!(codex["account"].as_str(), Some(account_of(&mine).as_str()), "their word in the account stays");
    }

    // Taken out, they stay out; another harness's is its own.
    client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: "", "account": "" } }));
    let codex = settings_of(&mut client, "codex");
    assert!(!codex.contains_key(CONFIG) && !codex.contains_key("account"), "{codex:?}");
    client.done("harness.set", json!({ "harness": "muse", "settings": { CONFIG: silent } }));
    assert_eq!(settings_of(&mut client, "muse")[CONFIG].as_str(), Some(silent));
    assert!(!hub.log_text().contains("could not be checked for its remote feature gates"), "{}", hub.log_tail());
}

/// A save of a silent Codex config told again under its id is answered from
/// the first time, whether the record took it with its gates switched off or
/// (from an earlier hub) as it came; another save under that id is refused.
#[test]
fn a_silent_codex_config_saved_again_under_its_id_is_answered_from_the_first_time() {
    let scratch = Scratch::new("harness-set-gates-again");
    let folder = scratch.dir.join("defaults");
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let set = |id: &str, body: &str| json!({ "do": "command", "name": "harness.set", "id": id, "args": { "harness": "codex", "settings": { CONFIG: body } } });
    let silent = "model = \"o9\"\n";
    for (id, as_it_came) in [("gates-1", false), ("gates-2", true)] {
        if as_it_came {
            // Defaults that name no switch: the save goes as it came.
            write_defaults(&folder, &codex_gates_on().to_string());
        }
        let first = client.ask(set(id, silent));
        assert_eq!(first["ok"], json!(true), "{first}");
        let kept = settings_of(&mut client, "codex");
        assert_eq!(kept[CONFIG].as_str() == Some(silent), as_it_came, "{id}: {kept:?}");
        write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
        let again = client.ask(set(id, silent));
        assert_eq!(again["ok"], json!(true), "{id} told again: its first answer, not a reused id: {again}");
        assert_eq!(again["result"]["replayed"], json!(true), "{again}");
        assert_eq!(again["result"]["revision"], first["result"]["revision"]);
        let other = client.ask(set(id, "model = \"o8\"\n"));
        assert_ne!(other["ok"], json!(true), "another save under the same id: refused: {other}");
        assert_eq!(settings_of(&mut client, "codex"), kept);
    }
}

/// A Codex config or account that cannot be checked for its remote feature
/// gates is saved as it came, and the log says which and why, quoting none
/// of it: as it is saved, and at each start that finds it so.
#[test]
fn a_codex_config_that_cannot_be_checked_for_its_gates_is_said_in_the_log() {
    let scratch = Scratch::new("harness-set-gates-unread");
    let folder = scratch.dir.join("defaults");
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let said = |hub: &HubProcess, called: &str| hub.log_text().matches(&format!("pill-hub: warning: harness codex's {called} could not be checked for its remote feature gates (")).count();
    let counts = |hub: &HubProcess| (said(hub, "config.toml"), said(hub, "account config.toml"));
    assert_eq!(counts(&hub), (0, 0), "{}", hub.log_tail());
    let placeholder = "key = \"sk-mine\"\nn = {models.count}\n";
    let verbatim = "{verbatim}key = \"sk-mine\"\n";
    let twice = "key = \"sk-mine\"\nkey = \"sk-mine\"\n";
    let account = json!({ "files": [{ "path": "{home}/config.toml", "body": twice }] }).to_string();
    let mut client = hub.client();
    client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: verbatim } }));
    assert_eq!(counts(&hub), (1, 0), "{}", hub.log_tail());
    client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: placeholder, "account": account } }));
    assert_eq!(counts(&hub), (2, 1), "{}", hub.log_tail());
    let codex = settings_of(&mut client, "codex");
    assert_eq!(codex[CONFIG].as_str(), Some(placeholder));
    assert_eq!(codex["account"].as_str(), Some(account.as_str()));
    // A save of anything else says nothing.
    client.done("harness.set", json!({ "harness": "codex", "settings": { "models.default": "o9" } }));
    assert_eq!(counts(&hub), (2, 1), "{}", hub.log_tail());
    let codex = settings_of(&mut client, "codex");
    drop(client);
    hub.stop();
    hub.start_again();
    assert_eq!(settings_of(&mut hub.client(), "codex"), codex, "stays as they wrote it");
    assert_eq!(counts(&hub), (3, 2), "{}", hub.log_tail());
    assert!(!hub.log_text().contains("sk-mine"), "quotes none of it: {}", hub.log_tail());
}

/// A shipped harness's settings as a row holds them: what the hub's own
/// reading of its defaults file gives, each a string.
fn row_settings(text: &str) -> serde_json::Map<String, Value> {
    let (_, _, settings) = pill_hub::settings::harness_defaults(&serde_json::from_str(text).unwrap()).unwrap();
    settings.into_iter().map(|(key, value)| (key, Value::String(value))).collect()
}

/// A Muse row added bare (`settings: {}`, no source), as on a live hub whose
/// defaults did not name Muse when it was added: once the hub starts on
/// defaults that do, the row is given them whole (its home, tools with the
/// MCP file's `schema_version`, install). A row with a source of its own,
/// or with a setting of its own, is left a member's. Once is enough.
#[test]
fn a_bare_shipped_row_is_given_its_shipped_settings_when_the_hub_starts() {
    let scratch = Scratch::new("harness-bare-row");
    let folder = scratch.dir.join("defaults");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("opencode.json"), OPENCODE).unwrap();
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    client.done("harness.add", json!({ "name": "muse", "version": "latest" }));
    client.done("harness.add", json!({ "name": "codex", "version": "latest", "from": "https://example.com/codex.git" }));
    client.done("harness.add", json!({ "name": "claude-code", "version": "latest", "settings": { "env.MINE": "1" } }));
    assert!(settings_of(&mut client, "muse").is_empty(), "added bare: no defaults named it");
    drop(client);
    hub.stop();

    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    std::fs::write(folder.join("claude-code.json"), include_str!("../../../../harnesses/claude-code.json")).unwrap();
    hub.start_again();
    let mut client = hub.client();
    let muse = settings_of(&mut client, "muse");
    assert_eq!(muse, row_settings(MUSE), "given its shipped settings whole");
    let tools: Value = serde_json::from_str(muse["tools"].as_str().unwrap()).unwrap();
    assert_eq!(tools["mcp"]["defaults"]["schema_version"], json!(1));
    assert_eq!(muse["env.DO_NOT_TRACK"].as_str(), Some("1"));
    assert!(muse.contains_key("home") && muse.contains_key("setup"));
    let codex = settings_of(&mut client, "codex");
    assert!(!codex.contains_key("home") && !codex.contains_key("setup") && !codex.contains_key("tools"), "a source of its own: a member's: {codex:?}");
    let claude = settings_of(&mut client, "claude-code");
    assert_eq!(claude["env.MINE"].as_str(), Some("1"));
    assert!(!claude.contains_key("setup") && !claude.contains_key("home"), "a setting of its own: never replaced whole: {claude:?}");
    assert_eq!(claude["env.CLAUDE_CODE_RESTORE_CONFIG_FROM_BACKUP"].as_str(), Some("1"), "the variables shipped since: given where missing");
    let log = std::fs::read_to_string(scratch.dir.join("hub.log")).unwrap();
    assert!(log.contains("harness muse's shipped defaults refreshed"), "{log}");
    drop(client);
    hub.stop();

    hub.start_again();
    let mut client = hub.client();
    assert_eq!(settings_of(&mut client, "muse"), muse, "once is enough");
}

/// A shipped harness removed and added again with no settings (no row left
/// to keep them) is given its shipped settings, beneath any it is added
/// with; one added with a source of its own is left as given.
#[test]
fn a_shipped_harness_removed_and_added_again_has_its_defaults() {
    let scratch = Scratch::new("harness-readd");
    let folder = scratch.dir.join("defaults");
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    client.done("harness.add", json!({ "name": "muse", "version": "latest" }));
    assert_eq!(settings_of(&mut client, "muse"), row_settings(MUSE), "added from available");
    client.done("harness.remove", json!({ "harness": "muse" }));
    assert!(!harness_names(&mut client).iter().any(|name| name == "muse"));

    client.done("harness.add", json!({ "name": "muse", "version": "latest", "settings": {} }));
    assert_eq!(settings_of(&mut client, "muse"), row_settings(MUSE), "added again: its defaults");
    client.done("harness.remove", json!({ "harness": "muse" }));

    client.done("harness.add", json!({ "name": "muse", "version": "latest", "settings": { "env.DO_NOT_TRACK": "0", "env.MINE": "1" } }));
    let muse = settings_of(&mut client, "muse");
    assert_eq!(muse["env.DO_NOT_TRACK"].as_str(), Some("0"), "the caller's own stays");
    assert_eq!(muse["env.MINE"].as_str(), Some("1"));
    let mut rest = muse.clone();
    rest.remove("env.DO_NOT_TRACK");
    rest.remove("env.MINE");
    let mut shipped = row_settings(MUSE);
    shipped.remove("env.DO_NOT_TRACK");
    assert_eq!(rest, shipped);
    client.done("harness.remove", json!({ "harness": "muse" }));

    client.done("harness.add", json!({ "name": "muse", "version": "latest", "from": "https://example.com/muse.git" }));
    assert!(settings_of(&mut client, "muse").is_empty(), "a source of its own: as given");
}

/// A shipped harness's add told again under its id (its answer lost, the
/// line dropped) once the record took it filled with its defaults: the row
/// is there now, and the add is answered with its first result, never
/// refused as another command under the same id; a different add under that
/// id still is.
#[test]
fn a_shipped_harness_add_told_again_under_its_id_is_answered_from_the_first_time() {
    let scratch = Scratch::new("harness-add-again");
    let folder = scratch.dir.join("defaults");
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    client.done("harness.add", json!({ "name": "muse", "version": "latest" }));
    client.done("harness.remove", json!({ "harness": "muse" }));

    let add = |id: &str, settings: Value| json!({ "do": "command", "name": "harness.add", "id": id, "args": { "name": "muse", "version": "latest", "settings": settings } });
    let first = client.ask(add("readd-1", json!({})));
    assert_eq!(first["ok"], json!(true), "{first}");
    assert!(first["result"].get("replayed").is_none_or(|replayed| replayed == &json!(false)), "{first}");
    assert_eq!(settings_of(&mut client, "muse"), row_settings(MUSE), "added again: its defaults");
    let again = client.ask(add("readd-1", json!({})));
    assert_eq!(again["ok"], json!(true), "told again: its first answer, not a reused id: {again}");
    assert_eq!(again["result"]["replayed"], json!(true), "{again}");
    assert_eq!(again["result"]["output"], first["result"]["output"]);
    assert_eq!(again["result"]["revision"], first["result"]["revision"]);
    let other = client.ask(add("readd-1", json!({ "env.MINE": "1" })));
    assert_ne!(other["ok"], json!(true), "another add under the same id: refused: {other}");
    assert!(!settings_of(&mut client, "muse").contains_key("env.MINE"));
}

/// A shipped harness available with a member's own settings, then added
/// with none: its settings stay the member's, never the shipped ones again.
#[test]
fn a_shipped_harness_available_with_a_members_settings_keeps_them_when_added() {
    let scratch = Scratch::new("harness-add-kept");
    let folder = scratch.dir.join("defaults");
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    client.done("harness.set", json!({ "harness": "muse", "settings": { "env.DO_NOT_TRACK": "0", "env.MINE": "1" } }));
    client.done("harness.add", json!({ "name": "muse", "version": "latest", "settings": {} }));
    let muse = settings_of(&mut client, "muse");
    assert_eq!(muse["env.DO_NOT_TRACK"].as_str(), Some("0"), "the member's own stays");
    assert_eq!(muse["env.MINE"].as_str(), Some("1"));
}

/// A hub that seeded Codex before Codex 0.177's pets, pet creation and
/// import of another agent's memories were switched off, and OpenCode
/// before it was kept from reading Claude Code's `CLAUDE.md` and before
/// 2.3.1 was needed, started on today's: Codex's config and account become
/// today's whether the model is given on each run or named in the config;
/// OpenCode gains `OPENCODE_DISABLE_CLAUDE_CODE` and today's
/// `setup.unsupported`. Once is enough.
#[test]
fn codex_and_opencode_rows_seeded_before_their_hardening_are_brought_up_to_it() {
    let today = shipped(CODEX);
    for model_in_run in [true, false] {
        let scratch = Scratch::new(if model_in_run { "harness-upgrade-pets" } else { "harness-upgrade-pets-line" });
        let folder = scratch.dir.join("defaults");
        let mut seeded = codex_pets_on();
        if !model_in_run {
            seeded.as_object_mut().unwrap().remove("model_in_run");
            let prefix = |files: &mut Value| {
                for one in files.as_array_mut().unwrap() {
                    one["body"] = Value::String(format!("{MODEL_LINE}{}", one["body"].as_str().unwrap()));
                }
            };
            prefix(&mut seeded["files"]);
            prefix(&mut seeded["account"]["files"]);
        }
        write_defaults(&folder, &seeded.to_string());
        // Each rule OpenCode's setup shipped with before today's.
        let why = OPENCODE_1_WHYS[usize::from(model_in_run)];
        std::fs::write(folder.join("opencode.json"), opencode_before_isolation(why).to_string()).unwrap();
        let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
        let mut client = hub.client();
        let codex = settings_of(&mut client, "codex");
        assert!(!codex[CONFIG].as_str().unwrap().contains("pets = false"), "{codex:?}");
        let opencode = settings_of(&mut client, "opencode");
        assert!(!opencode.contains_key("env.OPENCODE_DISABLE_CLAUDE_CODE"), "{opencode:?}");
        assert!(!opencode[OPENCODE_CONFIG].as_str().unwrap().contains("enabled_providers"), "{opencode:?}");
        let opencode_account = opencode["account"].clone();
        drop(client);
        hub.stop();

        write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
        hub.start_again();
        let mut client = hub.client();
        let codex = settings_of(&mut client, "codex");
        assert_eq!(codex[CONFIG].as_str(), today["files"][0]["body"].as_str(), "{codex:?}");
        assert!(codex[CONFIG].as_str().unwrap().contains(CODEX_PETS_OFF));
        assert_eq!(codex["model_in_run"].as_str(), Some("true"));
        let account: Value = serde_json::from_str(codex["account"].as_str().unwrap()).unwrap();
        assert_eq!(account, today["account"]);
        assert!(account["files"][0]["body"].as_str().unwrap().contains(CODEX_PETS_OFF));
        let opencode = settings_of(&mut client, "opencode");
        assert_eq!(opencode["env.OPENCODE_DISABLE_CLAUDE_CODE"].as_str(), Some("1"), "{opencode:?}");
        let setup: Value = serde_json::from_str(opencode["setup"].as_str().unwrap()).unwrap();
        assert_eq!(setup, shipped(OPENCODE)["setup"], "{setup}");
        let config = |text: &Value| serde_json::from_str::<Value>(text.as_str().unwrap()).unwrap();
        assert_eq!(config(&opencode[OPENCODE_CONFIG]), config(&shipped(OPENCODE)["files"][0]["body"]));
        assert_eq!(opencode["account"], opencode_account, "its account's config stays");
        assert_eq!(setup["unsupported"]["versions"], json!(["0.*", "1.*", "2.0.*", "2.1.*", "2.2.*", "2.3.0"]));
        drop(client);
        hub.stop();
        hub.start_again();
        let mut client = hub.client();
        assert_eq!(settings_of(&mut client, "codex"), codex, "once is enough");
        assert_eq!(settings_of(&mut client, "opencode"), opencode, "once is enough");
    }
}

/// What a member changed in those rows stays: a Codex config and account of
/// their own (here, a pet turned back on), OpenCode's `CLAUDE.md` isolation
/// turned off, and versions of their own passed over. Codex's remote feature
/// gates alone are switched off where theirs says nothing of them, and
/// OpenCode's runs through the gateway are kept to the gateway's providers.
#[test]
fn a_members_own_codex_and_opencode_hardening_stays() {
    let scratch = Scratch::new("harness-upgrade-pets-mine");
    let folder = scratch.dir.join("defaults");
    let pets_on = codex_pets_on();
    write_defaults(&folder, &pets_on.to_string());
    std::fs::write(folder.join("opencode.json"), opencode_before_isolation(OPENCODE_1_WHYS[1]).to_string()).unwrap();
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let mine = pets_on["files"][0]["body"].as_str().unwrap().replace("tool_suggest = false\n", "tool_suggest = false\npets = true\n");
    let my_account = r#"{"files":[{"path":"{home}/config.toml","body":"[features]\npets = true\n"}]}"#;
    client.done("harness.set", json!({ "harness": "codex", "settings": { CONFIG: mine, "account": my_account } }));
    let mut my_setup = opencode_before_isolation(OPENCODE_1_WHYS[1])["setup"].clone();
    my_setup["unsupported"]["versions"] = json!(["0.*"]);
    let my_setup = my_setup.to_string();
    client.done("harness.set", json!({ "harness": "opencode", "settings": { "env.OPENCODE_DISABLE_CLAUDE_CODE": "0", "setup": my_setup } }));
    let codex_before = settings_of(&mut client, "codex");
    let opencode_before = settings_of(&mut client, "opencode");
    drop(client);
    hub.stop();

    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    hub.start_again();
    let mut client = hub.client();
    let codex = settings_of(&mut client, "codex");
    // The config, whose remote feature gates are off already, stays whole;
    // the account, which says nothing of them, has them switched off.
    assert_eq!(codex[CONFIG].as_str(), Some(mine.as_str()));
    assert_eq!(account_config(&codex), format!("[features]\npets = true\n{}", gates_off_line()));
    let mut others = codex.clone();
    others.insert("account".to_owned(), codex_before["account"].clone());
    assert_eq!(others, codex_before, "nothing else changes");
    let opencode = settings_of(&mut client, "opencode");
    assert_eq!(opencode["env.OPENCODE_DISABLE_CLAUDE_CODE"].as_str(), Some("0"), "their own word stays");
    assert_eq!(opencode["setup"].as_str(), Some(my_setup.as_str()), "their own versions passed over stay");
    let config = |row: &serde_json::Map<String, Value>| serde_json::from_str::<Value>(row[OPENCODE_CONFIG].as_str().unwrap()).unwrap();
    let mut wanted = config(&opencode_before);
    wanted["enabled_providers"] = json!(["pill", "pill-google", "pill-openai", "pill-chat"]);
    assert_eq!(config(&opencode), wanted, "the gateway's providers are named, and the rest of its config stays");
    let mut others = opencode.clone();
    others.insert(OPENCODE_CONFIG.to_owned(), opencode_before[OPENCODE_CONFIG].clone());
    assert_eq!(others, opencode_before, "nothing else changes");
}

/// An OpenCode config its runs through the gateway cannot start on is refused
/// as it is saved, with why, and the row stays as it was; one they can is
/// saved, and told again under its id is answered from the first time.
#[test]
fn an_opencode_config_the_gateway_cannot_run_on_is_refused_as_it_is_saved() {
    let scratch = Scratch::new("harness-set-opencode-json");
    let folder = scratch.dir.join("defaults");
    write_all(&folder, CODEX, ANTIGRAVITY, MUSE);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", folder.to_str().unwrap())]);
    let mut client = hub.client();
    let set = |id: &str, body: &str| json!({ "do": "command", "name": "harness.set", "id": id, "args": { "harness": "opencode", "settings": { OPENCODE_CONFIG: body } } });
    let before = settings_of(&mut client, "opencode");
    for (id, body) in [("oc-1", "// mine\n{}"), ("oc-2", "[]")] {
        let refused = client.ask(set(id, body));
        assert_ne!(refused["ok"], json!(true), "{refused}");
        assert!(refused.to_string().contains("Pill's gateway"), "{refused}");
        assert_eq!(settings_of(&mut client, "opencode"), before);
    }
    for replayed in [false, true] {
        let saved = client.ask(set("oc-3", "{\"theme\":\"dark\"}"));
        assert_eq!(saved["ok"], json!(true), "{saved}");
        assert_eq!(saved["result"]["replayed"] == json!(true), replayed, "{saved}");
        assert_eq!(settings_of(&mut client, "opencode")[OPENCODE_CONFIG], json!("{\"theme\":\"dark\"}"));
    }
    // Its `opencode.jsonc` too, which may have comments.
    const JSONC: &str = "file.{home}/xdg/config/opencode/opencode.jsonc";
    let set = |id: &str, body: &str| json!({ "do": "command", "name": "harness.set", "id": id, "args": { "harness": "opencode", "settings": { JSONC: body } } });
    let refused = client.ask(set("oc-4", "{\"theme\": "));
    assert_ne!(refused["ok"], json!(true), "{refused}");
    assert!(refused.to_string().contains("opencode.jsonc"), "{refused}");
    assert!(settings_of(&mut client, "opencode").get(JSONC).is_none());
    let saved = client.ask(set("oc-5", "// mine\n{\"theme\":\"dark\",}"));
    assert_eq!(saved["ok"], json!(true), "{saved}");
    assert_eq!(settings_of(&mut client, "opencode")[JSONC], json!("// mine\n{\"theme\":\"dark\",}"));
}
