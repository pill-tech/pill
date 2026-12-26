//! `runtime.exec_helpers` (`itm_01M9YTBZ6BA3MPHBRVH5AM4AMF`, Step 0 spec
//! `waves/active` #18273): the helper programs a CLI runs as a child when
//! called from elsewhere (AppDrop's CLI runs `node`), which egress
//! confinement's exec allowlist (`#17089`) otherwise refuses.
//!
//! Checked here: the validator's rules for the field (a `cli` alone, at
//! most eight, each once, each a bare name and never a shell, a launcher,
//! a remote shell, a network client or a package manager), and the
//! built-ins that name helpers, as shipped.

use std::path::Path;

use pill_plugin::integration::{CapabilityTier, IntegrationManifest, RuntimeMode};
use serde_json::{json, Value};

fn helped(helpers: Value) -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.analytics",
        "name": "Analytics",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "example.com",
        "icon": "icon.svg",
        "summary": "Queries analytics",
        "category": "research_data",
        "tier": "custom",
        "license": "MIT",
        "runtime": {
            "mode": "cli",
            "command": "analytics-cli",
            "exec_helpers": helpers,
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": false, "isolation": "xdg_env", "default_profile": "default" },
        "auth": { "flow": "none" },
        "agent_hints": { "summary_line": "Queries analytics.", "capability_tags": ["analytics"], "quick_examples": [], "safety_notes": [] }
    })
}

fn problems(raw: Value) -> Vec<String> {
    let manifest = IntegrationManifest::from_value(raw).expect("parses");
    manifest.check(None, false).err().unwrap_or_default().into_iter().filter(|p| p.contains("exec_helpers")).collect()
}

#[test]
fn a_cli_names_bare_helpers_and_left_out_is_none() {
    for helpers in [json!(["node"]), json!(["node", "python3"]), json!([]), json!(["java", "ruby", "deno", "python3.12", "perl", "php", "lua", "Rscript"])] {
        assert_eq!(problems(helped(helpers.clone())), Vec::<String>::new(), "{helpers}");
    }
    let named = IntegrationManifest::from_value(helped(json!(["node"]))).unwrap();
    assert_eq!(named.runtime.exec_helpers, vec!["node".to_owned()]);
    let mut raw = helped(json!(["node"]));
    raw["runtime"].as_object_mut().unwrap().remove("exec_helpers");
    let left_out = IntegrationManifest::from_value(raw).unwrap();
    assert!(left_out.runtime.exec_helpers.is_empty());
    assert!(!serde_json::to_string(&left_out.runtime).unwrap().contains("exec_helpers"), "never written when none");
    for bad in [json!("node"), json!([1]), json!({ "node": true })] {
        assert!(IntegrationManifest::from_value(helped(bad.clone())).is_err(), "{bad}: a list of names");
    }
}

#[test]
fn a_helper_is_never_a_path_a_shell_a_launcher_or_a_package_manager() {
    for bad in [
        "", "/usr/bin/node", "bin/node", "../node", "node js", "-node", ".node", "node;sh", "sh", "bash", "zsh", "dash", "ksh", "fish", "csh", "tcsh", "ash", "cmd", "powershell", "pwsh", "env", "sudo", "su", "doas", "security", "osascript", "xcrun",
        "ssh", "scp", "sftp", "curl", "wget", "nc", "ncat", "socat", "git", "docker", "kubectl", "psql", "mysql", "sqlite3", "open", "xdg-open", "npm", "npx", "yarn", "pnpm", "pip", "pip3", "uv", "cargo", "brew", "BASH", "bash5.2", "sh.exe", "xargs",
    ] {
        let found = problems(helped(json!([bad])));
        assert!(found.iter().any(|p| p.starts_with("runtime.exec_helpers[0]")), "{bad:?}: {found:?}");
    }
    let found = problems(helped(json!(["node", "Node"])));
    assert!(found.iter().any(|p| p.contains("named twice")), "{found:?}");
    let found = problems(helped(json!(["a", "b", "c", "d", "e", "f", "g", "h", "i"])));
    assert!(found.iter().any(|p| p.contains("at most 8")), "{found:?}");
}

#[test]
fn only_a_cli_names_helpers() {
    let mut stdio = helped(json!(["node"]));
    stdio["tier"] = json!("custom");
    stdio["runtime"]["mode"] = json!("stdio_mcp");
    assert!(problems(stdio).iter().any(|p| p.contains("runtime.exec_helpers is for runtime.mode cli alone")));
    let mut remote = helped(json!(["node"]));
    remote["tier"] = json!("official_remote_mcp");
    remote["runtime"] = json!({
        "mode": "remote_mcp",
        "remote_mcp_url": "https://mcp.example.com/mcp",
        "exec_helpers": ["node"],
        "os_support": ["macos", "linux"],
        "execution_locality": "hub_direct",
        "capability_tiers": ["read_only"]
    });
    assert!(problems(remote).iter().any(|p| p.contains("runtime.exec_helpers is for runtime.mode cli alone")));
}

/// As shipped: AppDrop names `node` and is opted in for calls from
/// elsewhere, Prowler names `trivy`, Email and vdirsyncer the `printenv`
/// their configs read a secret through; every built-in that names helpers is a
/// CLI whose helpers pass. (PostHog, which named `node` first, is a hosted
/// server now and runs no program.)
#[test]
fn the_built_ins_that_name_helpers_are_clis_naming_bare_ones() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
    let mut named = Vec::new();
    for entry in std::fs::read_dir(&root).unwrap().flatten() {
        let file = entry.path().join("pill-plugin.json");
        if !file.is_file() {
            continue;
        }
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        if raw["kind"] != json!("integration") {
            continue;
        }
        let Ok(manifest) = IntegrationManifest::from_value(raw) else { continue };
        if manifest.runtime.exec_helpers.is_empty() {
            continue;
        }
        assert_eq!(manifest.runtime.mode, RuntimeMode::Cli, "{file:?}");
        for helper in &manifest.runtime.exec_helpers {
            assert_eq!(pill_proto::integrations_exec::exec_helper_check(helper), Ok(()), "{file:?}: {helper}");
        }
        named.push(entry.file_name().to_string_lossy().into_owned());
    }
    named.sort();
    assert_eq!(named, ["appdrop", "emails", "prowler", "vdirsyncer"], "a new one is looked at here");
    let shipped = |folder: &str| IntegrationManifest::from_value(serde_json::from_str(&std::fs::read_to_string(root.join(folder).join("pill-plugin.json")).unwrap()).unwrap()).unwrap();
    let appdrop = shipped("appdrop");
    assert_eq!(appdrop.runtime.exec_helpers, vec!["node".to_owned()]);
    assert_eq!(appdrop.runtime.proxy_allowed, Some(true), "opted in, its helper run where a call from elsewhere is held");
    // What its audit names stays blocked while it runs a helper: each named here, so one dropped fails.
    assert_eq!(appdrop.runtime.blocked_subcommands, ["chat", "login", "logout", "links"].map(|word| vec![word.to_owned()]));
    let flags: Vec<_> = appdrop.runtime.blocked_flags.iter().map(|blocked| (blocked.flag.as_str(), blocked.tier, blocked.subcommand.is_none())).collect();
    assert_eq!(
        flags,
        [("--origin", None, true), ("--chat", None, true), ("--key", None, true), ("--token", None, true), ("--out", Some(CapabilityTier::ReadOnly), true)],
        "each at every level and on every subcommand, --out at Read-only alone"
    );
    assert_eq!(shipped("prowler").runtime.exec_helpers, vec!["trivy".to_owned()]);
    for folder in ["emails", "vdirsyncer"] {
        let manifest = shipped(folder);
        assert_eq!(manifest.runtime.exec_helpers, vec!["printenv".to_owned()], "{folder}");
        // It names the one program its seeded config runs, and only that.
        let seeds = manifest.profile_spec().seed_files;
        assert!(!seeds.is_empty() && seeds.iter().all(|seed| seed.content.contains("\"printenv\"")), "{folder}");
    }
    assert_eq!(pill_proto::integrations_exec::exec_helper_check("printenv"), Ok(()));
    assert!(pill_proto::integrations_exec::exec_helper_check("env").is_err(), "env starts programs, printenv none");
    assert!(shipped("posthog").runtime.exec_helpers.is_empty(), "a hosted server names none");
}
