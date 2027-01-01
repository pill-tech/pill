//! Kubernetes (`dev.pill.kubectl`): the Kubernetes project's own `kubectl`,
//! as shipped under `plugins/integrations/kubectl/`.
//!
//! These tests hold the shipped manifest to its Read-only boundary, as the
//! runner decides a call (blocked subcommands, the flags blocked at the
//! caller's level, blocked value prefixes and the level's allowlist):
//!
//! - **Read-only reads built-in kinds by name and never Secrets.** `get` and
//!   `describe` are listed kind by kind, matched word for word, so no
//!   spelling of Secrets (`secrets`, `secret`, `Secret`, `secret.v1.`), comma
//!   list (`pods,secrets`), `TYPE/NAME` word or `all` (which takes in custom
//!   resources of that category) passes; `-f`, `-k` and `--raw` (which name
//!   objects another way) are refused there.
//! - **What prints a credential stays above it.** `diff` prints a Secret's
//!   `last-applied-configuration` annotation as context and echoes a file or
//!   URL body in its decode error: Standard. `config view` prints OIDC and
//!   exec-plugin credentials: Admin.
//! - **Shells, tunnels and changes stay above it.** `exec`, `port-forward`,
//!   `proxy`, `apply` and `delete` never run at Read-only; `exec`,
//!   `port-forward` and `proxy` need Admin.
//! - **One cluster, the machine's own, in every spelling.** Connection,
//!   proxy, credential, TLS, profiling and cache flags (`--server`, `--proxy-url`, `--token`,
//!   `--client-key`, `--insecure-skip-tls-verify`, `--profile-output`,
//!   `--cache-dir`, ...) are refused at every level, with each `_` spelling
//!   kubectl folds into `-` (`--client_key`, `--insecure_skip-tls_verify`).
//! - **No file read into the output, no debug dump.** `-o
//!   go-template-file=...` and its kin are refused, and so is `-v` at
//!   Read-only, which would log raw API answers.
//!
//! The live checks (kubectl against a real kube-apiserver) are recorded in
//! the integration's AUDIT.md.

use std::path::Path;

use pill_plugin::integration::{CapabilityTier, IntegrationManifest};
use pill_plugin::runner::{check_blocked_arg_prefixes, check_blocked_flags, check_blocked_flags_for_tier, check_blocked_subcommands};

const FOLDER: &str = "kubectl";

fn load() -> IntegrationManifest {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/kubectl/pill-plugin.json");
    let text = std::fs::read_to_string(path).expect("the manifest ships");
    IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{FOLDER}: {err}"))
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// What a caller at `tier` may run, as the runner decides it.
fn runs(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[&str]) -> bool {
    let argv = strings(argv);
    check_blocked_subcommands(manifest, &argv).is_ok()
        && check_blocked_flags_for_tier(manifest, tier, &argv).is_ok()
        && check_blocked_arg_prefixes(manifest, &argv).is_ok()
        && manifest.runtime.tier_allows(tier, &argv)
}

/// Every spelling kubectl reads as `flag`: it folds each `_` in a flag's
/// name into `-` (`--client_key` is `--client-key`).
fn spellings(flag: &str) -> Vec<String> {
    let Some(name) = flag.strip_prefix("--") else { return vec![flag.to_owned()] };
    let mut out = vec![String::new()];
    for (i, part) in name.split('-').enumerate() {
        out = if i == 0 { vec![part.to_owned()] } else { out.iter().flat_map(|s| [format!("{s}-{part}"), format!("{s}_{part}")]).collect() };
    }
    out.into_iter().map(|s| format!("--{s}")).collect()
}

const READ_ONLY: CapabilityTier = CapabilityTier::ReadOnly;
const STANDARD: CapabilityTier = CapabilityTier::Standard;
const ADMIN: CapabilityTier = CapabilityTier::Admin;

#[test]
fn the_manifest_passes_the_rust_validator_and_round_trips() {
    let manifest = load();
    assert_eq!(manifest.check(None, true), Ok(()));
    assert_eq!(manifest.id, "dev.pill.kubectl");
    assert!(manifest.built_in);
    let again: IntegrationManifest = serde_json::from_value(serde_json::to_value(&manifest).unwrap()).unwrap();
    assert_eq!(again, manifest, "what is read is what is written");
}

#[test]
fn read_only_reads_pods_logs_and_events() {
    let m = load();
    for call in [
        &["get", "pods", "-A", "-o", "wide"][..],
        &["get", "deploy", "api", "-n", "prod", "-o", "yaml"],
        &["get", "configmaps", "app-config", "-o", "jsonpath={.data}"],
        &["get", "crds"],
        &["get", "events", "--field-selector", "type=Warning"],
        &["describe", "pod", "web-7d9f"],
        &["describe", "nodes"],
        &["logs", "web-7d9f", "-c", "app", "--tail=200"],
        &["logs", "deployment/api", "--since=10m"],
        &["events", "-A", "--for", "deployment/api"],
        &["api-resources", "--verbs=list", "-o", "name"],
        &["api-versions"],
        &["explain", "pods.spec.securityContext"],
        &["version", "-o", "json"],
        &["top", "pods", "-A"],
        &["config", "get-contexts"],
        &["config", "current-context"],
        &["auth", "can-i", "list", "pods"],
        &["auth", "whoami"],
        &["get", "pods", "--context=staging"],
    ] {
        assert!(runs(&m, READ_ONLY, call), "Read-only runs {call:?}");
    }
    // A flag ahead of the subcommand, `=` or not, leaves it unknown to a
    // listed level (`itm_01MA6QHKP3F6RWJ1N98G6AJCJV`): global flags go after.
    for call in [&["--context=staging", "get", "pods"][..], &["--context", "staging", "get", "pods"], &["-n=prod", "logs", "web-7d9f"]] {
        assert!(!runs(&m, READ_ONLY, call), "Read-only refuses {call:?}");
    }
}

#[test]
fn read_only_never_reads_a_secret_or_a_credential_by_any_route() {
    let m = load();
    for call in [
        &["get", "secrets"][..],
        &["get", "secret", "db-creds", "-o", "yaml"],
        &["get", "Secret"],
        &["get", "SECRETS"],
        &["get", "secret.v1."],
        &["get", "secrets.v1"],
        &["get", "pods,secrets"],
        &["get", "secret/db-creds"],
        &["get", "pod/web", "secret/db-creds"],
        &["get", "all", "-o", "yaml"],
        &["describe", "all"],
        &["describe", "secrets"],
        &["describe", "secret", "db-creds"],
        &["get", "-f", "secret.yaml"],
        &["get", "pods", "-f", "secret.yaml"],
        &["get", "pods", "--filename=secret.yaml"],
        &["get", "-k", "overlays/prod"],
        &["describe", "-f", "secret.yaml"],
        &["get", "--raw", "/api/v1/namespaces/default/secrets"],
        &["get", "pods", "--raw=/api/v1/namespaces/default/secrets"],
        // diff: a Secret's last-applied annotation as context, --prune, and a
        // decode error that repeats a file or URL body.
        &["diff", "-f", "secret.yaml"],
        &["diff", "--prune", "-l", "app=demo", "-f", "cm.yaml"],
        &["diff", "-f", "http://127.0.0.1:8765/creds.json"],
        &["diff", "-v=8", "-f", "secret.yaml"],
        &["get", "pods", "-v9"],
        &["get", "pods", "--v=9"],
        // config view prints OIDC client secrets, id and refresh tokens and
        // exec-plugin env values, whatever its flags.
        &["config", "view"],
        &["config", "view", "--minify"],
        &["config", "view", "--raw"],
        &["config", "view", "--flatten"],
        &["-n", "prod", "get", "secrets"],
    ] {
        assert!(!runs(&m, READ_ONLY, call), "Read-only refuses {call:?}");
    }
    // Every Read-only get or describe names one built-in kind, never a Secret
    // or `all`.
    let levels = m.runtime.tier_subcommands.as_ref().expect("every level is listed");
    for prefix in levels.read_only.as_deref().unwrap() {
        assert!(!prefix.iter().any(|w| w.to_ascii_lowercase().contains("secret")), "{prefix:?}");
        assert!(prefix[0] != "diff" && !(prefix[0] == "config" && prefix.get(1).is_some_and(|w| w == "view")), "{prefix:?}");
        if prefix[0] == "get" || prefix[0] == "describe" {
            assert_eq!(prefix.len(), 2, "{prefix:?} names one kind");
            assert!(!prefix[1].contains([',', '/', '.']) && prefix[1] != "all", "{prefix:?} is a plain kind word");
        }
    }
}

#[test]
fn shells_tunnels_changes_and_credentials_stay_above_read_only() {
    let m = load();
    for call in [
        &["exec", "-it", "web", "--", "sh"][..],
        &["port-forward", "svc/api", "8080:80"],
        &["proxy", "--port=8001"],
        &["attach", "web"],
        &["cp", "web:/etc/passwd", "./passwd"],
        &["debug", "web", "--image=busybox"],
        &["run", "tmp", "--image=busybox"],
        &["apply", "-f", "deploy.yaml"],
        &["delete", "pod", "web"],
        &["create", "secret", "generic", "x"],
        &["patch", "deploy", "api", "-p", "{}"],
        &["scale", "deploy", "api", "--replicas=0"],
        &["rollout", "undo", "deploy/api"],
        &["drain", "node-1"],
        &["label", "pod", "web", "x=y"],
        &["config", "set-credentials", "me", "--token=x"],
        &["config", "use-context", "prod"],
        &["certificate", "approve", "csr-1"],
        &["auth", "reconcile", "-f", "rbac.yaml"],
    ] {
        assert!(!runs(&m, READ_ONLY, call), "Read-only refuses {call:?}");
    }
    // Standard: changes, diff, Secrets and custom resources; never --raw,
    // config view, shells or tunnels.
    for call in [&["apply", "-f", "deploy.yaml"][..], &["delete", "pod", "web"], &["rollout", "undo", "deploy/api"], &["get", "secrets"], &["describe", "secret", "db-creds"], &["get", "certificates.cert-manager.io"], &["get", "all"], &["diff", "-f", "deploy.yaml"]] {
        assert!(runs(&m, STANDARD, call), "Standard runs {call:?}");
    }
    for call in [&["get", "--raw", "/healthz"][..], &["config", "view"], &["config", "view", "--minify"], &["exec", "web", "--", "env"], &["port-forward", "svc/api", "8080:80"], &["proxy", "--port=8001"], &["cp", "web:/tmp/x", "x"]] {
        assert!(!runs(&m, STANDARD, call), "Standard refuses {call:?}");
        assert!(runs(&m, ADMIN, call), "Admin runs {call:?}");
    }
    assert!(runs(&m, ADMIN, &["config", "view", "--raw"]));
    assert!(runs(&m, ADMIN, &["config", "view", "--flatten"]));
}

/// An unknown `create <word>` runs a `kubectl-create-<word>` program from
/// PATH (`KUBECTL_ENABLE_CMD_SHADOW=false` does not stop it in 1.38), so
/// `create` is listed by kubectl's own subcommands, never bare.
#[test]
fn create_runs_kubectls_own_subcommands_only() {
    let m = load();
    for call in [&["create", "deployment", "web", "--image=nginx"][..], &["create", "secret", "generic", "x", "--from-literal=a=b"], &["create", "cm", "x"], &["create", "ns", "dev"], &["create", "job", "once", "--from=cronjob/nightly"]] {
        assert!(runs(&m, STANDARD, call), "Standard runs {call:?}");
        assert!(!runs(&m, READ_ONLY, call), "Read-only refuses {call:?}");
    }
    for tier in [READ_ONLY, STANDARD, ADMIN] {
        for call in [&["create", "foo", "bar"][..], &["create", "-f", "x.yaml"], &["create", "--filename=x.yaml"]] {
            assert!(!runs(&m, tier, call), "{tier:?} refuses {call:?}");
        }
    }
    assert!(!runs(&m, STANDARD, &["create", "token", "deployer"]), "a service-account token is Admin's");
    assert!(runs(&m, ADMIN, &["create", "token", "deployer"]));
    let levels = m.runtime.tier_subcommands.as_ref().unwrap();
    for level in [levels.read_only.as_deref().unwrap(), levels.standard.as_deref().unwrap(), levels.admin.as_deref().unwrap()] {
        assert!(!level.iter().any(|p| p == &["create"]), "no bare create");
    }
}

#[test]
fn the_machines_kubeconfig_is_the_only_cluster_in_every_spelling() {
    let m = load();
    let every_level = ["--kubeconfig", "--kuberc", "--server", "-s", "--token", "--username", "--password", "--certificate-authority", "--client-certificate", "--client-key", "--insecure-skip-tls-verify", "--tls-server-name", "--insecure-skip-tls-verify-backend", "--profile", "--profile-output", "--cache-dir", "--proxy-url"];
    assert_eq!(spellings("--insecure-skip-tls-verify").len(), 8);
    assert_eq!(spellings("--tls-server-name").len(), 4);
    assert_eq!(spellings("--insecure-skip-tls-verify-backend").len(), 16);
    assert_eq!(spellings("--as-user-extra").len(), 4);
    for flag in every_level.iter().flat_map(|f| spellings(f)) {
        for value in [flag.clone(), format!("{flag}=/etc/hostname")] {
            assert!(check_blocked_flags(&m, &strings(&["get", "pods", &value])).is_err(), "{value} is refused at every level");
            assert!(!runs(&m, ADMIN, &["version", "--client", &value]), "Admin refuses {value}");
        }
    }
    // The ones live probes reached through `_`: a key, cert or CA file, a TLS
    // downgrade, and a file overwritten with a heap profile.
    for value in ["--client_key=/etc/hostname", "--client_certificate=/etc/hostname", "--certificate_authority=/etc/hostname", "--insecure_skip_tls_verify=true", "--insecure-skip_tls-verify", "--tls_server_name=x", "--profile=heap", "--profile_output=/tmp/x", "--cache_dir=/tmp/c", "--proxy-url=http://127.0.0.1:8899", "--proxy_url=http://127.0.0.1:8899"] {
        assert!(!runs(&m, ADMIN, &["get", "pods", value]), "Admin refuses {value}");
    }
    assert!(!runs(&m, READ_ONLY, &["logs", "web", "--insecure_skip_tls_verify_backend"]), "no TLS downgrade on logs");
    for flag in ["--as", "--as-group", "--as-uid", "--as-user-extra"].iter().flat_map(|f| spellings(f)) {
        let value = format!("{flag}=system:masters");
        assert!(!runs(&m, STANDARD, &["get", "pods", &value]), "Standard refuses {value}");
        assert!(runs(&m, ADMIN, &["get", "pods", &value]), "Admin may impersonate as the cluster allows: {value}");
    }
    // A tunnel stays on this machine's loopback, filtered.
    for call in [&["port-forward", "svc/api", "8080:80", "--address=0.0.0.0"][..], &["proxy", "--address=0.0.0.0"], &["proxy", "--accept-hosts=.*"], &["proxy", "--accept_hosts=.*"], &["proxy", "--disable_filter=true"], &["proxy", "--www=/"]] {
        assert!(!runs(&m, ADMIN, call), "Admin refuses {call:?}");
    }
}

#[test]
fn no_template_file_no_kubectl_plugin_no_editor() {
    let m = load();
    for call in [&["get", "pods", "-o", "go-template-file=/etc/passwd"][..], &["get", "pods", "-o=jsonpath-file=/etc/passwd"], &["get", "pods", "--output=custom-columns-file=/etc/passwd"], &["get", "pods", "-otemplatefile=/etc/passwd"]] {
        assert!(!runs(&m, ADMIN, call), "{call:?} reads a file on the machine into the output");
    }
    for call in [&["edit", "deploy", "api"][..], &["plugin", "list"], &["krew", "install", "x"], &["some-plugin"]] {
        assert!(!runs(&m, ADMIN, call), "Admin refuses {call:?}: an editor, or a kubectl-* program from PATH");
    }
    assert_eq!(m.runtime.env_overrides.get("KUBECTL_KUBERC").map(String::as_str), Some("false"), "kuberc aliases and defaults are off");
    assert_eq!(m.runtime.env_overrides.get("KUBECTL_ENABLE_CMD_SHADOW").map(String::as_str), Some("false"), "no kubectl-create-* program stands in for create");
}
