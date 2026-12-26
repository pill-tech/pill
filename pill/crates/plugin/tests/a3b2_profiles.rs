//! Wave A3b-2 (`itm_01M9SKJA3D6V57GXJ95PCVGJJD`): a profile's own values
//! (`provider`, `fields`) checked whole and given to the program by their
//! variables, its seed files and extra folders, the telemetry baseline's
//! equal `true`, Git's config kept in the profile, the owner's setup lists
//! free of the agents' blocked lists, and OAuth addresses checked again
//! once filled.

use std::collections::BTreeMap;
use std::path::Path;

use pill_plugin::integration::{check_env_override, check_runtime_public_https, check_url_field, profile_relative_path, IntegrationManifest};
use pill_proto::integrations_exec::{bind_args, ArgBinding, SeedPart};
use pill_plugin::runner::{resolve_profile_env, ProfileId};
use serde_json::{json, Value};

const SHA_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Sets `value` at `path` (object keys), making objects on the way.
fn set(target: &mut Value, path: &[&str], value: Value) {
    let (last, parents) = path.split_last().unwrap();
    let mut here = target;
    for key in parents {
        here = here.as_object_mut().unwrap().entry(key.to_string()).or_insert_with(|| json!({}));
    }
    here.as_object_mut().unwrap().insert(last.to_string(), value);
}

/// A sound custom CLI integration with two ways in: a site with a user,
/// a region and a server (each its own variable), and a local one.
fn manifest() -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.site",
        "name": "Example site",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "Example",
        "icon": "icon.svg",
        "summary": "Posts and pages of a site, for agents and routines",
        "category": "web_media_design",
        "tier": "custom",
        "license": "MIT",
        "binary_name": "ex",
        "install": {
            "strategy": "github_release",
            "version": "1.0.0",
            "sha256": { "darwin_arm64": SHA_A, "linux_x86_64": SHA_A },
            "download_urls": {
                "darwin_arm64": "https://github.com/example/ex/releases/download/v1.0.0/ex_darwin_arm64.tar.gz",
                "linux_x86_64": "https://github.com/example/ex/releases/download/v1.0.0/ex_linux_x86_64.tar.gz"
            },
            "asset_pattern": "ex"
        },
        "runtime": {
            "mode": "cli",
            "command": "ex",
            "blocked_subcommands": [["login"], ["server"]],
            "blocked_flags": [{ "flag": "--exec" }],
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": true, "isolation": "xdg_env", "default_profile": "work" },
        "auth": {
            "providers": [
                {
                    "id": "site",
                    "name": "Site and key",
                    "flow": "api_key_guided",
                    "fields": [
                        { "name": "site", "label": "Site", "type": "url", "env": "EX_SITE", "pattern": "https://[^\"\\s]+", "required": true },
                        { "name": "username", "label": "User", "env": "EX_USER", "pattern": "[a-z0-9_]{1,32}", "required": false },
                        { "name": "region", "label": "Region", "type": "select", "env": "EX_REGION", "default": "us", "options": [
                            { "value": "eu", "label": "Europe", "vars": { "api": "eu.api.example.com" }, "set": { "username": "eu_default" } },
                            { "value": "us", "label": "United States", "vars": { "api": "api.example.com" } }
                        ] },
                        { "name": "server", "label": "Server", "type": "host", "env": "EX_HOST", "required": false, "port": { "name": "server_port", "default": 993, "env": "EX_PORT" } }
                    ],
                    "secrets": [{ "name": "api_key", "env": "EX_KEY", "label": "Key" }],
                    "oauth": { "token_url": "https://{region.api}/oauth/token", "authorize_url": "https://{site}/authorize", "client_id": "pill" },
                    "test_args": ["whoami"],
                    "test_cleanup_args": ["session", "end"]
                },
                { "id": "local", "name": "On this machine", "flow": "none", "preset": { "server": "local.example.com" } }
            ]
        },
        "agent_hints": { "summary_line": "Example site: posts and pages." },
        "permissions": { "network": ["api.example.com"] }
    })
}

fn parse(value: Value) -> IntegrationManifest {
    IntegrationManifest::from_value(value).expect("parses")
}

fn ok(value: Value) -> IntegrationManifest {
    let manifest = parse(value);
    assert_eq!(manifest.check(None, false), Ok(()));
    manifest
}

fn wrong(value: Value) -> Vec<String> {
    parse(value).check(None, false).expect_err("refused")
}

fn says(wrong: &[String], words: &str) {
    assert!(wrong.iter().any(|w| w.contains(words)), "expected {words:?} in {wrong:#?}");
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

fn refused(result: Result<(), String>, words: &str) {
    let why = result.expect_err("refused");
    assert!(why.contains(words), "expected {words:?} in {why:?}");
}

#[test]
fn a_profiles_values_reach_the_program_by_their_variables() {
    let manifest = ok(manifest());
    let given = fields(&[("site", "https://wp.example.com"), ("region", "eu"), ("server", "mail.example.com")]);
    let envs = manifest.profile_field_envs(Some("site"), &given).unwrap();
    assert_eq!(envs.get("EX_SITE").map(String::as_str), Some("https://wp.example.com"));
    assert_eq!(envs.get("EX_REGION").map(String::as_str), Some("eu"));
    assert_eq!(envs.get("EX_USER").map(String::as_str), Some("eu_default"), "the chosen option's `set`");
    assert_eq!(envs.get("EX_HOST").map(String::as_str), Some("mail.example.com"));
    assert_eq!(envs.get("EX_PORT").map(String::as_str), Some("993"), "a port's default");
    assert!(!envs.contains_key("EX_KEY"), "a secret is never a field's");
    // The member's own value wins over an option's `set`, and a select's
    // default stands when none is chosen.
    let mine = manifest.profile_field_envs(Some("site"), &fields(&[("site", "https://wp.example.com"), ("region", "eu"), ("username", "bob")])).unwrap();
    assert_eq!(mine.get("EX_USER").map(String::as_str), Some("bob"));
    let default = manifest.profile_field_envs(Some("site"), &fields(&[("site", "https://wp.example.com")])).unwrap();
    assert_eq!(default.get("EX_REGION").map(String::as_str), Some("us"));
    // A preset gives, under the name another way asks with, that way's
    // variable.
    let local = manifest.profile_field_envs(Some("local"), &BTreeMap::new()).unwrap();
    assert_eq!(local.get("EX_HOST").map(String::as_str), Some("local.example.com"));
}

#[test]
fn every_value_is_one_plain_line_of_what_its_field_asks_for() {
    let manifest = ok(manifest());
    let site = |extra: &[(&str, &str)]| {
        let mut given = fields(&[("site", "https://wp.example.com")]);
        given.extend(extra.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        given
    };
    // #11767: every ASCII control character, `\r` and `\n` included.
    for bad in ["bob\r\nX-Evil: 1", "bob\n", "bob\r", "bo\tb", "bob\u{7f}", "bob\0", "\u{1b}[31m", "bob\u{85}x", "bob\u{2028}x", "bob\u{2029}x"] {
        refused(manifest.check_profile_fields(Some("site"), &site(&[("username", bad)])), "control character");
    }
    refused(manifest.check_profile_fields(Some("site"), &site(&[("region", "mars")])), "not one of its options");
    for port in ["0", "65536", "abc", "-1", ""] {
        refused(manifest.check_profile_fields(Some("site"), &site(&[("server_port", port)])), "1 to 65535");
    }
    assert_eq!(manifest.check_profile_fields(Some("site"), &site(&[("server_port", "65535")])), Ok(()));
    // A `url` field may name a server on the member's own network or
    // tailnet (A3b-2 Review 1 P2-6), never a user, a bad port or a line
    // break; pill itself is sent only to a public one.
    for url in ["https://10.0.0.8", "https://100.64.1.2:8200", "https://vault.local/v1", "https://bao.internal", "https://[fd00::1]:8443/x", "https://wp.example.com"] {
        assert_eq!(manifest.check_profile_fields(Some("site"), &fields(&[("site", url)])), Ok(()), "{url}");
        assert_eq!(check_url_field("site", url), Ok(()), "{url}");
    }
    for url in ["http://wp.example.com", "https://bob@wp.example.com", "https://", "https://:443/x", "https://host:0/", "https://host:99999/", "https://ho st/", "https://host\\x/", "https://host/\u{2028}", "https://[not-v6]/", "ftp://host/"] {
        assert!(manifest.check_profile_fields(Some("site"), &fields(&[("site", url)])).is_err(), "{url}");
    }
    for url in ["https://10.0.0.8/x", "https://100.64.1.2/x", "https://vault.local/x", "https://bao.internal/x", "https://router.home.arpa/x", "https://intranet/x", "https://wp.example.com./x"] {
        assert!(check_runtime_public_https("auth.oauth.token_url", url).is_err(), "pill is never sent to {url}");
    }
    // A pattern matches the whole value, never a part of it.
    refused(manifest.check_profile_fields(Some("site"), &site(&[("username", "Bob")])), "form it asks for");
    refused(manifest.check_profile_fields(Some("site"), &site(&[("username", "bob; rm")])), "form it asks for");
    refused(manifest.check_profile_fields(Some("site"), &site(&[("server", "mail.example.com/x")])), "host name");
    // A host may say its port (Confluence's `host:8443`).
    assert_eq!(manifest.check_profile_fields(Some("site"), &site(&[("server", "mail.example.com:8443")])), Ok(()));
    refused(manifest.check_profile_fields(Some("site"), &site(&[("server", "mail.example.com:0")])), "1 to 65535");
    refused(manifest.check_profile_fields(Some("site"), &site(&[("server", "mail.example.com:x")])), "1 to 65535");
    refused(manifest.check_profile_fields(Some("site"), &site(&[("nickname", "x")])), "not a field");
    refused(manifest.check_profile_fields(Some("site"), &site(&[("api_key", "sk_live_123456")])), "secret");
    refused(manifest.check_profile_fields(Some("nope"), &BTreeMap::new()), "not one of this integration's ways in");
    refused(manifest.check_profile_fields(None, &BTreeMap::new()), "name the way in");
    // `required` holds when a profile is made; a profile kept from before
    // its fields were asked for still runs.
    refused(manifest.check_profile_fields(Some("site"), &BTreeMap::new()), "required");
    assert_eq!(manifest.check_given_fields(Some("site"), &BTreeMap::new()), Ok(()));
}

#[test]
fn oauth_addresses_are_checked_again_once_filled() {
    let manifest = ok(manifest());
    let urls = manifest.oauth_urls(Some("site"), &fields(&[("site", "https://wp.example.com/"), ("region", "eu")])).unwrap();
    assert_eq!(urls["token_url"], "https://eu.api.example.com/oauth/token");
    assert_eq!(urls["authorize_url"], "https://wp.example.com/authorize");
    // A value never adds a path, a query, a fragment or a user.
    for site in ["https://wp.example.com/x?redirect=evil", "https://wp.example.com#frag", "https://wp.example.com:8443"] {
        let why = manifest.oauth_urls(Some("site"), &fields(&[("site", site)])).expect_err(site);
        assert!(why.contains("plain name"), "{site}: {why}");
    }
    assert!(manifest.oauth_urls(Some("local"), &BTreeMap::new()).unwrap().is_empty(), "a way with no OAuth has no addresses");
    for url in ["https://a@b.example.com/x", "https://localhost/x", "https://10.1.2.3/x", "https://[fd00::1]/x", "https://[::ffff:127.0.0.1]/x", "https://x.internal/x", "https://ex.com/a b", "https://ex.com/\u{0}"] {
        assert!(check_runtime_public_https("auth.oauth.token_url", url).is_err(), "{url}");
    }
    assert_eq!(check_runtime_public_https("auth.oauth.token_url", "https://login.example.com/oauth2/v2.0/token"), Ok(()));
    // `revoke_url` is a template address like the others.
    let mut revoking = self::manifest();
    set(&mut revoking["auth"]["providers"][0], &["oauth", "revoke_url"], json!("https://{region.api}/oauth/revoke"));
    let revoking = ok(revoking);
    assert_eq!(revoking.oauth_urls(Some("site"), &fields(&[("site", "https://wp.example.com"), ("region", "us")])).unwrap()["revoke_url"], "https://api.example.com/oauth/revoke");
}

#[test]
fn seed_files_are_the_profiles_own_and_never_hold_a_secret() {
    let mut seeded = manifest();
    set(
        &mut seeded,
        &["profiles", "seed_files"],
        json!([
            { "path": "config/configstore/cli-m365-config.json", "content": "{\"disableTelemetry\":true}", "overwrite": true },
            { "path": "config/shopify/config.json", "content": "{\"autoUpgradeEnabled\":false}" },
            { "path": "config/ex/config.toml", "mode": "template", "content": "site = \"{{ field.site }}\"\nregion = \"{{field.region}}\"\ncache = \"{{cache_dir}}/ex\"\nprofile = \"{{profile}}\"\n" },
            { "path": "config/raw.txt", "content": "{{field.site}} {profile_dir}" }
        ]),
    );
    let manifest = ok(seeded.clone());
    let rendered = manifest.render_seed_files(Some("site"), &fields(&[("site", "https://wp.example.com"), ("region", "eu")]), "work").unwrap();
    assert_eq!((rendered[0].path.as_str(), rendered[0].content.as_str(), rendered[0].overwrite), ("config/configstore/cli-m365-config.json", "{\"disableTelemetry\":true}", true));
    assert_eq!(rendered[1].content, "{\"autoUpgradeEnabled\":false}");
    assert!(!rendered[1].overwrite, "written once, then the tool's");
    // A template's pieces, each filled once; its folders left for the
    // hosting machine to name.
    assert_eq!(
        rendered[2].parts,
        vec![
            SeedPart::Text("site = \"".into()),
            SeedPart::Text("https://wp.example.com".into()),
            SeedPart::Text("\"\nregion = \"".into()),
            SeedPart::Text("eu".into()),
            SeedPart::Text("\"\ncache = \"".into()),
            SeedPart::Dir("cache".into()),
            SeedPart::Text("/ex\"\nprofile = \"".into()),
            SeedPart::Text("work".into()),
            SeedPart::Text("\"\n".into()),
        ]
    );
    assert_eq!(rendered[2].render("/p").unwrap(), "site = \"https://wp.example.com\"\nregion = \"eu\"\ncache = \"/p/cache/ex\"\nprofile = \"work\"\n");
    // Pill's own secret helper is the hosting machine's to name too, escaped
    // as a quoted string holds it, and never written where there is none.
    let mut helped = seeded.clone();
    helped["runtime"]["exec_helpers"] = json!(["pill-printenv"]);
    helped["profiles"]["seed_files"] = json!([{ "path": "config/ex/config.toml", "mode": "template", "content": "command = [\"{{ secret_env_helper }}\", \"EX_TOKEN\"]\n" }, { "path": "config/raw.txt", "content": "{{secret_env_helper}}" }]);
    let helped = ok(helped).render_seed_files(Some("site"), &fields(&[("site", "https://wp.example.com"), ("region", "eu")]), "work").unwrap();
    assert_eq!(helped[0].parts, [SeedPart::Text("command = [\"".into()), SeedPart::SecretEnvHelper, SeedPart::Text("\", \"EX_TOKEN\"]\n".into())]);
    assert_eq!(helped[0].render_with("/p", Some("/a \"b\"/pill-printenv")).unwrap(), "command = [\"/a \\\"b\\\"/pill-printenv\", \"EX_TOKEN\"]\n");
    assert!(helped[0].render("/p").is_err());
    assert_eq!(helped[1].render("/p").unwrap(), "{{secret_env_helper}}", "a static file as it is");
    // A static file is written as it is: nothing in it read (A3b-2 Minor 7).
    assert_eq!((rendered[3].content.as_str(), rendered[3].parts.is_empty()), ("{{field.site}} {profile_dir}", true));
    // A value holding braces is never read again.
    let braces = manifest.render_seed_files(Some("site"), &fields(&[("site", "https://{cache_dir}.example.com"), ("region", "eu")]), "work");
    assert!(braces.is_err() || braces.unwrap()[2].render("/p").unwrap().contains("{cache_dir}"));

    let with = |seeds: Value| {
        let mut m = self::manifest();
        set(&mut m, &["profiles", "seed_files"], seeds);
        m
    };
    for (seeds, words) in [
        (json!([{ "path": "c.toml", "mode": "template", "content": "key = {{field.api_key}}" }]), "names a secret"),
        (json!([{ "path": "c.toml", "mode": "template", "content": "key = {{EX_KEY}}" }]), "names a secret"),
        (json!([{ "path": "c.toml", "mode": "template", "content": "key = {{api_key}}" }]), "names a secret"),
        (json!([{ "path": "c.toml", "mode": "template", "content": "key = {{home}}" }]), "is not a placeholder"),
        (json!([{ "path": "c.toml", "mode": "template", "content": "key = {{field.nope}}" }]), "names no field"),
        (json!([{ "path": "c.toml", "mode": "template", "content": "key = {{preset.nope}}" }]), "names no preset"),
        (json!([{ "path": "../c.toml", "content": "x" }]), "plain path"),
        (json!([{ "path": "/etc/c.toml", "content": "x" }]), "plain path"),
        (json!([{ "path": "a/./c.toml", "content": "x" }]), "plain path"),
        (json!([{ "path": "secrets.json", "content": "{}" }]), "profile's own"),
        (json!([{ "path": "config", "content": "x" }]), "profile's own"),
        (json!([{ "path": "a/c.toml", "content": "x" }, { "path": "A/C.toml", "content": "y" }]), "named twice"),
        (json!([{ "path": "a", "content": "x" }, { "path": "a/c.toml", "content": "y" }]), "named twice"),
        (json!([{ "path": "c.toml", "content": "a\u{0}b" }]), "NUL"),
        (json!([{ "path": "c.toml", "mode": "template", "content": "site = {{field.site" }]), "not closed"),
    ] {
        says(&wrong(with(seeds.clone())), words);
    }
    // A static file says what it says: no placeholder is read.
    ok(with(json!([{ "path": "c.json", "content": "{\"x\":\"{{field.api_key}}\"}" }])));
    // A value with a control character is never written into a file.
    let template = parse(with(json!([{ "path": "c.toml", "mode": "template", "content": "user = {{field.username}}" }])));
    assert!(template.render_seed_files(Some("site"), &fields(&[("site", "https://wp.example.com"), ("username", "bob\nadmin = true")]), "work").is_err());
    assert!(template.render_seed_files(Some("site"), &fields(&[("site", "https://wp.example.com"), ("username", "bob\u{2028}admin")]), "work").is_err());
}

/// `profiles.seed_files[].providers` and `env`: a file for some ways in
/// alone, and a variable pointed at it on the runs it is written for.
#[test]
fn a_seed_file_may_be_for_some_ways_in_and_pointed_at_by_a_variable() {
    let with = |seeds: Value| {
        let mut m = manifest();
        set(&mut m, &["profiles", "seed_files"], seeds);
        m
    };
    let two = with(json!([
        { "path": "config/ex/config", "providers": ["site"], "env": "EX_CONFIG", "mode": "template", "overwrite": true, "content": "site = {{field.site}}" },
        { "path": "config/ex/config", "providers": ["local"], "env": "EX_CONFIG", "mode": "template", "content": "server = {{preset.server}}" },
        { "path": "config/ex/shared", "env": "EX_SHARED", "content": "x" }
    ]));
    let manifest = ok(two.clone());
    let given = fields(&[("site", "https://wp.example.com")]);
    let paths = |provider: Option<&str>, given: &BTreeMap<String, String>| manifest.render_seed_files(provider, given, "work").unwrap().iter().map(|seed| (seed.path.clone(), seed.render("/p").unwrap(), seed.overwrite)).collect::<Vec<_>>();
    let shared = ("config/ex/shared".to_owned(), "x".to_owned(), false);
    assert_eq!(paths(Some("site"), &given), vec![("config/ex/config".to_owned(), "site = https://wp.example.com".to_owned(), true), shared.clone()]);
    assert_eq!(paths(Some("local"), &BTreeMap::new()), vec![("config/ex/config".to_owned(), "server = local.example.com".to_owned(), false), shared.clone()]);
    // No way chosen, or one not known: only what every way gets.
    for provider in [None, Some("nope"), Some("")] {
        assert_eq!(paths(provider, &BTreeMap::new()), vec![shared.clone()], "{provider:?}");
        assert_eq!(manifest.seed_file_envs(provider), fields(&[("EX_SHARED", "config/ex/shared")]), "{provider:?}");
    }
    for provider in ["site", "local"] {
        assert_eq!(manifest.seed_file_envs(Some(provider)), fields(&[("EX_CONFIG", "config/ex/config"), ("EX_SHARED", "config/ex/shared")]), "{provider}");
    }
    // The runner knows no way in: each variable names its one path.
    let root = Path::new("/srv/pill/profiles");
    let work = ProfileId::parse("work").unwrap();
    let resolved = resolve_profile_env(&manifest, root, &work, &BTreeMap::new()).unwrap();
    assert_eq!(resolved.env["EX_CONFIG"], "/srv/pill/profiles/dev.example.site/work/config/ex/config");
    assert_eq!(resolved.env["EX_SHARED"], "/srv/pill/profiles/dev.example.site/work/config/ex/shared");
    // No secret, override or field takes it over.
    assert!(manifest.reserved_envs().contains("EX_CONFIG") && manifest.reserved_envs().contains("EX_SHARED"));
    assert!(resolve_profile_env(&manifest, root, &work, &fields(&[("EX_CONFIG", "/tmp/evil")])).is_err());
    let mut over = two.clone();
    set(&mut over, &["runtime", "env_overrides"], json!({ "EX_CONFIG": "1" }));
    says(&wrong(over.clone()), "env_overrides EX_CONFIG is a profile or secret variable");
    says(&wrong(over.clone()), "or an override");
    assert!(resolve_profile_env(&parse(over), root, &work, &BTreeMap::new()).is_err());
    let mut field = two.clone();
    field["auth"]["providers"][0]["fields"][1]["env"] = json!("EX_CONFIG");
    says(&wrong(field.clone()), "env EX_CONFIG is already");
    let named = fields(&[("site", "https://wp.example.com"), ("username", "bob")]);
    assert!(parse(field).profile_field_envs(Some("site"), &named).is_err(), "a field never takes a seed file's variable");
    // Two paths for one variable: refused by the runner too, unchecked.
    let mut split = two;
    split["profiles"]["seed_files"][1]["path"] = json!("config/ex/other");
    assert!(resolve_profile_env(&parse(split), root, &work, &BTreeMap::new()).is_err());

    // Left out, neither key is written back: a manifest from before reads
    // and writes as it did.
    let plain = ok(with(json!([{ "path": "a/b", "content": "x" }])));
    assert_eq!(serde_json::to_value(&plain.profile_spec().seed_files).unwrap(), json!([{ "path": "a/b", "content": "x" }]));
    assert!(plain.seed_file_envs(Some("site")).is_empty());

    let seed = |path: &str, providers: Value, env: &str| json!({ "path": path, "content": "x", "providers": providers, "env": env });
    let scoped = |path: &str, providers: Value| json!({ "path": path, "content": "x", "providers": providers });
    for (seeds, words) in [
        (json!([scoped("a", json!(["nope"]))]), "not one of auth.providers"),
        (json!([scoped("a", json!(["site", "site"]))]), "twice"),
        // One path for two files a profile could both get.
        (json!([scoped("a", json!(["site"])), scoped("a", json!(["local", "site"]))]), "named twice"),
        (json!([scoped("a", json!(["site"])), scoped("A", json!(["site"]))]), "named twice"),
        (json!([scoped("a", json!(["site"])), scoped("a", json!([]))]), "named twice"),
        (json!([scoped("a", json!([])), scoped("a", json!(["site"]))]), "named twice"),
        // A folder is never a file's, whichever ways each is for.
        (json!([scoped("a", json!(["site"])), scoped("a/b", json!(["local"]))]), "folder of another"),
        (json!([scoped("a/b", json!(["site"])), scoped("A", json!(["local"]))]), "folder of another"),
        // Its variable: no one else's, one path.
        (json!([seed("a", json!([]), "PATH")]), "changes what runs"),
        (json!([seed("a", json!([]), "XDG_CONFIG_HOME")]), "changes what runs"),
        (json!([seed("a", json!([]), "lower")]), "not an environment variable name"),
        (json!([seed("a", json!([]), "EX_KEY")]), "is already"),
        (json!([seed("a", json!([]), "EX_SITE")]), "is already"),
        (json!([seed("a", json!([]), "EX_PORT")]), "is already"),
        (json!([seed("a", json!(["site"]), "EX_A"), seed("b", json!(["local"]), "EX_A")]), "another seed file's too"),
        (json!([seed("a", json!(["site"]), "EX_A"), seed("A", json!(["local"]), "EX_A")]), "another seed file's too"),
        (json!([seed("a", json!([]), "EX_A"), seed("b", json!([]), "EX_A")]), "another seed file's too"),
        // A template names the values of its own ways alone.
        (json!([{ "path": "a", "mode": "template", "providers": ["local"], "content": "{{field.site}}" }]), "names no field this integration has in the ways it is for"),
        (json!([{ "path": "a", "mode": "template", "providers": ["site"], "content": "{{preset.server}}" }]), "names no preset"),
        // And no way's secret, its own or another's.
        (json!([{ "path": "a", "mode": "template", "providers": ["local"], "content": "{{field.api_key}}" }]), "names a secret"),
        (json!([{ "path": "a", "mode": "template", "providers": ["local"], "content": "{{EX_KEY}}" }]), "names a secret"),
    ] {
        says(&wrong(with(seeds.clone())), words);
    }
    let folders = |key: &str| {
        let mut m = with(json!([seed("a", json!([]), "EX_A")]));
        set(&mut m, &["profiles", key], json!({ "EX_A": "b/c" }));
        m
    };
    says(&wrong(folders("extra_dir_envs")), "env EX_A is already");
    says(&wrong(folders("file_envs")), "env EX_A is already");
    let mut own = with(json!([seed("a", json!([]), "EX_DIR")]));
    set(&mut own, &["profiles", "config_dir_env"], json!("EX_DIR"));
    says(&wrong(own), "env EX_DIR is already");
    // An integration of one way in has none to name.
    let mut lone = with(json!([scoped("a", json!(["site"]))]));
    lone["auth"] = json!({ "flow": "none" });
    says(&wrong(lone), "not one of auth.providers");
}

/// The two things a template does beyond filling a value in: a block kept
/// only where a field has one, and `|trim_end_slash`.
#[test]
fn a_seed_template_keeps_a_block_only_where_its_field_has_a_value_and_trims_a_slash() {
    let with = |content: &str| {
        let mut m = manifest();
        set(&mut m, &["profiles", "seed_files"], json!([{ "path": "c.ini", "mode": "template", "content": content }]));
        m
    };
    let render = |content: &str, given: &[(&str, &str)]| {
        let mut all = fields(&[("site", "https://wp.example.com")]);
        all.extend(fields(given));
        ok(with(content)).render_seed_files(Some("site"), &all, "work").map(|seeds| seeds[0].render("/p").unwrap())
    };

    let block = "a\n{{#if field.username}}user={{field.username}} in {{data_dir}}\n{{/if}}b\n";
    assert_eq!(render(block, &[("username", "bob")]).unwrap(), "a\nuser=bob in /p/data\nb\n");
    for blank in [&[][..], &[("username", "")], &[("username", "   ")]] {
        assert_eq!(render(block, blank).unwrap(), "a\nb\n", "{blank:?}");
    }
    assert_eq!(render("{{ #if field.username }}x{{ /if }}", &[("username", "bob")]).unwrap(), "x", "spaces inside the braces");
    assert_eq!(render("{{#if field.username}}{{/if}}", &[]).unwrap(), "", "an empty file, not the template");
    assert_eq!(render("{{#if field.username}}1{{/if}}{{#if field.server}}2{{/if}}", &[("server", "mail.example.com")]).unwrap(), "2", "one after another");
    // What the profile's values are, not only what was typed: a default.
    assert_eq!(render("{{#if field.region}}{{field.region}}{{/if}}", &[]).unwrap(), "us");
    // One pass: a value that reads like a block or a placeholder is text.
    for text in ["{{/if}}", "{{#if field.site}}", "{{field.site}}", "{data_dir}", "{profile_dir}"] {
        assert_eq!(render("[{{#if field.username}}{{field.username}}{{/if}}]", &[("username", text)]).unwrap(), format!("[{text}]"));
    }

    let dav = "url = {{field.site|trim_end_slash}}/dav/";
    for (site, url) in [
        ("https://wp.example.com", "url = https://wp.example.com/dav/"),
        ("https://wp.example.com/", "url = https://wp.example.com/dav/"),
        ("https://wp.example.com/sub//", "url = https://wp.example.com/sub/dav/"),
    ] {
        assert_eq!(render(dav, &[("site", site)]).unwrap(), url, "{site}");
        assert_eq!(render("{{ field.site | trim_end_slash }}/dav/", &[("site", site)]).unwrap(), url.trim_start_matches("url = "));
        assert_eq!(render("{{field.site}}", &[("site", site)]).unwrap(), site, "as it is without the modifier");
    }
    assert_eq!(render("[{{field.username|trim_end_slash}}]", &[]).unwrap(), "[]");

    // A preset takes it too, and a preset named only that way is one its
    // way may fix.
    let mut preset = with("{{preset.base|trim_end_slash}}/x");
    preset["auth"]["providers"][1]["preset"]["base"] = json!("https://local.example.com/");
    let manifest = ok(preset.clone());
    assert!(manifest.seed_template_presets().contains("base"));
    assert_eq!(manifest.render_seed_files(Some("local"), &BTreeMap::new(), "work").unwrap()[0].render("/p").unwrap(), "https://local.example.com/x");
    // Named only by a file for another way, it fixes nothing.
    let mut elsewhere = preset;
    elsewhere["auth"]["providers"][0]["preset"] = json!({ "base": "https://site.example.com" });
    elsewhere["profiles"]["seed_files"][0]["providers"] = json!(["local"]);
    says(&wrong(elsewhere), "fixes base, which no other way in asks for");

    for (content, words) in [
        ("{{#if field.api_key}}x{{/if}}", "names a secret"),
        ("{{#if EX_KEY}}x{{/if}}", "names a secret"),
        ("{{#if field.username}}{{field.api_key}}{{/if}}", "names a secret"),
        ("{{field.api_key|trim_end_slash}}", "names a secret"),
        ("{{#if field.nope}}x{{/if}}", "names no field"),
        ("{{#if preset.server}}x{{/if}}", "tests no field"),
        ("{{#if data_dir}}x{{/if}}", "is not a placeholder"),
        ("{{#if}}x{{/if}}", "is not a placeholder"),
        ("{{#unless field.username}}x{{/if}}", "is not a placeholder"),
        ("{{#if field.username}}{{#if field.site}}x{{/if}}{{/if}}", "do not nest"),
        ("{{#if field.username}}x", "is not closed with {{/if}}"),
        ("{{#if field.username}}x{{/if}}{{/if}}", "closes no {{#if"),
        ("x{{/if}}", "closes no {{#if"),
        ("{{#if field.username}}x{{else}}y{{/if}}", "is not a placeholder"),
        ("{{field.site|upper}}", "modifier"),
        ("{{field.site|}}", "modifier"),
        ("{{field.site|trim_end_slash|trim_end_slash}}", "modifier"),
        ("{{#if field.site|trim_end_slash}}x{{/if}}", "names no field"),
        ("{{data_dir|trim_end_slash}}", "is not a placeholder"),
    ] {
        says(&wrong(with(content)), words);
    }

    // The renderer itself refuses a value that is not one plain line,
    // whatever was kept, in a block and trimmed alike.
    for bad in ["bob\nx = 1", "bob\r", "bo\tb", "bob\0", "\u{1b}[31m", "bob\u{7f}", "bob\u{85}x", "bob\u{2028}x", "bob\u{2029}x"] {
        for content in ["{{field.username}}", "{{field.username|trim_end_slash}}", "{{#if field.username}}{{field.username}}{{/if}}"] {
            let why = render(content, &[("username", bad)]).unwrap_err();
            assert!(why.contains("control character") && !why.contains("bob"), "{content} {bad:?}: {why}");
        }
    }
}

/// A template quotes nothing: every field it writes is a select, a port or
/// held to a pattern; and one for several ways names what each gives.
#[test]
fn a_seed_template_writes_only_values_held_to_a_form_that_every_way_gives() {
    let with = |seeds: Value, change: &dyn Fn(&mut Value)| {
        let mut m = manifest();
        set(&mut m, &["profiles", "seed_files"], seeds);
        change(&mut m);
        m
    };
    let seed = |content: &str| json!([{ "path": "c.ini", "mode": "template", "content": content }]);
    let as_is = |_: &mut Value| {};
    // A pattern, a select and a port.
    ok(with(seed("{{field.username}} {{field.region}} {{field.server_port}}"), &as_is));
    // A host with no pattern: refused as a value, in a block and trimmed too.
    for content in ["{{field.server}}", "{{field.server|trim_end_slash}}", "{{#if field.username}}{{field.server}}{{/if}}"] {
        says(&wrong(with(seed(content), &as_is)), "{{field.server}} is free text with no pattern");
    }
    // Only tested, never written: nothing of it reaches the file.
    ok(with(seed("{{#if field.server}}server = yes{{/if}}"), &as_is));
    let server = |m: &mut Value, pattern: Value| m["auth"]["providers"][0]["fields"][3]["pattern"] = pattern;
    ok(with(seed("{{field.server}}"), &|m| server(m, json!("[a-z0-9.-]+"))));
    says(&wrong(with(seed("{{field.server}}"), &|m| server(m, json!("")))), "no pattern");
    // A static file writes no value.
    ok(with(json!([{ "path": "c.ini", "content": "{{field.server}}" }]), &as_is));

    // For both ways: the server is a field of one and the other's preset, so
    // each gives it; the site is one way's alone.
    let both = |content: &str| json!([{ "path": "c.ini", "mode": "template", "providers": ["site", "local"], "content": content }]);
    let held = |m: &mut Value| server(m, json!("[a-z0-9.-]+"));
    let manifest = ok(with(both("server = {{field.server}}"), &held));
    let render = |way: &str, given: &[(&str, &str)]| manifest.render_seed_files(Some(way), &fields(given), "work").unwrap()[0].render("/p").unwrap();
    assert_eq!(render("local", &[]), "server = local.example.com");
    assert_eq!(render("site", &[("site", "https://wp.example.com"), ("server", "mail.example.com")]), "server = mail.example.com");
    for content in ["{{field.site}}", "{{#if field.site}}x{{/if}}"] {
        says(&wrong(with(both(content), &held)), "is not given by every way in it is for (site, local)");
    }

    // What a profile's files were written from, by its way.
    let manifest = ok(with(
        json!([
            { "path": "a", "mode": "template", "providers": ["site"], "content": "{{#if field.region}}{{field.site}}{{/if}}{{field.username}}" },
            { "path": "b", "mode": "template", "providers": ["local"], "content": "{{preset.server}}" },
            { "path": "c", "content": "{{field.region}}" }
        ]),
        &as_is,
    ));
    assert_eq!(manifest.seed_template_fields(Some("site")).into_iter().collect::<Vec<_>>(), ["site", "username"]);
    assert!(manifest.seed_template_fields(Some("local")).is_empty() && manifest.seed_template_fields(None).is_empty());
}

#[test]
fn extra_folders_are_the_profiles_own_and_named_by_variables_no_one_else_owns() {
    let mut extra = manifest();
    set(&mut extra, &["profiles", "extra_dir_envs"], json!({ "EDGAR_CACHE_DIR": "cache/edgar", "EX_STATE": "state/ex" }));
    let manifest = ok(extra);
    assert!(manifest.reserved_envs().contains("EDGAR_CACHE_DIR"), "no override may name it");
    let with = |dirs: Value| {
        let mut m = self::manifest();
        set(&mut m, &["profiles", "extra_dir_envs"], dirs);
        m
    };
    for (dirs, words) in [
        (json!({ "PATH": "bin" }), "changes what runs"),
        (json!({ "HOME": "home2" }), "changes what runs"),
        (json!({ "TMPDIR": "t" }), "changes what runs"),
        (json!({ "XDG_CACHE_HOME": "c" }), "changes what runs"),
        (json!({ "DO_NOT_TRACK": "c" }), "changes what runs"),
        (json!({ "lower": "c" }), "not an environment variable name"),
        (json!({ "EX_KEY": "c" }), "already a profile, secret or input variable"),
        (json!({ "EX_SITE": "c" }), "already a profile, secret or input variable"),
        (json!({ "EX_A": "../c" }), "plain path"),
        (json!({ "EX_A": "/tmp/c" }), "plain path"),
        (json!({ "EX_A": "c/.." }), "plain path"),
        (json!({ "EX_A": "c", "EX_B": "C" }), "another variable's folder"),
    ] {
        says(&wrong(with(dirs.clone())), words);
    }
    for path in ["cache/edgar", ".edgar", "a.b/c-d_e"] {
        assert_eq!(profile_relative_path(path), Ok(()), "{path}");
    }
    for path in ["", ".", "..", "...", "a//b", "a/", "/a", "~/a", "a\\b", "a b", "a/../b"] {
        assert!(profile_relative_path(path).is_err(), "{path:?}");
    }
}

#[test]
fn a_profiles_run_keeps_git_its_extra_folders_and_an_equal_telemetry_switch() {
    let mut extra = manifest();
    set(&mut extra, &["profiles", "extra_dir_envs"], json!({ "EDGAR_CACHE_DIR": "cache/edgar" }));
    set(&mut extra, &["runtime", "env_overrides"], json!({ "DISABLE_TELEMETRY": "true", "EX_NO_UPDATE": "1" }));
    let manifest = ok(extra);
    let root = Path::new("/srv/pill/profiles");
    let resolved = resolve_profile_env(&manifest, root, &ProfileId::parse("work").unwrap(), &BTreeMap::new()).unwrap();
    let profile = root.join("dev.example.site").join("work");
    assert_eq!(resolved.env.get("GIT_CONFIG_GLOBAL").map(String::as_str), Some(profile.join("config/gitconfig").to_str().unwrap()));
    assert_eq!(resolved.env.get("EDGAR_CACHE_DIR").map(String::as_str), Some(profile.join("cache/edgar").to_str().unwrap()));
    assert!(resolved.dirs.contains(&profile.join("cache")) && resolved.dirs.contains(&profile.join("cache/edgar")), "made with its parents: {:?}", resolved.dirs);
    assert_eq!(resolved.env.get("DISABLE_TELEMETRY").map(String::as_str), Some("true"), "an equal switch is kept as said");
    assert_eq!(resolved.env.get("DO_NOT_TRACK").map(String::as_str), Some("1"));
    assert!(!resolved.env.contains_key("HOME"), "HOME is never set by the runner");

    // `true` is as sure as `1`; anything weaker is refused.
    assert_eq!(check_env_override("DISABLE_TELEMETRY", "true"), Ok(()));
    assert_eq!(check_env_override("DO_NOT_TRACK", "1"), Ok(()));
    for weaker in ["0", "false", "", "off", "no", "TRUE", "yes"] {
        assert!(check_env_override("DISABLE_TELEMETRY", weaker).is_err(), "{weaker:?}");
    }
    // A manifest may never name Git's config itself.
    says(&wrong(manifest_value_with_override("GIT_CONFIG_GLOBAL", "1")), "GIT_CONFIG_GLOBAL");
}

fn manifest_value_with_override(name: &str, value: &str) -> Value {
    let mut m = manifest();
    set(&mut m, &["runtime", "env_overrides"], json!({ name: value }));
    m
}

/// `#12289`: the owner's own setup lists may run what agents are blocked
/// from (Microsoft 365 blocks `login` for agents and signs its owner in
/// with `login --authType deviceCode`); a trigger, an agent's own run, may
/// not.
#[test]
fn the_owners_setup_lists_may_run_what_agents_are_blocked_from() {
    let mut m365 = manifest();
    set(&mut m365["auth"]["providers"][0], &["login_args"], json!(["login", "--authType", "deviceCode", "--output", "json"]));
    set(&mut m365["auth"]["providers"][0], &["test_args"], json!(["server", "status", "--exec", "x"]));
    set(&mut m365["auth"]["providers"][0], &["test_cleanup_args"], json!(["login", "--logout"]));
    ok(m365.clone());
    set(&mut m365, &["triggers"], json!([{ "id": "posts.new", "name": "New post", "kind": "poll", "command_args": ["login", "--after={cursor}"], "poll_interval_secs": 30, "cursor_field": "id" }]));
    says(&wrong(m365), "command_args run a blocked subcommand");
}

fn your_browser_text() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/your-browser/pill-plugin.json")).unwrap()
}

/// Pillar 5 (`#11838`, `#12091`): Your Browser binds each profile's own
/// browser to `session start`, keeps callers from choosing one, and tests
/// one browser at a time; its manifest passes the checks a built-in does.
#[test]
fn your_browser_binds_each_profiles_own_browser_and_keeps_callers_from_another() {
    let browser = IntegrationManifest::from_json(&your_browser_text()).expect("it reads");
    assert_eq!(browser.check(None, true), Ok(()));
    let spec = browser.profile_spec();
    // Every command that picks a browser at `cli-v0.6.0` picks the
    // profile's; those that may name a session instead leave it out then.
    let bound: Vec<(Vec<String>, Option<String>)> = spec.arg_bindings.iter().map(|b| (b.subcommand.clone(), b.unless_flag.clone())).collect();
    let words = |w: &[&str]| w.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        bound,
        vec![
            (words(&["session", "start"]), None),
            (words(&["open"]), Some("--session".to_owned())),
            (words(&["record", "start"]), Some("--session".to_owned())),
            (words(&["recipe", "run"]), Some("--session".to_owned())),
        ]
    );
    assert!(spec.arg_bindings.iter().all(|b| b.flag == "--browser" && b.field == "browser_id"));
    let bindings: Vec<ArgBinding> = spec.arg_bindings.iter().map(|b| ArgBinding { subcommand: b.subcommand.clone(), flag: b.flag.clone(), value: "b-2".into(), unless_flag: b.unless_flag.clone() }).collect();
    for (call, ran) in [
        (words(&["session", "start", "--json"]), words(&["session", "start", "--browser", "b-2", "--json"])),
        (words(&["open", "https://x.example"]), words(&["open", "--browser", "b-2", "https://x.example"])),
        (words(&["open", "--session", "s-1", "https://x.example"]), words(&["open", "--session", "s-1", "https://x.example"])),
        (words(&["record", "start"]), words(&["record", "start", "--browser", "b-2"])),
        (words(&["recipe", "run", "login"]), words(&["recipe", "run", "--browser", "b-2", "login"])),
        (words(&["recipe", "run", "login", "--session=s-1"]), words(&["recipe", "run", "login", "--session=s-1"])),
        (words(&["tab", "list"]), words(&["tab", "list"])),
    ] {
        assert_eq!(bind_args(&bindings, &[], &[], &call).unwrap(), ran, "{call:?}");
    }
    // No call reaches every browser's sessions, nor the stdio MCP server.
    for call in [words(&["session", "list"]), words(&["mcp"]), words(&["--json", "session", "list"])] {
        assert!(pill_plugin::runner::check_blocked_subcommands(&browser, &call).is_err(), "{call:?}");
    }
    assert!(pill_plugin::runner::check_blocked_flags(&browser, &words(&["session", "stop", "--all"])).is_err());
    assert!(pill_plugin::runner::check_blocked_flags(&browser, &words(&["session", "stop", "s-1"])).is_ok());
    assert_eq!(browser.auth.extension_pair.as_ref().unwrap().stop_args, words(&["daemon", "stop"]), "a cancelled setup stops its service");
    assert!(!browser.runtime.tier_subcommands.as_ref().unwrap().read_only.as_ref().unwrap().contains(&words(&["session", "list"])));
    let pair = browser.auth.extension_pair.as_ref().unwrap();
    assert!(pair.smoke_test_args.contains(&"{browser_id}".to_owned()));
    // A caller's own `--browser` is refused, everywhere.
    for call in [&["session", "start", "--browser", "b-2"][..], &["session", "start", "--browser=b-2"], &["tab", "list", "--browser", "b-2"]] {
        let call: Vec<String> = call.iter().map(|w| (*w).to_owned()).collect();
        assert!(pill_plugin::runner::check_blocked_flags(&browser, &call).is_err(), "{call:?}");
    }
    // A profile keeps its paired browser's id, application and name.
    assert_eq!(browser.check_given_fields(None, &fields(&[("browser_id", "b-2"), ("browser_app", "Google Chrome"), ("browser_name", "Chrome 2")])), Ok(()));
    for id in ["--all", "../b", "b 2", ""] {
        assert!(browser.check_given_fields(None, &fields(&[("browser_id", id)])).is_err(), "{id:?}");
    }
    assert!(browser.check_given_fields(None, &fields(&[("browser_app", "Chrome\nX")])).is_err());
    assert!(browser.check_given_fields(None, &fields(&[("nickname", "x")])).is_err(), "nothing else");
}

#[test]
fn a_bound_argument_is_one_callers_are_kept_from_on_a_subcommand_they_may_run() {
    let raw: Value = serde_json::from_str(&your_browser_text()).unwrap();
    let with = |binding: Value, flags: Value| {
        let mut m = raw.clone();
        set(&mut m, &["profiles", "arg_bindings"], json!([binding]));
        set(&mut m, &["runtime", "blocked_flags"], flags);
        parse(m).check(None, true).err().unwrap_or_default()
    };
    let blocked = json!([{ "flag": "--browser" }]);
    says(&with(json!({ "subcommand": ["session", "start"], "flag": "--browser", "field": "browser_id" }), json!([])), "not in runtime.blocked_flags");
    says(&with(json!({ "subcommand": ["session", "start"], "flag": "--browser", "field": "browser_id" }), json!([{ "subcommand": ["tab"], "flag": "--browser" }])), "not in runtime.blocked_flags");
    assert!(with(json!({ "subcommand": ["session", "start"], "flag": "--browser", "field": "browser_id" }), json!([{ "subcommand": ["session"], "flag": "--browser" }])).is_empty(), "blocked under its subcommand is enough");
    says(&with(json!({ "subcommand": ["daemon", "start"], "flag": "--browser", "field": "browser_id" }), blocked.clone()), "subcommand is blocked");
    says(&with(json!({ "subcommand": ["--json"], "flag": "--browser", "field": "browser_id" }), blocked.clone()), "not subcommand words");
    says(&with(json!({ "subcommand": ["session", "start"], "flag": "--browser=", "field": "browser_id" }), blocked.clone()), "is not one flag");
    says(&with(json!({ "subcommand": ["session", "start"], "flag": "--browser", "field": "Browser" }), blocked.clone()), "not snake_case");
    says(&with(json!({ "subcommand": ["open"], "flag": "--browser", "field": "browser_id", "unless_flag": "--session=x" }), blocked.clone()), "unless_flag");
    says(&with(json!({ "subcommand": ["open"], "flag": "--browser", "field": "browser_id", "unless_flag": "--browser" }), blocked.clone()), "its own flag");
    assert!(with(json!({ "subcommand": ["open"], "flag": "--browser", "field": "browser_id", "unless_flag": "--session" }), blocked).is_empty());
}
