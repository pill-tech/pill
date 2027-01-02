//! The built-in catalog: read whole, its hidden and staged entries, and what its read says.

use super::*;

#[test]
fn the_bundled_catalog_reads_by_catalog_id() {
    let catalog = bundled();
    assert!(catalog.len() >= 10, "{} integrations; left out: {:?}", catalog.len(), catalog.skipped());
    let github = catalog.get("github").expect("github");
    assert_eq!(github.manifest.runtime.command(), "gh");
    assert_eq!(catalog_id("dev.pill.github", "x"), "github");
    assert_eq!(catalog_id("com.example.tool", "my-tool"), "my-tool");
}

#[test]
fn a_catalog_answer_is_held_to_the_manifests_levels() {
    // A read-only-only manifest with a read-only list: a legacy standard
    // grant on a profileless use (own: admin) runs only the list.
    let mut raw: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/github/pill-plugin.json")).unwrap()).unwrap();
    raw["id"] = json!("dev.pill.storefront");
    raw["runtime"]["capability_tiers"] = json!(["read_only"]);
    raw["runtime"]["tier_subcommands"] = json!({ "read_only": [["store", "info"]] });
    // This copy tests the levels, not GitHub's contract adapters, whose
    // ops its narrowed levels no longer offer, nor its words for them.
    raw.as_object_mut().unwrap().remove("provides");
    raw.as_object_mut().unwrap().remove("adapters");
    raw["auth"].as_object_mut().unwrap().remove("permissions");
    // Nor its flags held to one level: there is no level above it here.
    raw["runtime"]["blocked_flags"].as_array_mut().unwrap().retain(|flag| flag.get("tier").is_none());
    let entry = checked(raw);
    assert_eq!(entry.offered_tiers(), vec![CapabilityTier::ReadOnly]);
    let run = |granted, own, argv: &[&str]| tier_allows_offered(&entry.tier_rules(), &entry.offered_tiers(), granted, own, &v(argv));
    assert!(run(CapabilityTier::Standard, CapabilityTier::Admin, &["store", "info"]).is_ok());
    assert!(run(CapabilityTier::Standard, CapabilityTier::Admin, &["hydrogen", "init"]).is_err());
    assert!(run(CapabilityTier::Admin, CapabilityTier::Standard, &["hydrogen", "init"]).is_err());
}

/// On a hub that does not offer Telegram's sign-in in the app, its
/// catalog entry is word for word the one from before it (the manifest
/// of `d3c6f14`), but for a hint and the step that gives the session
/// command, both said better since, the list of what it can do, the
/// systems it runs on, and the line about it, which said a send waits for
/// a yes that nothing holds it to; so a screen of any age draws the one way
/// in it knows. Every other entry is left alone, and that sign-in is
/// refused.
#[test]
fn telegram_is_served_as_it_was_while_its_in_app_sign_in_is_hidden() {
    const SAME_APP: &str = " with the same app.";
    let catalog = bundled();
    let telegram = catalog.get("telegram").unwrap();
    // The release each pins is no part of that: the older one is read as if
    // it pinned today's, in its install and in the command its step gives.
    let older = include_str!("../../../../../client/app/test/fixtures/telegram-before-in-app-login.json");
    let pin = |install: &Value| ["version", "git_rev"].map(|key| install[key].as_str().unwrap().to_owned());
    let (was, now) = (pin(&serde_json::from_str::<Value>(older).unwrap()["install"]), pin(&telegram.raw.read()["install"]));
    let mut raw: Value = serde_json::from_str(&older.replace(&was[1], &now[1])).unwrap();
    raw["install"]["version"] = json!(now[0]);
    // Nor is where it runs: Windows is left out since, as its server cannot
    // start while held there.
    assert_eq!(raw["runtime"]["os_support"], json!(["macos", "linux", "windows"]));
    raw["runtime"]["os_support"] = json!(["macos", "linux"]);
    let old = Entry { id: "telegram".into(), manifest: serde_json::from_value(raw.clone()).unwrap(), raw: raw.into(), package_dir: None };
    let mut served = catalog_entry(&before_in_app_login(telegram));
    // What it is installed with since, whichever way it signs in: its
    // server goes through the machine's own proxy with it. Never left
    // out for a pasted session, whose server is held the same.
    assert_eq!(served["install"]["with"], json!(["python-socks==3.2.2"]));
    served["install"].as_object_mut().unwrap().remove("with");
    // The one word of its form said better since.
    let hint = served.pointer_mut("/auth/secrets/1/hint").unwrap();
    *hint = json!(format!("{}.", hint.as_str().unwrap().strip_suffix(SAME_APP).unwrap()));
    // The step that gives the command: its words lead to it, and the
    // command itself, the one the older step had in them, is to copy.
    let old = catalog_entry(&old);
    let older = &old["setup_steps"][1];
    let step = std::mem::replace(&mut served["setup_steps"][1], older.clone());
    // Its triggers came since, and are no way in.
    assert!(served["triggers"].take().as_array().is_some_and(|triggers| !triggers.is_empty()));
    // What each level does, said since: words a screen that knows no such
    // list leaves out, the pasted session's own.
    let says = served["auth"].as_object_mut().unwrap().remove("permissions").unwrap();
    assert_eq!(says, telegram.raw.read()["auth"]["providers"][1]["permissions"]);
    assert!(says["standard"].as_array().is_some_and(|list| !list.is_empty()));
    // What it is about, put right since: a send is not held for a yes.
    let about = std::mem::replace(&mut served["about"], old["about"].clone());
    assert_eq!(about, telegram.raw.read()["about"]);
    assert!(about.as_str().is_some_and(|about| about.ends_with("agents are told to ask first.")), "{about}");
    assert_eq!(served, old);
    let (text, copy) = (step["text"].as_str().unwrap(), step["copy"].as_str().unwrap());
    assert!(text.starts_with("On a Mac") && text.contains("uv and git"), "{text}");
    assert!(copy.contains(TELEGRAM_SESSION_COMMAND) && older["text"].as_str().unwrap().contains(copy), "{copy}");
    for step in served["setup_steps"].as_array().unwrap().iter().chain([&step]) {
        assert!(step["text"].as_str().is_some_and(|text| !text.trim().is_empty()), "{step}");
    }
    // A manifest with the command in a step's words is read the same way;
    // one that gives it nowhere has that step left out, never empty.
    let mut in_words = telegram.clone();
    in_words.raw.edit(|raw| raw["setup_steps"] = json!([{ "text": format!("Then, on a Mac, run {TELEGRAM_SESSION_COMMAND}.") }]));
    assert_eq!(before_in_app_login(&in_words).raw.read()["setup_steps"][1], json!({ "text": format!("On a Mac, run {TELEGRAM_SESSION_COMMAND}.") }));
    in_words.raw.edit(|raw| raw["setup_steps"] = json!([{ "text": "Nothing to run." }]));
    assert_eq!(before_in_app_login(&in_words).raw.read()["setup_steps"].as_array().unwrap().len(), 2);
    assert!(served["auth"].get("providers").is_none() && served["auth"].get("legacy_provider").is_none());
    // The manifest it is made from keeps both ways, and a profile of
    // either still runs.
    assert_eq!(catalog_entry(telegram)["auth"]["providers"].as_array().unwrap().len(), 2);
    assert_eq!(before_in_app_login(telegram).manifest, telegram.manifest);
    for entry in catalog.iter().filter(|entry| entry.id != "telegram") {
        assert!(matches!(before_in_app_login(entry), std::borrow::Cow::Borrowed(_)), "{}", entry.id);
        assert_eq!(way_offered(false, entry, None), Ok(()), "{}", entry.id);
    }
    assert_eq!(way_offered(false, telegram, Some("telegram_login")), Err(TELEGRAM_LOGIN_NOT_OFFERED.into()));
    for (on, provider) in [(true, Some("telegram_login")), (false, Some("session_string")), (false, None), (true, None)] {
        assert_eq!(way_offered(on, telegram, provider), Ok(()), "{on} {provider:?}");
    }
    // With no way named, a new profile is a pasted session's.
    let fields = BTreeMap::from([("api_id".to_owned(), "12345".to_owned())]);
    assert_eq!(check_profile_values_of(telegram, None, &fields), Ok(()));
    assert_eq!(secret_names(telegram, None).into_keys().collect::<Vec<_>>(), v(&["api_hash", "session_string"]));
}

/// The catalog read gives each integration as Settings draws it: its way
/// in whole, each secret's `key`, and what it runs; never a value.
#[test]
fn the_catalog_read_gives_each_way_in_whole_and_each_secrets_key() {
    let catalog = bundled();
    let aws = catalog_entry(catalog.get("aws").unwrap());
    assert_eq!((aws["id"].as_str(), aws["manifest_id"].as_str(), aws["program"].as_str()), (Some("aws"), Some("dev.pill.aws"), Some("aws")));
    let way = |id: &str| aws["auth"]["providers"].as_array().unwrap().iter().find(|way| way["id"] == id).cloned().unwrap_or_else(|| panic!("the {id} way"));
    let secrets = way("access_key")["secrets"].as_array().unwrap().clone();
    assert!(secrets.iter().any(|secret| secret["key"] == "secret_access_key" && secret["env"] == "AWS_SECRET_ACCESS_KEY"), "{secrets:?}");
    assert_eq!(way("access_key")["fields"][0]["name"], "access_key_id");
    assert_eq!(aws["auth"]["legacy_provider"], "access_key");
    assert_eq!(way("sso")["aws_sso"]["registration_scopes"], json!(["sso:account:access"]));
    assert_eq!(aws["auth"]["providers"][0]["id"], "sso", "listed first, as AWS's note leads with it");
    assert_eq!(aws["runtime"]["proxy_allowed"], true, "opted in by the #18273 re-audit");
    let manifest = &catalog.get("aws").unwrap().manifest;
    assert_eq!(aws["runtime"]["per_machine"], json!(manifest.runtime.per_machine()));
    assert_eq!(aws["runtime"]["proxy_opt_in"], json!(manifest.runtime.proxy_allowed()));
    let proxmox = catalog_entry(catalog.get("proxmox").unwrap());
    assert_eq!(proxmox["setup_label"], "Proxmox API token guide");
    assert!(aws["setup_label"].is_null(), "a page its site says enough of has none");
    let docker = catalog_entry(catalog.get("docker").unwrap());
    assert!(docker["runtime"]["per_machine"].is_boolean() && docker["runtime"]["proxy_opt_in"].is_boolean());
    assert!(aws["install"]["version"].is_string());
    let browser = catalog_entry(catalog.get("your-browser").unwrap());
    assert_eq!(browser["runtime"]["local_host_only"], json!(catalog.get("your-browser").unwrap().machine_local()));
    let notion = catalog_entry(catalog.get("notion").unwrap());
    assert!(notion["official_remote_mcp"].as_str().is_some_and(|url| url.starts_with("https://")), "{notion}");
    let several = catalog.get("google-workspace").unwrap();
    assert!(several.manifest.runtime.remote_mcp_servers.len() > 1, "the premise: one sign-in, several servers");
    let google = catalog_entry(several);
    assert!(google["official_remote_mcp"].is_null(), "no one server's address is the service's: {}", google["official_remote_mcp"]);
    assert_eq!((google["tier"].as_str(), google["runtime"]["mode"].as_str()), (Some("official_remote_mcp"), Some("remote_mcp")), "still said to be hosted");
    let keys: Vec<&str> = aws.as_object().unwrap().keys().map(String::as_str).collect();
    for key in ["id", "manifest_id", "name", "display_name", "summary_line", "category", "subcategory", "aliases", "tags", "about", "instead", "auth", "install", "runtime", "profiles", "triggers", "quick_examples", "official_remote_mcp", "agent_managed_node", "is_builtin", "program", "tier", "license", "upstream_repo", "icon", "setup_url", "setup_label", "setup_note", "setup_steps"] {
        assert!(keys.contains(&key), "{key}");
    }
    assert_eq!(secret_names(catalog.get("aws").unwrap(), None), [("secret_access_key".to_owned(), "AWS_SECRET_ACCESS_KEY".to_owned()), ("session_token".to_owned(), "AWS_SESSION_TOKEN".to_owned())].into());
    assert!(secret_names(catalog.get("docker").unwrap(), None).is_empty());
}

/// A manifest kept as text reads as it was written, whole and field by
/// field, and a change to it is kept; nothing reads the words until asked.
#[test]
fn a_manifest_kept_as_text_reads_as_written() {
    let catalog = Catalog::load_embedded();
    assert!(catalog.words.get().is_none(), "no search yet");
    for built_in in embedded::EMBEDDED_INTEGRATIONS {
        let (folder, text) = (built_in.folder, built_in.text());
        let entry = catalog.get(&catalog_id(&IntegrationManifest::from_json(&text).unwrap().id, folder)).unwrap_or_else(|| panic!("{folder} is carried"));
        let written: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(entry.raw.text(), text, "{}", entry.id);
        assert_eq!(entry.raw.read(), written, "{}", entry.id);
        assert!(format!("{:?}", entry.raw).starts_with("RawManifest(Embedded("), "{}: the program's own bytes", entry.id);
        for key in ["auth", "runtime", "display_name", "category", "no_such_field"] {
            assert_eq!(entry.raw.get(key).as_ref(), written.get(key), "{}: {key}", entry.id);
        }
    }
    assert!(catalog.words("github").is_some() && catalog.words.get().is_some_and(|words| words.len() == catalog.len()));

    let mut raw = RawManifest::new(r#"{ "a\u0062": 1, "ab": { "c": [2] }, "d": null }"#);
    assert_eq!((raw.get("ab"), raw.get("d"), raw.get("e")), (Some(json!({ "c": [2] })), Some(Value::Null), None), "the last of one name, however spelled");
    raw.edit(|raw| raw["ab"]["c"] = json!("x"));
    assert_eq!(raw.read(), json!({ "ab": { "c": "x" }, "d": null }));
    for unread in ["", "[1]", "null", "{"] {
        assert_eq!(RawManifest::new(unread).get("auth"), None, "{unread:?}");
    }
}

/// The catalog the program carries is the one in `plugins/integrations`
/// at its commit, entry for entry, every one of them reading.
#[test]
fn the_embedded_catalog_is_the_bundled_one() {
    let embedded = Catalog::load_embedded();
    assert!(embedded.len() >= 95, "{} integrations; left out: {:?}", embedded.len(), embedded.skipped());
    assert!(embedded.skipped().is_empty(), "left out: {:?}", embedded.skipped());
    assert_eq!(embedded.len(), embedded::EMBEDDED_INTEGRATIONS.len(), "one entry per carried manifest");
    let folders = embedded::EMBEDDED_INTEGRATIONS.iter().map(|built_in| built_in.folder).collect::<Vec<_>>();
    assert!(folders.windows(2).all(|w| w[0] < w[1]), "sorted by folder: {folders:?}");
    let bundled = bundled();
    assert_eq!(bundled.skipped(), embedded.skipped());
    assert_eq!(bundled.iter().map(|e| &e.id).collect::<Vec<_>>(), embedded.iter().map(|e| &e.id).collect::<Vec<_>>());
    for (on_disk, carried) in bundled.iter().zip(embedded.iter()) {
        assert_eq!(on_disk.raw.read(), carried.raw.read(), "{}", on_disk.id);
        assert_eq!(on_disk.manifest, carried.manifest, "{}", on_disk.id);
        assert_eq!(bundled.words(&on_disk.id).map(|w| format!("{w:?}")), embedded.words(&carried.id).map(|w| format!("{w:?}")), "{}", on_disk.id);
    }
}

/// What the build said of each built-in (its id, its days, its text) is what
/// its manifest says, and one read alone is the catalog's own entry.
#[test]
fn what_the_build_says_of_a_built_in_is_its_manifests() {
    let catalog = Catalog::load_embedded();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins").join(FOLDER);
    for built_in in embedded::EMBEDDED_INTEGRATIONS {
        let written = std::fs::read_to_string(root.join(built_in.folder).join(pill_plugin::manifest::FILE)).unwrap();
        assert_eq!(built_in.text(), written, "{}", built_in.folder);
        let (kept, alone) = (catalog.get(built_in.id).unwrap_or_else(|| panic!("{}: another id", built_in.folder)), built_in.entry().unwrap());
        assert_eq!((&alone.id, &alone.manifest, alone.raw.text()), (&kept.id, &kept.manifest, kept.raw.text()));
        // `names_built_in` knows one by either id without its manifest.
        assert_eq!(kept.manifest.id, format!("dev.pill.{}", built_in.id));
        assert!(names_built_in(built_in.id) && names_built_in(&kept.manifest.id), "{}", built_in.id);
        assert_eq!(built_in.derived_max_days, kept.manifest.retention.as_ref().and_then(|policy| policy.derived_max_days), "{}", built_in.id);
    }
    assert!(!names_built_in("com.example.mine") && !names_built_in("dev.pill.") && !names_built_in("dev.pill.no-such"));
    let (bounded, ids) = catalog.bounded();
    assert!(bounded.iter().any(|(entry, days)| entry.id == "google-workspace" && *days == 30), "the premise: one is bounded");
    assert_eq!(ids.len(), catalog.len());
}

/// The built-ins held back: exactly three, sorted, each one carried
/// (so one connected before stays callable), told by its catalog id or its
/// manifest's in any case, and never one whose name only begins alike.
#[test]
fn the_hidden_built_ins_are_three_shipped_ones_known_by_either_id() {
    assert_eq!(HIDDEN_BUILT_IN_INTEGRATIONS.len(), 3);
    assert!(HIDDEN_BUILT_IN_INTEGRATIONS.windows(2).all(|w| w[0] < w[1]), "sorted, each once: {HIDDEN_BUILT_IN_INTEGRATIONS:?}");
    let embedded = Catalog::load_embedded();
    for id in HIDDEN_BUILT_IN_INTEGRATIONS {
        let entry = embedded.get(id).unwrap_or_else(|| panic!("{id} is carried"));
        assert_eq!(entry.manifest.id, format!("dev.pill.{id}"));
        for said in [id.to_string(), entry.manifest.id.clone(), id.to_uppercase(), format!(" DEV.PILL.{id} ")] {
            assert!(is_hidden_built_in(&said), "{said:?}");
        }
    }
    for id in ["cloudflare", "dev.pill.cloudflare", "vdirsyncer", "dev.pill.vdirsyncer", "figma", "dev.pill.figma", "google-analytics", "dev.pill.google-search-console", "figma-code-connect", "dev.pill.stripe-link", "flyctl", "railway", "netlify", "heroku", "dev.pill.planetscale", "datadog", "neon", "stripe", "dev.pill.todoist", "linear", "dev.pill.sentry", "supabase", "jira", "dev.pill.jira", "confluence", "dev.pill.confluence", "github", "com.example.quickbooks", "dev.pill.", ""] {
        assert!(!is_hidden_built_in(id), "{id:?}");
    }
    // A review hub offers the ones it names, and no other.
    assert!(!held_back("dev.pill.quickbooks", "microsoft-sentinel, QuickBooks") && !held_back("microsoft-sentinel", "microsoft-sentinel,quickbooks"));
    assert!(held_back("microsoft-sentinel", "quickbooks") && held_back("quickbooks", "") && held_back("quickbooks", "quick"));
}

/// The hub and the app hold back the same built-ins: each here is in the
/// client's `HIDDEN_CATALOG_IDS`, each staged one in its
/// `STAGED_BUILT_INS` by the same feature, and no other.
#[test]
fn the_hidden_built_ins_are_the_clients() {
    let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/settings/integrations/catalog.ts")).unwrap();
    let quoted = |name: &str, end: &str| -> Vec<String> {
        let list = source.split_once(&format!("export const {name}")).and_then(|(_, rest)| rest.split_once(end)).expect("the client's list").0;
        list.split('"').skip(1).step_by(2).map(str::to_owned).collect()
    };
    assert_eq!(quoted("HIDDEN_CATALOG_IDS", "].flatMap((id) => [id, `dev.pill.${id}`])"), HIDDEN_BUILT_IN_INTEGRATIONS);
    let staged: Vec<&str> = STAGED_BUILT_IN_INTEGRATIONS.iter().flat_map(|(id, feature)| [*id, *feature]).collect();
    assert_eq!(quoted("STAGED_BUILT_INS", "\n];"), staged);
}

/// The staged built-ins: shipped ones, none of them hidden for good, each
/// withheld by either of its ids wherever the hub does not offer its own
/// feature and nowhere else, whatever it says of another's (the hosting
/// CLIs signed in through the browser, `itm_01MAH8HM8XH85AXPADP0ZCZAZW`;
/// Calendar & Contacts); no word of the hub's offers a hidden one.
#[test]
fn the_staged_built_ins_are_offered_only_where_the_hub_says_so() {
    for feature in [DEV_CLIS_SIGN_IN, VDIRSYNCER_SIGN_IN] {
        assert!(pill_proto::features::PRODUCT_FEATURES.iter().any(|part| part.id == feature), "{feature} is a part a hub may offer");
    }
    let by = |feature: &str| -> Vec<&'static str> { STAGED_BUILT_IN_INTEGRATIONS.iter().filter(|(_, own)| *own == feature).map(|(id, _)| *id).collect() };
    assert_eq!(by(DEV_CLIS_SIGN_IN), ["flyctl", "heroku", "netlify", "planetscale", "railway"]);
    assert_eq!(by(VDIRSYNCER_SIGN_IN), ["vdirsyncer"]);
    assert!(STAGED_BUILT_IN_INTEGRATIONS.windows(2).all(|w| w[0].0 < w[1].0), "sorted, each once: {STAGED_BUILT_IN_INTEGRATIONS:?}");
    let embedded = Catalog::load_embedded();
    for (id, own) in STAGED_BUILT_IN_INTEGRATIONS {
        let entry = embedded.get(id).unwrap_or_else(|| panic!("{id} is carried"));
        assert!(!is_hidden_built_in(id), "{id}");
        for said in [id.to_string(), entry.manifest.id.clone(), id.to_uppercase(), format!(" DEV.PILL.{id} ")] {
            assert!(is_withheld_built_in(&said, |_| false) && !is_withheld_built_in(&said, |_| true), "{said:?}");
            assert!(!is_withheld_built_in(&said, |feature| feature == *own), "{said:?}: its own feature alone offers it");
            assert!(is_withheld_built_in(&said, |feature| feature != *own), "{said:?}: every other one does not");
        }
    }
    for id in ["github", "vercel", "fly", "com.example.heroku", "railway-api", "com.example.vdirsyncer", "dev.pill.", ""] {
        assert!(!is_withheld_built_in(id, |_| false), "{id:?}");
    }
    assert!(HIDDEN_BUILT_IN_INTEGRATIONS.iter().all(|id| is_withheld_built_in(id, |_| true) && is_withheld_built_in(id, |_| false)));
    // A catalog alone, with no hub's word on them: withheld.
    assert!(STAGED_BUILT_IN_INTEGRATIONS.iter().all(|(id, _)| embedded.withholds(id)) && !embedded.withholds("github"));
}

/// The catalog a hub's agents are told of (`Tools::agents_catalog`)
/// offers each staged built-in by its own feature and no other: on a hub
/// that says it alone, and not on one that says every other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_agents_catalog_offers_the_staged_built_ins_by_their_own_feature() {
    use std::sync::Arc;
    let hubs: [(&str, &str, &[&str]); 4] = [
        ("clis", "none,integration_dev_clis_native_login", &[DEV_CLIS_SIGN_IN]),
        ("calendars", "none,integration_vdirsyncer", &[VDIRSYNCER_SIGN_IN]),
        ("others", "all,-integration_dev_clis_native_login,-integration_vdirsyncer", &[]),
        ("every", "all", &[DEV_CLIS_SIGN_IN, VDIRSYNCER_SIGN_IN]),
    ];
    for (name, told, offered) in hubs {
        let dir = std::env::temp_dir().join(format!("pill-hub-integrations-agents-catalog-{name}-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        config.features_override = Some(told.into());
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let agents = hub.tools.agents_catalog();
        for (id, feature) in STAGED_BUILT_IN_INTEGRATIONS {
            assert!(agents.catalog().get(id).is_some(), "{name}: {id} is carried");
            assert_eq!(agents.withholds(id), !offered.contains(feature), "{name}: {id}");
        }
        assert!(!agents.withholds("github"), "{name}");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The setup sheet and the hub agree on which values name a profile's
/// account: the client's roster (its generator's own reading of each
/// manifest) and [`account_fields_by_way`], which
/// [`seeded_profile_update_ok`] refuses by, say the same for every
/// built-in; and the catalog read gives the hub's. So too for what its
/// machine's sandbox does not hold ([`unconfined`]), which the generator
/// works out in a copy of the hub's rule.
#[test]
fn the_rosters_account_fields_are_the_hubs() {
    let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/settings/integrations/roster.gen.ts")).unwrap();
    let roster: BTreeMap<String, Value> = source
        .lines()
        .filter_map(|line| line.trim().strip_suffix(',').filter(|line| line.starts_with("{\"id\":")))
        .map(|line| serde_json::from_str::<Value>(line).expect("one manifest to a line"))
        .map(|manifest| (manifest["folder"].as_str().unwrap().to_owned(), manifest))
        .collect();
    let catalog = bundled();
    assert_eq!(roster.keys().cloned().collect::<Vec<_>>(), catalog.iter().map(|entry| entry.id.clone()).collect::<Vec<_>>(), "every built-in, and no other");
    let (mut some, mut outside) = (0, 0);
    for entry in catalog.iter() {
        let hub = account_fields_by_way(&entry.manifest);
        let hub = if hub.is_empty() { Value::Null } else { json!(hub) };
        assert_eq!(roster[&entry.id]["profiles"]["account_fields"], hub, "{}", entry.id);
        assert_eq!(catalog_entry(entry)["profiles"]["account_fields"], hub, "{}: as the catalog read gives it", entry.id);
        some += usize::from(!hub.is_null());
        // Written only where it is so.
        let free = unconfined(&entry.manifest);
        assert_eq!(roster[&entry.id]["runtime"]["unconfined"], if free { json!(true) } else { Value::Null }, "{}: unconfined", entry.id);
        assert_eq!(catalog_entry(entry)["runtime"]["unconfined"], json!(free), "{}: unconfined, as the catalog read gives it", entry.id);
        outside += usize::from(free);
    }
    // Email, and Calendar & Contacts.
    assert!(some >= 2, "read at all: {some}");
    assert!(outside >= 2, "read at all: {outside}");
    assert_eq!(roster["vdirsyncer"]["profiles"]["account_fields"]["custom"], json!(["caldav_url", "carddav_url", "username"]));
}

/// `PILL_HUB_PLUGINS` names the folder read when it holds
/// `integrations/` (even an empty one); else the carried catalog is read.
#[test]
fn the_catalog_is_read_from_the_setting_with_integrations_else_the_program() {
    let tmp = std::env::temp_dir().join(format!("pill-hub-catalog-from-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let plugins = tmp.join("plugins");
    std::fs::create_dir_all(plugins.join("telegram")).unwrap();
    let given = |p: &Path| Some(std::ffi::OsString::from(p));
    // Unset, empty or only whitespace: the carried catalog.
    assert_eq!(plugins_dir(None), None);
    assert_eq!(plugins_dir(Some("".into())), None);
    assert_eq!(plugins_dir(Some("   ".into())), None);
    // A folder that does not exist: the carried catalog.
    assert_eq!(plugins_dir(given(&tmp.join("nowhere"))), None);
    // Only the channels (a desktop hub's Resources/plugins): the carried catalog.
    assert_eq!(plugins_dir(given(&plugins)), None);
    // With integrations/, even empty: that folder, read as it is, and
    // whitespace around the setting is dropped.
    std::fs::create_dir_all(plugins.join(FOLDER)).unwrap();
    assert_eq!(plugins_dir(given(&plugins)), Some(plugins.clone()));
    assert_eq!(plugins_dir(Some(format!("  {}\n", plugins.display()).into())), Some(plugins.clone()));
    assert!(Catalog::load(&plugins).is_empty(), "an empty folder on disk is read as it is");
    // A setting that is not UTF-8: the carried catalog.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        assert_eq!(plugins_dir(Some(std::ffi::OsString::from_vec(b"/tmp/\xff\xfe".to_vec()))), None);
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// `itm_01MAZ1Q8VZZYX54BRZ61JFESC8`: `profiles.isolate_home` is how
/// Pill holds a run, so no `integration.catalog` entry says it; all else a
/// manifest's `profiles` says is served as it is, with its account fields.
#[test]
fn a_catalog_entry_never_says_isolate_home() {
    let catalog = bundled();
    for id in ["telegram", "whoop", "contabo", "openbao"] {
        assert!(catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled")).manifest.profile_spec().isolate_home, "{id}");
    }
    for entry in catalog.iter() {
        let served = catalog_entry(entry);
        assert!(served["profiles"].get("isolate_home").is_none(), "{}", entry.id);
        let mut expected = entry.raw.read()["profiles"].clone();
        if let Some(profiles) = expected.as_object_mut() {
            profiles.remove("isolate_home");
            let account = account_fields_by_way(&entry.manifest);
            if !account.is_empty() {
                profiles.insert("account_fields".into(), json!(account));
            }
        }
        assert_eq!(served["profiles"], expected, "{}", entry.id);
    }
    // The premise: there is something of each to serve.
    for kept in ["multi_profile", "account_fields"] {
        assert!(catalog.iter().any(|entry| catalog_entry(entry)["profiles"].get(kept).is_some()), "{kept}");
    }
}
