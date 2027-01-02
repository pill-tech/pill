//! The owner's setup: signing in, pairing, installs, plugins of one's own, and each machine's wipes.

use super::super::custom_plugins::{open_privacy_pane_by, setup_command_by, SetupPin, NOT_HUB_KEYED_NOW, OFF_ITS_MACHINE_NOW};
use super::super::extension_pair::{client_extension_pair_by, pair_command_by, weigh_for_thread, PinnedPair};
use super::super::owner_setup::{client_secrets_status_by, on_hub_key, secrets_status_weighed, ASKER_SEES_NO_MACHINE, ASKER_SEES_NO_PROFILE, ASKER_SEES_NO_TEST_PLUGIN, ASKER_SETS_NONE_UP};
use super::*;
use crate::remote_mcp_key::PROFILE_REMOVED;

#[test]
fn an_extensions_steps_are_read_from_its_manifest_as_written() {
    let mut entry = bundled().get("github").unwrap().clone();
    let run = plan_run(&entry, "studio", &[]).unwrap();
    assert!(pair_spec_of(&entry, run.clone()).is_none(), "github pairs no extension");
    entry.raw.edit(|raw| raw["auth"] = json!({
        "flow": "extension_pair",
        "extension_name": "BrowserSkill",
        "pair_args": ["daemon", "pair"],
        "pair_ttl_secs": 300,
        "verify_args": ["doctor", "--json"],
        "browsers_args": ["browsers", "--json"],
        "smoke_test_args": ["session", "start", "--no-focus", "--json"],
        "smoke_cleanup_args": ["session", "stop", "{session_id}"],
    }));
    let pair = pair_spec_of(&entry, run).unwrap();
    assert_eq!((pair.extension_name.as_str(), pair.pair_args.clone(), pair.ttl_secs()), ("BrowserSkill", v(&["daemon", "pair"]), 300));
    assert_eq!(pair.smoke_cleanup_args, v(&["session", "stop", "{session_id}"]));
    entry.raw.edit(|raw| raw["auth"] = json!({ "flow": "api_key", "extension_pair": { "pair_args": ["pair"] } }));
    assert_eq!(pair_spec_of(&entry, plan_run(&entry, "studio", &[]).unwrap()).unwrap().pair_args, v(&["pair"]));
}

#[test]
fn pairing_is_the_owners_alone_and_from_the_machine_itself() {
    assert!(pair_gate(true, "Studio").is_ok());
    assert_eq!(pair_gate(false, "Studio").unwrap_err(), "Open Pill on Studio to connect its browser.");
    let mut store = SqliteStore::in_memory().unwrap();
    let owner = store.init("A workspace", "The owner", 1_800_000_000_000).unwrap();
    assert!(is_owner(&store, &Actor::Member { member: owner }).unwrap());
    assert!(!is_owner(&store, &Actor::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5F09".parse().unwrap() }).unwrap(), "no such member");
    assert!(!is_owner(&store, &Actor::Hub).unwrap());
    assert!(!is_owner(&store, &Actor::Thread { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() }).unwrap(), "an agent never pairs");
}

#[test]
fn a_store_page_is_the_manifests_own_and_steps_check_their_ids() {
    let browser = bundled().get("your-browser").unwrap().clone();
    assert!(browser.store_url("chrome").unwrap().starts_with("https://chromewebstore.google.com/"));
    assert!(browser.store_url("edge").unwrap().starts_with("https://microsoftedge.microsoft.com/"));
    assert_eq!(browser.store_url("netscape"), None);
    assert_eq!(bundled().get("github").unwrap().store_url("chrome"), None);
    assert_eq!(PairStep::of("start", &json!({ "replace_browser_id": "b-1" })).unwrap(), PairStep::Start { replace: Some("b-1".into()) });
    for evil in ["--all", "-f", "../x", "id\n--evil"] {
        assert!(PairStep::of("revoke", &json!({ "browser_id": evil })).is_err(), "{evil:?}");
        assert!(PairStep::of("start", &json!({ "replace_browser_id": evil })).is_err(), "{evil:?}");
    }
    assert_eq!(PairStep::of("open_store", &json!({ "browser": "Chrome", "url": "https://evil.example" })).unwrap(), PairStep::OpenStore { browser: "chrome".into() }, "a client's address is never read");
    assert!(PairStep::of("start", &json!({})).unwrap().needs_host() && PairStep::of("open_store", &json!({ "browser": "edge" })).unwrap().needs_host());
    for (step, args) in [("poll", json!({})), ("test", json!({})), ("revoke", json!({ "all": true })), ("cancel", json!({}))] {
        assert!(!PairStep::of(step, &args).unwrap().needs_host(), "{step} is the owner's anywhere");
    }
    assert!(PairStep::of("teleport", &json!({})).is_err());
}

#[test]
fn a_steps_browser_ids_are_strict_and_revoking_every_browser_is_asked_for_outright() {
    let invalid = |step: &str, args: Value| {
        let why = PairStep::of(step, &args).unwrap_err();
        assert!(why.starts_with(INVALID_ARG), "{step} {args}: {why}");
    };
    for bad in [json!(""), json!("   "), json!(42), json!(true), json!([]), json!({}), json!("--all")] {
        invalid("test", json!({ "browser_id": bad.clone() }));
        invalid("revoke", json!({ "browser_id": bad.clone() }));
        invalid("start", json!({ "replace_browser_id": bad }));
    }
    // Left out or null: none.
    assert_eq!(PairStep::of("test", &json!({ "browser_id": null })).unwrap(), PairStep::Test { browser: None });
    assert_eq!(PairStep::of("start", &json!({ "replace_browser_id": null })).unwrap(), PairStep::Start { replace: None });
    // Revoke: one browser, or `all: true`, never both, never neither.
    assert_eq!(PairStep::of("revoke", &json!({ "browser_id": "b-1" })).unwrap(), PairStep::Revoke { browser: Some("b-1".into()) });
    assert_eq!(PairStep::of("revoke", &json!({ "browser_id": "b-1", "all": false })).unwrap(), PairStep::Revoke { browser: Some("b-1".into()) });
    assert_eq!(PairStep::of("revoke", &json!({ "all": true })).unwrap(), PairStep::Revoke { browser: None });
    invalid("revoke", json!({}));
    invalid("revoke", json!({ "all": false }));
    invalid("revoke", json!({ "all": null }));
    invalid("revoke", json!({ "all": "true" }));
    invalid("revoke", json!({ "all": 1 }));
    invalid("revoke", json!({ "all": true, "browser_id": "b-1" }));
    invalid("cancel", json!({ "remove_helper": "yes" }));
    assert_eq!(PairStep::of("cancel", &json!({ "remove_helper": true })).unwrap(), PairStep::Cancel { remove_helper: true, stop_service: true });
    assert!(!proof_given(None) && !proof_given(Some(&HostProof("  ".into()))) && proof_given(Some(&HostProof("ab".into()))));
}

#[test]
fn a_manifests_levels_fill_what_a_member_leaves_out_and_refuse_what_it_does_not_offer() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let catalog = bundled();
    assert_eq!(catalog.get("edgartools").unwrap().offered_tiers(), vec![ReadOnly]);
    assert_eq!(catalog.get("zoho-crm").unwrap().offered_tiers(), vec![Standard]);
    assert_eq!(catalog.get("github").unwrap().offered_tiers(), vec![ReadOnly, Standard, Admin]);

    // Left out (or null) on a read-only-only one: its only level; said, kept.
    let filled = |name: &str, mut args: Value| {
        fill_default_tiers_in(&catalog, name, &mut args, &|_| None);
        args
    };
    assert_eq!(filled("integration.profile_add", json!({ "integration_id": "edgartools", "name": "x" }))["capability_tier"], "read_only");
    assert_eq!(filled("integration.profile_add", json!({ "integration_id": "edgartools", "name": "x", "capability_tier": null }))["capability_tier"], "read_only");
    assert_eq!(filled("integration.profile_add", json!({ "integration_id": "edgartools", "name": "x", "capability_tier": "standard" }))["capability_tier"], "standard");
    let set = filled("integration.set_access", json!({ "integration_id": "edgartools", "all_profiles": true, "profiles": [{ "profile": "p" }, { "profile": "q", "max_capability_tier": "admin" }] }));
    assert_eq!((set["max_capability_tier"].clone(), set["profiles"][0]["max_capability_tier"].clone(), set["profiles"][1]["max_capability_tier"].clone()), (json!("read_only"), json!("read_only"), json!("admin")));
    assert!(filled("integration.set_access", json!({ "integration_id": "edgartools", "all_profiles": false })).get("max_capability_tier").is_none(), "no whole grant: nothing to fill");
    // Left out on any other: the most it offers (admin of three,
    // standard of standard alone); said outright, kept.
    assert_eq!(filled("integration.profile_add", json!({ "integration_id": "github", "name": "x" }))["capability_tier"], "admin");
    assert_eq!(filled("integration.profile_add", json!({ "integration_id": "github", "name": "x", "capability_tier": null }))["capability_tier"], "admin");
    assert_eq!(filled("integration.profile_add", json!({ "integration_id": "github", "name": "x", "capability_tier": "read_only" }))["capability_tier"], "read_only");
    assert_eq!(filled("integration.profile_add", json!({ "integration_id": "zoho-crm", "name": "x" }))["capability_tier"], "standard");
    let set = filled("integration.set_access", json!({ "integration_id": "github", "all_profiles": true, "profiles": [{ "profile": "p" }, { "profile": "q", "max_capability_tier": "read_only" }] }));
    assert_eq!((set["max_capability_tier"].clone(), set["profiles"][0]["max_capability_tier"].clone(), set["profiles"][1]["max_capability_tier"].clone()), (json!("admin"), json!("admin"), json!("read_only")));
    let set = filled("integration.set_access", json!({ "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
    assert_eq!(set["max_capability_tier"], "standard", "said outright: kept");
    // A place's grant of a named profile left out: held to the
    // profile's own (by id or slug), so a standard or read-only profile
    // is granted at its own level, never refused past it; said
    // outright, kept, for the record to refuse past its own.
    let own = |p: &str| match p {
        "ipr_std" | "std" => Some(Standard),
        "ipr_adm" => Some(Admin),
        "ipr_ro" => Some(ReadOnly),
        _ => None,
    };
    let held = |args: Value| {
        let mut args = args;
        fill_default_tiers_in(&catalog, "integration.set_access", &mut args, &own);
        args
    };
    let set = held(json!({ "integration_id": "github", "profiles": [{ "profile": "ipr_std" }, { "profile": "ipr_adm" }, { "profile": "ipr_ro" }, { "profile": "std" }, { "profile": "ipr_gone" }, { "profile": "ipr_std", "max_capability_tier": "admin" }] }));
    let tiers: Vec<_> = set["profiles"].as_array().unwrap().iter().map(|g| g["max_capability_tier"].clone()).collect();
    assert_eq!(tiers, vec![json!("standard"), json!("admin"), json!("read_only"), json!("standard"), json!("admin"), json!("admin")], "{set}");
    let set = held(json!({ "integration_id": "github", "all_profiles": true, "profiles": [{ "profile": "ipr_ro" }] }));
    assert_eq!((set["max_capability_tier"].clone(), set["profiles"][0]["max_capability_tier"].clone()), (json!("admin"), json!("read_only")), "the whole cap is the most offered; the named grant its profile's own");
    // Held to what the integration offers too: a standard-only one's
    // grant of a read-only profile is never filled below every level.
    let set = held(json!({ "integration_id": "zoho-crm", "profiles": [{ "profile": "ipr_ro" }] }));
    assert_eq!(set["profiles"][0]["max_capability_tier"], "standard");
    assert_eq!(grants_to_fill("integration.set_access", &json!({ "profiles": [{ "profile": "a" }, { "profile": "b", "max_capability_tier": "admin" }, { "profile": "c", "max_capability_tier": null }] })), vec!["a".to_owned(), "c".to_owned()]);
    assert!(grants_to_fill("integration.profile_add", &json!({ "profiles": [{ "profile": "a" }] })).is_empty());

    // Not in the catalog (no levels offered): nothing is filled.
    assert!(filled("integration.profile_add", json!({ "integration_id": "not-in-the-catalog", "name": "x" })).get("capability_tier").is_none());
    assert!(filled("integration.connect", json!({ "integration_id": "edgartools" })).get("capability_tier").is_none());

    // Refused outright where it is not offered.
    assert!(tier_ok_in(&catalog, "edgartools", ReadOnly).is_ok());
    assert!(tier_ok_in(&catalog, "edgartools", Standard).unwrap_err().to_string().contains("offers only read_only"));
    assert!(tier_ok_in(&catalog, "zoho-crm", ReadOnly).unwrap_err().to_string().contains("offers only standard"));
    assert!(tier_ok_in(&catalog, "github", ReadOnly).is_ok() && tier_ok_in(&catalog, "not-in-the-catalog", Admin).is_ok());

    // Granting a request for a level not offered: only where the record
    // holds it down, never on a connection that keeps no levels.
    assert!(grant_ok(&[ReadOnly], &[], ReadOnly).is_ok());
    assert!(grant_ok(&[], &[], Admin).is_ok());
    assert!(grant_ok(&[ReadOnly], &[], Standard).is_err(), "legacy: the record would mint a standard grant");
    assert!(grant_ok(&[ReadOnly], &[ReadOnly], Standard).is_ok(), "the record holds it to read-only");
    assert!(grant_ok(&[ReadOnly], &[ReadOnly, Standard], Standard).is_err(), "the record keeps more than the manifest offers");
    assert!(grant_ok(&[Standard], &[Standard], ReadOnly).is_err(), "below every offered level");

    // A request that names no level: the most offered.
    assert_eq!(default_request_tier(&catalog.get("github").unwrap().offered_tiers()), Admin);
    assert_eq!(default_request_tier(&[ReadOnly, Standard]), Standard);
    assert_eq!(default_request_tier(&catalog.get("edgartools").unwrap().offered_tiers()), ReadOnly);
    assert_eq!(default_request_tier(&catalog.get("zoho-crm").unwrap().offered_tiers()), Standard);
    assert_eq!(default_request_tier(&[ReadOnly, Admin]), Admin);
    assert_eq!(default_request_tier(&[]), Standard);

    // A connection's levels are the catalog's alone: a client's are
    // replaced, and cleared for one the catalog does not hold.
    let mut connect: pill_proto::IntegrationConnect = serde_json::from_value(json!({ "integration_id": "not-in-the-catalog", "capability_tiers": ["admin"] })).unwrap();
    connect_tiers_in(&catalog, &mut connect);
    assert!(connect.capability_tiers.is_empty(), "{:?}", connect.capability_tiers);
    let mut connect: pill_proto::IntegrationConnect = serde_json::from_value(json!({ "integration_id": "EdgarTools", "capability_tiers": ["admin"] })).unwrap();
    connect_tiers_in(&catalog, &mut connect);
    assert_eq!(connect.capability_tiers, vec![ReadOnly]);
    // Where it comes from too: the app names none, so a hosted server's
    // is never kept as a CLI's. One a caller named is as it named it.
    for (id, given, kept) in [("linear", None, "official_remote_mcp"), ("github", None, "open_source_cli"), ("github", Some("custom"), "custom"), ("not-in-the-catalog", None, "open_source_cli")] {
        let mut said = json!({ "integration_id": id });
        if let Some(given) = given {
            said["tier"] = json!(given);
        }
        let mut connect: pill_proto::IntegrationConnect = serde_json::from_value(said).unwrap();
        connect_tiers_in(&catalog, &mut connect);
        assert_eq!(json!(connect.tier), json!(kept), "{id}");
    }
}

#[test]
fn a_shared_helper_is_never_removed_or_stopped_under_another_profile() {
    let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
    let conn: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "aws", "default_node_id": studio, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
    let (work, home) = (profile(1, "Work"), profile(2, "Home"));
    let mut away = profile(3, "Away");
    away.node_id = Some(laptop.clone());
    let all = vec![work.clone(), home.clone(), away.clone()];
    assert!(shared_on_node(Some(&conn), &all, Some(&work), &studio), "Home is on the studio too");
    assert!(!shared_on_node(Some(&conn), &[work.clone(), away.clone()], Some(&work), &studio), "Away is on the laptop");
    assert!(!shared_on_node(Some(&conn), &all, Some(&away), &laptop));
    assert!(!shared_on_node(Some(&conn), std::slice::from_ref(&work), Some(&work), &studio), "the profile itself is no other");
    // A setup that names no profile (a new browser's, its profile not
    // made yet): the one already on the machine shares the helper.
    assert!(shared_on_node(Some(&conn), std::slice::from_ref(&work), None, &studio), "an unnamed cancel never takes the helper from Work");
}

/// A paired browser's profile is checked by its own browser's pairing,
/// from what the real `bsk` prints: another browser answering never
/// passes for it, and a setup left unfinished never heals to signed in.
#[test]
fn a_paired_browser_is_checked_as_itself() {
    use health::{classify, Found};
    use pill_proto::integrations_exec::{pair_status_of, ExtensionPairStatus};
    use pill_proto::ProfileAuthState as State;
    let bsk = |file: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../proto/tests/fixtures/bsk").join(file)).unwrap()).unwrap() };
    let yb = bundled().get("your-browser").unwrap().clone();
    let bound = |id: &str| with_values(1, "your-browser", None, &[("browser_id", id)]);
    let IntegrationOp::ExtensionPairPoll { pair } = plan_probe(&yb, Some(&bound("91aa8bce")), 10_000).unwrap() else { panic!("its own browser's pairing") };
    assert_eq!((pair.verify_args.len(), pair.devices_args.len()), (2, 3));
    assert!(matches!(health::background_op(&yb, plan_probe(&yb, Some(&bound("91aa8bce")), 10_000).unwrap()), IntegrationOp::ExtensionPairPoll { .. }), "it reads alone: the background runs it too");
    assert!(matches!(plan_probe(&yb, None, 10_000).unwrap(), IntegrationOp::Probe { run, .. } if run.argv == v(&["doctor", "--json"])), "with no profile named, the helper's own test");
    assert!(matches!(plan_probe(&bundled().get("github").unwrap().clone(), Some(&profile(1, "Work")), 10_000).unwrap(), IntegrationOp::Probe { .. }));

    let three = || pair_status_of(true, Some(&bsk("0.6.0-doctor-5-browsers.json")), Some(&bsk("0.6.0-browsers-3.json")), Some(&bsk("0.6.0-devices-2-of-3-paired.json")));
    let found = |row: &IntegrationProfileRow, status: ExtensionPairStatus, background: bool| classify(&yb, None, &pair_checked(Some(row), IntegrationResult::PairStatus(status), background), background);
    let state = |found: Found| match found {
        Found::Broken { state, transient, .. } => Some((state, transient)),
        _ => None,
    };
    for background in [false, true] {
        assert_eq!(found(&bound("91aa8bce"), three(), background), Found::Ok);
        // Connected but not paired, revoked, or never paired at all:
        // signed out, though two others answer.
        assert_eq!(state(found(&bound("57e2befb"), three(), background)), Some((State::Expired, false)));
        assert_eq!(state(found(&bound("0ld0ld00"), three(), background)), Some((State::Expired, false)));
        assert_eq!(state(found(&with_values(1, "your-browser", None, &[]), three(), background)), Some((State::Expired, false)), "a setup left unfinished");
        // The helper gone, or its service not up.
        assert_eq!(state(found(&bound("91aa8bce"), pair_status_of(false, None, None, None), background)).map(|(state, _)| state), Some(State::MissingBinary));
        let down = pair_status_of(true, Some(&bsk("0.6.0-doctor-service-cannot-start.json")), Some(&bsk("0.6.0-browsers-service-cannot-start.json")), None);
        assert_eq!(state(found(&bound("91aa8bce"), down, background)), Some((State::Unreachable, true)));
    }
    // Paired, and closed: its owner's to close. A test says it did not
    // answer; the background says nothing.
    let mut closed = three();
    closed.browsers.retain(|b| b.browser_id.as_deref() != Some("91aa8bce"));
    assert_eq!(state(found(&bound("91aa8bce"), closed.clone(), false)), Some((State::Unreachable, true)));
    assert!(matches!(found(&bound("91aa8bce"), closed, true), Found::Unknown(_)));
    // Anything else a check answers is left as it is.
    let probed = IntegrationResult::Probed { found: true, ok: true, reason: None };
    assert_eq!(pair_checked(Some(&bound("91aa8bce")), probed.clone(), true), probed);
}

/// Step 2's P2-1: a profile signed in with a token is never moved to the
/// program's own browser sign-in, nor back, where the kept token would
/// go on being used under the other's name (Cloudflare's likewise); the same way named again is
/// taken, and so is a profile from before the ways in as its token's.
#[test]
fn a_browser_sign_in_and_a_token_never_trade_a_profile() {
    let catalog = bundled();
    for (id, token) in [("flyctl", "api_token"), ("railway", "api_token"), ("netlify", "api_token"), ("heroku", "api_token"), ("planetscale", "service_token"), ("cloudflare", "api_token"), ("gitlab", "token")] {
        let entry = catalog.get(id).unwrap();
        let own = entry.manifest.auth.ways().iter().find(|way| way.flow == pill_plugin::integration::AuthFlow::DeviceCode).and_then(|way| way.provider).unwrap_or_else(|| panic!("{id}: its own sign-in")).to_owned();
        let own = own.as_str();
        let (browser, keyed) = (with_values(1, id, Some(own), &[]), with_values(2, id, Some(token), &[]));
        for (row, to) in [(&browser, token), (&keyed, own)] {
            assert!(provider_switch_ok(entry, row, Some(to)).unwrap_err().contains("add another profile"), "{id} to {to}");
        }
        for (row, to) in [(&browser, own), (&keyed, token)] {
            assert_eq!(provider_switch_ok(entry, row, Some(to)), Ok(()), "{id} still {to}");
        }
        if id == "gitlab" {
            continue;
        }
        // Its token's: a profile from before the two, and none named.
        let before = with_values(3, id, None, &[]);
        assert_eq!(provider_switch_ok(entry, &before, Some(token)), Ok(()), "{id}");
        assert!(provider_switch_ok(entry, &before, Some(own)).is_err() && provider_switch_ok(entry, &browser, None).is_err(), "{id}");
    }
}

/// A profile whose folder is seeded stays one account's: its way in and
/// what its config says of the account are never changed in place.
#[test]
fn a_seeded_profile_never_becomes_another_accounts() {
    let catalog = bundled();
    // One way in and a file written with its values: no built-in is both
    // today, so Argo CD's sign-in is lent a login, a project and a file.
    let mut raw = catalog.get("argocd").unwrap().raw.read();
    raw["auth"]["fields"].as_array_mut().unwrap().extend([
        json!({ "name": "email", "label": "Email", "type": "email" }),
        json!({ "name": "project", "label": "Default project key", "required": false }),
    ]);
    raw["profiles"]["seed_files"] = json!([{ "path": "config/argocd/config", "mode": "template", "overwrite": true, "content": "server: \"{{field.server}}\"\nlogin: \"{{field.email}}\"\nproject: \"{{field.project}}\"\n" }]);
    let seeded = Entry { id: "argocd".into(), manifest: IntegrationManifest::from_value(raw.clone()).unwrap(), raw: raw.into(), package_dir: None };
    let check = |id: &str, had: (Option<&str>, &[(&str, &str)]), to: (Option<&str>, &[(&str, &str)])| {
        let fields = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<_, _>>();
        let entry = if id == "argocd" { &seeded } else { catalog.get(id).unwrap() };
        seeded_profile_update_ok(entry, &with_values(14, id, had.0, had.1), to.0, &fields(to.1))
    };
    let custom: &[(&str, &str)] = &[("caldav_url", "https://dav.example.com/c/"), ("username", "jane")];
    let both: &[(&str, &str)] = &[("caldav_url", "https://dav.example.com/c/"), ("carddav_url", "https://dav.example.com/a/"), ("username", "jane")];
    let mail: &[(&str, &str)] = &[("email", "me@icloud.com")];
    let argocd: &[(&str, &str)] = &[("server", "argocd.example.com"), ("email", "jane@example.org"), ("project", "OPS")];
    for (id, had, to) in [
        // The same again: a password replaced, the slash the sheet drops.
        ("vdirsyncer", (Some("icloud"), mail), (Some("icloud"), mail)),
        ("vdirsyncer", (Some("custom"), custom), (Some(" custom "), &[("caldav_url", "https://dav.example.com/c"), ("username", "jane")])),
        // From before its way in was kept: given once.
        ("vdirsyncer", (None, &[]), (Some("icloud"), mail)),
        ("vdirsyncer", (None, &[]), (None, &[])),
        // A value it did not have.
        ("vdirsyncer", (Some("custom"), custom), (Some("custom"), both)),
        ("vdirsyncer", (Some("custom"), &[("caldav_url", "https://dav.example.com/c/"), ("carddav_url", " "), ("username", "jane")]), (Some("custom"), both)),
        // Optional text says nothing of whose account it is.
        ("argocd", (None, argocd), (None, &[("server", "argocd.example.com"), ("email", "jane@example.org"), ("project", "DEV")])),
        // No seeded files: its server may move.
        ("splunk", (None, &[("endpoint", "https://a.splunkcloud.com/x")]), (None, &[("endpoint", "https://b.splunkcloud.com/x")])),
    ] {
        assert_eq!(check(id, had, to), Ok(()), "{id} {had:?} -> {to:?}");
    }
    for (had, to) in [((Some("icloud"), mail), (Some("fastmail"), mail)), ((Some("icloud"), mail), (None, mail)), ((Some("icloud"), mail), (Some(""), mail))] {
        assert!(check("vdirsyncer", had, to).unwrap_err().starts_with("Add a new profile to switch providers"), "{had:?} -> {to:?}");
    }
    for (id, had, to) in [
        ("vdirsyncer", (Some("icloud"), mail), (Some("icloud"), &[("email", "you@icloud.com")][..])),
        ("vdirsyncer", (Some("icloud"), mail), (Some("icloud"), &[])),
        ("vdirsyncer", (Some("custom"), custom), (Some("custom"), &[("caldav_url", "https://dav.example.com/c/"), ("username", "sam")])),
        ("vdirsyncer", (Some("custom"), custom), (Some("custom"), &[("caldav_url", "https://other.example.com/c/"), ("username", "jane")])),
        // An address it has is another account's once changed or gone,
        // asked for or not.
        ("vdirsyncer", (Some("custom"), both), (Some("custom"), custom)),
        ("vdirsyncer", (Some("google"), &[("client_id", "1-a.apps.googleusercontent.com")]), (Some("google"), &[("client_id", "2-b.apps.googleusercontent.com")])),
        ("argocd", (None, argocd), (None, &[("server", "other.example.com"), ("email", "jane@example.org"), ("project", "OPS")])),
    ] {
        assert!(check(id, had, to).unwrap_err().starts_with("Add a new profile to connect a different account"), "{id} {had:?} -> {to:?}");
    }
}

/// `itm_01MA1D4874SJ1Z8ADPM8MJXPY1` (`#21780` Review 1 P2-1, P1-1): an
/// install's folder names what it installs. A git-pinned built-in's is
/// keyed by its commit (`<version>+<rev12>`), so a new commit at the
/// same version is never found "there already" on a machine; built-ins
/// running one program from an identical `install` share one folder
/// (the least manifest id), so a second Connect neither installs again
/// nor turns the program's link; a custom copy, or a built-in pinned
/// differently, keeps its own.
#[test]
fn an_installs_folder_is_keyed_by_its_commit_and_shared_by_identical_built_ins() {
    let catalog = bundled();
    let entry = |id: &str| catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled")).clone();
    let folder = |entry: &Entry| {
        let order = plan_install_in(entry, &catalog).unwrap();
        (order.plugin_id, order.version)
    };
    let expected = |entry: &Entry| match plan_install_in(entry, &catalog).unwrap().step {
        InstallStep::Command { expected_version, .. } => expected_version,
        other => panic!("{other:?}"),
    };

    // Telegram: the commit, its constraints and the package installed
    // beside it name the folder; uv's list
    // is still held to the version.
    let telegram = entry("telegram");
    assert_eq!(folder(&telegram), ("dev.pill.telegram".to_owned(), Some("3.5.93+5d1c740ce810.c-0fc4c169fb4d.w-c6260076c4b5.py312".to_owned())));
    assert_eq!(expected(&telegram), "3.5.93");
    // An upstream fix pinned before its version is bumped: a new folder,
    // so a machine with the old commit installs the new one.
    let hotfix = |rev: &str| {
        let mut raw = telegram.raw.read();
        raw["install"]["git_rev"] = json!(rev);
        let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
        Entry { id: telegram.id.clone(), manifest, raw: raw.into(), package_dir: None }
    };
    let fixed = hotfix("0123456789abcdef0123456789abcdef01234567");
    assert_eq!(folder(&fixed), ("dev.pill.telegram".to_owned(), Some("3.5.93+0123456789ab.c-0fc4c169fb4d.w-c6260076c4b5.py312".to_owned())));
    assert_eq!(expected(&fixed), "3.5.93");
    let InstallStep::Command { argv, .. } = &plan_install_in(&fixed, &catalog).unwrap().step else { panic!() };
    assert!(argv.last().is_some_and(|word| word.ends_with("@0123456789abcdef0123456789abcdef01234567")), "{argv:?}");

    // Nextcloud Files and Talk: one program, one pin, one folder.
    let (files, talk) = (entry("nextcloud-files"), entry("nextcloud-talk"));
    assert_eq!(files.manifest.install, talk.manifest.install, "the shared-program guard holds");
    let shared = ("dev.pill.nextcloud-files".to_owned(), Some("0.304.0+py312".to_owned()));
    assert_eq!(folder(&files), shared);
    assert_eq!(folder(&talk), shared);
    assert_eq!(plan_install_in(&files, &catalog).unwrap().step, plan_install_in(&talk, &catalog).unwrap().step, "the same words, into the same folder");
    // Still each integration's own install, by its own id.
    assert_eq!(plan_install_in(&talk, &catalog).unwrap().integration_id, "nextcloud-talk");

    // Talk pinned differently than the catalog's (a newer copy): its own folder.
    let mut raw = talk.raw.read();
    raw["install"]["version"] = json!("0.304.1");
    let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
    let bumped = Entry { id: talk.id.clone(), manifest, raw: raw.into(), package_dir: None };
    assert_eq!(folder(&bumped), ("dev.pill.nextcloud-talk".to_owned(), Some("0.304.1+py312".to_owned())));

    // A custom copy of Talk, its install the same: never shares a built-in's
    // folder, and never links the built-in's program in Pill's installs
    // (N1, #33296): under a name of its own, its own folder.
    let mut raw = talk.raw.read();
    raw["tier"] = json!("custom");
    raw["built_in"] = json!(false);
    raw["id"] = json!("com.example.talk");
    let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
    let same_program = Entry { id: "custom-talk".into(), manifest, raw: raw.clone().into(), package_dir: None };
    assert!(plan_install_in(&same_program, &catalog).unwrap_err().contains("a name of its own"));
    raw["binary_name"] = json!("talk-mcp-server");
    raw["runtime"]["command"] = json!("talk-mcp-server");
    let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
    let custom = Entry { id: "custom-talk".into(), manifest, raw: raw.into(), package_dir: None };
    assert_eq!(custom.manifest.install, talk.manifest.install);
    assert_eq!(folder(&custom).0, "com.example.talk");
    // Nor one passed off under a built-in's id with its manifest changed.
    let mut raw = talk.raw.read();
    raw["summary"] = json!("not the catalog's");
    let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
    let posing = Entry { id: talk.id.clone(), manifest, raw: raw.into(), package_dir: None };
    assert_eq!(folder(&posing).0, "dev.pill.nextcloud-talk");

    // Every built-in (`#24868` Minor 3): each plans, none skipped; one
    // sharing its program and `install` with other built-ins (as
    // `install_folder` reads it: never `custom`, never one with no
    // program) goes in the least of their manifest ids, any other in its
    // own; and its version alone names the folder unless it pins a commit,
    // constraints, extras, packages beside it or scripts, or is a uv
    // install (its Python).
    use pill_plugin::installer::INSTALL_KEY_REV_LEN;
    use pill_plugin::integration::IntegrationTier;
    let mut shared_groups = std::collections::BTreeSet::new();
    for entry in catalog.iter() {
        let order = plan_install_in(entry, &catalog).unwrap_or_else(|why| panic!("{} plans no install: {why}", entry.id));
        let manifest = &entry.manifest;
        let spec = manifest.install.as_ref();
        let group: Vec<&str> = match (spec, install_program(manifest)) {
            (Some(spec), Some(program)) if manifest.tier != IntegrationTier::Custom => catalog
                .iter()
                .filter(|other| other.manifest.tier != IntegrationTier::Custom && other.manifest.install.as_ref() == Some(spec) && install_program(&other.manifest).as_deref() == Some(program.as_str()))
                .map(|other| other.manifest.id.as_str())
                .collect(),
            _ => Vec::new(),
        };
        if group.len() > 1 {
            let least = group.iter().copied().min().unwrap();
            assert_eq!(order.plugin_id, least, "{} shares {group:?}'s folder", entry.id);
            shared_groups.insert(least.to_owned());
        } else {
            assert_eq!(order.plugin_id, manifest.id, "{}", entry.id);
        }
        let rev = spec.and_then(|spec| spec.git_rev.as_deref()).map(|rev| rev[..INSTALL_KEY_REV_LEN].to_owned());
        let bounds = spec.filter(|spec| !spec.constraints.is_empty()).map(|spec| format!("c-{}", pill_plugin::installer::constraints_digest(&spec.constraints)));
        let extras = spec
            .filter(|spec| spec.strategy == pill_plugin::installer::InstallStrategy::Uv)
            .and_then(|spec| spec.package_spec.as_deref())
            .map(pill_plugin::installer::uv_extras)
            .filter(|extras| !extras.is_empty())
            .map(|extras| format!("e-{}", pill_plugin::installer::extras_digest(&extras)));
        let with = spec.filter(|spec| spec.strategy == pill_plugin::installer::InstallStrategy::Uv && !spec.with.is_empty()).map(|spec| format!("w-{}", pill_plugin::installer::with_digest(&spec.with)));
        let scripts = spec.filter(|spec| spec.allow_scripts && spec.git_rev.is_none()).map(|_| "s".to_owned());
        // Every uv install's Python last (`py312`, Wave 2A).
        let python = spec.filter(|spec| spec.strategy == pill_plugin::installer::InstallStrategy::Uv).map(|spec| format!("py{}", pill_plugin::installer::uv_python(spec).replace('.', "")));
        let suffix = [rev, bounds, extras, with, scripts, python].into_iter().flatten().collect::<Vec<_>>().join(".");
        assert!(order.version.as_ref().is_none_or(|version| version.len() <= pill_plugin::installer::INSTALL_COMPONENT_MAX_LEN), "{}", entry.id);
        let version = spec.and_then(|spec| spec.version.clone());
        assert_eq!(order.version, version.map(|version| if suffix.is_empty() { version } else { format!("{version}+{suffix}") }), "{}", entry.id);
    }
    assert!(shared_groups.contains("dev.pill.nextcloud-files"), "the sweep sees Nextcloud's shared folder: {shared_groups:?}");
}

/// `itm_01M9VEWMWDR2VVCFWJ937P7CWW` (N4): a uv install's `constraints`
/// key its folder too, so a tightened dependency bound (a transitive
/// security fix) at the same version and commit is installed anew on a
/// machine, never found "there already"; the version uv's list is held
/// to stays the version alone.
#[test]
fn an_installs_folder_is_keyed_by_its_constraints_too() {
    let catalog = bundled();
    let entry = |id: &str| catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled")).clone();
    let planned = |entry: &Entry| {
        let order = plan_install_in(entry, &catalog).unwrap();
        let InstallStep::Command { expected_version, files, .. } = order.step else { panic!("{:?}", order.step) };
        (order.version.unwrap(), expected_version, files.get("constraints.txt").cloned())
    };
    let reinstalled = |entry: &Entry, install: Value| {
        let mut raw = entry.raw.read();
        for (key, value) in install.as_object().unwrap() {
            raw["install"][key] = value.clone();
        }
        let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
        Entry { id: entry.id.clone(), manifest, raw: raw.into(), package_dir: None }
    };

    // Telegram: commit, constraints and the package beside it.
    let telegram = entry("telegram");
    assert_eq!(pill_plugin::installer::constraints_digest(&telegram.manifest.install.as_ref().unwrap().constraints), "0fc4c169fb4d");
    assert_eq!(planned(&telegram), ("3.5.93+5d1c740ce810.c-0fc4c169fb4d.w-c6260076c4b5.py312".to_owned(), "3.5.93".to_owned(), Some("telethon>=1.45,<2\nmcp>=1.30,<2\npython-dotenv>=1.2.2,<2\ncryptography>=50\n".to_owned())));
    let tightened = reinstalled(&telegram, json!({ "constraints": ["telethon>=1.45,<2", "mcp>=1.30,<2", "python-dotenv>=1.2.2,<2", "cryptography>=51"] }));
    assert_eq!(planned(&tightened), ("3.5.93+5d1c740ce810.c-f91cc80fa035.w-c6260076c4b5.py312".to_owned(), "3.5.93".to_owned(), Some("telethon>=1.45,<2\nmcp>=1.30,<2\npython-dotenv>=1.2.2,<2\ncryptography>=51\n".to_owned())));

    // InBody: a PyPI pin with constraints.
    let inbody = entry("inbody");
    assert_eq!(planned(&inbody), ("0.1.0+c-447a28074182.py314".to_owned(), "0.1.0".to_owned(), Some("mcp>=1.30,<2\ncryptography>=50\npython-dotenv>=1.2\n".to_owned())));
    let tightened = reinstalled(&inbody, json!({ "constraints": ["mcp>=1.30,<2", "cryptography>=51", "python-dotenv>=1.2"] }));
    assert_eq!(planned(&tightened), ("0.1.0+c-09fb0b413a89.py314".to_owned(), "0.1.0".to_owned(), Some("mcp>=1.30,<2\ncryptography>=51\npython-dotenv>=1.2\n".to_owned())));

    // EdgarTools: no constraints yet, its `[ai]` extra alone keys it
    // (`e-<digest12>`); a bound added goes before it, a new folder.
    let edgar = entry("edgartools");
    assert_eq!(edgar.manifest.install.as_ref().and_then(|install| install.package_spec.as_deref()), Some("edgartools[ai]"));
    let (version, expected, file) = planned(&edgar);
    assert_eq!((version, file), (format!("{expected}+e-29b650c270d1.py312"), None));
    let bounded = reinstalled(&edgar, json!({ "constraints": ["httpx>=0.28,<1"] }));
    assert_eq!(planned(&bounded), (format!("{expected}+c-3d9eb42e723e.e-29b650c270d1.py312"), expected.clone(), Some("httpx>=0.28,<1\n".to_owned())));
}

/// Wave 2A (`itm_01MAC1DZZB3KSWEBMTTCGTRXJH`, P1 #5 and its refusal
/// words): an install order carries its manifest's systems, so the
/// machine refuses it first; a machine whose system is known for sure is
/// refused an integration that does not run there ("Runs on Macs
/// only"), one of unknown system never.
#[test]
fn an_integration_is_refused_on_a_machine_of_a_system_it_does_not_run_on() {
    let catalog = bundled();
    for id in ["apple-notes", "uber", "apple-calendar", "apple-reminders", "dia", "imessage"] {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
        assert_eq!(plan_install(entry).unwrap().os_support, vec!["macos".to_owned()], "{id}");
        for linux in ["Ubuntu 24.04", "Debian 12", "linux", "Fedora 41"] {
            assert_eq!(os_refusal(entry, linux).as_deref(), Some("Runs on Macs only"), "{id} on {linux}");
        }
        for fine in ["macOS 27", "macOS", "", "A machine"] {
            assert_eq!(os_refusal(entry, fine), None, "{id} on {fine:?}");
        }
    }
    let shopify = catalog.get("shopify").expect("shopify is bundled");
    assert_eq!(plan_install(shopify).unwrap().os_support, vec!["linux".to_owned()]);
    assert_eq!(os_refusal(shopify, "macOS 27").as_deref(), Some("Runs on Linux only"));
    assert_eq!(os_refusal(shopify, "Ubuntu 24.04"), None);
    // Macs and Linux: either, never refused; Windows told both.
    let aws = catalog.get("aws").unwrap();
    for os in ["macOS 27", "Ubuntu 24.04"] {
        assert_eq!(os_refusal(aws, os), None, "{os}");
    }
    assert_eq!(os_refusal(aws, "Windows 11").as_deref(), Some("Runs on Macs and Linux only"));
    // All three: refused on none.
    let github = catalog.get("github").unwrap();
    for os in ["macOS 27", "Ubuntu 24.04", "Windows 11"] {
        assert_eq!(os_refusal(github, os), None, "{os}");
    }
    // On the wire, beside the step.
    let wire = serde_json::to_value(plan_install(catalog.get("apple-notes").unwrap()).unwrap()).unwrap();
    assert_eq!(wire["os_support"], json!(["macos"]));
}

/// #33009 M2: the install planner never makes an order whose plugin id
/// or version folder is past the 128 bytes a node takes for one
/// (`INSTALL_COMPONENT_MAX_LEN`), however its manifest was let in.
#[test]
fn an_install_is_never_planned_past_a_nodes_folder_name_cap() {
    let catalog = bundled();
    let most = pill_proto::integrations_exec::INSTALL_COMPONENT_MAX_LEN;
    assert_eq!(most, 128);
    let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-integration/pill-plugin.json");
    let template: Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
    let entry = |id: &str, version: Option<&str>| {
        let mut raw = template.clone();
        raw["id"] = json!(id);
        if let Some(version) = version {
            raw["install"]["version"] = json!(version);
        }
        let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
        Entry { id: "example".into(), manifest, raw: raw.into(), package_dir: None }
    };
    let id = |len: usize| format!("dev.example.{}", "a".repeat(len - "dev.example.".len()));
    let order = plan_install_in(&entry(&id(128), None), &catalog).unwrap();
    assert_eq!(order.plugin_id.len(), 128);
    let why = plan_install_in(&entry(&id(129), None), &catalog).unwrap_err();
    assert!(why.contains("plugin id is 129 bytes: at most 128"), "{why}");
    let version = |len: usize| format!("1.4.2+{}", "b".repeat(len - "1.4.2+".len()));
    assert_eq!(plan_install_in(&entry(&id(20), Some(&version(128))), &catalog).unwrap().version.map(|version| version.len()), Some(128));
    let why = plan_install_in(&entry(&id(20), Some(&version(129))), &catalog).unwrap_err();
    assert!(why.contains("129 bytes: at most 128"), "{why}");
}

/// A uv install's `with` (packages installed beside it, `--with`) keys
/// its folder too (`w-<digest12>`), so pinning another version beside
/// it at the same version is installed anew, never found "there
/// already"; uv's list is still held to the version alone. Only an
/// audited built-in may set it.
#[test]
fn an_installs_folder_is_keyed_by_the_packages_installed_beside_it() {
    let catalog = bundled();
    let citeurl = catalog.get("citeurl").expect("citeurl is bundled").clone();
    let planned = |entry: &Entry| {
        let order = plan_install_in(entry, &catalog).unwrap();
        let InstallStep::Command { argv, expected_version, uv_package, files, .. } = order.step else { panic!("{:?}", order.step) };
        (order.version.unwrap(), expected_version, uv_package, argv, files)
    };
    let with = |entry: &Entry, with: Value| {
        let mut raw = entry.raw.read();
        raw["install"]["with"] = with;
        let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
        Entry { id: entry.id.clone(), manifest, raw: raw.into(), package_dir: None }
    };
    assert_eq!(pill_plugin::installer::with_digest(&citeurl.manifest.install.as_ref().unwrap().with), "079c78ed81bd");
    let (version, expected, uv, argv, files) = planned(&citeurl);
    assert_eq!((version.as_str(), expected.as_str(), uv.as_deref()), ("12.0.4+w-079c78ed81bd.py312", "12.0.4", Some("citeurl")));
    assert_eq!(argv, v(&["uv", "tool", "install", "--no-cache", "--python", "3.12", "--no-build", "--with", "markdown==3.11.4", "citeurl==12.0.4"]));
    assert!(files.is_empty(), "no constraints file: {files:?}");
    // Another pin beside it, or one more package: a new folder each.
    assert_eq!(planned(&with(&citeurl, json!(["markdown==3.11.5"]))).0, "12.0.4+w-7cd4b390978f.py312");
    assert_eq!(planned(&with(&citeurl, json!(["markdown==3.11.4", "regex==2026.1.1"]))).0, "12.0.4+w-aa4f52fccef3.py312");
    // None beside it: the version and its Python alone.
    let mut raw = citeurl.raw.read();
    raw["install"].as_object_mut().unwrap().remove("with");
    let bare = Entry { id: citeurl.id.clone(), manifest: IntegrationManifest::from_json(&raw.to_string()).unwrap(), raw: raw.into(), package_dir: None };
    assert_eq!(planned(&bare).0, "12.0.4+py312");
    // A custom manifest, or one that is not built in, may not.
    for (field, value) in [("tier", json!("custom")), ("built_in", json!(false))] {
        let mut raw = citeurl.raw.read();
        raw[field] = value;
        let entry = Entry { id: citeurl.id.clone(), manifest: IntegrationManifest::from_json(&raw.to_string()).unwrap(), raw: raw.into(), package_dir: None };
        assert_eq!(plan_install_in(&entry, &catalog).unwrap_err(), pill_plugin::installer::UV_WITH_BUILT_IN_ONLY, "{field}");
    }
}

#[test]
fn a_helpers_service_is_started_and_stopped_by_its_manifests_own_words() {
    let mut raw = bundled().get("your-browser").unwrap().raw.read();
    raw["auth"]["extension_pair"]["daemon_args"] = json!(["daemon", "start"]);
    raw["auth"]["extension_pair"]["stop_args"] = json!(["daemon", "stop"]);
    let browser = checked(raw);
    let pair = pair_spec_of(&browser, plan_setup(&browser, "studio").unwrap()).unwrap();
    assert_eq!((pair.daemon_args, pair.stop_args), (v(&["daemon", "start"]), v(&["daemon", "stop"])));
    assert_eq!(browser.manifest.auth.extension_pair.as_ref().map(|p| p.stop_args.clone()), Some(v(&["daemon", "stop"])), "the manifest reads them too");
}

// ------------------------------------------------------------ Wave B

/// A release's own caps travel with its download step for an audited
/// built-in (Lean's), on the wire as written; a release that asks none
/// keeps the machine's defaults; a custom manifest, or one that does
/// not say it is built in, asking for them is refused before any
/// machine is told to install.
#[test]
fn a_built_ins_own_release_caps_travel_and_a_custom_ones_are_refused() {
    use pill_proto::integrations_exec::{RELEASE_DOWNLOAD_CEILING, RELEASE_UNPACK_CEILING};
    let catalog = bundled();
    let lean = catalog.get("lean4").expect("lean4 is bundled");
    let order = plan_install(lean).unwrap();
    let InstallStep::Download { max_download_bytes, max_unpacked_bytes, .. } = &order.step else { panic!("{:?}", order.step) };
    let (download, unpacked) = (max_download_bytes.expect("lean4 asks to download more"), max_unpacked_bytes.expect("lean4 asks to unpack more"));
    assert!(download > 512 * 1024 * 1024 && download <= RELEASE_DOWNLOAD_CEILING, "{download}");
    assert!(unpacked > 1024 * 1024 * 1024 && unpacked <= RELEASE_UNPACK_CEILING, "{unpacked}");
    let wire = serde_json::to_value(IntegrationOp::Install { install: order.clone() }).unwrap();
    assert_eq!((wire["install"]["step"]["max_download_bytes"].as_u64(), wire["install"]["step"]["max_unpacked_bytes"].as_u64()), (Some(download), Some(unpacked)), "{wire}");
    assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), IntegrationOp::Install { install: order });
    // Asking none: nothing said on the wire, the machine's defaults hold.
    let docker = plan_install(catalog.get("docker").unwrap()).unwrap();
    assert!(matches!(&docker.step, InstallStep::Download { max_download_bytes: None, max_unpacked_bytes: None, .. }), "{:?}", docker.step);
    let wire = serde_json::to_value(&docker.step).unwrap();
    assert!(wire.get("max_download_bytes").is_none() && wire.get("max_unpacked_bytes").is_none(), "{wire}");
    // The same manifest as a custom one, or one not built in: refused.
    let mut custom = lean.clone();
    custom.manifest.built_in = false;
    custom.manifest.tier = pill_plugin::integration::IntegrationTier::Custom;
    let mut unclaimed = lean.clone();
    unclaimed.manifest.built_in = false;
    let mut custom_tier = lean.clone();
    custom_tier.manifest.tier = pill_plugin::integration::IntegrationTier::Custom;
    for (label, entry) in [("custom", custom), ("not built in", unclaimed), ("custom tier", custom_tier)] {
        assert_eq!(plan_install(&entry).unwrap_err(), pill_plugin::installer::RELEASE_CAPS_BUILT_IN_ONLY, "{label}");
    }
}

/// Platform Enabler E2: a built-in run as `java -jar ./<binary_name>`
/// plans its bare JAR's download (no path in an archive) and links the
/// JAR by its file name; its run pins `-jar` and the JAR first, ahead of
/// the profile's words, and sends no package (its JAR is its install's).
/// A custom plugin's pinned JAR is found in its own package, as a
/// `./script` is.
#[test]
fn a_pinned_jar_plans_its_download_and_runs_first() {
    let catalog = bundled();
    let mut jar = catalog.get("docker").expect("docker is bundled").clone();
    jar.manifest.binary_name = Some("Mustang-CLI-2.27.0.jar".into());
    jar.manifest.runtime.command = Some("java".into());
    jar.manifest.runtime.args = v(&["-jar", "./Mustang-CLI-2.27.0.jar"]);
    let install = jar.manifest.install.as_mut().unwrap();
    install.asset_pattern = None;
    install.asset_patterns.clear();
    let order = plan_install(&jar).unwrap();
    assert_eq!(order.program.as_deref(), Some("Mustang-CLI-2.27.0.jar"));
    let InstallStep::Download { assets, .. } = &order.step else { panic!("{:?}", order.step) };
    assert!(!assets.is_empty() && assets.values().all(|asset| asset.asset_path.is_none() && asset.sha256.len() == 64), "{assets:?}");

    let (fixed, after) = pinned_split("java", &v(&["--config", "x"]), &jar.manifest.runtime.args);
    assert_eq!((fixed, after), (v(&["-jar", "./Mustang-CLI-2.27.0.jar", "--config", "x"]), &[][..]), "the pinned JAR first, ahead of the profile's words");
    let run = plan_run_for_tier(&jar, "default", CapabilityTier::Standard, &v(&["--action", "validate"])).unwrap();
    assert_eq!((run.program.as_str(), run.fixed_args.clone(), run.package_dir.clone()), ("java", v(&["-jar", "./Mustang-CLI-2.27.0.jar"]), None));

    // Any JVM flag ahead of `-jar`, or a JAR outside the package: never run.
    for args in [v(&["-cp", "./x.jar", "-jar", "./Mustang-CLI-2.27.0.jar"]), v(&["-javaagent:./a.jar", "-jar", "./m.jar"]), v(&["-jar", "../m.jar"]), v(&["-jar", "./m.zip"])] {
        let mut bad = jar.clone();
        bad.manifest.runtime.args = args.clone();
        assert!(plan_run_for_tier(&bad, "default", CapabilityTier::Standard, &[]).unwrap_err().contains("runs other programs or code"), "{args:?}");
    }

    // A custom plugin's JAR: in its own package, which the run names.
    let mut custom = jar.clone();
    custom.package_dir = Some("/home/sam/einvoice".into());
    let run = plan_run_for_tier(&custom, "default", CapabilityTier::Standard, &[]).unwrap();
    assert_eq!(run.package_dir.as_deref(), Some("/home/sam/einvoice"));
}

/// `#27644` P2-2: the live install planner keeps pill's own namespace
/// (`dev.pill`, `dev.pill.*`) for built-ins, as the plugin's planner
/// does: a custom entry claiming one, or a built-in's manifest turned
/// custom or unclaimed, is refused before any folder is planned; the
/// built-in itself still plans.
#[test]
fn a_custom_entry_never_plans_under_pill_s_own_id() {
    let catalog = bundled();
    let docker = catalog.get("docker").unwrap();
    assert!(plan_install(docker).is_ok());
    for (id, built_in, tier) in [("dev.pill.github", false, "custom"), ("dev.pill", false, "custom"), ("Dev.Pill.GitHub", false, "custom"), ("dev.pill.docker", true, "custom"), ("dev.pill.docker", false, "open_source_cli")] {
        let mut raw = docker.raw.read();
        raw["id"] = json!(id);
        raw["built_in"] = json!(built_in);
        raw["tier"] = json!(tier);
        let manifest = IntegrationManifest::from_value(raw.clone()).unwrap();
        let entry = Entry { id: "custom-docker".into(), manifest, raw: raw.into(), package_dir: None };
        assert_eq!(plan_install(&entry).unwrap_err(), pill_proto::integrations_exec::reserved_id_refused(), "{id} {built_in} {tier}");
    }
    // Anyone else's id (and its own program name), custom: planned as before.
    let mut raw = docker.raw.read();
    raw["id"] = json!("com.example.docker");
    raw["built_in"] = json!(false);
    raw["tier"] = json!("custom");
    raw["binary_name"] = json!("example-docker");
    raw["runtime"]["command"] = json!("example-docker");
    let manifest = IntegrationManifest::from_value(raw.clone()).unwrap();
    assert!(plan_install(&Entry { id: "custom-docker".into(), manifest, raw: raw.into(), package_dir: None }).is_ok());
}

/// An install is planned from the manifest's pin with the plugin's own
/// planner: a release per platform (its program's path filled in), a
/// package manager's words with the version's folder left for the
/// machine ([`INSTALL_DIR`]), uv checked by its own list, a program on
/// the machine only looked for, a hosted server nothing.
#[test]
fn an_install_is_planned_from_the_manifests_pin() {
    let catalog = bundled();
    let plan = |id: &str| plan_install(catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"))).unwrap();
    let docker = plan("docker");
    assert_eq!((docker.plugin_id.as_str(), docker.program.as_deref(), docker.version.as_deref()), ("dev.pill.docker", Some("docker"), Some("29.10.2")));
    let InstallStep::Download { assets, .. } = &docker.step else { panic!("{:?}", docker.step) };
    let mac = assets.get("darwin_arm64").expect("a release for Apple silicon");
    assert!(mac.url.starts_with("https://") && mac.sha256.len() == 64 && mac.asset_path.as_deref() == Some("docker/docker"), "{mac:?}");
    let gh = plan("github");
    let InstallStep::Download { assets, .. } = &gh.step else { panic!("{:?}", gh.step) };
    assert!(assets.values().all(|asset| asset.asset_path.is_none()), "found by its name in the archive on the machine");
    let vercel = plan("vercel");
    let InstallStep::Command { argv, env, expected_version, uv_package, npm_package, bin_dir, files } = &vercel.step else { panic!("{:?}", vercel.step) };
    assert!(files.is_empty(), "{files:?}");
    assert_eq!(argv[..4], v(&["npm", "install", "--prefix", INSTALL_DIR])[..], "{argv:?}");
    assert!(argv.contains(&"--ignore-scripts".to_owned()) && argv.last().is_some_and(|last| last == &format!("vercel@{expected_version}")), "{argv:?}");
    // #20157 m4b: npm's package travels explicitly, as its own field.
    assert_eq!((uv_package.as_deref(), npm_package.as_deref(), bin_dir.as_deref()), (None, Some("vercel"), Some("node_modules/.bin")));
    assert!(env.get("DO_NOT_TRACK").is_some_and(|v| v == "1"));
    let wire = serde_json::to_value(IntegrationOp::Install { install: vercel.clone() }).unwrap();
    assert_eq!(wire["install"]["step"]["npm_package"], "vercel", "{wire}");
    assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), IntegrationOp::Install { install: vercel });
    let perplexity = plan("perplexity");
    let InstallStep::Command { argv, expected_version, uv_package, npm_package, .. } = &perplexity.step else { panic!("{:?}", perplexity.step) };
    assert_eq!((uv_package.as_deref(), npm_package.as_deref()), (None, Some("@perplexity-ai/mcp-server")));
    assert!(argv.last().is_some_and(|last| last == &format!("@perplexity-ai/mcp-server@{expected_version}")), "{argv:?}");
    let edgar = plan("edgartools");
    let InstallStep::Command { env, uv_package, npm_package, bin_dir, .. } = &edgar.step else { panic!("{:?}", edgar.step) };
    assert_eq!((uv_package.as_deref(), npm_package.as_deref(), bin_dir.as_deref()), (Some("edgartools"), None, Some("bin")));
    assert!(env.get("UV_TOOL_DIR").is_some_and(|dir| dir.starts_with(INSTALL_DIR)), "{env:?}");
    // A uv install's constraints (`#13778`) go as a file of the
    // version's own folder, named by `--constraints`.
    let mut raw = catalog.get("edgartools").unwrap().raw.read();
    raw["install"]["constraints"] = json!(["mcp>=1.0,<2"]);
    let constrained = plan_install(&checked(raw)).unwrap();
    let InstallStep::Command { argv, files, .. } = &constrained.step else { panic!("{:?}", constrained.step) };
    assert_eq!(files.get("constraints.txt").map(String::as_str), Some("mcp>=1.0,<2\n"), "{files:?}");
    let at = argv.iter().position(|word| word == "--constraints").expect("named");
    assert_eq!(argv[at + 1], format!("{INSTALL_DIR}/constraints.txt"));
    let ffmpeg = plan("ffmpeg");
    assert!(matches!(&ffmpeg.step, InstallStep::Command { argv, bin_dir: None, npm_package: None, uv_package: None, .. } if argv[0] == "brew"), "{:?}", ffmpeg.step);
    assert!(matches!(&plan("tailscale").step, InstallStep::PathCheck { program: Some(program), .. } if program == "tailscale"));
    assert!(matches!(plan("notion").step, InstallStep::Remote));
    // It travels as JSON, and reads back the same.
    let wire = serde_json::to_value(IntegrationOp::Install { install: docker.clone() }).unwrap();
    assert_eq!(wire["op"], "install");
    assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), IntegrationOp::Install { install: docker });
}

/// An install planned on Windows goes out as one planned on Unix does:
/// the folder every machine fills in, `/` after it, no drive left; and
/// every built-in's goes out so, from a hub on any system.
#[test]
fn an_installs_words_are_the_same_from_a_hub_on_any_system() {
    let planned = r"C:\{install_dir}";
    for (word, wire) in [
        (r"C:\{install_dir}", "/{install_dir}"),
        (r"C:\{install_dir}\constraints.txt", "/{install_dir}/constraints.txt"),
        (r"C:\{install_dir}/.npmrc.global", "/{install_dir}/.npmrc.global"),
        (r"C:\{install_dir}\a\b", "/{install_dir}/a/b"),
        ("--no-audit", "--no-audit"),
        (r"kept\as\it\is", r"kept\as\it\is"),
    ] {
        assert_eq!(on_the_wire(word.to_owned(), planned).as_deref(), Ok(wire), "{word}");
    }
    for word in [r"--prefix=C:\{install_dir}", r"C:\{install_dir}-other", r"C:\{install_dir}\C:\{install_dir}"] {
        assert!(on_the_wire(word.to_owned(), planned).is_err(), "{word}");
    }
    assert_eq!(on_the_wire(format!("{INSTALL_DIR}/bin"), INSTALL_DIR), Ok(format!("{INSTALL_DIR}/bin")));
    assert!(Path::new(PLANNED_DIR).is_absolute(), "the planner's own guard holds here too");
    let mut commands = 0;
    for entry in bundled().iter() {
        let Ok(InstallOrder { step: InstallStep::Command { argv, env, bin_dir, files, .. }, .. }) = plan_install(entry) else { continue };
        commands += 1;
        for word in argv.iter().chain(env.values()).chain(bin_dir.iter()).chain(files.keys()) {
            assert!(!word.contains('\\') && !word.contains("C:"), "{}: {word}", entry.id);
            assert!(!word.contains("{install_dir}") || word.starts_with(INSTALL_DIR), "{}: {word}", entry.id);
        }
    }
    assert!(commands > 5, "{commands}");
}

/// A3b-2 Review 2: a profile's way in and values are checked against its
/// manifest when it is saved; one the hub does not know (a custom
/// integration) is held to one line of plain text alone.
#[test]
fn a_profiles_values_are_checked_against_its_manifest_when_saved() {
    let catalog = bundled();
    let fields = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> { pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect() };
    let aws = catalog.get("aws").unwrap();
    assert!(check_profile_values_of(aws, None, &fields(&[("access_key_id", "AKIAEXAMPLE")])).is_ok());
    assert!(check_profile_values_of(aws, None, &BTreeMap::new()).is_ok(), "nothing given: a profile from before");
    assert!(check_profile_values_of(aws, None, &fields(&[("bogus", "x")])).unwrap_err().contains("not a field"));
    assert!(check_profile_values_of(aws, None, &fields(&[("access_key_id", "AKIA\rX")])).is_err(), "a control character");
    assert!(check_profile_values_of(aws, None, &fields(&[("secret_access_key", "x")])).is_err(), "a secret is never a field");
    assert!(check_profile_values_of(aws, Some("nope"), &BTreeMap::new()).unwrap_err().contains("ways in"));
    let calendars = catalog.get("vdirsyncer").unwrap();
    assert!(check_profile_values_of(calendars, Some("nextcloud"), &fields(&[("server", "https://cloud.example.com"), ("username", "octo")])).is_ok());
    assert!(check_profile_values_of(calendars, Some("nextcloud"), &fields(&[("server", "http://127.0.0.1"), ("username", "octo")])).is_err(), "a url field is a public https address");
    // A hosted server that is the member's own (Splunk): its address,
    // filled in as the hub will call it, is checked when it is saved.
    let splunk = catalog.get("splunk").unwrap();
    assert!(check_profile_values_of(splunk, None, &fields(&[("endpoint", "https://acme.splunkcloud.com:8089/services/mcp")])).is_ok());
    assert!(check_profile_values_of(splunk, None, &fields(&[("endpoint", "acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp")])).is_ok(), "https:// may be left out");
    assert!(check_profile_values_of(splunk, None, &BTreeMap::new()).unwrap_err().contains("required"), "its server is required");
    for inside in ["https://10.0.0.5:8089/services/mcp", "https://169.254.169.254:8089/services/mcp", "https://[::1]:8089/services/mcp", "https://splunk:8089/services/mcp", "https://splunk.local:8089/services/mcp"] {
        assert!(check_profile_values_of(splunk, None, &fields(&[("endpoint", inside)])).is_err(), "{inside}");
    }
    // Not in the hub's catalog: one line of plain text, any field.
    assert!(check_profile_values(&catalog, "custom-tool", Some("anything"), &fields(&[("region", "eu-1")])).is_ok());
    assert!(check_profile_values(&catalog, "custom-tool", None, &fields(&[("region", "eu\n1")])).is_err());
    assert!(check_profile_values(&catalog, "custom-tool", None, &fields(&[("region", "eu\u{2028}1")])).is_err());
}

/// A plugin of the owner's own that seeds its folder is told the same
/// way: the client's roster knows nothing of it.
#[test]
fn a_plugin_of_ones_own_is_given_its_account_fields() {
    let mut raw = bundled().get("vdirsyncer").unwrap().raw.read();
    raw["id"] = json!("com.example.calendars");
    let mut entry = bundled().get("vdirsyncer").unwrap().clone();
    (entry.manifest, entry.raw, entry.package_dir) = (IntegrationManifest::from_value(raw.clone()).unwrap(), raw.into(), Some("/home/me/calendars".into()));
    assert_eq!(catalog_entry(&entry)["profiles"]["account_fields"]["nextcloud"], json!(["server", "username"]));
    // One with no seeded file says none.
    assert!(catalog_entry(bundled().get("github").unwrap())["profiles"].get("account_fields").is_none());
}

/// `itm_01MA7KBN3MNKNZXSTJW38FBPSA`: a new profile whose way in signs in
/// (a QR, a key, a device code) starts unchecked through the hub's way
/// in, whatever the caller sent: never "Connected" before a check of it
/// passes. One with nothing to sign in to (`none`) starts `ok`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_profile_that_signs_in_starts_unchecked_until_a_check_passes() {
    use pill_proto::{Envelope, IntegrationConnect, IntegrationProfileAdd, IntegrationTier, Output, ProfileAuthState};
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("pill-hub-integrations-unchecked-{}-{}", std::process::id(), crate::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let actor = Actor::Member { member: owner };
    let add = |integration: &str, provider: Option<&str>| {
        Command::IntegrationProfileAdd(IntegrationProfileAdd {
            integration_id: integration.into(),
            name: "Work".into(),
            slug: None,
            account_label: String::new(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::ReadOnly,
            git: None,
            provider: provider.map(Into::into),
            fields: Default::default(),
            // The caller's word never lets one in as `ok`.
            start_unchecked: false,
        })
    };
    async fn state(hub: &crate::Hub, applied: pill_proto::Applied) -> (String, ProfileAuthState) {
        let Output::Created { row } = applied.output else { panic!("{:?}", applied.output) };
        let id = row.id.clone();
        let found = hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().expect("the profile");
        (row.id, found.auth_state)
    }
    for (integration, provider, starts) in [("wacli", None, ProfileAuthState::Unchecked), ("stripe-link", Some("payments"), ProfileAuthState::Unchecked), ("comfyui", None, ProfileAuthState::Ok)] {
        let connect = Command::IntegrationConnect(IntegrationConnect { integration_id: integration.into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: provider.map(Into::into), vault: None, enabled: None, capability_tiers: Vec::new() });
        hub.record.apply(Envelope::new(format!("connect-{integration}"), actor.clone(), connect)).await.unwrap();
        let applied = hub.way.apply(Envelope::new(format!("add-{integration}"), actor.clone(), add(integration, provider))).await.unwrap_or_else(|why| panic!("{integration}: {why:?}"));
        let (id, got) = state(&hub, applied).await;
        assert_eq!(got, starts, "{integration}");
        assert_eq!(super::starts_unchecked(catalog(), integration, provider), starts == ProfileAuthState::Unchecked, "{integration}");
        if got == ProfileAuthState::Unchecked {
            // A check that passes signs it in.
            let entry = catalog().get(integration).expect("shipped").clone();
            let profile = hub.record.read({ let id = id.clone(); move |store| store.find::<IntegrationProfileRow>(&id) }).await.unwrap().unwrap();
            keep_check(&hub.way, &entry, &profile, &IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
            let after = hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap();
            assert_eq!(after.auth_state, ProfileAuthState::Ok, "{integration}");
        }
    }
    assert!(!super::starts_unchecked(catalog(), "no-such-integration", None), "one the catalog does not know starts as the record says");
}

/// No machine is one a thread in an Isolated VM may set an integration
/// up on, nor one for a thread kept as strictly (on an Agent-Managed
/// server, helping either, or helping one that is not there) or that the
/// record does not hold, past [`setup_thread_owner`]'s own refusal; one
/// on the machine, or in a cloud sandbox, gets as far as the machine
/// being away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_machine_is_a_vm_threads_to_set_an_integration_up_on() {
    use pill_proto::{Envelope, Output};
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("pill-hub-integrations-vm-node-{}-{}", std::process::id(), crate::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let actor = Actor::Member { member: owner };
    let created = |applied: pill_proto::Applied| match applied.output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) });
    let node: NodeId = created(hub.record.apply(Envelope::new("pair", actor.clone(), pair)).await.unwrap()).parse().unwrap();
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() };
    hub.record.apply(Envelope::new("vm", Actor::Hub, Command::HubNodeVmReported(pill_proto::command::NodeVmReported { node: node.clone(), report }))).await.unwrap();
    let mut threads = Vec::new();
    for kind in ["vm", "node"] {
        let create: Command = serde_json::from_value(json!({ "name": "thread.create", "args": { "title": kind, "target": format!("{kind}:{node}") } })).unwrap();
        let id: ThreadId = created(hub.record.apply(Envelope::new(format!("thread-{kind}"), actor.clone(), create)).await.unwrap()).parse().unwrap();
        threads.push(id);
    }
    let said = |thread: ThreadId| {
        let (way, node) = (hub.way.clone(), node.clone());
        async move { super::node_for_thread(&way, &thread, &node).await.unwrap_err().to_string() }
    };
    let refused = "is no machine this thread may set an integration up on";
    assert!(said(threads[0].clone()).await.contains(refused));
    assert!(said("thr_01JD0000000000000000000099".parse().unwrap()).await.contains(refused), "a thread the record does not hold");
    assert!(said(threads[1].clone()).await.contains("is away"), "on the machine: let through to it");
    // Seen or not, whether it is connected: this one never was.
    for (thread, sees) in [(threads[0].clone(), false), ("thr_01JD0000000000000000000099".parse().unwrap(), false), (threads[1].clone(), true)] {
        assert_eq!(super::node_visible_to_thread(&hub.way, &thread, &node).await, Ok(sees), "{thread}");
    }
    // The rest by their rows, as each is kept.
    let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: "Staging".into(), public_key: format!("sha256:{}", "2b".repeat(32)) });
    let server = created(hub.record.apply(Envelope::new("pair-server", actor.clone(), pair)).await.unwrap());
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let patch = |table: &str, id: &str, with: Value| {
        assert_eq!(raw.execute(&format!("UPDATE {table} SET body = json_patch(body, ?1) WHERE id = ?2"), [with.to_string().as_str(), id]).unwrap(), 1, "{table} {id}");
    };
    patch("r_node", &server, json!({ "agent_managed": { "integration_id": "hetzner-cloud", "integration_name": "Hetzner Cloud", "profile_id": "ipf_01M9A5T4XQ0S44Q5BAK8ENDVZC", "label": "Staging", "created_at": 1 } }));
    let on_server = json!({ "node": server, "target": format!("node:{server}") });
    let helps = |thread: &str| json!({ "parent": { "thread": thread, "as": "helper" } });
    let mut served = None;
    for (what, with, sees) in [
        ("on a server", on_server, false),
        ("helps one on a server", json!(null), false),
        ("helps one in a VM", helps(threads[0].as_str()), false),
        ("helps one not there", helps("thr_01JD0000000000000000000099"), false),
        ("helps one on the machine", helps(threads[1].as_str()), true),
        ("in a cloud sandbox", json!({ "target": "sandbox:auto" }), true),
    ] {
        let create: Command = serde_json::from_value(json!({ "name": "thread.create", "args": { "title": what, "target": format!("node:{node}") } })).unwrap();
        let id: ThreadId = created(hub.record.apply(Envelope::new(format!("thread-{}", what.replace(' ', "-")), actor.clone(), create)).await.unwrap()).parse().unwrap();
        let with = if with.is_null() { helps(served.as_ref().map(ThreadId::as_str).unwrap()) } else { with };
        patch("r_thread", id.as_str(), with);
        assert_eq!(super::node_visible_to_thread(&hub.way, &id, &node).await, Ok(sees), "{what}");
        served.get_or_insert(id);
    }
}

/// What a host's check of `profile`, begun where it stands now, found:
/// kept as the hub keeps it ([`super::super::checked`]).
async fn keep_check(way: &WayIn, entry: &Entry, profile: &IntegrationProfileRow, probed: &IntegrationResult) {
    let (of, row) = (entry.clone(), profile.clone());
    let at = way.record.read(move |store| health::checked_at(store, &of, &row)).await.unwrap();
    let node = at.node.clone().unwrap_or_else(|| "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap());
    let target = super::Target { entry: entry.clone(), row: Some(profile.clone()), node, at: Some(at), planned: super::Planned::Profile(profile.id.clone()) };
    super::super::checked(way, &target, probed).await;
}

/// Two checks of one profile in the same millisecond are two state
/// changes, each kept under an id of its own (a ULID, never the clock
/// alone): the second is never refused as a replay of the first
/// (`already used for a different command`) nor its change dropped,
/// and no clock is moved on between them (IC-3 Review 2 M-c).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_checks_in_one_millisecond_are_both_kept() {
    use crate::Clock;
    use pill_proto::{Envelope, IntegrationConnect, IntegrationProfileAdd, IntegrationTier, Output, ProfileAuthState};
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("pill-hub-integrations-checked-{}-{}", std::process::id(), crate::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let actor = Actor::Member { member: owner };
    let connect = Command::IntegrationConnect(IntegrationConnect { integration_id: "aws".into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() });
    hub.record.apply(Envelope::new("connect", actor.clone(), connect)).await.unwrap();
    let add = Command::IntegrationProfileAdd(IntegrationProfileAdd {
        start_unchecked: false,
        integration_id: "aws".into(),
        name: "Work".into(),
        slug: None,
        account_label: "octo".into(),
        host: None,
        node: None,
        capability_tier: CapabilityTier::Standard,
        git: None,
        provider: None,
        fields: Default::default(),
    });
    let id = match hub.record.apply(Envelope::new("add", actor, add)).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    async fn row(hub: &crate::Hub, id: String) -> IntegrationProfileRow {
        hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().expect("the profile")
    }
    let entry = catalog().get("aws").expect("shipped").clone();
    let before = clock.now();
    let profile = row(&hub, id.clone()).await;
    let failed = IntegrationResult::Probed { found: true, ok: false, reason: Some("its test failed: ExpiredToken".into()) };
    keep_check(&hub.way, &entry, &profile, &failed).await;
    assert_eq!(row(&hub, id.clone()).await.auth_state, ProfileAuthState::Expired);
    let passed = IntegrationResult::Probed { found: true, ok: true, reason: None };
    keep_check(&hub.way, &entry, &profile, &passed).await;
    assert_eq!(clock.now(), before, "the same millisecond throughout");
    let after = row(&hub, id).await;
    assert_eq!((after.auth_state, after.last_tested_at), (ProfileAuthState::Ok, Some(before)), "the second check is kept too: {after:?}");
}

/// Wave 2C: a move through the hub's way in makes a profile that signs
/// in not checked yet, whatever the caller sent (`reset_unchecked`):
/// its connection's machine moved under it, or its own machine named.
/// A way in that signs in to nothing (ComfyUI) keeps its state. A
/// hosted server with nothing to sign in to (CoinGecko) starts not
/// checked yet, never "Connected" before its handshake answers, and its
/// machine named moves nothing of it: the hub calls it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_move_makes_a_signed_in_profile_not_checked_yet_and_a_keyless_hosted_one_starts_so() {
    use pill_proto::{Envelope, IntegrationConnect, IntegrationProfileAdd, IntegrationTier, Output, ProfileAuthState};
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("pill-hub-integrations-moved-{}-{}", std::process::id(), crate::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let actor = Actor::Member { member: owner };
    let created = |applied: pill_proto::Applied| match applied.output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let mut machines = Vec::new();
    for (name, key) in [("Mac", "1a"), ("Studio", "2b")] {
        let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) });
        let id: NodeId = created(hub.record.apply(Envelope::new(format!("pair-{name}"), actor.clone(), pair)).await.unwrap()).parse().unwrap();
        machines.push(id);
    }
    let (mac, studio) = (machines[0].clone(), machines[1].clone());
    let mut connections = BTreeMap::new();
    for (integration, on) in [("wacli", Some(&mac)), ("comfyui", Some(&mac)), ("coingecko", None)] {
        let connect = Command::IntegrationConnect(IntegrationConnect { integration_id: integration.into(), tier: IntegrationTier::OpenSourceCli, default_node: on.cloned(), way: None, vault: None, enabled: None, capability_tiers: Vec::new() });
        connections.insert(integration, created(hub.record.apply(Envelope::new(format!("connect-{integration}"), actor.clone(), connect)).await.unwrap()));
    }
    let add = |integration: &str| {
        Command::IntegrationProfileAdd(IntegrationProfileAdd {
            integration_id: integration.into(),
            name: "Work".into(),
            slug: None,
            account_label: String::new(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::ReadOnly,
            git: None,
            provider: None,
            fields: Default::default(),
            start_unchecked: false,
        })
    };
    async fn row(hub: &crate::Hub, id: &str) -> IntegrationProfileRow {
        let id = id.to_owned();
        hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().expect("the profile")
    }
    // Checked as a passing test leaves it: signed in.
    async fn passed(hub: &crate::Hub, integration: &str, id: &str) {
        let entry = catalog().get(integration).expect("shipped").clone();
        let profile = row(hub, id).await;
        keep_check(&hub.way, &entry, &profile, &IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
        assert_eq!(row(hub, id).await.auth_state, ProfileAuthState::Ok, "{integration}");
    }
    let mut profiles = BTreeMap::new();
    for integration in ["wacli", "comfyui", "coingecko"] {
        let id = created(hub.way.apply(Envelope::new(format!("add-{integration}"), actor.clone(), add(integration))).await.unwrap_or_else(|why| panic!("{integration}: {why:?}")));
        profiles.insert(integration, id);
    }
    async fn state_of(hub: &crate::Hub, profiles: &BTreeMap<&str, String>, integration: &str) -> ProfileAuthState {
        row(hub, &profiles[integration]).await.auth_state
    }
    async fn send(hub: &crate::Hub, actor: &Actor, n: &str, command: Command) -> Result<pill_proto::Applied, Rejected> {
        hub.way.apply(Envelope::new(format!("move-{n}"), actor.clone(), command)).await
    }
    // A hosted server with nothing to sign in to: not checked yet, until
    // its handshake answers.
    assert!(super::starts_unchecked(catalog(), "coingecko", None));
    assert_eq!(state_of(&hub, &profiles, "coingecko").await, ProfileAuthState::Unchecked);
    assert_eq!(state_of(&hub, &profiles, "comfyui").await, ProfileAuthState::Ok, "a tool with nothing to sign in to starts ok, as before");
    for integration in ["wacli", "coingecko"] {
        passed(&hub, integration, &profiles[integration]).await;
    }

    // The connection's machine moved: its profile that signs in, and
    // follows it, is not checked yet; ComfyUI's is as it was.
    for integration in ["wacli", "comfyui"] {
        let update: pill_proto::IntegrationUpdate = serde_json::from_value(json!({ "connection": connections[integration], "default_node": studio })).unwrap();
        send(&hub, &actor, format!("connection-{integration}").as_str(), Command::IntegrationUpdate(update)).await.unwrap_or_else(|why| panic!("{integration}: {why:?}"));
    }
    assert_eq!(state_of(&hub, &profiles, "wacli").await, ProfileAuthState::Unchecked, "its sign-in is on the Mac");
    assert_eq!(state_of(&hub, &profiles, "comfyui").await, ProfileAuthState::Ok);

    // Its own machine named: the Mac, where it no longer ran.
    passed(&hub, "wacli", &profiles["wacli"]).await;
    for integration in ["wacli", "comfyui", "coingecko"] {
        let update: pill_proto::IntegrationProfileUpdate = serde_json::from_value(json!({ "profile": profiles[integration], "node": mac })).unwrap();
        assert!(!update.reset_unchecked, "the caller's word is none");
        send(&hub, &actor, format!("profile-{integration}").as_str(), Command::IntegrationProfileUpdate(update)).await.unwrap_or_else(|why| panic!("{integration}: {why:?}"));
    }
    assert_eq!(state_of(&hub, &profiles, "wacli").await, ProfileAuthState::Unchecked, "moved to the Mac");
    assert_eq!(state_of(&hub, &profiles, "comfyui").await, ProfileAuthState::Ok);
    assert_eq!(state_of(&hub, &profiles, "coingecko").await, ProfileAuthState::Ok, "a hosted server's machine moves nothing of it");
    // Named again as it is: nothing moves.
    passed(&hub, "wacli", &profiles["wacli"]).await;
    let update: pill_proto::IntegrationProfileUpdate = serde_json::from_value(json!({ "profile": profiles["wacli"], "node": mac })).unwrap();
    let again = send(&hub, &actor, "profile-wacli-again", Command::IntegrationProfileUpdate(update)).await.unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    assert_eq!(state_of(&hub, &profiles, "wacli").await, ProfileAuthState::Ok);

    // Given another slug: its machine kept its sign-in under the old one. A
    // hosted server's is the hub's own, whatever its slug.
    let renames = async |integration: &str, slug: &str| {
        let update: pill_proto::IntegrationProfileUpdate = serde_json::from_value(json!({ "profile": profiles[integration], "slug": slug })).unwrap();
        send(&hub, &actor, &format!("rename-{integration}-{slug}"), Command::IntegrationProfileUpdate(update)).await.unwrap_or_else(|why| panic!("{integration}: {why:?}"));
    };
    let slug = row(&hub, &profiles["wacli"]).await.slug;
    renames("wacli", &slug).await;
    assert_eq!(state_of(&hub, &profiles, "wacli").await, ProfileAuthState::Ok, "named as it is");
    for integration in ["wacli", "comfyui", "coingecko"] {
        renames(integration, "renamed").await;
    }
    assert_eq!(state_of(&hub, &profiles, "wacli").await, ProfileAuthState::Unchecked, "renamed");
    assert_eq!(state_of(&hub, &profiles, "comfyui").await, ProfileAuthState::Ok);
    assert_eq!(state_of(&hub, &profiles, "coingecko").await, ProfileAuthState::Ok, "a hosted server's sign-in goes by no slug");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A way in by a pasted code beside one by a key
/// (`itm_01MAFTE56ABRZE8T5AX5J95TVV`): a profile from before the two
/// still signs in with its key, and none moves from one to the other,
/// where the old way's sign-in would go on. No built-in has both.
#[test]
fn a_pasted_codes_profile_and_a_keys_never_trade_ways() {
    let mut raw = bundled().get("gcp").expect("gcp").raw.read();
    let mut account = raw["auth"].clone();
    account.as_object_mut().unwrap().extend([("id".to_owned(), json!("browser")), ("name".to_owned(), json!("Account"))]);
    raw["auth"] = json!({
        "legacy_provider": "key",
        "providers": [account, { "id": "key", "name": "Key", "flow": "api_key_guided", "secrets": [{ "name": "key", "env": "EXAMPLE_KEY_FILE", "label": "Key file", "kind": "file", "create_url": "https://example.com/keys" }], "test_args": ["projects", "list"] }],
    });
    let entry = &checked(raw);
    let id = entry.id.as_str();
    let (account, legacy, key_row) = (with_values(1, id, Some("browser"), &[]), with_values(2, id, None, &[]), with_values(3, id, Some("key"), &[]));
    assert!(signing_way(entry, Some(&account), None).unwrap().pastes_code());
    assert!(signing_way(entry, None, Some("browser")).unwrap().pastes_code());
    assert!(!signing_way(entry, Some(&legacy), None).unwrap().pastes_code(), "read as its key");
    assert_eq!(entry.provider_of(Some(&legacy)), Some("key"));
    // A key is what the older profile's runs require; an account's
    // require none, and are never given one it did not keep.
    assert_eq!(plan_owner_step_for(entry, Some(&legacy), OwnerStep::Probe).unwrap().file_secret_envs, v(&["EXAMPLE_KEY_FILE"]));
    assert!(!plan_owner_step_for(entry, Some(&account), OwnerStep::Probe).unwrap().required_secret_envs.contains(&"EXAMPLE_KEY_FILE".to_owned()));
    for (row, to) in [(&account, Some("key")), (&account, None), (&key_row, Some("browser")), (&legacy, Some("browser"))] {
        assert!(provider_switch_ok(entry, row, to).unwrap_err().contains("add another profile"), "{to:?}");
    }
    assert_eq!(provider_switch_ok(entry, &account, Some("browser")), Ok(()));
    assert_eq!(provider_switch_ok(entry, &legacy, Some("key")), Ok(()), "the same way, named");
}

/// Google Cloud and Firebase (`itm_01MAFTE56ABRZE8T5AX5J95TVV`): a
/// Google account, their one way in, its steps planned as the manifest
/// says them and the code left as its placeholder for the hosting
/// machine. A profile that signed in with a key before is read as an
/// account's: its runs ask for no key and are given none.
#[test]
fn a_google_account_signs_in_by_a_pasted_code() {
    let catalog = bundled();
    let (gcp, firebase) = (catalog.get("gcp").expect("gcp"), catalog.get("firebase").expect("firebase"));
    for (entry, key) in [(gcp, "CLOUDSDK_AUTH_CREDENTIAL_FILE_OVERRIDE"), (firebase, "GOOGLE_APPLICATION_CREDENTIALS")] {
        let id = entry.id.as_str();
        let row = with_values(1, id, None, &[]);
        assert!(signing_way(entry, Some(&row), None).unwrap().pastes_code() && signing_way(entry, None, None).unwrap().pastes_code(), "{id}");
        assert!(signing_way(entry, None, Some("service_account")).is_none(), "{id}: no other way");
        let probe = plan_owner_step_for(entry, Some(&row), OwnerStep::Probe).unwrap();
        assert!([&probe.secret_envs, &probe.file_secret_envs, &probe.required_secret_envs].iter().all(|envs| !envs.contains(&key.to_owned())), "{id}: {probe:?}");
    }
    let login = plan_owner_step(gcp, DEFAULT_PROFILE, None, OwnerStep::Login).unwrap();
    assert_eq!(login.argv, v(&["auth", "login", "--no-launch-browser", "--force"]));
    assert!(!login.terminal, "on pipes: its code is written to one");
    assert!(plan_owner_step(gcp, DEFAULT_PROFILE, None, OwnerStep::LoginComplete).unwrap_err().contains("login_complete_args"), "gcloud has no second step");
    assert_eq!(plan_owner_step(gcp, DEFAULT_PROFILE, None, OwnerStep::Logout).unwrap().argv, v(&["auth", "revoke", "--all"]));
    assert_eq!(plan_owner_step(firebase, DEFAULT_PROFILE, None, OwnerStep::Login).unwrap().argv, v(&["login", "--no-localhost"]));
    let complete = plan_owner_step(firebase, DEFAULT_PROFILE, None, OwnerStep::LoginComplete).unwrap();
    assert_eq!(complete.argv, v(&["login", "{code}"]), "filled in on the machine alone");
    assert_eq!(owner_step_code_slot(&complete.argv), Ok((1, false)));
    // Agents never sign in, out or as another account, nor through the
    // program's own MCP server, whose core tools sign in and out.
    for words in [&["login"][..], &["login", "abc"], &["login:add"], &["login:list"], &["login:use", "a@example.com"], &["login:ci"], &["logout"], &["mcp"], &["experimental:mcp"], &["mcp", "--only", "core"], &["--json", "MCP"], &["projects:list", "--account", "a@example.com"], &["projects:list", "--token=x"]] {
        assert!(plan_run(firebase, "work", &v(words)).is_err(), "{words:?}");
    }
    assert!(plan_run(firebase, "work", &v(&["projects:list", "--json"])).is_ok());
}

/// Flighty's one-click sign-in (`itm_01MA50PFGAF2FQVRDQZ6010EBE`): an
/// app's sign-in is read only for a built-in's way that names an
/// importer, as its one secret, its variable the importer's own; an
/// older pasted-token profile may be refreshed from the app by naming
/// that way, since both keep the same secret.
#[test]
fn a_secret_import_is_a_built_ins_app_way_alone() {
    use pill_proto::integrations_exec::LocalSecretSource;
    let catalog = bundled();
    let flighty = catalog.get("flighty").expect("shipped");
    let app = with_values(1, "flighty", Some("macos_app"), &[]);
    let order = plan_secret_import(flighty, Some(&app), None).unwrap();
    assert_eq!(order, SecretImportOrder { source: LocalSecretSource::FlightyMacosApp, name: "token".into(), env: "FLIGHTY_TOKEN".into(), pattern: Some(r"^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$".into()) });
    assert_eq!(plan_secret_import(flighty, Some(&app), Some("macos_app")).unwrap(), order);
    // A pasted-token profile, and one kept from before its ways in
    // (`legacy_provider: token`): never read on their own way, read
    // from the app when that way is named.
    for row in [with_values(2, "flighty", Some("token"), &[]), with_values(3, "flighty", None, &[])] {
        assert!(plan_secret_import(flighty, Some(&row), None).unwrap_err().contains("paste"), "{row:?}");
        assert_eq!(plan_secret_import(flighty, Some(&row), Some("macos_app")).unwrap(), order);
    }
    assert!(plan_secret_import(flighty, Some(&app), Some("nope")).is_err());
    assert!(plan_secret_import(flighty, Some(&app), Some("token")).unwrap_err().contains("paste"));
    // Another built-in names no importer.
    assert!(plan_secret_import(catalog.get("github").unwrap(), None, None).is_err());
    // Never a manifest that is not built in, nor one of the owner's
    // own plugins, whatever it says.
    let mut custom = flighty.clone();
    custom.manifest.built_in = false;
    assert!(plan_secret_import(&custom, Some(&app), None).unwrap_err().contains("built-in"));
    let mut plugin = flighty.clone();
    plugin.package_dir = Some("/Users/x/flighty".into());
    assert!(plan_secret_import(&plugin, Some(&app), None).unwrap_err().contains("built-in"));
}

/// An account's name a machine says is shown clean, and never one that
/// looks like a token.
#[test]
fn an_account_name_a_machine_says_is_shown_clean() {
    assert_eq!(shown_account_label("  Ada\u{0}  Lovelace\u{202E} ").as_deref(), Some("Ada Lovelace"));
    assert_eq!(shown_account_label(&"y".repeat(300)).map(|label| label.chars().count()), Some(pill_proto::integrations_exec::ACCOUNT_LABEL_MOST));
    assert_eq!(shown_account_label("Dr. J. Smith").as_deref(), Some("Dr. J. Smith"));
    for dropped in ["", " \n", "eyJhbGciOiJIUzI1NiJ9.eyJ4IjoxfQ.c2ln", "a.b.c"] {
        assert_eq!(shown_account_label(dropped), None, "{dropped:?}");
    }
}

/// A hub with GitHub connected on a machine, and its `Work` profile.
async fn wiped_hub(name: &str) -> (PathBuf, crate::Hub, Actor, NodeId, IntegrationProfileRow) {
    wiped_hub_of(name, "work").await
}

/// The same, its profile under `slug`.
async fn wiped_hub_of(name: &str, slug: &str) -> (PathBuf, crate::Hub, Actor, NodeId, IntegrationProfileRow) {
    let (dir, hub, actor, node) = connected_hub(name).await;
    let row = add_slugged(&hub, &actor, "add", slug).await;
    (dir, hub, actor, node, row)
}

/// The same, with no profile.
async fn connected_hub(name: &str) -> (PathBuf, crate::Hub, Actor, NodeId) {
    let (dir, hub, actor) = crate::remote_mcp_oauth::tests::a_hub(name, None).await;
    let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) });
    let node: NodeId = match hub.record.apply(pill_proto::Envelope::new("pair", actor.clone(), pair)).await.unwrap().output {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    send_wiped(&hub, &actor, "connect", json!({ "name": "integration.connect", "args": { "integration_id": "github", "default_node": node } })).await;
    (dir, hub, actor, node)
}

async fn add_wiped(hub: &crate::Hub, actor: &Actor, id: &str) -> IntegrationProfileRow {
    add_slugged(hub, actor, id, "work").await
}

async fn add_slugged(hub: &crate::Hub, actor: &Actor, id: &str, slug: &str) -> IntegrationProfileRow {
    send_wiped(hub, actor, id, json!({ "name": "integration.profile_add", "args": { "integration_id": "github", "name": "Work", "slug": slug, "capability_tier": "standard" } })).await;
    hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "github").unwrap()
}

/// The wipe `integration.profile_remove` leaves to do, the profile gone.
async fn removed_wiped(hub: &crate::Hub, actor: &Actor, row: &IntegrationProfileRow) -> Wipe {
    let remove = json!({ "name": "integration.profile_remove", "args": { "profile": row.id } });
    let command: Command = serde_json::from_value(remove.clone()).unwrap();
    let target = hub.record.read(move |store| wipe_targets(store, &command, &[])).await.unwrap().remove(0);
    send_wiped(hub, actor, "remove", remove).await;
    Wipe { said: LeftAlert { name: "GitHub".into(), machine: "Studio".into(), alert_id: hub.way.command_id("integration-wipe-failed", &target.id) }, target }
}

/// Its first turn, as a removal takes it.
async fn removal_of(hub: &crate::Hub, wipe: &Wipe) -> Option<Removal> {
    let (files, key) = (hub.way.files().unwrap(), wipe.target.key());
    let turn = files.wipe_turn(&key).await;
    Some(Removal { turn: Some(turn), number: files.mark_unwiped(&key) })
}

/// One wipe on its own, and what is told of it, as [`wipe_profiles`] does.
async fn wipe_or_tell<F: std::future::Future<Output = Result<IntegrationResult, String>>>(files: &std::sync::Arc<crate::files::Files>, record: &crate::record::Record, wipe: &Wipe, removal: Option<Removal>, backoff: &[Duration], ask: impl Fn(IntegrationOp) -> F) {
    if let Err(why) = wipe_one(files, record, wipe, removal, backoff, ask).await {
        let again = Wipe { target: wipe.target.clone(), said: wipe.said.clone() };
        tell_not_wiped(record, &[(again, why)]).await;
    }
}

async fn told_wiped(hub: &crate::Hub) -> Vec<String> {
    use pill_proto::assistant::{A2aKind, A2aMessage, A2aParty};
    let all = hub.record.read(|store| store.all::<A2aMessage>()).await.unwrap();
    all.into_iter().filter(|m| m.from == A2aParty::Hub && m.to == A2aParty::Owner && m.kind == A2aKind::Alert).map(|m| m.text).collect()
}

/// A machine that answers each wipe with the next of `said`, and how
/// often it was asked.
async fn wipe_answered(hub: &crate::Hub, wipe: &Wipe, said: Vec<Result<IntegrationResult, String>>) -> usize {
    answered_for(hub, wipe, removal_of(hub, wipe).await, said).await
}

/// [`wipe_answered`] of a removal's, or of a profile that is there still.
async fn answered_for(hub: &crate::Hub, wipe: &Wipe, removal: Option<Removal>, said: Vec<Result<IntegrationResult, String>>) -> usize {
    let (said, asked) = (std::cell::RefCell::new(said.into_iter()), std::cell::Cell::new(0));
    let (said, count) = (&said, &asked);
    wipe_or_tell(hub.way.files().unwrap(), &hub.record, wipe, removal, &[Duration::ZERO; 2], |op| {
        assert_eq!(op, IntegrationOp::ProfileWipe { integration_id: "github".into(), profile: "work".into() });
        count.set(count.get() + 1);
        let next = said.borrow_mut().next().expect("asked no more than this");
        async move { next }
    })
    .await;
    asked.get()
}

fn wipe_refused(why: &str) -> Result<IntegrationResult, String> {
    Ok(IntegrationResult::Refused { reason: why.into() })
}

const WIPED: IntegrationResult = IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true, left: None };

const NOTHING_THERE: IntegrationResult = IntegrationResult::ProfileWiped { removed_secrets: false, removed_profile_dir: false, left: None };

/// A removed profile's machine that refuses once, or is away a moment,
/// is asked again, and nobody is told. One that goes on refusing is told
/// of once, by name, with why and none of its secrets.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wipe_refused_is_tried_again_then_told_to_the_owners_assistant() {
    let (dir, hub, actor, node, row) = wiped_hub("wipe-told").await;
    let wipe = removed_wiped(&hub, &actor, &row).await;
    assert!(wipe.target.node == node && wipe.target.alert_assistant);
    assert_eq!(wipe_answered(&hub, &wipe, vec![Ok(WIPED)]).await, 1);
    assert_eq!(wipe_answered(&hub, &wipe, vec![wipe_refused("busy"), Ok(WIPED)]).await, 2);
    assert_eq!(wipe_answered(&hub, &wipe, vec![Err("Studio is away".into()), wipe_refused("busy"), Ok(WIPED)]).await, 3);
    assert_eq!(told_wiped(&hub).await, Vec::<String>::new());

    let key = format!("ghp_{}", "a1B2".repeat(9));
    let last = format!("what earlier sign-ins left on this machine\ncould not be listed: {key}");
    assert_eq!(wipe_answered(&hub, &wipe, vec![Err("Studio is away".into()), wipe_refused("busy"), wipe_refused(&last)]).await, 3);
    let told = told_wiped(&hub).await;
    assert_eq!(told.len(), 1, "{told:?}");
    for said in ["GitHub \u{b7} work", "from Studio", "Why: what earlier sign-ins left on this machine could not be listed"] {
        assert!(told[0].contains(said), "{said}: {}", told[0]);
    }
    assert!(!told[0].contains(&key), "{}", told[0]);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A Windows machine that could not delete a file of the profile's puts it
/// aside and says so, and has nothing under that name the next time it is
/// asked: what it said is told all the same. One whose answer was lost
/// had wiped it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wipe_that_left_files_aside_is_told_though_nothing_is_there_the_next_time() {
    let (dir, hub, actor, _, row) = wiped_hub("wipe-aside").await;
    let wipe = removed_wiped(&hub, &actor, &row).await;
    assert_eq!(wipe_answered(&hub, &wipe, vec![Err("the machine did not answer".into()), Ok(NOTHING_THERE)]).await, 2);
    assert_eq!(wipe_answered(&hub, &wipe, vec![Ok(NOTHING_THERE)]).await, 1);
    assert_eq!(wipe_answered(&hub, &wipe, vec![wipe_refused("busy"), Ok(IntegrationResult::ProfileWiped { removed_secrets: false, removed_profile_dir: true, left: None })]).await, 2);
    assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
    let aside = "part of its folder could not be deleted: it was moved aside";
    assert_eq!(wipe_answered(&hub, &wipe, vec![wipe_refused(aside), Ok(NOTHING_THERE)]).await, 2);
    let told = told_wiped(&hub).await;
    assert!(told.len() == 1 && told[0].contains(aside), "{told:?}");
    // Nor is it lost where the machine is then away.
    let wipe = Wipe { said: LeftAlert { alert_id: hub.way.command_id("integration-wipe-failed", &wipe.target.id), ..wipe.said }, ..wipe };
    assert_eq!(wipe_answered(&hub, &wipe, vec![wipe_refused(aside), Err("Studio is away".into()), Err("Studio is away".into())]).await, 3);
    let told = told_wiped(&hub).await;
    assert!(told.len() == 2 && told.iter().all(|text| text.contains(aside)), "{told:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A wipe of a profile that is there still (it signs in to a hosted server
/// now), its slug another's before its machine is first asked: what is
/// there is that one's, and no wipe is sent. After one that failed, what
/// failed is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wipe_of_a_profile_kept_is_never_sent_once_its_slug_is_anothers() {
    let (dir, hub, actor, _, row) = wiped_hub("wipe-again").await;
    let wipe = removed_wiped(&hub, &actor, &row).await;
    let added = std::cell::Cell::new(false);
    let (hub_, actor_, added_) = (&hub, &actor, &added);
    wipe_or_tell(hub.way.files().unwrap(), &hub.record, &wipe, None, &[Duration::ZERO; 2], |_| async move {
        assert!(!added_.replace(true), "asked once");
        add_wiped(hub_, actor_, "add-again").await;
        wipe_refused("busy")
    })
    .await;
    assert!(added.get());
    let told = told_wiped(&hub).await;
    assert!(told.len() == 1 && told[0].contains("Why: busy"), "{told:?}");
    // There already as the first is about to be sent.
    assert_eq!(answered_for(&hub, &wipe, None, Vec::new()).await, 0);
    assert_eq!(told_wiped(&hub).await.len(), 1, "nothing failed");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The machine connected to the hub, and what it is sent.
fn wiped_machine(hub: &crate::Hub, node: &NodeId) -> tokio::sync::mpsc::Receiver<crate::outbox::Out> {
    let (line, sent) = hub.way.outbox.line();
    let files = hub.way.files().unwrap();
    files.note_agent_managed(node, None);
    files.note_features(node, &[pill_proto::integrations_exec::INTEGRATION_EXEC_FEATURE, pill_proto::integrations_exec::INTEGRATION_PROFILES_V2_FEATURE].map(str::to_owned), false);
    hub.way.outbox.put(node, 1, line);
    sent
}

/// The integration order `out` is, if it is one.
fn order_in(out: crate::outbox::Out) -> Option<pill_proto::integrations_exec::IntegrationOrder> {
    let crate::outbox::Out::Frame(text) = out else { return None };
    match serde_json::from_str(&text) {
        Ok(pill_proto::wire::HubFrame::Integration(order)) => Some(order),
        _ => None,
    }
}

/// The next integration order it is sent, within `wait`.
async fn wiped_order(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, wait: Duration) -> Option<pill_proto::integrations_exec::IntegrationOrder> {
    tokio::time::timeout(wait, async {
        loop {
            if let Some(order) = order_in(sent.recv().await?) {
                return Some(order);
            }
        }
    })
    .await
    .ok()
    .flatten()
}

/// The next integration order it was sent by now, waiting for none. An order
/// is queued before its call waits for the answer, so once whatever could send
/// one is over ([`wipes_over`]), or waits for a wipe ([`waits_for_wipe`]), none
/// here is none sent.
fn order_sent(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> Option<pill_proto::integrations_exec::IntegrationOrder> {
    std::iter::from_fn(|| sent.try_recv().ok()).find_map(order_in)
}

/// Until `least` wait for the wipe of `key` under way to be over.
async fn waits_for_wipe(files: &crate::files::Files, key: &crate::files::ProfileOnNode, least: usize) {
    tokio::time::timeout(KEEPS_WAIT, files.wipe_waited_for(key, least)).await.unwrap_or_else(|_| panic!("fewer than {least} wait for the wipe of {key:?}"));
}

fn wiped_answer(hub: &crate::Hub, node: &NodeId, id: String, result: IntegrationResult) {
    hub.way.files().unwrap().answered(node, pill_proto::wire::NodeFrame::IntegrationAnswer(pill_proto::integrations_exec::IntegrationAnswer { id, result }));
}

/// A machine that takes its time to wipe (WhatsApp's sync slow to stop,
/// then what else ran of the profile) is waited for, by a removal and by a
/// first use of the slug after it: asked once, and nobody told it failed.
#[tokio::test]
async fn a_machine_slow_to_wipe_is_waited_for() {
    const LONG: Duration = Duration::from_secs(20);
    let (dir, hub, actor, node, row) = wiped_hub("wipe-slow").await;
    let mut sent = wiped_machine(&hub, &node);
    let wipe = removed_wiped(&hub, &actor, &row).await;
    let (files, key) = (hub.way.files().unwrap().clone(), wipe.target.key());
    for first_use in [false, true] {
        let removal = removal_of(&hub, &wipe).await.unwrap();
        let again = Wipe { target: wipe.target.clone(), said: wipe.said.clone() };
        let wiping = tokio::spawn({
            let (files, record, key) = (files.clone(), hub.record.clone(), key.clone());
            async move {
                if first_use {
                    drop(removal);
                    assert_eq!(files.ensure_profile_clean(&key).await.ok(), Some(true));
                } else {
                    wipe_profiles(files, record, vec![(again, Some(removal))]).await;
                }
            }
        });
        let order = wiped_order(&mut sent, LONG).await.expect("the wipe");
        assert!(matches!(order.op, IntegrationOp::ProfileWipe { .. }));
        tokio::time::pause();
        // 20 s, 3 s and 10 s: all it may wait for.
        tokio::time::advance(Duration::from_secs(33)).await;
        tokio::time::resume();
        // One that waits no longer gives up here: with its answer in the
        // same turn it would take that, however late.
        tokio::time::sleep(Duration::from_millis(100)).await;
        wiped_answer(&hub, &node, order.id, WIPED);
        tokio::time::timeout(LONG, wiping).await.expect("its answer is taken").unwrap();
        wipes_over(&hub).await;
        assert_eq!(order_sent(&mut sent), None, "asked once (first use: {first_use})");
        assert!(!files.wipes_pending_of(&node, "github"), "first use: {first_use}");
    }
    assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A wipe about to be sent, as a profile of the
/// same slug is added and first signed in: that one's order waits until
/// the machine has answered the wipe, so it is never wiped. An order of
/// another profile's does not wait, and a second wipe takes its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_added_as_the_last_is_wiped_is_first_signed_in_after_it() {
    const LONG: Duration = Duration::from_secs(20);
    let (dir, hub, actor, node, row) = wiped_hub("wipe-order").await;
    let mut sent = wiped_machine(&hub, &node);
    let wipe = removed_wiped(&hub, &actor, &row).await;
    let files = hub.way.files().unwrap().clone();
    let set = |profile: &str| IntegrationOp::ProfileSecretSet { integration_id: "github".into(), profile: profile.into(), secrets: pill_proto::integrations_exec::SecretMap([("GH_TOKEN".to_owned(), "a-new-token-0001".to_owned())].into()), forge_hosts: Vec::new() };
    let saved = IntegrationResult::SecretsSaved { saved: vec!["GH_TOKEN".into()] };

    let (looked, go) = (std::sync::Arc::new(tokio::sync::Notify::new()), std::sync::Arc::new(tokio::sync::Notify::new()));
    let removal = removal_of(&hub, &wipe).await;
    let key = wipe.target.key();
    let wiping = tokio::spawn({
        let (files, record, node, looked, go) = (files.clone(), hub.record.clone(), node.clone(), looked.clone(), go.clone());
        async move {
            wipe_or_tell(&files, &record, &wipe, removal, &[], |op| {
                let (files, node, looked, go) = (&files, &node, &looked, &go);
                async move {
                    looked.notify_one();
                    go.notified().await;
                    files.integration(node, op, LONG).await
                }
            })
            .await;
        }
    });
    tokio::time::timeout(LONG, looked.notified()).await.expect("it is about to be sent");
    let again = add_wiped(&hub, &actor, "add-again").await;
    assert!(again.id != row.id && again.slug == row.slug);
    let signing_in = tokio::spawn({
        let (files, node, op) = (files.clone(), node.clone(), set("work"));
        async move { files.integration_for_profile(&node, Some(&again.id), op, LONG).await }
    });
    let second = tokio::spawn({
        let (files, key) = (files.clone(), key.clone());
        async move { drop(files.wipe_turn(&key).await) }
    });
    waits_for_wipe(&files, &key, 2).await;
    assert_eq!(order_sent(&mut sent), None, "it waits for the wipe");
    assert!(!signing_in.is_finished() && !second.is_finished());
    // Another profile's, there or elsewhere, goes at once.
    send_wiped(&hub, &actor, "add-home", json!({ "name": "integration.profile_add", "args": { "integration_id": "github", "name": "Home", "slug": "home", "capability_tier": "standard" } })).await;
    let home = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.slug == "home").unwrap();
    let other = tokio::spawn({
        let (files, node, op) = (files.clone(), node.clone(), set("home"));
        async move { files.integration_for_profile(&node, Some(&home.id), op, LONG).await }
    });
    let order = wiped_order(&mut sent, LONG).await.expect("another profile's");
    assert_eq!(order.op.profile_scope(), Some(("github", "home")));
    wiped_answer(&hub, &node, order.id, saved.clone());
    assert_eq!(other.await.unwrap(), Ok(saved.clone()));

    go.notify_one();
    let order = wiped_order(&mut sent, LONG).await.expect("the wipe");
    assert_eq!(order.op, IntegrationOp::ProfileWipe { integration_id: "github".into(), profile: "work".into() });
    // Both still wait on the turn they did above, so this looks at one instant:
    // that the wipe is waited for until its answer, however late, is
    // `a_machine_slow_to_wipe_is_waited_for`'s to tell.
    waits_for_wipe(&files, &key, 2).await;
    assert_eq!(order_sent(&mut sent), None, "sent, and not answered yet");
    assert!(!signing_in.is_finished() && !second.is_finished());
    wiped_answer(&hub, &node, order.id, WIPED);
    let order = wiped_order(&mut sent, LONG).await.expect("the new one's");
    assert_eq!(order.op, set("work"));
    wiped_answer(&hub, &node, order.id, saved.clone());
    assert_eq!(signing_in.await.unwrap(), Ok(saved));
    wiping.await.unwrap();
    second.await.unwrap();
    wipes_over(&hub).await;
    assert_eq!(order_sent(&mut sent), None, "nothing is wiped after it");
    assert!(!files.wipes_pending_of(&node, "github"), "each is let go of");
    assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A copy reads one profile's secrets into another's, so it is held to
/// both ([`crate::files::Files::integration_for_profile_copy`]): what a
/// removed one left under either slug is wiped before it goes; one planned
/// for a removed profile never goes, though another has its slug by then;
/// nor one whose other profile goes as the first is being wiped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_is_held_to_the_profile_it_reads_and_the_one_it_writes() {
    const LONG: Duration = Duration::from_secs(20);
    const SAVED: &str = "GH_COPY";
    for gone in ["work", "home"] {
        let (dir, hub, actor, node, work) = wiped_hub(&format!("copy-{gone}")).await;
        let mut sent = wiped_machine(&hub, &node);
        let files = hub.way.files().unwrap().clone();
        let says = [pill_proto::integrations_exec::INTEGRATION_EXEC_FEATURE, pill_proto::integrations_exec::INTEGRATION_PROFILES_V2_FEATURE, pill_proto::integrations_exec::INTEGRATION_PROFILE_SECRET_COPY_FEATURE];
        files.note_features(&node, &says.map(str::to_owned), false);
        let (hub_, actor_) = (&hub, &actor);
        let add = |id: &'static str, slug: &'static str| async move {
            send_wiped(hub_, actor_, id, json!({ "name": "integration.profile_add", "args": { "integration_id": "github", "name": slug, "slug": slug, "capability_tier": "standard" } })).await;
            hub_.record.read(move |store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.slug == slug).unwrap()
        };
        let home = add("add-home", "home").await;
        let op = IntegrationOp::ProfileSecretCopy { from_integration: "github".into(), from_profile: "work".into(), to_integration: "github".into(), to_profile: "home".into(), map: [(SAVED.to_owned(), "GH_TOKEN".to_owned())].into() };
        let saved = IntegrationResult::SecretsSaved { saved: vec![SAVED.into()] };
        let copy = |from: &IntegrationProfileRow, to: &IntegrationProfileRow| {
            let (files, node, op, from, to) = (files.clone(), node.clone(), op.clone(), from.id.clone(), to.id.clone());
            tokio::spawn(async move { files.integration_for_profile_copy(&node, &from, &to, op, LONG).await })
        };
        let wipe = |slug: &str| IntegrationOp::ProfileWipe { integration_id: "github".into(), profile: slug.into() };

        // Both there: it goes at once.
        let first = copy(&work, &home);
        let order = wiped_order(&mut sent, LONG).await.expect("the copy");
        assert_eq!(order.op, op);
        wiped_answer(&hub, &node, order.id, saved.clone());
        assert_eq!(first.await.unwrap(), Ok(saved.clone()));

        // One removed and not wiped yet, and another added under its slug.
        let old = if gone == "work" { &work } else { &home };
        let key: crate::files::ProfileOnNode = (node.clone(), "github".into(), gone.into());
        let turn = files.wipe_turn(&key).await;
        send_wiped(&hub, &actor, "remove", json!({ "name": "integration.profile_remove", "args": { "profile": old.id } })).await;
        files.mark_unwiped(&key);
        let again = add("add-again", gone).await;
        assert!(again.id != old.id);
        let late = copy(&work, &home);
        let (from, to) = if gone == "work" { (&again, &home) } else { (&work, &again) };
        let fresh = copy(from, to);
        waits_for_wipe(&files, &key, 2).await;
        assert_eq!(order_sent(&mut sent), None, "{gone}: never beside the wipe's turn");
        assert!(!late.is_finished() && !fresh.is_finished(), "{gone}: each waits for it");
        drop(turn);
        let order = wiped_order(&mut sent, LONG).await.expect("the wipe");
        assert_eq!(order.op, wipe(gone), "{gone}: first");
        // Begun by one of the two: the other waits for that one.
        waits_for_wipe(&files, &key, 1).await;
        assert_eq!(order_sent(&mut sent), None, "{gone}: never ahead of it");
        assert!(!late.is_finished() && !fresh.is_finished(), "{gone}: each waits for its answer");
        wiped_answer(&hub, &node, order.id, WIPED);
        let order = wiped_order(&mut sent, LONG).await.expect("the new one's copy");
        assert_eq!(order.op, op);
        wiped_answer(&hub, &node, order.id, saved.clone());
        assert_eq!(fresh.await.unwrap(), Ok(saved.clone()));
        let why = late.await.unwrap().expect_err("planned for the removed one");
        assert!(why.contains("was removed"), "{gone}: {why}");
        // Nor once nothing is pending there.
        assert!(!files.wipes_pending_of(&node, "github"));
        assert!(copy(&work, &home).await.unwrap().is_err_and(|why| why.contains("was removed")), "{gone}");
        wipes_over(&hub).await;
        assert_eq!(order_sent(&mut sent), None, "{gone}: neither was sent");

        // The other one removed as this one's slug is being wiped.
        drop({
            let turn = files.wipe_turn(&key).await;
            files.mark_unwiped(&key);
            turn
        });
        let waiting = copy(from, to);
        let order = wiped_order(&mut sent, LONG).await.expect("the wipe again");
        assert_eq!(order.op, wipe(gone));
        let other = if gone == "work" { &home } else { &work };
        send_wiped(&hub, &actor, "remove-other", json!({ "name": "integration.profile_remove", "args": { "profile": other.id } })).await;
        wiped_answer(&hub, &node, order.id, WIPED);
        assert!(waiting.await.unwrap().is_err_and(|why| why.contains("was removed")), "{gone}");
        wipes_over(&hub).await;
        assert_eq!(order_sent(&mut sent), None, "{gone}: not sent");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// An order running as its profile is removed holds up no wipe, which is
/// what ends it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wipe_does_not_wait_for_what_the_removed_profile_still_runs() {
    const LONG: Duration = Duration::from_secs(20);
    let (dir, hub, actor, node, row) = wiped_hub("wipe-running").await;
    let mut sent = wiped_machine(&hub, &node);
    let files = hub.way.files().unwrap().clone();
    let running = tokio::spawn({
        let (files, node, id) = (files.clone(), node.clone(), row.id.clone());
        async move { files.integration_for_profile(&node, Some(&id), IntegrationOp::ProfileSecretsStatus { integration_id: "github".into(), profile: "work".into() }, LONG).await }
    });
    let first = wiped_order(&mut sent, LONG).await.expect("it runs");
    let wipe = removed_wiped(&hub, &actor, &row).await;
    let removal = removal_of(&hub, &wipe).await;
    let wiping = tokio::spawn(wipe_profiles(files, hub.record.clone(), vec![(wipe, removal)]));
    let order = wiped_order(&mut sent, LONG).await.expect("the wipe, beside it");
    assert!(matches!(order.op, IntegrationOp::ProfileWipe { .. }));
    wiped_answer(&hub, &node, order.id, WIPED);
    wiping.await.unwrap();
    assert!(!running.is_finished());
    wiped_answer(&hub, &node, first.id, IntegrationResult::Refused { reason: "removed".into() });
    assert!(running.await.unwrap().is_ok());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What a CLI kept for a profile that signs in to a hosted server now is
/// wiped with no word to the owner's assistant: the sign-in is good, and
/// its machine may be away for days.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wipe_after_a_hosted_sign_in_is_never_told() {
    let (dir, hub, _, node, row) = wiped_hub("wipe-hosted").await;
    let id = row.id.clone();
    let (left, removed) = hub.record.read(move |store| Ok((crate::remote_mcp_oauth::left_on_machine(store, &id)?.unwrap(), wipe_target(store, &row)?.unwrap()))).await.unwrap();
    assert!(!left.alert_assistant && removed.alert_assistant, "a removed one's is told");
    assert_eq!((left.node.clone(), left.profile.as_str()), (node, "work"));
    let wipe = Wipe { said: LeftAlert { name: "GitHub".into(), machine: "Studio".into(), alert_id: "never-sent".into() }, target: left };
    assert_eq!(answered_for(&hub, &wipe, None, vec![Err("Studio is away".into()), Err("Studio is away".into()), Err("Studio is away".into())]).await, 3);
    assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

const KEEPS_WAIT: Duration = Duration::from_secs(30);

/// A run and a sign-in of `slug`'s, `planned` for that profile or none.
async fn runs_as(hub: &crate::Hub, node: &NodeId, slug: &str, planned: Option<&pill_proto::IntegrationProfileId>) -> Result<String, String> {
    let run = IntegrationRunSpec { integration_id: "github".into(), profile: slug.into(), program: "gh".into(), ..IntegrationRunSpec::default() };
    let op = IntegrationOp::Exec { run, timeout_ms: 1_000, max_output_bytes: 4_096, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
    match hub.way.files().unwrap().integration_for_profile(node, planned, op, KEEPS_WAIT).await? {
        IntegrationResult::Ran(out) => Ok(out.stdout),
        other => Err(kind(&other).to_owned()),
    }
}

async fn signs_in_as(hub: &crate::Hub, node: &NodeId, slug: &str, planned: Option<&pill_proto::IntegrationProfileId>, value: &str) -> Result<(), String> {
    let secrets = pill_proto::integrations_exec::SecretMap([("GH_TOKEN".to_owned(), value.to_owned())].into());
    hub.way.files().unwrap().integration_for_profile(node, planned, IntegrationOp::ProfileSecretSet { integration_id: "github".into(), profile: slug.into(), secrets, forge_hosts: Vec::new() }, KEEPS_WAIT).await.map(|_| ())
}

async fn runs(hub: &crate::Hub, node: &NodeId, of: &IntegrationProfileRow) -> Result<String, String> {
    runs_as(hub, node, &of.slug, Some(&of.id)).await
}

async fn signs_in(hub: &crate::Hub, node: &NodeId, of: &IntegrationProfileRow, value: &str) -> Result<(), String> {
    signs_in_as(hub, node, &of.slug, Some(&of.id), value).await
}

/// `Work` removed as its owner does, on the way in.
async fn removes(hub: &crate::Hub, actor: &Actor, row: &IntegrationProfileRow) {
    let remove = serde_json::from_value::<Command>(json!({ "name": "integration.profile_remove", "args": { "profile": row.id } })).unwrap();
    let applied = hub.way.apply(pill_proto::Envelope::new(format!("remove-{}", row.id), actor.clone(), remove)).await.unwrap();
    assert!(matches!(applied.output, pill_proto::Output::Done), "{:?}", applied.output);
}

/// GitHub's connection's `integration.disconnect`.
async fn disconnecting(hub: &crate::Hub) -> Command {
    let connection = hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap().into_iter().find(|c| c.integration_id == "github").unwrap();
    serde_json::from_value(json!({ "name": "integration.disconnect", "args": { "connection": connection.id } })).unwrap()
}

/// What disconnecting GitHub would leave to wipe.
async fn disconnect_targets(hub: &crate::Hub) -> Vec<WipeTarget> {
    let command = disconnecting(hub).await;
    hub.record.read(move |store| wipe_targets(store, &command, &[])).await.unwrap()
}

fn work_on(node: &NodeId) -> crate::files::ProfileOnNode {
    (node.clone(), "github".into(), "work".into())
}

/// Added again under the same slug before the first wipe is sent: the
/// removed one's sign-in is wiped all the same, the new one's first use
/// finds nothing of it, and what the new one keeps stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_added_before_the_removed_one_is_wiped_starts_clean() {
    let (dir, hub, actor, node, row) = wiped_hub("clean-before").await;
    let machine = Machine::connect(&hub, &node, 1);
    machine.keep("github", "work", "secret-P");
    assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-P"), "the premise");
    let id = row.id.clone();
    let targets = hub.record.read(move |store| wipe_targets(store, &Command::IntegrationProfileRemove(pill_proto::IntegrationProfileRemove { profile: id }), &[])).await.unwrap();
    let reserved = reserve_wipes(&hub.way, targets).await;
    send_wiped(&hub, &actor, "remove", json!({ "name": "integration.profile_remove", "args": { "profile": row.id } })).await;
    let again = add_wiped(&hub, &actor, "add-again").await;
    assert!(again.id != row.id && again.slug == row.slug);
    let hub = std::sync::Arc::new(hub);
    let first = tokio::spawn({
        let (hub, node, again) = (hub.clone(), node.clone(), again.clone());
        async move { runs(&hub, &node, &again).await }
    });
    waits_for_wipe(hub.way.files().unwrap(), &work_on(&node), 1).await;
    assert!(!first.is_finished() && machine.seen().len() == 1, "{:?}", machine.seen());
    spawn_reserved_wipes(&hub.way, reserved);
    assert_eq!(first.await.unwrap().as_deref(), Ok("nothing"));
    signs_in(&hub, &node, &again, "secret-Q").await.unwrap();
    assert_eq!(runs(&hub, &node, &again).await.as_deref(), Ok("secret-Q"));
    assert_eq!(machine.seen(), ["run work: secret-P", "wipe work: Does", "run work: nothing", "set work: secret-Q", "run work: secret-Q"]);
    assert!(!hub.way.files().unwrap().wipe_pending(&work_on(&node)));
    std::sync::Arc::into_inner(hub).expect("its last").stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Added again as the machine is wiping the removed one, by the very way
/// its owner takes: the new one's sign-in waits, then stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_added_as_the_removed_one_is_wiped_keeps_its_own_sign_in() {
    let (dir, hub, actor, node, row) = wiped_hub("clean-during").await;
    let machine = Machine::connect(&hub, &node, 1);
    machine.keep("github", "work", "secret-P");
    machine.wipes(Wiping::Holds);
    removes(&hub, &actor, &row).await;
    let again = add_wiped(&hub, &actor, "add-again").await;
    let hub = std::sync::Arc::new(hub);
    let set = tokio::spawn({
        let (hub, node, again) = (hub.clone(), node.clone(), again.clone());
        async move { signs_in(&hub, &node, &again, "secret-Q").await }
    });
    waits_for_wipe(hub.way.files().unwrap(), &work_on(&node), 1).await;
    assert!(!set.is_finished() && machine.seen().is_empty(), "{:?}", machine.seen());
    machine.wipes(Wiping::Does);
    assert_eq!(set.await.unwrap(), Ok(()));
    assert_eq!(machine.seen(), ["wipe work: Does", "set work: secret-Q"]);
    assert_eq!(runs(&hub, &node, &again).await.as_deref(), Ok("secret-Q"));
    std::sync::Arc::into_inner(hub).expect("its last").stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A sign-in planned for a profile that is removed by the time it is to be
/// sent, held up by the wipe or come after it: it is never put back, under
/// a name of its own or `default`, which a connection's own use goes by
/// too, with another profile of that name there or none. One added after
/// finds nothing of it, and one there already keeps its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_profiles_late_sign_in_is_never_put_back() {
    for slug in ["work", DEFAULT_PROFILE] {
        for held_up in [true, false] {
            for replaced in [true, false] {
                let at = format!("{slug}, held up: {held_up}, replaced: {replaced}");
                let (dir, hub, actor, node, row) = wiped_hub_of("clean-late", slug).await;
                let machine = Machine::connect(&hub, &node, 1);
                machine.keep("github", slug, "secret-P");
                assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-P"), "{at}: the premise");
                if held_up {
                    machine.wipes(Wiping::Holds);
                }
                removes(&hub, &actor, &row).await;
                let files = hub.way.files().unwrap().clone();
                let left = hub.record.read(|store| Ok((store.all::<IntegrationProfileRow>()?.len(), store.all::<IntegrationConnectionRow>()?.len()))).await.unwrap();
                assert_eq!(left, (0, 1), "{at}: its connection is there still");
                if !held_up {
                    until_so("the wipe", || !files.wipes_pending_of(&node, "github")).await;
                }
                let mut new = None;
                if replaced {
                    let added = add_slugged(&hub, &actor, "add-again", slug).await;
                    if !held_up {
                        signs_in(&hub, &node, &added, "secret-Q").await.unwrap();
                    }
                    new = Some(added);
                }
                let hub = std::sync::Arc::new(hub);
                let late = tokio::spawn({
                    let (hub, node, row) = (hub.clone(), node.clone(), row.clone());
                    async move { signs_in(&hub, &node, &row, "secret-P").await }
                });
                if held_up {
                    waits_for_wipe(&files, &(node.clone(), "github".into(), slug.into()), 1).await;
                    assert!(!late.is_finished(), "{at}");
                    machine.wipes(Wiping::Does);
                }
                let why = late.await.unwrap().unwrap_err();
                assert!(why.contains("that profile was removed"), "{at}: {why}");
                assert!(runs(&hub, &node, &row).await.is_err(), "{at}");
                let q = match new {
                    Some(q) => {
                        if held_up {
                            signs_in(&hub, &node, &q, "secret-Q").await.unwrap();
                        }
                        assert_eq!(machine.kept("github", slug).as_deref(), Some("secret-Q"), "{at}");
                        q
                    }
                    None => {
                        assert_eq!(machine.kept("github", slug), None, "{at}");
                        add_slugged(&hub, &actor, "add-again", slug).await
                    }
                };
                assert_eq!(runs(&hub, &node, &q).await.as_deref(), Ok(if replaced { "secret-Q" } else { "nothing" }), "{at}");
                assert_eq!(machine.seen().iter().filter(|seen| seen.contains("secret-P")).count(), 1, "{at}: the premise alone: {:?}", machine.seen());
                std::sync::Arc::into_inner(hub).expect("its last").stop().await;
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

/// What is planned for no profile still goes: a connection's own use, once
/// it has none, and a setup on a machine before anything is connected. Not
/// under a name no profile has there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_set_up_for_no_profile_goes_on() {
    let (dir, hub, actor, node, row) = wiped_hub_of("clean-none", DEFAULT_PROFILE).await;
    let machine = Machine::connect(&hub, &node, 1);
    machine.keep("github", DEFAULT_PROFILE, "secret-P");
    machine.wipes(Wiping::Refuses);
    removes(&hub, &actor, &row).await;
    // The connection's own, while the removed one's is there: not on it.
    assert!(runs_as(&hub, &node, DEFAULT_PROFILE, None).await.is_err());
    machine.wipes(Wiping::Does);
    assert_eq!(runs_as(&hub, &node, DEFAULT_PROFILE, None).await.as_deref(), Ok("nothing"));
    signs_in_as(&hub, &node, DEFAULT_PROFILE, None, "secret-own").await.unwrap();
    assert_eq!(runs_as(&hub, &node, DEFAULT_PROFILE, None).await.as_deref(), Ok("secret-own"));
    assert!(signs_in_as(&hub, &node, "work", None, "secret-stray").await.is_err());
    assert_eq!(machine.kept("github", "work"), None);
    // Nothing connected.
    let connection = hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap().remove(0);
    send_wiped(&hub, &actor, "disconnect", json!({ "name": "integration.disconnect", "args": { "connection": connection.id } })).await;
    assert!(runs_as(&hub, &node, DEFAULT_PROFILE, None).await.is_ok());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// GitHub's connection, as it is now.
async fn connection_of(hub: &crate::Hub) -> pill_proto::IntegrationConnectionId {
    hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap().into_iter().find(|c| c.integration_id == "github").unwrap().id
}

/// A run under [`DEFAULT_PROFILE`], and why it was not made.
async fn runs_planned(hub: &crate::Hub, node: &NodeId, planned: &Planned) -> Result<String, crate::files::IntegrationCallError> {
    let run = IntegrationRunSpec { integration_id: "github".into(), profile: DEFAULT_PROFILE.into(), program: "gh".into(), ..IntegrationRunSpec::default() };
    let op = IntegrationOp::Exec { run, timeout_ms: 1_000, max_output_bytes: 4_096, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
    match hub.way.files().unwrap().integration_checked_planned(node, planned, op, KEEPS_WAIT).await? {
        IntegrationResult::Ran(out) => Ok(out.stdout),
        other => panic!("{}", kind(&other)),
    }
}

/// A sign-in kept under [`DEFAULT_PROFILE`].
async fn signs_in_planned(hub: &crate::Hub, node: &NodeId, planned: &Planned, value: &str) -> Result<(), String> {
    let secrets = pill_proto::integrations_exec::SecretMap([("GH_TOKEN".to_owned(), value.to_owned())].into());
    let op = IntegrationOp::ProfileSecretSet { integration_id: "github".into(), profile: DEFAULT_PROFILE.into(), secrets, forge_hosts: Vec::new() };
    hub.way.files().unwrap().integration_planned(node, planned, op, KEEPS_WAIT).await.map(|_| ())
}

const DISCONNECTED: &str = "that integration was disconnected, or its setup changed, since this was asked for";

/// A run or a sign-in with no profile, let in under a connection that is
/// disconnected as it waits: refused once that connection's own use is
/// wiped, and never sent, or it would open a browser or sign in for a
/// connection that is gone. So too where the integration is connected
/// again meanwhile: that is another connection, whose own first run waits
/// for the same wipe, then goes, and finds nothing of the first's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_let_in_before_a_disconnect_is_refused_after_its_wipe() {
    for again in [false, true] {
        let (dir, hub, actor, node) = connected_hub("wipe-let-in").await;
        let machine = Machine::connect(&hub, &node, 1);
        machine.keep("github", DEFAULT_PROFILE, "secret-own");
        let first = Planned::Connection(connection_of(&hub).await);
        assert_eq!(runs_planned(&hub, &node, &first).await.as_deref(), Ok("secret-own"), "the premise");
        machine.wipes(Wiping::Holds);
        let disconnect = pill_proto::Envelope::new("disconnect", actor.clone(), disconnecting(&hub).await);
        assert!(matches!(hub.way.apply(disconnect).await.unwrap().output, pill_proto::Output::Done));
        let second = if again {
            send_wiped(&hub, &actor, "connect-again", json!({ "name": "integration.connect", "args": { "integration_id": "github", "default_node": node } })).await;
            let second = Planned::Connection(connection_of(&hub).await);
            assert_ne!(first, second);
            Some(second)
        } else {
            None
        };
        let hub = std::sync::Arc::new(hub);
        let run = |planned: &Planned| {
            let (hub, node, planned) = (hub.clone(), node.clone(), planned.clone());
            tokio::spawn(async move { runs_planned(&hub, &node, &planned).await })
        };
        let late = run(&first);
        let fresh = second.as_ref().map(run);
        let signing_in = tokio::spawn({
            let (hub, node, first) = (hub.clone(), node.clone(), first.clone());
            async move { signs_in_planned(&hub, &node, &first, "secret-late").await }
        });
        let own = (node.clone(), "github".into(), DEFAULT_PROFILE.into());
        waits_for_wipe(hub.way.files().unwrap(), &own, 2 + usize::from(again)).await;
        assert!(!late.is_finished() && !signing_in.is_finished() && fresh.as_ref().is_none_or(|fresh| !fresh.is_finished()), "each waits for the wipe");
        assert_eq!(machine.seen(), ["run default: secret-own"], "again: {again}");
        machine.wipes(Wiping::Does);
        assert_eq!(late.await.unwrap(), Err(crate::files::IntegrationCallError::NotSent { why: DISCONNECTED.into(), transport: false }), "again: {again}");
        assert_eq!(signing_in.await.unwrap(), Err(DISCONNECTED.to_owned()), "again: {again}");
        let mut seen = vec!["run default: secret-own", "wipe default: Does"];
        if let Some(fresh) = fresh {
            assert_eq!(fresh.await.unwrap().as_deref(), Ok("nothing"));
            seen.push("run default: nothing");
        }
        // Nor with no wipe left to wait for.
        assert!(!hub.way.files().unwrap().wipes_pending_of(&node, "github"));
        assert!(runs_planned(&hub, &node, &first).await.is_err() && signs_in_planned(&hub, &node, &first, "secret-late").await.is_err());
        assert_eq!(machine.seen(), seen, "again: {again}");
        assert_eq!(machine.kept("github", DEFAULT_PROFILE), None);
        std::sync::Arc::into_inner(hub).expect("its last").stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// An agent's `integration_exec` and a View's own call, each let in with
/// no profile and held up by a wipe, say which connection they were let
/// in under: neither is sent once it is disconnected.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_run_and_a_views_say_the_connection_they_were_let_in_under() {
    use crate::view_contracts::adapter::{AdapterCall, AdapterExecutor as _, ExecFailure, LiveExecutor};
    let (dir, hub, actor, node) = connected_hub("wipe-callers").await;
    // Its machine is named as the hub's keys name it.
    crate::mirror(&hub.record, &hub.keys).await.unwrap();
    let machine = Machine::connect(&hub, &node, 1);
    send_wiped(&hub, &actor, "access", json!({ "name": "integration.set_access", "args": { "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" } })).await;
    let thread: ThreadId = match send_wiped(&hub, &actor, "thread", json!({ "name": "thread.create", "args": { "title": "Triage", "target": format!("node:{node}") } })).await {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let files = hub.way.files().unwrap().clone();
    let connection_id = connection_of(&hub).await;
    let exec = || {
        let (way, thread) = (hub.way.clone(), thread.clone());
        tokio::spawn(async move { super::exec(&way, &thread, &json!({ "integration": "github", "args": ["pr", "list"] })).await })
    };
    let view = || {
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: DEFAULT_PROFILE.into(), program: "gh".into(), ..IntegrationRunSpec::default() };
        let call = AdapterCall::Cli { integration: "github".into(), profile: None, connection_id: connection_id.clone(), host: node.clone(), run: Box::new(run), writes: false, conflict: None };
        tokio::spawn(LiveExecutor { files: Some(files.clone()), mcp: None }.run(call))
    };
    let ran = exec().await.unwrap();
    assert!(ran.as_ref().is_ok_and(|ran| ran["exit_code"] == 0), "the premise: {ran:?}");
    assert!(view().await.unwrap().is_ok(), "the premise");
    assert_eq!(machine.seen().len(), 2);

    let key: crate::files::ProfileOnNode = (node.clone(), "github".into(), DEFAULT_PROFILE.into());
    let turn = files.wipe_turn(&key).await;
    let (ran, viewed) = (exec(), view());
    waits_for_wipe(&files, &key, 2).await;
    assert!(!ran.is_finished() && !viewed.is_finished(), "each is let in, and waits");
    send_wiped(&hub, &actor, "disconnect", serde_json::to_value(disconnecting(&hub).await).unwrap()).await;
    drop(turn);
    assert_eq!(ran.await.unwrap(), Err(DISCONNECTED.to_owned()));
    assert_eq!(viewed.await.unwrap(), Err(ExecFailure::NotRun));
    assert_eq!(machine.seen().len(), 2, "{:?}", machine.seen());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A call that asks more of its machine than every one does (a file for
/// its output, a folder to start in, a member's yes) says a machine that
/// is away is away, whatever is known of it still, and one connected from
/// before that is said to be. Nothing is sent to either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_run_on_a_machine_away_is_never_said_to_need_an_update() {
    use pill_proto::integrations_exec::{INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE, INTEGRATION_PROFILES_V2_FEATURE};
    let (dir, hub, actor, node) = connected_hub("exec-away").await;
    crate::mirror(&hub.record, &hub.keys).await.unwrap();
    for integration in ["bruno", "bigcapital"] {
        send_wiped(&hub, &actor, &format!("connect-{integration}"), json!({ "name": "integration.connect", "args": { "integration_id": integration, "default_node": node } })).await;
    }
    send_wiped(&hub, &actor, "add-books", json!({ "name": "integration.profile_add", "args": { "integration_id": "bigcapital", "name": "Books", "slug": "books", "capability_tier": "standard", "fields": { "server": "https://books.example.com" } } })).await;
    for integration in ["github", "bruno", "bigcapital"] {
        send_wiped(&hub, &actor, &format!("access-{integration}"), json!({ "name": "integration.set_access", "args": { "place": { "kind": "home" }, "integration_id": integration, "all_profiles": true, "max_capability_tier": "standard" } })).await;
    }
    let thread: ThreadId = match send_wiped(&hub, &actor, "thread", json!({ "name": "thread.create", "args": { "title": "Triage", "target": format!("node:{node}") } })).await {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let journal = ["journals", "create", "--date", "2026-12-01", "--entry", "12:250.00:", "--entry", "45::250.00", "--publish"];
    let calls = [
        (json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin" }), "Studio is away", "from before integration output files"),
        (json!({ "integration": "github", "args": ["pr", "list"], "output_file": "out.bin", "output_kb": 16_384 }), "Studio is away", "from before integration output files"),
        (json!({ "integration": "bruno", "args": ["run"], "folder": "api" }), "`folder` was not used and nothing was run: Studio is away", "from before integrations start in a thread's folder"),
        (json!({ "integration": "bigcapital", "args": journal }), "Studio is away: nothing was run and no approval was used. Retry once it is back.", "from before integrations run for other machines"),
    ];
    let files = hub.way.files().unwrap().clone();
    let refused = async |call: &Value| super::exec(&hub.way, &thread, call).await.unwrap_err();
    let every: Vec<String> = pill_proto::wire::WIRE_FEATURES.iter().map(|f| (*f).to_owned()).collect();
    // Never heard of since the hub started, heard of and gone, forgotten.
    for known in ["never", "still", "forgotten"] {
        match known {
            "still" => files.note_features(&node, &every, false),
            "forgotten" => files.forget_features(&node),
            _ => {}
        }
        for (call, away, _) in &calls {
            assert_eq!(refused(call).await, *away, "{known}: {call}");
        }
    }

    let (line, mut sent) = hub.way.outbox.line();
    files.note_features(&node, &[], false);
    hub.way.outbox.put(&node, 1, line);
    for (call, _, before) in &calls {
        let why = refused(call).await;
        assert!(why.contains(before), "{call}: {why}");
    }
    // One that gives back an output, but no large one.
    files.note_features(&node, &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE].map(str::to_owned), false);
    assert_eq!(refused(&calls[1].0).await, crate::files::large_output_refused("Studio"));
    while let Ok(out) = sent.try_recv() {
        let crate::outbox::Out::Frame(text) = out else { continue };
        assert!(!matches!(serde_json::from_str(&text), Ok(pill_proto::wire::HubFrame::Integration(_))), "sent: {text}");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Lets `order` be let go, and stops it there, not queued yet
/// ([`crate::files::LET_GO`]); given is what lets it on.
async fn let_go<T: Send + 'static>(hub: &crate::Hub, order: impl std::future::Future<Output = T> + Send + 'static) -> (tokio::task::JoinHandle<T>, std::sync::Arc<tokio::sync::Notify>) {
    let (reached, on) = hub.way.outbox.pause_at(crate::files::LET_GO);
    let order = tokio::spawn(order);
    tokio::time::timeout(KEEPS_WAIT, reached.notified()).await.expect("let go");
    (order, on)
}

/// An order let go, and not queued yet, as its profile's wipe begins: held
/// back, and looked at again once that is over. It goes, once, where the
/// removal is not made; it is refused where it is, after the wipe or with
/// the whole of it over in between, another of its slug there by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_let_go_is_not_queued_once_a_wipe_has_begun() {
    const REMOVED: &str = "that profile was removed, or moved to another machine";
    for came in ["not made", "made", "over by then"] {
        let (dir, hub, actor, node, row) = wiped_hub("wipe-let-go").await;
        let machine = Machine::connect(&hub, &node, 1);
        machine.keep("github", "work", "secret-P");
        let files = hub.way.files().unwrap().clone();
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "work".into(), program: "gh".into(), ..IntegrationRunSpec::default() };
        let op = IntegrationOp::Exec { run, timeout_ms: 1_000, max_output_bytes: 4_096, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let (order, on) = let_go(&hub, {
            let (files, node, planned) = (files.clone(), node.clone(), Planned::Profile(row.id.clone()));
            async move { files.integration_checked_planned(&node, &planned, op, KEEPS_WAIT).await }
        })
        .await;
        if came == "over by then" {
            removes(&hub, &actor, &row).await;
            until_so("the wipe", || !files.wipes_pending_of(&node, "github")).await;
            add_wiped(&hub, &actor, "add-again").await;
            on.notify_one();
        } else {
            let turn = files.wipe_turn(&work_on(&node)).await;
            on.notify_one();
            waits_for_wipe(&files, &work_on(&node), 1).await;
            assert!(!order.is_finished() && machine.seen().is_empty(), "{came}: held back: {:?}", machine.seen());
            if came == "made" {
                send_wiped(&hub, &actor, "remove", json!({ "name": "integration.profile_remove", "args": { "profile": row.id } })).await;
                files.mark_unwiped(&work_on(&node));
            }
            drop(turn);
        }
        let ended = order.await.unwrap();
        if came == "not made" {
            assert!(matches!(&ended, Ok(IntegrationResult::Ran(out)) if out.stdout == "secret-P"), "{came}: {ended:?}");
            assert_eq!(machine.seen(), ["run work: secret-P"], "{came}: once");
        } else {
            assert_eq!(ended, Err(crate::files::IntegrationCallError::NotSent { why: REMOVED.into(), transport: false }), "{came}");
            assert_eq!(machine.seen(), ["wipe work: Does"], "{came}: never sent");
        }
        assert!(!files.wipes_pending_of(&node, "github"), "{came}");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Orders and wipes of one profile at once: from the moment a wipe's turn
/// is taken until it is let go of, nothing of that profile is queued, and
/// each order is still queued once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_queued_for_a_profile_while_its_wipes_turn_is_held() {
    let (dir, hub, _, node, row) = wiped_hub("wipe-race").await;
    let mut sent = wiped_machine(&hub, &node);
    let files = hub.way.files().unwrap().clone();
    let queued = |sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>| -> Vec<String> {
        std::iter::from_fn(|| sent.try_recv().ok())
            .filter_map(|out| match out {
                crate::outbox::Out::Frame(text) => serde_json::from_str(&text).ok(),
                _ => None,
            })
            .filter_map(|frame| if let pill_proto::wire::HubFrame::Integration(order) = frame { Some(order.id) } else { None })
            .collect()
    };
    for n in 0..200_u64 {
        let order = tokio::spawn({
            let (files, node, id) = (files.clone(), node.clone(), row.id.clone());
            async move { files.integration_for_profile(&node, Some(&id), IntegrationOp::ProfileSecretsStatus { integration_id: "github".into(), profile: "work".into() }, KEEPS_WAIT).await }
        });
        // Begun a little later each time, so it meets the order everywhere.
        let begun = std::time::Instant::now();
        while begun.elapsed() < Duration::from_micros(n * 2) {
            std::hint::spin_loop();
        }
        let turn = files.wipe_turn(&work_on(&node)).await;
        let mut ids = queued(&mut sent);
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(queued(&mut sent), Vec::<String>::new(), "{n}: queued beside the wipe");
        drop(turn);
        if ids.is_empty() {
            ids.push(wiped_order(&mut sent, KEEPS_WAIT).await.expect("it goes after").id);
        }
        assert_eq!(ids.len(), 1, "{n}: {ids:?}");
        wiped_answer(&hub, &node, ids.remove(0), IntegrationResult::Refused { reason: "seen".into() });
        assert!(order.await.unwrap().is_ok(), "{n}");
        assert_eq!(queued(&mut sent), Vec::<String>::new(), "{n}: once");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What a removed profile left could not be wiped, so what waited for that
/// was never sent, and says so: a refusal's own, a machine away's still its
/// absence. A View's write is one that did not run, as is one refused for
/// the connection it was let in under being gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_failed_wipe_held_up_was_never_sent() {
    use crate::view_contracts::adapter::{AdapterCall, AdapterExecutor as _, ExecFailure, LiveExecutor};
    let (dir, hub, actor, node) = connected_hub("wipe-not-sent").await;
    let machine = Machine::connect(&hub, &node, 1);
    let files = hub.way.files().unwrap().clone();
    let connection = connection_of(&hub).await;
    let own = Planned::Connection(connection.clone());
    let writes = || {
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: DEFAULT_PROFILE.into(), program: "gh".into(), ..IntegrationRunSpec::default() };
        LiveExecutor { files: Some(files.clone()), mcp: None }.run(AdapterCall::Cli { integration: "github".into(), profile: None, connection_id: connection.clone(), host: node.clone(), run: Box::new(run), writes: true, conflict: None })
    };
    assert!(writes().await.is_ok(), "the premise");
    let key = (node.clone(), "github".to_owned(), DEFAULT_PROFILE.to_owned());
    drop({
        let turn = files.wipe_turn(&key).await;
        files.mark_unwiped(&key);
        turn
    });

    machine.wipes(Wiping::Refuses);
    let refused = runs_planned(&hub, &node, &own).await.unwrap_err();
    assert!(refused.not_sent() && !refused.is_transport(), "{refused:?}");
    // Named as no profile's: it was planned for none.
    let said = refused.into_message();
    assert!(said.starts_with("an earlier sign-in that was removed is still on ") && said.ends_with(", under the same name, and could not be cleared yet: a file of it is in use"), "{said}");
    assert!(!said.contains("profile"), "{said}");
    assert_eq!(writes().await, Err(ExecFailure::NotRun), "its wipe refused");

    assert!(hub.way.outbox.take(&node, 1));
    let away = runs_planned(&hub, &node, &own).await.unwrap_err();
    assert!(away.not_sent() && away.is_transport(), "{away:?}");
    assert!(away.into_message().contains("is away"));
    assert_eq!(writes().await, Err(ExecFailure::NotRun), "its wipe's machine away");

    machine.back(&hub, &node, 2);
    machine.wipes(Wiping::Does);
    assert!(writes().await.is_ok(), "wiped, it goes");
    send_wiped(&hub, &actor, "disconnect", serde_json::to_value(disconnecting(&hub).await).unwrap()).await;
    assert_eq!(writes().await, Err(ExecFailure::NotRun), "disconnected");
    assert_eq!(machine.seen().iter().filter(|seen| seen.starts_with("run ")).count(), 2, "{:?}", machine.seen());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A View's write to a machine that is away, or may not be sent it, did not
/// run. One sent to a machine that then went away may have.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_views_write_is_in_doubt_only_once_it_was_sent() {
    use crate::view_contracts::adapter::{AdapterCall, AdapterExecutor as _, ExecFailure, LiveExecutor};
    use pill_proto::integrations_exec::{INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE};
    let (dir, hub, _, node) = connected_hub("write-unsent").await;
    let files = hub.way.files().unwrap().clone();
    let connection = connection_of(&hub).await;
    let writes = || {
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: DEFAULT_PROFILE.into(), program: "gh".into(), ..IntegrationRunSpec::default() };
        LiveExecutor { files: Some(files.clone()), mcp: None }.run(AdapterCall::Cli { integration: "github".into(), profile: None, connection_id: connection.clone(), host: node.clone(), run: Box::new(run), writes: true, conflict: None })
    };
    hub.way.outbox.take(&node, 1);
    assert_eq!(writes().await, Err(ExecFailure::NotRun), "its machine away");

    let (line, mut sent) = hub.way.outbox.line();
    files.note_agent_managed(&node, None);
    files.note_features(&node, &[], false);
    hub.way.outbox.put(&node, 2, line);
    assert_eq!(writes().await, Err(ExecFailure::NotRun), "its machine from before");
    assert!(sent.try_recv().is_err(), "neither was queued");

    files.note_features(&node, &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE].map(str::to_owned), false);
    let write = tokio::spawn(writes());
    tokio::time::timeout(Duration::from_secs(10), sent.recv()).await.expect("sent").unwrap();
    files.node_restarted(&node, 3);
    assert_eq!(write.await.unwrap(), Err(ExecFailure::Ambiguous), "it may have run");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A thread that may post the accrual journal ([`accrual`]) to the books on
/// [`connected_hub`]'s machine, and the pre-flight ask for it, answered yes.
async fn books_approved(hub: &crate::Hub, actor: &Actor, node: &NodeId) -> (ThreadId, pill_proto::AskId) {
    // Its machine is named as the hub's keys name it.
    crate::mirror(&hub.record, &hub.keys).await.unwrap();
    send_wiped(hub, actor, "connect-books", json!({ "name": "integration.connect", "args": { "integration_id": "bigcapital", "default_node": node } })).await;
    send_wiped(hub, actor, "add-books", json!({ "name": "integration.profile_add", "args": { "integration_id": "bigcapital", "name": "Books", "slug": "books", "capability_tier": "standard", "fields": { "server": "https://books.example.com" } } })).await;
    send_wiped(hub, actor, "access", json!({ "name": "integration.set_access", "args": { "place": { "kind": "home" }, "integration_id": "bigcapital", "all_profiles": true, "max_capability_tier": "standard" } })).await;
    let thread: ThreadId = match send_wiped(hub, actor, "thread", json!({ "name": "thread.create", "args": { "title": "Books", "target": format!("node:{node}") } })).await {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let part = json!({ "kind": "preflight_approval", "action": "Post the December accrual journal", "target": "Bigcapital books", "undo": "Reverse it with a journal", "category": "finance", "integration_id": "bigcapital",
        "line_items": [{ "description": "Accrued revenue", "account": "1200", "debit": 25_000 }, { "description": "Revenue", "account": "4000", "credit": 25_000 }],
        "totals": { "currency": "USD", "debit_total": 25_000, "credit_total": 25_000 }, "outward_kind": "payment" });
    let context = "The agent wants to post a journal to the books; approving lets it post exactly this one once, declining stops it.";
    let raise = json!({ "thread": thread, "title": "Post the accrual?", "context": context, "blocking": false, "parts": [part] });
    let ask = match hub.way.send(Actor::Thread { thread: thread.clone() }, None, "ask.raise", raise, vec![]).await.unwrap().output {
        pill_proto::Output::Raised { ask } => ask.id,
        other => panic!("{other:?}"),
    };
    hub.way.send(actor.clone(), None, "ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
    (thread, ask)
}

/// The call [`books_approved`]'s yes is for.
fn accrual() -> Value {
    json!({ "integration": "bigcapital", "args": ["journals", "create", "--date", "2026-12-01", "--entry", "12:250.00:", "--entry", "45::250.00", "--publish"], "timeout_s": 20 })
}

/// `ask`'s yes was spent, and its outward action, closed, says it was not
/// sent: never that its outcome is unknown.
async fn says_not_sent(hub: &crate::Hub, ask: &pill_proto::AskId) {
    use pill_proto::{OutwardAction, OutwardActionStatus};
    let outward = || {
        let (record, ask) = (hub.record.clone(), ask.clone());
        async move {
            record
                .read(move |store| {
                    let ask = store.find::<pill_proto::Ask>(ask.as_str())?.unwrap();
                    assert!(ask.parts[0].answer.as_ref().unwrap().used.is_some(), "its yes was spent");
                    let pill_proto::PartSpec::PreflightApproval { outward_action_id: Some(id), .. } = &ask.parts[0].spec else { panic!("no outward action") };
                    Ok(store.find::<OutwardAction>(id.as_str())?.unwrap())
                })
                .await
                .unwrap()
        }
    };
    let mut logged = outward().await;
    for _ in 0..1_000 {
        if logged.status != OutwardActionStatus::Open {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
        logged = outward().await;
    }
    assert_eq!(logged.status, OutwardActionStatus::Cancelled, "{}", logged.summary);
    assert!(logged.summary.starts_with("Not sent"), "{}", logged.summary);
}

/// A run that spent a member's pre-flight yes and then waited on a wipe
/// that failed was never sent: its outward action says so, never that its
/// outcome is unknown.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_spent_on_a_run_a_failed_wipe_held_up_says_it_was_not_sent() {
    let (dir, hub, actor, node) = connected_hub("wipe-preflight").await;
    let machine = Machine::connect(&hub, &node, 1);
    let (thread, ask) = books_approved(&hub, &actor, &node).await;
    let files = hub.way.files().unwrap().clone();
    let key = (node.clone(), "bigcapital".to_owned(), "books".to_owned());
    drop({
        let turn = files.wipe_turn(&key).await;
        files.mark_unwiped(&key);
        turn
    });
    machine.wipes(Wiping::Refuses);
    let why = super::exec(&hub.way, &thread, &accrual()).await.unwrap_err();
    assert!(why.contains("a file of it is in use"), "{why}");
    says_not_sent(&hub, &ask).await;
    assert!(!machine.seen().iter().any(|seen| seen.starts_with("run ")), "{:?}", machine.seen());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Nor was one sent whose machine, there as its yes was spent, went before
/// it was queued: a thread's call is refused so, and the hub's own send of
/// an approved draft is told so in its answer, for an error is a lost one
/// there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_spent_on_a_run_whose_machine_went_before_it_was_queued_says_it_was_not_sent() {
    use super::super::outward_email_cal::NOT_SENT_KEY;
    use std::sync::atomic::{AtomicBool, Ordering};
    for draft in [false, true] {
        let (dir, hub, actor, node) = connected_hub("gone-preflight").await;
        let machine = Machine::connect(&hub, &node, 1);
        let (thread, ask) = books_approved(&hub, &actor, &node).await;
        let spent = std::sync::Arc::new(AtomicBool::new(false));
        let (run, on) = let_go(&hub, {
            let (way, spent) = (hub.way.clone(), spent.clone());
            async move {
                let claim = Box::pin(async move {
                    spent.store(true, Ordering::Relaxed);
                    Ok::<(), String>(())
                });
                match draft {
                    true => super::super::tools::exec_claiming(&way, &thread, &accrual(), claim).await,
                    false => super::exec(&way, &thread, &accrual()).await,
                }
            }
        })
        .await;
        assert_eq!(spent.load(Ordering::Relaxed), draft, "a draft's yes is spent by now");
        assert!(hub.way.outbox.take(&node, 1));
        on.notify_one();
        let ended = tokio::time::timeout(KEEPS_WAIT, run).await.expect("refused at once").unwrap();
        let away = "Studio is away".to_owned();
        assert_eq!(ended, if draft { Ok(json!({ (NOT_SENT_KEY): away })) } else { Err(away) }, "draft: {draft}");
        says_not_sent(&hub, &ask).await;
        assert!(machine.seen().is_empty(), "{:?}", machine.seen());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A session with no profile is stopped by its machine whatever has come of
/// its connection: another profile under `default` by now, or none
/// connected any more. One of a profile's is stopped as that very one, and
/// refused once it is removed, never run as another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_is_stopped_as_what_it_began_under() {
    use super::sessions::{HubTeardown, SessionTeardown as _, Teardown};
    use pill_proto::{IntegrationSessionKind, IntegrationSessionRow, IntegrationSessionState};
    let (dir, hub, actor, node) = connected_hub("stop-planned").await;
    let machine = Machine::connect(&hub, &node, 1);
    let files = hub.way.files().unwrap().clone();
    let teardown = HubTeardown { way: std::sync::Arc::downgrade(&hub.way) };
    let session = |integration: &str, kind: IntegrationSessionKind, profile_id: Option<pill_proto::IntegrationProfileId>| IntegrationSessionRow {
        id: "ise_01JD0000000000000000000001".parse().unwrap(),
        kind,
        integration_id: integration.into(),
        profile_id,
        thread_id: None,
        project_id: None,
        node_id: Some(node.clone()),
        provider_session_id: "s-1".into(),
        label: "Its session".into(),
        live_url: None,
        state: IntegrationSessionState::Stopping,
        stop_reason: None,
        error: None,
        started_at: 0,
        last_activity_at: 0,
        idle_ttl_ms: 1_000,
        expires_at: None,
        stopped_at: None,
        frame_count: 0,
        sandbox_os: None,
        live_stream_mode: None,
        width: None,
        height: None,
        controller: None,
        agent_paused: None,
        sandbox_provider: None,
        sandbox_made: None,
        created_rev: pill_proto::Revision(1),
        rev: pill_proto::Revision(1),
    };
    for (integration, kind) in [("agent-browser", IntegrationSessionKind::BrowserUseCloud), ("bitwarden", IntegrationSessionKind::VaultUnlock)] {
        let id = |what: &str| format!("{what}-{integration}");
        let connection = match send_wiped(&hub, &actor, &id("connect"), json!({ "name": "integration.connect", "args": { "integration_id": integration, "default_node": node } })).await {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let own = session(integration, kind, None);
        assert_eq!(teardown.stop(&own).await, Ok(Teardown::Stopped), "{integration}");
        let add = |id: String, name: &'static str| {
            let (hub, actor) = (&hub, &actor);
            async move {
                match send_wiped(hub, actor, &id, json!({ "name": "integration.profile_add", "args": { "integration_id": integration, "name": name, "slug": DEFAULT_PROFILE, "capability_tier": "standard" } })).await {
                    pill_proto::Output::Created { row } => row.id.parse::<pill_proto::IntegrationProfileId>().unwrap(),
                    other => panic!("{other:?}"),
                }
            }
        };
        let first = add(id("add"), "First").await;
        assert_eq!(teardown.stop(&own).await, Ok(Teardown::Stopped), "{integration}: a profile has `default`");
        let of_first = session(integration, kind, Some(first.clone()));
        assert_eq!(teardown.stop(&of_first).await, Ok(Teardown::Stopped), "{integration}: its own");

        send_wiped(&hub, &actor, &id("remove"), json!({ "name": "integration.profile_remove", "args": { "profile": first } })).await;
        let before = machine.seen().len();
        assert!(teardown.stop(&of_first).await.is_err_and(|why| why.contains("that profile was removed")), "{integration}: never as the connection's own");
        add(id("add-again"), "Second").await;
        assert!(teardown.stop(&of_first).await.is_err_and(|why| why.contains("that profile was removed")), "{integration}: nor as another's");
        assert_eq!(machine.seen().len(), before, "{integration}: neither was sent");

        // Nor does it wait on, or try, a wipe owed under `default`.
        let key = (node.clone(), integration.to_owned(), DEFAULT_PROFILE.to_owned());
        drop({
            let turn = files.wipe_turn(&key).await;
            files.mark_unwiped(&key);
            turn
        });
        machine.wipes(Wiping::Refuses);
        assert!(teardown.stop(&of_first).await.is_err_and(|why| why.contains("that profile was removed")), "{integration}: not for another's wipe");
        assert_eq!(machine.seen().len(), before, "{integration}: nor was that wipe tried");
        machine.wipes(Wiping::Does);

        send_wiped(&hub, &actor, &id("disconnect"), json!({ "name": "integration.disconnect", "args": { "connection": connection } })).await;
        assert_eq!(teardown.stop(&own).await, Ok(Teardown::Stopped), "{integration}: disconnected");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What is planned for a connection's own use holds to that connection,
/// its machine and its slug: a run goes no more once a profile has that
/// slug, and a setup step no more where the connection is kept elsewhere,
/// but for one begun on another machine than its own. Turned off, it is
/// there still.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connections_own_use_is_held_to_that_connection() {
    let (dir, hub, actor, node) = connected_hub("planned-own").await;
    let attic: NodeId = match send_wiped(&hub, &actor, "pair-attic", json!({ "name": "node.pair", "args": { "name": "Attic", "public_key": format!("sha256:{}", "2b".repeat(32)) } })).await {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let id = connection_of(&hub).await;
    let planned = |on: &NodeId| {
        let (way, args) = (hub.way.clone(), json!({ "integration_id": "github", "node_id": on }));
        async move { super::target_of(&way, &args, false).await.unwrap().planned }
    };
    let (own, elsewhere) = (planned(&node).await, planned(&attic).await);
    assert_eq!((&own, &elsewhere), (&Planned::Connection(id.clone()), &Planned::Elsewhere(id.clone())));
    // A setup step, then a run.
    let goes = |on: &NodeId, integration: &str, slug: &str, planned: &Planned| {
        let (record, key, planned) = (hub.record.clone(), (on.clone(), integration.to_owned(), slug.to_owned()), planned.clone());
        async move { record.read(move |store| Ok((super::profile_still_on(store, &key, &planned, Errand::Setup)?, super::profile_still_on(store, &key, &planned, Errand::Run)?))).await.unwrap() }
    };
    assert_eq!(goes(&node, "github", DEFAULT_PROFILE, &own).await, (true, true));
    assert_eq!(goes(&attic, "github", DEFAULT_PROFILE, &elsewhere).await, (true, true));
    assert_eq!(goes(&node, "github", "work", &own).await, (false, false), "a slug that is no profile's");
    assert_eq!(goes(&node, "linear", DEFAULT_PROFILE, &own).await, (false, false), "another integration's");

    send_wiped(&hub, &actor, "off", json!({ "name": "integration.update", "args": { "connection": id, "enabled": false } })).await;
    assert_eq!(goes(&node, "github", DEFAULT_PROFILE, &own).await, (true, true), "turned off");
    send_wiped(&hub, &actor, "on", json!({ "name": "integration.update", "args": { "connection": id, "enabled": true } })).await;
    send_wiped(&hub, &actor, "move", json!({ "name": "integration.update", "args": { "connection": id, "default_node": attic } })).await;
    assert_eq!(goes(&node, "github", DEFAULT_PROFILE, &own).await, (false, false), "moved");
    send_wiped(&hub, &actor, "move-back", json!({ "name": "integration.update", "args": { "connection": id, "default_node": node } })).await;

    let row = add_slugged(&hub, &actor, "add", DEFAULT_PROFILE).await;
    assert_eq!(goes(&node, "github", DEFAULT_PROFILE, &own).await, (true, false), "a profile has its slug");
    assert_eq!(goes(&node, "github", DEFAULT_PROFILE, &Planned::Profile(row.id)).await, (true, true));

    send_wiped(&hub, &actor, "disconnect", serde_json::to_value(disconnecting(&hub).await).unwrap()).await;
    assert_eq!(planned(&node).await, Planned::Unconnected);
    for (on, gone) in [(&node, &own), (&attic, &elsewhere)] {
        assert_eq!(goes(on, "github", DEFAULT_PROFILE, gone).await, (false, false), "disconnected");
        assert_eq!(goes(on, "github", DEFAULT_PROFILE, &Planned::Unconnected).await, (true, true), "a setup from then on");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A profile moved to another machine: nothing more is kept for it on the
/// one it left, nor run there, but for what stops what it began there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_profile_is_signed_in_only_where_it_is_now() {
    let (dir, hub, actor, node, row) = wiped_hub("clean-moved").await;
    let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: "Attic".into(), public_key: format!("sha256:{}", "2b".repeat(32)) });
    let attic: NodeId = match hub.record.apply(pill_proto::Envelope::new("pair-attic", actor.clone(), pair)).await.unwrap().output {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let (left, now) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
    left.keep("github", "work", "secret-P");
    send_wiped(&hub, &actor, "move", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": attic } })).await;
    assert!(signs_in(&hub, &node, &row, "secret-late").await.unwrap_err().contains("moved to another machine"));
    assert!(runs(&hub, &node, &row).await.unwrap_err().contains("moved to another machine"));
    let run = IntegrationRunSpec { integration_id: "github".into(), profile: "work".into(), program: "gh".into(), ..IntegrationRunSpec::default() };
    let stop = IntegrationOp::Exec { run, timeout_ms: 1_000, max_output_bytes: 4_096, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
    let stopped = hub.way.files().unwrap().integration_finishing(&node, &Planned::Profile(row.id.clone()), stop.clone(), KEEPS_WAIT).await;
    assert!(matches!(&stopped, Ok(IntegrationResult::Ran(out)) if out.stdout == "secret-P"), "{stopped:?}");
    signs_in(&hub, &attic, &row, "secret-new").await.unwrap();
    assert_eq!((left.kept("github", "work").as_deref(), now.kept("github", "work").as_deref()), (Some("secret-P"), Some("secret-new")));
    // Nor that, once it is removed.
    send_wiped(&hub, &actor, "remove", json!({ "name": "integration.profile_remove", "args": { "profile": row.id } })).await;
    assert!(hub.way.files().unwrap().integration_finishing(&node, &Planned::Profile(row.id.clone()), stop, KEEPS_WAIT).await.unwrap_err().contains("was removed"));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Another machine paired with the hub.
async fn another_machine(hub: &crate::Hub, actor: &Actor) -> NodeId {
    let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: "Attic".into(), public_key: format!("sha256:{}", "2b".repeat(32)) });
    match hub.record.apply(pill_proto::Envelope::new("pair-attic", actor.clone(), pair)).await.unwrap().output {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// The hub stopped, and started again on what it kept.
async fn started_again(hub: crate::Hub, dir: &std::path::Path) -> crate::Hub {
    hub.stop().await;
    crate::Hub::start(crate::Config::at(dir), std::sync::Arc::new(crate::ManualClock::at(1_900_000_100_000))).await.unwrap()
}

/// As its owner changes it, on the way in.
async fn on_the_way_in(hub: &crate::Hub, actor: &Actor, id: &str, command: Value) {
    let applied = hub.way.apply(pill_proto::Envelope::new(id, actor.clone(), serde_json::from_value::<Command>(command).unwrap())).await.unwrap();
    assert!(matches!(applied.output, pill_proto::Output::Done), "{id}: {:?}", applied.output);
}

/// A profile moved to another machine and then removed: wiped off both, the
/// one it left too. That one away as it was removed, and the hub started
/// again since: the next profile of that name still has it wiped before its
/// very first order there, once, and what it keeps from then on is never
/// wiped, however often the hub starts again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_profile_is_wiped_wherever_it_was_though_the_hub_started_again() {
    let (dir, hub, actor, node, row) = wiped_hub("used-moved").await;
    let attic = another_machine(&hub, &actor).await;
    let (left, now) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    assert!(hub.way.outbox.take(&node, 1));
    on_the_way_in(&hub, &actor, "move", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": attic } })).await;
    signs_in(&hub, &attic, &row, "secret-P2").await.unwrap();
    removes(&hub, &actor, &row).await;
    until_so("the wipe where it was last", || now.kept("github", "work").is_none()).await;
    assert_eq!(left.kept("github", "work").as_deref(), Some("secret-P"), "away");

    let hub = started_again(hub, &dir).await;
    assert!(hub.way.files().unwrap().wipe_pending(&work_on(&node)) && !hub.way.files().unwrap().wipes_pending_of(&attic, "github"));
    left.back(&hub, &node, 2);
    let again = add_wiped(&hub, &actor, "add-again").await;
    assert_eq!(runs(&hub, &node, &again).await.as_deref(), Ok("nothing"));
    signs_in(&hub, &node, &again, "secret-Q").await.unwrap();
    assert_eq!(left.seen(), ["set work: secret-P", "wipe work: Does", "run work: nothing", "set work: secret-Q"]);

    let hub = started_again(hub, &dir).await;
    assert!(!hub.way.files().unwrap().wipes_pending_of(&node, "github"));
    left.back(&hub, &node, 3);
    assert_eq!(runs(&hub, &node, &again).await.as_deref(), Ok("secret-Q"));
    assert_eq!(left.wiped(), 1);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A forge's profile moved to another machine, by itself or as its connection
/// is: what it kept on the one it left is wiped as it moves. Moved back, it
/// finds nothing of it, and what it signs in with from then on stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forges_profile_leaves_nothing_on_the_machine_it_is_moved_off() {
    let (dir, hub, actor, node, row) = wiped_hub("used-forge-moved").await;
    let attic = another_machine(&hub, &actor).await;
    let (left, now) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
    let connection = connection_of(&hub).await;
    let to = |by_connection: bool, node: &NodeId| match by_connection {
        true => json!({ "name": "integration.update", "args": { "connection": connection, "default_node": node } }),
        false => json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": node } }),
    };
    // It names no machine of its own until it is moved by itself.
    for (n, by_connection) in [true, false].into_iter().enumerate() {
        signs_in(&hub, &node, &row, "secret-P").await.unwrap();
        on_the_way_in(&hub, &actor, &format!("stays-{n}"), json!({ "name": "integration.profile_update", "args": { "profile": row.id, "name": format!("Named {n}") } })).await;
        on_the_way_in(&hub, &actor, &format!("move-{n}"), to(by_connection, &attic)).await;
        until_so("the wipe where it was", || left.kept("github", "work").is_none()).await;
        until_so("its end", || !hub.way.files().unwrap().wipe_pending(&work_on(&node))).await;
        signs_in(&hub, &attic, &row, "secret-P2").await.unwrap();
        assert_eq!((left.wiped(), now.wiped()), (n + 1, n));
        on_the_way_in(&hub, &actor, &format!("back-{n}"), to(by_connection, &node)).await;
        until_so("the wipe where it was since", || now.kept("github", "work").is_none()).await;
        until_so("its end", || !hub.way.files().unwrap().wipe_pending(&work_on(&attic))).await;
        assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("nothing"));
    }
    signs_in(&hub, &node, &row, "secret-Q").await.unwrap();
    assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-Q"));
    assert_eq!((left.wiped(), now.wiped()), (2, 2));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A forge's connection with no profile moved to another machine: the token it
/// kept on the one it left is wiped as it moves, and moved back it finds
/// nothing. Not where a profile pinned to that machine has its slug by now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forges_own_use_leaves_nothing_on_the_machine_it_is_moved_off() {
    let (dir, hub, actor, node) = connected_hub("used-forge-own").await;
    let attic = another_machine(&hub, &actor).await;
    let (left, now) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
    let connection = connection_of(&hub).await;
    let own = Planned::Connection(connection.clone());
    let place = |node: &NodeId| (node.clone(), "github".to_owned(), DEFAULT_PROFILE.to_owned());
    let to = |node: &NodeId| json!({ "name": "integration.update", "args": { "connection": connection, "default_node": node } });
    let files = hub.way.files().unwrap().clone();
    signs_in_planned(&hub, &node, &own, "secret-P").await.unwrap();
    // Set up where it is moved to before it is: that stays.
    signs_in_planned(&hub, &attic, &Planned::Elsewhere(connection.clone()), "secret-P2").await.unwrap();
    on_the_way_in(&hub, &actor, "move", to(&attic)).await;
    until_so("the wipe where it was", || left.kept("github", DEFAULT_PROFILE).is_none()).await;
    until_so("its end", || !files.wipe_pending(&place(&node))).await;
    assert_eq!(runs_planned(&hub, &attic, &own).await.ok().as_deref(), Some("secret-P2"));
    on_the_way_in(&hub, &actor, "back", to(&node)).await;
    until_so("the wipe where it was since", || now.kept("github", DEFAULT_PROFILE).is_none()).await;
    assert_eq!(runs_planned(&hub, &node, &own).await.ok().as_deref(), Some("nothing"));

    signs_in_planned(&hub, &node, &own, "secret-Q").await.unwrap();
    let row = add_slugged(&hub, &actor, "add", DEFAULT_PROFILE).await;
    send_wiped(&hub, &actor, "pin", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": node } })).await;
    let (command, used) = (serde_json::from_value::<Command>(to(&attic)).unwrap(), files.used_places());
    assert!(used.contains(&used_places::Used::of(&place(&node), connection.as_str())), "the premise");
    assert!(hub.record.read(move |store| wipe_targets(store, &command, &used)).await.unwrap().is_empty(), "the profile's by now");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A forge's connection moved once it has profiles: what its own use kept is
/// wiped off each machine that was on, whichever profile there is. But for the
/// one a profile of that slug is pinned to, whose it is by now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forges_own_use_is_wiped_as_it_is_moved_though_it_has_profiles() {
    // The profile's slug, and the machine it is pinned to.
    for (n, (slug, pinned)) in [(DEFAULT_PROFILE, Some("laptop")), (DEFAULT_PROFILE, Some("node")), (DEFAULT_PROFILE, None), ("work", None)].into_iter().enumerate() {
        let said = format!("{slug} pinned to {pinned:?}");
        let (dir, hub, actor, node) = connected_hub(&format!("used-forge-own-beside-{n}")).await;
        let attic = another_machine(&hub, &actor).await;
        let mut paired = Vec::new();
        for (name, key) in [("Cellar", "3c"), ("Laptop", "4d")] {
            let pair = json!({ "name": "node.pair", "args": { "name": name, "public_key": format!("sha256:{}", key.repeat(32)) } });
            let pill_proto::Output::Created { row } = send_wiped(&hub, &actor, &format!("pair-{name}"), pair).await else { panic!("no machine") };
            paired.push(row.id.parse::<NodeId>().unwrap());
        }
        let [cellar, laptop] = <[NodeId; 2]>::try_from(paired).unwrap();
        let connection = connection_of(&hub).await;
        let machines = [&node, &cellar, &laptop].map(|on| Machine::connect(&hub, on, 1));
        // On the one it is on, and set up on two others besides.
        for (on, planned) in [(&node, Planned::Connection(connection.clone())), (&cellar, Planned::Elsewhere(connection.clone())), (&laptop, Planned::Elsewhere(connection.clone()))] {
            signs_in_planned(&hub, on, &planned, "secret-P").await.unwrap();
        }
        let row = add_slugged(&hub, &actor, "add", slug).await;
        let pin = pinned.map(|on| if on == "node" { &node } else { &laptop });
        if let Some(pin) = pin {
            send_wiped(&hub, &actor, "pin", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": pin } })).await;
        }
        let files = hub.way.files().unwrap().clone();
        let own = |on: &NodeId| used_places::Used::of(&(on.clone(), "github".to_owned(), DEFAULT_PROFILE.to_owned()), connection.as_str());
        assert!([&node, &cellar, &laptop].iter().all(|on| files.used_places().contains(&own(on))), "{said}: the premise");
        let moved = json!({ "name": "integration.update", "args": { "connection": connection, "default_node": attic } });

        // Its own target first where the profile goes with it, which its
        // owner's assistant may be told of.
        let (command, used) = (serde_json::from_value::<Command>(moved.clone()).unwrap(), files.used_places());
        let targets = hub.record.read(move |store| wipe_targets(store, &command, &used)).await.unwrap();
        let of_row: Vec<_> = targets.iter().filter(|target| target.id == row.id.as_str()).map(|target| (&target.node, target.alert_assistant)).collect();
        assert_eq!(of_row, if pin.is_none() { vec![(&node, true)] } else { Vec::new() }, "{said}");
        assert!(targets.iter().filter(|target| target.id == connection.as_str()).all(|target| !target.alert_assistant), "{said}");

        on_the_way_in(&hub, &actor, "move", moved).await;
        let stays = [&node, &cellar, &laptop].map(|on| pin == Some(on));
        let kept = || machines.each_ref().map(|machine| machine.kept("github", DEFAULT_PROFILE).is_some());
        until_so("the wipe wherever it was", || kept() == stays).await;
        until_so("their end", || [&node, &cellar, &laptop].iter().all(|on| !files.wipes_pending_of(on, "github"))).await;
        assert_eq!(kept(), stays, "{said}");
        let left: Vec<_> = [&node, &cellar, &laptop].into_iter().filter(|on| files.used_places().contains(&own(on))).collect();
        assert_eq!(left, pin.into_iter().collect::<Vec<_>>(), "{said}");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Web Browser with no profile, its default machine changed or cleared: what it
/// kept on that one, and on one its owner set it up on besides, is there still,
/// for it to be moved back to, though the hub starts again. Disconnected, it is
/// wiped off both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_connections_own_use_is_wiped_wherever_it_was_as_it_is_disconnected() {
    const BROWSER: &str = "agent-browser";
    for cleared in [false, true] {
        let (dir, hub, actor, node) = connected_hub(&format!("used-own-moved-{cleared}")).await;
        let attic = another_machine(&hub, &actor).await;
        let pair = json!({ "name": "node.pair", "args": { "name": "Cellar", "public_key": format!("sha256:{}", "3c".repeat(32)) } });
        let pill_proto::Output::Created { row } = send_wiped(&hub, &actor, "pair-cellar", pair).await else { panic!("no machine") };
        let cellar: NodeId = row.id.parse().unwrap();
        send_wiped(&hub, &actor, "connect-browser", json!({ "name": "integration.connect", "args": { "integration_id": BROWSER, "default_node": node } })).await;
        let id = hub.record.read(|store| store.integration_connection_of(BROWSER)).await.unwrap().unwrap().id;
        let (left, beside) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
        for (on, planned) in [(&node, Planned::Connection(id.clone())), (&attic, Planned::Elsewhere(id.clone()))] {
            let secrets = pill_proto::integrations_exec::SecretMap([("BROWSER_USE_API_KEY".to_owned(), "secret-P".to_owned())].into());
            let op = IntegrationOp::ProfileSecretSet { integration_id: BROWSER.into(), profile: DEFAULT_PROFILE.into(), secrets, forge_hosts: Vec::new() };
            hub.way.files().unwrap().integration_planned(on, &planned, op, KEEPS_WAIT).await.unwrap();
        }
        let kept = || [&left, &beside].map(|machine| machine.kept(BROWSER, DEFAULT_PROFILE).is_some());
        let change = match cleared {
            true => json!({ "connection": id, "clear": ["default_node"] }),
            false => json!({ "connection": id, "default_node": cellar }),
        };
        on_the_way_in(&hub, &actor, "move", json!({ "name": "integration.update", "args": change })).await;

        let hub = started_again(hub, &dir).await;
        let files = hub.way.files().unwrap().clone();
        assert!(!files.wipes_pending_of(&node, BROWSER) && !files.wipes_pending_of(&attic, BROWSER), "cleared: {cleared}");
        left.back(&hub, &node, 2);
        beside.back(&hub, &attic, 2);
        // There to answer its own wipe, which is owed for as long as it is away.
        let _now = Machine::connect(&hub, &cellar, 2);
        assert_eq!(kept(), [true, true], "cleared: {cleared}");
        on_the_way_in(&hub, &actor, "disconnect", json!({ "name": "integration.disconnect", "args": { "connection": id } })).await;
        until_so("the wipe wherever it was", || kept() == [false, false]).await;
        until_so("their end", || files.used_places().iter().all(|used| used.integration != BROWSER)).await;
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The machine of the Git account it is on moved, by its owner or by his yes
/// to a thread's ask: its profile goes there with it, and what that kept on
/// the one it left is wiped, as by a move of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forges_profile_moved_with_its_git_account_leaves_nothing_where_it_was() {
    for by_ask in [false, true] {
        let (dir, hub, actor, node) = connected_hub("git-account-moved").await;
        let attic = another_machine(&hub, &actor).await;
        let (left, now) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
        let (account, row) = git_account(&hub, &actor, &node, "git-add").await;
        assert_eq!(row.node_id.as_ref(), Some(&node), "the premise");
        signs_in(&hub, &node, &row, "secret-P").await.unwrap();
        on_the_way_in(&hub, &actor, "git-login", json!({ "name": "git_account.update", "args": { "git_account": account, "login": "octo-too" } })).await;
        let args = json!({ "git_account": account, "sign_in": { "kind": "cli", "node": attic } });
        if by_ask {
            let thread: ThreadId = match send_wiped(&hub, &actor, "thread", json!({ "name": "thread.create", "args": { "title": "Tidy", "target": format!("node:{node}") } })).await {
                pill_proto::Output::Created { row } => row.id.parse().unwrap(),
                other => panic!("{other:?}"),
            };
            let ask = match hub.way.send(Actor::Thread { thread }, None, "git_account.update", args, vec![]).await.unwrap().output {
                pill_proto::Output::Raised { ask } => ask.id,
                other => panic!("{other:?}"),
            };
            assert_eq!(left.kept("github", &row.slug).as_deref(), Some("secret-P"), "only asked");
            let raised = ask.clone();
            let part = hub.record.read(move |store| store.find::<pill_proto::Ask>(raised.as_str())).await.unwrap().unwrap().parts[0].id.clone();
            hub.way.send(actor.clone(), None, "ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
        } else {
            on_the_way_in(&hub, &actor, "git-move", json!({ "name": "git_account.update", "args": args })).await;
        }
        until_so("the wipe where it was", || left.kept("github", &row.slug).is_none()).await;
        let place = (node.clone(), "github".to_owned(), row.slug.clone());
        until_so("its end", || !hub.way.files().unwrap().wipe_pending(&place)).await;
        let id = row.id.clone();
        let moved = hub.record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.unwrap().unwrap();
        assert_eq!(moved.node_id.as_ref(), Some(&attic), "by ask: {by_ask}");
        signs_in(&hub, &attic, &moved, "secret-P2").await.unwrap();
        assert_eq!(runs(&hub, &attic, &moved).await.as_deref(), Ok("secret-P2"));
        let wipes = |machine: &Machine| machine.seen().iter().filter(|seen| seen.starts_with("wipe ")).cloned().collect::<Vec<_>>();
        assert_eq!((wipes(&left), wipes(&now)), (vec![format!("wipe {}: Does", row.slug)], Vec::new()), "by ask: {by_ask}");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A Git account switched from a machine's CLI to a token pasted in Settings
/// goes to its connection's machine, whether the change names the new way in
/// or the token alone: the token is kept, and what its profile kept on the
/// machine it left is wiped. Refused, the token is let go of, and nothing is
/// moved or wiped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_git_account_given_a_pasted_token_leaves_nothing_on_its_clis_machine() {
    const PASTED: &str = "ghp_pasted0123456789";
    for named in [true, false] {
        let (dir, hub, actor, node) = connected_hub("git-account-pasted").await;
        let attic = another_machine(&hub, &actor).await;
        let (left, now) = (Machine::connect(&hub, &attic, 1), Machine::connect(&hub, &node, 1));
        let (account, row) = git_account(&hub, &actor, &attic, "git-add").await;
        assert_eq!(row.node_id.as_ref(), Some(&attic), "the premise: its connection's is another");
        signs_in(&hub, &attic, &row, "secret-P").await.unwrap();
        let mut args = json!({ "git_account": account, "token": PASTED });
        if named {
            args["sign_in"] = json!({ "kind": "app", "how": "token" });
        }
        let place = (attic.clone(), "github".to_owned(), row.slug.clone());
        let wipes = |machine: &Machine| machine.seen().iter().filter(|seen| seen.starts_with("wipe ")).cloned().collect::<Vec<_>>();
        let stands = async || {
            let id = row.id.clone();
            hub.record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.unwrap().unwrap()
        };
        let git_secrets = || hub.keys.secret_names().into_iter().map(|(name, _)| name).filter(|name| name.starts_with("git:")).collect::<Vec<_>>();

        let mut unnamed = args.clone();
        unnamed["login"] = json!("  ");
        let unnamed = serde_json::from_value::<Command>(json!({ "name": "git_account.update", "args": unnamed })).unwrap();
        assert!(hub.way.apply(pill_proto::Envelope::new("git-refused", actor.clone(), unnamed)).await.is_err(), "named: {named}");
        assert_eq!((stands().await.node_id.as_ref(), git_secrets()), (Some(&attic), Vec::new()), "named: {named}");
        assert!(!hub.way.files().unwrap().wipe_pending(&place) && wipes(&left).is_empty(), "named: {named}");
        assert_eq!(left.kept("github", &row.slug).as_deref(), Some("secret-P"), "named: {named}");

        on_the_way_in(&hub, &actor, "git-pasted", json!({ "name": "git_account.update", "args": args })).await;
        until_so("the wipe where it was", || left.kept("github", &row.slug).is_none()).await;
        until_so("its end", || !hub.way.files().unwrap().wipe_pending(&place)).await;
        let moved = stands().await;
        assert_eq!(moved.node_id, None, "on its connection's; named: {named}");
        let of = account.clone();
        let kept = hub.record.read(move |store| store.find::<pill_proto::GitAccount>(&of)).await.unwrap().unwrap();
        let pill_proto::GitSignIn::App { secret_ref, .. } = &kept.sign_in else { panic!("{kept:?}") };
        assert_eq!(git_secrets(), std::slice::from_ref(secret_ref), "named: {named}");
        assert_eq!(hub.keys.secret(secret_ref).map(|(value, _)| value).as_deref(), Some(PASTED), "named: {named}");
        signs_in(&hub, &node, &moved, "secret-P2").await.unwrap();
        assert_eq!(runs(&hub, &node, &moved).await.as_deref(), Ok("secret-P2"));
        assert_eq!((wipes(&left), wipes(&now)), (vec![format!("wipe {}: Does", row.slug)], Vec::new()), "named: {named}");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// An owner's own profile that goes to another machine with its Git account
/// is not checked yet there, nor is one the account pins to its machine or, as
/// it is removed, lets go of: a token kept on that one from before is not said to be its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_owners_own_profile_moved_with_its_git_account_is_not_checked_yet() {
    use pill_proto::ProfileAuthState::{Ok as Good, Unchecked};
    let (dir, hub, actor, node) = connected_hub("git-account-own-moved").await;
    let attic = another_machine(&hub, &actor).await;
    // Its connection names no machine.
    send_wiped(&hub, &actor, "connect-forgejo", json!({ "name": "integration.connect", "args": { "integration_id": "forgejo" } })).await;
    let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "forgejo", "name": "Own", "account_label": "octo", "capability_tier": "standard", "fields": { "server": "https://git.example.org" } } });
    let pill_proto::Output::Created { row: own } = send_wiped(&hub, &actor, "add-own", add).await else { panic!("no profile") };
    let id: pill_proto::IntegrationProfileId = own.id.parse().unwrap();
    let passes = async |key: &str| {
        let passed = json!({ "name": "hub.integration_profile_checked", "args": { "profile": id, "auth_state": "ok" } });
        hub.record.hub(key.to_owned(), serde_json::from_value::<Command>(passed).unwrap()).await.unwrap();
    };
    let files = hub.way.files().unwrap().clone();
    let stands = async || {
        let of = id.clone();
        let row = hub.record.read(move |store| store.find::<IntegrationProfileRow>(of.as_str())).await.unwrap().unwrap();
        (row.node_id, row.auth_state, files.git_token_checked(&id, "git.example.org").await)
    };
    passes("passed-nowhere").await;
    assert_eq!(stands().await, (None, Good, true), "the premise: on no machine, and checked");
    let add = json!({ "name": "git_account.add", "args": { "forge": "forgejo", "host": "git.example.org", "login": "octo", "sign_in": { "kind": "cli", "node": node } } });
    let pill_proto::Output::Created { row: account } = send_wiped(&hub, &actor, "git-add", add).await else { panic!("no account") };
    assert_eq!(stands().await, (Some(node.clone()), Unchecked, false), "pinned to the account's machine");
    passes("passed").await;
    assert_eq!(stands().await, (Some(node.clone()), Good, true), "the premise: on the account's machine, and checked there");
    for (id, change, after) in [
        ("git-same", json!({ "sign_in": { "kind": "cli", "node": node } }), (Some(node.clone()), Good, true)),
        ("git-move", json!({ "sign_in": { "kind": "cli", "node": attic } }), (Some(attic.clone()), Unchecked, false)),
    ] {
        let mut args = change.clone();
        args["git_account"] = json!(account.id);
        on_the_way_in(&hub, &actor, id, json!({ "name": "git_account.update", "args": args })).await;
        assert_eq!(stands().await, after, "{change}");
    }
    passes("passed-moved").await;
    assert_eq!(stands().await, (Some(attic.clone()), Good, true), "the premise: checked where it moved to");
    on_the_way_in(&hub, &actor, "git-remove", json!({ "name": "git_account.remove", "args": { "git_account": account.id } })).await;
    assert_eq!(stands().await, (None, Unchecked, false), "let go of");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A yes to a thread's change of a Git account, refused as it is told, is
/// spent: never done again at a later start, over whatever was changed since.
/// Nothing is moved or wiped for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_yes_to_a_git_accounts_change_is_spent() {
    let (dir, hub, actor, node) = connected_hub("git-account-refused-yes").await;
    let attic = another_machine(&hub, &actor).await;
    let left = Machine::connect(&hub, &node, 1);
    let (account, row) = git_account(&hub, &actor, &node, "git-add").await;
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    let thread: ThreadId = match send_wiped(&hub, &actor, "thread", json!({ "name": "thread.create", "args": { "title": "Tidy", "target": format!("node:{node}") } })).await {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    // An account with no login is refused only as it is done.
    let args = json!({ "git_account": account, "login": "  ", "sign_in": { "kind": "cli", "node": attic } });
    let ask = match hub.way.send(Actor::Thread { thread }, None, "git_account.update", args, vec![]).await.unwrap().output {
        pill_proto::Output::Raised { ask } => ask.id,
        other => panic!("{other:?}"),
    };
    let part_of = async || {
        let raised = ask.clone();
        hub.record.read(move |store| store.find::<pill_proto::Ask>(raised.as_str())).await.unwrap().unwrap().parts.remove(0)
    };
    let part = part_of().await.id;
    let told = hub.way.send(actor.clone(), None, "ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" }, "through": "web" }), vec![]).await;
    let why = format!("{:?}", told.expect_err("a login of nothing"));
    assert!(why.contains("could not be done") && !why.contains("was kept"), "refused and spent: {why}");
    let answer = part_of().await.answer.expect("its yes");
    assert!(answer.used.is_some(), "left to be done again: {answer:?}");
    let id = row.id.clone();
    let stands = hub.record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.unwrap().unwrap();
    assert_eq!(stands.node_id.as_ref(), Some(&node));
    assert!(!hub.way.files().unwrap().wipe_pending(&(node.clone(), "github".to_owned(), row.slug.clone())));
    assert_eq!(left.kept("github", &row.slug).as_deref(), Some("secret-P"));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Only where the profile goes with its Git account does that leave anything:
/// one its owner put on a machine himself, or had before on its connection's,
/// stays there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_git_accounts_move_leaves_only_what_its_profile_is_moved_off() {
    async fn left(hub: &crate::Hub, account: &str, change: Value) -> Vec<NodeId> {
        let mut args = change;
        args["git_account"] = json!(account);
        let command = serde_json::from_value::<Command>(json!({ "name": "git_account.update", "args": args })).unwrap();
        hub.record.read(move |store| wipe_targets(store, &command, &[])).await.unwrap().into_iter().map(|target| target.node).collect()
    }
    let cli = |node: &NodeId| json!({ "sign_in": { "kind": "cli", "node": node } });
    let app = json!({ "sign_in": { "kind": "app", "secret_ref": "git:octo", "how": "token" } });
    let (dir, hub, actor, node) = connected_hub("git-account-moves").await;
    let attic = another_machine(&hub, &actor).await;
    let (account, row) = git_account(&hub, &actor, &node, "git-add").await;
    assert_eq!(left(&hub, &account, cli(&attic)).await, std::slice::from_ref(&node));
    for (change, why) in [(cli(&node), "as it was"), (json!({ "login": "octo-too" }), "its login alone"), (app.clone(), "on its connection's, which is that one")] {
        assert_eq!(left(&hub, &account, change).await, Vec::<NodeId>::new(), "{why}");
    }
    assert!(left(&hub, "gac_01ARZ3NDEKTSV4RRFFQ69G5F01", cli(&attic)).await.is_empty(), "no such account");
    // Signed in by the app from another machine's, it is on its connection's.
    send_wiped(&hub, &actor, "git-move", json!({ "name": "git_account.update", "args": { "git_account": account, "sign_in": { "kind": "cli", "node": attic } } })).await;
    assert_eq!(left(&hub, &account, app).await, std::slice::from_ref(&attic));
    // Put on a machine by its owner, it stays there.
    send_wiped(&hub, &actor, "pin", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": node } })).await;
    assert!(left(&hub, &account, cli(&attic)).await.is_empty(), "its owner's own word");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);

    // His own from before the account was, on its connection's machine.
    let (dir, hub, actor, node, row) = wiped_hub("git-account-moves-own").await;
    let attic = another_machine(&hub, &actor).await;
    let (account, tied) = git_account(&hub, &actor, &node, "git-add").await;
    assert!(tied.id == row.id && tied.git_config.is_some() && tied.node_id.is_none(), "the premise");
    assert!(left(&hub, &account, cli(&attic)).await.is_empty(), "it stays on its connection's");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A forge's profile given another server is not checked yet: what its last
/// check passed at is not where its token would go next. Its server said
/// again as it was, or anything else of it changed, moves nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forges_profile_given_another_server_is_not_checked_yet() {
    use pill_proto::ProfileAuthState::{Ok as Good, Unchecked};
    let (dir, hub, actor, node) = connected_hub("forge-server-changed").await;
    send_wiped(&hub, &actor, "connect-forgejo", json!({ "name": "integration.connect", "args": { "integration_id": "forgejo", "default_node": node } })).await;
    let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "forgejo", "name": "Work", "capability_tier": "standard", "fields": { "server": "https://git.example.org" } } });
    let pill_proto::Output::Created { row } = send_wiped(&hub, &actor, "add", add).await else { panic!("no profile") };
    let id: pill_proto::IntegrationProfileId = row.id.parse().unwrap();
    let checked = async |n: usize| {
        let passed = json!({ "name": "hub.integration_profile_checked", "args": { "profile": id, "auth_state": "ok" } });
        hub.record.hub(format!("passed-{n}"), serde_json::from_value::<Command>(passed).unwrap()).await.unwrap();
    };
    let stands = async || {
        let of = id.clone();
        hub.record.read(move |store| store.find::<IntegrationProfileRow>(of.as_str())).await.unwrap().unwrap().auth_state
    };
    let files = hub.way.files().unwrap().clone();
    for (n, (change, host, after)) in [
        (json!({ "name": "Renamed" }), "git.example.org", Good),
        (json!({ "fields": { "server": "https://GIT.example.org/" } }), "git.example.org", Good),
        (json!({ "fields": { "server": "https://git.example.net" } }), "git.example.net", Unchecked),
        (json!({ "clear": ["fields"] }), "codeberg.org", Unchecked),
        (json!({ "fields": { "server": "https://codeberg.org" } }), "codeberg.org", Good),
        // Its way in names its server, so its own `host` is not that.
        (json!({ "host": "code.example.org" }), "codeberg.org", Good),
        (json!({ "clear": ["fields"] }), "codeberg.org", Unchecked),
        (json!({ "host": "git.example.net" }), "codeberg.org", Unchecked),
        (json!({ "git": { "forge": "forgejo", "base_url": "https://code.example.net" } }), "codeberg.org", Unchecked),
    ]
    .into_iter()
    .enumerate()
    {
        checked(n).await;
        assert_eq!(stands().await, Good, "the premise: {change}");
        let mut args = change.clone();
        args["profile"] = json!(id);
        on_the_way_in(&hub, &actor, &format!("change-{n}"), json!({ "name": "integration.profile_update", "args": args })).await;
        assert_eq!(stands().await, after, "{change}");
        assert_eq!(files.git_token_checked(&id, host).await, after == Good, "{change}");
    }
    // Found good there by a check, one kept from before is its own; its
    // repositories' other server is not what was checked.
    checked(99).await;
    assert!(files.git_token_checked(&id, "codeberg.org").await && !files.git_token_checked(&id, "code.example.net").await);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A forge's check still running as its profile is given another server says
/// nothing of that one: passed at the old, a token kept from before is not
/// said to be the new one's own. A check begun since is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_begun_at_a_forges_old_server_says_nothing_of_its_new_one() {
    use pill_proto::ProfileAuthState::{Ok as Good, Unchecked};
    let (dir, hub, actor, node) = connected_hub("forge-server-midcheck").await;
    send_wiped(&hub, &actor, "connect-forgejo", json!({ "name": "integration.connect", "args": { "integration_id": "forgejo", "default_node": node } })).await;
    let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "forgejo", "name": "Work", "capability_tier": "standard", "fields": { "server": "https://git.example.org" } } });
    let pill_proto::Output::Created { row } = send_wiped(&hub, &actor, "add", add).await else { panic!("no profile") };
    let id: pill_proto::IntegrationProfileId = row.id.parse().unwrap();
    let entry = hub.way.custom_plugins.for_owner().get("forgejo").expect("shipped").clone();
    let begun = async || {
        let (of, forge) = (id.clone(), entry.clone());
        let (row, at) = hub
            .record
            .read(move |store| {
                let row = store.find::<IntegrationProfileRow>(of.as_str())?.unwrap();
                let at = health::checked_at(store, &forge, &row)?;
                Ok((row, at))
            })
            .await
            .unwrap();
        super::Target { entry: entry.clone(), row: Some(row), node: node.clone(), at: Some(at), planned: super::Planned::Profile(id.clone()) }
    };
    let passed = IntegrationResult::Probed { found: true, ok: true, reason: None };
    let files = hub.way.files().unwrap().clone();
    let old = begun().await;
    on_the_way_in(&hub, &actor, "server", json!({ "name": "integration.profile_update", "args": { "profile": id, "fields": { "server": "https://git.example.net" } } })).await;
    super::super::checked(&hub.way, &old, &passed).await;
    assert_eq!(begun().await.row.unwrap().auth_state, Unchecked);
    assert!(!files.git_token_checked(&id, "git.example.net").await);
    super::super::checked(&hub.way, &begun().await, &passed).await;
    assert_eq!(begun().await.row.unwrap().auth_state, Good);
    assert!(files.git_token_checked(&id, "git.example.net").await);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A forge's check still running as its profile is given another slug says
/// nothing of it under that one: what passed was signed in under the old, which
/// is wiped, and a token left under the new is not said to be its own. A check
/// begun since is. Begun as the owner's own test begins ([`super::target_of`]).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_begun_under_a_forges_old_slug_says_nothing_of_its_new_one() {
    use pill_proto::ProfileAuthState::{Ok as Good, Unchecked};
    let (dir, hub, actor, node) = connected_hub("forge-slug-midcheck").await;
    send_wiped(&hub, &actor, "connect-forgejo", json!({ "name": "integration.connect", "args": { "integration_id": "forgejo", "default_node": node } })).await;
    let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "forgejo", "name": "Work", "slug": "work", "capability_tier": "standard", "fields": { "server": "https://git.example.org" } } });
    let pill_proto::Output::Created { row } = send_wiped(&hub, &actor, "add", add).await else { panic!("no profile") };
    let id: pill_proto::IntegrationProfileId = row.id.parse().unwrap();
    let begun = async || super::target_of(&hub.way, &json!({ "integration_id": "forgejo", "profile_id": id }), true).await.unwrap();
    let stands = async || begun().await.row.unwrap().auth_state;
    let passed = IntegrationResult::Probed { found: true, ok: true, reason: None };
    let files = hub.way.files().unwrap().clone();
    super::super::checked(&hub.way, &begun().await, &passed).await;
    assert_eq!(stands().await, Good);

    let old = begun().await;
    // Another name alone is no other slug: the check is of it still.
    on_the_way_in(&hub, &actor, "name", json!({ "name": "integration.profile_update", "args": { "profile": id, "name": "Forge" } })).await;
    let ended = IntegrationResult::Probed { found: true, ok: false, reason: Some("its test failed: 401 Unauthorized".into()) };
    super::super::checked(&hub.way, &old, &ended).await;
    assert_eq!(stands().await, pill_proto::ProfileAuthState::Expired, "named otherwise, the check is kept");
    super::super::checked(&hub.way, &old, &passed).await;
    assert_eq!(stands().await, Good);

    on_the_way_in(&hub, &actor, "rename", json!({ "name": "integration.profile_update", "args": { "profile": id, "slug": "home" } })).await;
    assert_eq!(stands().await, Unchecked, "the premise");
    for late in [&passed, &ended] {
        super::super::checked(&hub.way, &old, late).await;
        assert_eq!(stands().await, Unchecked, "{late:?}");
        assert!(!files.git_token_checked(&id, "git.example.org").await, "{late:?}");
    }
    super::super::checked(&hub.way, &begun().await, &passed).await;
    assert_eq!(stands().await, Good, "a check begun since");
    assert!(files.git_token_checked(&id, "git.example.org").await);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A check still running as its profile is given another slug is kept just
/// where the profile stays as it was signed in: a hosted server's, one the hub
/// hands its sign-in over to again, and one with nothing to sign in to. One
/// whose machine keeps its sign-in under the slug is made not checked yet, and
/// the check says nothing of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_across_a_new_slug_is_kept_just_where_the_sign_in_is() {
    use pill_proto::ProfileAuthState::{Expired, Ok as Good, Unchecked};
    let (dir, hub, actor, node) = connected_hub("slug-midcheck").await;
    for (integration, fields, by_slug) in [
        ("wacli", json!({}), true),
        ("coingecko", json!({}), false),
        ("whoop", json!({ "client_id": "client-1" }), false),
        ("comfyui", json!({}), false),
    ] {
        let entry = catalog().get(integration).expect("shipped").clone();
        assert_eq!(super::super::oauth_pkce::signs_in(&entry, None), integration == "whoop", "{integration}: the premise");
        assert_eq!(super::super::signed_in_by_slug(&entry, None), by_slug, "{integration}");
        send_wiped(&hub, &actor, &format!("connect-{integration}"), json!({ "name": "integration.connect", "args": { "integration_id": integration, "default_node": node } })).await;
        let add = json!({ "name": "integration.profile_add", "args": { "integration_id": integration, "name": "Work", "slug": "work", "fields": fields } });
        let pill_proto::Output::Created { row } = send_wiped(&hub, &actor, &format!("add-{integration}"), add).await else { panic!("{integration}: no profile") };
        let id: pill_proto::IntegrationProfileId = row.id.parse().unwrap();
        let begun = async || super::target_of(&hub.way, &json!({ "integration_id": integration, "profile_id": id }), true).await.unwrap();
        let stands = async || begun().await.row.unwrap().auth_state;
        super::super::checked_as(&hub.way, &begun().await, health::Found::Ok, None).await;
        assert_eq!(stands().await, Good, "{integration}");

        let old = begun().await;
        assert_eq!(old.at.as_ref().unwrap().slug.as_deref(), by_slug.then_some("work"), "{integration}");
        let (of, row) = (entry.clone(), old.row.clone().unwrap());
        let read = hub.record.read(move |store| health::checked_at(store, &of, &row)).await.unwrap();
        assert_eq!(Some(read), old.at, "{integration}: every check begins alike");

        on_the_way_in(&hub, &actor, &format!("rename-{integration}"), json!({ "name": "integration.profile_update", "args": { "profile": id, "slug": "home" } })).await;
        let after = if by_slug { Unchecked } else { Good };
        assert_eq!(stands().await, after, "{integration}: renamed");
        // What it found last, either way: a sign-in ended, then one good.
        let ended = health::Found::Broken { state: Expired, transient: false, reason: "its sign-in ended".into() };
        super::super::checked_as(&hub.way, &old, ended, None).await;
        assert_eq!(stands().await, if by_slug { Unchecked } else { Expired }, "{integration}");
        super::super::checked_as(&hub.way, &old, health::Found::Ok, None).await;
        assert_eq!(stands().await, after, "{integration}");
        super::super::checked_as(&hub.way, &begun().await, health::Found::Ok, None).await;
        assert_eq!(stands().await, Good, "{integration}: a check begun since");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A forge's profile back on the machine it left, at another server now: what
/// it kept there before is wiped all the same, whichever server that was for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forges_profile_moved_back_at_another_server_is_still_wiped() {
    let (dir, hub, actor, node, row) = wiped_hub("wipe-forge-server").await;
    let attic = another_machine(&hub, &actor).await;
    let id = row.id.clone();
    let left = hub.record.read(move |store| wipe_target(store, &store.find::<IntegrationProfileRow>(id.as_str())?.unwrap())).await.unwrap().unwrap();
    on_the_way_in(&hub, &actor, "move", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": attic } })).await;
    on_the_way_in(&hub, &actor, "back", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": node, "host": "git.example.net" } })).await;
    let taken = async |target: WipeTarget| hub.record.read(move |store| target.taken(store)).await.unwrap();
    assert!(!taken(left.clone()).await);
    let at = left.at.clone().map(|at| pill_proto::IntegrationCheckedAt { provider: Some("another".into()), ..at });
    assert!(taken(WipeTarget { at, ..left.clone() }).await, "its way in changed since");
    assert!(taken(WipeTarget { at: None, ..left }).await, "where it stood is not known");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Its machine away as it moved, and the hub started again since: moved
/// back, it is wiped before its first order there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forges_profile_moved_off_a_machine_away_is_wiped_before_it_is_used_there_again() {
    let (dir, hub, actor, node, row) = wiped_hub("used-forge-away").await;
    let attic = another_machine(&hub, &actor).await;
    let left = Machine::connect(&hub, &node, 1);
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    assert!(hub.way.outbox.take(&node, 1));
    on_the_way_in(&hub, &actor, "move", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": attic } })).await;
    on_the_way_in(&hub, &actor, "back", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": node } })).await;
    let hub = started_again(hub, &dir).await;
    assert!(hub.way.files().unwrap().wipe_pending(&work_on(&node)));
    left.back(&hub, &node, 2);
    assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("nothing"));
    assert_eq!(left.seen(), ["set work: secret-P", "wipe work: Does", "run work: nothing"]);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A hub that stopped once a forge's profile was moved, and before it knew that
/// what it left is to be wiped, finds so as it starts again: the machine it left
/// is asked as it is back, with nobody using that name there. Where it is now,
/// and a profile that was not moved, nothing is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_stopped_as_a_forges_profile_moved_still_has_what_it_left_wiped() {
    for by_connection in [true, false] {
        let (dir, hub, actor, node, row) = wiped_hub(&format!("used-forge-cut-short-{by_connection}")).await;
        let attic = another_machine(&hub, &actor).await;
        let (left, now) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
        signs_in(&hub, &node, &row, "secret-P").await.unwrap();
        // Not moved, it is owed nothing as a hub starts.
        let hub = started_again(hub, &dir).await;
        assert!(!hub.way.files().unwrap().wipe_pending(&work_on(&node)), "the premise");
        // Straight to the record, as a hub that stops right then leaves it.
        let to = match by_connection {
            true => json!({ "name": "integration.update", "args": { "connection": connection_of(&hub).await, "default_node": attic } }),
            false => json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": attic } }),
        };
        send_wiped(&hub, &actor, "move", to).await;
        now.back(&hub, &attic, 2);
        signs_in(&hub, &attic, &row, "secret-P2").await.unwrap();
        assert!(!hub.way.files().unwrap().wipes_pending_of(&node, "github"), "known to nobody yet");

        let hub = started_again(hub, &dir).await;
        let files = hub.way.files().unwrap().clone();
        assert!(files.wipe_pending(&work_on(&node)) && !files.wipes_pending_of(&attic, "github"));
        // Another machine back asks nothing of it.
        now.back(&hub, &attic, 3);
        wipes_node_back(&hub.way, &attic);
        left.back(&hub, &node, 3);
        wipes_node_back(&hub.way, &node);
        until_so("the wipe where it was", || left.kept("github", "work").is_none()).await;
        until_so("its end", || !files.wipe_pending(&work_on(&node))).await;
        assert_eq!((left.wiped(), now.wiped(), now.kept("github", "work").as_deref()), (1, 0, Some("secret-P2")), "by connection: {by_connection}");
        assert_eq!(files.used_places(), [used_places::Used::of(&work_on(&attic), row.id.as_str())]);

        // Done once: not asked again, and moved back, what it signs in with stays.
        on_the_way_in(&hub, &actor, "back", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": node } })).await;
        signs_in(&hub, &node, &row, "secret-Q").await.unwrap();
        let hub = started_again(hub, &dir).await;
        left.back(&hub, &node, 4);
        wipes_node_back(&hub.way, &node);
        assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-Q"));
        assert_eq!(left.wiped(), 1);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Where a profile is now says what it left is to be wiped for a forge's alone,
/// and only where it is on a machine that is named, and is another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_forges_profile_on_another_machine_is_owed_a_wipe_for_it() {
    use super::used_places::{owed, Used};
    let (dir, hub, actor, node, row) = wiped_hub("owed-forge-moved").await;
    let attic = another_machine(&hub, &actor).await;
    send_wiped(&hub, &actor, "connect-vercel", json!({ "name": "integration.connect", "args": { "integration_id": "vercel", "default_node": node } })).await;
    let pill_proto::Output::Created { row: site } = send_wiped(&hub, &actor, "add-vercel", json!({ "name": "integration.profile_add", "args": { "integration_id": "vercel", "name": "Site", "slug": "work" } })).await else { panic!("no profile") };
    let is_owed = async |integration: &str, by: &str| {
        let used = Used::of(&(node.clone(), integration.to_owned(), "work".to_owned()), by);
        hub.record.read(move |store| owed(store, &used)).await.unwrap()
    };
    assert!(!is_owed("github", row.id.as_str()).await && !is_owed("vercel", &site.id).await);
    for (id, profile) in [("move", row.id.to_string()), ("move-site", site.id.clone())] {
        send_wiped(&hub, &actor, id, json!({ "name": "integration.profile_update", "args": { "profile": profile, "node": attic } })).await;
    }
    assert!(is_owed("github", row.id.as_str()).await, "a forge's, moved");
    assert!(!is_owed("vercel", &site.id).await, "any other may be moved back");
    send_wiped(&hub, &actor, "unpin", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "clear": ["node"] } })).await;
    assert!(!is_owed("github", row.id.as_str()).await, "on its connection's again");
    send_wiped(&hub, &actor, "nowhere", json!({ "name": "integration.update", "args": { "connection": connection_of(&hub).await, "clear": ["default_node"] } })).await;
    assert!(!is_owed("github", row.id.as_str()).await, "used on any");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Only a move to a machine that is named, and is another, leaves anything,
/// and only a forge's: any other integration's profile may be moved back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_forges_move_to_another_machine_leaves_something_to_wipe() {
    let (dir, hub, actor, node, row) = wiped_hub("wipe-forge-moves").await;
    let attic = another_machine(&hub, &actor).await;
    send_wiped(&hub, &actor, "connect-vercel", json!({ "name": "integration.connect", "args": { "integration_id": "vercel", "default_node": node } })).await;
    let pill_proto::Output::Created { row: site } = send_wiped(&hub, &actor, "add-vercel", json!({ "name": "integration.profile_add", "args": { "integration_id": "vercel", "name": "Site" } })).await else { panic!("no profile") };
    let rows = hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap();
    let id_of = |integration: &str| rows.iter().find(|row| row.integration_id == integration).unwrap().id.clone();
    let (github, vercel) = (id_of("github"), id_of("vercel"));
    let used = vec![used_places::Used::of(&work_on(&node), row.id.as_str()), used_places::Used::of(&work_on(&attic), row.id.as_str())];
    let left = async |name: &str, args: Value| -> Vec<NodeId> {
        let (command, used) = (serde_json::from_value::<Command>(json!({ "name": name, "args": args })).unwrap(), used.clone());
        hub.record.read(move |store| wipe_targets(store, &command, &used)).await.unwrap().into_iter().map(|target| target.node).collect()
    };
    assert_eq!(left("integration.profile_update", json!({ "profile": row.id, "node": attic })).await, std::slice::from_ref(&node));
    assert_eq!(left("integration.update", json!({ "connection": github, "default_node": attic })).await, std::slice::from_ref(&node));
    for (name, args) in [
        ("integration.profile_update", json!({ "profile": row.id, "node": node })),
        ("integration.profile_update", json!({ "profile": row.id, "clear": ["node"] })),
        ("integration.profile_update", json!({ "profile": row.id, "slug": "work", "name": "Same" })),
        ("integration.update", json!({ "connection": github, "default_node": node })),
        ("integration.update", json!({ "connection": github, "clear": ["default_node"] })),
        ("integration.profile_update", json!({ "profile": site.id, "node": attic })),
        ("integration.update", json!({ "connection": vercel, "default_node": attic })),
    ] {
        assert_eq!(left(name, args.clone()).await, Vec::<NodeId>::new(), "{name} {args}");
    }
    // Given another name as it moves, it leaves both.
    assert_eq!(left("integration.profile_update", json!({ "profile": row.id, "node": attic, "slug": "home" })).await.len(), 2);
    // One pinned stays as its connection moves.
    send_wiped(&hub, &actor, "pin", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": node } })).await;
    assert!(left("integration.update", json!({ "connection": github, "default_node": attic })).await.is_empty());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A profile given another name leaves what it kept under the old one, which
/// is wiped: whoever is added under that next finds nothing of it, and what
/// it signs in with under the new one stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_renamed_profile_leaves_nothing_under_its_old_name() {
    let (dir, hub, actor, node, row) = wiped_hub("used-renamed").await;
    let machine = Machine::connect(&hub, &node, 1);
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    // Named as it is: nothing is.
    on_the_way_in(&hub, &actor, "rename-not", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "slug": "work", "name": "Same" } })).await;
    on_the_way_in(&hub, &actor, "rename", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "slug": "home" } })).await;
    until_so("the wipe", || machine.kept("github", "work").is_none()).await;
    until_so("its end", || !hub.way.files().unwrap().wipes_pending_of(&node, "github")).await;
    signs_in_as(&hub, &node, "home", Some(&row.id), "secret-P2").await.unwrap();
    send_wiped(&hub, &actor, "add-other", json!({ "name": "integration.profile_add", "args": { "integration_id": "github", "name": "Other", "slug": "work", "capability_tier": "standard" } })).await;
    let other = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|p| p.slug == "work").unwrap();
    assert_eq!(runs(&hub, &node, &other).await.as_deref(), Ok("nothing"));
    assert_eq!((machine.wiped(), machine.kept("github", "home").as_deref()), (1, Some("secret-P2")));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// One removed with nothing reserved for it: the next of its name has it
/// wiped all the same, once though many of its orders come at once, and none
/// of them loses what another signed in with.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_place_another_used_is_wiped_once_before_the_first_of_many_orders() {
    let (dir, hub, actor, node, row) = wiped_hub("used-many").await;
    let machine = Machine::connect(&hub, &node, 1);
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    send_wiped(&hub, &actor, "remove", json!({ "name": "integration.profile_remove", "args": { "profile": row.id } })).await;
    assert!(!hub.way.files().unwrap().wipes_pending_of(&node, "github"), "the premise");
    let again = add_wiped(&hub, &actor, "add-again").await;
    let hub = std::sync::Arc::new(hub);
    let orders: Vec<_> = (0..16)
        .map(|_| {
            let (hub, node, again) = (hub.clone(), node.clone(), again.clone());
            tokio::spawn(async move { signs_in(&hub, &node, &again, "secret-Q").await })
        })
        .collect();
    for order in orders {
        order.await.unwrap().unwrap();
    }
    assert_eq!((machine.wiped(), machine.kept("github", "work").as_deref()), (1, Some("secret-Q")), "{:?}", machine.seen());
    assert_eq!(machine.seen()[1], "wipe work: Does");
    std::sync::Arc::into_inner(hub).expect("its last").stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A hub gone back to one from before the list, then updated again: a
/// profile found signed in meanwhile, which this hub never noted, is not
/// wiped for the one before it. One never found so is, and so is one of a
/// hosted server's, whose check asks no machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_an_older_hub_kept_is_not_wiped_for_the_one_before_it() {
    use super::used_places::{settled, Settled, Used};
    use std::collections::HashSet;
    let (dir, hub, actor, node, row) = wiped_hub("used-older").await;
    let at = work_on(&node);
    let gone = Used::of(&at, "ipf_01ARZ3NDEKTSV4RRFFQ69G5FA1");
    let finds = |used: Vec<Used>, hosted: bool| {
        let record = hub.record.clone();
        async move { record.read(move |store| settled(store, &used, &HashSet::new(), |_| hosted)).await.unwrap() }
    };
    let owed = Settled { owed: vec![at.clone()], anothers: vec![] };
    assert_eq!(finds(vec![gone.clone()], false).await, owed, "never found signed in");
    let checked = pill_proto::IntegrationProfileChecked::found(row.id.clone(), ProfileAuthState::Ok, None);
    hub.record.hub("checked".to_owned(), Command::HubIntegrationProfileChecked(checked)).await.unwrap();
    let own = Used::of(&at, row.id.as_str());
    assert_eq!(finds(vec![gone.clone()], false).await, Settled { owed: vec![], anothers: vec![own.clone()] });
    assert_eq!(finds(vec![gone.clone()], true).await, owed);
    // One this hub knew it was to wipe is, however that one was found.
    let (known, used) = (HashSet::from([at.clone()]), vec![gone.clone()]);
    assert_eq!(hub.record.read(move |store| settled(store, &used, &known, |_| false)).await.unwrap(), owed);
    assert_eq!(finds(vec![gone.clone(), own.clone()], false).await, owed, "it was used by this hub, so not there");
    assert_eq!(finds(vec![own.clone()], false).await, Settled::default(), "its own");
    // Its connection's own use, there while that is.
    let connection = connection_of(&hub).await;
    let connections = Used::of(&(node.clone(), "github".into(), DEFAULT_PROFILE.into()), connection.as_str());
    assert_eq!(finds(vec![connections.clone()], false).await, Settled::default());
    send_wiped(&hub, &actor, "disconnect", serde_json::to_value(disconnecting(&hub).await).unwrap()).await;
    assert_eq!(finds(vec![connections.clone()], false).await.owed, [connections.place()]);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What an older hub had it sign in with is known to be that profile's own
/// from the hub's start on: moved before it runs anything here, and then
/// removed, it is wiped off the machine it left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_an_older_hub_kept_is_wiped_with_its_own_profile() {
    use super::used_places::Used;
    let (dir, hub, _, node, row) = wiped_hub("used-older-own").await;
    let at = work_on(&node);
    assert!(hub.way.files().unwrap().note_places(vec![Used::of(&at, "ipf_01ARZ3NDEKTSV4RRFFQ69G5FA1")], super::used_places::Noting::Use));
    let checked = pill_proto::IntegrationProfileChecked::found(row.id.clone(), ProfileAuthState::Ok, None);
    hub.record.hub("checked".to_owned(), Command::HubIntegrationProfileChecked(checked)).await.unwrap();
    let hub = started_again(hub, &dir).await;
    let files = hub.way.files().unwrap();
    assert!(!files.wipe_pending(&at));
    assert_eq!(files.used_places(), [Used::of(&at, row.id.as_str())]);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

async fn told_at_least(hub: &crate::Hub, least: usize) -> Vec<String> {
    let mut told = Vec::new();
    for _ in 0..4_000 {
        told = told_wiped(hub).await;
        if told.len() >= least {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    told
}

/// Until every wipe begun so far is over: done, or given up on and its owner
/// told. What is not there by then never comes of them.
async fn wipes_over(hub: &crate::Hub) {
    tokio::time::timeout(Duration::from_secs(60), hub.way.files().unwrap().wipe_tasks_over()).await.expect("the wipes' end never came");
}

/// Given a removed profile's name while that one's wipe is still to be done,
/// a profile found signed in before is not taken for one an older hub signed
/// in there, though the hub starts again before it runs: the removed one's
/// sign-in is wiped first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_renamed_profile_never_starts_on_a_removed_ones_sign_in() {
    let (dir, hub, actor, node, row) = wiped_hub("used-renamed-onto").await;
    let machine = Machine::connect(&hub, &node, 1);
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    send_wiped(&hub, &actor, "add-home", json!({ "name": "integration.profile_add", "args": { "integration_id": "github", "name": "Home", "slug": "home", "capability_tier": "standard" } })).await;
    let home = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|p| p.slug == "home").unwrap();
    signs_in_as(&hub, &node, "home", Some(&home.id), "secret-Q").await.unwrap();
    let checked = pill_proto::IntegrationProfileChecked::found(home.id.clone(), ProfileAuthState::Ok, None);
    hub.record.hub("checked".to_owned(), Command::HubIntegrationProfileChecked(checked)).await.unwrap();
    assert!(hub.way.outbox.take(&node, 1));
    removes(&hub, &actor, &row).await;
    assert_eq!(told_at_least(&hub, 1).await.len(), 1);
    machine.back(&hub, &node, 2);
    on_the_way_in(&hub, &actor, "rename", json!({ "name": "integration.profile_update", "args": { "profile": home.id, "slug": "work" } })).await;
    let old = (node.clone(), "github".to_owned(), "home".to_owned());
    until_so("the old name's wipe", || machine.kept("github", "home").is_none() && !hub.way.files().unwrap().wipe_pending(&old)).await;
    let hub = started_again(hub, &dir).await;
    assert!(hub.way.files().unwrap().wipe_pending(&work_on(&node)));
    machine.back(&hub, &node, 3);
    assert_eq!(runs_as(&hub, &node, "work", Some(&home.id)).await.as_deref(), Ok("nothing"));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The wipe told of as not done, and done as another first uses that name:
/// what it left beside is told too, on its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_left_is_told_though_the_failed_wipe_was_told_before() {
    let (dir, hub, actor, node, row) = wiped_hub("used-left-again").await;
    let machine = Machine::connect(&hub, &node, 1);
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    assert!(hub.way.outbox.take(&node, 1));
    removes(&hub, &actor, &row).await;
    assert_eq!(told_at_least(&hub, 1).await.len(), 1);
    machine.wipes(Wiping::Leaves);
    machine.back(&hub, &node, 2);
    let again = add_wiped(&hub, &actor, "add-again").await;
    assert_eq!(runs(&hub, &node, &again).await.as_deref(), Ok("nothing"));
    let told = told_at_least(&hub, 2).await;
    assert!(told.len() == 2 && told.iter().any(|text| text.starts_with("Pill removed the profile")), "{told:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Where the old name could not be noted as used, that it is not noted does
/// not say it was wiped: it is, all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_renamed_profiles_old_name_is_wiped_though_it_could_not_be_noted() {
    let (dir, hub, actor, node, row) = wiped_hub("used-unnoted").await;
    let machine = Machine::connect(&hub, &node, 1);
    machine.keep("github", "work", "secret-P");
    let keys = rusqlite::Connection::open(dir.join("keys.db")).unwrap();
    keys.busy_timeout(Duration::from_secs(10)).unwrap();
    keys.execute_batch("CREATE TRIGGER unnoted BEFORE INSERT ON secret WHEN NEW.name = 'remote_mcp:@used' BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;").unwrap();
    let files = hub.way.files().unwrap().clone();
    assert!(!files.note_places(vec![super::used_places::Used::of(&work_on(&node), row.id.as_str())], super::used_places::Noting::Use), "the premise");
    on_the_way_in(&hub, &actor, "rename", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "slug": "home" } })).await;
    until_so("the wipe", || machine.kept("github", "work").is_none()).await;
    until_so("its end", || !files.wipe_pending(&work_on(&node))).await;
    assert_eq!(machine.wiped(), 1);
    drop(keys);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// GitHub's account `octo`, signed in on `node`, and the profile it is on.
async fn git_account(hub: &crate::Hub, actor: &Actor, node: &NodeId, id: &str) -> (String, IntegrationProfileRow) {
    let add = json!({ "name": "git_account.add", "args": { "forge": "github", "login": "octo", "sign_in": { "kind": "cli", "node": node } } });
    let pill_proto::Output::Created { row: account } = send_wiped(hub, actor, id, add).await else { panic!("no account") };
    let row = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "github").expect("its profile");
    (account.id, row)
}

/// Another forge's Git account is on a custom-tier `git` connection no
/// plugin is behind: never listed to the owner as a plugin the hub lost,
/// nor disconnected as one, while a connection whose plugin is lost is
/// both still.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_forges_git_account_is_never_a_lost_plugin() {
    const LOST: &str = "com.example.lost";
    let (dir, hub, actor, node) = connected_hub("git-account-other-forge").await;
    let sign_in = json!({ "kind": "cli", "node": node, "program": "git" });
    let add = json!({ "name": "git_account.add", "args": { "forge": "other", "base_url": "https://forge.example.net/git", "login": "pill", "sign_in": sign_in } });
    send_wiped(&hub, &actor, "git-add", add).await;
    send_wiped(&hub, &actor, "connect-lost", json!({ "name": "integration.connect", "args": { "integration_id": LOST, "tier": "custom", "default_node": node } })).await;
    let tier_of = |id: &'static str| {
        let hub = &hub;
        async move { hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap().into_iter().find(|row| row.integration_id == id).map(|row| row.tier) }
    };
    assert_eq!(tier_of("git").await, Some(pill_proto::IntegrationTier::Custom), "where the account moved");

    let listed = client_catalog(&hub.way, &actor, &json!({})).await.unwrap();
    let ids: Vec<&str> = listed["plugins"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [LOST]);

    let refused = plugin_command(&hub.way, &actor, PLUGIN_REMOVE_COMMAND, &json!({ "plugin": "git" })).await.unwrap_err();
    assert!(refused.to_string().contains("no plugin"), "{refused}");
    assert!(tier_of("git").await.is_some(), "still connected");
    plugin_command(&hub.way, &actor, PLUGIN_REMOVE_COMMAND, &json!({ "plugin": LOST })).await.unwrap();
    assert_eq!(tier_of(LOST).await, None);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A Git account removed, by its owner or by his yes to a thread's ask:
/// what the profile made for it kept is wiped at once, on the machine it
/// left too, with nobody using its name again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_git_accounts_profile_kept_goes_with_the_account() {
    for by_ask in [false, true] {
        let (dir, hub, actor, node) = connected_hub("git-account-gone").await;
        let attic = another_machine(&hub, &actor).await;
        let (left, now) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
        let (account, row) = git_account(&hub, &actor, &node, "git-add").await;
        signs_in(&hub, &node, &row, "secret-P").await.unwrap();
        on_the_way_in(&hub, &actor, "move", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": attic } })).await;
        signs_in(&hub, &attic, &row, "secret-P2").await.unwrap();
        if by_ask {
            let thread: ThreadId = match send_wiped(&hub, &actor, "thread", json!({ "name": "thread.create", "args": { "title": "Tidy", "target": format!("node:{node}") } })).await {
                pill_proto::Output::Created { row } => row.id.parse().unwrap(),
                other => panic!("{other:?}"),
            };
            let ask = match hub.way.send(Actor::Thread { thread }, None, "git_account.remove", json!({ "git_account": account }), vec![]).await.unwrap().output {
                pill_proto::Output::Raised { ask } => ask.id,
                other => panic!("{other:?}"),
            };
            assert!(now.kept("github", &row.slug).is_some(), "only asked");
            let raised = ask.clone();
            let part = hub.record.read(move |store| store.find::<pill_proto::Ask>(raised.as_str())).await.unwrap().unwrap().parts[0].id.clone();
            hub.way.send(actor.clone(), None, "ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
        } else {
            on_the_way_in(&hub, &actor, "git-remove", json!({ "name": "git_account.remove", "args": { "git_account": account } })).await;
        }
        for (machine, at) in [(&left, &node), (&now, &attic)] {
            until_so("its wipe", || machine.kept("github", &row.slug).is_none()).await;
            let place = (at.clone(), "github".to_owned(), row.slug.clone());
            until_so("the wipe's end", || !hub.way.files().unwrap().wipe_pending(&place)).await;
            assert_eq!(machine.seen().iter().filter(|seen| seen.starts_with("wipe ")).count(), 1, "by ask: {by_ask}");
        }
        assert!(hub.way.files().unwrap().used_places().is_empty());
        assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// GitHub's account `login`, signed in by a token the hub keeps, and the
/// profile made for it: on its connection's machine, where it never ran.
async fn token_account(hub: &crate::Hub, actor: &Actor, login: &str) -> (String, IntegrationProfileRow) {
    let add = json!({ "name": "git_account.add", "args": { "forge": "github", "login": login, "sign_in": { "kind": "app", "secret_ref": format!("git:{login}"), "how": "token" } } });
    let pill_proto::Output::Created { row: account } = send_wiped(hub, actor, &format!("git-add-{login}"), add).await else { panic!("no account") };
    let rows = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap();
    let of = |row: &IntegrationProfileRow| row.git_config.as_ref().and_then(|git| git.legacy_git_account.as_ref()).is_some_and(|id| id.as_str() == account.id);
    let row = rows.into_iter().find(of).expect("its profile");
    assert_eq!(row.node_id, None, "the premise: on its connection's machine");
    (account.id, row)
}

/// A thread on `node`, to ask its owner for what it may not do itself.
async fn asking_thread(hub: &crate::Hub, actor: &Actor, node: &NodeId) -> Actor {
    match send_wiped(hub, actor, "thread", json!({ "name": "thread.create", "args": { "title": "Tidy", "target": format!("node:{node}") } })).await {
        pill_proto::Output::Created { row } => Actor::Thread { thread: row.id.parse().unwrap() },
        other => panic!("{other:?}"),
    }
}

/// What `thread` asks for by sending `name`: the ask, as an answer names it.
async fn asked_for(hub: &crate::Hub, thread: &Actor, name: &str, args: Value) -> Value {
    match hub.way.send(thread.clone(), None, name, args, vec![]).await.unwrap().output {
        pill_proto::Output::Raised { ask } => json!({ "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": "yes" } }),
        other => panic!("{other:?}"),
    }
}

/// A Git account whose profile never used the machine it is on, removed by its
/// owner or by his yes to a thread's ask, that machine refusing: he is told of
/// nothing left there, for nothing is known to be. It is still to be wiped all
/// the same, known to a hub started again too. Only asked for, or refused,
/// nothing is noted as used there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_git_account_never_used_on_its_machine_is_wiped_without_an_alert() {
    for by_ask in [false, true] {
        let (dir, hub, actor, node) = connected_hub("git-account-unused").await;
        let machine = Machine::connect(&hub, &node, 1);
        machine.wipes(Wiping::Refuses);
        let (account, row) = token_account(&hub, &actor, "octo").await;
        let files = hub.way.files().unwrap().clone();
        assert!(files.used_places().is_empty(), "the premise");
        if by_ask {
            let thread = asking_thread(&hub, &actor, &node).await;
            let mut no = asked_for(&hub, &thread, "git_account.remove", json!({ "git_account": account })).await;
            no["value"] = json!({ "kind": "no" });
            hub.way.send(actor.clone(), None, "ask.answer", no, vec![]).await.unwrap();
            assert!(files.used_places().is_empty(), "asked for, and refused");
            let yes = asked_for(&hub, &thread, "git_account.remove", json!({ "git_account": account })).await;
            assert!(files.used_places().is_empty(), "only asked for");
            hub.way.send(actor.clone(), None, "ask.answer", yes, vec![]).await.unwrap();
        } else {
            on_the_way_in(&hub, &actor, "git-remove", json!({ "name": "git_account.remove", "args": { "git_account": account } })).await;
        }
        wipes_over(&hub).await;
        assert_eq!(machine.seen().iter().filter(|seen| seen.starts_with("wipe ")).count(), 3, "by ask: {by_ask}");
        assert_eq!(told_wiped(&hub).await, Vec::<String>::new(), "by ask: {by_ask}");
        let place = (node.clone(), "github".to_owned(), row.slug.clone());
        assert!(files.wipe_pending(&place));
        assert_eq!(files.used_places(), [super::used_places::Used::of(&place, row.id.as_str())]);
        drop(files);
        let hub = started_again(hub, &dir).await;
        assert!(hub.way.files().unwrap().wipe_pending(&place));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A place first used once it was read, as the account is being removed, is
/// wiped as any used one is: that its machine refuses is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_place_used_as_its_git_account_is_removed_is_told_of() {
    let (dir, hub, actor, node) = connected_hub("git-account-used-late").await;
    let machine = Machine::connect(&hub, &node, 1);
    machine.wipes(Wiping::Refuses);
    let (account, row) = token_account(&hub, &actor, "octo").await;
    let remove: Command = serde_json::from_value(json!({ "name": "git_account.remove", "args": { "git_account": account } })).unwrap();
    let leaving = leaving_with_git_account(&hub.way, &remove).await;
    assert!(leaving.targets.is_empty() && leaving.unused.len() == 1, "the premise");
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    let applied = hub.record.apply(pill_proto::Envelope::new("git-remove", actor.clone(), remove)).await.unwrap();
    spawn_git_account_wipes(&hub.way, &applied, leaving);
    let told = told_at_least(&hub, 1).await;
    assert!(told.len() == 1 && told[0].starts_with(&format!("Pill couldn't remove the sign-in kept for GitHub \u{b7} {} from ", row.slug)), "{told:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// `of` health checked on `node`, as in the background: what the machine says
/// does not matter here.
async fn looks_at(hub: &crate::Hub, node: &NodeId, of: &IntegrationProfileRow) {
    let run = IntegrationRunSpec { integration_id: "github".into(), profile: of.slug.clone(), program: "gh".into(), ..IntegrationRunSpec::default() };
    let look = IntegrationOp::Probe { run, timeout_ms: 1_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };
    let _ = hub.way.files().unwrap().integration_for_profile(node, Some(&of.id), look, KEEPS_WAIT).await;
}

/// A health check of `of`'s kept in the record, as it ends.
async fn found_signed_out(hub: &crate::Hub, id: &str, of: &IntegrationProfileRow) {
    let found = pill_proto::IntegrationProfileChecked::found(of.id.clone(), ProfileAuthState::Expired, None);
    hub.record.hub(id.to_owned(), Command::HubIntegrationProfileChecked(found)).await.unwrap();
    let id = of.id.to_string();
    let row = hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap();
    assert!(row.last_tested_at.is_some() && row.health_last_ok_at.is_none(), "the premise");
}

/// Health checks leave no sign-in on a machine: a Git account's that were all
/// that went there is wiped, and its owner told of nothing as that fails, though
/// the hub started again since. One signed in there too, before a check or after,
/// is told of.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_git_account_only_health_checked_on_its_machine_is_wiped_without_an_alert() {
    // All at once, as the polled ones below. None waits long between its wipes.
    let cases = [None, Some("before"), Some("after")].map(|signed_in| tokio::spawn(async move {
        let (dir, hub, actor, node) = connected_hub(&format!("git-account-looked-at-{}", signed_in.unwrap_or("never"))).await;
        let machine = Machine::connect(&hub, &node, 1);
        let (account, row) = token_account(&hub, &actor, "octo").await;
        if signed_in == Some("before") {
            signs_in(&hub, &node, &row, "secret-P").await.unwrap();
        }
        for check in ["first", "second"] {
            looks_at(&hub, &node, &row).await;
            found_signed_out(&hub, check, &row).await;
        }
        if signed_in == Some("after") {
            signs_in(&hub, &node, &row, "secret-P").await.unwrap();
        }
        let place = (node.clone(), "github".to_owned(), row.slug.clone());
        let used = super::used_places::Used::of(&place, row.id.as_str());
        assert!(hub.way.outbox.take(&node, 1));
        let hub = started_again(hub, &dir).await;
        let files = hub.way.files().unwrap().clone();
        files.wipe_backoff.set([Duration::from_millis(10); 2]).unwrap();
        assert_eq!(files.used_places(), std::slice::from_ref(&used), "{signed_in:?}");
        machine.back(&hub, &node, 2);
        machine.wipes(Wiping::Refuses);
        on_the_way_in(&hub, &actor, "git-remove", json!({ "name": "git_account.remove", "args": { "git_account": account } })).await;
        // One signed in is told of by then, so a late alert of the other would
        // be too.
        wipes_over(&hub).await;
        assert_eq!(machine.seen().iter().filter(|seen| seen.starts_with("wipe ")).count(), 3, "{signed_in:?}");
        assert_eq!(told_wiped(&hub).await.len(), usize::from(signed_in.is_some()), "{signed_in:?}");
        assert!(files.wipe_pending(&place) && files.used_places() == [used], "{signed_in:?}");
        drop(files);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }));
    for case in futures_util::future::join_all(cases).await {
        case.unwrap();
    }
}

/// What a machine starts by itself is known for what it may leave there, as a
/// health check is: a Git account's polled by its triggers alone is wiped, and
/// its owner told of nothing as that fails. An MCP server started there may have
/// signed in, whichever came first, and so may what ran on a hub from before the
/// list: that is told of.
#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_git_account_only_polled_on_its_machine_is_wiped_without_an_alert() {
    use crate::files::{StartedThere, Starts};
    use pill_proto::TriggerRunKind::{McpPoll, Poll, Stream};
    const POLLED: StartedThere = StartedThere::Trigger(Poll);
    // Whether it was tested before the list was kept, what starts there in turn,
    // and whether a sign-in may be left by it.
    let cases: [(bool, &[StartedThere], bool); 6] = [
        (false, &[POLLED, POLLED], false),
        (false, &[POLLED, StartedThere::McpServer], true),
        (false, &[StartedThere::McpServer, POLLED], true),
        (false, &[POLLED, StartedThere::Trigger(McpPoll)], true),
        (false, &[POLLED, StartedThere::Trigger(Stream)], true),
        (true, &[POLLED, POLLED], true),
    ];
    // All at once, each on a hub and in a task of its own: most of the time is
    // the hubs' starting. None waits long between its wipes.
    let cases = cases.into_iter().enumerate().map(|(case, (tested, started, left))| tokio::spawn(async move {
        let (dir, hub, actor, node) = connected_hub(&format!("git-account-polled-{case}")).await;
        let machine = Machine::connect(&hub, &node, 1);
        machine.wipes(Wiping::Refuses);
        let (account, row) = token_account(&hub, &actor, "octo").await;
        if tested {
            found_signed_out(&hub, "before", &row).await;
        }
        let files = hub.way.files().unwrap().clone();
        files.wipe_backoff.set([Duration::from_millis(10); 2]).unwrap();
        let place = (node.clone(), "github".to_owned(), row.slug.clone());
        let used = super::used_places::Used::of(&place, row.id.as_str());
        for what in started {
            assert_eq!(files.starts(&[(place.clone(), Some(row.id.clone()))], *what).await, Ok(vec![Starts::Clean]), "{started:?}");
        }
        assert_eq!(files.used_places(), std::slice::from_ref(&used), "{started:?}");
        assert_eq!(files.may_keep_sign_in(&used), Ok(left), "{started:?}, tested: {tested}");
        on_the_way_in(&hub, &actor, "git-remove", json!({ "name": "git_account.remove", "args": { "git_account": account } })).await;
        wipes_over(&hub).await;
        assert_eq!(machine.seen().iter().filter(|seen| seen.starts_with("wipe ")).count(), 3, "{started:?}");
        assert_eq!(told_wiped(&hub).await.len(), usize::from(left), "{started:?}, tested: {tested}");
        assert!(files.wipe_pending(&place), "{started:?}");
        drop(files);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }));
    for case in futures_util::future::join_all(cases).await {
        case.unwrap();
    }
}

/// Tested, with no machine of it listed, a Git account's profile was used by a
/// hub from before the list: it may be signed in there, so that its machine
/// refuses is told. So it is once that machine is back and only checked since.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_git_account_tested_before_the_list_was_kept_is_told_of() {
    for checked_since in [false, true] {
        let (dir, hub, actor, node) = connected_hub("git-account-from-before").await;
        let machine = Machine::connect(&hub, &node, 1);
        machine.wipes(Wiping::Refuses);
        let (account, row) = token_account(&hub, &actor, "octo").await;
        found_signed_out(&hub, "before", &row).await;
        assert!(hub.way.files().unwrap().used_places().is_empty(), "the premise");
        if checked_since {
            looks_at(&hub, &node, &row).await;
            found_signed_out(&hub, "since", &row).await;
        }
        on_the_way_in(&hub, &actor, "git-remove", json!({ "name": "git_account.remove", "args": { "git_account": account } })).await;
        let told = told_at_least(&hub, 1).await;
        assert!(told.len() == 1 && told[0].starts_with(&format!("Pill couldn't remove the sign-in kept for GitHub \u{b7} {} from ", row.slug)), "since: {checked_since}, {told:?}");
        assert_eq!(machine.seen().iter().filter(|seen| seen.starts_with("wipe ")).count(), 3);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A profile added under the name a Git account's had, and signed in before the
/// wipe of that one's is begun, keeps its sign-in: the one before never used
/// that place, so nothing there is its.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_signed_in_under_a_removed_git_accounts_name_keeps_its_sign_in() {
    let (dir, hub, actor, node) = connected_hub("git-account-name-again").await;
    let machine = Machine::connect(&hub, &node, 1);
    let (account, gone) = token_account(&hub, &actor, "octo").await;
    let remove: Command = serde_json::from_value(json!({ "name": "git_account.remove", "args": { "git_account": account } })).unwrap();
    let leaving = leaving_with_git_account(&hub.way, &remove).await;
    assert!(leaving.targets.is_empty() && leaving.unused.len() == 1, "the premise");
    let applied = hub.record.apply(pill_proto::Envelope::new("git-remove", actor.clone(), remove)).await.unwrap();
    let next = add_slugged(&hub, &actor, "add-next", &gone.slug).await;
    assert!(next.id != gone.id && next.slug == gone.slug, "the premise");
    signs_in(&hub, &node, &next, "secret-N").await.unwrap();

    spawn_git_account_wipes(&hub.way, &applied, leaving);
    wipes_over(&hub).await;
    let (files, place) = (hub.way.files().unwrap(), (node.clone(), "github".to_owned(), next.slug.clone()));
    assert!(!files.wipe_pending(&place));
    assert_eq!(files.used_places(), [super::used_places::Used::of(&place, next.id.as_str())]);
    assert_eq!(runs(&hub, &node, &next).await.as_deref(), Ok("secret-N"));
    assert!(!machine.seen().iter().any(|seen| seen.starts_with("wipe ")), "{:?}", machine.seen());
    assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// An answer is read for what the Git accounts its asks would remove leave, and
/// for no other's: not one an ask only changes, nor one no ask names.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_is_read_for_the_git_accounts_its_asks_remove_alone() {
    let (dir, hub, actor, node) = connected_hub("git-account-asks").await;
    let _machine = Machine::connect(&hub, &node, 1);
    let (removed, gone) = token_account(&hub, &actor, "octo").await;
    let (changed, kept) = token_account(&hub, &actor, "hubot").await;
    let (_, unnamed) = token_account(&hub, &actor, "monalisa").await;
    for row in [&gone, &kept, &unnamed] {
        signs_in(&hub, &node, row, "secret-P").await.unwrap();
    }
    let thread = asking_thread(&hub, &actor, &node).await;
    let removes = asked_for(&hub, &thread, "git_account.remove", json!({ "git_account": removed })).await;
    let changes = asked_for(&hub, &thread, "git_account.update", json!({ "git_account": changed, "login": "hubot-2" })).await;
    let left = async |name: &str, args: Value| {
        let answer: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        let leaving = leaving_with_git_account(&hub.way, &answer).await;
        assert!(leaving.unused.is_empty(), "each was used");
        leaving.targets.into_iter().map(|target| target.id).collect::<Vec<_>>()
    };
    assert_eq!(left("ask.answer", changes.clone()).await, Vec::<String>::new());
    assert_eq!(left("ask.answer", removes.clone()).await, [gone.id.to_string()]);
    assert_eq!(left("ask.answer_many", json!({ "answers": [changes, removes] })).await, [gone.id.to_string()]);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A profile its owner had before the Git account was tied to it stays as
/// the account is removed, and what it keeps does too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_that_outlives_its_git_account_is_not_wiped() {
    let (dir, hub, actor, node, row) = wiped_hub("git-account-own").await;
    let machine = Machine::connect(&hub, &node, 1);
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    let (account, tied) = git_account(&hub, &actor, &node, "git-add").await;
    assert!(tied.id == row.id && tied.git_config.is_some(), "the premise");
    let remove: Command = serde_json::from_value(json!({ "name": "git_account.remove", "args": { "git_account": account } })).unwrap();
    let leaving = leaving_with_git_account(&hub.way, &remove).await;
    assert_eq!(leaving.targets.len(), 1, "which stays is not known before");
    let applied = hub.way.apply(pill_proto::Envelope::new("git-remove", actor.clone(), remove)).await.unwrap();
    assert!(applied.events.iter().any(|event| event.kind == pill_proto::EventKind::GitAccountRemoved));
    spawn_git_account_wipes(&hub.way, &applied, leaving);
    wipes_over(&hub).await;
    assert!(!hub.way.files().unwrap().wipe_pending(&work_on(&node)));
    assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-P"));
    assert_eq!(machine.wiped(), 0);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// GitHub's connection names no machine: it and its profiles are used on any.
async fn on_any_machine(hub: &crate::Hub, actor: &Actor) {
    let connection = connection_of(hub).await;
    on_the_way_in(hub, actor, "any-machine", json!({ "name": "integration.update", "args": { "connection": connection, "clear": ["default_node"] } })).await;
}

/// GitHub's account `octo`, signed in on `node`, added as its owner does, on the
/// way in: onto `own`, the one profile there.
async fn tied_on_the_way_in(hub: &crate::Hub, actor: &Actor, node: &NodeId, own: &IntegrationProfileRow) -> String {
    let add: Command = serde_json::from_value(json!({ "name": "git_account.add", "args": { "forge": "github", "login": "octo", "sign_in": { "kind": "cli", "node": node } } })).unwrap();
    let applied = hub.way.apply(pill_proto::Envelope::new("git-add", actor.clone(), add)).await.unwrap();
    let pill_proto::Output::Created { row: account } = applied.output else { panic!("no account") };
    let row = profile_now(hub, own).await;
    assert_eq!(row.git_config.and_then(|git| git.legacy_git_account).map(|id| id.to_string()), Some(account.id.clone()), "the premise: onto its owner's own");
    account.id
}

/// `of`, as the record has it now.
async fn profile_now(hub: &crate::Hub, of: &IntegrationProfileRow) -> IntegrationProfileRow {
    let id = of.id.to_string();
    hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().expect("its owner's own, which stays")
}

/// A forge's profile used on any machine, pinned to a Git account's as that is
/// tied to it: what it left on any other is wiped at once, with no hub started
/// again and nobody using its name there. What it keeps where it is stays. One
/// away then is known to be owed it from then on, and is asked as it is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_profile_left_elsewhere_is_wiped_as_a_git_account_pins_it() {
    for away in [false, true] {
        let (dir, hub, actor, node, row) = wiped_hub(&format!("git-account-pins-{away}")).await;
        let attic = another_machine(&hub, &actor).await;
        let (now, left) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
        on_any_machine(&hub, &actor).await;
        signs_in(&hub, &node, &row, "secret-P").await.unwrap();
        signs_in(&hub, &attic, &row, "secret-P2").await.unwrap();
        let files = hub.way.files().unwrap().clone();
        assert!(!files.wipes_pending_of(&node, "github") && !files.wipes_pending_of(&attic, "github"), "the premise");
        if away {
            assert!(hub.way.outbox.take(&attic, 1));
        }

        tied_on_the_way_in(&hub, &actor, &node, &row).await;
        assert_eq!(profile_now(&hub, &row).await.node_id.as_ref(), Some(&node), "the premise: pinned");
        if away {
            until_so("its wipe, known to be owed", || files.unwiped_since(&work_on(&attic)).is_some()).await;
            assert_eq!(left.kept("github", "work").as_deref(), Some("secret-P2"), "away");
            left.back(&hub, &attic, 2);
            wipes_node_back(&hub.way, &attic);
        }
        until_so("the wipe where it was", || left.kept("github", "work").is_none()).await;
        until_so("its end", || !files.wipe_pending(&work_on(&attic))).await;
        assert!(!files.wipe_pending(&work_on(&node)));
        assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-P"));
        assert_eq!((now.wiped(), left.wiped()), (0, 1), "away: {away}");
        assert_eq!(files.used_places(), [used_places::Used::of(&work_on(&node), row.id.as_str())]);
        assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
        drop(files);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A profile a Git account is tied to where its connection names a machine is
/// pinned to none, and stays there: nothing it keeps is wiped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_a_git_account_does_not_move_keeps_its_sign_in() {
    let (dir, hub, actor, node, row) = wiped_hub("git-account-pins-none").await;
    let attic = another_machine(&hub, &actor).await;
    let machine = Machine::connect(&hub, &node, 1);
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    tied_on_the_way_in(&hub, &actor, &attic, &row).await;
    assert_eq!(profile_now(&hub, &row).await.node_id, None, "the premise: on its connection's machine");
    wipes_over(&hub).await;
    assert!(!hub.way.files().unwrap().wipe_pending(&work_on(&node)));
    assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-P"));
    assert_eq!(machine.wiped(), 0);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A profile of its owner's own let go of by a Git account that is removed, by
/// its owner or by his yes to a thread's ask, is on its connection's machine
/// again: what it left on the account's is wiped at once, with no hub started
/// again. Where its connection names none it is used on any, and where the one
/// it names is the account's it never left: nothing is wiped then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_profile_left_on_its_git_accounts_machine_is_wiped_as_the_account_goes() {
    for (by_ask, to) in [(false, "another"), (true, "another"), (false, "any"), (false, "same")] {
        let (dir, hub, actor, node, row) = wiped_hub(&format!("git-account-lets-go-{by_ask}-{to}")).await;
        let attic = another_machine(&hub, &actor).await;
        let (left, now) = (Machine::connect(&hub, &node, 1), Machine::connect(&hub, &attic, 1));
        on_any_machine(&hub, &actor).await;
        let account = tied_on_the_way_in(&hub, &actor, &node, &row).await;
        signs_in(&hub, &node, &row, "secret-P").await.unwrap();
        let named = match to {
            "another" => Some(&attic),
            "same" => Some(&node),
            _ => None,
        };
        if let Some(named) = named {
            on_the_way_in(&hub, &actor, "name-machine", json!({ "name": "integration.update", "args": { "connection": connection_of(&hub).await, "default_node": named } })).await;
        }
        let files = hub.way.files().unwrap().clone();
        assert!(!files.wipe_pending(&work_on(&node)) && profile_now(&hub, &row).await.node_id.as_ref() == Some(&node), "the premise: pinned");

        if by_ask {
            let thread = asking_thread(&hub, &actor, &node).await;
            let yes = asked_for(&hub, &thread, "git_account.remove", json!({ "git_account": account })).await;
            assert!(!files.wipe_pending(&work_on(&node)), "only asked for");
            hub.way.send(actor.clone(), None, "ask.answer", yes, vec![]).await.unwrap();
        } else {
            on_the_way_in(&hub, &actor, "git-remove", json!({ "name": "git_account.remove", "args": { "git_account": account } })).await;
        }
        assert_eq!(profile_now(&hub, &row).await.node_id, None, "the premise: let go of");
        if to == "another" {
            until_so("the wipe where it was", || left.kept("github", "work").is_none()).await;
            until_so("its end", || !files.wipe_pending(&work_on(&node))).await;
            assert_eq!((left.wiped(), now.wiped()), (1, 0), "by ask: {by_ask}");
            assert!(files.used_places().is_empty());
        } else {
            wipes_over(&hub).await;
            assert!(!files.wipe_pending(&work_on(&node)), "{to}");
            assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-P"), "{to}");
            assert_eq!((left.wiped(), now.wiped()), (0, 0), "{to}");
        }
        assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
        drop(files);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A profile let go of by its Git account, and back on that machine and signed in
/// there before its wipe is begun, keeps its sign-in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_back_where_its_git_account_had_it_keeps_its_sign_in() {
    let (dir, hub, actor, node, row) = wiped_hub("git-account-lets-go-back").await;
    let attic = another_machine(&hub, &actor).await;
    let machine = Machine::connect(&hub, &node, 1);
    on_any_machine(&hub, &actor).await;
    let account = tied_on_the_way_in(&hub, &actor, &node, &row).await;
    signs_in(&hub, &node, &row, "secret-P").await.unwrap();
    on_the_way_in(&hub, &actor, "name-attic", json!({ "name": "integration.update", "args": { "connection": connection_of(&hub).await, "default_node": attic } })).await;
    let remove: Command = serde_json::from_value(json!({ "name": "git_account.remove", "args": { "git_account": account } })).unwrap();
    let leaving = leaving_with_git_account(&hub.way, &remove).await;
    // Straight to the record, so that nothing is wiped before it is back.
    let applied = hub.record.apply(pill_proto::Envelope::new("git-remove", actor.clone(), remove)).await.unwrap();
    send_wiped(&hub, &actor, "back", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": node } })).await;
    signs_in(&hub, &node, &row, "secret-Q").await.unwrap();

    spawn_git_account_wipes(&hub.way, &applied, leaving);
    wipes_over(&hub).await;
    assert!(!hub.way.files().unwrap().wipe_pending(&work_on(&node)));
    assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-Q"));
    assert_eq!(machine.wiped(), 0);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Where its machine could not wipe what a removed Git account's profile
/// kept, that is told, and is still to be done though the account is added
/// and found good again, and the hub starts again, before the new profile
/// runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_git_accounts_profile_kept_is_wiped_before_the_next_ones() {
    let (dir, hub, actor, node) = connected_hub("used-git-account").await;
    let machine = Machine::connect(&hub, &node, 1);
    let added = async |n: u8| {
        let (account, row) = git_account(&hub, &actor, &node, &format!("git-add-{n}")).await;
        let checked = pill_proto::IntegrationProfileChecked::found(row.id.clone(), ProfileAuthState::Ok, None);
        hub.record.hub(format!("checked-{n}"), Command::HubIntegrationProfileChecked(checked)).await.unwrap();
        (account, row)
    };
    let (account, old) = added(1).await;
    signs_in(&hub, &node, &old, "secret-P").await.unwrap();
    machine.wipes(Wiping::Refuses);
    on_the_way_in(&hub, &actor, "git-remove", json!({ "name": "git_account.remove", "args": { "git_account": account } })).await;
    let place = (node.clone(), "github".to_owned(), old.slug.clone());
    let told = told_at_least(&hub, 1).await;
    assert!(told.len() == 1 && told[0].starts_with(&format!("Pill couldn't remove the sign-in kept for GitHub \u{b7} {} from ", old.slug)), "{told:?}");
    assert!(hub.way.files().unwrap().wipe_pending(&place));
    let (_, new) = added(2).await;
    assert!(new.id != old.id && new.slug == old.slug);
    let hub = started_again(hub, &dir).await;
    machine.wipes(Wiping::Does);
    machine.back(&hub, &node, 2);
    assert_eq!(runs(&hub, &node, &new).await.as_deref(), Ok("nothing"));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What a machine says it could not delete ends in where that is: a long one
/// loses its middle, never that.
#[test]
fn a_long_reason_keeps_where_a_folder_was_moved() {
    let path = format!("/Users/ana/{}/left-behind/0123abcd", "a-long-folder/".repeat(30));
    let said = format!("part of its folder could not be deleted: it was moved to {path}");
    assert_eq!(told_why(&said), said);
    let cut = told_why(&format!("{} it was moved to /data/left-behind/0123abcd", "word ".repeat(2_000)));
    assert_eq!(cut.chars().count(), WIPE_REASON_MOST);
    assert!(cut.starts_with("word ") && cut.ends_with("it was moved to /data/left-behind/0123abcd"), "{cut}");
}

/// Wiped, but for a part its machine could not delete: that is told, once,
/// and holds nobody up, whether the removal or the next one's first use had
/// it wiped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_wipe_left_beside_is_told_and_holds_nobody_up() {
    for used_first in [false, true] {
        let (dir, hub, actor, node, row) = wiped_hub("wipe-left").await;
        let files = hub.way.files().unwrap().clone();
        let machine = Machine::connect(&hub, &node, 1);
        machine.keep("github", "work", "secret-P");
        machine.wipes(Wiping::Leaves);
        let wipe = removed_wiped(&hub, &actor, &row).await;
        let again = add_wiped(&hub, &actor, "add-again").await;
        if used_first {
            drop(files.wipe_turn(&work_on(&node)).await);
            let turn = files.wipe_turn(&work_on(&node)).await;
            files.mark_unwiped_telling(&work_on(&node), Some(wipe.said.clone()));
            drop(turn);
        } else {
            let removal = removal_of(&hub, &wipe).await;
            let ask = |op| {
                let (files, node) = (files.clone(), node.clone());
                async move { files.integration(&node, op, KEEPS_WAIT).await }
            };
            wipe_or_tell(&files, &hub.record, &wipe, removal, &[Duration::ZERO; 2], ask).await;
        }
        assert_eq!(runs(&hub, &node, &again).await.as_deref(), Ok("nothing"));
        assert_eq!(machine.seen(), ["wipe work: Leaves", "run work: nothing"]);
        let mut told = told_wiped(&hub).await;
        for _ in 0..1_000 {
            if !told.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
            told = told_wiped(&hub).await;
        }
        assert!(told.len() == 1 && told[0].starts_with("Pill removed the profile GitHub \u{b7} work from Studio") && told[0].contains("moved aside"), "{told:?}");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The hub's key store fails just as a wipe is kept as done: the machine
/// says only once what it left beside, so that is told all the same, once,
/// and the wipe is still to be done.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_wipe_left_beside_is_told_though_it_could_not_be_kept_as_done() {
    for used_first in [false, true] {
        let (dir, hub, actor, node, row) = wiped_hub("wipe-left-unkept").await;
        let (files, key) = (hub.way.files().unwrap().clone(), work_on(&node));
        let machine = Machine::connect(&hub, &node, 1);
        signs_in(&hub, &node, &row, "secret-P").await.unwrap();
        let wipe = removed_wiped(&hub, &actor, &row).await;
        let keys = rusqlite::Connection::open(dir.join("keys.db")).unwrap();
        keys.busy_timeout(Duration::from_secs(10)).unwrap();
        keys.execute_batch("CREATE TRIGGER unkept BEFORE DELETE ON secret WHEN OLD.name = 'remote_mcp:@used' BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;").unwrap();
        if used_first {
            let turn = files.wipe_turn(&key).await;
            files.mark_unwiped_telling(&key, Some(wipe.said.clone()));
            drop(turn);
            machine.wipes(Wiping::Leaves);
            let failed = files.ensure_profile_clean(&key).await.unwrap_err();
            assert!(failed.into_message().contains("the disk is full"));
            assert!(files.wipe_pending(&key), "still to be done");
            assert_eq!(told_at_least(&hub, 1).await.len(), 1);
            machine.wipes(Wiping::Does);
            keys.execute_batch("DROP TRIGGER unkept").unwrap();
            assert_eq!(files.ensure_profile_clean(&key).await.map_err(|err| err.into_message()), Ok(true));
        } else {
            let asked = std::cell::Cell::new(0);
            let (count, keys) = (&asked, &keys);
            wipe_or_tell(&files, &hub.record, &wipe, removal_of(&hub, &wipe).await, &[Duration::ZERO; 2], |_| async move {
                count.set(count.get() + 1);
                if count.get() == 1 {
                    return Ok(IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true, left: Some("part of its folder was moved aside".into()) });
                }
                keys.execute_batch("DROP TRIGGER unkept").unwrap();
                Ok(NOTHING_THERE)
            })
            .await;
            assert_eq!(asked.get(), 2, "asked again, for it could not be kept");
        }
        assert!(!files.wipe_pending(&key));
        let told = told_at_least(&hub, 1).await;
        assert!(told.len() == 1 && told[0].starts_with("Pill removed the profile GitHub \u{b7} work from Studio") && told[0].contains("moved aside"), "{used_first}: {told:?}");
        drop(keys);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A disconnect with its machine away is told of once, naming each profile
/// that may still be there; another machine's apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disconnects_failed_wipes_are_told_of_once_for_each_machine() {
    let (dir, hub, actor, node, _) = wiped_hub("wipe-once").await;
    let attic = another_machine(&hub, &actor).await;
    crate::mirror(&hub.record, &hub.keys).await.unwrap();
    for (slug, on) in [("home", &node), ("away", &attic)] {
        send_wiped(&hub, &actor, slug, json!({ "name": "integration.profile_add", "args": { "integration_id": "github", "name": slug, "slug": slug, "capability_tier": "standard", "node": on } })).await;
    }
    let command = disconnecting(&hub).await;
    on_the_way_in(&hub, &actor, "disconnect", serde_json::to_value(command).unwrap()).await;
    let mut told = Vec::new();
    for _ in 0..4_000 {
        told = told_wiped(&hub).await;
        if told.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    told.sort();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].starts_with("Pill couldn't remove the sign-in kept for GitHub \u{b7} away from Attic."), "{told:?}");
    assert!(told[1].starts_with("Pill couldn't remove the sign-ins kept for GitHub \u{b7} home, work from Studio."), "{told:?}");
    assert_eq!(told[1].matches("is away").count(), 1, "one reason, said once: {told:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// An order of a profile's that does not say whose it is, or a copy that
/// does not say whose it reads, is never sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_that_does_not_say_whose_it_is_is_refused() {
    let (dir, hub, _, node, row) = wiped_hub("unsaid").await;
    let machine = Machine::connect(&hub, &node, 1);
    let files = hub.way.files().unwrap();
    let secrets = pill_proto::integrations_exec::SecretMap([("GH_TOKEN".to_owned(), "secret-stray".to_owned())].into());
    let set = IntegrationOp::ProfileSecretSet { integration_id: "github".into(), profile: DEFAULT_PROFILE.into(), secrets, forge_hosts: Vec::new() };
    let refused = files.integration_checked(&node, set, KEEPS_WAIT).await.unwrap_err();
    assert!(refused.not_sent() && !refused.is_transport(), "{refused:?}");
    let copy = IntegrationOp::ProfileSecretCopy { from_integration: "emails".into(), from_profile: "work".into(), to_integration: "github".into(), to_profile: "work".into(), map: BTreeMap::new() };
    assert!(files.integration_planned(&node, &Planned::Profile(row.id), copy, KEEPS_WAIT).await.unwrap_err().contains("which profile it copies from"));
    assert_eq!(machine.seen(), Vec::<String>::new());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A sign-in that names no profile is the profile `default`'s where that is
/// kept on that machine, and its connection's own where there is none; on
/// another machine it is a setup of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_that_names_no_profile_is_the_default_ones() {
    let (dir, hub, actor, node) = connected_hub("signs-default").await;
    let attic = another_machine(&hub, &actor).await;
    let planned = |on: &NodeId| {
        let (way, args) = (hub.way.clone(), json!({ "integration_id": "github", "node_id": on }));
        async move {
            super::owner_target_in(&way, &args, None).await.unwrap().planned
        }
    };
    let connection = connection_of(&hub).await;
    assert_eq!(planned(&node).await, Planned::Connection(connection.clone()));
    let row = add_slugged(&hub, &actor, "add", DEFAULT_PROFILE).await;
    assert_eq!(planned(&node).await, Planned::Profile(row.id));
    assert_eq!(planned(&attic).await, Planned::Elsewhere(connection));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The machine connected, one that runs a live sign-in too, and what it is
/// sent.
fn signing_machine(hub: &crate::Hub, node: &NodeId) -> tokio::sync::mpsc::Receiver<crate::outbox::Out> {
    use pill_proto::integrations_exec::{INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE, INTEGRATION_PROFILES_V2_FEATURE};
    let sent = wiped_machine(hub, node);
    hub.way.files().unwrap().note_features(node, &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE].map(str::to_owned), false);
    sent
}

/// A thread of the member's on `node`.
async fn thread_on(hub: &crate::Hub, actor: &Actor, node: &NodeId) -> ThreadId {
    match send_wiped(hub, actor, "thread", json!({ "name": "thread.create", "args": { "title": "Sets up", "target": format!("node:{node}") } })).await {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// A thread's test and owner's steps of GitHub, as it names them, each with
/// the step [`setup_tool`] reads.
fn setup_calls(profile: Option<&str>) -> Vec<(&'static str, &'static str, Value)> {
    let mut calls = vec![(OWNER_STEP_TOOL, "login", json!({ "integration_id": "github", "step": "login" })), (OWNER_STEP_TOOL, "probe", json!({ "integration_id": "github", "step": "probe" })), (OWNER_STEP_START_TOOL, "login", json!({ "integration_id": "github", "step": "login" }))];
    if let Some(profile) = profile {
        calls.push((PROFILE_TEST_TOOL, "poll", json!({ "integration_id": "github" })));
        for (_, _, args) in &mut calls {
            args["profile_id"] = json!(profile);
        }
    }
    calls
}

/// What [`setup_tool`] sends on once a call's machine was weighed.
async fn sent_on(hub: &crate::Hub, actor: &Actor, thread: &ThreadId, tool: &str, args: &Value) -> Result<pill_proto::Applied, Rejected> {
    let name = tool.replacen('_', ".", 1);
    match tool {
        OWNER_STEP_START_TOOL => owner_step::command_by(&hub.way, actor, Some(thread), &name, args).await,
        _ => setup_command_by(&hub.way, actor, Some(thread), &name, args).await,
    }
}

/// `itm_01MACXZV4F15F2N33M6BQDN9C6`: a thread's test or owner's step is
/// sent on with the machine weighed for it named. Its profile moved before
/// the command looked it up again, it is refused: never run on the machine
/// it moved to, which the thread was never weighed for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_step_never_follows_its_profile_to_a_machine_not_weighed() {
    let (dir, hub, actor, node, row) = wiped_hub("weighed-moved").await;
    let attic = another_machine(&hub, &actor).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (signing_machine(&hub, &node), signing_machine(&hub, &attic));

    // Not moved: each goes to its machine, whole, through the tool itself.
    for (tool, _, args) in setup_calls(Some("work")) {
        let (way, by, asked) = (hub.way.clone(), thread.clone(), args.clone());
        let called = tokio::spawn(async move { setup_tool(&way, &by, tool, &asked).await });
        let order = wiped_order(&mut studio, KEEPS_WAIT).await.unwrap_or_else(|| panic!("{tool} {args}: its machine is asked"));
        wiped_answer(&hub, &node, order.id, IntegrationResult::Refused { reason: "asked of the studio".into() });
        let said = format!("{:?}", called.await.unwrap());
        assert!(said.contains("asked of the studio"), "{tool} {args}: {said}");
    }

    let mut weighed = Vec::new();
    for (tool, step, args) in setup_calls(Some("work")) {
        let args = super::on_weighed_machine(&hub.way, &thread, tool, step, args).await.unwrap_or_else(|why| panic!("{tool}: {why}"));
        assert_eq!(args["node_id"], json!(node), "{tool} {step}");
        weighed.push((tool, args));
    }
    send_wiped(&hub, &actor, "move", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": attic } })).await;
    for (tool, args) in weighed {
        let refused = sent_on(&hub, &actor, &thread, tool, &args).await.unwrap_err().to_string();
        assert!(refused.contains("that profile is kept on another machine"), "{tool} {args}: {refused}");
    }
    nothing_asked(&hub, "moved", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The same with no profile named and none kept as `default`: one kept on
/// another machine before the command looked again does not take the step
/// there. It stays a setup of its own, on the machine weighed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_step_naming_no_profile_stays_on_the_machine_weighed() {
    let (dir, hub, actor, node) = connected_hub("weighed-default").await;
    let attic = another_machine(&hub, &actor).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (signing_machine(&hub, &node), signing_machine(&hub, &attic));
    let mut weighed = Vec::new();
    for (tool, step, args) in setup_calls(None) {
        let args = super::on_weighed_machine(&hub.way, &thread, tool, step, args).await.unwrap_or_else(|why| panic!("{tool}: {why}"));
        assert_eq!((&args["node_id"], args.get("profile_id")), (&json!(node), None), "{tool} {step}");
        weighed.push((tool, args));
    }
    send_wiped(&hub, &actor, "add", json!({ "name": "integration.profile_add", "args": { "integration_id": "github", "name": "Default", "slug": DEFAULT_PROFILE, "node": attic, "capability_tier": "standard" } })).await;
    for (tool, args) in weighed {
        let (order, said) = tokio::join!(
            async {
                let order = wiped_order(&mut studio, KEEPS_WAIT).await.unwrap_or_else(|| panic!("{tool} {args}: the machine weighed is asked"));
                wiped_answer(&hub, &node, order.id.clone(), IntegrationResult::Refused { reason: "asked of the studio".into() });
                order
            },
            sent_on(&hub, &actor, &thread, tool, &args)
        );
        assert!(format!("{said:?}").contains("asked of the studio"), "{tool} {args}: {said:?}");
        let (IntegrationOp::OwnerStep { run, .. } | IntegrationOp::Probe { run, .. } | IntegrationOp::OwnerStepStart { run, .. }) = &order.op else { panic!("{:?}", order.op) };
        assert_eq!(run.profile, DEFAULT_PROFILE, "{tool} {args}");
    }
    nothing_asked(&hub, "the machine weighed asked once a step, the other never", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// `integration` connected on `node`.
async fn connected(hub: &crate::Hub, actor: &Actor, integration: &str, node: &NodeId) {
    send_wiped(hub, actor, &format!("connect-{integration}"), json!({ "name": "integration.connect", "args": { "integration_id": integration, "default_node": node } })).await;
}

/// A profile of `integration`'s under `slug`, on `node` or on its
/// connection's machine.
async fn kept_profile(hub: &crate::Hub, actor: &Actor, integration: &str, slug: &str, node: Option<&NodeId>) -> IntegrationProfileRow {
    let args = json!({ "integration_id": integration, "name": format!("The {slug} one"), "slug": slug, "node": node, "capability_tier": "standard" });
    let id = hub.way.command_id("add", slug);
    let pill_proto::Output::Created { row } = send_wiped(hub, actor, &id, json!({ "name": "integration.profile_add", "args": args })).await else { panic!("no profile {slug}") };
    hub.record.read(move |store| store.find::<IntegrationProfileRow>(&row.id)).await.unwrap().unwrap()
}

async fn updated(hub: &crate::Hub, actor: &Actor, row: &IntegrationProfileRow, change: Value) {
    let mut args = json!({ "profile": row.id });
    args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    send_wiped(hub, actor, &hub.way.command_id("update", row.id.as_str()), json!({ "name": "integration.profile_update", "args": args })).await;
}

/// A project behind a sealed wall, and its compartment.
async fn sealed_project(hub: &crate::Hub, actor: &Actor) -> (String, String) {
    let made = |output: pill_proto::Output| match output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let project = made(send_wiped(hub, actor, "sealed-project", json!({ "name": "project.create", "args": { "name": "Client A" } })).await);
    let compartment = made(send_wiped(hub, actor, "sealed-compartment", json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })).await);
    send_wiped(hub, actor, "sealed-in", json!({ "name": "project.set_compartment", "args": { "project": project, "compartment": compartment } })).await;
    (project, compartment)
}

/// `node`'s place kept for `compartment` alone: no thread outside it may set
/// an integration up there.
async fn seal_machine(hub: &crate::Hub, actor: &Actor, node: &NodeId, compartment: &str) {
    let on = node.clone();
    let place = hub.record.read(|store| store.all::<pill_proto::Place>()).await.unwrap().into_iter().find(|place| place.node.as_ref() == Some(&on)).expect("the machine's place");
    let reach = json!({ "projects": { "kind": "compartments", "compartments": [compartment] }, "threads": { "kind": "none" } });
    send_wiped(hub, actor, "place-sealed", json!({ "name": "reach.set", "args": { "target": { "kind": "place", "place": place.id }, "reach": reach } })).await;
}

/// `row` held to the reach of a Git account that `sealed` alone had
/// (`git_config.legacy_reach`): no thread outside that project sees it.
fn hidden_in(hub: &crate::Hub, row: &IntegrationProfileRow, sealed: &str) {
    let reach = pill_proto::Reach { projects: pill_proto::ProjectReach::Only { projects: vec![pill_proto::ProjectId::parse(sealed).unwrap()] }, ..pill_proto::Reach::nowhere() };
    let git = json!({ "forge": "github", "legacy_reach": reach });
    crate::remote_mcp_oauth::tests::in_one_row(&hub.config.record_path(), &format!("UPDATE r_integration_profile SET body = json_set(body, '$.git_config', json('{git}')) WHERE id = '{}'", row.id));
}

/// `thread` on a turn that goes back to the hub's local key, as its row says.
fn on_the_local_key(hub: &crate::Hub, thread: &ThreadId) {
    thread_set(hub, thread, "local_key", &json!(true));
}

/// `field` of `thread`'s row put as `value`, straight to the record.
fn thread_set(hub: &crate::Hub, thread: &ThreadId, field: &str, value: &Value) {
    crate::remote_mcp_oauth::tests::in_one_row(&hub.config.record_path(), &format!("UPDATE r_thread SET body = json_set(body, '$.{field}', json('{value}')) WHERE id = '{thread}'"));
}

/// Nothing was asked of any of `machines`, by calls that are over and what
/// wipes they began.
async fn nothing_asked(hub: &crate::Hub, case: &str, machines: [&mut tokio::sync::mpsc::Receiver<crate::outbox::Out>; 2]) {
    wipes_over(hub).await;
    for sent in machines {
        assert_eq!(order_sent(sent), None, "{case}");
    }
}

/// A call refused without a machine to answer it: one that waits on a
/// machine was sent to one.
async fn refused_at_once<T: std::fmt::Debug>(case: &str, call: impl std::future::Future<Output = Result<T, String>>) -> String {
    match tokio::time::timeout(Duration::from_secs(5), call).await {
        Ok(refused) => refused.expect_err(case),
        Err(_) => panic!("{case}: a machine was asked"),
    }
}

/// A thread's steps of Your Browser's setup that reach a machine.
fn pair_steps(profile: Option<&str>) -> [Value; 2] {
    ["poll", "test"].map(|step| json!({ "integration": "your-browser", "step": step, "profile": profile }))
}

/// A step of [`pair_steps`] as [`setup_tool`] runs it, once weighed.
async fn pair_run(hub: &crate::Hub, actor: &Actor, pinned: &PinnedPair, args: &Value) -> Result<Value, String> {
    match args["step"].as_str() {
        Some("poll") => client_extension_pair_by(&hub.way, actor, Some(pinned), args).await,
        _ => pair_command_by(&hub.way, actor, Some(pinned), args).await.map(|applied| crate::tools::command_answer(&applied)).map_err(|why| why.to_string()),
    }
}

/// `itm_01MB56HTZMDMS4BSAQ6QNQG0GT` (F1): a thread's step of an extension's
/// setup that names no profile is the only profile's there is, and so is the
/// machine weighed for it: never one it may not set an integration up on,
/// behind the connection's own it may; and one it does not see is no profile
/// to it, named or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_pair_step_naming_no_profile_is_weighed_as_the_only_ones() {
    let (dir, hub, actor, node) = connected_hub("pair-only").await;
    let attic = another_machine(&hub, &actor).await;
    connected(&hub, &actor, "your-browser", &node).await;
    let row = kept_profile(&hub, &actor, "your-browser", "chrome", Some(&attic)).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    let call = |args: &Value| {
        let (way, by, args) = (hub.way.clone(), thread.clone(), args.clone());
        async move { setup_tool(&way, &by, EXTENSION_PAIR_TOOL, &args).await }
    };

    // On a machine the thread may use: run there, named or not.
    for args in pair_steps(None).into_iter().chain(pair_steps(Some("chrome"))) {
        let called = tokio::spawn(call(&args));
        let order = wiped_order(&mut there, KEEPS_WAIT).await.unwrap_or_else(|| panic!("{args}: its profile's machine is asked"));
        wiped_answer(&hub, &attic, order.id, IntegrationResult::Refused { reason: "asked of the attic".into() });
        let said = format!("{:?}", called.await.unwrap());
        assert!(said.contains("asked of the attic"), "{args}: {said}");
    }

    // Its place kept for a sealed compartment the thread is outside.
    let (sealed, compartment) = sealed_project(&hub, &actor).await;
    seal_machine(&hub, &actor, &attic, &compartment).await;
    for args in pair_steps(None).into_iter().chain(pair_steps(Some("chrome"))) {
        let refused = refused_at_once(&args.to_string(), call(&args)).await;
        assert!(refused.contains("is no machine this thread may set an integration up on"), "{args}: {refused}");
    }
    nothing_asked(&hub, "a sealed machine", [&mut studio, &mut there]).await;

    // On the connection's own machine, but one the thread does not see.
    updated(&hub, &actor, &row, json!({ "node": node })).await;
    hidden_in(&hub, &row, &sealed);
    for args in pair_steps(None) {
        let refused = refused_at_once(&args.to_string(), call(&args)).await;
        assert!(refused.contains("name the profile of your-browser to set up"), "{args}: {refused}");
        assert!(!refused.contains("chrome") && !refused.contains(node.as_str()), "{args}: {refused}");
    }
    // By its slug, its name in any case, or its id: as one not there.
    for named in ["chrome", "CHROME", "the chrome one", row.id.as_str()] {
        for args in pair_steps(Some(named)) {
            let refused = refused_at_once(&args.to_string(), call(&args)).await;
            assert!(refused.contains(&format!("your-browser has no profile {named:?}")), "{args}: {refused}");
        }
    }
    nothing_asked(&hub, "a profile not seen", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The same, the setup changed between the machine weighed and the step run:
/// refused, with nothing asked of any machine, whether its profile moved or
/// was hidden, one was added where there was none, or the connection's own
/// machine changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_pair_step_is_refused_once_what_was_weighed_changed() {
    for (case, named) in [("moved", Some("chrome")), ("moved", None), ("hidden", Some("chrome")), ("removed", Some("chrome")), ("added elsewhere", None), ("added unseen", None), ("reconnected elsewhere", None)] {
        let (dir, hub, actor, node) = connected_hub(&format!("pair-changed-{}-{}", case.replace(' ', "-"), named.is_some())).await;
        let attic = another_machine(&hub, &actor).await;
        connected(&hub, &actor, "your-browser", &node).await;
        let (sealed, _) = sealed_project(&hub, &actor).await;
        let row = match case {
            "moved" | "hidden" | "removed" => Some(kept_profile(&hub, &actor, "your-browser", "chrome", None).await),
            _ => None,
        };
        let thread = thread_on(&hub, &actor, &node).await;
        let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
        let pinned = weigh_for_thread(&hub.way, &thread, "your-browser", named).await.unwrap();
        match (case, &row) {
            ("moved", Some(row)) => updated(&hub, &actor, row, json!({ "node": attic })).await,
            ("hidden", Some(row)) => hidden_in(&hub, row, &sealed),
            ("removed", Some(row)) => {
                send_wiped(&hub, &actor, "remove", json!({ "name": "integration.profile_remove", "args": { "profile": row.id } })).await;
                // Another by its slug is not it.
                kept_profile(&hub, &actor, "your-browser", "chrome", None).await;
            }
            ("added elsewhere", _) => {
                kept_profile(&hub, &actor, "your-browser", "chrome", Some(&attic)).await;
            }
            ("added unseen", _) => {
                let row = kept_profile(&hub, &actor, "your-browser", "chrome", None).await;
                hidden_in(&hub, &row, &sealed);
            }
            ("reconnected elsewhere", _) => {
                let connection = hub.record.read(|store| store.integration_connection_of("your-browser")).await.unwrap().unwrap().id;
                send_wiped(&hub, &actor, "elsewhere", json!({ "name": "integration.update", "args": { "connection": connection, "default_node": attic } })).await;
            }
            other => panic!("{other:?}"),
        }
        for args in pair_steps(named) {
            let refused = refused_at_once(&format!("{case} {args}"), pair_run(&hub, &actor, &pinned, &args)).await;
            assert!(refused.contains("changed since this step was checked"), "{case} {args}: {refused}");
            assert!(!refused.contains(attic.as_str()) && !refused.contains("Attic") && !refused.contains("chrome"), "{case} {args}: {refused}");
        }
        nothing_asked(&hub, case, [&mut studio, &mut there]).await;
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A profile weighed is that very one whatever its slug is by then, never
/// another given it since; and one the thread sees, added on the machine
/// weighed for a new browser's setup, holds nothing up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_pair_step_is_the_profile_weighed_whoever_has_its_slug() {
    let (dir, hub, actor, node) = connected_hub("pair-swapped").await;
    connected(&hub, &actor, "your-browser", &node).await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let mut studio = wiped_machine(&hub, &node);
    let new = weigh_for_thread(&hub.way, &thread, "your-browser", None).await.unwrap();
    let row = kept_profile(&hub, &actor, "your-browser", "chrome", None).await;
    let named = weigh_for_thread(&hub.way, &thread, "your-browser", Some("chrome")).await.unwrap();
    for (case, pinned, profile, slug) in [("new", new, None, "chrome"), ("swapped", named, Some("chrome"), "first")] {
        if case == "swapped" {
            updated(&hub, &actor, &row, json!({ "slug": "first" })).await;
            hidden_in(&hub, &kept_profile(&hub, &actor, "your-browser", "chrome", None).await, &sealed);
        }
        for args in pair_steps(profile) {
            let answers = async {
                let order = wiped_order(&mut studio, KEEPS_WAIT).await.unwrap_or_else(|| panic!("{case} {args}: its machine is asked"));
                wiped_answer(&hub, &node, order.id, IntegrationResult::Refused { reason: "asked of the studio".into() });
                order.op
            };
            let (op, said) = tokio::join!(answers, pair_run(&hub, &actor, &pinned, &args));
            assert!(format!("{said:?}").contains("asked of the studio"), "{case} {args}: {said:?}");
            assert_eq!(op.profile_scope(), Some(("your-browser", slug)), "{case} {args}");
        }
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What a thread's live test says of its profile is read with the browsers
/// paired on the machine weighed: a profile moved while its test ran has
/// nothing asked of the machine it moved to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_pair_test_reads_no_pairing_where_its_profile_moved_to() {
    use pill_proto::integrations_exec::ExtensionPairStatus;
    let (dir, hub, actor, node) = connected_hub("pair-tested").await;
    let attic = another_machine(&hub, &actor).await;
    connected(&hub, &actor, "your-browser", &node).await;
    let row = kept_profile(&hub, &actor, "your-browser", "chrome", None).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    for moves in [false, true] {
        let pinned = weigh_for_thread(&hub.way, &thread, "your-browser", Some("chrome")).await.unwrap();
        let [_, args] = pair_steps(Some("chrome"));
        let answers = async {
            let order = wiped_order(&mut studio, KEEPS_WAIT).await.expect("tested where it was weighed");
            assert!(matches!(order.op, IntegrationOp::ExtensionPairTest { .. }), "{:?}", order.op);
            if moves {
                updated(&hub, &actor, &row, json!({ "node": attic })).await;
            }
            wiped_answer(&hub, &node, order.id, IntegrationResult::PairTested { ok: true, reason: None });
            if !moves {
                let order = wiped_order(&mut studio, KEEPS_WAIT).await.expect("its pairings read there");
                assert!(matches!(order.op, IntegrationOp::ExtensionPairPoll { .. }), "{:?}", order.op);
                wiped_answer(&hub, &node, order.id, IntegrationResult::PairStatus(ExtensionPairStatus { paired: true, ..ExtensionPairStatus::default() }));
            }
        };
        let ran = tokio::time::timeout(KEEPS_WAIT, async { tokio::join!(answers, pair_run(&hub, &actor, &pinned, &args)) }).await;
        let ((), said) = ran.unwrap_or_else(|_| panic!("moved {moves}: a machine never weighed was asked"));
        assert!(said.is_ok(), "moved {moves}: {said:?}");
        nothing_asked(&hub, "after its test", [&mut studio, &mut there]).await;
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The machine weighed is held to as well: sealed off from the thread,
/// removed from the workspace, or the thread back on the hub's local key
/// since, the step is refused with nothing asked of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_pair_step_is_refused_once_its_machine_is_not_one_for_it() {
    for case in ["sealed", "revoked", "local key"] {
        let (dir, hub, actor, node) = connected_hub(&format!("pair-machine-{}", case.replace(' ', "-"))).await;
        let attic = another_machine(&hub, &actor).await;
        connected(&hub, &actor, "your-browser", &attic).await;
        kept_profile(&hub, &actor, "your-browser", "chrome", None).await;
        let (_, compartment) = sealed_project(&hub, &actor).await;
        let thread = thread_on(&hub, &actor, &node).await;
        let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
        let pinned = weigh_for_thread(&hub.way, &thread, "your-browser", Some("chrome")).await.unwrap();
        match case {
            "sealed" => seal_machine(&hub, &actor, &attic, &compartment).await,
            "revoked" => {
                send_wiped(&hub, &actor, "revoke", json!({ "name": "node.revoke", "args": { "node": attic } })).await;
            }
            _ => on_the_local_key(&hub, &thread),
        }
        for args in pair_steps(Some("chrome")) {
            let refused = refused_at_once(&format!("{case} {args}"), pair_run(&hub, &actor, &pinned, &args)).await;
            assert!(refused.contains("changed since this step was checked"), "{case} {args}: {refused}");
            assert!(!refused.contains(attic.as_str()) && !refused.contains("Attic"), "{case} {args}: {refused}");
        }
        nothing_asked(&hub, case, [&mut studio, &mut there]).await;
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The same while a live test runs, called as the tool calls it: the pairings
/// are not read after it on a machine that is no longer one for the thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_pair_test_reads_no_pairing_once_its_machine_is_not_one_for_it() {
    for case in ["sealed", "local key"] {
        let (dir, hub, actor, node) = connected_hub(&format!("pair-tested-{}", case.replace(' ', "-"))).await;
        let attic = another_machine(&hub, &actor).await;
        connected(&hub, &actor, "your-browser", &attic).await;
        kept_profile(&hub, &actor, "your-browser", "chrome", None).await;
        let (_, compartment) = sealed_project(&hub, &actor).await;
        let thread = thread_on(&hub, &actor, &node).await;
        let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
        let [_, args] = pair_steps(Some("chrome"));
        let answers = async {
            let order = wiped_order(&mut there, KEEPS_WAIT).await.expect("tested where it was weighed");
            assert!(matches!(order.op, IntegrationOp::ExtensionPairTest { .. }), "{:?}", order.op);
            match case {
                "sealed" => seal_machine(&hub, &actor, &attic, &compartment).await,
                _ => on_the_local_key(&hub, &thread),
            }
            wiped_answer(&hub, &attic, order.id, IntegrationResult::PairTested { ok: true, reason: None });
        };
        let ran = tokio::time::timeout(KEEPS_WAIT, async { tokio::join!(answers, setup_tool(&hub.way, &thread, EXTENSION_PAIR_TOOL, &args)) }).await;
        let ((), said) = ran.unwrap_or_else(|_| panic!("{case}: its pairings were read"));
        assert!(said.is_ok(), "{case}: {said:?}");
        nothing_asked(&hub, case, [&mut studio, &mut there]).await;
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// (M2) A thread's test, step or read of what is kept is sent on for the very
/// profile weighed, by its id: another it does not see, given that slug on
/// the same machine before the command looked again, is never run as it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_step_is_the_profile_weighed_whoever_has_its_slug() {
    let (dir, hub, actor, node, row) = wiped_hub("weighed-swapped").await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let mut studio = signing_machine(&hub, &node);
    let mut weighed = Vec::new();
    for (tool, step, args) in setup_calls(Some("work")) {
        let args = super::on_weighed_machine(&hub.way, &thread, tool, step, args).await.unwrap_or_else(|why| panic!("{tool}: {why}"));
        assert_eq!((&args["node_id"], &args["profile_id"]), (&json!(node), &json!(row.id)), "{tool} {step}");
        weighed.push((tool, args));
    }
    let named = json!({ "integration_id": "github", "profile_id": "work" });
    let status = secrets_status_weighed(&hub.way, &thread, &named).await.unwrap();
    assert_eq!((&status["node_id"], &status["profile_id"]), (&json!(node), &json!(row.id)));
    weighed.push((SECRETS_STATUS_READ, status));

    updated(&hub, &actor, &row, json!({ "slug": "first" })).await;
    hidden_in(&hub, &kept_profile(&hub, &actor, "github", "work", None).await, &sealed);
    for (tool, args) in weighed {
        let answers = async {
            let order = wiped_order(&mut studio, KEEPS_WAIT).await.unwrap_or_else(|| panic!("{tool} {args}: its machine is asked"));
            wiped_answer(&hub, &node, order.id, IntegrationResult::Refused { reason: "asked of the studio".into() });
            order.op
        };
        let runs = async {
            match tool {
                SECRETS_STATUS_READ => format!("{:?}", client_secrets_status_by(&hub.way, &actor, Some(&thread), &args).await),
                _ => format!("{:?}", sent_on(&hub, &actor, &thread, tool, &args).await),
            }
        };
        let (op, said) = tokio::join!(answers, runs);
        assert!(said.contains("asked of the studio"), "{tool} {args}: {said}");
        assert_eq!(op.profile_scope(), Some(("github", "first")), "{tool} {args}");
    }
    // Named by its slug still, the one there now is none to the thread.
    let refused = refused_at_once("by its slug", client_secrets_status_by(&hub.way, &actor, Some(&thread), &named)).await;
    assert!(refused.contains("has no profile \"work\""), "{refused}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What a profile keeps, read for a thread: on the machine weighed, and
/// refused once it moved, with the one it moved to asked nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_secrets_status_never_follows_its_profile_to_a_machine_not_weighed() {
    let (dir, hub, actor, node, row) = wiped_hub("status-moved").await;
    let attic = another_machine(&hub, &actor).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    let named = json!({ "integration_id": "github", "profile_id": "work" });
    let answers = async {
        let order = wiped_order(&mut studio, KEEPS_WAIT).await.expect("its machine is asked");
        wiped_answer(&hub, &node, order.id, IntegrationResult::SecretsStatus { present: Vec::new() });
    };
    let ((), said) = tokio::join!(answers, secrets_status_for_thread(&hub.way, &thread, &named));
    assert!(said.unwrap()["keys"].is_object());

    let args = secrets_status_weighed(&hub.way, &thread, &named).await.unwrap();
    updated(&hub, &actor, &row, json!({ "node": attic })).await;
    let refused = refused_at_once("moved", client_secrets_status_by(&hub.way, &actor, Some(&thread), &args)).await;
    assert!(refused.contains("that profile is kept on another machine"), "{refused}");
    nothing_asked(&hub, "moved", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A hosted server's API-key profile is the hub's own to test and to tell
/// of: no machine is needed, and it is held to that very profile too, never
/// the one given its slug since.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_hosted_key_profile_is_the_one_weighed_and_needs_no_machine() {
    const HOSTED: &str = "browser-use-cloud";
    let (dir, hub, actor, node) = connected_hub("hosted-weighed").await;
    send_wiped(&hub, &actor, "connect-hosted", json!({ "name": "integration.connect", "args": { "integration_id": HOSTED } })).await;
    let row = kept_profile(&hub, &actor, HOSTED, "work", None).await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let named = json!({ "integration_id": HOSTED, "profile_id": "work" });
    let name = PROFILE_TEST_TOOL.replacen('_', ".", 1);
    assert_eq!(secrets_status_for_thread(&hub.way, &thread, &named).await.unwrap(), json!({ "keys": { "api_key": false } }));
    let said = setup_tool(&hub.way, &thread, PROFILE_TEST_TOOL, &named).await.unwrap().to_string();
    assert!(said.contains("No API key is kept"), "{said}");

    let args = on_hub_key(&hub.way, &thread, &named).await.unwrap().expect("the hub's own");
    assert_eq!(args["profile_id"], json!(row.id));
    assert_eq!(secrets_status_weighed(&hub.way, &thread, &named).await.unwrap(), args);
    // Another has its slug now, and a key: one the thread does not see.
    updated(&hub, &actor, &row, json!({ "slug": "first" })).await;
    let other = kept_profile(&hub, &actor, HOSTED, "work", None).await;
    hidden_in(&hub, &other, &sealed);
    let key = crate::remote_mcp_key::kept_key("bu_of_another", "https://api.browser-use.com/v3/mcp").unwrap();
    crate::remote_mcp::RemoteMcpTokenStore::new(hub.way.keys.clone()).save(&crate::remote_mcp::token_key(HOSTED, Some(other.id.as_str())), &key, 1).unwrap();
    assert_eq!(client_secrets_status(&hub.way, &actor, &named).await.unwrap(), json!({ "keys": { "api_key": true } }), "the premise");
    assert_eq!(client_secrets_status_by(&hub.way, &actor, Some(&thread), &args).await.unwrap(), json!({ "keys": { "api_key": false } }));
    let said = format!("{:?}", setup_command_by(&hub.way, &actor, Some(&thread), &name, &args).await.unwrap().output);
    assert!(said.contains("No API key is kept"), "{said}");
    for refused in [secrets_status_for_thread(&hub.way, &thread, &named).await, setup_tool(&hub.way, &thread, PROFILE_TEST_TOOL, &named).await] {
        let refused = refused.unwrap_err();
        assert!(refused.contains("has no profile \"work\""), "{refused}");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// One hidden from the thread since it was weighed is no profile to it as its
/// key is told of or tested either: nothing is said of the key kept, and its
/// server is never called with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_hosted_key_profile_hidden_since_it_was_weighed_is_none_to_it() {
    const HOSTED: &str = "browser-use-cloud";
    let (dir, hub, actor, node) = connected_hub("hosted-hidden").await;
    send_wiped(&hub, &actor, "connect-hosted", json!({ "name": "integration.connect", "args": { "integration_id": HOSTED } })).await;
    let row = kept_profile(&hub, &actor, HOSTED, "work", None).await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    let thread = thread_on(&hub, &actor, &node).await;
    // Kept for another address, so a test of it says so and calls no server.
    let key = crate::remote_mcp_key::kept_key("bu_of_work", "https://elsewhere.example/mcp").unwrap();
    crate::remote_mcp::RemoteMcpTokenStore::new(hub.way.keys.clone()).save(&crate::remote_mcp::token_key(HOSTED, Some(row.id.as_str())), &key, 1).unwrap();
    let named = json!({ "integration_id": HOSTED, "profile_id": "work" });
    let tested = on_hub_key(&hub.way, &thread, &named).await.unwrap().expect("the hub's own");
    let status = secrets_status_weighed(&hub.way, &thread, &named).await.unwrap();
    assert_eq!(client_secrets_status_by(&hub.way, &actor, Some(&thread), &status).await.unwrap(), json!({ "keys": { "api_key": true } }), "seen still");

    hidden_in(&hub, &row, &sealed);
    let none = format!("has no profile {:?}", row.id.as_str());
    let refused = client_secrets_status_by(&hub.way, &actor, Some(&thread), &status).await.unwrap_err();
    assert!(refused.contains(&none), "{refused}");
    let refused = setup_command_by(&hub.way, &actor, Some(&thread), TEST_COMMAND, &tested).await.unwrap_err().to_string();
    assert!(refused.contains(&none), "{refused}");
    // The owner's own screen has it still, as it was.
    assert_eq!(client_secrets_status(&hub.way, &actor, &named).await.unwrap(), json!({ "keys": { "api_key": true } }));
    let said = format!("{:?}", setup_command_by(&hub.way, &actor, None, TEST_COMMAND, &tested).await.unwrap().output);
    assert!(said.contains(crate::remote_mcp_key::KEPT_ELSEWHERE), "{said}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A program's integration with one secret (`api_key`), kept on a machine.
const ON_A_MACHINE: &str = "perplexity";
/// A hosted server's, whose one secret (`api_key`) the hub keeps.
const AT_THE_HUB: &str = "browser-use-cloud";
/// The name a secret is kept under for a step to send on.
const KEPT_AS: &str = "ASKDESK_KEPT";
const KEPT_VALUE: &str = "pplx-0123456789abcdef";

fn sets_secret(integration: &str, profile: &str) -> Command {
    Command::IntegrationProfileSecretSet(pill_proto::IntegrationProfileSecretSet { integration_id: integration.into(), profile_id: profile.into(), field: "api_key".into(), secret_ref: String::new(), node_id: None, hub_keyed: false })
}

fn clears_secrets(integration: &str, profile: &str) -> Command {
    Command::IntegrationProfileSecretClear(pill_proto::IntegrationProfileSecretClear { integration_id: integration.into(), profile_id: profile.into(), keys: vec!["api_key".into()], node_id: None, hub_keyed: false })
}

fn installs(integration: &str, profile: &str, node: &NodeId) -> Command {
    Command::IntegrationInstall(pill_proto::IntegrationInstall { integration_id: integration.into(), node_id: node.clone(), profile_id: Some(profile.into()) })
}

/// What a step's ask is pinned to: its profile, its machine, and whether
/// its key is the hub's.
fn pins_of(command: &Command) -> (String, Option<NodeId>, bool) {
    match command {
        Command::IntegrationProfileSecretSet(a) => (a.profile_id.clone(), a.node_id.clone(), a.hub_keyed),
        Command::IntegrationProfileSecretClear(a) => (a.profile_id.clone(), a.node_id.clone(), a.hub_keyed),
        Command::IntegrationInstall(a) => (a.profile_id.clone().unwrap(), Some(a.node_id.clone()), false),
        other => panic!("{other:?}"),
    }
}

/// `command` with where its profile was kept put as given.
fn pinned_as(mut command: Command, node: Option<&NodeId>, keyed: bool) -> Command {
    match &mut command {
        Command::IntegrationProfileSecretSet(a) => (a.node_id, a.hub_keyed) = (node.cloned(), keyed),
        Command::IntegrationProfileSecretClear(a) => (a.node_id, a.hub_keyed) = (node.cloned(), keyed),
        other => panic!("{other:?}"),
    }
    command
}

/// `command` as `thread`'s ask keeps it, and as the owner's yes sends it: a
/// secret he was asked for named (`with_kept_secret`).
async fn weighed_step(hub: &crate::Hub, thread: &ThreadId, mut command: Command) -> Command {
    let name = command.name();
    check_thread_setup_step(&hub.way, thread, &mut command).await.unwrap_or_else(|why| panic!("{name}: {why}"));
    if let Command::IntegrationProfileSecretSet(set) = &mut command {
        hub.way.keys.put_secret(KEPT_AS, KEPT_VALUE, 1).unwrap();
        set.secret_ref = KEPT_AS.into();
    }
    command
}

/// The owner's yes to `command`, refused with no machine asked.
async fn yes_refused(hub: &crate::Hub, actor: &Actor, command: &Command) -> String {
    refused_at_once(command.name(), async { run_setup_step(&hub.way, actor, command).await.map_err(|why| why.to_string()) }).await
}

/// The owner's yes to `command`, the one order it sends `node` answered as
/// done: that order, and what the yes came to.
async fn yes_answered(hub: &crate::Hub, actor: &Actor, node: &NodeId, sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, command: &Command) -> (IntegrationOp, pill_proto::Output) {
    let answers = async {
        let order = wiped_order(sent, KEEPS_WAIT).await.unwrap_or_else(|| panic!("{}: its machine is asked", command.name()));
        let done = match &order.op {
            IntegrationOp::ProfileSecretSet { secrets, .. } => IntegrationResult::SecretsSaved { saved: secrets.0.keys().cloned().collect() },
            IntegrationOp::ProfileSecretClear { keys, .. } => IntegrationResult::SecretsCleared { cleared: keys.clone() },
            IntegrationOp::Install { .. } => IntegrationResult::Installed { installed: true, version: None, reason: None },
            other => panic!("{other:?}"),
        };
        wiped_answer(hub, node, order.id, done);
        order.op
    };
    let (op, done) = tokio::join!(answers, run_setup_step(&hub.way, actor, command));
    (op, done.unwrap_or_else(|why| panic!("{}: {why}", command.name())).output)
}

/// Whether the hub keeps an API key for `row`.
fn hub_keeps_key(hub: &crate::Hub, row: &IntegrationProfileRow) -> bool {
    crate::remote_mcp::RemoteMcpTokenStore::new(hub.way.keys.clone()).holds(&crate::remote_mcp::token_key(&row.integration_id, Some(row.id.as_str())))
}

/// `itm_01MB5DMP6QKEBAWEADZ7Q3FWJ0`: a thread's install and secrets steps are
/// asked of the owner for the very profile weighed, by its id, and its
/// secrets for the machine weighed or for the hub, whatever the caller said
/// of either. Unchanged since, his yes does each there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_setup_ask_is_pinned_to_what_was_weighed_and_done_there() {
    let (dir, hub, actor, node) = connected_hub("ask-pinned").await;
    let attic = another_machine(&hub, &actor).await;
    connected(&hub, &actor, ON_A_MACHINE, &node).await;
    send_wiped(&hub, &actor, "connect-hosted", json!({ "name": "integration.connect", "args": { "integration_id": AT_THE_HUB } })).await;
    let (kept, keyed) = (kept_profile(&hub, &actor, ON_A_MACHINE, "work", None).await, kept_profile(&hub, &actor, AT_THE_HUB, "hosted", None).await);
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));

    for makes in [sets_secret, clears_secrets] {
        // Whatever the caller says of where it is kept, or a profile named
        // by its id already.
        for named in ["work", kept.id.as_str()] {
            for forged in [pinned_as(makes(ON_A_MACHINE, named), Some(&attic), true), pinned_as(makes(ON_A_MACHINE, named), Some(&attic), false), makes(ON_A_MACHINE, named)] {
                let step = weighed_step(&hub, &thread, forged).await;
                assert_eq!(pins_of(&step), (kept.id.to_string(), Some(node.clone()), false), "{step:?}");
            }
        }
        for named in ["hosted", keyed.id.as_str()] {
            for forged in [pinned_as(makes(AT_THE_HUB, named), Some(&attic), false), makes(AT_THE_HUB, named)] {
                let step = weighed_step(&hub, &thread, forged).await;
                assert_eq!(pins_of(&step), (keyed.id.to_string(), None, true), "{step:?}");
            }
        }
    }
    let install = weighed_step(&hub, &thread, installs(ON_A_MACHINE, "work", &node)).await;
    assert_eq!(pins_of(&install), (kept.id.to_string(), Some(node.clone()), false));
    let mut unnamed = Command::IntegrationInstall(pill_proto::IntegrationInstall { integration_id: ON_A_MACHINE.into(), node_id: node.clone(), profile_id: None });
    check_thread_setup_step(&hub.way, &thread, &mut unnamed).await.unwrap();
    assert!(matches!(&unnamed, Command::IntegrationInstall(a) if a.profile_id.is_none()), "none named, none pinned: {unnamed:?}");

    // On its machine, and nowhere else.
    let (op, done) = yes_answered(&hub, &actor, &node, &mut studio, &install).await;
    assert!(matches!((&op, &done), (IntegrationOp::Install { .. }, pill_proto::Output::IntegrationInstalled { ok: true, .. })), "{op:?} {done:?}");
    let set = weighed_step(&hub, &thread, sets_secret(ON_A_MACHINE, "work")).await;
    let (op, done) = yes_answered(&hub, &actor, &node, &mut studio, &set).await;
    assert!(matches!(&op, IntegrationOp::ProfileSecretSet { profile, secrets, .. } if profile == "work" && secrets.0.values().eq([KEPT_VALUE])), "{op:?}");
    assert!(matches!(&done, pill_proto::Output::IntegrationSecretsSaved { ok: true, saved_keys } if saved_keys == &["api_key"]), "{done:?}");
    let clear = weighed_step(&hub, &thread, clears_secrets(ON_A_MACHINE, "work")).await;
    let (op, done) = yes_answered(&hub, &actor, &node, &mut studio, &clear).await;
    assert_eq!(op.profile_scope(), Some((ON_A_MACHINE, "work")));
    assert!(matches!(&done, pill_proto::Output::IntegrationSecretsCleared { ok: true, cleared_keys } if cleared_keys == &["api_key"]), "{done:?}");

    // At the hub, with no machine asked.
    let set = weighed_step(&hub, &thread, sets_secret(AT_THE_HUB, "hosted")).await;
    let done = run_setup_step(&hub.way, &actor, &set).await.unwrap().output;
    assert!(matches!(&done, pill_proto::Output::IntegrationSecretsSaved { ok: true, .. }) && hub_keeps_key(&hub, &keyed), "{done:?}");
    let clear = weighed_step(&hub, &thread, clears_secrets(AT_THE_HUB, "hosted")).await;
    let done = run_setup_step(&hub.way, &actor, &clear).await.unwrap().output;
    assert!(matches!(&done, pill_proto::Output::IntegrationSecretsCleared { ok: true, cleared_keys } if cleared_keys == &["api_key"]) && !hub_keeps_key(&hub, &keyed), "{done:?}");

    // Pinned both ways, which the hub never does, it is neither's.
    for makes in [sets_secret, clears_secrets] {
        let both = pinned_as(weighed_step(&hub, &thread, makes(ON_A_MACHINE, "work")).await, Some(&node), true);
        let refused = yes_refused(&hub, &actor, &both).await;
        assert!(refused.contains("never both"), "{refused}");
    }
    nothing_asked(&hub, "done there alone", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What a clear lets go of is read alike from the profile's id its ask is
/// pinned to as from its slug, so its data goes with it all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pinned_clear_lets_go_of_what_an_unpinned_one_does() {
    const GWS: &str = "google-workspace";
    let (dir, hub, actor, node) = connected_hub("ask-pinned-lets-go").await;
    connected(&hub, &actor, GWS, &node).await;
    let row = kept_profile(&hub, &actor, GWS, "work", None).await;
    let scope = async |args: Value| crate::retention::bound_scope(&hub.way, crate::retention::setup_letting_go(SECRET_CLEAR_COMMAND, &args).unwrap()).await.unwrap().map(|bound| bound.0);
    let slugged = scope(json!({ "integration_id": GWS, "profile_id": "work" })).await;
    assert!(slugged.as_ref().is_some_and(|scope| scope.profile.is_some()), "the premise: it bounds what is kept: {slugged:?}");
    assert_eq!(scope(json!({ "integration_id": GWS, "profile_id": row.id, "node_id": node, "keys": [] })).await, slugged);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The slug a thread named given to another profile while its ask waits:
/// the owner's yes is for the profile weighed, or for none once it is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_never_follows_a_slug_to_another_profile() {
    let (dir, hub, actor, node) = connected_hub("ask-reslugged").await;
    let attic = another_machine(&hub, &actor).await;
    connected(&hub, &actor, ON_A_MACHINE, &node).await;
    send_wiped(&hub, &actor, "connect-hosted", json!({ "name": "integration.connect", "args": { "integration_id": AT_THE_HUB } })).await;
    let (row, keyed) = (kept_profile(&hub, &actor, ON_A_MACHINE, "work", None).await, kept_profile(&hub, &actor, AT_THE_HUB, "hosted", None).await);
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    let mut steps = Vec::new();
    for step in [sets_secret(ON_A_MACHINE, "work"), clears_secrets(ON_A_MACHINE, "work"), installs(ON_A_MACHINE, "work", &node)] {
        steps.push(weighed_step(&hub, &thread, step).await);
    }
    let hosted = [weighed_step(&hub, &thread, sets_secret(AT_THE_HUB, "hosted")).await, weighed_step(&hub, &thread, clears_secrets(AT_THE_HUB, "hosted")).await];

    // The slug is another's, on another machine: each is the first's still.
    updated(&hub, &actor, &row, json!({ "slug": "first" })).await;
    updated(&hub, &actor, &keyed, json!({ "slug": "hosted-first" })).await;
    let other = kept_profile(&hub, &actor, ON_A_MACHINE, "work", Some(&attic)).await;
    let other_keyed = kept_profile(&hub, &actor, AT_THE_HUB, "hosted", None).await;
    for step in &steps {
        let (op, _) = yes_answered(&hub, &actor, &node, &mut studio, step).await;
        if !matches!(op, IntegrationOp::Install { .. }) {
            assert_eq!(op.profile_scope(), Some((ON_A_MACHINE, "first")), "{step:?}");
        }
    }
    let [set, clear] = &hosted;
    run_setup_step(&hub.way, &actor, set).await.unwrap();
    assert_eq!((hub_keeps_key(&hub, &keyed), hub_keeps_key(&hub, &other_keyed)), (true, false), "the first's key");
    let key = crate::remote_mcp_key::kept_key("bu_of_another", "https://api.browser-use.com/v3/mcp").unwrap();
    crate::remote_mcp::RemoteMcpTokenStore::new(hub.way.keys.clone()).save(&crate::remote_mcp::token_key(AT_THE_HUB, Some(other_keyed.id.as_str())), &key, 1).unwrap();
    run_setup_step(&hub.way, &actor, clear).await.unwrap();
    assert_eq!((hub_keeps_key(&hub, &keyed), hub_keeps_key(&hub, &other_keyed)), (false, true), "the first's key alone");

    // Gone, with its slug another's on the very machine weighed: none's.
    updated(&hub, &actor, &other, json!({ "node": node })).await;
    for gone in [&row, &keyed] {
        send_wiped(&hub, &actor, &format!("remove-{}", gone.id), json!({ "name": "integration.profile_remove", "args": { "profile": gone.id } })).await;
    }
    for (step, gone) in steps.iter().map(|step| (step, &row)).chain(hosted.iter().map(|step| (step, &keyed))) {
        assert_eq!(pins_of(step).0, gone.id.to_string());
        let refused = yes_refused(&hub, &actor, step).await;
        assert!(refused.contains(PROFILE_REMOVED) && !refused.contains(gone.id.as_str()), "{step:?}: {refused}");
        // As his ask says it, in plain words.
        let why = run_setup_step(&hub.way, &actor, step).await.unwrap_err();
        assert_eq!(crate::way_in::plain_reason(&why), PROFILE_REMOVED, "{step:?}");
    }
    // By a slug that is nobody's, he is told that name still.
    for step in [clears_secrets(ON_A_MACHINE, "nobody"), clears_secrets(AT_THE_HUB, "nobody"), installs(ON_A_MACHINE, "nobody", &node)] {
        let refused = yes_refused(&hub, &actor, &step).await;
        assert!(refused.contains("has no profile \"nobody\""), "{step:?}: {refused}");
    }
    assert!(hub_keeps_key(&hub, &other_keyed), "the other's key as it was");
    nothing_asked(&hub, "its slug another's", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A profile moved while a thread's ask waits, by its own machine or its
/// connection's, or kept on none any more: the owner's yes reaches neither
/// the machine it left nor the one it is on, which was never weighed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_never_follows_a_profile_off_the_machine_weighed() {
    let (dir, hub, actor, node) = connected_hub("ask-moved").await;
    let attic = another_machine(&hub, &actor).await;
    send_wiped(&hub, &actor, "connect-unplaced", json!({ "name": "integration.connect", "args": { "integration_id": ON_A_MACHINE } })).await;
    let row = kept_profile(&hub, &actor, ON_A_MACHINE, "work", Some(&node)).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    let secrets = [weighed_step(&hub, &thread, sets_secret(ON_A_MACHINE, "work")).await, weighed_step(&hub, &thread, clears_secrets(ON_A_MACHINE, "work")).await];
    let install = weighed_step(&hub, &thread, installs(ON_A_MACHINE, "work", &node)).await;

    let connection = hub.record.read(|store| store.integration_connection_of(ON_A_MACHINE)).await.unwrap().unwrap().id;
    updated(&hub, &actor, &row, json!({ "node": attic })).await;
    for step in secrets.iter().chain([&install]) {
        let refused = yes_refused(&hub, &actor, step).await;
        assert!(refused.contains("that profile is kept on another machine"), "{step:?}: {refused}");
    }
    // The premise: not pinned, it follows the profile there.
    for step in &secrets {
        yes_answered(&hub, &actor, &attic, &mut there, &pinned_as(step.clone(), None, false)).await;
    }

    // On none: the machine named is no proof it is there still.
    updated(&hub, &actor, &row, json!({ "clear": ["node"] })).await;
    for step in &secrets {
        let refused = yes_refused(&hub, &actor, step).await;
        assert!(refused.contains(OFF_ITS_MACHINE_NOW), "{step:?}: {refused}");
    }

    // By its connection's machine.
    send_wiped(&hub, &actor, "connection-moved", json!({ "name": "integration.update", "args": { "connection": connection, "default_node": attic } })).await;
    for step in secrets.iter().chain([&install]) {
        let refused = yes_refused(&hub, &actor, step).await;
        assert!(refused.contains("that profile is kept on another machine"), "{step:?}: {refused}");
    }
    // Back where it was weighed, it is done there.
    send_wiped(&hub, &actor, "connection-back", json!({ "name": "integration.update", "args": { "connection": connection, "default_node": node } })).await;
    for step in &secrets {
        yes_answered(&hub, &actor, &node, &mut studio, step).await;
    }
    nothing_asked(&hub, "moved", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The owner's own plugin `com.example.askdesk`, approved: a hosted server
/// whose key the hub keeps, or a program on a machine, each with the one
/// secret `api_key`.
fn askdesk(hosted: bool) -> crate::custom_plugins::StoredCustomPlugin {
    // AT_THE_HUB's or ON_A_MACHINE's, each path whole, for the merge train's guard of what tests read.
    let at = if hosted {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/browser-use-cloud/pill-plugin.json")
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/perplexity/pill-plugin.json")
    };
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
    for (key, value) in [("id", ASKDESK), ("name", "Askdesk"), ("publisher", "Example"), ("tier", "custom")] {
        manifest[key] = json!(value);
    }
    manifest.as_object_mut().unwrap().remove("built_in");
    if !hosted {
        manifest["binary_name"] = json!("askdesk-mcp");
        manifest["runtime"]["command"] = json!("askdesk-mcp");
    }
    let text = manifest.to_string();
    crate::custom_plugins::StoredCustomPlugin {
        id: ASKDESK.into(),
        node: "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(),
        file: "/home/sam/askdesk/pill-plugin.json".into(),
        state: crate::custom_plugins::CustomPluginState::Ok,
        from: "file".into(),
        written_by: None,
        manifest_sha256: crate::custom_plugins::sha256_of(&text),
        manifest_json: text,
        icon_svg: None,
        added_at: 1,
        approved_at: Some(1),
    }
}

const ASKDESK: &str = "com.example.askdesk";

/// A profile's way in changed while a thread's ask waits, from a key the hub
/// keeps to a program's on a machine: the owner's yes never falls through to
/// that machine, which was never weighed for the thread. And from a
/// machine's to the hub's: it is not kept or let go of at the hub either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_never_crosses_between_the_hub_and_a_machine() {
    let (dir, hub, actor, node) = connected_hub("ask-crossed").await;
    let attic = another_machine(&hub, &actor).await;
    let plugins = &hub.way.custom_plugins;
    plugins.add(askdesk(true)).unwrap();
    connected(&hub, &actor, ASKDESK, &attic).await;
    let row = kept_profile(&hub, &actor, ASKDESK, "work", None).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    let become_hosted = |hosted: bool| assert!(plugins.update(ASKDESK, |kept| *kept = askdesk(hosted)).unwrap().is_some());

    let at_the_hub = [weighed_step(&hub, &thread, sets_secret(ASKDESK, "work")).await, weighed_step(&hub, &thread, clears_secrets(ASKDESK, "work")).await];
    become_hosted(false);
    for step in &at_the_hub {
        assert_eq!(pins_of(step), (row.id.to_string(), None, true));
        let refused = yes_refused(&hub, &actor, step).await;
        assert!(refused.contains(NOT_HUB_KEYED_NOW), "{step:?}: {refused}");
    }
    nothing_asked(&hub, "the hub's, a machine's now", [&mut studio, &mut there]).await;
    // The premise: not pinned, it reaches the machine never weighed.
    for step in &at_the_hub {
        yes_answered(&hub, &actor, &attic, &mut there, &pinned_as(step.clone(), None, false)).await;
    }

    let on_a_machine = [weighed_step(&hub, &thread, sets_secret(ASKDESK, "work")).await, weighed_step(&hub, &thread, clears_secrets(ASKDESK, "work")).await];
    become_hosted(true);
    let [set, clear] = &on_a_machine;
    for step in [set, clear] {
        assert_eq!(pins_of(step), (row.id.to_string(), Some(attic.clone()), false));
    }
    let refused = yes_refused(&hub, &actor, set).await;
    assert!(refused.contains(OFF_ITS_MACHINE_NOW) && !hub_keeps_key(&hub, &row), "never kept at the hub: {refused}");
    // The premise: not pinned, the hub keeps it.
    run_setup_step(&hub.way, &actor, &pinned_as(set.clone(), None, false)).await.unwrap();
    assert!(hub_keeps_key(&hub, &row));
    let refused = yes_refused(&hub, &actor, clear).await;
    assert!(refused.contains(OFF_ITS_MACHINE_NOW) && hub_keeps_key(&hub, &row), "never let go of at the hub: {refused}");
    nothing_asked(&hub, "a machine's, the hub's now", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A step of an integration's profile, made from both their names.
type Makes<'a> = &'a dyn Fn(&str, &str) -> Command;

/// `thread`'s `command` sent on the way in, and asked of the owner: its ask.
async fn asked_of_owner(hub: &crate::Hub, thread: &ThreadId, command: &Command) -> pill_proto::Ask {
    let sent = serde_json::to_value(command).unwrap();
    let by = Actor::Thread { thread: thread.clone() };
    match hub.way.send(by, None, command.name(), sent["args"].clone(), vec![]).await.unwrap_or_else(|why| panic!("{}: {why}", command.name())).output {
        pill_proto::Output::Raised { ask } => hub.record.read(move |store| store.find::<pill_proto::Ask>(ask.id.as_str())).await.unwrap().unwrap(),
        other => panic!("{}: not asked: {other:?}", command.name()),
    }
}

/// The owner's answer to the part of `ask` that is its secret, or its change.
async fn answers(hub: &crate::Hub, actor: &Actor, ask: &pill_proto::Ask, secret: bool, value: Value) -> Result<pill_proto::Output, String> {
    let part = ask.parts.iter().find(|part| matches!(part.spec, pill_proto::PartSpec::Secret { .. }) == secret).expect("the part").id.clone();
    hub.way.send(actor.clone(), None, "ask.answer", json!({ "ask": ask.id, "part": part, "value": value }), vec![]).await.map(|done| done.output).map_err(|why| why.to_string())
}

/// What `ask` wants pasted, if it does: staged for it from then on.
async fn pasted(hub: &crate::Hub, actor: &Actor, ask: &pill_proto::Ask) {
    if ask.parts.iter().any(|part| matches!(part.spec, pill_proto::PartSpec::Secret { .. })) {
        answers(hub, actor, ask, true, json!({ "kind": "given", "secret": KEPT_VALUE })).await.unwrap();
        assert!(stages_one(hub), "the premise: kept while its ask waits");
    }
}

fn stages_one(hub: &crate::Hub) -> bool {
    hub.keys.secret_names().iter().any(|(name, _)| crate::way_in::staged_setup_secret(name))
}

/// The owner's yes to `ask` refused as `why` says, with no machine asked: the
/// yes is spent, what was pasted for it let go of, and the thread told that
/// it was refused, and nothing more.
async fn yes_spent(hub: &crate::Hub, actor: &Actor, thread: &ThreadId, ask: &pill_proto::Ask, why: &str) {
    let case = &ask.title;
    let refused = refused_at_once(case, answers(hub, actor, ask, false, json!({ "kind": "yes" }))).await;
    assert!(refused.contains(why), "{case}: {refused}");
    assert!(!stages_one(hub), "{case}: what was pasted outlived its yes");
    let (id, of) = (ask.id.clone(), thread.clone());
    let (ask, row) = hub.record.read(move |store| Ok((store.find::<pill_proto::Ask>(id.as_str())?.unwrap(), store.find::<Thread>(of.as_str())?.unwrap()))).await.unwrap();
    let change = ask.parts.iter().find(|part| matches!(part.spec, pill_proto::PartSpec::Change { .. })).unwrap();
    assert!(change.answer.as_ref().is_some_and(|given| given.used.is_some()), "{case}: its yes waits still: {change:?}");
    let told = row.queued.last().map(|message| message.text.clone()).unwrap_or_default();
    assert!(told.contains("was not made") && told.contains("it was refused") && !told.contains(why), "{case}: {told:?}");
}

/// A thread of the member's own on `node`, under `id`.
async fn another_thread(hub: &crate::Hub, actor: &Actor, node: &NodeId, id: &str) -> ThreadId {
    match send_wiped(hub, actor, id, json!({ "name": "thread.create", "args": { "title": id, "target": format!("node:{node}") } })).await {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// An API key kept by the hub for `row`.
fn keep_hub_key(hub: &crate::Hub, row: &IntegrationProfileRow) {
    let key = crate::remote_mcp_key::kept_key("bu_kept_before", "https://api.browser-use.com/v3/mcp").unwrap();
    crate::remote_mcp::RemoteMcpTokenStore::new(hub.way.keys.clone()).save(&crate::remote_mcp::token_key(&row.integration_id, Some(row.id.as_str())), &key, 1).unwrap();
}

/// `itm_01MB60CZVX60C3283MWX520FMF`: a profile hidden from the thread that
/// asked while its ask waits is not set up on the owner's yes, whoever keeps
/// its secrets: nothing is kept, let go of or installed, the yes is spent and
/// what he pasted for it dropped. Seen still, his yes does it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_does_nothing_to_a_profile_hidden_from_its_thread_since() {
    let (dir, hub, actor, node) = connected_hub("yes-hidden").await;
    let attic = another_machine(&hub, &actor).await;
    connected(&hub, &actor, ON_A_MACHINE, &node).await;
    send_wiped(&hub, &actor, "connect-hosted", json!({ "name": "integration.connect", "args": { "integration_id": AT_THE_HUB } })).await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));

    // Each asked by a thread of its own: his yes is his word for what its
    // thread does next, which is then asked of nobody.
    // Seen still: kept at the hub, then let go of there.
    let seen = kept_profile(&hub, &actor, AT_THE_HUB, "seen", None).await;
    for (id, makes, kept) in [("seen-set", sets_secret as fn(&str, &str) -> Command, true), ("seen-clear", clears_secrets, false)] {
        let thread = another_thread(&hub, &actor, &node, id).await;
        let ask = asked_of_owner(&hub, &thread, &makes(AT_THE_HUB, "seen")).await;
        pasted(&hub, &actor, &ask).await;
        answers(&hub, &actor, &ask, false, json!({ "kind": "yes" })).await.unwrap();
        assert_eq!((hub_keeps_key(&hub, &seen), stages_one(&hub)), (kept, false), "{}", ask.title);
    }

    let on_node = |integration: &str, profile: &str| installs(integration, profile, &node);
    let steps: [(&str, Makes, &str); 5] =
        [("set-hub", &sets_secret, AT_THE_HUB), ("clear-hub", &clears_secrets, AT_THE_HUB), ("set-machine", &sets_secret, ON_A_MACHINE), ("clear-machine", &clears_secrets, ON_A_MACHINE), ("install", &on_node, ON_A_MACHINE)];
    for (slug, makes, integration) in steps {
        let row = kept_profile(&hub, &actor, integration, slug, None).await;
        if slug == "clear-hub" {
            keep_hub_key(&hub, &row);
        }
        let thread = another_thread(&hub, &actor, &node, &format!("asks-{slug}")).await;
        let ask = asked_of_owner(&hub, &thread, &makes(integration, slug)).await;
        pasted(&hub, &actor, &ask).await;
        hidden_in(&hub, &row, &sealed);
        yes_spent(&hub, &actor, &thread, &ask, ASKER_SEES_NO_PROFILE).await;
        assert_eq!(hub_keeps_key(&hub, &row), slug == "clear-hub", "{slug}: its key is as it was");
    }

    // One asked before its profile was pinned names it by its slug: raised
    // as the record alone does.
    let row = kept_profile(&hub, &actor, AT_THE_HUB, "unpinned", None).await;
    keep_hub_key(&hub, &row);
    let thread = another_thread(&hub, &actor, &node, "asks-unpinned").await;
    let ask = asked_unpinned(&hub, &thread, "unpinned-ask", clears_secrets(AT_THE_HUB, "unpinned")).await;
    hidden_in(&hub, &row, &sealed);
    yes_spent(&hub, &actor, &thread, &ask, ASKER_SEES_NO_PROFILE).await;
    assert!(hub_keeps_key(&hub, &row), "let go of by its slug");

    // A Git account's profile, its account's reach narrowed by the owner.
    let (account, row) = git_account(&hub, &actor, &node, "narrowed").await;
    let thread = another_thread(&hub, &actor, &node, "asks-narrowed").await;
    let ask = asked_of_owner(&hub, &thread, &installs("github", row.id.as_str(), &node)).await;
    let reach = json!({ "projects": { "kind": "only", "projects": [sealed] }, "threads": { "kind": "none" }, "lines": [], "except": [] });
    send_wiped(&hub, &actor, "narrowed-reach", json!({ "name": "reach.set", "args": { "target": { "kind": "git_account", "git_account": account }, "reach": reach } })).await;
    yes_spent(&hub, &actor, &thread, &ask, ASKER_SEES_NO_PROFILE).await;

    nothing_asked(&hub, "hidden since", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A thread that may set no integration up any more, moved into sealed work,
/// gone back to the hub's local key, placed in an Isolated VM or given a role
/// that only reads while its ask waits: the owner's yes does nothing for it,
/// whether its step names a profile or none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_does_nothing_for_a_thread_that_may_set_nothing_up_since() {
    let (dir, hub, actor, node) = connected_hub("yes-asker").await;
    let attic = another_machine(&hub, &actor).await;
    connected(&hub, &actor, ON_A_MACHINE, &node).await;
    send_wiped(&hub, &actor, "connect-hosted", json!({ "name": "integration.connect", "args": { "integration_id": AT_THE_HUB } })).await;
    hub.way.custom_plugins.add(askdesk(false)).unwrap();
    let (sealed, _) = sealed_project(&hub, &actor).await;
    let (unkept, kept) = (kept_profile(&hub, &actor, AT_THE_HUB, "unkept", None).await, kept_profile(&hub, &actor, AT_THE_HUB, "kept", None).await);
    keep_hub_key(&hub, &kept);
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    let unnamed = Command::IntegrationInstall(pill_proto::IntegrationInstall { integration_id: ON_A_MACHINE.into(), node_id: node.clone(), profile_id: None });
    let removes: Command = serde_json::from_value(json!({ "name": "integration.plugin_remove", "args": { "plugin": ASKDESK } })).unwrap();

    let role = json!({ "name": "role.create", "args": { "scope": { "kind": "project", "project": sealed }, "name": "reviewer", "reads_only": true } });
    let pill_proto::Output::Created { row: reads } = send_wiped(&hub, &actor, "a-reader", role).await else { panic!("no role made") };

    for since in ["sealed", "local", "vm", "reader"] {
        let sealed_off = since == "sealed";
        for (n, step) in [sets_secret(AT_THE_HUB, "unkept"), clears_secrets(AT_THE_HUB, "kept"), unnamed.clone(), removes.clone()].iter().enumerate() {
            let id = format!("{since}-{n}");
            let thread = another_thread(&hub, &actor, &node, &id).await;
            let ask = asked_of_owner(&hub, &thread, step).await;
            pasted(&hub, &actor, &ask).await;
            match since {
                "sealed" => {
                    send_wiped(&hub, &actor, &format!("{id}-moved"), json!({ "name": "thread.move", "args": { "thread": thread, "project": sealed } })).await;
                }
                "local" => on_the_local_key(&hub, &thread),
                "vm" => thread_set(&hub, &thread, "turn_in_vm", &json!(true)),
                _ => thread_set(&hub, &thread, "role", &json!(reads.id)),
            }
            if sealed_off && matches!(step, Command::IntegrationInstall(_)) {
                // Its machine is none the thread is told of any more: the
                // record withdraws the ask itself, and the hub runs nothing.
                let done = answers(&hub, &actor, &ask, false, json!({ "kind": "yes" })).await.unwrap();
                let of = ask.id.clone();
                let now = hub.record.read(move |store| store.find::<pill_proto::Ask>(of.as_str())).await.unwrap().unwrap();
                assert_eq!((done, now.state), (pill_proto::Output::Done, pill_proto::AskState::Withdrawn), "{id}");
            } else {
                yes_spent(&hub, &actor, &thread, &ask, ASKER_SETS_NONE_UP).await;
            }
            assert_eq!((hub_keeps_key(&hub, &unkept), hub_keeps_key(&hub, &kept)), (false, true), "{id}");
            assert!(hub.way.custom_plugins.get(ASKDESK).is_some(), "{id}: the plugin is there still");
        }
    }
    nothing_asked(&hub, "its thread kept off setup since", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// An approved plugin removed while a thread's ask for it waits, and added
/// again in test: no thread is told of it now, so the owner's yes installs
/// nothing and keeps and clears no secret of it, whether the ask names a
/// profile or none. His own call still does, and so does his yes where the
/// plugin is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_does_nothing_for_a_plugin_back_in_test_since() {
    use crate::custom_plugins::{CustomPluginState, StoredCustomPlugin};
    let (dir, hub, actor, node) = connected_hub("yes-in-test").await;
    let attic = another_machine(&hub, &actor).await;
    let plugins = &hub.way.custom_plugins;
    let approved = || StoredCustomPlugin { node: node.clone(), ..askdesk(false) };
    plugins.add(approved()).unwrap();
    connected(&hub, &actor, ASKDESK, &node).await;
    kept_profile(&hub, &actor, ASKDESK, "work", None).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    let unnamed = Command::IntegrationInstall(pill_proto::IntegrationInstall { integration_id: ASKDESK.into(), node_id: node.clone(), profile_id: None });

    // Approved still: installed on his yes.
    let thread = another_thread(&hub, &actor, &node, "approved-still").await;
    let ask = asked_of_owner(&hub, &thread, &unnamed).await;
    let installs_it = async {
        let order = wiped_order(&mut studio, KEEPS_WAIT).await.expect("its machine is asked");
        assert!(matches!(order.op, IntegrationOp::Install { .. }), "{:?}", order.op);
        wiped_answer(&hub, &node, order.id, IntegrationResult::Installed { installed: true, version: None, reason: None });
    };
    let ((), done) = tokio::join!(installs_it, answers(&hub, &actor, &ask, false, json!({ "kind": "yes" })));
    done.unwrap();

    for (id, step) in [("install", unnamed.clone()), ("install-named", installs(ASKDESK, "work", &node)), ("set", sets_secret(ASKDESK, "work")), ("clear", clears_secrets(ASKDESK, "work"))] {
        let thread = another_thread(&hub, &actor, &node, &format!("asks-{id}")).await;
        let ask = asked_of_owner(&hub, &thread, &step).await;
        pasted(&hub, &actor, &ask).await;
        plugins.remove(ASKDESK).unwrap().expect("it was there");
        plugins.add(StoredCustomPlugin { state: CustomPluginState::Test, approved_at: None, ..approved() }).unwrap();
        yes_spent(&hub, &actor, &thread, &ask, ASKER_SEES_NO_TEST_PLUGIN).await;
        plugins.remove(ASKDESK).unwrap().expect("it was there");
        plugins.add(approved()).unwrap();
    }
    nothing_asked(&hub, "in test since", [&mut studio, &mut there]).await;

    // The premise: the step itself reaches one in test.
    plugins.update(ASKDESK, |kept| (kept.state, kept.approved_at) = (CustomPluginState::Test, None)).unwrap().expect("kept");
    yes_answered(&hub, &actor, &node, &mut studio, &unnamed).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// An ask that names no thread of its own, only the one that raised it, is
/// weighed as that one's: a saved secret it may name no more is not sent on
/// the owner's yes, and one it still may is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_sends_no_secret_out_of_reach_of_the_thread_that_only_raised_its_ask() {
    let (dir, hub, actor, node) = connected_hub("yes-raiser").await;
    send_wiped(&hub, &actor, "connect-hosted", json!({ "name": "integration.connect", "args": { "integration_id": AT_THE_HUB } })).await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    hub.way.keys.put_secret(KEPT_AS, KEPT_VALUE, 1).unwrap();

    for (slug, reached) in [("reached", true), ("moved", false)] {
        let row = kept_profile(&hub, &actor, AT_THE_HUB, slug, None).await;
        let thread = another_thread(&hub, &actor, &node, slug).await;
        let mut step = sets_secret(AT_THE_HUB, slug);
        let Command::IntegrationProfileSecretSet(set) = &mut step else { unreachable!() };
        set.secret_ref = KEPT_AS.into();
        let ask = asked_of_owner(&hub, &thread, &step).await;
        assert!(!ask.parts.iter().any(|part| matches!(part.spec, pill_proto::PartSpec::Secret { .. })), "{slug}: nothing to paste");
        crate::remote_mcp_oauth::tests::in_one_row(&hub.config.record_path(), &format!("UPDATE r_ask SET body = json_remove(body, '$.thread'), thread = NULL WHERE id = '{}'", ask.id));
        let id = ask.id.clone();
        let now = hub.record.read(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.unwrap().unwrap();
        assert_eq!((now.thread, now.raised.by.thread()), (None, Some(&thread)), "{slug}: the premise");
        if !reached {
            let owner = crate::keys::SecretOwner::Project(pill_proto::ProjectId::parse(&sealed).unwrap());
            assert!(hub.way.keys.set_secret_owner(KEPT_AS, &owner).unwrap());
        }

        let said = answers(&hub, &actor, &ask, false, json!({ "kind": "yes" })).await;
        assert_eq!(hub_keeps_key(&hub, &row), reached, "{slug}: {said:?}");
        if reached {
            said.unwrap();
            continue;
        }
        let refused = said.expect_err(slug);
        assert!(refused.contains("no secret this thread may name is kept under"), "{refused}");
        let id = ask.id.clone();
        let now = hub.record.read(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.unwrap().unwrap();
        assert!(now.parts.iter().any(|part| part.answer.as_ref().is_some_and(|given| given.used.is_some())), "its yes waits still: {now:?}");
        // The premise: the step itself, the owner's, would send it.
        let Command::IntegrationProfileSecretSet(set) = &mut step else { unreachable!() };
        (set.profile_id, set.hub_keyed) = (row.id.to_string(), true);
        run_setup_step(&hub.way, &actor, &step).await.unwrap();
        assert!(hub_keeps_key(&hub, &row), "sent by the owner's own");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// On the member's direct word a thread's step is run at once, asked of
/// nobody: held all the same to a profile the thread sees as it calls. His
/// own call of it, by no thread, is held to none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_on_the_owners_direct_word_is_held_to_a_profile_its_thread_sees() {
    let (dir, hub, actor, node) = connected_hub("word-hidden").await;
    send_wiped(&hub, &actor, "connect-hosted", json!({ "name": "integration.connect", "args": { "integration_id": AT_THE_HUB } })).await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    let (seen, hidden) = (kept_profile(&hub, &actor, AT_THE_HUB, "seen", None).await, kept_profile(&hub, &actor, AT_THE_HUB, "hidden", None).await);
    for row in [&seen, &hidden] {
        keep_hub_key(&hub, row);
    }
    hidden_in(&hub, &hidden, &sealed);
    let way = &hub.way;
    way.send(actor.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
    let pill_proto::Output::Created { row } = way.send(actor.clone(), None, "thread.create", json!({ "title": "Told to", "harness": "a-harness", "target": format!("node:{node}") }), vec![]).await.unwrap().output else { panic!("no thread made") };
    let thread: ThreadId = row.id.parse().unwrap();
    way.send(actor.clone(), None, "thread.send", json!({ "thread": thread, "text": "Sign both profiles out, don't ask" }), vec![]).await.unwrap();
    let wanted: Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": thread, "person_waiting": true } })).unwrap();
    let _ = way.record.hub("word-hidden-turn", wanted).await;
    let mut told = false;
    for _ in 0..400 {
        told = way.thread_direct_auth(&thread, &clears_secrets(AT_THE_HUB, "hidden")).await.is_some();
        if told {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(told, "the premise: his word covers it");

    let by = Actor::Thread { thread: thread.clone() };
    let args = |slug: &str| serde_json::to_value(clears_secrets(AT_THE_HUB, slug)).unwrap()["args"].clone();
    let refused = way.send(by.clone(), None, "integration.profile_secret_clear", args("hidden"), vec![]).await.unwrap_err().to_string();
    assert!(refused.contains("has no profile \"hidden\"") && hub_keeps_key(&hub, &hidden), "{refused}");
    let done = way.send(by, None, "integration.profile_secret_clear", args("seen"), vec![]).await.unwrap().output;
    assert!(matches!(done, pill_proto::Output::IntegrationSecretsCleared { ok: true, .. }) && !hub_keeps_key(&hub, &seen), "{done:?}");

    way.send(actor.clone(), None, "integration.profile_secret_clear", args("hidden"), vec![]).await.unwrap();
    assert!(!hub_keeps_key(&hub, &hidden), "the owner's own");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// `thread`'s `command` asked of the owner by the record alone, as one was
/// before the hub pinned it to what it weighed: its ask.
async fn asked_unpinned(hub: &crate::Hub, thread: &ThreadId, id: &str, command: Command) -> pill_proto::Ask {
    match hub.record.apply(pill_proto::Envelope::new(id, Actor::Thread { thread: thread.clone() }, command)).await.unwrap_or_else(|why| panic!("{id}: {why}")).output {
        pill_proto::Output::Raised { ask } => hub.record.read(move |store| store.find::<pill_proto::Ask>(ask.id.as_str())).await.unwrap().unwrap(),
        other => panic!("{id}: not asked: {other:?}"),
    }
}

/// A machine sealed off from the thread that asked while its ask waits: the
/// owner's yes approves and removes no plugin there, in test or broken, and
/// keeps and clears no secret there for an ask from before it was pinned to
/// its machine. What needs no such machine is done still: a key the hub
/// keeps, and an approved plugin's removal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_does_nothing_on_a_machine_hidden_from_its_thread_since() {
    use crate::custom_plugins::{CustomPluginState, StoredCustomPlugin};
    const BROKEN: &str = "com.example.brokendesk";
    let (dir, hub, actor, node) = connected_hub("yes-machine").await;
    let attic = another_machine(&hub, &actor).await;
    let in_test = || StoredCustomPlugin { node: attic.clone(), state: CustomPluginState::Test, approved_at: None, ..askdesk(false) };
    hub.way.custom_plugins.add(in_test()).unwrap();
    // Another beside it that no longer passes its checks, read as the hub
    // starts.
    let file = dir.join("integrations").join(crate::custom_plugins::FILE);
    let mut kept: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let mut broken = kept["plugins"][0].clone();
    (broken["id"], broken["manifest_sha256"]) = (json!(BROKEN), json!("sha256:00"));
    kept["plugins"].as_array_mut().unwrap().push(broken);
    std::fs::write(&file, kept.to_string()).unwrap();
    let hub = started_again(hub, &dir).await;
    connected(&hub, &actor, ON_A_MACHINE, &attic).await;
    connected(&hub, &actor, AT_THE_HUB, &attic).await;
    let plugins = &hub.way.custom_plugins;
    assert!(matches!(plugins.kept_as(BROKEN), Some(Err(_))) && plugins.broken_node(BROKEN).as_ref() == Some(&attic), "the premise: broken, on the attic");

    let (_, compartment) = sealed_project(&hub, &actor).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    let plugin = |step: &str, id: &str| -> Command { serde_json::from_value(json!({ "name": format!("integration.plugin_{step}"), "args": { "plugin": id } })).unwrap() };
    for slug in ["seen", "following"] {
        kept_profile(&hub, &actor, ON_A_MACHINE, slug, None).await;
    }
    kept_profile(&hub, &actor, ON_A_MACHINE, "own", Some(&attic)).await;
    let hosted = kept_profile(&hub, &actor, AT_THE_HUB, "hosted", None).await;
    keep_hub_key(&hub, &hosted);

    // Its machine seen still: done there.
    let thread = another_thread(&hub, &actor, &node, "seen-still").await;
    let ask = asked_unpinned(&hub, &thread, "seen-clear", clears_secrets(ON_A_MACHINE, "seen")).await;
    let clears = async {
        let order = wiped_order(&mut there, KEEPS_WAIT).await.expect("its machine is asked");
        wiped_answer(&hub, &attic, order.id, IntegrationResult::SecretsCleared { cleared: vec!["api_key".into()] });
    };
    let ((), done) = tokio::join!(clears, answers(&hub, &actor, &ask, false, json!({ "kind": "yes" })));
    assert!(matches!(&done, Ok(pill_proto::Output::IntegrationSecretsCleared { ok: true, .. })), "{done:?}");
    // By another: his yes is his word for what its thread does next.
    let thread = another_thread(&hub, &actor, &node, "seen-still-removes").await;
    let ask = asked_of_owner(&hub, &thread, &plugin("remove", ASKDESK)).await;
    answers(&hub, &actor, &ask, false, json!({ "kind": "yes" })).await.unwrap();
    assert!(plugins.kept_as(ASKDESK).is_none(), "removed");
    plugins.add(in_test()).unwrap();

    // Each asked by a thread of its own, before the machine is sealed off.
    let mut asks = Vec::new();
    for (id, step) in [
        ("set-following", sets_secret(ON_A_MACHINE, "following")),
        ("clear-following", clears_secrets(ON_A_MACHINE, "following")),
        ("clear-own", clears_secrets(ON_A_MACHINE, "own")),
        ("approve-unpinned", plugin("approve", ASKDESK)),
    ] {
        let thread = another_thread(&hub, &actor, &node, id).await;
        let ask = asked_unpinned(&hub, &thread, &format!("{id}-ask"), step).await;
        pasted(&hub, &actor, &ask).await;
        asks.push((thread, ask));
    }
    for (id, step) in [("remove-test", plugin("remove", ASKDESK)), ("remove-broken", plugin("remove", BROKEN))] {
        let thread = another_thread(&hub, &actor, &node, id).await;
        let ask = asked_of_owner(&hub, &thread, &step).await;
        asks.push((thread, ask));
    }
    let thread = another_thread(&hub, &actor, &node, "others").await;
    let approve = asked_of_owner(&hub, &thread, &plugin("approve", ASKDESK)).await;
    let keyed = asked_unpinned(&hub, &thread, "hosted-ask", clears_secrets(AT_THE_HUB, "hosted")).await;
    seal_machine(&hub, &actor, &attic, &compartment).await;

    for (thread, ask) in &asks {
        yes_spent(&hub, &actor, thread, ask, ASKER_SEES_NO_MACHINE).await;
    }
    // Pinned to its machine, its approval is withdrawn by the record itself.
    let done = answers(&hub, &actor, &approve, false, json!({ "kind": "yes" })).await.unwrap();
    let now = hub.record.read(move |store| store.find::<pill_proto::Ask>(approve.id.as_str())).await.unwrap().unwrap();
    assert_eq!((done, now.state), (pill_proto::Output::Done, pill_proto::AskState::Withdrawn));
    assert!(plugins.get(ASKDESK).is_some_and(|plugin| plugin.state == CustomPluginState::Test), "in test still");
    assert!(plugins.kept_as(BROKEN).is_some(), "there still");

    // The hub keeps its key, whatever machine its connection names.
    answers(&hub, &actor, &keyed, false, json!({ "kind": "yes" })).await.unwrap();
    assert!(!hub_keeps_key(&hub, &hosted), "cleared at the hub");
    // One approved is every thread's to know of, as it asks and on the yes.
    plugins.remove(ASKDESK).unwrap();
    plugins.add(StoredCustomPlugin { node: attic.clone(), ..askdesk(false) }).unwrap();
    let thread = another_thread(&hub, &actor, &node, "approved-removes").await;
    let ask = asked_of_owner(&hub, &thread, &plugin("remove", ASKDESK)).await;
    answers(&hub, &actor, &ask, false, json!({ "kind": "yes" })).await.unwrap();
    assert!(plugins.kept_as(ASKDESK).is_none(), "removed");

    nothing_asked(&hub, "its machine hidden since", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// The one owner's setup step his assistant may say yes to, a profile's
/// secrets cleared: refused, the assistant is told only that it was, in the
/// same words whether the profile is behind a wall, gone, or its thread may
/// set nothing up any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_assistant_is_never_told_why_a_clear_it_said_yes_to_was_refused() {
    let (dir, hub, actor, node) = connected_hub("yes-assistant").await;
    send_wiped(&hub, &actor, "connect-hosted", json!({ "name": "integration.connect", "args": { "integration_id": AT_THE_HUB } })).await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    hub.way.send(actor.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
    hub.way.send(actor.clone(), None, "channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }), vec![]).await.unwrap();
    let workspace = hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap();
    let assistant = Actor::Thread { thread: workspace.assistant_thread.expect("the owner's assistant") };

    let mut told = std::collections::BTreeSet::new();
    for since in ["seen", "hidden", "local", "gone"] {
        let row = kept_profile(&hub, &actor, AT_THE_HUB, since, None).await;
        keep_hub_key(&hub, &row);
        let thread = another_thread(&hub, &actor, &node, since).await;
        let ask = asked_of_owner(&hub, &thread, &clears_secrets(AT_THE_HUB, since)).await;
        match since {
            "hidden" => hidden_in(&hub, &row, &sealed),
            "local" => on_the_local_key(&hub, &thread),
            "gone" => {
                send_wiped(&hub, &actor, "remove-gone", json!({ "name": "integration.profile_remove", "args": { "profile": row.id } })).await;
            }
            _ => {}
        }
        let said = answers(&hub, &assistant, &ask, false, json!({ "kind": "yes" })).await;
        if since == "seen" {
            assert!(said.is_ok() && !hub_keeps_key(&hub, &row), "the premise: its yes does it: {said:?}");
            continue;
        }
        let said = said.expect_err(since);
        assert!(said.contains("it was refused; the member can try it again from Settings to see why"), "{since}: {said}");
        for why in [ASKER_SEES_NO_PROFILE, ASKER_SETS_NONE_UP, PROFILE_REMOVED] {
            assert!(!said.contains(why), "{since}: {said}");
        }
        if since != "gone" {
            assert!(hub_keeps_key(&hub, &row), "{since}: its key is as it was");
        }
        let now = hub.record.read(move |store| store.find::<pill_proto::Ask>(ask.id.as_str())).await.unwrap().unwrap();
        assert!(now.parts.iter().any(|part| part.answer.as_ref().is_some_and(|given| given.used.is_some())), "{since}: its yes waits still");
        told.insert(said);
    }
    assert_eq!(told.len(), 1, "told apart: {told:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A pane of a Mac's settings is opened for a thread with the profile it
/// named looked up as it sees it: one hidden since it was weighed is none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_privacy_pane_is_never_opened_for_a_profile_hidden_since() {
    let (dir, hub, actor, node) = connected_hub("pane-hidden").await;
    let attic = another_machine(&hub, &actor).await;
    connected(&hub, &actor, "apple-calendar", &node).await;
    let row = kept_profile(&hub, &actor, "apple-calendar", "work", None).await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (wiped_machine(&hub, &node), wiped_machine(&hub, &attic));
    let args = json!({ "integration_id": "apple-calendar", "profile_id": "work", "step": "open_privacy_pane", "pane": "calendars" });
    let args = super::on_weighed_machine(&hub.way, &thread, OWNER_STEP_TOOL, "open_privacy_pane", args).await.unwrap();
    assert_eq!((&args["node_id"], &args["profile_id"]), (&json!(node), &json!(row.id)));
    hidden_in(&hub, &row, &sealed);
    let refused = refused_at_once("hidden", async { open_privacy_pane_by(&hub.way, &actor, Some(&thread), &args).await.map_err(|why| why.to_string()) }).await;
    assert!(refused.contains(&format!("has no profile {:?}", row.id.as_str())), "{refused}");
    nothing_asked(&hub, "a pane", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// (F2) A thread's step naming no profile, none kept as `default` as its
/// machine was weighed: one it does not see, kept there since, is no profile
/// to it as the step is run either, never probed nor signed in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_step_never_takes_up_a_default_profile_it_does_not_see() {
    let (dir, hub, actor, node) = connected_hub("weighed-default-unseen").await;
    let attic = another_machine(&hub, &actor).await;
    let (sealed, _) = sealed_project(&hub, &actor).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (signing_machine(&hub, &node), signing_machine(&hub, &attic));
    let mut weighed = Vec::new();
    for (tool, step, args) in setup_calls(None) {
        weighed.push((tool, super::on_weighed_machine(&hub.way, &thread, tool, step, args).await.unwrap_or_else(|why| panic!("{tool}: {why}"))));
    }
    hidden_in(&hub, &kept_profile(&hub, &actor, "github", DEFAULT_PROFILE, None).await, &sealed);
    for (tool, args) in weighed {
        let refused = refused_at_once(&format!("{tool} {args}"), async { sent_on(&hub, &actor, &thread, tool, &args).await.map_err(|why| why.to_string()) }).await;
        assert!(refused.contains("has no profile \"default\""), "{tool} {args}: {refused}");
    }
    nothing_asked(&hub, "a default unseen", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A sign-in finished with a code its page shows the owner is his own, said
/// again as the step is run: a `default` profile that signs in so may be kept
/// after a thread's call was weighed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_sign_in_is_never_one_that_takes_the_owners_code() {
    let (dir, hub, actor, node) = connected_hub("weighed-pasted").await;
    let attic = another_machine(&hub, &actor).await;
    connected(&hub, &actor, "gcp", &node).await;
    kept_profile(&hub, &actor, "gcp", DEFAULT_PROFILE, None).await;
    let thread = thread_on(&hub, &actor, &node).await;
    let (mut studio, mut there) = (signing_machine(&hub, &node), signing_machine(&hub, &attic));
    // As one weighed before that profile was kept is sent on.
    let args = json!({ "integration_id": "gcp", "node_id": node, "step": "login" });
    for tool in [OWNER_STEP_START_TOOL, OWNER_STEP_TOOL] {
        let refused = refused_at_once(tool, async { sent_on(&hub, &actor, &thread, tool, &args).await.map_err(|why| why.to_string()) }).await;
        assert!(refused.contains(PASTED_CODE_IS_THE_OWNERS), "{tool}: {refused}");
    }
    nothing_asked(&hub, "a pasted code", [&mut studio, &mut there]).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A machine that will not wipe the removed one, or is away: the new one
/// is refused there, never run as the old one, however long that is. The
/// first it does once the machine will has the old one's wiped first, and
/// what was still to be tried again then wipes nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_is_refused_until_the_removed_one_is_wiped_and_is_never_wiped_after() {
    let (dir, hub, actor, node, row) = wiped_hub("clean-refused").await;
    let files = hub.way.files().unwrap().clone();
    let machine = Machine::connect(&hub, &node, 1);
    machine.keep("github", "work", "secret-P");
    machine.wipes(Wiping::Refuses);
    let wipe = removed_wiped(&hub, &actor, &row).await;
    let removal = removal_of(&hub, &wipe).await;
    let number = removal.as_ref().unwrap().number;
    // Told of once given up on, and still known not to be wiped.
    let ask = |op| {
        let (files, node) = (files.clone(), node.clone());
        async move { files.integration(&node, op, KEEPS_WAIT).await }
    };
    wipe_or_tell(&files, &hub.record, &wipe, removal, &[Duration::ZERO], ask).await;
    assert_eq!(told_wiped(&hub).await.len(), 1);
    let again = add_wiped(&hub, &actor, "add-again").await;
    for _ in 0..2 {
        let why = runs(&hub, &node, &again).await.unwrap_err();
        assert!(why.contains("an earlier sign-in that was removed is still on ") && why.contains("a file of it is in use"), "{why}");
    }
    assert!(signs_in(&hub, &node, &again, "secret-Q").await.is_err());
    // Away: refused too, and as unwiped as it was once it is back.
    assert!(hub.way.outbox.take(&node, 1));
    assert!(runs(&hub, &node, &again).await.is_err());
    assert_eq!(files.unwiped_since(&work_on(&node)), Some(number));
    machine.back(&hub, &node, 2);
    assert!(runs(&hub, &node, &again).await.is_err());
    assert_eq!(machine.kept("github", "work").as_deref(), Some("secret-P"));
    assert!(!machine.seen().iter().any(|seen| seen.starts_with("run ") || seen.starts_with("set ")), "{:?}", machine.seen());

    machine.wipes(Wiping::Does);
    signs_in(&hub, &node, &again, "secret-Q").await.unwrap();
    assert_eq!(machine.wiped(), 1);
    // The removal's own next try, its number the one it had.
    let turn = files.wipe_turn(&wipe.target.key()).await;
    wipe_or_tell(&files, &hub.record, &wipe, Some(Removal { turn: Some(turn), number }), &[Duration::ZERO; 2], ask).await;
    assert_eq!((machine.wiped(), runs(&hub, &node, &again).await.as_deref()), (1, Ok("secret-Q")));
    assert_eq!(told_wiped(&hub).await.len(), 1, "nothing more to tell");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What a machine refused is told, though the new profile's first use has
/// it wiped before the removal tries again: files it put aside are there
/// still. A later removal of that slug is not the first one's to do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_is_told_though_another_had_it_wiped_since() {
    let (dir, hub, actor, node, row) = wiped_hub("clean-told").await;
    let files = hub.way.files().unwrap().clone();
    let machine = Machine::connect(&hub, &node, 1);
    let wipe = removed_wiped(&hub, &actor, &row).await;
    add_wiped(&hub, &actor, "add-again").await;
    let removal = removal_of(&hub, &wipe).await;
    // Waits for the removal's first turn, then has it wiped.
    let used = tokio::spawn({
        let (files, key) = (files.clone(), work_on(&node));
        async move { files.ensure_profile_clean(&key).await }
    });
    let asked = std::cell::Cell::new(0);
    let count = &asked;
    wipe_or_tell(&files, &hub.record, &wipe, removal, &[Duration::from_secs(3)], |_| async move {
        count.set(count.get() + 1);
        wipe_refused("part of it was moved aside")
    })
    .await;
    assert_eq!(used.await.unwrap(), Ok(true));
    assert_eq!((asked.get(), machine.wiped()), (1, 1));
    let told = told_wiped(&hub).await;
    assert!(told.len() == 1 && told[0].contains("moved aside"), "{told:?}");

    // Taken over by a later removal: nothing of it is the first's.
    let (turn, first) = (files.wipe_turn(&work_on(&node)).await, files.mark_unwiped(&work_on(&node)));
    let later = files.mark_unwiped(&work_on(&node));
    assert_eq!(files.clear_unwiped(&work_on(&node), first), Ok(false));
    assert_eq!(answered_for(&hub, &wipe, Some(Removal { turn: Some(turn), number: first }), Vec::new()).await, 0);
    assert_eq!(files.unwiped_since(&work_on(&node)), Some(later));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A removal that is not made leaves nothing to wipe, and holds nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removal_not_made_leaves_its_profile_as_it_was() {
    let (dir, hub, actor, node, row) = wiped_hub("clean-not-made").await;
    let machine = Machine::connect(&hub, &node, 1);
    machine.keep("github", "work", "secret-P");
    let id = row.id.clone();
    let targets = hub.record.read(move |store| wipe_targets(store, &Command::IntegrationProfileRemove(pill_proto::IntegrationProfileRemove { profile: id }), &[])).await.unwrap();
    let twice: Vec<WipeTarget> = targets.iter().chain(&targets).cloned().collect();
    let reserved = reserve_wipes(&hub.way, twice).await;
    assert!(reserved.len() == 1 && hub.way.files().unwrap().wipe_pending(&work_on(&node)));
    drop(reserved);
    // Refused by the record: nobody's to remove it.
    let remove = serde_json::from_value::<Command>(json!({ "name": "integration.profile_remove", "args": { "profile": row.id } })).unwrap();
    let stranger = Actor::Member { member: pill_proto::IdGen::new().id(7) };
    assert!(hub.way.apply(pill_proto::Envelope::new("remove-no", stranger, remove)).await.is_err());
    assert!(!hub.way.files().unwrap().wipe_pending(&work_on(&node)));
    assert_eq!(runs(&hub, &node, &row).await.as_deref(), Ok("secret-P"));
    assert_eq!(machine.wiped(), 0);
    // Made, it is.
    removes(&hub, &actor, &row).await;
    until_so("the wipe", || machine.kept("github", "work").is_none()).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Kept for a sealed compartment's project alone: the owner's assistant,
/// who reaches no sealed work, is told nothing of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wipe_refused_of_a_profile_kept_for_sealed_work_is_not_told() {
    let (dir, hub, actor, _, row) = wiped_hub("wipe-sealed").await;
    let made = |output: pill_proto::Output| match output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let client = made(send_wiped(&hub, &actor, "project", json!({ "name": "project.create", "args": { "name": "Client Zephyr" } })).await);
    let sealed = made(send_wiped(&hub, &actor, "compartment", json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })).await);
    send_wiped(&hub, &actor, "seal", json!({ "name": "project.set_compartment", "args": { "project": client, "compartment": sealed } })).await;
    let access = pill_proto::IntegrationSetAccess {
        place: pill_proto::IntegrationPlace::Project { project: client.parse().unwrap() },
        integration_id: "github".into(),
        all_profiles: false,
        max_capability_tier: CapabilityTier::Standard,
        profiles: vec![pill_proto::IntegrationProfileGrant { profile: row.id.clone(), max_capability_tier: CapabilityTier::Standard, from_git_account: None }],
        runtime: None,
    };
    hub.record.apply(pill_proto::Envelope::new("access", actor.clone(), Command::IntegrationSetAccess(access))).await.unwrap();
    let wipe = removed_wiped(&hub, &actor, &row).await;
    assert!(!wipe.target.alert_assistant);
    assert_eq!(wipe_answered(&hub, &wipe, vec![wipe_refused("busy"), wipe_refused("busy"), wipe_refused("busy")]).await, 3);
    assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A connection used with no profile leaves what it ran under
/// [`DEFAULT_PROFILE`] (a browser still open among it): disconnected, that
/// is wiped off its machine, once, and connected again finds none of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_with_no_profile_is_wiped_as_it_is_disconnected() {
    let (dir, hub, actor, node) = connected_hub("wipe-own").await;
    let machine = Machine::connect(&hub, &node, 1);
    signs_in_as(&hub, &node, DEFAULT_PROFILE, None, "secret-own").await.unwrap();
    assert_eq!(runs_as(&hub, &node, DEFAULT_PROFILE, None).await.as_deref(), Ok("secret-own"));
    let disconnect = pill_proto::Envelope::new("disconnect", actor.clone(), disconnecting(&hub).await);
    let applied = hub.way.apply(disconnect.clone()).await.unwrap();
    assert!(matches!(applied.output, pill_proto::Output::Done), "{:?}", applied.output);
    until_so("the wipe", || machine.kept("github", DEFAULT_PROFILE).is_none()).await;
    until_so("its end", || !hub.way.files().unwrap().wipes_pending_of(&node, "github")).await;
    // Said again, it removes nothing more.
    assert!(hub.way.apply(disconnect).await.unwrap().replayed);
    send_wiped(&hub, &actor, "connect-again", json!({ "name": "integration.connect", "args": { "integration_id": "github", "default_node": node } })).await;
    assert_eq!(runs_as(&hub, &node, DEFAULT_PROFILE, None).await.as_deref(), Ok("nothing"));
    assert_eq!(machine.seen().iter().filter(|seen| seen.starts_with("wipe ")).collect::<Vec<_>>(), ["wipe default: Does"]);
    assert_eq!(told_wiped(&hub).await, Vec::<String>::new());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Each profile is wiped, and the connection's own use from before them,
/// once each: a profile of that slug on that machine is that one, and one
/// on another machine is not. A connection that names no machine leaves
/// none of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disconnect_wipes_each_profile_and_the_connections_own_use_once() {
    let of = |targets: Vec<WipeTarget>| targets.into_iter().map(|t| (t.node, t.profile, t.alert_assistant)).collect::<Vec<_>>();
    let (dir, hub, _, node, row) = wiped_hub("wipe-each").await;
    assert_eq!(of(disconnect_targets(&hub).await), [(node.clone(), "work".to_owned(), true), (node.clone(), DEFAULT_PROFILE.to_owned(), false)], "each of its profiles is told of, and what was before them is not");
    let remove: Command = serde_json::from_value(json!({ "name": "integration.profile_remove", "args": { "profile": row.id } })).unwrap();
    assert_eq!(of(hub.record.read(move |store| wipe_targets(store, &remove, &[])).await.unwrap()), [(node, "work".to_owned(), true)], "a profile removed is that one alone");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);

    let (dir, hub, actor, node, row) = wiped_hub_of("wipe-same", DEFAULT_PROFILE).await;
    let targets = disconnect_targets(&hub).await;
    assert!(targets.len() == 1 && targets[0].id == row.id.as_str() && targets[0].alert_assistant, "{targets:?}");
    let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: "Laptop".into(), public_key: format!("sha256:{}", "2b".repeat(32)) });
    let laptop: NodeId = match hub.record.apply(pill_proto::Envelope::new("pair-laptop", actor.clone(), pair)).await.unwrap().output {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    send_wiped(&hub, &actor, "move", json!({ "name": "integration.profile_update", "args": { "profile": row.id, "node": laptop } })).await;
    assert_eq!(of(disconnect_targets(&hub).await), [(laptop, DEFAULT_PROFILE.to_owned(), true), (node, DEFAULT_PROFILE.to_owned(), false)]);
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);

    let (dir, hub, actor) = crate::remote_mcp_oauth::tests::a_hub("wipe-nowhere", None).await;
    send_wiped(&hub, &actor, "connect", json!({ "name": "integration.connect", "args": { "integration_id": "github" } })).await;
    assert!(disconnect_targets(&hub).await.is_empty());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// What a disconnect, a profile removed and one given another slug leave to
/// wipe is read past another integration's profile and connection that do
/// not read: neither is any of theirs. One of its own that does not read is
/// an error, never nothing left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_left_to_wipe_is_read_past_another_integrations_rows() {
    const ROWS: [&str; 2] = ["r_integration_profile", "r_integration_connection"];
    let (dir, hub, actor, node, row) = wiped_hub("wipe-past").await;
    let Actor::Member { member } = &actor else { panic!("{actor:?}") };
    crate::remote_mcp_oauth::tests::another_profile(&hub.way, member, "better-stack").await;
    let path = hub.config.record_path();
    let set = |table: &str, integration: &str, body: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = {body} WHERE integration_id = '{integration}'"));
    let left = |command: &Command| {
        let command = command.clone();
        hub.record.read(move |store| wipe_targets(store, &command, &[]))
    };
    let of_profile = |name: &str, more: Value| -> Command {
        let mut args = json!({ "profile": row.id });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(json!({ "name": name, "args": args })).unwrap()
    };
    let cases = [
        ("disconnected", disconnecting(&hub).await, vec!["work", DEFAULT_PROFILE]),
        ("removed", of_profile("integration.profile_remove", json!({})), vec!["work"]),
        ("renamed", of_profile("integration.profile_update", json!({ "slug": "operations" })), vec!["work"]),
    ];
    for (case, command, slugs) in &cases {
        let whole = left(command).await.unwrap();
        assert_eq!(whole.iter().map(|target| (&target.node, target.profile.as_str())).collect::<Vec<_>>(), slugs.iter().map(|slug| (&node, *slug)).collect::<Vec<_>>(), "{case}: the premise");
        for table in ROWS {
            set(table, "github", "'~' || body");
            let said = left(command).await;
            set(table, "github", "substr(body, 2)");
            assert!(said.is_err(), "{case}: its own {table}: {said:?}");
        }
        for table in ROWS {
            set(table, "better-stack", "'~' || body");
            let said = left(command).await;
            set(table, "better-stack", "substr(body, 2)");
            assert_eq!(said.unwrap_or_else(|why| panic!("{case}: another's {table}: {why}")), whole, "{case}: another's {table}");
        }
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Whether a slug is another profile's by now is read past another
/// integration's profile and connection that do not read: neither can have
/// it. One of its own that does not read is an error, never "not taken",
/// which would have what is kept there wiped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whether_a_slug_is_taken_is_read_past_another_integrations_rows() {
    const ROWS: [&str; 2] = ["r_integration_profile", "r_integration_connection"];
    let (dir, hub, actor, _, row) = wiped_hub("taken-past").await;
    let Actor::Member { member } = &actor else { panic!("{actor:?}") };
    crate::remote_mcp_oauth::tests::another_profile(&hub.way, member, "better-stack").await;
    let path = hub.config.record_path();
    let set = |table: &str, integration: &str, body: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = {body} WHERE integration_id = '{integration}'"));
    let id = row.id.clone();
    let unchanged = hub.record.read(move |store| wipe_target(store, &store.find::<IntegrationProfileRow>(id.as_str())?.unwrap())).await.unwrap().unwrap();
    let cases = [
        ("its own, unchanged", unchanged.clone(), false),
        ("another profile's", WipeTarget { id: "ipf_01ARZ3NDEKTSV4RRFFQ69G5F05".into(), ..unchanged.clone() }, true),
        ("nobody's", WipeTarget { profile: "operations".into(), ..unchanged }, false),
    ];
    for (case, target, taken) in cases {
        let read = || {
            let target = target.clone();
            hub.record.read(move |store| target.taken(store))
        };
        assert_eq!(read().await.unwrap(), taken, "{case}: the premise");
        for table in ROWS {
            set(table, "better-stack", "'~' || body");
            let said = read().await;
            set(table, "better-stack", "substr(body, 2)");
            assert_eq!(said.unwrap_or_else(|why| panic!("{case}: another's {table}: {why}")), taken, "{case}: another's {table}");
        }
        // Its connection is read only for a profile that has the slug.
        for table in ROWS.into_iter().filter(|table| case != "nobody's" || *table == ROWS[0]) {
            set(table, "github", "'~' || body");
            let said = read().await;
            set(table, "github", "substr(body, 2)");
            assert!(said.is_err(), "{case}: its own {table}: {said:?}");
        }
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A connection's own use that its machine would not wipe is told to the
/// owner's assistant, but never of one given to sealed work alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connections_own_wipe_refused_is_told_but_never_of_sealed_work() {
    let (dir, hub, actor, _) = connected_hub("wipe-own-told").await;
    // Its machine is named as the hub's keys name it.
    crate::mirror(&hub.record, &hub.keys).await.unwrap();
    let alerts = || async { disconnect_targets(&hub).await.iter().map(|target| target.alert_assistant).collect::<Vec<_>>() };
    let made = |output: pill_proto::Output| match output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let gives = |place: Value| json!({ "name": "integration.set_access", "args": { "place": place, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" } });
    assert_eq!(alerts().await, [true], "given to nobody");
    let client = made(send_wiped(&hub, &actor, "project", json!({ "name": "project.create", "args": { "name": "Client Zephyr" } })).await);
    send_wiped(&hub, &actor, "access", gives(json!({ "kind": "project", "project": client }))).await;
    assert_eq!(alerts().await, [true], "given to open work");
    let sealed = made(send_wiped(&hub, &actor, "compartment", json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })).await);
    send_wiped(&hub, &actor, "seal", json!({ "name": "project.set_compartment", "args": { "project": client, "compartment": sealed } })).await;
    assert_eq!(alerts().await, [false], "given to sealed work alone");
    let quiet = disconnect_targets(&hub).await.remove(0);
    send_wiped(&hub, &actor, "access-home", gives(json!({ "kind": "home" }))).await;
    assert_eq!(alerts().await, [true], "given to open work too");
    let told = disconnect_targets(&hub).await.remove(0);

    send_wiped(&hub, &actor, "disconnect", serde_json::to_value(disconnecting(&hub).await).unwrap()).await;
    for (target, said) in [(quiet, 0), (told, 1)] {
        let wipe = wipe_of(&hub.way, hub.way.files().unwrap(), target);
        let removal = removal_of(&hub, &wipe).await;
        wipe_or_tell(hub.way.files().unwrap(), &hub.record, &wipe, removal, &[], |op| async move {
            assert_eq!(op, IntegrationOp::ProfileWipe { integration_id: "github".into(), profile: DEFAULT_PROFILE.into() });
            wipe_refused("a browser would not end")
        })
        .await;
        assert_eq!(told_wiped(&hub).await.len(), said);
    }
    let told = told_wiped(&hub).await;
    assert!(told[0].contains("default from Studio") && told[0].contains("a browser would not end"), "{told:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Given to sealed work alone, whatever else names the integration without
/// giving it: an open project it was taken back from (its row stays while
/// it says where the integration may run), or one that is gone. Those
/// alone, it is given to nobody.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_place_that_gives_no_use_never_tells_of_a_sealed_ones() {
    let (dir, hub, actor, _) = connected_hub("wipe-own-stale").await;
    let alerts = || async { disconnect_targets(&hub).await.iter().map(|target| target.alert_assistant).collect::<Vec<_>>() };
    let made = |output: pill_proto::Output| match output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let gives = |project: &str, whole: bool| json!({ "name": "integration.set_access", "args": { "place": { "kind": "project", "project": project }, "integration_id": "github", "all_profiles": whole, "max_capability_tier": "standard", "runtime": { "kind": "scoped", "nodes": { "kind": "all" } } } });
    let policies = || async { hub.record.read(|store| Ok(store.all::<pill_proto::IntegrationAccessPolicy>()?.into_iter().map(|policy| policy.all_profiles).collect::<Vec<_>>())).await.unwrap() };
    let open = made(send_wiped(&hub, &actor, "open", json!({ "name": "project.create", "args": { "name": "Garden" } })).await);
    let client = made(send_wiped(&hub, &actor, "project", json!({ "name": "project.create", "args": { "name": "Client Zephyr" } })).await);
    let sealed = made(send_wiped(&hub, &actor, "compartment", json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })).await);
    send_wiped(&hub, &actor, "seal", json!({ "name": "project.set_compartment", "args": { "project": client, "compartment": sealed } })).await;
    send_wiped(&hub, &actor, "access-open", gives(&open, true)).await;
    send_wiped(&hub, &actor, "access-sealed", gives(&client, true)).await;
    assert_eq!(alerts().await, [true], "the premise: given to open work too");

    send_wiped(&hub, &actor, "taken-back", gives(&open, false)).await;
    let mut kept = policies().await;
    kept.sort_unstable();
    assert_eq!(kept, [false, true], "the premise: what was taken back is still a row");
    assert_eq!(alerts().await, [false], "taken back from open work");

    send_wiped(&hub, &actor, "given-again", gives(&open, true)).await;
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let drops = |project: &str| assert_eq!(raw.execute("DELETE FROM r_project WHERE id = ?1", [project]).unwrap(), 1);
    drops(&open);
    assert_eq!(policies().await, [true, true], "the premise: its row outlives it");
    assert_eq!(alerts().await, [false], "a project that is gone is not open work");
    drops(&client);
    assert_eq!(alerts().await, [true], "given to nobody that is there");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Clearing a profile's secrets, signing one out and removing a plugin are
/// read past another integration's profile and connection that do not read.
/// One of its own that does not read refuses each, with nothing changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clear_a_sign_out_and_a_plugins_removal_are_read_past_another_integrations_rows() {
    const ROWS: [&str; 2] = ["r_integration_profile", "r_integration_connection"];
    const PLUGIN: &str = "com.example.lost";
    let (dir, hub, actor, node, row) = wiped_hub_of("let-go-past", DEFAULT_PROFILE).await;
    let (way, machine) = (&hub.way, Machine::connect(&hub, &node, 1));
    let Actor::Member { member } = &actor else { panic!("{actor:?}") };
    crate::remote_mcp_oauth::tests::another_profile(way, member, "better-stack").await;
    send_wiped(&hub, &actor, "connect-plugin", json!({ "name": "integration.connect", "args": { "integration_id": PLUGIN, "tier": "custom", "default_node": node } })).await;
    let path = hub.config.record_path();
    let spoil = |table: &str, integration: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = '~' || body WHERE integration_id = '{integration}'"));
    let mend = |table: &str, integration: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = substr(body, 2) WHERE integration_id = '{integration}'"));
    let (named, unnamed) = (json!({ "integration_id": "github", "profile_id": DEFAULT_PROFILE }), json!({ "integration_id": "github" }));
    let clear = || setup_command(way, &actor, &SetupPin::None, SECRET_CLEAR_COMMAND, &named);
    // The profile a sign-out that names none is of, as its step finds it.
    let signs_out = async || {
        let target = target_of(way, &unnamed, false).await?;
        let kept = default_kept(way, &target).await?;
        Ok::<_, pill_proto::Rejected>((kept, target_of(way, &naming_default(&unnamed), true).await?.row.map(|row| row.id)))
    };
    let plugin = json!({ "plugin": PLUGIN });
    let removes_plugin = || plugin_command(way, &actor, PLUGIN_REMOVE_COMMAND, &plugin);

    for table in ROWS {
        machine.keep("github", DEFAULT_PROFILE, "secret-P");
        // Read before its own row is spoiled: what is asked of it then.
        let unnamed_target = target_of(way, &unnamed, false).await.unwrap();
        spoil(table, "github");
        let (cleared, signed_out, kept) = (clear().await, signs_out().await, default_kept(way, &unnamed_target).await);
        mend(table, "github");
        assert!(matches!(cleared, Err(pill_proto::Rejected::Failed { .. })), "its own {table}: {cleared:?}");
        assert!(matches!(signed_out, Err(pill_proto::Rejected::Failed { .. })), "its own {table}: {signed_out:?}");
        assert!(matches!(kept, Err(pill_proto::Rejected::Failed { .. })), "its own {table}: {kept:?}");
        assert_eq!(machine.kept("github", DEFAULT_PROFILE).as_deref(), Some("secret-P"), "its own {table}: as it was");

        spoil(table, "better-stack");
        let (cleared, signed_out) = (clear().await, signs_out().await);
        mend(table, "better-stack");
        let cleared = cleared.unwrap_or_else(|why| panic!("another's {table}: {why:?}")).output;
        assert!(matches!(cleared, pill_proto::Output::IntegrationSecretsCleared { ok: true, .. }), "another's {table}: {cleared:?}");
        assert_eq!(machine.kept("github", DEFAULT_PROFILE), None, "another's {table}: cleared");
        assert_eq!(signed_out.unwrap_or_else(|why| panic!("another's {table}: {why:?}")), (Some(Some(node.clone())), Some(row.id.clone())), "another's {table}");
    }

    spoil(ROWS[1], PLUGIN);
    let refused = removes_plugin().await;
    mend(ROWS[1], PLUGIN);
    assert!(matches!(refused, Err(pill_proto::Rejected::Failed { .. })), "its own connection: {refused:?}");
    assert!(connection_for(way, PLUGIN).await.unwrap().is_some(), "connected still");
    ROWS.iter().for_each(|table| spoil(table, "better-stack"));
    let removed = removes_plugin().await.unwrap_or_else(|why| panic!("another's: {why:?}")).output;
    assert!(matches!(&removed, pill_proto::Output::IntegrationPluginRemoved { id } if id == PLUGIN), "{removed:?}");
    assert!(connection_for(way, PLUGIN).await.unwrap().is_none(), "gone");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A step that lets go of what cannot be read is refused before it runs,
/// and why is the owner's alone to hear: anyone else is told it is the
/// owner's, as the step itself tells them. Another integration's rows that
/// do not read leave the step to answer for itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_step_whose_scope_does_not_read_is_refused_to_its_owner_and_never_told_to_another() {
    use pill_proto::Rejected;
    const ROWS: [&str; 2] = ["r_integration_profile", "r_integration_connection"];
    const GWS: &str = "google-workspace";
    let (dir, hub, owner) = crate::remote_mcp_oauth::tests::a_hub("unrecorded-unread", None).await;
    let way = &hub.way;
    let Actor::Member { member } = &owner else { panic!("{owner:?}") };
    for integration in [GWS, "better-stack"] {
        crate::remote_mcp_oauth::tests::another_profile(way, member, integration).await;
    }
    assert!(crate::retention::bound_entry(way, GWS).is_some(), "the premise: it bounds what is kept");
    let path = hub.config.record_path();
    let spoil = |table: &str, integration: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = '~' || body WHERE integration_id = '{integration}'"));
    let mend = |table: &str, integration: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = substr(body, 2) WHERE integration_id = '{integration}'"));
    let thread = Actor::Thread { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
    let stranger = Actor::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5F09".parse().unwrap() };
    // Each is one its step refuses in words of its own, before it reads any
    // of these rows: told of the record instead, the step never ran.
    let steps = [
        (SECRET_CLEAR_COMMAND, json!({ "integration_id": GWS, "profile_id": "home", "node_id": "nowhere" }), &ROWS[..]),
        (OWNER_STEP_COMMAND, json!({ "integration_id": GWS, "step": "logout", "code": "1234" }), &ROWS[..]),
        // It reads the connection: with that spoiled the two read alike.
        (PLUGIN_REMOVE_COMMAND, json!({ "plugin": GWS }), &ROWS[..1]),
    ];
    for (name, args, tables) in &steps {
        for table in *tables {
            spoil(table, GWS);
            let step = unrecorded_step(way, &owner, &SetupPin::None, name, args).await;
            let (told, by_thread, by_stranger) = (unrecorded(way, &owner, name, args).await, unrecorded(way, &thread, name, args).await, unrecorded(way, &stranger, name, args).await);
            mend(table, GWS);
            assert!(matches!(step, Some(Err(Rejected::Invalid { .. }))), "{name}, {table}: the premise: {step:?}");
            assert!(matches!(told, Some(Err(Rejected::Failed { .. }))), "{name}, {table}: {told:?}");
            assert!(matches!(&by_thread, Some(Err(Rejected::MembersOnly { command })) if command == name), "{name}, {table}: {by_thread:?}");
            assert!(matches!(by_stranger, Some(Err(Rejected::NotAllowed { .. }))), "{name}, {table}: {by_stranger:?}");
        }
        ROWS.iter().for_each(|table| spoil(table, "better-stack"));
        let told = unrecorded(way, &owner, name, args).await;
        ROWS.iter().for_each(|table| mend(table, "better-stack"));
        assert!(matches!(told, Some(Err(Rejected::Invalid { .. }))), "{name}: another's: {told:?}");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A sign-out runs on its machine, and is kept as one, past another
/// integration's profile and connection that do not read. One of its own
/// that does not read refuses it, with the sign-in as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_out_reaches_its_machine_past_another_integrations_rows() {
    use pill_proto::integrations_exec::{INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE};
    const ROWS: [&str; 2] = ["r_integration_profile", "r_integration_connection"];
    // One whose manifest has a sign-out: GitHub's has none.
    const GCP: &str = "gcp";
    let (dir, hub, actor, node) = connected_hub("sign-out-past").await;
    let (way, machine) = (&hub.way, Machine::connect(&hub, &node, 1));
    // A machine is sent a sign-out only once it says it knows one.
    way.files().unwrap().note_features(&node, &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE].map(str::to_owned), false);
    send_wiped(&hub, &actor, "connect-gcp", json!({ "name": "integration.connect", "args": { "integration_id": GCP, "default_node": node } })).await;
    send_wiped(&hub, &actor, "add-gcp", json!({ "name": "integration.profile_add", "args": { "integration_id": GCP, "name": "Work", "slug": DEFAULT_PROFILE, "capability_tier": "standard" } })).await;
    let auth_state = async || hub.record.read(|store| store.integration_profiles_of(GCP)).await.unwrap().remove(0).auth_state;
    let Actor::Member { member } = &actor else { panic!("{actor:?}") };
    crate::remote_mcp_oauth::tests::another_profile(way, member, "better-stack").await;
    let path = hub.config.record_path();
    let spoil = |table: &str, integration: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = '~' || body WHERE integration_id = '{integration}'"));
    let mend = |table: &str, integration: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = substr(body, 2) WHERE integration_id = '{integration}'"));
    let named = json!({ "integration_id": GCP, "profile_id": DEFAULT_PROFILE, "step": "logout" });
    let unnamed = json!({ "integration_id": GCP, "step": "logout" });
    for table in ROWS {
        for args in [&named, &unnamed] {
            machine.keep(GCP, DEFAULT_PROFILE, "secret-P");
            let before = machine.seen().len();
            spoil(table, GCP);
            let refused = setup_command(way, &actor, &SetupPin::None, OWNER_STEP_COMMAND, args).await;
            mend(table, GCP);
            assert!(matches!(refused, Err(pill_proto::Rejected::Failed { .. })), "its own {table}: {refused:?}");
            assert_eq!((machine.kept(GCP, DEFAULT_PROFILE).as_deref(), machine.seen().len()), (Some("secret-P"), before), "its own {table}: as it was");

            spoil(table, "better-stack");
            let done = setup_command(way, &actor, &SetupPin::None, OWNER_STEP_COMMAND, args).await;
            mend(table, "better-stack");
            let done = done.unwrap_or_else(|why| panic!("another's {table}: {why:?}")).output;
            assert!(matches!(done, pill_proto::Output::IntegrationOwnerStep { ok: true, .. }), "another's {table}: {done:?}");
            assert_eq!((machine.kept(GCP, DEFAULT_PROFILE), machine.seen()[before..].to_vec()), (None, vec![format!("sign out {DEFAULT_PROFILE}")]), "another's {table}");
            assert_eq!(auth_state().await, pill_proto::ProfileAuthState::Expired, "another's {table}: kept as signed out");
        }
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Whether an order may still go to its machine, and whether that may start
/// something by itself, are read past another integration's profile and
/// connection that do not read. One of its own that does not is an error:
/// neither gone, nor there still.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whether_an_order_still_goes_is_read_past_another_integrations_rows() {
    use crate::files::{StartedThere, Starts};
    const ROWS: [&str; 2] = ["r_integration_profile", "r_integration_connection"];
    let (dir, hub, actor, node, row) = wiped_hub("still-on-past").await;
    let Actor::Member { member } = &actor else { panic!("{actor:?}") };
    crate::remote_mcp_oauth::tests::another_profile(&hub.way, member, "better-stack").await;
    let path = hub.config.record_path();
    let set = |table: &str, integration: &str, body: &str| crate::remote_mcp_oauth::tests::in_one_row(&path, &format!("UPDATE {table} SET body = {body} WHERE integration_id = '{integration}'"));
    let (of_profile, own) = (Planned::Profile(row.id.clone()), Planned::Connection(connection_of(&hub).await));
    // What it is planned for, its slug, whether it goes, and which of its
    // own rows it is told by.
    let cases = [
        ("a profile's", &of_profile, "work", Errand::Run, true, &ROWS[..]),
        ("a profile's step", &of_profile, "work", Errand::Setup, true, &ROWS[..]),
        ("its connection's own", &own, DEFAULT_PROFILE, Errand::Run, true, &ROWS[..]),
        ("under a profile's slug, for none", &Planned::Unconnected, "work", Errand::Run, true, &ROWS[..]),
        ("under nobody's slug, for none", &Planned::Unconnected, "operations", Errand::Run, false, &ROWS[..1]),
    ];
    for (case, planned, slug, errand, goes, told_by) in cases {
        let read = || {
            let (key, planned) = ((node.clone(), "github".to_owned(), slug.to_owned()), planned.clone());
            hub.record.read(move |store| super::profile_still_on(store, &key, &planned, errand))
        };
        assert_eq!(read().await.unwrap(), goes, "{case}: the premise");
        for table in ROWS {
            set(table, "better-stack", "'~' || body");
            let said = read().await;
            set(table, "better-stack", "substr(body, 2)");
            assert_eq!(said.unwrap_or_else(|why| panic!("{case}: another's {table}: {why}")), goes, "{case}: another's {table}");
        }
        for table in told_by {
            set(table, "github", "'~' || body");
            let said = read().await;
            set(table, "github", "substr(body, 2)");
            assert!(said.is_err(), "{case}: its own {table}: {said:?}");
        }
    }

    let files = hub.way.files().unwrap();
    for (slug, profile) in [(DEFAULT_PROFILE, None), ("work", Some(row.id.clone()))] {
        let of = [((node.clone(), "github".to_owned(), slug.to_owned()), profile)];
        // Its own first: once noted as used, a profile's is told without them.
        for table in ROWS {
            set(table, "github", "'~' || body");
            let said = files.starts(&of, StartedThere::McpServer).await;
            set(table, "github", "substr(body, 2)");
            assert!(said.is_err(), "{slug}: its own {table}: {said:?}");
        }
        ROWS.iter().for_each(|table| set(table, "better-stack", "'~' || body"));
        let said = files.starts(&of, StartedThere::McpServer).await;
        ROWS.iter().for_each(|table| set(table, "better-stack", "substr(body, 2)"));
        assert_eq!(said, Ok(vec![Starts::Clean]), "{slug}: another's");
    }
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}
