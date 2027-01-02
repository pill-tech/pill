//! The hub and its nodes, an account's models and caps, and routing.
//!
//! The hub never runs a thread: the machine it is on runs threads as a
//! node of its own, switched on and off apart from the hub. Each node has
//! its own skills and MCP servers. An account's supported models are
//! added, renamed and removed in one command, and the member caps a
//! window and chooses how the gateway routes.
//!
//! Run with `cargo test -p pill-record --test accounts upkeep::`.

use crate::common;

use std::collections::BTreeMap;

use common::*;
use pill_proto::command::*;
use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
use pill_proto::*;
use pill_record::RecordStore as _;

fn add(name: &str, kind: PlaceKind, location: Where) -> Command {
    Command::PlaceAdd(PlaceAdd {
        id: None,
        provider: String::new(),
        name: name.into(),
        kind,
        location,
        at_once: 4,
        when_full: WhenFull::Queue,
        keeps_idle: None,
        updates: None, region: None, reach: None,
    })
}

fn place(w: &World, id: &PlaceId) -> Place {
    w.store.find::<Place>(id.as_str()).unwrap().unwrap()
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

#[test]
fn the_hub_runs_no_thread_and_its_machine_is_a_node_of_its_own() {
    let mut w = World::new();
    let hub: PlaceId = made(&w.ok(w.member(), add("Hub", PlaceKind::Hub, Where::Here)));
    assert!(!PlaceKind::Hub.takes_threads());
    let launch = w.project("Spring launch");
    let refused = w.refused(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces { project: launch.clone(), threads: Some(vec![PlaceSwitch { place: hub.clone(), on: true }]), jobs: None, job_box: None }),
    );
    assert!(refused.to_string().contains("the hub"), "{refused}");

    // Switching the node on makes it, here, beside the hub.
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: Some("This Mac".into()) }));
    let node = w.store.all::<Place>().unwrap().into_iter().find(|p| p.kind == PlaceKind::Node && p.location == Where::Here).expect("the hub's machine is a node");
    assert_eq!((node.name.as_str(), node.state), ("This Mac", PlaceState::On));
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: false, name: None }));
    assert_eq!(place(&w, &node.id).state, PlaceState::Off);
    assert_eq!(place(&w, &hub).state, PlaceState::On, "the hub keeps running");

    // A move to another server keeps this machine a node unless told.
    let bad = w.refused(w.member(), Command::WorkspaceMoveHub(HubMoveTo { to: Some("hub.example.com".into()), keep_node: None, ..Default::default() }));
    assert!(matches!(bad, Rejected::Invalid { .. }), "{bad:?}");
    w.ok(w.member(), Command::WorkspaceMoveHub(HubMoveTo { to: Some("https://hub.example.com".into()), keep_node: None, ..Default::default() }));
    let moving = workspace(&w).hub_move.expect("a move is under way");
    assert_eq!((moving.to.as_str(), moving.keep_node), ("https://hub.example.com", true));
    w.ok(w.member(), Command::WorkspaceMoveHub(HubMoveTo { to: None, keep_node: None, ..Default::default() }));
    assert!(workspace(&w).hub_move.is_none());
}

#[test]
fn each_node_has_its_own_skills_and_mcp_servers() {
    let mut w = World::new();
    let hub: PlaceId = made(&w.ok(w.member(), add("Hub", PlaceKind::Hub, Where::Here)));
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let vm: PlaceId = made(&w.ok(w.member(), add("Build box", PlaceKind::Node, Where::Vm)));
    let skill = |name: &str| NodeSkill { name: name.into(), from: String::new(), on: true, projects: Vec::new() };
    w.ok(w.member(), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills: vec![skill("frontend-work"), skill("clean-copy")] }));
    w.ok(
        w.member(),
        Command::NodeSetMcpServers(NodeSetMcpServers { node: None, place: Some(mac.clone()), servers: vec![McpServer { name: "github".into(), target: "gh-mcp".into(), on: true, projects: Vec::new() }] }),
    );
    assert_eq!(place(&w, &mac).skills.len(), 2);
    assert_eq!(place(&w, &mac).mcp_servers.len(), 1);
    assert!(place(&w, &vm).skills.is_empty() && place(&w, &vm).mcp_servers.is_empty(), "another node's are its own");
    // The hub is no node; a name twice is refused.
    assert!(matches!(w.refused(w.member(), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(hub), skills: vec![skill("x")] })), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(w.member(), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(vm), skills: vec![skill("x"), skill("x")] })), Rejected::Invalid { .. }));
}

/// A skill's git address with a user name, token or password in it is
/// refused, in every spelling git takes (any case and encoding, a
/// `<transport>::` in front, ftp(s), SSH with a password,
/// `user:pass@host:path`), and the refusal never repeats the secret,
/// whatever characters it holds: the node would put it on a `git clone`
/// command line and in the clone's `.git/config`, and the record would keep
/// it. SSH addresses with a user name alone and clean ones are taken as they
/// are.
#[test]
fn a_skill_address_with_a_user_name_or_password_is_refused() {
    let mut w = World::new();
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let skill = |name: &str, from: &str| NodeSkill { name: name.into(), from: from.into(), on: true, projects: Vec::new() };
    let set = |skills: Vec<NodeSkill>| Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills });
    let mut refused_with: Vec<(String, String)> = [
        ("https://user:hunter2@git.example/org/kit.git", "hunter2"),
        ("https://ghp_t0ken123@git.example/org/kit.git", "ghp_t0ken123"),
        ("http://user:hunter3@git.example/org/kit.git", "hunter3"),
        ("HTTPS://user:hunter4@git.example/org/kit.git", "hunter4"),
        ("Http://user:hunter5@git.example/org/kit", "hunter5"),
        ("https://us%65r:hun%40ter6@git.example/org/kit.git", "hun%40ter6"),
        ("  https://user:hunter7@git.example/org/kit.git  ", "hunter7"),
        ("https::https://user:hunter8@git.example/org/kit.git", "hunter8"),
        ("http::http://user:hunter9@git.example/org/kit.git", "hunter9"),
        ("HTTPS::https://user:hunter10@git.example/org/kit.git", "hunter10"),
        ("ftp://hunter11@git.example/org/kit.git", "hunter11"),
        ("ftps://user:hunter12@git.example/org/kit.git", "hunter12"),
        ("ssh://user:hunter13@git.example/org/kit.git", "hunter13"),
        ("git+ssh://user:hunter14@git.example/org/kit.git", "hunter14"),
        ("user:hunter15@git.example:org/kit.git", "hunter15"),
        ("https://user:hunter16\\@git.example/org/kit.git", "hunter16"),
        // Slashes curl reads past, more than two or just one.
        ("http:///user:hunter17@git.example/org/kit.git", "hunter17"),
        ("https:///user:hunter18@git.example/org/kit.git", "hunter18"),
        ("HTTPS:///user:hunter19@git.example/org/kit.git", "hunter19"),
        ("ftp:///user:hunter20@git.example/org/kit.git", "hunter20"),
        ("ftps:///user:hunter21@git.example/org/kit.git", "hunter21"),
        ("https::https:///user:hunter22@git.example/org/kit.git", "hunter22"),
        ("https::https:/user:hunter23@git.example/org/kit.git", "hunter23"),
        ("https:/user:hunter24@git.example/org/kit.git", "hunter24"),
        ("user:hunter25@git.example/org/kit.git", "hunter25"),
        ("ssh://user%3Ahunter26@git.example/org/kit.git", "hunter26"),
    ]
    .into_iter()
    .map(|(from, secret)| (from.to_owned(), secret.to_owned()))
    .collect();
    // The characters a password may hold, each one a URL's own.
    for password in ["abc;def", "abc,def", "abc'def", "abc(def)", "abc def", "abc\"def", "abc{def}", "abc\\def"] {
        refused_with.push((format!("https://user:{password}@git.example/org/kit.git"), password.to_owned()));
    }
    for (from, secret) in &refused_with {
        let refused = w.refused(w.member(), set(vec![skill("clean-copy", "~/skills/clean-copy"), skill("kit", from)]));
        let Rejected::Invalid { reason } = &refused else { panic!("{from}: {refused:?}") };
        assert!(reason.contains("`kit`") && reason.contains("user name, token or password"), "{from}: {reason}");
        assert!(!reason.contains(secret.as_str()) && !refused.to_string().contains(secret.as_str()), "{from}: the refusal repeats the secret: {reason}");
        assert!(reason.contains("***@git.example"), "{from}: {reason}");
        assert!(place(&w, &mac).skills.is_empty(), "{from}: nothing kept");
    }
    let kept = [
        "https://git.example/org/kit.git",
        "http://git.example/org/kit.git",
        "https::https://git.example/org/kit.git",
        "git@github.com:org/kit.git",
        "ssh://git@github.com/org/kit.git",
        "git+ssh://git@github.com/org/kit.git",
        "file:///srv/user@host/kit.git",
        "https://git.example/org/kit@v1.git",
        "https:///git.example/org/kit.git",
        "myhost:/user@dir/kit.git",
    ];
    let skills: Vec<NodeSkill> = kept.iter().enumerate().map(|(at, from)| skill(&format!("kit-{at}"), from)).collect();
    w.ok(w.member(), set(skills));
    assert_eq!(place(&w, &mac).skills.iter().map(|s| s.from.as_str()).collect::<Vec<_>>(), kept);
}

/// A skill's address a hub kept before credentials were refused (written
/// into the record as an older hub left it): cut each time the hub starts,
/// on a place's row and a paired node's (a revoked one's too), written
/// again so a screen holding it is sent the cut one, never said in an
/// event, and never read back with its secret through the record's reads,
/// the change feed or `Debug`. Clean addresses, and the rest of each skill,
/// stay exactly as kept; a later start changes nothing.
#[test]
fn a_kept_credentialed_skill_address_is_cut_at_start_and_never_read_back() {
    use pill_record::RecordStore;
    let dir = std::env::temp_dir().join(format!("pill-skill-userinfo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let pair = |name: &str, key: &str| Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) });
    let laptop: NodeId = made(&w.ok(w.member(), pair("My laptop", "7a")));
    let old: NodeId = made(&w.ok(w.member(), pair("Old laptop", "7b")));
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: old.clone() }));
    let project = w.project("Spring launch");

    let credentialed = [
        ("https://user:s3cret-a@github.com/org/repo.git", "s3cret-a", "https://***@github.com/org/repo.git"),
        ("https:///user:s3cret-b@git.example/repo.git", "s3cret-b", "https:///***@git.example/repo.git"),
        ("https::https://user:s3cret-c@git.example/repo.git", "s3cret-c", "https::https://***@git.example/repo.git"),
        ("https://ghp_s3cret-e@github.com/org/repo.git", "s3cret-e", "https://***@github.com/org/repo.git"),
        ("user:s3cret-f@git.example:org/repo.git", "s3cret-f", "***@git.example:org/repo.git"),
    ];
    let clean = ["https://github.com/org/repo.git", "/local/path", "file:///srv/user@host/repo.git", "myhost:/user@dir/repo.git", "git@github.com:org/repo.git", ""];
    let secrets: Vec<&str> = credentialed.iter().map(|(_, secret, _)| *secret).collect();
    let kept = |scoped: bool| -> serde_json::Value {
        let mut skills: Vec<serde_json::Value> = credentialed
            .iter()
            .enumerate()
            .map(|(at, (from, _, _))| serde_json::json!({ "name": format!("kit-{at}"), "from": from, "on": at % 2 == 0 }))
            .collect();
        skills.extend(clean.iter().enumerate().map(|(at, from)| serde_json::json!({ "name": format!("clean-{at}"), "from": from, "on": true })));
        if scoped {
            skills[0]["projects"] = serde_json::json!([project.as_str()]);
        }
        serde_json::Value::Array(skills)
    };

    // As an older hub left them: written straight into the record.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_place SET body = json_set(body, '$.skills', json(?)) WHERE id = ?", [kept(true).to_string(), mac.to_string()]).unwrap();
    for node in [&laptop, &old] {
        raw.execute("UPDATE r_node SET body = json_set(body, '$.skills', json(?)) WHERE id = ?", [kept(false).to_string(), node.to_string()]).unwrap();
    }
    let body = |table: &str, id: &str| -> String { raw.query_row(&format!("SELECT body FROM {table} WHERE id = ?"), [id], |row| row.get(0)).unwrap() };
    assert!(body("r_place", mac.as_str()).contains("s3cret-a"), "kept as an older hub left it");
    let revs = |w: &World| (place(w, &mac).rev, w.store.find::<Node>(laptop.as_str()).unwrap().unwrap().rev, w.store.find::<Node>(old.as_str()).unwrap().unwrap().rev);
    let before = revs(&w);

    // Even before the hub starts, nothing read from the record holds one.
    let read_back = |w: &World| -> Vec<String> {
        let place_row = place(w, &mac);
        let nodes: Vec<Node> = [&laptop, &old].iter().map(|id| w.store.find::<Node>(id.as_str()).unwrap().unwrap()).collect();
        let (_, core) = w.store.rows_in(SyncCollection::Core).unwrap();
        let changes = w.store.changes_since(SyncCollection::Core, Revision(0)).unwrap();
        vec![
            serde_json::to_string(&place_row).unwrap(),
            serde_json::to_string(&nodes).unwrap(),
            serde_json::to_string(&core).unwrap(),
            serde_json::to_string(&changes).unwrap(),
            format!("{place_row:?} {nodes:?}"),
        ]
    };
    for said in read_back(&w) {
        for secret in &secrets {
            assert!(!said.contains(secret), "{secret} read back before the start: {said}");
        }
    }

    // A look again at how screens reach a hub that runs puts nothing right:
    // that reads whole tables, and is a start's.
    w.hub(Command::HubConnectionFound(ConnectionFound { refresh: true, local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    assert_eq!(revs(&w), before);

    // The hub starts: every row with one is cut and written again.
    let started = w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    let after = revs(&w);
    assert!(after.0 > before.0 && after.1 > before.1 && after.2 > before.2, "each row written again: {before:?} -> {after:?}");
    let scrubbed: Vec<&Event> = started.events.iter().filter(|e| e.kind == EventKind::NodeToolsSet).collect();
    assert_eq!(scrubbed.len(), 3, "{:?}", started.events);
    for event in &scrubbed {
        assert_eq!(event.detail["scrubbed"], 5, "{:?}", event.detail);
        for secret in &secrets {
            assert!(!event.detail.to_string().contains(secret));
        }
    }
    for (table, id) in [("r_place", mac.as_str()), ("r_node", laptop.as_str()), ("r_node", old.as_str())] {
        let stored = body(table, id);
        for secret in &secrets {
            assert!(!stored.contains(secret), "{table} {id} keeps {secret}: {stored}");
        }
    }
    let expect = |scoped: bool| -> Vec<NodeSkill> {
        let mut skills: Vec<NodeSkill> = credentialed
            .iter()
            .enumerate()
            .map(|(at, (_, _, said))| NodeSkill { name: format!("kit-{at}"), from: (*said).into(), on: at % 2 == 0, projects: Vec::new() })
            .collect();
        skills.extend(clean.iter().enumerate().map(|(at, from)| NodeSkill { name: format!("clean-{at}"), from: (*from).into(), on: true, projects: Vec::new() }));
        if scoped {
            skills[0].projects = vec![project.clone()];
        }
        skills
    };
    assert_eq!(place(&w, &mac).skills, expect(true), "cut, the rest as kept");
    for node in [&laptop, &old] {
        assert_eq!(w.store.find::<Node>(node.as_str()).unwrap().unwrap().skills, expect(false));
    }
    for said in read_back(&w) {
        for secret in &secrets {
            assert!(!said.contains(secret), "{secret} read back: {said}");
        }
    }

    // A later start changes nothing; a member still sets clean skills, and
    // giving a cut address back is refused, saying so.
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    assert_eq!(revs(&w), after, "once is enough");
    let refused = w.refused(w.member(), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills: expect(true) }));
    assert!(refused.to_string().contains("`kit-0`") && refused.to_string().contains("user name, token or password"), "{refused}");
    let clean_only: Vec<NodeSkill> = expect(true).into_iter().filter(|s| s.name.starts_with("clean-")).collect();
    w.ok(w.member(), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills: clean_only.clone() }));
    assert_eq!(place(&w, &mac).skills, clean_only);
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A record with no credentialed skill address: the hub's start writes no
/// node or place again.
#[test]
fn a_start_with_only_clean_skill_addresses_writes_nothing_again() {
    let mut w = World::new();
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let skills: Vec<NodeSkill> = ["https://github.com/org/repo.git", "/local/path", "file:///srv/user@host/repo.git", "myhost:/user@dir/repo.git"]
        .iter()
        .enumerate()
        .map(|(at, from)| NodeSkill { name: format!("kit-{at}"), from: (*from).into(), on: true, projects: Vec::new() })
        .collect();
    w.ok(w.member(), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills: skills.clone() }));
    let rev = place(&w, &mac).rev;
    let started = w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    assert!(!started.events.iter().any(|e| e.kind == EventKind::NodeToolsSet), "{:?}", started.events);
    assert_eq!((place(&w, &mac).rev, place(&w, &mac).skills), (rev, skills));
}

/// A removed node's or place's row (`gone`), kept by the record and copied
/// with it, holding a skill's credentialed address an older hub kept: the
/// hub's start cuts it in the row's body, which nobody is shown, so with no
/// revision and no event; a later start changes nothing.
#[test]
fn a_removed_rows_credentialed_skill_address_is_cut_at_start() {
    let dir = std::env::temp_dir().join(format!("pill-skill-userinfo-gone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let gone_place: PlaceId = made(&w.ok(w.member(), add("Old box", PlaceKind::Node, Where::Here)));
    let gone_node = pair(&mut w, "Gone laptop", 0x5c);
    let credentialed = [
        ("https://user:tomb-a@github.com/org/repo.git", "tomb-a", "https://***@github.com/org/repo.git"),
        ("ssh://git:tomb-b@git.example/repo.git", "tomb-b", "ssh://***@git.example/repo.git"),
        ("user:tomb-c@git.example:org/repo.git", "tomb-c", "***@git.example:org/repo.git"),
    ];
    let skills = serde_json::Value::Array(
        credentialed
            .iter()
            .enumerate()
            .map(|(at, (from, _, _))| serde_json::json!({ "name": format!("kit-{at}"), "from": from, "on": true }))
            .chain([serde_json::json!({ "name": "clean", "from": "git@github.com:org/repo.git", "on": true })])
            .collect(),
    );
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_place SET gone = 1, body = json_set(body, '$.skills', json(?)) WHERE id = ?", [skills.to_string(), gone_place.to_string()]).unwrap();
    raw.execute("UPDATE r_node SET gone = 1, body = json_set(body, '$.skills', json(?)) WHERE id = ?", [skills.to_string(), gone_node.to_string()]).unwrap();
    let row = |table: &str, id: &str| -> (i64, String) { raw.query_row(&format!("SELECT rev, body FROM {table} WHERE id = ?"), [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap() };
    let tombs = [("r_place", gone_place.as_str()), ("r_node", gone_node.as_str())];
    let before: Vec<(i64, String)> = tombs.iter().map(|(t, id)| row(t, id)).collect();
    for (_, body) in &before {
        assert!(credentialed.iter().all(|(_, secret, _)| body.contains(secret)), "kept as an older hub left it: {body}");
    }
    let mac_rev = place(&w, &mac).rev;

    let started = w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    assert!(!started.events.iter().any(|e| e.kind == EventKind::NodeToolsSet), "nothing shown changed: {:?}", started.events);
    assert_eq!(place(&w, &mac).rev, mac_rev, "a clean row is left as it is");
    let after: Vec<(i64, String)> = tombs.iter().map(|(t, id)| row(t, id)).collect();
    for ((table, id), ((rev_was, _), (rev, body))) in tombs.iter().zip(before.iter().zip(&after)) {
        assert_eq!(rev, rev_was, "{table} {id}: its revision as it was");
        let kept: serde_json::Value = serde_json::from_str(body).unwrap();
        let froms: Vec<&str> = kept["skills"].as_array().unwrap().iter().map(|s| s["from"].as_str().unwrap()).collect();
        let mut expect: Vec<&str> = credentialed.iter().map(|(_, _, said)| *said).collect();
        expect.push("git@github.com:org/repo.git");
        assert_eq!(froms, expect, "{table} {id}");
        for (_, secret, _) in &credentialed {
            assert!(!body.contains(secret), "{table} {id} keeps {secret}: {body}");
        }
        assert!(kept["name"].is_string(), "{table} {id}: the rest as it was");
    }
    // Every removed row in the record, whatever it is: none holds one.
    for table in ["r_place", "r_node"] {
        let bodies: Vec<String> = raw.prepare(&format!("SELECT body FROM {table}")).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        for body in bodies {
            assert!(credentialed.iter().all(|(_, secret, _)| !body.contains(secret)), "{table}: {body}");
        }
    }
    // A later start writes nothing again.
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    assert_eq!(tombs.iter().map(|(t, id)| row(t, id)).collect::<Vec<_>>(), after, "once is enough");
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread proposing a machine's skills with an address holding a user
/// name, token or password is refused at once, as the member would be, and
/// nothing is asked: the ask keeps the command with the address cut, and
/// an `ssh://` or `user@host:` one cut reads as a plain user name, which
/// the member's yes would have taken.
#[test]
fn a_thread_proposing_a_credentialed_skill_address_is_refused_and_nothing_is_asked() {
    let mut w = World::new();
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let talk = w.thread(None, "Assistant");
    hub_says(&mut w, &talk, "Set the machine up");
    w.ok(Actor::Hub, wants(&talk));
    let asks = |w: &World| w.store.all::<Ask>().unwrap().len();
    let had = asks(&w);
    for (from, secret) in [
        ("ssh://user:pass-a@host.example/r.git", "pass-a"),
        ("user:pass-b@github.com:org/r.git", "pass-b"),
        ("https://user:pass-c@host.example/r.git", "pass-c"),
    ] {
        let skills = vec![
            NodeSkill { name: "clean".into(), from: "git@github.com:org/clean.git".into(), on: true, projects: Vec::new() },
            NodeSkill { name: "private-kit".into(), from: from.into(), on: true, projects: Vec::new() },
        ];
        let refused = w.refused(World::agent(&talk), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills }));
        let said = refused.to_string();
        assert!(said.contains("`private-kit`") && said.contains("user name, token or password"), "{from}: {said}");
        assert!(!said.contains(secret), "{from}: never repeated: {said}");
        assert_eq!(asks(&w), had, "{from}: nothing asked");
    }
    // A skill named twice is refused before any ask too.
    let twice = vec![NodeSkill { name: "kit".into(), from: String::new(), on: true, projects: Vec::new() }; 2];
    w.refused(World::agent(&talk), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills: twice }));
    assert_eq!(asks(&w), had);
    assert!(place(&w, &mac).skills.is_empty());
    // A clean proposal is still asked.
    let clean = vec![NodeSkill { name: "kit".into(), from: "ssh://git@host.example/r.git".into(), on: true, projects: Vec::new() }];
    let applied = w.ok(World::agent(&talk), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac), skills: clean }));
    assert!(matches!(applied.output, Output::Raised { .. }), "{:?}", applied.output);
    assert_eq!(asks(&w), had + 1);
}

/// An ask an older hub raised for a thread's proposed skills, before such
/// addresses were refused, keeps them whole: in its command, and in the
/// words and blocks the member is shown. The hub's start cuts each, in an
/// open ask (written again, so a screen holding it and Memory's index are
/// sent the cut one) and a removed one (its body alone); the scp-like
/// `user:pass@host:path`, which text redaction alone misses, too. A later
/// start changes nothing.
#[test]
fn an_asks_credentialed_skill_addresses_are_cut_at_start() {
    use pill_record::RecordStore;
    let dir = std::env::temp_dir().join(format!("pill-skill-userinfo-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let talk = w.thread(None, "Assistant");
    hub_says(&mut w, &talk, "Set the machine up");
    w.ok(Actor::Hub, wants(&talk));
    // Raised now with clean addresses, then made as an older hub kept them.
    let propose = |w: &mut World| -> AskId {
        let skills = vec![
            NodeSkill { name: "kit-a".into(), from: "https://cred-a.example/org/r.git".into(), on: true, projects: Vec::new() },
            NodeSkill { name: "kit-b".into(), from: "cred-b.example:org/r.git".into(), on: true, projects: Vec::new() },
        ];
        match w.ok(World::agent(&talk), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills })).output {
            Output::Raised { ask } => ask.id,
            other => panic!("{other:?}"),
        }
    };
    let open = propose(&mut w);
    let removed = propose(&mut w);
    let raw = rusqlite::Connection::open(&path).unwrap();
    let body = |id: &AskId| -> String { raw.query_row("SELECT body FROM r_ask WHERE id = ?", [id.as_str()], |r| r.get(0)).unwrap() };
    let rev = |id: &AskId| -> i64 { raw.query_row("SELECT rev FROM r_ask WHERE id = ?", [id.as_str()], |r| r.get(0)).unwrap() };
    for id in [&open, &removed] {
        let kept = body(id)
            .replace("https://cred-a.example", "https://u:tok1@cred-a.example")
            .replace("cred-b.example:org", "u:tok2@cred-b.example:org");
        let mut kept: serde_json::Value = serde_json::from_str(&kept).unwrap();
        // What it was, quoting both, as a part's words and a block.
        kept["parts"][0]["spec"]["before"] = serde_json::json!("kit-a from https://u:tok1@cred-a.example/org/r.git; kit-b from (u:tok2@cred-b.example:org/r.git)");
        let mut blocks = kept["parts"][0]["blocks"].as_array().cloned().unwrap_or_default();
        // And one the command never named, found by its shape alone.
        blocks.push(serde_json::json!({ "kind": "quote", "text": "was: u:tok2@cred-b.example:org/r.git, https://u:tok1@cred-a.example/org/r.git; also `u:tok3@other.example:x/y.git`." }));
        kept["parts"][0]["blocks"] = serde_json::Value::Array(blocks);
        raw.execute("UPDATE r_ask SET body = ? WHERE id = ?", [kept.to_string(), id.to_string()]).unwrap();
    }
    raw.execute("UPDATE r_ask SET gone = 1 WHERE id = ?", [removed.as_str()]).unwrap();
    let seeded = body(&open);
    let spec: serde_json::Value = serde_json::from_str::<serde_json::Value>(&seeded).unwrap()["parts"][0].clone();
    for (field, text) in [("command", spec["spec"]["of"]["command"].to_string()), ("before", spec["spec"]["before"].to_string()), ("after", spec["spec"]["after"].to_string()), ("blocks", spec["blocks"].to_string())] {
        assert!(text.contains("tok1") && text.contains("tok2"), "seeded in its {field}: {text}");
    }
    let open_rev = rev(&open);
    let removed_rev = rev(&removed);

    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    let secrets = ["tok1", "tok2", "tok3"];
    let all: Vec<String> = raw.prepare("SELECT body FROM r_ask").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    for kept in &all {
        for secret in secrets {
            assert!(!kept.contains(secret), "{secret} kept in r_ask: {kept}");
        }
    }
    assert!(rev(&open) > open_rev, "the open ask written again");
    assert_eq!(rev(&removed), removed_rev, "the removed one's body alone");
    let ask = w.ask(&open);
    let Some(PartSpec::Change { of: Some(ChangeOf::Setting { command }), before, after }) = ask.parts.first().map(|p| p.spec.clone()) else { panic!("{ask:?}") };
    let Command::NodeSetSkills(set) = *command else { panic!() };
    let froms: Vec<&str> = set.skills.iter().map(|s| s.from.as_str()).collect();
    assert_eq!(froms, ["https://***@cred-a.example/org/r.git", "***@cred-b.example:org/r.git"]);
    assert!(before.contains("https://***@cred-a.example/org/r.git") && before.contains("(***@cred-b.example:org/r.git)"), "{before}");
    assert!(after.contains("***@cred-a.example") && after.contains("***@cred-b.example:org/r.git"), "{after}");
    let (_, open_rows) = w.store.rows_in(SyncCollection::Open).unwrap();
    let changes = w.store.changes_since(SyncCollection::Open, Revision(0)).unwrap();
    for said in [serde_json::to_string(&ask).unwrap(), serde_json::to_string(&open_rows).unwrap(), serde_json::to_string(&changes).unwrap()] {
        for secret in secrets {
            assert!(!said.contains(secret), "{secret} read back: {said}");
        }
    }
    // A later start changes nothing.
    let bodies = (body(&open), body(&removed), rev(&open));
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    assert_eq!((body(&open), body(&removed), rev(&open)), bodies, "once is enough");
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread's `node.set_skills` raised as an ask with clean addresses, then
/// made as an older hub kept it: each `(clean, kept)` replaced in its body.
fn skills_ask_kept_as(w: &mut World, raw: &rusqlite::Connection, mac: &PlaceId, talk: &ThreadId, kept: &[(&str, &str)]) -> AskId {
    let skills = kept.iter().enumerate().map(|(at, (clean, _))| NodeSkill { name: format!("kit-{at}"), from: (*clean).into(), on: true, projects: Vec::new() }).collect();
    let id = match w.ok(World::agent(talk), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills })).output {
        Output::Raised { ask } => ask.id,
        other => panic!("{other:?}"),
    };
    let mut body: String = raw.query_row("SELECT body FROM r_ask WHERE id = ?", [id.as_str()], |r| r.get(0)).unwrap();
    for (clean, kept) in kept {
        assert!(body.contains(clean), "{clean} in {body}");
        body = body.replace(clean, kept);
    }
    raw.execute("UPDATE r_ask SET body = ? WHERE id = ?", [body, id.to_string()]).unwrap();
    id
}

fn started() -> Command {
    Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })
}

/// A restart with nothing else to do (the hub where it was, no node or
/// place to cut) that cuts an open ask still moves the record's revision
/// on, with an event, so the feed sends the cut ask: never one at a
/// revision past the record's, still served whole. A later start moves
/// nothing.
#[test]
fn a_quiet_restart_that_cuts_an_open_ask_moves_the_revision_and_sends_it() {
    use pill_record::RecordStore;
    let dir = std::env::temp_dir().join(format!("pill-skill-userinfo-quiet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let talk = w.thread(None, "Assistant");
    hub_says(&mut w, &talk, "Set the machine up");
    w.ok(Actor::Hub, wants(&talk));
    // The hub settles where it is reached; started again so, nothing moves.
    w.hub(started()).unwrap();
    let settled = w.store.revision();
    let again = w.hub(started()).unwrap();
    assert!(again.events.is_empty() && w.store.revision() == settled, "a quiet start: {:?}", again.events);

    let raw = rusqlite::Connection::open(&path).unwrap();
    let ask = skills_ask_kept_as(&mut w, &raw, &mac, &talk, &[("https://cred-q.example", "https://u:tokq1@cred-q.example"), ("cred-r.example:org", "u:tokq2@cred-r.example:org")]);
    let secrets = ["tokq1", "tokq2"];
    let rev_before = w.store.revision();
    let cut = w.hub(started()).unwrap();
    let updated: Vec<&Event> = cut.events.iter().filter(|e| e.kind == EventKind::AskUpdated).collect();
    assert_eq!(updated.len(), 1, "{:?}", cut.events);
    assert_eq!(updated[0].detail["scrubbed"], 1, "{:?}", updated[0].detail);
    assert!(w.store.revision() > rev_before, "the start moved the revision on");
    let kept = w.ask(&ask);
    assert!(kept.rev <= w.store.revision());
    let changes = w.store.changes_since(SyncCollection::Open, rev_before).unwrap();
    let said = serde_json::to_string(&changes).unwrap();
    assert!(said.contains(ask.as_str()), "the cut ask is sent: {said}");
    for text in [said, serde_json::to_string(&kept).unwrap(), updated[0].detail.to_string()] {
        for secret in secrets {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
    }
    // Once is enough: the next start writes nothing and moves nothing.
    let rev = w.store.revision();
    let later = w.hub(started()).unwrap();
    assert!(later.events.is_empty(), "{:?}", later.events);
    assert_eq!((w.store.revision(), w.ask(&ask).rev), (rev, kept.rev));
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An ask raised before credentials were refused, its `ssh://` and
/// `user@host:` addresses cut at the hub's start to ones that read as a
/// plain user name (`ssh://***@`, `***@host:`): the member's yes is refused
/// as the whole address was, and the machine's skills stay as they are. A
/// cut address given back with the machine's skills is refused the same
/// way, as a cut `https://` one is.
#[test]
fn a_yes_to_an_ask_whose_address_was_cut_is_refused() {
    let dir = std::env::temp_dir().join(format!("pill-skill-userinfo-yes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let talk = w.thread(None, "Assistant");
    hub_says(&mut w, &talk, "Set the machine up");
    w.ok(Actor::Hub, wants(&talk));
    let raw = rusqlite::Connection::open(&path).unwrap();
    let mut asks = Vec::new();
    for kept in [("ssh://host-s.example", "ssh://u:toks@host-s.example"), ("github.com:org", "u:tokg@github.com:org")] {
        asks.push(skills_ask_kept_as(&mut w, &raw, &mac, &talk, &[kept]));
    }
    w.hub(started()).unwrap();
    let skills = place(&w, &mac).skills;
    for id in &asks {
        let ask = w.ask(id);
        let Some(PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. }) = ask.parts.first().map(|p| p.spec.clone()) else { panic!("{ask:?}") };
        let Command::NodeSetSkills(set) = *command else { panic!() };
        let from = set.skills[0].from.clone();
        assert!(from.starts_with("ssh://***@") || from.starts_with("***@"), "cut at start: {from}");
        assert!(!pill_proto::userinfo::has_userinfo(&from) && pill_proto::userinfo::has_redacted_userinfo(&from), "{from}");
        let yes = Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None });
        let refused = w.refused(w.member(), yes).to_string();
        assert!(refused.contains("`kit-0`") && refused.contains("user name, token or password"), "{from}: {refused}");
        assert!(!refused.contains("toks") && !refused.contains("tokg"), "{refused}");
        assert_eq!(place(&w, &mac).skills, skills, "{from}: the machine's skills as they were");
        // Given back by the member: refused alike.
        let back = vec![NodeSkill { name: "kit-0".into(), from: from.clone(), on: true, projects: Vec::new() }];
        let refused = w.refused(w.member(), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills: back })).to_string();
        assert!(refused.contains("`kit-0`"), "{from}: {refused}");
    }
    let cut_https = vec![NodeSkill { name: "kit-h".into(), from: "https://***@github.com/org/r.git".into(), on: true, projects: Vec::new() }];
    w.refused(w.member(), Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills: cut_https }));
    assert_eq!(place(&w, &mac).skills, skills);
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_accounts_models_caps_and_routing_are_the_members() {
    let mut w = World::new();
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "OpenRouter".into(),
            provider: "openrouter".into(),
            kind: AccountKind::Key,
            plan: String::new(),
            format: "openai".into(),
            address: "https://openrouter.ai/api/v1".into(),
            credential: "openrouter".into(),
            key_in: None,
            models: BTreeMap::new(),
            billed_by_use: true,
            serves: Serves::Any,
            key: None,
        }),
    );
    // A model the record does not have yet is added with it.
    let models: BTreeMap<String, String> = [("Kimi K3".to_owned(), "moonshot/kimi-k3".to_owned())].into();
    w.ok(w.member(), Command::AccountUpdate(AccountUpdate { account: "OpenRouter".into(), plan: None, format: None, address: None, credential: None, models: Some(models), billed_by_use: None }));
    let model = w.store.find::<Model>("Kimi K3").unwrap().expect("the model is added");
    assert_eq!(model.accounts, ["OpenRouter"]);
    // Removing it from the account takes the account off the model.
    w.ok(w.member(), Command::AccountUpdate(AccountUpdate { account: "OpenRouter".into(), plan: None, format: None, address: None, credential: None, models: Some(BTreeMap::new()), billed_by_use: None }));
    assert!(w.store.find::<Model>("Kimi K3").unwrap().unwrap().accounts.is_empty());

    assert_eq!(workspace(&w).routing, Routing::default());
}

/// An account's address is refused, as it is added or changed, where its host
/// or port is not one: a client would dial elsewhere than it says. Nothing
/// is kept of it, and the refusal never says it back. One kept from before
/// that was checked stays as it is through any other change, given back or
/// not, until a new one that reads is given.
#[test]
fn an_accounts_address_that_cannot_be_read_is_refused_as_it_is_saved() {
    let dir = std::env::temp_dir().join(format!("pill-account-address-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let add = |name: &str, address: &str| {
        Command::AccountAdd(AccountAdd {
            name: name.into(),
            provider: "a provider".into(),
            kind: AccountKind::Key,
            plan: String::new(),
            format: "openai".into(),
            address: address.into(),
            credential: format!("the key of {name}"),
            key_in: None,
            models: BTreeMap::new(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        })
    };
    let update = |address: Option<&str>, plan: Option<&str>| {
        Command::AccountUpdate(AccountUpdate { account: "Kept".into(), plan: plan.map(str::to_owned), format: None, address: address.map(str::to_owned), credential: None, models: None, billed_by_use: None })
    };
    let kept = |w: &World| w.store.find::<Account>("Kept").unwrap().unwrap();

    w.ok(w.member(), add("Kept", "http://192.168.1.4:8317/v1"));
    for bad in ["https://[::1]junk", "https://host:x", "http://127.0.0.1:99999/v1", "https://user:s3cr3t@host:x", "https://[::1", "https://host:0"] {
        for command in [add("New", bad), update(Some(bad), Some("Pro"))] {
            match w.refused(w.member(), command) {
                Rejected::Invalid { reason } => assert!(reason.starts_with("an account's address is a base URL") && !reason.contains("s3cr3t"), "{bad}: {reason}"),
                other => panic!("{bad}: {other:?}"),
            }
        }
        assert!(w.store.find::<Account>("New").unwrap().is_none(), "{bad}");
        assert_eq!((kept(&w).address.as_str(), kept(&w).plan.as_str()), ("http://192.168.1.4:8317/v1", ""), "{bad}");
    }

    // As an older hub left it: written straight into the record.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_account SET body = json_set(body, '$.address', 'https://[::1]junk') WHERE id = 'Kept'", []).unwrap();
    assert_eq!(kept(&w).address, "https://[::1]junk", "it still reads");
    w.ok(w.member(), update(None, Some("Pro")));
    w.ok(w.member(), update(Some("https://[::1]junk"), Some("Max")));
    assert_eq!((kept(&w).address.as_str(), kept(&w).plan.as_str()), ("https://[::1]junk", "Max"));
    assert!(matches!(w.refused(w.member(), update(Some("https://[::1]other"), None)), Rejected::Invalid { .. }));
    w.ok(w.member(), update(Some("https://[::1]:8443"), None));
    assert_eq!(kept(&w).address, "https://[::1]:8443");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_thread_reaches_each_of_them_as_a_setting() {
    for name in ["account.update", "harness.set_auth", "node.set_skills", "node.set_mcp_servers", "workspace.set_hub_node"] {
        assert!(pill_proto::settings::thread_may_send(name), "{name}");
    }
    // Moving the hub is the member's alone: no thread asks for it.
    assert!(!pill_proto::settings::thread_may_send("workspace.move_hub"));
}

// ---------------------------------------------------------- the fix round

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(
        w.member(),
        Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) }),
    ))
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn says(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }));
}

/// The hub's own message to `thread` (no word of the member's): the turn
/// that takes it asks for what the member's own word would apply at once.
fn hub_says(w: &mut World, thread: &ThreadId, text: &str) {
    w.hub(Command::HubSteerFolded(SteerFolded::plain(thread.clone(), text.into(), Actor::Hub, Vec::new(), None))).unwrap();
}

fn at_once(place: &PlaceId, at_once: u32) -> Command {
    Command::PlaceUpdate(PlaceUpdate { place: place.clone(), name: None, kind: None, at_once: Some(at_once), when_full: None, state: None, keeps_idle: None, updates: None, clear_keeps_idle: false, region: None })
}

/// A record from before the hub stopped running threads: threads placed,
/// pinned and queued at the hub, and a project that offers it. At the next
/// tick they are all on a node on the hub's machine, made for them, and the
/// one that waited for the hub starts there.
#[test]
fn threads_an_old_record_kept_at_the_hub_move_to_its_machines_node() {
    let dir = std::env::temp_dir().join(format!("pill-upkeep-hub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    // The server was a place that ran threads, keeping an idle thread a
    // minute and never updated from here.
    let server: PlaceId = made(&w.ok(
        w.member(),
        Command::PlaceAdd(PlaceAdd { id: None, provider: String::new(), name: "Server".into(), kind: PlaceKind::Node, location: Where::Here, at_once: 3, when_full: WhenFull::Queue, keeps_idle: Some(60_000), updates: Some(Updates::Never), region: None, reach: None }),
    ));
    let launch = w.project("Spring launch");
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces { project: launch.clone(), threads: Some(vec![PlaceSwitch { place: server.clone(), on: true }]), jobs: None, job_box: None }),
    );
    let first = w.thread(None, "First");
    let second = w.thread(None, "Second");
    for thread in [&first, &second] {
        w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(server.clone()) }));
        says(&mut w, thread, "Go on");
    }
    assert_eq!(w.hub(wants(&first)).unwrap().output, Output::Started);
    // The second waits for the server, as a record from then could have it.
    w.ok(w.member(), at_once(&server, 1));
    assert!(matches!(w.hub(wants(&second)).unwrap().output, Output::Queued { waits_for: Capacity::Place { .. }, .. }));
    assert_eq!(thread_row(&w, &first).place, Some(server.clone()));

    // As an old record has it: the server is the hub, and nothing has
    // been moved off it.
    let raw = rusqlite::Connection::open(&path).unwrap();
    // Three at once, as the hub took then.
    raw.execute("UPDATE r_place SET body = json_set(body, '$.kind', 'hub', '$.at_once', 3) WHERE json_extract(body, '$.id') = ?", [server.to_string()]).unwrap();
    raw.execute("UPDATE r_workspace SET body = json_remove(body, '$.threads_off_hub')", []).unwrap();
    drop(raw);
    assert_eq!(place(&w, &server).kind, PlaceKind::Hub);
    assert!(!workspace(&w).threads_off_hub);

    let ticked = w.tick();
    let moved = ticked.iter().find(|e| e.kind == EventKind::ThreadsMovedOffHub).expect("they are moved");
    let node = w.store.all::<Place>().unwrap().into_iter().find(|p| p.kind == PlaceKind::Node && p.location == Where::Here).expect("the hub's machine is made a node");
    assert_eq!(moved.detail["to"], node.id.to_string());
    assert_eq!((node.name.as_str(), node.state), ("This machine", PlaceState::On));
    // It takes the hub's room for its threads, not a room of its own.
    assert_eq!((node.at_once, &node.when_full, node.keeps_idle, node.updates), (3, &WhenFull::Queue, Some(60_000), Updates::Never));
    for thread in [&first, &second] {
        let row = thread_row(&w, thread);
        assert_eq!(row.pinned_place, Some(node.id.clone()), "{thread} is pinned to the node");
    }
    assert_eq!(thread_row(&w, &first).place, Some(node.id.clone()));
    let offered = w.store.find::<Project>(launch.as_str()).unwrap().unwrap().settings.task_places;
    assert_eq!(offered, vec![PlaceSwitch { place: node.id.clone(), on: true }]);
    // The one that waited for the hub starts on the node: it has room.
    let second_now = thread_row(&w, &second);
    assert_eq!((second_now.state, second_now.place.as_ref()), (ThreadState::Running, Some(&node.id)));
    assert!(workspace(&w).threads_off_hub);
    // Once: the next tick moves nothing.
    assert!(w.tick().iter().all(|e| e.kind != EventKind::ThreadsMovedOffHub));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread kept to a place that takes no thread any more waits there no
/// longer: it starts where there is room.
#[test]
fn a_thread_kept_to_a_place_that_takes_no_thread_starts_elsewhere() {
    let mut w = World::new();
    let old: PlaceId = made(&w.ok(w.member(), add("Old box", PlaceKind::Node, Where::Vm)));
    let other: PlaceId = made(&w.ok(w.member(), add("Build box", PlaceKind::Node, Where::Vm)));
    let thread = w.thread(None, "Kept");
    says(&mut w, &thread, "Go on");
    assert_eq!(w.hub(wants(&thread)).unwrap().output, Output::Started);
    assert_eq!(thread_row(&w, &thread).place, Some(old.clone()), "it ran at the first place");
    w.ok(Actor::Hub, Command::HubTurnEnded(OnThread { thread: thread.clone() }));
    // The old box is made the hub, which takes no thread; the thread's row still names it.
    w.ok(
        w.member(),
        Command::PlaceUpdate(PlaceUpdate { place: old.clone(), name: None, kind: Some(PlaceKind::Hub), at_once: None, when_full: None, state: None, keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }),
    );
    assert_eq!(thread_row(&w, &thread).place, Some(old));
    says(&mut w, &thread, "And again");
    assert_eq!(w.hub(wants(&thread)).unwrap().output, Output::Started);
    assert_eq!(thread_row(&w, &thread).place, Some(other));
}

/// What a node runs every harness with, moving the hub, and switching off
/// the node on its machine are asked of the member even from a turn on his
/// own message; switching that node on, or routing, is not.
#[test]
fn tools_and_the_hub_are_always_asked() {
    let mut w = World::new();
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let talk = w.thread(None, "Assistant");
    hub_says(&mut w, &talk, "Set the machine up");
    w.ok(Actor::Hub, wants(&talk));
    let skill = NodeSkill { name: "clean-copy".into(), from: String::new(), on: true, projects: Vec::new() };
    for command in [
        Command::NodeSetSkills(NodeSetSkills { node: None, place: Some(mac.clone()), skills: vec![skill.clone()] }),
        Command::NodeSetMcpServers(NodeSetMcpServers { node: None, place: Some(mac.clone()), servers: vec![McpServer { name: "github".into(), target: "gh-mcp".into(), on: true, projects: Vec::new() }] }),
        Command::WorkspaceSetHubNode(HubSetNode { on: false, name: None }),
    ] {
        let name = command.name();
        let applied = w.ok(World::agent(&talk), command);
        assert!(matches!(applied.output, Output::Raised { .. }), "{name}: {:?}", applied.output);
    }
    // Moving the hub is never a thread's to ask: its answer carries the move's token.
    let refused = w.refused(World::agent(&talk), Command::WorkspaceMoveHub(HubMoveTo { to: Some("https://hub.example.com".into()), keep_node: None, ..Default::default() }));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
    assert!(place(&w, &mac).skills.is_empty() && place(&w, &mac).mcp_servers.is_empty());
    assert!(workspace(&w).hub_move.is_none());
    assert_eq!(place(&w, &mac).state, PlaceState::On);
}

/// The hub names its own node; the place that is its machine runs on it by
/// id, a node command for it changes the place's list, and switching that
/// node off before the place is made makes it, off.
#[test]
fn the_hubs_machine_is_one_place_with_its_node() {
    let mut w = World::new();
    let local = pair(&mut w, "studio", 1);
    w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
    assert_eq!(workspace(&w).local_node, Some(local.clone()));
    // Off with no place yet: the place is made, off, running on it.
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: false, name: None }));
    let mac = w.store.all::<Place>().unwrap().into_iter().find(|p| p.location == Where::Here && p.kind == PlaceKind::Node).expect("made");
    assert_eq!((mac.state, mac.node.as_ref()), (PlaceState::Off, Some(&local)));
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: None }));
    // A node command for it lands on the place: one list for one machine.
    let skill = NodeSkill { name: "frontend-work".into(), from: "~/skills/frontend-work".into(), on: true, projects: Vec::new() };
    w.ok(w.member(), Command::NodeSetSkills(NodeSetSkills { node: Some(local.clone()), place: None, skills: vec![skill.clone()] }));
    assert_eq!(place(&w, &mac.id).skills, vec![skill]);
    assert!(w.store.find::<Node>(local.as_str()).unwrap().unwrap().skills.is_empty());
    // Named again: nothing changes.
    assert!(matches!(w.hub(Command::HubLocalNode(HubLocalNode { node: local })).unwrap().output, Output::Skipped { .. }));
}

/// A skill or MCP server named for projects keeps them, each once; one
/// named for none stays every thread's.
#[test]
fn a_node_tool_keeps_the_projects_it_is_named_for() {
    let mut w = World::new();
    let local = pair(&mut w, "studio", 1);
    let (a, b) = (ProjectId::from_ulid(ulid::Ulid::from_parts(1, 1)), ProjectId::from_ulid(ulid::Ulid::from_parts(2, 2)));
    let scoped = NodeSkill { name: "review-kit".into(), from: "~/skills/review-kit".into(), on: true, projects: vec![b.clone(), a.clone(), b.clone()] };
    let global = NodeSkill { name: "clean-copy".into(), from: String::new(), on: true, projects: Vec::new() };
    w.ok(w.member(), Command::NodeSetSkills(NodeSetSkills { node: Some(local.clone()), place: None, skills: vec![scoped, global.clone()] }));
    let servers = vec![
        McpServer { name: "tracker".into(), target: "tracker-mcp --stdio".into(), on: true, projects: vec![a.clone()] },
        McpServer { name: "github".into(), target: "gh-mcp".into(), on: true, projects: Vec::new() },
    ];
    w.ok(w.member(), Command::NodeSetMcpServers(NodeSetMcpServers { node: Some(local.clone()), place: None, servers: servers.clone() }));
    // On the node's own place where it has one, else on the node.
    let (skills, mcp_servers) = match w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&local)) {
        Some(place) => (place.skills, place.mcp_servers),
        None => {
            let node = w.store.find::<Node>(local.as_str()).unwrap().unwrap();
            (node.skills, node.mcp_servers)
        }
    };
    assert_eq!(skills.len(), 2);
    assert_eq!(skills[0].projects, vec![a.clone(), b.clone()], "each project once");
    assert_eq!(skills[1], global);
    assert_eq!(mcp_servers, servers);
}

/// The addresses a project's MCP server may and may not have: the same
/// table as the node's (`pill-node`'s `mcp_http` tests), so an address the
/// record takes is never one the node leaves out.
const ADDRESSES: [(&str, bool); 21] = [
    ("http://127.0.0.1:8080/mcp", true),
    ("HTTPS://mcp.example/x?y=1", true),
    ("https://mcp.example:443/x", true),
    ("http://[::1]:9000/mcp", true),
    ("http://my_host.local/mcp", true),
    ("https://mcp.example", true),
    ("http://", false),
    ("https:///path", false),
    ("http://\\mcp", false),
    ("http://h:8080:80/", false),
    ("http://:80/x", false),
    ("http://h:+80/", false),
    ("http://h:/", false),
    ("http://h:99999/", false),
    ("http://h:port/", false),
    ("http://[::1]x/", false),
    ("http://[zzz]/", false),
    ("http://[::1/", false),
    ("http://ex<ample/", false),
    ("http://a b/", false),
    ("http://x/\u{7}", false),
];

/// An MCP server named for projects is added to their threads' runs on its
/// own: one whose name is not plain, one named as a run's own tool server,
/// or one reached at an address that is not whole is refused, saying why,
/// and the node's list is as it was. One reached at a whole `http(s)://`
/// address (any case) is taken, its scheme kept in lower case; as is a
/// plain command.
#[test]
fn an_mcp_server_named_for_projects_is_plainly_named_at_a_whole_address() {
    let mut w = World::new();
    let local = pair(&mut w, "studio", 1);
    let a = ProjectId::from_ulid(ulid::Ulid::from_parts(1, 1));
    let set = |servers: Vec<McpServer>| Command::NodeSetMcpServers(NodeSetMcpServers { node: Some(local.clone()), place: None, servers });
    let server = |name: &str, target: &str, projects: Vec<ProjectId>| McpServer { name: name.into(), target: target.into(), on: true, projects };
    let tools = |w: &World| {
        let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&local));
        place.map(|place| place.mcp_servers).unwrap_or_else(|| w.store.find::<Node>(local.as_str()).unwrap().unwrap().mcp_servers)
    };
    for (name, target, why) in [
        ("pill", "pill-mcp", "already has"),
        ("Zeron", "https://mcp.example/z", "already has"),
        ("a.b", "ab-mcp", "letters, digits"),
        ("two words", "x-mcp", "letters, digits"),
        ("ünï", "x-mcp", "letters, digits"),
    ] {
        let refused = w.refused(w.member(), set(vec![server(name, target, vec![a.clone()])]));
        assert!(format!("{refused:?}").contains(why), "{name} {target}: {refused:?}");
    }
    for (address, taken) in ADDRESSES {
        let command = set(vec![server("tracker", address, vec![a.clone()])]);
        if taken {
            w.ok(w.member(), command);
        } else {
            let refused = w.refused(w.member(), command);
            assert!(format!("{refused:?}").contains("whole"), "{address:?}: {refused:?}");
        }
    }
    w.ok(w.member(), set(Vec::new()));
    assert!(tools(&w).is_empty());
    // Every thread's, as before (its address as sent); for a project, a
    // plain command or a whole address, its scheme in lower case.
    w.ok(w.member(), set(vec![server("tracker", "HTTPS://mcp.example/tracker", Vec::new())]));
    assert_eq!(tools(&w), vec![server("tracker", "HTTPS://mcp.example/tracker", Vec::new())]);
    let scoped = vec![
        server("Tracker_2-x", "tracker-mcp --stdio", vec![a.clone()]),
        server("remote", "https://mcp.example/Tracker", vec![a.clone()]),
        server("local", "HTTP://127.0.0.1:18776/mcp/tracker", vec![a.clone()]),
        server("spaced", "  Https://mcp.example/x?k=V  ", vec![a.clone()]),
        server("v6", "http://[::1]:9000/mcp", vec![a.clone()]),
    ];
    w.ok(w.member(), set(scoped));
    assert_eq!(
        tools(&w),
        vec![
            server("Tracker_2-x", "tracker-mcp --stdio", vec![a.clone()]),
            server("remote", "https://mcp.example/Tracker", vec![a.clone()]),
            server("local", "http://127.0.0.1:18776/mcp/tracker", vec![a.clone()]),
            server("spaced", "https://mcp.example/x?k=V", vec![a.clone()]),
            server("v6", "http://[::1]:9000/mcp", vec![a]),
        ]
    );
}

/// A move is under way until the hub starts at the address it moves to;
/// then it is done, and the machine it left is a node away from the hub,
/// or switched off when the move did not keep it.
#[test]
fn a_hub_move_is_finished_by_the_hub_at_its_new_address() {
    for keep in [true, false] {
        let mut w = World::new();
        let local = pair(&mut w, "studio", 1);
        w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
        w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: Some("This Mac".into()) }));
        w.ok(w.member(), Command::WorkspaceMoveHub(HubMoveTo { to: Some("https://hub.example.com".into()), keep_node: Some(keep), ..Default::default() }));
        // Another address: nothing happens.
        assert!(matches!(w.hub(Command::HubMoved(HubMoved { at: "https://elsewhere.example.com".into(), digest: None })).unwrap().output, Output::Skipped { .. }));
        assert!(workspace(&w).hub_move.is_some());
        let done = w.hub(Command::HubMoved(HubMoved { at: "https://hub.example.com/".into(), digest: None })).unwrap();
        assert_eq!(events_of(&done.events, EventKind::HubMoved).len(), 1);
        let now = workspace(&w);
        assert!(now.hub_move.is_none() && now.local_node.is_none());
        let left = w.store.all::<Place>().unwrap().into_iter().find(|p| p.name == "This Mac").unwrap();
        assert_eq!(left.location, Where::Away);
        assert_eq!(left.state, if keep { PlaceState::On } else { PlaceState::Off });
        assert_eq!(left.node, Some(local));
    }
}

/// An account is added with a model the record does not have, in one step;
/// a change that changes nothing is no change; a cap is on a window the
/// account has once its windows are known.
#[test]
fn accounts_take_new_models_at_once_and_caps_name_a_window() {
    let mut w = World::new();
    let models: BTreeMap<String, String> = [("Custom 1".to_owned(), "vendor/custom-1".to_owned())].into();
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: "Vendor".into(),
            provider: "vendor".into(),
            kind: AccountKind::Key,
            plan: String::new(),
            format: "openai".into(),
            address: "https://vendor.example/v1".into(),
            credential: "vendor".into(),
            key_in: None,
            models: models.clone(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    assert_eq!(w.store.find::<Model>("Custom 1").unwrap().expect("added with it").accounts, ["Vendor"]);
    // `openai` is the gateway's `responses`: kept under the gateway's name, and given again it changes nothing.
    assert_eq!(w.store.find::<Account>("Vendor").unwrap().unwrap().format, "responses");
    let same = w.ok(w.member(), Command::AccountUpdate(AccountUpdate { account: "Vendor".into(), plan: Some(String::new()), format: Some("openai".into()), address: None, credential: None, models: Some(models), billed_by_use: Some(false) }));
    assert!(matches!(same.output, Output::Skipped { .. }), "{:?}", same.output);
    assert!(events_of(&same.events, EventKind::AccountUpdated).is_empty());

}

fn window(name: &str, used: f64) -> Window {
    Window { name: name.into(), kind: if name == "week" { WindowKind::Week } else { WindowKind::Short }, used, resets_at: Some(START + 3 * 86_400_000), read_at: Some(START), error: None, allowance: None }
}

/// Time spends no saved reset, whatever the workspace says: a spend is a
/// real claim at the provider, so only the hub's planner makes it, on a
/// fresh reading. A window read with an error, or a Codex credit hours
/// before its week resets by itself, is never spent by a tick, and the
/// account's figures stay as the provider last said.
#[test]
fn time_spends_no_saved_reset_even_when_armed() {
    for auto in [false, true] {
        let mut w = World::new();
        for (name, provider) in [("Max", "claude"), ("Cx", "codex")] {
            w.ok(
                w.member(),
                Command::AccountAdd(AccountAdd {
                    name: name.into(),
                    provider: provider.into(),
                    kind: AccountKind::Key,
                    plan: String::new(),
                    format: "messages".into(),
                    address: "https://api.example/v1".into(),
                    credential: name.to_lowercase(),
                    key_in: None,
                    models: BTreeMap::new(),
                    billed_by_use: false,
                    serves: Serves::Any,
                    key: None,
                }),
            );
        }
        let reset = SavedReset { id: "r".into(), clears: "week".into(), left: 2, expires_at: Some(START + 86_400_000), usable: true, when_best: true, ..Default::default() };
        // Max's last reading failed; Cx's week resets by itself in 30 minutes.
        let errored = Window { error: Some("HTTP 500".into()), ..window("week", 1.0) };
        let near = Window { resets_at: Some(START + 30 * 60_000), ..window("week", 1.0) };
        let codex = SavedReset { restarts_week: true, ..reset.clone() };
        w.hub(Command::HubAccountRead(AccountRead { account: "Max".into(), plan: None, windows: Some(vec![errored]), saved_resets: Some(vec![reset]), back: false })).unwrap();
        w.hub(Command::HubAccountRead(AccountRead { account: "Cx".into(), plan: None, windows: Some(vec![near]), saved_resets: Some(vec![codex]), back: false })).unwrap();
        if auto {
            for name in ["Max", "Cx"] {
                w.ok(w.member(), Command::AccountSpendWhenBest(AccountSpendWhenBest { account: name.into(), reset_id: Some("r".into()), clears: String::new(), on: false }));
            }
        }
        for _ in 0..3 {
            assert!(w.tick().iter().all(|e| e.kind != EventKind::AccountResetSpent), "auto {auto}: a tick spent a reset");
        }
        for name in ["Max", "Cx"] {
            let row = w.store.find::<Account>(name).unwrap().unwrap();
            assert_eq!(row.saved_resets[0].left, 2, "{name}");
            assert_eq!(row.windows[0].used, 1.0, "{name}: not cleared before the provider says so");
        }
    }
}

/// An MCP server reached at an address with a user name, token or password
/// in it, a user name alone too, in any case or spelling a URL parser
/// reads, every thread's or a project's: refused, naming the server and
/// the address with the user part cut, never the secret, and nothing kept.
/// So is one the hub cut from such an address (`***`), given back. A clean
/// address (a key in its query, an `@` past its host) and a command line,
/// whatever its words, are kept as before.
#[test]
fn an_mcp_address_with_a_user_name_or_password_is_refused() {
    let mut w = World::new();
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let project = w.project("Spring launch");
    let server = |name: &str, target: &str, projects: Vec<ProjectId>| McpServer { name: name.into(), target: target.into(), on: true, projects };
    let set = |servers: Vec<McpServer>| Command::NodeSetMcpServers(NodeSetMcpServers { node: None, place: Some(mac.clone()), servers });
    for (target, secret) in [
        ("https://user:hunter2@mcp.example/mcp", "hunter2"),
        ("https://ghp_t0ken123@mcp.example/mcp", "ghp_t0ken123"),
        ("http://user:hunter3@127.0.0.1:8080/mcp", "hunter3"),
        ("HTTPS://user:hunter4@mcp.example/mcp", "hunter4"),
        ("  Http://user:hunter5@mcp.example/mcp  ", "hunter5"),
        ("https://us%65r:hun%40ter6@mcp.example/mcp", "hun%40ter6"),
        ("https:///user:hunter7@mcp.example/mcp", "hunter7"),
        ("https://user:p@ss-hunter8@mcp.example/mcp?key=1", "ss-hunter8"),
        ("https://user:hunter9\\@mcp.example/mcp", "hunter9"),
        ("https://user:abc;hunter10@mcp.example/mcp", "abc;hunter10"),
        ("https://***@mcp.example/mcp", "never-there"),
        // As a URL parser reads them (WHATWG URL, the `url` crate): any run
        // of `/` and `\` after the scheme, none at all, and a tab or a line
        // break anywhere, dropped before it reads.
        ("https://\\/user:hunter11@mcp.example/mcp", "hunter11"),
        ("https:///\\/user:hunter12@mcp.example/mcp", "hunter12"),
        ("https://\t/user:hunter13@mcp.example/mcp", "hunter13"),
        ("https://\n/user:hunter14@mcp.example/mcp", "hunter14"),
        ("https:user:hunter15@mcp.example/mcp", "hunter15"),
        ("ht\ttps://user:hunter16@mcp.example/mcp", "hunter16"),
        ("https://\\/***@mcp.example/mcp", "never-there"),
    ] {
        for projects in [Vec::new(), vec![project.clone()]] {
            let scoped = !projects.is_empty();
            let refused = w.refused(w.member(), set(vec![server("github", "gh-mcp --stdio", Vec::new()), server("docs", target, projects)]));
            let Rejected::Invalid { reason } = &refused else { panic!("{target}: {refused:?}") };
            assert!(reason.contains("`docs`") && reason.contains("user name, token or password"), "{target} {scoped}: {reason}");
            assert!(!reason.contains(secret) && !refused.to_string().contains(secret), "{target}: the refusal repeats the secret: {reason}");
            assert!(reason.contains("***@mcp.example") || reason.contains("***@127.0.0.1"), "{target}: {reason}");
            assert!(place(&w, &mac).mcp_servers.is_empty(), "{target}: nothing kept");
        }
    }
    let kept = vec![
        server("query-key", "https://mcp.example/mcp?key=abc", Vec::new()),
        server("at-in-path", "https://mcp.example/@scope/mcp?by=a@b#c@d", Vec::new()),
        server("pg", "npx -y @modelcontextprotocol/server-postgres postgresql://user:pass@localhost/db", Vec::new()),
        server("scoped", "https://mcp.example/scoped", vec![project.clone()]),
    ];
    w.ok(w.member(), set(kept.clone()));
    assert_eq!(place(&w, &mac).mcp_servers, kept);
}

/// An MCP server's address a hub kept before credentials were refused
/// (written into the record as an older hub left it): read back with the
/// user part cut even before the hub starts, then cut at start on a place's
/// row and a paired node's (a revoked one's too) and a removed one's,
/// written again (a new revision and an event for a row shown, so each node
/// is sent its settings without it; the body alone for a removed one),
/// never said in an event. Command lines, clean addresses and the rest of
/// each server stay exactly as kept, and a skill cut beside it is counted
/// with it; a later start changes nothing, and a cut address given back is
/// refused.
#[test]
fn a_kept_credentialed_mcp_address_is_cut_at_start_and_never_read_back() {
    use pill_record::RecordStore;
    let dir = std::env::temp_dir().join(format!("pill-mcp-userinfo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let gone_place: PlaceId = made(&w.ok(w.member(), add("Old box", PlaceKind::Node, Where::Here)));
    let laptop = pair(&mut w, "My laptop", 0x7c);
    let old = pair(&mut w, "Old laptop", 0x7d);
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: old.clone() }));
    let project = w.project("Spring launch");

    let credentialed = [
        ("https://user:mcp-s3cret-a@mcp.example/mcp", "mcp-s3cret-a", "https://***@mcp.example/mcp"),
        ("HTTP://mcp-s3cret-b@127.0.0.1:8080/mcp", "mcp-s3cret-b", "HTTP://***@127.0.0.1:8080/mcp"),
        ("https:///user:mcp-s3cret-c@mcp.example/mcp?key=1", "mcp-s3cret-c", "https:///***@mcp.example/mcp?key=1"),
        // As a URL parser reads them: `\` for `/`, a tab dropped.
        ("https://\\/user:mcp-s3cret-d@mcp.example/mcp", "mcp-s3cret-d", "https://\\/***@mcp.example/mcp"),
        ("https://\t/user:mcp-s3cret-e@mcp.example/mcp", "mcp-s3cret-e", "https://\t/***@mcp.example/mcp"),
    ];
    let clean = ["https://mcp.example/mcp?key=abc", "gh-mcp --stdio", "npx -y @x/server-postgres postgresql://pg-user:pg-pass@localhost/db"];
    let secrets: Vec<&str> = credentialed.iter().map(|(_, secret, _)| *secret).collect();
    let kept = |scoped: bool| -> serde_json::Value {
        let mut servers: Vec<serde_json::Value> = credentialed
            .iter()
            .enumerate()
            .map(|(at, (target, _, _))| serde_json::json!({ "name": format!("remote-{at}"), "target": target, "on": at % 2 == 0 }))
            .collect();
        servers.extend(clean.iter().enumerate().map(|(at, target)| serde_json::json!({ "name": format!("clean-{at}"), "target": target, "on": true })));
        if scoped {
            servers[0]["projects"] = serde_json::json!([project.as_str()]);
        }
        serde_json::Value::Array(servers)
    };
    let skill = serde_json::json!([{ "name": "kit", "from": "https://user:skill-s3cret@git.example/kit.git", "on": true }]);

    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_place SET body = json_set(body, '$.mcp_servers', json(?)) WHERE id = ?", [kept(true).to_string(), mac.to_string()]).unwrap();
    raw.execute("UPDATE r_node SET body = json_set(body, '$.mcp_servers', json(?), '$.skills', json(?)) WHERE id = ?", [kept(false).to_string(), skill.to_string(), laptop.to_string()]).unwrap();
    raw.execute("UPDATE r_node SET body = json_set(body, '$.mcp_servers', json(?)) WHERE id = ?", [kept(false).to_string(), old.to_string()]).unwrap();
    raw.execute("UPDATE r_place SET gone = 1, body = json_set(body, '$.mcp_servers', json(?)) WHERE id = ?", [kept(false).to_string(), gone_place.to_string()]).unwrap();
    let row = |table: &str, id: &str| -> (i64, String) { raw.query_row(&format!("SELECT rev, body FROM {table} WHERE id = ?"), [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap() };
    assert!(row("r_place", mac.as_str()).1.contains("mcp-s3cret-a"), "kept as an older hub left it");
    let gone_before = row("r_place", gone_place.as_str());
    let revs = |w: &World| (place(w, &mac).rev, w.store.find::<Node>(laptop.as_str()).unwrap().unwrap().rev, w.store.find::<Node>(old.as_str()).unwrap().unwrap().rev);
    let before = revs(&w);

    let read_back = |w: &World| -> Vec<String> {
        let place_row = place(w, &mac);
        let nodes: Vec<Node> = [&laptop, &old].iter().map(|id| w.store.find::<Node>(id.as_str()).unwrap().unwrap()).collect();
        let (_, core) = w.store.rows_in(SyncCollection::Core).unwrap();
        let changes = w.store.changes_since(SyncCollection::Core, Revision(0)).unwrap();
        vec![
            serde_json::to_string(&place_row).unwrap(),
            serde_json::to_string(&nodes).unwrap(),
            serde_json::to_string(&core).unwrap(),
            serde_json::to_string(&changes).unwrap(),
            format!("{place_row:?} {nodes:?}"),
        ]
    };
    for said in read_back(&w) {
        for secret in &secrets {
            assert!(!said.contains(secret), "{secret} read back before the start: {said}");
        }
    }

    let start = w.hub(started()).unwrap();
    let after = revs(&w);
    assert!(after.0 > before.0 && after.1 > before.1 && after.2 > before.2, "each row written again: {before:?} -> {after:?}");
    let scrubbed: Vec<&Event> = start.events.iter().filter(|e| e.kind == EventKind::NodeToolsSet).collect();
    assert_eq!(scrubbed.len(), 3, "{:?}", start.events);
    let mut counts: Vec<(String, u64)> = scrubbed.iter().map(|e| (e.detail["set"].as_str().unwrap().to_owned(), e.detail["scrubbed"].as_u64().unwrap())).collect();
    counts.sort();
    assert_eq!(counts, [("mcp_servers".to_owned(), 5), ("mcp_servers".to_owned(), 5), ("skills_and_mcp_servers".to_owned(), 6)]);
    for event in &scrubbed {
        for secret in secrets.iter().chain(&["skill-s3cret"]) {
            assert!(!event.detail.to_string().contains(secret));
        }
    }
    for (table, id) in [("r_place", mac.as_str()), ("r_node", laptop.as_str()), ("r_node", old.as_str()), ("r_place", gone_place.as_str())] {
        let stored = row(table, id).1;
        for secret in secrets.iter().chain(&["skill-s3cret"]) {
            assert!(!stored.contains(secret), "{table} {id} keeps {secret}: {stored}");
        }
        assert!(stored.contains("pg-pass"), "{table} {id}: a command line is the server's own: {stored}");
    }
    let gone_after = row("r_place", gone_place.as_str());
    assert_eq!(gone_after.0, gone_before.0, "a removed row's revision as it was");
    let expect = |scoped: bool| -> Vec<McpServer> {
        let mut servers: Vec<McpServer> = credentialed
            .iter()
            .enumerate()
            .map(|(at, (_, _, said))| McpServer { name: format!("remote-{at}"), target: (*said).into(), on: at % 2 == 0, projects: Vec::new() })
            .collect();
        servers.extend(clean.iter().enumerate().map(|(at, target)| McpServer { name: format!("clean-{at}"), target: (*target).into(), on: true, projects: Vec::new() }));
        if scoped {
            servers[0].projects = vec![project.clone()];
        }
        servers
    };
    assert_eq!(place(&w, &mac).mcp_servers, expect(true), "cut, the rest as kept");
    for node in [&laptop, &old] {
        assert_eq!(w.store.find::<Node>(node.as_str()).unwrap().unwrap().mcp_servers, expect(false));
    }
    let gone: serde_json::Value = serde_json::from_str(&gone_after.1).unwrap();
    let gone_targets: Vec<&str> = gone["mcp_servers"].as_array().unwrap().iter().map(|s| s["target"].as_str().unwrap()).collect();
    assert_eq!(gone_targets, expect(false).iter().map(|s| s.target.as_str()).collect::<Vec<_>>());
    for said in read_back(&w) {
        for secret in &secrets {
            assert!(!said.contains(secret), "{secret} read back: {said}");
        }
    }

    // A later start changes nothing; a cut address given back is refused,
    // the rest set as before.
    w.hub(started()).unwrap();
    assert_eq!(revs(&w), after, "once is enough");
    assert_eq!(row("r_place", gone_place.as_str()), gone_after);
    let refused = w.refused(w.member(), Command::NodeSetMcpServers(NodeSetMcpServers { node: None, place: Some(mac.clone()), servers: expect(true) }));
    assert!(refused.to_string().contains("`remote-0`") && refused.to_string().contains("user name, token or password"), "{refused}");
    let clean_only: Vec<McpServer> = expect(true).into_iter().filter(|s| s.name.starts_with("clean-")).collect();
    w.ok(w.member(), Command::NodeSetMcpServers(NodeSetMcpServers { node: None, place: Some(mac.clone()), servers: clean_only.clone() }));
    assert_eq!(place(&w, &mac).mcp_servers, clean_only);
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread proposing a machine's MCP servers with an address holding a
/// user name, token or password is refused at once, as the member would
/// be, and nothing is asked; a clean proposal is still asked. An ask an
/// older hub raised before such addresses were refused keeps them whole,
/// in its command and the words the member is shown, there as an older
/// hub's `plain::say` said them (a tab or a line break one space, a brace a
/// space): the hub's
/// start cuts each (the open one written again, the removed one's body
/// alone), and the member's yes to the cut one is refused, the machine's
/// servers as they were.
#[test]
fn a_credentialed_mcp_address_is_never_proposed_and_an_asks_is_cut_at_start() {
    use pill_record::RecordStore;
    let dir = std::env::temp_dir().join(format!("pill-mcp-userinfo-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let talk = w.thread(None, "Assistant");
    hub_says(&mut w, &talk, "Set the machine up");
    w.ok(Actor::Hub, wants(&talk));
    let asks = |w: &World| w.store.all::<Ask>().unwrap().len();
    let had = asks(&w);
    let server = |name: &str, target: &str| McpServer { name: name.into(), target: target.into(), on: true, projects: Vec::new() };
    let propose = |servers: Vec<McpServer>| Command::NodeSetMcpServers(NodeSetMcpServers { node: None, place: Some(mac.clone()), servers });
    for (target, secret) in [("https://user:pass-a@mcp.example/mcp", "pass-a"), ("HTTP://pass-b@127.0.0.1:9/mcp", "pass-b"), ("https://***@mcp.example/mcp", "never-there")] {
        let refused = w.refused(World::agent(&talk), propose(vec![server("clean", "gh-mcp --stdio"), server("private", target)]));
        let said = refused.to_string();
        assert!(said.contains("`private`") && said.contains("user name, token or password"), "{target}: {said}");
        assert!(!said.contains(secret), "{target}: never repeated: {said}");
        assert_eq!(asks(&w), had, "{target}: nothing asked");
    }
    // Raised now with clean addresses, then made as an older hub kept them.
    let mut raised = Vec::new();
    for _ in 0..2 {
        let servers = vec![server("remote", "https://cred-m.example/mcp"), server("pg", "pg-mcp postgresql://cred-p.example/db")];
        match w.ok(World::agent(&talk), propose(servers)).output {
            Output::Raised { ask } => raised.push(ask.id),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(asks(&w), had + 2, "a clean proposal is asked");
    let (open, removed) = (raised[0].clone(), raised[1].clone());
    let raw = rusqlite::Connection::open(&path).unwrap();
    let body = |id: &AskId| -> String { raw.query_row("SELECT body FROM r_ask WHERE id = ?", [id.as_str()], |r| r.get(0)).unwrap() };
    let rev = |id: &AskId| -> i64 { raw.query_row("SELECT rev FROM r_ask WHERE id = ?", [id.as_str()], |r| r.get(0)).unwrap() };
    // As an older hub kept them: the command's addresses whole, a tab, a
    // line break or a brace in some, and the words the member is shown
    // (what is now, what would be, a block) as `plain::say` said them,
    // each run of white space one space and a brace a space.
    let kept_servers = [
        ("remote", "https://u:mtok1@cred-m.example/mcp", "https://u:mtok1@cred-m.example/mcp", "https://***@cred-m.example/mcp"),
        ("tab", "https://\t/user:mtok2@cred-t.example/mcp", "https:// /user:mtok2@cred-t.example/mcp", "https:// /***@cred-t.example/mcp"),
        ("lf", "https://\n/user:mtok3@cred-n.example/mcp", "https:// /user:mtok3@cred-n.example/mcp", "https:// /***@cred-n.example/mcp"),
        ("crlf", "https://\r\n/user:mtok4@cred-r.example/mcp", "https:// /user:mtok4@cred-r.example/mcp", "https:// /***@cred-r.example/mcp"),
        ("split", "https://us\ter:mc\nmtok5@cred-s.example/mcp", "https://us er:mc mtok5@cred-s.example/mcp", "https://***@cred-s.example/mcp"),
        ("brace", "https://u:a{b}mtok6@cred-b.example/mcp", "https://u:a b mtok6@cred-b.example/mcp", "https://***@cred-b.example/mcp"),
    ];
    let secrets = ["mtok1", "mtok2", "mtok3", "mtok4", "mtok5", "mtok6"];
    let shown = |pick: fn(&(&'static str, &'static str, &'static str, &'static str)) -> &'static str| -> String {
        kept_servers.iter().map(|s| format!("{} at {}", s.0, pick(s))).collect::<Vec<_>>().join(", ") + ", pg at pg-mcp postgresql://cred-p.example/db"
    };
    for id in [&open, &removed] {
        let mut kept: serde_json::Value = serde_json::from_str(&body(id)).unwrap();
        let servers: Vec<serde_json::Value> = kept_servers
            .iter()
            .map(|(name, whole, _, _)| serde_json::json!({"name": name, "target": whole, "on": true}))
            .chain([serde_json::json!({"name": "pg", "target": "pg-mcp postgresql://cred-p.example/db", "on": true})])
            .collect();
        kept["parts"][0]["spec"]["of"]["command"]["args"]["servers"] = serde_json::Value::Array(servers);
        kept["parts"][0]["spec"]["before"] = serde_json::json!(shown(|s| s.2));
        kept["parts"][0]["spec"]["after"] = serde_json::json!(format!("only {}", shown(|s| s.2)));
        kept["parts"][0]["blocks"] = serde_json::json!([{"kind": "code", "title": "MCP servers", "text": shown(|s| s.2)}]);
        let kept = kept.to_string();
        for secret in secrets {
            assert!(kept.contains(secret), "{secret}: {kept}");
        }
        raw.execute("UPDATE r_ask SET body = ? WHERE id = ?", [kept, id.to_string()]).unwrap();
    }
    raw.execute("UPDATE r_ask SET gone = 1 WHERE id = ?", [removed.as_str()]).unwrap();
    let open_rev = rev(&open);
    let removed_rev = rev(&removed);

    let cut = w.hub(started()).unwrap();
    let updated: Vec<&Event> = cut.events.iter().filter(|e| e.kind == EventKind::AskUpdated).collect();
    assert_eq!(updated.len(), 1, "{:?}", cut.events);
    let all: Vec<String> = raw.prepare("SELECT body FROM r_ask").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    for kept in &all {
        for secret in secrets {
            assert!(!kept.contains(secret), "{secret} kept in r_ask: {kept}");
        }
    }
    assert!(rev(&open) > open_rev, "the open ask written again");
    assert_eq!(rev(&removed), removed_rev, "the removed one's body alone");
    let cut_shown = shown(|s| s.3);
    for id in [&open, &removed] {
        let kept: serde_json::Value = serde_json::from_str(&body(id)).unwrap();
        let targets: Vec<&str> = kept["parts"][0]["spec"]["of"]["command"]["args"]["servers"].as_array().unwrap().iter().map(|s| s["target"].as_str().unwrap()).collect();
        let cut_targets: Vec<String> = kept_servers.iter().map(|s| pill_proto::userinfo::redact_mcp_target(s.1)).chain(["pg-mcp postgresql://cred-p.example/db".to_owned()]).collect();
        assert_eq!(targets, cut_targets, "{id}");
        assert_eq!(kept["parts"][0]["spec"]["before"], serde_json::json!(cut_shown), "{id}");
        assert_eq!(kept["parts"][0]["spec"]["after"], serde_json::json!(format!("only {cut_shown}")), "{id}");
        assert_eq!(kept["parts"][0]["blocks"][0]["text"], serde_json::json!(cut_shown), "{id}");
    }
    let ask = w.ask(&open);
    let Some(PartSpec::Change { of: Some(ChangeOf::Setting { command }), before, after }) = ask.parts.first().map(|p| p.spec.clone()) else { panic!("{ask:?}") };
    let Command::NodeSetMcpServers(set) = *command else { panic!() };
    let targets: Vec<&str> = set.servers.iter().map(|s| s.target.as_str()).collect();
    assert_eq!(targets[0], "https://***@cred-m.example/mcp");
    assert_eq!(targets[1], "https://\t/***@cred-t.example/mcp");
    assert_eq!(targets[4], "https://***@cred-s.example/mcp");
    assert_eq!(targets.last(), Some(&"pg-mcp postgresql://cred-p.example/db"));
    assert!(before.contains("https://***@cred-m.example/mcp") && before.contains("https:// /***@cred-t.example/mcp"), "{before}");
    assert!(after.contains("https://***@cred-b.example/mcp"), "{after}");
    let changes = w.store.changes_since(SyncCollection::Open, Revision(0)).unwrap();
    for said in [serde_json::to_string(&ask).unwrap(), serde_json::to_string(&changes).unwrap(), updated[0].detail.to_string()] {
        for secret in secrets {
            assert!(!said.contains(secret), "{secret} read back: {said}");
        }
    }
    // The yes to the cut one is refused; the machine's servers as they were.
    let servers = place(&w, &mac).mcp_servers;
    let yes = Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: open.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None });
    let refused = w.refused(w.member(), yes).to_string();
    assert!(refused.contains("`remote`") && refused.contains("user name, token or password"), "{refused}");
    assert_eq!(place(&w, &mac).mcp_servers, servers);
    // A later start changes nothing.
    let bodies = (body(&open), body(&removed), rev(&open), rev(&removed));
    let again = w.hub(started()).unwrap();
    assert!(!again.events.iter().any(|e| e.kind == EventKind::AskUpdated), "{:?}", again.events);
    assert_eq!((body(&open), body(&removed), rev(&open), rev(&removed)), bodies, "once is enough");
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An ask raised since braces are said as written keeps a credentialed
/// address's braces in its words while folding its white space (a tab one
/// space): the hub's start finds that shape too and cuts it, in the
/// command, the words the member is shown and its blocks alike.
#[test]
fn a_credentialed_mcp_address_said_with_its_braces_is_cut_at_start() {
    let dir = std::env::temp_dir().join(format!("pill-mcp-userinfo-braces-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac: PlaceId = made(&w.ok(w.member(), add("This Mac", PlaceKind::Node, Where::Here)));
    let talk = w.thread(None, "Assistant");
    hub_says(&mut w, &talk, "Set the machine up");
    w.ok(Actor::Hub, wants(&talk));
    let server = |name: &str, target: &str| McpServer { name: name.into(), target: target.into(), on: true, projects: Vec::new() };
    let propose = |servers: Vec<McpServer>| Command::NodeSetMcpServers(NodeSetMcpServers { node: None, place: Some(mac.clone()), servers });
    let ask = match w.ok(World::agent(&talk), propose(vec![server("remote", "https://cred-nb.example/mcp")])).output {
        Output::Raised { ask } => ask.id,
        other => panic!("{other:?}"),
    };
    let raw = rusqlite::Connection::open(&path).unwrap();
    let body = || -> String { raw.query_row("SELECT body FROM r_ask WHERE id = ?", [ask.as_str()], |r| r.get(0)).unwrap() };
    // As this hub keeps it: the command's address whole, and the words
    // with each run of white space one space and the braces kept.
    let whole = "https://us\ter:a{b}mtok7@cred-nb.example/mcp";
    let said = "https://us er:a{b}mtok7@cred-nb.example/mcp";
    let mut kept: serde_json::Value = serde_json::from_str(&body()).unwrap();
    kept["parts"][0]["spec"]["of"]["command"]["args"]["servers"] = serde_json::json!([{"name": "remote", "target": whole, "on": true}]);
    kept["parts"][0]["spec"]["before"] = serde_json::json!("none");
    kept["parts"][0]["spec"]["after"] = serde_json::json!(format!("only remote at {said}"));
    kept["parts"][0]["blocks"] = serde_json::json!([{"kind": "code", "title": "MCP servers", "text": format!("remote at {said}")}]);
    let kept = kept.to_string();
    assert!(kept.contains("a{b}mtok7"), "{kept}");
    raw.execute("UPDATE r_ask SET body = ? WHERE id = ?", [kept, ask.to_string()]).unwrap();

    let cut = w.hub(started()).unwrap();
    assert_eq!(cut.events.iter().filter(|e| e.kind == EventKind::AskUpdated).count(), 1, "{:?}", cut.events);
    let kept = body();
    assert!(!kept.contains("mtok7"), "mtok7 kept in r_ask: {kept}");
    let kept: serde_json::Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept["parts"][0]["spec"]["of"]["command"]["args"]["servers"][0]["target"], serde_json::json!(pill_proto::userinfo::redact_mcp_target(whole)));
    assert_eq!(kept["parts"][0]["spec"]["after"], serde_json::json!("only remote at https://***@cred-nb.example/mcp"));
    assert_eq!(kept["parts"][0]["blocks"][0]["text"], serde_json::json!("remote at https://***@cred-nb.example/mcp"));
    let read = serde_json::to_string(&w.ask(&ask)).unwrap();
    assert!(!read.contains("mtok7"), "read back: {read}");
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A made-up JWT that says it is a sandbox's own token (`"type":"box-scoped"`),
/// and one that says it is a program's.
const BOX_JWT: &str = concat!("eyJhbGciOiJIUzI1NiJ9", ".", "eyJ0eXBlIjoiYm94LXNjb3BlZCJ9", ".", "c2lnbmF0dXJl");
const OTHER_JWT: &str = concat!("eyJhbGciOiJIUzI1NiJ9", ".", "eyJzdWIiOiIxIn0", ".", "c2lnbmF0dXJl");

/// The keys an earlier hub kept in jobs, cut as the hub starts: in an ended
/// job's row and in its events, never in what a job yet to run runs; a clean
/// row is not written, and the next start writes nothing.
#[test]
fn a_links_key_an_earlier_hub_kept_in_a_job_is_cut_at_start() {
    use pill_record::RecordStore;
    let hub_id = "abcdefghijklmnopqrstuvwxyz234567";
    let (key, token) = ("pv-s3cr3t-key-01", "Q2FyZHNBcmVQdWJsaWNMaW5rAAAA-_BBBBCCCCDDDDEE");
    let holds = |text: &str| text.contains(key) || text.contains(token) || text.contains("pa55word") || text.contains("bx-s3cr3t") || text.contains(BOX_JWT);
    let dir = std::env::temp_dir().join(format!("pill-job-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let p = w.project("web");
    w.hive(&p);
    let worker = w.thread(Some(&p), "worker");
    w.hub(started()).unwrap();
    let job = |w: &mut World, n: usize, ends: Option<JobState>| -> JobId {
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: format!("make t{n}"), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: Some(false), node: None, folder: None, if_allowed: false };
        let id: JobId = made(&w.ok(World::agent(&worker), Command::JobStart(start)));
        let state = ends.unwrap_or(JobState::Running);
        w.hub(Command::HubJobState(JobStateSet { job: id.clone(), state, exit_code: None, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
        id
    };
    // Each as an earlier hub kept it: the row and its events, whole.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let kept = [
        (JobState::Done, format!("curl 'https://h/?_token={key}&x=1'"), "curl 'https://h/?_token=[redacted]&x=1'".to_owned()),
        (JobState::Failed, format!("open https%3A%2F%2Fh%3F%5Ftoken%3D{key}"), "open https%3A%2F%2Fh%3F%5Ftoken%3D[redacted]".to_owned()),
        (JobState::Stopped, format!("curl -O https://r/d/{hub_id}/{token}/a.zip"), format!("curl -O https://r/d/{hub_id}/[redacted]/a.zip")),
        (JobState::Done, format!(r#"echo '{{"u":"https:\/\/r\/d\/{hub_id}\/{token}"}}'"#), format!(r#"echo '{{"u":"https:\/\/r\/d\/{hub_id}\/[redacted]"}}'"#)),
        (JobState::Done, format!("u=https%3A%2F%2Fr%2Fd%2F{hub_id}%2F{token}"), format!("u=https%3A%2F%2Fr%2Fd%2F{hub_id}%2F[redacted]")),
        (JobState::Done, "git clone https://bot:pa55word@git.example/r".to_owned(), "git clone https://***@git.example/r".to_owned()),
        // A sandbox's own token: by its name, in either case, and alone.
        (JobState::Done, "ASCII_TOKEN=bx-s3cr3t-01 make".to_owned(), "ASCII_TOKEN=[redacted] make".to_owned()),
        (JobState::Failed, r#"{"ascii_token": "bx-s3cr3t-02"}"#.to_owned(), r#"{"ascii_token": "[redacted]"}"#.to_owned()),
        (JobState::Stopped, format!("curl -H 'authorization: bearer {BOX_JWT}' https://h/"), "curl -H 'authorization: bearer [redacted]' https://h/".to_owned()),
        // What opens a private preview, by its name, and a bearer's token.
        (JobState::Done, "curl -H 'X-Blaxel-Preview-Token: bx-s3cr3t-03' https://h/".to_owned(), "curl -H 'X-Blaxel-Preview-Token: [redacted]' https://h/".to_owned()),
        (JobState::Done, r#"{"x-daytona-preview-token": "bx-s3cr3t-04"}"#.to_owned(), r#"{"x-daytona-preview-token": "[redacted]"}"#.to_owned()),
        (JobState::Failed, "e2b-traffic-access-token: bx-s3cr3t-05".to_owned(), "e2b-traffic-access-token: [redacted]".to_owned()),
        (JobState::Done, "curl -b __Host-hsbx_ep=bx-s3cr3t-06 https://h/".to_owned(), "curl -b __Host-hsbx_ep=[redacted] https://h/".to_owned()),
        (JobState::Done, "curl -H 'Authorization: Bearer bx-s3cr3t-0Pq7Rw2' https://h/".to_owned(), "curl -H 'Authorization: Bearer [redacted]' https://h/".to_owned()),
        (JobState::Done, "curl -H 'Authorization: FlyV1 fm2_bx-s3cr3t-0Pq7,fm2_bx-s3cr3t-8Rw2' https://h/".to_owned(), "curl -H 'Authorization: FlyV1 [redacted]' https://h/".to_owned()),
    ];
    // A link's slashes each written their own way.
    let mixed = [("/", "%2F"), ("%2f", "/"), (r"\/", "%2f"), ("%2F", r"\/"), ("/", r"\/"), (r"\/", "/")]
        .map(|(before, after)| (JobState::Done, format!("u=r{before}d{after}{hub_id}/{token}"), format!("u=r{before}d{after}{hub_id}/[redacted]")));
    let kept: Vec<_> = kept.into_iter().chain(mixed).collect();
    let keep_as = |id: &JobId, command: &str| {
        raw.execute("UPDATE r_job SET body = json_set(body, '$.command', ?1, '$.log', ?1, '$.output_tail', ?1) WHERE id = ?2", rusqlite::params![command, id.as_str()]).unwrap();
        raw.execute("UPDATE events SET detail = json_set(detail, '$.command', ?1) WHERE row_id = ?2 AND kind = 'job.asked'", rusqlite::params![command, id.as_str()]).unwrap();
        raw.execute("UPDATE events SET detail = json_set(detail, '$.reason', ?1) WHERE row_id = ?2 AND kind = 'job.ended'", rusqlite::params![command, id.as_str()]).unwrap();
    };
    let mut ended = Vec::new();
    for (n, (state, whole, cut)) in kept.iter().enumerate() {
        let id = job(&mut w, n, Some(*state));
        keep_as(&id, whole);
        ended.push((id, cut));
    }
    let live = job(&mut w, 90, None);
    keep_as(&live, &kept[0].1);
    let clean = job(&mut w, 91, Some(JobState::Done));
    let near = job(&mut w, 92, Some(JobState::Done));
    keep_as(&near, &format!("ls /d/data https://h/?a@b && echo _token= $ASCII_TOKEN {OTHER_JWT} 'X-Blaxel-Preview-Token is missing; send an Authorization: Bearer header'"));
    let row = |w: &World, id: &JobId| w.store.find::<Job>(id.as_str()).unwrap().unwrap();
    // One let go of, as `retire` leaves it: only its events say its command.
    let retired = job(&mut w, 93, Some(JobState::Done));
    keep_as(&retired, &kept[2].1);
    raw.execute("UPDATE r_job SET gone = 1, body = json_object('id', id, 'thread', json_extract(body, '$.thread'), 'at', json_extract(body, '$.at'), 'state', 'done') WHERE id = ?1", [retired.as_str()]).unwrap();
    // One removed with its body whole.
    let removed = job(&mut w, 94, Some(JobState::Done));
    keep_as(&removed, &kept[0].1);
    raw.execute("UPDATE r_job SET gone = 1 WHERE id = ?1", [removed.as_str()]).unwrap();
    let untouched = (row(&w, &clean), row(&w, &near));
    let rev_before = w.store.revision();

    let at_start = w.hub(started()).unwrap();
    for (id, cut) in &ended {
        let row = row(&w, id);
        for said in [Some(&row.command), row.log.as_ref(), row.output_tail.as_ref()] {
            assert_eq!(said, Some(*cut));
        }
        assert!(row.rev > rev_before && row.rev <= w.store.revision(), "a screen holding it is sent it");
    }
    assert_eq!(row(&w, &live).command, kept[0].1, "a running job's command is what runs");
    assert_eq!((row(&w, &clean), row(&w, &near)), untouched, "a clean row is not written");
    let body: String = raw.query_row("SELECT body FROM r_job WHERE id = ?1", [removed.as_str()], |r| r.get(0)).unwrap();
    assert!(!holds(&body) && body.contains("[redacted]"), "{body}");
    let mut details = raw.prepare("SELECT detail FROM events").unwrap();
    for detail in details.query_map([], |r| r.get::<_, String>(0)).unwrap() {
        let detail = detail.unwrap();
        assert!(!holds(&detail), "{detail}");
    }
    assert!(at_start.events.iter().all(|e| e.row.kind != RowKind::Job), "no routine on a job's events is set off: {:?}", at_start.events);

    // Once is enough: the next start writes nothing and moves nothing.
    let rev = w.store.revision();
    assert!(w.hub(started()).unwrap().events.is_empty());
    assert_eq!(w.store.revision(), rev);
    // Its end cuts the one that was running.
    w.hub(Command::HubJobState(JobStateSet { job: live.clone(), state: JobState::Done, exit_code: Some(0), reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
    assert_eq!(row(&w, &live).command, kept[0].2);
    drop(details);
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An ended job's row this hub no longer reads as a job is cut as it is
/// kept, its revision moved with it, in its body and beside it.
#[test]
fn a_job_row_no_longer_read_is_cut_at_a_new_revision() {
    use pill_record::RecordStore;
    let dir = std::env::temp_dir().join(format!("pill-job-keys-unread-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    w.hub(started()).unwrap();
    let before = w.store.revision();
    let raw = rusqlite::Connection::open(&path).unwrap();
    let id = "job_01JD0000000000000000000001";
    raw.execute(
        "INSERT INTO r_job (id, rev, created_rev, gone, state, body) VALUES (?1, 1, 1, 0, 'done', json_object('id', ?1, 'state', 'done', 'command', 'curl https://h/?_token=pv-s3cr3t-key-01', 'rev', 1))",
        [id],
    )
    .unwrap();
    w.hub(started()).unwrap();
    let (rev, said, command): (i64, i64, String) =
        raw.query_row("SELECT rev, json_extract(body, '$.rev'), json_extract(body, '$.command') FROM r_job WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!(command, "curl https://h/?_token=[redacted]");
    assert!(rev == said && rev as u64 > before.0 && rev as u64 <= w.store.revision().0, "{rev} {said}");
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A record as an earlier hub may leave it: jobs whose rows and events keep
/// a link's key whole, written past the hub, and what a start cuts of them.
struct KeptKeys {
    w: World,
    raw: rusqlite::Connection,
    dir: std::path::PathBuf,
    worker: ThreadId,
    provider: SandboxProviderId,
}

/// A command with a preview's key in it, and as it is cut.
const WHOLE: &str = "curl 'https://h/?_token=pv-s3cr3t-key-01&x=1'";
const CUT: &str = "curl 'https://h/?_token=[redacted]&x=1'";

/// A start's mark of how far the jobs are cut: the rules' version, the
/// jobs' revision and the events' number.
type Mark = (i64, i64, i64);

/// The rules' version a start cuts by now.
const RULES: i64 = 3;

impl KeptKeys {
    fn new(name: &str) -> KeptKeys {
        let dir = std::env::temp_dir().join(format!("pill-job-keys-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("record.db");
        let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
        let add = SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None };
        w.ok(w.member(), Command::SandboxProviderAdd(add));
        let provider = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
        let project = w.project("web");
        w.hive(&project);
        let worker = w.thread(Some(&project), "worker");
        let raw = rusqlite::Connection::open(&path).unwrap();
        KeptKeys { w, raw, dir, worker, provider }
    }

    fn start(&mut self) -> Applied {
        self.w.hub(started()).unwrap()
    }

    /// Closes the record and opens it again, as a restarted hub does.
    fn reopen(&mut self) {
        self.w.store = pill_record::SqliteStore::open(self.dir.join("record.db")).unwrap();
    }

    fn queued(&mut self, n: usize) -> JobId {
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: self.worker.clone(), command: format!("make t{n}"), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: Some(false), node: None, folder: None, if_allowed: false };
        made(&self.w.ok(World::agent(&self.worker), Command::JobStart(start)))
    }

    fn say(&mut self, job: &JobId, state: JobState, placement: Option<JobPlacement>) -> Applied {
        self.w.hub(Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code: None, reason: None, placement, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap()
    }

    fn running(&mut self, n: usize) -> JobId {
        let job = self.queued(n);
        self.say(&job, JobState::Running, None);
        job
    }

    /// A job that ended, its row and events as a hub that cut nothing left
    /// them: at the revision and the numbers they have.
    fn ended_whole(&mut self, n: usize) -> JobId {
        let job = self.running(n);
        self.say(&job, JobState::Done, None);
        self.keep_whole(&job);
        job
    }

    fn keep_whole(&self, job: &JobId) {
        self.keep_end_whole(job);
        assert_eq!(self.raw.execute("UPDATE events SET detail = json_set(detail, '$.command', ?1) WHERE row_id = ?2 AND kind = 'job.asked'", [WHOLE, job.as_str()]).unwrap(), 1);
    }

    /// As [`KeptKeys::keep_whole`], of a job asked for before the last start
    /// (which cut what was said then) and ended since.
    fn keep_end_whole(&self, job: &JobId) {
        self.keep_row_whole(job);
        assert_eq!(self.raw.execute("UPDATE events SET detail = json_set(detail, '$.reason', ?1) WHERE row_id = ?2 AND kind = 'job.ended'", [WHOLE, job.as_str()]).unwrap(), 1);
    }

    fn keep_row_whole(&self, job: &JobId) {
        assert_eq!(self.raw.execute("UPDATE r_job SET body = json_set(body, '$.command', ?1, '$.log', ?1, '$.output_tail', ?1) WHERE id = ?2", [WHOLE, job.as_str()]).unwrap(), 1);
    }

    fn body(&self, job: &JobId) -> String {
        self.raw.query_row("SELECT body FROM r_job WHERE id = ?1", [job.as_str()], |r| r.get(0)).unwrap()
    }

    fn rev(&self, job: &JobId) -> i64 {
        self.raw.query_row("SELECT rev FROM r_job WHERE id = ?1", [job.as_str()], |r| r.get(0)).unwrap()
    }

    fn told(&self, job: &JobId) -> String {
        self.raw.query_row("SELECT group_concat(detail, ' ') FROM events WHERE row_id = ?1", [job.as_str()], |r| r.get(0)).unwrap()
    }

    /// Whether the job's row and all its events are cut, or all whole.
    #[track_caller]
    fn is_cut(&self, job: &JobId) -> bool {
        let (row, told) = (self.body(job), self.told(job));
        let cut = !row.contains("pv-s3cr3t");
        assert_eq!(cut, !told.contains("pv-s3cr3t"), "the row and the events alike: {row} {told}");
        assert!(!cut || (row.contains("[redacted]") && told.contains("[redacted]")), "{row} {told}");
        cut
    }

    fn mark(&self) -> Option<Mark> {
        use rusqlite::OptionalExtension;
        self.raw.query_row("SELECT rules_version, job_rev, event_seq FROM job_key_scrub", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().unwrap()
    }

    fn set_mark(&self, column: &str, to: i64) {
        assert_eq!(self.raw.execute(&format!("UPDATE job_key_scrub SET {column} = ?1"), [to]).unwrap(), 1);
    }

    /// How many jobs and jobs' events the next start would read.
    fn past_the_mark(&self) -> (i64, i64) {
        let (_, job_rev, event_seq) = self.mark().unwrap();
        let jobs = self.raw.query_row("SELECT COUNT(*) FROM r_job WHERE rev > ?1", [job_rev], |r| r.get(0)).unwrap();
        let events = self.raw.query_row("SELECT COUNT(*) FROM events WHERE seq > ?1 AND row_kind = 'job'", [event_seq], |r| r.get(0)).unwrap();
        (jobs, events)
    }
}

impl Drop for KeptKeys {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn says_it_cut(applied: &Applied) -> bool {
    applied.events.iter().any(|e| e.detail.get("job_keys_scrubbed").is_some())
}

/// The first start of a hub that keeps a mark reads every job there is and
/// notes how far; the next has none to read, writes nothing and says nothing,
/// and does not look again at what is before the mark.
#[test]
fn a_start_cuts_the_jobs_keys_once_and_the_next_reads_only_what_is_new() {
    let mut k = KeptKeys::new("once");
    let old: Vec<JobId> = (0..4).map(|n| k.ended_whole(n)).collect();
    // As a hub before the mark leaves it: no such table.
    k.raw.execute_batch("DROP TABLE job_key_scrub").unwrap();
    k.reopen();
    assert_eq!(k.mark(), None);

    assert!(says_it_cut(&k.start()));
    assert!(old.iter().all(|job| k.is_cut(job)));
    let at: i64 = k.raw.query_row("SELECT MAX(rev) FROM r_job", [], |r| r.get(0)).unwrap();
    let (rules, job_rev, event_seq) = k.mark().unwrap();
    assert_eq!((rules, job_rev), (RULES, at), "the rows it wrote itself are not read again");
    assert_eq!(k.past_the_mark(), (0, 0));

    // A clean start: nothing to read, nothing said, no revision taken.
    k.reopen();
    let rev = k.w.store.revision();
    assert!(k.start().events.is_empty());
    assert_eq!((k.w.store.revision(), k.past_the_mark()), (rev, (0, 0)));
    let after = k.mark().unwrap();
    assert!((after.0, after.1) == (RULES, at) && after.2 >= event_seq, "{after:?}");

    // What is before the mark is not read again, whatever it says.
    k.keep_whole(&old[0]);
    assert!(!says_it_cut(&k.start()));
    assert!(!k.is_cut(&old[0]));
}

/// A job queued or running as a start cuts the others keeps its command, and
/// however it goes after (its end, a stop before it ran, its removal), as a
/// hub that cuts nothing at an end leaves it, the next start cuts it: each is
/// a write past the mark.
#[test]
fn a_job_at_work_at_one_start_is_cut_at_the_next_once_it_is_over() {
    let mut k = KeptKeys::new("active");
    let (ends, stops, goes, stays) = (k.running(0), k.queued(1), k.running(2), k.running(3));
    for job in [&ends, &stops, &goes, &stays] {
        k.keep_row_whole(job);
    }
    let before = k.ended_whole(4);
    k.start();
    assert!(k.is_cut(&before));
    for job in [&ends, &stops, &goes, &stays] {
        assert!(k.body(job).contains(WHOLE), "what runs is its command");
        assert!(k.rev(job) <= k.mark().unwrap().1, "the premise: before the mark");
    }

    k.say(&ends, JobState::Failed, None);
    let member = k.w.member();
    k.w.ok(member, Command::JobStop(OnJob { job: stops.clone() }));
    for job in [&ends, &stops] {
        k.keep_end_whole(job);
    }
    // As `Ctx::remove` marks a row gone, its body as it was.
    let rev = k.w.store.revision().0 as i64;
    k.raw.execute("UPDATE r_job SET gone = 1, rev = ?1 WHERE id = ?2", rusqlite::params![rev, goes.as_str()]).unwrap();

    assert!(says_it_cut(&k.start()));
    for job in [&ends, &stops] {
        assert!(k.is_cut(job));
    }
    assert!(!k.body(&goes).contains("pv-s3cr3t"), "{}", k.body(&goes));
    assert!(k.body(&stays).contains(WHOLE));
    k.say(&stays, JobState::Done, None);
    let kept: serde_json::Value = serde_json::from_str(&k.body(&stays)).unwrap();
    assert_eq!(kept["command"], CUT);
}

/// A record given back to a hub from before the mark, which writes jobs and
/// events whole and leaves the mark as it was: the next start of this one
/// cuts them all, and reads none it had cut before.
#[test]
fn what_an_older_hub_writes_after_the_mark_is_cut_and_what_is_before_it_is_not_read() {
    let mut k = KeptKeys::new("rolled-back");
    let first = k.ended_whole(0);
    k.start();
    assert!(k.is_cut(&first));
    // A witness before the mark: found again only if it were read again.
    k.keep_whole(&first);
    let (mark, was) = (k.mark().unwrap(), k.rev(&first));
    let later: Vec<JobId> = (1..4).map(|n| k.ended_whole(n)).collect();
    assert_eq!(k.mark(), Some(mark), "nothing but a start moves it");
    assert!(later.iter().all(|job| k.rev(job) > mark.1 && !k.is_cut(job)));

    k.reopen();
    assert!(says_it_cut(&k.start()));
    assert!(later.iter().all(|job| k.is_cut(job)));
    assert!(!k.is_cut(&first), "not read again");
    assert_eq!(k.rev(&first), was);
}

/// A change that writes a job and says no event leaves the record's revision
/// as it was, so the next change writes at the revision that job has already.
/// The mark is never past what the history holds, so a job an older hub ends
/// at that very revision is still past it.
#[test]
fn a_job_written_again_at_a_revision_already_used_is_still_past_the_mark() {
    let mut k = KeptKeys::new("reused");
    let job = k.running(0);
    k.start();
    // It moved to a sandbox: written, with no event.
    let silent = k.say(&job, JobState::Running, Some(JobPlacement { provider: k.provider.clone(), reason: PlacementReason::Primary }));
    let used = k.rev(&job);
    assert!(silent.events.is_empty() && used as u64 > k.w.store.revision().0, "the premise: {used} {:?}", k.w.store.revision());
    assert!(k.start().events.is_empty(), "the premise: a start that takes no revision");
    assert!(k.mark().unwrap().1 < used, "{:?} {used}", k.mark());

    k.say(&job, JobState::Done, None);
    assert_eq!(k.rev(&job), used, "the premise: the same revision again");
    k.keep_end_whole(&job);
    assert!(says_it_cut(&k.start()));
    assert!(k.is_cut(&job));
}

/// The mark is taken only for what it says: made by other rules, or past the
/// end of the record's jobs or events (one put together from two copies), or
/// at no place in them, every job and event is read again.
#[test]
fn a_mark_of_other_rules_or_past_the_records_end_has_every_job_read_again() {
    let mut k = KeptKeys::new("stale-mark");
    let job = k.ended_whole(0);
    k.start();
    for (column, to) in [
        ("rules_version", 0),
        ("rules_version", RULES - 1),
        ("rules_version", RULES + 1),
        ("job_rev", 1_000_000),
        ("event_seq", 1_000_000),
        ("job_rev", -1),
        ("event_seq", -1),
    ] {
        k.keep_whole(&job);
        assert!(!says_it_cut(&k.start()), "the premise: before the mark, not read");
        assert!(!k.is_cut(&job), "the premise");
        k.set_mark(column, to);
        k.reopen();
        assert!(says_it_cut(&k.start()), "{column} {to}");
        assert!(k.is_cut(&job), "{column} {to}");
        let mark = k.mark().unwrap();
        assert!(mark.0 == RULES && (0..1_000_000).contains(&mark.1) && (0..1_000_000).contains(&mark.2), "{column} {to}: {mark:?}");
    }
}

/// A history that no longer reaches the mark's revision, though the jobs and
/// the events' numbers do: the hub would give revisions from before the mark
/// again, so every job and event is read again.
#[test]
fn a_mark_past_the_revision_the_history_reaches_has_every_job_read_again() {
    let mut k = KeptKeys::new("short-history");
    let job = k.ended_whole(0);
    k.start();
    let (_, job_rev, event_seq) = k.mark().unwrap();
    k.keep_whole(&job);
    assert!(k.raw.execute("UPDATE events SET rev = ?1 - 1 WHERE rev >= ?1", [job_rev]).unwrap() > 0);
    let newest = |sql: &str| k.raw.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert!(newest("SELECT MAX(rev) FROM r_job") >= job_rev && newest("SELECT MAX(seq) FROM events") >= event_seq, "the premise: only the history's revision falls short");

    k.reopen();
    assert!(says_it_cut(&k.start()));
    assert!(k.is_cut(&job));
    let reached = k.raw.query_row("SELECT MAX(rev) FROM events", [], |r| r.get::<_, i64>(0)).unwrap();
    assert!(k.mark().unwrap().1 <= reached, "{:?} {reached}", k.mark());
}

/// What a start by earlier rules did not look for, in jobs and events before
/// its mark, is cut by the first start that does; the next reads none of them
/// again. A sandbox's own token came with the second rules: its name with a
/// `=` after it the first did find, as they do a link's `_token=`, so none is
/// given that way here. What opens a private preview came with the third.
#[test]
fn what_earlier_rules_passed_over_is_cut_at_the_next_start() {
    let second = ["ASCII_TOKEN: bx-s3cr3t-01".to_owned(), r#"{"ascii_token": "bx-s3cr3t-02"}"#.to_owned(), format!("echo {BOX_JWT}")];
    let third = [
        "X-Blaxel-Preview-Token: bx-s3cr3t-03",
        r#"{"x-daytona-preview-token": "bx-s3cr3t-04"}"#,
        "e2b-traffic-access-token: bx-s3cr3t-05",
        "__Host-hsbx_ep=bx-s3cr3t-06",
        "Authorization: Bearer bx-s3cr3t-0Pq7Rw2",
    ]
    .map(str::to_owned);
    for (rules, kept) in [(1, &second[..]), (2, &third[..])] {
        let mut k = KeptKeys::new(&format!("rules-{rules}"));
        let jobs: Vec<JobId> = (0..kept.len()).map(|n| k.ended_whole(n)).collect();
        k.start();
        for (job, whole) in jobs.iter().zip(kept) {
            k.raw.execute("UPDATE r_job SET body = json_set(body, '$.command', ?1, '$.log', ?1, '$.output_tail', ?1) WHERE id = ?2", [whole.as_str(), job.as_str()]).unwrap();
            k.raw.execute("UPDATE events SET detail = json_set(detail, '$.command', ?1) WHERE row_id = ?2 AND kind = 'job.asked'", [whole.as_str(), job.as_str()]).unwrap();
            k.raw.execute("UPDATE events SET detail = json_set(detail, '$.reason', ?1) WHERE row_id = ?2 AND kind = 'job.ended'", [whole.as_str(), job.as_str()]).unwrap();
        }
        k.set_mark("rules_version", rules);

        k.reopen();
        assert!(says_it_cut(&k.start()), "{rules}");
        for job in &jobs {
            for said in [k.body(job), k.told(job)] {
                assert!(!said.contains("bx-s3cr3t") && !said.contains(BOX_JWT) && said.contains("[redacted]"), "{said}");
            }
        }
        assert_eq!((k.mark().unwrap().0, k.past_the_mark()), (RULES, (0, 0)));
        assert!(k.start().events.is_empty(), "{rules}");
    }
}
