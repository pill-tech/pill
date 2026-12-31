//! The workspace's pill-router (`pill_router.*`, `hub.pill_router_synced`):
//! connected at a checked address, changed, synced and disconnected; its
//! key never in the record (only whether the hub holds one); the models it
//! routes merged with the member's choice of each kept; and a harness put on
//! it (`harness.set_auth`, `pill_router`) only while it is connected, left
//! on API with no provider when it is disconnected, never moved to its own
//! account or another provider.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore as _;

const URL: &str = "http://127.0.0.1:8317";

fn connect(url: &str, has_key: bool) -> Command {
    Command::PillRouterConnect(PillRouterConnect { url: url.into(), enabled: None, verify: true, has_key, key: None, secret_ref: None })
}

fn update(set: impl FnOnce(&mut PillRouterUpdate)) -> Command {
    let mut update = PillRouterUpdate { verify: false, ..PillRouterUpdate::default() };
    set(&mut update);
    Command::PillRouterUpdate(update)
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn router(w: &World) -> Option<PillRouter> {
    workspace(w).pill_router
}

fn set_auth(harness: &str, mode: AuthMode, provider: Option<&str>) -> Command {
    Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode, provider: provider.map(str::to_owned) })
}

fn invalid(rejected: Rejected) -> String {
    match rejected {
        Rejected::Invalid { reason } => reason,
        other => panic!("not refused as invalid: {other:?}"),
    }
}

fn model(id: &str) -> PillRouterModel {
    PillRouterModel { id: id.into(), aliases: Vec::new(), wires: vec![PillRouterWire::AntigravityGrant], harnesses: vec!["antigravity".into()], available: true, http_tools_supported: false, enabled: true, efforts: Vec::new(), tier_kinds: Vec::new(), speeds: Vec::new(), default_speed: None, input: None }
}

fn synced(ok: bool, models: &[&str]) -> Command {
    Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None,
        status: PillRouterStatus { ok, checked_at: 0, version: Some("1.4.0".into()), data_plane_protected: Some(true), antigravity_broker: true, capabilities_endpoint: true, grant_feedback_usage: 0, cause: (!ok).then(|| "connection refused".into()), sound: None },
        models: models.iter().map(|id| model(id)).collect(),
    })
}

/// Its Sound server is kept as an answer says it, checked, and through a
/// look that failed; gone only with an answer that names none. Its coming,
/// going and moving is said (`sound_changed`), and only that.
#[test]
fn the_sound_server_is_kept_checked_and_said_as_it_changes() {
    let mut w = World::new();
    w.ok(w.member(), connect(URL, false));
    let at = |mcp: &str, available: bool| Some(PillRouterSound { version: 1, mcp: mcp.into(), available });
    let mut look = |ok: bool, sound: Option<PillRouterSound>| {
        let Command::HubPillRouterSynced(mut said) = synced(ok, &["gemini-4-neon"]) else { unreachable!() };
        said.status.sound = sound;
        let applied = w.hub(Command::HubPillRouterSynced(said)).unwrap();
        let changed = events_of(&applied.events, EventKind::PillRouterSynced)[0].detail.get("sound_changed").cloned();
        (router(&w).unwrap().status.unwrap().sound, changed)
    };
    let yes = Some(serde_json::json!(true));
    assert_eq!(look(true, None), (None, None));
    assert_eq!(look(true, at("/v1/mcp/sound", true)), (at("/v1/mcp/sound", true), yes.clone()));
    assert_eq!(look(true, at("/v1/mcp/sound", true)), (at("/v1/mcp/sound", true), None), "as it was");
    assert_eq!(look(true, at("/v2/sound", true)), (at("/v2/sound", true), yes.clone()), "moved");
    assert_eq!(look(true, at("/v2/sound", false)), (at("/v2/sound", false), yes.clone()), "not served now");
    assert_eq!(look(true, at("/v2/sound", true)).1, yes);
    assert_eq!(look(false, None), (at("/v2/sound", true), yes.clone()), "a look that failed: kept, though no new turn is given it");
    assert_eq!(look(false, at("/v3/sound", true)), (at("/v2/sound", true), None), "a look that failed names nothing");
    assert_eq!(look(true, at("/v2/sound", true)), (at("/v2/sound", true), yes.clone()), "answering again");
    // Gone while no account could serve it: said too, for the turns that
    // have it.
    look(true, at("/v2/sound", false));
    assert_eq!(look(true, None), (None, yes.clone()), "an answer that names none");
    look(true, at("/v2/sound", true));
    assert_eq!(look(true, at("//evil.example/x", true)), (None, yes), "no path of its own");
}

fn models_of(w: &World) -> Vec<(String, bool)> {
    router(w).unwrap().models.into_values().map(|m| (m.id, m.enabled)).collect()
}

#[test]
fn pill_router_connects_at_a_checked_address_and_never_holds_its_key() {
    let mut w = World::new();
    assert_eq!(router(&w), None);
    // An address that is not one, or plain http to the internet: refused.
    for bad in ["", "router.example", "http://router.example.com", "https://user:pw@router.example", "https://router.example/?k=v", "ftp://127.0.0.1"] {
        let why = invalid(w.refused(w.member(), connect(bad, false)));
        assert!(!why.is_empty(), "{bad}");
    }
    assert_eq!(router(&w), None);
    let applied = w.ok(w.member(), connect(" http://127.0.0.1:8317/ ", true));
    assert_eq!(applied.output, Output::Done);
    let pr = router(&w).unwrap();
    assert_eq!((pr.url.as_str(), pr.enabled, pr.has_key, pr.status.clone(), pr.models.len()), (URL, true, true, None, 0));
    // Said as connected, and to be looked at; never a key.
    let set = events_of(&applied.events, EventKind::PillRouterSet);
    assert_eq!(set.len(), 1);
    assert_eq!(set[0].detail, serde_json::json!({ "url": URL, "enabled": true, "has_key": true }));
    assert_eq!(events_of(&applied.events, EventKind::PillRouterSyncWanted).len(), 1);
    // A key sent to the record is never written: it is not even read.
    let with_key: Command = serde_json::from_value(serde_json::json!({ "name": "pill_router.connect", "args": { "url": URL, "key": "sk-router-secret" } })).unwrap();
    let Command::PillRouterConnect(read) = &with_key else { panic!() };
    assert!(read.key.as_ref().is_some_and(|k| k.0 == "sk-router-secret"));
    assert!(!format!("{read:?}").contains("sk-router-secret"));
    let applied = w.ok(w.member(), with_key);
    assert!(!serde_json::to_string(&applied).unwrap().contains("sk-router-secret"));
    assert!(!serde_json::to_string(&workspace(&w)).unwrap().contains("sk-router-secret"));
    // Connected with the hub holding no key: none.
    assert!(!router(&w).unwrap().has_key);
    // Switched off when connected, if asked.
    let mut off = PillRouterConnect { url: URL.into(), enabled: Some(false), verify: true, has_key: false, key: None, secret_ref: None };
    let applied = w.ok(w.member(), Command::PillRouterConnect(off.clone()));
    assert!(!router(&w).unwrap().enabled);
    assert!(events_of(&applied.events, EventKind::PillRouterSyncWanted).is_empty(), "nothing is looked at while it is off");
    off.enabled = None;
    w.ok(w.member(), Command::PillRouterConnect(off));
    assert!(router(&w).unwrap().enabled);
}

#[test]
fn connected_again_keeps_what_was_synced_at_the_same_address_and_forgets_it_at_another() {
    let mut w = World::new();
    w.ok(w.member(), connect(URL, true));
    w.hub(synced(true, &["gemini-4-neon", "gemini-3.8-flash"])).unwrap();
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gemini-3.8-flash".into(), enabled: false }));
    // The same address, written otherwise: what was synced stays.
    w.ok(w.member(), connect("http://127.0.0.1:8317/", true));
    let pr = router(&w).unwrap();
    assert!(pr.status.is_some());
    assert_eq!(models_of(&w), vec![("gemini-3.8-flash".into(), false), ("gemini-4-neon".into(), true)]);
    // Another address: it starts again.
    w.ok(w.member(), connect("https://router.example", false));
    let pr = router(&w).unwrap();
    assert_eq!((pr.url.as_str(), pr.has_key, pr.status, pr.models.len()), ("https://router.example", false, None, 0));
}

#[test]
fn pill_router_is_changed_only_once_connected() {
    let mut w = World::new();
    for command in [update(|u| u.enabled = Some(false)), Command::PillRouterSync(PillRouterSync {}), Command::PillRouterSetModel(PillRouterSetModel { model: "m".into(), enabled: false })] {
        let why = invalid(w.refused(w.member(), command));
        assert!(why.contains("pill-router is not connected"), "{why}");
    }
    w.ok(w.member(), connect(URL, true));
    w.hub(synced(true, &["gemini-4-neon"])).unwrap();
    // Switched off, and on.
    let applied = w.ok(w.member(), update(|u| u.enabled = Some(false)));
    assert!(!router(&w).unwrap().enabled);
    assert_eq!(events_of(&applied.events, EventKind::PillRouterSet)[0].detail["enabled"], false);
    assert!(matches!(w.ok(w.member(), update(|u| u.enabled = Some(false))).output, Output::Skipped { .. }));
    w.ok(w.member(), update(|u| u.enabled = Some(true)));
    // A new address is checked, and forgets how the old one answered and
    // what it routed: nothing of the old router's is served at the new one.
    assert!(invalid(w.refused(w.member(), update(|u| u.url = Some("http://router.example.com".into())))).contains("https://"));
    w.ok(w.member(), update(|u| u.url = Some("https://router.example/".into())));
    let pr = router(&w).unwrap();
    assert_eq!((pr.url.as_str(), pr.status.is_none(), pr.models.len()), ("https://router.example", true, 0));
    // Its key let go, or a new one: the hub says which.
    w.ok(w.member(), update(|u| u.clear_key = true));
    assert!(!router(&w).unwrap().has_key);
    let why = invalid(w.refused(w.member(), update(|u| {
        u.clear_key = true;
        u.has_key = Some(true);
    })));
    assert!(why.contains("clear_key"), "{why}");
    w.ok(w.member(), update(|u| u.has_key = Some(true)));
    assert!(router(&w).unwrap().has_key);
    // A key pasted again with nothing else changed is still said, so the
    // hub takes the new one up.
    let applied = w.ok(w.member(), update(|u| u.has_key = Some(true)));
    assert_eq!(events_of(&applied.events, EventKind::PillRouterSet).len(), 1);
    // Looked at again on asking.
    let applied = w.ok(w.member(), Command::PillRouterSync(PillRouterSync {}));
    assert_eq!(events_of(&applied.events, EventKind::PillRouterSyncWanted).len(), 1);
    assert_eq!(applied.output, Output::Done);
}

#[test]
fn synced_models_keep_the_members_choices_and_survive_an_outage() {
    let mut w = World::new();
    w.ok(w.member(), connect(URL, true));
    // Not connected: nothing to sync into.
    let mut fresh = World::new();
    assert!(matches!(fresh.hub(synced(true, &["a"])).unwrap().output, Output::Skipped { .. }));
    // Its models arrive, each on.
    let applied = w.hub(synced(true, &["gemini-4-neon", "gemini-3.8-flash", "claude-opus-5-5"])).unwrap();
    assert_eq!(events_of(&applied.events, EventKind::PillRouterSynced)[0].detail, serde_json::json!({ "ok": true, "was_ok": false, "recovered": true, "models": 3, "available_again": ["claude-opus-5-5", "gemini-3.8-flash", "gemini-4-neon"] }));
    assert!(models_of(&w).iter().all(|(_, on)| *on));
    let status = router(&w).unwrap().status.unwrap();
    assert!(status.ok && status.antigravity_broker && status.checked_at == w.now && status.version.as_deref() == Some("1.4.0"));
    assert_eq!(status.grant_feedback_usage, 0, "a router that says nothing of usage reports takes none");
    // The member turns one off; one it does not route cannot be.
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-opus-5-5".into(), enabled: false }));
    assert!(matches!(w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-opus-5-5".into(), enabled: false })).output, Output::Skipped { .. }));
    assert!(invalid(w.refused(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gpt-6-sol".into(), enabled: true }))).contains("sync it first"));
    // Synced again: a new one is on, the member's off stays off, one no longer routed goes.
    w.hub(synced(true, &["claude-opus-5-5", "gemini-4-neon", "gpt-6-sol"])).unwrap();
    assert_eq!(models_of(&w), vec![("claude-opus-5-5".into(), false), ("gemini-4-neon".into(), true), ("gpt-6-sol".into(), true)]);
    // pill-router down: how it answered is kept, its models and the member's choices stay.
    w.hub(synced(false, &[])).unwrap();
    let pr = router(&w).unwrap();
    assert!(!pr.status.as_ref().unwrap().ok && pr.status.as_ref().unwrap().cause.as_deref() == Some("connection refused"));
    assert_eq!(models_of(&w), vec![("claude-opus-5-5".into(), false), ("gemini-4-neon".into(), true), ("gpt-6-sol".into(), true)]);
    // Back, but listing none (starting up): the list kept and the member's
    // choices stay, as an account's catalog does.
    w.hub(synced(true, &[])).unwrap();
    assert!(router(&w).unwrap().status.unwrap().ok);
    assert_eq!(models_of(&w), vec![("claude-opus-5-5".into(), false), ("gemini-4-neon".into(), true), ("gpt-6-sol".into(), true)]);
    // Listing only models that are not ones: the same.
    w.hub(synced(true, &["has a space"])).unwrap();
    assert_eq!(models_of(&w).len(), 3);
    // Listing models again: removed ones go, the member's off stays off.
    w.hub(synced(true, &["claude-opus-5-5"])).unwrap();
    assert_eq!(models_of(&w), vec![("claude-opus-5-5".into(), false)]);
    // A model that is not one is left out; its lists are made plain.
    let mut odd = model("  gemini-4-neon  ");
    odd.aliases = vec!["neon".into(), "neon".into(), "gemini-4-neon".into(), "has space".into()];
    odd.wires = vec![PillRouterWire::AntigravityGrant, PillRouterWire::AntigravityGrant, PillRouterWire::OpenaiChat];
    odd.harnesses = vec!["Antigravity".into(), "agy".into(), "bad id!".into()];
    odd.enabled = false;
    let bad = model("has a space");
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None, status: PillRouterStatus { ok: true, ..Default::default() }, models: vec![odd, bad] })).unwrap();
    let kept = router(&w).unwrap().models;
    assert_eq!(kept.len(), 1);
    let neon = &kept["gemini-4-neon"];
    assert_eq!(neon.aliases, vec!["neon".to_owned()]);
    assert_eq!(neon.wires, vec![PillRouterWire::AntigravityGrant, PillRouterWire::OpenaiChat]);
    assert_eq!(neon.harnesses, vec!["antigravity".to_owned()]);
    assert!(neon.enabled, "a new model is on, whatever the hub said of it");
}

/// What a look says changed since the last one that answered, only where it
/// did: that it says what it serves now (`capabilities_gained`), and the
/// models it served then and serves now by other harnesses, aliases, wires or
/// tiers (`routing_changed`). Never a list in another order, a look like the last,
/// one that failed, nor what `recovered` or `available_again` says already.
#[test]
fn a_look_says_what_pill_router_routes_otherwise_only_as_it_changes() {
    let mut w = World::new();
    w.ok(w.member(), connect(URL, false));
    let two = |id: &str| PillRouterModel { aliases: vec!["one".into(), "two".into()], wires: vec![PillRouterWire::OpenaiChat, PillRouterWire::OpenaiResponses], harnesses: vec!["codex".into(), "opencode".into()], tier_kinds: vec!["subscription".into(), "api".into()], ..model(id) };
    let mut look = |ok: bool, capabilities: bool, models: Vec<PillRouterModel>| {
        let Command::HubPillRouterSynced(mut said) = synced(ok, &[]) else { unreachable!() };
        said.status.capabilities_endpoint = capabilities;
        said.models = models;
        let applied = w.hub(Command::HubPillRouterSynced(said)).unwrap();
        let detail = events_of(&applied.events, EventKind::PillRouterSynced)[0].detail.clone();
        (detail.get("capabilities_gained").cloned(), detail.get("routing_changed").cloned())
    };
    let yes = Some(serde_json::json!(true));
    let of = |ids: &[&str]| Some(serde_json::json!(ids));
    let other = || PillRouterModel { aliases: vec!["three".into()], ..model("gemini-4-neon") };
    assert_eq!(look(true, false, vec![two("gpt-6-sol"), other()]), (None, None), "the first answer: `recovered` says it all");

    // What it serves, said where it was not.
    assert_eq!(look(true, true, vec![two("gpt-6-sol"), other()]), (yes.clone(), None));
    assert_eq!(look(true, true, vec![two("gpt-6-sol"), other()]), (None, None), "as it was");
    assert_eq!(look(true, false, vec![two("gpt-6-sol"), other()]), (None, None), "no more said: nothing gained");
    assert_eq!(look(true, true, Vec::new()), (yes, None), "said with no model listed: the list kept stays");

    // Each list in another order is the same list.
    let mut turned = two("gpt-6-sol");
    turned.aliases.reverse();
    turned.wires.reverse();
    turned.harnesses.reverse();
    turned.tier_kinds.reverse();
    assert_eq!(look(true, true, vec![other(), turned]), (None, None), "in another order");

    // Other harnesses, aliases, wires or tiers, each by itself; more or fewer.
    let changed: [fn(&mut PillRouterModel); 8] = [
        |m| m.harnesses.push("codex-security".into()),
        |m| m.harnesses.truncate(1),
        |m| m.aliases.push("sol".into()),
        |m| m.aliases.clear(),
        |m| m.wires.push(PillRouterWire::Anthropic),
        |m| m.wires.truncate(1),
        |m| m.tier_kinds.retain(|k| k == "api"),
        |m| m.tier_kinds.clear(),
    ];
    for (n, change) in changed.into_iter().enumerate() {
        let mut other_now = two("gpt-6-sol");
        change(&mut other_now);
        assert_eq!(look(true, true, vec![other_now.clone(), other()]), (None, of(&["gpt-6-sol"])), "{n}");
        assert_eq!(look(true, true, vec![other_now, other()]), (None, None), "{n}: as it was");
        assert_eq!(look(true, true, vec![two("gpt-6-sol"), other()]), (None, of(&["gpt-6-sol"])), "{n}: and back");
    }
    // Several, in id order whatever order they came in.
    assert_eq!(look(true, true, vec![model("gpt-6-sol"), model("gemini-4-neon")]), (None, of(&["gemini-4-neon", "gpt-6-sol"])));

    // One not served before or now is `available_again`'s to say, or no one's.
    let away = |m: PillRouterModel| PillRouterModel { available: false, ..m };
    assert_eq!(look(true, true, vec![away(two("gpt-6-sol")), model("gemini-4-neon")]), (None, None), "not served now");
    assert_eq!(look(true, true, vec![model("gpt-6-sol"), model("gemini-4-neon")]), (None, None), "served again");
    assert_eq!(look(true, true, vec![model("gpt-6-sol"), model("gemini-4-neon"), two("glm-5")]), (None, None), "served anew");

    // Through an outage: the look that failed says nothing, and the one
    // that answers again is `recovered`.
    assert_eq!(look(false, true, Vec::new()), (None, None));
    assert_eq!(look(true, true, vec![two("gpt-6-sol"), model("gemini-4-neon")]), (None, None));
}

/// A model the member turned off at pill-router is not served, however it is
/// routed: a change of that is not said.
#[test]
fn a_model_turned_off_at_pill_router_is_never_said_to_be_routed_otherwise() {
    let mut w = World::new();
    w.ok(w.member(), connect(URL, false));
    w.hub(synced(true, &["gemini-4-neon", "gpt-6-sol"])).unwrap();
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gpt-6-sol".into(), enabled: false }));
    let Command::HubPillRouterSynced(mut said) = synced(true, &["gemini-4-neon", "gpt-6-sol"]) else { unreachable!() };
    for model in &mut said.models {
        model.harnesses.push("codex".into());
    }
    let applied = w.hub(Command::HubPillRouterSynced(said)).unwrap();
    assert_eq!(events_of(&applied.events, EventKind::PillRouterSynced)[0].detail, serde_json::json!({ "ok": true, "was_ok": true, "recovered": false, "models": 2, "available_again": [], "routing_changed": ["gemini-4-neon"] }));
}

#[test]
fn a_harness_is_put_on_pill_router_only_while_it_is_connected() {
    let mut w = World::new();
    let why = invalid(w.refused(w.member(), set_auth("antigravity", AuthMode::PillRouter, None)));
    assert!(why.contains("pill-router is not connected"), "{why}");
    w.ok(w.member(), connect(URL, true));
    // Any harness that reaches the gateway (Muse Code among them, over
    // OpenAI's Responses API), and Antigravity (a leased account); no
    // provider named.
    for harness in ["antigravity", "claude-code", "codex", "opencode", "pi", "muse"] {
        let applied = w.ok(w.member(), set_auth(harness, AuthMode::PillRouter, None));
        assert_eq!(events_of(&applied.events, EventKind::WorkspaceRoutingSet).len(), 1, "{harness}");
        assert_eq!(workspace(&w).routing.harnesses[harness], HarnessAuth { mode: AuthMode::PillRouter, provider: None });
    }
    // By any of its names.
    assert!(matches!(w.ok(w.member(), set_auth("Muse Code", AuthMode::PillRouter, None)).output, Output::Skipped { .. }));
    // Never one whose settings never point it at the gateway: a harness a
    // member added that names no `{address}` or `{token}` would only run on
    // its own sign-in in pill-router's stead.
    w.harness("a script");
    let why = invalid(w.refused(w.member(), set_auth("a script", AuthMode::PillRouter, None)));
    assert!(why.contains("never point it at the gateway"), "{why}");
    w.ok(
        w.member(),
        Command::HarnessAdd(HarnessAdd {
            name: "a gateway script".into(),
            icon: None,
            version: "1".into(),
            from: String::new(),
            settings: [("env.MODELS_AT".to_owned(), "{address}".to_owned()), ("env.MODEL_KEY".to_owned(), "{token}".to_owned())].into_iter().collect(),
            available: false,
        }),
    );
    w.ok(w.member(), set_auth("a gateway script", AuthMode::PillRouter, None));
    assert!(invalid(w.refused(w.member(), set_auth("codex", AuthMode::PillRouter, Some("router")))).contains("provider"));
    assert!(invalid(w.refused(w.member(), set_auth("gemini-cli", AuthMode::PillRouter, None))).contains("no longer supported"));
    assert!(matches!(w.ok(w.member(), set_auth("Claude Code", AuthMode::PillRouter, None)).output, Output::Skipped { .. }));
    // As the record says it, each runs on pill-router and nothing else.
    let ws = workspace(&w);
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    for harness in ["antigravity", "claude-code", "codex", "opencode", "pi", "muse"] {
        assert_eq!(pill_proto::api::harness_auth(harness, &ws.routing, &accounts), EffectiveAuth::PillRouter, "{harness}");
    }
    // Switched off: still on pill-router (its turns are refused, never moved).
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    assert_eq!(workspace(&w).routing.harnesses["antigravity"].mode, AuthMode::PillRouter);
}

/// Disconnected: every harness on pill-router is left on API with no
/// provider chosen, as one whose API provider is removed is, so its turns
/// are refused until the member chooses; never moved to its own account (a
/// subscription signed in, or a sign-in leased elsewhere) or another API
/// provider. A harness on its account or an API provider is left alone.
#[test]
fn disconnected_harnesses_are_left_needing_a_choice_never_moved_elsewhere() {
    let mut w = World::new();
    w.account("mine");
    w.ok(w.member(), connect(URL, true));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    w.ok(w.member(), set_auth("codex", AuthMode::Account, None));
    let before = workspace(&w).routing.harnesses.clone();
    let applied = w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    assert_eq!(applied.output, Output::Done);
    let ws = workspace(&w);
    assert_eq!(ws.pill_router, None);
    let off = HarnessAuth { mode: AuthMode::Api, provider: None };
    for harness in ["antigravity", "claude-code", "opencode"] {
        assert_eq!(ws.routing.harnesses[harness], off, "{harness}");
    }
    assert_eq!(ws.routing.harnesses["codex"], before["codex"]);
    assert_eq!(events_of(&applied.events, EventKind::PillRouterSet)[0].detail, serde_json::Value::Null);
    assert_eq!(events_of(&applied.events, EventKind::WorkspaceRoutingSet).len(), 1);
    // Nothing runs on them now: no account, no provider.
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    for harness in ["antigravity", "claude-code", "opencode"] {
        assert_eq!(pill_proto::api::harness_auth(harness, &ws.routing, &accounts), EffectiveAuth::Api { provider: None }, "{harness}");
        assert!(!pill_proto::api::auth_ready(harness, &ws.routing, &accounts), "{harness}");
    }
    // Disconnected again: nothing to do.
    assert!(matches!(w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {})).output, Output::Skipped { .. }));
    // Connected again, nothing is put back on it by itself.
    w.ok(w.member(), connect(URL, false));
    assert_eq!(workspace(&w).routing.harnesses["antigravity"], off);
}

/// Every pill-router command a member sends is his; the hub's own report
/// is the hub's alone.
#[test]
fn the_hubs_report_of_pill_router_is_the_hubs_alone() {
    let mut w = World::new();
    w.ok(w.member(), connect(URL, true));
    assert!(matches!(w.send(w.member(), synced(true, &["a"])), Err(Rejected::HubOnly { .. })));
    assert!(router(&w).unwrap().models.is_empty());
}

fn named_model(w: &mut World, name: &str, harness: &str) {
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: name.into(),
            names: ModelNames { harnesses: vec![HarnessName { harness: harness.into(), name: name.into() }], providers: Vec::new() },
            efforts: Vec::new(),
            accounts: Vec::new(),
        }),
    );
}

fn thread_on(w: &mut World, model: &str, harness: &str) -> Result<Applied, Rejected> {
    let mut create = new_thread(None, "A thread");
    create.model = Some(model.into());
    create.harness = Some(harness.into());
    w.send(w.member(), Command::ThreadCreate(create))
}

/// pill-router connected and on: every harness put on it is ready
/// (`auth_ready_with`), Antigravity on a leased account and the rest through
/// the gateway, each running only the models pill-router routes to it
/// (`could_run`). Before it syncs a model, nothing runs on it in Claude Code
/// or Codex (Antigravity runs what it runs on its own account); switched
/// off, nothing at all; never moved to anything else.
#[test]
fn harnesses_on_pill_router_run_the_models_it_routes_to_them() {
    let mut w = World::new();
    for harness in ["antigravity", "claude-code", "codex", "opencode"] {
        w.harness(harness);
    }
    named_model(&mut w, "agy-model", "antigravity");
    named_model(&mut w, "claude-model", "claude-code");
    w.ok(w.member(), connect(URL, false));
    for harness in ["antigravity", "claude-code", "codex", "opencode"] {
        w.ok(w.member(), set_auth(harness, AuthMode::PillRouter, None));
    }
    let ws = workspace(&w);
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    for harness in ["antigravity", "claude-code", "codex", "opencode"] {
        assert!(pill_proto::api::auth_ready_with(harness, &ws.routing, &accounts, ws.pill_router.as_ref()), "{harness}");
        assert!(!pill_proto::api::auth_ready(harness, &ws.routing, &accounts), "{harness}: with no pill-router given, nothing");
    }
    // Nothing synced: a model pill-router does not route runs in no harness
    // on it but Antigravity, which runs on its leased account.
    assert!(thread_on(&mut w, "claude-model", "claude-code").is_err());
    thread_on(&mut w, "agy-model", "antigravity").expect("Antigravity on pill-router, nothing synced");

    // Synced: each model it routes, in the harnesses it serves it to.
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None,
        status: PillRouterStatus { ok: true, capabilities_endpoint: true, ..Default::default() },
        models: vec![
            http_model("claude-opus-5-5", &[PillRouterWire::Anthropic, PillRouterWire::OpenaiChat], &[]),
            http_model("gpt-6-sol", &[PillRouterWire::OpenaiResponses, PillRouterWire::OpenaiChat], &[]),
            http_model("glm-5", &[PillRouterWire::OpenaiChat], &["opencode"]),
        ],
    }))
    .unwrap();
    thread_on(&mut w, "claude-opus-5-5", "claude-code").expect("Claude on pill-router in Claude Code");
    thread_on(&mut w, "gpt-6-sol", "codex").expect("GPT on pill-router in Codex");
    thread_on(&mut w, "glm-5", "opencode").expect("a model named for OpenCode in it");
    thread_on(&mut w, "claude-opus-5-5", "opencode").expect("OpenCode runs any maker's");
    assert!(thread_on(&mut w, "claude-opus-5-5", "codex").is_err(), "never another maker's model in a maker's harness");
    assert!(thread_on(&mut w, "glm-5", "claude-code").is_err(), "only the harnesses it names");
    assert!(thread_on(&mut w, "claude-model", "claude-code").is_err(), "a model it does not route, still none");
    // Out of quota for now: still runs (never swapped for another).
    let mut later = router(&w).unwrap().models["gpt-6-sol"].clone();
    later.available = false;
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None,
        status: PillRouterStatus { ok: true, ..Default::default() },
        models: vec![later, http_model("claude-opus-5-5", &[PillRouterWire::Anthropic], &[]), http_model("glm-5", &[PillRouterWire::OpenaiChat], &["opencode"])],
    }))
    .unwrap();
    thread_on(&mut w, "gpt-6-sol", "codex").expect("unavailable for now, still the model");
    // A model the member turns off runs nowhere, and on again runs.
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gpt-6-sol".into(), enabled: false }));
    assert!(thread_on(&mut w, "gpt-6-sol", "codex").is_err());
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gpt-6-sol".into(), enabled: true }));
    thread_on(&mut w, "gpt-6-sol", "codex").expect("on again");
    // Switched off: no harness on it is ready, and nothing runs on it.
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    let ws = workspace(&w);
    assert!(!pill_proto::api::auth_ready_with("claude-code", &ws.routing, &accounts, ws.pill_router.as_ref()));
    assert!(thread_on(&mut w, "claude-opus-5-5", "claude-code").is_err());
    // Claude Code back on its account (nothing signed in: the node's own):
    // a model it names runs again.
    w.ok(w.member(), set_auth("claude-code", AuthMode::Account, None));
    thread_on(&mut w, "claude-model", "claude-code").expect("Claude Code on its account");
}

fn http_model(id: &str, wires: &[PillRouterWire], harnesses: &[&str]) -> PillRouterModel {
    PillRouterModel { id: id.into(), aliases: Vec::new(), wires: wires.to_vec(), harnesses: harnesses.iter().map(|h| (*h).to_owned()).collect(), available: true, http_tools_supported: true, enabled: true, efforts: Vec::new(), tier_kinds: Vec::new(), speeds: Vec::new(), default_speed: None, input: None }
}

/// Each model pill-router routes has a model row, with no account (no
/// account's name is ever put on it), up while the member leaves it on and
/// removed once they turn it off, so it is chosen with no account added. A
/// row an account serves is left to the account.
#[test]
fn synced_models_get_model_rows_with_no_account() {
    let mut w = World::new();
    w.ok(w.member(), connect(URL, false));
    assert!(w.store.find::<Model>("claude-opus-5-5").unwrap().is_none());
    let applied = w.hub(Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None,
        status: PillRouterStatus { ok: true, ..Default::default() },
        models: vec![http_model("claude-opus-5-5", &[PillRouterWire::Anthropic], &[]), http_model("gpt-6-sol", &[PillRouterWire::OpenaiResponses], &[])],
    }))
    .unwrap();
    assert_eq!(events_of(&applied.events, EventKind::ModelAdded).len(), 2);
    for id in ["claude-opus-5-5", "gpt-6-sol"] {
        let row = w.store.find::<Model>(id).unwrap().expect(id);
        assert!(row.accounts.is_empty(), "{id}: {:?}", row.accounts);
        assert_eq!(row.state, ModelState::Up, "{id}");
    }
    // Turned off: its row gone; on again: back, up.
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gpt-6-sol".into(), enabled: false }));
    assert!(w.store.find::<Model>("gpt-6-sol").unwrap().is_none());
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gpt-6-sol".into(), enabled: true }));
    assert_eq!(w.store.find::<Model>("gpt-6-sol").unwrap().unwrap().state, ModelState::Up);
    // Synced again: nothing added twice.
    let applied = w.hub(Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None,
        status: PillRouterStatus { ok: true, ..Default::default() },
        models: vec![http_model("claude-opus-5-5", &[PillRouterWire::Anthropic], &[]), http_model("gpt-6-sol", &[PillRouterWire::OpenaiResponses], &[])],
    }))
    .unwrap();
    assert!(events_of(&applied.events, EventKind::ModelAdded).is_empty());
    // Turned off, another: gone.
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-opus-5-5".into(), enabled: false }));
    assert!(w.store.find::<Model>("claude-opus-5-5").unwrap().is_none());
    assert!(w.store.all::<Account>().unwrap().is_empty(), "no account is made for pill-router");
}

/// The gateway's views of pill-router: one per wire it serves models in,
/// for the harnesses on it but Antigravity, each sent only what it may run;
/// keyless while the hub holds no key, keyed with the hub's key name when it
/// does; and a fourth, `pill-router:antigravity`, of the grant broker's
/// lease while Antigravity is on it (a sign-in no request goes to). None
/// while it is off, or with no harness on it.
#[test]
fn the_gateways_views_of_pill_router_follow_its_wires_and_harnesses() {
    use pill_proto::api::{PILL_ROUTER_GATEWAY_ANTHROPIC as ANTHROPIC, PILL_ROUTER_GATEWAY_ANTIGRAVITY as ANTIGRAVITY, PILL_ROUTER_GATEWAY_OPENAI_CHAT as CHAT, PILL_ROUTER_GATEWAY_OPENAI_RESPONSES as RESPONSES};
    let mut w = World::new();
    for harness in ["antigravity", "claude-code", "codex", "opencode"] {
        w.harness(harness);
    }
    w.ok(w.member(), connect(URL, false));
    let synced = || {
        Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None,
            status: PillRouterStatus { ok: true, ..Default::default() },
            models: vec![
                http_model("claude-opus-5-5", &[PillRouterWire::Anthropic, PillRouterWire::OpenaiChat], &[]),
                http_model("gpt-6-sol", &[PillRouterWire::OpenaiResponses, PillRouterWire::OpenaiChat], &[]),
                http_model("glm-5", &[PillRouterWire::OpenaiChat], &["opencode"]),
                http_model("gemini-4-neon", &[PillRouterWire::AntigravityGrant], &["antigravity"]),
            ],
        })
    };
    w.hub(synced()).unwrap();
    let views = |w: &World| -> Vec<AccountView> { w.store.accounts().unwrap().into_iter().filter(|v| pill_proto::api::pill_router_view_name(&v.name)).collect() };
    assert!(views(&w).is_empty(), "no harness on it yet");
    for harness in ["antigravity", "claude-code", "codex", "opencode"] {
        w.ok(w.member(), set_auth(harness, AuthMode::PillRouter, None));
    }
    let made = views(&w);
    let names: Vec<&str> = made.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, [ANTHROPIC, ANTIGRAVITY, CHAT, RESPONSES]);
    let view = |name: &str| made.iter().find(|v| v.name == name).unwrap().clone();
    let (anthropic, chat, responses) = (view(ANTHROPIC), view(CHAT), view(RESPONSES));
    // Antigravity's: a sign-in of the grant broker's lease, running
    // Antigravity alone, listing what the broker leases; never a request's.
    let broker = view(ANTIGRAVITY);
    assert_eq!((broker.provider.as_str(), broker.kind, broker.state, broker.format.as_str()), ("pill-router", AccountKind::SignIn, AccountState::Ok, "gemini"));
    assert_eq!(broker.harnesses, ["antigravity"]);
    assert!(broker.only_harnesses && broker.leased && broker.credential.is_empty() && broker.key_in.is_none());
    assert_eq!(broker.models.keys().map(String::as_str).collect::<Vec<_>>(), ["gemini-4-neon"]);
    for v in [&anthropic, &chat, &responses] {
        assert_eq!((v.provider.as_str(), v.kind, v.address.as_str(), v.state), ("pill-router", AccountKind::Key, URL, AccountState::Ok));
        assert_eq!(v.harnesses, ["claude-code", "codex", "opencode"], "never Antigravity: it runs on a leased account");
        assert!(v.only_harnesses && !v.billed_by_use && !v.leased);
        assert_eq!((v.credential.as_str(), &v.key_in), ("", &Some(KeyIn::None)), "no key held: none sent");
    }
    assert_eq!((anthropic.format.as_str(), anthropic.models.keys().map(String::as_str).collect::<Vec<_>>()), ("messages", vec!["claude-opus-5-5"]));
    assert_eq!((responses.format.as_str(), responses.models.keys().map(String::as_str).collect::<Vec<_>>()), ("responses", vec!["gpt-6-sol"]));
    // Chat completions: only what the Responses view does not serve already.
    assert_eq!((chat.format.as_str(), chat.models.keys().map(String::as_str).collect::<Vec<_>>()), ("chat", vec!["claude-opus-5-5", "glm-5"]));
    // Each harness is sent only what it may run.
    assert_eq!(anthropic.withheld.get("codex"), Some(&vec!["claude-opus-5-5".to_owned()]));
    assert_eq!(anthropic.withheld.get("claude-code"), None);
    assert_eq!(responses.withheld.get("claude-code"), Some(&vec!["gpt-6-sol".to_owned()]));
    assert_eq!(chat.withheld.get("claude-code"), Some(&vec!["glm-5".to_owned()]));
    assert_eq!(chat.withheld.get("codex"), Some(&vec!["claude-opus-5-5".to_owned(), "glm-5".to_owned()]));
    assert_eq!(chat.withheld.get("opencode"), None);
    // What each model can do, as the gateway's `/v1/models` tells a harness:
    // whether it takes tools as pill-router says, its limits as its id does.
    assert_eq!(anthropic.model_caps["claude-opus-5-5"].supports_tools, Some(true));
    assert_eq!(chat.model_caps.keys().map(String::as_str).collect::<Vec<_>>(), ["claude-opus-5-5", "glm-5"]);
    // With a key held: keyed, by the name the hub keeps it under.
    w.ok(w.member(), update(|u| u.has_key = Some(true)));
    for v in views(&w).into_iter().filter(|v| v.name != ANTIGRAVITY) {
        assert_eq!(v.credential, "pill-router:key");
        let keyed = if v.name == ANTHROPIC { KeyIn::Header("x-api-key".into()) } else { KeyIn::Bearer };
        assert_eq!(v.key_in, Some(keyed), "{}", v.name);
    }
    // A model turned off leaves its views; a view left with none goes.
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gpt-6-sol".into(), enabled: false }));
    let names: Vec<String> = views(&w).into_iter().map(|v| v.name).collect();
    assert_eq!(names, [ANTHROPIC, ANTIGRAVITY, CHAT]);
    // Antigravity's is the broker's alone: none while it leases nothing on,
    // or while Antigravity is on its own account.
    assert!(views(&w).iter().find(|v| v.name == ANTIGRAVITY).unwrap().credential.is_empty(), "a key held is never the broker view's");
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gemini-4-neon".into(), enabled: false }));
    assert!(views(&w).iter().all(|v| v.name != ANTIGRAVITY));
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gemini-4-neon".into(), enabled: true }));
    w.ok(w.member(), set_auth("antigravity", AuthMode::Account, None));
    assert!(views(&w).iter().all(|v| v.name != ANTIGRAVITY));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    // Switched off, or disconnected: none.
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    assert!(views(&w).is_empty());
    w.ok(w.member(), update(|u| u.enabled = Some(true)));
    assert_eq!(views(&w).len(), 3);
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    assert!(views(&w).is_empty());
}

/// Sending no key, a view's name and pill-router's provider are the hub's
/// views' alone: no account, nor API provider, takes them.
#[test]
fn no_account_takes_pill_routers_keyless_way_its_names_or_its_provider() {
    let mut w = World::new();
    let add = |name: &str, provider: &str, key_in: Option<KeyIn>| {
        Command::AccountAdd(AccountAdd {
            name: name.into(),
            provider: provider.into(),
            kind: AccountKind::Key,
            plan: String::new(),
            format: "messages".into(),
            address: "https://models.example".into(),
            credential: "a key".into(),
            key_in,
            models: Default::default(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        })
    };
    let why = invalid(w.refused(w.member(), add("open", "a provider", Some(KeyIn::None))));
    assert!(why.contains("key_in: none"), "{why}");
    for name in ["pill-router:anthropic", "Pill-Router:mine"] {
        let why = invalid(w.refused(w.member(), add(name, "a provider", None)));
        assert!(why.contains("pill-router:"), "{name}: {why}");
    }
    let why = invalid(w.refused(w.member(), add("mine", "pill-router", None)));
    assert!(why.contains("Settings → Harnesses"), "{why}");
    let api: Command = serde_json::from_value(serde_json::json!({ "name": "api_provider.add", "args": { "name": "pill-router:openai-chat", "preset": "openrouter", "credential": "api:x", "models": { "m": "m" } } })).unwrap();
    assert!(invalid(w.refused(w.member(), api)).contains("pill-router:"));
    // Any other is as before.
    w.ok(w.member(), add("fine", "a provider", Some(KeyIn::Bearer)));
    assert!(w.store.accounts().unwrap().iter().all(|v| !pill_proto::api::pill_router_view_name(&v.name)));
}

fn synced_with(models: Vec<PillRouterModel>) -> Command {
    Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None, status: PillRouterStatus { ok: true, ..Default::default() }, models })
}

fn model_row(w: &World, name: &str) -> Model {
    w.store.find::<Model>(name).unwrap().unwrap_or_else(|| panic!("no row for {name}"))
}

/// P1-1 (a): Muse Code on its own sign-in runs a model pill-router routes
/// (it made the model's row) as it would with no pill-router: pill-router
/// narrows the harnesses on it alone.
#[test]
fn a_harness_on_its_own_sign_in_runs_a_model_pill_router_also_routes() {
    let mut w = World::new();
    for harness in ["muse", "opencode"] {
        w.harness(harness);
    }
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    w.hub(synced_with(vec![http_model("muse-spark-1.3", &[PillRouterWire::OpenaiChat], &["opencode", "pi"])])).unwrap();
    let row = model_row(&w, "muse-spark-1.3");
    assert!(row.from_pill_router && row.state == ModelState::Up);
    thread_on(&mut w, "muse-spark-1.3", "muse").expect("Muse Code on its own sign-in still runs it");
    thread_on(&mut w, "muse-spark-1.3", "opencode").expect("OpenCode runs it on pill-router");
    // pill-router switched off: OpenCode on it no longer runs it; its row
    // is gone, and Muse Code still runs it.
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    assert!(thread_on(&mut w, "muse-spark-1.3", "opencode").is_err());
    assert!(w.store.find::<Model>("muse-spark-1.3").unwrap().is_none());
    thread_on(&mut w, "muse-spark-1.3", "muse").expect("Muse Code, pill-router off");
}

/// P1-1 (b): Claude Code on its node's own sign-in keeps a model a member
/// named for it, which pill-router routes too, after the member turns the
/// model off at pill-router and switches pill-router off: neither is
/// Claude Code's, and the member's row is never turned off by pill-router.
#[test]
fn a_named_row_on_a_node_sign_in_survives_pill_router_being_switched_off() {
    let mut w = World::new();
    w.harness("claude-code");
    w.harness("opencode");
    named_model(&mut w, "claude-model", "claude-code");
    let before = model_row(&w, "claude-model");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    w.hub(synced_with(vec![http_model("claude-model", &[PillRouterWire::Anthropic], &[])])).unwrap();
    assert!(!model_row(&w, "claude-model").from_pill_router, "it was the member's before pill-router routed it");
    thread_on(&mut w, "claude-model", "claude-code").expect("before");
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-model".into(), enabled: false }));
    thread_on(&mut w, "claude-model", "claude-code").expect("the model off at pill-router");
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    thread_on(&mut w, "claude-model", "claude-code").expect("pill-router switched off");
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    thread_on(&mut w, "claude-model", "claude-code").expect("pill-router disconnected");
    let after = model_row(&w, "claude-model");
    assert_eq!((after.state, after.from_pill_router), (before.state, false), "never touched");
}

/// A model with no harness named is never moved onto pill-router while a
/// harness off it runs it: the thread starts in the one off it.
#[test]
fn a_model_named_with_no_harness_prefers_one_off_pill_router() {
    let mut w = World::new();
    for harness in ["muse", "opencode"] {
        w.harness(harness);
    }
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    w.hub(synced_with(vec![http_model("glm-5", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
    let mut create = new_thread(None, "No harness named");
    create.model = Some("glm-5".into());
    let id: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let thread: Thread = w.store.find::<Thread>(id.as_str()).unwrap().unwrap();
    assert_eq!(thread.harness.as_deref(), Some("muse"), "off pill-router first");
    // Only harnesses on pill-router run it: one of those.
    let mut only = World::new();
    only.harness("opencode");
    only.ok(only.member(), connect(URL, false));
    only.ok(only.member(), set_auth("opencode", AuthMode::PillRouter, None));
    only.hub(synced_with(vec![http_model("glm-5", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
    let mut create = new_thread(None, "Only on pill-router");
    create.model = Some("glm-5".into());
    let id: ThreadId = made(&only.ok(only.member(), Command::ThreadCreate(create)));
    let thread: Thread = only.store.find::<Thread>(id.as_str()).unwrap().unwrap();
    assert_eq!(thread.harness.as_deref(), Some("opencode"));
}

/// P2-2 / M4 / P1-A: the rows pill-router made are removed once it stops
/// routing them (a later look drops one, the member turns one off,
/// switched off, a new address, a disconnect), so the id is unknown to the
/// record again as before, and made again (up) once it routes them; a row
/// it did not make, one a member changed since, or one an account serves,
/// is never touched.
#[test]
fn pill_routers_own_rows_follow_it_and_no_other_row_does() {
    let mut w = World::new();
    w.account("serving");
    w.harness("opencode");
    named_model(&mut w, "members-model", "opencode");
    w.ok(w.member(), connect(URL, false));
    let three = || synced_with(vec![http_model("a-1", &[PillRouterWire::OpenaiChat], &[]), http_model("b-2", &[PillRouterWire::OpenaiChat], &[]), http_model("members-model", &[PillRouterWire::OpenaiChat], &[])]);
    w.hub(three()).unwrap();
    let state = |w: &World, name: &str| w.store.find::<Model>(name).unwrap().map(|row| row.state);
    assert_eq!((state(&w, "a-1"), state(&w, "b-2")), (Some(ModelState::Up), Some(ModelState::Up)));
    let members = model_row(&w, "members-model");
    // A later look that drops one: that one gone.
    let applied = w.hub(synced_with(vec![http_model("a-1", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
    assert_eq!((state(&w, "a-1"), state(&w, "b-2")), (Some(ModelState::Up), None));
    assert_eq!(events_of(&applied.events, EventKind::ModelRemoved).len(), 1);
    // Routed again: made again, up, and pill-router's.
    w.hub(three()).unwrap();
    assert_eq!(state(&w, "b-2"), Some(ModelState::Up));
    assert!(model_row(&w, "b-2").from_pill_router);
    // Turned off by the member at pill-router: gone; on again: back.
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "b-2".into(), enabled: false }));
    assert_eq!(state(&w, "b-2"), None);
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "b-2".into(), enabled: true }));
    assert_eq!(state(&w, "b-2"), Some(ModelState::Up));
    // Switched off: gone; on: back.
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    assert_eq!((state(&w, "a-1"), state(&w, "b-2")), (None, None));
    w.ok(w.member(), update(|u| u.enabled = Some(true)));
    assert_eq!((state(&w, "a-1"), state(&w, "b-2")), (Some(ModelState::Up), Some(ModelState::Up)));
    // An account serving one of them (a member's change: no longer
    // pill-router's to remove), and a member naming another: theirs.
    w.ok(w.member(), Command::ModelUpdate(serde_json::from_value(serde_json::json!({ "model": "a-1", "accounts": ["serving"] })).unwrap()));
    assert!(!model_row(&w, "a-1").from_pill_router);
    w.ok(w.member(), Command::ModelUpdate(serde_json::from_value(serde_json::json!({ "model": "b-2", "efforts": ["low", "high"] })).unwrap()));
    assert!(!model_row(&w, "b-2").from_pill_router, "a member's change makes it theirs");
    // A new address: what the old one routed is forgotten; the member's
    // rows stay as they are.
    w.ok(w.member(), update(|u| u.url = Some("https://router.example".into())));
    assert!(router(&w).unwrap().models.is_empty(), "nothing of the old router's served at the new one");
    assert_eq!(state(&w, "a-1"), Some(ModelState::Up), "an account serves it: untouched");
    assert_eq!(state(&w, "b-2"), Some(ModelState::Up), "the member changed it: untouched");
    // One it still makes: gone on a disconnect.
    w.hub(synced_with(vec![http_model("c-3", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
    assert_eq!(state(&w, "c-3"), Some(ModelState::Up));
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    assert_eq!(state(&w, "c-3"), None);
    // The member's own row: never touched at any point.
    assert_eq!(model_row(&w, "members-model"), members);
}

/// P1-A at the turn: Muse Code on its own sign-in, on a model pill-router
/// routes (its row pill-router's), starts its turns whatever pill-router
/// does: the gateway reporting the row off, the member turning the model
/// off at pill-router, pill-router switched off, disconnected. Never
/// queued on the model.
#[test]
fn a_harness_off_pill_router_starts_its_turns_whatever_pill_router_does() {
    let mut w = World::new();
    for harness in ["muse", "opencode"] {
        w.harness(harness);
    }
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    w.hub(synced_with(vec![http_model("muse-spark-1.3", &[PillRouterWire::OpenaiChat], &["opencode", "pi"])])).unwrap();
    assert!(model_row(&w, "muse-spark-1.3").from_pill_router);
    let threads: Vec<ThreadId> = (0..4).map(|n| made(&thread_on(&mut w, "muse-spark-1.3", "muse").unwrap_or_else(|why| panic!("thread {n}: {why:?}")))).collect();
    let starts = |w: &mut World, thread: &ThreadId, after: &str| {
        let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert!(!matches!(wanted.output, Output::Queued { waits_for: Capacity::Model { .. }, .. }), "after {after}: {:?}", wanted.output);
        assert_eq!(wanted.output, Output::Started, "after {after}");
    };
    // The gateway says the row is off (no view lists it), before pill-router stops routing it.
    w.hub(Command::HubModelState(ModelStateSet { model: "muse-spark-1.3".into(), state: ModelState::Off })).unwrap();
    assert_eq!(model_row(&w, "muse-spark-1.3").state, ModelState::Off);
    starts(&mut w, &threads[0], "the gateway said it is off");
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "muse-spark-1.3".into(), enabled: false }));
    starts(&mut w, &threads[1], "set_model(false)");
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "muse-spark-1.3".into(), enabled: true }));
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    starts(&mut w, &threads[2], "update { enabled: false }");
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    starts(&mut w, &threads[3], "disconnect");
}

/// M1: what the hub found at an address since changed, or with a key since
/// put or let go, is never kept. P2-6: the event says when pill-router
/// answers as it should again (`recovered`), and an answer like the last
/// one does not.
#[test]
fn a_stale_look_is_never_kept_and_only_a_recovery_is_said() {
    let mut w = World::new();
    w.ok(w.member(), connect(URL, false));
    let looked = |url: &str, has_key: bool, ok: bool| {
        Command::HubPillRouterSynced(HubPillRouterSynced {
            url: Some(url.into()),
            has_key: Some(has_key),
            status: PillRouterStatus { ok, ..Default::default() },
            models: vec![http_model("glm-5", &[PillRouterWire::OpenaiChat], &[])],
        })
    };
    for stale in [looked("https://elsewhere.example", false, true), looked(URL, true, true)] {
        assert!(matches!(w.hub(stale).unwrap().output, Output::Skipped { .. }));
        assert!(router(&w).unwrap().models.is_empty() && router(&w).unwrap().status.is_none());
    }
    let recovered = |applied: &Applied| events_of(&applied.events, EventKind::PillRouterSynced)[0].detail["recovered"].clone();
    // The first answer that is ok: recovered.
    assert_eq!(recovered(&w.hub(looked(URL, false, true)).unwrap()), true);
    // Ok again, every five minutes: nothing recovered.
    let again = w.hub(looked(URL, false, true)).unwrap();
    assert_eq!(recovered(&again), false);
    assert_eq!(events_of(&again.events, EventKind::PillRouterSynced)[0].detail["was_ok"], true);
    // Down, then back: recovered once.
    assert_eq!(recovered(&w.hub(looked(URL, false, false)).unwrap()), false);
    assert_eq!(recovered(&w.hub(looked(URL, false, true)).unwrap()), true);
}

/// P2-3: a thread the gateway puts on one of pill-router's views has the
/// view written on its row, in place of any account it was on, while
/// pill-router is on and its work is in no sealed compartment.
#[test]
fn a_thread_bound_to_a_view_has_the_view_on_its_row() {
    let mut w = World::new();
    w.account("before");
    w.ok(w.member(), connect(URL, false));
    let thread = w.thread(None, "On pill-router");
    let bind = |account: &str| Command::HubThreadBound(serde_json::from_value(serde_json::json!({ "thread": thread.to_string(), "account": account, "why": "explore" })).unwrap());
    w.hub(bind("before")).unwrap();
    w.hub(bind(pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_CHAT)).unwrap();
    let row: Thread = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.account.map(|a| a.name).as_deref(), Some(pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_CHAT), "no stale account left");
    // A name that only looks like one, or pill-router switched off: refused.
    assert!(w.hub(bind("pill-router:made-up")).is_err());
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    assert!(w.hub(bind(pill_proto::api::PILL_ROUTER_GATEWAY_ANTHROPIC)).is_err());
}

/// Deviation 3 (Option A) and 4: Antigravity on pill-router runs what the
/// grant broker leases it whatever maker's (`api::pill_router_grants`), and
/// nothing pill-router serves over HTTP alone; on its own account it is held
/// to its maker's family as before; Claude Code and Codex on pill-router keep
/// their family gate.
#[test]
fn antigravity_on_pill_router_runs_what_the_grant_broker_leases_whatever_maker() {
    use PillRouterWire::*;
    let mut w = World::new();
    for harness in ["antigravity", "claude-code", "codex", "opencode"] {
        w.harness(harness);
    }
    w.ok(w.member(), connect(URL, false));
    for harness in ["antigravity", "claude-code", "codex", "opencode"] {
        w.ok(w.member(), set_auth(harness, AuthMode::PillRouter, None));
    }
    w.hub(synced_with(vec![
        http_model("claude-sonnet-4-6", &[AntigravityGrant], &[]),
        http_model("gpt-oss-120b-medium", &[AntigravityGrant], &[]),
        http_model("gemini-4-neon", &[AntigravityGrant], &[]),
        http_model("claude-opus-5-5", &[Anthropic, AntigravityGrant], &[]),
        http_model("glm-5", &[OpenaiChat], &[]),
        http_model("deepseek-v3", &[OpenaiChat], &["antigravity", "opencode"]),
    ]))
    .unwrap();
    // Leased: Antigravity's, another maker's model too, never blocked by family.
    for model in ["claude-sonnet-4-6", "gpt-oss-120b-medium", "gemini-4-neon", "claude-opus-5-5"] {
        thread_on(&mut w, model, "antigravity").unwrap_or_else(|e| panic!("{model} in Antigravity on pill-router: {e:?}"));
    }
    // Over HTTP alone, of no maker's family or named for Antigravity: never.
    for model in ["glm-5", "deepseek-v3"] {
        assert!(thread_on(&mut w, model, "antigravity").is_err(), "{model}: not leased");
        thread_on(&mut w, model, "opencode").unwrap_or_else(|e| panic!("{model} in OpenCode: {e:?}"));
    }
    // Claude Code and Codex on pill-router: the family gate as before.
    thread_on(&mut w, "claude-opus-5-5", "claude-code").expect("Claude in Claude Code");
    assert!(thread_on(&mut w, "claude-opus-5-5", "codex").is_err(), "never Claude in Codex");
    assert!(thread_on(&mut w, "claude-sonnet-4-6", "claude-code").is_err(), "leased alone: no HTTP wire for Claude Code");
    // No harness named: Antigravity is the one harness a leased-only model runs in.
    let mut create = new_thread(None, "Leased, no harness named");
    create.model = Some("claude-sonnet-4-6".into());
    let id: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    assert_eq!(w.store.find::<Thread>(id.as_str()).unwrap().unwrap().harness.as_deref(), Some("antigravity"));
    // Antigravity back on its own account: held to its family again, a
    // Gemini (or no maker's) model runs, another maker's never.
    w.ok(w.member(), set_auth("antigravity", AuthMode::Account, None));
    assert!(thread_on(&mut w, "claude-sonnet-4-6", "antigravity").is_err(), "on its own account: Claude is another maker's");
    thread_on(&mut w, "gemini-4-neon", "antigravity").expect("Gemini on its own account");
    thread_on(&mut w, "gpt-oss-120b-medium", "antigravity").expect("open weights: of no maker's family");
    // pill-router switched off: nothing is leased, nothing granted.
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    assert!(thread_on(&mut w, "claude-sonnet-4-6", "antigravity").is_err());
}

fn tiered(id: &str, wires: &[PillRouterWire], harnesses: &[&str], kinds: &[&str]) -> PillRouterModel {
    PillRouterModel { tier_kinds: kinds.iter().map(|k| (*k).to_owned()).collect(), ..http_model(id, wires, harnesses) }
}

/// Muse Code on pill-router runs whatever maker's models pill-router names
/// it for over the Responses API: those on a subscription at once, those on
/// an API key once it turns them on, its own list bounding neither; and
/// never one it is not named for. The gateway's view withholds the same.
/// Back on its own account it runs Meta's alone.
#[test]
fn muse_code_on_pill_router_runs_what_it_is_named_for_subscriptions_first() {
    use pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_RESPONSES as RESPONSES;
    use PillRouterWire::*;
    let mut w = World::new();
    for harness in ["muse", "codex", "opencode"] {
        w.harness(harness);
    }
    // Its node lists Meta's models: a list that bounds nothing here.
    w.hub(Command::HubHarnessModelsDiscovered(HarnessModelsDiscovered {
        harness: "muse".into(),
        models: vec![pill_proto::wire::DiscoveredHarnessModel { id: "muse-spark-1.3".into(), ..Default::default() }],
        keep_unlisted: false,
        none_listed: false,
    }))
    .unwrap();
    w.ok(w.member(), connect(URL, false));
    let wires = [OpenaiResponses, OpenaiChat];
    w.hub(synced_with(vec![
        tiered("gpt-6-sol", &wires, &["codex", "muse", "opencode"], &["subscription", "api"]),
        tiered("gpt-6-api", &wires, &["codex", "muse", "opencode"], &["api"]),
        tiered("glm-5.3", &wires, &["opencode"], &["subscription"]),
    ]))
    .unwrap();
    for harness in ["muse", "opencode"] {
        w.ok(w.member(), set_auth(harness, AuthMode::PillRouter, None));
    }
    let withheld = |w: &World, harness: &str| w.store.accounts().unwrap().into_iter().find(|v| v.name == RESPONSES).unwrap().withheld.get(harness).cloned().unwrap_or_default();
    thread_on(&mut w, "gpt-6-sol", "muse").expect("on a subscription: on");
    assert!(thread_on(&mut w, "gpt-6-api", "muse").is_err(), "on an API key alone: off until turned on");
    assert!(thread_on(&mut w, "glm-5.3", "muse").is_err(), "not named for it");
    assert_eq!(withheld(&w, "muse"), ["glm-5.3", "gpt-6-api"]);
    assert!(withheld(&w, "opencode").is_empty());
    thread_on(&mut w, "gpt-6-api", "opencode").expect("the default is Muse Code's alone");
    assert_eq!(model_row(&w, "gpt-6-api").state, ModelState::Up, "its row is there to be turned on");
    // Turned on for itself, and refused what it is not named for.
    let set = |model: &str| Command::HarnessSetModel(HarnessSetModel { harness: "muse".into(), source: None, model: model.into(), enabled: Some(true) });
    w.ok(w.member(), set("gpt-6-api"));
    thread_on(&mut w, "gpt-6-api", "muse").expect("turned on");
    assert_eq!(withheld(&w, "muse"), ["glm-5.3"]);
    assert!(invalid(w.refused(w.member(), set("glm-5.3"))).contains("cannot run"));
    // Back on its own account: Meta's alone.
    w.ok(w.member(), set_auth("muse", AuthMode::Account, None));
    for model in ["gpt-6-sol", "gpt-6-api"] {
        assert!(thread_on(&mut w, model, "muse").is_err(), "{model}: Meta's alone on its own account");
    }
    thread_on(&mut w, "muse-spark-1.3", "muse").expect("its own");
}

/// Muse Code's turn on a model whose subscription lapses waits, as the model
/// goes off for it, and starts by itself with the look that has the
/// subscription back; so it does where the look between them failed or had
/// the model unavailable. A look like the last starts nothing, nor does one
/// that still has it on an API key alone.
#[test]
fn a_turn_held_as_a_subscription_lapsed_starts_as_it_is_back() {
    let wires = [PillRouterWire::OpenaiResponses];
    let sol = |kinds: &[&str]| tiered("gpt-6-sol", &wires, &["codex", "muse"], kinds);
    let other = || tiered("gpt-6-luna", &wires, &["codex", "muse"], &["subscription"]);
    let both = || synced_with(vec![sol(&["subscription", "api"]), other()]);
    let by_key = || synced_with(vec![sol(&["api"]), other()]);
    let failed = || synced(false, &[]);
    let away = || synced_with(vec![PillRouterModel { available: false, ..sol(&["api"]) }, other()]);
    let started = |applied: &Applied| events_of(&applied.events, EventKind::TurnStarted).len();
    for (between, detail) in [(None, "routing_changed"), (Some(failed()), "available_again"), (Some(away()), "available_again")] {
        let mut w = World::new();
        w.harness("muse");
        w.ok(w.member(), connect(URL, false));
        w.hub(both()).unwrap();
        w.ok(w.member(), set_auth("muse", AuthMode::PillRouter, None));
        let thread: ThreadId = made(&thread_on(&mut w, "gpt-6-sol", "muse").expect("on a subscription: on"));
        let state = |w: &World| w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().state;
        // The subscription lapses: on an API key alone, off for Muse Code.
        let applied = w.hub(by_key()).unwrap();
        assert_eq!(events_of(&applied.events, EventKind::PillRouterSynced)[0].detail["routing_changed"], serde_json::json!(["gpt-6-sol"]));
        let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert!(matches!(&wanted.output, Output::Queued { waits_for: Capacity::Model { model }, .. } if model == "gpt-6-sol"), "{:?}", wanted.output);
        assert_eq!(started(&w.hub(by_key()).unwrap()), 0, "a look like the last");
        if let Some(look) = between {
            assert_eq!(started(&w.hub(look).unwrap()), 0);
        }
        assert_eq!(state(&w), ThreadState::Queued);
        // Signed in again: it starts with that look, nothing else done.
        let back = w.hub(both()).unwrap();
        let said = &events_of(&back.events, EventKind::PillRouterSynced)[0].detail;
        assert!(said[detail].as_array().is_some_and(|models| models.contains(&serde_json::json!("gpt-6-sol"))), "{said}");
        assert_eq!((started(&back), state(&w)), (1, ThreadState::Running), "{detail}");
    }
}

/// Whether pill-router says any model's tiers is read across every model it
/// routes, those the views leave out among them (a row a member turned
/// off): one that says none stays off for Muse Code in the gateway's view
/// as in the record.
#[test]
fn a_view_that_leaves_models_out_keeps_muse_codes_defaults() {
    use pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_RESPONSES as RESPONSES;
    let mut w = World::new();
    w.harness("muse");
    w.ok(w.member(), connect(URL, false));
    let wires = [PillRouterWire::OpenaiResponses];
    w.hub(synced_with(vec![tiered("gpt-6-sol", &wires, &["muse"], &["subscription"]), tiered("gpt-6-unsaid", &wires, &["muse"], &[])])).unwrap();
    w.ok(w.member(), set_auth("muse", AuthMode::PillRouter, None));
    // A member turns the one that says its tiers off, by its row.
    w.ok(w.member(), named_cmd("model.update", serde_json::json!({ "model": "gpt-6-sol", "accounts": [] })));
    assert_eq!(model_row(&w, "gpt-6-sol").state, ModelState::Off);
    let view = w.store.accounts().unwrap().into_iter().find(|v| v.name == RESPONSES).unwrap();
    assert_eq!(view.models.keys().collect::<Vec<_>>(), ["gpt-6-unsaid"], "the other is left out");
    assert_eq!(view.withheld.get("muse"), Some(&vec!["gpt-6-unsaid".to_owned()]));
    assert!(thread_on(&mut w, "gpt-6-unsaid", "muse").is_err(), "as the record has it");
}

fn named_cmd(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// P1-1: Dictation's cleanup (`dictation.set_cleanup`) and a built-in
/// role's model (`role.update` on Naming) take a model pill-router's grant
/// broker leases Antigravity, whatever maker's, while Antigravity is on
/// pill-router (`api::model_runs_in_on`), as Settings offers them; on its
/// own account Antigravity is held to its family and both are refused.
#[test]
fn cleanup_and_a_built_in_role_take_a_leased_model_in_antigravity_on_pill_router_alone() {
    use PillRouterWire::*;
    let mut w = World::new();
    for harness in ["antigravity", "claude-code"] {
        w.harness(harness);
    }
    w.ok(w.member(), connect(URL, false));
    w.hub(synced_with(vec![http_model("claude-opus-5-5", &[Anthropic, AntigravityGrant], &[])])).unwrap();
    let titles = w.store.all::<Role>().unwrap().into_iter().find(|r| r.built_in == Some(SystemJob::Titles)).expect("Naming is built in").id;
    let cleanup = || named_cmd("dictation.set_cleanup", serde_json::json!({ "enabled": true, "harness": "antigravity", "model": "claude-opus-5-5" }));
    let naming = || named_cmd("role.update", serde_json::json!({ "role": titles, "model": "claude-opus-5-5", "harness": "antigravity" }));
    // Antigravity on its own account: Claude is another maker's.
    w.ok(w.member(), set_auth("antigravity", AuthMode::Account, None));
    assert!(matches!(w.refused(w.member(), cleanup()), Rejected::Invalid { .. }));
    match w.refused(w.member(), naming()) {
        Rejected::HarnessNeeded { model, harnesses } => assert_eq!((model.as_str(), harnesses.as_slice()), ("claude-opus-5-5", &["claude-code".to_owned()][..])),
        other => panic!("not a harness needed: {other:?}"),
    }
    // On pill-router, leased: both take it.
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    w.ok(w.member(), cleanup());
    w.ok(w.member(), naming());
    let role: Role = w.store.find::<Role>(titles.as_str()).unwrap().unwrap();
    assert_eq!((role.model.as_deref(), role.harness.as_deref()), (Some("claude-opus-5-5"), Some("antigravity")));
}

/// N1 (by design under Option A): a model an account serves to Claude Code
/// that pill-router's grant broker also leases Antigravity runs in both, so
/// one named with no harness now is asked to name one (`HarnessNeeded`, both
/// listed); a choice stored with no harness before (the workspace's default
/// model, set while Claude Code alone ran it) is still read off pill-router
/// first, in Claude Code (`off_pill_router_first`).
#[test]
fn a_model_served_by_an_account_and_leased_to_antigravity_runs_in_both_and_off_pill_router_first() {
    use PillRouterWire::*;
    let mut w = World::new();
    for harness in ["antigravity", "claude-code"] {
        w.harness(harness);
    }
    w.account("main");
    w.ok(w.member(), set_auth("claude-code", AuthMode::Api, Some("main")));
    w.ok(w.member(), named_cmd("model.add", serde_json::json!({ "name": "claude-opus-5-5", "names": { "harnesses": [] }, "accounts": ["main"] })));
    // Claude Code alone runs it: the default model needs no harness named.
    w.ok(w.member(), named_cmd("workspace.set_default_model", serde_json::json!({ "model": "claude-opus-5-5" })));
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    w.hub(synced_with(vec![http_model("claude-opus-5-5", &[Anthropic, AntigravityGrant], &[])])).unwrap();
    assert!(!model_row(&w, "claude-opus-5-5").from_pill_router, "the account's row is kept");
    // Named now with no harness: both run it, so one is to be named.
    let mut create = new_thread(None, "No harness named");
    create.model = Some("claude-opus-5-5".into());
    match w.refused(w.member(), Command::ThreadCreate(create)) {
        Rejected::HarnessNeeded { model, harnesses } => assert_eq!((model.as_str(), harnesses.as_slice()), ("claude-opus-5-5", &["antigravity".to_owned(), "claude-code".to_owned()][..])),
        other => panic!("not a harness needed: {other:?}"),
    }
    // Named: either runs it.
    thread_on(&mut w, "claude-opus-5-5", "antigravity").expect("leased to Antigravity on pill-router");
    thread_on(&mut w, "claude-opus-5-5", "claude-code").expect("served to Claude Code by the account");
    // The default model, stored with no harness: off pill-router first.
    let id: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "On the default model"))));
    let thread: Thread = w.store.find::<Thread>(id.as_str()).unwrap().unwrap();
    assert_eq!((thread.model.as_deref(), thread.harness.as_deref()), (Some("claude-opus-5-5"), Some("claude-code")));
}

/// A model switched off at its only account runs nowhere, though pill-router
/// routes it too: no harness on pill-router is suggested for it, as adding
/// one would not run it.
#[test]
fn a_switched_off_model_suggests_no_harness_on_pill_router() {
    let mut w = World::new();
    w.harness("codex");
    w.account("main");
    w.ok(w.member(), named_cmd("model.add", serde_json::json!({ "name": "claude-opus-5-5", "names": { "harnesses": [] }, "accounts": ["main"] })));
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    w.hub(synced_with(vec![http_model("claude-opus-5-5", &[PillRouterWire::Anthropic], &[])])).unwrap();
    let needed = |harnesses: &[&str]| Rejected::HarnessNeeded { model: "claude-opus-5-5".into(), harnesses: harnesses.iter().map(|h| (*h).to_owned()).collect() };
    assert_eq!(thread_on(&mut w, "claude-opus-5-5", "codex").unwrap_err(), needed(&["opencode"]));
    w.ok(w.member(), named_cmd("account.turn_off", serde_json::json!({ "account": "main" })));
    assert_eq!(thread_on(&mut w, "claude-opus-5-5", "codex").unwrap_err(), needed(&[]));
    w.harness("opencode");
    assert_eq!(thread_on(&mut w, "claude-opus-5-5", "opencode").unwrap_err(), needed(&[]));
}

fn member_model(w: &mut World, name: &str, efforts: &[&str]) {
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: name.into(), names: ModelNames::default(), efforts: efforts.iter().map(|e| (*e).to_owned()).collect(), accounts: Vec::new() }));
}

/// pill-router's speeds go on its own rows as it says them, `["standard"]`
/// too; a look naming none leaves them; its `default_speed` is kept on its
/// model for the catalog and never put on a row or a pick; a member's row
/// is never touched.
#[test]
fn synced_speeds_go_on_pill_routers_own_rows_and_its_default_speed_nowhere() {
    let mut w = World::new();
    w.harness("antigravity");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    member_model(&mut w, "gemini-4-carbon", &[]);
    let with = |id: &str, speeds: &[&str], default_speed: Option<&str>| PillRouterModel {
        speeds: speeds.iter().map(|s| (*s).to_owned()).collect(),
        default_speed: default_speed.map(str::to_owned),
        ..model(id)
    };
    w.hub(synced_with(vec![
        with("gemini-4-neon", &["standard"], Some("standard")),
        with("gpt-6-sol", &["ultrafast", "standard", "priority"], Some("fast")),
        with("gemini-4-flash", &[], None),
        with("gemini-4-carbon", &["standard", "fast"], None),
    ]))
    .unwrap();
    let synced = router(&w).unwrap().models;
    assert_eq!(synced["gpt-6-sol"].speeds, ["standard", "fast", "ultrafast"], "known speeds, canonical, in order");
    assert_eq!(synced["gpt-6-sol"].default_speed.as_deref(), Some("fast"), "kept for the catalog");
    assert_eq!(model_row(&w, "gemini-4-neon").speeds, ["standard"], "known standard-only");
    assert_eq!(model_row(&w, "gpt-6-sol").speeds, ["standard", "fast", "ultrafast"]);
    assert!(model_row(&w, "gemini-4-flash").speeds.is_empty(), "none said: not known");
    assert!(model_row(&w, "gemini-4-carbon").speeds.is_empty(), "a member's row: untouched");
    // A look naming fewer narrows them; one naming none (the route lost
    // its known targets, or an older router) clears them: not known, so
    // nothing faster than standard is asked.
    w.hub(synced_with(vec![with("gemini-4-neon", &["standard"], None), with("gpt-6-sol", &["standard", "fast"], Some("ultrafast")), model("gemini-4-flash"), model("gemini-4-carbon")])).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").speeds, ["standard"]);
    assert_eq!(model_row(&w, "gpt-6-sol").speeds, ["standard", "fast"]);
    let applied = w.hub(synced_with(vec![with("gemini-4-neon", &["standard"], None), with("gpt-6-sol", &[], Some("fast")), model("gemini-4-flash"), model("gemini-4-carbon")])).unwrap();
    assert!(model_row(&w, "gpt-6-sol").speeds.is_empty(), "[standard, fast] -> []: cleared");
    assert_eq!(events_of(&applied.events, EventKind::ModelUpdated).into_iter().filter(|e| e.detail.get("speeds").is_some()).count(), 1);
    // Its default speed is no pick: a thread made on it has none.
    w.hub(synced_with(vec![with("gemini-4-neon", &["standard", "fast"], Some("fast")), model("gemini-4-flash"), model("gemini-4-carbon")])).unwrap();
    let mut create = new_thread(None, "On gemini-4-neon");
    create.model = Some("gemini-4-neon".into());
    create.harness = Some("antigravity".into());
    let created = w.send(w.member(), Command::ThreadCreate(create)).unwrap_or_else(|e| panic!("gemini-4-neon in Antigravity on pill-router: {e:?}"));
    let thread: ThreadId = made(&created);
    assert_eq!(w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().speed, None, "its default_speed is never written down");
}

/// Antigravity's grant broker's models synced by their base names, with
/// the efforts each is offered at (`PillRouterModel::efforts`): kept on
/// pill-router's list in order, each once, and put on the model rows, so a
/// turn on `gemini-4-neon` at an effort leases the slug for it. pill-router's
/// own rows follow each look; a look saying none leaves them; a row that is
/// not pill-router's (a member's, one a member changed, an account's) is
/// never touched.
#[test]
fn synced_efforts_go_on_the_model_rows_pill_router_routes() {
    let mut w = World::new();
    w.harness("antigravity");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    member_model(&mut w, "gemini-4-hydrogen", &["high"]);
    member_model(&mut w, "gemini-4-carbon", &[]);
    let with = |id: &str, efforts: &[&str]| PillRouterModel { efforts: efforts.iter().map(|e| (*e).to_owned()).collect(), ..model(id) };
    let applied = w
        .hub(synced_with(vec![
            with("gemini-4-neon", &["high", "low", "turbo", "Medium", "low"]),
            model("gemini-4-flash"),
            with("gemini-4-hydrogen", &["low", "medium", "high", "xhigh"]),
            with("gemini-4-carbon", &["low", "high"]),
            model("gemini-3.9-flash"),
        ]))
        .unwrap();
    assert_eq!(router(&w).unwrap().models["gemini-4-neon"].efforts, ["low", "medium", "high"], "known efforts, in order, each once");
    assert!(router(&w).unwrap().models["gemini-4-flash"].efforts.is_empty());
    let neon = model_row(&w, "gemini-4-neon");
    assert!(neon.from_pill_router && neon.state == ModelState::Up);
    assert_eq!(neon.efforts, ["low", "medium", "high"]);
    // None said: the row takes its family's, here a later Gemini's by its
    // codename (`catalog::gemini_efforts`), `low` to `high`.
    assert_eq!(model_row(&w, "gemini-4-flash").efforts, ["low", "medium", "high"], "none said: its family's put");
    // None said and no family to take them from (a dotted version is no
    // codename, and the catalog lists no ladder for it): none (#40855 M3).
    assert!(router(&w).unwrap().models["gemini-3.9-flash"].efforts.is_empty());
    assert!(model_row(&w, "gemini-3.9-flash").efforts.is_empty(), "none said, no family: none put");
    assert_eq!(model_row(&w, "gemini-4-hydrogen").efforts, ["high"], "the member's own: never overwritten");
    assert!(model_row(&w, "gemini-4-carbon").efforts.is_empty(), "a member's row, even with none: untouched");
    // Its new rows are said turned up; no row's efforts were changed after.
    let efforts_changed = |events: &[Event]| events_of(events, EventKind::ModelUpdated).into_iter().filter(|e| e.detail.get("efforts").is_some()).count();
    assert_eq!(efforts_changed(&applied.events), 0, "no row but pill-router's own was touched: {:?}", applied.events);
    // A later look offering other efforts: pill-router's own row follows.
    let later = || synced_with(vec![with("gemini-4-neon", &["low", "high", "xhigh"]), model("gemini-4-flash"), model("gemini-4-hydrogen"), model("gemini-4-carbon")]);
    let applied = w.hub(later()).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").efforts, ["low", "high", "xhigh"]);
    assert_eq!(efforts_changed(&applied.events), 1);
    // The same again changes nothing; a look naming none leaves them.
    assert_eq!(efforts_changed(&w.hub(later()).unwrap().events), 0);
    w.hub(synced_with(vec![model("gemini-4-neon"), model("gemini-4-flash")])).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").efforts, ["low", "high", "xhigh"]);
    // Antigravity on pill-router runs the base name, at an effort it offers.
    let mut create = new_thread(None, "On the base name");
    create.model = Some("gemini-4-neon".into());
    create.harness = Some("antigravity".into());
    create.effort = Some("xhigh".into());
    let created = w.send(w.member(), Command::ThreadCreate(create)).unwrap_or_else(|e| panic!("gemini-4-neon at xhigh in Antigravity on pill-router: {e:?}"));
    let thread: ThreadId = made(&created);
    // And its turn starts: never held on the model, nor refused for it.
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(wanted.output, Output::Started, "{:?}", wanted.output);
    let started = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!((started.model.as_deref(), started.harness.as_deref(), started.effort.as_deref()), (Some("gemini-4-neon"), Some("antigravity"), Some("xhigh")));
    // A member's change makes the row theirs: a later look no longer
    // overwrites the efforts they set.
    w.ok(w.member(), Command::ModelUpdate(serde_json::from_value(serde_json::json!({ "model": "gemini-4-neon", "efforts": ["high"] })).unwrap()));
    w.hub(later()).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").efforts, ["high"]);
    // An account serving pill-router's own row makes it the account's: a
    // later look leaves its efforts.
    w.account("serving");
    w.hub(synced_with(vec![with("gemini-4-argon", &["high"])])).unwrap();
    assert_eq!(model_row(&w, "gemini-4-argon").efforts, ["high"], "a single effort is one all the same");
    w.ok(w.member(), Command::ModelUpdate(serde_json::from_value(serde_json::json!({ "model": "gemini-4-argon", "accounts": ["serving"] })).unwrap()));
    w.hub(synced_with(vec![with("gemini-4-argon", &["low", "high"])])).unwrap();
    assert_eq!(model_row(&w, "gemini-4-argon").efforts, ["high"]);
}

// ------------------------------------------------- B130: off rows recover

/// Antigravity's grant broker, as the hub is told of it at start, leasing
/// `models` (by base name).
fn broker_leasing(models: &[&str]) -> Command {
    Command::HubAntigravityBroker(AntigravityBroker { on: true, models: models.iter().map(|m| ((*m).to_owned(), (*m).to_owned())).collect(), efforts: Default::default() })
}

/// A look at pill-router answering as it should, routing `models`.
fn looked(models: Vec<PillRouterModel>) -> Command {
    synced_with(models)
}

/// `model` as pill-router routes it, able to serve it now or not.
fn able(model: PillRouterModel, available: bool) -> PillRouterModel {
    PillRouterModel { available, ..model }
}

fn gateway_says(w: &mut World, model: &str, state: ModelState) {
    w.hub(Command::HubModelState(ModelStateSet { model: model.into(), state })).unwrap();
}

fn turned_up(applied: &Applied, model: &str) -> bool {
    events_of(&applied.events, EventKind::ModelStateSet).iter().any(|e| e.row.id == model && e.detail["to"]["state"] == "up")
}

/// The live B130 case: Antigravity on pill-router, its Gemini rows served
/// by the account leased from the grant broker. The gateway is given a view
/// of the broker (`pill-router:antigravity`) listing them, so it keeps them
/// up; and a row it did turn off (before that view, or an outage) comes back
/// up at the next look that says pill-router can serve it, never at one that
/// says it cannot, and never goes off or limited at one that says it cannot.
///
/// The leased account stays here because pill-router never says it leases
/// Antigravity's account: `looked()` answers with `antigravity_broker: false`
/// (a pill-router with no grant broker of its own), and the failed
/// `synced(false, &[])` below keeps that `false`, whatever it says, as a
/// failed look keeps the last answer's word on the broker. With a broker it
/// would take the leased account's place
/// ([`pill_router_takes_the_leased_antigravity_accounts_place_in_every_order`]).
#[test]
fn b130_antigravitys_leased_rows_left_off_come_back_up_once_pill_router_serves_them() {
    use pill_proto::api::PILL_ROUTER_GATEWAY_ANTIGRAVITY;
    let mut w = World::new();
    w.harness("antigravity");
    w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    w.hub(looked(vec![model("gemini-4-neon")])).unwrap();
    let row = model_row(&w, "gemini-4-neon");
    assert_eq!((row.accounts.as_slice(), row.from_pill_router, row.state.clone()), (&["pill-router-antigravity".to_owned()][..], false, ModelState::Up));
    // The gateway's views: the leased sign-in runs no harness (Antigravity
    // is on pill-router), the broker's view runs Antigravity and lists it.
    let views = w.store.accounts().unwrap();
    let leased = views.iter().find(|v| v.name == "pill-router-antigravity").unwrap();
    assert!(leased.harnesses.is_empty() && leased.only_harnesses);
    let broker = views.iter().find(|v| v.name == PILL_ROUTER_GATEWAY_ANTIGRAVITY).expect("the broker's view");
    assert_eq!((broker.kind, broker.harnesses.as_slice(), broker.leased), (AccountKind::SignIn, &["antigravity".to_owned()][..], true));
    assert!(broker.models.contains_key("gemini-4-neon"));

    // Case A: up, and pill-router out of it for now: still up, still listed.
    w.hub(looked(vec![able(model("gemini-4-neon"), false)])).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Up, "never put off for being out for a while");
    assert!(w.store.accounts().unwrap().iter().any(|v| v.name == PILL_ROUTER_GATEWAY_ANTIGRAVITY && v.models.contains_key("gemini-4-neon")));

    // Case B: the gateway turned it off; pill-router still out of it: it
    // stays off, and the gateway is shown it no longer (so it is not turned
    // up behind the record's back).
    gateway_says(&mut w, "gemini-4-neon", ModelState::Off);
    let applied = w.hub(looked(vec![able(model("gemini-4-neon"), false)])).unwrap();
    assert!(!turned_up(&applied, "gemini-4-neon"));
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Off);
    assert!(w.store.accounts().unwrap().iter().all(|v| v.name != PILL_ROUTER_GATEWAY_ANTIGRAVITY), "an off row pill-router cannot serve now is shown to no view");
    // pill-router not answering as it should: still off.
    w.hub(synced(false, &[])).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Off);

    // A turn waiting on it.
    let thread: ThreadId = made(&thread_on(&mut w, "gemini-4-neon", "antigravity").expect("a thread on it"));
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert!(matches!(wanted.output, Output::Queued { waits_for: Capacity::Model { .. }, .. }), "{:?}", wanted.output);

    // pill-router can serve it again: up, said so, the waiting turn starts,
    // and the gateway is shown it again.
    let applied = w.hub(looked(vec![model("gemini-4-neon")])).unwrap();
    assert!(turned_up(&applied, "gemini-4-neon"), "{:?}", applied.events);
    let row = model_row(&w, "gemini-4-neon");
    assert_eq!((row.state, row.accounts.len(), row.from_pill_router), (ModelState::Up, 1, false), "recovered, still the account's");
    assert_eq!(w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().state, ThreadState::Running);
    assert!(w.store.accounts().unwrap().iter().any(|v| v.name == PILL_ROUTER_GATEWAY_ANTIGRAVITY && v.models.contains_key("gemini-4-neon")));
}

/// P2-F2 with B130: a leased Antigravity row the gateway reports off
/// straight from up starts its debounce window (`off_since`), and the
/// window ends either way: when pill-router turns the row back up, or on
/// the tick once it is over while pill-router still cannot serve it. Never
/// an `off_since` on a row that is not off.
#[test]
fn p2f2_a_blip_on_a_leased_row_starts_a_window_pill_router_or_the_tick_ends() {
    let mut w = World::new();
    w.harness("antigravity");
    w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
    w.ok(w.member(), connect(URL, false));
    w.ok(
        w.member(),
        set_auth("antigravity", AuthMode::PillRouter, None),
    );
    w.hub(looked(vec![model("gemini-4-neon")])).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Up);

    // Off straight from up: a window starts at the report.
    let at = w.now;
    gateway_says(&mut w, "gemini-4-neon", ModelState::Off);
    let row = model_row(&w, "gemini-4-neon");
    assert_eq!((row.state, row.off_since), (ModelState::Off, Some(at)));

    // pill-router can serve it again inside the window: up, the window gone.
    let applied = w.hub(looked(vec![model("gemini-4-neon")])).unwrap();
    assert!(turned_up(&applied, "gemini-4-neon"), "{:?}", applied.events);
    let row = model_row(&w, "gemini-4-neon");
    assert_eq!((row.state, row.off_since), (ModelState::Up, None));

    // A second blip, and pill-router out of it this time: the row stays off
    // and its window ends on the tick past it, said with an event.
    let at = w.now;
    gateway_says(&mut w, "gemini-4-neon", ModelState::Off);
    w.hub(looked(vec![able(model("gemini-4-neon"), false)]))
        .unwrap();
    let row = model_row(&w, "gemini-4-neon");
    assert_eq!(
        (row.state, row.off_since),
        (ModelState::Off, Some(at)),
        "still inside its window"
    );
    w.pass(5_000);
    let events = w.tick();
    assert!(
        events_of(&events, EventKind::ModelUpdated).iter().any(|e| {
            e.row.id == "gemini-4-neon"
                && e.detail.get("off_since") == Some(&serde_json::Value::Null)
                && e.detail["why"] == "its debounce ended"
        }),
        "{events:?}"
    );
    let row = model_row(&w, "gemini-4-neon");
    assert_eq!((row.state, row.off_since), (ModelState::Off, None));
}

/// P2-F2 with B130, end to end: a role on the leased Antigravity row,
/// falling back on a model in Claude Code. A blip pill-router ends inside
/// the window holds a queued turn on its own model, never flipped to the
/// other harness, and starts it there when the row comes back up. A blip
/// pill-router cannot end holds it until the tick that ends the window,
/// then moves it onto the fallback in Claude Code.
#[test]
fn p2f2_a_queued_turn_waits_out_a_leased_rows_blip_before_moving_harness() {
    let mut w = World::new();
    w.harness("antigravity");
    w.harness("claude-code");
    w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
    w.ok(w.member(), connect(URL, false));
    w.ok(
        w.member(),
        set_auth("antigravity", AuthMode::PillRouter, None),
    );
    w.hub(looked(vec![model("gemini-4-neon")])).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Up);
    // The fallback, in Claude Code, served by a key of its own.
    named_model(&mut w, "cross", "claude-code");
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "for-cross".into(),
            provider: "a provider".into(),
            kind: AccountKind::Key,
            plan: String::new(),
            format: "messages".into(),
            address: "https://models.example".into(),
            credential: "key:for-cross".into(),
            key_in: None,
            models: [("cross".to_owned(), String::new())].into(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    assert_eq!(model_row(&w, "cross").state, ModelState::Up);
    let role = w.role("worker", |role| {
        role.model = Some("gemini-4-neon".into());
        role.harness = Some("antigravity".into());
        role.fallbacks = vec![Fallback {
            model: "cross".into(),
            harness: Some("claude-code".into()),
            effort: None,
            speed: None,
        }];
    });
    let project = w.project("Spring launch");
    let first = w.thread_in(&project, &role, "The figures");
    let second = w.thread_in(&project, &role, "The forecast");
    let thread_row = |w: &World, t: &ThreadId| w.store.find::<Thread>(t.as_str()).unwrap().unwrap();
    for t in [&first, &second] {
        let row = thread_row(&w, t);
        assert_eq!(
            (row.model.as_deref(), row.harness.as_deref()),
            (Some("gemini-4-neon"), Some("antigravity"))
        );
    }
    let wants = |t: &ThreadId| {
        Command::HubTurnWanted(TurnWanted {
            thread: t.clone(),
            person_waiting: false,
            move_up_only_if_queued: false,
        })
    };
    let started = |events: &[Event]| {
        events_of(events, EventKind::TurnStarted).first().map(|e| {
            (
                e.detail["model"].as_str().unwrap_or_default().to_owned(),
                e.detail["harness"].as_str().unwrap_or_default().to_owned(),
            )
        })
    };
    let on = |model: &str, harness: &str| Some((model.to_owned(), harness.to_owned()));
    let held_on_neon = |w: &mut World, t: &ThreadId| {
        let applied = w.hub(wants(t)).unwrap();
        assert!(
            matches!(&applied.output, Output::Queued { waits_for: Capacity::Model { model }, .. } if model == "gemini-4-neon"),
            "{:?}",
            applied.output
        );
        assert_eq!(
            started(&applied.events),
            None,
            "never flipped to Claude Code"
        );
    };

    // (a) A blip pill-router ends inside the window: held on its own model,
    // and started there once the row is up again.
    gateway_says(&mut w, "gemini-4-neon", ModelState::Off);
    held_on_neon(&mut w, &first);
    w.pass(1_000);
    assert_eq!(started(&w.tick()), None, "still inside the window: held");
    assert_eq!(thread_row(&w, &first).state, ThreadState::Queued);
    let applied = w
        .hub(looked(vec![able(model("gemini-4-neon"), true)]))
        .unwrap();
    assert!(turned_up(&applied, "gemini-4-neon"), "{:?}", applied.events);
    assert_eq!(started(&applied.events), on("gemini-4-neon", "antigravity"));
    let row = thread_row(&w, &first);
    assert_eq!(
        (row.state, row.model.as_deref(), row.harness.as_deref()),
        (
            ThreadState::Running,
            Some("gemini-4-neon"),
            Some("antigravity")
        )
    );

    // (b) A second blip pill-router cannot end: held until the tick that
    // ends the window, then moved onto the fallback in Claude Code.
    let at = w.now;
    gateway_says(&mut w, "gemini-4-neon", ModelState::Off);
    let applied = w
        .hub(looked(vec![able(model("gemini-4-neon"), false)]))
        .unwrap();
    assert_eq!(started(&applied.events), None);
    held_on_neon(&mut w, &second);
    assert_eq!(model_row(&w, "gemini-4-neon").off_since, Some(at));
    w.pass(4_999);
    assert_eq!(started(&w.tick()), None, "4 999 ms: still held");
    assert_eq!(thread_row(&w, &second).state, ThreadState::Queued);
    w.pass(1);
    assert_eq!(
        started(&w.tick()),
        on("cross", "claude-code"),
        "5 000 ms: moved"
    );
    let row = thread_row(&w, &second);
    assert_eq!(
        (row.state, row.model.as_deref(), row.harness.as_deref()),
        (ThreadState::Running, Some("cross"), Some("claude-code"))
    );
    let neon = model_row(&w, "gemini-4-neon");
    assert_eq!((neon.state, neon.off_since), (ModelState::Off, None));
}

/// A row pill-router made itself (no account), turned off by the gateway:
/// off while pill-router says it cannot serve it, up once it can.
#[test]
fn b130_pill_routers_own_row_left_off_comes_back_up_only_once_it_is_available() {
    let mut w = World::new();
    w.harness("opencode");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    let glm = || http_model("glm-5", &[PillRouterWire::OpenaiChat], &[]);
    w.hub(looked(vec![glm()])).unwrap();
    assert!(model_row(&w, "glm-5").from_pill_router && model_row(&w, "glm-5").accounts.is_empty());
    gateway_says(&mut w, "glm-5", ModelState::Off);
    w.hub(looked(vec![able(glm(), false)])).unwrap();
    assert_eq!(model_row(&w, "glm-5").state, ModelState::Off, "not available: stays off");
    assert!(w.store.accounts().unwrap().iter().all(|v| !v.models.contains_key("glm-5")), "and no view shows it");
    let applied = w.hub(looked(vec![glm()])).unwrap();
    assert!(turned_up(&applied, "glm-5"));
    assert_eq!(model_row(&w, "glm-5").state, ModelState::Up);
    assert!(w.store.accounts().unwrap().iter().any(|v| v.models.contains_key("glm-5")));
    // Up, then out for a while: up all the same.
    w.hub(looked(vec![able(glm(), false)])).unwrap();
    assert_eq!(model_row(&w, "glm-5").state, ModelState::Up);
}

/// What a member turned off stays off, whatever pill-router says: the model
/// turned off at pill-router, pill-router switched off, the row's accounts
/// emptied by hand (`model.update`), and a model only a harness off
/// pill-router runs (its account switched off). Putting a harness on
/// pill-router that runs it (`harness.set_auth`) brings it up at once.
#[test]
fn b130_what_a_member_turned_off_stays_off_and_routing_a_harness_brings_it_up() {
    use pill_proto::api::PILL_ROUTER_GATEWAY_ANTIGRAVITY;
    let mut w = World::new();
    w.harness("antigravity");
    w.hub(broker_leasing(&["gemini-4-neon", "gemini-4-flash"])).unwrap();
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    let both = || looked(vec![model("gemini-4-neon"), model("gemini-4-flash")]);
    w.hub(both()).unwrap();

    // Turned off at pill-router: the gateway turns it off, and a look
    // that says it is available leaves it off.
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gemini-4-neon".into(), enabled: false }));
    gateway_says(&mut w, "gemini-4-neon", ModelState::Off);
    w.hub(both()).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Off, "the member's off at pill-router");
    // On again there: up.
    let applied = w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "gemini-4-neon".into(), enabled: true }));
    assert!(turned_up(&applied, "gemini-4-neon"));

    // pill-router switched off: off, and stays off while it is.
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    gateway_says(&mut w, "gemini-4-neon", ModelState::Off);
    w.hub(both()).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Off, "pill-router switched off");
    w.ok(w.member(), update(|u| u.enabled = Some(true)));
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Up, "switched on again");

    // Its accounts emptied by the member: theirs, off for good, and never
    // shown to the gateway by pill-router's views.
    w.ok(w.member(), Command::ModelUpdate(serde_json::from_value(serde_json::json!({ "model": "gemini-4-flash", "accounts": [] })).unwrap()));
    let row = model_row(&w, "gemini-4-flash");
    assert_eq!((row.state, row.from_pill_router, row.accounts.is_empty()), (ModelState::Off, false, true));
    let applied = w.hub(both()).unwrap();
    assert!(!turned_up(&applied, "gemini-4-flash"));
    assert_eq!(model_row(&w, "gemini-4-flash").state, ModelState::Off, "a member's off is never turned up by pill-router");
    w.ok(w.member(), set_auth("antigravity", AuthMode::Account, None));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    assert_eq!(model_row(&w, "gemini-4-flash").state, ModelState::Off);
    let broker = w.store.accounts().unwrap().into_iter().find(|v| v.name == PILL_ROUTER_GATEWAY_ANTIGRAVITY).expect("the broker's view");
    assert!(broker.models.contains_key("gemini-4-neon") && !broker.models.contains_key("gemini-4-flash"), "{:?}", broker.models);
}

/// A model served by Antigravity's own sign-in, left off when that sign-in
/// is switched off: no harness on pill-router runs it, so a look saying
/// pill-router can serve it leaves it off; Antigravity put on pill-router
/// brings it straight back up.
#[test]
fn b130_an_off_model_no_harness_on_pill_router_runs_stays_off_until_one_does() {
    let mut w = World::new();
    w.harness("antigravity");
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "ag".into(),
            provider: "google-antigravity".into(),
            kind: AccountKind::SignIn,
            plan: String::new(),
            format: "gemini".into(),
            address: ANTIGRAVITY_ADDRESS.into(),
            credential: String::new(),
            key_in: None,
            models: [("gemini-4-neon".to_owned(), String::new())].into(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    w.ok(w.member(), set_auth("antigravity", AuthMode::Account, None));
    w.ok(w.member(), connect(URL, false));
    w.hub(looked(vec![model("gemini-4-neon")])).unwrap();
    assert!(!model_row(&w, "gemini-4-neon").from_pill_router, "the account's row");
    w.ok(w.member(), Command::AccountTurnOff(OnAccount { account: "ag".into() }));
    gateway_says(&mut w, "gemini-4-neon", ModelState::Off);
    let applied = w.hub(looked(vec![model("gemini-4-neon")])).unwrap();
    assert!(!turned_up(&applied, "gemini-4-neon"));
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Off, "Antigravity is on its own account, switched off");
    let applied = w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    assert!(turned_up(&applied, "gemini-4-neon"), "{:?}", applied.events);
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Up);
}

// ------------------------------------- B130 fix round: whose off is whose

/// Whether any of the gateway's views lists `model`.
fn shown(w: &World, model: &str) -> bool {
    w.store.accounts().unwrap().iter().any(|v| pill_proto::api::pill_router_view_name(&v.name) && v.models.contains_key(model))
}

fn model_update(w: &mut World, args: serde_json::Value) -> Applied {
    w.ok(w.member(), Command::ModelUpdate(serde_json::from_value(args).unwrap()))
}

/// Repro A: a row pill-router made that a member then changed (its
/// efforts alone: no longer pill-router's, never turned off by the member)
/// comes back up once pill-router serves it again, after being turned off
/// at pill-router or pill-router switched off and on.
#[test]
fn b130_a_row_a_member_changed_but_never_turned_off_comes_back_up() {
    let mut w = World::new();
    w.harness("opencode");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    let glm = || looked(vec![http_model("glm-5", &[PillRouterWire::OpenaiChat], &[])]);
    w.hub(glm()).unwrap();
    model_update(&mut w, serde_json::json!({ "model": "glm-5", "efforts": ["low", "high"] }));
    let row = model_row(&w, "glm-5");
    assert!(!row.from_pill_router && !row.member_off && row.accounts.is_empty() && row.state == ModelState::Up, "{row:?}");
    // Off at pill-router: the gateway, shown it no longer, turns it off.
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "glm-5".into(), enabled: false }));
    assert!(!shown(&w, "glm-5"));
    gateway_says(&mut w, "glm-5", ModelState::Off);
    // On again: up, and shown again.
    let applied = w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "glm-5".into(), enabled: true }));
    assert!(turned_up(&applied, "glm-5"), "{:?}", applied.events);
    assert_eq!(model_row(&w, "glm-5").state, ModelState::Up);
    assert!(shown(&w, "glm-5"));
    // pill-router switched off and on: the same.
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    assert!(model_row(&w, "glm-5").efforts == ["low", "high"], "the member's row stays");
    gateway_says(&mut w, "glm-5", ModelState::Off);
    w.ok(w.member(), update(|u| u.enabled = Some(true)));
    assert_eq!(model_row(&w, "glm-5").state, ModelState::Up);
    assert!(shown(&w, "glm-5"));
}

/// A model a member named before pill-router routed it (`model.add` with no
/// account: off) comes up once pill-router serves it to a harness on it,
/// and is shown to the gateway.
#[test]
fn b130_a_model_named_with_no_account_comes_up_once_pill_router_serves_it() {
    let mut w = World::new();
    w.harness("opencode");
    member_model(&mut w, "kimi-k3", &[]);
    assert_eq!(model_row(&w, "kimi-k3").state, ModelState::Off);
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    let applied = w.hub(looked(vec![http_model("kimi-k3", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
    assert!(turned_up(&applied, "kimi-k3"), "{:?}", applied.events);
    let row = model_row(&w, "kimi-k3");
    assert!(row.state == ModelState::Up && !row.from_pill_router, "{row:?}");
    assert!(shown(&w, "kimi-k3"));
}

fn claude_sign_in(w: &mut World, models: &[&str]) {
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "claude".into(),
            provider: "claude".into(),
            kind: AccountKind::SignIn,
            plan: String::new(),
            format: "messages".into(),
            address: "https://api.anthropic.com".into(),
            credential: String::new(),
            key_in: None,
            models: models.iter().map(|m| ((*m).to_owned(), String::new())).collect(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
}

fn account_model(w: &mut World, account: &str, model: &str, enabled: bool) -> Applied {
    w.ok(w.member(), Command::AccountSetModel(AccountSetModel { account: account.into(), model: model.into(), id: None, enabled: Some(enabled), caps: None, display_name: None }))
}

/// Repro B: a row whose last account stops serving it, while pill-router
/// serves it to Claude Code on it, stays up and shown; one no harness on
/// pill-router runs goes off as before.
#[test]
fn b130_a_row_its_last_account_stops_serving_stays_up_while_pill_router_serves_it() {
    let mut w = World::new();
    w.harness("claude-code");
    claude_sign_in(&mut w, &["claude-opus-5-5"]);
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
    w.hub(looked(vec![http_model("claude-opus-5-5", &[PillRouterWire::Anthropic], &[])])).unwrap();
    assert_eq!(model_row(&w, "claude-opus-5-5").accounts, ["claude"]);
    account_model(&mut w, "claude", "claude-opus-5-5", false);
    let row = model_row(&w, "claude-opus-5-5");
    assert!(row.accounts.is_empty() && !row.member_off, "{row:?}");
    assert_eq!(row.state, ModelState::Up, "pill-router still serves it to Claude Code");
    assert!(shown(&w, "claude-opus-5-5"));
    // Claude Code off pill-router: drained again, off as before.
    account_model(&mut w, "claude", "claude-opus-5-5", true);
    w.ok(w.member(), set_auth("claude-code", AuthMode::Account, None));
    account_model(&mut w, "claude", "claude-opus-5-5", false);
    assert_eq!(model_row(&w, "claude-opus-5-5").state, ModelState::Off, "no harness on pill-router runs it");
    // Put back on pill-router: up at once.
    let applied = w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
    assert!(turned_up(&applied, "claude-opus-5-5"), "{:?}", applied.events);
}

/// A member emptying a row's accounts by hand turns it off for good
/// (`member_off`): pill-router never turns it up nor shows it to the
/// gateway, over HTTP as for Antigravity; an account serving it again
/// clears the mark.
#[test]
fn b130_a_row_a_member_emptied_stays_off_until_an_account_serves_it_again() {
    let mut w = World::new();
    for harness in ["claude-code", "antigravity"] {
        w.harness(harness);
    }
    claude_sign_in(&mut w, &["claude-opus-5-5"]);
    w.ok(w.member(), connect(URL, false));
    for harness in ["claude-code", "antigravity"] {
        w.ok(w.member(), set_auth(harness, AuthMode::PillRouter, None));
    }
    let both = || looked(vec![http_model("claude-opus-5-5", &[PillRouterWire::Anthropic], &[]), model("gemini-4-neon")]);
    w.hub(both()).unwrap();
    for name in ["claude-opus-5-5", "gemini-4-neon"] {
        model_update(&mut w, serde_json::json!({ "model": name, "accounts": [] }));
        let row = model_row(&w, name);
        assert!(row.member_off && row.state == ModelState::Off && row.accounts.is_empty(), "{row:?}");
    }
    let applied = w.hub(both()).unwrap();
    for name in ["claude-opus-5-5", "gemini-4-neon"] {
        assert!(!turned_up(&applied, name));
        assert_eq!(model_row(&w, name).state, ModelState::Off, "{name}: the member's off");
        assert!(!shown(&w, name), "{name}: shown to no view");
    }
    w.ok(w.member(), set_auth("claude-code", AuthMode::Account, None));
    w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
    assert_eq!(model_row(&w, "claude-opus-5-5").state, ModelState::Off);
    // An account serving it again: the mark goes, and it is up.
    account_model(&mut w, "claude", "claude-opus-5-5", true);
    let row = model_row(&w, "claude-opus-5-5");
    assert!(!row.member_off && row.state == ModelState::Up && row.accounts == ["claude"], "{row:?}");
    assert!(shown(&w, "claude-opus-5-5"));
    // Named by the member with an account: the same.
    w.account("serving");
    model_update(&mut w, serde_json::json!({ "model": "gemini-4-neon", "accounts": ["serving"] }));
    let row = model_row(&w, "gemini-4-neon");
    assert!(!row.member_off && row.state == ModelState::Up, "{row:?}");
}

/// A model pill-router first lists unable to serve it now is made off and
/// shown to no view; once it can, up and shown. A look that does not answer
/// as it should turns nothing up.
#[test]
fn b130_a_new_model_first_listed_unavailable_is_off_until_it_is_available() {
    let mut w = World::new();
    w.harness("opencode");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    let glm = |available: bool| looked(vec![able(http_model("glm-5", &[PillRouterWire::OpenaiChat], &[]), available)]);
    w.hub(glm(false)).unwrap();
    let row = model_row(&w, "glm-5");
    assert!(row.from_pill_router && row.state == ModelState::Off, "{row:?}");
    assert!(!shown(&w, "glm-5"));
    w.hub(synced(false, &[])).unwrap();
    assert_eq!(model_row(&w, "glm-5").state, ModelState::Off, "not answering as it should");
    assert!(!shown(&w, "glm-5"));
    let applied = w.hub(glm(true)).unwrap();
    assert!(turned_up(&applied, "glm-5"));
    assert_eq!(model_row(&w, "glm-5").state, ModelState::Up);
    assert!(shown(&w, "glm-5"));
}

/// B130 Review 2 P2-A: an account stops serving a row that is up while
/// pill-router, which carries it to a harness on it, is out for a while
/// (`status.ok` false) or says it cannot serve it this minute
/// (`available: false`). The row stays up and shown: those only hold back a
/// row that is off from coming back up, never put one that is up off. A row
/// pill-router no longer carries (the member turned it off there) goes off
/// as before, and stays off and hidden until pill-router answers as it
/// should and can serve it again.
#[test]
fn b130_p2a_drain_while_pill_router_unavailable_keeps_up_row_up_and_off_row_off() {
    let mut w = World::new();
    w.harness("claude-code");
    claude_sign_in(&mut w, &["claude-opus-5-5"]);
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
    let opus = |available: bool| looked(vec![able(http_model("claude-opus-5-5", &[PillRouterWire::Anthropic], &[]), available)]);
    let drained = |w: &World| {
        let row = model_row(w, "claude-opus-5-5");
        assert!(row.accounts.is_empty() && !row.member_off && !row.from_pill_router, "{row:?}");
        row.state
    };
    w.hub(opus(true)).unwrap();
    assert_eq!(model_row(&w, "claude-opus-5-5").accounts, ["claude"]);

    // pill-router says it cannot serve it this minute: drained, still up and shown.
    w.hub(opus(false)).unwrap();
    assert_eq!(model_row(&w, "claude-opus-5-5").state, ModelState::Up);
    account_model(&mut w, "claude", "claude-opus-5-5", false);
    assert_eq!(drained(&w), ModelState::Up, "available: false never puts an up row off");
    assert!(shown(&w, "claude-opus-5-5"), "an up row stays in the gateway's views");
    account_model(&mut w, "claude", "claude-opus-5-5", true);
    assert_eq!(model_row(&w, "claude-opus-5-5").accounts, ["claude"]);

    // pill-router out for a while (its routed models kept): the same.
    w.hub(opus(true)).unwrap();
    w.hub(synced(false, &[])).unwrap();
    let pr = router(&w).unwrap();
    assert!(!pr.status.as_ref().unwrap().ok && pr.models["claude-opus-5-5"].available, "{pr:?}");
    account_model(&mut w, "claude", "claude-opus-5-5", false);
    assert_eq!(drained(&w), ModelState::Up, "status not ok never puts an up row off");
    assert!(shown(&w, "claude-opus-5-5"));
    account_model(&mut w, "claude", "claude-opus-5-5", true);

    // Contrast: the member turned it off at pill-router (and it cannot
    // serve it now either). pill-router no longer carries it: drained, off.
    w.hub(opus(false)).unwrap();
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-opus-5-5".into(), enabled: false }));
    account_model(&mut w, "claude", "claude-opus-5-5", false);
    assert_eq!(drained(&w), ModelState::Off, "m.enabled false: pill-router does not carry it");
    assert!(!shown(&w, "claude-opus-5-5"));
    // On again at pill-router while it still cannot serve it: an off row stays off, hidden.
    let applied = w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-opus-5-5".into(), enabled: true }));
    assert!(!turned_up(&applied, "claude-opus-5-5"), "{:?}", applied.events);
    assert_eq!(drained(&w), ModelState::Off, "available: false never brings an off row up");
    assert!(!shown(&w, "claude-opus-5-5"));
    // Able to serve it, but not answering as it should: still off, hidden.
    // (Off at pill-router again while it says it can serve it, so the look
    // keeps `available` and lifts nothing; then out; then on again.)
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-opus-5-5".into(), enabled: false }));
    w.hub(opus(true)).unwrap();
    assert_eq!(drained(&w), ModelState::Off, "the member's off at pill-router stands");
    w.hub(synced(false, &[])).unwrap();
    let applied = w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-opus-5-5".into(), enabled: true }));
    let pr = router(&w).unwrap();
    assert!(!pr.status.as_ref().unwrap().ok && pr.models["claude-opus-5-5"].available && pr.models["claude-opus-5-5"].enabled, "{pr:?}");
    assert!(!turned_up(&applied, "claude-opus-5-5"), "{:?}", applied.events);
    assert_eq!(drained(&w), ModelState::Off, "status not ok never brings an off row up");
    assert!(!shown(&w, "claude-opus-5-5"));
    // Answering as it should and able to serve it: up and shown again.
    let applied = w.hub(opus(true)).unwrap();
    assert!(turned_up(&applied, "claude-opus-5-5"), "{:?}", applied.events);
    assert_eq!(drained(&w), ModelState::Up);
    assert!(shown(&w, "claude-opus-5-5"));
}

/// The version of the usage reports pill-router's grant broker takes
/// (`grant_feedback_usage`, from `/v1/capabilities`) is kept as each look
/// that answered says it, kept through a look that failed (a restart, a
/// passing outage), and gone with the address it was said of.
#[test]
fn grant_feedback_usage_is_kept_as_each_look_says_it() {
    let mut w = World::new();
    w.ok(w.member(), connect(URL, true));
    let look = |says: u32| Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None, status: PillRouterStatus { ok: true, antigravity_broker: true, capabilities_endpoint: true, grant_feedback_usage: says, ..Default::default() }, models: vec![model("gemini-4-neon")] });
    let version = |w: &World| router(w).unwrap().status.map(|s| s.grant_feedback_usage);
    for said in [1, 0, 2] {
        w.hub(look(said)).unwrap();
        assert_eq!(version(&w), Some(said));
    }
    // A failed look keeps what the last answer said.
    w.hub(synced(false, &[])).unwrap();
    assert!(!router(&w).unwrap().status.unwrap().ok);
    assert_eq!(version(&w), Some(2), "kept through a failed look");
    w.hub(synced(false, &[])).unwrap();
    assert_eq!(version(&w), Some(2));
    // An answer saying 0 is taken as it is.
    w.hub(look(0)).unwrap();
    assert_eq!(version(&w), Some(0));
    // Another address: none known until it is looked at.
    w.hub(look(1)).unwrap();
    w.ok(w.member(), connect("https://router.example", true));
    assert_eq!(version(&w), None, "another address starts with no status");
    w.hub(synced(false, &[])).unwrap();
    assert_eq!(version(&w), Some(0), "a failed first look of it says none");
}

/// The models the owner saw leak into Muse Code's picker: pill-router's own
/// rows, none an account serves (Fable among them, Claude's).
const ROUTED_ONLY: [&str; 6] = ["deepseek-v4.1-flash", "ergo-abliterated", "fable", "glm-5.3", "kimi-k3", "surplus-muse-spark-1.3-contributor"];

/// A sign-in at the hub for `provider`, serving `models`, its subscription
/// having listed them (`discovery.ok`).
fn signed_in_and_listed(w: &mut World, name: &str, provider: &str, models: &[&str]) {
    signed_in_listing_and_hiding(w, name, provider, models, &[]);
}

/// [`signed_in_and_listed`], its subscription hiding `hidden` from its
/// pickers besides.
fn signed_in_listing_and_hiding(w: &mut World, name: &str, provider: &str, models: &[&str], hidden: &[&str]) {
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: name.into(),
            provider: provider.into(),
            kind: AccountKind::SignIn,
            plan: String::new(),
            format: match provider {
                "claude" => "messages",
                "google-antigravity" => "gemini",
                _ => "responses",
            }
            .into(),
            address: if provider == "google-antigravity" { ANTIGRAVITY_ADDRESS } else { "https://sign-in.example" }.into(),
            credential: String::new(),
            key_in: None,
            models: models.iter().map(|m| ((*m).to_owned(), String::new())).collect(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered {
        account: name.into(),
        models: models.iter().map(|m| pill_proto::catalog::FoundModel { name: (*m).to_owned(), ..Default::default() }).collect(),
        error: None,
        hidden: hidden.iter().map(|h| (*h).to_owned()).collect(),
    }))
    .unwrap();
}

fn every_wire(id: &str) -> PillRouterModel {
    http_model(id, &[PillRouterWire::OpenaiChat, PillRouterWire::OpenaiResponses, PillRouterWire::Anthropic], &[])
}

/// `harness` on its own sign-in at the hub (`provider`, serving `own`), Pi
/// on pill-router, pill-router connected and routing the owner's six models
/// besides a member's row it carries (`glm-carried`, not its own).
fn on_own_sign_in_beside_pill_router(harness: &str, provider: &str, own: &[&str]) -> World {
    let mut w = World::new();
    for h in [harness, "pi"] {
        w.harness(h);
    }
    signed_in_and_listed(&mut w, provider, provider, own);
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "glm-carried".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }));
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("pi", AuthMode::PillRouter, None));
    w.hub(synced_with(ROUTED_ONLY.iter().chain(["glm-carried"].iter()).map(|id| every_wire(id)).collect())).unwrap();
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    assert_eq!(pill_proto::api::harness_auth(harness, &workspace(&w).routing, &accounts), pill_proto::api::EffectiveAuth::Account { account: Some(provider.into()) }, "{harness}");
    assert!(!model_row(&w, "glm-carried").from_pill_router, "the member's row, carried by pill-router");
    w
}

/// The owner's report: Muse Code on its own sign-in at the hub, with
/// pill-router connected, offered the sixteen models only pill-router
/// routes beside the ten its account serves. It runs only its own; Pi on
/// pill-router still runs every one pill-router routes.
#[test]
fn muse_code_on_its_hub_sign_in_never_runs_a_model_only_pill_router_routes() {
    let own: Vec<String> = (1..=10).map(|n| format!("muse-model-{n}")).collect();
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    let mut w = on_own_sign_in_beside_pill_router("muse", "muse", &own);
    for model in ROUTED_ONLY.iter().chain(["glm-carried"].iter()) {
        assert!(model_row(&w, model).accounts.is_empty(), "{model}");
        assert!(thread_on(&mut w, model, "muse").is_err(), "Muse Code was offered {model}");
        thread_on(&mut w, model, "pi").unwrap_or_else(|why| panic!("Pi on pill-router runs {model}: {why:?}"));
        // No harness named: never Muse Code.
        let mut create = new_thread(None, "No harness named");
        create.model = Some((*model).into());
        let id: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
        assert_eq!(w.store.find::<Thread>(id.as_str()).unwrap().unwrap().harness.as_deref(), Some("pi"), "{model}");
    }
    for model in &own {
        thread_on(&mut w, model, "muse").unwrap_or_else(|why| panic!("Muse Code runs its own {model}: {why:?}"));
    }
    // A model the member adds to the sign-in by hand ("Add a model") is its own: it runs.
    w.ok(w.member(), Command::ModelUpdate(serde_json::from_value(serde_json::json!({ "model": "glm-carried", "accounts": ["muse"] })).unwrap()));
    thread_on(&mut w, "glm-carried", "muse").expect("served by the sign-in now");
}

/// The same for every harness with a sign-in of its own at the hub.
#[test]
fn every_harness_on_its_hub_sign_in_runs_only_what_it_serves_beside_pill_router() {
    for (harness, provider, own) in [("claude-code", "claude", "claude-opus-5-5"), ("codex", "codex", "gpt-6-sol"), ("antigravity", "google-antigravity", "gemini-4-neon"), ("opencode", "opencode", "opencode-zen-1")] {
        let mut w = on_own_sign_in_beside_pill_router(harness, provider, &[own]);
        thread_on(&mut w, own, harness).unwrap_or_else(|why| panic!("{harness} runs its own {own}: {why:?}"));
        for model in ROUTED_ONLY.iter().chain(["glm-carried"].iter()) {
            assert!(thread_on(&mut w, model, harness).is_err(), "{harness} was offered {model}");
        }
    }
}

/// Fable is Claude's: Codex, Muse Code and Codex Security on pill-router
/// never run it; Claude Code and Pi there do.
#[test]
fn fable_is_claudes_on_pill_router() {
    assert_eq!(pill_proto::catalog::model_family("fable"), Some("claude"));
    let mut w = World::new();
    for h in ["claude-code", "codex", "muse", "codex-security", "pi"] {
        w.harness(h);
    }
    w.ok(w.member(), connect(URL, false));
    for h in ["claude-code", "codex", "muse", "codex-security", "pi"] {
        w.ok(w.member(), set_auth(h, AuthMode::PillRouter, None));
    }
    w.hub(synced_with(vec![every_wire("fable")])).unwrap();
    for h in ["codex", "muse", "codex-security"] {
        assert!(thread_on(&mut w, "fable", h).is_err(), "{h} ran Fable");
    }
    for h in ["claude-code", "pi"] {
        thread_on(&mut w, "fable", h).unwrap_or_else(|why| panic!("{h} runs Fable: {why:?}"));
    }
}

/// Step 3 Q1: Muse Code's sign-in hides its image models from its pickers
/// (`discovery.hidden`); pill-router carrying the same id never makes one
/// Muse Code's. Pi on pill-router runs it.
#[test]
fn a_model_muse_codes_sign_in_hides_is_never_muse_codes_while_pill_router_carries_it() {
    let mut w = World::new();
    for h in ["muse", "pi"] {
        w.harness(h);
    }
    signed_in_listing_and_hiding(&mut w, "muse", "muse", &["muse-spark-1.3"], &["muse-image-1.0"]);
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("pi", AuthMode::PillRouter, None));
    w.hub(synced_with(vec![every_wire("muse-image-1.0")])).unwrap();
    assert!(model_row(&w, "muse-image-1.0").from_pill_router);
    let accounts: Vec<Account> = w.store.all::<Account>().unwrap();
    assert_eq!(accounts.iter().find(|a| a.name == "muse").unwrap().catalog.discovery.as_ref().unwrap().hidden, ["muse-image-1.0"]);
    assert!(thread_on(&mut w, "muse-image-1.0", "muse").is_err(), "hidden by its sign-in, carried by pill-router: never Muse Code's");
    thread_on(&mut w, "muse-image-1.0", "pi").expect("Pi on pill-router runs it");
    thread_on(&mut w, "muse-spark-1.3", "muse").expect("its own chat model");
}

/// A model the sign-in serves, switched off in Settings → Models (its
/// account's switch, `account.set_model`), leaves the harness on that
/// sign-in; switched on again, it is back, pill-router connected throughout.
#[test]
fn a_sign_in_model_switched_off_and_on_again_leaves_and_comes_back() {
    let own: [&str; 2] = ["muse-spark-1.3", "muse-wonder-1.0"];
    let mut w = on_own_sign_in_beside_pill_router("muse", "muse", &own);
    let set = |enabled: bool| Command::AccountSetModel(AccountSetModel { account: "muse".into(), model: "muse-spark-1.3".into(), id: None, enabled: Some(enabled), caps: None, display_name: None });
    thread_on(&mut w, "muse-spark-1.3", "muse").expect("on");
    w.ok(w.member(), set(false));
    assert!(thread_on(&mut w, "muse-spark-1.3", "muse").is_err(), "switched off");
    thread_on(&mut w, "muse-wonder-1.0", "muse").expect("the other stays");
    for model in ROUTED_ONLY {
        assert!(thread_on(&mut w, model, "muse").is_err(), "{model} still never Muse Code's");
    }
    w.ok(w.member(), set(true));
    thread_on(&mut w, "muse-spark-1.3", "muse").expect("switched on again");
}

// ------------------------------- P0 #36185: removals never wipe what pill-router routes

/// A sign-in for `provider` (`claude` or `codex`) named `name`, serving `models`.
fn legacy_sign_in(w: &mut World, name: &str, provider: &str, models: &[&str]) {
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: name.into(),
            provider: provider.into(),
            kind: AccountKind::SignIn,
            plan: String::new(),
            format: if provider == "claude" { "messages" } else { "responses" }.into(),
            address: "https://sign-in.example".into(),
            credential: String::new(),
            key_in: None,
            models: models.iter().map(|m| ((*m).to_owned(), String::new())).collect(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
}

fn claude_routed(id: &str) -> PillRouterModel {
    http_model(id, &[PillRouterWire::Anthropic], &[])
}

fn gpt_routed(id: &str) -> PillRouterModel {
    http_model(id, &[PillRouterWire::OpenaiResponses, PillRouterWire::OpenaiChat], &[])
}

/// What names one model: a project role (with a fallback), the thread it
/// runs, and a Home thread on it.
struct Named {
    project: ProjectId,
    role: RoleId,
    thread: ThreadId,
    home: ThreadId,
    model: String,
    fallback: Option<Fallback>,
}

/// `model` in `harness` named by a role of a new project (falling back to
/// `fallback`), the role's thread, and a Home thread.
fn name_it(w: &mut World, model: &str, harness: &str, fallback: Option<(&str, &str)>) -> Named {
    let project = w.project(&format!("Project on {model}"));
    let fallback = fallback.map(|(m, h)| Fallback { model: m.into(), harness: Some(h.into()), effort: None, speed: None });
    let scope = Scope::Project { project: project.clone() };
    let role = w.role(&format!("on-{model}"), |role| {
        role.scope = scope;
        role.model = Some(model.into());
        role.harness = Some(harness.into());
        role.fallbacks = fallback.iter().cloned().collect();
    });
    let thread = w.thread_in(&project, &role, &format!("Work on {model}"));
    assert_eq!(thread_row(w, &thread).model.as_deref(), Some(model), "the role's thread runs its model");
    let home: ThreadId = made(&thread_on(w, model, harness).unwrap_or_else(|why| panic!("{model} in {harness}: {why:?}")));
    Named { project, role, thread, home, model: model.into(), fallback }
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn role_row(w: &World, role: &RoleId) -> Role {
    w.store.find::<Role>(role.as_str()).unwrap().unwrap()
}

/// Everything that named it still does, and its role starts a thread on it.
fn still_named(w: &mut World, named: &Named) {
    let role = role_row(w, &named.role);
    assert_eq!(role.model.as_deref(), Some(named.model.as_str()), "{}: the role's model", named.model);
    assert_eq!(role.fallbacks, named.fallback.iter().cloned().collect::<Vec<_>>(), "{}: the role's fallbacks", named.model);
    for thread in [&named.thread, &named.home] {
        assert_eq!(thread_row(w, thread).model.as_deref(), Some(named.model.as_str()), "{}: a thread's model", named.model);
    }
    let again = w.thread_in(&named.project, &named.role, "Started again");
    assert_eq!(thread_row(w, &again).model.as_deref(), Some(named.model.as_str()), "{}: a new thread in the role", named.model);
}

/// Nothing that names a model was cleared or pruned in `applied`.
fn nothing_cleared(applied: &Applied, models: &[&str]) {
    for kind in [EventKind::RoleUpdated, EventKind::ThreadModelCleared, EventKind::DictationCleanupSet] {
        for event in events_of(&applied.events, kind) {
            let pruned = event.detail["pruned"].as_str();
            assert!(!pruned.is_some_and(|p| models.contains(&p)), "{pruned:?} was cleared: {event:?}");
        }
    }
    for event in events_of(&applied.events, EventKind::ModelRemoved) {
        assert!(!models.contains(&event.row.id.as_str()), "{event:?}");
    }
    for kind in [EventKind::WorkspaceDefaultModelSet, EventKind::WorkspaceAssistantModelSet] {
        for event in events_of(&applied.events, kind) {
            assert!(event.detail["pruned"].is_null(), "{event:?}");
        }
    }
}

fn kept_up_with_no_account(w: &World, model: &str) {
    let row = model_row(w, model);
    assert!(row.state == ModelState::Up && row.accounts.is_empty() && !row.member_off, "{row:?}");
}

fn cleanup_on(w: &mut World, harness: &str, model: &str) {
    w.ok(w.member(), named_cmd("dictation.set_cleanup", serde_json::json!({ "enabled": true, "harness": harness, "model": model })));
}

fn cleanup_of(w: &World) -> (String, String) {
    let row = w.store.find::<Dictation>(DICTATION_KEY).unwrap().unwrap_or_default();
    (row.cleanup.harness, row.cleanup.model)
}

fn default_and_assistant(w: &World) -> (Option<String>, Option<String>) {
    let ws = workspace(w);
    (ws.default_model.map(|m| m.model), ws.assistant_model.map(|m| m.model))
}

fn set_default_and_assistant(w: &mut World, default: (&str, &str), assistant: (&str, &str)) {
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: default.0.into(), harness: Some(default.1.into()), effort: None, speed: None }));
    w.ok(w.member(), Command::WorkspaceSetAssistantModel(SetDefaultModel { model: assistant.0.into(), harness: Some(assistant.1.into()), effort: None, speed: None }));
}

const ROUTED: [&str; 4] = ["claude-opus-5-5", "claude-fable-5-2", "gpt-6.3-astra", "gpt-6.1-terra"];

/// The 11:39 UTC incident, as it happened: Claude Code and Codex on
/// pill-router, which routes every Claude and GPT model, while the legacy
/// Claude and Codex sign-ins still serve them. Removing the sign-ins
/// (Codex, then Claude) leaves every routed model up with no account, and
/// every role, fallback, workspace model, dictation cleanup and thread
/// naming one as it was; a role starts its threads at once, the gateway
/// still shows them, and the next look recreates nothing. A model only the
/// legacy sign-in served (pill-router routes it not) goes, as before.
#[test]
fn p0_36185_removing_legacy_sign_ins_never_wipes_what_pill_router_routes() {
    let mut w = World::new();
    for harness in ["claude-code", "codex"] {
        w.harness(harness);
    }
    legacy_sign_in(&mut w, "Claude", "claude", &["claude-opus-5-5", "claude-fable-5-2", "claude-legacy-only"]);
    legacy_sign_in(&mut w, "Codex", "codex", &["gpt-6.3-astra", "gpt-6.1-terra"]);
    // Named on the legacy sign-in, before anything was put on pill-router.
    let legacy_role = w.role("legacy", |role| {
        role.model = Some("claude-legacy-only".into());
        role.harness = Some("claude-code".into());
    });
    let legacy_thread: ThreadId = made(&thread_on(&mut w, "claude-legacy-only", "claude-code").expect("on the legacy sign-in"));
    w.ok(w.member(), connect(URL, false));
    for harness in ["claude-code", "codex"] {
        w.ok(w.member(), set_auth(harness, AuthMode::PillRouter, None));
    }
    let catalog = || looked(vec![claude_routed("claude-opus-5-5"), claude_routed("claude-fable-5-2"), gpt_routed("gpt-6.3-astra"), gpt_routed("gpt-6.1-terra")]);
    w.hub(catalog()).unwrap();
    for model in ROUTED {
        assert!(!model_row(&w, model).accounts.is_empty(), "{model}: a legacy sign-in serves it");
    }
    let workhorse = name_it(&mut w, "claude-opus-5-5", "claude-code", Some(("gpt-6.3-astra", "codex")));
    let reviewer = name_it(&mut w, "claude-fable-5-2", "claude-code", Some(("gpt-6.1-terra", "codex")));
    let coder = name_it(&mut w, "gpt-6.3-astra", "codex", Some(("claude-opus-5-5", "claude-code")));
    set_default_and_assistant(&mut w, ("gpt-6.3-astra", "codex"), ("claude-opus-5-5", "claude-code"));
    cleanup_on(&mut w, "claude-code", "claude-fable-5-2");
    let created: Vec<_> = ROUTED.iter().map(|m| model_row(&w, m).created_rev).collect();

    let codex_gone = w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Codex".into() }));
    nothing_cleared(&codex_gone, &ROUTED);
    let claude_gone = w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
    nothing_cleared(&claude_gone, &ROUTED);

    for model in ROUTED {
        kept_up_with_no_account(&w, model);
        assert!(shown(&w, model), "{model}: the gateway still shows it");
    }
    for named in [&workhorse, &reviewer, &coder] {
        still_named(&mut w, named);
    }
    assert_eq!(default_and_assistant(&w), (Some("gpt-6.3-astra".into()), Some("claude-opus-5-5".into())));
    assert_eq!(cleanup_of(&w), ("claude-code".into(), "claude-fable-5-2".into()));
    thread_on(&mut w, "gpt-6.1-terra", "codex").expect("Codex on pill-router at once");

    // The legacy-only model had no other supplier: it goes, and what named it.
    assert!(w.store.find::<Model>("claude-legacy-only").unwrap().is_none());
    assert_eq!(role_row(&w, &legacy_role).model, None);
    assert_eq!(thread_row(&w, &legacy_thread).model, None);

    // The next look keeps every row as it is: nothing removed or made again.
    let next = w.hub(catalog()).unwrap();
    assert!(events_of(&next.events, EventKind::ModelRemoved).is_empty() && events_of(&next.events, EventKind::ModelAdded).is_empty(), "{:?}", next.events);
    assert_eq!(ROUTED.iter().map(|m| model_row(&w, m).created_rev).collect::<Vec<_>>(), created, "never made again");
    for named in [&workhorse, &reviewer, &coder] {
        still_named(&mut w, named);
    }
}

/// A Claude Code on pill-router with a legacy Claude sign-in serving opus,
/// opus named by a role, a thread and the workspace's models.
fn opus_on_pill_router_and_its_sign_in(sync: bool) -> (World, Named) {
    let mut w = World::new();
    w.harness("claude-code");
    legacy_sign_in(&mut w, "Claude", "claude", &["claude-opus-5-5"]);
    let named = name_it(&mut w, "claude-opus-5-5", "claude-code", None);
    set_default_and_assistant(&mut w, ("claude-opus-5-5", "claude-code"), ("claude-opus-5-5", "claude-code"));
    cleanup_on(&mut w, "claude-code", "claude-opus-5-5");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
    if sync {
        w.hub(looked(vec![claude_routed("claude-opus-5-5")])).unwrap();
    }
    (w, named)
}

/// The Claude sign-in listing opus at `low` and `high`, at both speeds.
fn claude_lists_opus(w: &mut World) {
    let opus = pill_proto::catalog::FoundModel { name: "claude-opus-5-5".into(), efforts: vec!["low".into(), "high".into()], speeds: vec!["standard".into(), "fast".into()], ..Default::default() };
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "Claude".into(), models: vec![opus], error: None, hidden: Vec::new() })).unwrap();
    opus_offers(w, &["low", "high"], &["standard", "fast"]);
}

fn opus_offers(w: &World, efforts: &[&str], speeds: &[&str]) {
    let row = model_row(w, "claude-opus-5-5");
    assert_eq!((row.efforts, row.speeds), (efforts.iter().map(|e| (*e).to_owned()).collect(), speeds.iter().map(|s| (*s).to_owned()).collect()));
}

fn opus_named_still(w: &mut World, named: &Named) {
    assert_eq!(default_and_assistant(w), (Some("claude-opus-5-5".into()), Some("claude-opus-5-5".into())));
    assert_eq!(cleanup_of(w), ("claude-code".into(), "claude-opus-5-5".into()));
    still_named(w, named);
}

/// The last sign-in removed while pill-router is out for a while, says it
/// cannot serve the model this minute, or has not been looked at yet since
/// it was connected: the model stays (up while pill-router carries it, off
/// before its first look), and so does everything naming it; the first
/// look brings an off one straight back up.
#[test]
fn p0_36185_removal_during_an_outage_or_before_the_first_look_keeps_the_model() {
    // Out for a while.
    let (mut w, named) = opus_on_pill_router_and_its_sign_in(true);
    w.hub(synced(false, &[])).unwrap();
    let gone = w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
    nothing_cleared(&gone, &["claude-opus-5-5"]);
    kept_up_with_no_account(&w, "claude-opus-5-5");
    opus_named_still(&mut w, &named);

    // Unable to serve it this minute.
    let (mut w, named) = opus_on_pill_router_and_its_sign_in(true);
    w.hub(looked(vec![able(claude_routed("claude-opus-5-5"), false)])).unwrap();
    let gone = w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
    nothing_cleared(&gone, &["claude-opus-5-5"]);
    kept_up_with_no_account(&w, "claude-opus-5-5");
    opus_named_still(&mut w, &named);

    // Connected, never looked at yet; and connected, every look so far failed.
    for failed_first in [false, true] {
        let (mut w, named) = opus_on_pill_router_and_its_sign_in(false);
        if failed_first {
            w.hub(synced(false, &[])).unwrap();
        }
        let pr = router(&w).unwrap();
        assert!(pr.models.is_empty() && pr.status.is_some() == failed_first, "{pr:?}");
        claude_lists_opus(&mut w);
        let gone = w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
        nothing_cleared(&gone, &["claude-opus-5-5"]);
        let row = model_row(&w, "claude-opus-5-5");
        assert!(row.state == ModelState::Off && row.accounts.is_empty() && !row.member_off, "{row:?}");
        let role = role_row(&w, &named.role);
        assert_eq!(role.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(thread_row(&w, &named.thread).model.as_deref(), Some("claude-opus-5-5"));
        let first = w.hub(looked(vec![claude_routed("claude-opus-5-5")])).unwrap();
        assert!(turned_up(&first, "claude-opus-5-5"), "{:?}", first.events);
        kept_up_with_no_account(&w, "claude-opus-5-5");
        opus_offers(&w, &["low", "high"], &["standard", "fast"]);
        opus_named_still(&mut w, &named);
    }
}

/// The sign-in removed just before its harness is put on pill-router, which
/// is connected, on and routing the model: the model goes off (no harness
/// on pill-router runs it yet), never pruned; put on pill-router, it is up
/// at once, at the efforts and speeds pill-router has it at, and everything
/// naming it was kept.
#[test]
fn p0_36185_removal_before_the_harness_is_put_on_pill_router_keeps_the_model() {
    let mut w = World::new();
    w.harness("claude-code");
    legacy_sign_in(&mut w, "Claude", "claude", &["claude-opus-5-5"]);
    let named = name_it(&mut w, "claude-opus-5-5", "claude-code", None);
    set_default_and_assistant(&mut w, ("claude-opus-5-5", "claude-code"), ("claude-opus-5-5", "claude-code"));
    cleanup_on(&mut w, "claude-code", "claude-opus-5-5");
    w.ok(w.member(), connect(URL, false));
    claude_lists_opus(&mut w);
    w.hub(looked(vec![PillRouterModel { efforts: vec!["low".into(), "max".into()], speeds: vec!["standard".into()], ..claude_routed("claude-opus-5-5") }])).unwrap();
    opus_offers(&w, &["low", "high"], &["standard", "fast"]);
    let gone = w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
    nothing_cleared(&gone, &["claude-opus-5-5"]);
    let row = model_row(&w, "claude-opus-5-5");
    assert!(row.state == ModelState::Off && row.accounts.is_empty() && !row.member_off, "{row:?}");
    assert_eq!(role_row(&w, &named.role).model.as_deref(), Some("claude-opus-5-5"));
    let applied = w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
    assert!(turned_up(&applied, "claude-opus-5-5"), "{:?}", applied.events);
    kept_up_with_no_account(&w, "claude-opus-5-5");
    opus_offers(&w, &["low", "max"], &["standard"]);
    opus_named_still(&mut w, &named);
}

/// The same, but signed in again rather than put on pill-router: the efforts
/// and speeds are the sign-in's own once it lists them.
#[test]
fn p0_36185_a_sign_in_removed_and_added_again_has_its_own_efforts() {
    let mut w = World::new();
    w.harness("claude-code");
    legacy_sign_in(&mut w, "Claude", "claude", &["claude-opus-5-5"]);
    w.ok(w.member(), connect(URL, false));
    claude_lists_opus(&mut w);
    w.hub(looked(vec![PillRouterModel { efforts: vec!["low".into(), "max".into()], speeds: vec!["standard".into()], ..claude_routed("claude-opus-5-5") }])).unwrap();
    w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
    legacy_sign_in(&mut w, "Claude", "claude", &["claude-opus-5-5"]);
    claude_lists_opus(&mut w);
}

/// The same, pill-router then disconnected, or naming others, with no
/// harness ever put on it: another provider that comes to serve the model
/// has its own efforts and speeds on it, never what pill-router left.
#[test]
fn p0_36185_what_pill_router_left_gives_way_to_another_provider() {
    let routed = |efforts: [&str; 2]| looked(vec![PillRouterModel { efforts: efforts.map(str::to_owned).into(), speeds: vec!["standard".into()], ..claude_routed("claude-opus-5-5") }]);
    for disconnected in [true, false] {
        let mut w = World::new();
        w.harness("claude-code");
        legacy_sign_in(&mut w, "Claude", "claude", &["claude-opus-5-5"]);
        w.ok(w.member(), named_cmd("api_provider.add", serde_json::json!({ "name": "zen", "preset": "opencode", "models": { "other": "" }, "credential": "keys/zen" })));
        let zen_lists = |w: &mut World| {
            let opus = pill_proto::catalog::FoundModel { name: "claude-opus-5-5".into(), efforts: vec!["medium".into()], speeds: vec!["standard".into(), "fast".into()], ..Default::default() };
            w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "zen".into(), models: vec![opus], error: None, hidden: Vec::new() })).unwrap();
        };
        zen_lists(&mut w);
        w.ok(w.member(), connect(URL, false));
        claude_lists_opus(&mut w);
        w.hub(routed(["low", "max"])).unwrap();
        w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
        opus_offers(&w, &["low", "max"], &["standard"]);
        if disconnected {
            w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
        } else {
            w.hub(routed(["high", "max"])).unwrap();
            opus_offers(&w, &["high", "max"], &["standard"]);
        }
        w.ok(w.member(), named_cmd("api_provider.set_model", serde_json::json!({ "name": "zen", "model": "claude-opus-5-5", "id": "" })));
        zen_lists(&mut w);
        opus_offers(&w, &["medium"], &["standard", "fast"]);
    }
}

/// Over to pill-router and back to the sign-in, by every route: the harness
/// put on pill-router before the sign-in is removed, after, or never; then
/// pill-router disconnected, switched off or left as it is, before the
/// sign-in is added again, after, or with it connected again. The row ends at
/// the sign-in's own efforts and speeds, more than pill-router's or fewer,
/// and follows its next listing.
#[test]
fn p0_36185_back_from_pill_router_a_model_has_its_sign_ins_own_levels() {
    type Says = (&'static [&'static str], &'static [&'static str]);
    let more: Says = (&["low", "high"], &["standard", "fast"]);
    let fewer: Says = (&["low"], &["standard"]);
    let list = |(efforts, speeds): Says| (efforts.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>(), speeds.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    let mut routes = 0;
    for (sign_ins, routers) in [(more, fewer), (fewer, more), (more, more), (more, (&[], &[]))] {
        for on_it in ["before", "after", "never"] {
            for ends in ["disconnected", "switched off", "left"] {
                for back in ["after it ends", "before it ends", "connected again"] {
                    routes += 1;
                    let route = format!("{sign_ins:?} and {routers:?}: on pill-router {on_it}, {ends}, signed in {back}");
                    let mut w = World::new();
                    w.harness("claude-code");
                    let signs_in = |w: &mut World, says: Says| {
                        let (efforts, speeds) = list(says);
                        let opus = pill_proto::catalog::FoundModel { name: "claude-opus-5-5".into(), efforts, speeds, ..Default::default() };
                        w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "Claude".into(), models: vec![opus], error: None, hidden: Vec::new() })).unwrap();
                    };
                    let connects = |w: &mut World| {
                        let (efforts, speeds) = list(routers);
                        w.ok(w.member(), connect(URL, false));
                        w.hub(looked(vec![PillRouterModel { efforts, speeds, ..claude_routed("claude-opus-5-5") }])).unwrap();
                    };
                    let end = |w: &mut World| match ends {
                        "disconnected" => drop(w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}))),
                        "switched off" => drop(w.ok(w.member(), update(|u| u.enabled = Some(false)))),
                        _ => {}
                    };
                    legacy_sign_in(&mut w, "Claude", "claude", &["claude-opus-5-5"]);
                    signs_in(&mut w, sign_ins);
                    let named = name_it(&mut w, "claude-opus-5-5", "claude-code", None);
                    connects(&mut w);
                    if on_it == "before" {
                        w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
                    }
                    w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
                    if on_it == "after" {
                        w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
                    }
                    still_named(&mut w, &named);
                    assert!(!model_row(&w, "claude-opus-5-5").efforts.is_empty(), "{route}: some while it is pill-router's");
                    if back != "before it ends" {
                        end(&mut w);
                    }
                    if back == "connected again" {
                        connects(&mut w);
                    }
                    w.ok(w.member(), set_auth("claude-code", AuthMode::Account, None));
                    legacy_sign_in(&mut w, "Claude", "claude", &["claude-opus-5-5"]);
                    signs_in(&mut w, sign_ins);
                    if back == "before it ends" {
                        end(&mut w);
                    }
                    let row = model_row(&w, "claude-opus-5-5");
                    assert_eq!((row.efforts, row.speeds), list(sign_ins), "{route}");
                    signs_in(&mut w, (&["medium"], &["standard", "ultrafast"]));
                    opus_offers(&w, &["medium"], &["standard", "ultrafast"]);
                }
            }
        }
    }
    assert_eq!(routes, 4 * 27);
}

/// A row a member added with no efforts is theirs: pill-router never fills
/// it in or clears it, though an account lists the model too, off; an account
/// that comes to serve it does.
#[test]
fn a_members_row_with_no_efforts_is_filled_by_an_account_never_by_pill_router() {
    let mut w = World::new();
    w.harness("opencode");
    member_model(&mut w, "gpt-6-sol", &[]);
    w.ok(w.member(), named_cmd("api_provider.add", serde_json::json!({ "name": "zen", "preset": "opencode", "models": { "other": "" }, "credential": "keys/zen" })));
    let sol = pill_proto::catalog::FoundModel { name: "gpt-6-sol".into(), efforts: vec!["low".into()], ..Default::default() };
    w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "zen".into(), models: vec![sol], error: None, hidden: Vec::new() })).unwrap();
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    let says = |w: &mut World, efforts: &[&str]| drop(w.hub(synced_with(vec![PillRouterModel { efforts: efforts.iter().map(|e| (*e).to_owned()).collect(), ..http_model("gpt-6-sol", &[PillRouterWire::OpenaiChat], &[]) }])).unwrap());
    for efforts in [&["low", "high"][..], &["low", "max"]] {
        says(&mut w, efforts);
        let row = model_row(&w, "gpt-6-sol");
        assert_eq!((row.state, row.efforts, row.efforts_by), (ModelState::Up, Vec::new(), Some(ModelLevelsBy::Member)));
    }
    w.ok(w.member(), named_cmd("api_provider.set_model", serde_json::json!({ "name": "zen", "model": "gpt-6-sol", "id": "" })));
    let row = model_row(&w, "gpt-6-sol");
    assert_eq!((row.efforts, row.efforts_by), (vec!["low".to_owned()], Some(ModelLevelsBy::Account)));
}

/// Contrast: pill-router no longer supplies the model (the member turned it
/// off there, or switched pill-router off): removing its last sign-in
/// prunes it, and what named it, as before.
#[test]
fn p0_36185_removal_prunes_a_model_pill_router_no_longer_supplies() {
    for how in ["model off at pill-router", "pill-router off"] {
        let (mut w, named) = opus_on_pill_router_and_its_sign_in(true);
        match how {
            "model off at pill-router" => {
                w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-opus-5-5".into(), enabled: false }));
            }
            _ => {
                w.ok(w.member(), update(|u| u.enabled = Some(false)));
            }
        }
        w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
        assert!(w.store.find::<Model>("claude-opus-5-5").unwrap().is_none(), "{how}");
        assert_eq!(role_row(&w, &named.role).model, None, "{how}");
        assert_eq!(thread_row(&w, &named.thread).model, None, "{how}");
        assert_eq!(default_and_assistant(&w), (None, None), "{how}");
    }
}

/// An API provider removed while pill-router carries the model it served:
/// the model and everything naming it stay.
#[test]
fn p0_36185_removing_an_api_provider_keeps_what_pill_router_carries() {
    let mut w = World::new();
    for harness in ["opencode", "pi"] {
        w.harness(harness);
    }
    w.ok(
        w.member(),
        Command::ApiProviderAdd(ApiProviderAdd {
            name: "zen".into(),
            preset: pill_proto::api::ApiPreset::Custom,
            label: None,
            base_url: Some("https://router.example".into()),
            wire: Some(pill_proto::api::ApiWire::OpenaiCompatible),
            models: [("glm-5".to_owned(), String::new())].into_iter().collect(),
            caps: Default::default(),
            harnesses: Some(Vec::new()),
            verify: false,
            credential: "keys/zen".into(),
            key: None,
            secret_ref: None,
        }),
    );
    w.ok(w.member(), set_auth("pi", AuthMode::Api, Some("zen")));
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    w.hub(looked(vec![http_model("glm-5", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
    assert_eq!(model_row(&w, "glm-5").accounts, ["zen"]);
    let named = name_it(&mut w, "glm-5", "opencode", None);
    let gone = w.ok(w.member(), Command::ApiProviderRemove(OnApiProvider { name: "zen".into() }));
    nothing_cleared(&gone, &["glm-5"]);
    kept_up_with_no_account(&w, "glm-5");
    still_named(&mut w, &named);
}

/// The models `harness` lists on a node's machine, as the hub says it.
fn listed_by(w: &mut World, harness: &str, ids: &[&str]) -> Applied {
    let models = ids.iter().map(|id| pill_proto::wire::DiscoveredHarnessModel { id: (*id).into(), efforts: Vec::new(), is_default: false, default_effort: None, context_window: None, max_output_tokens: None, speeds: Vec::new() }).collect();
    w.hub(Command::HubHarnessModelsDiscovered(HarnessModelsDiscovered { harness: harness.into(), models, keep_unlisted: false, none_listed: false })).unwrap()
}

fn harness_model(harness: &str, model: &str, enabled: bool) -> Command {
    Command::HarnessSetModel(HarnessSetModel { harness: harness.into(), source: Some("pill_router".into()), model: model.into(), enabled: Some(enabled) })
}

/// A harness removed whose node listing made a model (`from_harness`) that
/// pill-router also routes: the row stays, no longer the harness's own, and
/// so does everything naming it; up where pill-router carries it to a
/// harness left on it, else off. One only the harness listed goes, and so
/// does a model the member named for that harness alone (never widened to
/// every other harness).
#[test]
fn p0_36185_removing_a_harness_keeps_its_models_pill_router_supplies() {
    // Carried by pill-router to OpenCode, which stays on it: up.
    let mut w = World::new();
    for harness in ["muse", "opencode"] {
        w.harness(harness);
    }
    listed_by(&mut w, "muse", &["muse-spark-1.3", "muse-own-only"]);
    named_model(&mut w, "glm-5", "muse");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
    w.hub(looked(vec![http_model("muse-spark-1.3", &[PillRouterWire::OpenaiChat], &[]), http_model("glm-5", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
    let row = model_row(&w, "muse-spark-1.3");
    assert!(row.from_harness.as_deref() == Some("muse") && !row.from_pill_router && row.state == ModelState::Up, "{row:?}");
    let named = name_it(&mut w, "muse-spark-1.3", "opencode", None);
    let gone = w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "muse".into() }));
    nothing_cleared(&gone, &["muse-spark-1.3"]);
    let row = model_row(&w, "muse-spark-1.3");
    assert!(row.from_harness.is_none() && row.state == ModelState::Up && row.accounts.is_empty() && !row.member_off, "{row:?}");
    still_named(&mut w, &named);
    assert!(w.store.find::<Model>("muse-own-only").unwrap().is_none(), "only the harness listed it");
    assert!(w.store.find::<Model>("glm-5").unwrap().is_none(), "named for the removed harness alone: pruned as before, never widened");

    // Routed, but no harness left on pill-router runs it: kept, off.
    let mut w = World::new();
    w.harness("muse");
    listed_by(&mut w, "muse", &["muse-spark-1.3"]);
    let home: ThreadId = made(&thread_on(&mut w, "muse-spark-1.3", "muse").expect("Muse Code on its own sign-in"));
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "muse-spark-1.3".into(), harness: Some("muse".into()), effort: None, speed: None }));
    w.ok(w.member(), connect(URL, false));
    w.hub(looked(vec![every_wire("muse-spark-1.3")])).unwrap();
    assert_eq!(model_row(&w, "muse-spark-1.3").state, ModelState::Up);
    let gone = w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "muse".into() }));
    nothing_cleared(&gone, &["muse-spark-1.3"]);
    let row = model_row(&w, "muse-spark-1.3");
    assert!(row.from_harness.is_none() && row.state == ModelState::Off && row.off_since.is_none() && row.accounts.is_empty(), "{row:?}");
    assert_eq!(thread_row(&w, &home).model.as_deref(), Some("muse-spark-1.3"));
    assert_eq!(default_and_assistant(&w).0.as_deref(), Some("muse-spark-1.3"));

    // The harness removed is itself on pill-router, and only its own choice
    // turned the model on there (the member has it off): nothing keeps it.
    let mut w = World::new();
    for harness in ["muse", "opencode"] {
        w.harness(harness);
    }
    listed_by(&mut w, "muse", &["muse-spark-1.3"]);
    w.ok(w.member(), connect(URL, false));
    for harness in ["muse", "opencode"] {
        w.ok(w.member(), set_auth(harness, AuthMode::PillRouter, None));
    }
    w.hub(looked(vec![every_wire("muse-spark-1.3")])).unwrap();
    w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "muse-spark-1.3".into(), enabled: false }));
    w.ok(w.member(), harness_model("muse", "muse-spark-1.3", true));
    assert!(workspace(&w).routing.harness_models["muse"]["pill_router"]["muse-spark-1.3"]);
    assert!(w.store.find::<Model>("muse-spark-1.3").unwrap().is_some());
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "muse".into() }));
    assert!(w.store.find::<Model>("muse-spark-1.3").unwrap().is_none(), "the removed harness's own choice keeps nothing");
}

/// A model the member turned off at pill-router that a harness turned on
/// there for itself alone: its last sign-in removed, it is kept while that
/// harness is on pill-router, and pruned where the harness that turned it
/// on is not.
#[test]
fn p0_36185_a_harnesses_own_choice_on_pill_router_keeps_a_model_only_while_it_is_on_it() {
    for on_it in [true, false] {
        let mut w = World::new();
        for harness in ["claude-code", "opencode"] {
            w.harness(harness);
        }
        legacy_sign_in(&mut w, "Claude", "claude", &["claude-opus-5-5"]);
        let named = name_it(&mut w, "claude-opus-5-5", "claude-code", None);
        w.ok(w.member(), connect(URL, false));
        w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
        w.hub(looked(vec![every_wire("claude-opus-5-5")])).unwrap();
        w.ok(w.member(), Command::PillRouterSetModel(PillRouterSetModel { model: "claude-opus-5-5".into(), enabled: false }));
        // Turned on for itself by Claude Code (on pill-router), or by OpenCode (not).
        let by = if on_it { "claude-code" } else { "opencode" };
        w.ok(w.member(), harness_model(by, "claude-opus-5-5", true));
        assert!(workspace(&w).routing.harness_models[by]["pill_router"]["claude-opus-5-5"]);
        let gone = w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Claude".into() }));
        if on_it {
            nothing_cleared(&gone, &["claude-opus-5-5"]);
            kept_up_with_no_account(&w, "claude-opus-5-5");
            still_named(&mut w, &named);
        } else {
            assert!(w.store.find::<Model>("claude-opus-5-5").unwrap().is_none(), "no harness on pill-router wants it");
            assert_eq!(role_row(&w, &named.role).model, None);
            assert_eq!(thread_row(&w, &named.thread).model, None);
        }
    }
}

/// A model a harness lists on a node's machine (`from_harness`) and a sign-in
/// at the hub serves too, with no pill-router at all: the sign-in removed,
/// the row stays, off, with everything naming it, and the harness's next
/// listing brings it back up; a listing that leaves it out removes the row
/// and never what names it. Where the listing harness is gone, the sign-in
/// removed prunes it as before.
#[test]
fn p0_36185_a_model_a_harness_still_lists_outlives_its_last_sign_in() {
    let mut w = World::new();
    w.harness("muse");
    listed_by(&mut w, "muse", &["muse-spark-1.3"]);
    legacy_sign_in(&mut w, "Muse", "muse", &["muse-spark-1.3"]);
    let row = model_row(&w, "muse-spark-1.3");
    assert!(row.from_harness.as_deref() == Some("muse") && row.accounts == ["Muse"], "{row:?}");
    let named = name_it(&mut w, "muse-spark-1.3", "muse", None);
    let gone = w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Muse".into() }));
    nothing_cleared(&gone, &["muse-spark-1.3"]);
    let row = model_row(&w, "muse-spark-1.3");
    assert!(row.state == ModelState::Off && row.accounts.is_empty() && row.from_harness.as_deref() == Some("muse"), "{row:?}");
    assert_eq!(role_row(&w, &named.role).model.as_deref(), Some("muse-spark-1.3"));
    assert_eq!(thread_row(&w, &named.thread).model.as_deref(), Some("muse-spark-1.3"));
    assert_eq!(thread_row(&w, &named.home).model.as_deref(), Some("muse-spark-1.3"));
    let listed = listed_by(&mut w, "muse", &["muse-spark-1.3"]);
    assert!(turned_up(&listed, "muse-spark-1.3"), "{:?}", listed.events);
    assert_eq!(model_row(&w, "muse-spark-1.3").state, ModelState::Up);
    still_named(&mut w, &named);
    // Listed no longer: the row goes, what names it stays.
    let dropped = listed_by(&mut w, "muse", &["muse-ember-1.1"]);
    assert!(w.store.find::<Model>("muse-spark-1.3").unwrap().is_none());
    assert!(events_of(&dropped.events, EventKind::RoleUpdated).is_empty() && events_of(&dropped.events, EventKind::ThreadModelCleared).is_empty(), "{:?}", dropped.events);
    assert_eq!(role_row(&w, &named.role).model.as_deref(), Some("muse-spark-1.3"));
    assert_eq!(thread_row(&w, &named.thread).model.as_deref(), Some("muse-spark-1.3"));

    // The listing harness removed first: nothing lists it, and the sign-in
    // going prunes it and what names it.
    let mut w = World::new();
    w.harness("muse");
    listed_by(&mut w, "muse", &["muse-spark-1.3"]);
    legacy_sign_in(&mut w, "Muse", "muse", &["muse-spark-1.3"]);
    let home: ThreadId = made(&thread_on(&mut w, "muse-spark-1.3", "muse").expect("Muse Code on its sign-in"));
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "muse".into() }));
    assert_eq!(model_row(&w, "muse-spark-1.3").accounts, ["Muse"], "a sign-in still serves it");
    w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Muse".into() }));
    assert!(w.store.find::<Model>("muse-spark-1.3").unwrap().is_none());
    assert_eq!(thread_row(&w, &home).model, None);
}

/// Muse Code on its own sign-in at the hub, listing a model: the listing
/// harness removed (the row stays, the sign-in still serves it), then made
/// only available again (`HarnessStatus::Available`), is no harness that
/// lists it: the sign-in removed prunes the model and the thread naming
/// it, as with the harness gone (`listed_by_harness` counts an added
/// harness alone).
#[test]
fn p0_36185_a_model_only_an_available_harness_lists_goes_with_its_last_sign_in() {
    let mut w = World::new();
    w.harness("muse");
    listed_by(&mut w, "muse", &["muse-spark-1.3"]);
    legacy_sign_in(&mut w, "Muse", "muse", &["muse-spark-1.3"]);
    let home: ThreadId = made(&thread_on(&mut w, "muse-spark-1.3", "muse").expect("Muse Code on its sign-in"));
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "muse".into() }));
    let row = model_row(&w, "muse-spark-1.3");
    assert!(row.accounts == ["Muse"] && row.from_harness.as_deref() == Some("muse"), "a sign-in still serves it, so it stays the harness's: {row:?}");
    assert_eq!(thread_row(&w, &home).model.as_deref(), Some("muse-spark-1.3"));
    w.ok(
        w.member(),
        Command::HarnessAdd(HarnessAdd { name: "muse".into(), icon: None, version: "1".into(), from: String::new(), settings: Default::default(), available: true }),
    );
    assert_eq!(w.store.find::<Harness>("muse").unwrap().unwrap().state, HarnessStatus::Available);
    assert_eq!(model_row(&w, "muse-spark-1.3").from_harness.as_deref(), Some("muse"));
    w.ok(w.member(), Command::AccountRemove(OnAccount { account: "Muse".into() }));
    assert!(w.store.find::<Model>("muse-spark-1.3").unwrap().is_none(), "an available harness lists nothing");
    assert_eq!(thread_row(&w, &home).model, None);
}

/// No node lists any of `harness`'s models any more, as the hub says it.
fn none_listed(w: &mut World, harness: &str) -> Applied {
    w.hub(Command::HubHarnessModelsDiscovered(HarnessModelsDiscovered { harness: harness.into(), models: Vec::new(), keep_unlisted: false, none_listed: true })).unwrap()
}

/// No node lists Muse Code's models any more, and pill-router routes one,
/// with no harness on it that runs it or with one: the row is pill-router's
/// own from then on, up as it was, so a turn of Muse Code, still added and
/// maybe still running it, is never held. It goes once pill-router stops
/// routing it, as one pill-router made would, and holds no turn then either.
#[test]
fn a_model_no_node_lists_any_more_is_pill_routers_own_and_holds_no_turn() {
    for carried in [false, true] {
        let mut w = World::new();
        for harness in ["muse", "opencode"] {
            w.harness(harness);
        }
        listed_by(&mut w, "muse", &["muse-spark-1.3", "muse-own-only"]);
        w.ok(w.member(), connect(URL, false));
        if carried {
            w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
        }
        w.hub(looked(vec![http_model("muse-spark-1.3", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
        let row = model_row(&w, "muse-spark-1.3");
        assert!(row.from_harness.as_deref() == Some("muse") && !row.from_pill_router && row.state == ModelState::Up, "carried {carried}: {row:?}");
        let threads: Vec<ThreadId> = (0..3).map(|_| made(&thread_on(&mut w, "muse-spark-1.3", "muse").unwrap())).collect();
        let starts = |w: &mut World, thread: &ThreadId, after: &str| {
            let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
            assert_eq!(wanted.output, Output::Started, "carried {carried}, after {after}");
        };

        let said = none_listed(&mut w, "muse");
        assert_eq!(events_of(&said.events, EventKind::ModelUpdated)[0].detail["from_pill_router"], true);
        assert!(events_of(&said.events, EventKind::ModelStateSet).is_empty(), "{:?}", said.events);
        let row = model_row(&w, "muse-spark-1.3");
        assert!(row.from_pill_router && row.from_harness.is_none() && row.listed_by.is_empty() && row.state == ModelState::Up, "carried {carried}: {row:?}");
        assert!(w.store.find::<Model>("muse-own-only").unwrap().is_none(), "only Muse Code listed it");
        starts(&mut w, &threads[0], "no node lists it");
        assert!(matches!(none_listed(&mut w, "muse").output, Output::Skipped { .. }), "said again, nothing changes");

        // A look that still routes it keeps it; one that does not lets it go.
        w.hub(looked(vec![http_model("muse-spark-1.3", &[PillRouterWire::OpenaiChat], &[]), http_model("glm-5", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
        assert_eq!(model_row(&w, "muse-spark-1.3").state, ModelState::Up);
        starts(&mut w, &threads[1], "the next look");
        w.hub(looked(vec![http_model("glm-5", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
        assert!(w.store.find::<Model>("muse-spark-1.3").unwrap().is_none(), "carried {carried}: no longer routed");
        assert_eq!(thread_row(&w, &threads[2]).model.as_deref(), Some("muse-spark-1.3"), "what names it is left as it is");
        starts(&mut w, &threads[2], "pill-router stopped routing it");
    }
}

/// The same before pill-router has listed any model: the row is kept, up,
/// and is pill-router's own at once. A first look that routes it keeps it,
/// and one that does not lets it go. It may go sooner: any other look at
/// pill-router's rows finds it not routed yet
/// (`a_model_handed_to_pill_router_before_its_first_look_goes_with_a_failed_one`).
#[test]
fn a_model_no_node_lists_any_more_waits_up_for_pill_routers_first_look() {
    for routed in [true, false] {
        let mut w = World::new();
        for harness in ["muse", "opencode"] {
            w.harness(harness);
        }
        listed_by(&mut w, "muse", &["muse-spark-1.3"]);
        w.ok(w.member(), connect(URL, false));
        w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
        assert!(router(&w).unwrap().models.is_empty());
        none_listed(&mut w, "muse");
        let row = model_row(&w, "muse-spark-1.3");
        assert!(row.from_pill_router && row.from_harness.is_none() && row.state == ModelState::Up, "{row:?}");
        let first = if routed { "muse-spark-1.3" } else { "glm-5" };
        w.hub(looked(vec![http_model(first, &[PillRouterWire::OpenaiChat], &[])])).unwrap();
        assert_eq!(w.store.find::<Model>("muse-spark-1.3").unwrap().is_some(), routed);
    }
}

/// A row handed to pill-router before it has listed any model goes with a
/// look that fails, and with a change of what is on pill-router, not only
/// with a first look that does not route it: it is pill-router's, and not
/// routed. Only the row goes: what names it is left as it is, a turn of Muse
/// Code on it still starts, and it is back, up, once pill-router lists it.
#[test]
fn a_model_handed_to_pill_router_before_its_first_look_goes_with_a_failed_one() {
    for failed_look in [true, false] {
        let mut w = World::new();
        for harness in ["muse", "opencode", "pi"] {
            w.harness(harness);
        }
        listed_by(&mut w, "muse", &["muse-spark-1.3"]);
        w.ok(w.member(), connect(URL, false));
        w.ok(w.member(), set_auth("opencode", AuthMode::PillRouter, None));
        let thread: ThreadId = made(&thread_on(&mut w, "muse-spark-1.3", "muse").unwrap());
        none_listed(&mut w, "muse");
        let row = model_row(&w, "muse-spark-1.3");
        assert!(row.from_pill_router && row.from_harness.is_none() && row.state == ModelState::Up, "{row:?}");

        let gone = if failed_look { w.hub(synced(false, &[])).unwrap() } else { w.ok(w.member(), set_auth("pi", AuthMode::PillRouter, None)) };
        assert!(router(&w).unwrap().models.is_empty(), "failed look {failed_look}: nothing listed yet");
        assert!(w.store.find::<Model>("muse-spark-1.3").unwrap().is_none(), "failed look {failed_look}: not routed");
        assert_eq!(events_of(&gone.events, EventKind::ModelRemoved)[0].detail["from_pill_router"], true);
        assert!(events_of(&gone.events, EventKind::ThreadModelCleared).is_empty(), "{:?}", gone.events);
        assert_eq!(thread_row(&w, &thread).model.as_deref(), Some("muse-spark-1.3"));
        let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert_eq!(wanted.output, Output::Started, "failed look {failed_look}");

        w.hub(looked(vec![http_model("muse-spark-1.3", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
        let row = model_row(&w, "muse-spark-1.3");
        assert!(row.from_pill_router && row.state == ModelState::Up, "failed look {failed_look}: {row:?}");
    }
}

/// The only harness on pill-router removed, with a model it listed that
/// pill-router routes (up for it alone): the model, kept off, stays off, at
/// once and after the next look, and the harness's row in the routing goes.
/// With the harness's own choice of the model on pill-router (`toggled`),
/// that choice going looks at pill-router's rows again in the same command.
/// Before, the routing still put the removed harness on pill-router, which
/// raised the model again: on the next look (case A) or at once (case B).
fn removing_the_only_harness_on_pill_router(toggled: bool) {
    let mut w = World::new();
    w.harness("muse");
    listed_by(&mut w, "muse", &["muse-spark-1.3"]);
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("muse", AuthMode::PillRouter, None));
    w.hub(looked(vec![every_wire("muse-spark-1.3")])).unwrap();
    if toggled {
        w.ok(w.member(), harness_model("muse", "muse-spark-1.3", true));
        assert!(workspace(&w).routing.harness_models["muse"]["pill_router"]["muse-spark-1.3"]);
    }
    let row = model_row(&w, "muse-spark-1.3");
    assert!(row.from_harness.as_deref() == Some("muse") && !row.from_pill_router && row.state == ModelState::Up, "{row:?}");
    assert!(workspace(&w).routing.harnesses.contains_key("muse"));
    let gone = w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "muse".into() }));
    nothing_cleared(&gone, &["muse-spark-1.3"]);
    assert!(!turned_up(&gone, "muse-spark-1.3"), "raised in the same command: {:?}", gone.events);
    let row = model_row(&w, "muse-spark-1.3");
    assert!(row.from_harness.is_none() && row.state == ModelState::Off && row.accounts.is_empty() && !row.member_off, "{row:?}");
    let look = w.hub(looked(vec![every_wire("muse-spark-1.3")])).unwrap();
    assert!(!turned_up(&look, "muse-spark-1.3"), "raised by the next look: {:?}", look.events);
    assert_eq!(model_row(&w, "muse-spark-1.3").state, ModelState::Off);
    let ws = workspace(&w);
    assert!(!ws.routing.harnesses.contains_key("muse"), "{:?}", ws.routing.harnesses);
    assert!(!ws.routing.harness_models.contains_key("muse"), "{:?}", ws.routing.harness_models);
}

#[test]
fn p0_36185_removing_the_only_harness_on_pill_router_leaves_its_model_off() {
    removing_the_only_harness_on_pill_router(false);
}

#[test]
fn p0_36185_removing_the_only_harness_on_pill_router_with_its_own_choice_leaves_its_model_off() {
    removing_the_only_harness_on_pill_router(true);
}

/// pill-router out for a while, answering with no models, and dropping a
/// model from its list for a look before listing it again: a role's model
/// and fallbacks, the workspace's models, dictation's cleanup and every
/// thread naming it are never erased, and a role starts a thread on it at
/// once once it is listed again.
#[test]
fn p0_36185_a_passing_gap_in_pill_routers_list_never_erases_what_names_a_model() {
    let mut w = World::new();
    w.harness("claude-code");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("claude-code", AuthMode::PillRouter, None));
    let both = || looked(vec![claude_routed("claude-opus-5-5"), claude_routed("claude-fable-5-2")]);
    w.hub(both()).unwrap();
    assert!(model_row(&w, "claude-opus-5-5").from_pill_router);
    let named = name_it(&mut w, "claude-opus-5-5", "claude-code", Some(("claude-fable-5-2", "claude-code")));
    set_default_and_assistant(&mut w, ("claude-opus-5-5", "claude-code"), ("claude-fable-5-2", "claude-code"));
    cleanup_on(&mut w, "claude-code", "claude-opus-5-5");
    let names_kept = |w: &World| {
        let role = role_row(w, &named.role);
        assert_eq!(role.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(role.fallbacks, named.fallback.iter().cloned().collect::<Vec<_>>());
        assert_eq!(thread_row(w, &named.thread).model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(thread_row(w, &named.home).model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(default_and_assistant(w), (Some("claude-opus-5-5".into()), Some("claude-fable-5-2".into())));
        assert_eq!(cleanup_of(w), ("claude-code".into(), "claude-opus-5-5".into()));
    };
    for gap in [synced(false, &[]), looked(Vec::new()), looked(vec![claude_routed("claude-fable-5-2")])] {
        let applied = w.hub(gap).unwrap();
        assert!(events_of(&applied.events, EventKind::ThreadModelCleared).is_empty(), "{:?}", applied.events);
        assert!(events_of(&applied.events, EventKind::RoleUpdated).is_empty(), "{:?}", applied.events);
        names_kept(&w);
        w.hub(both()).unwrap();
        kept_up_with_no_account(&w, "claude-opus-5-5");
        names_kept(&w);
        still_named(&mut w, &named);
    }
}

// ------------------------------- one Antigravity account: pill-router's own

/// The account leased from the grant broker the hub is told of.
const LEASED_ANTIGRAVITY: &str = "pill-router-antigravity";

/// A look at pill-router answering as it should, saying it leases
/// Antigravity's account (`antigravity_broker`), routing `models`.
fn broker_look(models: Vec<PillRouterModel>) -> Command {
    Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None, status: PillRouterStatus { ok: true, antigravity_broker: true, capabilities_endpoint: true, ..Default::default() }, models })
}

fn leased_accounts(w: &World) -> Vec<String> {
    w.store.all::<Account>().unwrap().into_iter().filter(|a| a.leased).map(|a| a.name).collect()
}

/// `name` is pill-router's own now: no account serves it, it is up, and
/// it is pill-router's (`from_pill_router`).
fn handed_to_pill_router(w: &World, name: &str) {
    let row = model_row(w, name);
    assert!(row.accounts.is_empty() && row.from_pill_router && row.state == ModelState::Up, "{row:?}");
}

/// The leased account and the workspace's pill-router are one Antigravity
/// account, never two providers: once pill-router says it leases
/// Antigravity's account, routes a model its broker leases, and Antigravity
/// is put on it, the leased account goes, whichever comes last, and its
/// models stay up as pill-router's own, the broker's view of the gateway
/// listing them. Told of the broker again at a start, none is made beside it.
#[test]
fn pill_router_takes_the_leased_antigravity_accounts_place_in_every_order() {
    use pill_proto::api::PILL_ROUTER_GATEWAY_ANTIGRAVITY;
    // Antigravity put on pill-router before its look.
    let mut w = World::new();
    w.harness("antigravity");
    w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
    assert_eq!(leased_accounts(&w), [LEASED_ANTIGRAVITY]);
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    assert_eq!(leased_accounts(&w), [LEASED_ANTIGRAVITY], "kept until pill-router says it leases Antigravity's account");
    let applied = w.hub(broker_look(vec![model("gemini-4-neon")])).unwrap();
    assert!(leased_accounts(&w).is_empty());
    assert!(events_of(&applied.events, EventKind::AccountRemoved).iter().any(|e| e.row.id == LEASED_ANTIGRAVITY), "{:?}", applied.events);
    handed_to_pill_router(&w, "gemini-4-neon");
    let views = w.store.accounts().unwrap();
    assert!(views.iter().all(|v| v.name != LEASED_ANTIGRAVITY), "no second Antigravity provider");
    let broker = views.iter().find(|v| v.name == PILL_ROUTER_GATEWAY_ANTIGRAVITY).expect("the broker's view");
    assert!(broker.models.contains_key("gemini-4-neon") && broker.harnesses == ["antigravity"]);
    let again = w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    assert!(leased_accounts(&w).is_empty());
    handed_to_pill_router(&w, "gemini-4-neon");

    // Its look before Antigravity is put on it.
    let mut w = World::new();
    w.harness("antigravity");
    w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
    w.ok(w.member(), connect(URL, false));
    w.hub(broker_look(vec![model("gemini-4-neon")])).unwrap();
    assert_eq!(leased_accounts(&w), [LEASED_ANTIGRAVITY], "Antigravity is not on pill-router yet");
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    assert!(leased_accounts(&w).is_empty());
    handed_to_pill_router(&w, "gemini-4-neon");

    // The hub started, told of the broker, after pill-router took
    // Antigravity: none is made.
    let mut w = World::new();
    w.harness("antigravity");
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    w.hub(broker_look(vec![model("gemini-4-neon")])).unwrap();
    let boot = w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
    assert!(matches!(boot.output, Output::Skipped { .. }), "{:?}", boot.output);
    assert!(leased_accounts(&w).is_empty());
    handed_to_pill_router(&w, "gemini-4-neon");

    // pill-router routing no model its broker leases yet: the leased
    // account stays, so its models are never left off meanwhile.
    let mut w = World::new();
    w.harness("antigravity");
    w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    w.hub(broker_look(vec![http_model("glm-5", &[PillRouterWire::OpenaiChat], &[])])).unwrap();
    assert_eq!(leased_accounts(&w), [LEASED_ANTIGRAVITY]);
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Up);
}

/// A model the leased account alone brought takes the efforts pill-router
/// offers once it is pill-router's; one a member gave names to, or turned
/// off, stays the member's: never made pill-router's, its efforts left.
#[test]
fn handed_off_models_take_pill_routers_efforts_and_a_members_own_stay_theirs() {
    let mut w = World::new();
    w.harness("antigravity");
    w.hub(broker_leasing(&["gemini-4-neon", "gemini-4-flash", "gemini-4-argon"])).unwrap();
    let named: ModelUpdate = serde_json::from_value(serde_json::json!({ "model": "gemini-4-flash", "names": { "harnesses": [{ "harness": "antigravity", "name": "flash-agy" }], "providers": [] } })).unwrap();
    w.ok(w.member(), Command::ModelUpdate(named));
    w.ok(w.member(), Command::ModelUpdate(serde_json::from_value(serde_json::json!({ "model": "gemini-4-argon", "accounts": [] })).unwrap()));
    let flash_efforts = model_row(&w, "gemini-4-flash").efforts;
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    let offering = |id: &str, efforts: &[&str]| PillRouterModel { efforts: pill_proto::api::known_efforts(efforts.iter().copied()), ..model(id) };
    let look = |efforts: &[&str]| broker_look(vec![offering("gemini-4-neon", efforts), offering("gemini-4-flash", efforts), offering("gemini-4-argon", efforts)]);
    w.hub(look(&["low", "high"])).unwrap();
    assert!(leased_accounts(&w).is_empty());
    handed_to_pill_router(&w, "gemini-4-neon");
    assert_eq!(model_row(&w, "gemini-4-neon").efforts, ["low", "high"]);
    let flash = model_row(&w, "gemini-4-flash");
    assert!(!flash.from_pill_router && flash.accounts.is_empty() && flash.state == ModelState::Up, "the member's, carried up: {flash:?}");
    assert_eq!(flash.efforts, flash_efforts, "its efforts left as they were");
    let argon = model_row(&w, "gemini-4-argon");
    assert!(!argon.from_pill_router && argon.member_off && argon.state == ModelState::Off, "turned off by the member, it stays so: {argon:?}");
    // pill-router's word on efforts changes: the handed-off row follows it,
    // the member's do not.
    w.hub(look(&["low", "medium", "high"])).unwrap();
    assert_eq!(model_row(&w, "gemini-4-neon").efforts, ["low", "medium", "high"]);
    assert_eq!(model_row(&w, "gemini-4-flash").efforts, flash_efforts);
}

/// Speeds pill-router names go on a model a member gave names to, once the
/// leased account that served it is gone, and follow it; its efforts, whose
/// word is not known, stay as they were though its speeds are pill-router's.
#[test]
fn speeds_from_pill_router_never_open_a_members_efforts_to_it() {
    let mut w = World::new();
    w.harness("antigravity");
    w.hub(broker_leasing(&["gemini-4-flash"])).unwrap();
    model_update(&mut w, serde_json::json!({ "model": "gemini-4-flash", "names": { "harnesses": [{ "harness": "antigravity", "name": "flash-agy" }], "providers": [] } }));
    let before = model_row(&w, "gemini-4-flash");
    assert_eq!((before.efforts_by, before.speeds_by, before.speeds.len()), (None, None, 0));
    w.ok(w.member(), connect(URL, false));
    w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
    let strings = |of: &[&str]| of.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    for (efforts, speeds) in [(&["low", "high"][..], &["standard"][..]), (&["low", "medium", "high"], &["standard", "fast"]), (&["high"], &["standard"])] {
        w.hub(broker_look(vec![PillRouterModel { efforts: strings(efforts), speeds: strings(speeds), ..model("gemini-4-flash") }])).unwrap();
        let row = model_row(&w, "gemini-4-flash");
        assert!(row.accounts.is_empty() && !row.from_pill_router, "{row:?}");
        assert_eq!((row.speeds, row.speeds_by), (strings(speeds), Some(ModelLevelsBy::PillRouter)));
        assert_eq!((row.efforts, row.efforts_by), (before.efforts.clone(), None));
    }
}

/// A look that failed (pill-router restarting, a passing outage) never says
/// it stopped leasing Antigravity's account: the leased account is not made
/// again at a start meanwhile. A look that answered and says it does not
/// lease it, pill-router switched off or disconnected, or Antigravity put
/// back on its own account: the hub told of the broker at its next start
/// makes the leased account again, as before pill-router.
#[test]
fn a_failed_look_keeps_pill_routers_broker_and_the_leased_account_comes_back_without_it() {
    let superseded = || {
        let mut w = World::new();
        w.harness("antigravity");
        w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
        w.ok(w.member(), connect(URL, false));
        w.ok(w.member(), set_auth("antigravity", AuthMode::PillRouter, None));
        w.hub(broker_look(vec![model("gemini-4-neon")])).unwrap();
        assert!(leased_accounts(&w).is_empty());
        w
    };
    let mut w = superseded();
    w.hub(synced(false, &[])).unwrap();
    let status = router(&w).unwrap().status.unwrap();
    assert!(!status.ok && status.antigravity_broker, "kept through a failed look: {status:?}");
    assert!(matches!(w.hub(broker_leasing(&["gemini-4-neon"])).unwrap().output, Output::Skipped { .. }));
    assert!(leased_accounts(&w).is_empty());
    assert_eq!(model_row(&w, "gemini-4-neon").state, ModelState::Up);
    // It answers, and says it leases no account.
    w.hub(looked(vec![model("gemini-4-neon")])).unwrap();
    assert!(!router(&w).unwrap().status.unwrap().antigravity_broker);
    w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
    assert_eq!(leased_accounts(&w), [LEASED_ANTIGRAVITY]);

    let back = |w: &mut World| {
        w.hub(broker_leasing(&["gemini-4-neon"])).unwrap();
        assert_eq!(leased_accounts(w), [LEASED_ANTIGRAVITY]);
        assert_eq!(model_row(w, "gemini-4-neon").accounts, [LEASED_ANTIGRAVITY]);
    };
    let mut w = superseded();
    w.ok(w.member(), update(|u| u.enabled = Some(false)));
    back(&mut w);
    let mut w = superseded();
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    back(&mut w);
    let mut w = superseded();
    w.ok(w.member(), set_auth("antigravity", AuthMode::Account, None));
    back(&mut w);
}
