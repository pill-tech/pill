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
    for server in ["acme", "acme_mail", "acme_work", "acme_work_mail"] {
        assert!(alone.matches(&mcp(server), None), "{server}");
    }
    for server in ["acme_home", "acme_home_mail"] {
        assert!(!alone.matches(&mcp(server), None), "{server}");
    }
    // A secondary profile, another kept: the bare server (its sibling's
    // calls go by it too) and a run that named no profile stay.
    let secondary = Matcher::new(&acme, Some(&work), false, &catalog);
    for server in ["acme_work", "acme_work_mail"] {
        assert!(secondary.matches(&mcp(server), None), "{server}");
    }
    for server in ["acme", "acme_mail", "acme_home"] {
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
        "ask.raise", "ask.edit", "ask.update", "ask.answer", "ask.answer_many", "ask.withdraw", "item.file", "item.hold", "item.stuck", "item.close", "item.reopen", "item.drop", "item.batch",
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
        let now = std::iter::once(own.clone()).chain(members.iter().map(|member| bundle_member_name(&own, member))).collect();
        let before = std::iter::once(legacy.clone()).chain(members.iter().map(|member| legacy_bundle_member_name(&legacy, member))).collect();
        (now, before)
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
        let held = Held { profiles: vec![work.clone(), home.clone(), default.clone()], connections: vec![connection.to_owned()] };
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
    let held = Held { profiles: vec![profile("work"), profile("home"), profile("default")], connections: vec!["con_01JZZZZZZZZZZZZZZZZZZZZZZZ".to_owned()] };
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
    let members = ["gmail", "drive"];
    for id in ["google-workspace", "dev.acme.a-custom-plugin-with-a-long-catalog-id"] {
        let gws = entry(id, &members, bound());
        let catalog = Catalog::of([gws.clone()]);
        let (work, home) = (profile("work"), profile("home"));
        let (own, own_apart) = every_name(id, &members, Some("work"), work.id.as_str());
        let (_, bare_apart) = every_name(id, &members, None, work.id.as_str());
        let (theirs, theirs_apart) = every_name(id, &members, Some("home"), home.id.as_str());
        let (_, their_bare_apart) = every_name(id, &members, None, home.id.as_str());
        assert_eq!(own_apart.len(), 2 + 2 * members.len());
        for include_bare in [false, true] {
            let matcher = Matcher::new(&gws, Some(&work), include_bare, &catalog);
            for server in own.iter().chain(&own_apart).chain(&bare_apart) {
                assert!(matcher.matches(&mcp(server), None), "{id}: its own {server}");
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
    let whole = Matcher::for_scope(&acme, &Scope { held: Held { profiles: vec![work.clone()], connections: Vec::new() }, ..Scope::whole("acme".to_owned()) }, &catalog);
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
    let profiles = vec![row(b, "work", 150)];
    let connections = vec![connection(10, 20)];
    assert!(!reconnected_in(&connections, &profiles, "google-workspace", Some(a), since), "a sibling's change never keeps A's");
    assert!(reconnected_in(&connections, &profiles, "google-workspace", None, since), "the whole integration's: any profile's");
    // A route edited since (the connection's `updated_at`): never a reconnect of A.
    assert!(!reconnected_in(&[connection(10, 150)], &[], "google-workspace", Some(a), since));
    assert!(reconnected_in(&[connection(10, 150)], &[], "google-workspace", None, since));
    // A itself signed in again since, or a connection made anew: kept from.
    assert!(reconnected_in(&connections, &[row(a, "default", 150), row(b, "work", 20)], "google-workspace", Some(a), since));
    assert!(reconnected_in(&[connection(150, 150)], &[], "google-workspace", Some(a), since));
    // Nothing since: purged.
    assert!(!reconnected_in(&connections, &[row(a, "default", 20)], "google-workspace", Some(a), since));
    assert!(!reconnected_in(&connections, &[row(a, "default", 20)], "google-workspace", None, since));
    // Another integration's change is never this one's.
    assert!(!reconnected_in(&connections, &[row(a, "default", 150)], "notion", None, since));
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

fn job_owing(blobs: &[&str], files: &[&str]) -> RetentionJob {
    RetentionJob {
        id: "rtn_test".into(),
        scope: crate::transcripts::RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true },
        matcher: Value::Null,
        span: RetentionSpan::default(),
        documents: false,
        sweep: true,
        threads: Vec::new(),
        done: Default::default(),
        attempts: 0,
        reconciled: true,
        due_at: 0,
        created_at: 1,
        page_blobs: blobs.iter().map(|blob| (*blob).to_owned()).collect(),
        kept_files: files.iter().map(|file| (*file).to_owned()).collect(),
        let_go_attempts: 0,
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
