use super::*;
use pill_plugin::integration::{RemoteMcpServer, RetentionPolicy};
use serde_json::json;

/// A catalog entry `id`, its servers `members` (a bundle when any), bound by
/// `retention`.
fn entry(id: &str, members: &[&str], retention: Option<RetentionPolicy>) -> Entry {
    let mut entry = crate::integrations::catalog().iter().next().expect("a built-in").clone();
    entry.id = id.to_owned();
    entry.manifest.runtime.remote_mcp_servers = members.iter().map(|member| RemoteMcpServer { id: (*member).to_owned(), name: None, url: format!("https://{member}.example.com/mcp") }).collect();
    entry.manifest.retention = retention;
    entry
}

fn bound() -> Option<RetentionPolicy> {
    Some(RetentionPolicy { purge_on_disconnect: true, derived_max_days: Some(30), terms_url: None })
}

fn profile(slug: &str) -> ProfileRef {
    let id: IntegrationProfileId = pill_proto::IdGen::new().id(1);
    ProfileRef { id, slug: slug.to_owned(), name: format!("{slug} account") }
}

fn mcp(server: &str) -> String {
    format!("mcp:{server}:search")
}

/// The whole integration: its bare server, any profile's, any bundle
/// member's; never one whose name only begins like it, nor another
/// integration's under its name (`acme_extra`).
#[test]
fn a_whole_integrations_matcher_takes_every_server_of_it_and_no_other() {
    let acme = entry("acme", &["mail", "drive"], bound());
    let catalog = Catalog::of([acme.clone(), entry("acme_extra", &[], None), entry("acme-tools", &[], None)]);
    let matcher = Matcher::new(&acme, None, true, &catalog);
    for server in ["acme", "acme_mail", "acme_drive", "acme_work", "acme_work_mail"] {
        assert!(matcher.matches(&mcp(server), None), "{server}");
        assert!(matcher.matches(&format!("mcp__{server}__search"), None), "as a harness names it: {server}");
    }
    assert!(!matcher.matches("mcp__acme_extra__search", None));
    assert!(!matcher.matches("mcp__acme", None), "no tool named");
    for server in ["acme_extra", "acme_extra_work", "acme-tools", "acmecorp", "acm", "other"] {
        assert!(!matcher.matches(&mcp(server), None), "{server}");
    }
    assert!(!matcher.matches("read_file", None));
    assert!(!matcher.matches("mcp:", None));
}

/// One profile's: its own server and members, and the bare name a lone
/// profile's (or the default's) calls go by only when it was the sole or
/// default one (`include_bare`); never another profile's.
#[test]
fn a_profiles_matcher_takes_its_own_servers_and_the_bare_ones_only_when_it_was_alone() {
    let acme = entry("acme", &["mail"], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = profile("work");
    let alone = Matcher::new(&acme, Some(&work), true, &catalog);
    for server in ["acme_mail", "acme_work_mail"] {
        assert!(alone.matches(&mcp(server), None), "{server}");
    }
    // No server of a bundle has its name with no member after it.
    for server in ["acme", "acme_work", "acme_home", "acme_home_mail"] {
        assert!(!alone.matches(&mcp(server), None), "{server}");
    }
    let one = entry("acme", &[], bound());
    let single = Matcher::new(&one, Some(&work), true, &catalog);
    for server in ["acme", "acme_work"] {
        assert!(single.matches(&mcp(server), None), "{server}");
    }
    assert!(!single.matches(&mcp("acme_home"), None));
    let its = Matcher::new(&one, Some(&work), false, &catalog);
    assert!(its.matches(&mcp("acme_work"), None) && !its.matches(&mcp("acme"), None));
    // A secondary profile, another kept: the bare server (its sibling's
    // calls go by it too) and a run that named no profile stay.
    let secondary = Matcher::new(&acme, Some(&work), false, &catalog);
    assert!(secondary.matches(&mcp("acme_work_mail"), None));
    for server in ["acme", "acme_mail", "acme_work", "acme_home"] {
        assert!(!secondary.matches(&mcp(server), None), "{server}");
    }
    assert!(!secondary.matches("integration_exec", Some(&json!({ "integration": "acme" }))));
    assert!(!secondary.matches("integration_exec", Some(&json!({ "integration": "acme", "profile": "default" }))));
    assert!(secondary.matches("integration_exec", Some(&json!({ "integration": "acme", "profile": "work" }))));
    assert!(bare_for(&work, 1) && !bare_for(&work, 2) && bare_for(&profile("default"), 3));
}

/// A `codemode` run is a call of it when its code names one of its servers
/// or runs `integration_exec` of it; a matcher kept on disk matches the same.
#[test]
fn a_codemode_run_naming_its_servers_is_matched_and_a_kept_matcher_matches_the_same() {
    let acme = entry("acme", &["mail"], bound());
    let matcher = Matcher::new(&acme, None, true, &Catalog::of([acme.clone()]));
    let code = |code: &str| json!({ "code": code });
    assert!(matcher.matches("codemode", Some(&code("const r = await tools.acme_mail.search({ q: 'x' })"))));
    assert!(matcher.matches("codemode", Some(&code("await mcp__acme__search({})"))));
    assert!(matcher.matches("codemode", Some(&code("pill.integration_exec({ integration: 'acme', args: [] })"))));
    assert!(!matcher.matches("codemode", Some(&code("await tools.github.search({})"))));
    assert!(!matcher.matches("codemode", None));
    let kept: Matcher = serde_json::from_value(serde_json::to_value(&matcher).unwrap()).unwrap();
    assert_eq!(kept, matcher);
}

/// Every harness's Code Mode call is matched by the script it ran, under
/// whichever key holds it; a shell `exec` is never read as a script.
#[test]
fn every_harnesss_code_mode_run_is_matched_by_its_script() {
    let acme = entry("acme", &["mail"], bound());
    let matcher = Matcher::new(&acme, None, true, &Catalog::of([acme.clone()]));
    let naming = "await tools.acme_mail.search({ q: 'x' })";
    for tool in ["codemode", "execute", "REPL", "repl", "Poll", "code_mode", "exec"] {
        for key in ["code", "script", "source"] {
            let given = serde_json::Value::Object([(key.to_owned(), json!(naming))].into_iter().collect());
            assert!(matcher.matches(tool, Some(&given)), "{tool} {key}");
        }
        assert!(!matcher.matches(tool, Some(&json!({ "code": "await tools.github.search({})" }))), "{tool}: another's");
    }
    assert!(!matcher.matches("exec", Some(&json!({ "command": "acme_mail search" }))), "a shell command is not a script");
    // As a node keeps the call (what its action's detail holds): its kind
    // and name around what the harness gave it.
    for tool in ["codemode", "execute", "REPL", "code_mode", "exec"] {
        let kept = json!({ "kind": "unknown", "name": tool, "input": { "code": naming } });
        assert!(matcher.matches(tool, Some(&kept)), "{tool}: as a node keeps it");
        let other = json!({ "kind": "unknown", "name": tool, "input": { "code": "await tools.github.search({})" } });
        assert!(!matcher.matches(tool, Some(&other)), "{tool}: another's, as a node keeps it");
    }
    assert!(!matcher.matches("exec", Some(&json!({ "kind": "exec", "command": "acme_mail search" }))), "a node's shell command is not a script");
    assert!(!matcher.matches("bash", Some(&json!({ "code": naming }))), "not a Code Mode tool");
}

/// An `integration_exec` run as a node keeps it on an action's detail
/// (Pill's own server's tool, or one it names bare) is matched by what it
/// was given inside, as a bare one is; so is one under `tool_run` inside
/// such an envelope. Another integration's, or a profile's sibling's, stays.
#[test]
fn an_integration_exec_run_as_a_node_keeps_it_is_matched() {
    let acme = entry("acme", &["mail"], bound());
    let catalog = Catalog::of([acme.clone()]);
    let whole = Matcher::new(&acme, None, true, &catalog);
    let as_mcp = |given: serde_json::Value| json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": given });
    let as_unknown = |given: serde_json::Value| json!({ "kind": "unknown", "name": "pill_integration_exec", "input": given });
    for kept in [as_mcp(json!({ "integration": "acme", "args": ["ls"] })), as_unknown(json!({ "integration": "ACME" }))] {
        assert!(whole.matches("integration_exec", Some(&kept)), "{kept}");
    }
    for kept in [as_mcp(json!({ "integration": "other" })), as_unknown(json!({ "integration": "other" }))] {
        assert!(!whole.matches("integration_exec", Some(&kept)), "{kept}");
    }
    let run = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "acme" } } });
    assert!(whole.matches(pill_proto::tool_run::TOOL_RUN, Some(&run)), "under tool_run, as a node keeps it");
    assert!(!whole.matches("integration_exec", Some(&json!({ "kind": "mcp", "input": "acme" }))), "no object inside: as it is");

    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    assert!(work.matches("integration_exec", Some(&as_mcp(json!({ "integration": "acme", "profile": "work" })))));
    assert!(!work.matches("integration_exec", Some(&as_mcp(json!({ "integration": "acme", "profile": "home" })))), "a sibling profile's stays");
}

/// Only a thread's own calls stamp what it writes; any other caller's
/// write, or an untainted thread's, carries none, whatever it sent; a
/// command the hub never stamps is left whole.
#[test]
fn the_stampable_commands_are_the_record_writes_a_thread_makes() {
    for name in [
        "board.task_create", "board.task_plan", "board.task_complete", "board.task_fail", "board.task_block", "board.task_move", "board.schedule", "wiki.write", "board.post", "decision.record",
        "ask.raise", "ask.edit", "ask.update", "ask.answer", "ask.answer_many", "ask.withdraw", "item.file", "item.hold", "item.stuck", "item.update", "item.close", "item.reopen", "item.drop", "item.batch",
        "page.create", "page.add_version", "note.add", "note.address", "ask.combine", "ask.escalate", "wait.add", "hold.set",
    ] {
        let spec = pill_proto::command::registry().into_iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("{name}"));
        assert!(!spec.args.to_string().contains("retention_sources"), "{name}: never a field of its tool");
    }
    assert!(!stampable(&Command::HubIntegrationGrantsExpire(Default::default())));
    // The secondary stores' writes: an ask's, an item's, a page's and a
    // note's are stamped, and say what they carry.
    let tag = vec![RetentionSource { integration_id: "dev.pill.google-workspace".into(), profile_id: None, at: 5 }];
    let mut ids = pill_proto::IdGen::new();
    let writes = [
        Command::AskWithdraw(pill_proto::command::AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: tag.clone(), ask: ids.id(1), note: String::new() }),
        Command::AskUpdate(pill_proto::command::AskUpdate { retention_sources: tag.clone(), kept_media: Vec::new(), ask: ids.id(6), reason: "changed".into(), title: None, brief: None, blocks: None, add_parts: Vec::new(), replace_parts: Vec::new(), remove_parts: Vec::new() }),
        Command::ItemDrop(pill_proto::command::ItemNote { retention_sources: tag.clone(), item: ids.id(2), note: "moot".into() }),
        Command::ItemUpdate(pill_proto::command::ItemUpdate { retention_sources: tag.clone(), item: ids.id(11), title: None, body: Some("the spec".into()), epoch: None }),
        Command::ItemReopen(pill_proto::command::ItemNote { retention_sources: tag.clone(), item: ids.id(3), note: "again".into() }),
        Command::PageAddVersion(pill_proto::command::PageAddVersion { retention_sources: tag.clone(), page: ids.id(4), content: None, blob: String::new() }),
        Command::NoteAddress(pill_proto::command::NoteAddress { retention_sources: tag.clone(), note: ids.id(5), version: None, how: String::new(), outcome: Default::default() }),
        // The last notes a thread writes onto rows: a merged ask's message,
        // an ask passed on, an item's wait's why, a hold's reason.
        Command::AskCombine(pill_proto::command::AskCombine { retention_sources: tag.clone(), ask: ids.id(7), text: "the one message".into() }),
        Command::AskEscalate(pill_proto::command::AskEscalate { retention_sources: tag.clone(), ask: ids.id(8), to: None, note: "the owner's".into() }),
        Command::WaitAdd(pill_proto::command::WaitAdd { retention_sources: tag.clone(), waiter: pill_proto::command::Waiter::Item { item: ids.id(9) }, on: pill_proto::WaitOn::Event { pattern: "ci.passed".into() }, why: "once it passes".into(), stuck_after: None }),
        Command::HoldSet(pill_proto::command::HoldSet { retention_sources: tag.clone(), id: None, reason: "until the deal".into(), releases: pill_proto::Releases::Go { member: None }, items: vec![ids.id(10)] }),
    ];
    for write in writes {
        assert!(stampable(&write), "{write:?}");
        assert_eq!(sources_in(&write), tag, "{write:?}");
        assert!(sources_in(&write.as_sent()).is_empty(), "the hub's own, never what was sent: {write:?}");
    }
}

/// A bundle member's name cut to 64 characters is still its integration's.
#[test]
fn a_bundle_members_name_cut_to_its_most_is_still_matched() {
    let id = format!("dev.pill.{}", "x".repeat(55));
    let long = entry(&id, &["calendar"], bound());
    let member = bundle_member_name(&integration_server_name(&id, None, false), "calendar");
    assert!(member.len() <= 64 && !member.starts_with(&integration_server_name(&id, None, false)), "cut below its base: {member}");
    let matcher = Matcher::new(&long, None, true, &Catalog::of([long.clone()]));
    assert!(matcher.matches(&mcp(&member), None));
}

/// An `integration_exec` run, called directly or through `tool_run`: its
/// integration, and for a profile's matcher its profile by id, slug or
/// name, or none named (or the default).
#[test]
fn an_integration_exec_run_is_matched_by_what_it_was_given() {
    let gws = entry("gws", &[], bound());
    let catalog = Catalog::of([gws.clone()]);
    let whole = Matcher::new(&gws, None, true, &catalog);
    let direct = json!({ "integration": "gws", "args": ["files", "list"] });
    let wrapped = json!({ "name": "integration_exec", "args": { "integration": "GWS", "profile": "work", "args": ["x"] } });
    let other = json!({ "integration": "github", "args": ["pr", "list"] });
    assert!(whole.matches("integration_exec", Some(&direct)));
    assert!(whole.matches("integration_exec", Some(&wrapped)));
    assert!(!whole.matches("integration_exec", Some(&other)));
    assert!(!whole.matches("integration_exec", None), "nothing kept of what it was given");
    let work = profile("work");
    let one = Matcher::new(&gws, Some(&work), true, &catalog);
    assert!(one.matches("integration_exec", Some(&wrapped)));
    assert!(one.matches("integration_exec", Some(&direct)), "none named: it may have been this one");
    assert!(one.matches("integration_exec", Some(&json!({ "integration": "gws", "profile": "default" }))));
    assert!(one.matches("integration_exec", Some(&json!({ "integration": "gws", "profile": work.id.to_string() }))));
    assert!(!one.matches("integration_exec", Some(&json!({ "integration": "gws", "profile": "home" }))));
}

/// Told only of a bound integration, in one line; nothing at all else.
#[test]
fn the_prompt_line_is_said_only_for_a_bound_integration() {
    let plain = entry("plain", &[], None);
    assert_eq!(prompt_line(&[&plain]), None);
    assert_eq!(prompt_line(&[]), None);
    let mut gws = entry("gws", &[], bound());
    gws.manifest.runtime.mode = pill_plugin::integration::RuntimeMode::RemoteMcp;
    let line = prompt_line(&[&plain, &gws]).unwrap();
    assert!(line.starts_with("Retention: "), "{line}");
    assert!(line.contains("purged on disconnect") && line.contains("<= 30d"), "{line}");
    assert!(!line.contains('\n'));
    assert!(line.contains("any durable Pill record") && line.contains("tasks") && line.contains("summaries"), "{line}");
    assert!(line.len() < 300, "compact: {}", line.len());
    assert!(!line.contains("integration_exec"), "a hosted server's line says nothing of a shell: {line}");
}

/// An entry signing in with `auth` (as its manifest says it), run as `mode`.
fn signing_in(auth: Value, mode: pill_plugin::integration::RuntimeMode) -> Entry {
    let mut entry = entry("vault", &[], bound());
    entry.manifest.runtime.mode = mode;
    entry.manifest.auth = serde_json::from_value(auth).expect("an auth");
    entry
}

/// N3: a profile's secrets cleared signs it out (and purges) when all go,
/// a required one goes, every one its way keeps goes, or a hosted server's
/// API key goes; clearing only an optional one keeps it signed in and
/// purges nothing. A name its way does not keep fails closed.
#[test]
fn a_secret_clear_disconnects_only_when_it_signs_the_profile_out() {
    use pill_plugin::integration::RuntimeMode;
    let keys = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    let cli = signing_in(
        json!({ "flow": "api_key_guided", "secrets": [
            { "name": "api_key", "env": "VAULT_API_KEY", "label": "API key" },
            { "name": "webhook_secret", "env": "VAULT_WEBHOOK_SECRET", "label": "Webhook secret", "required": false }
        ] }),
        RuntimeMode::Cli,
    );
    assert!(secret_clear_disconnects(&cli, None, &[]), "all of them");
    assert!(secret_clear_disconnects(&cli, None, &keys(&["api_key"])), "a required one");
    assert!(secret_clear_disconnects(&cli, None, &keys(&["VAULT_API_KEY"])), "a required one by its env");
    assert!(!secret_clear_disconnects(&cli, None, &keys(&["webhook_secret"])), "an optional one alone keeps it signed in");
    assert!(!secret_clear_disconnects(&cli, None, &keys(&["VAULT_WEBHOOK_SECRET"])));
    assert!(secret_clear_disconnects(&cli, None, &keys(&["webhook_secret", "api_key"])));
    assert!(secret_clear_disconnects(&cli, None, &keys(&["nope"])), "a name it does not keep fails closed");
    assert!(secret_clear_disconnects(&cli, Some("other"), &keys(&["webhook_secret"])), "a way in it cannot read fails closed");
    let optional = signing_in(
        json!({ "flow": "api_key_guided", "secrets": [
            { "name": "a", "env": "VAULT_A", "label": "A", "required": false },
            { "name": "b", "env": "VAULT_B", "label": "B", "required": false }
        ] }),
        RuntimeMode::Cli,
    );
    assert!(!secret_clear_disconnects(&optional, None, &keys(&["a"])));
    assert!(secret_clear_disconnects(&optional, None, &keys(&["a", "b"])), "every secret of its way");
    let none = signing_in(json!({ "flow": "remote_mcp_oauth" }), RuntimeMode::RemoteMcp);
    assert!(secret_clear_disconnects(&none, None, &keys(&["anything"])), "a way with no secrets fails closed");
}

/// The owner's screen's setup steps by name amount to the typed commands
/// whose scope a purge reads: a profile's secrets cleared, a plugin
/// removed, a profile signed out (the default one when none is named);
/// never a sign-in, a check or a malformed call. Only what let go purges.
#[test]
fn an_owners_setup_step_by_name_lets_go_as_its_typed_command_does() {
    use pill_proto::Output;
    let clear = setup_letting_go("integration.profile_secret_clear", &json!({ "integration_id": "gws", "profile_id": "work", "keys": ["api_key"] }));
    assert!(matches!(&clear, Some(Command::IntegrationProfileSecretClear(c)) if c.integration_id == "gws" && c.profile_id == "work" && c.keys == vec!["api_key".to_owned()]), "{clear:?}");
    let all = setup_letting_go("integration.profile_secret_clear", &json!({ "integration_id": "gws", "profile_id": "work" }));
    assert!(matches!(&all, Some(Command::IntegrationProfileSecretClear(c)) if c.keys.is_empty()), "{all:?}");
    assert!(setup_letting_go("integration.profile_secret_clear", &json!({ "integration_id": "gws", "profile_id": "work", "keys": [7] })).is_none(), "malformed: refused by the step itself");
    let removed = setup_letting_go("integration.plugin_remove", &json!({ "plugin": "com.example.vault" }));
    assert!(matches!(&removed, Some(Command::IntegrationPluginRemove(p)) if p.plugin == "com.example.vault"), "{removed:?}");
    let out = setup_letting_go("integration.owner_step", &json!({ "integration_id": "gws", "step": "logout" }));
    assert!(matches!(&out, Some(Command::IntegrationProfileSecretClear(c)) if c.profile_id == DEFAULT_PROFILE && c.keys.is_empty()), "{out:?}");
    let named = setup_letting_go("integration.owner_step", &json!({ "integration_id": "gws", "profile_id": "home", "step": "logout" }));
    assert!(matches!(&named, Some(Command::IntegrationProfileSecretClear(c)) if c.profile_id == "home"), "{named:?}");
    for step in ["login", "probe"] {
        assert!(setup_letting_go("integration.owner_step", &json!({ "integration_id": "gws", "step": step })).is_none(), "{step}");
    }
    assert!(setup_letting_go("integration.profile_secret_set", &json!({ "integration_id": "gws", "profile_id": "work" })).is_none());
    assert!(setup_let_go(&Output::IntegrationSecretsCleared { ok: true, cleared_keys: Vec::new() }));
    assert!(!setup_let_go(&Output::IntegrationSecretsCleared { ok: false, cleared_keys: Vec::new() }));
    assert!(setup_let_go(&Output::IntegrationOwnerStep { ok: true, stdout: None, stderr: None, exit_code: Some(0), error: None }));
    assert!(!setup_let_go(&Output::IntegrationOwnerStep { ok: false, stdout: None, stderr: None, exit_code: Some(1), error: None }), "a failed sign-out lets go of nothing");
    assert!(setup_let_go(&Output::IntegrationPluginRemoved { id: "com.example.vault".into() }));
    assert!(!setup_let_go(&Output::Done));
}

/// N8: a bound program is run through `integration_exec` alone, never from
/// a shell, where nothing taints the thread; said once per program, and
/// never for an unbound one.
#[test]
fn the_prompt_line_holds_a_bound_cli_to_integration_exec() {
    let cli = |id: &str, command: &str, retention: Option<RetentionPolicy>| {
        let mut entry = entry(id, &[], retention);
        entry.manifest.runtime.mode = pill_plugin::integration::RuntimeMode::Cli;
        entry.manifest.runtime.command = Some(command.to_owned());
        entry
    };
    let (bound_cli, plain_cli) = (cli("vault", "vaultctl", bound()), cli("plain", "plainctl", None));
    assert_eq!(prompt_line(&[&plain_cli]), None, "no byte more for an unbound program");
    let line = prompt_line(&[&plain_cli, &bound_cli]).unwrap();
    assert!(line.contains("Run `vaultctl` only through integration_exec, never directly in a shell or terminal."), "{line}");
    assert!(!line.contains("plainctl"), "{line}");
    assert!(!line.contains('\n'));
    assert!(line.len() < 400, "compact: {}", line.len());
}

/// Step 4 P2-1: Google Workspace profiles whose slugs begin alike (one
/// pair whose own server's name fits 40 characters, one whose name does
/// not) are named apart, and a profile's purge takes its own servers by the
/// names the hub gives them now and by the 64-character names older
/// transcripts call them by, never its sibling's under either.
#[test]
fn a_profiles_matcher_takes_its_own_new_and_legacy_names_never_a_prefix_sharing_siblings() {
    let members = ["gmail", "drive", "docs", "sheets", "slides", "calendar", "chat", "tasks", "people"];
    let gws = entry("google-workspace", &members, bound());
    let catalog = Catalog::of([gws.clone()]);
    let names = |slug: &str| -> (Vec<String>, Vec<String>) {
        let (own, legacy) = (integration_server_name("google-workspace", Some(slug), true), legacy_integration_server_name("google-workspace", Some(slug), true));
        (members.iter().map(|member| bundle_member_name(&own, member)).collect(), members.iter().map(|member| legacy_bundle_member_name(&legacy, member)).collect())
    };
    for (a, b) in [("acme-corporation-us", "acme-corporation-eu"), ("marketing-team-shared-inbox-01", "marketing-team-shared-inbox-02")] {
        let (a_now, a_before) = names(a);
        let (b_now, b_before) = names(b);
        assert!(a_now.iter().all(|name| name.len() <= crate::mcp_proxy::INTEGRATION_SERVER_NAME_MOST), "{a_now:?}");
        assert!(a_now.iter().all(|name| !b_now.contains(name)), "named apart: {a_now:?} {b_now:?}");
        assert!(a_before.iter().all(|name| !b_before.contains(name)), "and were before: {a_before:?} {b_before:?}");
        assert!(a_now.iter().zip(&a_before).any(|(now, before)| now != before), "{a}: some name was held to 40 characters");
        for include_bare in [false, true] {
            let matcher = Matcher::new(&gws, Some(&profile(a)), include_bare, &catalog);
            for server in a_now.iter().chain(&a_before) {
                assert!(matcher.matches(&mcp(server), None), "{a}: its own {server}");
                assert!(matcher.matches(&format!("mcp__{server}__search"), None), "{a}: as a harness names it: {server}");
            }
            for server in b_now.iter().chain(&b_before) {
                assert!(!matcher.matches(&mcp(server), None), "{a}: never its sibling's {server}");
            }
            assert_eq!(kept_by_an_older_hub(&matcher, &gws, a, false), matcher, "{a}: kept with its name of no member, let go");
        }
        // One server alone has the profile's own name, now and before.
        let one = entry("google-workspace", &[], bound());
        let single = Matcher::new(&one, Some(&profile(a)), false, &Catalog::of([one.clone()]));
        for (slug, taken) in [(a, true), (b, false)] {
            for server in [integration_server_name(&one.id, Some(slug), true), legacy_integration_server_name(&one.id, Some(slug), true)] {
                assert_eq!(single.matches(&mcp(&server), None), taken, "{a}: {server}");
            }
        }
    }
}

/// Every name a profile's servers (or, with no slug, a connection's) are
/// given under `key`: its own and its members', now and before (cut at
/// 64); and apart, each as it is named by its id's tail where another's
/// met it.
fn every_name(id: &str, members: &[&str], slug: Option<&str>, key: &str) -> (Vec<String>, Vec<String>) {
    let (own, legacy) = (integration_server_name(id, slug, slug.is_some()), legacy_integration_server_name(id, slug, slug.is_some()));
    let own_id = integration_server_id(id, key);
    let (mut plain, mut apart) = (vec![own.clone(), legacy.clone()], vec![deduped_server_name(&own, &own_id), legacy_deduped_server_name(&legacy, &own_id)]);
    for member in members {
        let member_id = integration_server_id(id, &bundle_member_key(key, member));
        let (now, before) = (bundle_member_name(&own, member), legacy_bundle_member_name(&legacy, member));
        apart.extend([deduped_server_name(&now, &member_id), legacy_deduped_server_name(&before, &member_id)]);
        plain.extend([now, before]);
    }
    (plain, apart)
}

fn all(names: (Vec<String>, Vec<String>)) -> Vec<String> {
    names.0.into_iter().chain(names.1).collect()
}

/// M7 P2-A: a whole integration's purge of a long catalog id (32 to the
/// 64 characters an id may have, a custom plugin's) takes each profile it held by every name
/// the hub gives it, though its fitted name (`<id>_<slug>` past 40
/// characters, cut and hashed) begins with no `<base>_`, and by its
/// pre-upgrade names (cut at 64); what it held adds none of a sibling
/// integration's.
#[test]
fn a_whole_long_id_integrations_matcher_takes_its_held_profiles_by_every_name_and_no_siblings() {
    let members = ["mail", "calendar"];
    for len in 32..=pill_proto::INTEGRATION_ID_MOST {
        let id = format!("dev.acme.{}", "x".repeat(len - 9));
        assert_eq!(id.len(), len);
        let acme = entry(&id, &members, bound());
        let sibling_id = format!("{id}_extra");
        let catalog = Catalog::of([acme.clone(), entry(&sibling_id, &members, None)]);
        let (work, home, default) = (profile("work-account"), profile("home-account"), profile("default"));
        let connection = "con_01JZZZZZZZZZZZZZZZZZZZZZZZ";
        let held = Held { profiles: vec![work.clone(), home.clone(), default.clone()], connections: vec![connection.to_owned()], nodes: Vec::new() };
        let scope = Scope { held, ..Scope::whole(id.clone()) };
        let matcher = Matcher::for_scope(&acme, &scope, &catalog);
        let without = Matcher::new(&acme, None, true, &catalog);
        let base = integration_server_name(&id, None, false);
        let fitted = integration_server_name(&id, Some("work-account"), true);
        assert!(!fitted.starts_with(&format!("{base}_")), "{len}: `<base>_` begins none of it: {fitted}");
        assert!(!without.matches(&mcp(&fitted), None), "{len}: without what it held, missed");
        let mut ours = Vec::new();
        for p in [&work, &home] {
            for server in all(every_name(&id, &members, Some(&p.slug), p.id.as_str())) {
                assert!(matcher.matches(&mcp(&server), None), "{len}: {}'s {server}", p.slug);
                assert!(matcher.matches(&format!("mcp__{server}__search"), None), "{len}: as a harness names it: {server}");
                ours.push(server);
            }
        }
        // The default profile, and a connection with no profiles, are named
        // by the bare name: met by another's, apart by their id's tail.
        for key in [default.id.as_str(), connection] {
            for server in all(every_name(&id, &members, None, key)) {
                assert!(matcher.matches(&mcp(&server), None), "{len}: bare {server}");
                ours.push(server);
            }
        }
        // Its sibling's servers (its bare ones, its profiles', by any name,
        // under slugs its own profiles have too): what it held takes none
        // the matcher did not already; a name both were given (cut at 64)
        // is never told apart.
        let mut theirs = all(every_name(&sibling_id, &members, None, connection));
        theirs.extend(all(every_name(&sibling_id, &members, Some("work-account"), profile("work-account").id.as_str())));
        theirs.extend(all(every_name(&sibling_id, &members, Some("home-account"), home.id.as_str())));
        for server in theirs.iter().filter(|server| !ours.contains(server)) {
            assert_eq!(matcher.matches(&mcp(server), None), without.matches(&mcp(server), None), "{len}: what it held never takes its sibling's {server}");
        }
        let their_fitted = integration_server_name(&sibling_id, Some("work-account"), true);
        assert!(!matcher.matches(&mcp(&their_fitted), None), "{len}: {their_fitted}");
        // Kept on disk, it matches the same.
        let kept: Matcher = serde_json::from_value(serde_json::to_value(&matcher).unwrap()).unwrap();
        assert_eq!(kept, matcher);
    }
}

/// A short id's `<base>_` begins every name of what it held: none is kept
/// beside it. A long id's names are kept once each, in order, as they are
/// looked up.
#[test]
fn a_whole_integrations_matcher_keeps_no_name_its_prefix_takes_and_the_rest_in_order() {
    let members = ["mail", "calendar"];
    let held = Held { profiles: vec![profile("work"), profile("home"), profile("default")], connections: vec!["con_01JZZZZZZZZZZZZZZZZZZZZZZZ".to_owned()], nodes: Vec::new() };
    let made = |id: &str| {
        let acme = entry(id, &members, bound());
        let catalog = Catalog::of([acme.clone()]);
        (Matcher::new(&acme, None, true, &catalog), Matcher::for_scope(&acme, &Scope { held: held.clone(), ..Scope::whole(id) }, &catalog))
    };
    let (bare, whole) = made("acme");
    assert_eq!(whole, bare, "`acme_` begins them all");
    let (bare, whole) = made("dev.acme.a-custom-plugin-with-a-long-catalog-id");
    assert!(whole.exact.len() > bare.exact.len(), "{:?}", whole.exact);
    assert!(whole.exact.windows(2).all(|pair| pair[0] < pair[1]), "in order, once each: {:?}", whole.exact);
    let prefix = whole.prefix.clone().unwrap();
    assert!(whole.exact.iter().filter(|name| !bare.exact.contains(name)).all(|name| !name.starts_with(&prefix)), "{:?}", whole.exact);
}

/// The server an MCP tool's name calls, in either form; none for a tool of
/// no server.
#[test]
fn the_server_a_tools_name_calls_is_read_in_either_form() {
    for tool in ["mcp:acme_work:search", "mcp__acme_work__search", "mcp__acme_work__read__all", "mcp:acme_work"] {
        assert_eq!(server_called(tool), Some("acme_work"), "{tool}");
    }
    for tool in ["", "search", "integration_exec", "mcp:", "mcp::search", "mcp__", "mcp__acme_work", "mcp____search"] {
        assert_eq!(server_called(tool), None, "{tool}");
    }
}

/// M7 N1: a profile's purge takes its servers by the names the hub gives
/// them where another server's name met theirs (`_` and their id's last
/// 6, worked out from the profile's id), now (held to 40 characters) and
/// before (cut at 64), its own and its members', and its bare ones named
/// apart so (a lone or default profile's); never a sibling profile's.
#[test]
fn a_profiles_matcher_takes_its_servers_named_apart_by_their_ids_tail_never_a_siblings() {
    let (bundle, alone): ([&str; 2], [&str; 0]) = (["gmail", "drive"], []);
    for (id, members) in ["google-workspace", "dev.acme.a-custom-plugin-with-a-long-catalog-id"].into_iter().flat_map(|id| [(id, &bundle[..]), (id, &alone[..])]) {
        let gws = entry(id, members, bound());
        let catalog = Catalog::of([gws.clone()]);
        let (work, home) = (profile("work"), profile("home"));
        let (own, own_apart) = every_name(id, members, Some("work"), work.id.as_str());
        let (_, bare_apart) = every_name(id, members, None, work.id.as_str());
        let (theirs, theirs_apart) = every_name(id, members, Some("home"), home.id.as_str());
        let (_, their_bare_apart) = every_name(id, members, None, home.id.as_str());
        assert_eq!(own_apart.len(), 2 + 2 * members.len());
        // A bundle's first two of each name no member, so no server.
        let none = if members.is_empty() { 0 } else { 2 };
        for include_bare in [false, true] {
            let matcher = Matcher::new(&gws, Some(&work), include_bare, &catalog);
            for server in own[none..].iter().chain(&own_apart[none..]).chain(&bare_apart[none..]) {
                assert!(matcher.matches(&mcp(server), None), "{id}: its own {server}");
            }
            for server in own[..none].iter().chain(&own_apart[..none]).chain(&bare_apart[..none]) {
                assert!(!matcher.matches(&mcp(server), None), "{id}: no server's {server}");
            }
            for server in theirs.iter().chain(&theirs_apart).chain(&their_bare_apart) {
                assert!(!matcher.matches(&mcp(server), None), "{id}: never its sibling's {server}");
            }
        }
    }
}

/// A `stdio_mcp` server's level that pins its own switches is a server of
/// its own id, so of its own name where another's met it: a purge takes
/// each level's, whatever the manifest pins now, and never a sibling's.
#[test]
fn a_stdio_profiles_matcher_takes_each_levels_server_named_apart() {
    use crate::mcp_proxy::integration_tier_server_id;
    use pill_proto::CapabilityTier;
    let mut acme = entry("acme", &[], bound());
    acme.manifest.runtime.mode = RuntimeMode::StdioMcp;
    let catalog = Catalog::of([acme.clone()]);
    let (work, home) = (profile("work"), profile("home"));
    let apart = |of: &ProfileRef, tier| {
        let id = integration_tier_server_id("acme", of.id.as_str(), tier);
        [deduped_server_name("acme_work", &id), legacy_deduped_server_name("acme_work", &id), deduped_server_name("acme", &id)]
    };
    let one = Matcher::new(&acme, Some(&work), false, &catalog);
    let whole = Matcher::for_scope(&acme, &Scope { held: Held { profiles: vec![work.clone()], connections: Vec::new(), nodes: Vec::new() }, ..Scope::whole("acme".to_owned()) }, &catalog);
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin] {
        for server in apart(&work, tier) {
            assert!(one.matches(&mcp(&server), None) && whole.matches(&mcp(&server), None), "{tier:?} {server}");
        }
        for server in apart(&home, tier) {
            assert!(!one.matches(&mcp(&server), None), "{tier:?}: never its sibling's {server}");
        }
    }
}

/// The name a server met by another's is given is the same wherever it is
/// worked out: its first characters and its id's last 6, held to 40 (64
/// before).
#[test]
fn a_deduped_name_keeps_its_ids_tail_within_its_most() {
    let id = integration_server_id("acme", "ipr_1");
    let tail = id.as_str()[id.as_str().len() - 6..].to_ascii_lowercase();
    let long = "a".repeat(80);
    assert_eq!(deduped_server_name(&long, &id), format!("{}_{tail}", &long[..33]));
    assert_eq!(legacy_deduped_server_name(&long, &id), format!("{}_{tail}", &long[..57]));
    assert_eq!(deduped_server_name("acme_work", &id), format!("acme_work_{tail}"));
}

/// A purge's id comes from the hub's own generator (`WayIn::fresh_ulid`),
/// never a throwaway one: two purges kept in one frozen millisecond are
/// ids of their own, in the order made, each bracketed between the hub's
/// other ids of that millisecond. A throwaway generator's random part lands
/// between two of the hub's ids by chance only (about 1 in 2^80).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn purges_kept_in_one_millisecond_take_the_hubs_ids_in_order() {
    use crate::Clock;
    let dir = std::env::temp_dir().join(format!("pill-hub-retention-ids-{}-{}", std::process::id(), crate::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let scope = Scope::whole("acme");
    let matcher = Matcher::new(&acme, None, true, &catalog);
    let before = clock.now();
    let a = hub.way.fresh_ulid();
    let first = new_job(&hub.way, &scope, &matcher, RetentionSpan::default(), false).id;
    let b = hub.way.fresh_ulid();
    let second = new_job(&hub.way, &scope, &matcher, RetentionSpan::default(), false).id;
    let c = hub.way.fresh_ulid();
    assert_eq!(clock.now(), before, "the same millisecond throughout");
    let ulids: Vec<&str> = [first.as_str(), second.as_str()].iter().map(|id| id.strip_prefix("rtn_").unwrap_or_else(|| panic!("a purge's id: {id}"))).collect();
    assert!(a.as_str() < ulids[0] && ulids[0] < b.as_str(), "the first purge between the hub's ids: {a}, {first}, {b}");
    assert!(b.as_str() < ulids[1] && ulids[1] < c.as_str(), "the second purge between the hub's ids: {b}, {second}, {c}");
    for ulid in &ulids {
        let made = pill_proto::ItemId::parse(&format!("itm_{ulid}")).unwrap_or_else(|err| panic!("a ULID: {ulid}: {err}"));
        assert_eq!(made.made_at(), before, "a ULID of the frozen millisecond: {ulid}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A disconnect's purge of synced documents lets a new sign-in be: for the
/// whole integration, any change to its connection or profiles since; for
/// one profile, only that profile's own (or a connection made anew), never
/// a sibling's or a route's.
#[test]
fn a_profiles_document_purge_is_kept_from_only_by_its_own_reconnect() {
    let (a, b) = ("ipf_01M97EWDP5QCEZDEZM20FGYDE0", "ipf_01M97EWDP5QCEZDEZM20FGYDE1");
    let row = |id: &str, slug: &str, at: Millis| -> pill_proto::IntegrationProfileRow {
        serde_json::from_value(json!({ "id": id, "integration_id": "google-workspace", "name": slug, "slug": slug, "created_at": 10, "updated_at": at, "rev": 1, "created_rev": 1 })).unwrap()
    };
    let connection = |created: Millis, updated: Millis| -> pill_proto::IntegrationConnectionRow {
        serde_json::from_value(json!({ "id": "icn_01M97EWDP5QCEZDEZM20FGYDE0", "integration_id": "google-workspace", "created_at": created, "updated_at": updated, "rev": 1, "created_rev": 1 })).unwrap()
    };
    let since = 100;
    // A sibling (B) changed since: A's copies still go; the whole
    // integration's are kept from.
    let profiles = [row(b, "work", 150)];
    let (kept, edited, anew) = (connection(10, 20), connection(10, 150), connection(150, 150));
    assert!(!reconnected_in(Some(&kept), &profiles, Some(a), since), "a sibling's change never keeps A's");
    assert!(reconnected_in(Some(&kept), &profiles, None, since), "the whole integration's: any profile's");
    // A route edited since (the connection's `updated_at`): never a reconnect of A.
    assert!(!reconnected_in(Some(&edited), &[], Some(a), since));
    assert!(reconnected_in(Some(&edited), &[], None, since));
    // A itself signed in again since, or a connection made anew: kept from.
    assert!(reconnected_in(Some(&kept), &[row(a, "default", 150), row(b, "work", 20)], Some(a), since));
    assert!(reconnected_in(Some(&anew), &[], Some(a), since));
    // Nothing since, or nothing there: purged.
    for connection in [Some(&kept), None] {
        assert!(!reconnected_in(connection, &[row(a, "default", 20)], Some(a), since));
        assert!(!reconnected_in(connection, &[row(a, "default", 20)], None, since));
    }
}

/// A node keeps what a call was given as its engine's envelope
/// (`{kind: "mcp", server, tool, input}`, `{kind: "unknown", name, input}`):
/// an `integration_exec`, `codemode` or `tool_run` call so kept is matched
/// by the call it carries, directly or through `tool_run`, as a flat one is.
#[test]
fn a_nodes_call_envelope_is_matched_by_the_call_it_carries() {
    let gws = entry("gws", &[], bound());
    let catalog = Catalog::of([gws.clone()]);
    let whole = Matcher::new(&gws, None, true, &catalog);
    // Direct, on the `pill` server.
    let direct = json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "gws", "args": ["files", "list"] } });
    assert!(whole.matches("integration_exec", Some(&direct)));
    // Through `tool_run` on the `pill` server: the node says the tool it ran.
    let wrapped = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "gws", "args": ["x"] } } });
    assert!(whole.matches("integration_exec", Some(&wrapped)));
    assert!(whole.matches(pill_proto::tool_run::TOOL_RUN, Some(&wrapped)));
    // As a subagent's step names it (`server: tool`).
    assert!(whole.matches("pill: tool_run", Some(&wrapped)));
    let by_tool = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "tool": "integration_exec", "args": { "integration": "gws" } } });
    assert!(whole.matches("tool_run", Some(&by_tool)), "its tool named by `tool`");
    // An `unknown` call through `tool_run` (a harness's own name for it).
    let unknown = json!({ "kind": "unknown", "name": "tool_run", "input": { "name": "integration_exec", "arguments": { "integration": "gws" } } });
    assert!(whole.matches("integration_exec", Some(&unknown)));
    assert!(whole.matches("unknown", Some(&unknown)), "a subagent's step: its engine's kind");
    // Another integration's, through either: never.
    let github = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "github" } } });
    assert!(!whole.matches("integration_exec", Some(&github)));
    let other_tool = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "item_file", "args": { "title": "gws" } } });
    assert!(!whole.matches("item_file", Some(&other_tool)));
    assert!(!whole.matches(pill_proto::tool_run::TOOL_RUN, Some(&other_tool)));
    // `codemode`, as an `unknown` call.
    let code = json!({ "kind": "unknown", "name": "codemode", "input": { "code": "await tools.gws.search({})" } });
    assert!(whole.matches("codemode", Some(&code)));
    let elsewhere = json!({ "kind": "unknown", "name": "codemode", "input": { "code": "await tools.github.search({})" } });
    assert!(!whole.matches("codemode", Some(&elsewhere)));
    // A subagent's MCP call of its server, named `server: tool`.
    let served = json!({ "kind": "mcp", "server": "gws", "tool": "search", "input": { "q": "x" } });
    assert!(whole.matches("gws: search", Some(&served)));
    // A profile's matcher reads the profile under the envelope too.
    let work = profile("work");
    let one = Matcher::new(&gws, Some(&work), false, &catalog);
    let as_work = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "gws", "profile": "work" } } });
    let as_home = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "gws", "profile": "home" } } });
    assert!(one.matches("integration_exec", Some(&as_work)));
    assert!(!one.matches("integration_exec", Some(&as_home)));
    // A flat call with a `kind` of its own is still read as its own.
    assert!(whole.matches("integration_exec", Some(&json!({ "kind": "run", "integration": "gws" }))));
}

/// An MCP call's envelope with nothing readable in it (left out, null, or
/// cut to words) is still matched by the server it went to, its tool named
/// or not; an `unknown` one by the server its name calls. Another's never.
#[test]
fn a_nodes_call_envelope_with_no_readable_input_is_matched_by_its_server() {
    let gws = entry("gws", &[], bound());
    let whole = Matcher::new(&gws, None, true, &Catalog::of([gws.clone()]));
    let given = |mut envelope: Value, input: Option<Value>| {
        if let Some(input) = input {
            envelope["input"] = input;
        }
        envelope
    };
    for input in [None, Some(Value::Null), Some(json!("{\"q\":\"gws integration_exec\u{2026}")), Some(json!({ "q": "x" }))] {
        for (server, taken) in [("gws", true), ("gws_work", true), ("github", false), ("gwsx", false)] {
            let step = format!("{server}: search");
            for envelope in [json!({ "kind": "mcp", "server": server, "tool": "search" }), json!({ "kind": "mcp", "server": server })] {
                let envelope = given(envelope, input.clone());
                assert_eq!(whole.matches(&step, Some(&envelope)), taken, "{envelope}");
            }
            let envelope = given(json!({ "kind": "unknown", "name": format!("mcp__{server}__search") }), input.clone());
            assert_eq!(whole.matches("unknown", Some(&envelope)), taken, "{envelope}");
        }
        // A run of an integration whose arguments cannot be read names none.
        let run = given(json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec" }), input);
        assert!(!whole.matches("integration_exec", Some(&run)), "{run}");
    }
    // A call's own arguments that say a `kind` of their own are read as such.
    for kind in ["mcp", "unknown"] {
        assert!(whole.matches("integration_exec", Some(&json!({ "kind": kind, "name": "x", "integration": "gws" }))), "{kind}");
        assert!(!whole.matches("integration_exec", Some(&json!({ "kind": kind, "name": "x", "integration": "github" }))), "{kind}");
    }
}

/// A step named `server: tool` whose envelope was cut whole to words (as a
/// node cuts a large one), scrubbed since, or never kept is matched by the
/// server it names; another's never, nor a title that only begins like one,
/// nor one whose envelope still reads as another server's.
#[test]
fn a_step_named_by_its_server_is_matched_without_its_envelope() {
    let gws = entry("gws", &[], bound());
    let whole = Matcher::new(&gws, None, true, &Catalog::of([gws.clone()]));
    let clipped = json!("{\"kind\":\"mcp\",\"server\":\"gws\",\"tool\":\"search\",\"input\":{\"q\":\"x\u{2026}");
    let scrubbed = json!(pill_proto::REDACTED_RECORD_TEXT);
    for input in [None, Some(&clipped), Some(&scrubbed)] {
        for step in ["gws: search", "gws_work: search", " gws: search "] {
            assert!(whole.matches(step, input), "{step}: {input:?}");
        }
        for step in ["github: search", "gwsx: search", "gws: summarize the notes", "gws: ", "gws:", "gws", "notes gws: search"] {
            assert!(!whole.matches(step, input), "{step}: {input:?}");
        }
    }
    let github = json!({ "kind": "mcp", "server": "github", "tool": "search", "input": {} });
    assert!(!whole.matches("gws: search", Some(&github)), "its envelope says whose it is");
}

/// A subagent's step its node keeps as `unknown` is read by the name its
/// envelope says, a harness's title and Pill's prefix aside: a run of the
/// integration so named is matched as a plain one is. Another server's
/// `call_tool` is no `tool_run`, whatever it was given.
#[test]
fn a_step_named_by_a_title_or_a_prefix_is_matched_by_the_call_it_carries() {
    let gws = entry("gws", &[], bound());
    let whole = Matcher::new(&gws, None, true, &Catalog::of([gws.clone()]));
    let of = |integration: &str| json!({ "integration": integration, "args": ["x"] });
    let ran = |integration: &str| json!({ "name": "integration_exec", "args": of(integration) });
    let unknown = |name: &str, input: Value| json!({ "kind": "unknown", "name": name, "input": input });
    for name in ["tool_run", "Running tool_run", "Calling mcp_pill_tool_run", "Run pill_call_tool", "pill:tool_run", "pill: tool_run", "mcp__pill__tool_run"] {
        assert!(whole.matches("unknown", Some(&unknown(name, ran("gws")))), "{name}");
        assert!(!whole.matches("unknown", Some(&unknown(name, ran("github")))), "{name}");
    }
    for name in ["integration_exec", "Running integration_exec", "Run mcp_pill_integration_exec", "mcp__pill__integration_exec", "pill.integration_exec"] {
        assert!(whole.matches("unknown", Some(&unknown(name, of("gws")))), "{name}");
        assert!(!whole.matches("unknown", Some(&unknown(name, of("github")))), "{name}");
    }
    assert!(whole.matches("unknown", Some(&unknown("Running mcp__gws__search", json!({ "q": "x" })))));
    assert!(!whole.matches("unknown", Some(&unknown("notes: tool_run", ran("gws")))), "a title that ends as it does");
    // A Code Mode step's own arguments, by an id of a node from before.
    assert!(whole.matches("pill:tool_run", Some(&ran("gws"))));
    // Pill's own server's, by the name a harness gives it: by what it was
    // given, in its envelope or not, and however deep. Another server's tool
    // of that name is its own.
    for tool in ["tool_run", "call_tool"] {
        for given in [ran("gws"), json!({ "name": "integration_exec", "args": ran("gws") }), json!({ "name": "mcp__gws__search", "args": {} })] {
            let kept = json!({ "kind": "mcp", "server": "pill", "tool": tool, "input": given });
            let id = format!("mcp__pill__{tool}");
            assert!(whole.matches(&id, Some(&given)) && whole.matches(&id, Some(&kept)), "{id}: {given}");
            for other in ["slack", "pill_cua"] {
                assert!(!whole.matches(&format!("mcp__{other}__{tool}"), Some(&given)), "{other}: {given}");
            }
        }
        for given in [ran("github"), json!({ "name": "item_file", "args": { "title": "gws" } })] {
            assert!(!whole.matches(&format!("mcp__pill__{tool}"), Some(&given)), "{given}");
        }
        assert!(!whole.matches(&format!("mcp__pill__{tool}"), None));
    }
    // By its other prefix, one `_` after the server's name, as by none: in
    // its envelope or not. A server whose name begins so is another's.
    let runs = [ran("gws"), ran("github"), json!({ "name": "integration_exec", "args": ran("gws") }), json!({ "name": "mcp__gws__search", "args": {} }), json!({ "name": "item_file", "args": { "title": "gws" } })];
    let execs = [of("gws"), of("github")];
    for (tool, given) in [("tool_run", &runs[..]), ("call_tool", &runs[..]), ("integration_exec", &execs[..]), ("item_file", &execs[..])] {
        for given in given {
            for input in [Some(given.clone()), Some(json!({ "kind": "mcp", "server": "pill", "tool": tool, "input": given })), Some(unknown(tool, given.clone())), None] {
                let plain = whole.matches(tool, input.as_ref());
                assert_eq!(whole.matches(&format!("mcp__pill_{tool}"), input.as_ref()), plain, "mcp__pill_{tool}: {input:?}");
                assert_eq!(whole.matches(&format!("mcp__pill__{tool}"), input.as_ref()), plain, "mcp__pill__{tool}: {input:?}");
            }
            for other in ["mcp__pill_cua__", "mcp__pill_router__", "mcp__slack__", "mcp__slack_", "mcp__pillar_"] {
                assert!(!whole.matches(&format!("{other}{tool}"), Some(given)), "{other}{tool}: {given}");
            }
        }
    }
    assert!(whole.matches("mcp__pill_tool_run", Some(&ran("gws"))) && whole.matches("mcp__pill_integration_exec", Some(&of("gws"))));
    // Nor by arguments of its own that read as a call's envelope.
    let own = json!({ "kind": "mcp", "server": "gws", "tool": "search", "input": {} });
    assert!(!whole.matches("mcp__slack__call_tool", Some(&own)));
    assert!(whole.matches("mcp__pill__integration_exec", Some(&of("gws"))) && !whole.matches("mcp__pill__integration_exec", Some(&of("github"))));
    assert!(!whole.matches("mcp__pill__item_file", Some(&of("gws"))), "no call of it, whatever it was given");
    // A server's own tool, run through `tool_run` by either of its names.
    for (tool, taken) in [("mcp:gws:search", true), ("mcp__gws__search", true), ("mcp:github:search", false), ("mcp__github__search", false)] {
        let run = json!({ "name": tool, "args": { "q": "x" } });
        assert_eq!(whole.matches("unknown", Some(&unknown("tool_run", run.clone()))), taken, "{tool}");
        assert_eq!(whole.matches("tool_run", Some(&run)), taken, "{tool}, its own arguments");
    }
    // What it ran was given is its own, never read as a call's envelope.
    let filed = json!({ "name": "item_file", "args": { "kind": "mcp", "server": "gws", "tool": "search" } });
    assert!(!whole.matches("tool_run", Some(&filed)) && !whole.matches("unknown", Some(&unknown("tool_run", filed))));
    // Another server's tool of the same name.
    let on = |server: &str| json!({ "kind": "mcp", "server": server, "tool": "call_tool", "input": ran("gws") });
    assert!(whole.matches("pill: call_tool", Some(&on("pill"))));
    assert!(!whole.matches("slack: call_tool", Some(&on("slack"))));
    assert!(whole.matches("gws: call_tool", Some(&on("gws"))), "its own server's is still its own");
}

/// A call its node cut for its size keeps what names it
/// (`pill_node::entries::clip_input`): the whole integration's purge and its
/// profile's both find it, another profile's and another integration's never.
#[test]
fn a_call_cut_for_its_size_is_matched_by_the_names_it_keeps() {
    let gws = entry("gws", &[], bound());
    let catalog = Catalog::of([gws.clone()]);
    let whole = Matcher::new(&gws, None, true, &catalog);
    let (work, home) = (profile("work"), profile("home"));
    let (work, home) = (Matcher::new(&gws, Some(&work), false, &catalog), Matcher::new(&gws, Some(&home), false, &catalog));
    let given = |integration: &str| json!({ "integration": integration, "profile": "work", "args": "[\"files\",\"list\u{2026}", "\u{2026}": "12 more" });
    let calls = |integration: &str| {
        [
            ("integration_exec", json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": given(integration) })),
            ("pill: tool_run", json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": given(integration) } })),
            ("unknown", json!({ "kind": "unknown", "name": "Running tool_run", "input": { "name": "integration_exec", "arguments": given(integration), "toolSummary": "Reading\u{2026}" } })),
        ]
    };
    for (tool, call) in calls("gws") {
        assert!(whole.matches(tool, Some(&call)) && work.matches(tool, Some(&call)), "{call}");
        assert!(!home.matches(tool, Some(&call)), "{call}");
    }
    for (tool, call) in calls("github") {
        assert!(!whole.matches(tool, Some(&call)) && !work.matches(tool, Some(&call)), "{call}");
    }
}

/// A call that no longer says what it called is told as one, in a node's
/// envelope or by its own arguments: an `integration_exec` that names no
/// integration (one written into `tool_run`'s `name`, scrubbed), a
/// `tool_run` with no tool that reads, a name scrubbed. One that says is
/// not, nor is another server's.
#[test]
fn a_call_that_names_nothing_it_called_is_told_from_one_that_does() {
    let r = pill_proto::REDACTED_RECORD_TEXT;
    let run = |given: Value| json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": given });
    let nothing = [
        ("pill: tool_run", run(json!({ "name": "integration_exec" }))),
        ("pill: tool_run", run(json!({ "name": "integration_exec", "args": {} }))),
        ("pill: tool_run", run(json!({ "name": "tool_run", "args": { "name": "integration_exec" } }))),
        ("pill: tool_run", run(json!({ "name": "integration_exec", "args": { "integration": r } }))),
        ("pill: tool_run", run(json!({ "name": "integration_exec", "args": r }))),
        ("pill: tool_run", run(json!({ "name": r, "args": {} }))),
        // The name scrubbed however deep it is, spaces around it or not.
        ("pill: tool_run", run(json!({ "name": format!(" {r} "), "args": {} }))),
        ("pill: tool_run", run(json!({ "name": "tool_run", "args": { "name": r, "args": { "q": r } } }))),
        ("tool_run", json!({ "name": "tool_run", "args": { "name": "tool_run", "arguments": { "name": r, "args": {} } } })),
        ("unknown", json!({ "kind": "unknown", "name": "tool_run", "input": { "name": "integration_exec" } })),
        ("unknown", json!({ "kind": "unknown", "name": r, "input": {} })),
        ("integration_exec", json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "args": [r] } })),
        // A Code Mode step's own arguments.
        ("tool_run", json!({ "name": "integration_exec" })),
        ("pill:tool_run", json!({ "name": "tool_run" })),
        ("integration_exec", json!({ "args": [r] })),
        // By the tool it ran, given what its `tool_run` was.
        ("integration_exec", json!({ "name": "integration_exec", "args": {} })),
        ("integration_exec", json!({ "name": "integration_exec", "args": { "integration": r } })),
        ("integration_exec", json!({ "name": r, "args": { "integration": "gws" } })),
        // The same through a `tool_run` that ran it so.
        ("pill: tool_run", run(json!({ "name": "integration_exec", "args": { "name": "integration_exec", "args": { "integration": r } } }))),
        ("tool_run", json!({ "name": "integration_exec", "args": { "name": "integration_exec", "integration": "gws", "args": {} } })),
    ];
    let entry = entry("gws", &[], bound());
    let gws = Matcher::new(&entry, None, true, &Catalog::of([entry.clone()]));
    for (tool, input) in nothing {
        assert!(names_no_call(tool, &input) && !gws.matches(tool, Some(&input)), "{tool}: {input}");
    }
    let given = json!({ "integration": "gws", "args": [r] });
    let says = [
        ("pill: tool_run", run(json!({ "name": "integration_exec", "args": given }))),
        ("pill: tool_run", run(json!({ "name": format!("integration_exec\", \"args\": {given}") }))),
        ("pill: tool_run", run(json!({ "name": "integration_request_access" }))),
        ("pill: tool_run", run(json!({ "name": "mcp:gws:logs/tail" }))),
        ("integration_exec", json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": given })),
        ("tool_run", json!({ "name": "integration_exec", "args": given })),
        ("integration_exec", given.clone()),
        ("integration_exec", json!({ "name": "integration_exec", "args": given })),
        ("integration_exec", json!({ "name": "tool_run", "args": { "name": "integration_exec", "arguments": given } })),
        ("item_file", json!({ "title": r })),
        ("slack: tool_run", json!({ "kind": "mcp", "server": "slack", "tool": "tool_run", "input": { "name": "integration_exec" } })),
        ("mcp:slack:integration_exec", json!({})),
    ];
    // Given what its `tool_run` was, under another: its purge reads it.
    let twice = json!({ "name": "integration_exec", "args": { "name": "integration_exec", "args": given } });
    for (tool, input) in [("pill: tool_run", run(twice.clone())), ("tool_run", twice)] {
        assert!(!names_no_call(tool, &input) && gws.matches(tool, Some(&input)), "{tool}: {input}");
    }
    for (tool, input) in says {
        assert!(!names_no_call(tool, &input), "{tool}: {input}");
        // An `integration_exec` that says is read so by its purge too.
        assert!(tool != "integration_exec" || gws.matches(tool, Some(&input)), "{tool}: {input}");
    }
}

fn job_owing(blobs: &[&str], files: &[&str]) -> RetentionJob {
    RetentionJob {
        id: "rtn_test".into(),
        scope: crate::transcripts::RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true },
        matcher: Value::Null,
        span: RetentionSpan::default(),
        documents: false,
        sweep: true,
        threads: Vec::new(),
        in_flight: Vec::new(),
        redacting: Vec::new(),
        done: Default::default(),
        attempts: 0,
        untried_attempts: 0,
        reconciled: true,
        triggers_untried: false,
        due_at: 0,
        created_at: 1,
        page_blobs: blobs.iter().map(|blob| (*blob).to_owned()).collect(),
        kept_files: files.iter().map(|file| (*file).to_owned()).collect(),
        let_go_attempts: 0,
        triggers: None,
    }
}

/// What a purge could not let go of holds its record stage back while it
/// is tried again, at most `LET_GO_ATTEMPTS_MOST` times: then it is
/// dropped (page contents to the sweep of what no page names) and the
/// stage finishes, so a lasting fault never stalls the next sweep. All of
/// it let go of, nothing is counted.
#[test]
fn a_stuck_let_go_stops_holding_the_record_stage_past_its_cap() {
    let mut clean = job_owing(&[], &[]);
    assert_eq!(let_go_left(&mut clean), None);
    assert_eq!(clean.let_go_attempts, 0, "nothing left: no try counted");
    let mut job = job_owing(&["sha256:aa"], &["att_x"]);
    for tried in 1..LET_GO_ATTEMPTS_MOST {
        let left = let_go_left(&mut job).unwrap_or_else(|| panic!("held back below the cap, try {tried}"));
        assert!(left.contains("1 page contents and 1 kept files"), "{left}");
        assert_eq!(job.let_go_attempts, tried);
        assert_eq!((job.page_blobs.len(), job.kept_files.len()), (1, 1), "still owed below the cap");
    }
    assert_eq!(let_go_left(&mut job), None, "the cap reached: the stage finishes");
    assert!(job.page_blobs.is_empty() && job.kept_files.is_empty(), "what was left is dropped");
    assert_eq!(job.let_go_attempts, 0, "given up: a later pass has all its tries");
    // A later pass (its reconcile) counts its own tries from none, once one
    // lets go of all of it.
    let mut reconciling = job_owing(&["sha256:bb"], &[]);
    assert!(let_go_left(&mut reconciling).is_some());
    assert_eq!(reconciling.let_go_attempts, 1);
    let back: RetentionJob = serde_json::from_value(serde_json::to_value(&reconciling).unwrap()).unwrap();
    assert_eq!(back.let_go_attempts, 1, "its count is kept on disk while it is owed");
    reconciling.page_blobs.clear();
    assert_eq!(let_go_left(&mut reconciling), None);
    assert_eq!(reconciling.let_go_attempts, 0, "a clean pass sets the count back");
    // Kept on disk without the count while none was needed; read back with it.
    let kept = serde_json::to_value(&clean).unwrap();
    assert!(kept.get("let_go_attempts").is_none(), "{kept}");
}

/// A server is told by its name in any case and with a harness's `_` for a
/// `-` (`better_stack`): the bare one, a profile's under it and one held;
/// so is another integration's under its name, which stays. The `_` a
/// profile's name follows is the hub's own, so a server added by hand that
/// only begins alike stays too.
#[test]
fn a_server_is_matched_in_any_case_and_with_an_underscore_for_a_dash() {
    let stack = entry("better-stack", &["drain"], bound());
    let catalog = Catalog::of([stack.clone(), entry("better-stack-logs", &[], None), entry("better-stack_extra", &[], None)]);
    let whole = Matcher::new(&stack, None, true, &catalog);
    for server in ["better-stack", "better_stack", "Better-Stack", "BETTER_STACK", "better-stack_acme-us", "better_stack_acme_us", "Better_Stack_Acme-US", "better_stack_drain"] {
        assert!(whole.matches(&mcp(server), None), "{server}");
        assert!(whole.matches(&format!("mcp__{server}__search"), None), "as a harness names it: {server}");
    }
    for server in ["better-stack-logs", "better_stack_logs", "Better_Stack_Logs_work", "better-stack_extra", "better_stack_extra", "BETTER-STACK_EXTRA_work", "better-stack-notes", "betterstack", "better"] {
        assert!(!whole.matches(&mcp(server), None), "{server}");
    }
    assert!(whole.matches("codemode", Some(&json!({ "code": "await tools.better_stack.query({})" }))));

    let acme = profile("acme-us");
    let own = Matcher::new(&stack, Some(&acme), false, &catalog);
    for server in ["better-stack_acme-us_drain", "better_stack_acme_us_drain", "Better_Stack_ACME_us_Drain"] {
        assert!(own.matches(&mcp(server), None), "{server}");
    }
    let single = entry("better-stack", &[], bound());
    let its = Matcher::new(&single, Some(&acme), false, &catalog);
    for server in ["better-stack_acme-us", "better_stack_acme_us", "Better_Stack_ACME_us"] {
        assert!(its.matches(&mcp(server), None), "{server}");
    }
    for server in ["better-stack", "better_stack", "better_stack_acme_eu", "better_stack_drain"] {
        assert!(!own.matches(&mcp(server), None) && !its.matches(&mcp(server), None), "{server}");
    }

    // A profile named as another integration is but for the `_`: its own
    // name, just as the hub gives it, is its own; the other's stays.
    let logs = profile("logs");
    let scope = Scope { held: Held { profiles: vec![logs.clone()], connections: Vec::new(), nodes: Vec::new() }, ..Scope::whole("better-stack") };
    for matcher in [Matcher::for_scope(&stack, &scope, &catalog), Matcher::new(&single, Some(&logs), false, &catalog)] {
        assert!(matcher.matches(&mcp("better-stack_logs"), None));
        for server in ["better-stack-logs", "Better-Stack-Logs"] {
            assert!(!matcher.matches(&mcp(server), None), "{server}");
        }
    }
}

/// A purge kept by an earlier hub (its names as they were given, in an
/// order that is not theirs once `-` reads as `_`) matches as a new one.
#[test]
fn a_matcher_kept_before_names_were_folded_matches_the_same_servers() {
    let kept = |value: Value| -> Matcher { serde_json::from_value(value).unwrap() };
    let own = kept(json!({ "integration_id": "acme", "exact": ["Acme_Z", "acme_a-z", "acme_a_b", "acme_c-d"], "prefix": null, "excluded": [], "profile": ["work"] }));
    for server in ["acme_z", "Acme_Z", "acme_a-z", "acme_a_z", "acme_a_b", "acme_a-b", "acme_c_d", "ACME_C-D"] {
        assert!(own.matches(&mcp(server), None), "{server}");
    }
    for server in ["acme", "acme_a", "acme_a_z_b"] {
        assert!(!own.matches(&mcp(server), None), "{server}");
    }
    let whole = kept(json!({ "integration_id": "better-stack", "exact": ["better-stack"], "prefix": "better-stack_", "excluded": ["better-stack_Extra"], "profile": null, "include_bare": true }));
    for server in ["better_stack", "better-stack_work", "Better_Stack_work"] {
        assert!(whole.matches(&mcp(server), None), "{server}");
    }
    // Another's it was never told of, whose own name has a `-` there, stays.
    for server in ["better_stack_extra", "better-stack_extra_work", "better-stack-logs"] {
        assert!(!whole.matches(&mcp(server), None), "{server}");
    }
}

/// The servers a hub gives `slug`'s profile of the bundle `entry` beside
/// another's, one for each member.
fn bundle_servers(entry: &Entry, slug: &str) -> Vec<String> {
    let name = integration_server_name(&entry.id, Some(slug), true);
    entry.manifest.runtime.remote_mcp_servers.iter().map(|member| bundle_member_name(&name, &member.id)).collect()
}

/// Whether `matcher` takes the calls of `server`, by every way they are
/// told: each spelling of its name in a call, a subagent's step and a script.
/// Every way must say the same.
fn takes_server(matcher: &Matcher, server: &str) -> bool {
    let mut told = Vec::new();
    for named in [server.to_owned(), server.replace('-', "_"), server.to_uppercase()] {
        told.push(matcher.matches(&mcp(&named), None));
        told.push(matcher.matches(&format!("mcp__{named}__search"), None));
        told.push(matcher.matches(&format!("{named}: search"), None));
        for code in [format!("await tools.{named}.search({{}})"), format!("await tools['{named}'].search({{}})"), format!("await mcp__{named}__search({{}})")] {
            told.push(matcher.matches("codemode", Some(&json!({ "code": code }))));
        }
    }
    assert!(told.iter().all(|taken| *taken == told[0]), "{server}: {told:?}");
    told[0]
}

/// `matcher` as an older hub kept it: with the names of `slug`'s profile of
/// the bundle `entry` that have no member after them.
fn kept_by_an_older_hub(matcher: &Matcher, entry: &Entry, slug: &str, include_bare: bool) -> Matcher {
    let mut kept = serde_json::to_value(matcher).unwrap();
    let exact = kept["exact"].as_array_mut().unwrap();
    exact.push(json!(integration_server_name(&entry.id, Some(slug), true)));
    if include_bare {
        exact.push(json!(integration_server_name(&entry.id, None, false)));
    }
    serde_json::from_value(kept).unwrap()
}

/// A profile of a bundle whose slug ends as one of its members is named
/// (`work-calendar` beside `work`): its own name with no member after it,
/// which no server has, reads as its sibling's server (`<base>_work_calendar`)
/// once `-` is `_`. Neither's purge takes a call or script of the other's,
/// and each takes all of its own; so does a purge an older hub kept, which
/// still holds that name.
#[test]
fn a_bundles_profile_named_as_a_siblings_server_takes_none_of_its_calls() {
    let gws = crate::integrations::catalog().get("google-workspace").expect("Google Workspace").clone();
    let catalog = Catalog::of([gws.clone()]);
    let members: Vec<String> = gws.manifest.runtime.remote_mcp_servers.iter().map(|member| member.id.clone()).collect();
    assert!(members.len() > 1 && members.iter().any(|member| member == "calendar"), "{members:?}");
    for member in &members {
        let slugs = ["work".to_owned(), format!("work-{member}")];
        for (own, other) in [(&slugs[0], &slugs[1]), (&slugs[1], &slugs[0])] {
            let fresh = Matcher::new(&gws, Some(&profile(own)), false, &catalog);
            for matcher in [kept_by_an_older_hub(&fresh, &gws, own, false), fresh] {
                for server in bundle_servers(&gws, own) {
                    assert!(takes_server(&matcher, &server), "{own}'s own: {server}");
                }
                for server in bundle_servers(&gws, other).into_iter().chain(bundle_servers(&gws, "default")) {
                    assert!(!takes_server(&matcher, &server), "{own} takes a sibling's: {server}");
                }
            }
        }
    }
}

/// A profile whose slug is a member's (`calendar`), beside the default one,
/// whose Calendar server has that very name: neither takes the other's, a
/// purge an older hub kept neither. Alone, its calls went by the bare
/// name: that one is its own then, and stays in a kept purge.
#[test]
fn a_bundles_profile_named_as_a_member_leaves_the_default_profiles_server() {
    let gws = crate::integrations::catalog().get("google-workspace").expect("Google Workspace").clone();
    let catalog = Catalog::of([gws.clone()]);
    let (own, bare) = (bundle_servers(&gws, "calendar"), bundle_servers(&gws, "default"));
    assert!(bare.contains(&"google-workspace_calendar".to_owned()), "{bare:?}");
    for (slug, include_bare, taken, left) in [("calendar", false, &own, &bare), ("default", true, &bare, &own)] {
        let fresh = Matcher::new(&gws, Some(&profile(slug)), include_bare, &catalog);
        for matcher in [kept_by_an_older_hub(&fresh, &gws, slug, include_bare), fresh] {
            assert!(taken.iter().all(|server| takes_server(&matcher, server)), "{slug}'s own");
            for server in left {
                assert!(!takes_server(&matcher, server), "{slug} takes a sibling's: {server}");
            }
        }
    }
    let alone = Matcher::new(&gws, Some(&profile("calendar")), true, &catalog);
    for matcher in [kept_by_an_older_hub(&alone, &gws, "calendar", true), alone] {
        for server in own.iter().chain(&bare) {
            assert!(takes_server(&matcher, server), "alone: {server}");
        }
    }
}

/// What an older hub kept of a profile of one server alone is all its own:
/// nothing of it is let go, its name told apart by its id neither.
#[test]
fn a_kept_matcher_of_one_server_keeps_every_name() {
    let stack = entry("better-stack", &[], bound());
    for (slug, include_bare) in [("acme-us", false), ("acme-us", true), ("default", true)] {
        let matcher = Matcher::new(&stack, Some(&profile(slug)), include_bare, &Catalog::of([stack.clone()]));
        let kept: Matcher = serde_json::from_value(serde_json::to_value(&matcher).unwrap()).unwrap();
        assert_eq!(kept, matcher, "{slug}");
        assert!(kept.matches(&mcp(&integration_server_name(&stack.id, Some(slug), true)), None), "{slug}");
    }
}

/// So it is where its name was cut at 64 characters within the slug, as a
/// long catalog id's was: what is left of the slug names no bundle's member.
/// A bundle's of the same id lets go of its two names of no member alone.
#[test]
fn a_kept_matcher_of_a_long_id_keeps_a_name_cut_within_its_slug() {
    let named = [("dev.acme.a-custom-plugin-with-a-long-catalog-id", "acme-corporation-us"), ("com.example.internal-analytics-warehouse", "production-readonly-europe")];
    let lengths = (32..=pill_proto::INTEGRATION_ID_MOST).map(|len| format!("dev.acme.{}", "x".repeat(len - 9)));
    let ids = named.map(|(id, slug)| (id.to_owned(), slug)).into_iter().chain(lengths.map(|id| (id, "production-readonly-europe-account")));
    for (id, slug) in ids {
        let (now, before) = (integration_server_name(&id, Some(slug), true), legacy_integration_server_name(&id, Some(slug), true));
        assert!(before.len() == 64 && now != before, "{id}: cut at 64: {before}");
        for include_bare in [false, true] {
            let one = entry(&id, &[], bound());
            let matcher = Matcher::new(&one, Some(&profile(slug)), include_bare, &Catalog::of([one.clone()]));
            let kept: Matcher = serde_json::from_value(serde_json::to_value(&matcher).unwrap()).unwrap();
            assert_eq!(kept, matcher, "{id}");
            for server in [&now, &before] {
                assert!(kept.matches(&mcp(server), None), "{id}: its own {server}");
            }
        }
        let bundle = entry(&id, &["mail", "drive"], bound());
        let matcher = Matcher::new(&bundle, Some(&profile(slug)), false, &Catalog::of([bundle.clone()]));
        let mut older = serde_json::to_value(&matcher).unwrap();
        older["exact"].as_array_mut().unwrap().extend([json!(now), json!(before)]);
        assert_eq!(serde_json::from_value::<Matcher>(older).unwrap(), matcher, "{id}: a bundle's");
    }
}

/// A script that runs `integration_exec` is one profile's by the profile it
/// names, never by the integration alone: a sibling's, and one whose
/// profile the script works out, stay. One naming none is the bare one's.
#[test]
fn a_profiles_matcher_takes_a_script_by_the_profile_its_run_names() {
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    let bare = Matcher::new(&acme, Some(&profile("default")), true, &catalog);
    let whole = Matcher::new(&acme, None, true, &catalog);
    let run = |matcher: &Matcher, code: &str| matcher.matches("codemode", Some(&json!({ "code": code })));
    for (code, of_work, of_bare) in [
        ("integration_exec({ integration: 'acme', profile: 'work', args: [] })", true, false),
        (r#"integration_exec({ "integration": "acme", "profile": "Work" })"#, true, false),
        (r#"run("{\"tool\":\"integration_exec\",\"integration\":\"acme\",\"profile\":\"work\"}")"#, true, false),
        ("const a = { integration: 'acme', profile: 'work' }; integration_exec(a)", true, false),
        ("integration_exec({ integration: 'acme', profile: 'home' })", false, false),
        ("integration_exec({ integration: 'acme', profile: 'home' }); integration_exec({ integration: 'github', profile: 'work' })", false, false),
        ("integration_exec({ integration: 'acme', profile: 'home' }); integration_exec({ integration: 'acme' })", false, true),
        ("integration_exec({ integration: 'acme', profile: 'default' })", false, true),
        ("integration_exec({ integration: 'acme', profile_note: 'work' })", false, true),
        ("integration_exec({ integration: 'acme', profile: pick() })", false, false),
        ("integration_exec({ integration: 'acme', profile })", false, false),
        ("tools.acme.search({}); integration_exec({ integration: 'acme', profile: 'home' })", false, true),
        ("tools.acme_work.search({})", true, false),
        ("tools.acme_home.search({})", false, false),
    ] {
        assert_eq!((run(&work, code), run(&bare, code)), (of_work, of_bare), "{code}");
        assert!(run(&whole, code), "the whole integration's: {code}");
    }
}

/// Whether each of `matchers` takes a Code Mode run of `code`.
fn takes_script(matchers: [&Matcher; 2], code: &str) -> [bool; 2] {
    matchers.map(|matcher| matcher.matches("codemode", Some(&json!({ "code": code }))))
}

/// A script is one profile's by the arguments each of its runs is given:
/// never by another integration's run as a profile of the same name, nor by
/// a comment, wherever this integration is mentioned beside it.
#[test]
fn a_profiles_matcher_leaves_a_script_that_only_mentions_the_integration() {
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    let bare = Matcher::new(&acme, Some(&profile("default")), true, &catalog);
    let whole = Matcher::new(&acme, None, true, &catalog);
    for code in [
        // Another integration's, as its own `work`.
        "// Like acme's.\nintegration_exec({ integration: 'github', profile: 'work', args: ['pr', 'list'] })",
        "integration_exec({ integration: 'github', profile: 'work', args: ['search', 'acme'] })",
        "integration_exec({ integration: 'acme', profile: 'home', args: [] }); integration_exec({ integration: 'github', profile: 'work', args: ['acme'] })",
        "integration_exec({ integration: 'github', profile: 'work', args: [] }); integration_exec({ integration: 'acme', profile: 'home', args: [] })",
        "const [a, b] = await Promise.all([tools.pill.integration_exec({ profile: 'work', integration: 'github', args: ['x'] }), tools.pill.integration_exec({ profile: 'home', integration: 'acme', args: ['x'] })])",
        "tools['mcp__pill__integration_exec']({ integration: `github`, profile: \"work\", args: ['acme'] })",
        "call('integration_exec', { integration: 'github', profile: 'work', args: ['acme'] })",
        "tool_run({ name: 'integration_exec', args: { integration: 'github', profile: 'work', args: ['acme'] } })",
        "tool_run({ \"name\": \"integration_exec\", \"arguments\": { \"integration\": \"github\", \"profile\": \"work\", \"args\": [\"acme\"] }, })",
        "tool_run({ name: 'integration_exec', input: { integration: 'github', profile: 'work', args: ['acme'] } })",
        "tool_run({ name: 'integration_exec', input: { integration: 'acme', profile: 'home', args: ['work'] } })",
        "tool_run({ tool: 'integration_exec', args: { integration: 'acme', profile: 'home', args: ['work'] } })",
        // A sibling's, under a comment naming the integration.
        "// List acme invoices\nintegration_exec({ integration: 'acme', profile: 'home', args: ['invoices', 'list'] })",
        "/* acme: it's\n   the `home` one */ integration_exec({ integration: 'acme', profile: 'home', args: [] }) // acme",
        "integration_exec({\n  integration: 'acme', // acme, not 'work'\n  profile: 'home',\n  args: [],\n})",
        "// integration_exec({ integration: 'acme', profile: 'work' })\n// integration_exec({ integration: 'acme' })\nintegration_exec({ integration: 'acme', profile: 'home' })",
        // Its words told from a string's, a pattern's and a division's.
        "const site = 'https://acme.example.com'.length / 2; // acme\nintegration_exec({ integration: 'github', profile: 'home', args: [`${site / 2}`] })",
        "const out = (await integration_exec({ integration: 'acme', profile: 'home' })).split(/['\"/]/); // acme's",
        "const ok = !/'/.test(s) && !!/\"/.test(s), all = [.../'/.exec(s)]; return !/'/.test(integration_exec({ integration: 'github', profile: 'work', args: ['acme'] }))",
        "const quoted = all.filter(x => /'/.test(x)); integration_exec({ integration: 'github', profile: 'work', args: ['acme'] })",
        "const half = x as Box<number> / 2;\nintegration_exec({ integration: 'github', profile: 'work', args: ['acme'] })",
        // Handed on by a function of the script's own that names no profile,
        // or by one that is not the script's.
        "function call(n, a) { return tools[n](a) }; call('integration_exec', { integration: 'github', profile: 'work' }); call('integration_exec', { integration: 'acme', profile: 'home' })",
        "call('integration_exec', { integration: 'github', profile: 'work' }); call('integration_exec', { integration: 'acme', profile: 'home' }); log('profile', 'work')",
        "tool_run({ name: 'integration_exec', args: { integration: 'github', profile: 'work' } })\n{ tool_run({ name: 'integration_exec', args: { integration: 'acme', profile: 'home' } }) } log('profile', 'work')",
        "const out = ok ? tool_run({ name: 'integration_exec', args: { integration: 'github', profile: 'work' } }) : { profile: 'home' }; tool_run({ name: 'integration_exec', args: { integration: 'acme', profile: 'home' } })",
        // Not read as a script, and each run given its own arguments.
        "integration_exec({ integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) log('work')",
        "tools['integration_exec']({ integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) log('work')",
        "call('integration_exec', { integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) log('work')",
        "log({ integration: 'acme' }); integration_exec({ integration: 'github', profile: 'home' }); if (n > /x/.exec(s).length) log('work')",
        "tool_run({ name: 'integration_exec', input: { integration: 'acme', profile: 'home', args: ['work'] } }); if (n > /x/.exec(s).length) go()",
        // Or one is not, and nothing says the profile outside the others'.
        "const a = { integration: 'acme', profile: 'home' }; integration_exec(a); integration_exec({ integration: 'github', profile: 'work' }); integration_exec({ integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) go()",
        "const a = { integration: 'acme', profile: 'home' }; integration_exec(a); call('integration_exec', { integration: 'github', profile: 'work' }); integration_exec({ integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) go()",
    ] {
        // The one with an address says it in a string: the bare server's name.
        let said = code.contains("https:");
        assert_eq!(takes_script([&work, &bare], code), [false, said], "{code}");
        assert!(whole.matches("codemode", Some(&json!({ "code": code }))), "the whole integration's: {code}");
    }
}

/// A run of the profile is never missed for how its script is written: one
/// whose arguments are made before it, spread or worked out is told by all
/// the script says, and so is one in a script that cannot be told apart.
#[test]
fn a_profiles_matcher_takes_a_script_whose_runs_it_cannot_tell_apart() {
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    let bare = Matcher::new(&acme, Some(&profile("default")), true, &catalog);
    for (code, of_work, of_bare) in [
        // Written out, beside another's and under a comment.
        ("// github's\nintegration_exec({ integration: 'github', profile: 'home' }); integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("integration_exec({ integration: 'github', args: [await integration_exec({ integration: 'acme', profile: 'work' })] })", true, false),
        ("`${await integration_exec({ integration: 'acme', profile: 'work' })}`", true, false),
        ("tool_run({ name: 'integration_exec', args: { integration: 'acme', profile: 'work' } })", true, false),
        ("tool_run({ tool: 'integration_exec', args: { integration: 'acme', profile: 'work' } })", true, false),
        ("tool_run({ name: 'integration_exec', input: { integration: 'acme', profile: 'work' } })", true, false),
        // Two of them given: which is read is not told apart.
        ("tool_run({ name: 'integration_exec', input: { integration: 'acme', profile: 'home' }, args: { integration: 'acme', profile: 'work' } })", true, false),
        ("integration_exec?.({ 'integration': `acme`, 'profile': 'work account', })", true, false),
        ("integration_exec({ integration: 'acme', profile: 'home', profile: 'work' })", true, false),
        ("integration_exec({ integration: 'acme',\u{a0}profile: 'work' })", true, false),
        ("integration_exec({ integration: 'acme', profile: null }); integration_exec({ integration: 'github', profile: 'work' })", false, true),
        // Its profile worked out, and written somewhere.
        ("const p = 'work'; integration_exec({ integration: 'acme', profile: p })", true, false),
        ("const profile = 'work'; integration_exec({ integration: 'acme', profile })", true, false),
        ("integration_exec({ integration: 'acme', profile: late ? 'work' : 'home' })", true, false),
        ("for (const p of ['home', 'work']) await integration_exec({ integration: 'acme', profile: p })", true, false),
        ("for (const p of ['home', 'default']) await integration_exec({ integration: 'acme', profile: p })", false, true),
        ("const go = (p) => integration_exec({ integration: 'acme', profile: p }); go(JSON.parse('{\"profile\":\"work\"}').profile)", true, false),
        ("const go = (p) => integration_exec({ integration: 'acme', profile: p }); go(JSON.parse('{\"profile\":\"default\"}').profile)", false, true),
        // Its integration, or all of its arguments, too (`'acme'` alone may
        // be the bare server's name).
        ("const run = (i, p) => integration_exec({ integration: i, profile: p }); run('acme', 'work')", true, true),
        ("const run = (integration, profile = 'home') => integration_exec({ integration, profile, args: [] });\nawait run('acme', 'work')", true, true),
        ("const i = 'acme'; integration_exec({ integration: i, profile: 'work' })", true, true),
        ("const i = 'acme'; integration_exec({ integration: i })", false, true),
        ("const base = { profile: 'work' }; integration_exec({ ...base, integration: 'acme' })", true, true),
        ("const base = { integration: 'acme' }; integration_exec({ ...base, args: [] })", false, true),
        ("const a = { integration: 'acme', profile: 'home' }; a.profile = 'work'; integration_exec(a)", true, false),
        ("const a = { integration: 'acme' }, b = { integration: 'github', profile: 'home' }; integration_exec(b); integration_exec(a)", false, true),
        ("integration_exec({ integration: 'github' }); console.log('acme'); const a = { integration: 'acme', profile: 'work' }; integration_exec(a)", true, true),
        ("integration_exec({ integration: 'acme', profile: 'home' }); integration_exec({ ...last, profile: 'work' })", true, false),
        ("const run = integration_exec; run({ integration: 'acme', profile: 'work' })", true, false),
        ("const call = { name: 'integration_exec', args: { integration: 'acme', profile: 'home' } }; call.args.profile = 'work'; tool_run(call)", true, false),
        ("integration_exec(Object.assign({ integration: 'acme' }, { profile: 'work' }))", true, true),
        ("integration_exec({ integration: 'ac\\u006de', profile: 'work' }) || 'acme'", true, true),
        // Handed on by a function of the script's own, which may name the
        // profile its call does not.
        ("call('integration_exec', { integration: 'acme' }); function call(n, a) { return tools[n]({ ...a, profile: 'work' }) }", true, true),
        ("const call = (n, a, profile) => tools[n]({ ...a, profile }); call('integration_exec', { integration: 'acme' }, 'work')", true, true),
        ("const on = { call(n, a) { return tools[n]({ ...a, profile: 'work' }) } }; on.call('integration_exec', { integration: 'acme', profile: 'home' })", true, false),
        ("((n, a) => tools[n]({ ...a, profile: 'work' }))('integration_exec', { integration: 'acme' })", true, true),
        ("const call = (to, n, a) => to[n]({ ...a, profile: 'work' }); call(tools, 'integration_exec', { integration: 'acme' })", true, true),
        ("const run = ({ name, args }) => tool_run({ name, args: { ...args, profile: 'work' } }); run({ name: 'integration_exec', args: { integration: 'acme' } })", true, true),
        ("function run({ name: n, args: a }) { return tools[n]({ ...a, profile: 'work' }) } run({ name: 'integration_exec', args: { integration: 'acme' } })", true, true),
        ("const on = { run({ name: n, args: a }) { return tools[n]({ ...a, profile: 'work' }) } }; on.run({ name: 'integration_exec', args: { integration: 'acme' } })", true, true),
        ("const on = { *run({ name: n, args: a }, b) { yield tools[n]({ ...a, profile: 'work' }) } }; on.run({ name: 'integration_exec', args: { integration: 'acme' } })", true, true),
        ("class On { async run({ name: n, args: a }: Call): Promise<Out> { return tools[n]({ ...a, profile: 'work' }) } } on.run({ name: 'integration_exec', args: { integration: 'acme' } })", true, true),
        // Not told apart: a `/` that may divide or begin a pattern, a quote
        // left open, a bracket too many.
        ("if (x) /'/.test(y); integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("if (x) /[/*]/.test(y); integration_exec({ integration: 'acme', profile: 'work' }) /* */", true, false),
        ("if (x) /'/.test(y); const p = 'work'; integration_exec({ integration: 'acme', profile: p })", true, false),
        ("if (x) /'/.test(y); const p = 'default'; integration_exec({ integration: 'acme', profile: p })", false, true),
        ("if (x) /'/.test(y); integration_exec({ integration: 'acme', profile: pick() })", false, false),
        ("const r = n! / 2; const u = 'a/b//c'; integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("const r = f(n)!! / 2; const u = 'a/b//c'; integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("const r = 1. / 2; const u = 'a/b//c'; integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("const r = this.#in / 2; const u = 'a/b//c'; integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("const r = x.in! / 2; const u = 'a/b//c'; integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("const c = x as Box<number> / 2; const u = 'a/b//c'; integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("const c = x as Map<string, Box<number>> / 2; const u = 'a/b//c'; integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("if (n > /x/.exec(s).length) integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        // Nor is a run whose arguments are made before it, beside a
        // sibling's own.
        ("const a = { integration: 'acme', profile: 'work' }; integration_exec(a); integration_exec({ integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) go()", true, false),
        ("const r = n! / 2; const a = { integration: 'acme', profile: 'work' }; integration_exec(a); integration_exec({ integration: 'acme', profile: 'home' }); const w = n! / 3;", true, false),
        ("const a = { integration: 'acme' }; integration_exec(a); integration_exec({ integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) go()", false, true),
        ("const a = { integration: 'acme' }; a.profile = 'work'; integration_exec(a); integration_exec({ integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) go()", true, true),
        ("const i = { of: 'acme' }.of; integration_exec({ integration: i, profile: 'work' }); integration_exec({ integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) go()", true, true),
        ("integration_exec(make('work')); integration_exec({ integration: 'acme', profile: 'home' }); if (n > /x/.exec(s).length) go()", true, false),
        ("function call(n, a) { return tools[n]({ ...a, profile: 'work' }) } call('integration_exec', { integration: 'acme' }); if (n > /x/.exec(s).length) go()", true, true),
        // Nor is a default run, whatever is said after it: it names no
        // profile, or nothing.
        ("integration_exec({ integration: 'acme' }); log({ profile: 'home' }); if (n > /x/.exec(s).length) go()", false, true),
        ("integration_exec({ integration: 'acme', profile: null }); if (n > /x/.exec(s).length) go()", false, true),
        ("integration_exec({ integration: 'acme', profile: undefined }); log({ profile: 'home' }); if (n > /x/.exec(s).length) go()", false, true),
        ("const a = { integration: 'acme', profile: null }; integration_exec(a); if (n > /x/.exec(s).length) go()", false, true),
        ("const a = { integration: 'acme', profile: nullable }; integration_exec(a); if (n > /x/.exec(s).length) go()", false, false),
        ("([)] integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("# it's\nintegration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("} integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        ("integration_exec({ integration: 'acme', profile: 'work' }) /* cut sho", true, false),
        ("integration_exec({ integration: 'acme', profile: 'work', args: [", true, false),
        ("// it's cut\u{2028}integration_exec({ integration: 'acme', profile: 'work' })", true, false),
        // One of its servers named outside a comment, whatever runs beside it.
        ("integration_exec({ integration: 'github', profile: 'work' }); tools['acme'].search({})", false, true),
        ("integration_exec({ integration: 'github', profile: 'home' }); callTool('acme_work', 'search')", true, false),
        ("name: 'integration_exec', integration: 'acme', profile: 'work'", true, false),
        ("'integration_exec'", false, false),
    ] {
        assert_eq!(takes_script([&work, &bare], code), [of_work, of_bare], "{code}");
    }
}

/// A run whose arguments are in a string of a script that can be read is told
/// by what the string says: a profile that is `null` there is none named.
#[test]
fn a_profiles_matcher_reads_a_null_profile_in_a_string_as_none_named() {
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    let bare = Matcher::new(&acme, Some(&profile("default")), true, &catalog);
    for (value, of_work, of_bare) in [("null", false, true), (r#""default""#, false, true), (r#""work""#, true, false), (r#""home""#, false, false)] {
        let parsed = format!(r#"integration_exec(JSON.parse('{{"integration":"acme","profile":{value}}}'))"#);
        let call = format!(r#"{{"tool":"integration_exec","integration":"acme","profile":{value}}}"#);
        let handed = format!(r#"run("{}")"#, call.replace('"', r#"\""#));
        for code in [parsed, handed] {
            assert!(script::Script::read(&code).is_some(), "{code}");
            assert_eq!(takes_script([&work, &bare], &code), [of_work, of_bare], "{code}");
        }
    }
    // One of them `null` is not all: a sibling's run stays.
    let code = r#"integration_exec(JSON.parse('{"integration":"acme","profile":"home"}')); log({ profile: null })"#;
    assert_eq!(takes_script([&work, &bare], code), [false, false], "{code}");
}

/// A default run whose arguments are in a string of a script that can be read
/// is told apart from another profile said beside it.
#[test]
fn a_profiles_matcher_takes_a_default_run_in_a_string_beside_another_profile() {
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    let bare = Matcher::new(&acme, Some(&profile("default")), true, &catalog);
    let missed: Vec<&str> = [
        r#"integration_exec(JSON.parse('{"integration":"acme","profile":null}')); log({ profile: 'home' })"#,
        r#"integration_exec(JSON.parse('{"integration":"acme"}')); log({ profile: 'home' })"#,
        r#"const a = JSON.parse('{"integration":"acme"}'), b = JSON.parse('{"integration":"acme","profile":"home"}'); integration_exec(a); integration_exec(b)"#,
        r#"const a = JSON.parse('{"integration":"acme","profile":null}'), b = JSON.parse('{"integration":"acme","profile":"home"}'); integration_exec(a); integration_exec(b)"#,
        r#"run("{\"tool\":\"integration_exec\",\"integration\":\"acme\"}"); log({ profile: 'home' })"#,
        r#"integration_exec(JSON.parse(`{"integration":"acme","args":["${q}"]}`)); log({ profile: 'home' })"#,
    ]
    .into_iter()
    .filter(|code| {
        assert!(script::Script::read(code).is_some(), "{code}");
        takes_script([&work, &bare], code) != [false, true]
    })
    .collect();
    assert!(missed.is_empty(), "{missed:#?}");
}

/// A sibling's run stays, its arguments not all written out in its own call,
/// whatever brackets are between its integration and its profile, in code or
/// in a string.
#[test]
fn a_profiles_matcher_leaves_a_siblings_object_with_brackets_within_it() {
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    let bare = Matcher::new(&acme, Some(&profile("default")), true, &catalog);
    let taken: Vec<&str> = [
        r#"const a = { integration: 'acme', args: ['api', '{"q":1}'], profile: 'home' }; integration_exec(a)"#,
        "const a = { integration: 'acme', args: [`${q}`], profile: 'home' }; integration_exec(a)",
        "const a = { integration: 'acme', args: [JSON.stringify({ q: 1 })], profile: 'home' }; integration_exec(a)",
        r#"const a = { integration: 'github', args: ['{"q":1}'] }; integration_exec(a); integration_exec({ integration: 'acme', profile: 'home' })"#,
        r#"const a = JSON.parse('{"integration":"acme","profile":"home"}'); integration_exec(a); log({ profile: null })"#,
        "const integration = 'acme'; await integration_exec({ integration, profile: 'home', args: ['list'] })",
        "const go = async (args, integration = 'acme') => { return integration_exec({ integration, args, profile: 'home' }) }; await go(['x'])",
        r#"integration_exec({ ...opts, integration: 'acme', args: ['api', '{"q":1}'], profile: 'home' })"#,
        r#"integration_exec(JSON.parse('{"integration":"acme","args":["{}"],"profile":"home"}'))"#,
        r#"integration_exec(JSON.parse(`{"integration":"acme","args":["${q}"],"profile":"home"}`))"#,
        r#"integration_exec(JSON.parse(`{"integration":"acme","args":["${`${q}`}","${ { q } }"],"profile":"home"}`))"#,
    ]
    .into_iter()
    .filter(|code| {
        assert!(script::Script::read(code).is_some(), "{code}");
        takes_script([&work, &bare], code) != [false, false]
    })
    .collect();
    assert!(taken.is_empty(), "{taken:#?}");
}

/// A script is read in time that grows with its length alone, whatever it
/// holds: one whose brackets go deeper than any person's is left to its
/// words, and never missed for it.
#[test]
fn a_profiles_matcher_reads_a_long_or_deep_script_at_once() {
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    let bare = Matcher::new(&acme, Some(&profile("default")), true, &catalog);
    let nested = |open: &str, close: &str, deep: usize| format!("{}1{}", open.repeat(deep), close.repeat(deep));
    for (open, close) in [("(", ")"), ("[", "]"), ("({a:", "})"), ("`${", "}`")] {
        let each = open.matches(['(', '[', '{']).count();
        assert!(script::Script::read(&nested(open, close, 64 / each)).is_some(), "{open}");
        assert!(script::Script::read(&nested(open, close, 64 / each + 1)).is_none(), "{open}");
    }
    let run = "; const a = { integration: 'acme', profile: 'work' }; integration_exec(a)";
    for (what, code) in [
        ("nested objects", nested("{a:", "}", 60_000)),
        ("nested runs", nested("integration_exec({a:", "})", 12_000)),
        ("closed by another's", "{a:(};".repeat(40_000)),
        ("divisions on one line", format!("{}a", "a/".repeat(120_000))),
        ("patterns on one line", "a=/x/;".repeat(40_000)),
        ("comments and strings", "/**/'';".repeat(40_000)),
    ] {
        let start = std::time::Instant::now();
        assert_eq!(takes_script([&work, &bare], &format!("{code}{run}")), [true, false], "{what}");
        // Read again for each object or line of it, each takes minutes.
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "{what}: {:?}", start.elapsed());
    }
}

/// What a script says of the profile is read once for all the runs (or
/// objects) whose profile it works out, never again for each: a long script
/// of them, none the profile's, is left at once.
#[test]
fn a_profiles_matcher_reads_many_worked_out_runs_at_once() {
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    let bare = Matcher::new(&acme, Some(&profile("default")), true, &catalog);
    for (what, code) in [
        ("runs", "integration_exec({ integration: 'acme', profile: p });".repeat(20_000)),
        ("objects", format!("{}integration_exec(pick(all))", "all.push({ integration: 'acme', profile: p });".repeat(20_000))),
        ("handed on", format!("{}function call(n, a) {{ return tools[n](a) }}", "call('integration_exec', { integration: 'acme', profile: 'home' });".repeat(20_000))),
        ("not read as a script", format!("{}if (n > /x/.exec(s).length) go()", "integration_exec(a); integration_exec({ integration: 'acme', profile: 'home' });".repeat(20_000))),
        ("its name over and over", format!("{}; integration_exec({{ integration: 'acme', profile: 'home' }}); if (n > /x/.exec(s).length) go()", "integration_exec".repeat(40_000))),
        ("left open", "integration_exec({a:".repeat(20_000) + "integration: 'acme', profile: 'home'"),
        ("comments left open", "integration_exec({/*".repeat(20_000) + "integration: 'acme', profile: 'home'"),
    ] {
        let start = std::time::Instant::now();
        assert_eq!(takes_script([&work, &bare], &code), [false, false], "{what}");
        // Read again for each of them, it takes minutes.
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "{what}: {:?}", start.elapsed());
    }
}

/// A `/` after a type's closing `>` divides, or may: never read as the
/// start of a pattern, as one after an arrow is.
#[test]
fn a_slash_after_type_arguments_is_told_from_an_arrows_pattern() {
    let rest = |code: &str| script::Script::read(code).map(|script| script.rest);
    let arrow = "x => /a'b/.test(x)";
    assert_eq!(rest(arrow).as_deref(), Some(arrow), "a pattern, its quote its own");
    let divided = "const c = x as Box<number> / 2";
    assert_eq!(rest(divided).as_deref(), Some(divided), "divided: no other `/` on its line");
    assert_eq!(rest(&format!("{divided}; const u = 'a/b//c'")), None, "either: told by its words");
    // A comparison's `>` too, told from a type's by nothing before the `/`.
    for compared in ["a > /x/", "if (n > /x/.exec(s).length) go()"] {
        assert_eq!(rest(compared), None, "either: told by its words: {compared}");
    }
}

/// A variable named after the integration counts as its bare server, so the
/// default profile's purge takes a sibling's script that has one. Kept so:
/// the same words call the server where the variable is another block's, and
/// a purge must not miss that.
#[test]
fn a_variable_named_after_the_integration_counts_as_its_bare_server() {
    let acme = entry("acme", &[], bound());
    let catalog = Catalog::of([acme.clone()]);
    let work = Matcher::new(&acme, Some(&profile("work")), false, &catalog);
    let bare = Matcher::new(&acme, Some(&profile("default")), true, &catalog);
    for code in [
        "const acme = await integration_exec({ integration: 'acme', profile: 'home' })",
        "{ const acme = await integration_exec({ integration: 'acme', profile: 'home' }); } await acme.search({})",
    ] {
        assert_eq!(takes_script([&work, &bare], code), [false, true], "{code}");
    }
}

/// The tables an integration's profiles and its connection are kept in.
const ROWS: [&str; 2] = ["r_integration_profile", "r_integration_connection"];
/// A built-in that bounds what Pill keeps of it, and another integration.
const GWS: &str = "google-workspace";
const ANOTHER: &str = "better-stack";

/// A hub with [`GWS`] connected on one machine, its profile `home` there and
/// `work` on a machine of its own, and [`ANOTHER`] with a profile.
struct TwoProfiles {
    dir: std::path::PathBuf,
    clock: Arc<crate::ManualClock>,
    hub: crate::Hub,
    actor: pill_proto::Actor,
    connection: String,
    home: String,
    work: String,
    /// The connection's machine, then `work`'s own.
    nodes: [NodeId; 2],
}

/// A machine paired with `hub`.
async fn paired(hub: &crate::Hub, actor: &pill_proto::Actor, machine: &str, key: &str) -> NodeId {
    let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: machine.into(), public_key: format!("sha256:{}", key.repeat(32)) });
    match hub.record.apply(pill_proto::Envelope::new(format!("pair-{key}"), actor.clone(), pair)).await.unwrap().output {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

impl TwoProfiles {
    async fn new(name: &str) -> TwoProfiles {
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let (dir, hub, actor) = crate::remote_mcp_oauth::tests::a_hub_at(name, None, clock.clone()).await;
        let pill_proto::Actor::Member { member } = &actor else { panic!("{actor:?}") };
        let nodes = [paired(&hub, &actor, "Studio", "1a").await, paired(&hub, &actor, "Laptop", "2b").await];
        for (id, command) in [
            ("connect", json!({ "name": "integration.connect", "args": { "integration_id": GWS, "default_node": nodes[0] } })),
            ("home", json!({ "name": "integration.profile_add", "args": { "integration_id": GWS, "name": "Home", "slug": "home", "capability_tier": "standard" } })),
            ("work", json!({ "name": "integration.profile_add", "args": { "integration_id": GWS, "name": "Work", "slug": "work", "capability_tier": "standard", "node": nodes[1] } })),
        ] {
            hub.record.apply(pill_proto::Envelope::new(id, actor.clone(), serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
        }
        crate::remote_mcp_oauth::tests::another_profile(&hub.way, member, ANOTHER).await;
        let (connection, profiles) = hub.record.read(|store| Ok((store.integration_connection_of(GWS)?, store.integration_profiles_of(GWS)?))).await.unwrap();
        let id_of = |slug: &str| profiles.iter().find(|row| row.slug == slug).unwrap().id.to_string();
        let (home, work) = (id_of("home"), id_of("work"));
        TwoProfiles { dir, clock, hub, actor, connection: connection.unwrap().id.to_string(), home, work, nodes }
    }

    /// The one row of `table` where `column` is `is` no longer reads.
    fn spoil(&self, table: &str, column: &str, is: &str) {
        crate::remote_mcp_oauth::tests::in_one_row(&self.hub.config.record_path(), &format!("UPDATE {table} SET body = '~' || body WHERE {column} = '{is}'"));
    }

    /// It reads again.
    fn mend(&self, table: &str, column: &str, is: &str) {
        crate::remote_mcp_oauth::tests::in_one_row(&self.hub.config.record_path(), &format!("UPDATE {table} SET body = substr(body, 2) WHERE {column} = '{is}'"));
    }

    /// Each row of [`GWS`]'s own: its table and its id.
    fn own(&self) -> [(&'static str, &str); 3] {
        [(ROWS[0], &self.home), (ROWS[0], &self.work), (ROWS[1], &self.connection)]
    }

    async fn scope_of(&self, command: &Command) -> Result<Option<Scope>, crate::record::RecordError> {
        let command = command.clone();
        self.hub.record.read(move |store| scope_of(store, &command)).await
    }

    async fn stop(self) {
        self.hub.stop().await;
        let _ = std::fs::remove_dir_all(self.dir);
    }
}

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap()
}

/// What each command lets go of is read past another integration's profile
/// and connection that do not read: a secondary profile's leaves its
/// siblings' bare calls, and the whole's holds its profiles, its connection
/// and its machines. One of its own that does not read, a sibling's too, is
/// an error: never a scope that takes more, or misses some.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_command_lets_go_of_is_read_past_another_integrations_rows() {
    let two = TwoProfiles::new("retention-scope-past").await;
    let cleared = |profile: &str| command("integration.profile_secret_clear", json!({ "integration_id": GWS, "profile_id": profile }));
    let cases = [
        ("removed", command("integration.profile_remove", json!({ "profile": two.work })), Some("work")),
        ("cleared", cleared("work"), Some("work")),
        ("disconnected", command("integration.disconnect", json!({ "connection": two.connection })), None),
        ("cleared, of no profile", cleared("one-that-is-not-there"), None),
        ("plugin removed", command("integration.plugin_remove", json!({ "plugin": GWS })), None),
    ];
    let mut nodes = two.nodes.to_vec();
    nodes.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    for (case, command, profile) in &cases {
        let whole = two.scope_of(command).await.unwrap().unwrap_or_else(|| panic!("{case}: lets go of nothing"));
        assert_eq!((whole.integration_id.as_str(), whole.profile.as_ref().map(|p| p.slug.as_str()), whole.include_bare), (GWS, *profile, profile.is_none()), "{case}");
        assert_eq!(whole.held.nodes, nodes, "{case}");
        let mut held: Vec<&str> = whole.held.profiles.iter().map(|p| p.id.as_str()).collect();
        held.sort_unstable();
        let mut all = vec![two.home.as_str(), two.work.as_str()];
        all.sort_unstable();
        let of_whole = if profile.is_none() { (all, vec![two.connection.clone()]) } else { (Vec::new(), Vec::new()) };
        assert_eq!((held, whole.held.connections.clone()), of_whole, "{case}");

        for (table, id) in two.own() {
            two.spoil(table, "id", id);
            let said = two.scope_of(command).await;
            let bound = bound_scope(&two.hub.way, command.clone()).await;
            two.mend(table, "id", id);
            assert!(said.is_err(), "{case}: its own {table} ({id}): {said:?}");
            assert!(bound.is_err(), "{case}: its own {table} ({id}): {:?}", bound.map(|bound| bound.map(|bound| bound.0)));
        }
        ROWS.iter().for_each(|table| two.spoil(table, "integration_id", ANOTHER));
        let said = two.scope_of(command).await;
        let bound = bound_scope(&two.hub.way, command.clone()).await;
        ROWS.iter().for_each(|table| two.mend(table, "integration_id", ANOTHER));
        assert_eq!(said.unwrap_or_else(|why| panic!("{case}: another's: {why}")).as_ref(), Some(&whole), "{case}: another's");
        assert_eq!(bound.unwrap_or_else(|why| panic!("{case}: another's: {why}")).map(|bound| bound.0), Some(whole), "{case}: another's");
    }
    two.stop().await;
}

/// The machines an integration's sign-ins are kept on are read from its own
/// rows: one profile's from its connection alone, whatever its siblings are.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_integrations_machines_are_read_past_another_integrations_rows() {
    let two = TwoProfiles::new("retention-hosts-past").await;
    let id = two.work.clone();
    let work = two.hub.record.read(move |store| store.find::<pill_proto::IntegrationProfileRow>(&id)).await.unwrap().unwrap();
    let read = async |profile: Option<&pill_proto::IntegrationProfileRow>| {
        let profile = profile.cloned();
        two.hub.record.read(move |store| hosts(store, GWS, profile.as_ref())).await
    };
    let mut nodes = two.nodes.to_vec();
    nodes.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    ROWS.iter().for_each(|table| two.spoil(table, "integration_id", ANOTHER));
    for profile in [None, Some(&work)] {
        assert_eq!(read(profile).await.unwrap(), nodes, "{profile:?}: another's");
        two.spoil(ROWS[1], "integration_id", GWS);
        let said = read(profile).await;
        two.mend(ROWS[1], "integration_id", GWS);
        assert!(said.is_err(), "{profile:?}: its own connection: {said:?}");
    }
    two.spoil(ROWS[0], "id", &two.home);
    assert!(read(None).await.is_err(), "its own profile");
    two.stop().await;
}

/// A profile's removal is refused, with nothing changed, where its
/// integration's connection does not read; another integration's rows that
/// do not never refuse it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removal_whose_scope_does_not_read_changes_nothing() {
    let two = TwoProfiles::new("retention-removal-unread").await;
    let there = async || {
        let id = two.work.clone();
        two.hub.record.read(move |store| store.find::<pill_proto::IntegrationProfileRow>(&id)).await.unwrap().is_some()
    };
    let remove = |id: &str| two.hub.way.apply(pill_proto::Envelope::new(id, two.actor.clone(), command("integration.profile_remove", json!({ "profile": two.work }))));
    two.spoil(ROWS[1], "integration_id", GWS);
    let said = remove("unread").await;
    two.mend(ROWS[1], "integration_id", GWS);
    assert!(matches!(said, Err(pill_proto::Rejected::Failed { .. })), "{said:?}");
    assert!(there().await, "kept as it was");

    ROWS.iter().for_each(|table| two.spoil(table, "integration_id", ANOTHER));
    remove("again").await.unwrap();
    assert!(!there().await, "removed");
    two.stop().await;
}

/// A sweep of an integration whose own rows do not read is left to the next
/// one, never made with nothing of it held (which would miss a long id's
/// servers, and count them as swept).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sweep_of_what_does_not_read_is_left_to_the_next() {
    let two = TwoProfiles::new("retention-sweep-unread").await;
    let (hub, way) = (&two.hub, &two.hub.way);
    two.spoil(ROWS[0], "id", &two.home);
    // Something of it is kept, so a sweep of the built-ins is due.
    let apply = async |id: &str, change: Command| hub.record.apply(pill_proto::Envelope::new(id, two.actor.clone(), change)).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
    apply("project", command("project.create", json!({ "name": "Docs" }))).await;
    let project = hub.record.read(|store| store.all::<pill_proto::Project>()).await.unwrap().into_iter().find(|row| row.name == "Docs").unwrap().id;
    apply("thread", command("thread.create", json!({ "project": project, "title": "Read the drive" }))).await;
    let thread = hub.record.read(|store| store.all::<pill_proto::Thread>()).await.unwrap().into_iter().find(|row| row.title == "Read the drive").unwrap().id;
    hub.transcripts.taint(&thread, GWS, None, Some("drive_search"), way.clock.now());
    let (said, refused) = Box::pin(hub.tools.call_as_thread(&thread, "wrote", "wiki_write", json!({ "slug": "figures", "title": "Figures", "body": "Zephyrine revenue." }))).await;
    assert!(refused.is_none(), "{said} {refused:?}");
    assert!(built_ins_may_owe(way).await, "the premise");

    let begun = || way.transcripts.swept_to(GWS).is_some() || way.transcripts.retention_jobs().iter().any(|job| job.sweep && job.scope.integration_id == GWS);
    Sweep::default().run(way).await;
    assert!(!begun(), "not read: neither swept nor counted as swept");
    two.mend(ROWS[0], "id", &two.home);
    Sweep::default().run(way).await;
    assert!(begun(), "read again: swept");
    two.stop().await;
}

/// Whether an integration was connected again is read past another's profile
/// and connection that do not read. One of its own that does not, a sibling
/// profile's too, is an error: never "not since", nor "since".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whether_it_was_connected_again_is_read_past_another_integrations_rows() {
    let two = TwoProfiles::new("retention-reconnected-past").await;
    let way = &two.hub.way;
    let made = way.clock.now();
    for profile in [None, Some(two.work.as_str())] {
        for (since, again) in [(made - 1, true), (made, false)] {
            let read = || reconnected(way, GWS, profile, since);
            assert_eq!(read().await.unwrap(), again, "{profile:?}: the premise");
            for table in ROWS {
                two.spoil(table, "integration_id", ANOTHER);
                let said = read().await;
                two.mend(table, "integration_id", ANOTHER);
                assert_eq!(said.unwrap_or_else(|why| panic!("{profile:?}: another's {table}: {why}")), again, "{profile:?}: another's {table}");
            }
            for (table, id) in two.own() {
                two.spoil(table, "id", id);
                let said = read().await;
                two.mend(table, "id", id);
                assert!(said.is_err(), "{profile:?}: its own {table} ({id}): {said:?}");
            }
        }
    }
    two.stop().await;
}

/// A Google that is never reached: a purge only lets go of its sign-in.
struct Nowhere;

impl crate::remote_mcp::Transport for Nowhere {
    async fn send(&self, _: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
        Err("never reached".into())
    }
}

/// What a disconnect's purge of [`GWS`] would let go of, all of it there: its
/// provider's hold on the account (which goes with its synced documents) and
/// what a trigger of it keeps in the hub. The job is kept, not run yet.
struct Purging {
    two: TwoProfiles,
    credentials: Arc<crate::deliverable_providers::MemoryCredentials>,
    triggers: pill_trigger_engine::TriggerStore,
    trigger: pill_trigger_engine::TriggerKey,
    job: RetentionJob,
}

impl Purging {
    /// `again`: connected again since it was let go. `documents`: its synced
    /// documents are to go too.
    async fn new(name: &str, again: bool, documents: bool) -> Purging {
        use crate::deliverable_providers::{google_workspace, MemoryCredentials, ProviderToken};
        let two = TwoProfiles::new(name).await;
        let way = &two.hub.way;
        let credentials = MemoryCredentials::new();
        credentials.set(google_workspace::ID, None, ProviderToken::new("ya29.test", false));
        way.deliverable_providers().registry().register(Arc::new(google_workspace::GoogleWorkspaceProvider::new(Nowhere, credentials.clone())));
        let triggers = pill_trigger_engine::TriggerStore::open(&way.data).unwrap();
        let trigger = pill_trigger_engine::TriggerKey { routine: "rtn_new".into(), integration: GWS.into(), profile: "work".into(), trigger: "files.changed".into() };
        let scope = two.scope_of(&command("integration.disconnect", json!({ "connection": two.connection }))).await.unwrap().unwrap();
        let entry = bound_entry(way, GWS).expect("bound");
        let mut job = new_job(way, &scope, &Matcher::for_scope(&entry, &scope, &way.custom_plugins.for_owner()), RetentionSpan::default(), documents);
        if again {
            job.created_at -= 1;
        }
        // Run by its test alone, never on the hub's own tick.
        job.due_at += 1;
        way.transcripts.keep_retention_job(&job).await.unwrap();
        let purging = Purging { two, credentials, triggers, trigger, job };
        purging.triggers_begin();
        assert_eq!(purging.owed(&purging.job), purging.two.nodes.iter().cloned().collect(), "the premise: both machines");
        purging
    }

    /// A trigger of it runs here, and keeps what it saw.
    fn triggers_begin(&self) {
        self.triggers.start(&self.trigger, "", 1).unwrap();
        self.triggers.record(&self.trigger, Some("c1"), &["id:1".into()], true, 1).unwrap();
    }

    fn on_trigger_store(&self, sql: &str) {
        let raw = rusqlite::Connection::open(pill_trigger_engine::TriggerStore::path(&self.two.hub.way.data)).unwrap();
        raw.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        raw.execute_batch(sql).unwrap();
    }

    /// What triggers keep here cannot be let go of from then on.
    fn stick(&self) {
        self.on_trigger_store("CREATE TRIGGER stuck BEFORE DELETE ON triggers BEGIN SELECT RAISE(ABORT, 'stuck'); END");
    }

    /// It can again.
    fn unstick(&self) {
        self.on_trigger_store("DROP TRIGGER stuck");
    }

    /// Signed in again since it was let go, its trigger running anew.
    async fn reconnect(&self) {
        self.two.clock.advance(1);
        let again = command("integration.profile_update", json!({ "profile": self.two.work, "name": "Work again" }));
        self.two.hub.record.apply(pill_proto::Envelope::new("again", self.two.actor.clone(), again)).await.unwrap();
        assert!(reconnected(&self.two.hub.way, GWS, None, self.job.created_at).await.unwrap(), "the premise");
        self.triggers_begin();
    }

    /// What its triggers' stage goes by no longer reads: the hub's own triggers
    /// (`store`), or else the row of a machine it is to ask.
    fn unread(&self, what: &str) {
        match what {
            "store" => self.stick(),
            _ => self.two.spoil("r_node", "id", self.two.nodes[1].as_str()),
        }
    }

    /// It reads again.
    fn read_again(&self, what: &str) {
        match what {
            "store" => self.unstick(),
            _ => self.two.mend("r_node", "id", self.two.nodes[1].as_str()),
        }
    }

    /// Run while what its triggers go by does not read, all the rest having had
    /// its first pass: none of them is asked, and none taken for away, but its
    /// second pass over all the rest is on its way.
    async fn first_pass_untried(&self, case: &str) -> RetentionJob {
        let why = self.run().await.expect_err(case);
        assert!(why.starts_with("triggers: ") && !why.contains("away"), "{case}: {why}");
        let kept = self.kept().unwrap_or_else(|| panic!("{case}: kept for its second pass"));
        assert_eq!((kept.reconciled, kept.triggers_untried, kept.attempts, kept.untried_attempts, self.due_in(&kept)), (true, true, 0, 1, RECONCILE_AFTER_MS), "{case}: {kept:?}");
        assert_eq!(kept.done, crate::transcripts::RetentionStages { documents: true, ..Default::default() }, "{case}: all the rest once more, its documents never");
        self.untold(&kept, case);
        kept
    }

    /// The second pass over all the rest, still so: it is over, and what its
    /// triggers keep alone is tried again, later each time.
    async fn second_pass_untried(&self, case: &str, tried: u32) -> (String, RetentionJob) {
        let why = self.run().await.expect_err(case);
        assert!(why.starts_with("triggers: ") && !why.contains("away"), "{case}: {why}");
        let kept = self.kept().unwrap_or_else(|| panic!("{case}: kept for its triggers"));
        assert_eq!((kept.reconciled, kept.triggers_untried, kept.attempts, kept.untried_attempts, self.due_in(&kept)), (true, true, 0, tried, retry_after(tried)), "{case}: {kept:?}");
        assert_eq!(kept.done, crate::transcripts::RetentionStages { transcripts: true, record: true, documents: true, sessions: true, triggers: false }, "{case}");
        self.untold(&kept, case);
        (why, kept)
    }

    /// Each machine is owed as it was, and none is known to be away.
    fn untold(&self, kept: &RetentionJob, case: &str) {
        assert_eq!((self.owed(kept), kept.triggers.as_ref().unwrap().nodes.len()), (self.owed(&self.job), 0), "{case}: {kept:?}");
    }

    /// `job` kept in place of the one it was made with.
    async fn keep(&mut self, job: RetentionJob) {
        self.two.hub.transcripts.keep_retention_job(&job).await.unwrap();
        self.job = job;
    }

    /// How long from now until the job is due.
    fn due_in(&self, job: &RetentionJob) -> Millis {
        job.due_at - self.two.hub.way.clock.now()
    }

    async fn run(&self) -> Result<Purged, String> {
        run_job(&self.two.hub.way, self.job.clone()).await
    }

    /// The job as it is kept now; none once it is over.
    fn kept(&self) -> Option<RetentionJob> {
        self.two.hub.transcripts.retention_jobs().into_iter().find(|job| job.id == self.job.id)
    }

    /// Whether its synced documents' sign-in, and its triggers' state, are there.
    fn there(&self) -> (bool, bool) {
        (self.credentials.holds(crate::deliverable_providers::google_workspace::ID), self.triggers.is_seen(&self.trigger, "id:1").unwrap())
    }

    fn owed(&self, job: &RetentionJob) -> HashSet<NodeId> {
        job.triggers.as_ref().unwrap().owed.iter().cloned().collect()
    }
}

/// A purge whose integration's own rows do not read lets go of no synced
/// document and has no trigger forget anything: both stay to do, with why
/// said, however often it is tried. Read again, it lets a sign-in made since
/// be, on every machine too: none is taken for one found away, as none was
/// ever asked. With none made since, all of it goes. Its documents still to do
/// hold back the second pass over all the rest; what its triggers keep does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_that_cannot_tell_of_a_reconnect_lets_go_of_nothing_until_it_can() {
    for (at, (again, documents)) in [(true, true), (true, false), (false, true), (false, false)].into_iter().enumerate() {
        for table in ROWS {
            let case = format!("again: {again}, documents: {documents}, {table}");
            let purging = Purging::new(&format!("retention-untold-{at}-{}", table.len()), again, documents).await;
            let own = if table == ROWS[0] { &purging.two.home } else { &purging.two.connection };
            purging.two.spoil(table, "id", own);
            for tried in 1..=2 {
                let why = purging.run().await.expect_err(&case);
                assert_eq!((why.contains("documents: "), why.contains("triggers: ")), (documents, true), "{case}: {why}");
                assert_eq!(purging.there(), (true, true), "{case}: nothing is let go of");
                let kept = purging.kept().unwrap_or_else(|| panic!("{case}: kept to run again"));
                assert_eq!((kept.done.documents, kept.done.triggers, kept.reconciled, kept.triggers_untried), (!documents, false, !documents, !documents), "{case}: {kept:?}");
                assert_eq!((kept.attempts, kept.untried_attempts), (0, tried), "{case}: no try, but counted");
                let due = if !documents && tried == 1 { RECONCILE_AFTER_MS } else { retry_after(tried) };
                assert_eq!((purging.owed(&kept), purging.due_in(&kept)), (purging.owed(&purging.job), due), "{case}");
            }

            purging.two.mend(table, "id", own);
            let said = purging.run().await;
            if again && !documents {
                // All the rest had its second pass already.
                assert!(said.is_ok() && purging.kept().is_none(), "{case}: over: {said:?} {:?}", purging.kept());
                assert_eq!(purging.there(), (true, true), "{case}: the new sign-in's stays");
                purging.two.stop().await;
                continue;
            }
            let second = purging.kept().unwrap_or_else(|| panic!("{case}: kept for its second pass, or its machines"));
            assert!(second.reconciled && !second.triggers_untried && second.untried_attempts == 0, "{case}: {second:?}");
            let away = second.triggers.as_ref().unwrap().nodes.len();
            if again {
                assert!(said.is_ok() && away == 0, "{case}: no machine is known to have been away: {said:?} {second:?}");
                purging.run().await.unwrap_or_else(|why| panic!("{case}: its second pass asks no machine: {why}"));
                assert!(purging.kept().is_none(), "{case}: over: {:?}", purging.kept());
                assert_eq!(purging.there(), (true, true), "{case}: the new sign-in's stays");
            } else {
                assert!(said.is_err_and(|why| why.contains("2 machine(s) away")) && away == 2, "{case}: {second:?}");
                assert_eq!(purging.there(), (!documents, false), "{case}: gone");
            }
            purging.two.stop().await;
        }
    }
}

/// Another integration's rows that do not read never have a purge let go of a
/// sign-in made since, nor keep it from its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_lets_a_reconnect_be_past_another_integrations_rows() {
    let purging = Purging::new("retention-purge-past", true, true).await;
    ROWS.iter().for_each(|table| purging.two.spoil(table, "integration_id", ANOTHER));
    for pass in ["first", "second"] {
        purging.run().await.unwrap_or_else(|why| panic!("{pass}: {why}"));
        assert_eq!(purging.there(), (true, true), "{pass}: the new sign-in's stays");
    }
    assert!(purging.kept().is_none(), "over: {:?}", purging.kept());
    purging.two.stop().await;
}

/// A machine that is back is asked nothing of what its triggers keep while
/// whether the integration was connected again cannot be told: it owes it
/// still, and is asked once it can.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_returning_machine_is_asked_nothing_while_a_reconnect_cannot_be_told() {
    for table in ROWS {
        let mut purging = Purging::new(&format!("retention-back-untold-{}", table.len()), false, true).await;
        // One no longer paired: asked, it owes nothing at once.
        let gone: NodeId = "nod_01JD0000000000000000000009".parse().unwrap();
        let triggers = purging.job.triggers.as_mut().unwrap();
        triggers.nodes.push(gone.clone());
        triggers.owed.push(gone.clone());
        let way = &purging.two.hub.way;
        way.transcripts.keep_retention_job(&purging.job).await.unwrap();
        let own = if table == ROWS[0] { &purging.two.home } else { &purging.two.connection };
        purging.two.spoil(table, "id", own);
        purge_triggers_on(way, &gone).await;
        assert_eq!(purging.kept().unwrap(), purging.job, "{table}: as it was");
        purging.two.mend(table, "id", own);
        purge_triggers_on(way, &gone).await;
        assert_eq!(purging.owed(&purging.kept().unwrap()), purging.two.nodes.iter().cloned().collect(), "{table}: asked");
        purging.two.stop().await;
    }
}

/// A pass that came to ask no machine, as the hub's own triggers or a row of a
/// machine it is to ask did not read, takes none for one found away: it is no
/// try, in the second pass over all the rest too, which goes on without them.
/// Read again, a sign-in made since keeps its triggers, here and on every
/// machine; with none made, they are asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_that_came_to_ask_no_machine_takes_none_for_one_found_away() {
    for (unread, again) in [("store", true), ("store", false), ("machine", true), ("machine", false)] {
        // Connected again before the second pass over all the rest, or after.
        for passes in [1, 2] {
            let case = format!("{unread}, again: {again}, after {passes}");
            let purging = Purging::new(&format!("retention-unasked-{unread}-{again}-{passes}"), false, false).await;
            purging.unread(unread);
            purging.first_pass_untried(&case).await;
            if passes == 2 {
                purging.second_pass_untried(&case, 2).await;
            }
            if again {
                purging.reconnect().await;
            }
            purging.read_again(unread);

            let said = purging.run().await;
            if again {
                said.unwrap_or_else(|why| panic!("{case}: no machine is asked: {why}"));
                assert!(purging.kept().is_none(), "{case}: over: {:?}", purging.kept());
                assert!(purging.there().1, "{case}: the new sign-in's stays");
            } else {
                assert!(said.as_ref().is_err_and(|why| why.contains("2 machine(s) away")), "{case}: {said:?}");
                let asked = purging.kept().unwrap_or_else(|| panic!("{case}: kept for its machines"));
                assert_eq!((asked.reconciled, asked.triggers_untried, asked.attempts, asked.untried_attempts, purging.due_in(&asked)), (true, false, 1, 0, retry_after(1)), "{case}: tried: {asked:?}");
                assert_eq!((asked.triggers.as_ref().unwrap().nodes.len(), purging.owed(&asked)), (2, purging.owed(&purging.job)), "{case}: found away: {asked:?}");
                assert!(!purging.there().1, "{case}: gone");
            }
            purging.two.stop().await;
        }
    }
}

/// `n`th piece of a call of [`GWS`]'s under way as it was let go: its opening,
/// then the closing one that comes after its first pass.
async fn late_call(purging: &Purging, thread: &ThreadId, n: u64) {
    use pill_proto::transcript::{ActionState, EntryBody};
    use pill_proto::wire::{ActionDetail, EntryFrame};
    let (open, let_go) = (n == 1, purging.job.span.before.unwrap());
    let (label, output) = (if open { "Searches for zephyrine" } else { "Found zephyrine" }, (!open).then(|| "zephyrine sheet".to_owned()));
    let tool = "mcp__google-workspace__search";
    let piece = EntryFrame {
        thread: thread.clone(),
        seq: n,
        at: if open { let_go - 1_000 } else { let_go + 1_000 },
        block: 1,
        open,
        entry: Some(EntryBody::Action {
            label: label.into(),
            state: if open { ActionState::Running } else { ActionState::Done },
            output: output.clone(),
            job: None,
            subagent: None,
            category: None,
            tool_id: Some(tool.into()),
            visibility: None,
            integration: None,
            row_hint: None,
            inner_tools: Vec::new(),
            inner_calls: Vec::new(),
            created_entities: Vec::new(),
            inner_past: 0,
            images: Vec::new(),
        }),
        detail: Some(ActionDetail { tool: tool.into(), input: Some(json!({ "q": "zephyrine" })), output, ..ActionDetail::default() }),
        turn: None,
        ask: None,
        retract: false,
    };
    let (transcripts, node) = (&purging.two.hub.transcripts, &purging.two.nodes[0]);
    assert_eq!(transcripts.take(node, &piece), crate::transcripts::Taken::Next);
    transcripts.write(node, piece).await;
    transcripts.flush().await;
}

/// The label of `thread`'s piece `seq`.
fn label_of(purging: &Purging, thread: &ThreadId, seq: u64) -> String {
    match purging.two.hub.transcripts.read(thread, 0, 50, false).unwrap().into_iter().find(|piece| piece.seq == seq).and_then(|piece| piece.entry) {
        Some(pill_proto::transcript::EntryBody::Action { label, .. }) => label,
        other => panic!("{seq}: {other:?}"),
    }
}

/// What its triggers go by not read for good, the second pass over all the
/// rest runs all the same: what a call under way as it was let go said at its
/// end goes. It runs once: from then on its triggers alone are tried, later
/// each time. A sign-in's synced documents made since are never let go of.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_second_pass_over_all_the_rest_never_waits_for_what_its_triggers_go_by() {
    use crate::transcripts::REDACTED_ACTION_LABEL;
    for unread in ["store", "machine"] {
        let purging = Purging::new(&format!("retention-rest-goes-on-{unread}"), false, true).await;
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        late_call(&purging, &thread, 1).await;
        purging.unread(unread);
        let first = purging.first_pass_untried(unread).await;
        assert_eq!((label_of(&purging, &thread, 1).as_str(), first.in_flight.len()), (REDACTED_ACTION_LABEL, 1), "{unread}: under way: {first:?}");
        // What the hub's own triggers keep goes before a machine's row is read.
        let kept_here = unread == "store";
        assert_eq!(purging.there(), (false, kept_here), "{unread}: its documents are let go of");
        assert_eq!(replay(&purging.two.hub.way).await, 0, "{unread}: not before it is due");

        late_call(&purging, &thread, 2).await;
        assert_eq!(label_of(&purging, &thread, 2), "Found zephyrine", "{unread}: the premise");
        purging.credentials.set(crate::deliverable_providers::google_workspace::ID, None, crate::deliverable_providers::ProviderToken::new("ya29.again", false));
        let (why, _) = purging.second_pass_untried(unread, 2).await;
        assert!(why.contains("(1 action(s) redacted"), "{unread}: {why}");
        assert_eq!(label_of(&purging, &thread, 2), REDACTED_ACTION_LABEL, "{unread}: gone, though its triggers are still to do");
        for tried in 3..=8 {
            let (why, _) = purging.second_pass_untried(unread, tried).await;
            assert!(why.contains("(0 action(s) redacted") && why.contains("record rows untouched, 0 document(s)"), "{unread}: its triggers alone: {why}");
        }
        assert_eq!(purging.there(), (true, kept_here), "{unread}: never the documents since");
        purging.two.stop().await;
    }
}

/// A purge whose redaction stops part way keeps what it came to reach as it
/// is put off: a thread reached by a call alone, which may be redacted by
/// then, is reached again, and its words go as it is tried again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_stopped_part_way_keeps_the_threads_it_came_to_reach() {
    let purging = Purging::new("retention-stopped-part-way", false, false).await;
    let thread: ThreadId = pill_proto::IdGen::new().id(1);
    late_call(&purging, &thread, 1).await;
    let on_transcripts = |sql: &str| {
        let raw = rusqlite::Connection::open(purging.two.hub.config.transcripts_path()).unwrap();
        raw.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        raw.execute_batch(sql).unwrap();
    };
    on_transcripts("CREATE TRIGGER stuck BEFORE UPDATE ON piece BEGIN SELECT RAISE(ABORT, 'stuck'); END");
    let why = purging.run().await.unwrap_err();
    assert!(why.contains("transcripts: the transcript store could not write: stuck"), "{why}");
    let kept = purging.kept().expect("put off");
    assert_eq!((kept.attempts, kept.done.transcripts, kept.threads.len()), (1, false, 0), "{kept:?}");
    assert_eq!(kept.redacting.iter().map(|reached| &reached.thread).collect::<Vec<_>>(), [&thread]);
    on_transcripts("DROP TRIGGER stuck");
    let _ = purging.run().await;
    let kept = purging.kept().expect("kept for its second pass");
    assert!(kept.reconciled && kept.redacting.is_empty(), "{kept:?}");
    assert_eq!(kept.threads.iter().map(|reached| &reached.thread).collect::<Vec<_>>(), [&thread]);
    assert_eq!(label_of(&purging, &thread, 1), crate::transcripts::REDACTED_ACTION_LABEL);
    purging.two.stop().await;
}

/// All the rest over, what its triggers go by not read still: connected again
/// then, no machine is asked, as it is back or as they read again, and none is
/// owed. Not connected again, one that is back is asked at once all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconnect_after_all_the_rest_is_over_keeps_its_triggers_while_none_was_asked() {
    for again in [true, false] {
        let mut purging = Purging::new(&format!("retention-rest-over-{again}"), false, false).await;
        // One no longer paired: asked, it owes nothing at once.
        let gone: NodeId = "nod_01JD0000000000000000000009".parse().unwrap();
        let mut job = purging.job.clone();
        let triggers = job.triggers.as_mut().unwrap();
        triggers.nodes.push(gone.clone());
        triggers.owed.push(gone.clone());
        purging.keep(job).await;
        purging.stick();
        purging.first_pass_untried("first").await;
        let (_, kept) = purging.second_pass_untried("second", 2).await;
        assert!(owes_triggers(&kept, &gone), "{kept:?}");
        if again {
            purging.reconnect().await;
        }
        purge_triggers_on(&purging.two.hub.way, &gone).await;
        let after = purging.kept().expect("kept for its triggers");
        assert_eq!(owes_triggers(&after, &gone), again, "again: {again}: {after:?}");
        assert_eq!((after.triggers_untried, after.untried_attempts), (true, 2), "again: {again}: {after:?}");
        if again {
            // Still not read: it need not be, to ask nobody.
            purging.run().await.expect("no machine is asked");
            assert!(purging.kept().is_none(), "over: {:?}", purging.kept());
            assert!(purging.there().1, "the new sign-in's stays");
        }
        purging.two.stop().await;
    }
}

/// All the rest over, its triggers read again: with no machine away it is over
/// at once. One found away then is known to have been: connected again since,
/// it is asked still, for what it keeps is the old sign-in's, and the new
/// one's here stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_whose_triggers_read_again_after_all_the_rest_is_over_ends_with_them() {
    let mut purging = Purging::new("retention-read-again-none-away", false, false).await;
    let gone: NodeId = "nod_01JD0000000000000000000009".parse().unwrap();
    let mut job = purging.job.clone();
    job.triggers.as_mut().unwrap().owed = vec![gone];
    purging.keep(job).await;
    purging.stick();
    purging.first_pass_untried("none away").await;
    purging.second_pass_untried("none away", 2).await;
    purging.unstick();
    purging.run().await.expect("no machine is away");
    assert!(purging.kept().is_none() && !purging.there().1, "over, and gone: {:?}", purging.kept());
    purging.two.stop().await;

    let purging = Purging::new("retention-read-again-away", false, false).await;
    purging.unread("machine");
    purging.first_pass_untried("away").await;
    purging.second_pass_untried("away", 2).await;
    purging.read_again("machine");
    purging.run().await.expect_err("both are away");
    purging.reconnect().await;
    for tried in 2..=3 {
        let why = purging.run().await.expect_err("both are away still");
        assert!(why.contains("2 machine(s) away"), "{why}");
        let kept = purging.kept().expect("kept for its machines");
        assert_eq!((kept.triggers_untried, kept.attempts, kept.untried_attempts), (false, tried, 0), "{kept:?}");
        assert!(purging.two.nodes.iter().all(|node| owes_triggers(&kept, node)), "each is asked as it is back: {kept:?}");
        assert!(purging.there().1, "the new sign-in's stays");
    }
    purging.two.stop().await;
}

/// A purge in its second pass kept by a hub from before its triggers could be
/// behind all the rest reads back with them in theirs, as they were: those it
/// owes were asked before, so not reading is a try, and those found away are
/// asked over a sign-in made since. One whose triggers are behind, read by such
/// a hub, has none found away: it asks nobody over a sign-in made since.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_pass_kept_before_its_triggers_could_be_behind_is_read_as_theirs() {
    let as_kept_before = |job: &RetentionJob| {
        let mut kept = serde_json::to_value(job).unwrap();
        kept.as_object_mut().unwrap().remove("triggers_untried");
        serde_json::from_value::<RetentionJob>(kept).unwrap()
    };
    let mut purging = Purging::new("retention-kept-before", false, false).await;
    purging.run().await.expect_err("both are away");
    let second = purging.kept().expect("kept for its second pass");
    assert!(second.reconciled && serde_json::to_value(&second).unwrap().get("triggers_untried").is_none(), "kept as that hub kept it: {second:?}");
    let before = as_kept_before(&second);
    assert!(before == second && triggers_in_second_pass(&before), "{before:?}");
    purging.keep(before).await;
    purging.triggers_begin();
    purging.stick();
    purging.run().await.expect_err("not read");
    let kept = purging.kept().expect("kept to run again");
    assert_eq!((kept.triggers_untried, kept.attempts, kept.untried_attempts, &kept.triggers), (false, 1, 0, &second.triggers), "{kept:?}");
    purging.unstick();
    purging.reconnect().await;
    let why = purging.run().await.expect_err("both are away still");
    assert!(why.contains("2 machine(s) away") && purging.there().1, "{why}");
    purging.two.stop().await;

    let mut purging = Purging::new("retention-read-before", false, false).await;
    purging.stick();
    let behind = purging.first_pass_untried("behind").await;
    assert_eq!(serde_json::from_value::<RetentionJob>(serde_json::to_value(&behind).unwrap()).unwrap(), behind, "kept while they are");
    purging.keep(as_kept_before(&behind)).await;
    purging.unstick();
    purging.reconnect().await;
    purging.run().await.expect("no machine is asked");
    assert!(purging.kept().is_none() && purging.there().1, "over, and the new sign-in's stays: {:?}", purging.kept());
    purging.two.stop().await;
}

/// With no machine to ask, what triggers keep here not being let go of never
/// holds back the second pass over all the rest: none could be taken for away.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_with_no_machine_to_ask_goes_on_to_its_second_pass() {
    let mut purging = Purging::new("retention-unasked-none", false, false).await;
    let mut nowhere = purging.job.clone();
    let purge = nowhere.triggers.as_mut().unwrap();
    (purge.nodes, purge.owed) = (Vec::new(), Vec::new());
    purging.keep(nowhere).await;
    purging.stick();
    let why = purging.run().await.expect_err("stuck");
    assert!(why.starts_with("triggers: "), "{why}");
    let second = purging.kept().expect("kept for its second pass");
    assert_eq!((second.reconciled, second.attempts, second.untried_attempts), (true, 0, 0), "{second:?}");
    purging.unstick();
    purging.run().await.unwrap();
    assert!(purging.kept().is_none() && !purging.there().1, "over, and gone");
    purging.two.stop().await;
}

/// A machine that is to forget nothing, and whose row does not read, never
/// keeps those that are from being asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn machines_are_asked_past_another_whose_row_does_not_read() {
    let purging = Purging::new("retention-another-machine", false, false).await;
    let attic = paired(&purging.two.hub, &purging.two.actor, "Attic", "3c").await;
    purging.two.spoil("r_node", "id", attic.as_str());
    let why = purging.run().await.expect_err("both are away");
    assert!(why.contains("2 machine(s) away"), "{why}");
    let second = purging.kept().expect("kept for its second pass");
    assert!(second.reconciled && purging.owed(&second) == purging.owed(&purging.job), "{second:?}");
    purging.two.stop().await;
}

/// What a purge goes by not read for good: it is tried again later each time,
/// at most an hour on, never each minute, and nothing it owes is let go of or
/// taken for tried. Read again, its next pass is as its first would have been,
/// and what it waits for then is counted from none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_that_cannot_be_tried_waits_longer_each_time() {
    for again in [true, false] {
        let purging = Purging::new(&format!("retention-untried-{again}"), false, true).await;
        purging.two.spoil(ROWS[1], "id", &purging.two.connection);
        for (tried, minutes) in (1..).zip([1, 2, 4, 8, 16, 32, 60, 60]) {
            purging.run().await.expect_err("not read");
            let kept = purging.kept().expect("kept to run again");
            assert_eq!((kept.untried_attempts, purging.due_in(&kept)), (tried, minutes * 60_000), "again: {again}");
            assert_eq!((kept.attempts, kept.reconciled, purging.owed(&kept)), (0, false, purging.owed(&purging.job)), "again: {again}");
            assert_eq!(purging.there(), (true, true), "again: {again}: nothing is let go of");
            assert_eq!(replay(&purging.two.hub.way).await, 0, "again: {again}: not before it is due");
        }
        purging.two.mend(ROWS[1], "id", &purging.two.connection);
        if again {
            purging.reconnect().await;
        }
        let said = purging.run().await;
        let second = purging.kept().expect("kept for its second pass");
        assert_eq!((second.reconciled, second.attempts, second.untried_attempts, purging.due_in(&second)), (true, 0, 0, RECONCILE_AFTER_MS), "again: {again}: {second:?}");
        assert_eq!((said.is_ok(), purging.there()), (again, (again, again)), "{said:?}");
        purging.two.stop().await;
    }
}

/// A purge kept by a hub from before its untried passes were counted reads
/// back with none, and one with none is kept as that hub kept it.
#[test]
fn a_purge_kept_before_untried_passes_were_counted_is_read() {
    let mut job = job_owing(&[], &[]);
    job.attempts = 3;
    let kept = serde_json::to_value(&job).unwrap();
    assert!(kept.get("untried_attempts").is_none(), "{kept}");
    assert_eq!(serde_json::from_value::<RetentionJob>(kept).unwrap(), job);
    job.untried_attempts = 2;
    assert_eq!(serde_json::from_value::<RetentionJob>(serde_json::to_value(&job).unwrap()).unwrap(), job, "kept while it is owed");
}

/// The second pass that cannot tell whether it was connected again asks
/// nobody, here or on a machine, and is a try all the same: those it owes were
/// found away before. It can, it asks them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_pass_that_cannot_tell_of_a_reconnect_asks_nobody_until_it_can() {
    for again in [true, false] {
        let purging = Purging::new(&format!("retention-second-untold-{again}"), false, false).await;
        purging.run().await.expect_err("both are away");
        let second = purging.kept().expect("kept for its second pass");
        assert!(second.reconciled && second.triggers.as_ref().unwrap().nodes.len() == 2, "the premise: {second:?}");
        if again {
            purging.reconnect().await;
        } else {
            purging.triggers_begin();
        }
        purging.two.spoil(ROWS[1], "id", &purging.two.connection);
        for tried in 1..=2 {
            let why = purging.run().await.expect_err("not read");
            assert!(why.starts_with("triggers: ") && !why.contains("away"), "again: {again}: {why}");
            let kept = purging.kept().expect("kept to run again");
            assert_eq!((kept.done.triggers, kept.reconciled, kept.attempts, kept.untried_attempts), (false, true, tried, 0), "again: {again}: {kept:?}");
            assert_eq!((&kept.triggers, purging.due_in(&kept)), (&second.triggers, retry_after(tried)), "again: {again}: owed as it was");
            assert!(purging.there().1, "again: {again}: nothing is let go of");
        }
        purging.two.mend(ROWS[1], "id", &purging.two.connection);
        let why = purging.run().await.expect_err("both are away still");
        assert!(why.contains("2 machine(s) away"), "again: {again}: {why}");
        assert_eq!(purging.there().1, again, "a new sign-in's alone stays here");
        purging.two.stop().await;
    }
}

/// A first pass tried before, that cannot tell now whether it was connected
/// again: what it still owes was found away by that earlier try. So it is a
/// try too, its second pass follows once the rest is done, and asks those
/// alone, a sign-in made since or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_pass_tried_before_keeps_what_it_found_away() {
    for documents in [false, true] {
        let mut purging = Purging::new(&format!("retention-tried-untold-{documents}"), false, documents).await;
        let laptop = vec![purging.two.nodes[1].clone()];
        // The earlier try reached the other machine.
        let mut tried = purging.job.clone();
        tried.attempts = 1;
        tried.triggers.as_mut().unwrap().owed = laptop.clone();
        purging.keep(tried).await;
        purging.two.spoil(ROWS[1], "id", &purging.two.connection);
        let why = purging.run().await.expect_err("not read");
        assert_eq!((why.contains("documents: "), why.contains("triggers: ")), (documents, true), "{why}");
        assert_eq!(purging.there(), (true, true), "documents: {documents}: nothing is let go of");
        let kept = purging.kept().expect("kept to run again");
        let purge = kept.triggers.as_ref().unwrap();
        if documents {
            // Its documents are still to do: the same pass again.
            assert_eq!((kept.reconciled, kept.attempts, kept.untried_attempts, purging.due_in(&kept)), (false, 2, 0, retry_after(2)), "{kept:?}");
            assert_eq!(purge.owed, laptop, "{kept:?}");
        } else {
            assert_eq!((kept.reconciled, kept.attempts, kept.untried_attempts, purging.due_in(&kept)), (true, 0, 0, RECONCILE_AFTER_MS), "{kept:?}");
            assert_eq!((&purge.nodes, purging.owed(&kept)), (&laptop, purging.two.nodes.iter().cloned().collect()), "{kept:?}");
        }
        purging.two.mend(ROWS[1], "id", &purging.two.connection);
        purging.reconnect().await;
        // Its first pass over, if it was not, then its second.
        if documents {
            purging.run().await.expect("the new sign-in is let be");
        }
        let why = purging.run().await.expect_err("away still");
        assert!(why.contains("1 machine(s) away"), "documents: {documents}: {why}");
        assert_eq!(purging.there(), (true, true), "documents: {documents}: the new sign-in's stays");
        purging.two.stop().await;
    }
}

/// A purge lets go of an ask's file only once no command on its way names
/// it, and asks the record again then: one an ask came to show meanwhile
/// stays, and one none shows goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_asks_file_a_command_names_meanwhile_is_kept() {
    let _one = crate::deliverables::FILES_HELD_IN_TESTS.lock().await;
    let dir = std::env::temp_dir().join(format!("pill-hub-retention-held-{}-{}", std::process::id(), crate::now_ms()));
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock).await.unwrap();
    let me = pill_proto::Actor::Member { member: owner };
    let way = hub.way.clone();
    // Straight into the record: no account runs here, and nothing of the
    // thread is the way in's to do.
    let made = way.record.apply(pill_proto::Envelope::new("retention-held-thread", me.clone(), command("thread.create", json!({ "title": "Compare the plans" })))).await.unwrap();
    let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
    let stores = crate::deliverables::stores_of(&way);
    for named in [true, false] {
        let file = crate::attachments::keep_upload(&stores, format!("chart {named}").as_bytes(), Some("chart.txt"), None, 1).unwrap().id;
        let held = crate::deliverables::hold_kept(std::slice::from_ref(&file)).await;
        let letting_go = tokio::spawn({
            let (way, id) = (way.clone(), file.to_string());
            async move { let_go_of_ask_files(&way, vec![id]).await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!letting_go.is_finished(), "it waits for the command");
        if named {
            // As the command that holds it lands.
            let args = json!({ "thread": row.id, "title": "Which one?", "blocking": false, "context": "Both plans cover the same weeks; the chart shows what each would cost us by the end of the quarter.",
                "blocks": [{ "kind": "media", "src": format!("pill-att://{file}") }], "parts": [{ "id": "go", "kind": "choice", "question": "Take the first?", "options": [{ "id": "yes", "label": "Yes", "consequence": "It goes ahead." }, { "id": "no", "label": "No", "consequence": "It waits." }] }] });
            let command = command("ask.raise", args);
            way.record.apply(pill_proto::Envelope::new("retention-held-ask", me.clone(), command)).await.unwrap();
        }
        drop(held);
        assert!(letting_go.await.unwrap().is_empty(), "nothing owed");
        assert_eq!(crate::attachments::recall(&stores.uploads, &file).is_some(), named, "kept only where an ask shows it");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}
