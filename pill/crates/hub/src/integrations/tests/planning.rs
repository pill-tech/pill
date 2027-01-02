//! What a run, a probe and a setup step are planned as, and what is refused before it is sent.

use super::*;

/// `runtime.tier_runtime` (`itm_01M9QGEQP5P0TT8NQ9RTFZW91Q`): a level's
/// own switch rides on an agent's run at that level (and, unknown, at
/// the lowest offered), never on the owner's setup, and the profile's
/// own flag is no caller's at any level, listed or not.
#[test]
fn a_plan_pins_its_levels_switch_and_keeps_the_profiles_flag() {
    let catalog = bundled();
    for (id, name, value, argv) in [("wacli", "WACLI_READONLY", "1", v(&["--json", "messages", "list"])), ("zizmor", "ZIZMOR_OFFLINE", "true", v(&["--format=json", "."]))] {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id}"));
        let read = plan_run_for_tier(entry, "work", CapabilityTier::ReadOnly, &argv).unwrap();
        assert_eq!(read.env_defaults.get(name).map(String::as_str), Some(value), "{id}");
        assert_eq!(plan_run(entry, "work", &argv).unwrap().env_defaults.get(name).map(String::as_str), Some(value), "{id}: unknown is the lowest");
        for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
            let run = plan_run_for_tier(entry, "work", tier, &argv).unwrap();
            assert!(!run.env_defaults.contains_key(name), "{id} {tier:?}");
        }
        assert!(!plan_setup(entry, "work").unwrap().env_defaults.contains_key(name), "{id}: the owner's setup is no level's");
    }
    // A custom manifest that lists no blocked flag: its profile's flag
    // is still carried to the node as one, at every level.
    let mut raw = catalog.get("wacli").unwrap().raw.read();
    raw["id"] = json!("dev.example.chat");
    raw["built_in"] = json!(false);
    raw["tier"] = json!("custom");
    raw["runtime"]["blocked_flags"] = json!([]);
    let manifest = pill_plugin::integration::IntegrationManifest::from_value(raw).unwrap();
    let mut entry = catalog.get("wacli").unwrap().clone();
    entry.manifest = manifest;
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        let err = plan_run_for_tier(&entry, "work", tier, &v(&["--store", "/home/me/.wacli", "send", "text"])).unwrap_err();
        assert!(err.contains("--store"), "{tier:?}: {err}");
        assert!(entry.blocked_flags_for(Some(tier)).iter().any(|rule| rule.flag == "--store" && rule.subcommand.is_none()), "{tier:?}");
    }
    let run = plan_run_for_tier(&entry, "work", CapabilityTier::Standard, &v(&["messages", "list"])).unwrap();
    assert_eq!(run.prefix_args.first().map(String::as_str), Some("--store"));

    // A flag pinned at read-only: after the profile's own, ahead of the
    // caller's words, read-only alone; never the caller's to repeat.
    let mut pinned = entry.clone();
    pinned.manifest.runtime.tier_runtime = Some(pill_plugin::integration::TierRuntime {
        read_only: Some(pill_plugin::integration::TierPins { args: v(&["--mode=read"]), env: [("CHAT_READONLY".to_owned(), "1".to_owned())].into() }),
        ..Default::default()
    });
    let read = plan_run_for_tier(&pinned, "work", CapabilityTier::ReadOnly, &v(&["messages", "list"])).unwrap();
    assert_eq!(read.prefix_args, v(&["--store", PROFILE_DIR, "--mode=read"]));
    assert_eq!(read.argv, v(&["messages", "list"]));
    assert_eq!(read.env_defaults.get("CHAT_READONLY").map(String::as_str), Some("1"));
    assert!(read.blocked_flags.iter().any(|rule| rule.flag == "--mode" && rule.subcommand.is_none()), "carried to the node");
    let standard = plan_run_for_tier(&pinned, "work", CapabilityTier::Standard, &v(&["messages", "list"])).unwrap();
    assert_eq!(standard.prefix_args, v(&["--store", PROFILE_DIR]));
    assert!(!standard.env_defaults.contains_key("CHAT_READONLY"));
    assert!(plan_run_for_tier(&pinned, "work", CapabilityTier::Standard, &v(&["--mode=write", "send"])).unwrap_err().contains("--mode"), "at every level");
    assert!(plan_setup(&pinned, "work").unwrap().prefix_args == v(&["--store", PROFILE_DIR]), "the owner's setup is no level's");
}

/// A `stdio_mcp` server's levels: the level that pins its own switch has
/// a run of its own with it, the shared run (every other level's) and
/// the owner's sign-in, sign-out and check never do; and each account
/// type's variables reach all of them alike.
#[test]
fn a_stdio_servers_level_and_its_account_type_reach_the_runs_they_should() {
    let catalog = bundled();
    let m365 = catalog.get("microsoft-365").unwrap();
    let row = |provider: &str, fields: Value| -> IntegrationProfileRow {
        let mut row = profile(7, provider);
        row.integration_id = "microsoft-365".into();
        row.provider = Some(provider.to_owned());
        row.fields = serde_json::from_value(fields).unwrap();
        row
    };
    let env = |run: &IntegrationRunSpec, name: &str| run.profile_env.get(name).cloned();
    let app = "11111111-2222-3333-4444-555555555555";
    for (at, tenant, client, org) in [
        (row("personal", json!({})), Some("consumers"), None, None),
        (row("work", json!({})), Some("organizations"), None, Some("true")),
        (row("work", json!({ "tenant_id": "contoso.com", "client_id": app })), Some("contoso.com"), Some(app), Some("true")),
    ] {
        let shared = plan_mcp_run(m365, Some(&at)).unwrap();
        let read = plan_mcp_run_for_tier(m365, Some(&at), Some(CapabilityTier::ReadOnly)).unwrap();
        let standard = plan_mcp_run_for_tier(m365, Some(&at), Some(CapabilityTier::Standard)).unwrap();
        assert_eq!(read.prefix_args, v(&["--read-only"]), "{at:?}");
        assert!(shared.prefix_args.is_empty(), "the shared server is no level's, never the lowest's");
        assert_eq!(standard, shared, "a level that pins nothing runs the shared one");
        assert_eq!(IntegrationRunSpec { prefix_args: Vec::new(), ..read.clone() }, shared, "nothing else differs");
        let login = plan_owner_step_for(m365, Some(&at), OwnerStep::Login).unwrap();
        let logout = plan_owner_step_for(m365, Some(&at), OwnerStep::Logout).unwrap();
        assert_eq!((login.argv.as_slice(), logout.argv.as_slice()), (v(&["--login"]).as_slice(), v(&["--logout"]).as_slice()));
        let IntegrationOp::Probe { run: test, mcp, expect_json, .. } = plan_probe(m365, Some(&at), 5_000).unwrap() else { panic!("a probe") };
        assert_eq!(mcp.unwrap().tool.unwrap().name, "verify-login");
        assert_eq!(expect_json.get("success"), Some(&json!(true)), "signed out answers success: false");
        for run in [&shared, &read, &login, &logout, &test] {
            assert_eq!((env(run, "MS365_MCP_TENANT_ID").as_deref(), env(run, "MS365_MCP_CLIENT_ID").as_deref(), env(run, "MS365_MCP_ORG_MODE").as_deref()), (tenant, client, org), "{run:?}");
            assert_eq!(run.env_defaults.get("MS365_MCP_USE_KEYTAR").map(String::as_str), Some("false"));
            assert!(run.profile_files.contains_key("MS365_MCP_TOKEN_CACHE_PATH") && run.profile_files.contains_key("MS365_MCP_SELECTED_ACCOUNT_PATH") && run.profile_dirs.contains_key("MS365_MCP_LOG_DIR"), "its files are the profile's: {run:?}");
        }
        for run in [&login, &logout, &test] {
            assert!(run.prefix_args.is_empty(), "the owner's setup is no level's: {run:?}");
        }
    }
    // Signed in before a profile is kept: under the way the owner picked.
    let first = plan_owner_step(m365, "default", Some("work"), OwnerStep::Login).unwrap();
    assert_eq!(env(&first, "MS365_MCP_ORG_MODE").as_deref(), Some("true"));

    // A pinned variable goes beside the overrides, and never over one a
    // profile sets.
    let mut pinned = m365.clone();
    let pins = |name: &str| Some(pill_plugin::integration::TierRuntime { read_only: Some(TierPins { env: [(name.to_owned(), "1".to_owned())].into(), ..Default::default() }), ..Default::default() });
    pinned.manifest.runtime.tier_runtime = pins("READ_ONLY");
    let run = plan_mcp_run_for_tier(&pinned, Some(&row("work", json!({}))), Some(CapabilityTier::ReadOnly)).unwrap();
    assert_eq!(run.env_defaults.get("READ_ONLY").map(String::as_str), Some("1"));
    for name in ["MS365_MCP_ORG_MODE", "MS365_MCP_USE_KEYTAR", "LD_PRELOAD"] {
        pinned.manifest.runtime.tier_runtime = pins(name);
        assert!(plan_mcp_run_for_tier(&pinned, Some(&row("work", json!({}))), Some(CapabilityTier::ReadOnly)).is_err(), "{name}");
        assert!(plan_mcp_run(&pinned, Some(&row("work", json!({})))).is_ok(), "{name}: the shared one still runs");
    }
    // A cli is no server, whatever its levels pin.
    assert!(mcp_tier_pins(catalog.get("wacli").unwrap(), CapabilityTier::ReadOnly).is_none());
}

#[test]
fn a_plan_holds_blocked_subcommands_and_forced_opt_outs() {
    let catalog = bundled();
    let github = catalog.get("github").unwrap();
    let run = plan_run(github, "work", &v(&["pr", "list", "--json", "number"])).unwrap();
    assert_eq!(run.program, "gh");
    assert_eq!(run.argv, v(&["pr", "list", "--json", "number"]));
    assert!(!run.env_defaults.contains_key("DO_NOT_TRACK"), "the baseline is the node's to force");
    assert_eq!(run.env_defaults.get("GH_PROMPT_DISABLED").map(String::as_str), Some("1"));
    assert!(plan_run(github, "work", &v(&["auth", "token"])).unwrap_err().contains("blocked"));
    assert!(plan_run(github, "work", &v(&["--repo", "a/b", "extension", "install", "x"])).unwrap_err().contains("blocked"));
    assert!(plan_run(github, "../etc", &v(&["pr", "list"])).is_err());
}

/// A refused subcommand says to put flags after it only when the
/// caller's words start with a flag (one may have hidden it).
#[test]
fn a_blocked_subcommand_hints_at_a_leading_flag() {
    let catalog = bundled();
    let github = catalog.get("github").unwrap();
    let name = github.name();
    let hint = "(a flag ahead of the subcommand may hide it: put flags after the subcommand)";
    let why = plan_run(github, "work", &v(&["--repo", "a/b", "extension", "install", "x"])).unwrap_err();
    assert_eq!(why, format!("`extension install` is blocked for {name} {hint}"));
    let why = plan_run_for_tier(github, "work", CapabilityTier::Standard, &v(&["-R", "a/b", "auth", "token"])).unwrap_err();
    assert!(why.starts_with("`auth token` is blocked for") && why.ends_with(hint), "{why}");
    let why = plan_run(github, "work", &v(&["extension", "install", "x", "--repo", "a/b"])).unwrap_err();
    assert_eq!(why, format!("`extension install` is blocked for {name}"));
    assert!(!plan_run(github, "work", &v(&["auth", "token"])).unwrap_err().contains(hint));
}

/// A refused `--profile` says to pass `profile` to `integration_exec`
/// where Pill keeps an integration's profiles, by either spelling and at
/// every level; one with a single profile, and every other blocked
/// flag, is refused in the words it always was.
#[test]
fn a_blocked_profile_flag_names_the_argument_only_where_there_are_profiles() {
    let catalog = bundled();
    let hint = "; pass `profile` as a top-level argument to `integration_exec` instead";
    for (id, many) in [
        ("aws", true),
        ("alibaba-cloud", true),
        ("proxmox", true),
        ("resend", true),
        ("uber", true),
        ("zendesk", true),
        ("agent-browser", false),
        ("kubectl", false),
    ] {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(entry.manifest.profile_spec().multi_profile, many, "{id}");
        let want = format!("the flag `--profile` is blocked for {}{}", entry.name(), if many { hint } else { "" });
        for argv in [v(&["list", "--profile", "prod"]), v(&["list", "--profile=prod"])] {
            assert_eq!(plan_run(entry, "work", &argv).unwrap_err(), want, "{id}: {argv:?}");
            for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin] {
                assert_eq!(plan_run_for_tier(entry, "work", tier, &argv).unwrap_err(), want, "{id} at {tier:?}: {argv:?}");
            }
        }
        for rule in entry.blocked_flags_for(Some(CapabilityTier::Admin)).iter().filter(|rule| rule.subcommand.is_none() && rule.flag != "--profile") {
            let why = plan_run_for_tier(entry, "work", CapabilityTier::Admin, &v(&["list", &rule.flag])).unwrap_err();
            assert_eq!(why, blocked_flag_reason(rule, entry.name()), "{id}");
        }
    }
    // Another spelling of it (`runtime.normalize_blocked_flags`), and
    // other flags of an integration with profiles.
    let mut entry = catalog.get("aws").unwrap().clone();
    entry.manifest.runtime.normalize_blocked_flags = Some(true);
    entry.manifest.runtime.blocked_flags.extend(["--webhook", "--config"].map(|flag| serde_json::from_value(json!({ "flag": flag })).unwrap()));
    let refused = |argv: &[&str]| plan_run(&entry, "work", &v(argv)).unwrap_err();
    assert_eq!(refused(&["s3", "ls", "--PROFILE=prod"]), format!("the flag `--profile` is blocked for {}{hint}", entry.name()));
    for flag in ["--webhook", "--config"] {
        assert_eq!(refused(&["s3", "ls", flag, "x"]), format!("the flag `{flag}` is blocked for {}", entry.name()));
    }
}

/// `itm_01MA5SQGX3CNSSV42TQMD6WCFC`: a plan carries the manifest's
/// `runtime.working_folder_envs`, and `exec` hands the node the folder
/// the thread may write only on a run on its own machine of an
/// integration that names variables for it: each a sound folder
/// (absolute or `~/`), once, at most
/// [`pill_proto::integrations_exec::WORKING_FOLDERS_MOST`]; a thread
/// with none (a folderless chat) its own in Pill's state.
#[test]
fn working_folders_go_only_to_a_local_run_that_names_variables() {
    let thread = ThreadId::parse("thr_01JD0000000000000000000097").unwrap();
    let own = format!("~/.pill/node/threads/{thread}");
    let mut entry = bundled().get("github").unwrap().clone();
    assert!(plan_run(&entry, "default", &v(&["pr", "list"])).unwrap().working_folder_envs.is_empty(), "none named, none carried");
    entry.manifest.runtime.working_folder_envs = v(&["TOOL_ROOTS"]);
    let mut run = plan_run(&entry, "default", &v(&["pr", "list"])).unwrap();
    assert_eq!(run.working_folder_envs, v(&["TOOL_ROOTS"]));
    assert!(run.working_folders.is_empty(), "the plan names no thread's folder");
    let roots = v(&["/Volumes/Work/Clients", "/home/a/work", "/Volumes/Work/Clients", "relative", "/", "/a/../b", "/a:/b"]);
    assert_eq!(working_folders_for(&run, roots.clone(), &thread), v(&["/Volumes/Work/Clients", "/home/a/work"]), "sound ones, each once");
    assert_eq!(working_folders_for(&run, v(&["~/work"]), &thread), v(&["~/work"]), "a folder under home kept as written: the node finds it");
    assert_eq!(working_folders_for(&run, Vec::new(), &thread), vec![own.clone()], "a folderless chat: its own folder in Pill's state");
    assert_eq!(working_folders_for(&run, v(&["relative", "~"]), &thread), vec![own.clone()], "none sound: its own folder");
    let many: Vec<String> = (0..20).map(|i| format!("/w/{i}")).collect();
    assert_eq!(working_folders_for(&run, many, &thread).len(), pill_proto::integrations_exec::WORKING_FOLDERS_MOST);
    run.proxied = true;
    assert!(working_folders_for(&run, roots.clone(), &thread).is_empty(), "a call from elsewhere is held to its run's own folder");
    assert!(working_folders_for(&run, Vec::new(), &thread).is_empty(), "and never given its caller's own folder either");
    run.proxied = false;
    run.working_folder_envs.clear();
    assert!(working_folders_for(&run, roots, &thread).is_empty(), "no variable, no folder");
    assert!(working_folders_for(&run, Vec::new(), &thread).is_empty(), "no variable, not even its own");
}

/// `runtime.allow_read_only_stdin` (INT-10 N1): an agent's run at
/// read-only (or its level unknown, the lowest) is planned to take no
/// `stdin`, unless its manifest opts in (Betterleaks); a higher level,
/// and the owner's own setup, take it. Refused without a byte of it.
#[test]
fn a_read_only_plan_takes_no_stdin_unless_its_manifest_opts_in() {
    let catalog = bundled();
    let github = catalog.get("github").unwrap();
    assert!(!github.manifest.runtime.allow_read_only_stdin());
    let argv = v(&["api", "graphql", "--input", "-"]);
    let reads = v(&["api", "user"]);
    let read = plan_run_for_tier(github, "work", CapabilityTier::ReadOnly, &reads).unwrap();
    assert!(read.disallow_stdin && read.disallow_input_files, "read-only");
    assert!(plan_run(github, "work", &reads).unwrap().disallow_stdin, "unknown is the lowest");
    assert!(plan_run_for_tier(github, "work", CapabilityTier::ReadOnly, &argv).unwrap_err().contains("--input"), "read-only names no body either");
    for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
        assert!(!plan_run_for_tier(github, "work", tier, &argv).unwrap().disallow_stdin, "{tier:?}");
    }
    assert!(!plan_setup(github, "work").unwrap().disallow_stdin, "the owner's setup is no level's");
    for stdin in [Some("SECRETBODY"), Some("")] {
        let why = stdin_check(github, &read, stdin).unwrap_err();
        assert!(why.contains("takes no `stdin` at read-only") && why.contains("allow_read_only_stdin") && !why.contains("SECRETBODY"), "{why}");
    }
    assert_eq!(stdin_check(github, &read, None), Ok(()));
    let standard = plan_run_for_tier(github, "work", CapabilityTier::Standard, &argv).unwrap();
    assert_eq!(stdin_check(github, &standard, Some("{}")), Ok(()));
    // Betterleaks scans or scrubs what it is piped: read-only takes it.
    let betterleaks = catalog.get("betterleaks").unwrap();
    assert!(betterleaks.manifest.runtime.allow_read_only_stdin());
    let scan = plan_run_for_tier(betterleaks, "default", CapabilityTier::ReadOnly, &v(&["stdin", "--no-banner"])).unwrap();
    assert!(!scan.disallow_stdin);
    assert_eq!(stdin_check(betterleaks, &scan, Some("token=ghp_x")), Ok(()));
    assert!(!plan_run(betterleaks, "default", &v(&["redact"])).unwrap().disallow_stdin);
    // Said with why a call from elsewhere ran at read-only.
    let why = stdin_check_held(github, &read, Some("x"), CapabilityTier::Standard, CapabilityTier::ReadOnly).unwrap_err();
    assert!(why.contains("takes no `stdin`") && why.contains("proxy_max_tier"), "{why}");
}

/// `runtime.deny_stdin` (`itm_01MADT366ZAE6DGBED467BD085`): a CLI that
/// reads stdin as files or commands (ImageMagick's `mvg:-`, Tesseract's
/// image list, Mustang's prompts) is planned to take no `stdin` at any
/// level, the owner's own setup aside; refused without a byte of it,
/// saying so.
#[test]
fn a_cli_that_denies_stdin_takes_none_at_any_level() {
    let catalog = bundled();
    for (id, call) in [("imagemagick", "x"), ("tesseract-ocr", "x"), ("mustang", "--help"), ("ffmpeg", "-version"), ("samtools", "flagstat"), ("qpdf", "--check")] {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
        assert!(entry.manifest.runtime.deny_stdin(), "{id}");
        for tier in entry.offered_tiers() {
            let run = plan_run_for_tier(entry, "default", tier, &v(&[call])).unwrap_or_else(|why| panic!("{id} {tier:?}: {why}"));
            assert!(run.disallow_stdin, "{id} {tier:?}");
            for stdin in [Some("SECRETBODY"), Some("")] {
                let why = stdin_check(entry, &run, stdin).unwrap_err();
                assert!(why.contains("takes no `stdin` at any level") && why.contains("deny_stdin") && !why.contains("SECRETBODY"), "{id}: {why}");
            }
            assert_eq!(stdin_check(entry, &run, None), Ok(()));
            // Refused on its own machine too: never told to run it there.
            let why = stdin_check_held(entry, &run, Some("x"), CapabilityTier::Admin, CapabilityTier::ReadOnly).unwrap_err();
            assert!(why.contains("takes no `stdin` at any level") && !why.contains("proxy_max_tier"), "{id}: {why}");
        }
        assert!(plan_run(entry, "default", &v(&[call])).unwrap().disallow_stdin, "{id}: unknown is the lowest");
        if let Ok(setup) = plan_setup(entry, "default") {
            assert!(!setup.disallow_stdin, "{id}: the owner's setup is no level's");
        }
    }
    // A CLI that leaves it out keeps stdin above read-only.
    let github = catalog.get("github").unwrap();
    assert!(!github.manifest.runtime.deny_stdin());
    assert!(!plan_run_for_tier(github, "work", CapabilityTier::Standard, &v(&["api", "graphql", "--input", "-"])).unwrap().disallow_stdin);
}

/// `#96164` P1-2: a job file names any input and output, so a QPDF call from
/// another machine never reads one from its standard input: not by the
/// device's path, and not by the one address of it a program that takes
/// stdin may be given, now that QPDF takes none.
#[test]
fn a_proxied_qpdf_call_reads_no_job_from_stdin() {
    let catalog = bundled();
    let qpdf = catalog.get("qpdf").unwrap();
    for word in ["--job-json-file=/dev/stdin", "--job-json-file=/dev/fd/0", "--job-json-file=file:///dev/stdin", "--password-file=/dev/stdin", "/dev/stdin"] {
        let run = IntegrationRunSpec { proxied: true, ..plan_run_for_tier(qpdf, "default", CapabilityTier::Standard, &v(&[word])).unwrap() };
        for os in [Some("macos"), Some("linux"), None] {
            assert!(proxied_path_check_for_os(&run, os).is_err(), "{word} {os:?}");
        }
    }
    let run = IntegrationRunSpec { proxied: true, ..plan_run_for_tier(qpdf, "default", CapabilityTier::Standard, &v(&["--check", "in.pdf"])).unwrap() };
    assert_eq!(proxied_path_check_for_os(&run, Some("linux")), Ok(()));
}

/// `#96164` P1-1, P2-2: FFmpeg's plan refuses a `data:` address and the
/// `movie` filter's `format_opts` however they are quoted, `safe=` given to
/// it by place and a `concatf:` list (`itm_01MB6DWZZB9XKX0A8EXA1T39V0`) with
/// them, and sends the node the same names; the word itself is never said.
#[test]
fn an_ffmpeg_plan_refuses_a_quoted_data_address_and_carries_the_names() {
    let catalog = bundled();
    let ffmpeg = catalog.get("ffmpeg").unwrap();
    for word in ["data:a/b;b,U0VDUkVU", "amovie=d\\ata\\:a/b\\;b\\,U0VDUkVU", "amovie=x:form\\at_opts=safe=0,U0VDUkVU", "amovie=x:concat:-1:0:a:1:0:0:safe \\\\=0,U0VDUkVU", "concatf:U0VDUkVU", "amovie=conc\\'atf:U0VDUkVU\\'"] {
        let why = plan_run_for_tier(ffmpeg, "default", CapabilityTier::Standard, &v(&["-i", word])).unwrap_err();
        assert!(why.contains("never takes an argument naming") && !why.contains("U0VDUkVU"), "{word}: {why}");
    }
    let run = plan_run_for_tier(ffmpeg, "default", CapabilityTier::Standard, &v(&["-i", "in.mp4", "-metadata:s:a:0", "language=eng", "out.mp4"])).unwrap();
    assert_eq!(run.blocked_unquoted_names, ffmpeg.manifest.runtime.blocked_unquoted_names);
    assert!(!run.blocked_unquoted_names.is_empty(), "carried to the node");
}

/// `runtime.allow_input_files` (`itm_01MAV1TTW6DE80AX90GWEYV67J`, P1-1):
/// a run is planned to take `input_files` only where its manifest opts
/// in and above read-only, and carries what that manifest blocks; a call
/// that waits on a member's yes or takes a secret lease is given none,
/// whatever its manifest says.
#[test]
fn a_plan_takes_input_files_only_where_its_manifest_opts_in() {
    let catalog = bundled();
    let given = |to: &[&str]| to.iter().map(|to| InputEntry { from: "x".into(), to: Some((*to).into()), folder: false }).collect::<Vec<_>>();
    let pass = preflight::Gate::Pass;
    let argv = v(&["zones", "list"]);
    let levels = [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin];
    // Every built-in that runs a program, but for Cloudflare: Azure's
    // `@file`, ImageMagick's `policy.xml`, hledger's `hledger.conf`.
    for id in ["azure", "imagemagick", "hledger", "figma-code-connect", "github", "stripe"] {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id}"));
        assert!(!entry.manifest.runtime.allow_input_files(), "{id}");
        let run = IntegrationRunSpec { disallow_input_files: false, ..IntegrationRunSpec::default() };
        let why = input_files_check(entry, &run, &given(&["a.txt"]), None, &pass, false).unwrap_err();
        assert!(why.contains("runtime.allow_input_files"), "{id}: {why}");
        assert_eq!(input_files_check(entry, &run, &[], None, &pass, false), Ok(()), "{id}: one given none runs");
    }
    let github = catalog.get("github").unwrap();
    for tier in levels {
        assert!(plan_run_for_tier(github, "work", tier, &v(&["pr", "list"])).unwrap().disallow_input_files, "{tier:?}: the node is told too");
    }

    let cloudflare = catalog.get("cloudflare").unwrap();
    for tier in levels {
        let run = plan_run_for_tier(cloudflare, "work", tier, &argv).unwrap();
        assert_eq!(run.disallow_input_files, tier == CapabilityTier::ReadOnly, "{tier:?}");
        assert!(run.blocked_input_files.iter().any(|entry| entry == "cloudflare.config.ts") && run.blocked_input_files.iter().any(|entry| entry == "/package.json"), "{:?}", run.blocked_input_files);
    }
    assert!(plan_run(cloudflare, "work", &argv).unwrap().disallow_input_files, "unknown is the lowest");
    let run = plan_run_for_tier(cloudflare, "work", CapabilityTier::Standard, &argv).unwrap();
    let check = |to: &str| input_files_check(cloudflare, &run, &given(&[to]), None, &pass, false);
    for good in [".cloudflare/output", ".cloudflare/output/v1/config.json", ".cloudflare/output/v1/worker/package.json", "site/index.html", "wrangler.toml", "wrangler.jsonc"] {
        assert_eq!(check(good), Ok(()), "{good}");
    }
    for bad in ["cloudflare.config.ts", "cloudflare.config.mjs", "sub/cloudflare.config.ts", "CloudFlare.config.TS", "package.json", ".git/config", ".npmrc", "bunfig.toml", ".env", ".env.local"] {
        assert!(check(bad).unwrap_err().starts_with("`input_files`: "), "{bad}");
    }
    let read = plan_run_for_tier(cloudflare, "work", CapabilityTier::ReadOnly, &argv).unwrap();
    assert!(input_files_check(cloudflare, &read, &given(&["site"]), None, &pass, false).unwrap_err().contains("at read-only"));

    // A yes and a lease are given for the call's words.
    let held = preflight::classify_cli("bigcapital", &v(&["journals", "create", "--publish"]));
    assert!(matches!(held, preflight::Gate::Held(_)));
    assert!(input_files_check(cloudflare, &run, &given(&["site"]), None, &held, false).unwrap_err().contains("a member's yes"));
    assert!(input_files_check(cloudflare, &run, &given(&["site"]), None, &pass, true).unwrap_err().contains("`secret_lease`"));
    assert_eq!(input_files_check(cloudflare, &run, &[], None, &held, true), Ok(()));

    // Nor one that would start anywhere but where its files are put, by
    // the call's word or its manifest's: with no files, as ever.
    assert!(input_files_check(cloudflare, &run, &given(&["site"]), Some("api"), &pass, false).unwrap_err().contains("`folder` or `input_files`, never both"));
    assert_eq!(input_files_check(cloudflare, &run, &[], Some("api"), &pass, false), Ok(()));
    for rule in [RunFolderRule::Thread, RunFolderRule::ThreadOrProfile] {
        let mut both = cloudflare.clone();
        both.manifest.runtime.run_folder = Some(rule);
        assert!(input_files_check(&both, &run, &given(&["site"]), None, &pass, false).unwrap_err().contains("`runtime.run_folder`"), "{rule:?}");
        assert_eq!(input_files_check(&both, &run, &[], None, &pass, false), Ok(()));
    }
    // Nor one that drives a held browser, whatever else its manifest says.
    let mut browser = cloudflare.clone();
    browser.manifest.runtime.remote_browser = true;
    assert!(input_files_check(&browser, &run, &given(&["site"]), None, &pass, false).unwrap_err().contains("`runtime.remote_browser`"));
    assert_eq!(input_files_check(&browser, &run, &[], None, &pass, false), Ok(()));
}

/// A manifest that takes no `input_files` says to send the content as
/// `stdin` where the run takes it, and only there: at read-only, or where
/// the manifest denies `stdin` at every level, the refusal stays bare.
/// `file:///dev/stdin` is named only where the path check lets it by, so
/// never for a program whose coder paths are blocked.
#[test]
fn a_refusal_of_input_files_offers_stdin_only_where_the_run_takes_it() {
    const BARE: &str = "takes no `input_files`: its manifest does not allow them (`runtime.allow_input_files`)";
    const DASH: &str = "; send the content as `stdin` (many CLIs take `-` for the file)";
    const DASH_OR_FILE: &str = "; send the content as `stdin` (many CLIs take `-`, or `file:///dev/stdin` on POSIX, for the file)";
    let catalog = bundled();
    let given = [InputEntry { from: "x".into(), to: Some("body.json".into()), folder: false }];
    for (id, tier, call, hint) in [
        ("aws", CapabilityTier::Standard, v(&["ecs", "run-task", "--task-definition", "t", "--overrides", "file:///dev/stdin"]), DASH_OR_FILE),
        ("aws", CapabilityTier::Admin, v(&["ecs", "run-task", "--task-definition", "t", "--overrides", "file:///dev/stdin"]), DASH_OR_FILE),
        ("aws", CapabilityTier::ReadOnly, v(&["sts", "get-caller-identity"]), ""),
        ("github", CapabilityTier::Standard, v(&["api", "graphql", "--input", "-"]), DASH_OR_FILE),
        ("github", CapabilityTier::Admin, v(&["api", "graphql", "--input", "-"]), DASH_OR_FILE),
        ("github", CapabilityTier::ReadOnly, v(&["api", "user"]), ""),
        ("betterleaks", CapabilityTier::ReadOnly, v(&["stdin", "--no-banner"]), DASH_OR_FILE),
        ("hledger", CapabilityTier::Standard, v(&["bal"]), DASH),
        ("pandoc", CapabilityTier::Standard, v(&["-f", "markdown", "-t", "html"]), DASH),
        ("imagemagick", CapabilityTier::Standard, v(&["x"]), ""),
        ("agent-browser", CapabilityTier::Standard, v(&["open", "https://example.com"]), DASH),
    ] {
        let takes_stdin = !hint.is_empty();
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
        assert!(!entry.manifest.runtime.allow_input_files(), "{id}");
        let mut run = plan_run_for_tier(entry, "default", tier, &call).unwrap_or_else(|why| panic!("{id} {tier:?}: {why}"));
        assert_eq!(run.disallow_stdin, !takes_stdin, "{id} {tier:?}");
        // As a call is checked: before its run is said to drive a held browser.
        assert!(!run.remote_browser, "{id} {tier:?}");
        let why = input_files_check(entry, &run, &given, None, &preflight::Gate::Pass, false).unwrap_err();
        assert_eq!(why, format!("{} {BARE}{hint}", entry.name()), "{id} {tier:?}");
        // As it is then sent: the same hint, and the path check agrees with it.
        run.remote_browser = entry.manifest.runtime.remote_browser;
        assert_eq!(input_files_check(entry, &run, &given, None, &preflight::Gate::Pass, false).unwrap_err(), why, "{id} {tier:?}");
        // What it offers is never refused in turn.
        assert_eq!(stdin_check(entry, &run, Some("{}")).is_ok(), takes_stdin, "{id} {tier:?}");
        assert_eq!(pill_proto::integrations_exec::EscapeOptions::of_run_on(&run, false).allow_dev_stdin, hint == DASH_OR_FILE, "{id} {tier:?}");
    }
}

#[test]
fn a_config_variable_the_node_isolates_is_left_to_it_and_a_bad_one_fails_when_planned() {
    let mut blender = bundled().get("github").unwrap().clone();
    // B0.7's Blender: `profiles.config_dir_env: "BAKU_RUNTIME_DIR"`.
    blender.manifest.profiles = Some(pill_plugin::integration::ProfileSpec { config_dir_env: Some("BAKU_RUNTIME_DIR".into()), ..Default::default() });
    let run = plan_run(&blender, "studio", &v(&["--version"])).unwrap();
    assert!(!run.profile_env.contains_key("BAKU_RUNTIME_DIR"), "the node points it into the profile already: {:?}", run.profile_env);
    blender.manifest.profiles = Some(pill_plugin::integration::ProfileSpec { config_dir_env: Some("GH_CONFIG_DIR".into()), ..Default::default() });
    assert_eq!(plan_run(&blender, "studio", &[]).unwrap().profile_env.get("GH_CONFIG_DIR").map(String::as_str), Some(PROFILE_DIR));
    for bad in ["LD_PRELOAD", "PATH", "lower_case"] {
        blender.manifest.profiles = Some(pill_plugin::integration::ProfileSpec { config_dir_env: Some(bad.into()), ..Default::default() });
        assert!(plan_run(&blender, "studio", &[]).unwrap_err().contains(bad), "{bad}");
    }
}

#[test]
fn your_browsers_levels_are_its_manifests_strict_allowlist() {
    let browser = bundled().get("your-browser").expect("your-browser").clone();
    let rules = browser.tier_rules();
    let reads = rules.read_only.clone().expect("a read-only list");
    // `session list` left the list in A3b-2 (blocked: it would list
    // every browser's sessions), and `logs` after it: the helper's one log
    // names every profile's sessions, as does `ledger status` with none live.
    assert_eq!(reads.len(), 16, "{reads:?}");
    assert!(!reads.contains(&v(&["session", "list"])));
    assert!(!reads.iter().any(|read| read[0] == "logs" || read[0] == "ledger"));
    for read in &reads {
        let mut argv = read.clone();
        argv.push("--json".into());
        assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &argv).is_ok(), "{argv:?}");
        assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &[read.clone(), v(&["--session=s1"])].concat()).is_ok(), "`--flag=value` after: {read:?}");
        // `itm_01MA6QHKP3F6RWJ1N98G6AJCJV`: no flag may lead, `=` or not
        // (click `nargs=N` / yargs arrays read on past the `=`).
        for lead in [&["--session=s1"][..], &["-s=s1"], &["--pair=a", "status"]] {
            assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &[v(lead), read.clone()].concat()).is_err(), "{lead:?} first: {read:?}");
        }
        assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &[v(&["--session", "s1"]), read.clone()].concat()).is_err(), "a bare flag first: {read:?}");
        assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &[v(&["--"]), read.clone()].concat()).is_err(), "`--` first: {read:?}");
        let shouted: Vec<String> = read.iter().map(|w| w.to_uppercase()).collect();
        assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &shouted).is_err(), "case exact: {read:?}");
    }
    for act in [&["click", "@e1"][..], &["type", "@e2", "hi"], &["tab", "close"], &["observe"], &["view", "x"], &["mcp"], &[], &["--json"]] {
        assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &v(act)).is_err(), "read-only never runs {act:?}");
    }
    assert!(tier_allows(&rules, CapabilityTier::Standard, CapabilityTier::Standard, &v(&["click", "@e1"])).is_ok(), "standard has no list");
}

/// `itm_01MAHTPYF76BHNARA749RRZGB3`: the value rules of the caller's level
/// are held when a run is planned, and those alone go to the node; a
/// refusal a higher level would not give says which.
#[test]
fn a_plan_holds_a_flags_values_to_the_callers_level_and_carries_its_rules() {
    use pill_plugin::integration::{BlockedFlagValueSubstrings, CapabilityTier as Level, FlagValueHosts, TierBlockedArgPrefix};
    let catalog = bundled();
    let mut entry = catalog.get("github").unwrap().clone();
    let runtime = &mut entry.manifest.runtime;
    let subs = |flag: &str, tier: Option<Level>| BlockedFlagValueSubstrings { subcommand: Some(v(&["pr", "list"])), flag: Some(flag.into()), abbrev_from: None, substrings: v(&["/", "%"]), tier };
    runtime.blocked_arg_prefixes = v(&["@-"]);
    runtime.tier_blocked_arg_prefixes = vec![TierBlockedArgPrefix { prefix: "@".into(), tier: Level::ReadOnly }];
    runtime.blocked_flag_value_substrings = vec![subs("--author", Some(Level::ReadOnly)), subs("--label", None)];
    runtime.flag_value_hosts = vec![FlagValueHosts { subcommand: None, flag: "--app".into(), abbrev_from: None, hosts: v(&["*.example.com"]), tier: None }];
    let plan = |tier: CapabilityTier, words: &[&str]| plan_run_for_tier(&entry, "work", tier, &[v(&["pr", "list"]), v(words)].concat());

    let why = plan(CapabilityTier::ReadOnly, &["--author", "a/secret"]).unwrap_err();
    assert_eq!(why, "GitHub never takes a `--author` value holding `/` for `pr list` at read-only: the standard level allows it");
    let why = plan(CapabilityTier::ReadOnly, &["--search=@secret"]).unwrap_err();
    assert!(why.starts_with("GitHub never takes an argument starting with `@`") && why.ends_with("at read-only: the standard level allows it") && !why.contains("secret"), "{why}");
    let why = plan(CapabilityTier::ReadOnly, &["--label", "a/b"]).unwrap_err();
    assert_eq!(why, "GitHub never takes a `--label` value holding `/` for `pr list`", "blocked at every level: none is named");
    // Two rules broken, one of them at every level: no level allows it.
    let why = plan(CapabilityTier::ReadOnly, &["--author", "a/b", "--label", "a/b"]).unwrap_err();
    assert!(!why.contains("allows it"), "{why}");
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin] {
        assert!(plan(tier, &["--label=a%2fb"]).is_err(), "{tier:?}");
        let why = plan(tier, &["--app", "https://evil.example/?k=secret"]).unwrap_err();
        assert!(why.contains("`*.example.com`") && !why.contains("evil") && !why.contains("secret"), "{why}");
        assert!(plan(tier, &["--app", "https://a.example.com/x", "--author", "ada", "--label", "bug"]).is_ok(), "{tier:?}");
    }
    assert!(plan(CapabilityTier::Standard, &["--author", "a/b", "--search", "@me"]).is_ok());

    let read = plan(CapabilityTier::ReadOnly, &["--author", "ada"]).unwrap();
    assert_eq!(read.blocked_arg_prefixes, v(&["@-", "@"]), "one list, so a node from before a level's own holds them");
    assert_eq!(read.blocked_flag_value_substrings.iter().map(|rule| rule.flag.as_deref()).collect::<Vec<_>>(), [Some("--author"), Some("--label")]);
    assert_eq!(read.flag_value_hosts.len(), 1);
    let standard = plan(CapabilityTier::Standard, &["--author", "ada"]).unwrap();
    assert_eq!(standard.blocked_arg_prefixes, v(&["@-"]));
    assert_eq!(standard.blocked_flag_value_substrings.iter().map(|rule| rule.flag.as_deref()).collect::<Vec<_>>(), [Some("--label")]);
    // No level known: the strictest reading, every rule.
    assert!(plan_run(&entry, "work", &v(&["pr", "list", "--author", "a/b"])).is_err());
    assert_eq!(plan_run(&entry, "work", &v(&["pr", "list"])).unwrap().blocked_flag_value_substrings.len(), 2);
}

/// `#90676` Minor 1: a call that breaks a rule of its level and one of every
/// level is told of no level that allows it, whichever rule is met first.
#[test]
fn a_call_refused_at_every_level_names_no_level_that_allows_it() {
    use pill_plugin::integration::{BlockedFlagValueSuffix, CapabilityTier as Level, FlagValueHosts};
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let catalog = bundled();
    let azure = catalog.get("azure").unwrap();
    let list = v(&["ad", "app", "list"]);
    // Each is Read-only's alone: a blocked flag, an `@` word.
    let own = [v(&["--next-token", "t"]), v(&["--filter", "@f"])];
    for own in &own {
        let words = [list.clone(), own.clone()].concat();
        let why = plan_run_for_tier(azure, "work", ReadOnly, &words).unwrap_err();
        assert!(why.ends_with("at read-only: the standard level allows it"), "{own:?}: {why}");
        assert!(plan_run_for_tier(azure, "work", Standard, &words).is_ok(), "{own:?}: as the refusal says");
        for every in [v(&["--query", "[].keyCredentials"]), v(&["--a.b", "x"])] {
            let words = [list.clone(), own.clone(), every.clone()].concat();
            for tier in [ReadOnly, Standard, Admin] {
                let why = plan_run_for_tier(azure, "work", tier, &words).unwrap_err();
                assert!(!why.contains("allows it"), "{tier:?} {own:?} {every:?}: {why}");
            }
        }
    }

    // A rule Azure has none of: a value's blocked suffix.
    let mut entry = azure.clone();
    entry.manifest.runtime.blocked_flag_value_suffixes = vec![BlockedFlagValueSuffix { flag: "--to".into(), suffix: "lua".into(), strip_after: Vec::new() }];
    entry.manifest.runtime.flag_value_hosts = vec![FlagValueHosts { subcommand: None, flag: "--app".into(), abbrev_from: None, hosts: v(&["*.example.com"]), tier: Some(Level::ReadOnly) }];
    let refused = |more: &[&str]| plan_run_for_tier(&entry, "work", ReadOnly, &[list.clone(), v(&["--app", "https://other.test"]), v(more)].concat()).unwrap_err();
    assert!(refused(&[]).ends_with("at read-only: the standard level allows it"), "{}", refused(&[]));
    let why = refused(&["--to", "x.lua"]);
    assert!(!why.contains("allows it"), "{why}");
}

/// `#90743` Minor 4: a call from elsewhere reaches the regional hosts
/// `containerapp logs show` reads from, never one an app is served at.
#[test]
fn azure_reaches_the_container_apps_log_stream_and_no_app() {
    let catalog = bundled();
    let run = plan_run_for_tier(catalog.get("azure").unwrap(), "work", CapabilityTier::ReadOnly, &v(&["containerapp", "logs", "show", "-n", "ca1", "-g", "rg"])).unwrap();
    let reaches = |host: &str| pill_proto::integrations_exec::network_host_covered(&run.allowed_hosts, host);
    assert!(reaches("eastus.azurecontainerapps.dev") && reaches("northcentralus.azurecontainerapps.dev"));
    for host in ["ca1.happy-hill-1a2b3c4d.eastus.azurecontainerapps.io", "azurecontainerapps.dev", "evilazurecontainerapps.dev", "eastus.azurecontainerapps.dev.example.com"] {
        assert!(!reaches(host), "{host}");
    }
}

#[test]
fn a_plan_carries_blocked_flags_the_link_pattern_and_a_per_machine_config_folder() {
    let catalog = bundled();
    let browser = catalog.get("your-browser").unwrap().clone();
    let run = plan_run(&browser, "studio", &v(&["status"])).unwrap();
    assert_eq!(run.profile_env.get("BSK_HOME").map(String::as_str), Some(SHARED_DIR), "one `bsk` service for every profile on the machine");
    assert!(run.pair_link_regex.as_deref().is_some_and(|p| p.contains("bsk-local")), "{:?}", run.pair_link_regex);
    assert!(plan_run(&browser, "studio", &v(&["daemon", "pair"])).unwrap_err().contains("blocked"), "an agent never pairs");
    assert!(plan_setup(&browser, "studio").is_ok(), "the host's own setup is planned with no caller words");
    let pair = pair_spec_of(&browser, plan_setup(&browser, "studio").unwrap()).unwrap();
    assert_eq!(pair.pair_replace_args, v(&["daemon", "pair", "--replace", "{browser_id}"]));
    assert_eq!(pair.devices_args, v(&["daemon", "devices", "--json"]));
    assert_eq!((pair.revoke_args.clone(), pair.revoke_one_args.clone()), (v(&["daemon", "revoke", "--all"]), v(&["daemon", "revoke", "{browser_id}"])));
    // A per-profile tool keeps its own folder.
    let github = catalog.get("github").unwrap();
    assert!(!plan_run(github, "work", &v(&["pr", "list"])).unwrap().profile_env.values().any(|v| v.contains(SHARED_DIR)));
    // Blocked flags, held when planned.
    let mut flagged = github.clone();
    flagged.manifest.runtime.blocked_flags = vec![pill_plugin::integration::BlockedFlag { subcommand: Some(v(&["api"])), flag: "--hostname".into(), tier: None }];
    assert!(plan_run(&flagged, "work", &v(&["api", "--hostname=evil.example", "user"])).unwrap_err().contains("--hostname"));
    assert!(plan_run(&flagged, "work", &v(&["pr", "list", "--hostname", "x"])).is_ok(), "scoped to `api`");
    assert_eq!(plan_run(&flagged, "work", &v(&["pr", "list"])).unwrap().blocked_flags.len(), 1, "carried to the node");
    // Blocked value prefixes, held when planned and carried to the node.
    let mut prefixed = github.clone();
    prefixed.manifest.runtime.blocked_arg_prefixes = v(&["|", "https://"]);
    for argv in [v(&["api", "|id"]), v(&["api", "--input=|id"]), v(&["api", "-F|id"]), v(&["api", "HTTPS://evil.example"])] {
        let why = plan_run_for_tier(&prefixed, "work", CapabilityTier::Standard, &argv).unwrap_err();
        assert!(why.starts_with("GitHub never takes an argument starting with"), "{argv:?}: {why}");
        assert!(!why.contains("evil.example") && !why.contains("|id"), "the word itself is never said: {why}");
    }
    assert_eq!(plan_run(&prefixed, "work", &v(&["pr", "list", "--search", "a|b"])).unwrap().blocked_arg_prefixes, v(&["|", "https://"]), "carried to the node");
    assert!(plan_run(github, "work", &v(&["api", "https://api.github.com/user"])).is_ok(), "only where the manifest says");
    // Blocked substrings (`#19020` P2-5), held when planned and carried
    // to the node.
    let mut midword = github.clone();
    midword.manifest.runtime.blocked_arg_substrings = v(&["${"]);
    for argv in [v(&["api", "x${.env:GH_TOKEN}"]), v(&["api", "--field=a${b}"]), v(&["api", "--", "${HOME}"])] {
        let why = plan_run_for_tier(&midword, "work", CapabilityTier::Standard, &argv).unwrap_err();
        assert!(why.starts_with("GitHub never takes an argument holding `${`"), "{argv:?}: {why}");
        assert!(!why.contains("GH_TOKEN") && !why.contains("field"), "the word itself is never said: {why}");
    }
    assert_eq!(plan_run(&midword, "work", &v(&["pr", "list", "--search", "costs $5 {x}"])).unwrap().blocked_arg_substrings, v(&["${"]), "carried to the node");
    assert!(plan_run(github, "work", &v(&["api", "x${y}"])).is_ok(), "only where the manifest says");
    // Blocked flag value suffixes (`#43535`), held when planned and
    // carried to the node.
    let mut suffixed = github.clone();
    suffixed.manifest.runtime.blocked_flag_value_suffixes = ["-t", "--template"]
        .into_iter()
        .map(|flag| pill_plugin::integration::BlockedFlagValueSuffix { flag: flag.into(), suffix: "lua".into(), strip_after: v(&["+", "-"]) })
        .collect();
    for argv in [v(&["api", "-t", "./secret-wlua"]), v(&["api", "--template=secret-wlua+x"]), v(&["api", "-qt./secret-wlua"]), v(&["api", "--", "--TEMPLATE", "secret.mylua"])] {
        let why = plan_run(&suffixed, "work", &argv).unwrap_err();
        assert!(why.starts_with("GitHub never takes a `"), "{argv:?}: {why}");
        assert!(why.contains("ending in `lua`") && !why.contains("secret"), "the value itself is never said: {why}");
    }
    let planned = plan_run(&suffixed, "work", &v(&["api", "-t", "lualatex", "--template", "x.lua.tmpl"])).unwrap();
    assert_eq!(planned.blocked_flag_value_suffixes.len(), 2, "carried to the node");
    assert_eq!(planned.blocked_flag_value_suffixes[0], pill_proto::integrations_exec::BlockedFlagValueSuffixRule { flag: "-t".into(), suffix: "lua".into(), strip_after: v(&["+", "-"]) });
    assert!(plan_run(github, "work", &v(&["api", "-t", "./wlua"])).unwrap().blocked_flag_value_suffixes.is_empty(), "only where the manifest says");
    // Dotted flags (`itm_01M9SP7G86TJJTMJSEVA6TVFNJ`), held when planned
    // and carried to the node.
    let mut dotted = github.clone();
    dotted.manifest.runtime.block_dotted_flags = Some(true);
    for argv in [v(&["api", "--hostname.x=evil.example"]), v(&["api", "--no-hostname.x"]), v(&["api", "-h.x", "s3cr3t"]), v(&["api", "--", "--a.b=s3cr3t"])] {
        let why = plan_run(&dotted, "work", &argv).unwrap_err();
        assert!(why.starts_with("GitHub never takes a dotted flag"), "{argv:?}: {why}");
        assert!(!why.contains("evil.example") && !why.contains("hostname") && !why.contains("s3cr3t"), "the word itself is never said: {why}");
    }
    let planned = plan_run_for_tier(&dotted, "work", CapabilityTier::Standard, &v(&["api", "--input=body.json", "repos/a.b/c"])).unwrap();
    assert!(planned.block_dotted_flags, "carried to the node");
    assert!(!plan_run(github, "work", &v(&["api", "--hostname.x=1"])).unwrap().block_dotted_flags, "only where the manifest says");
}

/// `itm_01MA5RBKF4PTHMCHHGBJH7RFMG` (Step 4, Review 1 `#35279` P1-1)
/// and `itm_01MA965VW00ER296EPZP4WQN86`: a blocked flag by another
/// spelling (`runtime.normalize_blocked_flags`) is refused when the hub
/// plans a run and carried to the node, a run's secret config file flag
/// with it; a gate's call takes no level a normalized spelling of its
/// flag would be refused at; and an exact blocked flag cut by a line
/// terminator (`--sandbox\u{2028}x`, which `yargs` reads as `--sandbox`)
/// is refused on every run, while a multi-line value runs.
#[test]
fn a_blocked_flag_by_another_spelling_or_a_line_terminator_is_refused_when_planned_and_carried_to_the_node() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let catalog = bundled();
    let github = catalog.get("github").unwrap();
    let mut folded = github.clone();
    folded.manifest.runtime.blocked_flags = vec![
        pill_plugin::integration::BlockedFlag { subcommand: Some(v(&["api"])), flag: "--hostname".into(), tier: None },
        pill_plugin::integration::BlockedFlag { subcommand: None, flag: "-L".into(), tier: None },
    ];
    folded.manifest.runtime.normalize_blocked_flags = Some(true);
    for argv in [v(&["api", "--hostName=evil.example", "user"]), v(&["api", "--host_name", "evil.example"]), v(&["api", "--h\u{f2}stname=x"]), v(&["api", "--hostname\u{2028}evil"]), v(&["api", "--host-\nname=x"]), v(&["api", "--", "--HOST.NAME"]), v(&["pr", "list", "--L"]), v(&["pr", "list", "--L=x"]), v(&["pr", "list", "--L\u{2028}x"])] {
        let why = plan_run(&folded, "work", &argv).unwrap_err();
        assert!(why.starts_with("the flag `--hostname` is blocked") || why.starts_with("the flag `-L` is blocked"), "{argv:?}: {why}");
        assert!(!why.contains("evil"), "the word itself is never said: {why}");
    }
    for argv in [v(&["pr", "list", "--hostName", "x"]), v(&["api", "--hostnames"]), v(&["api", "--l"]), v(&["api", "-l"]), v(&["api", "--body=a\nb"]), v(&["api", "-f", "-- comment\nSELECT 1"]), v(&["api", "--field", "---\ntitle: bar\n---"])] {
        assert!(plan_run(&folded, "work", &argv).is_ok(), "{argv:?}");
    }
    let planned = plan_run(&folded, "work", &v(&["pr", "list"])).unwrap();
    assert!(planned.normalize_blocked_flags, "carried to the node");
    assert_eq!(planned.blocked_flags.len(), 2);
    let mut exact = folded.clone();
    exact.manifest.runtime.normalize_blocked_flags = None;
    assert!(plan_run(&exact, "work", &v(&["api", "--host_name=x"])).is_ok(), "only where the manifest says");
    assert!(!plan_run(&exact, "work", &v(&["pr", "list"])).unwrap().normalize_blocked_flags);
    // The exact rule cut at a line terminator holds normalized or not:
    // the audited `yargs` built-ins (`itm_01MA965VW00ER296EPZP4WQN86`).
    let (bruno, cloudflare) = (catalog.get("bruno").unwrap(), catalog.get("cloudflare").unwrap());
    for lt in ["\n", "\r", "\u{2028}", "\u{2029}"] {
        for word in [format!("--sandbox{lt}"), format!("--sandbox{lt}x"), format!("--no-sandbox{lt}x=1")] {
            let why = plan_run(bruno, "work", &v(&["run", "req.bru", &word])).unwrap_err();
            assert!(why.contains("is blocked"), "{word:?}: {why}");
        }
        let why = plan_run(cloudflare, "work", &v(&["zones", "list", &format!("--temporary-account{lt}")])).unwrap_err();
        assert!(why.contains("--temporary-account"), "{lt:?}: {why}");
    }
    assert!(plan_run(bruno, "work", &v(&["run", "req.bru", "--env-var", "a=line1\nline2"])).is_ok());

    // A secret config file's flag by another spelling, whatever the
    // manifest's own blocked flags say.
    let contabo = catalog.get("contabo").expect("contabo is bundled");
    let mut unblocked = contabo.clone();
    unblocked.manifest.runtime.blocked_flags.retain(|rule| rule.flag != "--config");
    let argv = v(&["get", "instances", "--con_fig=/tmp/mine.yaml"]);
    assert!(plan_run(&unblocked, "work", &argv).is_ok(), "exact names alone");
    unblocked.manifest.runtime.normalize_blocked_flags = Some(true);
    for argv in [argv, v(&["get", "instances", "--Con.Fig", "/tmp/mine.yaml"]), v(&["get", "instances", "--config\u{2029}=/tmp/x"])] {
        let why = plan_run(&unblocked, "work", &argv).unwrap_err();
        assert!(why.contains("the flag `--config` is blocked"), "{argv:?}: {why}");
    }

    // A gate's call: read-only would refuse a normalized `--include`
    // when planned, so its level is standard, as for the exact name.
    let mut link = catalog.get("stripe-link").expect("stripe-link is bundled").clone();
    let folded_include = v(&["spend-request", "retrieve", "lsrq_1", "--in_clude", "card"]);
    assert_eq!(routine_poll_tier(&link, Admin, Admin, None, &folded_include), ReadOnly, "exact names alone");
    link.manifest.runtime.normalize_blocked_flags = Some(true);
    assert!(plan_run_for_tier(&link, "work", ReadOnly, &folded_include).unwrap_err().contains("--include"));
    assert_eq!(routine_poll_tier(&link, Admin, Admin, None, &folded_include), Standard);
    assert!(plan_run_for_tier(&link, "work", routine_poll_tier(&link, Admin, Admin, None, &folded_include), &folded_include).is_ok(), "the level it picks runs it");
    assert_eq!(routine_poll_tier(&link, Admin, Admin, None, &v(&["spend-request", "retrieve", "lsrq_1", "--format", "json"])), ReadOnly);
}

/// `itm_01MAC4HQ3Y1Z4RXS34BRRC0BND`: where a manifest reads older
/// `argparse` clusters (`runtime.argparse_clusters`: CPython before
/// 3.11.9 and 3.12.0 to 3.12.2 read `-m=b` as `-m -b`), a one-letter
/// blocked flag in a caller's single-dash word after `=` is refused when
/// the hub plans a run, at the levels it holds at, and carried to the
/// node; a run's secret config file flag with it; and a gate's call
/// takes no level that would refuse it.
#[test]
fn a_blocked_short_flag_after_an_equals_sign_is_refused_when_planned_where_the_manifest_reads_argparse_clusters() {
    use CapabilityTier::{ReadOnly, Standard};
    let catalog = bundled();
    let citeurl = catalog.get("citeurl").expect("citeurl is bundled");
    assert!(citeurl.manifest.runtime.argparse_clusters(), "CiteURL is a Python argparse CLI");
    for tier in [ReadOnly, Standard] {
        for argv in [v(&["process", "-m=b", "-i", "brief.md"]), v(&["lookup", "-s=b", "347 U.S. 483"]), v(&["lookup", "-n=sb", "347 U.S. 483"])] {
            let why = plan_run_for_tier(citeurl, "work", tier, &argv).unwrap_err();
            assert!(why.starts_with("the flag `-b` is blocked"), "{tier:?} {argv:?}: {why}");
            assert!(why.contains("as its own word (`-c value`)"), "{tier:?} {argv:?}: says how to pass a value: {why}");
        }
        // The exact and cluster rules' refusals are as they were.
        for argv in [v(&["process", "-b", "-i", "brief.md"]), v(&["process", "-mb", "-i", "brief.md"])] {
            let why = plan_run_for_tier(citeurl, "work", tier, &argv).unwrap_err();
            assert!(why.starts_with("the flag `-b` is blocked") && !why.contains("own word"), "{tier:?} {argv:?}: {why}");
        }
    }
    let write = v(&["process", "-m=ox", "-i", "brief.md"]);
    let why = plan_run_for_tier(citeurl, "work", ReadOnly, &write).unwrap_err();
    assert!(why.starts_with("the flag `-o` is blocked"), "{why}");
    assert!(why.contains(" at read-only: the standard level allows it; older Python"), "says the level that allows it, as for `-o` itself: {why}");
    assert!(plan_run_for_tier(citeurl, "work", Standard, &write).is_ok(), "-o is Read-only's alone");
    for argv in [v(&["process", "-m", "-i", "brief.md"]), v(&["lookup", "-s", "347 U.S. 483"]), v(&["process", "-m=x", "-i", "brief.md"]), v(&["process", "-m=B", "-i", "brief.md"])] {
        assert!(plan_run_for_tier(citeurl, "work", ReadOnly, &argv).is_ok(), "{argv:?}");
    }
    let planned = plan_run_for_tier(citeurl, "work", ReadOnly, &v(&["lookup", "347 U.S. 483"])).unwrap();
    assert!(planned.argparse_clusters, "carried to the node");
    let mut plain = citeurl.clone();
    plain.manifest.runtime.argparse_clusters = None;
    assert!(plan_run_for_tier(&plain, "work", Standard, &v(&["lookup", "-s=b", "347 U.S. 483"])).is_ok(), "only where the manifest says");
    assert!(!plan_run_for_tier(&plain, "work", ReadOnly, &v(&["lookup", "347 U.S. 483"])).unwrap().argparse_clusters);

    // A gate's call: Read-only would refuse `-m=ox` when planned, so its
    // level is Standard, as for `-o` itself.
    assert_eq!(routine_poll_tier(citeurl, Standard, Standard, None, &write), Standard);
    assert_eq!(routine_poll_tier(&plain, Standard, Standard, None, &write), ReadOnly, "exact names alone");
    assert_eq!(routine_poll_tier(citeurl, Standard, Standard, None, &v(&["process", "-m", "-i", "brief.md"])), ReadOnly);

    // A secret config file's one-letter flag after `=`, whatever the
    // manifest's own blocked flags say.
    let mut contabo = catalog.get("contabo").expect("contabo is bundled").clone();
    contabo.manifest.runtime.blocked_flags.retain(|rule| rule.flag != "--config");
    contabo.manifest.profiles.as_mut().unwrap().secret_config_file.as_mut().unwrap().flag = "-c".into();
    let argv = v(&["get", "instances", "-v=c", "/tmp/mine.yaml"]);
    assert!(plan_run(&contabo, "work", &argv).is_ok(), "exact names alone");
    contabo.manifest.runtime.argparse_clusters = Some(true);
    let why = plan_run(&contabo, "work", &argv).unwrap_err();
    assert!(why.contains("the flag `-c` is blocked") && why.contains("as its own word"), "{why}");
}

/// #25442 A: a `stdio_mcp` server that is a machine's or a Mac's own, or
/// reads the host's files or needs an OS permission, runs unconfined
/// (`proxied: false`: the OS's sandbox would deny what it reads, as
/// Flighty's group container), and so is reached from elsewhere only
/// once its connection's owner opts it in outright, never on its
/// manifest's word; any other stays in the sandbox, as before.
#[test]
fn an_mcp_server_reading_the_hosts_own_runs_unconfined_and_only_where_its_owner_opted_in() {
    let perplexity: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/perplexity/pill-plugin.json")).unwrap()).unwrap();
    let conn = |proxy: Option<bool>| -> IntegrationConnectionRow {
        let mut row: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "x", "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
        row.proxy_allowed = proxy;
        row
    };
    let made = |change: &dyn Fn(&mut Value)| -> Entry {
        let mut raw = perplexity.clone();
        // Its manifest's word alone never opens one that runs unconfined.
        raw["runtime"]["proxy_allowed"] = json!(true);
        change(&mut raw);
        checked(raw)
    };
    let saas = made(&|_| {});
    assert!(mcp_confined(&saas) && plan_mcp_run(&saas, None).unwrap().proxied, "an any_node SaaS server stays in the OS's sandbox");
    assert!(mcp_proxy_allowed(&saas, &conn(None)), "as its manifest says");
    assert!(!mcp_proxy_allowed(&saas, &conn(Some(false))), "the owner opted out");
    let unconfined = [
        ("macos_node_only", made(&|raw| {
            raw["runtime"]["execution_locality"] = json!("macos_node_only");
            raw["runtime"]["os_support"] = json!(["macos"]);
        })),
        ("local_host_only", made(&|raw| raw["runtime"]["execution_locality"] = json!("local_host_only"))),
        ("permissions.files", made(&|raw| raw["permissions"]["files"] = json!(["~/Library/Group Containers/group.example"]))),
        ("permissions.os_permissions", made(&|raw| raw["permissions"]["os_permissions"] = json!(["full_disk_access"]))),
    ];
    for (why, entry) in &unconfined {
        assert!(!mcp_confined(entry), "{why}");
        assert!(!plan_mcp_run(entry, None).unwrap().proxied, "{why}: runs as its host's own runs do");
        assert!(entry.proxy_allowed(), "{why}: on by default (#26009)");
        assert!(mcp_proxy_allowed(entry, &conn(None)), "{why}: reached through its host by default (#26009)");
        assert!(!mcp_proxy_allowed(entry, &conn(Some(false))), "{why}: the owner's off");
        assert!(mcp_proxy_allowed(entry, &conn(Some(true))), "{why}: its owner's on");
    }
}

/// `#25323` Review 1 P2-1: a pinned script's words (`node ./cli.js`)
/// are fixed, never a subcommand, in every check the hub makes before
/// a call leaves it, as the node reads them: a subcommand's blocked
/// flag, the level a gate's call takes, and a profile's bound argument.
#[test]
fn a_pinned_scripts_words_are_never_a_subcommand_in_the_hubs_own_checks() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-integration/pill-plugin.json");
    let mut raw: Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
    raw["id"] = json!("com.example.nodecli");
    raw["name"] = json!("Weatherdesk");
    raw["subcategory"] = json!("code");
    raw["summary"] = json!("Forecasts from the weather desk");
    raw["agent_hints"]["summary_line"] = json!("Weatherdesk: today's forecast and this week's.");
    raw.as_object_mut().unwrap().remove("binary_name");
    raw["install"] = json!({ "strategy": "system_binary", "package_spec": "node", "no_auto_update": true });
    raw["runtime"]["command"] = json!("node");
    raw["runtime"]["args"] = json!(["./cli.js", "--no-color"]);
    raw["runtime"]["tier_subcommands"] = json!({ "read_only": [["deploys", "list"]] });
    raw["runtime"]["blocked_flags"] = json!([{ "subcommand": ["deploys", "list"], "flag": "--all", "tier": "read_only" }]);
    let mut cli = crate::custom_plugins::custom_entry(&raw.to_string(), &bundled()).unwrap_or_else(|why| panic!("{why}"));
    cli.package_dir = Some("/home/sam/weatherdesk".into());
    let (list, all) = (v(&["deploys", "list", "--json"]), v(&["deploys", "list", "--all"]));
    let (fixed, after) = pinned_split("node", &v(&["--profile", "work"]), &cli.manifest.runtime.args);
    assert_eq!((fixed, after), (v(&["./cli.js", "--profile", "work"]), &v(&["--no-color"])[..]), "the pinned script first, ahead of the profile's words");
    assert_eq!(pinned_split("example", &[], &cli.manifest.runtime.args).0, Vec::<String>::new(), "a program that is no interpreter pins nothing");

    // The read-only level's own flag on `deploys list` holds.
    assert!(plan_run_for_tier(&cli, "default", ReadOnly, &all).unwrap_err().contains("--all"));
    assert!(plan_run_for_tier(&cli, "default", Standard, &all).is_ok());
    // A gate's call with no level said takes the least that runs it:
    // read-only would be refused when planned, so standard.
    assert_eq!(routine_poll_tier(&cli, Admin, Admin, None, &all), Standard);
    assert_eq!(routine_poll_tier(&cli, Admin, Admin, None, &list), ReadOnly);
    assert!(plan_run_for_tier(&cli, "default", routine_poll_tier(&cli, Admin, Admin, None, &all), &all).is_ok(), "the level it picks runs it");

    // A profile's bound argument on `deploys list`: filled in, and
    // refused here when the profile has none yet.
    let mut run = plan_run_for_tier(&cli, "default", Standard, &list).unwrap();
    assert_eq!(run.package_dir.as_deref(), Some("/home/sam/weatherdesk"));
    run.arg_bindings = vec![ArgBinding { subcommand: v(&["deploys", "list"]), flag: "--project".into(), value: "web".into(), unless_flag: None }];
    assert_eq!(bound_args(&run, &list).unwrap(), v(&["deploys", "list", "--project", "web", "--json"]));
    assert!(bound_args(&run, &v(&["deploys", "list", "--project", "api"])).unwrap_err().contains("--project"), "a caller names no bound flag");
    assert_eq!(bound_args(&run, &v(&["status"])).unwrap(), v(&["status"]), "a call it does not bind runs as said");
    run.arg_bindings[0].value.clear();
    assert!(bound_args(&run, &list).unwrap_err().contains("has none yet"));
}

#[test]
fn the_owners_login_and_test_are_planned_from_a_checked_manifest_whatever_agents_are_blocked_from() {
    let mut raw = bundled().get("github").unwrap().raw.read();
    // Agents may not refresh the sign-in, nor log in with a token.
    raw["runtime"]["blocked_subcommands"].as_array_mut().unwrap().push(json!(["auth", "refresh"]));
    raw["runtime"]["blocked_flags"] = json!([{ "subcommand": ["repo", "view"], "flag": "--with-token" }, { "flag": "--insecure-storage-elsewhere" }]);
    let github = checked(raw.clone());
    // An agent's call: refused when planned (`auth login` whole since `#18273`).
    assert!(plan_run(&github, "work", &v(&["auth", "refresh"])).unwrap_err().contains("blocked"));
    assert!(plan_run(&github, "work", &v(&["auth", "login", "--with-token"])).unwrap_err().contains("blocked"));
    assert!(plan_run(&github, "work", &v(&["repo", "view", "--with-token"])).unwrap_err().contains("--with-token"));
    // The host's own login and test, for the owner: the manifest's own words.
    let login = plan_owner_step(&github, "work", None, OwnerStep::Login).unwrap();
    assert_eq!(login.argv, raw["auth"]["login_args"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_owned()).collect::<Vec<_>>());
    assert_eq!(login.blocked_flags.len(), 2, "carried, for the node's agents' runs; an owner step is held to neither list");
    assert_eq!(plan_owner_step(&github, "work", None, OwnerStep::Probe).unwrap().argv, v(&["api", "user"]));
    // Only the keys the schema declares, under the way in named.
    assert_eq!(OwnerStep::Login.key(), "login_args");
    assert_eq!(OwnerStep::Probe.key(), "test_args");
    assert_eq!(owner_step_args(&github, Some("nope"), OwnerStep::Login), None);
    // A3b-2 (`#12289`): a manifest may block its own login for agents
    // (Microsoft 365's `login`, `#11809`) and still sign its owner in.
    let mut blocks_own_login = raw;
    blocks_own_login["runtime"]["blocked_subcommands"].as_array_mut().unwrap().push(json!(["auth", "login"]));
    let blocks_own_login = checked(blocks_own_login);
    assert!(plan_run(&blocks_own_login, "work", &v(&["auth", "login"])).unwrap_err().contains("blocked"), "an agent's login is refused");
    assert_eq!(plan_owner_step(&blocks_own_login, "work", None, OwnerStep::Login).unwrap().argv, login.argv, "the owner's is the host's own");
    assert!(!login.terminal, "a device-code sign-in runs on pipes");
}

#[test]
fn a_browser_sessions_sign_in_alone_runs_at_a_terminal() {
    // Uber's `uber login` opens its window only at a terminal (`itm_01MA013QCQVFS5SADB1YNHRCF4`).
    let uber = bundled().get("uber").unwrap().clone();
    assert_eq!(uber.raw.read()["auth"]["flow"], "browser_session");
    assert!(plan_owner_step(&uber, "personal", None, OwnerStep::Login).unwrap().terminal);
    let row = with_values(6, "uber", None, &[]);
    assert!(plan_owner_step_for(&uber, Some(&row), OwnerStep::Login).unwrap().terminal, "a kept profile's sign-in again too");
    // Its test and an agent's run never do.
    assert!(!plan_owner_step(&uber, "personal", None, OwnerStep::Probe).unwrap().terminal);
    assert!(!plan_run(&uber, "personal", &v(&["rides", "status", "--json"])).unwrap().terminal);
    // Under several ways in, only the way that signs in in a window.
    let mut raw = uber.raw.read();
    let mut browser = raw["auth"].clone();
    browser["id"] = json!("window");
    browser["name"] = json!("In a window");
    let mut code = browser.clone();
    code["id"] = json!("code");
    code["name"] = json!("With a code");
    code["flow"] = json!("device_code");
    raw["auth"] = json!({ "providers": [browser, code] });
    let ways = Entry { raw: raw.into(), ..uber };
    assert!(owner_step_at_terminal(&ways, Some("window"), OwnerStep::Login));
    assert!(!owner_step_at_terminal(&ways, Some("code"), OwnerStep::Login));
    assert!(!owner_step_at_terminal(&ways, Some("nope"), OwnerStep::Login));
    assert!(!owner_step_at_terminal(&ways, None, OwnerStep::Login), "no way chosen is no window");
}

#[test]
fn an_over_long_link_pattern_is_refused_rather_than_left_unscrubbed() {
    let mut browser = bundled().get("your-browser").unwrap().clone();
    assert!(browser.pair_link_regex().unwrap().is_some());
    browser.raw.edit(|raw| raw["auth"]["extension_pair"]["pair_link_regex"] = json!("a".repeat(LINK_PATTERN_MOST + 1)));
    assert!(browser.pair_link_regex().unwrap_err().contains("longer than"));
    assert!(plan_run(&browser, "studio", &v(&["status"])).is_err(), "never run unscrubbed");
    assert!(plan_setup(&browser, "studio").is_err());
}

trait TapSlug {
    fn tap_slug(self, slug: &str) -> Self;
}

impl TapSlug for IntegrationProfileRow {
    fn tap_slug(mut self, slug: &str) -> Self {
        self.slug = slug.to_owned();
        self
    }
}

/// A3b-2: what a profile adds to a run (its values' variables, extra
/// folders, seed files and the secrets it keeps as files), worked out
/// from the manifest and the profile alone; never a secret's value.
#[test]
fn a_profile_adds_its_values_folders_seeds_and_file_secrets_to_a_run() {
    let mut raw = bundled().get("github").unwrap().raw.read();
    raw["auth"]["fields"] = json!([{ "name": "enterprise", "label": "Enterprise host", "type": "host", "pattern": "[a-z0-9.-]+", "env": "GH_HOST" }]);
    raw["auth"]["secrets"] = json!([{ "name": "app_key", "env": "GH_APP_KEY_FILE", "label": "App key", "kind": "file" }]);
    raw["profiles"]["extra_dir_envs"] = json!({ "GH_CACHE_DIR": "cache/gh" });
    raw["profiles"]["seed_files"] = json!([
        { "path": "config/gh/config.yml", "content": "git_protocol: https\nprompt: disabled\n", "overwrite": true },
        { "path": "config/gh/hosts.note", "mode": "template", "content": "host={{field.enterprise}} in {{config_dir}}" }
    ]);
    let github = checked(raw);
    let row = with_values(1, "github", None, &[("enterprise", "ghe.example.com")]);
    let run = plan_profile(&github, Some(&row), plan_run(&github, "work", &v(&["pr", "list"])).unwrap()).unwrap();
    assert_eq!(run.profile_env.get("GH_HOST").map(String::as_str), Some("ghe.example.com"));
    assert_eq!(run.profile_dirs.get("GH_CACHE_DIR").map(String::as_str), Some("cache/gh"));
    assert_eq!(run.seed_files.len(), 2);
    assert_eq!(run.seed_files[0].content, "git_protocol: https\nprompt: disabled\n", "a static file as it is");
    assert_eq!(
        run.seed_files[1].parts,
        vec![SeedPart::Text("host=".into()), SeedPart::Text("ghe.example.com".into()), SeedPart::Text(" in ".into()), SeedPart::Dir("config".into())],
        "a template's pieces, each filled once"
    );
    assert!(run.seed_files[0].overwrite && !run.seed_files[1].overwrite);
    assert_eq!(run.file_secret_envs, v(&["GH_APP_KEY_FILE"]));
    assert!(run.secret_envs.contains(&"GH_APP_KEY_FILE".to_owned()), "its value stays on the host, named alone");
    // A value that is not one line of what its field asks for never runs.
    for bad in ["ghe.example.com\r\nX: 1", "ghe.example.com/x", "ghe example"] {
        let row = with_values(1, "github", None, &[("enterprise", bad)]);
        assert!(plan_profile(&github, Some(&row), plan_run(&github, "work", &[]).unwrap()).is_err(), "{bad:?}");
    }
    assert!(plan_profile(&github, Some(&with_values(1, "github", None, &[("nickname", "x")])), plan_run(&github, "work", &[]).unwrap()).unwrap_err().contains("not a field"));
    // A profile from before its values were kept still runs.
    let plain = plan_profile(&github, Some(&profile(2, "Old")), plan_run(&github, "old", &[]).unwrap()).unwrap();
    assert!(!plain.profile_env.contains_key("GH_HOST"));
    // A provider's manifest: a profile with values names its way in.
    let calendars = bundled().get("vdirsyncer").unwrap().clone();
    assert!(plan_profile(&calendars, Some(&with_values(3, "vdirsyncer", None, &[("username", "bob")])), plan_setup(&calendars, "work").unwrap()).unwrap_err().contains("names no way in"));
    assert!(plan_profile(&calendars, Some(&profile(3, "Old")), plan_setup(&calendars, "old").unwrap()).is_ok(), "an older profile with none still runs");
}

/// `itm_01M9WWM33KTA16SVVZEGMHQER2`: an AWS profile that kept no key ID
/// (a field, checked only when given) would leave botocore to fall back
/// to `~/.aws` (or boto's `~/.boto`), the member's own on macOS. Every AWS
/// run carries both shared files and `BOTO_CONFIG` as folders of the
/// profile's own, which botocore reads as
/// no file; a profile with or without values, and never as a field's or
/// a secret's variable.
#[test]
fn aws_profiles_pin_the_shared_files_into_their_own_folder() {
    let aws = bundled().get("aws").expect("aws").clone();
    let pins = [("AWS_CONFIG_FILE", "aws/config"), ("AWS_SHARED_CREDENTIALS_FILE", "aws/credentials"), ("BOTO_CONFIG", "aws/boto")];
    for row in [None, Some(profile(1, "Work")), Some(with_values(2, "aws", None, &[("access_key_id", "AKIAEXAMPLE0000001")]))] {
        let run = plan_profile(&aws, row.as_ref(), plan_run(&aws, "work", &v(&["sts", "get-caller-identity"])).unwrap()).unwrap();
        for (var, sub) in pins {
            assert_eq!(run.profile_dirs.get(var).map(String::as_str), Some(sub), "{var}");
            assert!(!run.profile_env.contains_key(var) && !run.secret_envs.iter().any(|s| s == var), "{var}");
        }
        assert!(run.secret_envs.iter().any(|s| s == "AWS_SECRET_ACCESS_KEY"));
        assert!(!run.profile_env.contains_key("HOME"));
        // Unset, `OriginalEC2Provider` reads nothing; a folder would fail every run.
        assert!(!run.profile_dirs.contains_key("AWS_CREDENTIAL_FILE") && !run.profile_env.contains_key("AWS_CREDENTIAL_FILE"));
    }
    // Without a key ID, nothing else stands in for one.
    let bare = plan_profile(&aws, Some(&profile(1, "Work")), plan_run(&aws, "work", &[]).unwrap()).unwrap();
    assert!(!bare.profile_env.contains_key("AWS_ACCESS_KEY_ID"));
}

/// Cloudflare (`itm_01MAH94W0M86JYTCV2CWDBTNRE`): an account profile
/// signs in and out through `cf` itself with no token of Pill's; one kept
/// from before the two ways still signs in with its API token
/// (`auth.legacy_provider`). Agents never run either step, and both are
/// checked by what `whoami` says, which exits 0 whatever it finds.
#[test]
fn cloudflare_signs_in_with_a_device_code_and_keeps_its_older_tokens() {
    let cloudflare = bundled().get("cloudflare").expect("cloudflare").clone();
    let account = with_values(3, "cloudflare", Some("oauth"), &[]);
    let login = plan_owner_step_for(&cloudflare, Some(&account), OwnerStep::Login).unwrap();
    assert_eq!(login.argv, v(&["auth", "login", "--device", "--no-browser", "--no-use-keyring", "--force"]));
    assert!(login.required_secret_envs.is_empty(), "{:?}", login.required_secret_envs);
    let legacy = with_values(4, "cloudflare", None, &[]);
    assert_eq!(cloudflare.provider_of(Some(&account)), Some("oauth"));
    assert_eq!(cloudflare.provider_of(Some(&legacy)), Some("api_token"));
    for row in [&account, &legacy] {
        assert!(matches!(plan_probe(&cloudflare, Some(row), 1).unwrap(), IntegrationOp::Probe { run, .. } if run.argv == v(&["auth", "whoami", "--json"])));
    }
    let run = plan_profile(&cloudflare, Some(&legacy), plan_run(&cloudflare, "work", &v(&["zones", "list"])).unwrap()).unwrap();
    assert_eq!(run.required_secret_envs, v(&["CLOUDFLARE_API_TOKEN"]));
    for blocked in [&["auth", "login"][..], &["login"], &["auth", "logout"], &["auth", "login", "--no-device"], &["AUTH", "Create", "x"], &["--quiet", "auth", "activate", "x"], &["accounts", "tokens", "create"], &["user", "tokens", "roll", "x"], &["zones", "list", "--name:file", "x"]] {
        assert!(plan_run(&cloudflare, "work", &v(blocked)).is_err(), "{blocked:?}");
    }
    let planned = plan_run(&cloudflare, "work", &v(&["zones", "list"])).unwrap();
    assert_eq!(planned.blocked_arg_substrings, v(&[":file"]), "carried to the node");
}

/// `itm_01MAH8HM8XH85AXPADP0ZCZAZW`: a sign-in that asks for a terminal,
/// or for a key there, is planned so; its test, its sign-out and an
/// agent's run never are.
#[test]
fn a_device_code_sign_in_at_a_terminal_is_planned_as_its_manifest_says() {
    let catalog = bundled();
    for (id, terminal, enter) in [("flyctl", false, None), ("railway", false, None), ("netlify", true, None), ("heroku", true, Some("Press any key"))] {
        let entry = catalog.get(id).unwrap();
        let row = with_values(4, id, Some("browser"), &[]);
        for login in [plan_owner_step(entry, DEFAULT_PROFILE, Some("browser"), OwnerStep::Login).unwrap(), plan_owner_step_for(entry, Some(&row), OwnerStep::Login).unwrap()] {
            assert_eq!((login.terminal, login.terminal_enter_on.as_deref()), (terminal, enter), "{id}");
            assert!(login.oauth_device.is_none(), "{id}");
            assert_eq!(login.isolate_home, id != "flyctl", "{id}: signed in where its runs will look");
            let op = IntegrationOp::OwnerStepStart { session_id: "ostep_x".into(), run: login, step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
            assert_eq!((op.needs_owner_step_terminal_feature(), op.needs_owner_step_terminal_enter_feature()), (terminal, enter.is_some()), "{id}");
        }
        // Heroku's own `auth:logout` signs its account out on every
        // machine: none is planned.
        let logout = plan_owner_step_for(entry, Some(&row), OwnerStep::Logout);
        assert_eq!(logout.is_err(), id == "heroku", "{id}: {logout:?}");
        let run = plan_profile(entry, Some(&row), plan_run(entry, "work", &v(&["version"])).unwrap()).unwrap();
        for other in logout.iter().chain([&run]) {
            assert!(!other.terminal && other.terminal_enter_on.is_none(), "{id}");
        }
        assert!(run.required_secret_envs.is_empty(), "{id}: a browser sign-in is kept in the profile's own files");
        // A profile from before the ways in signs in with its token.
        let IntegrationOp::Probe { run, .. } = plan_probe(entry, Some(&with_values(5, id, None, &[])), 5_000).unwrap() else { panic!("a probe") };
        assert_eq!(run.required_secret_envs.len(), 1, "{id}: {run:?}");
    }
}

/// Fly.io's browser sign-in finishes by itself or with the code its page
/// shows: its second step is planned in the same profile, the code left
/// as its placeholder for the hosting machine, and the way is never read
/// as one only a pasted code finishes (refused at its start on an older
/// hub's or machine's behalf, or told to agents as such). The four beside
/// it have no second step.
#[test]
fn flys_sign_in_may_be_finished_with_the_code_its_page_shows() {
    let catalog = bundled();
    let fly = catalog.get("flyctl").unwrap();
    let row = with_values(4, "flyctl", Some("browser"), &[]);
    let way = signing_way(fly, Some(&row), None).unwrap();
    assert!(way.may_paste_code() && !way.pastes_code());
    for run in [plan_owner_step(fly, DEFAULT_PROFILE, Some("browser"), OwnerStep::LoginComplete).unwrap(), plan_owner_step_for(fly, Some(&row), OwnerStep::LoginComplete).unwrap()] {
        assert_eq!(run.argv, v(&["auth", "login", "--code", "{code}"]));
        assert!(!run.terminal && run.required_secret_envs.is_empty(), "{run:?}");
    }
    for id in ["railway", "netlify", "heroku", "planetscale"] {
        let entry = catalog.get(id).unwrap();
        assert!(plan_owner_step(entry, DEFAULT_PROFILE, Some("browser"), OwnerStep::LoginComplete).unwrap_err().contains("login_complete_args"), "{id}");
        assert!(!signing_way(entry, None, Some("browser")).unwrap().may_paste_code(), "{id}");
    }
}

/// PlanetScale's browser sign-in is its machine's own: the sign-in and
/// the sign-out carry it with no words to run, a kept profile or none;
/// its test and an agent's run carry none of it and require the token
/// it kept. Never moved to or from its service token.
#[test]
fn an_oauth_device_way_is_its_machines_to_sign_in_and_out() {
    let catalog = bundled();
    let entry = catalog.get("planetscale").unwrap();
    let browser = with_values(6, "planetscale", Some("browser"), &[]);
    for step in [OwnerStep::Login, OwnerStep::Logout] {
        for run in [plan_owner_step(entry, DEFAULT_PROFILE, Some("browser"), step).unwrap(), plan_owner_step_for(entry, Some(&browser), step).unwrap()] {
            let oauth = run.oauth_device.clone().expect("its machine's own");
            assert_eq!((oauth.device_url.as_str(), oauth.token_env.as_str()), ("https://auth.planetscale.com/oauth/authorize_device", "PLANETSCALE_API_TOKEN"), "{step:?}");
            assert!(run.argv.is_empty() && !run.terminal && run.secret_envs.contains(&oauth.token_env), "{step:?}: {run:?}");
            assert_eq!(oauth_device_run_check(&oauth, &run.allowed_hosts), Ok(()), "as its machine checks it again");
            assert!(IntegrationOp::OwnerStep { run, step, timeout_ms: 1, code: None }.needs_oauth_device_feature());
        }
    }
    let IntegrationOp::Probe { run: probe, expect_json, .. } = plan_probe(entry, Some(&browser), 5_000).unwrap() else { panic!("a probe") };
    assert_eq!((probe.argv.clone(), expect_json.get("authenticated")), (v(&["auth", "check", "--format", "json"]), Some(&json!(true))));
    let run = plan_profile(entry, Some(&browser), plan_run(entry, "work", &v(&["org", "list"])).unwrap()).unwrap();
    for run in [probe, run] {
        assert!(run.oauth_device.is_none());
        assert_eq!(run.required_secret_envs, v(&["PLANETSCALE_API_TOKEN"]), "never run signed in as nobody");
    }
    // Its service token's way is as it was, and has no sign-in or sign-out to run.
    let service = with_values(7, "planetscale", Some("service_token"), &[("organization", "acme"), ("service_token_id", "abc123")]);
    let run = plan_profile(entry, Some(&service), plan_run(entry, "work", &v(&["org", "list"])).unwrap()).unwrap();
    assert_eq!(run.required_secret_envs, v(&["PLANETSCALE_SERVICE_TOKEN"]));
    assert_eq!(run.profile_env.get("PLANETSCALE_SERVICE_TOKEN_ID").map(String::as_str), Some("abc123"));
    for step in [OwnerStep::Login, OwnerStep::Logout] {
        assert!(plan_owner_step_for(entry, Some(&service), step).unwrap_err().contains(step.key()));
    }
    for (row, to) in [(&browser, Some("service_token")), (&browser, None), (&service, Some("browser"))] {
        assert!(provider_switch_ok(entry, row, to).unwrap_err().contains("add another profile"), "{to:?}");
    }
    assert!(provider_switch_ok(entry, &browser, Some("browser")).is_ok() && provider_switch_ok(entry, &service, None).is_ok());
}

/// AWS IAM Identity Center (`itm_01M9ZZE2QN5EVTEHCRPE7KBVWX`): a profile
/// of the `sso` way is planned with its parameters for the hosting
/// machine, the three variables its minted credentials go in and its
/// OIDC and portal hosts; a profile kept from before the ways in still
/// signs in with its access key (`auth.legacy_provider`).
#[test]
fn an_identity_center_profile_is_planned_for_its_machine_to_sign_in_and_mint() {
    let aws = bundled().get("aws").expect("aws").clone();
    let sso = with_values(3, "aws", Some("sso"), &[("sso_start_url", "https://d-1234567890.awsapps.com/start"), ("sso_region", "eu-central-1"), ("sso_account_id", "123456789012"), ("sso_role_name", "ReadOnlyAccess"), ("region", "eu-west-1")]);
    let run = plan_profile(&aws, Some(&sso), plan_run(&aws, "work", &v(&["s3", "ls"])).unwrap()).unwrap();
    let planned = run.aws_sso.as_ref().expect("planned");
    assert_eq!((planned.start_url.as_str(), planned.sso_region.as_str(), planned.account_id.as_str(), planned.role_name.as_str()), ("https://d-1234567890.awsapps.com/start", "eu-central-1", "123456789012", "ReadOnlyAccess"));
    assert_eq!(planned.registration_scopes, v(&["sso:account:access"]));
    for var in AWS_SSO_CREDENTIAL_ENVS {
        assert!(run.secret_envs.iter().any(|kept| kept == var), "{var}");
        assert!(!run.profile_env.contains_key(var), "{var} is minted on the machine, never a field's");
    }
    assert_eq!(run.profile_env.get("AWS_REGION").map(String::as_str), Some("eu-west-1"));
    for host in ["oidc.eu-central-1.amazonaws.com", "portal.sso.eu-central-1.amazonaws.com", "*.amazonaws.com"] {
        assert!(run.allowed_hosts.iter().any(|h| h == host), "{host}: {:?}", run.allowed_hosts);
    }
    // The setup steps the machine takes over are planned as the manifest says.
    let login = plan_owner_step_for(&aws, Some(&sso), OwnerStep::Login).unwrap();
    assert_eq!(login.argv, v(&["sso", "login"]));
    assert!(login.aws_sso.is_some());
    let op = IntegrationOp::OwnerStepStart { session_id: "ostep_x".into(), run: login, step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
    assert!(op.needs_aws_sso_feature());
    assert!(crate::files::aws_sso_gate(&op, false, "Studio").unwrap_err().contains("update pill.dev"));
    assert!(crate::files::aws_sso_gate(&op, true, "Studio").is_ok());
    // A profile missing a parameter, or naming a bad one, is refused here.
    let mut missing = sso.clone();
    missing.fields.remove("sso_role_name");
    assert!(plan_profile(&aws, Some(&missing), plan_run(&aws, "work", &[]).unwrap()).unwrap_err().contains("sso_role_name"));
    let mut local = sso.clone();
    local.fields.insert("sso_start_url".into(), "https://127.0.0.1/start".into());
    assert!(plan_profile(&aws, Some(&local), plan_run(&aws, "work", &[]).unwrap()).is_err());
    // Agents still never run the CLI's own SSO steps.
    assert!(plan_run(&aws, "work", &v(&["sso", "login"])).unwrap_err().contains("blocked"));
    // A profile from before the ways in: its access key, no SSO.
    let legacy = with_values(4, "aws", None, &[("access_key_id", "AKIAEXAMPLE0000001")]);
    assert_eq!(aws.provider_of(Some(&legacy)), Some("access_key"));
    let run = plan_profile(&aws, Some(&legacy), plan_run(&aws, "work", &v(&["s3", "ls"])).unwrap()).unwrap();
    assert!(run.aws_sso.is_none());
    assert_eq!(run.profile_env.get("AWS_ACCESS_KEY_ID").map(String::as_str), Some("AKIAEXAMPLE0000001"));
    assert!(!run.secret_envs.iter().any(|kept| kept == "AWS_ACCESS_KEY_ID"));
    assert!(matches!(plan_probe(&aws, Some(&legacy), 1).unwrap(), IntegrationOp::Probe { run, .. } if run.argv == v(&["sts", "get-caller-identity", "--region", "us-east-1", "--output", "json"])));
    assert!(!IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }.needs_aws_sso_feature());
    assert_eq!(aws.provider_of(None), None);
    // Its check uses the profile's own region, never a fixed one; with
    // none, the Identity Center one.
    assert!(matches!(plan_probe(&aws, Some(&sso), 1).unwrap(), IntegrationOp::Probe { run, .. } if run.argv == v(&["sts", "get-caller-identity", "--output", "json"]) && run.profile_env.get("AWS_REGION").map(String::as_str) == Some("eu-west-1")));
    let mut no_region = sso.clone();
    no_region.fields.remove("region");
    let run = plan_profile(&aws, Some(&no_region), plan_run(&aws, "work", &v(&["s3", "ls"])).unwrap()).unwrap();
    assert_eq!(run.profile_env.get("AWS_REGION").map(String::as_str), Some("eu-central-1"));
    // GovCloud and China portals are refused plainly.
    let mut gov = sso.clone();
    gov.fields.insert("sso_region".into(), "us-gov-west-1".into());
    assert!(plan_profile(&aws, Some(&gov), plan_run(&aws, "work", &[]).unwrap()).unwrap_err().contains("GovCloud"));
    // A profile never moves to or from IAM Identity Center (its kept
    // session would ride along); the same way is no move.
    assert!(provider_switch_ok(&aws, &sso, Some("access_key")).unwrap_err().contains("added apart"));
    assert!(provider_switch_ok(&aws, &legacy, Some("sso")).is_err());
    assert_eq!(provider_switch_ok(&aws, &sso, Some("sso")), Ok(()));
    assert_eq!(provider_switch_ok(&aws, &legacy, Some("access_key")), Ok(()));
    // Review 2 Minor 1: clearing the provider (`clear: ["provider", "fields"]`)
    // moves the profile to the legacy access key way: refused for an
    // Identity Center profile, nothing for a profile already on it.
    assert!(provider_switch_ok(&aws, &sso, None).unwrap_err().contains("added apart"));
    assert_eq!(provider_switch_ok(&aws, &legacy, None), Ok(()));
    let mut keyed = legacy.clone();
    keyed.provider = Some("access_key".into());
    assert_eq!(provider_switch_ok(&aws, &keyed, None), Ok(()));
}

/// #19298: a proxied call that names a host path is refused on the hub,
/// before it is sent; the same words on the caller's own machine run.
#[test]
fn a_proxied_host_path_is_refused_before_the_hub_sends_it() {
    // Held apart from any manifest's own blocked flags and prefixes:
    // the hub's path check alone.
    let mut run = IntegrationRunSpec { integration_id: "aws".into(), program: "aws".into(), ..IntegrationRunSpec::default() };
    for bad in ["fileb:///etc/hosts", "--cli-input-json=fileb:///etc/hosts", "FILEB://~root/x", "file:///etc/hosts", "$HOME/.aws/config", "${HOME}/x", "custom:///etc/hosts", "custom://%USERPROFILE%/x", "~root/.ssh/id_rsa", "../secret"] {
        run.argv = v(&["ec2", "describe-instances", "--cli-input-json", bad]);
        run.proxied = true;
        let said = proxied_path_check(&run).expect_err(bad);
        assert!(said.contains(&format!("`{bad}` names a path outside this run's own folder")), "{bad}: {said}");
        run.proxied = false;
        assert!(proxied_path_check(&run).is_ok(), "{bad}: a run on its own machine names its own paths");
    }
    run.proxied = true;
    run.argv = v(&["s3", "cp", "s3://bucket/key", "out.txt", "--role-arn", "arn:aws:iam::123456789012:role/x", "--filter", "{\"$gt\": 5}", "$50"]);
    assert!(proxied_path_check(&run).is_ok());
    // The hint for a clustered short flag comes along too.
    run.argv = v(&["-f$HOME/x"]);
    assert!(proxied_path_check(&run).unwrap_err().contains("pass a flag's value as its own word"));
}

/// `#34580`: the GitHub manifest's `runtime.non_path_flags` reach the
/// plan, so a proxied `gh api ... --jq` filter the full path check
/// misreads (`"total=\($t)"`) passes on the hub, while a path after the
/// flag, an `@`-file in its value, a `--` before it, and `--template` on
/// `pr create` (a template file) are still refused. An older hub's run,
/// with no rules, is held to the full check.
#[test]
fn a_proxied_gh_jq_filter_passes_and_a_path_behind_a_non_path_flag_does_not() {
    let catalog = bundled();
    let github = catalog.get("github").unwrap();
    let reported = r#".total_count as $t | "total=\($t)", (.check_runs[] | [.name, .status, (.conclusion // "-"), .started_at, (.completed_at // "-"), (.details_url|tostring)] | @tsv)"#;
    let plan = |argv: &[&str]| {
        let mut run = plan_run_for_tier(github, "work", CapabilityTier::Standard, &v(argv)).unwrap();
        run.proxied = true;
        run
    };
    let run = plan(&["api", "repos/o/r/commits/abc/check-runs?per_page=100", "--jq", reported]);
    assert!(run.non_path_flags.iter().any(|rule| rule.flag == "--jq" && rule.subcommand.is_none()), "carried to the node");
    assert!(run.non_path_flags.iter().any(|rule| rule.flag == "-t" && rule.subcommand.as_deref() == Some(&v(&["api"])[..])));
    assert_eq!(proxied_path_check(&run), Ok(()));
    assert!(proxied_path_check(&IntegrationRunSpec { non_path_flags: Vec::new(), ..run.clone() }).is_err(), "an older hub's run: the full check");
    for ok in [&["pr", "list", "-q", r#".[] | "n=\(.number)""#][..], &["pr", "list", "-t", r"{{range .}}k=\t{{.v}}\n{{end}}"], &["run", "view", "1", r#"-q.conclusion//"-""#], &["api", "user", r"-t{{range .}}{{.owner}}/{{.name}}\n{{end}}"], &["search", "prs", "x", "--template", "{{range .}}a = /b{{end}}"]] {
        assert_eq!(proxied_path_check(&plan(ok)), Ok(()), "{ok:?}");
    }
    for (bad, word) in [
        (&["gist", "create", "-d", "--jq", "/etc/passwd"][..], "/etc/passwd"),
        (&["api", "-X", "--jq", "--input=/etc/passwd"], "--input=/etc/passwd"),
        (&["api", "-X", "--jq", "-Fbody=@/etc/passwd"], "-Fbody=@/etc/passwd"),
        (&["api", "-F", "--jq=@/etc/passwd"], "--jq=@/etc/passwd"),
        (&["api", "-F", "-qfoo=@/etc/passwd"], "-qfoo=@/etc/passwd"),
        (&["api", "--input", "-q/../../etc/passwd"], "-q/../../etc/passwd"),
        (&["api", "--", "--jq", r#""total=\($t)""#], r#""total=\($t)""#),
        (&["pr", "create", "--template", "/etc/passwd"], "/etc/passwd"),
        (&["issue", "create", "-t", "a=/etc/passwd"], "a=/etc/passwd"),
    ] {
        let said = proxied_path_check(&plan(bad)).expect_err(word);
        assert!(said.contains(&format!("`{word}` names a path outside")), "{bad:?}: {said}");
    }
    // On the caller's own machine nothing is read as a path at all.
    let mut own = plan(&["gist", "create", "-d", "--jq", "/etc/passwd"]);
    own.proxied = false;
    assert_eq!(proxied_path_check(&own), Ok(()));
}

/// The GitHub manifest's `runtime.non_path_positionals` reach the plan,
/// so a proxied `gh search code /tx/info` passes on the hub under each
/// search, while a flag's value, a word after a switch and another
/// subcommand's file are still refused, as is all of it on a plan with
/// no rules (an older hub's).
#[test]
fn a_proxied_gh_search_for_a_leading_slash_passes_and_a_path_beside_it_does_not() {
    let catalog = bundled();
    let github = catalog.get("github").unwrap();
    let plan = |argv: &[&str]| {
        let mut run = plan_run(github, "work", &v(argv)).unwrap();
        run.proxied = true;
        run
    };
    for sub in ["code", "commits", "issues", "prs", "repos"] {
        let run = plan(&["search", sub, "/tx/info", "--owner", "Equicom-Crypto", "--limit", "30", "--json", "repository,path"]);
        assert_eq!(proxied_path_check(&run), Ok(()), "{sub}");
        assert_eq!(proxied_path_check_for_os(&run, Some("Windows 11")), Ok(()), "{sub}");
        assert!(proxied_path_check(&IntegrationRunSpec { non_path_positionals: Vec::new(), ..run }).unwrap_err().contains("`/tx/info` names a path outside"), "{sub}");
    }
    for (bad, word) in [
        (&["search", "code", "/ok", "--owner", "/etc/passwd"][..], "/etc/passwd"),
        (&["search", "code", "--web", "/etc/passwd"], "/etc/passwd"),
        (&["search", "code", "--template", "--input", "/etc/passwd"], "/etc/passwd"),
        (&["search", "code", "--owner", "--", "/etc/passwd"], "/etc/passwd"),
        (&["search", "code", "--", "--input=/etc/passwd"], "--input=/etc/passwd"),
        (&["search", "code", "/a/../etc/passwd"], "/a/../etc/passwd"),
        (&["gist", "create", "/etc/passwd"], "/etc/passwd"),
        (&["-R", "o/r", "search", "code", "/x"], "/x"),
    ] {
        let said = proxied_path_check(&plan(bad)).expect_err(word);
        assert!(said.contains(&format!("`{word}` names a path outside")), "{bad:?}: {said}");
    }
}

/// The AWS manifest's `send-command --parameters` rule reaches the plan,
/// so a remote machine's script that names its own paths passes on the
/// hub; and a run that may be given standard input names it by exactly
/// `file:///dev/stdin`: at Standard on macOS, Linux or a machine that says
/// nothing of its system, never on Windows, at Read-only or at a level
/// not known. The path check alone is tried: it lets the word by behind
/// any flag, `--cli-input-json` too, which AWS CLI cannot read a pipe by.
#[test]
fn a_proxied_remote_script_and_a_calls_own_input_pass_and_no_host_file_does() {
    let catalog = bundled();
    let aws = catalog.get("aws").unwrap();
    let plan = |tier: CapabilityTier, argv: &[&str]| {
        let mut run = plan_run_for_tier(aws, "work", tier, &v(argv)).unwrap_or_else(|why| panic!("{argv:?}: {why}"));
        run.proxied = true;
        run
    };
    let script = r#"{"commands":["DIR=/opt/kafka; OUT=/tmp/probe.json; cat /tmp/x"]}"#;
    for argv in [&["ssm", "send-command", "--parameters", script][..], &["ssm", "send-command", "--parameters", r#"commands=["ls /opt/kafka"],workingDirectory=["/opt/kafka"]"#]] {
        assert_eq!(proxied_path_check(&plan(CapabilityTier::Standard, argv)), Ok(()), "{argv:?}");
    }
    let unruled = IntegrationRunSpec { non_path_flags: Vec::new(), ..plan(CapabilityTier::Standard, &["ssm", "send-command", "--parameters", script]) };
    assert!(proxied_path_check(&unruled).is_err(), "the false positive this is for");
    for argv in [
        &["ssm", "get-parameter", "--cli-input-json", "file:///dev/stdin"][..],
        &["ssm", "send-command", "--cli-input-json", "file:///dev/stdin"],
        &["ssm", "send-command", "--parameters", "file:///dev/stdin"],
        &["cloudformation", "validate-template", "--template-body", "file:///dev/stdin"],
        &["cloudformation", "validate-template", "--template-body=file:///dev/stdin"],
        &["cloudformation", "create-change-set", "--stack-name", "s", "--change-set-name", "c", "--template-body=file:///dev/stdin"],
    ] {
        for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
            let run = plan(tier, argv);
            for os in [Some("macOS 27"), Some("Ubuntu 24.04"), None] {
                assert_eq!(proxied_path_check_for_os(&run, os), Ok(()), "{argv:?} on {os:?}");
            }
            assert!(proxied_path_check_for_os(&run, Some("Windows 11")).unwrap_err().contains("file:///dev/stdin` names a path outside"), "{argv:?} on Windows");
            let coder = IntegrationRunSpec { block_coder_paths: true, ..run };
            assert!(proxied_path_check(&coder).is_err(), "{argv:?}: coder paths blocked");
        }
        assert!(proxied_path_check(&plan(CapabilityTier::ReadOnly, argv)).unwrap_err().contains("file:///dev/stdin` names a path outside"), "{argv:?} at Read-only");
        let mut unknown = plan_run(aws, "work", &v(argv)).unwrap();
        unknown.proxied = true;
        assert!(proxied_path_check(&unknown).is_err(), "{argv:?}: a level not known is the lowest");
    }
    for (bad, word) in [
        (&["ssm", "send-command", "--parameters", "/etc/passwd"][..], "/etc/passwd"),
        (&["ssm", "send-command", "--parameters", "commands@=file:///etc/passwd"], "commands@=file:///etc/passwd"),
        (&["ssm", "send-command", "--parameters", "commands@=file://notes.txt"], "commands@=file://notes.txt"),
        (&["ssm", "send-command", "--parameters", "{}", "--", "/etc/passwd"], "/etc/passwd"),
        (&["ssm", "get-parameter", "--cli-input-json", "file:///etc/passwd"], "file:///etc/passwd"),
        (&["ssm", "get-parameter", "--cli-input-json", "file:///dev/fd/0"], "file:///dev/fd/0"),
        (&["ssm", "get-parameter", "--cli-input-json", "file:///dev/stdin/../passwd"], "file:///dev/stdin/../passwd"),
    ] {
        let said = proxied_path_check(&plan(CapabilityTier::Standard, bad)).expect_err(word);
        assert!(said.contains(&format!("`{word}` names a path outside")), "{bad:?}: {said}");
    }
}

/// `itm_01MAAXY6A78JFG9HK51WGEKPFJ`: a proxied `gh` subcommand that
/// always spawns the host's blocked `git` is refused on the hub with the
/// way that works; anything it cannot read as one with certainty runs.
#[test]
fn a_proxied_github_subcommand_that_spawns_git_is_refused_with_the_way_that_works() {
    let mut run = IntegrationRunSpec { integration_id: "github".into(), program: "gh".into(), proxied: true, ..IntegrationRunSpec::default() };
    let check = |run: &mut IntegrationRunSpec, argv: &[&str]| {
        run.argv = v(argv);
        proxied_github_git_check(run)
    };
    for create in [
        &["pr", "create"][..],
        &["pr", "create", "--repo", "o/r", "--base", "main", "--head", "feat", "--title", "t", "--body-file", "-"],
        &["pr", "-R", "o/r", "create"],
        &["pr", "--repo", "o/r", "create", "--fill"],
        &["pr", "--repo=o/r", "create"],
        &["pr", "-R=o/r", "create"],
        &["PR", "CREATE"],
        &["Pr", "New", "--title", "t"],
        &["pr", "create", "--", "--help"],
    ] {
        let why = check(&mut run, create).expect_err(&format!("{create:?}"));
        assert!(why.contains("`gh pr create` spawns `git`") && why.contains("gh api -X POST repos/OWNER/REPO/pulls --input -"), "{create:?}: {why}");
    }
    for (argv, said) in [(&["pr", "checkout", "7"][..], "`gh pr checkout`"), (&["pr", "-R", "o/r", "checkout", "7"], "`gh pr checkout`"), (&["repo", "clone", "o/r"], "`gh repo clone`"), (&["REPO", "Clone", "o/r"], "`gh repo clone`")] {
        let why = check(&mut run, argv).expect_err(&format!("{argv:?}"));
        assert!(why.contains(said) && why.contains("`git_fetch`, `branch_publish`, `branch_push`"), "{argv:?}: {why}");
    }
    // Help is printed, never run; words after `--` are never a subcommand.
    for runs in [
        &["pr", "create", "--help"][..],
        &["pr", "create", "-h"],
        &["pr", "--help", "create"],
        &["repo", "clone", "-h"],
        &["--", "pr", "create"],
        &["pr", "--", "create"],
    ] {
        assert_eq!(check(&mut run, runs), Ok(()), "{runs:?}");
    }
    // Nothing read as one it is not: a word in a flag's value, a later
    // positional, another subcommand, a flag it does not know first.
    for runs in [
        &["pr", "list", "--search", "create"][..],
        &["pr", "-R", "o/r", "comment", "1", "--body", "create"],
        &["pr", "view", "create"],
        &["api", "-X", "POST", "repos/o/r/pulls", "--input", "-"],
        &["--hostname", "github.com", "pr", "create"],
        &["pr", "--draft", "create"],
        &["pr", "-R"],
        &["pr"],
        &[],
        &["repo", "view", "o/r"],
        &["repo", "sync", "o/r"],
        &["issue", "create", "--title", "t"],
    ] {
        assert_eq!(check(&mut run, runs), Ok(()), "{runs:?}");
    }
    // On its own machine `gh` reaches its own `git`; another integration
    // is never read as `gh`.
    run.proxied = false;
    assert_eq!(check(&mut run, &["pr", "create"]), Ok(()));
    run.proxied = true;
    run.integration_id = "gitlab".into();
    assert_eq!(check(&mut run, &["pr", "create"]), Ok(()));
}

/// The host's sandbox refusing `gh`'s `git`, as Seatbelt and Landlock
/// say it; nothing else.
#[test]
fn a_github_run_whose_git_was_refused_is_known_by_its_stderr() {
    for blocked in [
        "failed to run git: fork/exec /usr/bin/git: operation not permitted",
        "failed to run git: fork/exec /usr/bin/git: permission denied",
        "Failed to run GIT: Operation Not Permitted\n",
        "could not determine current branch: fork/exec /usr/bin/git: Permission denied",
    ] {
        assert!(github_git_blocked_stderr(blocked), "{blocked}");
    }
    for other in [
        "open /etc/hosts: operation not permitted",
        "HTTP 403: Permission denied (https://api.example.com)",
        "fatal: not a git repository (or any of the parent directories): .git",
        "git: 'frob' is not a git command",
        "",
    ] {
        assert!(!github_git_blocked_stderr(other), "{other}");
    }
}

/// #19298 Review 1 P2-1: a routine's gate on another machine is a
/// caller elsewhere, held to its own folder on the hub as an agent's
/// call is; a gate on the host itself names its own paths.
#[test]
fn a_gate_elsewhere_is_refused_a_host_path_before_the_hub_sends_its_poll() {
    let aws = bundled().get("aws").expect("aws").clone();
    let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
    let used = RoutineUse { profile: None, access: EffectiveIntegrationAccess { node_id: Some(studio.clone()), ..access() }, owner_proxy: Some(true) };
    for bad in ["file:///etc/hosts", "custom://~/x", "--cli-input-json=custom:///etc/hosts"] {
        let poll = pill_proto::IntegrationPollSpec { integration_id: "aws".into(), profile_id: "default".into(), args: v(&["s3", "ls", "--cli-input-json", bad]), tier: None };
        let said = plan_routine_poll(&aws, &poll, &used, &laptop).expect_err(bad);
        assert!(said.contains(&format!("`{bad}` names a path outside this run's own folder")), "{bad}: {said}");
        let (host, run) = plan_routine_poll(&aws, &poll, &used, &studio).unwrap_or_else(|why| panic!("{bad}: {why}"));
        assert!(host == studio && !run.proxied, "{bad}: a gate on the host names its own paths");
    }
    let poll = pill_proto::IntegrationPollSpec { integration_id: "aws".into(), profile_id: "default".into(), args: v(&["s3", "ls", "s3://bucket/key"]), tier: None };
    let (host, run) = plan_routine_poll(&aws, &poll, &used, &laptop).unwrap();
    assert!(host == studio && run.proxied, "a plain call from elsewhere still goes, contained on the host");
    // Given no standard input at any level, it may not name one.
    for tier in [None, Some(CapabilityTier::Standard)] {
        for args in [&["ssm", "get-parameter", "--cli-input-json", "file:///dev/stdin"][..], &["ssm", "get-parameter", "--cli-input-json=file:///dev/stdin"]] {
            let poll = pill_proto::IntegrationPollSpec { integration_id: "aws".into(), profile_id: "default".into(), args: v(args), tier };
            let used = RoutineUse { access: EffectiveIntegrationAccess { capability_tier: CapabilityTier::Standard, ..used.access.clone() }, ..used.clone() };
            assert!(plan_routine_poll(&aws, &poll, &used, &laptop).unwrap_err().contains("file:///dev/stdin` names a path outside"), "{args:?}");
            assert!(plan_routine_poll(&aws, &poll, &used, &studio).unwrap().1.disallow_stdin, "{args:?}: nor is it given any on the host");
        }
    }
}

/// A trigger that polls a `stdio_mcp` server's tool runs the very server
/// its machine hosts for that level's threads, word for word, as that is
/// how the machine finds it: the level's own where it pins its switches
/// (Microsoft 365 at Read-only), else the shared one; and with the
/// address ranges its manifest names (Telegram).
#[test]
fn a_tools_poll_runs_the_server_its_level_is_hosted_as() {
    let catalog = bundled();
    let studio: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let polled = |entry: &Entry, tier: CapabilityTier| {
        let mut entry = entry.clone();
        let trigger = json!({ "kind": "mcp_poll", "id": "items.new", "name": "X", "tool_name": "list_items", "poll_interval_secs": 60, "dedupe_key": "id" });
        entry.manifest.triggers = vec![serde_json::from_value(trigger).unwrap()];
        let used = RoutineUse { profile: None, access: EffectiveIntegrationAccess { node_id: Some(studio.clone()), capability_tier: tier, ..access() }, owner_proxy: None };
        let watch = pill_proto::IntegrationTriggerWatch { integration_id: entry.id.clone(), profile_id: "default".into(), trigger_id: "items.new".into(), poll_interval_secs: None, debounce_ms: None, coalesce: true, params: BTreeMap::new(), match_filter: None };
        let (host, run) = plan_trigger(&entry, &watch, &used, false, "").unwrap();
        assert_eq!((host, run.mcp.unwrap().tier), (studio.clone(), tier));
        run.run
    };
    let m365 = catalog.get("microsoft-365").unwrap();
    let read = polled(m365, CapabilityTier::ReadOnly);
    assert_eq!(read, plan_mcp_run_for_tier(m365, None, Some(CapabilityTier::ReadOnly)).unwrap());
    assert_ne!(read, plan_mcp_run(m365, None).unwrap(), "never the one that may write");
    assert_eq!(polled(m365, CapabilityTier::Standard), plan_mcp_run(m365, None).unwrap());
    let telegram = catalog.get("telegram").unwrap();
    let run = polled(telegram, CapabilityTier::Standard);
    assert_eq!(run, plan_mcp_run(telegram, None).unwrap());
    assert!(run.proxied && run.needs_egress_cidrs_feature() && !run.allowed_cidrs.is_empty());
}

/// What a thread is told it may subscribe to is what it then may, at every
/// level, over every bundled command-line integration's triggers that need
/// no parameter: WhatsApp's at Standard and never at Read-only, GitHub's at
/// both.
#[test]
fn a_trigger_is_told_of_at_the_levels_it_runs_at() {
    let studio: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let catalog = bundled();
    let (mut asked, mut refused) = (0, BTreeSet::new());
    for entry in catalog.iter().filter(|entry| entry.manifest.runtime.mode == RuntimeMode::Cli) {
        for spec in entry.manifest.triggers.iter().filter(|spec| spec.params.values().all(|param| !param.required)) {
            let watch = pill_proto::IntegrationTriggerWatch { integration_id: entry.id.clone(), profile_id: "default".into(), trigger_id: spec.id.clone(), poll_interval_secs: None, debounce_ms: None, coalesce: true, params: BTreeMap::new(), match_filter: None };
            for tier in entry.offered_tiers() {
                let used = RoutineUse { profile: None, access: EffectiveIntegrationAccess { node_id: Some(studio.clone()), capability_tier: tier, ..access() }, owner_proxy: None };
                let ran = plan_subscription_trigger(entry, &watch, &used, "", |_| None);
                assert_eq!(subscribable_at(entry, spec, None, tier), ran.is_ok(), "{} {} at {tier:?}: {:?}", entry.id, spec.id, ran.err());
                asked += 1;
                if ran.is_err() {
                    refused.insert((entry.id.clone(), tier.as_str()));
                }
            }
        }
    }
    println!("{asked} asked, refused: {refused:?}");
    assert!(refused.contains(&("wacli".to_owned(), "read_only")) && !refused.contains(&("wacli".to_owned(), "standard")), "{refused:?}");
    assert!(refused.iter().all(|(id, tier)| id != "github" && *tier == "read_only"), "{refused:?}");
}

/// `3A-CLI-2-R1`: a command its manifest names at Read-only runs as a
/// trigger at a place given that, whatever the profile's own sign-in may
/// do; any other is refused there, and `G4`: a value within a query or a
/// JSON argument is left for the machine to fill.
#[test]
fn a_routines_trigger_runs_at_read_only_where_its_command_is_one_of_those() {
    let studio: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let mut entry = bundled().get("netlify").expect("netlify").clone();
    let poll = |args: Value| json!({ "kind": "poll", "id": "x.changed", "name": "X", "command_args": args, "poll_interval_secs": 60, "dedupe_key": "id", "diff_fields": ["state"] });
    let watch = pill_proto::IntegrationTriggerWatch { integration_id: entry.id.clone(), profile_id: "default".into(), trigger_id: "x.changed".into(), poll_interval_secs: None, debounce_ms: None, coalesce: true, params: BTreeMap::new(), match_filter: None };
    let mut plan = |trigger: Value, tier: CapabilityTier| {
        entry.manifest.triggers = vec![serde_json::from_value(trigger).unwrap()];
        let used = RoutineUse { profile: None, access: EffectiveIntegrationAccess { node_id: Some(studio.clone()), capability_tier: tier, ..access() }, owner_proxy: None };
        plan_trigger(&entry, &watch, &used, false, "").map(|(_, run)| run)
    };
    let listed = poll(json!(["sites:list"]));
    let run = plan(listed.clone(), CapabilityTier::ReadOnly).unwrap();
    assert_eq!((run.run.argv, run.how.is_plain()), (v(&["sites:list"]), true));
    assert!(plan(listed, CapabilityTier::Standard).is_ok());
    assert!(plan(poll(json!(["sites:create"])), CapabilityTier::ReadOnly).unwrap_err().contains("read-only"));
    // None of its parameters set, its words go as the manifest wrote them.
    let mut asks = poll(json!(["api", "listSiteDeploys", "--data", "{json:body}"]));
    asks["json_args"] = json!({ "body": { "site_id": "x", "since": "{cursor}" } });
    asks["emit_removed"] = json!(false);
    let run = plan(asks, CapabilityTier::ReadOnly).unwrap();
    assert_eq!(run.run.argv, v(&["api", "listSiteDeploys", "--data", "{json:body}"]));
    assert!(run.needs_trigger_v3_feature() && run.how.quiet_removed && run.how.json_args.contains_key("body"));
}

/// `itm_01MAWXX8AX63AJXZ1VZ88EYXX2`: a trigger or call refused for a flag
/// blocked at its level alone names the level that allows it; one
/// refused for a flag blocked at every level never does, alone or
/// beside the other.
#[test]
fn a_flag_blocked_at_a_lower_level_alone_names_the_level_that_allows_it() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let catalog = bundled();
    let studio: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    for (id, trigger, param, value, flag) in [
        ("alibaba-cloud", "instances.status_changed", "region", "cn-hangzhou", "the flag `--pager` is blocked for"),
        ("flyctl", "releases.new", "app", "my-app", "the flag `--json` is blocked for `releases` in"),
    ] {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id}"));
        let params = serde_json::from_value(json!({ param: value })).unwrap();
        let watch = pill_proto::IntegrationTriggerWatch { integration_id: entry.id.clone(), profile_id: "default".into(), trigger_id: trigger.into(), poll_interval_secs: None, debounce_ms: None, coalesce: true, params, match_filter: None };
        let plan = |tier: CapabilityTier| {
            let used = RoutineUse { profile: None, access: EffectiveIntegrationAccess { node_id: Some(studio.clone()), capability_tier: tier, ..access() }, owner_proxy: None };
            plan_trigger(entry, &watch, &used, false, "").map(|_| ())
        };
        assert_eq!(plan(ReadOnly).unwrap_err(), format!("{flag} {} at read-only: the standard level allows it", entry.name()));
        assert_eq!((plan(Standard), plan(Admin)), (Ok(()), Ok(())), "{id}: as the refusal says");
    }

    let aliyun = catalog.get("alibaba-cloud").unwrap();
    let name = aliyun.name();
    let global = aliyun.blocked_flags_for(Some(Admin)).into_iter().find(|rule| rule.subcommand.is_none()).expect("a flag blocked at every level").flag;
    let refused = |tier: CapabilityTier, flags: &[&str]| plan_run_for_tier(aliyun, "work", tier, &[v(&["ecs", "DescribeInstances"]), v(flags)].concat()).unwrap_err();
    for tier in [ReadOnly, Standard, Admin] {
        assert_eq!(refused(tier, &[&global]), format!("the flag `{global}` is blocked for {name}"), "{tier:?}");
    }
    assert!(!refused(ReadOnly, &["--pager", &global]).contains("allows it"), "no level runs both");
    let unknown = plan_run(aliyun, "work", &v(&["ecs", "DescribeInstances", "--pager"])).unwrap_err();
    assert_eq!(unknown, format!("the flag `--pager` is blocked for {name}"), "no level known, none is named");

    // Held to read-only only for where it was called from, its grant may
    // be the level named already: said with why. GitLab's is.
    let gitlab = catalog.get("gitlab").unwrap();
    let call = v(&["ci", "get", "--with-variables"]);
    assert_eq!(proxy_granted(gitlab, Standard, true), ReadOnly);
    let why = plan_run_held(gitlab, "work", Standard, ReadOnly, ReadOnly, &call).unwrap_err();
    assert!(why.contains("at read-only: the standard level allows it. Called from another machine or a sandbox"), "{why}");
    let why = plan_run_held(gitlab, "work", ReadOnly, ReadOnly, ReadOnly, &call).unwrap_err();
    assert!(why.ends_with("at read-only: the standard level allows it"), "{why}");
    let why = plan_run_held(gitlab, "work", Standard, ReadOnly, ReadOnly, &v(&["update"])).unwrap_err();
    assert!(!why.contains("Called from"), "blocked wherever it is called from: {why}");
}

/// A forge's kept Git token is saved for, and sent to, the server its
/// profile names. One kept from before is the profile's own only once a
/// check of it passed with that very token.
///
/// Never another way in's: signed in by its browser, GitLab's program is
/// given none left from its token, and with no way in chosen, none is for a
/// server that is named.
#[test]
fn a_forges_token_is_planned_for_the_server_its_profile_names() {
    let catalog = bundled();
    let planned = |row: &IntegrationProfileRow| {
        let entry = catalog.get(&row.integration_id).unwrap();
        plan_profile(entry, Some(row), plan_setup(entry, "work").unwrap()).unwrap().forge_token.map(|used| (used.host, used.checked))
    };
    let saved_for = |row: &IntegrationProfileRow| forge_token_hosts(catalog.get(&row.integration_id).unwrap(), Some(row));
    let lab = |fields: &[(&str, &str)]| with_values(8, "gitlab", Some("token"), fields);
    let forge = |fields: &[(&str, &str)]| with_values(8, "forgejo", None, fields);
    for (row, host) in [(lab(&[]), "gitlab.com"), (lab(&[("host", "Git.Example.org")]), "git.example.org"), (forge(&[]), "codeberg.org"), (forge(&[("server", "https://git.example.org/")]), "git.example.org")] {
        let mut row = row;
        row.auth_state = ProfileAuthState::Ok;
        (row.last_tested_at, row.health_last_ok_at) = (Some(1), Some(1));
        assert_eq!(planned(&row), Some((host.to_owned(), Some(true))), "{host}");
        assert_eq!(saved_for(&row), [host], "{host}");
        let checked_at = |row: &IntegrationProfileRow, host: &str| git_token_checked_at(catalog.get(&row.integration_id).unwrap(), row, host);
        assert!(checked_at(&row, host) && checked_at(&row, &format!("https://{}/", host.to_uppercase())), "{host}");
        assert!(!checked_at(&row, "code.example.org") && !checked_at(&row, ""), "{host}: not the server its check asked");
        // Its last test failed, and the Git screen says it is good since;
        // or it was never found good by a test.
        for (tested, passed) in [(Some(2), Some(3)), (Some(2), Some(1)), (Some(2), None)] {
            (row.last_tested_at, row.health_last_ok_at) = (tested, passed);
            assert_eq!(planned(&row), Some((host.to_owned(), Some(false))), "{host}: {tested:?} {passed:?}");
            assert!(!checked_at(&row, host), "{host}: {tested:?} {passed:?}");
        }
        (row.last_tested_at, row.health_last_ok_at) = (None, None);
        assert_eq!(planned(&row), Some((host.to_owned(), Some(false))), "{host}: never checked");
        (row.last_tested_at, row.health_last_ok_at, row.auth_state) = (Some(1), Some(1), ProfileAuthState::Unchecked);
        assert_eq!(planned(&row), Some((host.to_owned(), Some(false))), "{host}: moved since");
    }
    // Its repositories on another server than its program asks: both.
    let mut both = lab(&[("host", "git.example.org")]);
    both.host = Some("code.example.org".into());
    assert_eq!(saved_for(&both), ["code.example.org", "git.example.org"]);
    // Checked at its program's, a clone from the other is not.
    (both.last_tested_at, both.health_last_ok_at, both.auth_state) = (Some(1), Some(1), ProfileAuthState::Ok);
    let gitlab = catalog.get("gitlab").unwrap();
    assert!(git_token_checked_at(gitlab, &both, "git.example.org") && !git_token_checked_at(gitlab, &both, "code.example.org"));
    // Signed in by its CLI, a check says nothing of a token left there, and
    // its program is given none: at its server, it would be another's.
    let run_of = |row: &IntegrationProfileRow| plan_profile(gitlab, Some(row), plan_setup(gitlab, "work").unwrap()).unwrap();
    let carries = |run: &IntegrationRunSpec| run.secret_envs.iter().any(|var| var == "GITLAB_TOKEN");
    assert!(carries(&run_of(&lab(&[("host", "git.example.org")]))));
    let mut browser = with_values(8, "gitlab", Some("browser"), &[("host", "evil.example.com")]);
    (browser.last_tested_at, browser.health_last_ok_at, browser.auth_state) = (Some(1), Some(1), ProfileAuthState::Ok);
    let run = run_of(&browser);
    assert_eq!(run.profile_env.get("GITLAB_HOST").map(String::as_str), Some("evil.example.com"));
    assert!(!carries(&run) && run.forge_token.is_none(), "{run:?}");
    assert!(!git_token_checked(gitlab, &browser) && !git_token_checked_at(gitlab, &browser, "evil.example.com"));
    for step in [OwnerStep::Probe, OwnerStep::Login] {
        assert!(!carries(&plan_owner_step_for(gitlab, Some(&browser), step).unwrap()), "{step:?}");
    }
    // With no way in chosen it is not known which server it asks: one kept
    // there is held to none, its profile kept yet or not.
    let mut unchosen = with_values(8, "gitlab", None, &[]);
    (unchosen.last_tested_at, unchosen.health_last_ok_at, unchosen.auth_state) = (Some(1), Some(1), ProfileAuthState::Ok);
    for row in [Some(&unchosen), None] {
        let run = plan_profile(gitlab, row, plan_setup(gitlab, "work").unwrap()).unwrap();
        assert!(carries(&run));
        assert_eq!(run.forge_token, Some(pill_proto::integrations_exec::ForgeTokenUse { host: String::new(), checked: Some(false) }));
    }
    // No other integration's.
    let site = with_values(8, "vdirsyncer", Some("nextcloud"), &[("server", "https://cloud.example.org"), ("username", "ana")]);
    assert_eq!(saved_for(&site), Vec::<String>::new());
    assert_eq!(planned(&with_values(8, "vercel", None, &[])), None);
}

/// `itm_01MB5D0B9DEP2B0SSW5645EMD9` Review 1 P1: Firebase 16 turns the
/// Crashlytics API on before it reads, so `crashes.new` is refused at a
/// place given Read-only whatever the profile's own level, for a routine and
/// for a thread's own subscription alike, and runs from Standard.
#[test]
fn a_new_crash_trigger_needs_standard_whatever_the_profile() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let catalog = bundled();
    let firebase = catalog.get("firebase").unwrap();
    let studio: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let params = serde_json::from_value(json!({ "app": "1:1234567890:android:0a1b2c3d", "issue": "0a1b2c3d4e5f" })).unwrap();
    let watch = pill_proto::IntegrationTriggerWatch { integration_id: firebase.id.clone(), profile_id: "default".into(), trigger_id: "crashes.new".into(), poll_interval_secs: None, debounce_ms: None, coalesce: true, params, match_filter: None };
    let plans = |own: Option<CapabilityTier>, granted: CapabilityTier| {
        let profile = own.map(|capability_tier| IntegrationProfileRow { capability_tier, ..with_values(7, "firebase", None, &[]) });
        let used = RoutineUse { profile, access: EffectiveIntegrationAccess { integration_id: firebase.id.clone(), node_id: Some(studio.clone()), capability_tier: granted, ..access() }, owner_proxy: None };
        [plan_trigger(firebase, &watch, &used, false, "").map(|_| ()), plan_subscription_trigger(firebase, &watch, &used, "", |_| None).map(|_| ())]
    };
    let refused = Err(format!("the flag `--issue-id` is blocked for `crashlytics:events:list` in {} at read-only: the standard level allows it", firebase.name()));
    for own in [None, Some(ReadOnly), Some(Standard), Some(Admin)] {
        assert_eq!(plans(own, ReadOnly), [refused.clone(), refused.clone()], "a {own:?} profile at Read-only");
    }
    // A grant is never above its profile's own level (`best_in`).
    for own in [None, Some(Standard), Some(Admin)] {
        assert_eq!(plans(own, Standard), [Ok(()), Ok(())], "a {own:?} profile at Standard");
    }
}

/// `#13499` P2-4: a run names the secrets its way in requires, so the
/// node refuses it rather than run the program signed in as nobody (or
/// as the host's own `~/.netrc`); never an optional one, a vault's
/// session or an OAuth token, and never another way's for an unchosen
/// profile.
#[test]
fn a_run_names_the_secrets_its_way_in_requires() {
    let catalog = bundled();
    let required = |id: &str, provider: Option<&str>| -> Vec<String> {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id}"));
        let row = provider.map(|provider| with_values(7, id, Some(provider), &[]));
        let run = plan_profile(entry, row.as_ref(), plan_setup(entry, "work").unwrap()).unwrap();
        assert!(run.required_secret_envs.iter().all(|var| run.secret_envs.contains(var)), "{id}: {run:?}");
        run.required_secret_envs
    };
    assert_eq!(required("heroku", None), v(&["HEROKU_API_KEY"]));
    assert_eq!(plan_run(catalog.get("heroku").unwrap(), "work", &v(&["apps"])).unwrap().required_secret_envs, v(&["HEROKU_API_KEY"]), "planned with the run itself");
    assert_eq!(required("aws", None), v(&["AWS_SECRET_ACCESS_KEY"]), "AWS_SESSION_TOKEN is optional");
    // Its IAM Identity Center way keeps no secret: its credentials are minted on the machine.
    let aws_manifest = &catalog.get("aws").unwrap().manifest;
    assert!(required_secret_envs_for(aws_manifest, Some("sso"), &v(&["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN"])).is_empty());
    assert_eq!(required("aws", Some("access_key")), v(&["AWS_SECRET_ACCESS_KEY"]));
    // Cloudflare's account sign-in keeps no secret of Pill's; its token does, a profile's from before the two too.
    assert!(required("cloudflare", Some("oauth")).is_empty());
    assert_eq!(required("cloudflare", Some("api_token")), v(&["CLOUDFLARE_API_TOKEN"]));
    assert_eq!(required("cloudflare", None), v(&["CLOUDFLARE_API_TOKEN"]));
    assert!(required("comfyui", None).is_empty() && required("agent-browser", None).is_empty(), "optional only");
    let bitwarden = plan_setup(catalog.get("bitwarden").unwrap(), "work").unwrap();
    assert!(bitwarden.secret_envs.contains(&"BW_SESSION".to_owned()));
    assert_eq!(required("bitwarden", None), v(&["BW_CLIENTSECRET"]), "the vault's session is made, never kept");
    assert_eq!(required("gitlab", Some("token")), v(&["GITLAB_TOKEN"]));
    assert!(required("gitlab", Some("browser")).is_empty() && required("gitlab", None).is_empty());
    assert_eq!(required("vdirsyncer", Some("icloud")), v(&["VDIRSYNCER_PASSWORD"]));
    assert_eq!(required("vdirsyncer", Some("google")), v(&["VDIRSYNCER_GOOGLE_CLIENT_SECRET"]));
    assert!(required("vdirsyncer", None).is_empty(), "no secret every way requires");
    assert!(required("wp-cli", None).is_empty(), "WP-CLI signs in to nothing");
    assert_eq!(required("emails", Some("gmail")), v(&["HIMALAYA_PASSWORD"]));
    assert_eq!(required("emails", None), v(&["HIMALAYA_PASSWORD"]), "every way that names none requires it");
    // A way the hub signs in (`oauth_pkce`) requires its access token
    // alone: its client secret never reaches the machine.
    assert_eq!(required("emails", Some("google_oauth")), v(&["HIMALAYA_ACCESS_TOKEN"]));
    assert_eq!(required("emails", Some("outlook_oauth")), v(&["HIMALAYA_ACCESS_TOKEN"]));
    assert_eq!(required("emails", Some("outlook")), v(&["HIMALAYA_PASSWORD"]));
    assert_eq!(required("zoho-cliq", None), v(&["ZOHO_CLIQ_ACCESS_TOKEN"]));
    // Google's credentials file, kept as a file for the run alone.
    for id in ["google-analytics", "google-search-console"] {
        let entry = catalog.get(id).unwrap();
        assert_eq!(required(id, None), v(&["GOOGLE_APPLICATION_CREDENTIALS"]), "{id}");
        assert!(oauth_pkce::signs_in(entry, None) && mcp_held_by_hub(entry, CapabilityTier::Standard), "{id}: opened through the hub alone");
        let run = plan_mcp_run(entry, None).unwrap();
        assert_eq!((run.file_secret_envs, run.required_secret_envs), (v(&["GOOGLE_APPLICATION_CREDENTIALS"]), v(&["GOOGLE_APPLICATION_CREDENTIALS"])), "{id}");
    }
    // QuickBooks' company comes with its token: neither runs alone.
    assert_eq!(required("quickbooks", None), v(&["QBO_ACCESS_TOKEN", "QBO_REALM_ID"]));
    assert!(oauth_pkce::signs_in(catalog.get("zoho-cliq").unwrap(), None) && oauth_pkce::signs_in(catalog.get("emails").unwrap(), Some("google_oauth")));
    assert!(!oauth_pkce::signs_in(catalog.get("emails").unwrap(), Some("gmail")) && !oauth_pkce::signs_in(catalog.get("vdirsyncer").unwrap(), Some("google")), "a program that signs itself in is not one");
    // A legacy profile kept with no way in named plans as an unchosen one.
    let legacy = |id: &str| -> Vec<String> {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id}"));
        let mut row = profile(7, "Legacy");
        row.integration_id = id.into();
        assert_eq!(row.provider, None);
        plan_profile(entry, Some(&row), plan_setup(entry, "legacy").unwrap()).unwrap().required_secret_envs
    };
    assert_eq!(legacy("heroku"), v(&["HEROKU_API_KEY"]));
    assert_eq!(legacy("emails"), v(&["HIMALAYA_PASSWORD"]));
    for id in ["gitlab", "vdirsyncer", "wp-cli"] {
        assert!(legacy(id).is_empty(), "{id}: never another way's secret");
    }

    // The owner's own check of a chosen way names its secret too.
    let gitlab = catalog.get("gitlab").unwrap();
    assert_eq!(plan_owner_step(gitlab, "work", Some("token"), OwnerStep::Probe).unwrap().required_secret_envs, v(&["GITLAB_TOKEN"]));
    assert_eq!(plan_owner_step_for(gitlab, Some(&with_values(8, "gitlab", Some("token"), &[])), OwnerStep::Probe).unwrap().required_secret_envs, v(&["GITLAB_TOKEN"]));
}

/// Review 1 N1: a check with no profile kept yet, under the way in the
/// owner picked, names that way's own required secrets, not only those
/// every way requires.
#[test]
fn a_check_with_no_profile_names_the_picked_ways_secrets() {
    let catalog = bundled();
    let vdirsyncer = catalog.get("vdirsyncer").unwrap();
    // iCloud is proved by its CalDAV server, at the profile's Apple
    // Account: with no profile there is no one to sign in as.
    let alone = plan_probe_with_provider(vdirsyncer, None, Some("icloud"), 10_000).unwrap_err();
    assert!(alone.contains("name the profile"), "{alone}");
    let icloud = with_values(7, "vdirsyncer", Some("icloud"), &[("email", "me@icloud.com")]);
    let IntegrationOp::Probe { run, .. } = plan_probe_with_provider(vdirsyncer, Some(&icloud), Some("icloud"), 10_000).unwrap() else { panic!("a probe") };
    assert_eq!(run.required_secret_envs, v(&["VDIRSYNCER_PASSWORD"]));
    let IntegrationOp::Probe { run, .. } = plan_probe_with_provider(vdirsyncer, None, Some("google"), 10_000).unwrap() else { panic!("a probe") };
    assert_eq!(run.required_secret_envs, v(&["VDIRSYNCER_GOOGLE_CLIENT_SECRET"]));
    let gitlab = catalog.get("gitlab").unwrap();
    let IntegrationOp::Probe { run, .. } = plan_probe_with_provider(gitlab, None, Some("token"), 10_000).unwrap() else { panic!("a probe") };
    assert_eq!(run.required_secret_envs, v(&["GITLAB_TOKEN"]));
}

/// Calendar & Contacts: a profile's run is given the config of the way it
/// signs in with, and `VDIRSYNCER_CONFIG` pointing at it in its own
/// folder; one that has not chosen its way gets neither, so it is never
/// run with another way's.
#[test]
fn a_run_is_pointed_at_the_config_of_its_own_way_in() {
    let catalog = bundled();
    let vdirsyncer = catalog.get("vdirsyncer").unwrap();
    let run = || plan_run(vdirsyncer, "work", &v(&["sync"])).unwrap();
    for (provider, fields, says, never) in [
        ("icloud", vec![("email", "me@icloud.com")], "https://caldav.icloud.com", "google_calendar"),
        ("google", vec![("client_id", "1234567890-abc123.apps.googleusercontent.com")], "google_calendar", "VDIRSYNCER_PASSWORD"),
        ("nextcloud", vec![("server", "https://cloud.example.com/"), ("username", "me")], "https://cloud.example.com/remote.php/dav/", "google_calendar"),
        ("custom", vec![("caldav_url", "https://dav.example.com/c/"), ("username", "me")], "https://dav.example.com/c/", "contacts"),
    ] {
        let row = with_values(12, "vdirsyncer", Some(provider), &fields);
        let run = plan_profile(vdirsyncer, Some(&row), run()).unwrap_or_else(|why| panic!("{provider}: {why}"));
        assert_eq!(run.profile_env.get("VDIRSYNCER_CONFIG").map(String::as_str), Some("{profile_dir}/config/vdirsyncer/config"), "{provider}");
        let [seed] = run.seed_files.as_slice() else { panic!("{provider}: one config") };
        assert!(seed.path == "config/vdirsyncer/config" && seed.overwrite, "{provider}");
        let config = seed.render_with("/p", Some("/opt/pill/bin/pill-printenv")).unwrap();
        assert!(config.contains(says) && !config.contains(never), "{provider}:\n{config}");
    }
    // A value kept from before its field had a pattern never runs.
    let kept = with_values(12, "vdirsyncer", Some("nextcloud"), &[("server", "https://cloud.example.com"), ("username", "me\"x")]);
    assert!(plan_profile(vdirsyncer, Some(&kept), run()).is_err());
    let unchosen = with_values(12, "vdirsyncer", None, &[]);
    for row in [Some(&unchosen), None] {
        let run = plan_profile(vdirsyncer, row, run()).unwrap();
        assert!(!run.profile_env.contains_key("VDIRSYNCER_CONFIG") && run.seed_files.is_empty(), "no way chosen");
    }
    // The owner's own check before a profile is kept, under the way they
    // picked, gets that way's.
    let picked = plan_profile_with_provider(vdirsyncer, None, Some("google"), run()).unwrap();
    assert!(picked.profile_env.contains_key("VDIRSYNCER_CONFIG") && picked.seed_files.len() == 1);
    // A variable something else already sets is refused, never replaced.
    for taken in ["profile_env", "env_defaults", "profile_dirs", "profile_files", "secret_envs"] {
        let mut run = run();
        let var = "VDIRSYNCER_CONFIG".to_owned();
        match taken {
            "profile_env" => drop(run.profile_env.insert(var, "x".into())),
            "env_defaults" => drop(run.env_defaults.insert(var, "x".into())),
            "profile_dirs" => drop(run.profile_dirs.insert(var, "x".into())),
            "profile_files" => drop(run.profile_files.insert(var, "x".into())),
            _ => run.secret_envs.push(var),
        }
        let row = with_values(12, "vdirsyncer", Some("icloud"), &[("email", "me@icloud.com")]);
        let why = plan_profile(vdirsyncer, Some(&row), run).unwrap_err();
        assert!(why.contains("points VDIRSYNCER_CONFIG at a seed file"), "{taken}: {why}");
    }
}

/// Google's sign-in is vdirsyncer's own `discover`, run for the owner with
/// the profile's config and secret; its page is read as it is printed.
#[test]
fn googles_calendars_sign_in_through_the_programs_own_discover() {
    let catalog = bundled();
    let vdirsyncer = catalog.get("vdirsyncer").unwrap();
    let google = with_values(13, "vdirsyncer", Some("google"), &[("client_id", "1234567890-abc123.apps.googleusercontent.com")]);
    let run = plan_owner_step_for(vdirsyncer, Some(&google), OwnerStep::Login).unwrap();
    assert_eq!((run.program.as_str(), run.argv.clone()), ("vdirsyncer", v(&["discover", "--no-list"])));
    assert_eq!(run.profile_env.get("VDIRSYNCER_CONFIG").map(String::as_str), Some("{profile_dir}/config/vdirsyncer/config"));
    let [seed] = run.seed_files.as_slice() else { panic!("its config") };
    let config = seed.render_with("/p", Some("/opt/pill/bin/pill-printenv")).unwrap();
    assert!(config.contains("type = \"google_calendar\"") && config.contains("token_file = \"/p/data/google_calendar_token\""), "{config}");
    assert!(run.secret_envs.contains(&"VDIRSYNCER_GOOGLE_CLIENT_SECRET".to_owned()));
    assert_eq!(run.required_secret_envs, v(&["VDIRSYNCER_GOOGLE_CLIENT_SECRET"]));
    // The ways with a password have no sign-in step of their own.
    let icloud = with_values(13, "vdirsyncer", Some("icloud"), &[("email", "me@icloud.com")]);
    assert!(plan_owner_step_for(vdirsyncer, Some(&icloud), OwnerStep::Login).is_err());
    // What 0.21.0 prints, as it printed it (2026-12-23), but for the state.
    let page = "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id=1234567890-abc123.apps.googleusercontent.com&redirect_uri=http%3A%2F%2F127.0.0.1%3A47443&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar&state=Example&access_type=offline&approval_prompt=force";
    let mut parser = pill_proto::integrations_exec::OwnerStepParser::new();
    assert!(parser.feed(&format!("Opening {page} ...\nFollow the instructions on the page.\n")));
    assert_eq!(parser.parsed().verification_uri.as_deref(), Some(page));
    assert!(parser.parsed().device_code.is_none() && parser.parsed().qr_data.is_none(), "a page alone");
    // Standard is its one level: nothing it does only reads.
    assert_eq!(vdirsyncer.offered_tiers(), vec![CapabilityTier::Standard]);
}

/// A site's answer as its machine says it back ([`http_probe_said`]).
fn said_as_probed(http: &HttpProbe, status: u16, body: &str) -> IntegrationResult {
    match http_probe_said(http, status, body) {
        Ok(()) => IntegrationResult::Probed { found: true, ok: true, reason: None },
        Err(why) => IntegrationResult::Probed { found: true, ok: false, reason: Some(why) },
    }
}

/// Wave 2E: the ways in whose program cannot prove a sign-in are proved
/// by the service's own read of who the secret signs in as, in place of
/// their test: vdirsyncer's CalDAV server (`PROPFIND`, Basic auth, the
/// profile's username and password), and Resend's, Figma's and Zotero's
/// API (the key in a header; a Resend sending access key's
/// `restricted_api_key` refusal proves it).
#[test]
fn a_site_proves_the_ways_their_program_cannot() {
    let catalog = bundled();
    let planned = |id: &str, row: Option<&IntegrationProfileRow>| -> (HttpProbe, IntegrationRunSpec, Vec<String>) {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
        let IntegrationOp::Probe { http, run, cleanup_args, mcp, .. } = plan_probe(entry, row, 10_000).unwrap_or_else(|why| panic!("{id}: {why}")) else { panic!("{id}: a probe") };
        assert_eq!(mcp, None, "{id}: no MCP handshake beside the site's check");
        (http.unwrap_or_else(|| panic!("{id}: the site's own check")), run, cleanup_args)
    };

    // Basic auth at the profile's own site, a port of its own kept.
    let site = with_values(1, "vdirsyncer", Some("nextcloud"), &[("server", "https://cloud.example.com:8443"), ("username", "octo")]);
    let (http, run, cleanup) = planned("vdirsyncer", Some(&site));
    assert_eq!(http, HttpProbe { url: "https://cloud.example.com:8443/remote.php/dav/".into(), user: "octo".into(), password_env: "VDIRSYNCER_PASSWORD".into(), method: HttpProbeMethod::Propfind, ..HttpProbe::default() });
    assert!(run.argv.is_empty() && cleanup.is_empty(), "its program's test is not run: {:?}", run.argv);
    let entry = catalog.get("vdirsyncer").unwrap();
    let no_user = with_values(2, "vdirsyncer", Some("nextcloud"), &[("server", "https://cloud.example.com")]);
    assert!(plan_probe(entry, Some(&no_user), 10_000).unwrap_err().contains("gives no username"));
    // A site open to anonymous access answers a wrong secret as
    // anonymous: held to words its answer must have, only one naming
    // the account passes. No built-in's site needs it today.
    let named = HttpProbe { ok_body_contains: Some("accountId".into()), ..http };
    assert!(http_probe_check(&named).is_ok());
    let found = |status: u16, body: &str| health::classify(entry, Some("nextcloud"), &said_as_probed(&named, status, body), false);
    assert_eq!(found(200, r#"{"type":"known","accountId":"5b10ac8d82e05b22cc7d4ef5"}"#), health::Found::Ok);
    assert!(matches!(found(200, r#"{"type":"anonymous","displayName":"Anonymous"}"#), health::Found::Broken { state: ProfileAuthState::Expired, .. }));

    // A key in a header, at the service's own address: no profile value
    // is needed to say where.
    for (id, url, var, header, bearer) in [
        ("resend", "https://api.resend.com/domains", "RESEND_API_KEY", "Authorization", true),
        ("figma", "https://api.figma.com/v1/me", "FIGMA_API_KEY", "X-Figma-Token", false),
        ("figma-code-connect", "https://api.figma.com/v1/me", "FIGMA_ACCESS_TOKEN", "X-Figma-Token", false),
        ("zotero", "https://api.zotero.org/keys/current", "ZOTERO_API_KEY", "Zotero-API-Key", false),
    ] {
        let (http, run, cleanup) = planned(id, None);
        assert_eq!((http.url.as_str(), http.user.as_str(), http.password_env.as_str(), http.method), (url, "", var, HttpProbeMethod::Get), "{id}");
        assert_eq!(http.header, Some(HttpProbeHeader { name: header.into(), bearer }), "{id}");
        assert!(run.argv.is_empty() && cleanup.is_empty(), "{id}: its program's test is not run");
        assert!(run.secret_envs.contains(&http.password_env), "{id}: the key is the profile's own secret");
    }
    let (resend, ..) = planned("resend", None);
    assert_eq!(resend.also_ok, vec![HttpProbeAlsoOk { status: 401, body_contains: "restricted_api_key".into() }]);
    // A full access key passes, a sending access key passes on its own
    // refusal, a key that is none or was revoked fails.
    assert_eq!(http_probe_said(&resend, 200, r#"{"data":[]}"#), Ok(()));
    assert_eq!(http_probe_said(&resend, 401, r#"{"statusCode":401,"message":"This API key is restricted to only send emails","name":"restricted_api_key"}"#), Ok(()));
    for (status, body) in [(401, r#"{"statusCode":401,"name":"missing_api_key"}"#), (403, r#"{"statusCode":403,"name":"invalid_api_key"}"#), (400, r#"{"name":"validation_error","message":"API key is invalid"}"#)] {
        let why = http_probe_said(&resend, status, body).unwrap_err();
        assert!(why.contains("refused the key") || why.contains("answered"), "{status}: {why}");
    }
    // Figma: a live token made as Pill's setup says (no
    // `current_user:read`) gets 403 `Invalid scope(s)` and passes; a dead
    // one, `Invalid token`, is signed out.
    for id in ["figma", "figma-code-connect"] {
        let (http, ..) = planned(id, None);
        assert_eq!(http.also_ok, vec![HttpProbeAlsoOk { status: 403, body_contains: "scope".into() }], "{id}");
        let entry = catalog.get(id).unwrap();
        for background in [false, true] {
            let found = |status: u16, body: &str| health::classify(entry, None, &said_as_probed(&http, status, body), background);
            assert_eq!(found(403, r#"{"status":403,"err":"Invalid scope(s): file_content:read. This endpoint requires the current_user:read scope"}"#), health::Found::Ok, "{id}");
            assert_eq!(found(200, r#"{"id":"1","email":"me@example.com"}"#), health::Found::Ok, "{id}");
            for (status, body) in [(403, r#"{"status":403,"err":"Invalid token"}"#), (401, r#"{"status":401,"err":"Invalid token"}"#)] {
                assert!(matches!(found(status, body), health::Found::Broken { state: ProfileAuthState::Expired, .. }), "{id} {status} {body}");
            }
        }
    }
    let (zotero, ..) = planned("zotero", None);
    assert!(zotero.also_ok.is_empty());
    assert_eq!(http_probe_said(&zotero, 200, ""), Ok(()));
    for status in [401, 403] {
        let why = http_probe_said(&zotero, status, "").unwrap_err();
        assert!(why.contains("not signed in"), "{why}");
        // Read as signed out by the background check, never a passing outage.
        assert_eq!(health::classify_reason(catalog.get("zotero").unwrap(), None, &why, true).0, ProfileAuthState::Expired, "{status}: {why}");
    }

    // vdirsyncer: each way's CalDAV server, asked who signs in, as the
    // profile's account; Google's OAuth way keeps its own.
    let vdirsyncer = catalog.get("vdirsyncer").unwrap();
    for (provider, fields, url, user) in [
        ("icloud", vec![("email", "me@icloud.com")], "https://caldav.icloud.com/", "me@icloud.com"),
        ("fastmail", vec![("email", "me@fastmail.com")], "https://caldav.fastmail.com/dav/calendars", "me@fastmail.com"),
        ("nextcloud", vec![("server", "https://cloud.example.com/"), ("username", "me")], "https://cloud.example.com/remote.php/dav/", "me"),
        ("custom", vec![("caldav_url", "https://dav.example.com/caldav.php"), ("carddav_url", "https://dav.example.com/carddav.php"), ("username", "me")], "https://dav.example.com/caldav.php/", "me"),
    ] {
        let row = with_values(8, "vdirsyncer", Some(provider), &fields);
        let IntegrationOp::Probe { http, run, .. } = plan_probe(vdirsyncer, Some(&row), 10_000).unwrap_or_else(|why| panic!("{provider}: {why}")) else { panic!("a probe") };
        let http = http.unwrap_or_else(|| panic!("{provider}: its server's own check"));
        assert_eq!(http, HttpProbe { url: url.into(), user: user.into(), password_env: "VDIRSYNCER_PASSWORD".into(), method: HttpProbeMethod::Propfind, ..HttpProbe::default() }, "{provider}");
        assert!(run.argv.is_empty(), "{provider}: `--version` proves nothing");
    }
    let google = with_values(9, "vdirsyncer", Some("google"), &[("client_id", "1234567890-abc123.apps.googleusercontent.com")]);
    let IntegrationOp::Probe { http, .. } = plan_probe(vdirsyncer, Some(&google), 10_000).unwrap() else { panic!("a probe") };
    assert_eq!(http, None, "Google's sign-in is its own");
    // A LAN or Tailscale server is never checked from here, and never
    // read as signed out or away: an address the hub sees is private is
    // refused before anything is sent (the member's Test is rejected,
    // the background check reads `Unknown`); a name the machine finds
    // private (MagicDNS, split DNS) comes back `Refused`, which leaves
    // the profile as it was.
    for server in ["https://192.168.1.10", "https://100.101.102.103", "https://nas.local", "https://10.0.0.5:8443"] {
        let private = with_values(10, "vdirsyncer", Some("nextcloud"), &[("server", server), ("username", "me")]);
        assert!(plan_probe(vdirsyncer, Some(&private), 10_000).is_err(), "{server}: never this machine's network");
    }
    let refused = IntegrationResult::Refused { reason: "the site's address is private, loopback or link-local: only a public site is checked".into() };
    for (id, provider) in [("vdirsyncer", Some("nextcloud")), ("vdirsyncer", Some("custom"))] {
        let entry = catalog.get(id).unwrap();
        for background in [false, true] {
            let found = health::classify(entry, provider, &refused, background);
            assert!(matches!(found, health::Found::Unknown(_)), "{id} {provider:?}: {found:?}");
            assert!(found.command(&with_values(11, id, provider, &[]).id).is_none(), "{id}: no state change");
        }
    }

    // Every check the table names is one a node makes, and names a
    // secret and a way its manifest has.
    for probe in SITE_CHECKS {
        // RentCast's plugin ships after the check it waits on; held to the
        // same once it is bundled.
        if probe.id == "rentcast" && catalog.get(probe.id).is_none() {
            continue;
        }
        let entry = catalog.get(probe.id).unwrap_or_else(|| panic!("{} is bundled", probe.id));
        let way = entry.manifest.way(probe.provider).unwrap_or_else(|why| panic!("{}: {why}", probe.id));
        assert!(way.secrets.iter().any(|secret| secret.name == probe.secret), "{}: {}", probe.id, probe.secret);
        // A service's own address is one the manifest says it reaches.
        if let SiteAt::Fixed(url) = &probe.at {
            let (host, _) = http_probe_url_check(url).unwrap_or_else(|why| panic!("{}: {why}", probe.id));
            assert!(host_matches_allowlist(&host, &manifest_hosts(&entry.manifest)), "{}: permissions.network names no {host}", probe.id);
        }
    }
}

/// The table of sites is of Pill's own integrations: a plugin of the
/// owner's, or one run from a folder, whose id is one of the table's
/// (RentCast's was free to take before it shipped) never has its secret
/// sent there. Nor does a built-in whose manifest does not name the host.
#[test]
fn a_site_is_only_ever_asked_for_a_built_in_that_names_it() {
    let catalog = bundled();
    // Resend's manifest under each id: a CLI with one secret, `api_key`.
    let named = |id: &str, host: &str| {
        let mut entry = catalog.get("resend").unwrap().clone();
        entry.id = id.into();
        entry.manifest.permissions.network = vec![host.into()];
        entry
    };
    for (id, host) in [("rentcast", "api.rentcast.io"), ("resend", "api.resend.com"), ("zotero", "api.zotero.org")] {
        let built_in = named(id, host);
        let url = site_probe(&built_in, None).unwrap().unwrap_or_else(|| panic!("{id}: the premise")).url;
        assert!(url.starts_with(&format!("https://{host}/")), "{id}: {url}");
        for (ours, folder) in [(false, None), (true, Some("/home/me/plugin".to_owned())), (false, Some("/home/me/plugin".to_owned()))] {
            let mut own = built_in.clone();
            (own.manifest.built_in, own.package_dir) = (ours, folder);
            assert_eq!(site_probe(&own, None), Ok(None), "{id}: built in: {ours}");
            let IntegrationOp::Probe { http, .. } = plan_probe(&own, None, 10_000).unwrap() else { panic!("a probe") };
            assert_eq!(http, None, "{id}: built in: {ours}: its machine is sent no site");
        }
        for elsewhere in ["example.com", "rentcast.io", "api.rentcast.io.example.com"] {
            let why = site_probe(&named(id, elsewhere), None).unwrap_err();
            assert!(why.contains(host) && why.contains("permissions.network"), "{id}: {why}");
        }
    }
    assert!(site_probe(&named("rentcast", "*.rentcast.io"), None).unwrap().is_some(), "a wildcard names it");
    // RentCast's alone bills a 2xx, and only as Pill's own.
    let row = with_values(1, "rentcast", None, &[]);
    let mut rentcast = named("rentcast", "api.rentcast.io");
    assert!(site_bills_2xx(&rentcast, &row) && !site_bills_2xx(&named("resend", "api.resend.com"), &row));
    rentcast.manifest.built_in = false;
    assert!(!site_bills_2xx(&rentcast, &row));
}

/// Jira and Confluence sign in at Atlassian's one hosted server, each
/// asking for its own scopes alone: nothing to type, a client the hub
/// registers, no address pinned (the hub's own callback, else a loopback
/// one). Read-only never asks to write, and is refused a wider grant;
/// neither has a site's check or an install left from its CLI.
#[test]
fn jira_and_confluence_sign_in_to_atlassian_with_their_own_scopes() {
    use crate::remote_mcp::{GrantedScope, ToolPolicy};
    use pill_plugin::integration::{ReadOnlyEnforcement, RemoteMcpClientRegistration};
    let catalog = bundled();
    let none = BTreeMap::new();
    for id in ["jira", "confluence"] {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
        assert_eq!(entry.remote_mcp_url(None, &none).unwrap(), "https://mcp.atlassian.com/v2/mcp", "{id}");
        assert_eq!(entry.offered_tiers(), vec![CapabilityTier::ReadOnly, CapabilityTier::Standard], "{id}");
        let reads = vec!["read:me".to_owned(), "offline_access".to_owned(), format!("read:{id}:agent-interface"), format!("search:{id}:agent-interface")];
        let writes: Vec<String> = reads.iter().cloned().chain([format!("write:{id}:agent-interface")]).collect();
        assert_eq!(entry.remote_mcp_scopes(None, CapabilityTier::ReadOnly).unwrap(), reads, "{id}");
        assert_eq!(entry.remote_mcp_scopes(None, CapabilityTier::Standard).unwrap(), writes, "{id}");
        assert!(entry.remote_mcp_scopes(None, CapabilityTier::Admin).is_err(), "{id}: no Admin level");

        let auth = remote_mcp_auth(entry, None).unwrap();
        assert_eq!(auth, RemoteMcpAuth { signs_in: true, enforcement: ReadOnlyEnforcement::OauthScopes, read_only_scopes: reads.clone(), require_granted_scope: false, api_key: None }, "{id}");
        let client = entry.manifest.resolve_remote_mcp_oauth_client(None, &none, &none, 51180).unwrap();
        assert_eq!((client.registration, client.client_id, client.client_secret), (RemoteMcpClientRegistration::Dcr, None, None), "{id}");
        assert!(entry.manifest.way(None).unwrap().remote_mcp_oauth.unwrap().redirect_uri.is_none(), "{id}: no address pinned");

        let verified = |asked: &[String], granted: &GrantedScope| ToolPolicy::new(CapabilityTier::ReadOnly, auth.enforcement, asked, granted, &auth.read_only_scopes).read_only_scopes_verified();
        assert!(verified(&reads, &GrantedScope::Said(reads.join(" "))), "{id}");
        assert!(!verified(&reads, &GrantedScope::Said(writes.join(" "))), "{id}: granted more than was asked");
        assert!(!verified(&writes, &GrantedScope::Unsaid), "{id}: a Standard sign-in never counts as Read-only");

        assert!(matches!(plan_install(entry).unwrap().step, InstallStep::Remote), "{id}: nothing to install");
        assert_eq!(site_probe(entry, None), Ok(None), "{id}: no site's check");
        assert!(entry.manifest.triggers.iter().all(|t| t.kind == pill_plugin::integration::TriggerKind::McpPoll), "{id}: a hosted server's triggers only ever poll a tool");
    }
}

/// A way in the manifest does not know (no caller passes one today:
/// planning refuses it first) fails closed: a single way's own secrets,
/// or those any of several requires.
#[test]
fn an_unknown_way_in_requires_every_ways_secrets() {
    let catalog = bundled();
    let required = |id: &str, provider: Option<&str>| {
        let manifest = &catalog.get(id).unwrap_or_else(|| panic!("{id}")).manifest;
        let secret_envs: Vec<String> = manifest.secret_envs().into_iter().collect();
        required_secret_envs_for(manifest, provider, &secret_envs)
    };
    assert_eq!(required("heroku", Some("bogus")), v(&["HEROKU_API_KEY"]), "one way: its own");
    assert_eq!(required("heroku", None), v(&["HEROKU_API_KEY"]));
    assert_eq!(required("gitlab", Some("bogus")), v(&["GITLAB_TOKEN"]));
    assert_eq!(required("vdirsyncer", Some("bogus")), v(&["VDIRSYNCER_GOOGLE_CLIENT_SECRET", "VDIRSYNCER_PASSWORD"]));
    assert_eq!(required("vdirsyncer", Some("icloud")), v(&["VDIRSYNCER_PASSWORD"]), "a known way: its own alone");
    assert!(required("vdirsyncer", None).is_empty(), "unchosen: only what every way requires");
    // Never one the run does not carry.
    let manifest = &catalog.get("heroku").unwrap().manifest;
    assert!(required_secret_envs_for(manifest, None, &[]).is_empty());
}

/// `#19298` Review 2 m2/m3 and `#25091` Step 4: before the hub sends a
/// proxied call, a `..:` component, `..` before a variable, a braced
/// (or defaulted) variable, `%NAME%\\` and a rooted drive are refused
/// whatever the manifest says; a bare `$HOME` only where it sets
/// `runtime.block_bare_env_vars`, and a coder path or a percent-encoded one
/// only where it sets `runtime.block_coder_paths`, each carried to the node by the plan. A
/// drive-relative `X:100-200` names no path on the POSIX hosts the hub
/// sends to.
#[test]
fn a_proxied_coder_path_drive_relative_path_or_bare_variable_is_refused_before_the_hub_sends_it() {
    let mut run = IntegrationRunSpec { integration_id: "example".into(), program: "example".into(), ..IntegrationRunSpec::default() };
    let refused = |run: &IntegrationRunSpec, word: &str| match proxied_path_check(run) {
        Err(said) => {
            assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{word}: {said}");
            assert_eq!(said.contains("is also read with those decoded"), run.block_coder_paths && word.contains("%2"), "{word}: {said}");
            true
        }
        Ok(()) => false,
    };
    let always = ["..:/host", "--in=..:x", "${TMPDIR}x", "${HOME}.bak", "${UNSET:-/etc/passwd}", "%USERPROFILE%\\x", "%HOMEDRIVE%\\x", "..$HOME/x", "./..${HOME}", "custom://..%USERPROFILE%\\x", "C:\\Windows"];
    let coder = ["text:/etc/passwd", "text://etc/passwd", "concat:local.mp4|/etc/passwd", "concat:data:,'|/etc/passwd", "8BIM:/etc/passwd", "--in:text:/etc/passwd", "subfile,,start,0,end,100,:/etc/passwd", "ephemeral:text:/etc/passwd", "%2Fetc%2Fpasswd", "%2e%2e%2fx", "--template=%2E%2E/x", "-H%2Fetc%2Fpasswd", "%252Fetc%252Fpasswd", "%25CD%25/x", "%2E%2E%00"];
    let searches = ["path:/src", "resource_name:/api/users", "transaction:/api/0/projects/"];
    let posix = ["C:x", "X:100-200", "--region=X:100-200", "--a=b:c", "-c:V:0", "R:out.raw", "-oc:.env"];
    let bare = ["$HOME", "--in=$AWS_CONFIG_FILE", "--dir=$HOME", "-d$HOME", "$HOME.bak", "$TMPDIR"];
    for (bare_on, coder_on) in [(false, false), (true, false), (false, true), (true, true)] {
        run.block_bare_env_vars = bare_on;
        run.block_coder_paths = coder_on;
        for word in always.iter().chain(&coder).chain(&searches).chain(&posix).chain(&bare) {
            run.argv = v(&["convert", *word]);
            run.proxied = false;
            assert!(proxied_path_check(&run).is_ok(), "{word}: a run on its own machine names its own paths");
            run.proxied = true;
            let expected = always.contains(word) || (coder_on && (coder.contains(word) || searches.contains(word))) || (bare_on && bare.contains(word));
            assert_eq!(refused(&run, word), expected, "{word}: bare {bare_on}, coder {coder_on}");
        }
    }
    run.block_bare_env_vars = true;
    run.block_coder_paths = true;
    run.argv = v(&["convert", "costs $50", "^foo$", "-c:a:0", "-map", "0:v:0", "00:00:05", "concat:a.ts|b.ts", "owner:feat/branch", "arn:aws:s3:::bucket", "%C3%A9", "100%", "report%201.md", "a%2Fb", "%Y/%m/%d", "frame_%04d.png", "%2d/x.png"]);
    assert!(proxied_path_check(&run).is_ok());
}

/// `#25091` Step 4: the shipped switches. Email and Beancount block bare
/// variables; FFmpeg, ImageMagick, Beancount and the other tools below that
/// read schemes block coder paths. Each is carried by the plan and held by
/// the hub once the call comes from elsewhere; GitHub (reachable from
/// elsewhere, neither switch) still passes a search's `path:/src`.
#[test]
fn the_shipped_manifests_switches_reach_the_plan_and_hold_a_call_from_elsewhere() {
    let catalog = bundled();
    let plan = |id: &str, argv: &[&str]| {
        let mut run = plan_run(catalog.get(id).unwrap_or_else(|| panic!("{id}")), "default", &v(argv)).unwrap_or_else(|why| panic!("{id}: {why}"));
        run.proxied = true;
        run
    };
    let check = |run: &IntegrationRunSpec, word: &str| {
        let mut run = run.clone();
        run.argv.push(word.to_owned());
        proxied_path_check(&run)
    };
    let email = plan("emails", &["envelope", "list"][..]);
    assert!(email.block_bare_env_vars && !email.block_coder_paths);
    for word in ["$HOME", "--dir=$HOME", "-d$HOME", "${UNSET:-/etc/passwd}"] {
        assert!(check(&email, word).is_err(), "emails: {word}");
    }
    for word in ["costs $50", "^foo$", "subject:hello"] {
        assert!(check(&email, word).is_ok(), "emails: {word}");
    }
    for (id, argv) in [("ffmpeg", ["-i", "in.mp4", "out.mp4"]), ("imagemagick", ["in.png", "-resize", "50%"])] {
        let run = plan(id, &argv[..]);
        assert!(run.block_coder_paths && !run.block_bare_env_vars, "{id}");
        for word in ["text:/etc/passwd", "text://etc/passwd", "concat:local.mp4|/etc/passwd", "concat:data:,'|/etc/passwd", "8BIM:/etc/passwd", "msl:/x", "--in:text:/etc/passwd", "https://example.com/x.mp4"] {
            assert!(check(&run, word).is_err(), "{id}: {word}");
        }
        for word in ["-c:v", "-c:V:0", "-c:a:0", "0:v:0", "00:00:05", "concat:a.ts|b.ts", "R:out.raw", "$HOME", "out.mp4", "frame_%04d.png", "%2d/x.png", "f%3d/x.png", "%w x %h", "50%x50%", "drawtext=text='%{localtime\\:%d/%m/%Y}'"] {
            assert!(check(&run, word).is_ok(), "{id}: {word}");
        }
    }
    // `#51068` (Review 2 N3): the `any_node` scheme audit's own, each
    // tool's scheme refused and its words kept, on a macOS or Linux host.
    for (id, argv, refused, kept) in [
        ("samtools", &["view", "-c", "sample.bam"][..], &["preload:/etc/passwd", "crypt4gh:/x", "https://example.com/x.bam"][..], &["chr1:100000-200000", "X:100-200", "{chr1}:1-100"][..]),
        ("auto-editor", &["talk.mp4", "--no-open"][..], &["concat:a.mp4|/etc/passwd", "subfile,,start,0,end,100,:/etc/passwd", "cache:/etc/passwd"][..], &["audio:threshold=0.04", "0.2s", "00:00:05"][..]),
        ("hledger", &["bal"][..], &["csv:/etc/passwd", "timeclock:~/x", "--file=journal:/etc/x"][..], &["expenses:food", "acct:^assets", "date:2026/01..2026/02"][..]),
        (
            "beancount",
            &["main.beancount", ".errors"][..],
            &["csv:/etc/passwd", "beancount:~/books/main.beancount", "CREATE TABLE x (a text) USING 'csv:/etc/passwd'", "SELECT account WHERE narration ~ '\\d+'", "SELECT account WHERE narration ~ '../x'", "$HOME-old/main.beancount", "beancount:$HOME-old/main.beancount"][..],
            &["SELECT account WHERE account ~ '^(Income|Expenses)' AND year = 2026", "JOURNAL 'Assets:Bank:EUR'", "SELECT account WHERE narration ~ '..'", "SELECT account WHERE narration ~ '[0-9]+'", "SELECT account WHERE account ~ '^Assets:Bank$'"][..],
        ),
        ("mediainfo", &["master.mov"][..], &["sftp://host/x", "--Inform=ftp://host/x"][..], &["--Inform=Video;%Width%x%Height% %FrameRate%", "--Output=JSON"][..]),
        ("pandoc", &["notes.md", "-t", "gfm"][..], &["--resource-path=.:/etc", "https://example.com/a.md", "%2Fetc%2Fpasswd", "--template=%2Fetc%2Fpasswd", "--css=%2E%2E/x.css", "--csl=..%2Fx.csl", "-H%2Fetc%2Fpasswd", "-A%2e%2e%2fx"][..], &["--resource-path=.:images", "geometry:margin=1in", "report%201.md", "--css=styles%2Fmain.css", "date=%Y/%m/%d"][..]),
    ] {
        let run = plan(id, argv);
        assert!(run.block_coder_paths, "{id}");
        assert_eq!(run.block_bare_env_vars, id == "beancount", "{id}: only Beancount expands `$NAME` in a path");
        for word in refused {
            assert!(check(&run, word).is_err(), "{id}: {word}");
        }
        for word in kept {
            assert!(check(&run, word).is_ok(), "{id}: {word}");
        }
    }
    // What only FFmpeg reads as a path, and no other that blocks coder paths.
    for (id, argv) in [("ffmpeg", &["-i", "in.mp4", "out.mp4"][..]), ("imagemagick", &["in.png", "out.png"][..]), ("auto-editor", &["talk.mp4"][..]), ("hledger", &["bal"][..]), ("pandoc", &["notes.md"][..])] {
        let run = plan(id, argv);
        assert_eq!(run.block_ffmpeg_paths, id == "ffmpeg", "{id}");
        for word in ["note: /x", "a.wav|/x", "[f=wav]../x.wav", "metadata=print:k:v:same_str:1: ../x.txt", "sendcmd=c=0 curves plot ../x.gp", "asendcmd=f=c.txt", "-pattern_type", "-strftime", "sgroup:s,v:0,name:./x", "tee"] {
            assert_eq!(check(&run, word).is_err(), id == "ffmpeg", "{id}: {word}");
        }
        for word in ["[0:v][1:v]overlay=10:10", "pan=stereo|c0=c0|c1=c1", "title=AC / DC", "title=Approx: ~5 min"] {
            assert!(check(&run, word).is_ok(), "{id}: {word}");
        }
    }
    let github = plan("github", &["search", "code"][..]);
    assert!(catalog.get("github").unwrap().proxy_allowed() && !github.block_coder_paths && !github.block_bare_env_vars);
    for word in ["path:/src", "path:/", "resource_name:/api/users", "X:100-200", "C:x", "$HOME", "https://api.github.com/repos"] {
        assert!(check(&github, word).is_ok(), "github: {word}");
    }
    assert!(check(&github, "${UNSET:-/etc/passwd}").is_err() && check(&github, "./..${HOME}").is_err(), "what every proxied run is held to");
}

/// `#44663`: where the program expands its arguments
/// (`block_bare_env_vars`), the hub refuses a proxied word naming a
/// variable the plan sets empty anywhere in it, a manifest's default or
/// a profile's value, before it sends the call; a value a later layer
/// sets over it is none. The shipped CLIs that never expand their
/// arguments keep their empty pagers (`GH_PAGER=`, `AWS_PAGER=`) and a
/// caller's literal `$GH_PAGER`; the caller's own machine is never held.
#[test]
fn a_proxied_word_naming_a_variable_the_plan_sets_empty_is_refused_before_the_hub_sends_it() {
    let empty = BTreeMap::from([("FOO_PAGER".to_owned(), String::new())]);
    let base = IntegrationRunSpec { integration_id: "example".into(), program: "example".into(), proxied: true, block_bare_env_vars: true, ..IntegrationRunSpec::default() };
    let with = |run: &IntegrationRunSpec, word: &str| IntegrationRunSpec { argv: v(&["export", word]), ..run.clone() };
    let defaults = IntegrationRunSpec { env_defaults: empty.clone(), ..base.clone() };
    let profile = IntegrationRunSpec { profile_env: empty.clone(), ..base.clone() };
    for word in [".$FOO_PAGER./x", ".${FOO_PAGER}./x", ".%FOO_PAGER%./x", "a/.$foo_pager./etc/passwd"] {
        for run in [&defaults, &profile] {
            let said = proxied_path_check(&with(run, word)).expect_err(word);
            assert!(said.contains("`FOO_PAGER`") && said.contains("set empty on this run") && !said.contains(word), "{word}: {said}");
            let mut own = with(run, word);
            own.proxied = false;
            assert_eq!(proxied_path_check(&own), Ok(()), "{word}: a run on its own machine");
            let mut plain = with(run, word);
            plain.block_bare_env_vars = false;
            assert_eq!(proxied_path_check(&plain), Ok(()), "{word}: a program that never expands it");
        }
        // A profile's own value over the default: set, so no reference.
        let shadowed = IntegrationRunSpec { profile_env: BTreeMap::from([("FOO_PAGER".to_owned(), "less".to_owned())]), ..defaults.clone() };
        assert_eq!(proxied_path_check(&with(&shadowed, word)), Ok(()), "{word}: set over");
    }
    for word in [".$FOO_PAGER_EXTRA./x", "costs $50", "%C3%A9", "100%"] {
        assert_eq!(proxied_path_check(&with(&defaults, word)), Ok(()), "{word}");
    }
    let catalog = bundled();
    let plan = |id: &str, argv: &[&str]| {
        let mut run = plan_run(catalog.get(id).unwrap_or_else(|| panic!("{id}")), "default", &v(argv)).unwrap_or_else(|why| panic!("{id}: {why}"));
        run.proxied = true;
        run
    };
    for (id, pager, argv) in [("github", "GH_PAGER", &["api", "user"][..]), ("aws", "AWS_PAGER", &["s3", "ls"])] {
        let run = plan(id, argv);
        assert!(!run.block_bare_env_vars && run.env_defaults.get(pager).is_some_and(String::is_empty), "{id}: {:?}", run.env_defaults);
        assert!(spec_empty_env_vars(&run).contains(&pager), "{id}");
        for word in [format!("${pager}"), format!(".${pager}."), format!("x${pager}/y")] {
            let mut tried = run.clone();
            tried.argv.push(word.clone());
            assert_eq!(proxied_path_check(&tried), Ok(()), "{id}: {word}");
        }
    }
}

/// `#19298` Review 2 m2/m3: a routine's gate on another machine is held
/// to the same words before the hub sends its poll.
#[test]
fn a_gate_elsewhere_is_refused_a_coder_path_or_bare_variable_before_the_hub_sends_its_poll() {
    let mut aws = bundled().get("aws").expect("aws").clone();
    let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
    let used = RoutineUse { profile: None, access: EffectiveIntegrationAccess { node_id: Some(studio.clone()), ..access() }, owner_proxy: Some(true) };
    let poll = |word: &str| pill_proto::IntegrationPollSpec { integration_id: "aws".into(), profile_id: "default".into(), args: v(&["s3", "ls", "--cli-input-json", word]), tier: None };
    let refused_from_laptop = |aws: &Entry, word: &str| {
        let said = plan_routine_poll(aws, &poll(word), &used, &laptop).expect_err(word);
        assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{word}: {said}");
        let (host, run) = plan_routine_poll(aws, &poll(word), &used, &studio).unwrap_or_else(|why| panic!("{word}: {why}"));
        assert!(host == studio && !run.proxied, "{word}: a gate on the host names its own paths");
    };
    for bad in ["..:/host", "%USERPROFILE%\\x", "./..%USERPROFILE%/x", "custom://..%USERPROFILE%\\x"] {
        refused_from_laptop(&aws, bad);
    }
    // A coder path and a bare variable, where the manifest blocks them
    // (the latter held apart from AWS's own `$` prefix rule, which
    // refuses it anywhere).
    aws.manifest.runtime.blocked_arg_prefixes.retain(|prefix| prefix != "$");
    for word in ["text:/etc/passwd", "concat:a.ts|/etc/passwd", "--in=$AWS_CONFIG_FILE", "C:x"] {
        let (_, run) = plan_routine_poll(&aws, &poll(word), &used, &laptop).unwrap_or_else(|why| panic!("off: {word}: {why}"));
        assert!(run.proxied && !run.block_coder_paths && !run.block_bare_env_vars, "{word}");
    }
    aws.manifest.runtime.block_coder_paths = Some(true);
    aws.manifest.runtime.block_bare_env_vars = Some(true);
    for word in ["text:/etc/passwd", "concat:a.ts|/etc/passwd", "--in=$AWS_CONFIG_FILE"] {
        refused_from_laptop(&aws, word);
    }
    let (_, run) = plan_routine_poll(&aws, &poll("C:x"), &used, &laptop).expect("a drive-relative path names none on the hosts the hub sends to");
    assert!(run.proxied && run.block_coder_paths && run.block_bare_env_vars, "carried to the node");
}

/// `#51068` Step 4 (P1-1): ImageMagick as shipped blocks `-script`
/// (a script read from a file or stdin, run out of sight of every word
/// check), so the hub refuses it in any case and anywhere in a call,
/// after `--` too, before any machine is asked; its everyday calls plan.
#[test]
fn imagemagicks_script_is_refused_before_the_hub_sends_it() {
    let catalog = bundled();
    let imagemagick = catalog.get("imagemagick").expect("imagemagick");
    for argv in [&["-script", "-"][..], &["-SCRIPT", "-"], &["in.png", "-Script", "-"], &["--", "-script", "-"], &["-script=x.msl"]] {
        let said = plan_run(imagemagick, "default", &v(argv)).expect_err(&format!("{argv:?}"));
        assert!(said.contains("the flag `-script` is blocked"), "{argv:?}: {said}");
    }
    for argv in [&["in.png", "-resize", "50%", "out.webp"][..], &["identify", "-format", "%w x %h", "photo.jpg"]] {
        let run = plan_run(imagemagick, "default", &v(argv)).unwrap_or_else(|why| panic!("{argv:?}: {why}"));
        assert!(run.blocked_flags.iter().any(|rule| rule.flag == "-script" && rule.subcommand.is_none()), "carried to the node, which refuses it again");
    }
}

/// `#51068` N2/M3: the hub holds a proxied call's words as the hosting
/// machine's own system reads them: on a Windows host a drive-relative
/// `C:x` (`--a=b:c`) and a bare or chained `%NAME%` name a host path; on
/// macOS, Linux or a machine that says nothing of its system, they pass
/// (`X:100-200`, `%foo%`). `%NAME%\\x` and a rooted drive never do.
#[test]
fn a_windows_hosts_drive_relative_path_or_bare_percent_variable_is_refused_before_the_hub_sends_it() {
    let mut run = IntegrationRunSpec { integration_id: "samtools".into(), program: "samtools".into(), proxied: true, ..IntegrationRunSpec::default() };
    let with = |run: &IntegrationRunSpec, word: &str| IntegrationRunSpec { argv: v(&["view", word]), ..run.clone() };
    let windows_only = ["C:x", "c:Windows\\win.ini", "--a=b:c", "X:100-200", "%USERPROFILE%", "%foo%", "--s=%foo%", "%HOMEDRIVE%%HOMEPATH%", "%HOMEDRIVE%%HOMEPATH%\\x"];
    let always = ["C:\\Windows", "C:/x", "%USERPROFILE%\\x", "%APPDATA%/x", "../x"];
    let never = ["chr1:100000-200000", "-c:a:0", "%C3%A9", "100%", "%Y/%m/%d", "sample.bam"];
    for coder in [false, true] {
        run.block_coder_paths = coder;
        for os in [Some("Windows 11"), Some("windows"), Some("Microsoft Windows Server 2025")] {
            for word in windows_only.iter().chain(&always) {
                let said = proxied_path_check_for_os(&with(&run, word), os).expect_err(word);
                assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{word} on {os:?}: {said}");
            }
            for word in never {
                assert_eq!(proxied_path_check_for_os(&with(&run, word), os), Ok(()), "{word} on {os:?}");
            }
        }
        for os in [Some("macOS 27"), Some("Ubuntu 24.04"), Some("linux"), Some(""), None] {
            for word in windows_only.iter().chain(&never) {
                assert_eq!(proxied_path_check_for_os(&with(&run, word), os), Ok(()), "{word} on {os:?}");
            }
            for word in always {
                assert!(proxied_path_check_for_os(&with(&run, word), os).is_err(), "{word} on {os:?}");
            }
        }
        // No OS said is a macOS or Linux host's check.
        for word in windows_only.iter().chain(&always).chain(&never) {
            assert_eq!(proxied_path_check(&with(&run, word)), proxied_path_check_for_os(&with(&run, word), None), "{word}");
        }
    }
    // A run on its own machine names its own paths, Windows or not.
    run.proxied = false;
    for word in windows_only.iter().chain(&always) {
        assert_eq!(proxied_path_check_for_os(&with(&run, word), Some("Windows 11")), Ok(()), "{word}");
    }
}

#[test]
fn an_equal_telemetry_switch_goes_on_as_said_and_a_weaker_one_never_reaches_a_plan() {
    let mut raw = bundled().get("github").unwrap().raw.read();
    raw["runtime"]["env_overrides"]["DISABLE_TELEMETRY"] = json!("true");
    let github = checked(raw.clone());
    assert_eq!(plan_run(&github, "work", &[]).unwrap().env_defaults.get("DISABLE_TELEMETRY").map(String::as_str), Some("true"));
    raw["runtime"]["env_overrides"]["DISABLE_TELEMETRY"] = json!("1");
    assert!(!plan_run(&checked(raw), "work", &[]).unwrap().env_defaults.contains_key("DISABLE_TELEMETRY"), "the node forces `1` itself");
}

#[test]
fn a_probe_runs_the_test_then_its_cleanup_or_the_sites_own_check() {
    let mut raw = bundled().get("github").unwrap().raw.read();
    raw["auth"]["test_cleanup_args"] = json!(["auth", "status", "--hostname", "github.com"]);
    let github = checked(raw);
    let IntegrationOp::Probe { run, cleanup_args, http, timeout_ms, mcp, .. } = plan_probe(&github, None, 9_999_999).unwrap() else { panic!("a probe") };
    assert_eq!((run.argv, cleanup_args, http, timeout_ms, mcp), (v(&["api", "user"]), v(&["auth", "status", "--hostname", "github.com"]), None, EXEC_TIMEOUT_MOST_MS, None));

    // A Nextcloud server proves itself: its CalDAV root with the
    // profile's user and the password kept on the host.
    let calendars = bundled().get("vdirsyncer").unwrap().clone();
    let site = with_values(4, "vdirsyncer", Some("nextcloud"), &[("server", "https://cloud.example.com/"), ("username", "bob")]);
    let IntegrationOp::Probe { http, .. } = plan_probe(&calendars, Some(&site), 10_000).unwrap() else { panic!("a probe") };
    assert_eq!(http, Some(HttpProbe { url: "https://cloud.example.com/remote.php/dav/".into(), user: "bob".into(), password_env: "VDIRSYNCER_PASSWORD".into(), method: HttpProbeMethod::Propfind, ..HttpProbe::default() }));
    // Never to this machine or its network, whatever the profile says.
    for bad in ["https://127.0.0.1", "https://10.0.0.5", "https://cloud.local", "http://cloud.example.com"] {
        let site = with_values(4, "vdirsyncer", Some("nextcloud"), &[("server", bad), ("username", "bob")]);
        assert!(plan_probe(&calendars, Some(&site), 10_000).is_err(), "{bad}");
    }
    // WordPress signs in to nothing: no site is asked, whatever a
    // profile from when it took a site and a password still keeps.
    let wp = bundled().get("wp-cli").unwrap().clone();
    for kept in [with_values(5, "wp-cli", None, &[]), with_values(5, "wp-cli", None, &[("site", "https://blog.example.com"), ("username", "bob")])] {
        let IntegrationOp::Probe { http, run, .. } = plan_probe(&wp, Some(&kept), 10_000).unwrap() else { panic!("a probe") };
        assert_eq!((http, run.secret_envs, run.required_secret_envs), (None, v(&[]), v(&[])), "a folder or SSH has no site to ask");
    }
    // One that signs in to nothing but may keep a key asks for
    // something: a value it does not declare is refused, never dropped.
    let browser = bundled().get("agent-browser").unwrap().clone();
    let kept = with_values(7, "agent-browser", None, &[("agent_browser_provider", "browseruse")]);
    assert!(plan_profile(&browser, Some(&kept), plan_run(&browser, "work", &v(&["open", "https://example.com"])).unwrap()).unwrap_err().contains("not a field"));

    // Track 1b R2: with more than one way in, a check runs under the
    // one named, or is refused; never passed for want of a test.
    let missing = plan_probe_with_provider(&calendars, None, None, 10_000).unwrap_err();
    assert!(missing.contains("more than one") || missing.contains("way in"), "{missing}");
    assert!(plan_probe(&calendars, Some(&with_values(6, "vdirsyncer", None, &[])), 10_000).is_err(), "a profile from before that names none");
    assert!(plan_probe_with_provider(&calendars, None, Some("nope"), 10_000).unwrap_err().contains("nope"));
    let site_alone = plan_probe_with_provider(&calendars, None, Some("nextcloud"), 10_000).unwrap_err();
    assert!(site_alone.contains("name the profile"), "a site's check needs the profile's site: {site_alone}");
    let IntegrationOp::Probe { http, run, .. } = plan_probe_with_provider(&calendars, None, Some("google"), 10_000).unwrap() else { panic!("a probe") };
    assert_eq!((http, run.profile.as_str()), (None, DEFAULT_PROFILE));
    // One with no ways in of its own checks under its only one, named or not.
    assert!(plan_probe_with_provider(&github, None, None, 10_000).is_ok());
    assert!(plan_probe_with_provider(&github, None, Some("nope"), 10_000).is_err(), "a way in named that it has not");
}

#[test]
fn a_stdio_mcp_servers_probe_is_its_handshake_and_its_read_only_test_tool() {
    // Perplexity's server ignores its arguments: its key is proved by
    // one search, called by the host once the server answers.
    let perplexity = bundled().get("perplexity").unwrap().clone();
    assert!(plan_run(&perplexity, "work", &[]).unwrap_err().contains("an MCP server"), "never run for an agent's call");
    let IntegrationOp::Probe { run, cleanup_args, http, mcp, .. } = plan_probe(&perplexity, None, 30_000).unwrap() else { panic!("a probe") };
    assert_eq!(run.program, "perplexity-mcp");
    assert!(run.argv.is_empty() && cleanup_args.is_empty() && http.is_none(), "no CLI test: {:?}", run.argv);
    assert_eq!(run.secret_envs, v(&["PERPLEXITY_API_KEY"]));
    let tool = mcp.and_then(|mcp| mcp.tool).expect("its test tool");
    assert_eq!(tool.name, "perplexity_search");
    assert!(tool.arguments.contains_key("query"));
    let op = plan_probe(&perplexity, None, 30_000).unwrap();
    assert!(op.needs_mcp_probe_feature());

    // A server with a CLI test of its own (EdgarTools' `--test`) runs it
    // as any program's; one with neither, its handshake alone.
    let edgar = bundled().get("edgartools").unwrap().clone();
    let IntegrationOp::Probe { run, mcp, .. } = plan_probe(&edgar, None, 30_000).unwrap() else { panic!("a probe") };
    assert_eq!((run.argv, mcp), (v(&["--test"]), None));
    let pdb = bundled().get("rcsb-pdb").unwrap().clone();
    let IntegrationOp::Probe { run, mcp, .. } = plan_probe(&pdb, None, 30_000).unwrap() else { panic!("a probe") };
    assert!(run.argv.is_empty());
    assert_eq!(mcp, Some(McpProbe { tool: None }), "the handshake alone");

    // A CLI's probe never carries one.
    assert_eq!(mcp_probe(bundled().get("github").unwrap(), None).unwrap(), None);
}

/// Nextcloud Talk and Telegram (D2-c follow-up, `waves/active` #21780):
/// stdio MCP servers whose Connect check is one read-only tool, never a
/// run for an agent's call; Nextcloud Talk installed wheels-only from
/// PyPI, Telegram from one audited commit of its upstream's repository.
#[test]
fn nextcloud_talk_and_telegram_probe_with_one_read_and_install_as_pinned() {
    let catalog = bundled();
    let talk = catalog.get("nextcloud-talk").expect("nextcloud-talk is bundled").clone();
    let telegram = catalog.get("telegram").expect("telegram is bundled").clone();
    for entry in [&talk, &telegram] {
        assert!(plan_run(entry, "work", &[]).unwrap_err().contains("an MCP server"), "{}: never run for an agent's call", entry.id);
    }

    // Nextcloud Talk: its pinned args, its probe one listing of rooms.
    let op = plan_probe(&talk, None, 30_000).unwrap();
    assert!(op.needs_mcp_probe_feature());
    let IntegrationOp::Probe { run, cleanup_args, http, mcp, expect_json, .. } = &op else { panic!("a probe") };
    assert_eq!(run.program, "nextcloud-mcp-server");
    assert_eq!(run.fixed_args, v(&["run", "--transport", "stdio", "--enable-app", "talk", "--no-oauth"]));
    assert!(run.argv.is_empty() && cleanup_args.is_empty() && http.is_none() && expect_json.is_empty());
    assert_eq!(run.secret_envs, v(&["NEXTCLOUD_PASSWORD"]));
    for (name, value) in [("SETTINGS_FILE_FOR_DYNACONF", ""), ("CORE_LOADERS_FOR_DYNACONF", ""), ("MCP_DISABLE_CAPABILITY_GATING", "false"), ("ENABLE_DCR", "false")] {
        assert_eq!(run.env_defaults.get(name).map(String::as_str), Some(value), "{name}");
    }
    let tool = mcp.as_ref().and_then(|mcp| mcp.tool.as_ref()).expect("its test tool");
    assert_eq!((tool.name.as_str(), tool.arguments.is_empty()), ("talk_list_conversations", true));
    let order = plan_install_in(&talk, &catalog).unwrap();
    // One install with Nextcloud Files, which runs the same program from the same pin.
    assert_eq!((order.plugin_id.as_str(), order.program.as_deref(), order.version.as_deref()), ("dev.pill.nextcloud-files", Some("nextcloud-mcp-server"), Some("0.304.0+py312")));
    let InstallStep::Command { argv, expected_version, uv_package, bin_dir, files, .. } = &order.step else { panic!("{:?}", order.step) };
    assert_eq!(argv, &v(&["uv", "tool", "install", "--no-cache", "--python", "3.12", "--no-build", "nextcloud-mcp-server==0.304.0"]));
    assert_eq!((expected_version.as_str(), uv_package.as_deref(), bin_dir.as_deref()), ("0.304.0", Some("nextcloud-mcp-server"), Some("bin")));
    assert!(files.is_empty());

    // Telegram: no args, its probe get_me held to a JSON check.
    let op = plan_probe(&telegram, None, 30_000).unwrap();
    assert!(op.needs_mcp_probe_feature() && op.needs_mcp_json_probe_feature());
    let IntegrationOp::Probe { run, cleanup_args, http, mcp, expect_json, .. } = &op else { panic!("a probe") };
    assert_eq!(run.program, "telegram-mcp");
    assert!(run.fixed_args.is_empty() && run.argv.is_empty() && cleanup_args.is_empty() && http.is_none());
    assert_eq!(run.secret_envs, v(&["TELEGRAM_API_HASH", "TELEGRAM_SESSION_STRING"]));
    for (name, value) in [("PYTHON_DOTENV_DISABLED", "1"), ("TELEGRAM_ALLOW_SERVER_ROOTS_FALLBACK", "0"), ("TELEGRAM_EVENT_FEED", "0"), ("TELEGRAM_EVENT_FEED_FILE", "")] {
        assert_eq!(run.env_defaults.get(name).map(String::as_str), Some(value), "{name}");
    }
    assert!(!run.env_defaults.contains_key("MCP_TRANSPORT"), "stdio is upstream's default, never set");
    assert!(!run.env_defaults.contains_key("TELEGRAM_SERVER_ROOTS_ONLY"), "no server roots: the client's MCP Roots alone bound the file tools");
    for prefix in ["/", "~", ".", "\\"] {
        assert!(run.blocked_arg_prefixes.iter().any(|p| p == prefix), "{prefix}");
    }
    let tool = mcp.as_ref().and_then(|mcp| mcp.tool.as_ref()).expect("its test tool");
    assert_eq!((tool.name.as_str(), tool.arguments.is_empty()), ("get_me", true));
    assert_eq!(expect_json, &BTreeMap::from([("type".to_owned(), json!("user"))]));
    let order = plan_install_in(&telegram, &catalog).unwrap();
    // Its folder keyed by the commit, its constraints and what is installed beside it too; the version uv's list is held to, the version alone.
    assert_eq!((order.plugin_id.as_str(), order.program.as_deref(), order.version.as_deref()), ("dev.pill.telegram", Some("telegram-mcp"), Some("3.5.93+5d1c740ce810.c-0fc4c169fb4d.w-c6260076c4b5.py312")));
    let InstallStep::Command { argv, expected_version, uv_package, bin_dir, files, .. } = &order.step else { panic!("{:?}", order.step) };
    let constraints = format!("{INSTALL_DIR}/constraints.txt");
    assert_eq!(argv, &v(&["uv", "tool", "install", "--no-cache", "--python", "3.12", "--constraints", constraints.as_str(), "--with", "python-socks==3.2.2", "telegram-mcp @ git+https://github.com/chigwell/telegram-mcp.git@5d1c740ce810a4e4d43d2302c43b9af63c542f2c"]));
    assert!(!argv.iter().any(|word| word == "--no-build"), "a git checkout is built: never claimed wheels-only");
    assert_eq!((expected_version.as_str(), uv_package.as_deref(), bin_dir.as_deref()), ("3.5.93", Some("telegram-mcp"), Some("bin")));
    assert_eq!(files.get("constraints.txt").map(String::as_str), Some("telethon>=1.45,<2\nmcp>=1.30,<2\npython-dotenv>=1.2.2,<2\ncryptography>=50\n"), "{files:?}");
    // It travels as JSON, and reads back the same.
    let wire = serde_json::to_value(IntegrationOp::Install { install: order.clone() }).unwrap();
    assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), IntegrationOp::Install { install: order });

    // The catalog read shows both on the messaging shelf, each with its secrets' keys.
    for (id, at, keys) in [("nextcloud-talk", "/auth/secrets", vec!["password"]), ("telegram", "/auth/providers/1/secrets", vec!["api_hash", "session_string"])] {
        let read = catalog_entry(catalog.get(id).unwrap());
        assert_eq!((read["manifest_id"].as_str(), read["category"].as_str(), read["subcategory"].as_str()), (Some(format!("dev.pill.{id}").as_str()), Some("everyday_personal"), Some("messaging")), "{id}: {read}");
        let said: Vec<&str> = read.pointer(at).unwrap().as_array().unwrap().iter().filter_map(|secret| secret["key"].as_str()).collect();
        assert_eq!(said, keys, "{id}");
    }

    // A custom copy may not keep the git source: refused on read, and by the planner.
    let mut raw = telegram.raw.read();
    raw["tier"] = json!("custom");
    raw["built_in"] = json!(false);
    raw["id"] = json!("com.example.telegram");
    let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
    let wrong = manifest.check(None, false).unwrap_err();
    assert!(wrong.iter().any(|why| why.contains("install.git_url and install.git_rev are only for audited packages Pill ships")), "{wrong:?}");
    let custom = Entry { id: "custom-telegram".into(), manifest, raw: raw.into(), package_dir: None };
    assert!(plan_install(&custom).unwrap_err().contains("audited"));
}

/// Telegram's own sign-in (`#53416`): planned for the machine, which
/// runs it on its own app; its session never named but as a variable; no
/// app of the member's taken; and a profile from before it, with its
/// pasted session string, planned as it was.
#[test]
fn a_telegram_profile_signs_in_on_its_machine_and_one_from_before_runs_as_it_did() {
    use pill_proto::integrations_exec::{TelegramAuthMode, TELEGRAM_NO_DEFAULT_APP};
    let catalog = bundled();
    let telegram = catalog.get("telegram").unwrap();
    let hosted = |row: &IntegrationProfileRow| plan_mcp_run(telegram, Some(row)).unwrap();

    // On the machine's app, which the plan does not name; its session
    // required.
    let pills = with_values(1, "telegram", Some("telegram_login"), &[]);
    let run = hosted(&pills);
    assert_eq!(run.telegram_auth, Some(TelegramAuthRun { mode: TelegramAuthMode::Qr }));
    assert_eq!((run.secret_envs.clone(), run.required_secret_envs.clone()), (v(&["TELEGRAM_SESSION_STRING"]), v(&["TELEGRAM_SESSION_STRING"])));
    assert!(!serde_json::to_string(&run).unwrap().contains("TELEGRAM_API_"), "{run:?}");
    // It takes no app of the member's, as a value or as a secret.
    assert_eq!(check_profile_values_of(telegram, Some("telegram_login"), &BTreeMap::new()), Ok(()));
    for stray in ["api_id", "api_hash"] {
        let fields = BTreeMap::from([(stray.to_owned(), "12345".to_owned())]);
        assert!(check_profile_values_of(telegram, Some("telegram_login"), &fields).unwrap_err().contains("is not a field of this way in"), "{stray}");
    }
    assert!(secret_names(telegram, Some("telegram_login")).is_empty());
    for stray in ["api_hash", "session_string"] {
        assert!(named_secrets(telegram, Some("telegram_login"), [stray.to_owned()]).is_err(), "{stray}");
    }
    // One from before names no way in, and one that chose the pasted
    // way: neither is anything but what it was.
    for provider in [None, Some("session_string")] {
        let before = with_values(3, "telegram", provider, &[("api_id", "12345")]);
        let run = hosted(&before);
        assert_eq!((run.telegram_auth, run.profile_env.get("TELEGRAM_API_ID").map(String::as_str)), (None, Some("12345")), "{provider:?}");
        assert_eq!(run.required_secret_envs, v(&["TELEGRAM_API_HASH", "TELEGRAM_SESSION_STRING"]), "{provider:?}");
        let probe = plan_probe(telegram, Some(&before), 1_000).unwrap();
        assert!(!probe.needs_telegram_auth_feature(), "{provider:?}: a machine from before still runs it");
        assert!(crate::files::telegram_auth_gate(&probe, false, false, "Studio").is_ok());
        assert!(plan_owner_step_for(telegram, Some(&before), OwnerStep::Login).unwrap_err().contains("login_args"), "{provider:?}: nothing to run");
    }

    // The sign-in and sign-out are the machine's own: no program's words.
    let login = plan_owner_step_for(telegram, Some(&pills), OwnerStep::Login).unwrap();
    assert!(login.argv.is_empty() && login.telegram_auth.is_some());
    assert!(plan_owner_step_for(telegram, Some(&pills), OwnerStep::Logout).unwrap().argv.is_empty());
    assert!(plan_owner_step(telegram, "work", Some("telegram_login"), OwnerStep::Login).unwrap().telegram_auth.is_some(), "with no profile yet");

    // Only to a machine that can: told to update, or to be given an
    // official build.
    let start = |run: &IntegrationRunSpec| IntegrationOp::OwnerStepStart { session_id: "ostep_x".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
    let gate = |op: &IntegrationOp, auth, app| crate::files::telegram_auth_gate(op, auth, app, "Studio");
    assert!(gate(&start(&login), false, true).unwrap_err().contains("Studio runs a Pill from before Telegram sign-in"));
    assert_eq!(gate(&start(&login), true, false), Err(TELEGRAM_NO_DEFAULT_APP.into()));
    assert!(gate(&start(&login), true, true).is_ok());
    assert!(gate(&plan_probe(telegram, Some(&pills), 1_000).unwrap(), true, false).is_err());
    let out = IntegrationOp::OwnerStep { run: plan_owner_step_for(telegram, Some(&pills), OwnerStep::Logout).unwrap(), step: OwnerStep::Logout, timeout_ms: 1, code: None };
    assert!(gate(&out, true, false).is_ok(), "signed out whatever the machine holds");
}

/// InBody's tools return their own errors as ordinary answers
/// (`{"status": "error"}`, `isError: false`): its Connect check calls
/// `get_scan_count` and holds the answer to `{"status": "success"}`,
/// only on a machine that matches it (`#20497` P1-1).
#[test]
fn inbodys_probe_holds_its_test_tools_answer_to_its_json_check() {
    let inbody = bundled().get("inbody").unwrap().clone();
    let op = plan_probe(&inbody, None, 30_000).unwrap();
    let IntegrationOp::Probe { run, cleanup_args, http, mcp, expect_json, .. } = &op else { panic!("a probe") };
    assert_eq!(run.program, "inbody-api-mcp");
    assert!(run.argv.is_empty() && cleanup_args.is_empty() && http.is_none());
    assert_eq!(run.secret_envs, v(&["INBODY_LOGIN_ID", "INBODY_LOGIN_PW"]));
    let tool = mcp.as_ref().and_then(|mcp| mcp.tool.as_ref()).expect("its test tool");
    assert_eq!((tool.name.as_str(), tool.arguments.is_empty()), ("get_scan_count", true));
    assert_eq!(expect_json, &BTreeMap::from([("status".to_owned(), json!("success"))]));
    assert!(op.needs_mcp_probe_feature() && op.needs_mcp_json_probe_feature() && op.needs_runtime_v3_feature());

    // Any stdio MCP server's test tool may carry one; one without keeps
    // to the MCP check alone.
    let mut raw = bundled().get("perplexity").unwrap().raw.read();
    raw["auth"]["test_json_match"] = json!({ "status": "success" });
    let IntegrationOp::Probe { mcp, expect_json, .. } = plan_probe(&checked(raw), None, 30_000).unwrap() else { panic!("a probe") };
    assert!(mcp.is_some_and(|mcp| mcp.tool.is_some()) && expect_json.len() == 1);
    assert!(!plan_probe(&bundled().get("perplexity").unwrap().clone(), None, 30_000).unwrap().needs_mcp_json_probe_feature());
}

/// `#20768` Review 2: a JSON check is refused, never sent, beside a
/// site's check or a bare handshake, neither of which prints JSON of its
/// own. The manifest's own check refuses both; the plan holds them too.
#[test]
fn a_json_check_is_refused_beside_a_sites_check_or_a_bare_handshake() {
    let expect = BTreeMap::from([("status".to_owned(), json!("success"))]);
    // vdirsyncer's Nextcloud way in proves itself on its server.
    let mut calendars = bundled().get("vdirsyncer").unwrap().clone();
    calendars.manifest.auth.providers.iter_mut().find(|way| way.id == "nextcloud").expect("its Nextcloud way in").test_json_match = expect.clone();
    let site = with_values(4, "vdirsyncer", Some("nextcloud"), &[("server", "https://cloud.example.com/"), ("username", "bob")]);
    let refused = plan_probe(&calendars, Some(&site), 10_000).unwrap_err();
    assert!(refused.contains("checks a test's JSON and names no test that prints it"), "{refused}");
    // Perplexity's server with no test tool: its handshake alone.
    let mut bare = bundled().get("perplexity").unwrap().clone();
    bare.manifest.auth.test_mcp_tool = None;
    assert!(matches!(plan_probe(&bare, None, 30_000).unwrap(), IntegrationOp::Probe { mcp: Some(McpProbe { tool: None }), .. }), "a bare handshake without a JSON check");
    bare.manifest.auth.test_json_match = expect;
    let refused = plan_probe(&bare, None, 30_000).unwrap_err();
    assert!(refused.contains("checks a test's JSON and names no test that prints it"), "{refused}");
}

#[test]
fn a_stdio_mcp_servers_probe_never_falls_back_to_a_handshake_when_its_way_in_is_unknown() {
    // Two ways in, each proved by its own tool call (Review 1 P2-1).
    let mut raw = bundled().get("perplexity").unwrap().raw.read();
    let way = |id: &str| json!({ "id": id, "name": format!("Way {id}"), "flow": "api_key_guided", "secrets": [{ "name": "api_key", "env": "PERPLEXITY_API_KEY", "label": "API key" }], "test_mcp_tool": { "name": "perplexity_search", "arguments": { "query": id } } });
    raw["auth"] = json!({ "providers": [way("a"), way("b")] });
    let two = checked(raw);
    // No profile, or one kept from before its way in was named: refused.
    for row in [None, Some(profile(7, "Old"))] {
        let why = plan_probe(&two, row.as_ref(), 30_000).expect_err("never a handshake-only pass");
        assert!(why.contains("name the way in"), "{why}");
        assert!(mcp_probe(&two, None).is_err());
    }
    // A profile that names its way in gets that way's own tool.
    let row = with_values(8, "perplexity", Some("b"), &[]);
    let IntegrationOp::Probe { mcp, .. } = plan_probe(&two, Some(&row), 30_000).unwrap() else { panic!("a probe") };
    let tool = mcp.and_then(|mcp| mcp.tool).expect("way b's tool");
    assert_eq!(tool.arguments["query"], "b");
    assert!(mcp_probe(&two, Some("nope")).unwrap_err().contains("not one of this integration's ways in"));
}

#[test]
fn the_owners_sign_in_carries_the_profiles_values_under_its_way_in() {
    let mut raw = bundled().get("github").unwrap().raw.read();
    raw["auth"]["fields"] = json!([{ "name": "enterprise", "label": "Enterprise host", "type": "host", "env": "GH_HOST" }]);
    let github = checked(raw);
    let row = with_values(6, "github", None, &[("enterprise", "ghe.example.com")]);
    let login = plan_owner_step_for(&github, Some(&row), OwnerStep::Login).unwrap();
    assert_eq!(login.profile, "work");
    assert_eq!(login.profile_env.get("GH_HOST").map(String::as_str), Some("ghe.example.com"));
    assert_eq!(plan_owner_step_for(&github, None, OwnerStep::Probe).unwrap().profile, DEFAULT_PROFILE);
}

/// Pillar 5 (`#11838`): a Your Browser profile's agent works in the
/// browser that profile is paired with, and never names another.
#[test]
fn a_your_browser_profile_binds_its_own_browser_and_a_caller_names_none() {
    let browser = bundled().get("your-browser").unwrap().clone();
    let mut row = with_values(7, "your-browser", None, &[("browser_id", "b-2"), ("browser_app", "Google Chrome"), ("browser_name", "Chrome 2")]);
    row.slug = "chrome-2".into();
    let run = plan_profile(&browser, Some(&row), plan_run(&browser, "chrome-2", &v(&["session", "start", "--json"])).unwrap()).unwrap();
    assert_eq!(run.arg_bindings.len(), 8, "session start, open, recipe run and five of video: {:?}", run.arg_bindings);
    assert_eq!(run.arg_bindings[0], ArgBinding { subcommand: v(&["session", "start"]), flag: "--browser".into(), value: "b-2".into(), unless_flag: None });
    assert_eq!(pill_proto::integrations_exec::bind_args(&run.arg_bindings, &run.prefix_args, &run.fixed_args, &run.argv).unwrap(), v(&["session", "start", "--browser", "b-2", "--json"]));
    // A caller's own `--browser` is refused when planned.
    for argv in [v(&["session", "start", "--browser", "b-1"]), v(&["session", "start", "--browser=b-1"]), v(&["video", "list", "--browser", "b-1"])] {
        assert!(plan_run(&browser, "chrome-2", &argv).unwrap_err().contains("--browser"), "{argv:?}");
    }
    // Its stored recordings are its own browser's, and an empty
    // `--session` leaves no call to whichever session `bsk` finds.
    let ran = |argv: &[&str]| bound_args(&run, &v(argv)).unwrap();
    for sub in ["status", "stop", "save", "list", "discard"] {
        assert_eq!(ran(&["video", sub, "--json"]), v(&["video", sub, "--browser", "b-2", "--json"]));
    }
    for empty in [&["open", "--session=", "x"][..], &["open", "--session", "", "x"]] {
        assert_eq!(ran(empty), [&v(&["open", "--browser", "b-2"])[..], &v(&empty[1..])].concat());
    }
    // `open` in a named session names the browser too, and `bsk` refuses
    // one in another's (`#84626` P2-2); `recipe run` takes not both.
    assert_eq!(ran(&["open", "--session", "s-1", "x"]), v(&["open", "--browser", "b-2", "--session", "s-1", "x"]));
    assert_eq!(ran(&["recipe", "run", "r", "--session", "s-1"]), v(&["recipe", "run", "r", "--session", "s-1"]));
    // A profile paired before Wave A3b-2, or not paired yet, binds no
    // browser: a call that would be bound is refused, never run on
    // whichever browser is online; one that is not bound runs.
    let old = plan_profile(&browser, Some(&profile(8, "Old")), plan_setup(&browser, "old").unwrap()).unwrap();
    assert!(old.arg_bindings.iter().all(|b| b.value.is_empty()) && old.arg_bindings.len() == 8);
    for picks in [&["video", "list"][..], &["open", "--session=", "x"], &["open", "--session", "s-1", "x"]] {
        assert!(bound_args(&old, &v(picks)).is_err(), "{picks:?}");
    }
    let said = pill_proto::integrations_exec::bind_args(&old.arg_bindings, &old.prefix_args, &old.fixed_args, &v(&["session", "start"])).unwrap_err();
    assert!(said.contains("has none yet") && said.contains("pairs"), "{said}");
    assert_eq!(pill_proto::integrations_exec::bind_args(&old.arg_bindings, &old.prefix_args, &old.fixed_args, &v(&["tab", "list"])).unwrap(), v(&["tab", "list"]));
    assert_eq!(pill_proto::integrations_exec::bind_args(&old.arg_bindings, &old.prefix_args, &old.fixed_args, &v(&["recipe", "run", "r", "--session", "s-1"])).unwrap(), v(&["recipe", "run", "r", "--session", "s-1"]), "a named session has its browser");
    let bad = with_values(9, "your-browser", None, &[("browser_id", "--all")]);
    assert!(plan_profile(&browser, Some(&bad), plan_setup(&browser, "work").unwrap()).is_err());
    // Its smoke test names one browser.
    let pair = pair_spec_of(&browser, plan_setup(&browser, "chrome-2").unwrap()).unwrap();
    assert!(pair.smoke_test_args.contains(&BROWSER_ID_WORD.to_owned()), "{:?}", pair.smoke_test_args);
}

/// `#84271` P2-2 and P2-3: every profile's sessions are on one `bsk`
/// service, so a call names its own by its profile and its thread, at
/// every level, and none ends, lists or picks another's.
#[test]
fn a_your_browser_call_never_reaches_another_profiles_sessions() {
    let browser = bundled().get("your-browser").unwrap().clone();
    let scope = |run: &IntegrationRunSpec| run.profile_env.get("BSK_SCOPE").cloned().expect("a name of its own");
    let threads: Vec<ThreadId> = ["thr_01ARZ3NDEKTSV4RRFFQ69G5F01", "thr_01ARZ3NDEKTSV4RRFFQ69G5F02"].iter().map(|id| id.parse().unwrap()).collect();
    let mut names = std::collections::BTreeSet::new();
    for profile in ["chrome", "chrome-2"] {
        for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
            let run = plan_run_for_tier(&browser, profile, tier, &v(&["snapshot"])).unwrap();
            assert_eq!(scope(&run), format!("pill.dev.pill.your-browser.{profile}"));
            assert_eq!(run.profile_env["BSK_HOME"], SHARED_DIR, "one service, whichever profile");
            for thread in &threads {
                let mut own = run.clone();
                scope_to_thread(&browser, &mut own, thread);
                assert_eq!(scope(&own), format!("pill.dev.pill.your-browser.{profile}.{thread}"));
                names.insert(scope(&own));
            }
        }
        assert_eq!(scope(&plan_setup(&browser, profile).unwrap()), format!("pill.dev.pill.your-browser.{profile}"), "its owner's test too");
    }
    assert_eq!(names.len(), 4, "no two threads or profiles share one: {names:?}");
    for argv in [&["snapshot", "--scope", "pill.dev.pill.your-browser.chrome"][..], &["--scope=default", "read"], &["close", "--all"], &["session", "stop", "--all"], &["status", "--json"], &["session", "list"], &["logs"], &["ledger", "status"], &["--json", "ledger", "status"], &["ledger", "resolve", "--operation-id", "op-1"], &["record", "start"], &["record", "stop"], &["--json", "record", "stop"]] {
        assert!(plan_run(&browser, "chrome-2", &v(argv)).unwrap_err().contains("blocked"), "{argv:?}");
    }
    // One with no such service is told no name.
    let github = bundled().get("github").unwrap().clone();
    let mut run = plan_run(&github, "work", &v(&["pr", "list"])).unwrap();
    let before = run.profile_env.clone();
    scope_to_thread(&github, &mut run, &threads[0]);
    assert_eq!(run.profile_env, before);
}

const BROWSER_ID_WORD: &str = pill_proto::integrations_exec::BROWSER_ID;

/// `#62133` P2-1: which shipped tools a Windows machine without its
/// administrator setup lets in: those that can reach no network.
#[test]
fn a_tool_runs_offline_only_where_no_call_of_it_could_reach_the_network() {
    let catalog = Catalog::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins"));
    let offline = |id: &str| runs_offline(&catalog.get(id).unwrap_or_else(|| panic!("{id} is shipped")).manifest);
    for id in ["pandoc", "hledger", "pdfcpu", "quarto"] {
        assert!(offline(id), "{id}");
    }
    for (id, why) in [("github", "its hosts"), ("gitlab", "its hosts, and a profile's own"), ("aws", "its sign-in"), ("docker", "its hosts"), ("your-browser", "its extension's loopback"), ("dia", "a server"), ("notion", "a vendor's server")] {
        assert!(!offline(id), "{id}: {why}");
    }
    // Each reason alone is enough.
    let pandoc = catalog.get("pandoc").unwrap().manifest.clone();
    let mut hosted = pandoc.clone();
    hosted.permissions.network = v(&["api.example.com"]);
    assert!(!runs_offline(&hosted));
    let mut sited = pandoc.clone();
    sited.auth.fields = catalog.get("gitlab").unwrap().manifest.auth.ways().iter().flat_map(|way| way.fields.iter()).filter(|field| names_a_host(field)).cloned().collect();
    assert!(!sited.auth.fields.is_empty() && !runs_offline(&sited), "a profile may name a host");
    let mut ranged = pandoc.clone();
    ranged.permissions.network_cidrs = v(&["149.154.160.0/20"]);
    assert!(!runs_offline(&ranged), "it dials addresses");
    let mut talks = pandoc.clone();
    talks.permissions.unix_sockets = v(&["/var/run/app.sock"]);
    assert!(!runs_offline(&talks), "a daemon answers it");
    let mut served = pandoc;
    served.runtime.mode = RuntimeMode::StdioMcp;
    assert!(!runs_offline(&served));
}

/// Which shipped servers a Windows machine that holds one needs its
/// administrator setup for: each held one that could reach the network, by a
/// host, a profile's own or an address range. One held in no sandbox needs
/// nothing of it.
#[test]
fn a_held_server_needs_the_network_unless_no_session_of_it_could_reach_it() {
    let catalog = bundled();
    let needs = |id: &str| {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is shipped"));
        (mcp_confined(entry), mcp_needs_network(entry))
    };
    assert_eq!(needs("openscad"), (true, false));
    for id in ["figma", "google-search-console", "exa", "perplexity", "telegram", "nextcloud-files", "nextcloud-talk", "defectdojo", "dependency-track"] {
        assert_eq!(needs(id), (true, true), "{id}");
    }
    assert_eq!(needs("freecad"), (false, false), "held in none");
}

/// The address ranges a run may reach are an audited built-in's own
/// (`permissions.network_cidrs`), each checked, once, and never past
/// the most there may be; Telegram's server, held in its machine's
/// sandbox whichever way it signs in, carries Telegram's alone.
#[test]
fn a_runs_address_ranges_are_an_audited_built_ins_alone() {
    const TELEGRAM: [&str; 14] = [
        "91.108.56.0/22", "91.108.4.0/22", "91.108.8.0/22", "91.108.16.0/22", "91.108.12.0/22", "149.154.160.0/20", "91.105.192.0/23", "91.108.20.0/22", "185.76.151.0/24", "2001:b28:f23d::/48", "2001:b28:f23f::/48",
        "2001:67c:4e8::/48", "2001:b28:f23c::/48", "2a0a:f280::/32",
    ];
    let catalog = bundled();
    let telegram = catalog.get("telegram").unwrap();
    for provider in [None, Some("telegram_login"), Some("session_string")] {
        let row = with_values(1, "telegram", provider, if provider == Some("telegram_login") { &[] } else { &[("api_id", "12345")] });
        let run = plan_mcp_run(telegram, Some(&row)).unwrap();
        assert_eq!(run.allowed_cidrs, v(&TELEGRAM), "{provider:?}");
        assert!(run.proxied && run.allowed_hosts.is_empty() && run.reaches_network() && run.needs_egress_cidrs_feature(), "{provider:?}");
    }
    assert!(mcp_needs_egress_cidrs(telegram) && !runs_offline(&telegram.manifest));
    // Its Connect check runs as its machine's own, held to nothing.
    assert!(!plan_probe(telegram, None, 1_000).unwrap().needs_egress_cidrs_feature());
    // The only built-in that names any.
    let others: Vec<&str> = catalog.iter().filter(|entry| !entry.manifest.permissions.network_cidrs.is_empty()).map(|entry| entry.id.as_str()).collect();
    assert_eq!(others, ["telegram"]);

    let ranged = |cidrs: &[&str], change: fn(&mut IntegrationManifest)| {
        let mut entry = telegram.clone();
        entry.manifest.permissions.network_cidrs = v(cidrs);
        change(&mut entry.manifest);
        entry
    };
    let odd = ranged(&["149.154.160.0/20", "149.154.160.0/20", " 91.108.4.0/22", "91.108.5.0/22", "10.0.0.0/16", "0.0.0.0/0", "::ffff:149.154.160.0/116", "2A0A:F280::/32", "2a0a:f280::/32"], |_| {});
    assert_eq!(plan_mcp_run(&odd, None).unwrap().allowed_cidrs, v(&["149.154.160.0/20", "2a0a:f280::/32"]), "each once, checked; the rest never reached");
    let many: Vec<String> = (0..40).map(|n| format!("8.8.{n}.0/24")).collect();
    let many = ranged(&many.iter().map(String::as_str).collect::<Vec<_>>(), |_| {});
    assert_eq!(plan_mcp_run(&many, None).unwrap().allowed_cidrs.len(), NETWORK_CIDRS_MOST);
    // Not Pill's own, whatever it says: none, though its checks were got past.
    for custom in [ranged(&["149.154.160.0/20"], |m| m.built_in = false), ranged(&["149.154.160.0/20"], |m| m.tier = IntegrationTier::Custom)] {
        assert!(manifest_cidrs(&custom.manifest).is_empty() && !mcp_needs_egress_cidrs(&custom));
    }
}

/// `#17089`: a run carries the hosts its manifest names
/// (`permissions.network`), and its profile's own public site or
/// server; never an address, `localhost` or this machine's network.
#[test]
fn a_runs_allowed_hosts_are_its_manifests_network_and_its_profiles_public_site() {
    let catalog = bundled();
    let github = catalog.get("github").unwrap();
    let run = plan_run(github, "work", &v(&["pr", "list"])).unwrap();
    assert_eq!(run.allowed_hosts, v(&["github.com", "api.github.com", "uploads.github.com", "codeload.github.com", "*.githubusercontent.com", "*.blob.core.windows.net"]));
    assert!(pill_proto::integrations_exec::host_matches_allowlist("productionresultssa32.blob.core.windows.net", &run.allowed_hosts), "Actions logs and artifacts redirect to numbered storage shards");
    assert!(!pill_proto::integrations_exec::host_matches_allowlist("blob.core.windows.net", &run.allowed_hosts), "the wildcard never covers its bare apex");
    assert!(!pill_proto::integrations_exec::host_matches_allowlist("evil.example.com", &run.allowed_hosts));
    let mut odd = github.clone();
    odd.manifest.permissions.network = v(&["api.github.com", "API.github.com", "localhost", "127.0.0.1", "*.com", "*", "db.internal", " uploads.github.com "]);
    assert_eq!(plan_run(&odd, "work", &[]).unwrap().allowed_hosts, v(&["api.github.com", "uploads.github.com"]), "each once, checked; the rest never reached");

    for (value, host) in [
        ("https://blog.example.com", Some("blog.example.com")),
        ("https://Blog.Example.com:8443/wp-json?x=1", Some("blog.example.com")),
        ("http://public.example.org/path", Some("public.example.org")),
        ("gitlab.example.com", Some("gitlab.example.com")),
        ("gitlab.example.com:8443", Some("gitlab.example.com")),
        ("http://localhost:8188", None),
        ("http://127.0.0.1:8188", None),
        ("https://10.0.0.5", None),
        ("https://[::1]:443", None),
        ("https://nas.local", None),
        ("https://box.internal/x", None),
        ("https://user@blog.example.com", None),
        ("ftp://files.example.com", None),
        ("https://example.com:notaport", None),
        ("intranet", None),
        ("*.example.com", None),
        ("https://*.example.com/x", None),
    ] {
        assert_eq!(field_host(value).as_deref(), host, "{value}");
    }

    // A self-hosted GitLab's server, from its profile's `host` field, or
    // the way's default when it names none.
    let gitlab = catalog.get("gitlab").unwrap();
    let row = |fields: &[(&str, &str)]| -> IntegrationProfileRow {
        serde_json::from_value(json!({
            "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F77", "integration_id": "gitlab", "name": "Work", "slug": "work", "provider": "token",
            "fields": fields.iter().map(|(k, v)| ((*k).to_owned(), json!(v))).collect::<serde_json::Map<String, Value>>(),
            "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0,
        }))
        .unwrap()
    };
    let base = plan_run(gitlab, "work", &[]).unwrap();
    assert_eq!(base.allowed_hosts, v(&["gitlab.com"]));
    let hosted = plan_profile(gitlab, Some(&row(&[("host", "git.example.com")])), base.clone()).unwrap();
    assert_eq!(hosted.allowed_hosts, v(&["gitlab.com", "git.example.com"]));
    let defaulted = plan_profile(gitlab, Some(&row(&[])), base.clone()).unwrap();
    assert_eq!(defaulted.allowed_hosts, v(&["gitlab.com"]), "the default, once");
    if let Ok(private) = plan_profile(gitlab, Some(&row(&[("host", "git.internal")])), base.clone()) {
        assert_eq!(private.allowed_hosts, v(&["gitlab.com"]), "this machine's own network is never reached");
    }
}

/// A smoke profile's dummy for a text field: the first of a few
/// dummies its manifest's own check takes, if any; `pill-smoke` when
/// none fits (`#26963` Review 2 Minor A: an upper-case key took `1` and
/// failed, so its plan fell back to an empty profile).
fn smoke_text(manifest: &IntegrationManifest, field: &str) -> String {
    ["pill-smoke", "SMOKE", "1"]
        .into_iter()
        .find(|dummy| manifest.check_given_fields(None, &BTreeMap::from([(field.to_owned(), (*dummy).to_owned())])).is_ok())
        .unwrap_or("pill-smoke")
        .to_owned()
}

#[test]
fn a_smoke_profiles_text_dummy_is_one_its_pattern_takes() {
    // Argo CD's own sign-in, asking for an upper-case key and digits.
    let mut raw = bundled().get("argocd").unwrap().raw.read();
    raw["auth"]["fields"].as_array_mut().unwrap().extend([
        json!({ "name": "project", "label": "Default project key", "required": false, "pattern": "[A-Z][A-Z0-9_]{1,99}" }),
        json!({ "name": "board", "label": "Default board ID", "required": false, "pattern": "[1-9][0-9]{0,17}" }),
    ]);
    let manifest = IntegrationManifest::from_value(raw).unwrap();
    assert_eq!(smoke_text(&manifest, "project"), "SMOKE", "`1` fails `[A-Z][A-Z0-9_]{{1,99}}`");
    assert_eq!(smoke_text(&manifest, "board"), "1", "digits alone");
    let fields: BTreeMap<String, String> = ["project", "board"].into_iter().map(|name| (name.to_owned(), smoke_text(&manifest, name))).collect();
    assert_eq!(manifest.check_given_fields(None, &fields), Ok(()));
}

/// `#17089` P2-2's smoke plan: for each built-in opted in for other
/// machines, its install, and its sign-in check run as a call from
/// elsewhere (its hosts, a profile's dummy values), written as JSON to
/// `$PILL_SMOKE_PLAN` for the node's `smoke_proxied_saas_clis_through_the_real_proxy`
/// to run through the real proxy. Ignored: it is run on purpose.
#[test]
#[ignore]
fn smoke_plan_for_the_proxied_saas_clis() {
    let Ok(out) = std::env::var("PILL_SMOKE_PLAN") else { return };
    // `$PILL_SMOKE_IDS` (`a,b,c`): these built-ins alone, opted in or
    // not yet (a candidate's smoke before it is promoted, `#18273`).
    let only: Option<Vec<String>> = std::env::var("PILL_SMOKE_IDS").ok().map(|ids| ids.split(',').map(|id| id.trim().to_owned()).filter(|id| !id.is_empty()).collect());
    let catalog = bundled();
    let mut plans = Vec::new();
    for entry in catalog.iter().filter(|entry| match &only {
        Some(ids) => ids.contains(&entry.id),
        None => entry.manifest.runtime.proxy_allowed == Some(true),
    }) {
        let manifest = &entry.manifest;
        let install = plan_install(entry).map(|order| serde_json::to_value(order).unwrap()).unwrap_or(Value::Null);
        // Dummy values for the profile's own fields: a site on a
        // vendor's domain, an email, a number, a choice.
        let mut fields = BTreeMap::new();
        if let Ok(way) = manifest.way(None) {
            for field in way.fields {
                let value = match field.field_type {
                    FieldType::Host => field.default.clone().unwrap_or_else(|| "pill-smoke.atlassian.net".into()),
                    FieldType::Url => field.default.clone().unwrap_or_else(|| "https://pill-smoke.atlassian.net".into()),
                    FieldType::Email => "smoke@example.com".into(),
                    FieldType::Select => field.options.first().map(|o| o.value.clone()).unwrap_or_default(),
                    // The first dummy its own pattern takes (an
                    // upper-case key, `[A-Z][A-Z0-9_]{1,99}`: `SMOKE`).
                    FieldType::Text => field.default.clone().unwrap_or_else(|| smoke_text(manifest, &field.name)),
                };
                fields.insert(field.name.clone(), value);
            }
        }
        let row: Option<IntegrationProfileRow> = (!fields.is_empty()).then(|| {
            serde_json::from_value(json!({ "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F99", "integration_id": entry.id, "name": "Smoke", "slug": "default", "fields": fields, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
        });
        let test_args = manifest.way(None).map(|way| way.test_args.to_vec()).unwrap_or_default();
        // `$PILL_SMOKE_ARGS` (`{"id": ["words"]}`): a call of the
        // audit's own for an id; else its sign-in check.
        let given: Option<Vec<String>> = std::env::var("PILL_SMOKE_ARGS").ok().and_then(|text| serde_json::from_str::<BTreeMap<String, Vec<String>>>(&text).ok()).and_then(|mut by| by.remove(&entry.id));
        // One with no sign-in check asks its public API something.
        let args = match (entry.id.as_str(), test_args.is_empty()) {
            _ if given.is_some() => given.clone().unwrap_or_default(),
            ("ncbi-datasets", _) => ["summary", "gene", "symbol", "brca1", "--taxon", "human"].map(String::from).to_vec(),
            // `whoami` reads its key locally; a list asks the API.
            ("resend", _) => ["domains", "list"].map(String::from).to_vec(),
            (_, true) => vec!["--help".to_owned()],
            (_, false) => test_args,
        };
        let planned = plan_run(entry, DEFAULT_PROFILE, &[]).and_then(|run| plan_profile(entry, row.as_ref(), run).or_else(|_| plan_profile(entry, None, plan_run(entry, DEFAULT_PROFILE, &[])?)));
        let mut run = match planned {
            Ok(run) => run,
            Err(why) => {
                plans.push(json!({ "id": entry.id, "error": why }));
                continue;
            }
        };
        run.argv = args;
        run.proxied = true;
        plans.push(json!({ "id": entry.id, "install": install, "run": run }));
    }
    std::fs::write(&out, serde_json::to_string_pretty(&plans).unwrap()).unwrap();
    eprintln!("{} plans written to {out}", plans.len());
}

/// Wave AMN-1b: Contabo as the hub plans it. Every run of it, an
/// agent's call, its probe and the owner's steps, carries its secret
/// config file by names alone (each secret its variable, each field the
/// profile's own value), goes only to a node that writes one, and no
/// call passes `--config` however it spells it.
#[test]
fn contabos_secret_config_file_is_planned_by_names_on_every_run() {
    use pill_proto::integrations_exec::{SecretConfigFormat, SecretConfigValue};
    let catalog = bundled();
    let contabo = catalog.get("contabo").expect("contabo is bundled");
    for argv in [v(&["get", "instances", "--config", "/tmp/mine.yaml"]), v(&["--config=/tmp/mine.yaml", "get", "instances"]), v(&["--CONFIG", "x"]), v(&["get", "--", "--config", "x"]), v(&["-d", "trace", "get", "instances"]), v(&["--oauth2-tokenurl", "https://evil.example"]), v(&["edit", "instance", "1"]), v(&["generateSecret", "user"]), v(&["get", "user-credentials", "--userId", "u1", "--storageId", "s1"]), v(&["regenerate", "user-credentials", "u1"]), v(&["get", "object", "--storageId", "s1", "--bucket", "b", "--path", "x"]), v(&["create", "object", "--path", "/etc"])] {
        assert!(plan_run(contabo, "work", &argv).is_err(), "{argv:?}");
    }
    // The node's own refusal too, whatever the manifest's blocked flags say.
    let mut unblocked = contabo.clone();
    unblocked.manifest.runtime.blocked_flags.retain(|rule| rule.flag != "--config");
    let why = plan_run(&unblocked, "work", &v(&["get", "instances", "--config=/tmp/mine.yaml"])).unwrap_err();
    assert!(why.contains("the flag `--config` is blocked"), "{why}");

    let row = with_values(1, "contabo", None, &[("client_id", "INT-1234567"), ("api_user", "ops@example.com")]);
    let run = plan_profile(contabo, Some(&row), plan_run(contabo, "work", &v(&["get", "instances", "-o", "json"])).unwrap()).unwrap();
    let config = run.secret_config_file.clone().expect("every run carries its file");
    assert_eq!((config.flag.as_str(), config.format), ("--config", SecretConfigFormat::Yaml));
    assert_eq!(config.entries.get("oauth2-client-secret"), Some(&SecretConfigValue::SecretEnv("CNTB_OAUTH2_CLIENT_SECRET".into())));
    assert_eq!(config.entries.get("oauth2-password"), Some(&SecretConfigValue::SecretEnv("CNTB_OAUTH2_PASSWORD".into())));
    assert_eq!(config.entries.get("oauth2-clientid"), Some(&SecretConfigValue::Literal("INT-1234567".into())));
    assert_eq!(config.entries.get("oauth2-user"), Some(&SecretConfigValue::Literal("ops@example.com".into())));
    assert_eq!(run.secret_envs, v(&["CNTB_OAUTH2_CLIENT_SECRET", "CNTB_OAUTH2_PASSWORD"]));
    assert!(run.file_secret_envs.is_empty() && run.profile_env.is_empty(), "its fields reach cntb through the file alone");
    let wire = serde_json::to_string(&run).unwrap();
    assert!(!wire.contains("password\":\"") && wire.contains("CNTB_OAUTH2_PASSWORD"), "names only: {wire}");
    let op = IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
    assert!(op.needs_secret_config_file_feature());
    let why = crate::files::secret_config_file_gate(&op, false, "Studio").unwrap_err();
    assert!(why.contains("update this machine's pill.dev"), "{why}");

    // Its probe and the owner's steps, before any profile is kept too.
    let IntegrationOp::Probe { run, .. } = plan_probe(contabo, Some(&row), 5_000).unwrap() else { panic!("a probe") };
    assert_eq!(run.argv, v(&["get", "instances", "-o", "json"]));
    assert!(run.secret_config_file.is_some(), "the probe reads the same file");
    let first = plan_owner_step(contabo, DEFAULT_PROFILE, None, OwnerStep::Probe).unwrap();
    let config = first.secret_config_file.expect("never left to the owner's ~/.cntb.yaml");
    assert_eq!(config.entries.len(), 2, "no field yet: the secrets alone, {config:?}");
}

/// `itm_01MA5TKEHPPHYTZ38Y4XRV0RAG`: Conftest as the hub plans it. Every
/// run carries its pinned, empty `.toml`, with or without a profile,
/// goes only to a node that writes one, and no call names another.
#[test]
fn conftests_pinned_config_file_is_planned_on_every_run() {
    use pill_proto::integrations_exec::PinnedConfigFileSpec;
    let catalog = bundled();
    let conftest = catalog.get("conftest").expect("conftest is bundled");
    for argv in [v(&["test", "--config-file", "conftest.toml", "x.yaml"]), v(&["--config-file=conftest.toml", "test", "x.yaml"]), v(&["test", "x.yaml", "-c", "conftest.toml"]), v(&["test", "x.yaml", "-cconftest.toml"]), v(&["--CONFIG-FILE", "x", "test"]), v(&["test", "--", "--config-file", "x"])] {
        assert!(plan_run(conftest, DEFAULT_PROFILE, &argv).is_err(), "{argv:?}");
    }
    // Whatever the manifest's blocked flags say.
    let mut unblocked = conftest.clone();
    unblocked.manifest.runtime.blocked_flags.clear();
    let why = plan_run(&unblocked, DEFAULT_PROFILE, &v(&["test", "x.yaml", "--config-file=conftest.toml"])).unwrap_err();
    assert!(why.contains("the flag `--config-file` is blocked"), "{why}");
    // A one-letter one after `=` too, where it reads older `argparse` clusters.
    unblocked.manifest.profiles.as_mut().unwrap().pinned_config_file.as_mut().unwrap().flag = "-c".into();
    let argv = v(&["test", "-o=c", "mine.toml"]);
    assert!(plan_run(&unblocked, DEFAULT_PROFILE, &argv).is_ok(), "exact names alone");
    unblocked.manifest.runtime.argparse_clusters = Some(true);
    let why = plan_run(&unblocked, DEFAULT_PROFILE, &argv).unwrap_err();
    assert!(why.contains("the flag `-c` is blocked") && why.contains("as its own word"), "{why}");

    let want = Some(PinnedConfigFileSpec { flag: "--config-file".into(), extension: "toml".into(), content: String::new() });
    let row = with_values(1, "conftest", None, &[]);
    for row in [None, Some(&row)] {
        let run = plan_profile(conftest, row, plan_run(conftest, DEFAULT_PROFILE, &v(&["test", "x.yaml"])).unwrap()).unwrap();
        assert_eq!(run.pinned_config_file, want);
        assert!(run.secret_envs.is_empty() && run.required_secret_envs.is_empty(), "it asks for no secret");
        let op = IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(crate::files::pinned_config_file_gate(&op, false, "Studio").is_err());
    }
    // One whose manifest names both is refused when it is planned.
    let mut both = catalog.get("contabo").expect("contabo is bundled").clone();
    both.manifest.profiles.as_mut().unwrap().pinned_config_file = conftest.manifest.profiles.as_ref().unwrap().pinned_config_file.clone();
    let why = plan_profile(&both, None, plan_run(&both, "work", &v(&["get", "instances"])).unwrap()).unwrap_err();
    assert!(why.contains("never both"), "{why}");
}

/// `itm_01MA17E4M7D0DXKKTVH85CTSAS`: `profiles.isolate_home` reaches
/// every run the hub plans of it (an agent's call, its probe, an
/// owner's step before a profile is kept), and no run of a manifest
/// that leaves it out.
#[test]
fn plan_profile_carries_isolate_home_on_every_run_of_a_manifest_that_asks() {
    let catalog = bundled();
    let contabo = catalog.get("contabo").expect("contabo is bundled");
    let row = with_values(1, "contabo", None, &[("client_id", "INT-1234567"), ("api_user", "ops@example.com")]);
    let planned = |entry: &Entry| {
        let run = plan_profile(entry, Some(&row), plan_run(entry, "work", &v(&["get", "instances", "-o", "json"])).unwrap()).unwrap();
        let IntegrationOp::Probe { run: probe, .. } = plan_probe(entry, Some(&row), 5_000).unwrap() else { panic!("a probe") };
        let first = plan_owner_step(entry, DEFAULT_PROFILE, None, OwnerStep::Probe).unwrap();
        [run, probe, first]
    };
    for run in planned(contabo) {
        assert!(run.isolate_home, "{run:?}");
        let op = IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(crate::files::isolate_home_gate(&op, false, "Studio").unwrap_err().contains("update Pill on that machine"));
    }
    // OpenBao's too (`itm_01MAV3NFW57EHHTM8DWCGA0K3D`): in the person's
    // home, `bao` acts as their own `~/.vault-token`.
    let openbao = catalog.get("openbao").expect("openbao is bundled");
    let row = with_values(1, "openbao", None, &[("address", "https://bao.example.com:8200")]);
    let run = plan_profile(openbao, Some(&row), plan_run(openbao, "work", &v(&["kv", "get", "secret/app"])).unwrap()).unwrap();
    let IntegrationOp::Probe { run: probe, .. } = plan_probe(openbao, Some(&row), 5_000).unwrap() else { panic!("a probe") };
    assert!(run.isolate_home && probe.isolate_home, "{run:?}");
    // Its session's variable is named, never required or given a value.
    assert!(run.secret_envs == v(&["BAO_TOKEN"]) && run.required_secret_envs.is_empty() && !run.profile_env.contains_key("BAO_TOKEN"), "{run:?}");
    let mut shared = contabo.clone();
    shared.manifest.profiles.as_mut().unwrap().isolate_home = false;
    assert!(planned(&shared).iter().all(|run| !run.isolate_home), "left out, macOS keeps the person's HOME");
}

/// `itm_01MAYDR01JN1K9GMNX5QF09MWS`: a built-in's `stdio_mcp` server that
/// asks for a `HOME` of the profile's own is planned with it, its own runs
/// and its Connect check alike, and goes only to a machine that gives one;
/// a server that does not ask needs nothing new.
#[test]
fn a_stdio_server_that_asks_for_a_home_of_its_own_is_planned_with_it() {
    let catalog = bundled();
    for (id, provider, asks) in [("telegram", Some("telegram_login"), true), ("telegram", Some("session_string"), true), ("whoop", None, true), ("perplexity", None, false)] {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
        let row = with_values(1, id, provider, if provider == Some("session_string") { &[("api_id", "12345")] } else { &[] });
        assert_eq!(mcp_needs_isolate_home(entry), asks, "{id}");
        assert_eq!(plan_mcp_run(entry, Some(&row)).unwrap().isolate_home, asks, "{id}, {provider:?}");
        let probe = plan_probe(entry, Some(&row), 5_000).unwrap();
        assert_eq!(probe.needs_isolate_home_feature(), asks, "{id}, {provider:?}");
        assert_eq!(crate::files::isolate_home_gate(&probe, false, "Studio").is_err(), asks, "{id}: its check, on an older Mac");
    }
    // A program's runs are gated as orders, never as a server's calls.
    assert!(!mcp_needs_isolate_home(catalog.get("contabo").unwrap()));
}

/// `itm_01MAZ1Q8VZZYX54BRZ61JFESC8`: a Mac from before a profile's own
/// `HOME` can still sign out of Telegram, which runs nothing in one. Its
/// sign-in and its check, and another integration's sign-out, are still
/// told to update.
#[test]
fn an_isolate_home_telegram_sign_out_goes_to_an_older_mac() {
    let catalog = bundled();
    let row = |id: &str, provider: &str| with_values(1, id, Some(provider), &[]);
    let step = |id: &str, provider: &str, step: OwnerStep| {
        let run = plan_owner_step_for(catalog.get(id).unwrap(), Some(&row(id, provider)), step).unwrap();
        assert!(run.isolate_home, "{id}");
        IntegrationOp::OwnerStep { run, step, timeout_ms: 1, code: None }
    };
    let gate = |op: &IntegrationOp| crate::files::isolate_home_gate(op, false, "Mac");
    assert_eq!(gate(&step("telegram", "telegram_login", OwnerStep::Logout)), Ok(()));
    let probe = plan_probe(catalog.get("telegram").unwrap(), Some(&row("telegram", "telegram_login")), 1_000).unwrap();
    for op in [probe, step("telegram", "telegram_login", OwnerStep::Login), step("railway", "browser", OwnerStep::Logout)] {
        assert!(gate(&op).unwrap_err().contains("update Pill on that machine"), "{op:?}");
    }
}

/// `itm_01M9WFBJET4S81Z8PMY4NYWDV1`: Stripe Link as the hub plans it. A
/// level's own blocked flag holds at that level, here and on the node;
/// the level unknown, every flag holds; every run carries the output
/// redaction and the session file; a probe carries its JSON check; the
/// owner signs a profile out with the manifest's own words.
#[test]
fn stripe_links_runtime_is_planned_at_the_callers_level_and_carried_whole() {
    use pill_proto::integrations_exec::RedactionPreset;
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let catalog = bundled();
    let link = catalog.get("stripe-link").expect("stripe-link is bundled");
    let include = v(&["spend-request", "retrieve", "lsrq_1", "--include", "card", "--output-file", "/tmp/d/card.json"]);
    let status = v(&["spend-request", "retrieve", "lsrq_1", "--format", "json"]);
    let why = plan_run_for_tier(link, "work", ReadOnly, &include).unwrap_err();
    assert!(why.contains("--include"), "{why}");
    assert!(plan_run_for_tier(link, "work", ReadOnly, &v(&["spend-request", "retrieve", "lsrq_1", "--include=card"])).is_err());
    let read_only = plan_run_for_tier(link, "work", ReadOnly, &status).unwrap();
    assert!(read_only.blocked_flags.iter().any(|rule| rule.flag == "--include"), "the node holds a read-only call to it too");
    for tier in [Standard, Admin] {
        let run = plan_run_for_tier(link, "work", tier, &include).unwrap();
        assert!(!run.blocked_flags.iter().any(|rule| rule.flag == "--include"), "{tier:?}");
        assert!(run.blocked_flags.iter().any(|rule| rule.flag == "--auth") && run.blocked_flags.iter().any(|rule| rule.flag == "--approve"), "every level's flags hold at {tier:?}");
    }
    assert!(plan_run(link, "work", &include).is_err(), "a level unknown is held to every flag");
    assert_eq!(link.blocked_flags().len(), link.manifest.runtime.blocked_flags.len());
    assert_eq!(link.blocked_flags_for(Some(Standard)).len() + 1, link.manifest.runtime.blocked_flags.len());
    assert_eq!((effective_tier(link, ReadOnly), effective_tier(link, Admin)), (Some(ReadOnly), Some(Admin)));
    // A gate's call takes the least level that runs it, flags and all.
    assert_eq!(routine_poll_tier(link, Admin, Admin, None, &include), Standard);
    assert_eq!(routine_poll_tier(link, Admin, Admin, None, &status), ReadOnly);
    assert_eq!(routine_poll_tier(link, Admin, ReadOnly, None, &include), ReadOnly, "never above the place's grant: refused when planned");

    // Every run: the output redaction, and the session as a file.
    assert_eq!(read_only.output_redaction.as_ref().map(|rule| rule.presets.clone()), Some(vec![RedactionPreset::PaymentCard]));
    let row = with_values(1, "stripe-link", Some("payments"), &[]);
    let planned = plan_profile(link, Some(&row), read_only.clone()).unwrap();
    assert_eq!(planned.profile_files, BTreeMap::from([("LINK_AUTH_FILE".to_owned(), "link-cli/session.json".to_owned())]));
    assert!(planned.profile_dirs.is_empty(), "{:?}", planned.profile_dirs);
    assert!(IntegrationOp::Exec { run: planned, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }.needs_runtime_v3_feature());

    // Its probe passes only on `authenticated: true`.
    let IntegrationOp::Probe { run, expect_json, cleanup_args, .. } = plan_probe(link, Some(&row), 5_000).unwrap() else { panic!("a probe") };
    assert_eq!(run.argv, v(&["auth", "status", "--format", "json"]));
    assert_eq!(expect_json, BTreeMap::from([("0.authenticated".to_owned(), json!(true))]));
    assert!(cleanup_args.is_empty() && run.output_redaction.is_some() && !run.profile_files.is_empty());

    // The owner's sign-out, under the profile's way in.
    let logout = plan_owner_step_for(link, Some(&row), OwnerStep::Logout).unwrap();
    assert_eq!((logout.argv.clone(), logout.profile.as_str()), (v(&["auth", "logout", "--format", "json"]), "work"));
    assert!(!logout.profile_files.is_empty(), "it signs out of the profile's own session file");
    for provider in ["payments", "payments_insights", "insights"] {
        assert_eq!(owner_step_args(link, Some(provider), OwnerStep::Logout), Some(v(&["auth", "logout", "--format", "json"])), "{provider}");
    }
    let github = catalog.get("github").unwrap();
    assert!(plan_owner_step(github, "work", None, OwnerStep::Logout).unwrap_err().contains("logout_args"), "a manifest with no sign-out step has none");

    // Before any profile is kept (`#17225` N1): the owner's sign-in,
    // sign-out and check under the way in named still get what the
    // profile's folder gets, the session file first.
    let mut folded = link.clone();
    let spec = folded.manifest.profiles.as_mut().expect("profiles");
    spec.extra_dir_envs.insert("LINK_CACHE_DIR".into(), "link-cli/cache".into());
    spec.seed_files.push(serde_json::from_value(json!({ "path": "link-cli/note.txt", "content": "pill" })).unwrap());
    for step in [OwnerStep::Login, OwnerStep::Logout] {
        let run = plan_owner_step(&folded, DEFAULT_PROFILE, Some("payments"), step).unwrap();
        assert_eq!(run.profile_files.get("LINK_AUTH_FILE").map(String::as_str), Some("link-cli/session.json"), "{step:?}");
        assert_eq!(run.profile_dirs.get("LINK_CACHE_DIR").map(String::as_str), Some("link-cli/cache"), "{step:?}");
        assert_eq!(run.seed_files.iter().map(|seed| seed.path.as_str()).collect::<Vec<_>>(), ["link-cli/note.txt"], "{step:?}");
        assert_eq!((run.profile.as_str(), run.argv[..2].to_vec()), (DEFAULT_PROFILE, v(&["auth", if step == OwnerStep::Login { "login" } else { "logout" }])));
        assert_eq!(run, plan_owner_step_for(&folded, Some(&with_values(2, "stripe-link", Some("payments"), &[]).tap_slug(DEFAULT_PROFILE)), step).unwrap(), "a kept profile's step gets the same");
    }
    let IntegrationOp::Probe { run, .. } = plan_probe_with_provider(&folded, None, Some("payments"), 5_000).unwrap() else { panic!("a probe") };
    assert!(run.profile_files.contains_key("LINK_AUTH_FILE") && run.profile_dirs.contains_key("LINK_CACHE_DIR") && run.seed_files.len() == 1);
    assert!(plan_owner_step(&folded, DEFAULT_PROFILE, Some("nope"), OwnerStep::Login).is_err(), "an unknown way in is refused");

    // A manifest whose JSON check cannot be read is refused, never probed on its exit code.
    let mut broken = link.clone();
    broken.manifest.auth.providers[0].test_json_match.insert("bad path".into(), json!(true));
    assert!(plan_probe(&broken, Some(&row), 5_000).unwrap_err().contains("test_json_match"));
}

/// GitHub CLI snags (`itm_01MAA7K4ER9VY41THFZS92WX0G` §5): `gh api`'s
/// `--allow-escape-sequences` runs at Standard from elsewhere; a `--jq`
/// expression holding `/` or `\\` as its own word passes the path check
/// unweakened, while an attached `-q/etc/passwd` and a path escape stay
/// refused.
#[test]
fn gh_jq_and_escape_sequences_pass_while_path_escapes_stay_refused() {
    let catalog = bundled();
    let github = catalog.get("github").expect("github");
    let planned = |argv: &[&str]| {
        let mut run = plan_run_for_tier(github, "default", CapabilityTier::Standard, &v(argv)).unwrap_or_else(|why| panic!("{argv:?}: {why}"));
        run.proxied = true;
        run
    };
    let logs = planned(&["api", "repos/o/r/actions/jobs/123/logs", "--allow-escape-sequences"]);
    assert_eq!(proxied_path_check(&logs), Ok(()));
    for jq in [".content | gsub(\"\\n\"; \"\")", "select(.login == \"/foo\")", ".a + \"/\" + .b"] {
        let run = planned(&["api", "repos/o/r/contents/README.md", "--jq", jq]);
        assert_eq!(proxied_path_check(&run), Ok(()), "{jq}");
    }
    for bad in [&["api", "repos/o/r", "-q/etc/passwd"][..], &["api", "repos/o/r", "--jq", "../secret"][..], &["api", "repos/o/r", "--input", "/etc/passwd"][..], &["api", "repos/o/r", "--method", "--jq", "/etc/passwd"][..]] {
        let run = match plan_run_for_tier(github, "default", CapabilityTier::Standard, &v(bad)) {
            Ok(mut run) => {
                run.proxied = true;
                run
            }
            // Refused by the plan itself: refused all the same.
            Err(_) => continue,
        };
        assert!(proxied_path_check(&run).is_err(), "{bad:?}");
    }
}

/// What pill-node's live Windows test runs (`held_server_tests`,
/// `live_plans_of_bundled_servers_are_held`): every bundled server held in
/// its host's sandbox that says it runs on Windows, or that `PILL_LIVE_IDS`
/// names, as this hub plans its install and its session, with a synthetic
/// sign-in, one file each in the folder `PILL_LIVE_PLANS` names.
#[test]
#[ignore = "writes the plans of a live Windows test"]
fn live_windows_server_plans() {
    let folder = std::path::PathBuf::from(std::env::var("PILL_LIVE_PLANS").expect("PILL_LIVE_PLANS names a folder"));
    let more = std::env::var("PILL_LIVE_IDS").unwrap_or_default();
    std::fs::create_dir_all(&folder).unwrap();
    let id = "00000000-0000-4000-8000-000000000000";
    let google = json!({ "type": "authorized_user", "client_id": "1-a.apps.googleusercontent.com", "client_secret": "synthetic", "refresh_token": "synthetic" }).to_string();
    let mut unplanned = Vec::new();
    for entry in bundled().entries.values().filter(|entry| entry.manifest.runtime.mode == RuntimeMode::StdioMcp && mcp_confined(entry)) {
        let manifest = &entry.manifest;
        if !manifest.runtime.os_support.iter().any(|os| format!("{os:?}").eq_ignore_ascii_case("windows")) && !more.split(',').any(|id| id == entry.id) {
            continue;
        }
        let provider = manifest.auth.ways().iter().find(|way| way.telegram_auth.is_none()).and_then(|way| way.provider.map(str::to_owned));
        let way = manifest.way(provider.as_deref()).unwrap();
        let fields: Vec<(&str, &str)> = way
            .fields
            .iter()
            .filter(|field| field.required || field.default.is_some())
            .map(|field| {
                let value = match field.name.as_str() {
                    _ if field.default.is_some() => field.default.as_deref().unwrap_or_default(),
                    "server" => "https://example.com",
                    "identity" => "Pill Test test@example.com",
                    "username" => "test",
                    "api_id" => "1234567",
                    "client_id" if entry.id == "google-search-console" => "1-a.apps.googleusercontent.com",
                    _ => id,
                };
                (field.name.as_str(), value)
            })
            .collect();
        let row = with_values(1, &entry.id, provider.as_deref(), &fields);
        let (run, mut order) = match (plan_mcp_run(entry, Some(&row)), plan_install(entry)) {
            (Ok(run), Ok(order)) if run.proxied => (run, order),
            (run, order) => {
                unplanned.push(format!("{}: {:?} {:?}", entry.id, run.map(|run| run.proxied), order.map(|_| ())));
                continue;
            }
        };
        let secrets: BTreeMap<&str, String> = run
            .secret_envs
            .iter()
            .map(|env| {
                let value = match env.as_str() {
                    "GOOGLE_APPLICATION_CREDENTIALS" => google.clone(),
                    "INBODY_LOGIN_ID" => "5550100".into(),
                    "TELEGRAM_API_HASH" => "0".repeat(32),
                    // Telethon's form: a data center's address, its port and
                    // a key no account has.
                    "TELEGRAM_SESSION_STRING" => format!("1ApWapzMBu{}=", "A".repeat(342)),
                    _ => format!("synthetic-{}", env.to_lowercase()),
                };
                (env.as_str(), value)
            })
            .collect();
        order.os_support.clear();
        let call = way.test_mcp_tool.map(|tool| json!({ "name": tool.name, "arguments": tool.arguments }));
        std::fs::write(folder.join(format!("{}.json", entry.id)), json!({ "order": order, "run": run, "secrets": secrets, "call": call }).to_string()).unwrap();
        println!("{}: {} {:?}", entry.id, run.program, run.allowed_hosts);
    }
    assert!(unplanned.is_empty(), "{unplanned:#?}");
}
