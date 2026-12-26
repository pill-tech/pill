//! ComfyUI (`dev.pill.comfyui`): Comfy-Org's own `comfy-cli`, pinned to the
//! member's ComfyUI server, as shipped under `plugins/integrations/comfyui/`
//! (`itm_01M9RP67AS7VFZRZ8VBZB5TXR0`, deferred from Shard D-2 `waves/merges`
//! #12063, where `artokun/comfyui-mcp` was refused).
//!
//! `comfy-cli` 1.32.0 runs once per call as `comfy --where=local --json
//! <caller words>`. These tests hold the manifest to that pin and check that
//! a caller's words can never widen it:
//!
//! - **No other target.** `--where=local` beats `COMFY_WHERE`, a `comfy.yaml`
//!   in the working folder, the persisted `where_default` and the cloud
//!   auto-detect. `--where`, `--host`, `--port` and the cloud-project flags
//!   are refused, so the profile's `COMFY_LOCAL_URL` is the only server.
//! - **Nothing installed, launched, updated or signed in to.** Those commands
//!   are blocked at every level.
//! - **Two allowlisted levels.** Reads on `read_only`; runs, uploads and
//!   workflow edits on `standard`.
//! - **No borrowed Comfy Cloud sign-in.** `COMFY_SECRETS_PATH` points at a
//!   folder of the profile's own, so on macOS and Windows (where `HOME` is
//!   the member's) comfy-cli never reads the member's own stored session or
//!   `cloud set-key` key for partner nodes.
//!
//! The live checks (wheels, OSV, routing, a real CPU ComfyUI run) ran in
//! boat.dev sandboxes and are recorded in the integration's AUDIT.md.

use std::collections::BTreeMap;
use std::path::Path;

use pill_plugin::integration::{check_env_override, is_dangerous_env, CapabilityTier, IntegrationManifest};
use pill_plugin::runner::{check_blocked_flags, check_blocked_subcommands, RunnerError};
use serde_json::Value;

const FOLDER: &str = "comfyui";

/// Flags that would point a call at another server or at Comfy Cloud, pass
/// a key on the command line, spawn a detached notifier, or pick a local
/// ComfyUI install folder. Read from `comfy discover` at 1.32.0.
const REFUSED_FLAGS: &[&str] = &["--where", "--host", "--port", "--api-key", "--notify", "--cloud-project", "--cloud-project-none", "--workspace", "--recent", "--here", "--install-completion", "--show-completion"];

/// Commands that install, launch, stop or update ComfyUI or its custom
/// nodes, reach Comfy Cloud, spend credits outside the member's server,
/// change comfy-cli's own settings, or spawn detached workers.
const REFUSED_COMMANDS: &[&[&str]] = &[
    &["install"],
    &["install", "--cpu"],
    &["update", "cli"],
    &["update", "comfy"],
    &["launch", "--background"],
    &["stop"],
    &["node", "install", "ComfyUI-Impact-Pack"],
    &["node", "registry-install", "x"],
    &["node", "restore-snapshot", "snap.json"],
    &["manager", "enable-gui"],
    &["standalone"],
    &["dependency"],
    &["set-default", "--where", "cloud"],
    &["setup", "-y"],
    &["cloud", "login"],
    &["cloud", "set-key", "--key", "x"],
    &["deploy", "up"],
    &["storage", "daemon-credential", "issue"],
    &["build", "push"],
    &["assets", "push"],
    &["auth", "set", "huggingface"],
    &["agent", "allow", "--path", "/"],
    &["extension", "enable", "x"],
    &["tracking", "enable"],
    &["feedback", "hi"],
    &["agent-review", "fine"],
    &["skills", "install"],
    &["skill", "install"],
    &["pr-cache", "list"],
    &["run-cli"],
    &["_watch", "_watch-job", "id"],
    &["generate", "flux-pro"],
    &["generate", "consent", "always"],
    &["project", "init"],
    &["knowledge", "status", "--refresh"],
    &["code-search", "x"],
    &["code-search-context"],
    &["cs", "x"],
    &["model", "download", "--url", "https://example.com/x.safetensors"],
    &["model", "_download-worker"],
    &["model", "remove", "--model-names", "x"],
    &["model", "upload", "x.safetensors"],
    &["templates", "_refresh-cache"],
];

fn manifest_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations").join(FOLDER).join("pill-plugin.json")
}

fn load() -> (IntegrationManifest, Value) {
    let text = std::fs::read_to_string(manifest_path()).expect("the manifest ships");
    let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{FOLDER}: {err}"));
    (manifest, serde_json::from_str(&text).unwrap())
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

fn refused_flag(manifest: &IntegrationManifest, argv: &[&str]) -> Option<String> {
    match check_blocked_flags(manifest, &strings(argv)) {
        Ok(()) => None,
        Err(RunnerError::BlockedFlag { subcommand: None, flag }) => Some(flag),
        Err(other) => panic!("{argv:?}: unexpected {other:?}"),
    }
}

/// What a caller at `tier` may run, as the runner decides it: not blocked,
/// no blocked flag, and on that level's allowlist.
fn runs(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[&str]) -> bool {
    let argv = strings(argv);
    check_blocked_subcommands(manifest, &argv).is_ok() && check_blocked_flags(manifest, &argv).is_ok() && manifest.runtime.tier_allows(tier, &argv)
}

#[test]
fn the_manifest_passes_the_rust_validator_and_round_trips() {
    let (manifest, _) = load();
    assert_eq!(manifest.check(None, true), Ok(()));
    assert_eq!(manifest.id, "dev.pill.comfyui");
    assert!(manifest.built_in);
    let again: IntegrationManifest = serde_json::from_value(serde_json::to_value(&manifest).unwrap()).unwrap();
    assert_eq!(again, manifest, "what is read is what is written");
}

#[test]
fn it_is_comfy_orgs_cli_pinned_to_the_members_server() {
    let (_, v) = load();
    // Read as ComfyUI; What runs names the program.
    assert_eq!(v["display_name"], "ComfyUI");
    assert_eq!(v["name"], "Comfy CLI");
    let summary = v["summary"].as_str().unwrap();
    assert!(summary.chars().count() <= 56 && !summary.ends_with('.'), "{summary}");
    assert_eq!(v["tier"], "open_source_cli");
    assert_eq!(v["license"], "GPL-3.0-only");
    assert_eq!(v["upstream_repo"], "https://github.com/Comfy-Org/comfy-cli");
    assert_eq!(v["category"], "web_media_design");
    assert_eq!(v["subcategory"], "video_audio_images");
    // Wheels only (no allow_scripts), no constraints needed (AUDIT.md, OSV).
    assert_eq!(v["install"], serde_json::json!({ "strategy": "uv", "version": "1.32.0", "package_spec": "comfy-cli", "no_auto_update": true }));

    let runtime = &v["runtime"];
    assert_eq!(runtime["mode"], "cli");
    assert_eq!(runtime["command"], "comfy");
    // `--where=local` first: the flag outranks COMFY_WHERE, comfy.yaml, the
    // persisted default and the cloud auto-detect (live proof in AUDIT.md).
    // `--json`: one envelope per call, for agents.
    assert_eq!(runtime["args"], serde_json::json!(["--where=local", "--json"]));
    assert_eq!(runtime["capability_tiers"], serde_json::json!(["read_only", "standard"]));
    assert_eq!(runtime["execution_locality"], "any_node");
    assert_eq!(v["permissions"]["network"], serde_json::json!(["raw.githubusercontent.com"]), "the template gallery; the server is the member's own");
    // comfy-cli's fixed config folder (config.ini, jobs/), outside the
    // profile where `HOME` is the member's: disclosed for the member to approve.
    assert_eq!(v["permissions"]["files"], serde_json::json!(["~/Library/Application Support/comfy-cli", "%LOCALAPPDATA%\\comfy-cli"]));
    // One outbound poll of the server's own jobs at Read-only: no webhook,
    // and none of `jobs`' commands that wait or cancel.
    let triggers = v["triggers"].as_array().unwrap();
    assert_eq!(triggers.len(), 1);
    assert_eq!((&triggers[0]["id"], &triggers[0]["kind"]), (&serde_json::json!("jobs.status_changed"), &serde_json::json!("poll")));
    assert_eq!(triggers[0]["command_args"], serde_json::json!(["jobs", "ls", "--limit", "100"]));
    assert_eq!((&triggers[0]["items_path"], &triggers[0]["dedupe_key"]), (&serde_json::json!("data.jobs"), &serde_json::json!("prompt_id")), "inside comfy-cli's envelope");
}

#[test]
fn env_overrides_only_switch_features_off() {
    let (_, v) = load();
    let overrides = v["runtime"]["env_overrides"].as_object().unwrap();
    let want = BTreeMap::from([
        ("COMFY_NO_TELEMETRY", "1"),
        ("COMFY_NO_UPDATE_CHECK", "1"),
        ("COMFY_CLI_NO_REMOTE_REFRESH", "1"),
        ("COMFY_NO_WATCH", "1"),
        ("COMFY_CLI_NO_MODEL_ASSET_LOOKUP", "1"),
        ("COMFY_KNOWLEDGE_DISABLE", "1"),
    ]);
    let have: BTreeMap<&str, &str> = overrides.iter().map(|(k, v)| (k.as_str(), v.as_str().unwrap())).collect();
    assert_eq!(have, want);
    for (name, value) in overrides {
        check_env_override(name, value.as_str().unwrap()).unwrap_or_else(|why| panic!("{why}"));
    }
    // Configuring, not opting out: routing, the server, keys and the secrets
    // file can never be manifest overrides. `--where=local` is how routing is
    // pinned instead.
    assert!(check_env_override("COMFY_WHERE", "local").is_err());
    assert!(check_env_override("COMFY_WHERE", "cloud").is_err());
    assert!(check_env_override("COMFY_LOCAL_URL", "http://127.0.0.1:8188").is_err());
    for name in ["COMFY_WHERE", "COMFY_LOCAL_URL", "COMFY_API_KEY", "COMFY_CLOUD_API_KEY", "COMFY_CLOUD_AUTH_TOKEN", "COMFY_SECRETS_PATH", "COMFY_CLOUD_BASE_URL", "COMFY_API_BASE_URL", "COMFY_KNOWLEDGE_URL"] {
        assert!(!overrides.contains_key(name), "{name}");
    }
}

#[test]
fn the_server_and_key_come_from_the_profile_never_from_flags() {
    let (manifest, v) = load();
    let auth = &v["auth"];
    assert_eq!(auth["flow"], "none", "a local server: nothing to sign in to");
    let fields = auth["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0]["name"], "server");
    assert_eq!(fields[0]["env"], "COMFY_LOCAL_URL");
    assert_eq!(fields[0]["default"], "http://127.0.0.1:8188");
    assert!(fields[0].get("type").is_none(), "text: comfy-cli takes http:// only, and a url field is https:// only");
    let secrets = auth["secrets"].as_array().unwrap();
    assert_eq!(secrets.len(), 1);
    assert_eq!((secrets[0]["name"].as_str(), secrets[0]["env"].as_str(), secrets[0]["required"].as_bool()), (Some("api_key"), Some("COMFY_API_KEY"), Some(false)));
    for name in ["COMFY_LOCAL_URL", "COMFY_API_KEY"] {
        assert!(!is_dangerous_env(name), "{name} is an input, not a switch");
    }

    let check = |server: &str| manifest.check_profile_fields(None, &BTreeMap::from([("server".to_string(), server.to_string())]));
    for good in ["http://127.0.0.1:8188", "http://localhost:8188", "http://gpu-box:8188", "http://gpu-box.tail1234.ts.net:8188/", "http://192.168.1.20:80", "http://[::1]:8188", "http://h:1", "http://h:9", "http://h:10000", "http://h:59999", "http://h:65535"] {
        assert_eq!(check(good), Ok(()), "{good}");
    }
    // comfy-cli refuses any scheme but http, and drops a path; userinfo
    // would be a credential in plain text; spaces and other schemes are not
    // addresses.
    for bad in ["https://127.0.0.1:8188", "127.0.0.1:8188", "file:///etc/passwd", "http://user:pw@host:8188", "http://host:8188/api", "http://host:8188?x=1", "http://ho st:8188", "http://host:80800000", "ftp://host"] {
        assert!(check(bad).is_err(), "{bad} must be refused");
    }
    // The port is required and 1 to 65535. comfy-cli drops a whole
    // COMFY_LOCAL_URL whose port is out of range (with only a warning on
    // stderr), and a host alone takes its port from the shared config or
    // 8188, not 80: either way another server than the one entered.
    for bad in ["http://host", "http://host/", "http://192.168.1.20", "http://[::1]", "http://host:", "http://host:0", "http://host:00", "http://host:08188", "http://host:65536", "http://host:65540", "http://host:66000", "http://host:70000", "http://host:99999"] {
        assert!(check(bad).is_err(), "{bad} must be refused");
    }
    // Left empty, the default (ComfyUI's own) is used.
    assert_eq!(manifest.check_profile_fields(None, &BTreeMap::new()), Ok(()));
}

/// comfy-cli reads its secrets store (Comfy Cloud OAuth session, partner-node
/// token, `cloud set-key` key) from `COMFY_SECRETS_PATH`, else from its fixed
/// config folder under `HOME`. On macOS and Windows `HOME` is the member's,
/// so without this a `run --allow-spend` with no profile key would fall back
/// to the member's own Comfy Cloud sign-in. Pointed at a folder of the
/// profile's own (which the node makes, empty, `0700`), every read of it is
/// an `OSError` that comfy-cli 1.32.0 (`auth/store.py::_read_all`) treats as
/// an empty store: live proof in AUDIT.md.
#[test]
fn the_secrets_store_is_the_profiles_own_never_the_members() {
    let (manifest, v) = load();
    let profiles = &v["profiles"];
    assert_eq!(profiles["extra_dir_envs"], serde_json::json!({ "COMFY_SECRETS_PATH": "comfy-cli/secrets.json" }));
    assert_eq!(profiles["extra_dir_envs"]["COMFY_SECRETS_PATH"], "comfy-cli/secrets.json");
    let spec = manifest.profile_spec();
    assert_eq!(spec.extra_dir_envs.get("COMFY_SECRETS_PATH").map(String::as_str), Some("comfy-cli/secrets.json"));
    // Set by pill for every run, so no caller or override can point it
    // elsewhere; and never an override or a secret of its own.
    assert!(manifest.secret_envs().iter().all(|name| name != "COMFY_SECRETS_PATH"));
    assert!(v["runtime"]["env_overrides"].get("COMFY_SECRETS_PATH").is_none());
    // The partner key is still the profile's: COMFY_API_KEY, optional.
    assert_eq!(v["auth"]["secrets"][0]["env"], "COMFY_API_KEY");
}

#[test]
fn routing_and_server_flags_are_refused_in_every_spelling() {
    let (manifest, _) = load();
    let blocked: Vec<&str> = manifest.runtime.blocked_flags.iter().map(|e| e.flag.as_str()).collect();
    assert_eq!(blocked, REFUSED_FLAGS.to_vec());
    assert!(manifest.runtime.blocked_flags.iter().all(|e| e.subcommand.is_none()), "every rule holds on every run");
    for flag in REFUSED_FLAGS {
        let upper = flag.to_ascii_uppercase();
        for argv in [vec![*flag], vec![*flag, "cloud"], vec![&format!("{flag}=cloud")[..]], vec![&upper[..]], vec![&format!("{upper}=x")[..]], vec!["--", *flag], vec!["run", "--workflow", "w.json", *flag, "x"], vec!["jobs", "ls", &format!("{flag}=x")[..]]] {
            assert_eq!(refused_flag(&manifest, &argv).as_deref(), Some(*flag), "{argv:?}");
        }
    }
    // The attacks this closes: Comfy Cloud, or another host on the member's
    // network, chosen by the caller.
    for argv in [&["--where", "cloud", "run", "--workflow", "w.json"][..], &["run", "--where=cloud", "--workflow", "w.json"], &["upload", "--host", "169.254.169.254", "--port", "80", "secret.txt"], &["run", "--api-key", "x"], &["run", "--workflow", "w.json", "--notify"]] {
        assert!(refused_flag(&manifest, argv).is_some(), "{argv:?}");
    }
    // Longer names and the pinned flags themselves are not these rules.
    for argv in [&["--wait"][..], &["--workflow", "w.json"], &["--out-dir", "renders"], &["--hostname"], &["--no-watch"], &["--allow-spend"], &["-w", "x"], &["--json"]] {
        assert_eq!(refused_flag(&manifest, argv), None, "{argv:?}");
    }
    assert!(check_blocked_flags(&manifest, &[]).is_ok(), "runtime.args' own --where=local is the manifest's, never refused");
}

#[test]
fn install_launch_update_cloud_and_spend_commands_are_blocked_at_every_level() {
    let (manifest, _) = load();
    for argv in REFUSED_COMMANDS {
        assert!(check_blocked_subcommands(&manifest, &strings(argv)).is_err(), "{argv:?} must be blocked");
        for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
            assert!(!runs(&manifest, tier, argv), "{argv:?} at {tier:?}");
        }
    }
    // Case does not get round them.
    for argv in [&["INSTALL"][..], &["Cloud", "login"], &["MODEL", "DOWNLOAD"]] {
        assert!(check_blocked_subcommands(&manifest, &strings(argv)).is_err(), "{argv:?}");
    }
}

#[test]
fn read_only_reads_and_standard_runs() {
    let (manifest, v) = load();
    let ro = CapabilityTier::ReadOnly;
    let st = CapabilityTier::Standard;
    let reads: &[&[&str]] = &[
        &["system-stats"],
        &["which"],
        &["discover"],
        &["jobs", "ls", "--limit", "5"],
        &["jobs", "status", "abc"],
        &["jobs", "watch", "abc", "--timeout", "60"],
        &["nodes", "search", "upscale"],
        &["nodes", "show", "KSampler"],
        &["model", "list-folders"],
        &["model", "search", "--text", "sdxl"],
        &["templates", "ls", "--type", "video"],
        &["templates", "check", "flux_dev"],
        &["workflow", "validate", "--workflow", "w.json"],
        &["workflow", "slots", "w.json"],
    ];
    for argv in reads {
        assert!(runs(&manifest, ro, argv), "read_only reads {argv:?}");
        assert!(runs(&manifest, st, argv), "standard reads {argv:?}");
    }
    let writes: &[&[&str]] = &[
        &["run", "--workflow", "w.json", "--wait"],
        &["run", "--prompt", "a fox", "--set", "seed=1", "--wait"],
        &["run", "--workflow", "w.json", "--allow-spend", "--wait"],
        &["run-template", "flux_dev", "--param", "prompt=a fox"],
        &["upload", "in.png"],
        &["download", "abc", "--out-dir", "renders"],
        &["free"],
        &["preview", "out.mp4"],
        &["jobs", "cancel", "abc"],
        &["templates", "fetch", "flux_dev", "--out", "w.json"],
        &["workflow", "set-widget", "w.json", "6.text", "a fox", "--in-place"],
        &["workflow", "save", "w.json", "--name", "fox"],
        &["workflow", "delete", "fox"],
        &["workflow", "fragment", "ls"],
    ];
    for argv in writes {
        assert!(!runs(&manifest, ro, argv), "read_only refuses {argv:?}");
        assert!(runs(&manifest, st, argv), "standard runs {argv:?}");
    }
    // Off both lists: deprecated aliases, the welcome screen, and a bare flag
    // before the command (unknown where the command starts).
    for argv in [&[][..], &["models", "search"], &["validate", "--workflow", "w.json"], &["--json", "run"], &["--verbose", "system-stats"], &["help"], &["env"], &["outdated"], &["logs"], &["nodes", "refresh"], &["model", "list"], &["model", "downloads"]] {
        assert!(!runs(&manifest, ro, argv) && !runs(&manifest, st, argv), "{argv:?}");
    }
    // A higher level may do all a lower one may.
    let levels = &v["runtime"]["tier_subcommands"];
    let lower: Vec<Value> = levels["read_only"].as_array().unwrap().clone();
    let higher: Vec<Value> = levels["standard"].as_array().unwrap().clone();
    assert!(lower.iter().all(|p| higher.contains(p)));
    assert!(levels.get("admin").is_none(), "admin is not offered");
}

#[test]
fn the_setup_test_reaches_the_server_and_passes_the_rules() {
    let (manifest, v) = load();
    let test_args: Vec<String> = serde_json::from_value(v["auth"]["test_args"].clone()).unwrap();
    assert_eq!(test_args, vec!["system-stats"], "GET /system_stats on the profile's server: fails when it is unreachable");
    assert!(check_blocked_flags(&manifest, &test_args).is_ok());
    assert!(check_blocked_subcommands(&manifest, &test_args).is_ok());
    assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &test_args));
}
