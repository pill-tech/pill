//! Nextcloud Files (`dev.pill.nextcloud-files`): the built-in that replaced
//! the rejected rclone draft (D2-c Review 1 #10230 P1-2 and P2-4), as
//! shipped under `plugins/integrations/nextcloud-files/`
//! (`itm_01M9QGEG9HQ7FRNPWRMWH9D7WZ`, Step 0 spec `waves/active` #13147).
//!
//! `nextcloud-mcp-server` 0.304.0 runs as a stdio MCP server, pinned to
//! `run --transport stdio --enable-app webdav --no-oauth`. These tests hold
//! the manifest to that pin and check that a caller's words can never
//! widen it: no other transport or listener, no other Nextcloud app, no
//! OAuth, no other server or credentials, no other log level, and none of
//! the `worker` / `db` / `vector-store` commands. The live-binary checks (tool list, real
//! WebDAV calls against a mock server, the four #10230 vectors) ran in a
//! boat.dev sandbox and are recorded in the integration's AUDIT.md.

use std::path::Path;

use pill_plugin::integration::{check_env_override, is_dangerous_env, BlockedFlag, IntegrationManifest};
use pill_plugin::runner::{blocked_prefix, check_blocked_flags, check_blocked_subcommands, RunnerError};
use serde_json::Value;

const FOLDER: &str = "nextcloud-files";

/// Every option `nextcloud-mcp-server run --help` lists at 0.304.0, as
/// `(long, short)`, apart from `--help` itself (Click's `run` gives `-h` to
/// `--host`, so `--help` has no short form). Read from upstream's
/// `nextcloud_mcp_server/cli.py` and the live `run --help` in the sandbox.
const RUN_OPTIONS: &[(&str, Option<&str>)] = &[
    ("--host", Some("-h")),
    ("--port", Some("-p")),
    ("--log-level", Some("-l")),
    ("--transport", Some("-t")),
    ("--enable-app", Some("-e")),
    ("--oauth", None),
    ("--no-oauth", None),
    ("--oauth-client-id", None),
    ("--oauth-client-secret", None),
    ("--mcp-server-url", None),
    ("--nextcloud-host", None),
    ("--nextcloud-username", None),
    ("--nextcloud-password", None),
    ("--oauth-scopes", None),
    ("--oauth-token-type", None),
    ("--public-issuer-url", None),
];

/// The flags that would send the BasicAuth header, or the logs that may
/// carry it, somewhere else (vector 2).
const EXFILTRATION_FLAGS: &[&str] = &["--nextcloud-host", "--nextcloud-username", "--nextcloud-password", "--mcp-server-url", "--public-issuer-url", "--log-level", "-l"];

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
        Err(RunnerError::BlockedFlag { subcommand: None, flag, .. }) => Some(flag),
        Err(other) => panic!("{argv:?}: unexpected {other:?}"),
    }
}

#[test]
fn the_manifest_passes_the_rust_validator_and_round_trips() {
    let (manifest, _) = load();
    assert_eq!(manifest.check(None, true), Ok(()));
    assert_eq!(manifest.id, "dev.pill.nextcloud-files");
    assert!(manifest.built_in);
    let again: IntegrationManifest = serde_json::from_value(serde_json::to_value(&manifest).unwrap()).unwrap();
    assert_eq!(again, manifest, "what is read is what is written");
}

#[test]
fn it_is_the_audited_stdio_server_pinned_to_files_over_basic_auth() {
    let (_, v) = load();
    // Read as Nextcloud Files; What runs names the program.
    assert_eq!(v["display_name"], "Nextcloud Files");
    assert_eq!(v["name"], "Nextcloud MCP Server");
    let summary = v["summary"].as_str().unwrap();
    assert!(summary.chars().count() <= 56 && !summary.ends_with('.'), "{summary}");
    assert_eq!(v["tier"], "open_source_mcp");
    assert_eq!(v["license"], "AGPL-3.0-only");
    assert_eq!(v["upstream_repo"], "https://github.com/cbcoutinho/nextcloud-mcp-server");
    assert_eq!(v["category"], "files_documents");
    assert_eq!(v["subcategory"], "docs_knowledge");
    assert_eq!(v["install"], serde_json::json!({ "strategy": "uv", "version": "0.304.0", "package_spec": "nextcloud-mcp-server", "no_auto_update": true }));

    let runtime = &v["runtime"];
    assert_eq!(runtime["mode"], "stdio_mcp");
    assert_eq!(runtime["command"], "nextcloud-mcp-server");
    // `run` first, so every caller word is read under `run`; stdio only
    // (no listener); the Files app alone; BasicAuth forced.
    assert_eq!(runtime["args"], serde_json::json!(["run", "--transport", "stdio", "--enable-app", "webdav", "--no-oauth"]));
    // Enforced-or-refused tiers (#11966): the tools write, so no advisory read_only.
    assert_eq!(runtime["capability_tiers"], serde_json::json!(["standard"]));
    assert_eq!(runtime["execution_locality"], "any_node");
    assert!(v.pointer("/permissions").is_none(), "a self-hosted server: no fixed hosts to list");
    // It polls its own tools that read (`mcp_triggers_w3b.rs`): nothing
    // listens, and no webhook.
    let triggers = v["triggers"].as_array().unwrap();
    assert_eq!((&v["triggers_policy"], triggers.len()), (&serde_json::json!("enabled"), 2));
    for trigger in triggers {
        assert_eq!(trigger["kind"], "mcp_poll", "{}", trigger["id"]);
        assert!(["nc_webdav_list_directory", "nc_webdav_list_comments"].contains(&trigger["tool_name"].as_str().unwrap()), "{}: a read of the audited server's", trigger["id"]);
    }
}

#[test]
fn credentials_come_from_the_profile_never_from_flags() {
    let (_, v) = load();
    let auth = &v["auth"];
    assert_eq!(auth["flow"], "api_key_guided");
    let fields: Vec<(&str, &str, Option<&str>)> = auth["fields"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap(), f["env"].as_str().unwrap(), f["type"].as_str())).collect();
    assert_eq!(fields, vec![("server", "NEXTCLOUD_HOST", Some("url")), ("username", "NEXTCLOUD_USERNAME", None)]);
    let secrets = auth["secrets"].as_array().unwrap();
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0]["name"], "password");
    assert_eq!(secrets[0]["env"], "NEXTCLOUD_PASSWORD");
    assert_eq!(secrets[0]["create_url"], "https://{server}/settings/user/security");
    for name in ["NEXTCLOUD_HOST", "NEXTCLOUD_USERNAME", "NEXTCLOUD_PASSWORD"] {
        assert!(!is_dangerous_env(name), "{name} is an input, not a switch");
    }
}

#[test]
fn env_overrides_only_switch_features_off() {
    let (_, v) = load();
    let overrides = v["runtime"]["env_overrides"].as_object().unwrap();
    for name in ["ENABLE_SEMANTIC_SEARCH", "ENABLE_BACKGROUND_OPERATIONS", "ENABLE_DCR", "METRICS_ENABLED", "PYROSCOPE_ENABLED"] {
        assert_eq!(overrides.get(name).and_then(Value::as_str), Some("false"), "{name}");
    }
    // Review 1 P1-1: dynaconf reads `settings.toml`, `settings.local.toml`
    // and `.secrets.toml` from the working folder, and a `dynaconf_include`
    // there runs Python. Both of its own opt-outs are set empty: no settings
    // file, and no file loaders at all, so no file is read wherever the
    // server is started (live proof in AUDIT.md).
    for name in ["SETTINGS_FILE_FOR_DYNACONF", "CORE_LOADERS_FOR_DYNACONF"] {
        assert_eq!(overrides.get(name).and_then(Value::as_str), Some(""), "{name}");
    }
    for (name, value) in overrides {
        check_env_override(name, value.as_str().unwrap()).unwrap_or_else(|why| panic!("{why}"));
    }
    // The spec's `MCP_DEPLOYMENT_MODE=single_user_basic` configures rather
    // than opts out, so it may not be an override. It is not needed: with
    // username and password set, upstream detects single-user BasicAuth,
    // `--no-oauth` refuses to start without both, and the stdio server
    // refuses any other mode (AUDIT.md, "Deployment mode").
    assert!(check_env_override("MCP_DEPLOYMENT_MODE", "single_user_basic").is_err());
    assert!(!overrides.contains_key("MCP_DEPLOYMENT_MODE"));
    // Nor may a manifest touch TLS checks, or point upstream's own settings
    // file anywhere: `NEXTCLOUD_MCP_SETTINGS_FILE` names a path (not an
    // opt-out), while the two dynaconf opt-outs above turn file loading off.
    for name in ["NEXTCLOUD_VERIFY_SSL", "NEXTCLOUD_MCP_SETTINGS_FILE"] {
        assert!(!overrides.contains_key(name), "{name}");
    }
}

#[test]
fn every_run_option_is_blocked() {
    let (manifest, _) = load();
    let blocked: Vec<&str> = manifest.runtime.blocked_flags.iter().map(|e| e.flag.as_str()).collect();
    assert!(manifest.runtime.blocked_flags.iter().all(|e| e.subcommand.is_none()), "every rule holds on every run");
    let mut want = Vec::new();
    for (long, short) in RUN_OPTIONS {
        want.push(*long);
        want.extend(short.iter().copied());
    }
    assert_eq!(blocked.len(), want.len(), "{blocked:?}");
    for flag in &want {
        assert!(blocked.contains(flag), "{flag} is a run option and must be blocked");
    }
}

#[test]
fn blocked_flags_are_refused_in_every_spelling() {
    let (manifest, _) = load();
    for (long, short) in RUN_OPTIONS {
        let upper = long.to_ascii_uppercase();
        for argv in [vec![*long], vec![*long, "value"], vec![&format!("{long}=value")[..]], vec![&upper[..]], vec![&format!("{upper}=value")[..]], vec!["--", *long]] {
            assert_eq!(refused_flag(&manifest, &argv).as_deref(), Some(*long), "{argv:?}");
        }
        if let Some(short) = short {
            let letter = &short[1..];
            for argv in [vec![*short], vec![*short, "value"], vec![&format!("{short}9")[..]], vec![&format!("{short}=value")[..]], vec![&format!("-v{letter}")[..]]] {
                assert_eq!(refused_flag(&manifest, &argv).as_deref(), Some(*short), "{argv:?}");
            }
        }
    }
    // Short-flag clusters Click reads as several options at once.
    for cluster in ["-te", "-tstdio", "-estdio", "-lp", "-hp", "-et"] {
        let refused = refused_flag(&manifest, &[cluster]).unwrap_or_else(|| panic!("{cluster} must be refused"));
        assert!(["-t", "-e", "-l", "-h", "-p"].contains(&refused.as_str()), "{cluster}: {refused}");
    }
}

#[test]
fn a_caller_cannot_widen_the_pinned_scope() {
    let (manifest, _) = load();
    // Vector 1: another transport opens a listener; another app adds its tools
    // (`--enable-app` is a Click `multiple=True`, so `-e notes` adds Notes).
    for argv in [&["--transport", "streamable-http"][..], &["-t", "http"], &["--host", "0.0.0.0"], &["--port=8000"], &["-p", "8000"], &["--enable-app", "notes"], &["-e", "mail"], &["-enotes"], &["--oauth"], &["--no-oauth"]] {
        assert!(refused_flag(&manifest, argv).is_some(), "{argv:?}");
    }
    // Vector 2: another server, user or password, or debug logs.
    for flag in EXFILTRATION_FLAGS {
        assert_eq!(refused_flag(&manifest, &[flag, "http://127.0.0.1:9"]).as_deref(), Some(*flag));
        let joined = format!("{flag}=http://127.0.0.1:9");
        assert_eq!(refused_flag(&manifest, &[&joined]).as_deref(), Some(*flag));
    }
    // `-lwarning`: no other blocked letter in it, so `-l` is the rule that holds.
    assert_eq!(refused_flag(&manifest, &["-lwarning"]).as_deref(), Some("-l"));
    assert_eq!(refused_flag(&manifest, &["--LOG-LEVEL", "trace"]).as_deref(), Some("--log-level"));
}

#[test]
fn every_other_command_is_blocked_and_never_reachable_through_run() {
    let (manifest, _) = load();
    let blocked = &manifest.runtime.blocked_subcommands;
    assert_eq!(blocked, &vec![strings(&["worker"]), strings(&["db"]), strings(&["vector-store"])]);
    for argv in [&["worker"][..], &["db"], &["db", "upgrade"], &["db", "downgrade", "--yes"], &["WORKER", "--concurrency", "4"], &["--verbose", "db", "current"], &["vector-store", "maintain"], &["vector-store", "build-index"]] {
        assert!(blocked_prefix(blocked, &strings(argv)).is_some(), "{argv:?} is refused on its own");
    }
    // `runtime.args` puts `run` first, so a caller's `worker`, `db` or
    // `vector-store` is a word under `run`, never a command: `run` takes no arguments and Click
    // exits 2 ("Got unexpected extra argument"), checked live (AUDIT.md).
    // The runner reads the vector the same way: `run` is the command.
    assert_eq!(manifest.runtime.args.first().map(String::as_str), Some("run"));
    for argv in [&["worker"][..], &["db", "upgrade"], &["vector-store", "maintain"]] {
        assert!(check_blocked_subcommands(&manifest, &strings(argv)).is_ok(), "{argv:?} runs under `run`, which Click refuses");
    }
}

#[test]
fn the_manifests_own_words_and_neighbours_pass() {
    let (manifest, v) = load();
    // runtime.args pins `--transport`, `--enable-app` and `--no-oauth`: the
    // manifest's own, never refused.
    assert!(check_blocked_flags(&manifest, &[]).is_ok());
    assert!(v["auth"].get("test_args").is_none(), "no CLI check: the password is proved by the MCP read below");
    assert_eq!(v["auth"]["test_mcp_tool"], serde_json::json!({ "name": "nc_webdav_list_directory", "arguments": {} }), "one read-only listing proves the app password (AUDIT.md, Known gaps)");
    // Longer names are other flags; other short letters are other flags.
    for argv in [&["--help"][..], &["--transport-pill-other"], &["--hostname"], &["--oauthx"], &["-v"], &["-T"], &["-H"], &["-E"], &["-L"], &["-P"]] {
        assert_eq!(refused_flag(&manifest, argv), None, "{argv:?}");
    }
    let entries: Vec<BlockedFlag> = manifest.runtime.blocked_flags.clone();
    assert!(entries.iter().any(|e| e.flag == "--no-oauth") && entries.iter().any(|e| e.flag == "--oauth"), "both halves of --oauth/--no-oauth");
}
