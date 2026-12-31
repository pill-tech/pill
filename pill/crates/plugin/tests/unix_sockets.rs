//! `permissions.unix_sockets`: the local Unix sockets a CLI called from
//! elsewhere may connect to, on macOS, each by its exact path (a daemon the
//! tool talks to), which the OS's sandbox otherwise refuses.
//!
//! Checked here: the validator's rules for the field (a `cli` alone, built-in
//! or a plugin's own, at most eight, each once, each one exact path; never
//! beside a held browser, nor `~/` beside a `HOME` of the profile's own).

use pill_plugin::integration::IntegrationManifest;
use serde_json::{json, Value};

fn talks(sockets: Value) -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.desk",
        "name": "Desk",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "example.com",
        "icon": "icon.svg",
        "summary": "Asks a daemon",
        "category": "research_data",
        "tier": "custom",
        "license": "MIT",
        "runtime": {
            "mode": "cli",
            "command": "desk-cli",
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": false, "isolation": "xdg_env", "default_profile": "default" },
        "auth": { "flow": "none" },
        "agent_hints": { "summary_line": "Asks a daemon.", "capability_tags": ["desk"], "quick_examples": [], "safety_notes": [] },
        "permissions": { "unix_sockets": sockets }
    })
}

fn problems(raw: Value, allow_built_in: bool) -> Vec<String> {
    let manifest = IntegrationManifest::from_value(raw).expect("parses");
    manifest.check(None, allow_built_in).err().unwrap_or_default().into_iter().filter(|p| p.contains("unix_sockets")).collect()
}

#[test]
fn a_cli_names_exact_paths_and_left_out_is_none() {
    for sockets in [json!([]), json!(["/var/run/app.sock"]), json!(["~/.daemon/app.sock"]), json!(["~/Library/Application Support/App/app.sock", "/tmp/a.sock"])] {
        assert_eq!(problems(talks(sockets.clone()), false), Vec::<String>::new(), "{sockets}");
        let mut built_in = talks(sockets.clone());
        built_in["tier"] = json!("open_source_cli");
        built_in["built_in"] = json!(true);
        assert_eq!(problems(built_in, true), Vec::<String>::new(), "a built-in's: {sockets}");
    }
    let named = IntegrationManifest::from_value(talks(json!(["~/.daemon/app.sock"]))).unwrap();
    assert_eq!(named.permissions.unix_sockets, ["~/.daemon/app.sock"]);
    assert!(!named.permissions.is_empty(), "a manifest that names one says something");
    let none = IntegrationManifest::from_value(talks(json!([]))).unwrap();
    assert!(none.permissions.is_empty());
    assert!(!serde_json::to_string(&none.permissions).unwrap().contains("unix_sockets"), "never written when none");
    for bad in [json!("/run/a.sock"), json!([1]), json!({ "/run/a.sock": true }), json!(null)] {
        assert!(IntegrationManifest::from_value(talks(bad.clone())).is_err(), "{bad}: a list of paths");
    }
}

#[test]
fn a_socket_is_never_a_pattern_a_step_back_or_another_persons() {
    for bad in ["", "app.sock", "/app.sock", "~", "~/", "~root/app.sock", "/run/*.sock", "/run/../app.sock", "/run//app.sock", "/run/app.sock/", "$HOME/app.sock", "/run/a\nb.sock", "/run/a\"b.sock", "/run/app.sock "] {
        let found = problems(talks(json!(["/run/ok.sock", bad])), false);
        assert_eq!(found.len(), 1, "{bad:?}: {found:?}");
        assert!(found[0].starts_with("permissions.unix_sockets: "), "{bad:?}: {found:?}");
    }
    let found = problems(talks(json!(["/run/a.sock", "/run/a.sock"])), false);
    assert!(found[0].contains("named twice"), "{found:?}");
    let many: Vec<String> = (0..9).map(|n| format!("/run/{n}.sock")).collect();
    assert_eq!(problems(talks(json!(many[..8])), false), Vec::<String>::new());
    assert!(problems(talks(json!(many)), false)[0].contains("at most 8"));
}

#[test]
fn only_a_cli_that_holds_no_browser_names_sockets() {
    let mut stdio = talks(json!(["/run/a.sock"]));
    stdio["runtime"]["mode"] = json!("stdio_mcp");
    let mut remote = talks(json!(["/run/a.sock"]));
    remote["runtime"] = json!({ "mode": "remote_mcp", "remote_mcp_url": "https://mcp.example.com/mcp", "os_support": ["macos", "linux"], "execution_locality": "hub_direct", "capability_tiers": ["read_only"] });
    for server in [stdio, remote] {
        assert!(problems(server, false).iter().any(|p| p.contains("permissions.unix_sockets is for runtime.mode cli alone")));
    }
    let mut browser = talks(json!(["/run/a.sock"]));
    browser["runtime"]["remote_browser"] = json!(true);
    assert!(problems(browser, false).iter().any(|p| p.contains("permissions.unix_sockets and runtime.remote_browser")));
}

#[test]
fn a_home_socket_is_never_beside_a_home_of_the_profiles_own() {
    let isolated = |sockets: Value| {
        let mut raw = talks(sockets);
        raw["profiles"]["isolate_home"] = json!(true);
        problems(raw, false)
    };
    assert_eq!(isolated(json!(["/var/run/app.sock"])), Vec::<String>::new(), "an absolute one means the same");
    for sockets in [json!(["~/.daemon/app.sock"]), json!(["/var/run/app.sock", "~/.daemon/app.sock"])] {
        assert!(isolated(sockets).iter().any(|p| p.contains("permissions.unix_sockets and profiles.isolate_home")));
    }
}
