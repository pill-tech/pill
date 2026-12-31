//! The E-Commerce, Supply Chain and Scientific Research built-ins: each
//! manifest as shipped refuses what its AUDIT.md says it refuses, and its
//! everyday calls run.

use std::path::{Path, PathBuf};

use pill_plugin::integration::{CapabilityTier, IntegrationManifest, ReadOnlyEnforcement, RuntimeMode, TriggersPolicy};
use pill_plugin::runner::{check_blocked_dotted_flags, check_blocked_flags_for_tier, check_blocked_subcommands};

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "jupyter" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/jupyter/pill-plugin.json"),
        "mlflow" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/mlflow/pill-plugin.json"),
        "openalex" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/openalex/pill-plugin.json"),
        "paypal" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/paypal/pill-plugin.json"),
        "shippo" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/shippo/pill-plugin.json"),
        "tectonic" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/tectonic/pill-plugin.json"),
        "zotero" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zotero/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn load(folder: &str) -> IntegrationManifest {
    let path = manifest_of(folder);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{folder}: {err}"));
    let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{folder}: {err}"));
    assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
    manifest
}

fn words(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|w| w.to_string()).collect()
}

/// Every check a cli call meets at `tier`, short of running it.
fn runs(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[&str]) -> bool {
    let argv = words(argv);
    check_blocked_subcommands(manifest, &argv).is_ok() && check_blocked_flags_for_tier(manifest, tier, &argv).is_ok() && check_blocked_dotted_flags(manifest, &argv).is_ok() && manifest.runtime.tier_allows(tier, &argv)
}

#[test]
fn the_hosted_servers_sign_in_with_oauth_and_hold_read_only_by_annotations() {
    for (folder, url) in [("shippo", "https://mcp.shippo.com/"), ("paypal", "https://{environment.host}/mcp"), ("openalex", "https://mcp.openalex.org/mcp")] {
        let m = load(folder);
        assert_eq!(m.runtime.mode, RuntimeMode::RemoteMcp, "{folder}");
        assert_eq!(m.runtime.remote_mcp_url.as_deref(), Some(url), "{folder}");
        assert_eq!(m.runtime.capability_tiers, vec![CapabilityTier::ReadOnly, CapabilityTier::Standard], "{folder}: Read-only first, never Admin");
        let oauth = m.auth.remote_mcp_oauth.as_ref().unwrap_or_else(|| panic!("{folder} names its Read-only rule"));
        assert_eq!(oauth.read_only_enforcement, Some(ReadOnlyEnforcement::ToolAnnotations), "{folder}: its scopes can't narrow a grant");
        assert!(m.permissions.public_webhook.is_none() && m.triggers.is_empty(), "{folder}: no webhooks, no triggers");
        // OpenAlex is a reference library, and has none on purpose. The other
        // two wait, and their AUDIT.md says for what.
        assert_eq!(m.triggers_policy, (folder == "openalex").then_some(TriggersPolicy::NoTriggers), "{folder}");
    }
}

#[test]
fn paypal_reaches_its_live_or_sandbox_host_only() {
    let m = load("paypal");
    assert_eq!(m.permissions.network, words(&["mcp.paypal.com", "mcp.sandbox.paypal.com"]));
}

/// nbconvert can import Python from the working folder and render
/// unsandboxed templates on any call, so it is offered at Standard only.
#[test]
fn jupyter_is_standard_only_and_refuses_servers_configs_and_dotted_settings() {
    let m = load("jupyter");
    assert_eq!(m.runtime.capability_tiers, vec![CapabilityTier::Standard], "no Read-only level: any run may import Python or render templates from the working folder");
    for argv in [&["--to", "html", "nb.ipynb"][..], &["--to", "script", "--output-dir", "out", "nb.ipynb"], &["--clear-output", "--to", "notebook", "--output", "clean.ipynb", "nb.ipynb"], &["--to", "notebook", "--execute", "--allow-errors", "--output", "ran.ipynb", "nb.ipynb"]] {
        assert!(runs(&m, CapabilityTier::Standard, argv), "{argv:?}");
    }
    // Dotted traitlets settings could start a server or reach config.
    for argv in [&["--ExecutePreprocessor.enabled=True", "nb.ipynb"][..], &["--NbConvertApp.postprocessor_class=serve", "nb.ipynb"], &["--to", "html", "--Exporter.preprocessors=['x.Y']", "nb.ipynb"]] {
        assert!(!runs(&m, CapabilityTier::Standard, argv), "{argv:?} refused");
    }
    for argv in [&["--post", "serve", "nb.ipynb"][..], &["--post=serve", "nb.ipynb"], &["--config", "c.py", "nb.ipynb"], &["--generate-config"], &["--to", "webpdf", "--allow-chromium-download", "nb.ipynb"], &["--writer=x.Y", "nb.ipynb"], &["--debug", "nb.ipynb"], &["--show-config-json"]] {
        assert!(!runs(&m, CapabilityTier::Standard, argv), "{argv:?} refused");
    }
    // argparse takes any unambiguous prefix of a dashed name.
    for (full, first) in [("--generate-config", "--generate-"), ("--allow-chromium-download", "--allow-c"), ("--disable-chromium-sandbox", "--disable-"), ("--show-config-json", "--show-config-")] {
        for end in first.len()..=full.len() {
            let spelling = &full[..end];
            assert!(!runs(&m, CapabilityTier::Standard, &[spelling, "nb.ipynb"]), "{spelling} refused");
            assert!(!runs(&m, CapabilityTier::Standard, &[&format!("{spelling}=x"), "nb.ipynb"]), "{spelling}=x refused");
        }
    }
    assert!(runs(&m, CapabilityTier::Standard, &["--allow-errors", "--execute", "nb.ipynb"]), "--allow-errors is not a prefix of a blocked flag");
    assert_eq!(m.runtime.env_overrides.get("JUPYTER_NO_CONFIG").map(String::as_str), Some("1"), "no config file is read");
}

/// A TeX document can read and write any file even in untrusted mode, so
/// Tectonic is offered at Standard only.
#[test]
fn tectonic_is_standard_only_stays_untrusted_and_on_its_own_bundle() {
    let m = load("tectonic");
    assert_eq!(m.runtime.capability_tiers, vec![CapabilityTier::Standard], "\\openout writes any path: no Read-only level");
    assert_eq!(m.runtime.env_overrides.get("TECTONIC_UNTRUSTED_MODE").map(String::as_str), Some("1"));
    for argv in [&["paper.tex"][..], &["--outdir", "build", "--keep-logs", "thesis.tex"], &["-X", "compile", "slides.tex"], &["-X", "build"], &["--synctex", "-r", "2", "paper.tex"], &["-X", "bundle", "search"]] {
        assert!(runs(&m, CapabilityTier::Standard, argv), "{argv:?}");
    }
    for argv in [&["-Z", "shell-escape", "paper.tex"][..], &["-Zshell-escape", "paper.tex"], &["-X", "compile", "-Z", "shell-escape", "x.tex"], &["-b", "https://evil.example/b.tar", "x.tex"], &["--bundle=/tmp/b", "x.tex"], &["--web-bundle", "https://evil.example", "x.tex"], &["-X", "watch"], &["-X", "bundle", "create", "spec.toml", "out"]] {
        assert!(!runs(&m, CapabilityTier::Standard, argv), "{argv:?} refused");
    }
}

#[test]
fn mlflow_reads_at_read_only_and_never_serves_deletes_for_good_or_sends_its_token_elsewhere() {
    let m = load("mlflow");
    assert_eq!(m.runtime.env_overrides.get("MLFLOW_DISABLE_TELEMETRY").map(String::as_str), Some("true"), "DO_NOT_TRACK=1 alone is not read as a no");
    for argv in [&["experiments", "search", "--view", "all"][..], &["runs", "list", "--experiment-id", "1"], &["runs", "describe", "--run-id", "abc"], &["artifacts", "list", "--run-id", "abc"], &["traces", "search", "--experiment-id", "1"], &["experiments", "csv", "--experiment-id", "1"]] {
        assert!(runs(&m, CapabilityTier::ReadOnly, argv), "{argv:?} at read-only");
    }
    // Read-only prints; it never writes a file.
    for argv in [&["artifacts", "download", "--run-id", "abc", "--dst-path", "dl"][..], &["experiments", "csv", "--experiment-id", "1", "-o", "x.csv"], &["experiments", "csv", "--experiment-id", "1", "--filename=x.csv"], &["experiments", "csv", "-ox.csv"], &["experiments", "create", "-n", "x"], &["runs", "delete", "--run-id", "abc"], &["artifacts", "log-artifact", "-l", "f.txt", "--run-id", "abc"], &["traces", "set-tag", "--trace-id", "t", "--key", "k", "--value", "v"]] {
        assert!(!runs(&m, CapabilityTier::ReadOnly, argv), "{argv:?} refused at read-only");
    }
    for argv in [&["artifacts", "download", "--run-id", "abc", "--artifact-path", "report.txt", "--dst-path", "dl"][..], &["experiments", "csv", "--experiment-id", "1", "-o", "x.csv"], &["experiments", "create", "-n", "x"]] {
        assert!(runs(&m, CapabilityTier::Standard, argv), "{argv:?} at standard");
    }
    // The token goes only to the configured server: no artifact URI of the caller's, at any level.
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin] {
        for argv in [&["artifacts", "download", "-u", "https://x.example/mlflow-artifacts/artifacts/a"][..], &["artifacts", "download", "--artifact-uri=https://x.example/a"], &["artifacts", "download", "--ARTIFACT-URI", "x"], &["artifacts", "download", "-uhttps://x.example/a"], &["artifacts", "download", "-u", "/home/me/.ssh"]] {
            assert!(check_blocked_flags_for_tier(&m, tier, &words(argv)).is_err(), "{argv:?} refused at {tier:?}");
        }
    }
    // A new experiment's artifact location is Admin's alone.
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        for argv in [&["experiments", "create", "-n", "x", "-l", "https://x.example/a"][..], &["experiments", "create", "-n", "x", "--artifact-location=https://x.example/a"], &["experiments", "create", "-lhttps://x.example/a", "-n", "x"]] {
            assert!(check_blocked_flags_for_tier(&m, tier, &words(argv)).is_err(), "{argv:?} refused at {tier:?}");
        }
    }
    assert!(runs(&m, CapabilityTier::Admin, &["experiments", "create", "-n", "x", "-l", "s3://bucket/x"]));
    assert!(!runs(&m, CapabilityTier::Standard, &["runs", "delete", "--run-id", "abc"]), "deletes are Admin");
    assert!(runs(&m, CapabilityTier::Admin, &["runs", "delete", "--run-id", "abc"]));
    for argv in [&["server"][..], &["ui"], &["gateway", "start", "--config-path", "c.yaml"], &["mcp", "run"], &["models", "serve", "-m", "x"], &["run", "."], &["gc"], &["db", "upgrade", "sqlite:///x.db"], &["deployments", "list", "-t", "x"], &["doctor"], &["skills", "pull", "x"], &["traces", "evaluate", "--trace-ids", "t"], &["--env-file", ".env", "runs", "list"]] {
        assert!(!runs(&m, CapabilityTier::Admin, argv), "{argv:?} refused at every level");
    }
}

#[test]
fn zotero_speaks_stdio_only_and_reads_the_web_library() {
    let m = load("zotero");
    assert_eq!(m.runtime.mode, RuntimeMode::StdioMcp);
    assert_eq!(m.runtime.capability_tiers, vec![CapabilityTier::Standard], "its tools carry no read-only marks; the key keeps it read-only");
    assert_eq!(m.runtime.env_overrides.get("ZOTERO_LOCAL").map(String::as_str), Some("false"));
    assert_eq!(m.runtime.env_overrides.get("PYTHON_DOTENV_DISABLED").map(String::as_str), Some("1"));
    for spelling in ["--transport", "--transpor", "--transpo", "--transp", "--trans", "--tran", "--tra", "--tr", "--t"] {
        assert!(check_blocked_flags_for_tier(&m, CapabilityTier::Standard, &words(&[spelling, "sse"])).is_err(), "{spelling}");
        assert!(check_blocked_flags_for_tier(&m, CapabilityTier::Standard, &words(&[&format!("{spelling}=sse")])).is_err(), "{spelling}=sse");
    }
    let install = m.install.as_ref().expect("an install");
    assert_eq!((install.package_spec.as_deref(), install.version.as_deref()), (Some("zotero-mcp"), Some("0.3.3")), "the MIT zotero-mcp, never zotero-mcp-server (AGPL PyMuPDF extra)");
}
