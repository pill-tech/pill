//! The catalog, a run and a request for access as a thread sees them, and the moves made of kept connections.

use super::*;

/// An integration's own id or name as a query finds it and says it was
/// named, so an answer that lists only its id can say to ask by it.
#[test]
fn every_integration_is_found_and_named_by_its_own_id() {
    let catalog = bundled();
    for entry in catalog.iter() {
        let one = json!({ "id": entry.id, "name": entry.name(), "display_name": entry.manifest.display_name });
        for said in [entry.id.clone(), entry.id.replace('-', " "), entry.name().to_lowercase()] {
            assert!(asked_for(&catalog, entry, &said) && is_named(&one, &said), "{said}");
        }
    }
    let one = json!({ "id": "run-cloud", "name": "Run Cloud" });
    assert!(is_named(&one, "run cloud") && !is_named(&one, "cloud") && !is_named(&one, "run cloud builds") && !is_named(&one, " - "));
}

/// An answer held to the cap: whole where it fits; else one row whole
/// (the one asked for by name, or the first that fits), the rest in
/// short while they fit, and in full where there is room.
#[test]
fn a_catalog_answer_keeps_one_row_whole_and_the_rest_while_they_fit() {
    let rows = |sizes: &[usize]| -> Vec<FitRow> { sizes.iter().enumerate().map(|(n, size)| FitRow { brief: json!({ "id": n }), full: Some(json!({ "id": n, "text": "x".repeat(*size) })) }).collect() };
    let fit = |sizes: &[usize], lead: bool| {
        let said = fit_rows(rows(sizes), lead, |shown| json!({ "rows": shown, "left": sizes.len() - shown.len() }));
        let shown: Vec<(u64, bool)> = said["rows"].as_array().unwrap().iter().map(|row| (row["id"].as_u64().unwrap(), row.get("text").is_some())).collect();
        (shown, json_bytes(&said))
    };
    assert_eq!(fit(&[], false).0, []);
    assert_eq!(fit(&[1_000, 1_000], false).0, [(0, true), (1, true)]);
    // In full where there is room, in short where there is not.
    let (shown, bytes) = fit(&[2_000, 3_000, 1_000], false);
    assert_eq!(shown, [(0, true), (1, false), (2, true)]);
    assert!(bytes <= AGENT_READ_BYTE_CAP);
    // Past the cap by itself: whole where it is the one named or the only
    // one, with the others in short; else one that fits goes first.
    let (shown, bytes) = fit(&[9_000, 3_000], true);
    assert_eq!(shown, [(0, true), (1, false)]);
    assert!(bytes > 9_000 && bytes < 9_000 + INDEX_BESIDE_OVER_CAP + 100);
    assert_eq!(fit(&[9_000], false).0, [(0, true)]);
    assert_eq!(fit(&[9_000, 3_000], false).0, [(1, true), (0, false)]);
    assert_eq!(fit(&[9_000, 8_000], false).0, [(0, true), (1, false)], "none fits: the first");
    // Far more than fit: cut, never over.
    let (shown, bytes) = fit(&[500; 2_000], false);
    assert!(shown[0] == (0, true) && shown.len() > 100 && shown.len() < 2_000 && bytes <= AGENT_READ_BYTE_CAP, "{} rows, {bytes} B", shown.len());
    // An index alone: none in full.
    let index: Vec<FitRow> = (0..2_000).map(|n| FitRow { brief: json!({ "id": n }), full: None }).collect();
    let said = fit_rows(index, false, |shown| json!({ "rows": shown }));
    assert!(json_bytes(&said) <= AGENT_READ_BYTE_CAP && said["rows"].as_array().unwrap().len() > 100);
}

/// The plain listing says it was cut only where it was: never of a
/// single match given whole, over the cap though it is.
#[test]
fn a_listing_is_said_to_be_cut_only_where_something_is_left_out() {
    let full = |id: &str, size: usize| json!({ "id": id, "recommend_when": "x".repeat(size) });
    let cut = |said: &Value| (said.get("truncated").is_some(), said.get("note").is_some());
    let row = |id: &str, size: usize| FitRow { brief: json!({ "id": id }), full: Some(full(id, size)) };
    let fit = |rows: Vec<FitRow>, total: usize| fit_rows(rows, true, |shown| listing(shown, total, "read on"));

    let alone = fit(vec![row("a", 9_000)], 1);
    assert_eq!(alone, json!({ "integrations": [full("a", 9_000)], "total": 1 }), "whole, and nothing left out");
    assert_eq!(cut(&fit(vec![row("a", 10), row("b", 10)], 2)), (false, false));
    assert_eq!(cut(&fit(vec![row("a", 9_000), row("b", 10)], 2)), (true, true), "one in short");
    assert_eq!(cut(&fit(vec![row("a", 10)], 2)), (true, true), "one not listed");
    assert_eq!(cut(&listing(&[], 0, "read on")), (false, false));
}

/// The machines a thread's catalog answer tells of: those that run one
/// of what was found, in a bounded part of the answer.
#[test]
fn a_catalog_answer_tells_of_the_machines_that_run_what_was_found() {
    let catalog = bundled();
    let of = |ids: &[&str]| -> Vec<Entry> { ids.iter().map(|id| catalog.get(id).unwrap().clone()).collect() };
    let machine = |os: &str, online: bool| json!({ "os": os, "online": online, "profiles_v2": true });
    let two: serde_json::Map<String, Value> = [("mac".to_owned(), machine("macOS 27", true)), ("box".to_owned(), machine("Ubuntu 24.04", true))].into_iter().collect();
    let mac_only = catalog.iter().find(|e| e.manifest.runtime.mode != RuntimeMode::RemoteMcp && os_support_of(&e.manifest) == ["macos"]).expect("one runs on Macs alone").id.clone();
    let told = |found: Option<&[Entry]>| machines_for(two.clone(), found);
    assert_eq!(told(Some(&of(&["github"]))).said, two, "it runs on both, each said in full");
    let mac = told(Some(&of(&[&mac_only])));
    assert!(mac.said.len() == 1 && mac.said["mac"] == two["mac"] && mac.note.is_none(), "{mac_only}: {:?}", mac.said);
    assert!(told(Some(&of(&["better-stack"]))).said.is_empty(), "a hosted server runs on none");
    assert!(told(Some(&[])).said.is_empty());
    let index = told(None);
    assert_eq!(index.said["box"], json!({ "os": "Ubuntu 24.04", "online": true }));
    assert!(index.note.is_some_and(|note| note.contains("node_capabilities")));
    // Many: those connected first, bounded, the rest counted.
    let many: serde_json::Map<String, Value> = (0..100).map(|n| (format!("nod_{n:026}"), machine("Ubuntu 24.04", n >= 95))).collect();
    let some = machines_for(many, Some(&of(&["github"])));
    assert!(json_bytes(&json!(some.said)) <= MACHINES_BYTES_MOST && (95..100).all(|n| some.said.contains_key(&format!("nod_{n:026}"))), "{:?}", some.said);
    assert!(some.note.is_some_and(|note| note.starts_with(&format!("{} machines left out", 100 - some.said.len()))));
    // One left out is one machine.
    let fit = some.said.len();
    let one_more: serde_json::Map<String, Value> = (0..=fit).map(|n| (format!("nod_{n:026}"), machine("Ubuntu 24.04", true))).collect();
    let but_one = machines_for(one_more, None);
    assert_eq!(but_one.said.len(), fit);
    assert!(but_one.note.is_some_and(|note| note.starts_with("1 machine left out: ")));
}

/// itm_01MA5VXVKJ0332P5SZC2KDMVZJ: the catalog keeps what a thread may
/// use, then what is connected, then the rest, each by id, before it is
/// cut to [`CATALOG_MOST`]: a connected integration that sorts late is
/// never dropped behind unconnected ones.
#[test]
fn the_catalog_lists_usable_then_connected_then_the_rest_before_it_is_cut() {
    let one = |id: String, connected: bool, usable: bool| {
        let usable = if usable { json!([{ "profile": DEFAULT_PROFILE, "tier": "standard" }]) } else { json!([]) };
        json!({ "id": id, "connected": connected, "usable": usable })
    };
    // In id order, as the catalog gives them: 60 unconnected, with
    // connected ones and usable ones among them and past the cut.
    let mut listed: Vec<Value> = (0..60).map(|n| one(format!("tool-{n:02}"), false, false)).collect();
    for (n, connected, usable) in [(3, true, false), (45, true, true), (12, true, true), (50, true, false), (59, true, true)] {
        listed[n] = one(format!("tool-{n:02}"), connected, usable);
    }
    let kept = prioritize_catalog(listed, None);
    let ids: Vec<&str> = kept.iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(kept.len(), CATALOG_MOST);
    assert_eq!(ids[..5], ["tool-12", "tool-45", "tool-59", "tool-03", "tool-50"], "usable, then connected, each by id: {ids:?}");
    let rest: Vec<String> = (0..60).filter(|n| ![3, 12, 45, 50, 59].contains(n)).map(|n| format!("tool-{n:02}")).take(CATALOG_MOST - 5).collect();
    assert_eq!(ids[5..].iter().map(|id| (*id).to_owned()).collect::<Vec<_>>(), rest, "the unconnected after, by id, cut at {CATALOG_MOST}");
    assert_eq!(kept.iter().map(catalog_rank).collect::<Vec<_>>()[..6], [0, 0, 0, 1, 1, 2]);

    // Fewer than the cut: every one kept, reordered alone.
    let few = prioritize_catalog(vec![one("a".into(), false, false), one("b".into(), true, false), one("c".into(), true, true)], None);
    assert_eq!(few.iter().map(|i| i["id"].as_str().unwrap()).collect::<Vec<_>>(), ["c", "b", "a"]);
    assert!(prioritize_catalog(Vec::new(), None).is_empty());
    // A missing field ranks as neither.
    assert_eq!(catalog_rank(&json!({ "id": "x" })), 2);
}

/// A folder is named to its caller as the call names it.
#[test]
fn a_folder_of_input_files_is_said_as_its_caller_named_it() {
    let entry = |from: &str, to: Option<&str>| InputEntry { from: from.into(), to: to.map(str::to_owned), folder: false };
    for (entry, to, said) in [
        (entry("dist", Some("dist")), Some("dist"), "dist"),
        (entry("dist", Some("dist")), Some("dist/a/b"), "dist/a/b"),
        (entry("/w/app/out", Some("site")), Some("site/a"), "/w/app/out/a"),
        (entry("out", None), None, "out"),
        (entry("out", None), Some("a/b"), "out/a/b"),
    ] {
        assert_eq!(input_folder_said(&entry, to), said);
    }
}

#[test]
fn every_integration_is_proxied_by_default_whatever_its_manifest_says() {
    // `#26009`: on by default, every kind; only the owner's
    // `proxy_allowed: false` on its connection turns it off.
    let catalog = bundled();
    let mut kept = catalog.get("digitalocean").unwrap().clone();
    for said in [Value::Null, json!(true), json!(false), json!("true")] {
        kept.raw.edit(|raw| raw["runtime"]["proxy_allowed"] = said.clone());
        assert!(kept.proxy_allowed(), "{said}");
    }
    assert!(catalog.iter().all(Entry::proxy_allowed), "every built-in, a machine's own included");
    let conn = |proxy: Option<bool>| -> IntegrationConnectionRow { serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "x", "proxy_allowed": proxy, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap() };
    for id in ["heroku", "docker", "dia", "github", "xero", "flighty", "appdrop"] {
        let Some(entry) = catalog.get(id) else { continue };
        assert!(entry.proxy_allowed_for(None) && entry.proxy_allowed_for(Some(&conn(None))) && entry.proxy_allowed_for(Some(&conn(Some(true)))), "{id}: on");
        assert!(!entry.proxy_allowed_for(Some(&conn(Some(false)))), "{id}: the owner's off");
        assert!(reach_allowed(entry, None) && reach_allowed(entry, Some(&conn(None))), "{id}: reached by default");
        assert_eq!(reach_allowed(entry, Some(&conn(Some(false)))), entry.manifest.runtime.mode == RuntimeMode::RemoteMcp, "{id}: the owner's off, a hosted server aside");
    }
}

/// Review 2 m-1: an owner's no stands until the switch itself moves; a
/// write to the connection's machine or way never lapses it.
#[test]
fn a_no_lapses_only_when_the_switch_moves() {
    use pill_record::RecordStore;
    let dir = std::env::temp_dir().join(format!("pill-reach-no-{}-{}", std::process::id(), crate::now_ms()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut store = SqliteStore::open(&path).unwrap();
    let owner = store.init("A workspace", "Its owner", 1_000).unwrap();
    let as_owner = |id: &str, command: Command| pill_proto::Envelope::new(id.to_owned(), Actor::Member { member: owner.clone() }, command);
    let connect = pill_proto::IntegrationConnect { integration_id: "docker".into(), tier: pill_proto::IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() };
    let made = store.apply(&as_owner("c", Command::IntegrationConnect(connect)), 2_000).unwrap();
    let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
    let id: pill_proto::IntegrationConnectionId = row.id.parse().unwrap();
    let update = |proxy: Option<bool>, way: Option<&str>| Command::IntegrationUpdate(pill_proto::IntegrationUpdate { label: None, connection: id.clone(), default_node: None, way: way.map(str::to_owned), vault: None, enabled: None, proxy_allowed: proxy, clear: Vec::new(), reset_unchecked: Vec::new() });
    store.apply(&as_owner("off", update(Some(false), None)), 3_000).unwrap();
    assert_eq!(proxy_changed_at(&store, &id).unwrap(), 3_000);
    // A write that is not the switch: the switch's last move stands.
    store.apply(&as_owner("way", update(None, Some("local"))), 9_000).unwrap();
    assert_eq!(store.find::<IntegrationConnectionRow>(id.as_str()).unwrap().unwrap().updated_at, 9_000, "the row did move");
    assert_eq!(proxy_changed_at(&store, &id).unwrap(), 3_000, "an unrelated write never lapses a no");
    // The switch itself: a no before it lapses.
    store.apply(&as_owner("on", update(Some(true), None)), 10_000).unwrap();
    store.apply(&as_owner("off-again", update(Some(false), None)), 11_000).unwrap();
    assert_eq!(proxy_changed_at(&store, &id).unwrap(), 11_000);
    assert!(store.events_of(&pill_proto::RowRef::new(pill_proto::RowKind::IntegrationConnection, id.to_string()), pill_proto::EventKind::IntegrationUpdated).unwrap().len() >= 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_move_to_on_by_default_names_what_it_turns_on_and_tells_it_once() {
    let catalog = bundled();
    let conn = |n: u8, integration: &str, proxy: Option<bool>, enabled: bool| -> IntegrationConnectionRow {
        serde_json::from_value(json!({ "id": format!("icn_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}"), "integration_id": integration, "proxy_allowed": proxy, "enabled": enabled, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
    };
    let rows = vec![
        conn(1, "github", None, true),         // opted in by its manifest: reachable before
        conn(2, "heroku", None, true),         // a CLI not opted in: opened now
        conn(3, "docker", Some(false), true),  // its owner's off: kept off
        conn(4, "aws", Some(true), true),      // its owner's on: so already
        conn(5, "dia", None, true),            // a machine's own MCP server: opened now
        conn(6, "better-stack", None, true),   // hosted: the hub called it from anywhere already
        conn(7, "digitalocean", None, false),  // disabled: nothing changes for it
    ];
    let turned = proxy_default_turned_on(&catalog, &rows);
    let ids: Vec<&str> = turned.iter().map(|(_, id)| id.as_str()).collect();
    assert_eq!(ids.len(), 2, "{turned:?}");
    assert!(ids.contains(&rows[1].id.as_str()) && ids.contains(&rows[4].id.as_str()), "{turned:?}");
    let names: Vec<String> = turned.iter().map(|(name, _)| name.clone()).collect();
    assert!(names.contains(&display_name(catalog.get("heroku").unwrap())) && names.contains(&display_name(catalog.get("dia").unwrap())), "{names:?}");
    assert!(proxy_default_turned_on(&catalog, &[rows[0].clone(), rows[2].clone(), rows[3].clone(), rows[5].clone(), rows[6].clone()]).is_empty(), "nothing opened: no notice");
    let text = proxy_default_notice(&names);
    assert!(text.contains("other machines and cloud sandboxes") && text.contains("Settings → Integrations") && names.iter().all(|n| text.contains(n.as_str())), "{text}");
    assert!(text.contains("never copies your sign-in files or saved secrets") && text.contains("project access grant"), "accurate, not overbroad: {text}");
    assert!(!text.contains("icn_") && !text.contains("#26009") && !text.contains("never leaves"), "plain words, no ids: {text}");
}

#[test]
fn a_profile_the_thread_may_not_use_is_never_named_to_it() {
    let (work, orbix) = (profile(1, "Work"), profile(2, "Orbix"));
    // Only Work is this thread's.
    let usable = vec![(Some(work.clone()), access())];
    assert_eq!(pick(&usable, None, "aws").unwrap().0.as_ref().unwrap().slug, "work");
    let missing = pick(&usable, Some("nope"), "aws").unwrap_err();
    let hidden = pick(&usable, Some("Orbix"), "aws").unwrap_err();
    assert_eq!(missing.replace("\"nope\"", "X"), hidden.replace("\"Orbix\"", "X"), "one message for not there and not yours");
    let none: Vec<(Option<IntegrationProfileRow>, EffectiveIntegrationAccess)> = Vec::new();
    assert!(!pick(&none, None, "aws").unwrap_err().contains("orbix"));
    let both = vec![(Some(work), access()), (Some(orbix), access())];
    assert!(pick(&both, None, "aws").unwrap_err().contains("work, orbix"), "several of its own are listed");
}

/// A profile a thread is given whose sign-in expired (`gh`'s 401 on the
/// machine that keeps it) is said as such by a run, the catalog and a
/// suggestion, never as a use to ask the owner for; to a thread not given
/// it, exactly as before, nothing of it named.
#[test]
fn a_given_profile_signed_out_is_said_as_such_and_an_ungiven_one_never_named() {
    use pill_proto::{Envelope, IntegrationProfileChecked, Output};
    use pill_record::RecordStore;
    let mut store = SqliteStore::in_memory().unwrap();
    let now = 1_900_000_000_000;
    let owner = Actor::Member { member: store.init("A workspace", "The owner", now).unwrap() };
    let mut n = 0;
    let mut send = |store: &mut SqliteStore, actor: &Actor, command: Command| -> String {
        n += 1;
        match store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), now).unwrap_or_else(|err| panic!("c{n}: {err}")).output {
            Output::Created { row } => row.id,
            _ => String::new(),
        }
    };
    let named = |name: &str, args: Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
    let mac: NodeId = send(&mut store, &owner, named("node.pair", json!({ "name": "the MacBook", "public_key": format!("sha256:{}", "1a".repeat(32)) }))).parse().unwrap();
    let project = send(&mut store, &owner, named("project.create", json!({ "name": "Ops" })));
    let given: ThreadId = send(&mut store, &owner, named("thread.create", json!({ "title": "Gate review", "project": project, "target": format!("node:{mac}") }))).parse().unwrap();
    let outsider: ThreadId = send(&mut store, &owner, named("thread.create", json!({ "title": "Morning things", "target": format!("node:{mac}") }))).parse().unwrap();
    send(&mut store, &owner, named("integration.connect", json!({ "integration_id": "github", "default_node": mac })));
    let mut added = |store: &mut SqliteStore, name: &str, slug: &str| send(store, &owner, named("integration.profile_add", json!({ "integration_id": "github", "name": name, "slug": slug, "account_label": slug, "node": mac, "capability_tier": "admin" })));
    let personal = added(&mut store, "Personal", "personal");
    let work = added(&mut store, "Work", "work");
    send(&mut store, &owner, named("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": "github", "profiles": [{ "profile": personal, "max_capability_tier": "standard" }] })));
    let checked = |profile: &str, state: ProfileAuthState, reason: Option<&str>| Command::HubIntegrationProfileChecked(IntegrationProfileChecked::found(profile.parse().unwrap(), state, reason.map(str::to_owned)));
    // Another profile, given to neither, keeps the connection connected.
    send(&mut store, &Actor::Hub, checked(&work, ProfileAuthState::Ok, None));
    send(&mut store, &Actor::Hub, checked(&personal, ProfileAuthState::Ok, None));

    let on_mac = EffectiveRuntime::Node { node: mac.clone() };
    let github = bundled().get("github").unwrap().clone();
    let run = |store: &SqliteStore, thread: &ThreadId, named: Option<&str>| run_as(store, thread, "github", named, &github, false, now).unwrap().map(|run| run.profile.unwrap().slug);
    let told = |store: &SqliteStore, thread: &ThreadId| {
        let (connections, profiles) = (store.all::<IntegrationConnectionRow>().unwrap(), store.all::<IntegrationProfileRow>().unwrap());
        described(store, &github, thread, Some(&on_mac), &connections, &profiles, None, now).unwrap()
    };
    assert_eq!(run(&store, &given, None), Ok("personal".to_owned()));
    assert!(told(&store, &given).get("unavailable").is_none(), "signed in: as before");
    let outsider_before = (run(&store, &outsider, None), run(&store, &outsider, Some("personal")), told(&store, &outsider));

    // The machine's `gh` answers 401: the hub keeps it expired.
    send(&mut store, &Actor::Hub, checked(&personal, ProfileAuthState::Expired, Some("HTTP 401: Bad credentials\n(https://api.github.com/user)")));

    for named in [None, Some("personal"), Some("PERSONAL"), Some(personal.as_str())] {
        let why = run(&store, &given, named).unwrap_err();
        for part in ["github is given to this thread but cannot run now", "profile `personal`: its sign-in expired", "the MacBook", mac.as_str(), "HTTP 401: Bad credentials", "signs it in again in Settings, Integrations", "no access request needed"] {
            assert!(why.contains(part), "{named:?}: {part:?} in {why}");
        }
        assert!(!why.contains("integration_request_access") && !why.contains('\n') && !why.contains("work"), "{named:?}: {why}");
    }
    let one = told(&store, &given);
    assert_eq!((&one["connected"], &one["usable"]), (&json!(true), &json!([])), "`usable` stays what runs: {one}");
    let listed = &one["unavailable"][0];
    assert_eq!((&listed["profile"], &listed["name"], &listed["tier"], &listed["auth_state"]), (&json!("personal"), &json!("Personal"), &json!("standard"), &json!("expired")), "{one}");
    assert_eq!((&listed["node_id"], &listed["node"]), (&json!(mac), &json!("the MacBook")), "{one}");
    assert!(listed["reason"].as_str().unwrap().contains("401"), "{one}");
    assert_eq!(suggest_next(&github, &one, true, false), UNAVAILABLE_NEXT);

    // One it names that it is not given, and one not there: the same words.
    let (hidden, missing) = (run(&store, &given, Some("work")).unwrap_err(), run(&store, &given, Some("nope")).unwrap_err());
    assert_eq!(hidden, "github has no profile \"work\" this thread may use (not found, or not given to its place): `integration_catalog` lists those it may");
    assert_eq!(hidden.replace("\"work\"", "X"), missing.replace("\"nope\"", "X"));

    // Not given it: nothing at all moved.
    assert_eq!((run(&store, &outsider, None), run(&store, &outsider, Some("personal")), told(&store, &outsider)), outsider_before);
    assert_eq!(outsider_before.0.unwrap_err(), "this thread may not use github here: ask the owner (`integration_request_access`)");
    assert_eq!(suggest_next(&github, &outsider_before.2, true, false), "ask for it: `integration_request_access`");
    // Nor where the thread runs is not known: nothing, either way.
    let nowhere = granted(&store, &given, "github", &store.all::<IntegrationProfileRow>().unwrap(), None, now).unwrap();
    assert!(nowhere.usable.is_empty() && nowhere.unavailable.is_empty());
}

/// A thread on the machine that keeps it may ask for one it is given
/// nothing of; one it is given that cannot run now is never sent to ask, on
/// its machine or anywhere.
#[test]
fn a_suggestion_on_the_host_asks_only_for_what_the_thread_is_not_given() {
    let github = bundled().get("github").unwrap().clone();
    let bare = json!({ "connected": true, "usable": [], "remote_ok": false });
    assert_eq!(suggest_next(&github, &bare, true, false), "ask for it: `integration_request_access`");
    assert_eq!(suggest_next(&github, &bare, false, false), "it runs only on the machine that keeps it: a thread there may use it");
    let mut given = bare.clone();
    given["unavailable"] = json!([{ "profile": "personal", "auth_state": "expired" }]);
    for on_host in [true, false] {
        assert_eq!(suggest_next(&github, &given, on_host, false), UNAVAILABLE_NEXT, "on its host: {on_host}");
    }
    assert!(!UNAVAILABLE_NEXT.contains("integration_request_access"));
    let usable = json!({ "connected": true, "usable": [{ "profile": "personal", "tier": "standard" }], "remote_ok": true });
    assert_eq!(suggest_next(&github, &usable, true, false), "use it: `integration_exec`");
}

/// A locked vault is said as one, with the owner's unlock and no sign-in
/// state; one the thread could not reach from where it runs says why, and
/// promises no "try again".
#[test]
fn a_locked_vault_and_an_unreachable_use_are_said_as_such() {
    let store = SqliteStore::in_memory().unwrap();
    let node: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let access = EffectiveIntegrationAccess { node_id: Some(node.clone()), ..access() };
    let locked: Unavailable = (None, access.clone(), IntegrationUnavailableReason::VaultLocked);
    let said = unavailable_said(&store, "ffmpeg", &[(&locked, None)]);
    for part in ["ffmpeg is given to this thread but cannot run now", "profile `default`: its vault is locked", node.as_str(), "the owner unlocks it in Inbox", "no access request needed", "try again once the owner has fixed it"] {
        assert!(said.contains(part), "{part:?} in {said}");
    }
    assert!(!said.contains("integration_request_access") && !said.contains("expired"), "{said}");
    let listed = unavailable_json(&store, &locked, CapabilityTier::Standard);
    assert_eq!(listed, json!({ "profile": "default", "tier": "standard", "vault_locked": true, "node_id": node, "fix": "the owner unlocks it in Inbox" }));
    // On a hub that unlocks none in Inbox, neither says where; what else is
    // wrong, and its fix, stays.
    assert!(pill_proto::integrations::UNLOCKED_IN_INBOX.ends_with("unlocks it in Inbox"), "the record's own words");
    let unsaid = vault_lease::without_unlock_said(&said);
    assert!(!unsaid.contains("Inbox") && !unsaid.contains("unlocks") && unsaid.contains(&format!("its vault is locked on {node}. This thread already has access")), "{unsaid}");
    let signed_out = json!({ "profile": "work", "auth_state": "expired", "fix": "the owner signs it in again in Settings, Integrations" });
    let mut row = json!({ "id": "ffmpeg", "unavailable": [listed, signed_out] });
    vault_lease::leave_out_unlock(row.as_object_mut().unwrap());
    assert_eq!(row["unavailable"], json!([{ "profile": "default", "tier": "standard", "vault_locked": true, "node_id": node }, signed_out]));
    // Unreachable from here even once fixed: why, and no "try again", for
    // it or any said beside it.
    let far = "FFmpeg runs only on the machine that keeps it (its owner turned off Other machines and sandboxes): a thread on that machine may use it";
    let expired: Unavailable = (None, access, IntegrationUnavailableReason::AuthNotOk { state: ProfileAuthState::Expired, reason: None });
    let said = unavailable_said(&store, "ffmpeg", &[(&expired, None), (&locked, Some(far))]);
    assert!(said.contains("its sign-in expired") && said.contains(&format!("even once fixed, from where this thread runs: {far}")), "{said}");
    assert!(said.contains("no access request needed") && !said.contains("try again"), "{said}");
    // It reads as well where the unlock before it is left out.
    let unsaid = vault_lease::without_unlock_said(&said);
    assert!(unsaid.contains(&format!("its vault is locked on {node}; even once fixed, from where this thread runs: {far}")), "{unsaid}");
}

/// A subscription that ended is never brought back by the owner's fix: its
/// thread is told to subscribe again where the fix is all it waits on, and
/// promised nothing where it could not be reached from here even then.
#[test]
fn a_subscription_that_ended_with_an_outage_says_to_subscribe_again() {
    let store = SqliteStore::in_memory().unwrap();
    let expired: Unavailable = (Some(profile(1, "Work")), access(), IntegrationUnavailableReason::AuthNotOk { state: ProfileAuthState::Expired, reason: None });
    let said = subscribe_again_said(unavailable_said(&store, "github", &[(&expired, None)]));
    assert!(said.ends_with("This thread already has access (no access request needed): subscribe again once the owner has fixed it, if you still wait on it") && !said.contains("try again"), "{said}");
    let unreachable = unavailable_said(&store, "github", &[(&expired, Some("it runs only on the machine that keeps it"))]);
    assert_eq!(subscribe_again_said(unreachable.clone()), unreachable);
}

/// A permission macOS has not asked for is said as one, with the press that
/// has it ask: never a test, which asks nothing. Any other profile not
/// checked yet is sent to one.
#[test]
fn a_permission_macos_has_not_asked_for_is_never_sent_to_a_test() {
    let store = SqliteStore::in_memory().unwrap();
    let unchecked = |reason: Option<String>| -> Unavailable { (Some(profile(1, "Work")), access(), IntegrationUnavailableReason::AuthNotOk { state: ProfileAuthState::Unchecked, reason }) };
    let not_asked = unchecked(Some(format!("Pill Node {} access to your calendars yet", pill_proto::integrations_exec::LOCAL_PERMISSION_NOT_ASKED)));
    let said = unavailable_said(&store, "apple-calendar", &[(&not_asked, None)]);
    let fix = unavailable_json(&store, &not_asked, CapabilityTier::Standard)["fix"].as_str().unwrap().to_owned();
    for said in [&said, &fix] {
        assert!(said.contains("the owner chooses Allow access in its setup in Settings, Integrations, then Allow on that Mac's screen") && !said.contains("Test connection"), "{said}");
    }
    assert!(said.contains("it needs a permission macOS has not asked for yet") && said.contains("access to your calendars yet"), "{said}");
    for reason in [None, Some("no check has run".to_owned())] {
        let said = unavailable_said(&store, "github", &[(&unchecked(reason), None)]);
        assert!(said.contains("its sign-in is not checked yet") && said.contains("the owner runs Test connection in Settings, Integrations"), "{said}");
    }
}

/// A run, the catalog and a subscription of a use whose vault is locked say
/// it is unlocked in Inbox only on a hub that unlocks it there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn where_a_locked_vault_is_unlocked_is_said_only_where_it_is() {
    for (name, features, unlocks) in [("locked-offered", None, true), ("locked-not-offered", Some("all,-vault_lease"), false)] {
        let w = UnreadHub::told(name, &["github"], std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000)), features).await;
        assert_eq!(w.hub.way.offers_feature(vault_lease::FEATURE), unlocks, "{name}: the premise");
        let work = w.profile("github").await;
        // Another signed in keeps the connection connected.
        let other = w.owner("other", "integration.profile_add", json!({ "integration_id": "github", "name": "Other", "slug": "other", "capability_tier": "standard" })).await;
        w.finds("other-ok", &other, ProfileAuthState::Ok, None).await;
        w.finds("work-locked", &work, ProfileAuthState::Locked, None).await;
        for (tool, args) in [
            (EXEC_TOOL, json!({ "integration": "github", "profile": "work", "args": ["pr", "list"] })),
            (subscriptions::SUBSCRIBE_TOOL, json!({ "integration": "github", "profile": "work", "trigger": "prs.opened" })),
        ] {
            let why = call(&w.hub.way, &w.thread, tool, &args).await.1.expect("refused");
            assert!(why.contains("its vault is locked") && why.contains("no access request needed"), "{name}, {tool}: {why}");
            assert_eq!(why.contains("; the owner unlocks it in Inbox"), unlocks, "{name}, {tool}: {why}");
            assert_eq!(why.contains("Inbox"), unlocks, "{name}, {tool}: {why}");
        }
        let (said, why) = call(&w.hub.way, &w.thread, CATALOG_TOOL, &json!({ "query": "github" })).await;
        assert_eq!(why, None, "{name}");
        let said: Value = serde_json::from_str(&said).unwrap();
        let listed = said["integrations"].as_array().unwrap().iter().find(|one| one["id"] == "github").unwrap();
        let locked = &listed["unavailable"][0];
        assert_eq!((&locked["profile"], &locked["auth_state"]), (&json!("work"), &json!("locked")), "{name}: {listed}");
        assert_eq!(locked.get("fix"), unlocks.then(|| json!("the owner unlocks it in Inbox")).as_ref(), "{name}: {listed}");
        w.end().await;
    }
}

#[test]
fn a_checks_reason_is_said_on_one_line_and_cut() {
    assert_eq!(reason_said("  HTTP 401:\n\tBad   credentials \u{7}"), Some("HTTP 401: Bad credentials".into()));
    assert_eq!(reason_said(" \n "), None);
    let long = reason_said(&"x".repeat(UNAVAILABLE_REASON_MOST + 50)).unwrap();
    assert_eq!(long.chars().count(), UNAVAILABLE_REASON_MOST + 1);
    assert!(long.ends_with('…'));
}

#[test]
fn an_unknown_runtime_uses_nothing_and_a_host_only_tool_is_asked_for_only_on_its_host() {
    let store = SqliteStore::in_memory().unwrap();
    let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    assert!(usable(&store, &thread, "aws", &[], None, 0).unwrap().is_empty(), "{RUNTIME_UNKNOWN}");
    let docker = bundled().get("docker").unwrap().clone();
    let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
    let names = vec!["Studio".to_owned()];
    let on = |node: &NodeId| EffectiveRuntime::Node { node: node.clone() };
    assert!(reachable_from(&docker, false, std::slice::from_ref(&studio), &names, Some(&on(&studio))).is_ok());
    let elsewhere = reachable_from(&docker, false, std::slice::from_ref(&studio), &names, Some(&on(&laptop))).unwrap_err();
    assert!(elsewhere.contains("Studio") && elsewhere.contains("turned off Other machines and sandboxes"), "{elsewhere}");
    let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
    assert!(reachable_from(&docker, false, &[], &[], Some(&sandbox)).is_err(), "a sandbox, whatever machine is named");
    assert!(reachable_from(&docker, true, &[], &[], Some(&sandbox)).is_ok(), "opted in by the owner: a sandbox may ask");
    assert!(reachable_from(&docker, false, &[], &[], Some(&EffectiveRuntime::Vm { host_node: studio.clone() })).is_err(), "a VM is not its host");
    assert!(reachable_from(&docker, false, &[], &[], None).is_err());
    assert!(reachable_from(&docker, false, &[], &[], Some(&on(&laptop))).is_ok(), "no machine chosen yet: one on a machine may ask");
    // Every machine holding one of a per-machine tool's profiles.
    let conn: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "aws", "default_node_id": studio, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
    let mut on_laptop = profile(3, "Laptop");
    on_laptop.node_id = Some(laptop.clone());
    let mut hosts = vec![studio.clone(), laptop.clone()];
    hosts.sort();
    assert_eq!(hosts_of(std::slice::from_ref(&conn), std::slice::from_ref(&on_laptop), "aws", None), hosts);
    assert_eq!(hosts_of(std::slice::from_ref(&conn), std::slice::from_ref(&on_laptop), "aws", Some(&on_laptop)), vec![laptop]);
}

/// Wave 2C: a connection that is on, whose profiles are none of them
/// signed in, is never told to a thread as connected: one not checked
/// yet says `not_checked`, one signed out `not_ready`, each ranked with
/// the connected and told what it waits for. One kept with no profiles
/// is connected as before, and one profile signed in is enough.
#[test]
fn a_connection_with_no_profile_signed_in_is_not_said_to_be_connected() {
    let github = bundled().get("github").cloned().expect("GitHub is bundled");
    let store = SqliteStore::in_memory().unwrap();
    let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let runtime = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
    let conn: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "github", "enabled": true, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
    let profile = |n: u8, state: &str| -> IntegrationProfileRow {
        serde_json::from_value(json!({ "id": format!("ipf_01ARZ3NDEKTSV4RRFFQ69G5F0{n}"), "integration_id": "github", "name": format!("P{n}"), "slug": format!("p{n}"), "auth_state": state, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
    };
    let told = |profiles: &[IntegrationProfileRow]| described(&store, &github, &thread, Some(&runtime), std::slice::from_ref(&conn), profiles, None, 0).unwrap();

    let unchecked = told(&[profile(1, "unchecked"), profile(2, "expired")]);
    assert_eq!((unchecked["connected"].clone(), unchecked["state"].clone(), unchecked["usable"].clone()), (json!(false), json!("not_checked"), json!([])), "{unchecked}");
    assert_eq!(catalog_rank(&unchecked), 1, "listed with the connected");
    for in_vm in [false, true] {
        let next = next_step(&github, &unchecked, in_vm);
        assert!(next.contains("not checked yet") && next.contains("Test connection in Settings"), "{next}");
        assert_eq!(next.contains(PROFILE_TEST_TOOL), !in_vm, "a thread in an Isolated VM is refused the test: {next}");
    }
    let signed_out = told(&[profile(1, "expired"), profile(2, "missing_binary")]);
    assert_eq!((signed_out["connected"].clone(), signed_out["state"].clone()), (json!(false), json!("not_ready")), "{signed_out}");
    assert!(next_step(&github, &signed_out, false).contains("signed in"), "{}", next_step(&github, &signed_out, false));
    assert_eq!(signed_out["blocked"], json!("signed_out"), "a sign-in that ended is fixed first");
    // Each other hold is worded as itself, never as a sign-in (Review 1 M3).
    for (state, blocked, words) in [("permission_revoked", "permission", "allow it again"), ("missing_binary", "not_installed", "install it again"), ("locked", "locked", "unlock it")] {
        let held = told(&[profile(1, state)]);
        assert_eq!((held["state"].clone(), held["blocked"].clone()), (json!("not_ready"), json!(blocked)), "{held}");
        assert!(next_step(&github, &held, false).contains(words), "{state}: {}", next_step(&github, &held, false));
        assert!(!next_step(&github, &held, false).contains("sign one in"), "{state}");
    }
    assert!(unchecked.get("blocked").is_none(), "not checked yet is its own state");

    for ready in [told(&[]), told(&[profile(1, "unchecked"), profile(2, "ok")]), told(&[profile(1, "unreachable")])] {
        assert_eq!(ready["connected"], json!(true), "{ready}");
        assert!(ready.get("state").is_none(), "{ready}");
    }
    // Paused: not connected, and nothing more said, as before.
    let mut paused = conn.clone();
    paused.enabled = false;
    let off = described(&store, &github, &thread, Some(&runtime), &[paused], &[profile(1, "unchecked")], None, 0).unwrap();
    assert_eq!(off["connected"], json!(false));
    assert!(off.get("state").is_none(), "{off}");
}

/// `#25323` Review 1 P2-3, as `#26009` has it: what a thread is told
/// (`remote_ok`) and what it may ask for hold every `stdio_mcp`
/// server, unconfined or not, to one rule with the bridge: on by
/// default, off only by its owner; a CLI the same.
#[test]
fn an_unconfined_mcp_server_is_said_and_asked_for_from_elsewhere_unless_its_owner_turned_it_off() {
    let perplexity: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/perplexity/pill-plugin.json")).unwrap()).unwrap();
    let conn = |integration: &str, proxy: Option<bool>| -> IntegrationConnectionRow {
        let mut row: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": integration, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
        row.proxy_allowed = proxy;
        // Not connected: what it is told of it is read all the same,
        // and no grant is looked up.
        row.enabled = false;
        row
    };
    let made = |change: &dyn Fn(&mut Value)| -> Entry {
        let mut raw = perplexity.clone();
        raw["runtime"]["proxy_allowed"] = json!(true);
        change(&mut raw);
        checked(raw)
    };
    let store = SqliteStore::in_memory().unwrap();
    let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
    let remote_ok = |entry: &Entry, proxy: Option<bool>| described(&store, entry, &thread, Some(&sandbox), &[conn(&entry.id, proxy)], &[], None, 0).unwrap()["remote_ok"] == json!(true);
    let may_ask = |entry: &Entry, proxy: Option<bool>| reachable_from(entry, reach_allowed(entry, Some(&conn(&entry.id, proxy))), &[], &[], Some(&sandbox)).is_ok();

    let saas = made(&|_| {});
    assert!(remote_ok(&saas, None) && may_ask(&saas, None), "a confined server: as its manifest says");
    assert!(!remote_ok(&saas, Some(false)) && !may_ask(&saas, Some(false)), "the owner opted out");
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
        assert!(entry.proxy_allowed() && !mcp_confined(entry), "{why}: on by default, and it runs unconfined on its host");
        assert!(reach_allowed(entry, None), "{why}: no connection, on by default");
        for proxy in [None, Some(false), Some(true)] {
            let on = proxy != Some(false);
            assert_eq!(remote_ok(entry, proxy), on, "{why} {proxy:?}");
            assert_eq!(may_ask(entry, proxy), on, "{why} {proxy:?}");
            assert_eq!(reach_allowed(entry, Some(&conn(&entry.id, proxy))), mcp_proxy_allowed(entry, &conn(&entry.id, proxy)), "{why}: one rule with the bridge");
        }
        assert!(!plan_mcp_run(entry, None).unwrap().proxied, "{why}: still unconfined on its host");
    }
    // A CLI is read as before, a machine's own (Docker) too.
    for id in ["docker", "digitalocean"] {
        let cli = bundled().get(id).unwrap().clone();
        for proxy in [None, Some(false), Some(true)] {
            let row = conn(&cli.id, proxy);
            assert_eq!(reach_allowed(&cli, Some(&row)), cli.proxy_allowed_for(Some(&row)), "{id} {proxy:?}");
        }
        assert_eq!(reach_allowed(&cli, None), cli.proxy_allowed_for(None), "{id}");
    }
}

#[test]
fn the_owners_proxy_choice_wins_over_the_manifests() {
    // DigitalOcean: an integration its manifest leaves to the owner (#18273).
    let aws = bundled().get("digitalocean").unwrap().clone();
    let conn = |proxy: Option<bool>| -> IntegrationConnectionRow {
        let mut row: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "aws", "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
        row.proxy_allowed = proxy;
        row
    };
    assert!(aws.proxy_allowed_for(Some(&conn(Some(true)))), "the owner's on");
    assert!(aws.proxy_allowed_for(None) && aws.proxy_allowed_for(Some(&conn(None))), "on by default (#26009)");
    let mut opted = aws.clone();
    opted.raw.edit(|raw| raw["runtime"]["proxy_allowed"] = json!(true));
    assert!(!opted.proxy_allowed_for(Some(&conn(Some(false)))), "the owner opted out");
    let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
    let held = EffectiveIntegrationAccess { node_id: Some(studio.clone()), ..access() };
    let elsewhere = EffectiveRuntime::Node { node: laptop };
    assert!(hosting_node(&aws, false, &held, Some(&elsewhere)).is_err());
    assert_eq!(hosting_node(&aws, true, &held, Some(&elsewhere)).unwrap(), studio);
}

/// itm_01MA4GA4HYNECNNGM1250FCF4P: the catalog says an MCP server as
/// `mcp_proxy`'s `bridged` lists it. A hosted one (`remote_mcp`) is
/// the hub's to call: usable from a sandbox, another machine or with no
/// machine named, and always held to `runtime.proxy_max_tier`. A
/// machine's own `stdio_mcp` (Dia) is reached through it by default
/// (`#26009`), off only by its connection's owner; one no machine keeps
/// is no one's. A CLI the same.
#[test]
fn the_catalog_says_an_mcp_server_as_its_bridge_lists_it() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let catalog = bundled();
    let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
    let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
    let (on_studio, on_laptop) = (EffectiveRuntime::Node { node: studio.clone() }, EffectiveRuntime::Node { node: laptop.clone() });
    let vm = EffectiveRuntime::Vm { host_node: studio.clone() };
    let conn = |integration: &str, proxy: Option<bool>| -> IntegrationConnectionRow {
        let mut row: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": integration, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
        row.proxy_allowed = proxy;
        row
    };
    let held = |integration: &str, tier: CapabilityTier, node: Option<&NodeId>| EffectiveIntegrationAccess { integration_id: integration.into(), capability_tier: tier, node_id: node.cloned(), ..access() };
    let tier_of = |entry: &Entry, connection: &IntegrationConnectionRow, access: &EffectiveIntegrationAccess, runtime: Option<&EffectiveRuntime>| {
        described_tier(entry, reach_allowed(entry, Some(connection)), &entry.offered_tiers(), None, access, runtime)
    };

    // Better Stack: hosted, the hub's to call whatever its connection says.
    let better = catalog.get("better-stack").unwrap().clone();
    assert_eq!(better.manifest.runtime.mode, RuntimeMode::RemoteMcp);
    assert!(better.proxy_allowed());
    for proxy in [None, Some(false), Some(true)] {
        let c = conn("better-stack", proxy);
        assert!(reach_allowed(&better, Some(&c)), "{proxy:?}");
        for node in [None, Some(&studio)] {
            for runtime in [&sandbox, &on_laptop, &on_studio, &vm] {
                assert_eq!(tier_of(&better, &c, &held("better-stack", Standard, node), Some(runtime)), Some(Standard), "{proxy:?} {node:?} {runtime:?}");
            }
        }
    }
    assert!(reach_allowed(&better, None), "said so before it is connected too");
    // Asked for from anywhere (`integration_request_access`): held to
    // no machine, even with the manifest's and the owner's word unsaid.
    let names = vec!["Studio".to_owned()];
    for runtime in [Some(&sandbox), Some(&on_laptop), Some(&vm)] {
        assert!(reachable_from(&better, false, std::slice::from_ref(&studio), &names, runtime).is_ok(), "{runtime:?}");
        assert!(reachable_from(&better, reach_allowed(&better, Some(&conn("better-stack", None))), std::slice::from_ref(&studio), &names, runtime).is_ok(), "{runtime:?}");
    }
    assert!(reachable_from(&better, false, &[], &[], Some(&sandbox)).is_ok(), "no machine named");
    let dia_at_studio = |proxy, runtime| reachable_from(catalog.get("dia").unwrap(), reach_allowed(catalog.get("dia").unwrap(), Some(&conn("dia", proxy))), std::slice::from_ref(&studio), &names, runtime);
    assert!(dia_at_studio(None, Some(&sandbox)).is_ok(), "a machine's own `stdio_mcp`: reached through it by default (#26009)");
    assert!(dia_at_studio(Some(false), Some(&sandbox)).unwrap_err().contains("turned off Other machines and sandboxes"), "the owner's off");
    assert!(dia_at_studio(Some(false), Some(&on_studio)).is_ok());
    assert_eq!(tier_of(&better, &conn("better-stack", None), &held("better-stack", Standard, None), None), None, "a runtime not known uses nothing (`usable` lists none)");
    // Held to `runtime.proxy_max_tier` wherever its caller is, the
    // machine named on its connection too: no call to it is that
    // machine's own.
    let mut capped = better.clone();
    capped.manifest.runtime.proxy_max_tier = Some(pill_plugin::integration::CapabilityTier::ReadOnly);
    for runtime in [&sandbox, &on_laptop, &on_studio] {
        assert_eq!(tier_of(&capped, &conn("better-stack", None), &held("better-stack", Admin, Some(&studio)), Some(runtime)), Some(ReadOnly), "{runtime:?}");
    }

    // Dia: a machine's own `stdio_mcp`.
    let dia = catalog.get("dia").unwrap().clone();
    assert!(dia.manifest.runtime.mode == RuntimeMode::StdioMcp && dia.machine_local());
    let kept = held("dia", Standard, Some(&studio));
    // `#26009`: reached through its machine by default; off only by its owner.
    let off = conn("dia", Some(false));
    assert!(!reach_allowed(&dia, Some(&off)));
    for runtime in [&sandbox, &on_laptop, &vm] {
        assert_eq!(tier_of(&dia, &off, &kept, Some(runtime)), None, "{runtime:?}");
    }
    assert_eq!(tier_of(&dia, &off, &kept, Some(&on_studio)), Some(Standard), "its own machine uses it");
    let opted = conn("dia", Some(true));
    for c in [conn("dia", None), opted.clone()] {
        assert!(reach_allowed(&dia, Some(&c)), "{:?}", c.proxy_allowed);
        for runtime in [&sandbox, &on_laptop, &vm, &on_studio] {
            assert_eq!(tier_of(&dia, &c, &kept, Some(runtime)), Some(Standard), "{:?} {runtime:?}", c.proxy_allowed);
        }
    }
    assert!(!plan_mcp_run(&dia, None).unwrap().proxied, "still runs as its machine's own");
    // Its manifest's word decides nothing, either way.
    let mut said = dia.clone();
    said.raw.edit(|raw| raw["runtime"]["proxy_allowed"] = json!(false));
    assert!(reach_allowed(&said, Some(&conn("dia", None))) && reach_allowed(&said, None) && !reach_allowed(&said, Some(&off)));
    // One no machine keeps runs nowhere: not on its caller's own.
    assert_eq!(tier_of(&dia, &opted, &held("dia", Standard, None), Some(&on_studio)), None);

    // Perplexity: a `stdio_mcp` server on any machine, on by default,
    // contained from elsewhere.
    let perplexity = catalog.get("perplexity").unwrap().clone();
    let at_studio = held("perplexity", ReadOnly, Some(&studio));
    assert!(reach_allowed(&perplexity, Some(&conn("perplexity", None))));
    assert_eq!(tier_of(&perplexity, &conn("perplexity", Some(false)), &at_studio, Some(&sandbox)), None);
    assert_eq!(tier_of(&perplexity, &conn("perplexity", None), &at_studio, Some(&sandbox)), Some(ReadOnly));
    assert_eq!(tier_of(&perplexity, &conn("perplexity", Some(false)), &at_studio, Some(&on_studio)), Some(ReadOnly));

    // A CLI: on by default, off by its owner, a machine's own too.
    let docker = catalog.get("docker").unwrap().clone();
    let at_studio = held("docker", Standard, Some(&studio));
    assert!(reach_allowed(&docker, Some(&conn("docker", None))) && !reach_allowed(&docker, Some(&conn("docker", Some(false)))));
    assert_eq!(tier_of(&docker, &conn("docker", Some(false)), &at_studio, Some(&sandbox)), None);
    assert_eq!(tier_of(&docker, &conn("docker", None), &at_studio, Some(&sandbox)), Some(Standard));
    assert_eq!(tier_of(&docker, &conn("docker", None), &held("docker", Standard, None), Some(&on_laptop)), Some(Standard), "no machine named: the caller's own");
    let github = catalog.get("github").unwrap().clone();
    assert!(reach_allowed(&github, None) && reach_allowed(&github, Some(&conn("github", None))), "on by default");
}

/// `integration_exec`'s `stdin` (`itm_01MA5HV4QB0NPHNV49QK9ZZG4N`): none
/// when absent or null; text up to 512 KiB whole; anything else, or
/// more, refused by its kind or size alone, never what it holds.
#[test]
fn a_calls_input_is_text_of_at_most_512_kib_said_by_its_size_alone() {
    assert_eq!(exec_stdin(&json!({})), Ok(None));
    assert_eq!(exec_stdin(&json!({ "stdin": null })), Ok(None));
    assert_eq!(exec_stdin(&json!({ "stdin": "" })), Ok(Some(String::new())));
    let most = "x".repeat(EXEC_STDIN_MOST);
    assert_eq!(exec_stdin(&json!({ "stdin": most.clone() })), Ok(Some(most)));
    let over = "SECRET".repeat(EXEC_STDIN_MOST / 6 + 1);
    let why = exec_stdin(&json!({ "stdin": over.clone() })).unwrap_err();
    assert_eq!(why, format!("`stdin` is {} bytes: at most 512 KiB", over.len()));
    for wrong in [json!(1), json!(["a"]), json!({ "a": 1 }), json!(true)] {
        assert_eq!(exec_stdin(&json!({ "stdin": wrong })).unwrap_err(), "`stdin` is text");
    }
    let schema = specs().into_iter().find(|spec| spec.name == EXEC_TOOL).expect("integration_exec").input;
    assert!(schema.to_string().contains("stdin") && schema.to_string().contains("1 to 1024"), "{schema}");
}

/// Fix Wave L7-A: where a run starts. Only a tool audited for it starts
/// in the thread's own folder, and only on the thread's own machine; a
/// folder that was asked for and cannot be given runs nothing, and one
/// that was not is an empty one, said to be.
#[test]
fn a_run_starts_in_the_threads_folder_only_where_its_manifest_and_machine_allow() {
    use RunFolderRule::{Thread as InThreads, ThreadOrProfile};
    let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let own = || Ok(Some("/work/app".to_owned()));
    let place = |rule, proxied, own, ready: Result<(), &str>, asked: Option<&str>| place_run(RunSite { name: "Bruno", rule, proxied, thread: &thread, own, ready: ready.map_err(str::to_owned) }, asked.map(str::to_owned));
    let threads = |root: Option<&str>, within: Option<&str>| Ok(RunPlace { folder: Some(RunFolder::Thread { thread: thread.clone(), root: root.map(str::to_owned), within: within.map(str::to_owned) }), hint: None });
    for rule in [InThreads, ThreadOrProfile] {
        assert_eq!(place(Some(rule), false, own(), Ok(()), None), threads(Some("/work/app"), None));
        assert_eq!(place(Some(rule), false, own(), Ok(()), Some("api")), threads(Some("/work/app"), Some("api")));
        assert_eq!(place(Some(rule), false, Ok(None), Ok(()), Some("api")), threads(None, Some("api")), "the folder its machine made for it");
        // Not to be had: asked for, nothing runs; else said.
        for (own, ready, says) in [(Err("this thread may write no files"), Ok(()), "may write no files"), (own(), Err("update pill.dev on that machine"), "update pill.dev")] {
            let refused = place(Some(rule), false, own.clone(), ready, Some("api")).unwrap_err();
            assert!(refused.contains("nothing was run") && refused.contains(says), "{refused}");
            let given = place(Some(rule), false, own, ready, None).unwrap();
            assert!(given.folder.is_none() && given.hint.as_ref().is_some_and(|hint| hint.contains("empty folder") && hint.contains(says)), "{given:?}");
        }
        // From elsewhere, never the thread's: it is on another machine.
        assert!(place(Some(rule), true, own(), Ok(()), Some("api")).unwrap_err().contains("runs on another machine"));
    }
    let elsewhere = place(Some(InThreads), true, own(), Ok(()), None).unwrap();
    assert!(elsewhere.folder.is_none() && elsewhere.hint.unwrap().contains("`output_file`"));
    assert_eq!(place(Some(ThreadOrProfile), true, own(), Ok(()), None), Ok(RunPlace { folder: Some(RunFolder::Profile), hint: None }), "kept with its profile");
    let older = place(Some(ThreadOrProfile), true, own(), Err("older"), None).unwrap();
    assert!(older.folder.is_none() && older.hint.is_some(), "an older machine keeps nothing, and that is said");
    // One whose manifest says nothing: as ever, whoever asks.
    for proxied in [false, true] {
        assert_eq!(place(None, proxied, own(), Ok(()), None), Ok(RunPlace::default()));
        assert!(place(None, proxied, own(), Ok(()), Some("api")).unwrap_err().contains("full paths"));
    }
}

/// Fix Wave L7-A: a `folder` that climbs out, or is no text, is refused
/// before anything else is looked at; the schema names it.
#[test]
fn a_folder_to_start_in_is_read_as_text_first() {
    assert_eq!(exec_folder(&json!({})), Ok(None));
    assert_eq!(exec_folder(&json!({ "folder": null })), Ok(None));
    assert_eq!(exec_folder(&json!({ "folder": "api/users" })), Ok(Some("api/users".into())));
    for bad in [json!("../x"), json!("/etc"), json!("~/x"), json!("C:\\x"), json!(""), json!("a\nb"), json!(1), json!(["a"])] {
        assert!(exec_folder(&json!({ "folder": bad.clone() })).is_err(), "{bad}");
    }
    let schema = specs().into_iter().find(|spec| spec.name == EXEC_TOOL).expect("integration_exec").input;
    assert!(schema["properties"]["folder"].is_object(), "{schema}");
}

/// `integration_exec`'s `input_files`, as named: a path that keeps its
/// place in the run's folder, or one and where it goes.
#[test]
fn a_runs_input_files_are_checked_as_they_are_named() {
    let read = |inputs: Value| exec_input_files(&json!({ "input_files": inputs }));
    let entry = |from: &str, to: Option<&str>, folder: bool| InputEntry { from: from.into(), to: to.map(str::to_owned), folder };
    assert_eq!(exec_input_files(&json!({})), Ok(Vec::new()));
    assert_eq!((read(Value::Null), read(json!([]))), (Ok(Vec::new()), Ok(Vec::new())));
    for (named, want) in [
        (json!(".cloudflare/output"), entry(".cloudflare/output", Some(".cloudflare/output"), false)),
        (json!("./site"), entry("site", Some("site"), false)),
        (json!("./build/worker.js"), entry("build/worker.js", Some("build/worker.js"), false)),
        (json!("dist/"), entry("dist", Some("dist"), true)),
        (json!({ "from": "./site" }), entry("site", Some("site"), false)),
        (json!({ "from": "apps/a/.cloudflare/output/", "to": ".cloudflare/output" }), entry("apps/a/.cloudflare/output", Some(".cloudflare/output"), true)),
        (json!({ "from": "/work/a/dist", "to": "./dist/" }), entry("/work/a/dist", Some("dist"), true)),
        (json!({ "from": "C:\\work\\dist", "to": "dist" }), entry("C:\\work\\dist", Some("dist"), false)),
        (json!({ "from": "dist", "to": "." }), entry("dist", None, true)),
        (json!({ "from": ".", "to": "." }), entry(".", None, true)),
        (json!({ "from": "dist", "to": null }), entry("dist", Some("dist"), false)),
    ] {
        assert_eq!(read(json!([named])), Ok(vec![want]), "{named}");
    }
    for bad in [
        json!(" a"), json!("a "), json!("a /b"), json!(""), json!("."), json!("./"), json!(".."), json!("../x"), json!("a/../b"), json!("/etc/passwd"), json!("~"), json!("~/x"), json!("a\\b"), json!("C:x"), json!("a\nb"), json!("a//b"), json!(7), json!(null), json!(["a"]),
        json!({}), json!({ "from": "" }), json!({ "from": "/" , "to": "x" }), json!({ "from": "." }), json!({ "from": "/work/dist" }), json!({ "from": "a", "to": "/x" }), json!({ "from": "a", "to": "../x" }), json!({ "from": "a", "to": "" }), json!({ "from": "a", "to": 7 }),
        json!({ "from": "~/x", "to": "x" }), json!({ "from": "a/../../b", "to": "x" }), json!({ "from": "a\\..\\b", "to": "x" }), json!({ "from": "a\u{0}", "to": "x" }), json!({ "from": " a", "to": "x" }), json!({ "from": "file:///x", "to": "x" }), json!({ "from": 7 }), json!({ "from": "a", "into": "b" }),
    ] {
        let why = read(json!([bad])).expect_err(&bad.to_string());
        assert!(why.starts_with("`input_files`: "), "{bad}: {why}");
    }
    assert!(read(json!("dist")).unwrap_err().contains("is a list"));
    let named = |n: usize| Value::Array((0..n).map(|n| json!(format!("f{n}"))).collect());
    assert_eq!(read(named(64)).map(|entries| entries.len()), Ok(64));
    assert!(read(named(65)).unwrap_err().contains("at most 64"));
}

/// `integration_exec`'s `output_file` (`itm_01MAA7K4ER9VY41THFZS92WX0G`):
/// none when absent or null; a path in the thread's own folder checked
/// before anything runs; with one, standard output up to 64 MiB, or
/// 8 MiB from a machine that gives back none past its answer.
#[test]
fn an_output_file_is_checked_before_anything_runs() {
    assert_eq!(exec_output_file(&json!({})), Ok(None));
    assert_eq!(exec_output_file(&json!({ "output_file": null })), Ok(None));
    assert_eq!(exec_output_file(&json!({ "output_file": "out/logs.zip" })), Ok(Some("out/logs.zip".into())));
    assert_eq!(exec_output_file(&json!({ "output_file": "  ./report.bin " })), Ok(Some("./report.bin".into())));
    assert_eq!(exec_output_file(&json!({ "output_file": "file://out.tar.gz" })), Ok(Some("out.tar.gz".into())));
    assert_eq!(exec_output_file(&json!({ "output_file": "/work/thread/out.bin" })), Ok(Some("/work/thread/out.bin".into())));
    for wrong in [json!(1), json!(["a"]), json!({ "a": 1 }), json!(true)] {
        assert_eq!(exec_output_file(&json!({ "output_file": wrong })).unwrap_err(), "`output_file` is a path, as text");
    }
    for (bad, said) in [
        ("", "name the file"),
        ("   ", "name the file"),
        ("file://", "name the file"),
        ("out\nmore", "control characters"),
        ("out\u{0}", "control characters"),
        ("out\rx", "control characters"),
        ("out/", "never a folder"),
        ("out\\", "never a folder"),
        ("../escape.bin", "`..`"),
        ("a/../../b", "`..`"),
        ("a\\..\\b", "`..`"),
        ("file://../x", "`..`"),
        ("~/x.bin", "never `~`"),
        ("~root/x", "never `~`"),
        ("repo/.git/config", "never written"),
        (".bashrc", "never written"),
    ] {
        let why = exec_output_file(&json!({ "output_file": bad })).unwrap_err();
        assert!(why.contains(said), "{bad:?}: {why}");
    }
    let long = "a".repeat(4_097);
    assert!(exec_output_file(&json!({ "output_file": long })).unwrap_err().contains("4096"));
    // Its caps: inline as ever; to a file, up to 64 MiB, all of it unasked.
    assert_eq!(exec_max_output_bytes(&json!({})), EXEC_OUTPUT_DEFAULT);
    assert_eq!(exec_max_output_bytes(&json!({ "output_kb": 4096 })), EXEC_OUTPUT_ASKED_MOST);
    assert_eq!(exec_output_file_bytes(&json!({}), true), Some(64 * 1024 * 1024));
    assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 16_384 }), true), Some(16 * 1024 * 1024));
    assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 99_999 }), true), Some(EXEC_OUTPUT_FILE_MOST));
    assert_eq!(exec_output_file_bytes(&json!({ "output_kb": u64::MAX }), true), Some(EXEC_OUTPUT_FILE_MOST));
    // A machine from before large ones: as it was, and no more asked.
    assert_eq!(exec_output_file_bytes(&json!({}), false), Some(8 * 1024 * 1024));
    assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 8192 }), false), Some(8 * 1024 * 1024));
    assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 8193 }), false), None);
    for streams in [true, false] {
        assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 0 }), streams), Some(1024));
        assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 16 }), streams), Some(16 * 1024));
    }
    // Cut at one of them: `output_kb` is named only where more is given,
    // up to what the machine that ran it gives.
    assert_eq!(exec_cut_note(EXEC_OUTPUT_DEFAULT, None), "kept up to 64 KB per stream: if the command only reads, run it again narrower, or with `output_kb` (up to 1024)");
    assert_eq!(exec_cut_note(EXEC_OUTPUT_ASKED_MOST, None), "kept up to 1024 KB per stream: if the command only reads, run it again narrower");
    for (streams, most) in [(true, 65_536), (false, 8_192)] {
        assert_eq!(exec_cut_note(16 * 1024, Some(streams)), format!("kept up to 16 KB of stdout and 64 KB of stderr: if the command only reads, run it again narrower, or with `output_kb` (up to {most}) for more stdout"));
        assert_eq!(exec_cut_note(most * 1024, Some(streams)), format!("kept up to {most} KB of stdout and 64 KB of stderr: if the command only reads, run it again narrower"));
        // What it names, that machine is asked for and never refused.
        assert_eq!(exec_output_file_bytes(&json!({ "output_kb": most }), streams), Some(most * 1024));
    }
    let schema = specs().into_iter().find(|spec| spec.name == EXEC_TOOL).expect("integration_exec").input;
    assert!(schema.to_string().contains("output_file") && schema.to_string().contains("65536 with output_file"), "{schema}");
}

/// The bytes a raw run gave back: decoded whole, binary and all; none,
/// not base64, or more than an answer holds or than was asked for fails
/// closed, nothing written. Its SHA-256 is lowercase hex.
#[test]
fn an_output_files_bytes_fail_closed_when_the_machine_gives_none() {
    use base64::Engine as _;
    use pill_proto::integrations_exec::IntegrationRunOutput;
    let bytes: Vec<u8> = vec![0x00, 0xff, 0xfe, b'\n', 0x80];
    let out = IntegrationRunOutput { exit_code: Some(1), stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)), ..IntegrationRunOutput::default() };
    assert_eq!(output_file_bytes(&out, EXEC_OUTPUT_FILE_MOST), Ok(bytes));
    assert!(output_file_bytes(&out, 4).unwrap_err().contains("more than"), "past what was asked");
    let none = IntegrationRunOutput { stdout: "text".into(), ..IntegrationRunOutput::default() };
    assert!(output_file_bytes(&none, EXEC_OUTPUT_FILE_MOST).unwrap_err().contains("no bytes"));
    let garbled = IntegrationRunOutput { stdout_base64: Some("!!not base64!!".into()), ..IntegrationRunOutput::default() };
    assert!(output_file_bytes(&garbled, EXEC_OUTPUT_FILE_MOST).unwrap_err().contains("not base64"));
    let over = IntegrationRunOutput { stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(vec![0u8; EXEC_OUTPUT_FILE_INLINE_MOST + 1])), ..IntegrationRunOutput::default() };
    assert!(output_file_bytes(&over, EXEC_OUTPUT_FILE_MOST).unwrap_err().contains("more than"));
    let most = IntegrationRunOutput { stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(vec![7u8; EXEC_OUTPUT_FILE_INLINE_MOST])), ..IntegrationRunOutput::default() };
    assert_eq!(output_file_bytes(&most, EXEC_OUTPUT_FILE_MOST).map(|raw| raw.len()), Ok(EXEC_OUTPUT_FILE_INLINE_MOST));
    assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

/// `78640` M8: a hub stopped between keeping an updated plugin's new file and
/// telling the record starts with levels its new manifest no longer
/// offers. They are held to it then, never raised, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_cut_short_has_its_levels_held_down_at_the_next_start() {
    use pill_proto::{IntegrationTier, Output};
    const ID: &str = "com.example.weatherdesk";
    let dir = crate::nodes::door_tests::scratch("update-cut-short");
    let clock = std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let actor = Actor::Member { member };
    let template = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-integration/pill-plugin.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&template).unwrap();
    manifest["id"] = json!(ID);
    let offering = |levels: Value| {
        let mut manifest = manifest.clone();
        manifest["runtime"]["capability_tiers"] = levels;
        let text = manifest.to_string();
        let entry = crate::custom_plugins::custom_entry(&text, catalog()).unwrap();
        assert_eq!(entry.raw.text(), text);
        (Catalog::of([entry]), crate::custom_plugins::sha256_of(&text))
    };
    send_wiped(&hub, &actor, "connect", json!({ "name": "integration.connect", "args": { "integration_id": ID, "tier": "custom", "capability_tiers": ["read_only", "standard", "admin"] } })).await;
    for (slug, tier) in [("work", "admin"), ("home", "read_only")] {
        assert!(matches!(send_wiped(&hub, &actor, slug, json!({ "name": "integration.profile_add", "args": { "integration_id": ID, "name": slug, "slug": slug, "capability_tier": tier } })).await, Output::Created { .. }));
    }
    send_wiped(&hub, &actor, "access", json!({ "name": "integration.set_access", "args": { "place": { "kind": "home" }, "integration_id": ID, "all_profiles": true, "max_capability_tier": "admin" } })).await;
    let levels = || async {
        hub.record
            .read(|store| {
                let connection = store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == ID).unwrap();
                let mut profiles: Vec<(String, CapabilityTier)> = store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == ID).map(|p| (p.slug, p.capability_tier)).collect();
                profiles.sort();
                let access = store.all::<pill_proto::IntegrationAccessPolicy>()?.into_iter().find(|a| a.integration_id == ID).map(|a| a.max_capability_tier);
                Ok((connection.tier, connection.capability_tiers, profiles, access))
            })
            .await
            .unwrap()
    };
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (as_it_was, _) = offering(json!(["read_only", "standard", "admin"]));
    assert_eq!(super::sync_catalog(&hub.record, &as_it_was, &hub.keys).await, super::CatalogSync::default(), "one never cut short is left alone");
    let (fewer, sha256) = offering(json!(["read_only", "standard"]));
    let (connections, profiles) = hub.record.read(|store| Ok((store.all::<IntegrationConnectionRow>()?, store.all::<IntegrationProfileRow>()?))).await.unwrap();
    let drift = catalog_drift(&fewer, &connections, &profiles);
    assert_eq!((drift.len(), &drift[0].plugin_sha256, &drift[0].valid_providers, drift[0].clear_default_node), (1, &Some(sha256), &None, false));
    assert!(super::sync_catalog(&hub.record, &fewer, &hub.keys).await.synced);
    let held = (IntegrationTier::Custom, vec![ReadOnly, Standard], vec![("home".to_owned(), ReadOnly), ("work".to_owned(), Standard)], Some(Standard));
    assert_eq!(levels().await, held);
    assert_eq!(super::sync_catalog(&hub.record, &fewer, &hub.keys).await, super::CatalogSync::default(), "once");
    // One that offers more, at a later start, raises nobody.
    clock.advance(1);
    assert!(super::sync_catalog(&hub.record, &as_it_was, &hub.keys).await.synced);
    assert_eq!(levels().await, (held.0, vec![ReadOnly, Standard, Admin], held.2, held.3));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// One of the owner's own plugins is never held to the catalog but by
/// both its row's word and its manifest's; a way in a manifest still names
/// is no drift, and one it dropped is.
#[test]
fn only_a_built_ins_rows_drift_from_the_catalog() {
    let mut catalog = bundled();
    let connection = |integration: &str, tier: &str| -> IntegrationConnectionRow {
        serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": integration, "tier": tier, "enabled": true, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
    };
    assert_eq!(catalog_drift(&catalog, &[connection("linear", "open_source_cli")], &[]).len(), 1);
    assert!(catalog_drift(&catalog, &[connection("linear", "custom"), connection("no-such-integration", "open_source_cli")], &[]).is_empty());

    let emails = catalog.get("emails").unwrap();
    let mut kept = connection("emails", "open_source_cli");
    kept.tier = record_tier(emails);
    kept.capability_tiers = emails.offered_tiers();
    let way = emails.manifest.auth.providers[0].id.clone();
    let profile = |provider: &str| -> IntegrationProfileRow {
        serde_json::from_value(json!({ "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "emails", "name": "P", "slug": "p", "provider": provider, "capability_tier": "read_only", "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
    };
    assert!(catalog_drift(&catalog, std::slice::from_ref(&kept), &[profile(&way)]).is_empty());
    let dropped = catalog_drift(&catalog, std::slice::from_ref(&kept), &[profile("a-way-it-dropped")]);
    assert!(dropped.len() == 1 && dropped[0].valid_providers.as_ref().is_some_and(|ways| ways.contains(&way)), "{dropped:?}");

    catalog.entries.get_mut("linear").unwrap().manifest.tier = pill_plugin::integration::IntegrationTier::Custom;
    assert!(catalog_drift(&catalog, &[connection("linear", "open_source_cli")], &[]).is_empty());
}

/// `#68009`: what a thread is told of a hosted server is what it is
/// given. With no sign-in kept, whatever its row says, it is not
/// connected, lends no profile, and `integration_exec` says to sign it
/// in again; signed in, it is connected and its MCP tools are there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hosted_server_with_no_sign_in_kept_is_told_as_it_is_given() {
    use pill_proto::{Envelope, Output};
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("pill-hub-integrations-hosted-told-{}-{}", std::process::id(), crate::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let send = |id: &str, name: &str, args: Value| {
        let (record, id) = (hub.record.clone(), id.to_owned());
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        let actor = Actor::Member { member: owner.clone() };
        async move {
            match record.apply(Envelope::new(id, actor, command)).await.unwrap().output {
                Output::Created { row } => row.id,
                _ => String::new(),
            }
        }
    };
    let node = send("pair", "node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "1a".repeat(32)) })).await;
    let project = send("project", "project.create", json!({ "name": "Ops" })).await;
    let thread: ThreadId = send("thread", "thread.create", json!({ "title": "Triage", "project": project, "target": format!("node:{node}") })).await.parse().unwrap();
    let exec_said = |integration: &'static str| {
        let (way, thread) = (hub.way.clone(), thread.clone());
        async move { super::exec(&way, &thread, &json!({ "integration": integration, "args": ["issue", "list"] })).await.unwrap_err() }
    };
    let runs_no_program = "is an MCP server, not a program run once per call: use it through its MCP tools";
    assert!(exec_said("linear").await.contains(runs_no_program), "not connected: as before");
    assert!(exec_said("perplexity").await.contains(runs_no_program));

    send("connect", "integration.connect", json!({ "integration_id": "linear" })).await;
    let profile = send("profile", "integration.profile_add", json!({ "integration_id": "linear", "name": "Personal", "slug": "personal" })).await;
    send("access", "integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": "linear", "all_profiles": true, "max_capability_tier": "standard" })).await;
    let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(hub.keys.clone());
    // What it is told, and how many servers it is given.
    let told = || {
        let (way, thread, tokens) = (hub.way.clone(), thread.clone(), tokens.clone());
        async move {
            let mut listed = super::list(&way, &thread, &json!({ "query": "linear" })).await.unwrap();
            let one = listed["integrations"].as_array_mut().unwrap().iter_mut().find(|one| one["id"] == "linear").expect("Linear is listed").take();
            let bridge = crate::mcp_proxy::Bridge { catalog: way.custom_plugins.for_agents(), tokens: Some(tokens), now: way.clock.now(), outward_drafts: false };
            let given = way
                .record
                .read(move |store| {
                    let row = store.find::<Thread>(thread.as_str())?.unwrap();
                    let runtime = crate::access_policy::runtime_of(store, &row)?.expect("a known runtime");
                    crate::mcp_proxy::bridged_for(store, &bridge, &row, &runtime, None, false)
                })
                .await
                .unwrap();
            (one, given.len())
        }
    };

    let (one, given) = told().await;
    let state = hub.record.read({ let id = profile.clone(); move |store| store.find::<IntegrationProfileRow>(&id) }).await.unwrap().unwrap().auth_state;
    assert_eq!(state, pill_proto::ProfileAuthState::Ok, "the premise: its row says signed in");
    assert_eq!(given, 0);
    assert_eq!((&one["connected"], &one["usable"], &one["state"], &one["blocked"]), (&json!(false), &json!([]), &json!("not_ready"), &json!("signed_out")), "{one}");
    assert_eq!(exec_said("linear").await, "Linear is a hosted MCP server (not a CLI program), and its sign-in is not active — reconnect it in Settings → Integrations so its MCP tools appear");

    let key = crate::remote_mcp::token_key("linear", Some(&profile));
    tokens.save(&key, &crate::remote_mcp_key::kept_key("at-synthetic-0123456789", "https://mcp.linear.app/mcp").unwrap(), 1_900_000_000_000).unwrap();
    let (one, given) = told().await;
    assert_eq!(given, 1);
    assert_eq!((&one["connected"], one["usable"].as_array().map(Vec::len)), (&json!(true), Some(1)), "{one}");
    assert!(one.get("state").is_none(), "{one}");
    assert!(exec_said("linear").await.contains(runs_no_program));

    // Lost again between two health checks: told so at once.
    tokens.remove(&key).unwrap();
    let (one, given) = told().await;
    assert_eq!((given, &one["connected"]), (0, &json!(false)), "{one}");

    // Beside one signed in: that one alone is lent, before the start's
    // look and after it, which signs out the other and never that one.
    let work = send("work", "integration.profile_add", json!({ "integration_id": "linear", "name": "Work", "slug": "work" })).await;
    tokens.save(&crate::remote_mcp::token_key("linear", Some(&work)), &crate::remote_mcp_key::kept_key("at-synthetic-9876543210", "https://mcp.linear.app/mcp").unwrap(), 1_900_000_000_000).unwrap();
    let lent = json!([{ "profile": "work", "name": "Work", "tier": "standard" }]);
    for looked in [false, true] {
        if looked {
            let did = super::sync_catalog(&hub.record, &hub.way.custom_plugins.for_agents(), &hub.keys).await;
            assert_eq!(did.expired.iter().map(|id| id.as_str()).collect::<Vec<_>>(), [profile.as_str()]);
        }
        let (one, given) = told().await;
        assert_eq!((given, &one["connected"], &one["usable"]), (1, &json!(true), &lent), "{one}");
        // The other, given too, is listed apart, whatever its row says yet.
        assert_eq!((one["unavailable"].as_array().map(Vec::len), &one["unavailable"][0]["profile"], &one["unavailable"][0]["auth_state"]), (Some(1), &json!("personal"), &json!("expired")), "{one}");
        assert!(exec_said("linear").await.contains(runs_no_program), "one signed in is enough");
    }
    let states = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap();
    let state = |id: &str| states.iter().find(|p| p.id.as_str() == id).unwrap().auth_state;
    assert_eq!((state(&profile), state(&work)), (pill_proto::ProfileAuthState::Expired, pill_proto::ProfileAuthState::Ok));
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two access requests from one thread in the same millisecond get two
/// command ids of their own (a ULID, never the clock alone), each still
/// `integration-request:{thread}:{integration}:…`, with no clock moved
/// on between them (IC-3 follow-up Minor #2).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_requests_in_one_millisecond_get_ids_of_their_own() {
    use crate::Clock;
    use std::sync::Arc;
    let dir = std::env::temp_dir().join(format!("pill-hub-integrations-request-id-{}-{}", std::process::id(), crate::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
    let before = clock.now();
    let first = super::request_command_id(&hub.way, &thread, "aws");
    let second = super::request_command_id(&hub.way, &thread, "aws");
    assert_eq!(clock.now(), before, "the same millisecond throughout");
    assert!(first < second, "two asks are two commands, in the order made: {first} then {second}");
    let prefix = format!("integration-request:{thread}:aws:");
    for id in [&first, &second] {
        assert!(id.starts_with(&prefix), "{id}");
        let made = pill_proto::ItemId::parse(&format!("itm_{}", &id[prefix.len()..])).unwrap_or_else(|err| panic!("a ULID after the prefix: {id}: {err}"));
        assert_eq!(made.made_at(), before, "a ULID of the frozen millisecond, never the clock alone: {id}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// [`integration_gates_or_away`] over a machine leaving, or leaving and
/// coming back, between its reads: refused for what it runs only where it
/// is there both times.
#[test]
fn a_machine_that_leaves_as_its_gates_are_read_is_said_to_be_away() {
    let read = |online: [bool; 2], gates: [bool; 2]| {
        let (on, asked) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
        let next = |at: &std::cell::Cell<usize>| at.replace(at.get() + 1);
        integration_gates_or_away(|| online[next(&on)], || if gates[next(&asked)] { Ok(()) } else { Err("from before".into()) }, || "away".into())
    };
    assert_eq!(read([true, true], [true, true]), Ok(()));
    assert_eq!(read([false, false], [true, true]), Err("away".into()), "never asked what it runs");
    assert_eq!(read([true, false], [false, false]), Err("away".into()), "gone as they were read");
    assert_eq!(read([true, true], [false, true]), Ok(()), "gone and back");
    assert_eq!(read([true, true], [false, false]), Err("from before".into()));
}
