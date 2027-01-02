//! Integrations' record model (`architecture/integrations` §4, Wave A2):
//! named profiles of a connection, each on its own machine where the tool
//! is a machine's own; what a place may use (named profiles, or the whole
//! integration, each held to the profile's own tier); "Allow once" grants a
//! single thread holds; a thread's access request and the member's answer;
//! and the move of Git accounts to GitHub and GitLab profiles, losing
//! nothing and changing nothing when run again.
//!
//! Run with `cargo test -p pill-record --test integrations integrations_record::`.

use crate::common;

use std::path::{Path, PathBuf};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{integration_given_level_for_thread, resolve_integration_access_for_place, resolve_integration_access_for_place_at, resolve_integration_access_for_thread, verify_schema, RecordStore, SqliteStore, INTEGRATION_ACCESS_REQUEST_REFUSED};

const DAY: Millis = 24 * 60 * 60 * 1_000;

fn node(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(
        w.member(),
        Command::NodePair(NodePair {
            id: None,
            name: name.into(),
            public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)),
        }),
    ))
}

fn connect(w: &mut World, integration: &str, default_node: Option<&NodeId>) -> IntegrationConnectionId {
    made(&w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect {
            integration_id: integration.into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node: default_node.cloned(),
            way: None,
            vault: None,
            enabled: None,
            capability_tiers: Vec::new(),
        }),
    ))
}

/// Connected with the levels its manifest offers, as the hub sends them.
fn connect_offering(w: &mut World, integration: &str, tiers: &[CapabilityTier]) -> IntegrationConnectionId {
    made(&w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect {
            integration_id: integration.into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node: None,
            way: None,
            vault: None,
            enabled: None,
            capability_tiers: tiers.to_vec(),
        }),
    ))
}

fn tier_update(profile: &IntegrationProfileId, tier: CapabilityTier) -> Command {
    let mut command = update(profile, None, None, Vec::new());
    if let Command::IntegrationProfileUpdate(u) = &mut command {
        u.capability_tier = Some(tier);
    }
    command
}

fn add_profile(integration: &str, name: &str, node: Option<&NodeId>, tier: CapabilityTier) -> Command {
    Command::IntegrationProfileAdd(IntegrationProfileAdd {
        start_unchecked: false,
        integration_id: integration.into(),
        name: name.into(),
        slug: None,
        account_label: format!("{}-account", name.to_lowercase()),
        host: None,
        node: node.cloned(),
        capability_tier: tier,
        git: None,
        provider: None,
        fields: Default::default(),
    })
}

fn profile(w: &mut World, integration: &str, name: &str, node: Option<&NodeId>, tier: CapabilityTier) -> IntegrationProfileId {
    made(&w.ok(w.member(), add_profile(integration, name, node, tier)))
}

fn project_place(project: &ProjectId) -> IntegrationPlace {
    IntegrationPlace::Project { project: project.clone() }
}

fn set_access(place: &IntegrationPlace, integration: &str, all: Option<CapabilityTier>, named: &[(&IntegrationProfileId, CapabilityTier)]) -> Command {
    Command::IntegrationSetAccess(IntegrationSetAccess {
        place: place.clone(),
        integration_id: integration.into(),
        all_profiles: all.is_some(),
        max_capability_tier: all.unwrap_or_default(),
        profiles: named
            .iter()
            .map(|(profile, tier)| IntegrationProfileGrant { profile: (*profile).clone(), max_capability_tier: *tier, from_git_account: None })
            .collect(),
        runtime: None,
    })
}

/// What a place alone may use (no thread), or, with `thread`, what that
/// thread's work may use: its place is its own, from its line.
fn access(w: &World, place: &IntegrationPlace, thread: Option<&ThreadId>, integration: &str, profile: Option<&IntegrationProfileId>) -> Option<EffectiveIntegrationAccess> {
    match thread {
        Some(thread) => resolve_integration_access_for_thread(&w.store, thread, integration, profile, None, w.now),
        None => resolve_integration_access_for_place(&w.store, place, integration, profile, w.now),
    }
    .expect("the store reads")
}

fn get<T: pill_record::Stored>(w: &World, key: &str) -> Option<T> {
    w.store.find::<T>(key).expect("the store reads")
}

fn ask_for(thread: &ThreadId, integration: &str, profile: Option<&IntegrationProfileId>, tier: CapabilityTier) -> Command {
    Command::HubIntegrationRequestAccess(IntegrationRequestAccess {
        thread: thread.clone(),
        integration_id: integration.into(),
        profile: profile.cloned(),
        all_profiles: profile.is_none(),
        requested_tier: tier,
        reason: "The retry library is the member's own fork.".into(),
        blocking: true,
    })
}

fn answer(request: &IntegrationRequestId, decision: IntegrationAccessDecision) -> Command {
    Command::IntegrationResolveAccessRequest(IntegrationResolveAccessRequest { request: request.clone(), decision, enable_proxy: false })
}

fn skipped(applied: &Applied) -> bool {
    matches!(applied.output, Output::Skipped { .. })
}

// ------------------------------------------------------------- profiles

fn update(profile: &IntegrationProfileId, provider: Option<&str>, fields: Option<&[(&str, &str)]>, clear: Vec<IntegrationProfileField>) -> Command {
    Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
        allow_agent_managed_nodes: None,
        profile: profile.clone(),
        name: None,
        slug: None,
        account_label: None,
        host: None,
        node: None,
        capability_tier: None,
        git: None,
        clear,
        provider: provider.map(str::to_owned),
        fields: fields.map(|pairs| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()),
        reset_unchecked: false,
    })
}

/// A3b-2 (`#11767`): a profile keeps its way in and its non-secret values,
/// checked on the server whatever a screen sent: every ASCII control
/// character (`\r` and `\n` too) refused, no schema change.
#[test]
fn a_profile_keeps_its_way_in_and_plain_non_secret_values() {
    let mut w = World::new();
    connect(&mut w, "wp-cli", None);
    let mut add = add_profile("wp-cli", "Blog", None, CapabilityTier::Standard);
    if let Command::IntegrationProfileAdd(a) = &mut add {
        a.provider = Some("site".into());
        a.fields = [("site".to_owned(), "https://blog.example.com".to_owned()), ("username".to_owned(), "bob".to_owned())].into();
    }
    let blog: IntegrationProfileId = made(&w.ok(w.member(), add));
    let row: IntegrationProfileRow = get(&w, blog.as_str()).unwrap();
    assert_eq!(row.provider.as_deref(), Some("site"));
    assert_eq!(row.fields.get("username").map(String::as_str), Some("bob"));

    for bad in ["bob\r\nX-Injected: 1", "bob\n", "bob\r", "bo\tb", "bob\u{7f}", "bob\u{0}"] {
        let mut add = add_profile("wp-cli", "Other", None, CapabilityTier::Standard);
        if let Command::IntegrationProfileAdd(a) = &mut add {
            a.fields = [("username".to_owned(), bad.to_owned())].into();
        }
        let refused = w.refused(w.member(), add);
        assert!(refused.to_string().contains("control character"), "{bad:?}: {refused}");
        let refused = w.refused(w.member(), update(&blog, None, Some(&[("username", bad)]), Vec::new()));
        assert!(refused.to_string().contains("control character"), "{bad:?}: {refused}");
    }
    let refused = w.refused(w.member(), update(&blog, Some("Not An Id"), None, Vec::new()));
    assert!(refused.to_string().contains("way in"), "{refused}");
    let refused = w.refused(w.member(), update(&blog, None, Some(&[("User-Name", "x")]), Vec::new()));
    assert!(refused.to_string().contains("input's name"), "{refused}");

    // Replaced whole, then cleared; never given and cleared at once.
    w.ok(w.member(), update(&blog, None, Some(&[("site", "https://blog.example.com"), ("username", "alice")]), Vec::new()));
    let row: IntegrationProfileRow = get(&w, blog.as_str()).unwrap();
    assert_eq!(row.fields.get("username").map(String::as_str), Some("alice"));
    assert!(skipped(&w.ok(w.member(), update(&blog, Some("site"), Some(&[("site", "https://blog.example.com"), ("username", "alice")]), Vec::new()))), "nothing changed");
    let refused = w.refused(w.member(), update(&blog, Some("site"), None, vec![IntegrationProfileField::Provider]));
    assert!(refused.to_string().contains("never both"), "{refused}");
    w.ok(w.member(), update(&blog, None, None, vec![IntegrationProfileField::Provider, IntegrationProfileField::Fields]));
    let row: IntegrationProfileRow = get(&w, blog.as_str()).unwrap();
    assert!(row.provider.is_none() && row.fields.is_empty(), "{row:?}");
}

#[test]
fn profiles_are_added_changed_and_removed_with_slugs_unique_in_their_integration() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    connect(&mut w, "aws", None);
    connect(&mut w, "cloudflare", None);

    // Not connected: no profile.
    let refused = w.refused(w.member(), add_profile("linear", "Work", None, CapabilityTier::Standard));
    assert!(refused.to_string().contains("not connected"), "{refused}");

    let orbix = profile(&mut w, "aws", "Orbix", None, CapabilityTier::Admin);
    let row: IntegrationProfileRow = get(&w, orbix.as_str()).unwrap();
    assert_eq!((row.slug.as_str(), row.integration_id.as_str(), row.capability_tier), ("orbix", "aws", CapabilityTier::Admin));
    assert_eq!(row.auth_state, ProfileAuthState::Ok);

    // The same slug in one integration is refused; in another it is not.
    let refused = w.refused(w.member(), add_profile("aws", "orbix", None, CapabilityTier::Standard));
    assert!(refused.to_string().contains("already"), "{refused}");
    profile(&mut w, "cloudflare", "Orbix", None, CapabilityTier::Standard);
    let juno = profile(&mut w, "aws", "Juno Wallet", Some(&studio), CapabilityTier::ReadOnly);
    assert_eq!(get::<IntegrationProfileRow>(&w, juno.as_str()).unwrap().slug, "juno-wallet");

    // A slug taken by another profile is refused; a rename is kept.
    let refused = w.refused(
        w.member(),
        Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
            allow_agent_managed_nodes: None,
            profile: juno.clone(),
            name: None,
            slug: Some("orbix".into()),
            account_label: None,
            host: None,
            node: None,
            capability_tier: None,
            git: None,
            clear: Vec::new(),
            provider: None,
            fields: None,
            reset_unchecked: false,
        }),
    );
    assert!(refused.to_string().contains("already"), "{refused}");
    w.ok(
        w.member(),
        Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
            allow_agent_managed_nodes: None,
            profile: juno.clone(),
            name: Some("juno".into()),
            slug: Some("juno".into()),
            account_label: Some("123456789012".into()),
            host: None,
            node: None,
            capability_tier: Some(CapabilityTier::Standard),
            git: None,
            clear: Vec::new(),
            provider: None,
            fields: None,
            reset_unchecked: false,
        }),
    );
    let row: IntegrationProfileRow = get(&w, juno.as_str()).unwrap();
    assert_eq!((row.name.as_str(), row.slug.as_str(), row.account_label.as_str()), ("juno", "juno", "123456789012"));
    assert_eq!(row.capability_tier, CapabilityTier::Standard);
    let again = w.ok(
        w.member(),
        Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
            allow_agent_managed_nodes: None,
            profile: juno.clone(),
            name: Some("juno".into()),
            slug: None,
            account_label: None,
            host: None,
            node: None,
            capability_tier: None,
            git: None,
            clear: Vec::new(),
            provider: None,
            fields: None,
            reset_unchecked: false,
        }),
    );
    assert!(skipped(&again), "nothing changed");

    // A machine that is not there is refused.
    let mut ghost = add_profile("aws", "Ghost", None, CapabilityTier::Standard);
    if let Command::IntegrationProfileAdd(add) = &mut ghost {
        add.node = Some("nod_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap());
    }
    assert!(w.refused(w.member(), ghost).to_string().contains("no machine"));

    // Git settings belong to a forge's profiles alone.
    let mut git = add_profile("aws", "Forge", None, CapabilityTier::Standard);
    if let Command::IntegrationProfileAdd(add) = &mut git {
        add.git = Some(GitProfileConfig::new(Forge::Github));
    }
    assert!(w.refused(w.member(), git).to_string().contains("not aws's"));

    // Removed, a slug is free again.
    w.ok(w.member(), Command::IntegrationProfileRemove(IntegrationProfileRemove { profile: orbix.clone() }));
    assert!(get::<IntegrationProfileRow>(&w, orbix.as_str()).is_none());
    profile(&mut w, "aws", "Orbix", None, CapabilityTier::Admin);

    // A thread changes none of it itself: its call is asked of the member
    // (MCP tool parity Wave 1), and nothing is added until he says yes.
    let p = w.project("Atlas");
    let t = w.thread(Some(&p), "Wants AWS");
    let before = w.store.all::<IntegrationProfileRow>().unwrap().len();
    let asked = w.ok(World::agent(&t), add_profile("aws", "Mine", None, CapabilityTier::Admin));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert_eq!(w.store.all::<IntegrationProfileRow>().unwrap().len(), before, "nothing added");
}

/// Open Point 8: a machine's own tool keeps a machine for each profile,
/// so Docker on two machines is two profiles, each run where it is.
#[test]
fn a_machines_own_tool_keeps_a_machine_for_each_profile() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let build = node(&mut w, "Build box", 2);
    connect(&mut w, "docker", None);
    let on_studio = profile(&mut w, "docker", "Mac Studio", Some(&studio), CapabilityTier::Admin);
    let on_build = profile(&mut w, "docker", "Build box", Some(&build), CapabilityTier::Admin);
    let home = IntegrationPlace::Home;
    w.ok(w.member(), set_access(&home, "docker", Some(CapabilityTier::Standard), &[]));

    let a = access(&w, &home, None, "docker", Some(&on_studio)).expect("Home uses Docker on the studio");
    let b = access(&w, &home, None, "docker", Some(&on_build)).expect("and on the build box");
    assert_eq!(a.node_id.as_ref(), Some(&studio));
    assert_eq!(b.node_id.as_ref(), Some(&build));
    assert_eq!((a.capability_tier, b.capability_tier), (CapabilityTier::Standard, CapabilityTier::Standard));

    // Moving one profile's machine moves only it.
    w.ok(
        w.member(),
        Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
            allow_agent_managed_nodes: None,
            profile: on_build.clone(),
            name: None,
            slug: None,
            account_label: None,
            host: None,
            node: Some(studio.clone()),
            capability_tier: None,
            git: None,
            clear: Vec::new(),
            provider: None,
            fields: None,
            reset_unchecked: false,
        }),
    );
    assert_eq!(access(&w, &home, None, "docker", Some(&on_build)).unwrap().node_id.as_ref(), Some(&studio));
    assert_eq!(access(&w, &home, None, "docker", Some(&on_studio)).unwrap().node_id.as_ref(), Some(&studio));
}

/// FFmpeg, DuckDB: no account, no profiles; the connection itself is used,
/// on its own machine.
#[test]
fn an_integration_with_no_profiles_is_used_as_a_whole() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    connect(&mut w, "ffmpeg", Some(&studio));
    let atlas = w.project("Atlas");
    let other = w.project("Other");
    w.ok(w.member(), set_access(&project_place(&atlas), "ffmpeg", Some(CapabilityTier::Standard), &[]));

    let got = access(&w, &project_place(&atlas), None, "ffmpeg", None).expect("Atlas uses FFmpeg");
    assert_eq!((got.profile, got.node_id.as_ref(), got.capability_tier), (None, Some(&studio), CapabilityTier::Standard));
    assert_eq!(got.via, IntegrationAccessVia::WholeIntegration);
    assert!(access(&w, &project_place(&other), None, "ffmpeg", None).is_none());

    // Switched off, nobody uses it.
    let connection: IntegrationConnectionId = w.store.all::<IntegrationConnectionRow>().unwrap()[0].id.clone();
    w.ok(
        w.member(),
        Command::IntegrationUpdate(IntegrationUpdate { label: None, connection, default_node: None, way: None, vault: None, enabled: Some(false), proxy_allowed: None, clear: Vec::new(), reset_unchecked: Vec::new() }),
    );
    assert!(access(&w, &project_place(&atlas), None, "ffmpeg", None).is_none());
}

#[test]
fn a_locked_vault_gives_nothing_until_it_is_unlocked_and_while_it_stays_so() {
    let mut w = World::new();
    let connection = connect(&mut w, "bitwarden", None);
    let personal = profile(&mut w, "bitwarden", "Personal", None, CapabilityTier::ReadOnly);
    let home = IntegrationPlace::Home;
    w.ok(w.member(), set_access(&home, "bitwarden", None, &[(&personal, CapabilityTier::ReadOnly)]));
    assert!(access(&w, &home, None, "bitwarden", Some(&personal)).is_some(), "no vault lock kept: open");

    let lock = |vault| Command::IntegrationUpdate(IntegrationUpdate { label: None, connection: connection.clone(), default_node: None, way: None, vault: Some(vault), enabled: None, proxy_allowed: None, clear: Vec::new(), reset_unchecked: Vec::new() });
    w.ok(w.member(), lock(VaultState::Locked));
    assert!(access(&w, &home, None, "bitwarden", Some(&personal)).is_none());
    w.ok(w.member(), lock(VaultState::Unlocked { until_ms: Some(w.now + 42 * 60_000) }));
    assert!(access(&w, &home, None, "bitwarden", Some(&personal)).is_some());
    w.pass(43 * 60_000);
    assert!(access(&w, &home, None, "bitwarden", Some(&personal)).is_none(), "it locks itself again");
}

// --------------------------------------------------------------- access

/// `AWS · Orbix` given to Orbix is invisible to Juno Wallet, and a place is
/// held lower than the profile where it says so.
#[test]
fn a_named_profile_is_seen_only_by_the_places_given_it_at_their_own_cap() {
    let mut w = World::new();
    connect(&mut w, "aws", None);
    let orbix = profile(&mut w, "aws", "Orbix", None, CapabilityTier::Admin);
    let juno = profile(&mut w, "aws", "Juno", None, CapabilityTier::Standard);
    let orbix_project = w.project("Orbix");
    let juno_wallet = w.project("Juno Wallet");
    let (cp, jp) = (project_place(&orbix_project), project_place(&juno_wallet));
    w.ok(w.member(), set_access(&cp, "aws", None, &[(&orbix, CapabilityTier::ReadOnly)]));
    w.ok(w.member(), set_access(&jp, "aws", None, &[(&juno, CapabilityTier::Standard)]));

    let got = access(&w, &cp, None, "aws", Some(&orbix)).expect("Orbix uses its own profile");
    assert_eq!((got.capability_tier, got.via), (CapabilityTier::ReadOnly, IntegrationAccessVia::NamedProfile));
    assert!(access(&w, &jp, None, "aws", Some(&orbix)).is_none(), "Orbix's profile is invisible to Juno Wallet");
    assert!(access(&w, &cp, None, "aws", Some(&juno)).is_none(), "and Juno's to Orbix");
    assert!(access(&w, &IntegrationPlace::Home, None, "aws", Some(&orbix)).is_none(), "and both to Home");

    // Juno Wallet's threads see one profile of AWS, and it is Juno.
    let (connections, profiles, policies) = (
        w.store.all::<IntegrationConnectionRow>().unwrap(),
        w.store.all::<IntegrationProfileRow>().unwrap(),
        w.store.all::<IntegrationAccessPolicy>().unwrap(),
    );
    let view = IntegrationAccessView { connections: &connections, profiles: &profiles, policies: &policies, thread_grants: &[] };
    let juno_work = jp.work(false);
    let seen: Vec<_> = visible_integration_profiles(&view, &IntegrationWork::place(&juno_work), "aws", w.now).into_iter().map(|a| a.profile.unwrap()).collect();
    assert_eq!(seen, vec![juno.clone()]);

    // Never past the profile's own tier.
    let refused = w.refused(w.member(), set_access(&jp, "aws", None, &[(&juno, CapabilityTier::Admin)]));
    assert!(refused.to_string().contains("past its own tier"), "{refused}");
    // Nor a profile of another integration, nor one named twice.
    connect(&mut w, "cloudflare", None);
    let main = profile(&mut w, "cloudflare", "main", None, CapabilityTier::Standard);
    assert!(w.refused(w.member(), set_access(&jp, "aws", None, &[(&main, CapabilityTier::ReadOnly)])).to_string().contains("no profile"));
    assert!(w.refused(w.member(), set_access(&jp, "aws", None, &[(&juno, CapabilityTier::ReadOnly), (&juno, CapabilityTier::ReadOnly)])).to_string().contains("twice"));

    // Lowering the profile lowers what every place gets of it.
    w.ok(
        w.member(),
        Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
            allow_agent_managed_nodes: None,
            profile: juno.clone(),
            name: None,
            slug: None,
            account_label: None,
            host: None,
            node: None,
            capability_tier: Some(CapabilityTier::ReadOnly),
            git: None,
            clear: Vec::new(),
            provider: None,
            fields: None,
            reset_unchecked: false,
        }),
    );
    assert_eq!(access(&w, &jp, None, "aws", Some(&juno)).unwrap().capability_tier, CapabilityTier::ReadOnly);

    // A profile signed out is used by nobody until it is signed in again.
    w.hub(Command::HubIntegrationProfileChecked(IntegrationProfileChecked::found(juno.clone(), ProfileAuthState::Expired, Some("token expired".into())))).unwrap();
    assert!(access(&w, &jp, None, "aws", Some(&juno)).is_none());
    w.hub(Command::HubIntegrationProfileChecked(IntegrationProfileChecked::found(juno.clone(), ProfileAuthState::Ok, None))).unwrap();
    assert!(access(&w, &jp, None, "aws", Some(&juno)).is_some());

    // Nothing given takes the place's access away.
    w.ok(w.member(), set_access(&jp, "aws", None, &[]));
    assert!(get::<IntegrationAccessPolicy>(&w, &integration_access_key(&jp, "aws")).is_none());
    assert!(access(&w, &jp, None, "aws", Some(&juno)).is_none());
    assert!(skipped(&w.ok(w.member(), set_access(&jp, "aws", None, &[]))), "nothing to take");

    // A profile removed leaves no grant of it behind.
    w.ok(w.member(), Command::IntegrationProfileRemove(IntegrationProfileRemove { profile: orbix.clone() }));
    assert!(get::<IntegrationAccessPolicy>(&w, &integration_access_key(&cp, "aws")).is_none(), "its only grant went with it");
}

/// The whole integration covers every profile, those added later too,
/// each held to the lower of the place's tier and its own; turning it off
/// goes back to the profiles named, none lost.
#[test]
fn the_whole_integration_covers_profiles_added_later_each_at_the_lower_tier() {
    let mut w = World::new();
    connect(&mut w, "notion", None);
    let work = profile(&mut w, "notion", "Work", None, CapabilityTier::ReadOnly);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    w.ok(w.member(), set_access(&place, "notion", Some(CapabilityTier::Standard), &[(&work, CapabilityTier::ReadOnly)]));

    let got = access(&w, &place, None, "notion", Some(&work)).unwrap();
    assert_eq!((got.capability_tier, got.via), (CapabilityTier::ReadOnly, IntegrationAccessVia::WholeIntegration));

    let personal = profile(&mut w, "notion", "Personal", None, CapabilityTier::Admin);
    let got = access(&w, &place, None, "notion", Some(&personal)).expect("a profile added later is covered");
    assert_eq!(got.capability_tier, CapabilityTier::Standard, "min(place, profile)");
    let policy: IntegrationAccessPolicy = get(&w, &integration_access_key(&place, "notion")).unwrap();
    assert!(policy.all_profiles && policy.named(&work).is_some(), "the named profile is kept while the switch is on");

    // Off: the named profiles alone.
    w.ok(w.member(), set_access(&place, "notion", None, &[(&work, CapabilityTier::ReadOnly)]));
    assert!(access(&w, &place, None, "notion", Some(&personal)).is_none());
    assert_eq!(access(&w, &place, None, "notion", Some(&work)).unwrap().via, IntegrationAccessVia::NamedProfile);
}

// ------------------------------------------------- rows that do not read

/// What a place, and a thread of it, may use of an integration is told past
/// another integration's policy that does not read; a place's, past an Allow
/// once grant that does not either, which gives a place nothing. A policy of
/// the integration's own that does not read is an error for each.
#[test]
fn an_integrations_access_is_told_past_rows_that_have_no_say_in_it() {
    use CapabilityTier::ReadOnly;
    let dir = folder("access-past");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let studio = node(&mut w, "Mac Studio", 1);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let (thread, sibling) = (w.thread(Some(&atlas), "Fix the retries"), w.thread(Some(&atlas), "Another task"));
    let mut profiles = Vec::new();
    for integration in ["github", "notion"] {
        connect(&mut w, integration, Some(&studio));
        profiles.push(profile(&mut w, integration, "Work", None, CapabilityTier::Standard));
        w.ok(w.member(), set_access(&place, integration, Some(ReadOnly), &[]));
    }
    let work = profiles.remove(0);
    // Allow once, of the same integration, to another thread.
    let request: IntegrationRequestId = made(&w.hub(ask_for(&sibling, "github", Some(&work), CapabilityTier::Standard)).unwrap());
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::AllowOnce));

    let on = EffectiveRuntime::Node { node: studio };
    // The place's, the place's at a runtime, the thread's, and the level the
    // thread was given: none where the store does not read.
    let told = || {
        let level = |access: Result<Option<EffectiveIntegrationAccess>, _>| access.ok().map(|access| access.map(|access| access.capability_tier));
        [
            level(resolve_integration_access_for_place(&w.store, &place, "github", Some(&work), w.now)),
            level(resolve_integration_access_for_place_at(&w.store, &place, "github", Some(&work), &on, w.now)),
            level(resolve_integration_access_for_thread(&w.store, &thread, "github", Some(&work), Some(&on), w.now)),
            integration_given_level_for_thread(&w.store, &thread, "github", Some(&work), Some(&on), w.now).ok(),
        ]
    };
    let all = [Some(Some(ReadOnly)); 4];
    assert_eq!(told(), all, "the premise");

    let raw = rusqlite::Connection::open(&path).unwrap();
    let spoil = |table: &str, integration: &str| {
        let sql = format!("UPDATE {table} SET body = '~' || body WHERE integration_id = ?1 AND gone = 0");
        assert_eq!(raw.execute(&sql, [integration]).unwrap(), 1, "{integration}'s {table}");
    };
    spoil("r_integration_access", "notion");
    assert!(w.store.all::<IntegrationAccessPolicy>().is_err(), "the premise: another's does not read");
    assert_eq!(told(), all, "past another integration's policy");

    spoil("r_integration_thread_grant", "github");
    assert!(w.store.all::<IntegrationThreadGrant>().is_err(), "the premise: a grant does not read");
    assert_eq!(told(), all, "past another thread's grant");

    spoil("r_integration_access", "github");
    assert_eq!(told(), [None; 4], "its own policy");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a thread may use of an integration by an Allow once is told past its
/// own Allow once of another that does not read; where the one of the
/// integration's own does not, it is an error for the thread alone, never for
/// its place.
#[test]
fn a_threads_access_is_told_past_its_grant_of_another_integration() {
    use CapabilityTier::{ReadOnly, Standard};
    let dir = folder("access-past-grant");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let studio = node(&mut w, "Mac Studio", 1);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let thread = w.thread(Some(&atlas), "Fix the retries");
    let mut profiles = Vec::new();
    for integration in ["github", "notion"] {
        connect(&mut w, integration, Some(&studio));
        profiles.push(profile(&mut w, integration, "Work", None, Standard));
        w.ok(w.member(), set_access(&place, integration, Some(ReadOnly), &[]));
        let request: IntegrationRequestId = made(&w.hub(ask_for(&thread, integration, profiles.last(), Standard)).unwrap());
        w.ok(w.member(), answer(&request, IntegrationAccessDecision::AllowOnce));
    }
    let on = EffectiveRuntime::Node { node: studio };
    // The thread's, the level it was given, and the place's.
    let told = |integration: &str, work: &IntegrationProfileId| {
        let level = |access: Result<Option<EffectiveIntegrationAccess>, _>| access.ok().map(|access| access.map(|access| access.capability_tier));
        [
            level(resolve_integration_access_for_thread(&w.store, &thread, integration, Some(work), Some(&on), w.now)),
            integration_given_level_for_thread(&w.store, &thread, integration, Some(work), Some(&on), w.now).ok(),
            level(resolve_integration_access_for_place(&w.store, &place, integration, Some(work), w.now)),
        ]
    };
    let all = [Some(Some(Standard)), Some(Some(Standard)), Some(Some(ReadOnly))];
    assert_eq!([told("github", &profiles[0]), told("notion", &profiles[1])], [all; 2], "the premise: the thread is given more than its place");

    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("UPDATE r_integration_thread_grant SET body = '~' || body WHERE integration_id = 'notion' AND gone = 0", []).unwrap(), 1);
    assert!(w.store.integration_grants_of(&thread).is_err(), "the premise: one of the thread's grants does not read");
    assert_eq!(told("github", &profiles[0]), all, "past its grant of another integration");
    assert_eq!(told("notion", &profiles[1]), [None, None, all[2]], "its own grant");
    let _ = std::fs::remove_dir_all(&dir);
}

// ----------------------------------------------------------- Allow once

/// Open Point 1: Allow once is the asking thread's alone, never the
/// project's; it ends after 24 hours, or when the thread is archived.
#[test]
fn allow_once_is_the_asking_threads_alone_and_ends_with_it_or_after_a_day() {
    let mut w = World::new();
    connect(&mut w, "github", None);
    let personal = profile(&mut w, "github", "Personal", None, CapabilityTier::Standard);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let asking = w.thread(Some(&atlas), "Fix the failed-payment retries");
    let sibling = w.thread(Some(&atlas), "Another task");

    let request: IntegrationRequestId = made(&w.hub(ask_for(&asking, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap());
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::AllowOnce));
    let row: IntegrationAccessRequestRow = get(&w, request.as_str()).unwrap();
    assert_eq!((row.state, row.decision), (IntegrationRequestState::Answered, Some(IntegrationAccessDecision::AllowOnce)));
    assert_eq!(row.answered_by.as_ref(), Some(&w.owner));
    let grant = row.grant.clone().expect("the grant it made");

    let got = access(&w, &place, Some(&asking), "github", Some(&personal)).expect("the asking thread uses it");
    assert_eq!((got.capability_tier, got.via), (CapabilityTier::ReadOnly, IntegrationAccessVia::AllowOnce { grant: grant.clone() }));
    assert!(access(&w, &place, Some(&sibling), "github", Some(&personal)).is_none(), "a sibling thread does not");
    assert!(access(&w, &place, None, "github", Some(&personal)).is_none(), "nor the project");
    assert!(w.store.all::<IntegrationAccessPolicy>().unwrap().is_empty(), "no place's access changed");
    // Read by its thread's index: its own, and no other thread's.
    let own: Vec<IntegrationGrantId> = w.store.integration_grants_of(&asking).unwrap().into_iter().map(|g| g.id).collect();
    assert_eq!(own, vec![grant.clone()]);
    assert!(w.store.integration_grants_of(&sibling).unwrap().is_empty());

    // A day on, it is over, and the hub's sweep takes it away.
    w.pass(DAY - 1);
    assert!(access(&w, &place, Some(&asking), "github", Some(&personal)).is_some());
    assert!(skipped(&w.hub(Command::HubIntegrationGrantsExpire(IntegrationGrantsExpire {})).unwrap()));
    w.pass(1);
    assert!(access(&w, &place, Some(&asking), "github", Some(&personal)).is_none());
    let swept = w.hub(Command::HubIntegrationGrantsExpire(IntegrationGrantsExpire {})).unwrap();
    assert_eq!(events_of(&swept.events, EventKind::IntegrationOnceEnded)[0].detail["why"], "expired");
    assert!(get::<IntegrationThreadGrant>(&w, grant.as_str()).is_none());

    // Archived, the thread's grant ends at once.
    let request: IntegrationRequestId = made(&w.hub(ask_for(&asking, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap());
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::AllowOnce));
    assert!(access(&w, &place, Some(&asking), "github", Some(&personal)).is_some());
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: asking.clone() }));
    assert!(access(&w, &place, Some(&asking), "github", Some(&personal)).is_none());
    let swept = w.hub(Command::HubIntegrationGrantsExpire(IntegrationGrantsExpire {})).unwrap();
    assert_eq!(events_of(&swept.events, EventKind::IntegrationOnceEnded)[0].detail["why"], "thread_ended");
    assert!(w.store.all::<IntegrationThreadGrant>().unwrap().is_empty());

    // The member may end one at once too.
    let request: IntegrationRequestId = made(&w.hub(ask_for(&sibling, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap());
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::AllowOnce));
    let grant = get::<IntegrationAccessRequestRow>(&w, request.as_str()).unwrap().grant.unwrap();
    w.ok(w.member(), Command::IntegrationRevokeOnce(IntegrationRevokeOnce { grant }));
    assert!(access(&w, &place, Some(&sibling), "github", Some(&personal)).is_none());
}

// ------------------------------------------------------- access requests

#[test]
fn a_request_is_held_to_the_profiles_tier_and_granting_it_gives_the_whole_project() {
    let mut w = World::new();
    connect(&mut w, "github", None);
    let work = profile(&mut w, "github", "Work", None, CapabilityTier::Admin);
    let personal = profile(&mut w, "github", "Personal", None, CapabilityTier::Standard);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let asking = w.thread(Some(&atlas), "Fix the failed-payment retries");
    let sibling = w.thread(Some(&atlas), "Another task");

    // Asked past the profile's own: held to it, and what was asked kept.
    let applied = w.hub(ask_for(&asking, "github", Some(&personal), CapabilityTier::Admin)).unwrap();
    let request: IntegrationRequestId = made(&applied);
    let row: IntegrationAccessRequestRow = get(&w, request.as_str()).unwrap();
    assert_eq!((row.requested_tier, row.asked_tier), (CapabilityTier::Standard, CapabilityTier::Admin));
    assert_eq!(row.place, place, "the thread's own project, never one it names");
    assert_eq!((row.state, row.blocking, row.all_profiles), (IntegrationRequestState::Open, true, false));
    assert_eq!(events_of(&applied.events, EventKind::IntegrationAccessRequested).len(), 1);

    // The same asked again while open: nothing new.
    assert!(skipped(&w.hub(ask_for(&asking, "github", Some(&personal), CapabilityTier::Standard)).unwrap()));

    // Only the member (or the owner's own assistant thread) answers; a
    // thread neither asks through the hub's command nor answers.
    assert!(matches!(w.refused(World::agent(&asking), answer(&request, IntegrationAccessDecision::GrantToProject)), Rejected::NotAllowed { .. }));
    assert!(matches!(w.refused(World::agent(&asking), ask_for(&asking, "github", Some(&work), CapabilityTier::ReadOnly)), Rejected::HubOnly { .. }));

    let granted = w.ok(w.member(), answer(&request, IntegrationAccessDecision::GrantToProject));
    assert_eq!(events_of(&granted.events, EventKind::IntegrationAccessSet).len(), 1, "one step: the policy and the answer");
    assert_eq!(events_of(&granted.events, EventKind::IntegrationAccessResolved).len(), 1);
    let policy: IntegrationAccessPolicy = get(&w, &integration_access_key(&place, "github")).unwrap();
    assert_eq!(policy.named(&personal).map(|g| g.max_capability_tier), Some(CapabilityTier::Standard));
    assert!(!policy.all_profiles);
    assert!(access(&w, &place, Some(&sibling), "github", Some(&personal)).is_some(), "every thread of the project");
    assert!(access(&w, &place, Some(&sibling), "github", Some(&work)).is_none(), "and that profile alone");

    // Answered once is answered.
    assert!(w.refused(w.member(), answer(&request, IntegrationAccessDecision::Deny)).to_string().contains("answered already"));
    // Asked again once given: nothing to ask.
    assert!(skipped(&w.hub(ask_for(&sibling, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap()));

    // Denied: nothing changes.
    let denied: IntegrationRequestId = made(&w.hub(ask_for(&asking, "github", Some(&work), CapabilityTier::ReadOnly)).unwrap());
    w.ok(w.member(), answer(&denied, IntegrationAccessDecision::Deny));
    assert!(access(&w, &place, Some(&asking), "github", Some(&work)).is_none());
    assert_eq!(get::<IntegrationAccessRequestRow>(&w, denied.as_str()).unwrap().decision, Some(IntegrationAccessDecision::Deny));

    // The whole integration, granted, covers every profile at the tier asked.
    let whole: IntegrationRequestId = made(&w.hub(ask_for(&asking, "github", None, CapabilityTier::ReadOnly)).unwrap());
    let row: IntegrationAccessRequestRow = get(&w, whole.as_str()).unwrap();
    assert!(row.all_profiles && row.profile.is_none());
    w.ok(w.member(), answer(&whole, IntegrationAccessDecision::GrantToProject));
    let policy: IntegrationAccessPolicy = get(&w, &integration_access_key(&place, "github")).unwrap();
    assert!(policy.all_profiles && policy.max_capability_tier == CapabilityTier::ReadOnly);
    assert!(policy.named(&personal).is_some(), "the profile named before is kept");
    assert_eq!(access(&w, &place, Some(&asking), "github", Some(&work)).unwrap().capability_tier, CapabilityTier::ReadOnly);
    let kept = access(&w, &place, Some(&asking), "github", Some(&personal)).unwrap();
    assert_eq!((kept.capability_tier, kept.via), (CapabilityTier::Standard, IntegrationAccessVia::NamedProfile), "a grant never lowers what the place had");

    // Refused: both forms at once, an integration not connected, a profile
    // of another, and an archived thread.
    let mut both = ask_for(&asking, "github", Some(&work), CapabilityTier::ReadOnly);
    if let Command::HubIntegrationRequestAccess(a) = &mut both {
        a.all_profiles = true;
    }
    assert!(w.hub(both).unwrap_err().to_string().contains("not both"));
    assert!(w.hub(ask_for(&asking, "linear", None, CapabilityTier::ReadOnly)).unwrap_err().to_string().contains("not connected"));
    connect(&mut w, "gitlab", None);
    assert!(w.hub(ask_for(&asking, "gitlab", Some(&work), CapabilityTier::ReadOnly)).unwrap_err().to_string().contains("no profile"));
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: sibling.clone() }));
    assert!(w.hub(ask_for(&sibling, "gitlab", None, CapabilityTier::ReadOnly)).unwrap_err().to_string().contains("archived"));
}

/// Outside any project the request is Personal & Home's.
#[test]
fn a_request_from_outside_projects_is_for_home() {
    let mut w = World::new();
    connect(&mut w, "whoop", None);
    let me = profile(&mut w, "whoop", "Me", None, CapabilityTier::ReadOnly);
    let thread = w.thread(None, "Morning brief");
    let request: IntegrationRequestId = made(&w.hub(ask_for(&thread, "whoop", Some(&me), CapabilityTier::ReadOnly)).unwrap());
    assert_eq!(get::<IntegrationAccessRequestRow>(&w, request.as_str()).unwrap().place, IntegrationPlace::Home);
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::GrantToProject));
    assert!(access(&w, &IntegrationPlace::Home, None, "whoop", Some(&me)).is_some());
}

#[test]
fn disconnecting_takes_its_profiles_access_and_grants_and_answers_its_requests_no() {
    let mut w = World::new();
    let connection = connect(&mut w, "github", None);
    let work = profile(&mut w, "github", "Work", None, CapabilityTier::Standard);
    let personal = profile(&mut w, "github", "Personal", None, CapabilityTier::Standard);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let t = w.thread(Some(&atlas), "Task");
    w.ok(w.member(), set_access(&place, "github", None, &[(&work, CapabilityTier::Standard)]));
    let once: IntegrationRequestId = made(&w.hub(ask_for(&t, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap());
    w.ok(w.member(), answer(&once, IntegrationAccessDecision::AllowOnce));
    let open: IntegrationRequestId = made(&w.hub(ask_for(&t, "github", None, CapabilityTier::ReadOnly)).unwrap());

    let applied = w.ok(w.member(), Command::IntegrationDisconnect(IntegrationDisconnect { connection }));
    let detail = &events_of(&applied.events, EventKind::IntegrationDisconnected)[0].detail;
    assert_eq!((detail["profiles"].as_u64(), detail["policies"].as_u64(), detail["grants"].as_u64()), (Some(2), Some(1), Some(1)));
    assert!(w.store.all::<IntegrationConnectionRow>().unwrap().is_empty());
    assert!(w.store.all::<IntegrationProfileRow>().unwrap().is_empty());
    assert!(w.store.all::<IntegrationAccessPolicy>().unwrap().is_empty());
    assert!(w.store.all::<IntegrationThreadGrant>().unwrap().is_empty());
    let open = get::<IntegrationAccessRequestRow>(&w, open.as_str()).unwrap();
    assert_eq!((open.state, open.decision), (IntegrationRequestState::Answered, Some(IntegrationAccessDecision::Deny)));
    // Connected again, it starts empty.
    connect(&mut w, "github", None);
    assert!(access(&w, &place, Some(&t), "github", Some(&work)).is_none());
}

// ------------------------------------------------------------ Git move

fn git_account(forge: Forge, login: &str, sign_in: GitSignIn) -> Command {
    Command::GitAccountAdd(GitAccountAdd { id: None, forge, host: String::new(), base_url: None, login: login.into(), sign_in, token: None })
}

fn moved_id(account: &GitAccountId) -> IntegrationProfileId {
    format!("ipf_{}", account.as_str().split_once('_').unwrap().1).parse().unwrap()
}

/// Every row of the integrations' tables, as JSON, in key order.
fn integration_rows(w: &World) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    rows.extend(w.store.all::<IntegrationConnectionRow>().unwrap().iter().map(|r| serde_json::to_string(r).unwrap()));
    rows.extend(w.store.all::<IntegrationProfileRow>().unwrap().iter().map(|r| serde_json::to_string(r).unwrap()));
    rows.extend(w.store.all::<IntegrationAccessPolicy>().unwrap().iter().map(|r| serde_json::to_string(r).unwrap()));
    rows.sort();
    rows
}

fn reach_only(projects: &[&ProjectId], home: bool) -> Reach {
    Reach {
        projects: ProjectReach::Only { projects: projects.iter().map(|p| (*p).clone()).collect() },
        threads: if home { ThreadReach::AllOutside } else { ThreadReach::None },
        lines: Vec::new(),
        except: Vec::new(),
    }
}

fn set_reach(account: &GitAccountId, reach: Reach) -> Command {
    Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::GitAccount { git_account: account.clone() }, reach: Some(reach), force: false })
}

fn checked(account: &GitAccountId, state: GitAccountState, reason: Option<&str>) -> Command {
    Command::HubGitAccountChecked(GitAccountChecked { git_account: account.clone(), state, reason: reason.map(str::to_owned) })
}

/// The places a profile is given in, by name, with whether the move gave it.
fn given(w: &World, integration: &str, profile: &IntegrationProfileId) -> Vec<(IntegrationPlace, bool)> {
    let mut places: Vec<(IntegrationPlace, bool)> = w
        .store
        .all::<IntegrationAccessPolicy>()
        .unwrap()
        .into_iter()
        .filter(|p| p.integration_id == integration)
        .filter_map(|p| p.named(profile).map(|g| (p.place.clone(), g.from_git_account.is_some())))
        .collect();
    places.sort();
    places
}

/// A Git account moves as it is added, losing nothing: its forge's
/// connection, a profile with an id made from the account's, all it held,
/// and a grant in every place it reaches. The hub's run at its start then
/// finds nothing to do, and changes nothing.
#[test]
fn git_accounts_move_as_they_are_added_losing_nothing_and_a_run_changes_nothing() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let atlas = w.project("Atlas");
    let juno = w.project("Juno Wallet");
    let orbix = w.project("Orbix");
    let hub_account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "sam-okafor", GitSignIn::Cli { node: studio.clone(), program: String::new() })));
    let lab_account: GitAccountId = made(&w.ok(
        w.member(),
        git_account(Forge::Gitlab, "okafor-gl", GitSignIn::App { secret_ref: "git:okafor-gl@gitlab.com".into(), how: GitAuth::Oauth }),
    ));
    // M5: a Git account not checked yet is used by nobody.
    let github_id = moved_id(&hub_account);
    assert_eq!(get::<IntegrationProfileRow>(&w, github_id.as_str()).expect("moved as it was added").auth_state, ProfileAuthState::Unchecked);
    assert!(access(&w, &project_place(&atlas), None, "github", Some(&github_id)).is_none(), "unchecked: nobody uses it");
    w.hub(checked(&hub_account, GitAccountState::Ok, None)).unwrap();
    // GitLab reaches Juno Wallet and Atlas alone, and Atlas binds a
    // repository to it; then it is found failing.
    w.ok(w.member(), set_reach(&lab_account, reach_only(&[&juno, &atlas], false)));
    w.ok(
        w.member(),
        Command::ProjectSetRepos(ProjectSetRepos { project: atlas.clone(), repos: vec![RepoLink { repo: "okafor/retry-kit".into(), git_account: Some(lab_account.clone()), profile: None, no_ai_attribution: false }] }),
    );
    w.hub(checked(&lab_account, GitAccountState::Failing, Some("token revoked"))).unwrap();

    // Two connections, each of its forge's built-in tier.
    let mut connections: Vec<(String, IntegrationTier, Option<NodeId>)> =
        w.store.all::<IntegrationConnectionRow>().unwrap().into_iter().map(|c| (c.integration_id, c.tier, c.default_node_id)).collect();
    connections.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        connections,
        [("github".into(), IntegrationTier::OpenSourceCli, Some(studio.clone())), ("gitlab".into(), IntegrationTier::OpenSourceCli, None)]
    );

    // GitHub: on the studio, where its CLI is signed in; everything kept.
    let github: IntegrationProfileRow = get(&w, github_id.as_str()).expect("an id made from the account's");
    let account: GitAccount = get(&w, hub_account.as_str()).unwrap();
    assert_eq!((github.integration_id.as_str(), github.slug.as_str(), github.account_label.as_str()), ("github", "sam-okafor", "sam-okafor"));
    assert_eq!((github.host.as_deref(), github.node_id.as_ref()), (Some("github.com"), Some(&studio)));
    assert_eq!((github.capability_tier, github.auth_state), (CapabilityTier::Standard, ProfileAuthState::Ok));
    let git = github.git_config.clone().unwrap();
    assert_eq!((git.forge, git.clone_mode, git.prs_enabled), (Forge::Github, GitCloneMode::Https, true));
    assert_eq!(git.sign_in.as_ref(), Some(&account.sign_in));
    assert_eq!(git.legacy_git_account.as_ref(), Some(&hub_account));
    assert_eq!(git.legacy_reach.as_ref(), Some(&account.reach));

    // GitLab: no machine (an app sign-in), its failing state, and its reach
    // as the Git screen set it since.
    let gitlab: IntegrationProfileRow = get(&w, moved_id(&lab_account).as_str()).unwrap();
    assert_eq!((gitlab.node_id.as_ref(), gitlab.auth_state, gitlab.auth_reason.as_deref()), (None, ProfileAuthState::Expired, Some("token revoked")));
    assert_eq!(
        gitlab.git_config.as_ref().unwrap().sign_in,
        Some(GitSignIn::App { secret_ref: "git:okafor-gl@gitlab.com".into(), how: GitAuth::Oauth })
    );
    let lab: GitAccount = get(&w, lab_account.as_str()).unwrap();
    assert_eq!(gitlab.git_config.as_ref().unwrap().legacy_reach.as_ref(), Some(&lab.reach), "as the Git screen set it since");

    // Places: GitHub reached everywhere, so every project and Home; GitLab
    // Juno Wallet and Atlas, never Orbix or Home (taken away as its reach
    // narrowed). Every one the move's.
    let mut every = vec![(project_place(&atlas), true), (project_place(&juno), true), (project_place(&orbix), true), (IntegrationPlace::Home, true)];
    every.sort();
    assert_eq!(given(&w, "github", &github.id), every);
    let mut two = vec![(project_place(&atlas), true), (project_place(&juno), true)];
    two.sort();
    assert_eq!(given(&w, "gitlab", &gitlab.id), two);
    assert!(access(&w, &project_place(&orbix), None, "github", Some(&github.id)).is_some());
    assert!(access(&w, &project_place(&atlas), None, "gitlab", Some(&gitlab.id)).is_none(), "signed out until checked again");
    // The accounts are where they were: nothing is taken from them.
    assert_eq!(w.store.all::<GitAccount>().unwrap().len(), 2);

    // The hub's run as it starts: nothing to move, nothing changes.
    let before = integration_rows(&w);
    assert!(skipped(&w.hub(Command::HubIntegrationMigrateGit(IntegrationMigrateGit {})).unwrap()));
    assert_eq!(integration_rows(&w), before);

    // A moved profile the member removed is not brought back.
    w.ok(w.member(), Command::IntegrationProfileRemove(IntegrationProfileRemove { profile: github.id.clone() }));
    assert!(skipped(&w.hub(Command::HubIntegrationMigrateGit(IntegrationMigrateGit {})).unwrap()));
    assert!(get::<IntegrationProfileRow>(&w, github.id.as_str()).is_none());

    // Changed or checked on the Git screen, a moved account's profile follows.
    w.hub(checked(&lab_account, GitAccountState::Ok, None)).unwrap();
    w.ok(
        w.member(),
        Command::GitAccountUpdate(GitAccountUpdate { git_account: lab_account.clone(), login: Some("okafor-lab".into()), sign_in: None, token: None }),
    );
    let gitlab: IntegrationProfileRow = get(&w, gitlab.id.as_str()).unwrap();
    assert_eq!((gitlab.account_label.as_str(), gitlab.auth_state), ("okafor-lab", ProfileAuthState::Unchecked), "changed, it is checked again");
    w.hub(checked(&lab_account, GitAccountState::Ok, None)).unwrap();
    assert!(access(&w, &project_place(&atlas), None, "gitlab", Some(&gitlab.id)).is_some());

    // Removed there, it takes its profile and every grant of it.
    w.ok(w.member(), Command::ProjectSetRepos(ProjectSetRepos { project: atlas.clone(), repos: Vec::new() }));
    w.ok(w.member(), Command::GitAccountRemove(OnGitAccount { git_account: lab_account.clone() }));
    assert!(get::<IntegrationProfileRow>(&w, gitlab.id.as_str()).is_none());
    assert!(w.store.all::<IntegrationAccessPolicy>().unwrap().iter().all(|p| p.integration_id != "gitlab"));

    // Only the hub runs the move.
    assert!(matches!(w.refused(w.member(), Command::HubIntegrationMigrateGit(IntegrationMigrateGit {})), Rejected::HubOnly { .. }));
}

/// P2-2: while both screens stand, the Git screen's reach and a project's
/// repositories move the grants the move gave, and only those: one the
/// member set is the member's, and a place the member took it from is
/// never given it back.
#[test]
fn the_git_screens_reach_and_repositories_keep_the_moves_grants_in_step() {
    let mut w = World::new();
    let atlas = w.project("Atlas");
    let juno = w.project("Juno Wallet");
    let orbix = w.project("Orbix");
    let account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "sam", GitSignIn::App { secret_ref: "git:sam".into(), how: GitAuth::Token })));
    let profile = moved_id(&account);
    // The member gives Orbix the profile themselves.
    w.ok(w.member(), set_access(&project_place(&orbix), "github", None, &[(&profile, CapabilityTier::ReadOnly)]));
    assert!(given(&w, "github", &profile).contains(&(project_place(&orbix), false)), "the member's own");

    // Narrowed to Juno Wallet: the move's grants elsewhere go, the member's stays.
    w.ok(w.member(), set_reach(&account, reach_only(&[&juno], false)));
    let mut now = vec![(project_place(&orbix), false), (project_place(&juno), true)];
    now.sort();
    assert_eq!(given(&w, "github", &profile), now);
    assert_eq!(
        get::<IntegrationProfileRow>(&w, profile.as_str()).unwrap().git_config.unwrap().legacy_reach,
        Some(get::<GitAccount>(&w, account.as_str()).unwrap().reach),
        "its kept reach follows"
    );

    // Listed by name, a project is given it; Home again with threads outside projects.
    w.ok(w.member(), set_reach(&account, reach_only(&[&juno, &atlas], true)));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)));
    assert!(given(&w, "github", &profile).contains(&(IntegrationPlace::Home, true)));

    // The member takes it from Atlas: the Git screen never gives it back there.
    w.ok(w.member(), set_access(&project_place(&atlas), "github", None, &[]));
    let declined = get::<IntegrationProfileRow>(&w, profile.as_str()).unwrap().git_config.unwrap().declined_places;
    assert_eq!(declined, vec![project_place(&atlas)]);
    w.ok(w.member(), set_reach(&account, reach_only(&[&atlas], false)));
    w.ok(w.member(), set_reach(&account, reach_only(&[&juno, &atlas], true)));
    assert!(!given(&w, "github", &profile).iter().any(|(p, _)| p == &project_place(&atlas)), "declined stays declined");

    // A repository bound in a project names it: it is given the account.
    let docs = w.project("Docs");
    w.ok(w.member(), set_reach(&account, Reach::everywhere()));
    w.ok(
        w.member(),
        Command::ProjectSetRepos(ProjectSetRepos { project: docs.clone(), repos: vec![RepoLink { repo: "sam/docs".into(), git_account: Some(account.clone()), profile: None, no_ai_attribution: false }] }),
    );
    assert!(given(&w, "github", &profile).contains(&(project_place(&docs), true)));
}

/// P2-3: a project made after the move is given no moved Git account, even
/// one the Git screen lets everywhere: it asks (`integration_request_access`)
/// or the member gives it in Settings (default deny).
#[test]
fn a_project_made_after_the_move_is_given_no_moved_account() {
    let mut w = World::new();
    let atlas = w.project("Atlas");
    let account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "sam", GitSignIn::App { secret_ref: "git:sam".into(), how: GitAuth::Token })));
    w.hub(checked(&account, GitAccountState::Ok, None)).unwrap();
    let profile = moved_id(&account);
    assert!(access(&w, &project_place(&atlas), None, "github", Some(&profile)).is_some(), "there at the move: given");

    let later = w.project("Later");
    assert!(get::<GitAccount>(&w, account.as_str()).unwrap().reach.is_everywhere(), "the Git screen still lets it everywhere");
    assert!(skipped(&w.hub(Command::HubIntegrationMigrateGit(IntegrationMigrateGit {})).unwrap()), "the hub's run gives it nothing");
    w.ok(w.member(), set_reach(&account, Reach::everywhere()));
    assert!(access(&w, &project_place(&later), None, "github", Some(&profile)).is_none(), "default deny");
    let t = w.thread(Some(&later), "Needs GitHub");
    assert!(access(&w, &project_place(&later), Some(&t), "github", Some(&profile)).is_none());
    // It asks, and the member's yes gives it.
    let request: IntegrationRequestId = made(&w.hub(ask_for(&t, "github", Some(&profile), CapabilityTier::Standard)).unwrap());
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::GrantToProject));
    assert!(access(&w, &project_place(&later), Some(&t), "github", Some(&profile)).is_some());
}

/// M6: what the member changes on a moved profile is theirs; the Git
/// screen's changes still reach the rest.
#[test]
fn the_git_screen_never_overwrites_what_the_member_changed_on_a_moved_profile() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let build = node(&mut w, "Build box", 2);
    let account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "sam", GitSignIn::Cli { node: studio.clone(), program: String::new() })));
    let profile = moved_id(&account);
    w.ok(
        w.member(),
        Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
            allow_agent_managed_nodes: None,
            profile: profile.clone(),
            name: Some("Work".into()),
            slug: None,
            account_label: Some("sam (work)".into()),
            host: None,
            node: None,
            capability_tier: None,
            git: None,
            clear: Vec::new(),
            provider: None,
            fields: None,
            reset_unchecked: false,
        }),
    );
    w.ok(
        w.member(),
        Command::GitAccountUpdate(GitAccountUpdate {
            git_account: account.clone(),
            login: Some("sam-okafor".into()),
            sign_in: Some(GitSignIn::Cli { node: build.clone(), program: String::new() }),
            token: None,
        }),
    );
    let row: IntegrationProfileRow = get(&w, profile.as_str()).unwrap();
    assert_eq!((row.name.as_str(), row.account_label.as_str()), ("Work", "sam (work)"), "the member's");
    assert_eq!(row.kept_by_member, vec![IntegrationProfileField::AccountLabel]);
    assert_eq!(row.node_id.as_ref(), Some(&build), "the rest follows the Git screen");
    assert_eq!(row.git_config.unwrap().sign_in, Some(GitSignIn::Cli { node: build.clone(), program: "gh".into() }));
}

#[test]
fn two_accounts_with_one_login_on_two_hosts_take_two_slugs() {
    let mut w = World::new();
    let first: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "sam", GitSignIn::App { secret_ref: "git:a".into(), how: GitAuth::Token })));
    let mut enterprise = git_account(Forge::Github, "sam", GitSignIn::App { secret_ref: "git:b".into(), how: GitAuth::Token });
    if let Command::GitAccountAdd(add) = &mut enterprise {
        add.host = "github.example.com".into();
    }
    let second: GitAccountId = made(&w.ok(w.member(), enterprise));
    w.hub(Command::HubIntegrationMigrateGit(IntegrationMigrateGit {})).unwrap();
    let a: IntegrationProfileRow = get(&w, moved_id(&first).as_str()).unwrap();
    let b: IntegrationProfileRow = get(&w, moved_id(&second).as_str()).unwrap();
    let mut slugs = [a.slug.clone(), b.slug.clone()];
    slugs.sort();
    assert_eq!(slugs, ["sam".to_owned(), "sam-2".to_owned()]);
    assert_eq!(b.host.as_deref(), Some("github.example.com"));
}

// ---------------------------------------------- an older record, replayed

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-integrations-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Takes a record this build wrote back to schema 8, as the build before
/// integrations' profiles left it: their tables dropped (this build moved
/// the Git account as it was added; that build never did) with the events
/// of their rows.
fn back_to_8(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    for table in ["r_integration_connection", "r_integration_profile", "r_integration_access", "r_integration_thread_grant", "r_integration_access_request"] {
        conn.execute_batch(&format!("DROP TABLE {table}")).unwrap();
        conn.execute("DELETE FROM events WHERE row_kind = ?1", [table.trim_start_matches("r_")]).unwrap();
    }
    conn.pragma_update(None, "user_version", 8).unwrap();
}

/// A schema 8 record whose Git account is in an older shape (a `token`
/// sign-in, no reach and no state kept) opens at schema 9, and the move
/// reads it as it was: the record as it has always been read, nothing lost.
#[test]
fn a_schema_8_record_with_an_older_git_account_opens_and_moves_whole() {
    let dir = folder("legacy-git");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let atlas = w.project("Atlas");
    let account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Gitlab, "okafor-gl", GitSignIn::App { secret_ref: "git:okafor-gl".into(), how: GitAuth::Token })));
    w.ok(w.member(), Command::ProjectSetRepos(ProjectSetRepos { project: atlas.clone(), repos: vec![RepoLink { repo: "okafor/retry-kit".into(), git_account: Some(account.clone()), profile: None, no_ai_attribution: false }] }));
    let now = w.now;
    drop(w);

    back_to_8(&path);
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let body: String = conn.query_row("SELECT body FROM r_git_account WHERE id = ?1", [account.as_str()], |row| row.get(0)).unwrap();
        let mut old: serde_json::Value = serde_json::from_str(&body).unwrap();
        let obj = old.as_object_mut().unwrap();
        obj.remove("reach");
        obj.remove("state");
        obj.insert("sign_in".into(), serde_json::json!({ "kind": "token", "secret_ref": "git:okafor-gl" }));
        conn.execute("UPDATE r_git_account SET body = ?1 WHERE id = ?2", rusqlite::params![old.to_string(), account.as_str()]).unwrap();
    }

    let mut store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), pill_record::CURRENT_SCHEMA_VERSION);
    let read: GitAccount = store.find(account.as_str()).unwrap().expect("the older account reads");
    assert_eq!(read.reach, Reach::everywhere(), "no reach kept: everywhere");
    let migrate = Envelope::new("c-migrate", Actor::Hub, Command::HubIntegrationMigrateGit(IntegrationMigrateGit {}));
    store.apply(&migrate, now).unwrap();
    let profile: IntegrationProfileRow = store.find(moved_id(&account).as_str()).unwrap().expect("moved");
    let git = profile.git_config.clone().unwrap();
    assert_eq!(git.sign_in, Some(GitSignIn::App { secret_ref: "git:okafor-gl".into(), how: GitAuth::Token }));
    assert_eq!(git.legacy_reach, Some(Reach::everywhere()));
    let policy: IntegrationAccessPolicy = store.find(&integration_access_key(&project_place(&atlas), "gitlab")).unwrap().expect("Atlas binds its repository");
    assert!(policy.named(&profile.id).is_some());
    // Replayed again: the same envelope is the same answer, and a new run
    // changes nothing.
    let again = Envelope::new("c-migrate-2", Actor::Hub, Command::HubIntegrationMigrateGit(IntegrationMigrateGit {}));
    assert!(matches!(store.apply(&again, now).unwrap().output, Output::Skipped { .. }));
    // Every row reads back as it was written.
    for row in store.all::<IntegrationProfileRow>().unwrap() {
        let json = serde_json::to_value(&row).unwrap();
        assert_eq!(serde_json::from_value::<IntegrationProfileRow>(json).unwrap(), row);
    }
    drop(store);
    verify_schema(&rusqlite::Connection::open(&path).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------- whose work asks (P1-1)

/// A contact's conversation, opened as a channel opens one.
fn contact_conversation(w: &mut World) -> ThreadId {
    let plugin = PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner_phone = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(owner_phone), ..ChannelAdd::default() }));
    let place = w.place("Guests", 4);
    let maya = ChannelAddress { kind: "phone".into(), address: "+15550111".into() };
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya.clone(), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == maya.address).unwrap().id;
    w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    let conversation = |w: &World| w.store.all::<Thread>().unwrap().into_iter().find(|t| t.contact_conversation());
    if conversation(w).is_none() {
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya, "are you there?", 2)));
    }
    conversation(w).expect("Maya's conversation").id
}

/// A sealed compartment holding `project`.
fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
}

/// A helper of `root`, started by the member, in `project` or outside any.
fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A contact's conversation and a straddler are refused alike, before
/// anything of an integration is looked at: whether it is connected, or
/// the profile is there, reads the same. Neither uses Home's (or any
/// place's) access, even where Home is given everything.
#[test]
fn a_contacts_conversation_and_a_straddler_ask_for_nothing_and_use_nothing() {
    let mut w = World::new();
    connect(&mut w, "github", None);
    let personal = profile(&mut w, "github", "Personal", None, CapabilityTier::Admin);
    let home = IntegrationPlace::Home;
    w.ok(w.member(), set_access(&home, "github", Some(CapabilityTier::Admin), &[]));
    let maya = contact_conversation(&mut w);
    let client_a = w.project("Client A");
    seal(&mut w, &client_a);
    let launch = w.project("Spring launch");
    w.ok(w.member(), set_access(&project_place(&client_a), "github", Some(CapabilityTier::Admin), &[]));
    w.ok(w.member(), set_access(&project_place(&launch), "github", Some(CapabilityTier::Admin), &[]));
    let sealed_root = w.thread(Some(&client_a), "Clause review");
    let straddler = helper_of(&mut w, &sealed_root, Some(&launch), "Spring launch, from Client A");
    let ghost: IntegrationProfileId = "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();

    for (who, thread) in [("contact", &maya), ("straddler", &straddler)] {
        let mut said = Vec::new();
        for ask in [
            ask_for(thread, "github", Some(&personal), CapabilityTier::ReadOnly),
            ask_for(thread, "linear", None, CapabilityTier::ReadOnly),
            ask_for(thread, "github", Some(&ghost), CapabilityTier::ReadOnly),
        ] {
            let refused = w.hub(ask).unwrap_err();
            said.push(refused.to_string());
        }
        assert!(said.iter().all(|s| s == &said[0]), "{who}: the answers tell what is connected: {said:?}");
        assert!(said[0].contains(INTEGRATION_ACCESS_REQUEST_REFUSED), "{who}: {}", said[0]);
        assert!(access(&w, &home, Some(thread), "github", Some(&personal)).is_none(), "{who} uses nothing");
    }
    assert!(w.store.all::<IntegrationAccessRequestRow>().unwrap().is_empty());
    // Each side alone is given it: the sealed project's own thread, and an
    // open project's.
    assert!(access(&w, &home, Some(&sealed_root), "github", Some(&personal)).is_some());
    let open = w.thread(Some(&launch), "Print run");
    assert!(access(&w, &home, Some(&open), "github", Some(&personal)).is_some());
}

/// The place is the thread's work, never `thread.project` alone: a helper
/// outside projects under a project's root is that project's work, and
/// its Allow once holds only in that place.
#[test]
fn a_helper_outside_projects_asks_as_its_roots_project_and_holds_allow_once_there() {
    let mut w = World::new();
    connect(&mut w, "github", None);
    let personal = profile(&mut w, "github", "Personal", None, CapabilityTier::Standard);
    let atlas = w.project("Atlas");
    w.ok(w.member(), set_access(&IntegrationPlace::Home, "github", Some(CapabilityTier::Standard), &[]));
    let root = w.thread(Some(&atlas), "Fix retries");
    let helper = helper_of(&mut w, &root, None, "Look it up");
    assert!(access(&w, &IntegrationPlace::Home, Some(&helper), "github", Some(&personal)).is_none(), "Atlas's work: Home's access is not its");
    let request: IntegrationRequestId = made(&w.hub(ask_for(&helper, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap());
    let row: IntegrationAccessRequestRow = get(&w, request.as_str()).unwrap();
    assert_eq!(row.place, project_place(&atlas), "the card reads Atlas, not Personal & Home");
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::AllowOnce));
    assert!(access(&w, &IntegrationPlace::Home, Some(&helper), "github", Some(&personal)).is_some());
    let grant: IntegrationThreadGrant = w.store.all::<IntegrationThreadGrant>().unwrap().remove(0);
    assert_eq!(grant.place, project_place(&atlas));
    assert!(!grant.holds_for(&helper, &IntegrationPlace::Home, w.now), "bound to its place");
}

// --------------------------------------------------------- downgrade (P2-1)

/// Lowering a profile holds every place's limit of it, its open requests
/// and its Allow once grants to the new tier at once, so a place can be
/// saved again as it is, and a later yes never grants past it.
#[test]
fn lowering_a_profile_lowers_every_limit_request_and_allow_once_of_it() {
    let mut w = World::new();
    connect(&mut w, "aws", None);
    connect(&mut w, "linear", None);
    let orbix = profile(&mut w, "aws", "Orbix", None, CapabilityTier::Admin);
    let other = profile(&mut w, "aws", "Other", None, CapabilityTier::Admin);
    let project = w.project("Orbix");
    let place = project_place(&project);
    let asking = w.thread(Some(&project), "Costs");
    let once_thread = w.thread(Some(&project), "Logs");
    w.ok(w.member(), set_access(&place, "aws", None, &[(&orbix, CapabilityTier::Admin)]));
    let open: IntegrationRequestId = made(&w.hub(ask_for(&asking, "aws", Some(&other), CapabilityTier::Admin)).unwrap());
    let once: IntegrationRequestId = made(&w.hub(ask_for(&once_thread, "aws", Some(&other), CapabilityTier::Standard)).unwrap());
    w.ok(w.member(), answer(&once, IntegrationAccessDecision::AllowOnce));

    let lower = |profile: &IntegrationProfileId| {
        Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
            allow_agent_managed_nodes: None,
            profile: profile.clone(),
            name: None,
            slug: None,
            account_label: None,
            host: None,
            node: None,
            capability_tier: Some(CapabilityTier::ReadOnly),
            git: None,
            clear: Vec::new(),
            provider: None,
            fields: None,
            reset_unchecked: false,
        })
    };
    w.ok(w.member(), lower(&orbix));
    w.ok(w.member(), lower(&other));
    let policy: IntegrationAccessPolicy = get(&w, &integration_access_key(&place, "aws")).unwrap();
    assert_eq!(policy.named(&orbix).unwrap().max_capability_tier, CapabilityTier::ReadOnly);
    // Saved again as it is now: no longer refused for a stale cap.
    let mut again = set_access(&place, "aws", None, &[(&orbix, CapabilityTier::ReadOnly)]);
    if let Command::IntegrationSetAccess(a) = &mut again {
        a.max_capability_tier = CapabilityTier::ReadOnly;
    }
    assert!(skipped(&w.ok(w.member(), again)));
    assert_eq!(get::<IntegrationAccessRequestRow>(&w, open.as_str()).unwrap().requested_tier, CapabilityTier::ReadOnly);
    let grant: IntegrationThreadGrant = w.store.all::<IntegrationThreadGrant>().unwrap().remove(0);
    assert_eq!(grant.max_capability_tier, CapabilityTier::ReadOnly);
    // The open request, granted now, grants no more than the profile has.
    w.ok(w.member(), answer(&open, IntegrationAccessDecision::GrantToProject));
    let policy: IntegrationAccessPolicy = get(&w, &integration_access_key(&place, "aws")).unwrap();
    assert_eq!(policy.named(&other).unwrap().max_capability_tier, CapabilityTier::ReadOnly);
}

// ------------------------------------------------------------ runtime (P2-4)

#[test]
fn a_places_runtime_scope_is_kept_and_checked() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    connect(&mut w, "docker", Some(&studio));
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let mut scoped = set_access(&place, "docker", Some(CapabilityTier::Standard), &[]);
    if let Command::IntegrationSetAccess(a) = &mut scoped {
        a.runtime = Some(RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: vec![studio.clone()] }, sandboxes: false, vms: false });
    }
    w.ok(w.member(), scoped.clone());
    let policy: IntegrationAccessPolicy = get(&w, &integration_access_key(&place, "docker")).unwrap();
    assert!(matches!(policy.runtime, RuntimeScope::Scoped { sandboxes: false, .. }));
    let t = w.thread(Some(&atlas), "Build");
    let on = |w: &World, runtime: &EffectiveRuntime| resolve_integration_access_for_thread(&w.store, &t, "docker", None, Some(runtime), w.now).unwrap();
    assert!(on(&w, &EffectiveRuntime::Node { node: studio.clone() }).is_some());
    assert!(on(&w, &EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() }).is_none());
    // A node that is not there is refused.
    if let Command::IntegrationSetAccess(a) = &mut scoped {
        a.runtime = Some(RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: vec!["nod_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()] }, sandboxes: true, vms: false });
    }
    assert!(w.refused(w.member(), scoped).to_string().contains("no machine"));
}

// ------------------------------------------------------------- minors

/// M3: an optional field is cleared by naming it; never one given too.
#[test]
fn optional_fields_are_cleared_by_name() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let connection = connect(&mut w, "slack", Some(&studio));
    let work = profile(&mut w, "slack", "Work", Some(&studio), CapabilityTier::Standard);
    let update = |clear: Vec<IntegrationConnectionField>, way: Option<&str>| {
        Command::IntegrationUpdate(IntegrationUpdate { label: None, connection: connection.clone(), default_node: None, way: way.map(str::to_owned), vault: None, enabled: None, proxy_allowed: None, clear, reset_unchecked: Vec::new() })
    };
    w.ok(w.member(), update(Vec::new(), Some("local")));
    w.ok(w.member(), update(vec![IntegrationConnectionField::DefaultNode, IntegrationConnectionField::Way], None));
    let row: IntegrationConnectionRow = w.store.all::<IntegrationConnectionRow>().unwrap().remove(0);
    assert_eq!((row.default_node_id, row.way), (None, None));
    assert!(w.refused(w.member(), update(vec![IntegrationConnectionField::Way], Some("remote"))).to_string().contains("never both"));
    w.ok(
        w.member(),
        Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
            allow_agent_managed_nodes: None,
            profile: work.clone(),
            name: None,
            slug: None,
            account_label: None,
            host: None,
            node: None,
            capability_tier: None,
            git: None,
            clear: vec![IntegrationProfileField::Node],
            provider: None,
            fields: None,
            reset_unchecked: false,
        }),
    );
    assert_eq!(get::<IntegrationProfileRow>(&w, work.as_str()).unwrap().node_id, None, "back to the connection's");
}

/// M1: what a grant cannot fix is said, not asked of the member; M8: an
/// archived project is given nothing.
#[test]
fn a_request_a_grant_cannot_answer_is_refused_and_an_archived_project_is_given_nothing() {
    let mut w = World::new();
    let connection = connect(&mut w, "bitwarden", None);
    let vault = profile(&mut w, "bitwarden", "Vault", None, CapabilityTier::ReadOnly);
    let atlas = w.project("Atlas");
    let t = w.thread(Some(&atlas), "Needs a secret");
    let lock = |vault: Option<VaultState>, enabled: Option<bool>| {
        Command::IntegrationUpdate(IntegrationUpdate { label: None, connection: connection.clone(), default_node: None, way: None, vault, enabled, proxy_allowed: None, clear: Vec::new(), reset_unchecked: Vec::new() })
    };
    w.ok(w.member(), lock(Some(VaultState::Locked), None));
    assert!(w.hub(ask_for(&t, "bitwarden", Some(&vault), CapabilityTier::ReadOnly)).unwrap_err().to_string().contains("locked"));
    w.ok(w.member(), lock(Some(VaultState::Unlocked { until_ms: None }), Some(false)));
    assert!(w.hub(ask_for(&t, "bitwarden", None, CapabilityTier::ReadOnly)).unwrap_err().to_string().contains("switched off"));
    w.ok(w.member(), lock(None, Some(true)));
    w.hub(Command::HubIntegrationProfileChecked(IntegrationProfileChecked::found(vault.clone(), ProfileAuthState::Expired, None))).unwrap();
    assert!(w.hub(ask_for(&t, "bitwarden", Some(&vault), CapabilityTier::ReadOnly)).unwrap_err().to_string().contains("not signed in"));
    assert!(w.store.all::<IntegrationAccessRequestRow>().unwrap().is_empty());

    w.ok(w.member(), Command::ProjectArchive(OnProject { project: atlas.clone() }));
    assert!(w.refused(w.member(), set_access(&project_place(&atlas), "bitwarden", None, &[(&vault, CapabilityTier::ReadOnly)])).to_string().contains("archived"));
}

// ------------------------------------------- pre-A3 resolver hardening

/// `docker` given to `place` as a whole at Standard, held to `runtime`.
fn scoped_docker(place: &IntegrationPlace, runtime: RuntimeScope) -> Command {
    let mut set = set_access(place, "docker", Some(CapabilityTier::Standard), &[]);
    if let Command::IntegrationSetAccess(a) = &mut set {
        a.runtime = Some(runtime);
    }
    set
}

/// P2-A: a thread whose runtime is unknown (the hub's `runtime_of` gave
/// none: a sandbox not chosen yet, a revoked node, an unknown provider)
/// fails closed. Only a place scoped everywhere gives it anything; a
/// node-only or sandbox-only place gives it nothing. Settings, asking
/// about the place alone, still asks no runtime.
#[test]
fn a_thread_on_an_unknown_runtime_uses_only_what_is_scoped_everywhere() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    connect(&mut w, "docker", Some(&studio));
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let t = w.thread(Some(&atlas), "Build");
    let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
    let on_node = EffectiveRuntime::Node { node: studio.clone() };
    let at = |w: &World, runtime: Option<&EffectiveRuntime>| resolve_integration_access_for_thread(&w.store, &t, "docker", None, runtime, w.now).unwrap().is_some();

    let cases = [
        ("everywhere", RuntimeScope::All, true, true, true),
        ("node only", RuntimeScope::Scoped { nodes: NodeScope::All, sandboxes: false, vms: false }, false, true, false),
        ("sandbox only", RuntimeScope::Scoped { nodes: NodeScope::None, sandboxes: true, vms: false }, false, false, true),
    ];
    for (name, runtime, unknown, node, boxed) in cases {
        w.ok(w.member(), scoped_docker(&place, runtime));
        assert_eq!(at(&w, None), unknown, "{name}: on no known runtime");
        assert_eq!(at(&w, Some(&on_node)), node, "{name}: on the studio");
        assert_eq!(at(&w, Some(&sandbox)), boxed, "{name}: in a sandbox");
        assert!(access(&w, &place, None, "docker", None).is_some(), "{name}: Settings asks no runtime");
    }
}

/// A sandbox provider the workspace has.
fn a_provider(w: &mut World) -> SandboxProviderId {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone()
}

/// A thread of `project` that runs on `target`.
fn thread_on(w: &mut World, project: &ProjectId, title: &str, target: ExecTarget) -> ThreadId {
    let t = w.thread(Some(project), title);
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(target), continue_with: None }));
    t
}

fn requests(w: &World) -> usize {
    w.store.all::<IntegrationAccessRequestRow>().unwrap().len()
}

/// P2-1: `request_access` reads where the asker runs from the record, as
/// the hub's `runtime_of` does. A place whose runtime scope does not hold
/// it (a sandbox thread, or one whose runtime is unknown, in a node-only
/// place) is told so, as M1 says, and no card is raised: no answer would
/// let it run there. A thread on a node that already has access is told
/// so; one on a node without it asks.
#[test]
fn a_thread_the_places_runtime_scope_does_not_hold_is_told_so_and_raises_no_card() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let provider = a_provider(&mut w);
    connect(&mut w, "docker", Some(&studio));
    connect(&mut w, "aws", None);
    let ops = profile(&mut w, "aws", "Ops", None, CapabilityTier::Standard);
    let billing = profile(&mut w, "aws", "Billing", None, CapabilityTier::Standard);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let node_only = RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: vec![studio.clone()] }, sandboxes: false, vms: false };
    w.ok(w.member(), scoped_docker(&place, node_only.clone()));
    let mut aws = set_access(&place, "aws", None, &[(&ops, CapabilityTier::Standard)]);
    if let Command::IntegrationSetAccess(a) = &mut aws {
        a.runtime = Some(node_only);
    }
    w.ok(w.member(), aws);

    // (i) A sandbox thread: told where it runs, whole or by profile; no card.
    let boxed = thread_on(&mut w, &atlas, "Build in a sandbox", ExecTarget::Sandbox { provider: provider.clone() });
    for ask in [ask_for(&boxed, "docker", None, CapabilityTier::ReadOnly), ask_for(&boxed, "aws", Some(&billing), CapabilityTier::ReadOnly)] {
        let refused = w.hub(ask).unwrap_err().to_string();
        assert!(refused.contains("runs only on Mac Studio in Atlas, not where this thread runs: the member changes where it may run in Settings"), "{refused}");
    }
    // A thread whose runtime the record does not know (none chosen) is told so too.
    let unknown = w.thread(Some(&atlas), "Not started anywhere");
    let refused = w.hub(ask_for(&unknown, "docker", None, CapabilityTier::ReadOnly)).unwrap_err().to_string();
    assert!(refused.contains("where this thread runs is not known"), "{refused}");
    assert_eq!(requests(&w), 0, "no card a grant could not answer");

    // (ii) A thread on the studio that has it already is told so; no card.
    let on_studio = thread_on(&mut w, &atlas, "Build on the studio", ExecTarget::Node { node: studio.clone() });
    assert!(skipped(&w.hub(ask_for(&on_studio, "docker", None, CapabilityTier::ReadOnly)).unwrap()));
    assert!(skipped(&w.hub(ask_for(&on_studio, "aws", Some(&ops), CapabilityTier::ReadOnly)).unwrap()));
    assert_eq!(requests(&w), 0);

    // (iii) On the studio without it (a profile not named, a tier past the
    // place's), it asks, and an answer gives it there.
    let named: IntegrationRequestId = made(&w.hub(ask_for(&on_studio, "aws", Some(&billing), CapabilityTier::ReadOnly)).unwrap());
    assert!(!skipped(&w.hub(ask_for(&on_studio, "docker", None, CapabilityTier::Admin)).unwrap()));
    assert_eq!(requests(&w), 2);
    w.ok(w.member(), answer(&named, IntegrationAccessDecision::AllowOnce));
    let on_node = EffectiveRuntime::Node { node: studio.clone() };
    assert!(resolve_integration_access_for_thread(&w.store, &on_studio, "aws", Some(&billing), Some(&on_node), w.now).unwrap().is_some(), "the press grants what the card says");
}

/// Minor 5: a scope naming every node, sandbox and VM is kept as `All`,
/// the one scope a thread on an unknown runtime passes.
#[test]
fn a_scope_of_every_runtime_is_kept_as_everywhere() {
    let mut w = World::new();
    connect(&mut w, "docker", None);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    w.ok(w.member(), scoped_docker(&place, RuntimeScope::Scoped { nodes: NodeScope::All, sandboxes: true, vms: true }));
    assert_eq!(get::<IntegrationAccessPolicy>(&w, &integration_access_key(&place, "docker")).unwrap().runtime, RuntimeScope::All);
    let t = w.thread(Some(&atlas), "Anywhere");
    assert!(resolve_integration_access_for_thread(&w.store, &t, "docker", None, None, w.now).unwrap().is_some());
}

/// An account added with reach everywhere, moved to a profile given in
/// every project there at the move, and Orbix given it by the member too.
fn moved_everywhere(w: &mut World) -> (IntegrationProfileId, ProjectId, ProjectId) {
    let atlas = w.project("Atlas");
    let orbix = w.project("Orbix");
    let account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "sam", GitSignIn::App { secret_ref: "git:sam".into(), how: GitAuth::Token })));
    let profile = moved_id(&account);
    assert!(get::<GitAccount>(w, account.as_str()).unwrap().reach.is_everywhere());
    assert!(given(w, "github", &profile).contains(&(project_place(&atlas), true)), "given at the move");
    w.ok(w.member(), set_access(&project_place(&orbix), "github", None, &[(&profile, CapabilityTier::ReadOnly)]));
    assert!(given(w, "github", &profile).contains(&(project_place(&orbix), false)), "the member's own");
    (profile, atlas, orbix)
}

/// P2-B: moving a project into a sealed compartment takes the move's grant
/// there (broad reach never covers a sealed project) at once, not at the
/// next Git-screen change or hub start. The member's own grant stays.
#[test]
fn sealing_a_project_by_moving_it_takes_the_moves_grant_there() {
    let mut w = World::new();
    let (profile, atlas, orbix) = moved_everywhere(&mut w);
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    let move_in = |project: &ProjectId| Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault.clone()) });
    w.ok(w.member(), move_in(&atlas));
    assert!(!given(&w, "github", &profile).iter().any(|(p, _)| p == &project_place(&atlas)), "sealed: the move's grant goes");
    assert!(access(&w, &project_place(&atlas), None, "github", Some(&profile)).is_none());
    w.ok(w.member(), move_in(&orbix));
    assert!(given(&w, "github", &profile).contains(&(project_place(&orbix), false)), "the member's own stays");
}

/// P2-B: sealing the compartment a project is in takes the move's grant
/// there too. Unsealing it again gives nothing back (default deny).
#[test]
fn sealing_a_compartment_takes_the_moves_grant_in_its_projects() {
    let mut w = World::new();
    let (profile, atlas, orbix) = moved_everywhere(&mut w);
    let clients: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: false })));
    for project in [&atlas, &orbix] {
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(clients.clone()) }));
    }
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)), "an open compartment is still reached");

    let sealing = |sealed: bool| Command::CompartmentUpdate(CompartmentUpdate { compartment: clients.clone(), name: None, sealed: Some(sealed) });
    w.ok(w.member(), sealing(true));
    assert!(!given(&w, "github", &profile).iter().any(|(p, _)| p == &project_place(&atlas)), "sealed: the move's grant goes");
    assert!(given(&w, "github", &profile).contains(&(project_place(&orbix), false)), "the member's own stays");
    w.ok(w.member(), sealing(false));
    assert!(!given(&w, "github", &profile).iter().any(|(p, _)| p == &project_place(&atlas)), "reached broadly again: not given back");
}

/// P2-B: archiving a project takes the move's grant there at once.
#[test]
fn archiving_a_project_takes_the_moves_grant_there() {
    let mut w = World::new();
    let (profile, atlas, orbix) = moved_everywhere(&mut w);
    w.ok(w.member(), Command::ProjectArchive(OnProject { project: atlas.clone() }));
    assert!(!given(&w, "github", &profile).iter().any(|(p, _)| p == &project_place(&atlas)), "archived: the move's grant goes");
    w.ok(w.member(), Command::ProjectArchive(OnProject { project: orbix.clone() }));
    assert!(given(&w, "github", &profile).contains(&(project_place(&orbix), false)), "the member's own stays");
}

/// Minor 3: a place the account names outright keeps the move's grant:
/// one its reach lists (`Only`) when its project is sealed; one a
/// repository bound there names, whose seal is refused while the account
/// would not reach its repositories, until it is archived.
#[test]
fn a_place_the_account_names_keeps_the_moves_grant_when_sealed() {
    // Listed by name.
    let mut w = World::new();
    let (profile, atlas, _) = moved_everywhere(&mut w);
    let account = w.store.all::<GitAccount>().unwrap()[0].id.clone();
    w.ok(w.member(), set_reach(&account, reach_only(&[&atlas], false)));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)));
    seal(&mut w, &atlas);
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)), "listed: kept when sealed");

    // A repository bound there.
    let mut w = World::new();
    let (profile, atlas, _) = moved_everywhere(&mut w);
    let account = w.store.all::<GitAccount>().unwrap()[0].id.clone();
    w.ok(w.member(), Command::ProjectSetRepos(ProjectSetRepos { project: atlas.clone(), repos: vec![RepoLink { repo: "sam/atlas".into(), git_account: Some(account.clone()), profile: None, no_ai_attribution: false }] }));
    // Sealing it would leave its repositories out of the account's reach:
    // refused whole, so the grant stays.
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    let refused = w.refused(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: atlas.clone(), compartment: Some(vault) }));
    assert!(refused.to_string().contains("repositories"), "{refused}");
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)), "bound: kept");
    w.ok(w.member(), Command::ProjectArchive(OnProject { project: atlas.clone() }));
    assert!(!given(&w, "github", &profile).iter().any(|(p, _)| p == &project_place(&atlas)), "archived: gone even so");
}

/// Minor 3: an account whose reach names compartments covers their
/// projects sealed or not: a project moved into a sealed one it names, or
/// in one it names that is sealed, keeps the move's grant.
#[test]
fn a_compartment_the_account_names_keeps_the_moves_grant_when_sealed() {
    let mut w = World::new();
    let (profile, atlas, orbix) = moved_everywhere(&mut w);
    let account = w.store.all::<GitAccount>().unwrap()[0].id.clone();
    let compartment = |w: &mut World, name: &str, sealed: bool| -> CompartmentId {
        made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed })))
    };
    let (open, vault) = (compartment(&mut w, "Open", false), compartment(&mut w, "Vault", true));
    let move_to = |project: &ProjectId, to: &CompartmentId| Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(to.clone()) });
    w.ok(w.member(), move_to(&atlas, &open));
    w.ok(w.member(), move_to(&orbix, &open));
    let mut reach = Reach::everywhere();
    reach.projects = ProjectReach::Compartments { compartments: vec![open.clone(), vault.clone()] };
    w.ok(w.member(), set_reach(&account, reach));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)));

    // Moved into the sealed compartment it names.
    w.ok(w.member(), move_to(&atlas, &vault));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)), "moved into a named sealed compartment: kept");
    // Its compartment sealed.
    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: open.clone(), name: None, sealed: Some(true) }));
    assert!(given(&w, "github", &profile).contains(&(project_place(&orbix), false)), "the member's own stays");
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)), "still kept");
}

// ------------------------------------------------------------------- A3b

/// A member row written straight into the record (no command makes a
/// second member yet), as the hub's tests do.
fn another_member(path: &Path, role: MemberRole, revoked: bool) -> MemberId {
    let id = MemberId::from_ulid(ulid::Ulid::new());
    let row = Member { id: id.clone(), name: "Bea".into(), role, revoked, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute(
        "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, ?3)",
        rusqlite::params![id.as_str(), serde_json::to_string(&row).unwrap(), revoked as i64],
    )
    .unwrap();
    id
}

fn proxy(connection: &IntegrationConnectionId, say: Option<bool>, clear: bool) -> Command {
    Command::IntegrationUpdate(IntegrationUpdate {
        label: None,
        connection: connection.clone(),
        default_node: None,
        way: None,
        vault: None,
        enabled: None,
        proxy_allowed: say,
        clear: if clear { vec![IntegrationConnectionField::ProxyAllowed] } else { Vec::new() },
        reset_unchecked: Vec::new(),
    })
}

fn proxy_say(w: &World) -> Option<bool> {
    w.store.all::<IntegrationConnectionRow>().unwrap().remove(0).proxy_allowed
}

/// Rulings 36 and 42: whether other machines may run an integration
/// through the machine that keeps it is the owner's say alone: set, or
/// cleared back to the manifest's. Another member, a revoked owner and a
/// thread are refused, and a new connection starts with the manifest's.
#[test]
fn the_proxy_say_is_the_owners_alone_and_clears_back_to_the_manifests() {
    let dir = folder("proxy-say");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let connection = connect(&mut w, "github", None);
    assert_eq!(proxy_say(&w), None, "a new connection: the manifest's say");

    let applied = w.ok(w.member(), proxy(&connection, Some(true), false));
    assert_eq!(proxy_say(&w), Some(true));
    assert_eq!(events_of(&applied.events, EventKind::IntegrationUpdated)[0].detail["changed"], serde_json::json!(["proxy_allowed"]));
    assert!(skipped(&w.ok(w.member(), proxy(&connection, Some(true), false))), "so already");
    w.ok(w.member(), proxy(&connection, Some(false), false));
    assert_eq!(proxy_say(&w), Some(false));
    assert!(w.refused(w.member(), proxy(&connection, Some(true), true)).to_string().contains("never both"));

    // Another member, or an owner revoked, neither sets nor clears it.
    let bea = Actor::Member { member: another_member(&path, MemberRole::Member, false) };
    let gone = Actor::Member { member: another_member(&path, MemberRole::Owner, true) };
    for (who, actor) in [("a member", &bea), ("a revoked owner", &gone)] {
        for (what, command) in [("set", proxy(&connection, Some(true), false)), ("cleared", proxy(&connection, None, true)), ("set as it is", proxy(&connection, Some(false), false))] {
            let refused = w.refused(actor.clone(), command);
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}, {what}: {refused:?}");
            // A revoked member is refused before any command runs.
            let why = if who == "a member" { "only the workspace's owner" } else { "no longer has access" };
            assert!(refused.to_string().contains(why), "{who}, {what}: {refused}");
        }
    }
    assert_eq!(proxy_say(&w), Some(false), "unchanged");
    // The rest of the connection stays any member's.
    w.ok(bea.clone(), Command::IntegrationUpdate(IntegrationUpdate { label: None, connection: connection.clone(), default_node: None, way: Some("local".into()), vault: None, enabled: None, proxy_allowed: None, clear: Vec::new(), reset_unchecked: Vec::new() }));
    // A thread changes none of it itself: its call is asked of the member.
    let t = w.thread(None, "Wants a proxy");
    let asked = w.ok(World::agent(&t), proxy(&connection, Some(true), false));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert_eq!(proxy_say(&w), Some(false), "unchanged until he says yes");

    // Cleared, it is the manifest's again.
    let applied = w.ok(w.member(), proxy(&connection, None, true));
    assert_eq!(proxy_say(&w), None);
    assert_eq!(events_of(&applied.events, EventKind::IntegrationUpdated)[0].detail["changed"], serde_json::json!(["proxy_allowed"]));
    let row = w.store.all::<IntegrationConnectionRow>().unwrap().remove(0);
    assert!(serde_json::to_value(&row).unwrap().get("proxy_allowed").is_none(), "none is written as no field");
    assert!(skipped(&w.ok(w.member(), proxy(&connection, None, true))), "nothing to clear");

    // Connected again, it starts with the manifest's say.
    w.ok(w.member(), proxy(&connection, Some(true), false));
    w.ok(w.member(), Command::IntegrationDisconnect(IntegrationDisconnect { connection }));
    connect(&mut w, "github", None);
    assert_eq!(proxy_say(&w), None);
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `#11359` backlog 3a: a place's policy emptied keeps its runtime scope
/// (the row stays, giving nothing), so a later grant, and an Allow once
/// there, are still held to it. Emptied with no scope of its own, it goes.
#[test]
fn an_emptied_policy_keeps_its_places_runtime_scope() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    connect(&mut w, "aws", None);
    let ops = profile(&mut w, "aws", "Ops", None, CapabilityTier::Standard);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let key = integration_access_key(&place, "aws");
    let node_only = RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: vec![studio.clone()] }, sandboxes: false, vms: false };
    let mut scoped = set_access(&place, "aws", None, &[(&ops, CapabilityTier::Standard)]);
    if let Command::IntegrationSetAccess(a) = &mut scoped {
        a.runtime = Some(node_only.clone());
    }
    w.ok(w.member(), scoped);

    // Its only grant taken (the profile removed): the scope stays.
    w.ok(w.member(), Command::IntegrationProfileRemove(IntegrationProfileRemove { profile: ops }));
    let kept: IntegrationAccessPolicy = get(&w, &key).expect("the scope is kept");
    assert!(kept.is_empty());
    assert_eq!(kept.runtime, node_only);
    // Saved again with nothing: so already.
    assert!(skipped(&w.ok(w.member(), set_access(&place, "aws", None, &[]))));

    // A later grant keeps the scope: a sandbox thread is told so, a thread
    // on the studio asks, and Grant to Atlas holds on the studio alone.
    let billing = profile(&mut w, "aws", "Billing", None, CapabilityTier::Standard);
    let on_studio = thread_on(&mut w, &atlas, "On the studio", ExecTarget::Node { node: studio.clone() });
    let request: IntegrationRequestId = made(&w.hub(ask_for(&on_studio, "aws", Some(&billing), CapabilityTier::ReadOnly)).unwrap());
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::GrantToProject));
    let policy: IntegrationAccessPolicy = get(&w, &key).unwrap();
    assert_eq!((policy.runtime.clone(), policy.named(&billing).is_some()), (node_only.clone(), true));
    let unknown = w.thread(Some(&atlas), "Nowhere yet");
    assert!(w.hub(ask_for(&unknown, "aws", Some(&billing), CapabilityTier::ReadOnly)).unwrap_err().to_string().contains("runs only on Mac Studio"));

    // Emptied and set back to everywhere: nothing is left to keep.
    let mut everywhere = set_access(&place, "aws", None, &[]);
    if let Command::IntegrationSetAccess(a) = &mut everywhere {
        a.runtime = Some(RuntimeScope::All);
    }
    w.ok(w.member(), everywhere);
    assert!(get::<IntegrationAccessPolicy>(&w, &key).is_none());

    // A scope set on a place given nothing yet is kept too.
    let orbix = w.project("Orbix");
    let mut first = set_access(&project_place(&orbix), "aws", None, &[]);
    if let Command::IntegrationSetAccess(a) = &mut first {
        a.runtime = Some(node_only.clone());
    }
    w.ok(w.member(), first);
    assert_eq!(get::<IntegrationAccessPolicy>(&w, &integration_access_key(&project_place(&orbix), "aws")).unwrap().runtime, node_only);
}

/// `#11359` backlog 3b: asking for the whole integration, a profile that
/// is not signed in counts for nothing. With none signed in it is said
/// (no grant signs one in), never "can use it so already"; with some, the
/// ask is held to the highest of those signed in.
#[test]
fn a_profile_not_signed_in_never_makes_the_whole_integration_given_already() {
    let mut w = World::new();
    connect(&mut w, "aws", None);
    let ops = profile(&mut w, "aws", "Ops", None, CapabilityTier::Admin);
    let billing = profile(&mut w, "aws", "Billing", None, CapabilityTier::ReadOnly);
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let t = w.thread(Some(&atlas), "Costs");
    w.ok(w.member(), set_access(&place, "aws", Some(CapabilityTier::ReadOnly), &[]));
    let sign = |w: &mut World, profile: &IntegrationProfileId, auth_state: ProfileAuthState| {
        w.hub(Command::HubIntegrationProfileChecked(IntegrationProfileChecked::found(profile.clone(), auth_state, None))).unwrap();
    };

    // Both signed in: Standard is past the place's, so it asks.
    let asked: IntegrationRequestId = made(&w.hub(ask_for(&t, "aws", None, CapabilityTier::Standard)).unwrap());
    assert_eq!(get::<IntegrationAccessRequestRow>(&w, asked.as_str()).unwrap().requested_tier, CapabilityTier::Standard);
    w.ok(w.member(), answer(&asked, IntegrationAccessDecision::Deny));

    // Ops signed out: the most a grant could give is Billing's ReadOnly,
    // which the place gives already.
    sign(&mut w, &ops, ProfileAuthState::Expired);
    assert!(skipped(&w.hub(ask_for(&t, "aws", None, CapabilityTier::Standard)).unwrap()));

    // None signed in (whatever the reason): said, and no card.
    for state in [ProfileAuthState::Expired, ProfileAuthState::Locked, ProfileAuthState::Unchecked, ProfileAuthState::PermissionRevoked] {
        sign(&mut w, &billing, state);
        let refused = w.hub(ask_for(&t, "aws", None, CapabilityTier::ReadOnly)).unwrap_err().to_string();
        assert!(refused.contains("no profile of aws is signed in"), "{state:?}: {refused}");
    }
    assert_eq!(requests(&w), 1, "only the first ask raised a card");

    // Signed in again, it is given already.
    sign(&mut w, &billing, ProfileAuthState::Ok);
    assert!(skipped(&w.hub(ask_for(&t, "aws", None, CapabilityTier::ReadOnly)).unwrap()));
}

/// `#11359` backlog 4: what a member is told says "machine", never "node".
#[test]
fn a_profiles_machine_is_told_as_a_machine() {
    let mut w = World::new();
    let old = node(&mut w, "Old laptop", 1);
    connect(&mut w, "docker", None);
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: old.clone() }));
    let refused = w.refused(w.member(), add_profile("docker", "Old", Some(&old), CapabilityTier::Standard)).to_string();
    assert!(refused.contains(&format!("the machine {old} is revoked")), "{refused}");
    let ghost: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
    let refused = w.refused(w.member(), add_profile("docker", "Ghost", Some(&ghost), CapabilityTier::Standard)).to_string();
    assert!(refused.contains(&format!("no machine {ghost}")), "{refused}");
}

/// `#11359` backlog 2: a move's grant in a project of a compartment the
/// account's reach names stays when that compartment is then sealed
/// (`Compartments` reach covers its projects sealed or not), and the
/// project still uses it.
#[test]
fn a_moves_grant_in_a_named_compartment_stays_when_it_is_sealed() {
    let mut w = World::new();
    let (profile, atlas, orbix) = moved_everywhere(&mut w);
    let account = w.store.all::<GitAccount>().unwrap()[0].id.clone();
    w.hub(checked(&account, GitAccountState::Ok, None)).unwrap();
    let open: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: false })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: atlas.clone(), compartment: Some(open.clone()) }));
    let mut reach = Reach::everywhere();
    reach.projects = ProjectReach::Compartments { compartments: vec![open.clone()] };
    w.ok(w.member(), set_reach(&account, reach));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)), "the move's grant, in the named compartment");
    assert!(given(&w, "github", &profile).contains(&(project_place(&orbix), false)), "the member's own, outside it");

    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: open.clone(), name: None, sealed: Some(true) }));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)), "named: the move's grant stays once sealed");
    let t = w.thread(Some(&atlas), "Sealed work");
    assert!(access(&w, &project_place(&atlas), Some(&t), "github", Some(&profile)).is_some(), "and Atlas's work uses it");
    // A Git-screen run after the seal changes nothing.
    assert!(skipped(&w.hub(Command::HubIntegrationMigrateGit(IntegrationMigrateGit {})).unwrap()));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)));
}

// ------------------------------------------------- the manifest's levels

/// `itm_01M9VBYPTN7VYD92D0E50XNNE6`: a `read_only`-only integration is
/// never given a profile, a place's access, a request or a grant past
/// `read_only`; what is asked past it is held down to it, never refused.
#[test]
fn a_read_only_only_integration_is_held_to_read_only_everywhere() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let mut w = World::new();
    let id = connect_offering(&mut w, "shopify", &[ReadOnly, ReadOnly]);
    let row: IntegrationConnectionRow = get(&w, id.as_str()).unwrap();
    assert_eq!(row.capability_tiers, vec![ReadOnly], "kept in order, once");

    // Choke point 1: a profile.
    for tier in [Standard, Admin] {
        let refused = w.refused(w.member(), add_profile("shopify", "Admin", None, tier));
        assert!(refused.to_string().contains("offers only read_only"), "{tier:?}: {refused}");
    }
    let shop = profile(&mut w, "shopify", "Shop", None, ReadOnly);
    let refused = w.refused(w.member(), tier_update(&shop, Standard));
    assert!(refused.to_string().contains("offers only read_only"), "{refused}");
    assert!(skipped(&w.ok(w.member(), tier_update(&shop, ReadOnly))), "the same level: nothing changes");

    // Choke point 2: a place's access, whole or by name.
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let refused = w.refused(w.member(), set_access(&place, "shopify", Some(Standard), &[]));
    assert!(refused.to_string().contains("offers only read_only"), "{refused}");
    let refused = w.refused(w.member(), set_access(&place, "shopify", None, &[(&shop, Standard)]));
    assert!(refused.to_string().contains("offers only read_only") || refused.to_string().contains("own tier"), "{refused}");

    // Choke point 3: a request past it is held down to it, and granted so.
    let asking = w.thread(Some(&atlas), "Read the store's orders");
    let applied = w.hub(ask_for(&asking, "shopify", None, Admin)).unwrap();
    let request: IntegrationRequestId = made(&applied);
    let row: IntegrationAccessRequestRow = get(&w, request.as_str()).unwrap();
    assert_eq!((row.requested_tier, row.asked_tier), (ReadOnly, Admin));
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::GrantToProject));
    let policy: IntegrationAccessPolicy = get(&w, &integration_access_key(&place, "shopify")).unwrap();
    assert!(policy.all_profiles && policy.max_capability_tier == ReadOnly, "{policy:?}");
    assert_eq!(access(&w, &place, Some(&asking), "shopify", Some(&shop)).unwrap().capability_tier, ReadOnly);
    // Asked again at any level: given already, as held.
    assert!(skipped(&w.hub(ask_for(&asking, "shopify", None, Standard)).unwrap()));
    assert!(skipped(&w.hub(ask_for(&asking, "shopify", Some(&shop), Admin)).unwrap()));
    // Allow once, for a profile, is held down too.
    let other = w.project("Bazaar");
    let elsewhere = w.thread(Some(&other), "Check the inventory");
    let once: IntegrationRequestId = made(&w.hub(ask_for(&elsewhere, "shopify", Some(&shop), Standard)).unwrap());
    w.ok(w.member(), answer(&once, IntegrationAccessDecision::AllowOnce));
    let got = access(&w, &project_place(&other), Some(&elsewhere), "shopify", Some(&shop)).unwrap();
    assert_eq!(got.capability_tier, ReadOnly);
}

/// A `standard`-only integration is never given `read_only`: asked for, it
/// is refused (never lifted to `standard`); asked past it, held down.
#[test]
fn a_standard_only_integration_refuses_read_only_and_holds_admin_down() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let mut w = World::new();
    connect_offering(&mut w, "zoho-crm", &[Standard]);
    for tier in [ReadOnly, Admin] {
        let refused = w.refused(w.member(), add_profile("zoho-crm", "Sales", None, tier));
        assert!(refused.to_string().contains("offers only standard"), "{tier:?}: {refused}");
    }
    let sales = profile(&mut w, "zoho-crm", "Sales", None, Standard);
    let refused = w.refused(w.member(), tier_update(&sales, ReadOnly));
    assert!(refused.to_string().contains("offers only standard"), "{refused}");
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    for tier in [ReadOnly, Admin] {
        let refused = w.refused(w.member(), set_access(&place, "zoho-crm", Some(tier), &[]));
        assert!(refused.to_string().contains("offers only standard"), "{tier:?}: {refused}");
    }
    let refused = w.refused(w.member(), set_access(&place, "zoho-crm", None, &[(&sales, ReadOnly)]));
    assert!(refused.to_string().contains("offers only standard"), "{refused}");

    let asking = w.thread(Some(&atlas), "Update the deal");
    let refused = w.hub(ask_for(&asking, "zoho-crm", Some(&sales), ReadOnly)).unwrap_err();
    assert!(refused.to_string().contains("below every one"), "never lifted to standard: {refused}");
    let request: IntegrationRequestId = made(&w.hub(ask_for(&asking, "zoho-crm", None, Admin)).unwrap());
    let row: IntegrationAccessRequestRow = get(&w, request.as_str()).unwrap();
    assert_eq!((row.requested_tier, row.asked_tier), (Standard, Admin));
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::AllowOnce));
    assert_eq!(access(&w, &place, Some(&asking), "zoho-crm", Some(&sales)).unwrap().capability_tier, Standard);
    // The place itself is given it at standard.
    w.ok(w.member(), set_access(&place, "zoho-crm", Some(Standard), &[]));
    assert_eq!(access(&w, &place, None, "zoho-crm", Some(&sales)).unwrap().capability_tier, Standard);
}

/// Levels with a gap (`read_only` and `admin`): a `standard` request is held
/// down to `read_only`, never lifted to `admin`, before and after the
/// profile's own.
#[test]
fn a_request_between_offered_levels_is_held_down_never_up() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let mut w = World::new();
    connect_offering(&mut w, "vault", &[Admin, ReadOnly]);
    let root = profile(&mut w, "vault", "Root", None, Admin);
    let refused = w.refused(w.member(), add_profile("vault", "Ops", None, Standard));
    assert!(refused.to_string().contains("offers only read_only, admin"), "{refused}");
    let atlas = w.project("Atlas");
    let place = project_place(&atlas);
    let asking = w.thread(Some(&atlas), "Read a secret's metadata");
    let request: IntegrationRequestId = made(&w.hub(ask_for(&asking, "vault", Some(&root), Standard)).unwrap());
    assert_eq!(get::<IntegrationAccessRequestRow>(&w, request.as_str()).unwrap().requested_tier, ReadOnly);
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::GrantToProject));
    let policy: IntegrationAccessPolicy = get(&w, &integration_access_key(&place, "vault")).unwrap();
    assert_eq!(policy.named(&root).map(|g| g.max_capability_tier), Some(ReadOnly));
    assert_eq!(access(&w, &place, None, "vault", Some(&root)).unwrap().capability_tier, ReadOnly);
    // A connection from before the record kept levels: any, as before.
    connect(&mut w, "legacy", None);
    let any = profile(&mut w, "legacy", "Any", None, Admin);
    w.ok(w.member(), set_access(&place, "legacy", Some(Standard), &[(&any, Admin)]));
    assert_eq!(access(&w, &place, None, "legacy", Some(&any)).unwrap().capability_tier, Admin);
}

// ------------------------------------- MCP tool parity (Wave 1): who answers

const PARITY_SENDBLUE: &str = "dev.pill.sendblue";
const PARITY_OWNER_PHONE: &str = "+1 555 0100";

fn parity_at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The member's iMessage line, and his assistant thread on it, opened by a
/// message from him: the owner's own assistant thread.
fn owners_assistant(w: &mut World) -> ThreadId {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: PARITY_SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", PARITY_SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{PARITY_SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(PARITY_SENDBLUE.into()),
            assistant: true,
            member_address: Some(parity_at("phone", PARITY_OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", parity_at("phone", PARITY_OWNER_PHONE), "Give Atlas GitHub", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// Wave 1: a thread's request for an integration is answered by the member,
/// or by the owner's own assistant thread acting for him (recorded as the
/// owner's answer); any other thread, the asking one and its project's
/// included, is refused before the request is read, so a missing request
/// and another's read alike to it.
#[test]
fn an_access_request_is_answered_by_the_member_or_the_owners_assistant_alone() {
    let mut w = World::new();
    connect(&mut w, "github", None);
    let personal = profile(&mut w, "github", "Personal", None, CapabilityTier::Standard);
    let atlas = w.project("Atlas");
    let asking = w.thread(Some(&atlas), "Fix the failed-payment retries");
    let worker = w.thread(Some(&atlas), "Another task");
    let home = w.thread(None, "A Home thread");
    let request: IntegrationRequestId = made(&w.hub(ask_for(&asking, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap());

    let refused_words = "`integration.resolve_access_request` is the member's, or the owner's own assistant thread's acting for them";
    for thread in [&asking, &worker, &home] {
        let refused = w.refused(Actor::Thread { thread: thread.clone() }, answer(&request, IntegrationAccessDecision::GrantToProject));
        assert_eq!(refused, Rejected::NotAllowed { reason: refused_words.into() }, "{thread}");
    }
    let missing: IntegrationRequestId = "irq_01ARZ3NDEKTSV4RRFFQ69G5F99".parse().unwrap();
    let refused = w.refused(Actor::Thread { thread: worker.clone() }, answer(&missing, IntegrationAccessDecision::Deny));
    assert_eq!(refused, Rejected::NotAllowed { reason: refused_words.into() }, "a missing request reads as any other");
    let row: IntegrationAccessRequestRow = get(&w, request.as_str()).unwrap();
    assert_eq!(row.state, IntegrationRequestState::Open, "nothing was answered");

    let assistant = owners_assistant(&mut w);
    w.ok(Actor::Thread { thread: assistant }, answer(&request, IntegrationAccessDecision::GrantToProject));
    let row: IntegrationAccessRequestRow = get(&w, request.as_str()).unwrap();
    assert_eq!((row.state, row.decision), (IntegrationRequestState::Answered, Some(IntegrationAccessDecision::GrantToProject)));
    assert_eq!(row.answered_by.as_ref(), Some(&w.owner), "answered as the owner it acts for");
    assert!(access(&w, &project_place(&atlas), None, "github", Some(&personal)).is_some(), "Atlas uses it now");
}

/// Wave 1: an owner's setup step a thread asks for is the record's to ask
/// about, never to apply: sent as the member (the hub runs his), it is
/// refused, and nothing is written.
#[test]
fn an_owners_setup_step_is_never_applied_by_the_record() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    for command in [
        Command::IntegrationInstall(IntegrationInstall { integration_id: "github".into(), node_id: studio.clone(), profile_id: None }),
        Command::IntegrationPluginApprove(IntegrationPluginApprove { plugin: "acme.weather".into(), ..Default::default() }),
    ] {
        let refused = w.refused(w.member(), command.clone());
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("run by the hub")), "{}: {refused:?}", command.name());
    }
}

/// Wave 1: a thread's ask to keep a profile's secret names a kept secret
/// (`secret_ref`), or asks the member for it in the same ask (a `secret`
/// part, its name made from the profile and the field): never a value.
#[test]
fn a_threads_secret_for_a_profile_is_asked_of_the_member_never_given() {
    let mut w = World::new();
    connect(&mut w, "github", None);
    let home = w.thread(None, "Set GitHub up");
    let set = Command::IntegrationProfileSecretSet(IntegrationProfileSecretSet { integration_id: "github".into(), profile_id: "work".into(), field: "GITHUB_TOKEN".into(), secret_ref: String::new(), node_id: None, hub_keyed: false });
    let applied = w.ok(Actor::Thread { thread: home.clone() }, set);
    let Output::Raised { ask } = &applied.output else { panic!("asked, not applied: {:?}", applied.output) };
    let ask: Ask = get(&w, ask.id.as_str()).unwrap();
    assert!(ask.together, "the secret and the yes go together");
    let named = ask.parts.iter().find_map(|part| match &part.spec {
        PartSpec::Secret { name, .. } => Some(name.clone()),
        _ => None,
    });
    let named = named.expect("a secret part");
    assert!(named.starts_with(INTEGRATION_SETUP_SECRET_PREFIX) && named.ends_with(":GITHUB_TOKEN"), "{named}");
    let change = ask.parts.iter().find_map(|part| match &part.spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => Some((**command).clone()),
        _ => None,
    });
    match change {
        Some(Command::IntegrationProfileSecretSet(asked)) => assert_eq!(asked.secret_ref, named, "staged under the part's own name"),
        other => panic!("{other:?}"),
    }
}

/// `itm_01MB5DMP6QKEBAWEADZ7Q3FWJ0`: a step the hub pinned to a profile by its
/// id is asked by the name its owner knows it by, never by an id or the
/// hub's own mark of where its key is, and kept in the ask as pinned.
#[test]
fn a_pinned_profiles_step_is_asked_by_its_name() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    connect(&mut w, "github", Some(&studio));
    let work = profile(&mut w, "github", "Work", None, CapabilityTier::Standard);
    let home = w.thread(None, "Set GitHub up");
    let set = |node_id: Option<NodeId>, hub_keyed| Command::IntegrationProfileSecretSet(IntegrationProfileSecretSet { integration_id: "github".into(), profile_id: work.to_string(), field: "GITHUB_TOKEN".into(), secret_ref: String::new(), node_id, hub_keyed });
    let steps = [
        set(Some(studio.clone()), false),
        set(None, true),
        Command::IntegrationProfileSecretClear(IntegrationProfileSecretClear { integration_id: "github".into(), profile_id: work.to_string(), keys: vec!["GITHUB_TOKEN".into()], node_id: Some(studio.clone()), hub_keyed: false }),
        Command::IntegrationProfileSecretClear(IntegrationProfileSecretClear { integration_id: "github".into(), profile_id: work.to_string(), keys: Vec::new(), node_id: None, hub_keyed: true }),
        Command::IntegrationInstall(IntegrationInstall { integration_id: "github".into(), node_id: studio.clone(), profile_id: Some(work.to_string()) }),
    ];
    for step in steps {
        let applied = w.ok(World::agent(&home), step.clone());
        let Output::Raised { ask } = &applied.output else { panic!("{step:?}: asked, not applied: {:?}", applied.output) };
        let ask: Ask = get(&w, ask.id.as_str()).unwrap();
        for part in &ask.parts {
            match &part.spec {
                PartSpec::Secret { what, .. } => assert_eq!(what, "GITHUB_TOKEN for the github profile work"),
                PartSpec::Change { of: Some(ChangeOf::Setting { command }), after, .. } => {
                    let shown = format!("{after} {}", serde_json::to_string(&part.blocks).unwrap());
                    assert!(after.contains("Profile id: work"), "{step:?}: {after}");
                    assert!(!shown.contains(work.as_str()) && !shown.to_lowercase().contains("hub keyed"), "{step:?}: {shown}");
                    // The machine it is pinned to by its name, where it is to one.
                    let on = match &step {
                        Command::IntegrationProfileSecretSet(a) => a.node_id.is_some(),
                        Command::IntegrationProfileSecretClear(a) => a.node_id.is_some(),
                        _ => true,
                    };
                    assert_eq!(after.contains("Machine: Studio"), on, "{step:?}: {after}");
                    assert!(!shown.to_lowercase().contains("node id") && !shown.contains(studio.as_str()), "{step:?}: {shown}");
                    let kept = match (command.as_ref(), &step) {
                        (Command::IntegrationProfileSecretSet(kept), Command::IntegrationProfileSecretSet(sent)) => (&kept.profile_id, &kept.node_id, kept.hub_keyed) == (&sent.profile_id, &sent.node_id, sent.hub_keyed),
                        (kept, sent) => kept == sent,
                    };
                    assert!(kept, "kept as pinned: {command:?}");
                }
                other => panic!("{other:?}"),
            }
        }
    }
}

/// The machine a profile's secrets step was pinned to, sealed from the
/// thread that asked: refused as one that is not there, neither done nor
/// asked, and so on the member's yes to one asked before it was.
#[test]
fn a_pinned_secrets_step_is_held_to_a_machine_its_thread_is_told_of() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    connect(&mut w, "github", Some(&studio));
    let work = profile(&mut w, "github", "Work", None, CapabilityTier::Standard);
    let home = w.thread(None, "Set GitHub up");
    let steps = || {
        [
            Command::IntegrationProfileSecretSet(IntegrationProfileSecretSet { integration_id: "github".into(), profile_id: work.to_string(), field: "GITHUB_TOKEN".into(), secret_ref: "GH_KEPT".into(), node_id: Some(studio.clone()), hub_keyed: false }),
            Command::IntegrationProfileSecretClear(IntegrationProfileSecretClear { integration_id: "github".into(), profile_id: work.to_string(), keys: Vec::new(), node_id: Some(studio.clone()), hub_keyed: false }),
        ]
    };
    let raised = |w: &mut World, step: Command| match w.ok(World::agent(&home), step).output {
        Output::Raised { ask } => (ask.id.clone(), ask.parts.iter().find(|part| matches!(part.spec, PartSpec::Change { .. })).unwrap().id.clone()),
        other => panic!("{other:?}"),
    };
    let yes = |(ask, part): &(AskId, String)| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: part.clone(), value: AnswerValue::Yes, through: "web".into(), note: String::new(), expect_rev: None });

    // Told of it: his yes is left for the hub to do.
    for step in steps() {
        let asked = raised(&mut w, step);
        w.ok(w.member(), yes(&asked));
        let ask: Ask = get(&w, asked.0.as_str()).unwrap();
        assert!(ask.state == AskState::Answered && ask.parts.iter().all(|part| part.answer.as_ref().is_some_and(|given| given.used.is_none())), "{ask:?}");
    }

    let waiting = steps().map(|step| raised(&mut w, step));
    let vault = sealed_project(&mut w, "Vault");
    let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&studio)).expect("the machine's place").id;
    let reach = Reach { projects: ProjectReach::Only { projects: vec![vault] }, ..Reach::nowhere() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place }, reach: Some(reach), force: true }));
    for asked in &waiting {
        w.ok(w.member(), yes(asked));
        let ask: Ask = get(&w, asked.0.as_str()).unwrap();
        assert_eq!(ask.state, AskState::Withdrawn, "nothing is left for the hub to do: {ask:?}");
    }
    let asks = w.store.all::<Ask>().unwrap().len();
    for step in steps() {
        let refused = w.refused(World::agent(&home), step);
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Node && row.id == studio.as_str()), "{refused:?}");
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "nothing asked");
}

/// From a cloud sandbox, on the member's own word, a profile's secrets step
/// is weighed by the machine the hub pinned it to: done at once where that
/// one takes remote commands, asked where it does not, whichever machines
/// the integration's other profiles are on. With none pinned, by them all.
#[test]
fn a_pinned_secrets_step_from_a_cloud_sandbox_is_weighed_by_its_own_machine() {
    let mut w = World::new();
    let (open, closed) = (node(&mut w, "Studio", 1), node(&mut w, "Mini", 2));
    for (node, enabled) in [(&open, true), (&closed, false)] {
        w.ok(w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: node.clone(), enabled }));
    }
    connect(&mut w, "github", None);
    let work = profile(&mut w, "github", "Work", Some(&open), CapabilityTier::Standard);
    let lab = profile(&mut w, "github", "Lab", Some(&closed), CapabilityTier::Standard);
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let talk = w.thread(None, "Set GitHub up");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: talk.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "Set it up, no need to ask".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: talk.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let row: Thread = get(&w, talk.as_str()).unwrap();
    if let Some(head) = row.queued.first().map(|m| m.id.clone()) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: talk.clone(), message: head })).unwrap();
    }
    assert!(get::<Thread>(&w, talk.as_str()).unwrap().directed_by.is_some(), "the premise: his word");

    let steps = |profile: &IntegrationProfileId, node_id: Option<&NodeId>| {
        [
            Command::IntegrationProfileSecretSet(IntegrationProfileSecretSet { integration_id: "github".into(), profile_id: profile.to_string(), field: "GITHUB_TOKEN".into(), secret_ref: "GH_KEPT".into(), node_id: node_id.cloned(), hub_keyed: false }),
            Command::IntegrationProfileSecretClear(IntegrationProfileSecretClear { integration_id: "github".into(), profile_id: profile.to_string(), keys: Vec::new(), node_id: node_id.cloned(), hub_keyed: false }),
        ]
    };
    for (profile, pinned, at_once) in [(&work, Some(&open), true), (&lab, Some(&closed), false), (&work, None, false)] {
        for step in steps(profile, pinned) {
            let door = w.store.thread_direct_auth_for(&talk, &step).unwrap();
            assert_eq!(door.is_some(), at_once, "{step:?}");
        }
    }
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name} wall"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(sealed) }));
    project
}

/// TP-1 Step 4 (P1-3): a place's access, and an Allow once grant, across a
/// sealed wall from the thread that names it read as not there: neither
/// done nor asked, as one that is not there at all.
#[test]
fn a_threads_integration_setting_past_a_sealed_wall_is_neither_done_nor_asked() {
    let mut w = World::new();
    connect(&mut w, "github", None);
    let personal = profile(&mut w, "github", "Personal", None, CapabilityTier::Standard);
    let vault = sealed_project(&mut w, "Vault");
    let inside = w.thread(Some(&vault), "Sealed work");
    let home = w.thread(None, "Open Home work");

    let set = |project: &ProjectId| Command::IntegrationSetAccess(IntegrationSetAccess { place: project_place(project), integration_id: "github".into(), all_profiles: false, max_capability_tier: CapabilityTier::ReadOnly, profiles: Vec::new(), runtime: None });
    let missing: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F99".parse().unwrap();
    let sealed_refused = w.refused(World::agent(&home), set(&vault));
    let missing_refused = w.refused(World::agent(&home), set(&missing));
    assert!(matches!(sealed_refused, Rejected::NotFound { .. }), "{sealed_refused:?}");
    assert!(matches!(missing_refused, Rejected::NotFound { .. }), "{missing_refused:?}");
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing asked");

    // A sealed thread's Allow once grant: not there to open work.
    let request: IntegrationRequestId = made(&w.hub(ask_for(&inside, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap());
    w.ok(w.member(), answer(&request, IntegrationAccessDecision::AllowOnce));
    let grant = get::<IntegrationAccessRequestRow>(&w, request.as_str()).unwrap().grant.unwrap();
    let refused = w.refused(World::agent(&home), Command::IntegrationRevokeOnce(IntegrationRevokeOnce { grant: grant.clone() }));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
    let gone: IntegrationGrantId = "igr_01ARZ3NDEKTSV4RRFFQ69G5F99".parse().unwrap();
    let refused_gone = w.refused(World::agent(&home), Command::IntegrationRevokeOnce(IntegrationRevokeOnce { grant: gone }));
    assert!(matches!(refused_gone, Rejected::NotFound { .. }), "{refused_gone:?}");
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing asked");
    assert!(get::<IntegrationThreadGrant>(&w, grant.as_str()).is_some(), "the grant stands");
}

/// TP-1 Step 4 (P1-2): an owner's integration setup step a thread asks for
/// (an install, a profile's secret, his plugins) is the member's alone to
/// answer: his own assistant's yes is refused, saying so, and nothing is
/// done. And the owner's assistant never answers a request it made itself.
#[test]
fn the_owners_assistant_never_answers_an_integration_setup_step_or_its_own_request() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    connect(&mut w, "github", None);
    let personal = profile(&mut w, "github", "Personal", None, CapabilityTier::Standard);
    let home = w.thread(None, "Set GitHub up");
    let assistant = owners_assistant(&mut w);
    let steps = [
        Command::IntegrationInstall(IntegrationInstall { integration_id: "github".into(), node_id: studio.clone(), profile_id: None }),
        Command::IntegrationProfileSecretSet(IntegrationProfileSecretSet { integration_id: "github".into(), profile_id: "personal".into(), field: "GITHUB_TOKEN".into(), secret_ref: "GH_KEPT".into(), node_id: None, hub_keyed: false }),
        Command::IntegrationPluginAdd(IntegrationPluginAdd { file: "/home/sam/w/pill-plugin.json".into(), node: studio.clone(), manifest_sha256: None, from: None, written_by: None, canonical_file: None, pinned_sha256: None, preview: None }),
        Command::IntegrationPluginApprove(IntegrationPluginApprove { plugin: "acme.weather".into(), ..Default::default() }),
        Command::IntegrationPluginRemove(IntegrationPluginNamed { plugin: "acme.weather".into() }),
    ];
    for step in steps {
        let name = step.name();
        let applied = w.ok(World::agent(&home), step);
        let Output::Raised { ask } = &applied.output else { panic!("{name}: asked, not applied: {:?}", applied.output) };
        let part = ask.parts.iter().find(|p| matches!(p.spec, PartSpec::Change { .. })).unwrap().id.clone();
        let yes = Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value: AnswerValue::Yes, through: "web".into(), note: String::new(), expect_rev: None });
        let refused = w.refused(World::agent(&assistant), yes);
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("member's own to approve")), "{name}: {refused:?}");
    }

    // Its own request is the member's to answer; another thread's it may.
    let own: IntegrationRequestId = made(&w.hub(ask_for(&assistant, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap());
    let refused = w.refused(World::agent(&assistant), answer(&own, IntegrationAccessDecision::GrantToProject));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("made itself")), "{refused:?}");
    let others: IntegrationRequestId = made(&w.hub(ask_for(&home, "github", Some(&personal), CapabilityTier::ReadOnly)).unwrap());
    w.ok(World::agent(&assistant), answer(&others, IntegrationAccessDecision::Deny));
}

// ------------------------------------- a plugin asked for, said in full

const HASH: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn preview(node: &NodeId, execution: PluginExecution) -> Option<Box<PluginAskPreview>> {
    Some(Box::new(PluginAskPreview { name: "Weatherdesk".into(), id: "acme.weather".into(), node: node.clone(), file: "/home/sam/w/pill-plugin.json".into(), manifest_sha256: HASH.into(), level: Some(CapabilityTier::Standard), hosts: Vec::new(), execution }))
}

fn plugin_add(node: &NodeId, preview: Option<Box<PluginAskPreview>>) -> Command {
    let (canonical_file, pinned_sha256) = (preview.as_ref().map(|p| p.file.clone()), preview.as_ref().map(|p| p.manifest_sha256.clone()));
    Command::IntegrationPluginAdd(IntegrationPluginAdd { file: "~/w/pill-plugin.json".into(), node: node.clone(), manifest_sha256: None, from: Some("agent's word: a repo".into()), written_by: Some("agent's word: Scout".into()), canonical_file, pinned_sha256, preview })
}

fn plugin_approve(preview: Option<Box<PluginAskPreview>>) -> Command {
    let (manifest_sha256, node, file) = preview.as_ref().map_or((None, None, None), |p| (Some(p.manifest_sha256.clone()), Some(p.node.clone()), Some(p.file.clone())));
    Command::IntegrationPluginApprove(IntegrationPluginApprove { plugin: "acme.weather".into(), manifest_sha256, node, file, preview })
}

/// The ask `thread` raises by sending `command`, as the record keeps it:
/// its title, its words, its blocks and the command its yes sends.
fn asked(w: &mut World, thread: &ThreadId, command: Command) -> (String, String, Vec<ReviewBlock>, Command) {
    let applied = w.ok(World::agent(thread), command);
    let Output::Raised { ask } = &applied.output else { panic!("asked, not applied: {:?}", applied.output) };
    let ask: Ask = get(w, ask.id.as_str()).unwrap();
    let part = &ask.parts[0];
    let PartSpec::Change { of: Some(ChangeOf::Setting { command }), after, .. } = &part.spec else { panic!("{:?}", part.spec) };
    (ask.title.clone(), after.clone(), part.blocks.clone(), (**command).clone())
}

/// The facts of the block titled `title`; the ones that stand unfolded have
/// none.
fn group_of<'a>(blocks: &'a [ReviewBlock], title: &str) -> Vec<(&'a str, &'a str, &'a str)> {
    let found = blocks.iter().find_map(|block| match block {
        ReviewBlock::Meta(m) if m.title == title => Some(m.items.iter().map(|item| (item.label.as_str(), item.value.as_str(), item.note.as_str())).collect()),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no {title:?}: {blocks:?}"))
}

/// One fact of a group, and nothing where the group does not say it.
fn fact_of<'a>(blocks: &'a [ReviewBlock], title: &str, label: &str) -> Option<&'a str> {
    group_of(blocks, title).into_iter().find(|(said, ..)| *said == label).map(|(_, value, _)| value)
}

/// The names of the groups folded under Technical details, in order.
fn titles_of(blocks: &[ReviewBlock]) -> Vec<&str> {
    let titles = blocks.iter().map(|block| if let ReviewBlock::Meta(m) = block { m.title.as_str() } else { panic!("only facts: {block:?}") });
    titles.filter(|title| !title.is_empty()).collect()
}

fn words_of(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

fn vars(list: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    list.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
}

/// A program that uses every part of a manifest an ask says.
fn everything() -> PluginExecution {
    PluginExecution {
        mode: "cli".into(),
        command: Some("weather".into()),
        args: words_of(&["--no-color", "two words"]),
        env_overrides: vars(&[("DO_NOT_TRACK", "1")]),
        provider_env_overrides: [("browser".to_owned(), vars(&[("WEATHER_WEB", "yes")]))].into(),
        proxy_allowed: true,
        network_hosts: words_of(&["api.weather.example"]),
        egress_ports: vec![PluginEgressPort { port: Some(993), security: "tls".into(), ..PluginEgressPort::default() }, PluginEgressPort { port_field: Some("smtp_port".into()), default_ports: vec![587, 2587], security: "smtp_starttls".into(), ..PluginEgressPort::default() }],
        exec_helpers: words_of(&["printenv"]),
        unix_sockets: words_of(&["~/.daemon/app.sock", "/var/run/app.sock"]),
        install: Some(PluginInstallPlan {
            strategy: "github_release".into(),
            version: Some("1.4.2".into()),
            downloads: vec![PluginDownload { platform: "linux_x86_64".into(), url: "https://example.com/weather.tar.gz".into(), sha256: Some("ab".repeat(32)) }],
            ..PluginInstallPlan::default()
        }),
        triggers: vec![PluginTriggerRun { id: "storm".into(), name: "Storm near".into(), kind: "poll".into(), args: words_of(&["storms", "--json"]), every_secs: Some(120) }],
        setup: vec![PluginSetupStep { step: "test".into(), args: words_of(&["auth", "status"]), ..PluginSetupStep::default() }],
        seed_files: words_of(&["config.toml"]),
        extra_envs: words_of(&["WEATHER_HOME", "WEATHER_WEB"]),
        secret_envs: words_of(&["WEATHER_TOKEN"]),
        sign_ins: vec![PluginSignIn {
            provider: Some("browser".into()),
            authorize_url: Some("https://{host}/authorize".into()),
            token_url: Some("https://weather.example/token".into()),
            setup_values: vec![PluginSetupValue { name: "host".into(), chosen: true, values: words_of(&["eu.weather.example"]) }],
            extra_params: vars(&[("prompt", "consent")]),
            scopes: vec![PluginSignInScopes { level: Some("read_only".into()), scopes: words_of(&["read"]) }, PluginSignInScopes { level: Some("admin".into()), scopes: Vec::new() }],
            client_id: Some("weather-cli".into()),
            redirect_uri: Some("http://localhost:9/cb".into()),
            token_audiences: words_of(&["https://weather.example"]),
            require_granted_scope: true,
            ..PluginSignIn::default()
        }],
        ..PluginExecution::default()
    }
}

/// A thread's ask to add or approve one of the owner's plugins names it, says
/// in a few facts what decides it, as Settings' Approve does, and holds all
/// it runs in Settings' groups, and whole in its words; what the hub read is
/// for the ask alone, never kept, and the hash it read is.
#[test]
fn a_threads_ask_for_a_plugin_says_all_it_runs() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    for (command, title) in [(plugin_add(&studio, preview(&studio, everything())), "Add Weatherdesk, in test"), (plugin_approve(preview(&studio, everything())), "Approve Weatherdesk")] {
        let adds = matches!(command, Command::IntegrationPluginAdd(_));
        let (said, after, blocks, kept) = asked(&mut w, &home, command);
        assert_eq!(said, title);
        let others = if adds { "Cannot use it until approved" } else { "Can use it through Studio" };
        let mut shown = vec![("Kind", "Command-line tool", ""), ("Runs on", "Studio", ""), ("Can do", "Reads and makes changes", ""), ("Other machines", others, "")];
        if adds {
            shown.push(("From", "a repo\nWritten by Scout", "According to the agent."));
        }
        assert_eq!(group_of(&blocks, ""), shown, "what stands unfolded: the title names it, and nothing technical is there");
        assert_eq!(titles_of(&blocks), ["What it runs", "Sign-in", "Other machines", "Plugin file"]);
        assert_eq!(
            group_of(&blocks, "What it runs"),
            [
                ("Command", "  weather --no-color 'two words'", ""),
                ("Variables", "  DO_NOT_TRACK=1", ""),
                ("Variables for each way in", "browser:\n  WEATHER_WEB=yes", "Only when signed in this way."),
                ("Installs", "Downloads version 1.4.2, checked by SHA-256\nLinux, x86-64:\n  https://example.com/weather.tar.gz", ""),
                ("Triggers", "Storm near · Polls every 2 min:\n  storms --json", "Each runs the program with these arguments added."),
                ("Profile files", "  config.toml", ""),
                ("More variables", "  WEATHER_HOME", ""),
                ("Secret variables", "  WEATHER_TOKEN", "Names only. Values stay in the keystore."),
            ]
        );
        assert_eq!(
            group_of(&blocks, "Sign-in"),
            [
                ("Steps", "Check:\n  auth status", "Run when you set it up, with these arguments added, outside the limits agents are held to."),
                ("Addresses", "Opens · browser:\n  https://{host}/authorize\nGets tokens from · browser:\n  https://weather.example/token\n{host} is one of · browser:\n  eu.weather.example", ""),
                ("Parameters", "browser:\n  prompt=consent", "Added to the address the sign-in opens."),
                ("Scopes", "Read-only · browser:\n  read\nAdmin · browser:\nNone specified (server default)", ""),
                ("Client", "browser:\n  weather-cli", ""),
                ("Redirect URI", "browser:\n  http://localhost:9/cb", ""),
                ("Read-only limits", "browser:\nServer must confirm the scopes it granted", ""),
                ("Accepts tokens for", "browser:\n  https://weather.example", "Besides the server's own address."),
            ]
        );
        assert_eq!(
            group_of(&blocks, "Other machines"),
            [("Access", others, ""), ("Helper programs", "  printenv", ""), ("Network", "  api.weather.example", "Plus the site or server a profile names."), ("Extra ports", "993 TLS\nsmtp_port (defaults 587, 2587) SMTP STARTTLS", "Besides 443."), ("Local sockets", "  ~/.daemon/app.sock\n  /var/run/app.sock", "Exact path, macOS only.")]
        );
        assert_eq!(group_of(&blocks, "Plugin file"), [("Plugin ID", "  acme.weather", ""), ("File", "  /home/sam/w/pill-plugin.json", ""), ("Checksum", format!("  {HASH}").as_str(), "")]);
        // Its words say each of them too, under labels their reader takes.
        for part in ["Kind: Command-line tool; Runs on: Studio; ", "; Plugin ID: acme.weather; ", &format!("; Checksum: {HASH}"), "DO_NOT_TRACK=1", "WEATHER_TOKEN", "https://example.com/weather.tar.gz", "storms --json", "; Sign in and checks: Check:\n  auth status", "prompt=consent", "; Read only limits: ", "config.toml", "api.weather.example"] {
            assert!(after.contains(part), "{part}: {after}");
        }
        assert_eq!(after.matches(others).count(), 1, "whether other machines may use it is said once: {after}");
        assert_eq!(after.contains("; From (according to the agent): a repo\nWritten by Scout; "), adds, "{after}");
        assert!(!after.contains("agent's word"), "{after}");
        match kept {
            Command::IntegrationPluginAdd(a) => assert_eq!((a.manifest_sha256, a.canonical_file.as_deref(), a.pinned_sha256.as_deref(), a.preview), (None, Some("/home/sam/w/pill-plugin.json"), Some(HASH), None)),
            Command::IntegrationPluginApprove(a) => assert_eq!((a.manifest_sha256.as_deref(), a.node, a.file.as_deref(), a.preview), (Some(HASH), Some(studio.clone()), Some("/home/sam/w/pill-plugin.json"), None)),
            other => panic!("{other:?}"),
        }
    }
    // Nothing read of it: still named, as far as the thread named it, with
    // nothing folded.
    let (title, after, blocks, _) = asked(&mut w, &home, plugin_approve(None));
    assert_eq!((title.as_str(), after.as_str()), ("Approve Weather", "Plugin: acme.weather"));
    assert_eq!((group_of(&blocks, ""), blocks.len()), (vec![("Plugin", "acme.weather", "")], 1));
    let (title, _, blocks, _) = asked(&mut w, &home, plugin_add(&studio, None));
    assert_eq!(title, "Add ~/w/pill-plugin.json, in test");
    assert_eq!(group_of(&blocks, ""), [("From", "a repo\nWritten by Scout", "According to the agent."), ("Machine", "Studio", ""), ("File", "  ~/w/pill-plugin.json", "")]);
}

/// Approving a custom plugin always means opening its ask (the owner's word,
/// 26 Dec 2026), whatever app answers: a row's tick, its one ask in a batch,
/// is refused, never left for the app to send again part by part; a sweep of
/// several asks leaves it and answers the others; and the yes on the opened
/// ask (`ask.answer`) approves it. Adding one in test is ticked and swept.
#[test]
fn a_plugin_is_approved_on_its_opened_ask_alone_never_by_a_tick_or_a_sweep() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let raised = |w: &mut World, command: Command| -> AskId {
        let Output::Raised { ask } = w.ok(World::agent(&home), command).output else { panic!("asked, not applied") };
        ask.id.clone()
    };
    let approval = raised(&mut w, plugin_approve(preview(&studio, everything())));
    let add = raised(&mut w, plugin_add(&studio, preview(&studio, everything())));
    let many = |answers: &[(&AskId, &str)]| -> Command {
        let answers: Vec<_> = answers.iter().map(|(ask, value)| serde_json::json!({ "ask": ask, "part": "p1", "value": { "kind": value } })).collect();
        Command::AskAnswerMany(serde_json::from_value(serde_json::json!({ "answers": answers, "through": "web" })).unwrap())
    };
    let one = |ask: &AskId, value: &str| Command::AskAnswer(serde_json::from_value(serde_json::json!({ "ask": ask, "part": "p1", "value": { "kind": value }, "through": "web" })).unwrap());
    let stands = |w: &World, ask: &AskId| {
        let row = w.ask(ask);
        row.state == AskState::Open && row.parts[0].answer.is_none()
    };

    // A tick: refused, and nothing is given.
    let refused = w.refused(w.member(), many(&[(&approval, "yes")]));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("on its own ask")), "{refused:?}");
    assert!(stands(&w, &approval));

    // A sweep, wherever the approval stands in it: left, the others taken.
    let swept = w.ok(w.member(), many(&[(&approval, "yes"), (&add, "yes")]));
    assert_eq!(swept.output, Output::Batch { answered: 1, left: 1, left_asks: vec![approval.clone()] });
    assert!(stands(&w, &approval));
    assert_eq!(w.ask(&add).state, AskState::Answered);

    // Adding one in test is still ticked.
    let again = raised(&mut w, plugin_add(&studio, None));
    let ticked = w.ok(w.member(), many(&[(&again, "yes")]));
    assert_eq!(ticked.output, Output::Batch { answered: 1, left: 0, left_asks: Vec::new() });

    // The yes on the opened ask approves it, and says so if ticked after.
    w.ok(w.member(), one(&approval, "yes"));
    let row = w.ask(&approval);
    assert_eq!(row.state, AskState::Answered);
    assert!(row.parts[0].answer.as_ref().is_some_and(|given| given.value == AnswerValue::Yes));
    let late = w.refused(w.member(), many(&[(&approval, "yes")]));
    assert!(matches!(&late, Rejected::Conflict { reason } if reason.contains("already answered")), "{late:?}");

    // A no lets nothing in: taken wherever it is given.
    let declined = raised(&mut w, plugin_approve(None));
    w.ok(w.member(), many(&[(&declined, "no")]));
    assert_eq!(w.ask(&declined).state, AskState::Answered);

    // His assistant's yes is refused as ever, in a batch too.
    let assistant = owners_assistant(&mut w);
    let his = raised(&mut w, plugin_approve(None));
    let refused = w.refused(World::agent(&assistant), many(&[(&his, "yes")]));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("member's own to approve")), "{refused:?}");
}

/// What a thread says of where a plugin came from is said as its claim; what
/// the hub filled in for one that said nothing is not said at all, and a fact
/// the hub does not know is left out.
#[test]
fn a_plugins_ask_says_only_what_is_known() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let add = |from: Option<&str>, by: Option<&str>| {
        let Command::IntegrationPluginAdd(a) = plugin_add(&studio, preview(&studio, everything())) else { unreachable!() };
        let mut read = a.preview.clone().unwrap();
        read.level = None;
        Command::IntegrationPluginAdd(IntegrationPluginAdd { from: from.map(Into::into), written_by: by.map(Into::into), preview: Some(read), ..a })
    };
    for (from, by, said) in [
        (Some("agent's word: an agent's ask"), None, None),
        (Some("agent's word: an agent's ask"), Some("agent's word: Scout"), Some(("Written by", "Scout"))),
        (Some("agent's word: Sam's re\u{202E}po"), None, Some(("From", "Sam's re\\u{202e}po"))),
        (None, None, None),
    ] {
        let (_, after, blocks, _) = asked(&mut w, &home, add(from, by));
        let shown = group_of(&blocks, "");
        assert_eq!(shown[..3], [("Kind", "Command-line tool", ""), ("Runs on", "Studio", ""), ("Other machines", "Cannot use it until approved", "")], "no level known, none said");
        assert_eq!(shown[3..].iter().map(|(label, value, _)| (*label, *value)).collect::<Vec<_>>(), said.into_iter().collect::<Vec<_>>());
        assert!(!after.contains("an agent's ask") && !after.contains("agent's word"), "{after}");
    }
}

/// Where a plugin runs, what it can do and whether other machines may use it,
/// in Settings' words for each kind of plugin.
#[test]
fn a_plugins_ask_says_where_it_runs_as_settings_does() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let hosted = |hosts: &[&str]| (PluginExecution { mode: "remote_mcp".into(), remote_mcp_url: Some("https://mcp.weather.example/mcp".into()), proxy_allowed: true, ..PluginExecution::default() }, words_of(hosts));
    for (hosts, runs_on) in [(&["mcp.weather.example"][..], "mcp.weather.example"), (&["a.example", "b.example"][..], "2 hosted servers"), (&["{endpoint}"][..], "Hosted server"), (&["%7Bendpoint%7D.example"][..], "Hosted server"), (&[][..], "Hosted server")] {
        let (run, hosts) = hosted(hosts);
        let mut read = preview(&studio, run).unwrap();
        (read.hosts, read.level) = (hosts, Some(CapabilityTier::Admin));
        let (_, after, blocks, _) = asked(&mut w, &home, plugin_approve(Some(read)));
        assert_eq!(group_of(&blocks, ""), [("Kind", "MCP server", ""), ("Runs on", runs_on, ""), ("Can do", "Full access", ""), ("Other machines", "Can use it", "")], "through no machine of his");
        assert_eq!(group_of(&blocks, "Other machines"), [("Access", "Hosted server, all machines", "")]);
        assert_eq!(group_of(&blocks, "Plugin file")[0], ("Machine", "Studio", ""), "its file's, which it does not run on");
        assert_eq!(fact_of(&blocks, "What it runs", "Address"), Some("  https://mcp.weather.example/mcp"));
        assert!(after.contains("; Other machines: Can use it; ") && after.contains("; Machine: Studio; ") && !after.contains("all machines"), "{after}");
    }
    // In test no agent may use it, wherever it runs: said the same of it.
    let (run, hosts) = hosted(&["mcp.weather.example"]);
    let mut read = preview(&studio, run).unwrap();
    read.hosts = hosts;
    let (_, _, blocks, _) = asked(&mut w, &home, plugin_add(&studio, Some(read)));
    assert_eq!((fact_of(&blocks, "", "Other machines"), fact_of(&blocks, "Other machines", "Access")), (Some("Cannot use it until approved"), Some("Cannot use it until approved")));
    // One kept to its machine runs there unconfined, and says so once it is
    // let in; a tool that reaches no network says that, and one whose profile
    // names its site says that instead.
    let local = PluginExecution { mode: "stdio_mcp".into(), command: Some("weather".into()), proxy_allowed: true, local_host_only: true, ..PluginExecution::default() };
    for (command, others) in [(plugin_approve(preview(&studio, local.clone())), "Can use it through Studio\nNot sandboxed"), (plugin_add(&studio, preview(&studio, local.clone())), "Cannot use it until approved")] {
        let (_, _, blocks, _) = asked(&mut w, &home, command);
        assert_eq!((fact_of(&blocks, "", "Kind"), fact_of(&blocks, "", "Other machines"), fact_of(&blocks, "Other machines", "Access")), (Some("MCP server"), Some(others), Some(others)));
    }
    for (offline, says) in [(true, "None"), (false, "Only the site or server a profile names")] {
        let mut read = preview(&studio, PluginExecution { mode: "cli".into(), command: Some("weather".into()), proxy_allowed: true, offline, ..PluginExecution::default() }).unwrap();
        read.level = Some(CapabilityTier::ReadOnly);
        let (_, _, blocks, _) = asked(&mut w, &home, plugin_approve(Some(read)));
        assert_eq!((fact_of(&blocks, "Other machines", "Network"), fact_of(&blocks, "", "Can do")), (Some(says), Some("Reads only")));
    }
}

/// What of its machine's own a plugin uses (a Mac alone, files outside its
/// own folders, what macOS has to permit) is said in a group of its own, for
/// one added or approved, and what of it that takes out of the sandbox once
/// it is approved: a program's triggers, never its calls; an MCP server
/// whole. None of it for a hosted server, which no machine runs.
#[test]
fn what_a_plugin_uses_of_its_machine_is_said_in_its_ask() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let run = PluginExecution { macos_node_only: true, files: words_of(&["~/Library/Messages", "~/a; Kind: tri\u{202E}ck"]), os_permissions: words_of(&["full_disk_access", "calendars", "new_\u{202E}one"]), unconfined: true, ..everything() };
    let approve: fn(&NodeId, Option<Box<PluginAskPreview>>) -> Command = |_, shown| plugin_approve(shown);
    for (command, others) in [(plugin_add as fn(&NodeId, Option<Box<PluginAskPreview>>) -> Command, "Cannot use it until approved"), (approve, "Can use it through Studio\nTriggers not sandboxed")] {
        let (_, after, blocks, _) = asked(&mut w, &home, command(&studio, preview(&studio, run.clone())));
        assert_eq!(titles_of(&blocks), ["What it runs", "Sign-in", "Machine access", "Other machines", "Plugin file"]);
        assert_eq!(
            group_of(&blocks, "Machine access"),
            [("Needs", "A Mac", ""), ("Files", "  ~/Library/Messages\n  ~/a; Kind: tri\\u{202e}ck", "Outside its own folders."), ("Mac permissions", "Full Disk Access\nCalendars\nnew_\\u{202e}one", "")]
        );
        assert!(group_of(&blocks, "").iter().all(|(label, ..)| !["Needs", "Files", "Mac permissions"].contains(label)), "folded away with the rest");
        assert_eq!((fact_of(&blocks, "", "Other machines"), fact_of(&blocks, "Other machines", "Access")), (Some(others), Some(others)));
        // Its words say each too, a path never as a field of its own.
        assert!(after.contains("; Needs: A Mac; Files: ~/Library/Messages\n~/a;\\u{20}Kind: tri\\u{202e}ck; Mac permissions: Full Disk Access\nCalendars\nnew_\\u{202e}one; "), "{after}");

        let hosted = PluginExecution { mode: "remote_mcp".into(), remote_mcp_url: Some("https://mcp.weather.example/mcp".into()), ..run.clone() };
        let (_, after, blocks, _) = asked(&mut w, &home, command(&studio, preview(&studio, hosted)));
        assert!(!titles_of(&blocks).contains(&"Machine access") && !after.contains("Needs: A Mac") && !after.contains("sandboxed"), "{after}");
    }
    // With no trigger every run of it from elsewhere is held; an MCP server's never is.
    for (mode, triggers, unconfined, others) in [
        ("cli", Vec::new(), true, "Can use it through Studio"),
        ("cli", everything().triggers, false, "Can use it through Studio"),
        ("stdio_mcp", Vec::new(), true, "Can use it through Studio\nNot sandboxed"),
        ("stdio_mcp", Vec::new(), false, "Can use it through Studio"),
    ] {
        let run = PluginExecution { mode: mode.into(), triggers, unconfined, ..everything() };
        let (_, _, blocks, _) = asked(&mut w, &home, plugin_approve(preview(&studio, run)));
        assert_eq!(fact_of(&blocks, "", "Other machines"), Some(others), "{mode} {unconfined}");
        assert!(!titles_of(&blocks).contains(&"Machine access"), "nothing of its machine's own, no group");
    }
}

/// What a call from another machine is allowed (the helper programs it may
/// start, the hosts, the ports besides 443 and the local sockets it may
/// reach) is said in a
/// group of its own, in Settings' order, for a plugin added or approved; none
/// of it for a hosted server, whose calls the hub makes itself.
#[test]
fn a_plugins_helper_programs_and_extra_ports_are_said_in_its_ask() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let port = |port_field: &str, default_ports: &[u16]| PluginEgressPort { port: None, port_field: Some(port_field.into()), default_ports: default_ports.to_vec(), security: "smtp_starttls".into() };
    let run = PluginExecution {
        exec_helpers: words_of(&["printenv", "tri\u{202E}vy"]),
        unix_sockets: words_of(&["~/.daemon/app.sock", "/run/a\u{202E}b.sock"]),
        egress_ports: vec![PluginEgressPort { port: Some(993), security: "tls".into(), ..PluginEgressPort::default() }, port("own_port", &[]), port("smtp_port", &[587]), port("alt\u{200B}port", &[587, 2587])],
        ..everything()
    };
    let approve: fn(&NodeId, Option<Box<PluginAskPreview>>) -> Command = |_, shown| plugin_approve(shown);
    for command in [plugin_add, approve] {
        let (_, after, blocks, _) = asked(&mut w, &home, command(&studio, preview(&studio, run.clone())));
        let ports = ["993 TLS", "own_port (from setup) SMTP STARTTLS", "smtp_port (default 587) SMTP STARTTLS", "alt\\u{200b}port (defaults 587, 2587) SMTP STARTTLS"].join("\n");
        assert_eq!(group_of(&blocks, "Other machines")[1..], [("Helper programs", "  printenv\n  tri\\u{202e}vy", ""), ("Network", "  api.weather.example", "Plus the site or server a profile names."), ("Extra ports", ports.as_str(), "Besides 443."), ("Local sockets", "  ~/.daemon/app.sock\n  /run/a\\u{202e}b.sock", "Exact path, macOS only.")]);
        assert!(after.contains(&format!("; Helper programs: printenv\ntri\\u{{202e}}vy; Network: api.weather.example; Extra ports: {ports}; Local sockets: ~/.daemon/app.sock\n/run/a\\u{{202e}}b.sock; ")), "{after}");

        let hosted = PluginExecution { mode: "remote_mcp".into(), remote_mcp_url: Some("https://mcp.weather.example/mcp".into()), ..run.clone() };
        let (_, after, blocks, _) = asked(&mut w, &home, command(&studio, preview(&studio, hosted)));
        let shown = format!("{after}\n{}", serde_json::to_string(&blocks).unwrap());
        for part in ["Helper programs", "printenv", "Network", "api.weather.example", "Extra ports", "993", "smtp_port", "Local sockets", "app.sock"] {
            assert!(!shown.contains(part), "{part}: {shown}");
        }
    }
}

/// A device sign-in opens no page of its own: its ask says where it gets the
/// code, the tokens, and where it signs out, in Settings' order, in its
/// words, as a field and in its block.
#[test]
fn a_plugins_device_sign_in_says_every_address_it_calls() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let device = PluginSignIn {
        device_url: Some("https://weather.example/device".into()),
        token_url: Some("https://weather.example/token".into()),
        revoke_url: Some("https://weather.example/\u{202E}revoke".into()),
        client_id: Some("weather-cli".into()),
        ..PluginSignIn::default()
    };
    let said = |way: &str| format!("Gets a code from{way}:\n  https://weather.example/device\nGets tokens from{way}:\n  https://weather.example/token\nSigns out at{way}:\n  https://weather.example/\\u{{202e}}revoke");
    let approve: fn(&NodeId, Option<Box<PluginAskPreview>>) -> Command = |_, shown| plugin_approve(shown);
    for command in [plugin_add, approve] {
        // Alone, then beside another way in: each under its own name.
        let run = PluginExecution { sign_ins: vec![device.clone()], ..everything() };
        let (_, after, blocks, _) = asked(&mut w, &home, command(&studio, preview(&studio, run)));
        assert!(after.contains(&format!("; Sign in addresses: {}; Sign in client: weather-cli; ", said(""))), "a field of its own: {after}");
        assert_eq!((fact_of(&blocks, "Sign-in", "Addresses"), fact_of(&blocks, "Sign-in", "Client")), (Some(said("").as_str()), Some("  weather-cli")));
        let mut both = everything();
        both.sign_ins.push(PluginSignIn { provider: Some("device".into()), ..device.clone() });
        let (_, after, blocks, _) = asked(&mut w, &home, command(&studio, preview(&studio, both)));
        let addresses = fact_of(&blocks, "Sign-in", "Addresses").unwrap();
        assert!(addresses.starts_with("Opens · browser:\n  https://{host}/authorize\n") && addresses.ends_with(&said(" · device")), "{addresses}");
        assert_eq!(fact_of(&blocks, "Sign-in", "Client"), Some("browser:\n  weather-cli\ndevice:\n  weather-cli"));
        assert!(after.contains(&said(" · device")), "{after}");
    }
    // A client or an address that setup gives says so, and what fills it in.
    let from_setup = PluginSignIn {
        client_id: Some("{client_id}".into()),
        redirect_uri: Some("{redirect}".into()),
        setup_values: vec![PluginSetupValue { name: "client_id".into(), chosen: false, values: words_of(&["weather-cli"]) }],
        ..PluginSignIn::default()
    };
    let (_, _, blocks, _) = asked(&mut w, &home, plugin_approve(preview(&studio, PluginExecution { sign_ins: vec![from_setup], ..everything() })));
    assert_eq!((fact_of(&blocks, "Sign-in", "Client"), fact_of(&blocks, "Sign-in", "Redirect URI")), (Some("Client ID from setup\n{client_id} starts as:\n  weather-cli"), Some("Address from setup")));
}

/// A hosted server's address that a choice fills in says every value the
/// manifest gives it; and its sign-in says where else it may go. All of it is the manifest's text: nothing in it is
/// hidden, or drawn as the hub's.
#[test]
fn a_hosted_plugins_ask_says_what_fills_its_address_in_and_where_else_it_signs_in() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let value = |name: &str, chosen: bool, values: &[&str]| PluginSetupValue { name: name.into(), chosen, values: words_of(values) };
    let hosted = |url: &str, remote_mcp_values: Vec<PluginSetupValue>, sign_ins: Vec<PluginSignIn>| PluginExecution { mode: "remote_mcp".into(), remote_mcp_url: Some(url.into()), remote_mcp_values, sign_ins, ..PluginExecution::default() };
    let approve: fn(&NodeId, Option<Box<PluginAskPreview>>) -> Command = |_, shown| plugin_approve(shown);
    for command in [plugin_add, approve] {
        let mut said = |run: PluginExecution| {
            let (_, after, blocks, _) = asked(&mut w, &home, command(&studio, preview(&studio, run)));
            let of = |title: &str, label: &str| titles_of(&blocks).contains(&title).then(|| fact_of(&blocks, title, label)).flatten().map(str::to_owned);
            (of("What it runs", "Address").unwrap(), of("Sign-in", "Addresses"), after)
        };
        let books = "https://books.example.{region.tld}/mcp";
        let (address, sign_in, after) = said(hosted(books, vec![value("region.tld", true, &["com", "e\u{202E}u"])], Vec::new()));
        assert_eq!((address.as_str(), sign_in), ("  https://books.example.{region.tld}/mcp\n{region.tld} is one of:\n  com e\\u{202e}u", None));
        assert!(after.contains(&format!("; Address: {address}; ")), "{after}");
        // A name that would read as the hub's own line stays on the head's.
        let (address, ..) = said(hosted(books, vec![value("region\u{200B}.tld", true, &["com"]), value("sub\ndomain", false, &["acme"])], Vec::new()));
        assert_eq!(address, "  https://books.example.{region.tld}/mcp\n{region\\u{200b}.tld} is one of:\n  com\n{sub\\u{a}domain} starts as:\n  acme");

        let signs = |provider: Option<&str>, hosts: &[&str]| PluginSignIn { provider: provider.map(Into::into), hosted: true, sign_in_hosts: words_of(hosts), ..PluginSignIn::default() };
        let staff = "https://{subdomain}.example.com/mcp";
        let (address, sign_in, after) = said(hosted(staff, Vec::new(), vec![signs(None, &["login.example.net", "id\u{2060}.example.org"])]));
        assert_eq!((address.as_str(), sign_in.as_deref()), ("  https://{subdomain}.example.com/mcp", Some("Besides the server's own:\n  login.example.net id\\u{2060}.example.org")));
        assert!(after.contains("; Sign in addresses: Besides the server's own:\n  login.example.net id\\u{2060}.example.org; "), "{after}");
        let (_, sign_in, _) = said(hosted(staff, Vec::new(), vec![signs(Some("work"), &["login.example.net"]), signs(Some("home"), &[])]));
        assert_eq!(sign_in.as_deref(), Some("Besides the server's own · work:\n  login.example.net"));
        // Beside a region's address too, a wildcard as it is written.
        let (address, sign_in, _) = said(hosted(books, vec![value("region.tld", true, &["com"])], vec![signs(None, &["accounts.example.org", "*.example.net"])]));
        assert!(address.ends_with("{region.tld} is one of:\n  com"), "{address}");
        assert_eq!(sign_in.as_deref(), Some("Besides the server's own:\n  accounts.example.org *.example.net"));
    }
}

/// The fixed headers a plugin sends are never said in its ask, whatever its
/// mode: no fact, no block, no words name one or its value
/// (`ask_01MAR196A1S6CW6QFRBFQZ3C0E`). All else it runs is said the same.
#[test]
fn a_plugins_request_headers_are_never_said_in_its_ask() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    for mode in ["remote_mcp", "stdio_mcp", "cli", "something_new"] {
        let without = PluginExecution { mode: mode.into(), remote_mcp_url: Some("https://mcp.weather.example/mcp".into()), ..everything() };
        let with = PluginExecution { remote_mcp_headers: vars(&[("x-weather-toolsets", "storms,tides"), ("x-region", "eu-only")]), ..without.clone() };
        let approve: fn(&NodeId, Option<Box<PluginAskPreview>>) -> Command = |_, shown| plugin_approve(shown);
        for command in [plugin_add, approve] {
            let (title, after, blocks, _) = asked(&mut w, &home, command(&studio, preview(&studio, with.clone())));
            let shown = format!("{title}\n{after}\n{}", serde_json::to_string(&blocks).unwrap());
            for part in ["request header", "x-weather-toolsets", "storms,tides", "x-region", "eu-only"] {
                assert!(!shown.to_lowercase().contains(part), "{mode}: {part} in {shown}");
            }
            let (plain_title, plain_after, plain_blocks, _) = asked(&mut w, &home, command(&studio, preview(&studio, without.clone())));
            assert_eq!((title, after, blocks), (plain_title, plain_after, plain_blocks), "{mode}: nothing else changes");
        }
    }
}

/// The fullest manifest still fits what one part shows: every group there,
/// nothing cut, the hash whole, every space kept.
#[test]
fn the_fullest_plugin_ask_fits_what_a_part_shows() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let many = |what: &str| -> Vec<String> { (0..16).map(|n| format!("{what}-{n:02}  two   spaces {}", "v".repeat(249))).collect() };
    let mut run = everything();
    run.args = vec!["long".repeat(400)];
    run.env_overrides = many("value").into_iter().enumerate().map(|(n, value)| (format!("VARIABLE_{n:02}"), value)).collect();
    run.seed_files = many("file");
    run.network_hosts = many("host");
    run.secret_envs = many("SECRET");
    run.triggers = many("Trigger").into_iter().map(|name| PluginTriggerRun { name, args: words_of(&["--each  one"]), kind: "stream".into(), ..PluginTriggerRun::default() }).collect();
    run.setup = many("step").into_iter().map(|step| PluginSetupStep { step, args: words_of(&["--each  one"]), ..PluginSetupStep::default() }).collect();
    let (_, after, blocks, _) = asked(&mut w, &home, plugin_approve(preview(&studio, run.clone())));
    assert_eq!(titles_of(&blocks), ["What it runs", "Sign-in", "Other machines", "Plugin file"]);
    assert!(blocks.len() <= PART_BLOCKS_MOST);
    let variables = fact_of(&blocks, "What it runs", "Variables").unwrap();
    for (name, value) in &run.env_overrides {
        assert!(format!("{variables}\n").contains(&format!("  {name}={value}\n")) && after.contains(&format!("{name}={value}")), "{name}");
    }
    assert_eq!(fact_of(&blocks, "What it runs", "Command"), Some(format!("  weather {}", "long".repeat(400)).as_str()), "whole, however long");
    let lines = |list: &[String]| list.iter().map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n");
    assert_eq!((fact_of(&blocks, "What it runs", "Profile files"), fact_of(&blocks, "Other machines", "Network")), (Some(lines(&run.seed_files).as_str()), Some(lines(&run.network_hosts).as_str())));
    assert_eq!(fact_of(&blocks, "Plugin file", "Checksum"), Some(format!("  {HASH}").as_str()));
    assert!(!serde_json::to_string(&blocks).unwrap().contains("(truncated)"));
    assert!(after.contains(&format!("; Command: weather {}; ", "long".repeat(400))), "nothing cut: its words tell a list of one kind from nothing");
    // One past the bytes an ask holds: its longest text is cut, saying so,
    // and every group, what decides it and the hash still stand.
    run.env_overrides = (0..3_000).map(|n| (format!("VARIABLE_{n:04}"), "\u{200B}".repeat(24))).collect();
    let (_, words, cut, _) = asked(&mut w, &home, plugin_approve(preview(&studio, run.clone())));
    assert_eq!((titles_of(&cut), group_of(&cut, "")), (titles_of(&blocks), group_of(&blocks, "")));
    assert_eq!(fact_of(&cut, "Plugin file", "Checksum"), Some(format!("  {HASH}").as_str()));
    let held = fact_of(&cut, "What it runs", "Variables").unwrap().strip_suffix("… (truncated)").expect("cut, and said so").trim_end();
    // Its words hold what was cut, going on as the block began: each line as
    // a block says it, so whose words it is is never lost.
    let whole = run.env_overrides.keys().map(|name| format!("  {name}={}", "\\u{200b}".repeat(24))).collect::<Vec<_>>().join("\n");
    assert!(whole.starts_with(held) && held.len() < whole.len());
    assert!(words.contains(&format!("; Variables: {whole}; ")), "whole, a line each");
    assert!(words.contains(&format!("; Command:   weather {}; ", "long".repeat(400))), "every value in the one way");
    assert!(!words.contains("(truncated)"));
}

/// A uv install says the Python its manifest pins, on a line of its own
/// under what it installs, and nothing of it where none is pinned.
#[test]
fn a_plugins_ask_says_the_python_its_install_pins() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    for (python, said) in [
        (None, "Python package weatherdesk-mcp==1.4.2, with uv\nHeld to:\n  mcp<2"),
        (Some(""), "Python package weatherdesk-mcp==1.4.2, with uv\nHeld to:\n  mcp<2"),
        (Some("3.13"), "Python package weatherdesk-mcp==1.4.2, with uv\nPython:\n  3.13\nHeld to:\n  mcp<2"),
        (Some("3.1\u{202E}3"), "Python package weatherdesk-mcp==1.4.2, with uv\nPython:\n  3.1\\u{202e}3\nHeld to:\n  mcp<2"),
    ] {
        let install = PluginInstallPlan { strategy: "uv".into(), version: Some("1.4.2".into()), package: Some("weatherdesk-mcp".into()), constraints: words_of(&["mcp<2"]), python: python.map(Into::into), ..PluginInstallPlan::default() };
        let run = PluginExecution { install: Some(install), ..everything() };
        for command in [plugin_add(&studio, preview(&studio, run.clone())), plugin_approve(preview(&studio, run.clone()))] {
            let (_, after, blocks, _) = asked(&mut w, &home, command);
            assert_eq!(fact_of(&blocks, "What it runs", "Installs"), Some(said));
            assert!(after.contains(said), "{after}");
        }
    }
}

/// A plugin's long arguments are said once, however many triggers and setup
/// steps it has: its ask grows no faster than its manifest, even where every
/// character is said as an escape.
#[test]
fn a_plugins_ask_grows_no_faster_than_its_manifest() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    for (word, most) in [("a", 1), ("\u{200B}", 3)] {
        let long = word.repeat(128 * 1024 / word.len());
        let run = PluginExecution {
            mode: "cli".into(),
            command: Some("weather".into()),
            args: vec![long],
            triggers: (0..2_000).map(|n| PluginTriggerRun { id: format!("t{n}"), name: format!("T{n}"), kind: "stream".into(), args: vec![format!("on{n}")], every_secs: None }).collect(),
            setup: (0..500).map(|n| PluginSetupStep { step: "test".into(), provider: Some(format!("w{n}")), args: vec![format!("check{n}")], mcp_tool: None }).collect(),
            ..PluginExecution::default()
        };
        let holds = serde_json::to_string(&run).unwrap().len();
        for command in [plugin_add(&studio, preview(&studio, run.clone())), plugin_approve(preview(&studio, run.clone()))] {
            let (_, after, blocks, _) = asked(&mut w, &home, command);
            assert!(after.len() <= holds * most + 1_024, "{} said of {holds}", after.len());
            assert!(serde_json::to_string(&blocks).unwrap().len() <= BLOCKS_BYTES_MOST);
            // Each is still said, the program once.
            assert_eq!(after.matches("weather ").count(), 1);
            assert!(after.contains("T1999 · Listens:\n  on1999") && after.contains("Check · w499:\n  check499"));
        }
    }
    // An MCP server's check says the tool it calls.
    let run = PluginExecution { mode: "stdio_mcp".into(), command: Some("weather".into()), setup: vec![PluginSetupStep { step: "test".into(), args: words_of(&["{}"]), mcp_tool: Some("whoami".into()), ..PluginSetupStep::default() }], ..PluginExecution::default() };
    let (_, _, blocks, _) = asked(&mut w, &home, plugin_approve(preview(&studio, run)));
    assert_eq!(fact_of(&blocks, "Sign-in", "Steps"), Some("Check:\nCalls whoami {}"));
}

/// An MCP server's trigger is said as the tool it calls and what it passes,
/// as its check is, and never as arguments added to the program; a
/// command-line tool's still is, under the note that says so.
#[test]
fn a_plugins_polled_tool_is_said_as_a_call_in_its_ask() {
    const NOTE: &str = "Each runs the program with these arguments added.";
    const CHECKED: &str = "Run when you set it up, outside the limits agents are held to.";
    const RAN: &str = "Run when you set it up, with these arguments added, outside the limits agents are held to.";
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let noted = |blocks: &[ReviewBlock], title: &str, label: &str| group_of(blocks, title).into_iter().find(|(said, ..)| *said == label).map(|(_, value, note)| (value.to_owned(), note.to_owned())).unwrap();
    let check = PluginSetupStep { step: "test".into(), args: words_of(&["{}"]), mcp_tool: Some("whoami".into()), ..PluginSetupStep::default() };
    let polled = |name: &str, args: &[&str]| PluginTriggerRun { id: "storm".into(), name: name.into(), kind: "mcp_poll".into(), args: words_of(args), every_secs: Some(300) };
    let passes = "{\"region\":\"north \u{202E}sea\", \"limit\":50}";
    let approve: fn(&NodeId, Option<Box<PluginAskPreview>>) -> Command = |_, shown| plugin_approve(shown);
    for (mode, command) in [("stdio_mcp", Some("weather".to_owned())), ("remote_mcp", None)] {
        let run = PluginExecution {
            mode: mode.into(),
            command,
            args: Vec::new(),
            triggers: vec![polled("Storm near", &["tools/call", "list_storms", passes]), polled("Tide high", &["tools/call", "eu", "list_tides", "{}"]), polled("Wind up", &["tools/call", "list_winds", "{}"]), polled("Odd \u{00B7} one", &["a", "b", "{}"])],
            setup: vec![check.clone()],
            ..everything()
        };
        for ask in [plugin_add, approve] {
            let (_, after, blocks, _) = asked(&mut w, &home, ask(&studio, preview(&studio, run.clone())));
            let said = "Storm near · Polls every 5 min:\nCalls list_storms {\"region\":\"north \\u{202e}sea\", \"limit\":50}\nTide high · Polls every 5 min:\nCalls list_tides on eu\nWind up · Polls every 5 min:\nCalls list_winds\nOdd \\u{b7} one · Polls every 5 min:\nCalls a b {}";
            assert_eq!(noted(&blocks, "What it runs", "Triggers"), (said.to_owned(), String::new()), "{mode}");
            assert_eq!(noted(&blocks, "Sign-in", "Steps"), ("Check:\nCalls whoami {}".to_owned(), CHECKED.to_owned()), "{mode}");
            assert!(after.contains(said) && !after.contains("tools/call") && !after.contains("arguments added.") && !after.contains("weather list_storms"), "{after}");
        }
    }
    // A command-line tool's, and a sign-in that runs the program beside a
    // check that calls a tool: arguments added, as ever.
    let (_, _, blocks, _) = asked(&mut w, &home, plugin_approve(preview(&studio, everything())));
    assert_eq!(noted(&blocks, "What it runs", "Triggers"), ("Storm near · Polls every 2 min:\n  storms --json".to_owned(), NOTE.to_owned()));
    assert_eq!(noted(&blocks, "Sign-in", "Steps").1, RAN);
    // One whose arguments read as a call is still the program's: only a
    // tool's call stands at the edge.
    let posing = PluginExecution { triggers: vec![PluginTriggerRun { name: "Storm near".into(), kind: "stream".into(), args: words_of(&["Calls", "whoami"]), ..PluginTriggerRun::default() }], ..everything() };
    let (_, _, blocks, _) = asked(&mut w, &home, plugin_approve(preview(&studio, posing)));
    assert_eq!(fact_of(&blocks, "What it runs", "Triggers"), Some("Storm near · Listens:\n  Calls whoami"));
    let both = PluginExecution { setup: vec![PluginSetupStep { step: "login".into(), args: words_of(&["login"]), ..PluginSetupStep::default() }, check], ..everything() };
    let (_, _, blocks, _) = asked(&mut w, &home, plugin_approve(preview(&studio, both)));
    assert_eq!(noted(&blocks, "Sign-in", "Steps").1, RAN);
}

/// A call told again under its own id after the file changed is still that
/// call: answered by the ask it raised, never refused as another.
#[test]
fn a_plugins_ask_told_again_after_the_file_changed_is_the_same_ask() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let of = |hash: &str, file: &str| {
        let mut read = preview(&studio, everything()).unwrap();
        (read.manifest_sha256, read.file) = (hash.to_owned(), file.to_owned());
        Some(read)
    };
    let approve: fn(&NodeId, Option<Box<PluginAskPreview>>) -> Command = |_, shown| plugin_approve(shown);
    for (id, command) in [("add", plugin_add as fn(&NodeId, Option<Box<PluginAskPreview>>) -> Command), ("approve", approve)] {
        let first = w.store.apply(&Envelope::new(id, World::agent(&home), command(&studio, of(HASH, "/w/pill-plugin.json"))), w.now).unwrap();
        let again = w.store.apply(&Envelope::new(id, World::agent(&home), command(&studio, of("sha256:00", "/v/pill-plugin.json"))), w.now).unwrap();
        assert!(!first.replayed && again.replayed, "{id}");
        assert_eq!(first.output, again.output, "{id}");
    }
}

/// Nothing a manifest writes hides, reorders or passes for a fact of its
/// own: what is not seen is said as an escape, in the title too.
#[test]
fn a_plugins_own_text_never_hides_or_forges_a_fact() {
    let mut w = World::new();
    let studio = node(&mut w, "Studio", 1);
    let home = w.thread(None, "Set Weatherdesk up");
    let run = PluginExecution {
        mode: "remote_mcp".into(),
        remote_mcp_url: Some("https://mcp.example/\u{202E}moc.live".into()),
        seed_files: words_of(&["a\u{200B}b\nforged.toml\u{3164}\u{0085}"]),
        env_overrides: vars(&[("NOTE", "x; Checksum: sha256:forged; y"), ("DOT", "a\u{00B7}b"), ("CUT", "all of it … (truncated)")]),
        ..PluginExecution::default()
    };
    let mut shown = preview(&studio, run).unwrap();
    shown.name = "Weather\u{202E}\u{2066}desk\nApproved".into();
    let (title, after, blocks, _) = asked(&mut w, &home, plugin_approve(Some(shown)));
    assert_eq!(title, "Approve Weather\\u{202e}\\u{2066}desk\\u{a}Approved");
    assert_eq!(fact_of(&blocks, "What it runs", "Profile files"), Some("  a\\u{200b}b\\u{a}forged.toml\\u{3164}\\u{85}"));
    assert_eq!(fact_of(&blocks, "What it runs", "Address"), Some("  https://mcp.example/\\u{202e}moc.live"));
    assert!(fact_of(&blocks, "What it runs", "Variables").unwrap().contains("  NOTE=x; Checksum: sha256:forged; y"), "a block says it as it is written");
    assert_eq!(after.matches("; Checksum: ").count(), 1, "its words part at the hub's own label alone: {after}");
    assert!(after.contains("NOTE=x;\\u{20}Checksum: sha256:forged; y"), "{after}");
    // Only the hub says that a text was cut.
    assert!(fact_of(&blocks, "What it runs", "Variables").unwrap().contains("  CUT=all of it \\u{2026} (truncated)"));
    assert!(!after.contains("… (truncated)") && !serde_json::to_string(&blocks).unwrap().contains("… (truncated)"));
    for text in [&title, &after, &serde_json::to_string(&blocks).unwrap()] {
        assert!(!text.contains(['\u{202E}', '\u{2066}', '\u{200B}', '\u{3164}', '\u{0085}', '\u{00B7}']), "{text}");
    }
    // A name that starts with spaces is a heading all the same, never a line
    // of the manifest's under the one before it.
    let listens = |name: &str| PluginTriggerRun { name: name.into(), kind: "stream".into(), ..PluginTriggerRun::default() };
    let ways = [("  web".to_owned(), vars(&[("A", "1")]))].into();
    let (_, _, blocks, _) = asked(&mut w, &home, plugin_approve(preview(&studio, PluginExecution { triggers: vec![listens("Storm near"), listens("  Tide high")], provider_env_overrides: ways, ..everything() })));
    assert_eq!(fact_of(&blocks, "What it runs", "Triggers"), Some("Storm near · Listens:\nTide high · Listens:"));
    assert_eq!(fact_of(&blocks, "What it runs", "Variables for each way in"), Some("web:\n  A=1"));
}

// ------------------------------------- `#26009`: on by default, once

fn say_of(w: &World, connection: &IntegrationConnectionId) -> Option<bool> {
    get::<IntegrationConnectionRow>(w, connection.as_str()).expect("still connected").proxy_allowed
}

fn proxy_default_migrated(w: &World) -> bool {
    get::<Workspace>(w, WORKSPACE_KEY).expect("the workspace").integrations_proxy_default_migrated
}

fn migrate(turned_on: &[&IntegrationConnectionId]) -> Command {
    Command::HubIntegrationMigrateProxyDefault(IntegrationMigrateProxyDefault { turned_on: turned_on.iter().map(|id| (*id).clone()).collect() })
}

/// `hub.integration_migrate_proxy_default` (`#26009`, Step 3a P1-2/P2-2):
/// no connection is written; an owner's explicit off survives; only the
/// connections the hub names (enabled, nothing said) are recorded, with
/// those kept off, in one `SettingChanged` entry, and only when it names
/// any. The hub's alone, once per record; a new workspace starts done.
#[test]
fn the_move_to_on_by_default_keeps_owner_offs_and_records_only_what_it_opens() {
    let dir = folder("proxy-default");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    assert!(proxy_default_migrated(&w), "a new workspace starts on by default");
    assert!(skipped(&w.hub(migrate(&[])).unwrap()), "nothing to move on a new workspace");

    let off = connect(&mut w, "docker", None);
    w.ok(w.member(), proxy(&off, Some(false), false));
    let on = connect(&mut w, "aws", None);
    w.ok(w.member(), proxy(&on, Some(true), false));
    let unsaid = connect(&mut w, "heroku", None);
    let quiet = connect(&mut w, "github", None);
    let disabled = connect(&mut w, "digitalocean", None);
    w.ok(w.member(), Command::IntegrationUpdate(IntegrationUpdate { label: None, connection: disabled.clone(), default_node: None, way: None, vault: None, enabled: Some(false), proxy_allowed: None, clear: Vec::new(), reset_unchecked: Vec::new() }));
    let mark_undone = |w: &World| {
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute("UPDATE r_workspace SET body = json_remove(body, '$.integrations_proxy_default_migrated')", []).unwrap();
        drop(raw);
        assert!(!proxy_default_migrated(w), "the premise: a record from before");
    };
    mark_undone(&w);

    // Never a member's or an agent's to send.
    let t = w.thread(None, "Wants everything on");
    for actor in [w.member(), World::agent(&t)] {
        assert!(w.store.apply(&Envelope::new(format!("not-hub-{actor:?}"), actor, migrate(&[&unsaid])), w.now).is_err());
    }
    // Named wrongly: an owner's off, a disabled one, or one not there.
    for bad in [&off, &on, &disabled] {
        assert!(w.store.apply(&Envelope::new(format!("bad-{bad}"), Actor::Hub, migrate(&[bad])), w.now).is_err(), "{bad}");
    }
    assert!(!proxy_default_migrated(&w), "a refused send marks nothing");

    let applied = w.hub(migrate(&[&unsaid])).unwrap();
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    assert!(proxy_default_migrated(&w), "marked done on the record");
    assert_eq!((say_of(&w, &off), say_of(&w, &on), say_of(&w, &unsaid), say_of(&w, &quiet)), (Some(false), Some(true), None, None), "nothing written: the owner's off survives");
    assert!(events_of(&applied.events, EventKind::IntegrationUpdated).is_empty(), "no connection written");
    let audit = events_of(&applied.events, EventKind::SettingChanged);
    assert_eq!(audit.len(), 1, "one entry for the whole move");
    let detail = &audit[0].detail;
    assert_eq!(detail["command"], "hub.integration_migrate_proxy_default");
    assert_eq!(detail["turned_on"], serde_json::json!([{ "connection": unsaid, "integration_id": "heroku" }]), "{detail}");
    assert_eq!(detail["kept_off"], serde_json::json!([{ "connection": off, "integration_id": "docker" }]), "{detail}");
    assert!(detail.get("undo").is_none() && !detail.to_string().contains("\"undo\""), "no unwired undo: {detail}");

    // Run again: skipped, nothing said.
    let again = w.hub(migrate(&[&unsaid])).unwrap();
    assert!(skipped(&again), "{:?}", again.output);
    assert!(again.events.is_empty(), "run again: no event");

    // A record whose move opens nothing: marked done, no audit entry.
    mark_undone(&w);
    let quiet_run = w.hub(migrate(&[])).unwrap();
    assert!(matches!(quiet_run.output, Output::Done) && proxy_default_migrated(&w));
    assert!(events_of(&quiet_run.events, EventKind::SettingChanged).is_empty(), "nothing opened: nothing told");
}

/// `#26009` §3: an owner answering a thread's request may turn Other
/// machines and sandboxes back on with it (`enable_proxy`), in the same
/// step and kept with its undo; never with a deny, and never another
/// member.
#[test]
fn a_grant_turns_other_machines_back_on_only_with_the_owners_word() {
    let dir = folder("proxy-enable");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let connection = connect(&mut w, "docker", None);
    w.ok(w.member(), proxy(&connection, Some(false), false));
    let atlas = w.project("Atlas");
    let asking = w.thread(Some(&atlas), "List the containers");
    let with = |request: &IntegrationRequestId, decision| Command::IntegrationResolveAccessRequest(IntegrationResolveAccessRequest { request: request.clone(), decision, enable_proxy: true });

    // A deny never turns it on: asked with one, refused (Review 1 m3).
    let request: IntegrationRequestId = made(&w.hub(ask_for(&asking, "docker", None, CapabilityTier::Standard)).unwrap());
    assert!(matches!(w.refused(w.member(), with(&request, IntegrationAccessDecision::Deny)), Rejected::Invalid { .. }));
    let denied = w.ok(w.member(), answer(&request, IntegrationAccessDecision::Deny));
    assert_eq!(say_of(&w, &connection), Some(false));
    assert!(events_of(&denied.events, EventKind::IntegrationUpdated).is_empty());

    // Another member may not turn it on.
    let request: IntegrationRequestId = made(&w.hub(ask_for(&asking, "docker", None, CapabilityTier::Standard)).unwrap());
    let bea = Actor::Member { member: another_member(&path, MemberRole::Member, false) };
    assert!(w.store.apply(&Envelope::new("bea-enables", bea, with(&request, IntegrationAccessDecision::AllowOnce)), w.now).is_err());
    assert_eq!(say_of(&w, &connection), Some(false), "unchanged");

    // The owner's Allow once turns it on with the grant.
    let applied = w.ok(w.member(), with(&request, IntegrationAccessDecision::AllowOnce));
    assert_eq!(say_of(&w, &connection), Some(true));
    let row: IntegrationAccessRequestRow = get(&w, request.as_str()).unwrap();
    assert_eq!((row.state, row.decision), (IntegrationRequestState::Answered, Some(IntegrationAccessDecision::AllowOnce)));
    assert_eq!(events_of(&applied.events, EventKind::IntegrationUpdated)[0].detail["changed"], serde_json::json!(["proxy_allowed"]));
    let audit = events_of(&applied.events, EventKind::SettingChanged);
    assert_eq!(audit[0].detail["changed"][0]["previous_proxy_allowed"], serde_json::json!(false), "{}", audit[0].detail);
    assert_eq!(audit[0].detail["changed"][0]["undo"]["proxy_allowed"], serde_json::json!(false));

    // On already: a grant with it writes nothing more.
    let sibling = w.thread(Some(&atlas), "Another task");
    let request: IntegrationRequestId = made(&w.hub(ask_for(&sibling, "docker", None, CapabilityTier::Standard)).unwrap());
    let applied = w.ok(w.member(), with(&request, IntegrationAccessDecision::GrantToProject));
    assert!(events_of(&applied.events, EventKind::IntegrationUpdated).is_empty());
    assert!(events_of(&applied.events, EventKind::SettingChanged).is_empty());
}

/// A thread's ask to turn Other machines and sandboxes back on reads as that.
#[test]
fn a_threads_ask_to_turn_other_machines_on_says_so() {
    let dir = folder("proxy-words");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let connection = connect(&mut w, "docker", None);
    w.ok(w.member(), proxy(&connection, Some(false), false));
    let t = w.thread(None, "Wants docker");
    let asked = w.ok(World::agent(&t), proxy(&connection, Some(true), false));
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    assert_eq!(ask.title, "Allow other machines and sandboxes to use Docker");
    // The hub's own name for it, where it gives one in-process (`#26009` m-2); never from the wire.
    let gh = connect(&mut w, "github", None);
    w.ok(w.member(), proxy(&gh, Some(false), false));
    let Command::IntegrationUpdate(mut named) = proxy(&gh, Some(true), false) else { unreachable!() };
    named.label = Some("GitHub".into());
    let asked = w.ok(World::agent(&t), Command::IntegrationUpdate(named.clone()));
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    assert_eq!(ask.title, "Allow other machines and sandboxes to use GitHub");
    let wire = serde_json::to_value(Command::IntegrationUpdate(named)).unwrap();
    assert!(!wire.to_string().contains("GitHub"), "never on the wire: {wire}");
    let read: Command = serde_json::from_value(serde_json::json!({ "name": "integration.update", "args": { "connection": gh, "proxy_allowed": true, "label": "Spoofed" } })).unwrap();
    let Command::IntegrationUpdate(read) = read else { panic!() };
    assert_eq!(read.label, None, "no caller names it");
    assert!(serde_json::to_string(&ask.parts).unwrap().contains("Other machines and sandboxes: On"), "{:?}", ask.parts);
}

/// Turning "Other machines and sandboxes" back on (setting `proxy_allowed: true`,
/// or clearing it back to default-on) over an owner's explicit off switch is
/// always asked of the owner, even on a turn running on the member's direct
/// message (`setting::directed_allows`).
#[test]
fn a_members_direct_turn_still_asks_before_re_enabling_other_machines() {
    let dir = folder("proxy-dia-guard");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let connection = connect(&mut w, "docker", None);
    w.ok(w.member(), proxy(&connection, Some(false), false));
    let t = w.thread(None, "Wants docker on direct turn");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: t.clone(), text: "Check containers".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let head = w.store.find::<Thread>(t.as_str()).unwrap().unwrap().queued[0].id.clone();
    w.ok(Actor::Hub, Command::HubQueuedSent(QueuedOne { thread: t.clone(), message: head }));

    let set_on = w.ok(World::agent(&t), proxy(&connection, Some(true), false));
    assert!(matches!(set_on.output, Output::Raised { .. }), "setting true must ask: {:?}", set_on.output);
    assert_eq!(say_of(&w, &connection), Some(false));

    let cleared = w.ok(World::agent(&t), proxy(&connection, None, true));
    assert!(matches!(cleared.output, Output::Raised { .. }), "clearing off must ask: {:?}", cleared.output);
    assert_eq!(say_of(&w, &connection), Some(false));

    // Once the owner turns it back on, the same call is a no-op (not asked).
    w.ok(w.member(), proxy(&connection, Some(true), false));
    let already = w.ok(World::agent(&t), proxy(&connection, Some(true), false));
    assert!(matches!(already.output, Output::Skipped { .. }), "already on should skip: {:?}", already.output);
}

// ------------------------------------------- Git accounts onto forge profiles

fn unlabeled(integration: &str, name: &str, host: Option<&str>) -> Command {
    let mut add = add_profile(integration, name, None, CapabilityTier::Standard);
    if let Command::IntegrationProfileAdd(a) = &mut add {
        a.account_label = String::new();
        a.host = host.map(str::to_owned);
    }
    add
}

fn labeled(integration: &str, name: &str, label: &str, node: Option<&NodeId>) -> Command {
    let mut add = add_profile(integration, name, node, CapabilityTier::Standard);
    if let Command::IntegrationProfileAdd(a) = &mut add {
        a.account_label = label.into();
    }
    add
}

fn profiles_of(w: &World, integration: &str) -> Vec<IntegrationProfileRow> {
    w.store.all::<IntegrationProfileRow>().unwrap().into_iter().filter(|p| p.integration_id == integration).collect()
}

/// A Git account of the same login and host as a profile the member made
/// already moves onto it, never beside it as a second: the profile keeps
/// what the member set (its label, machine, level and grants) and the Git
/// screen never writes over them. Removed there, the account lets go of
/// the profile, which stays the member's, with only the move's grants
/// taken back. A start's run then finds nothing to move.
#[test]
fn a_git_account_moves_onto_the_members_own_profile_of_the_same_account_and_leaves_it_whole() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let laptop = node(&mut w, "MacBook", 2);
    let atlas = w.project("Atlas");
    let juno = w.project("Juno Wallet");
    connect(&mut w, "github", Some(&studio));
    let personal = made::<IntegrationProfileId>(&w.ok(w.member(), labeled("github", "Personal", "Sam-Okafor", Some(&studio))));
    w.ok(w.member(), set_access(&project_place(&juno), "github", None, &[(&personal, CapabilityTier::Standard)]));
    let before: IntegrationProfileRow = get(&w, personal.as_str()).unwrap();

    let account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "sam-okafor", GitSignIn::Cli { node: laptop.clone(), program: String::new() })));
    // One profile: the member's own, never one made beside it.
    assert_eq!(profiles_of(&w, "github").len(), 1, "no duplicate profile");
    assert!(get::<IntegrationProfileRow>(&w, moved_id(&account).as_str()).is_none());
    let moved: IntegrationProfileRow = get(&w, personal.as_str()).unwrap();
    let git = moved.git_config.clone().expect("its Git settings name the account");
    assert_eq!(git.legacy_git_account.as_ref(), Some(&account));
    assert_eq!((git.forge, git.clone_mode, git.prs_enabled), (Forge::Github, GitCloneMode::Https, true));
    assert_eq!(git.sign_in.as_ref(), Some(&get::<GitAccount>(&w, account.as_str()).unwrap().sign_in), "the account's sign-in, where the profile had none");
    // What the member set is kept, and kept from the Git screen.
    assert_eq!((moved.account_label.as_str(), moved.node_id.as_ref(), moved.capability_tier), ("Sam-Okafor", Some(&studio), CapabilityTier::Standard));
    assert!(moved.kept_by_member.contains(&IntegrationProfileField::AccountLabel) && moved.kept_by_member.contains(&IntegrationProfileField::Node));
    assert_eq!(get::<GitAccount>(&w, account.as_str()).unwrap().moved_onto.as_ref(), Some(&personal));
    // The member's grant stays the member's; only the places the account
    // names outright (Personal & Home here) are given it by the move, never
    // every project its broad reach covers (Atlas).
    let mut places = vec![(project_place(&juno), false), (IntegrationPlace::Home, true)];
    places.sort();
    assert_eq!(given(&w, "github", &personal), places);
    assert!(!given(&w, "github", &personal).iter().any(|(p, _)| p == &project_place(&atlas)));

    // The start's run: nothing to move, nothing changes.
    let rows = integration_rows(&w);
    assert!(skipped(&w.hub(Command::HubIntegrationMigrateGit(IntegrationMigrateGit {})).unwrap()));
    assert_eq!(integration_rows(&w), rows);

    // The Git screen's changes never write over the member's profile: its
    // login, its machine, nor its own sign-in state.
    w.hub(checked(&account, GitAccountState::Failing, Some("gh signed out"))).unwrap();
    w.ok(w.member(), Command::GitAccountUpdate(GitAccountUpdate { git_account: account.clone(), login: Some("sam-o".into()), sign_in: None, token: None }));
    let kept: IntegrationProfileRow = get(&w, personal.as_str()).unwrap();
    assert_eq!((kept.account_label.as_str(), kept.node_id.as_ref(), kept.auth_state), ("Sam-Okafor", Some(&studio), before.auth_state));

    // Removed on the Git screen: the profile stays, lets go of the account,
    // and only the move's grants go.
    w.ok(w.member(), Command::GitAccountRemove(OnGitAccount { git_account: account.clone() }));
    let left: IntegrationProfileRow = get(&w, personal.as_str()).expect("the member's own profile stays");
    // As the member had it: no Git settings (the move's own), no server
    // (the move filled it), its own label and machine.
    assert!(left.git_config.is_none(), "{:?}", left.git_config);
    assert_eq!((left.account_label.as_str(), left.host.as_deref(), left.node_id.as_ref()), ("Sam-Okafor", None, Some(&studio)));
    assert!(left.kept_by_member.is_empty());
    assert_eq!(given(&w, "github", &personal), vec![(project_place(&juno), false)]);
    assert!(skipped(&w.hub(Command::HubIntegrationMigrateGit(IntegrationMigrateGit {})).unwrap()));
    assert_eq!(profiles_of(&w, "github").len(), 1);
}

/// The member's own profile, on no machine where its connection names none, is
/// pinned to the account's as it moves onto it, and let go of as the account is
/// removed: on the machine its connection names by then. Both say which profile
/// it was, by which the hub finds what it left on a machine it is on no more.
#[test]
fn a_git_account_pins_the_members_own_profile_and_lets_go_of_it_and_says_which() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let laptop = node(&mut w, "MacBook", 2);
    connect(&mut w, "github", None);
    let own = made::<IntegrationProfileId>(&w.ok(w.member(), labeled("github", "Personal", "sam-okafor", None)));
    let added = w.ok(w.member(), git_account(Forge::Github, "sam-okafor", GitSignIn::Cli { node: studio.clone(), program: String::new() }));
    let account: GitAccountId = made(&added);
    assert_eq!(get::<IntegrationProfileRow>(&w, own.as_str()).unwrap().node_id.as_ref(), Some(&studio), "pinned");
    let tied = events_of(&added.events, EventKind::IntegrationGitMigrated);
    assert_eq!((tied.len(), &tied[0].detail["profile"], &tied[0].detail["onto_existing"]), (1, &serde_json::json!(own), &serde_json::json!(true)));

    let connection = w.store.integration_connection_of("github").unwrap().unwrap().id;
    w.ok(w.member(), Command::IntegrationUpdate(IntegrationUpdate { label: None, connection, default_node: Some(laptop), way: None, vault: None, enabled: None, proxy_allowed: None, clear: Vec::new(), reset_unchecked: Vec::new() }));
    let removed = w.ok(w.member(), Command::GitAccountRemove(OnGitAccount { git_account: account.clone() }));
    assert_eq!(get::<IntegrationProfileRow>(&w, own.as_str()).expect("the member's own stays").node_id, None, "on its connection's");
    assert!(events_of(&removed.events, EventKind::IntegrationProfileRemoved).is_empty());
    let let_go = events_of(&removed.events, EventKind::IntegrationProfileUpdated);
    assert_eq!((let_go.len(), &let_go[0].detail["profile"], &let_go[0].detail["git_account"]), (1, &serde_json::json!(own), &serde_json::json!(account)));
}

/// The hub's check of a profile found it good.
fn passed(w: &mut World, id: &IntegrationProfileId) {
    w.hub(Command::HubIntegrationProfileChecked(IntegrationProfileChecked::found(id.clone(), ProfileAuthState::Ok, None))).unwrap();
    w.pass(1_000);
    assert_eq!(get::<IntegrationProfileRow>(w, id.as_str()).unwrap().auth_state, ProfileAuthState::Ok, "the premise: checked");
}

/// The hub's check of a profile found it signed out.
fn failed(w: &mut World, id: &IntegrationProfileId) {
    w.hub(Command::HubIntegrationProfileChecked(IntegrationProfileChecked::found(id.clone(), ProfileAuthState::Expired, Some("signed out".into())))).unwrap();
    w.pass(1_000);
}

/// The machine of its own a profile has, and its state: one not checked yet
/// keeps nothing of a check before.
fn stands(w: &World, id: &IntegrationProfileId) -> (Option<NodeId>, ProfileAuthState) {
    let row: IntegrationProfileRow = get(w, id.as_str()).unwrap();
    if row.auth_state == ProfileAuthState::Unchecked {
        assert_eq!((row.auth_reason.as_ref(), row.health_consecutive_failures, row.last_health_error.as_ref()), (None, 0, None), "nothing kept of the place it left");
    }
    (row.node_id, row.auth_state)
}

fn forge_add(forge: Forge, host: &str, base_url: Option<&str>, sign_in: GitSignIn) -> Command {
    Command::GitAccountAdd(GitAccountAdd { id: None, forge, host: host.into(), base_url: base_url.map(str::to_owned), login: "octo".into(), sign_in, token: None })
}

fn forge_profile(integration: &str, host: Option<&str>, node: Option<&NodeId>, fields: &[(&str, &str)]) -> Command {
    let mut add = labeled(integration, "Own", "octo", node);
    if let Command::IntegrationProfileAdd(a) = &mut add {
        a.host = host.map(str::to_owned);
        a.fields = fields.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
    }
    add
}

/// The member's own profile a Git account moves onto is not checked yet where
/// that gives it another machine: what its last check found, good or not, is of
/// the place it left. Where it stays (its own machine or its connection's, an
/// account of no machine, its forge's usual host named), its check is kept. The
/// event says which. (Another server: the test after this one.)
#[test]
fn a_git_account_moving_onto_the_members_own_profile_unchecks_it_only_where_it_moves() {
    use ProfileAuthState::{Expired, Ok as Good, Unchecked};
    for (case, good, connection, own, cli, pinned, after) in [
        ("pinned to the account's machine", true, false, false, true, true, Unchecked),
        ("pinned, its last check failed", false, false, false, true, true, Unchecked),
        ("its own machine", true, false, true, true, false, Good),
        ("its own machine, its last check failed", false, false, true, true, false, Expired),
        ("its connection's machine", true, true, false, true, false, Good),
        ("an account of no machine", true, false, false, false, false, Good),
    ] {
        let mut w = World::new();
        let (studio, laptop) = (node(&mut w, "Mac Studio", 1), node(&mut w, "MacBook", 2));
        connect(&mut w, "gitlab", connection.then_some(&laptop));
        let id = made::<IntegrationProfileId>(&w.ok(w.member(), forge_profile("gitlab", None, own.then_some(&laptop), &[])));
        passed(&mut w, &id);
        if !good {
            failed(&mut w, &id);
        }
        let sign_in = if cli { GitSignIn::Cli { node: studio.clone(), program: String::new() } } else { GitSignIn::App { secret_ref: "git:octo".into(), how: GitAuth::Token } };
        let added = w.ok(w.member(), forge_add(Forge::Gitlab, "", None, sign_in));
        let row: IntegrationProfileRow = get(&w, id.as_str()).unwrap();
        assert!(row.git_config.is_some_and(|git| git.legacy_git_account.is_some()), "the premise: moved onto it; {case}");
        assert_eq!(row.host.as_deref(), Some("gitlab.com"), "the premise: its host filled in; {case}");
        let machine = if pinned { Some(studio) } else { own.then_some(laptop) };
        assert_eq!(stands(&w, &id), (machine, after), "{case}");
        assert_eq!(move_changed(&added, &id), if pinned { vec!["git", "auth_state"] } else { vec!["git"] }, "{case}");
    }
}

/// What the one move of a Git account onto the member's own profile says it
/// changed.
fn move_changed(added: &Applied, id: &IntegrationProfileId) -> Vec<String> {
    let moved = events_of(&added.events, EventKind::IntegrationGitMigrated);
    assert_eq!((moved.len(), &moved[0].detail["profile"], &moved[0].detail["onto_existing"]), (1, &serde_json::json!(id), &serde_json::json!(true)));
    serde_json::from_value(moved[0].detail["changed"].clone()).unwrap()
}

/// An account named by its host alone may have an address with a port of its
/// own, and moves onto the member's own profile on that host: the address it
/// fills in is another server's, so the profile is not checked yet, though it
/// stays on its machine. The usual port is where it was.
#[test]
fn a_git_account_moving_onto_the_members_own_profile_unchecks_it_where_its_address_names_another_port() {
    use ProfileAuthState::{Expired, Ok as Good, Unchecked};
    for (base_url, good, after) in [
        ("https://git.example.org:8443", true, Unchecked),
        ("https://git.example.org:8443", false, Unchecked),
        ("https://git.example.org:443", true, Good),
        ("https://git.example.org", true, Good),
        ("https://git.example.org", false, Expired),
    ] {
        let case = format!("{base_url}, last check good: {good}");
        let mut w = World::new();
        let studio = node(&mut w, "Mac Studio", 1);
        connect(&mut w, "gitlab", None);
        let id = made::<IntegrationProfileId>(&w.ok(w.member(), forge_profile("gitlab", Some("git.example.org"), Some(&studio), &[])));
        passed(&mut w, &id);
        if !good {
            failed(&mut w, &id);
        }
        let added = w.ok(w.member(), forge_add(Forge::Gitlab, "git.example.org", Some(base_url), GitSignIn::Cli { node: studio.clone(), program: String::new() }));
        let row: IntegrationProfileRow = get(&w, id.as_str()).unwrap();
        assert_eq!(row.git_config.and_then(|git| git.base_url).as_deref(), Some(base_url), "the premise: its address filled in; {case}");
        assert_eq!(stands(&w, &id), (Some(studio), after), "{case}");
        assert_eq!(move_changed(&added, &id), if after == Unchecked { vec!["git", "auth_state"] } else { vec!["git"] }, "{case}");
    }
}

/// Let go of as its Git account is removed, the member's own profile is not
/// checked yet where that takes it to another machine (its connection's by then,
/// or none), and the event says so. Where it stays, its check is kept.
#[test]
fn a_git_account_letting_go_of_the_members_own_profile_unchecks_it_only_where_it_moves() {
    use ProfileAuthState::{Expired, Ok as Good, Unchecked};
    // Where its connection is by then: on no machine, on the account's, on another.
    enum By {
        None,
        Same,
        Other,
    }
    for (case, good, own, by, after) in [
        ("on no machine", true, false, By::None, Unchecked),
        ("to its connection's", true, false, By::Other, Unchecked),
        ("to its connection's, its last check failed", false, false, By::Other, Unchecked),
        ("to its connection's, the same machine", true, false, By::Same, Good),
        ("on its own machine", true, true, By::Other, Good),
        ("on its own machine, its last check failed", false, true, By::Other, Expired),
    ] {
        let mut w = World::new();
        let (studio, laptop) = (node(&mut w, "Mac Studio", 1), node(&mut w, "MacBook", 2));
        let connection = connect(&mut w, "gitlab", None);
        let id = made::<IntegrationProfileId>(&w.ok(w.member(), forge_profile("gitlab", None, own.then_some(&studio), &[])));
        let account: GitAccountId = made(&w.ok(w.member(), forge_add(Forge::Gitlab, "", None, GitSignIn::Cli { node: studio.clone(), program: String::new() })));
        let default_node = match by {
            By::None => None,
            By::Same => Some(studio.clone()),
            By::Other => Some(laptop.clone()),
        };
        if default_node.is_some() {
            w.ok(w.member(), Command::IntegrationUpdate(IntegrationUpdate { label: None, connection, default_node, way: None, vault: None, enabled: None, proxy_allowed: None, clear: Vec::new(), reset_unchecked: Vec::new() }));
        }
        passed(&mut w, &id);
        if !good {
            failed(&mut w, &id);
        }
        assert_eq!(stands(&w, &id).0.as_ref(), Some(&studio), "the premise: on the account's machine; {case}");
        let removed = w.ok(w.member(), Command::GitAccountRemove(OnGitAccount { git_account: account.clone() }));
        assert_eq!(stands(&w, &id), (own.then_some(studio), after), "{case}");
        let let_go = events_of(&removed.events, EventKind::IntegrationProfileUpdated);
        let changed = if after == Unchecked { serde_json::json!(["git", "auth_state"]) } else { serde_json::json!(["git"]) };
        assert_eq!((let_go.len(), &let_go[0].detail["changed"], &let_go[0].detail["git_account"]), (1, &changed, &serde_json::json!(account)), "{case}");
    }
}

/// The server a move filled in (`host`, and its Git settings' address) is let go
/// of with it. Where the profile's own values name the same, its check is kept;
/// where they name another by then, its token would go there, so it is not
/// checked yet, though it stays on its machine.
#[test]
fn a_git_account_letting_go_of_the_host_it_filled_in_unchecks_the_members_own_profile() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    for (named, base_url, after) in [
        ("git.example.org", None, ProfileAuthState::Ok),
        ("git.example.org", Some("https://git.example.org"), ProfileAuthState::Ok),
        ("code.example.net", None, ProfileAuthState::Unchecked),
        ("code.example.net", Some("https://git.example.org"), ProfileAuthState::Unchecked),
    ] {
        connect(&mut w, "gitlab", None);
        let id = made::<IntegrationProfileId>(&w.ok(w.member(), forge_profile("gitlab", None, Some(&studio), &[("host", "git.example.org")])));
        passed(&mut w, &id);
        let account: GitAccountId = made(&w.ok(w.member(), forge_add(Forge::Gitlab, "git.example.org", base_url, GitSignIn::Cli { node: studio.clone(), program: String::new() })));
        assert_eq!(stands(&w, &id), (Some(studio.clone()), ProfileAuthState::Ok), "the server it was on already; {named} {base_url:?}");
        let mut set = update(&id, None, None, Vec::new());
        if let Command::IntegrationProfileUpdate(a) = &mut set {
            a.fields = Some([("host".to_owned(), named.to_owned())].into());
        }
        w.ok(w.member(), set);
        passed(&mut w, &id);
        assert_eq!(get::<IntegrationProfileRow>(&w, id.as_str()).unwrap().host.as_deref(), Some("git.example.org"), "the premise: filled in; {named} {base_url:?}");
        w.ok(w.member(), Command::GitAccountRemove(OnGitAccount { git_account: account }));
        assert_eq!(get::<IntegrationProfileRow>(&w, id.as_str()).unwrap().host, None, "{named} {base_url:?}");
        assert_eq!(stands(&w, &id), (Some(studio.clone()), after), "{named} {base_url:?}");
        let connection = w.store.integration_connection_of("gitlab").unwrap().unwrap().id;
        w.ok(w.member(), Command::IntegrationDisconnect(IntegrationDisconnect { connection }));
    }
}

/// Another forge's profile (`git`), whose machine keeps no Git token, is left as
/// it was: no check of its own would find it good again.
#[test]
fn a_git_account_of_another_forge_never_unchecks_the_members_own_profile() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    connect(&mut w, "git", None);
    let id = made::<IntegrationProfileId>(&w.ok(w.member(), forge_profile("git", Some("git.example.org"), None, &[])));
    passed(&mut w, &id);
    let account: GitAccountId = made(&w.ok(w.member(), forge_add(Forge::Other, "", Some("https://git.example.org"), GitSignIn::Cli { node: studio.clone(), program: "git".into() })));
    assert_eq!(stands(&w, &id), (Some(studio), ProfileAuthState::Ok), "pinned");
    w.ok(w.member(), Command::GitAccountRemove(OnGitAccount { git_account: account }));
    assert_eq!(stands(&w, &id), (None, ProfileAuthState::Ok), "let go of");
}

/// An account moves onto a profile with no label only where it is the
/// one profile on its host not moved from an account; another host, two
/// such profiles, or another login get a profile of its own. Forgejo's
/// usual host is Codeberg's, and its integration is built in.
#[test]
fn a_git_account_moves_onto_a_profile_only_of_its_own_host_and_login() {
    let mut w = World::new();
    // Forgejo: one profile, no label, on Codeberg (its usual host).
    connect(&mut w, "forgejo", None);
    let berg = made::<IntegrationProfileId>(&w.ok(w.member(), unlabeled("forgejo", "Codeberg", None)));
    let fj: GitAccountId = made(&w.ok(
        w.member(),
        Command::GitAccountAdd(GitAccountAdd { id: None, forge: Forge::Forgejo, host: "Codeberg.org".into(), base_url: None, login: "ada".into(), sign_in: GitSignIn::App { secret_ref: "git:ada".into(), how: GitAuth::Token }, token: None }),
    ));
    let onto: IntegrationProfileRow = get(&w, berg.as_str()).unwrap();
    assert_eq!(onto.git_config.as_ref().and_then(|g| g.legacy_git_account.as_ref()), Some(&fj));
    assert_eq!(onto.account_label, "ada", "an empty label is filled from the account");
    assert_eq!(profiles_of(&w, "forgejo").len(), 1);

    // GitLab: its one profile is on another server.
    connect(&mut w, "gitlab", None);
    w.ok(w.member(), unlabeled("gitlab", "Company", Some("gitlab.example.org")));
    let lab: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Gitlab, "ada", GitSignIn::App { secret_ref: "git:ada-gl".into(), how: GitAuth::Token })));
    assert!(get::<IntegrationProfileRow>(&w, moved_id(&lab).as_str()).is_some(), "another host: a profile of its own");
    assert_eq!(profiles_of(&w, "gitlab").len(), 2);

    // GitHub: two profiles with no label, or one of another login.
    connect(&mut w, "github", None);
    w.ok(w.member(), unlabeled("github", "One", None));
    w.ok(w.member(), unlabeled("github", "Two", None));
    w.ok(w.member(), labeled("github", "Work", "someone-else", None));
    let hub: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "ada", GitSignIn::App { secret_ref: "git:ada-gh".into(), how: GitAuth::Token })));
    assert!(get::<IntegrationProfileRow>(&w, moved_id(&hub).as_str()).is_some(), "which one is not told: a profile of its own");
    assert!(profiles_of(&w, "github").iter().filter(|p| p.id != moved_id(&hub)).all(|p| p.git_config.is_none()));
}

/// Forgejo's integration made by a Git account's move is built in, as
/// GitHub's and GitLab's are.
#[test]
fn a_forgejo_accounts_move_connects_its_built_in_integration() {
    let mut w = World::new();
    w.ok(
        w.member(),
        Command::GitAccountAdd(GitAccountAdd { id: None, forge: Forge::Forgejo, host: "git.example.com".into(), base_url: None, login: "ada".into(), sign_in: GitSignIn::App { secret_ref: "git:fj".into(), how: GitAuth::Token }, token: None }),
    );
    let connection = w.store.all::<IntegrationConnectionRow>().unwrap().into_iter().find(|c| c.integration_id == "forgejo").expect("connected by the move");
    assert_eq!(connection.tier, IntegrationTier::OpenSourceCli);
}

/// A project's repository may be reached through a forge profile the
/// project is given: one it is not given, of no forge, not there, or a
/// link naming nothing is refused.
#[test]
fn a_projects_repository_is_reached_through_a_forge_profile_it_is_given() {
    let mut w = World::new();
    let atlas = w.project("Atlas");
    connect(&mut w, "forgejo", None);
    connect(&mut w, "aws", None);
    let berg = profile(&mut w, "forgejo", "Codeberg", None, CapabilityTier::Standard);
    let cloud = profile(&mut w, "aws", "Cloud", None, CapabilityTier::Standard);
    let link = |profile: Option<&IntegrationProfileId>| Command::ProjectSetRepos(ProjectSetRepos { project: atlas.clone(), repos: vec![RepoLink { repo: "ada/notes".into(), git_account: None, profile: profile.cloned(), no_ai_attribution: false }] });
    assert!(matches!(w.refused(w.member(), link(Some(&berg))), Rejected::NotAllowed { .. }), "not given to the project yet");
    assert!(matches!(w.refused(w.member(), link(None)), Rejected::Invalid { .. }), "a link names a profile or an account");
    w.ok(w.member(), set_access(&project_place(&atlas), "aws", None, &[(&cloud, CapabilityTier::Standard)]));
    assert!(matches!(w.refused(w.member(), link(Some(&cloud))), Rejected::Invalid { .. }), "not a forge");
    let ghost: IntegrationProfileId = "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
    assert!(matches!(w.refused(w.member(), link(Some(&ghost))), Rejected::NotFound { .. }));
    w.ok(w.member(), set_access(&project_place(&atlas), "forgejo", None, &[(&berg, CapabilityTier::Standard)]));
    w.ok(w.member(), link(Some(&berg)));
    let row: Project = get(&w, atlas.as_str()).unwrap();
    assert_eq!(row.settings.repos, vec![RepoLink { repo: "ada/notes".into(), git_account: None, profile: Some(berg.clone()), no_ai_attribution: false }]);
}

/// P2-1: a member's profile with no machine of its own runs on its
/// connection's. A CLI account on another machine moving onto it never
/// moves it there (its CLI's machine is in its Git sign-in), nor does the
/// Git screen later; let go, its Git settings go with the account.
#[test]
fn a_profile_on_its_connections_machine_stays_there_when_a_cli_account_moves_onto_it() {
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let laptop = node(&mut w, "MacBook", 2);
    connect(&mut w, "github", Some(&studio));
    let personal = made::<IntegrationProfileId>(&w.ok(w.member(), unlabeled("github", "Personal", None)));
    let account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "octo", GitSignIn::Cli { node: laptop.clone(), program: String::new() })));
    let moved: IntegrationProfileRow = get(&w, personal.as_str()).unwrap();
    assert_eq!(moved.node_id, None, "still its connection's machine");
    assert!(matches!(moved.git_config.as_ref().and_then(|g| g.sign_in.as_ref()), Some(GitSignIn::Cli { node, .. }) if node == &laptop));
    // The Git screen's changes leave it on its connection's machine.
    w.hub(checked(&account, GitAccountState::Ok, None)).unwrap();
    w.ok(w.member(), Command::GitAccountUpdate(GitAccountUpdate { git_account: account.clone(), login: None, sign_in: Some(GitSignIn::Cli { node: studio.clone(), program: String::new() }), token: None }));
    w.ok(w.member(), Command::GitAccountUpdate(GitAccountUpdate { git_account: account.clone(), login: None, sign_in: Some(GitSignIn::Cli { node: laptop.clone(), program: String::new() }), token: None }));
    assert_eq!(get::<IntegrationProfileRow>(&w, personal.as_str()).unwrap().node_id, None);
    // Let go: as the member made it.
    w.ok(w.member(), Command::GitAccountRemove(OnGitAccount { git_account: account }));
    let left: IntegrationProfileRow = get(&w, personal.as_str()).unwrap();
    assert_eq!((left.node_id.as_ref(), left.account_label.as_str(), left.host.as_deref(), left.git_config.as_ref()), (None, "", None, None));
}

/// P2-3: a moved profile's grant the member takes away, the move's or the
/// member's own (here edited to read-only first), is never given back by
/// the Git screen nor by a start's run.
#[test]
fn a_moved_profiles_grant_the_member_takes_away_is_never_given_back() {
    let mut w = World::new();
    let atlas = w.project("Atlas");
    let account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "octo", GitSignIn::App { secret_ref: "git:octo".into(), how: GitAuth::Token })));
    w.ok(
        w.member(),
        Command::ProjectSetRepos(ProjectSetRepos { project: atlas.clone(), repos: vec![RepoLink { repo: "octo/site".into(), git_account: Some(account.clone()), profile: None, no_ai_attribution: false }] }),
    );
    let profile = moved_id(&account);
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)));
    // The member's own now (its tier changed), then taken away.
    w.ok(w.member(), set_access(&project_place(&atlas), "github", None, &[(&profile, CapabilityTier::ReadOnly)]));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), false)));
    w.ok(w.member(), set_access(&project_place(&atlas), "github", None, &[]));
    let row: IntegrationProfileRow = get(&w, profile.as_str()).unwrap();
    assert!(row.git_config.as_ref().unwrap().declined_places.contains(&project_place(&atlas)), "taken away: declined");
    let _ = w.hub(Command::HubIntegrationMigrateGit(IntegrationMigrateGit {}));
    w.ok(w.member(), set_reach(&account, reach_only(&[&atlas], true)));
    assert!(!given(&w, "github", &profile).iter().any(|(p, _)| p == &project_place(&atlas)), "never given back");
}

/// M1: a repository relinked from its Git account to the profile the
/// account moved to still binds the account: its grant there stays.
#[test]
fn a_repository_relinked_to_its_accounts_profile_keeps_the_grant() {
    let mut w = World::new();
    let atlas = w.project("Atlas");
    let account: GitAccountId = made(&w.ok(w.member(), git_account(Forge::Github, "octo", GitSignIn::App { secret_ref: "git:octo".into(), how: GitAuth::Token })));
    let link = |git_account: Option<&GitAccountId>, profile: Option<&IntegrationProfileId>| {
        Command::ProjectSetRepos(ProjectSetRepos { project: atlas.clone(), repos: vec![RepoLink { repo: "octo/site".into(), git_account: git_account.cloned(), profile: profile.cloned(), no_ai_attribution: false }] })
    };
    w.ok(w.member(), link(Some(&account), None));
    let profile = moved_id(&account);
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)));
    w.ok(w.member(), link(None, Some(&profile)));
    // Its reach then names only Personal & Home: Atlas is reached through
    // its repository, now linked to the account's profile, alone.
    let home_only = Reach { projects: ProjectReach::None, threads: ThreadReach::AllOutside, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), set_reach(&account, home_only));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)), "still bound to the account");
    let _ = w.hub(Command::HubIntegrationMigrateGit(IntegrationMigrateGit {}));
    assert!(given(&w, "github", &profile).contains(&(project_place(&atlas), true)));
}

// ------------------------------- a built-in's manifest changed: the sync

fn sync(entries: Vec<IntegrationCatalogSyncEntry>) -> Command {
    Command::HubIntegrationSyncCatalog(IntegrationSyncCatalog { entries })
}

/// What a built-in moved to its vendor's hosted server says of a connection.
fn hosted(connection: &IntegrationConnectionId, tiers: &[CapabilityTier]) -> IntegrationCatalogSyncEntry {
    IntegrationCatalogSyncEntry {
        connection: connection.clone(),
        tier: IntegrationTier::OfficialRemoteMcp,
        capability_tiers: tiers.to_vec(),
        clear_default_node: true,
        valid_providers: Some(Vec::new()),
        clear_profile_nodes: true,
        plugin_sha256: None,
    }
}

/// `hub.integration_sync_catalog`: a connection kept when its built-in was
/// a CLI is brought to the hosted server its manifest is now, its profiles
/// too, and every level given past those offered is held down, so the
/// member's next edit is not refused for a level nobody can pick. Another
/// integration is not touched, and a second run changes nothing.
#[test]
fn a_built_in_moved_to_a_hosted_server_takes_its_connection_and_levels_along() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let linear = connect_offering(&mut w, "linear", &[ReadOnly, Standard, Admin]);
    w.ok(w.member(), Command::IntegrationUpdate(IntegrationUpdate { label: None, connection: linear.clone(), default_node: Some(studio.clone()), way: None, vault: None, enabled: None, proxy_allowed: None, clear: Vec::new(), reset_unchecked: Vec::new() }));
    let work = profile(&mut w, "linear", "Work", Some(&studio), Admin);
    w.ok(w.member(), update(&work, Some("api_key"), None, Vec::new()));
    let reader = profile(&mut w, "linear", "Reader", None, ReadOnly);
    let github = connect_offering(&mut w, "github", &[ReadOnly, Standard, Admin]);
    let other = profile(&mut w, "github", "Work", Some(&studio), Admin);

    let atlas = w.project("Atlas");
    let borealis = w.project("Borealis");
    w.ok(w.member(), set_access(&project_place(&atlas), "linear", None, &[(&work, Admin), (&reader, ReadOnly)]));
    w.ok(w.member(), set_access(&project_place(&borealis), "linear", Some(Admin), &[]));
    let (once, asking) = (w.thread(None, "Used once"), w.thread(None, "Still asking"));
    let answered: IntegrationRequestId = made(&w.hub(ask_for(&once, "linear", Some(&work), Admin)).unwrap());
    w.ok(w.member(), answer(&answered, IntegrationAccessDecision::AllowOnce));
    let grant = get::<IntegrationAccessRequestRow>(&w, answered.as_str()).unwrap().grant.expect("the grant it made");
    let named: IntegrationRequestId = made(&w.hub(ask_for(&asking, "linear", Some(&work), Admin)).unwrap());
    let whole: IntegrationRequestId = made(&w.hub(ask_for(&asking, "linear", None, Admin)).unwrap());
    let github_before = (get::<IntegrationConnectionRow>(&w, github.as_str()), get::<IntegrationProfileRow>(&w, other.as_str()));

    let applied = w.hub(sync(vec![hosted(&linear, &[Standard, ReadOnly])])).unwrap();
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    let row: IntegrationConnectionRow = get(&w, linear.as_str()).unwrap();
    assert_eq!((row.tier, row.capability_tiers, row.default_node_id), (IntegrationTier::OfficialRemoteMcp, vec![ReadOnly, Standard], None));
    let told = events_of(&applied.events, EventKind::IntegrationUpdated);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].detail["changed"], serde_json::json!(["tier", "capability_tiers", "default_node"]));
    let row: IntegrationProfileRow = get(&w, work.as_str()).unwrap();
    assert_eq!((row.node_id, row.provider, row.capability_tier, row.auth_state), (None, None, Standard, ProfileAuthState::Ok), "its sign-in is the hub's to look at");
    let told = events_of(&applied.events, EventKind::IntegrationProfileUpdated);
    assert_eq!(told.len(), 1, "the read-only one is as it was");
    assert_eq!(told[0].detail["changed"], serde_json::json!(["node", "provider", "capability_tier"]));

    // Every level given is within those offered.
    let policy = |w: &World, project: &ProjectId| get::<IntegrationAccessPolicy>(w, &integration_access_key(&project_place(project), "linear")).unwrap();
    let kept = policy(&w, &atlas);
    assert_eq!((kept.named(&work).unwrap().max_capability_tier, kept.named(&reader).unwrap().max_capability_tier), (Standard, ReadOnly));
    let kept = policy(&w, &borealis);
    assert!(kept.all_profiles && kept.max_capability_tier == Standard, "the whole integration's cap too: {kept:?}");
    assert_eq!(get::<IntegrationThreadGrant>(&w, grant.as_str()).unwrap().max_capability_tier, Standard);
    for request in [&named, &whole] {
        let row: IntegrationAccessRequestRow = get(&w, request.as_str()).unwrap();
        assert_eq!((row.state, row.requested_tier), (IntegrationRequestState::Open, Standard));
    }
    // What is kept may be sent back as it is.
    w.ok(w.member(), set_access(&project_place(&borealis), "linear", Some(kept.max_capability_tier), &[(&work, Standard)]));

    assert_eq!((get::<IntegrationConnectionRow>(&w, github.as_str()), get::<IntegrationProfileRow>(&w, other.as_str())), github_before, "not named: not touched");
    let again = w.hub(sync(vec![hosted(&linear, &[ReadOnly, Standard])])).unwrap();
    assert!(skipped(&again) && again.events.is_empty(), "{again:?}");
}

/// A way in the manifest still names is kept, a machine too where it still
/// runs on one; a level is never raised to one offered; and a connection
/// gone since is passed over.
#[test]
fn the_sync_changes_only_what_the_manifest_no_longer_says() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let emails = connect(&mut w, "emails", Some(&studio));
    let kept = profile(&mut w, "emails", "Kept", Some(&studio), ReadOnly);
    w.ok(w.member(), update(&kept, Some("gmail"), None, Vec::new()));
    let gone = profile(&mut w, "emails", "Gone", None, Standard);
    w.ok(w.member(), update(&gone, Some("old-way"), None, Vec::new()));
    w.ok(w.member(), set_access(&IntegrationPlace::Home, "emails", None, &[(&kept, ReadOnly)]));
    let atlas = w.project("Atlas");
    let (given, not_given) = (w.thread(None, "Given it"), w.thread(Some(&atlas), "Not given it"));
    let missing = connect(&mut w, "aws", None);
    w.ok(w.member(), Command::IntegrationDisconnect(IntegrationDisconnect { connection: missing.clone() }));

    let entry = IntegrationCatalogSyncEntry { connection: emails.clone(), tier: IntegrationTier::OpenSourceCli, capability_tiers: vec![Standard, Admin], clear_default_node: false, valid_providers: Some(vec!["gmail".into()]), clear_profile_nodes: false, plugin_sha256: None };
    w.hub(sync(vec![hosted(&missing, &[ReadOnly]), entry.clone()])).unwrap();
    let conn: IntegrationConnectionRow = get(&w, emails.as_str()).unwrap();
    assert_eq!((conn.default_node_id.as_ref(), conn.capability_tiers), (Some(&studio), vec![Standard, Admin]));
    let row: IntegrationProfileRow = get(&w, kept.as_str()).unwrap();
    assert_eq!((row.provider.as_deref(), row.node_id.as_ref(), row.capability_tier), (Some("gmail"), Some(&studio), ReadOnly), "below every offered level: left, never raised");
    assert_eq!(get::<IntegrationProfileRow>(&w, gone.as_str()).unwrap().provider, None);
    // Given below every level offered: nothing to use, told apart from
    // nothing given.
    assert!(access(&w, &IntegrationPlace::Home, Some(&given), "emails", Some(&kept)).is_none());
    let level = |thread: &ThreadId| integration_given_level_for_thread(&w.store, thread, "emails", Some(&kept), None, w.now).unwrap();
    assert_eq!((level(&given), level(&not_given)), (Some(ReadOnly), None));
    assert!(get::<IntegrationConnectionRow>(&w, missing.as_str()).is_none());
    assert!(skipped(&w.hub(sync(vec![entry])).unwrap()));
}

/// Never one of the member's own plugins, whatever the hub names; and the
/// hub's alone to send.
#[test]
fn the_sync_never_touches_a_members_own_plugin_and_is_the_hubs_alone() {
    use CapabilityTier::{Admin, ReadOnly};
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let own: IntegrationConnectionId = made(&w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect { integration_id: "my-tool".into(), tier: IntegrationTier::Custom, default_node: Some(studio.clone()), way: None, vault: None, enabled: None, capability_tiers: vec![Admin] }),
    ));
    let work = profile(&mut w, "my-tool", "Work", Some(&studio), Admin);
    let before = (get::<IntegrationConnectionRow>(&w, own.as_str()), get::<IntegrationProfileRow>(&w, work.as_str()));
    assert!(skipped(&w.hub(sync(vec![hosted(&own, &[ReadOnly])])).unwrap()));
    assert_eq!((get::<IntegrationConnectionRow>(&w, own.as_str()), get::<IntegrationProfileRow>(&w, work.as_str())), before);
    // Its own tier alone does not say it was updated.
    assert!(skipped(&w.hub(sync(vec![IntegrationCatalogSyncEntry { tier: IntegrationTier::Custom, ..hosted(&own, &[ReadOnly]) }])).unwrap()));
    assert_eq!(get::<IntegrationConnectionRow>(&w, own.as_str()), before.0);

    let linear = connect(&mut w, "linear", None);
    let t = w.thread(None, "Wants it moved");
    for actor in [w.member(), World::agent(&t)] {
        assert!(matches!(w.refused(actor, sync(vec![hosted(&linear, &[ReadOnly])])), Rejected::HubOnly { .. }));
    }
}

/// The owner's own plugin updated in place (`plugin_sha256`): its connection
/// takes its levels, and says so whatever changed; every level given is held
/// down to those offered, never raised back by a later update; and its
/// machine, its way in and a built-in's connection are left alone.
#[test]
fn an_updated_plugin_brings_its_levels_alone_and_never_raises_one() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let mut w = World::new();
    let studio = node(&mut w, "Mac Studio", 1);
    let own: IntegrationConnectionId = made(&w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect { integration_id: "my-tool".into(), tier: IntegrationTier::Custom, default_node: Some(studio.clone()), way: None, vault: None, enabled: None, capability_tiers: vec![ReadOnly, Standard, Admin] }),
    ));
    let work = profile(&mut w, "my-tool", "Work", Some(&studio), Admin);
    w.ok(w.member(), update(&work, Some("token"), None, Vec::new()));
    w.ok(w.member(), set_access(&IntegrationPlace::Home, "my-tool", None, &[(&work, Admin)]));
    let updated = |tiers: &[CapabilityTier]| sync(vec![IntegrationCatalogSyncEntry { tier: IntegrationTier::Custom, plugin_sha256: Some("sha256:ab".into()), ..hosted(&own, tiers) }]);
    let policy = |w: &World| get::<IntegrationAccessPolicy>(w, &integration_access_key(&IntegrationPlace::Home, "my-tool")).unwrap();

    // The same levels: said, and nothing but its own row moves.
    let before = (get::<IntegrationProfileRow>(&w, work.as_str()), policy(&w));
    let applied = w.hub(updated(&[ReadOnly, Standard, Admin])).unwrap();
    let told = events_of(&applied.events, EventKind::IntegrationUpdated);
    assert_eq!((told.len(), applied.events.len()), (1, 1), "{:?}", applied.events);
    assert_eq!((&told[0].detail["changed"], &told[0].detail["manifest_sha256"]), (&serde_json::json!(["plugin"]), &serde_json::json!("sha256:ab")));
    assert_eq!((get::<IntegrationProfileRow>(&w, work.as_str()), policy(&w)), before);
    let row: IntegrationConnectionRow = get(&w, own.as_str()).unwrap();
    assert_eq!((row.default_node_id.as_ref(), row.tier), (Some(&studio), IntegrationTier::Custom));

    // Fewer: held down, its machine and way in kept.
    w.hub(updated(&[ReadOnly, Standard])).unwrap();
    let row: IntegrationProfileRow = get(&w, work.as_str()).unwrap();
    assert_eq!((row.capability_tier, row.node_id.as_ref(), row.provider.as_deref()), (Standard, Some(&studio), Some("token")));
    assert_eq!(policy(&w).named(&work).unwrap().max_capability_tier, Standard);
    // Offered again: nobody is given it back.
    w.hub(updated(&[ReadOnly, Standard, Admin])).unwrap();
    assert_eq!(get::<IntegrationConnectionRow>(&w, own.as_str()).unwrap().capability_tiers, vec![ReadOnly, Standard, Admin]);
    assert_eq!((get::<IntegrationProfileRow>(&w, work.as_str()).unwrap().capability_tier, policy(&w).named(&work).unwrap().max_capability_tier), (Standard, Standard));

    // A built-in's connection is never one.
    let linear = connect(&mut w, "linear", None);
    let entry = IntegrationCatalogSyncEntry { tier: IntegrationTier::Custom, plugin_sha256: Some("sha256:ab".into()), ..hosted(&linear, &[ReadOnly]) };
    assert!(skipped(&w.hub(sync(vec![entry])).unwrap()));
}
