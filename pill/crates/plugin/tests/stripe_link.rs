//! The Stripe Link agent wallet built-in (`plugins/integrations/stripe-link`,
//! `itm_01M9WAGVEY5QRFPZ3D62WAHENR`, Step 0 spec `waves/active` #14826),
//! read as shipped: the validator accepts it; inbound listeners, agent
//! config writers, self-approval and a second auth file are refused at
//! every level; the three levels allow what the spec gives them and no
//! more (read-only retrieves a spend request's status, never its card:
//! `--include` is blocked at that level alone); each profile keeps its Link
//! session in a file of its own (`profiles.file_envs`); a sign-in is proved
//! by `auth status` saying `authenticated: true`, never by its exit code
//! alone; the owner signs a profile out with `auth logout`; and card numbers
//! and codes are scrubbed from every run's output
//! (`itm_01M9WFBJET4S81Z8PMY4NYWDV1`, spec `waves/active` #17560).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{CapabilityTier, IntegrationManifest};
use pill_plugin::runner::{check_blocked_flags, check_blocked_flags_for_tier, check_blocked_subcommands, resolve_profile_env, ProfileId, RunnerError};
use pill_proto::integrations_exec::{expect_json_matches, redact_output, RedactionPreset, CARD_REDACTED};

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/stripe-link")
}

fn manifest() -> IntegrationManifest {
    let text = std::fs::read_to_string(folder().join("pill-plugin.json")).unwrap();
    IntegrationManifest::from_json(&text).unwrap()
}

fn words(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|w| w.to_string()).collect()
}

/// Refused by either blocked list, as the runner checks a caller's words.
fn refused(m: &IntegrationManifest, argv: &[&str]) -> bool {
    let argv = words(argv);
    check_blocked_subcommands(m, &argv).is_err() || check_blocked_flags(m, &argv).is_err()
}

#[test]
fn the_manifest_validates_with_its_icon() {
    let m = manifest();
    assert_eq!(m.check(Some(&folder()), true), Ok(()));
    assert_eq!(m.id, "dev.pill.stripe-link");
    assert!(folder().join("AUDIT.md").is_file());
}

#[test]
fn it_installs_the_pinned_standalone_binary_never_the_npm_package() {
    let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(folder().join("pill-plugin.json")).unwrap()).unwrap();
    let install = &raw["install"];
    assert_eq!(install["strategy"], "github_release", "the npm package's postinstall runs `npx --yes skills add stripe/link-cli -g -y`");
    assert_eq!(install["version"], "1.7.1");
    assert_eq!(install["no_auto_update"], true);
    let urls = install["download_urls"].as_object().unwrap();
    let sums = install["sha256"].as_object().unwrap();
    assert_eq!(urls.keys().collect::<Vec<_>>(), sums.keys().collect::<Vec<_>>());
    for (target, url) in urls {
        let url = url.as_str().unwrap();
        assert!(url.starts_with("https://github.com/stripe/link-cli/releases/download/%40stripe/link-cli%401.7.1/link-cli-"), "{target}: {url}");
        let sum = sums[target].as_str().unwrap();
        assert!(sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "{target}: {sum}");
    }
    // Stripe ships no Intel macOS build of 1.7.1.
    assert!(!urls.contains_key("darwin_x86_64"));
}

#[test]
fn listeners_agent_config_writers_and_session_changes_are_blocked() {
    let m = manifest();
    for argv in [
        &["serve"][..],
        &["serve", "--host", "0.0.0.0", "--port", "54321"],
        &["--format", "json", "serve"],
        &["mcp", "add"],
        &["mcp", "doctor"],
        &["skills", "add"],
        &["skill", "add"],
        &["identity", "attestations", "request", "--count", "1"],
        &["identity", "credentials", "issue"],
        &["demo"],
        &["onboard"],
        &["test-helpers"],
        &["auth", "login", "--client-name", "x"],
        &["auth", "logout"],
        &["auth", "upgrade", "--scope", "payment_methods.agentic"],
        &["payment-methods", "add"],
        &["spend-request", "simulate", "--list-scenarios"],
    ] {
        assert!(refused(&m, argv), "{argv:?} is refused");
    }
}

#[test]
fn flags_that_move_the_session_leak_tokens_or_approve_are_blocked_everywhere() {
    let m = manifest();
    for argv in [
        // A second auth file: link-cli reads `--auth` from anywhere in argv.
        &["--auth", "/tmp/other.json", "payment-methods", "list"][..],
        &["payment-methods", "list", "--auth", "/tmp/other.json"],
        &["spend-request", "create", "--context", "--auth", "/tmp/other.json"],
        &["payment-methods", "list", "--AUTH=/tmp/other.json"],
        // Request and response logging, headers included.
        &["payment-methods", "list", "--verbose"],
        // The stdio MCP server and the self-updater.
        &["--mcp"],
        &["--update"],
        // incur's hidden internal flags, beside its updater.
        &["--incur-update-check"],
        &["payment-methods", "list", "--incur-update-check"],
        &["--incur-binary-apply"],
        // An agent never approves its own spend.
        &["spend-request", "create", "--approve", "--amount", "100"],
        &["spend-request", "update", "lsrq_1", "--approve"],
        &["mpp", "pay", "https://api.example.com/paid", "--approve"],
        &["spend-request", "create", "--use-approval-policy"],
        &["spend-request", "create", "--approval-detail", "{\"approval_method\":\"click\"}"],
        // incur reads camelCase spellings too (`--useApprovalPolicy` parsed
        // in the 1.7.1 binary; abbreviations such as `--appr` are refused).
        &["spend-request", "create", "--useApprovalPolicy"],
        &["mpp", "pay", "https://api.example.com/paid", "--useApprovalPolicy=true"],
        &["spend-request", "create", "--approvalDetail", "{}"],
        &["spend-request", "create", "--completionCallbackUrl", "https://hook.example.com/x"],
        // No callback into anything: pill opens no inbound endpoint.
        &["spend-request", "create", "--completion-callback-url", "https://hook.example.com/x", "--nonce", "n"],
        &["spend-request", "create", "--completion-callback-url=https://hook.example.com/x"],
        // incur's output slicing and envelope: a card number split across
        // calls, or escaped past the redaction (Review 1 P2-1).
        &["spend-request", "retrieve", "lsrq_1", "--include", "card", "--token-offset", "40"],
        &["spend-request", "retrieve", "lsrq_1", "--token-limit=20"],
        &["payment-methods", "list", "--full-output"],
    ] {
        assert!(matches!(check_blocked_flags(&m, &words(argv)), Err(RunnerError::BlockedFlag { .. })), "{argv:?} is refused");
    }
}

#[test]
fn everyday_calls_and_neighbouring_flags_pass() {
    let m = manifest();
    for argv in [
        &["payment-methods", "list", "--format", "json"][..],
        &["spend-request", "create", "--payment-method-id", "csmrpd_1", "--merchant-name", "Example Shop", "--merchant-url", "https://shop.example.com", "--amount", "2500", "--format", "json"],
        &["spend-request", "retrieve", "lsrq_1", "--include", "card", "--output-file", "card.json", "--format", "json"],
        &["spend-request", "retrieve", "lsrq_1", "--interval", "5", "--max-attempts", "60", "--format", "json"],
        // `--approved-challenge` is mpp pay's own, not `--approve`.
        &["mpp", "pay", "https://api.example.com/paid", "--spend-request-id", "lsrq_1", "--approved-challenge", "Payment x", "--format", "json"],
        &["payment-methods", "update", "csmrpd_1", "--nickname", "Travel", "--is-default", "true"],
        &["auth", "status", "--format", "json"],
        &["ucp", "checkout", "complete", "chk_1", "--business", "shop.example.com", "--spend-request-id", "lsrq_1"],
    ] {
        assert!(!refused(&m, argv), "{argv:?} passes the blocked lists");
    }
}

#[test]
fn the_levels_allow_what_the_spec_gives_them() {
    let m = manifest();
    let allows = |tier, argv: &[&str]| m.runtime.tier_allows(tier, &words(argv));
    use CapabilityTier::{Admin, ReadOnly, Standard};

    let reads: &[&[&str]] = &[
        &["auth", "status", "--format", "json"],
        &["user-info", "retrieve"],
        &["payment-methods", "list"],
        &["payment-methods", "retrieve", "csmrpd_1"],
        &["shipping-address", "list"],
        &["spend-request", "list", "--include-history"],
        // Its status, at read-only too; its card is `--include`'s, which
        // read-only may not pass (`a_card_is_never_one_read_only_call_away`).
        &["spend-request", "retrieve", "lsrq_1"],
        &["spend-request", "retrieve", "lsrq_1", "--interval", "5", "--timeout", "100", "--format", "json"],
        &["sources", "list"],
        &["transactions", "list"],
        &["balances", "list"],
        &["insights", "list"],
        &["mpp", "decode", "--challenge", "x"],
    ];
    for argv in reads {
        for tier in [ReadOnly, Standard, Admin] {
            assert!(allows(tier, argv), "{tier:?} runs {argv:?}");
        }
    }

    // Spending is standard's.
    let spends: &[&[&str]] = &[
        &["spend-request", "create", "--amount", "100"],
        &["spend-request", "update", "lsrq_1"],
        &["spend-request", "request-approval", "lsrq_1"],
        &["spend-request", "cancel", "lsrq_1"],
        &["mpp", "pay", "https://api.example.com/paid"],
        &["ucp", "checkout", "create"],
        &["ucp", "checkout", "complete", "chk_1"],
        &["report", "--domain", "shop.example.com", "--outcome", "success"],
    ];
    for argv in spends {
        assert!(!allows(ReadOnly, argv), "read-only never runs {argv:?}");
        assert!(allows(Standard, argv), "standard runs {argv:?}");
        assert!(allows(Admin, argv), "admin runs {argv:?}");
    }

    // Renaming a card or changing the wallet's default is admin's.
    let manage: &[&str] = &["payment-methods", "update", "csmrpd_1", "--is-default", "true"];
    assert!(!allows(ReadOnly, manage) && !allows(Standard, manage) && allows(Admin, manage));

    // Anything no level lists is refused at every level.
    for argv in [&["completions", "bash"][..], &["payment-methods", "delete", "csmrpd_1"], &["--format", "json", "payment-methods", "list"]] {
        for tier in [ReadOnly, Standard, Admin] {
            assert!(!allows(tier, argv), "{tier:?} refuses {argv:?}");
        }
    }
}

/// Gap 1 closed: read-only retrieves a spend request's status, and
/// `--include` (its card) is blocked at read-only alone, in every spelling;
/// standard and admin pass it.
#[test]
fn a_card_is_never_one_read_only_call_away() {
    let m = manifest();
    let rule = m.runtime.blocked_flags.iter().find(|rule| rule.flag == "--include").expect("--include is blocked somewhere");
    assert_eq!((rule.subcommand.clone(), rule.tier), (Some(words(&["spend-request", "retrieve"])), Some(ReadOnly)));
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let status = words(&["spend-request", "retrieve", "lsrq_1", "--format", "json"]);
    for tier in [ReadOnly, Standard, Admin] {
        assert!(m.runtime.tier_allows(tier, &status) && check_blocked_flags_for_tier(&m, tier, &status).is_ok(), "{tier:?} reads a request's status");
    }
    for argv in [
        &["spend-request", "retrieve", "lsrq_1", "--include", "card"][..],
        &["spend-request", "retrieve", "lsrq_1", "--include=card", "--output-file", "/tmp/x/card.json"],
        &["spend-request", "retrieve", "lsrq_1", "--INCLUDE", "card"],
        &["spend-request", "retrieve", "--include", "card", "lsrq_1"],
        &["--format=json", "spend-request", "retrieve", "lsrq_1", "--", "--include", "card"],
    ] {
        let argv = words(argv);
        assert!(matches!(check_blocked_flags_for_tier(&m, ReadOnly, &argv), Err(RunnerError::BlockedFlag { .. })), "read-only never passes {argv:?}");
        for tier in [Standard, Admin] {
            assert!(check_blocked_flags_for_tier(&m, tier, &argv).is_ok(), "{tier:?} passes {argv:?}");
        }
        // The level-free reading (arg_bindings, the agents' everyday lists) holds only what every level holds.
        assert!(check_blocked_flags(&m, &argv).is_ok(), "{argv:?}");
    }
    // Only under retrieve: another subcommand's `--include` is its own.
    assert!(check_blocked_flags_for_tier(&m, ReadOnly, &words(&["spend-request", "list", "--include-history"])).is_ok());
    // Every flag of every level still holds at read-only.
    assert!(matches!(check_blocked_flags_for_tier(&m, ReadOnly, &words(&["spend-request", "retrieve", "lsrq_1", "--auth", "/tmp/x"])), Err(RunnerError::BlockedFlag { .. })));
    assert!(matches!(check_blocked_flags_for_tier(&m, Admin, &words(&["spend-request", "create", "--approve"])), Err(RunnerError::BlockedFlag { .. })));
}

#[test]
fn each_profile_keeps_its_link_session_in_its_own_folder() {
    let m = manifest();
    let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(folder().join("pill-plugin.json")).unwrap()).unwrap();
    assert!(raw["profiles"].get("extra_dir_envs").is_none(), "the session is a file, said as one (gap 3)");
    assert_eq!(raw["profiles"]["file_envs"], serde_json::json!({ "LINK_AUTH_FILE": "link-cli/session.json" }));
    // Worked out only: nothing is written.
    let root = Path::new("/srv/pill/profiles");
    let resolve = |name: &str| resolve_profile_env(&m, root, &ProfileId::parse(name).unwrap(), &BTreeMap::new()).unwrap();
    let (personal, work) = (resolve("personal"), resolve("work"));
    for (resolved, name) in [(&personal, "personal"), (&work, "work")] {
        let auth = PathBuf::from(&resolved.env["LINK_AUTH_FILE"]);
        // link-cli 1.7.1 (`src/auth/storage.ts`) keeps a path ending in
        // `.json` as it is: the session file the profile has always had.
        assert_eq!(auth, root.join("dev.pill.stripe-link").join(name).join("link-cli/session.json"));
        assert!(auth.starts_with(&resolved.profile_dir));
        // Its private `link-cli` folder is made before the run; the file
        // itself never is (no empty session, no folder where it goes).
        assert!(resolved.dirs.contains(&auth.parent().unwrap().to_path_buf()), "{:?}", resolved.dirs);
        assert!(!resolved.dirs.contains(&auth), "{:?}", resolved.dirs);
        assert!(!resolved.dirs.iter().any(|dir| dir.ends_with("link-cli/session")), "no folder named for the old variable: {:?}", resolved.dirs);
        assert_eq!(resolved.env["NO_UPDATE_NOTIFIER"], "1");
        // `HOME` is never the manifest's to move.
        assert!(!resolved.env.contains_key("HOME"));
        assert!(!resolved.env.keys().any(|k| ["LINK_API_BASE_URL", "LINK_AUTH_BASE_URL", "LINK_HTTP_PROXY", "LINK_ACCESS_TOKEN"].contains(&k.as_str())), "{:?}", resolved.env.keys());
    }
    assert_ne!(personal.env["LINK_AUTH_FILE"], work.env["LINK_AUTH_FILE"]);
}

#[test]
fn every_way_in_is_a_streaming_device_code_sign_in_named_pill() {
    let m = manifest();
    let ways = m.auth.ways();
    assert_eq!(ways.iter().map(|w| w.provider.unwrap()).collect::<Vec<_>>(), ["payments", "payments_insights", "insights"]);
    for way in &ways {
        assert_eq!(way.flow.as_str(), "device_code");
        assert_eq!(&way.login_args[..4], &words(&["auth", "login", "--client-name", "Pill"])[..]);
        // The login streams: it prints the phrase, then polls every 2 s for
        // up to 150 tries (5 minutes) until the member approves, while the
        // owner step shows its output as it comes. Only `jsonl` prints each
        // yield as it comes: link-cli 1.7.1 under `--format json` collects
        // every yield into one array printed when polling ends (boat.dev
        // `job_01MA4CVQ2FQFD6TMMKFZGJ9J33`: `json` at 5.06 s, `jsonl` at
        // 0.59 s, with `--interval 2 --max-attempts 3`).
        assert!(way.login_args.ends_with(&words(&["--interval", "2", "--max-attempts", "150", "--format", "jsonl"])), "{:?}", way.login_args);
        // `auth status`'s exit is no proof of a sign-in: in link-cli 1.7.1 it
        // exits 0 with `"authenticated": false` when signed out or still
        // pending, under every `--interval`/`--max-attempts`/`--timeout`
        // combination (boat.dev `job_01M9WFEDZ52TMYEA8QRSV49SD3`). Before setup
        // offers this sign-in, the probe requires `authenticated == true` in
        // its JSON (`test_json_match`, `itm_01M9WFBJET4S81Z8PMY4NYWDV1`).
        assert_eq!(way.test_args, &words(&["auth", "status", "--format", "json"])[..]);
        // `auth status --format json` prints a list of one status
        // (`[{"authenticated": false, "credentials_path": ...}]`, boat.dev
        // `job_01M9YJB2HFY0QJANGMF6JQVFHH`): its first item's field.
        assert_eq!(way.test_json_match, &BTreeMap::from([("0.authenticated".to_owned(), serde_json::json!(true))]));
        // The owner's sign-out, so another account or other access starts
        // clean (gap 4); never an agent's.
        assert_eq!(way.logout_args, &words(&["auth", "logout", "--format", "json"])[..]);
        assert!(refused(&m, &["auth", "logout", "--format", "json"]), "agents never sign a profile out");
    }
    assert!(ways[0].login_args.iter().any(|w| w == "--no-financial-insights"));
    assert!(ways[2].login_args.iter().any(|w| w == "--no-agentic-payments"));
}

#[test]
fn it_declares_only_links_own_hosts() {
    // The release binary stubs `update-notifier` out (`tsup.sea.config.ts`),
    // and a raw `connect(` trace showed no npm registry traffic
    // (`job_01M9WFEDZ52TMYEA8QRSV49SD3`): nothing but Link is declared.
    let m = manifest();
    assert_eq!(m.permissions.network, ["api.link.com", "login.link.com", "app.link.com"]);
}

#[test]
fn the_hints_keep_card_numbers_out_of_the_conversation_and_runs_under_the_limit() {
    let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(folder().join("pill-plugin.json")).unwrap()).unwrap();
    let hints = &raw["agent_hints"];
    let notes: Vec<&str> = hints["safety_notes"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    let examples: Vec<&str> = hints["quick_examples"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    // Local: a private folder of the caller's own, an absolute path, used by
    // command substitution and removed; never a bare name, which would land
    // in the run's ephemeral working folder (`runs/<id>`) and be deleted with
    // it when the run ends, before the caller could use it.
    let card = notes.iter().find(|n| n.contains("--include card --output-file")).expect("a card note");
    for needle in ["mktemp -d", "$(jq -r .card.number", "rm -rf", "never read"] {
        assert!(card.contains(needle), "{needle:?} in {card:?}");
    }
    for example in examples.iter().filter(|e| e.contains("--output-file")) {
        let path = example.split("--output-file ").nth(1).unwrap().split(' ').next().unwrap();
        assert!(path.starts_with('/'), "an absolute output path: {example}");
    }
    // What a call did to its request is read from its JSON alone.
    for call in ["create", "update", "request-approval", "retrieve", "cancel"] {
        let lead = format!("link-cli spend-request {call} ");
        let shown: Vec<_> = examples.iter().filter(|e| e.starts_with(&lead)).collect();
        assert!(!shown.is_empty() && shown.iter().all(|e| e.ends_with(" --format json")), "{call}: {shown:?}");
    }
    // Proxied: the run's folder is deleted when it ends, so no card checkout there yet.
    assert!(notes.iter().any(|n| n.contains("another machine or a sandbox") && n.contains("not supported")), "{notes:?}");
    // Polling for approval ends inside a run's 120-second default.
    for example in examples.iter().filter(|e| e.contains("--interval")) {
        assert!(example.contains("--timeout 100") || example.contains("--max-attempts"), "{example}");
    }
}

/// `auth status` exits 0 signed out and while a sign-in waits: the probe's
/// JSON check is what passes it, and only on `authenticated: true`.
#[test]
fn a_sign_in_is_proved_by_what_auth_status_says() {
    let m = manifest();
    for way in m.auth.ways() {
        let expect = way.test_json_match;
        assert!(expect_json_matches("[\n  {\n    \"authenticated\": true,\n    \"credentials_path\": \"/p/link-cli/session.json\"\n  }\n]\n", expect).is_ok());
        for said in [
            // As the 1.7.1 binary prints it signed out (`job_01M9YJB2HFY0QJANGMF6JQVFHH`).
            "[\n  {\n    \"authenticated\": false,\n    \"credentials_path\": \"/tmp/p/link-cli/session.json\"\n  }\n]\n",
            r#"[{"authenticated":false,"pending":true,"verification_url":"https://app.link.com/device/setup","phrase":"apple-banana-cherry"}]"#,
            r#"[{"authenticated":"true"}]"#,
            r#"{"authenticated":true}"#,
            "[]",
            "Not signed in",
            "",
        ] {
            let why = expect_json_matches(said, expect).unwrap_err();
            assert!(!why.contains("apple-banana"), "{why}");
        }
    }
}

/// Gap 2 closed: whatever a run prints, a card's number and code are
/// scrubbed before it leaves the machine; its brand, last4, expiry, amount
/// and ids are kept.
#[test]
fn card_numbers_and_codes_never_leave_a_run() {
    let m = manifest();
    let redaction = m.runtime.output_redaction.as_ref().expect("output_redaction");
    assert_eq!(redaction.presets, [RedactionPreset::PaymentCard]);
    assert!(redaction.patterns.is_empty());
    let printed = r#"{"id":"lsrq_1RaBcD","status":"approved","amount":2500,"currency":"usd","created":1797394034392,"card":{"brand":"visa","last4":"4242","exp_month":12,"exp_year":2028,"number":"4242424242424242","cvc":"123","billing_address":{"postal_code":"94107"}}}"#;
    let out = redact_output(printed, &redaction.presets, false, false);
    let read: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((read["card"]["number"].as_str(), read["card"]["cvc"].as_str()), (Some(CARD_REDACTED), Some(CARD_REDACTED)));
    assert_eq!((read["card"]["last4"].as_str(), read["card"]["exp_year"].as_u64(), read["amount"].as_u64(), read["id"].as_str()), (Some("4242"), Some(2028), Some(2500), Some("lsrq_1RaBcD")));
    assert!(!out.contains("4242424242424242") && !out.contains("\"123\""), "{out}");
}

/// Review 1 Minors 4 and 5: a seed file never lands at, over or under a
/// `file_envs` file, and output redaction is a program's alone (a stdio MCP
/// server's tool calls are not scrubbed by it).
#[test]
fn a_seed_never_takes_a_file_envs_file_and_redaction_is_a_programs_alone() {
    let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(folder().join("pill-plugin.json")).unwrap()).unwrap();
    let with_seed = |path: &str| {
        let mut m = raw.clone();
        m["profiles"]["seed_files"] = serde_json::json!([{ "path": path, "content": "{}" }]);
        IntegrationManifest::from_value(m).unwrap().check(Some(&folder()), true)
    };
    for path in ["link-cli/session.json", "LINK-CLI/Session.json", "link-cli", "link-cli/session.json/x"] {
        let wrong = with_seed(path).unwrap_err();
        assert!(wrong.iter().any(|why| why.contains("file_envs")), "{path}: {wrong:?}");
    }
    assert_eq!(with_seed("link-cli/other.json"), Ok(()));
    let mut stdio = raw.clone();
    stdio["runtime"]["mode"] = serde_json::json!("stdio_mcp");
    stdio["tier"] = serde_json::json!("open_source_mcp");
    let wrong = IntegrationManifest::from_value(stdio).unwrap().check(Some(&folder()), true).unwrap_err();
    assert!(wrong.iter().any(|why| why.contains("output_redaction") && why.contains("stdio_mcp")), "{wrong:?}");
}
