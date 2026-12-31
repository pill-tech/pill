//! The node on the hub's own machine: the place that is the machine runs
//! its threads on that node, by its id. Switched off, no turn is sent to it
//! (the hub keeps running); switched on again, turns are. Its skills and
//! MCP servers reach it, and only it, in its settings.
//!
//! The hub's own node program here is a stand-in that only sleeps; the test
//! speaks for the node over the network with the id and key the hub made
//! for it.
//!
//! Run with `cargo test -p pill-hub --test nodes hub_node::`.

use crate::common;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use common::*;
use pill_proto::wire::{Applied, HubFrame, NodeFrame, StartTurn};
use serde_json::json;

const QUICK: Duration = Duration::from_secs(20);

async fn a_turn(node: &mut StandIn) -> StartTurn {
    tokio::time::timeout(
        QUICK,
        node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn in time")
}

/// No turn reaches the node for `quiet`; what else comes is answered.
async fn no_turn(node: &mut StandIn, quiet: Duration) {
    let until = Instant::now() + quiet;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) => panic!("a turn was sent where none may go: {}", turn.message.text),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) if why.contains("no frame in time") => return,
            Err(why) => panic!("the line closed: {why}"),
        }
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turning_off_the_node_on_the_hub_stops_turns_going_to_it() {
    let scratch = Scratch::new("hub-node");
    let sleeper = scratch.dir.join("sleeper.sh");
    std::fs::write(&sleeper, "#!/bin/sh\nexec sleep 3600\n").unwrap();
    std::fs::set_permissions(&sleeper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", sleeper.to_str().unwrap())]);
    let folder = hub.data.join("local-node");
    let id = wait("the hub's own node's id", QUICK, || std::fs::read_to_string(folder.join("id")).ok()).trim().to_owned();
    let key = std::fs::read_to_string(folder.join("key")).unwrap().trim().to_owned();
    let mut client = hub.client();
    client.harness("a-harness");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;

    // On, with no place made for the machine yet: it runs threads as any
    // node does.
    let thread = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let first = a_turn(&mut node).await;
    assert_eq!(first.message.text, "Count the files");
    assert_eq!(first.keep_warm, pill_proto::wire::KeepWarm::Off, "a regular thread's session is not pinned warm on its node");
    assert_eq!(first.idle_priority, pill_proto::wire::IdlePriority::Normal, "a member's Discussion is not background work");

    // Off: the machine's place is made, off, naming this node. A new
    // thread's turn is not sent to it.
    client.done("workspace.set_hub_node", json!({ "on": false }));
    let off = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": off, "text": "Not while it is off" }));
    no_turn(&mut node, Duration::from_secs(4)).await;

    // On again: a new thread's turn runs on it, at its place.
    client.done("workspace.set_hub_node", json!({ "on": true }));
    let on = client.created("thread.create", json!({ "title": "Third", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": on, "text": "Now it is on" }));
    let third = tokio::time::timeout(
        QUICK,
        node.until("the third thread's turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.message.text == "Now it is on" => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("the turn in time");
    assert_eq!(third.message.text, "Now it is on");

    // Its skills, set for the node, are the place's, and reach it in its
    // settings.
    client.done(
        "node.set_skills",
        json!({ "node": id, "skills": [{ "name": "clean-copy", "from": "~/skills/clean-copy", "on": true }] }),
    );
    let settings = tokio::time::timeout(
        QUICK,
        node.until("settings with its skills", |frame| match frame {
            HubFrame::Settings(settings) if !settings.skills.is_empty() => Some(settings.clone()),
            _ => None,
        }),
    )
    .await
    .expect("its settings in time");
    assert_eq!(settings.skills[0].name, "clean-copy");
}

/// A helper's turn is ranked background work on its node
/// (`StartTurn::idle_priority` low), so its parked session goes before any
/// open Discussion's; its parent Discussion's is not.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_turn_is_ranked_low_and_its_discussions_normal() {
    use pill_proto::wire::IdlePriority;
    let scratch = Scratch::new("hub-node-idle-rank");
    let sleeper = scratch.dir.join("sleeper.sh");
    std::fs::write(&sleeper, "#!/bin/sh\nexec sleep 3600\n").unwrap();
    std::fs::set_permissions(&sleeper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", sleeper.to_str().unwrap())]);
    let folder = hub.data.join("local-node");
    let id = wait("the hub's own node's id", QUICK, || std::fs::read_to_string(folder.join("id")).ok()).trim().to_owned();
    let key = std::fs::read_to_string(folder.join("key")).unwrap().trim().to_owned();
    let mut client = hub.client();
    client.harness("a-harness");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;

    let discussion = client.created("thread.create", json!({ "title": "A Discussion", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": discussion, "text": "Plan the launch" }));
    let first = a_turn(&mut node).await;
    assert_eq!(first.thread.as_str(), discussion);
    assert_eq!(first.idle_priority, IdlePriority::Normal, "the member's Discussion");

    let helper = client.created(
        "thread.create",
        json!({ "title": "Looks a thing up", "harness": "a-harness", "parent": { "thread": discussion, "as": "helper" } }),
    );
    client.done("thread.send", json!({ "thread": helper, "text": "Look the dates up" }));
    let turn = tokio::time::timeout(
        QUICK,
        node.until("the helper's turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.message.text == "Look the dates up" => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("the helper's turn in time");
    assert_eq!(turn.thread.as_str(), helper);
    assert_eq!(turn.idle_priority, IdlePriority::Low, "a helper is background work on its node");
    assert_eq!(turn.keep_warm, pill_proto::wire::KeepWarm::Off, "and is not pinned warm");
}

/// A hub started with no folder of harness defaults offers those that ship
/// inside it, Antigravity and Gemini among them. So a subscription either
/// holds is added on a fresh install, and the node it is held on is sent
/// where each harness reads its MCP servers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_hub_offers_the_shipped_harnesses_and_takes_antigravity_and_gemini_subscriptions() {
    let scratch = Scratch::new("shipped-harnesses");
    // Empty: as if not set, the default of an installed hub.
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESSES", "")]);
    let mut client = hub.client();
    let rows = client.get("rows", json!({ "kind": "harness" }));
    let names: Vec<&str> = rows.as_array().unwrap().iter().filter_map(|row| row["row"]["name"].as_str()).collect();
    for harness in ["antigravity", "claude-code", "codex", "muse", "opencode"] {
        assert!(names.contains(&harness), "{harness} is offered: {names:?}");
    }
    assert!(!names.contains(&"acp.gemini"), "Gemini CLI is no longer offered: {names:?}");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    // One account per provider.
    for (account, provider) in [("Antigravity Pro", "google"), ("Gemini Pro", "gemini")] {
        client.done(
            "account.add",
            json!({
                "name": account, "provider": provider, "kind": "sign_in", "plan": "Pro", "format": "openai",
                "address": "https://cloudcode-pa.googleapis.com",
            }),
        );
    }
    let accounts = client.get("rows", json!({ "kind": "account" }));
    assert_eq!(accounts.as_array().map(Vec::len), Some(2), "{accounts}");

    client.done("node.set_mcp_servers", json!({ "node": laptop, "servers": [{ "name": "github", "target": "gh-mcp --stdio", "on": true }] }));
    let settings = tokio::time::timeout(
        QUICK,
        node.until("settings with its MCP servers", |frame| match frame {
            HubFrame::Settings(settings) if !settings.mcp_servers.is_empty() => Some(settings.clone()),
            _ => None,
        }),
    )
    .await
    .expect("its settings in time");
    let antigravity = settings.harnesses.iter().find(|table| table.harness == "antigravity").expect("antigravity's settings");
    let mcp = antigravity.tools.as_ref().and_then(|tools| tools.mcp.as_ref()).expect("where antigravity reads MCP servers");
    assert_eq!((mcp.path.as_str(), mcp.at.as_str()), ("{home}/.gemini/config/mcp_config.json", "mcpServers"));
    // Antigravity lives in its own folder inside the node's, never in ~/.gemini.
    let home = antigravity.home.as_ref().expect("antigravity's home");
    assert_eq!(home.env.get("GEMINI_HOME").map(String::as_str), Some("{home}/.gemini"));
    assert!(settings.harnesses.iter().all(|table| table.harness != "acp.gemini"), "no Gemini CLI settings");
}

/// Once a second machine pairs, the hub's own machine is a place too
/// (`This machine`, as many at once as a paired machine of its size, the
/// next machine taking what it has no room for): both run threads, and the
/// hub's own is not starved.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hubs_own_machine_keeps_running_threads_beside_a_paired_one() {
    let scratch = Scratch::new("hub-and-studio");
    let sleeper = scratch.dir.join("sleeper.sh");
    std::fs::write(&sleeper, "#!/bin/sh\nexec sleep 3600\n").unwrap();
    std::fs::set_permissions(&sleeper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LOCAL_NODE", sleeper.to_str().unwrap())]);
    let folder = hub.data.join("local-node");
    let local = wait("the hub's own node's id", QUICK, || std::fs::read_to_string(folder.join("id")).ok()).trim().to_owned();
    let local_key = std::fs::read_to_string(folder.join("key")).unwrap().trim().to_owned();
    let mut client = hub.client();
    client.harness("a-harness");
    let (mut here, _) = StandIn::welcomed(&hub.address(), &local, &local_key).await;
    let (studio, studio_key) = hub.pair("Studio");
    let (mut there, _) = StandIn::welcomed(&hub.address(), &studio, &studio_key).await;

    let places = client.get("rows", json!({ "kind": "place" }));
    let of = |node: &str| -> Vec<serde_json::Value> {
        places.as_array().unwrap().iter().map(|row| row["row"].clone()).filter(|row| row["node"].as_str() == Some(node)).collect()
    };
    let mine = of(&local);
    assert_eq!(mine.len(), 1, "the hub's machine is a place: {places}");
    assert_eq!((mine[0]["name"].as_str(), mine[0]["where"].as_str()), (Some("This machine"), Some("here")), "{places}");
    assert_eq!((mine[0]["at_once"].as_u64(), mine[0]["when_full"]["then"].as_str()), (Some(8), Some("next")), "{places}");
    assert_eq!(of(&studio).len(), 1, "{places}");

    // One more thread than a place runs at once: the first place fills,
    // the next takes the rest. Both machines run threads.
    for n in 0..9 {
        let thread = client.created("thread.create", json!({ "title": format!("Thread {n}"), "harness": "a-harness" }));
        client.done("thread.send", json!({ "thread": thread, "text": format!("Job {n}") }));
    }
    let (a, b) = tokio::join!(a_turn(&mut here), a_turn(&mut there));
    assert!(a.message.text.starts_with("Job ") && b.message.text.starts_with("Job "), "{} / {}", a.message.text, b.message.text);
}

fn place_of(places: &serde_json::Value, node: &str) -> serde_json::Value {
    let own: Vec<serde_json::Value> = places.as_array().unwrap().iter().map(|row| row["row"].clone()).filter(|row| row["node"].as_str() == Some(node)).collect();
    assert_eq!(own.len(), 1, "a place of its own: {places}");
    own[0].clone()
}

/// A paired machine's own place, made by the hub, does not hold a thread
/// to that machine while it is away: with another place its project
/// offers online, the thread runs there, and its row says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_away_machine_does_not_keep_a_thread_from_another_its_project_offers() {
    let scratch = Scratch::new("away-machine");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (away, _) = hub.pair("Away laptop");
    let (online, online_key) = hub.pair("Online desktop");
    let places = client.get("rows", json!({ "kind": "place" }));
    let (away_place, online_place) = (place_of(&places, &away), place_of(&places, &online));
    assert_eq!((away_place["at_once"].as_u64(), away_place["when_full"]["then"].as_str()), (Some(8), Some("next")));
    assert_eq!(away_place["auto_node"], true);
    // The project offers the away laptop first: the record puts its
    // thread there.
    let project = client.created("project.create", json!({ "name": "Spring launch" }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": away_place["id"], "on": true }, { "place": online_place["id"], "on": true }] }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &online, &online_key).await;

    let thread = client.created("thread.create", json!({ "title": "Tidy", "project": project, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Tidy the notes" }));
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.message.text, "Tidy the notes");
    // It runs at the desktop's place: the record says so, so the place it
    // left has its room back and this one counts it.
    let row = wait("the thread at the desktop's place", QUICK, || {
        let row = client.get("row", json!({ "kind": "thread", "id": thread }))["row"].clone();
        (row["place"] == online_place["id"]).then_some(row)
    });
    assert_eq!(row["node"].as_str(), Some(online.as_str()), "{row}");
}

/// A thread its project keeps to the away machine's place never spills
/// onto another connected machine: it waits for its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_kept_to_an_away_machine_by_its_project_waits_for_it() {
    let scratch = Scratch::new("kept-away");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (away, _) = hub.pair("Away laptop");
    let (online, online_key) = hub.pair("Online desktop");
    let places = client.get("rows", json!({ "kind": "place" }));
    let away_place = place_of(&places, &away);
    place_of(&places, &online);
    let project = client.created("project.create", json!({ "name": "Laptop work" }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": away_place["id"], "on": true }] }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &online, &online_key).await;

    let thread = client.created("thread.create", json!({ "title": "Laptop only", "project": project, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Only on the laptop" }));
    no_turn(&mut node, Duration::from_secs(4)).await;
    let row = client.get("row", json!({ "kind": "thread", "id": thread }))["row"].clone();
    assert_eq!(row["place"], away_place["id"], "{row}");
}

/// The thread's row once `done` says so, the node answered and never sent
/// a turn meanwhile.
async fn row_once(node: &mut StandIn, client: &mut Client, thread: &str, what: &str, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let deadline = Instant::now() + QUICK;
    loop {
        no_turn(node, Duration::from_millis(250)).await;
        let (row, _) = client.thread(thread);
        if done(&row) {
            return row;
        }
        assert!(Instant::now() < deadline, "waited {QUICK:?} for {what}: {row}");
    }
}

/// Antigravity left on API by an older `gemini: api_only` route has no
/// provider that can serve it: its turn is refused, the thread is not left
/// running and its message stays queued. Retried (another harness's auth
/// changed), it is refused again the same way, never stranded running.
/// Set to its account, the message runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_turn_refused_again_is_never_left_running_and_runs_once_its_account_is_chosen() {
    let scratch = Scratch::new("refused-again");
    let mut hub = HubProcess::start(&scratch.dir, &[]);
    // The record as an older hub left it: Antigravity routed `api_only`
    // with no provider listed.
    hub.stop();
    {
        let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
        let (id, body): (String, String) = db.query_row("SELECT id, body FROM r_workspace", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        let mut body: serde_json::Value = serde_json::from_str(&body).unwrap();
        body["routing"] = json!({ "api": { "gemini": { "policy": "api_only" } } });
        db.execute("UPDATE r_workspace SET body = ?1 WHERE id = ?2", rusqlite::params![body.to_string(), id]).unwrap();
    }
    hub.start_again();
    let mut client = hub.client();
    client.harness("antigravity");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;

    // Refused: no turn reaches the node, the turn ends failed, the thread
    // is not running and the message is still queued.
    let thread = client.created("thread.create", json!({ "title": "On API", "harness": "antigravity" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the trip" }));
    let first = row_once(&mut node, &mut client, &thread, "the first refusal", |row| row["last_turn"]["how"] == "failed").await;
    assert_ne!(first["state"], "running", "{first}");
    assert!(first["turn"].is_null(), "{first}");
    assert_eq!(first["queued"][0]["text"], "Plan the trip", "{first}");
    let turn1 = first["last_turn"]["turn"].clone();

    // Another harness's auth changes: the refused message is tried again,
    // as a new turn, and refused again. Its end is that turn's own, so the
    // thread is not stranded running.
    client.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" }));
    let second = row_once(&mut node, &mut client, &thread, "the second refusal", |row| {
        row["last_turn"]["how"] == "failed" && row["last_turn"]["turn"] != turn1 && row["state"] != "running"
    })
    .await;
    assert!(second["turn"].is_null(), "{second}");
    assert_eq!(second["queued"][0]["text"], "Plan the trip", "{second}");
    no_turn(&mut node, Duration::from_secs(1)).await;
    let (still, _) = client.thread(&thread);
    assert_ne!(still["state"], "running", "{still}");
    // One notice for the message, however often it was refused.
    let notices = client.get("rows", json!({ "kind": "notice" }));
    let refused = notices.as_array().unwrap().iter().filter(|n| n["row"]["text"].as_str().is_some_and(|t| t.contains("could not start"))).count();
    assert_eq!(refused, 1, "{notices}");

    // Its account chosen: the queued message starts a turn.
    client.done("harness.set_auth", json!({ "harness": "antigravity", "mode": "account" }));
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.message.text, "Plan the trip");
}

/// A message no node was there to run, tried again and failed again, is a
/// new turn each time but one notice, for whatever reason it fails the next
/// time; the next message to fail so has a notice of its own
/// (itm_01MAF5DBXMS3137DSHPP781V1E, itm_01MAGHJ7JYP96ZYXDQJJF0Q0XT).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_no_node_ran_is_told_once_however_often_it_is_tried() {
    let scratch = Scratch::new("no-node-told-once");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "300")]);
    let mut client = hub.client();
    client.harness("a-harness");
    // Its machine never connects.
    let (laptop, _) = hub.pair("My laptop");
    let thread = client.created("thread.create", json!({ "title": "Away", "harness": "a-harness" }));
    let failed_after = |client: &mut Client, before: &serde_json::Value| {
        wait("a turn no node took to end failed", QUICK, || {
            let (row, _) = client.thread(&thread);
            (row["last_turn"]["how"] == "failed" && row["last_turn"]["turn"] != before["last_turn"]["turn"] && row["state"] != "running").then_some(row)
        })
    };
    // The thread's notices of a turn that found nowhere to run: each one's
    // key and words, once there are `count`. Each is posted before the hub
    // takes up anything after the turn it tells of, so once a later one is
    // there, so is every one before it.
    let told = |client: &mut Client, count: usize| -> Vec<(String, String)> {
        wait("its notices", QUICK, || {
            let notices = client.get("rows", json!({ "kind": "notice" }));
            let ours: Vec<_> = notices
                .as_array()
                .into_iter()
                .flatten()
                .map(|notice| &notice["row"])
                .filter(|row| row["thread"] == thread.as_str())
                .filter_map(|row| Some((row["key"].as_str().filter(|key| key.starts_with("no-node:"))?.to_owned(), row["text"].as_str()?.to_owned())))
                .collect();
            (ours.len() >= count).then_some(ours)
        })
    };
    let key = |message: &serde_json::Value| format!("no-node:{thread}:{}", message["id"].as_str().unwrap_or_default());
    let reason = |row: &serde_json::Value| row["last_turn"]["reason"].as_str().unwrap_or_default().to_owned();

    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let first = failed_after(&mut client, &serde_json::Value::Null);
    let head = first["queued"][0].clone();
    assert_eq!(head["text"], "First", "{first}");
    let once = told(&mut client, 1);
    assert_eq!(once.len(), 1, "{once:?}");
    assert_eq!(once[0].0, key(&head), "{once:?}");
    assert!(once[0].1.contains(&reason(&first)) && once[0].1.ends_with("Its message is still queued."), "{once:?}");

    // Something new for it: the same message is tried again, and fails
    // again in a turn of its own, for the same reason.
    client.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let again = failed_after(&mut client, &first);
    assert_eq!(again["queued"][0]["id"], head["id"], "the same message heads its queue: {again}");
    assert_eq!(reason(&again), reason(&first), "{again}");

    // Kept to its machine, which is away: the same message is tried again,
    // and fails for another reason.
    client.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{laptop}") }));
    let other = failed_after(&mut client, &again);
    assert_eq!(other["queued"][0]["id"], head["id"], "the same message heads its queue: {other}");
    assert!(reason(&other).contains("My laptop is offline"), "for another reason: {other}");

    // That one taken back: the next message's failure is its own. Its
    // notice comes after any of the tries before it.
    client.done("thread.queued_cancel", json!({ "thread": thread, "message": head["id"] }));
    let next = failed_after(&mut client, &other);
    let second = next["queued"][0].clone();
    assert_eq!(second["text"], "Second", "{next}");
    let mut twice = told(&mut client, 2);
    twice.sort_by_key(|(at, _)| *at != key(&head));
    assert_eq!(twice.len(), 2, "one notice for each message: {twice:?}");
    assert_eq!(twice[0], once[0], "the first told once, in the words it failed with first");
    assert_eq!(twice[1].0, key(&second), "{twice:?}");
    // Told already is no failure to tell.
    assert!(!hub.log_text().contains("a notice could not be posted"), "{}", hub.log_text());
}

/// Two machines on a fresh hub: a laptop, paired first so new work goes to
/// its place first, that never connected, with room for three turns, and a
/// desktop that is up, with room for one. The laptop's and the desktop's id
/// and key.
fn a_machine_away_and_one_up(hub: &HubProcess, client: &mut Client) -> [(String, String); 2] {
    client.harness("a-harness");
    let machines = [hub.pair("My laptop"), hub.pair("My desktop")];
    let places = client.get("rows", json!({ "kind": "place" }));
    for ((node, _), at_once) in machines.iter().zip([3, 1]) {
        let place = places.as_array().unwrap().iter().find(|place| place["row"]["node"] == node.as_str()).expect("its place");
        client.done("place.update", json!({ "place": place["row"]["id"], "at_once": at_once }));
    }
    machines
}

/// A thread told `text`.
fn told(client: &mut Client, text: &str) -> String {
    let thread = client.created("thread.create", json!({ "title": text, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": text }));
    thread
}

/// The node begins the next turn it is sent. Whose it is.
async fn begins(node: &mut StandIn) -> pill_proto::ThreadId {
    let turn = a_turn(node).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&turn.thread, 1, started()))).await;
    turn.thread
}

async fn completes(node: &mut StandIn, thread: &pill_proto::ThreadId) {
    node.send(&NodeFrame::Entry(mark_piece(thread, 2, ended(pill_proto::wire::TurnOutcome::Completed)))).await;
}

/// Once the thread's turn, let in at a machine that is away, waits in the
/// queue for room at another.
fn waits_for_room(client: &mut Client, thread: &str) {
    wait("its turn to wait for room", QUICK, || {
        let queue = client.get("queue", json!({}));
        queue.as_array().unwrap().iter().any(|entry| entry["who"]["thread"] == thread && entry["stranded"].is_array()).then_some(())
    });
}

/// One machine away and the other always full, more work coming all the
/// while: turns let in at the machine that is away wait for the other's
/// room, however long past the wait for a node, and so does what is queued
/// behind them. None fails, each runs in the order it came, never passed by
/// what came later, and never two in the room of one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turns_past_a_full_machine_run_in_order_while_another_is_away() {
    let scratch = Scratch::new("room-elsewhere");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "1000")]);
    let mut client = hub.client();
    let [_, (id, key)] = a_machine_away_and_one_up(&hub, &mut client);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;

    let mut came = vec![told(&mut client, "Task 0")];
    let mut running = begins(&mut node).await;
    came.extend((1..6).map(|n| told(&mut client, &format!("Task {n}"))));
    let mut ran = vec![running.to_string()];
    for thread in &came[1..4] {
        waits_for_room(&mut client, thread);
    }
    // Past the wait for a node, twice over: the rest still wait.
    no_turn(&mut node, Duration::from_millis(2_500)).await;
    while ran.len() < came.len() {
        if came.len() < 12 {
            came.push(told(&mut client, &format!("Task {}", came.len())));
        }
        completes(&mut node, &running).await;
        running = begins(&mut node).await;
        ran.push(running.to_string());
        no_turn(&mut node, Duration::from_millis(300)).await;
    }
    completes(&mut node, &running).await;
    assert_eq!(ran, came, "each ran once, in the order it came");
    for thread in &came {
        let row = row_once(&mut node, &mut client, thread, "its turn's end", |row| row["state"] != "running" && row["state"] != "queued").await;
        assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    }
    assert_eq!(client.get("queue", json!({})), json!([]));
}

/// A turn waits for room at the one machine that is up, and that machine
/// goes for good: it waits for a node from then, once as long as any turn
/// does, and fails once, said once, its message still queued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waiting_for_room_fails_once_when_that_machine_goes_too() {
    const NO_NODE: Duration = Duration::from_secs(6);
    let scratch = Scratch::new("room-elsewhere-gone");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "6000")]);
    let mut client = hub.client();
    let [_, (id, key)] = a_machine_away_and_one_up(&hub, &mut client);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    told(&mut client, "Holds the desktop");
    begins(&mut node).await;
    let waits = told(&mut client, "Waits for it");
    waits_for_room(&mut client, &waits);

    let gone = Instant::now();
    node.close().await;
    let row = wait("its turn to fail", 3 * NO_NODE, || {
        let (row, _) = client.thread(&waits);
        (row["last_turn"]["how"] == "failed" && row["state"] != "running").then_some(row)
    });
    let after = gone.elapsed();
    assert!(after > NO_NODE * 3 / 4 && after < NO_NODE * 5 / 3, "one wait for a node, from when the last went: {after:?}");
    assert_eq!(row["queued"][0]["text"], "Waits for it", "{row}");
    std::thread::sleep(Duration::from_millis(500));
    let notices = client.get("rows", json!({ "kind": "notice" }));
    let texts: Vec<&str> = notices.as_array().unwrap().iter().filter_map(|n| n["row"]["text"].as_str()).filter(|t| t.contains("could not start")).collect();
    assert_eq!(texts.len(), 1, "{texts:?}");
    let queue = client.get("queue", json!({}));
    assert!(queue.as_array().unwrap().iter().all(|entry| entry["who"]["thread"] != waits.as_str()), "{queue}");
}

/// The machine a turn was let in at is back, but paused: the turn goes on
/// waiting for the other's room, and is never sent to the paused one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waiting_for_room_is_never_sent_to_its_machine_back_paused() {
    let scratch = Scratch::new("room-elsewhere-paused");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "1000")]);
    let mut client = hub.client();
    let [(laptop, laptop_key), (id, key)] = a_machine_away_and_one_up(&hub, &mut client);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    told(&mut client, "Holds the desktop");
    let running = begins(&mut node).await;
    let waits = told(&mut client, "Waits for it");
    waits_for_room(&mut client, &waits);

    client.done("node.pause", json!({ "node": laptop }));
    let (mut paused, _) = StandIn::welcomed(&hub.address(), &laptop, &laptop_key).await;
    no_turn(&mut paused, Duration::from_millis(2_500)).await;
    waits_for_room(&mut client, &waits);
    completes(&mut node, &running).await;
    assert_eq!(begins(&mut node).await.as_str(), waits);
    no_turn(&mut paused, Duration::from_millis(300)).await;
}

/// The message of a turn waiting for room, taken back: the turn ends at
/// once, with nothing to run, and never takes the room that comes, which is
/// the next thread's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waiting_for_room_ends_as_its_message_is_cancelled() {
    let scratch = Scratch::new("room-elsewhere-cancelled");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "600000")]);
    let mut client = hub.client();
    let [_, (id, key)] = a_machine_away_and_one_up(&hub, &mut client);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    told(&mut client, "Holds the desktop");
    let running = begins(&mut node).await;
    let [taken_back, next] = ["Taken back", "Next"].map(|text| told(&mut client, text));
    waits_for_room(&mut client, &taken_back);
    waits_for_room(&mut client, &next);

    let message = client.thread(&taken_back).0["queued"][0]["id"].clone();
    client.done("thread.queued_cancel", json!({ "thread": taken_back, "message": message }));
    let row = row_once(&mut node, &mut client, &taken_back, "its turn to end", |row| row["state"] != "running" && row["state"] != "queued").await;
    assert_eq!((&row["last_turn"]["how"], &row["queued"]), (&json!("completed"), &json!([])), "{row}");
    completes(&mut node, &running).await;
    let running = begins(&mut node).await;
    assert_eq!(running.as_str(), next, "the room is the next one's");
    completes(&mut node, &running).await;
    no_turn(&mut node, Duration::from_millis(500)).await;
    assert_eq!(client.get("queue", json!({})), json!([]));
}

/// Taken out of the queue while it waits for room, a turn ends and its
/// message stays, at rest: it runs neither as room comes nor by itself, but
/// once something new is said, before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waiting_for_room_taken_out_of_the_queue_keeps_its_message_at_rest() {
    let scratch = Scratch::new("room-elsewhere-taken-out");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "1000")]);
    let mut client = hub.client();
    let [_, (id, key)] = a_machine_away_and_one_up(&hub, &mut client);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    told(&mut client, "Holds the desktop");
    let running = begins(&mut node).await;
    let waits = told(&mut client, "Waits for it");
    waits_for_room(&mut client, &waits);

    client.done("queue.cancel", json!({ "who": { "kind": "thread", "thread": waits } }));
    completes(&mut node, &running).await;
    // Room, and past the wait for a node: it rests.
    no_turn(&mut node, Duration::from_millis(2_500)).await;
    let (row, _) = client.thread(&waits);
    assert_eq!((&row["state"], &row["queued"][0]["text"], &row["last_turn"]["how"]), (&json!("asleep"), &json!("Waits for it"), &json!("interrupted")), "{row}");

    client.done("thread.send", json!({ "thread": waits, "text": "Go on" }));
    let turn = a_turn(&mut node).await;
    assert_eq!((turn.thread.as_str(), turn.message.text.as_str()), (waits.as_str(), "Waits for it"));
}

/// Stopped while it waits for room, a turn ends and its message goes with
/// it: it never runs, not as the room comes, which is the next thread's, nor
/// after. (No machine ever had its thread, so none holds what it said.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waiting_for_room_is_stopped_with_its_message() {
    let scratch = Scratch::new("room-elsewhere-stopped");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "1000")]);
    let mut client = hub.client();
    let [_, (id, key)] = a_machine_away_and_one_up(&hub, &mut client);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    told(&mut client, "Holds the desktop");
    let running = begins(&mut node).await;
    let [stopped, next] = ["Stopped", "Next"].map(|text| told(&mut client, text));
    waits_for_room(&mut client, &stopped);
    waits_for_room(&mut client, &next);

    client.done("thread.interrupt", json!({ "thread": stopped }));
    let row = row_once(&mut node, &mut client, &stopped, "its turn to end", |row| row["state"] != "running" && row["state"] != "queued").await;
    assert_eq!((&row["last_turn"]["how"], &row["queued"]), (&json!("interrupted"), &json!([])), "{row}");
    completes(&mut node, &running).await;
    let running = begins(&mut node).await;
    assert_eq!(running.as_str(), next, "the room is the next one's");
    completes(&mut node, &running).await;
    no_turn(&mut node, Duration::from_millis(1_500)).await;
    assert_eq!(client.get("queue", json!({})), json!([]));
}

/// A machine that was paused as a turn found every other full is resumed:
/// the turn runs there at once, though nothing ended where it waited.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waiting_for_room_runs_on_a_machine_resumed_meanwhile() {
    let scratch = Scratch::new("room-elsewhere-resumed");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "600000")]);
    let mut client = hub.client();
    let [_, (id, key)] = a_machine_away_and_one_up(&hub, &mut client);
    let (spare, spare_key) = hub.pair("My spare");
    client.done("node.pause", json!({ "node": spare }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let (mut resumed, _) = StandIn::welcomed(&hub.address(), &spare, &spare_key).await;
    told(&mut client, "Holds the desktop");
    begins(&mut node).await;
    let waits = told(&mut client, "Waits for it");
    waits_for_room(&mut client, &waits);
    no_turn(&mut resumed, Duration::from_millis(300)).await;

    client.done("node.resume", json!({ "node": spare }));
    assert_eq!(begins(&mut resumed).await.as_str(), waits);
    no_turn(&mut node, Duration::from_millis(300)).await;
}

/// The one machine a turn waits for room at is paused: it waits for a node
/// from then, once, and fails once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waiting_for_room_fails_once_when_that_machine_is_paused() {
    const NO_NODE: Duration = Duration::from_secs(6);
    let scratch = Scratch::new("room-elsewhere-then-paused");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "6000")]);
    let mut client = hub.client();
    let [_, (id, key)] = a_machine_away_and_one_up(&hub, &mut client);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    told(&mut client, "Holds the desktop");
    begins(&mut node).await;
    let waits = told(&mut client, "Waits for it");
    waits_for_room(&mut client, &waits);

    let paused = Instant::now();
    client.done("node.pause", json!({ "node": id }));
    let row = wait("its turn to fail", 3 * NO_NODE, || {
        let (row, _) = client.thread(&waits);
        (row["last_turn"]["how"] == "failed" && row["state"] != "running").then_some(row)
    });
    let after = paused.elapsed();
    assert!(after > NO_NODE * 3 / 4 && after < NO_NODE * 5 / 3, "one wait for a node, from the pause: {after:?}");
    assert_eq!(row["queued"][0]["text"], "Waits for it", "{row}");
}

/// The one machine a turn may wait for room at is paused, as it waits or
/// before it came, and resumed soon after, full all the while: the turn
/// waits for its room again, however long past the wait for a node, and
/// runs once there is some.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waits_for_room_again_at_a_machine_paused_and_resumed() {
    for paused_first in [false, true] {
        let scratch = Scratch::new("room-elsewhere-paused-resumed");
        let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "3000")]);
        let mut client = hub.client();
        let [_, (id, key)] = a_machine_away_and_one_up(&hub, &mut client);
        let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
        told(&mut client, "Holds the desktop");
        let running = begins(&mut node).await;
        if paused_first {
            client.done("node.pause", json!({ "node": id }));
        }
        let waits = told(&mut client, "Waits for it");
        if !paused_first {
            waits_for_room(&mut client, &waits);
            client.done("node.pause", json!({ "node": id }));
        }
        // Long enough for its wait for a node to have begun, and no longer.
        no_turn(&mut node, Duration::from_millis(700)).await;
        let (row, _) = client.thread(&waits);
        assert_eq!(row["state"], "running", "paused first {paused_first}: {row}");

        client.done("node.resume", json!({ "node": id }));
        no_turn(&mut node, Duration::from_millis(7_000)).await;
        let (row, _) = client.thread(&waits);
        assert_eq!((&row["state"], &row["last_turn"]), (&json!("running"), &serde_json::Value::Null), "paused first {paused_first}: {row}");
        waits_for_room(&mut client, &waits);
        completes(&mut node, &running).await;
        assert_eq!(begins(&mut node).await.as_str(), waits, "paused first {paused_first}");
    }
}

/// A thread made on an API provider that a member then switched off: its
/// next turn is refused with why, never sent to the node, its message still
/// queued. Switching the provider on again (as the refusal says to) starts
/// the queued message's turn at once, with no new message sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_while_its_provider_is_switched_off_runs_once_it_is_on_again() {
    let scratch = Scratch::new("switched-off-resume");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("hermes");
    client.done(
        "api_provider.add",
        json!({ "name": "Lab", "preset": "custom", "base_url": "http://127.0.0.1:9/v1", "wire": "anthropic", "models": { "lab-large": "" }, "verify": false, "key": "sk-lab-test" }),
    );
    client.done("harness.set_auth", json!({ "harness": "hermes", "mode": "api", "provider": "Lab" }));
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "On Lab", "harness": "hermes" }));

    // Switched off, then a message: refused with why, nothing reaches the node.
    client.done("account.turn_off", json!({ "account": "Lab" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the trip" }));
    let refused = row_once(&mut node, &mut client, &thread, "the refusal", |row| row["last_turn"]["how"] == "failed" && row["state"] != "running").await;
    assert_eq!(refused["queued"][0]["text"], "Plan the trip", "{refused}");
    let events = client.events().iter().map(serde_json::Value::to_string).collect::<Vec<_>>().join("\n");
    assert!(events.contains("API provider `Lab` is switched off"), "{events}");
    no_turn(&mut node, Duration::from_millis(500)).await;

    // On again: the queued message's turn starts, on the provider.
    client.done("account.turn_on", json!({ "account": "Lab" }));
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.message.text, "Plan the trip");
    assert_eq!(turn.thread.as_str(), thread);
}

/// r1: a Pi thread whose API provider a member then unlinked from Pi
/// (`api_provider.update` with its harnesses): its next turn is refused
/// with why, never sent to the node, its message still queued. Linking the
/// provider to Pi again (`api_provider.update`, an `{api}` change of the
/// account's row) starts the queued message's turn at once, with no new
/// message sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_for_want_of_a_provider_runs_once_one_is_linked_again() {
    let scratch = Scratch::new("relinked-resume");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("pi");
    client.done(
        "api_provider.add",
        json!({ "name": "Lab", "preset": "custom", "base_url": "http://127.0.0.1:9/v1", "wire": "anthropic", "models": { "lab-large": "" }, "harnesses": ["pi"], "verify": false, "key": "sk-lab-test" }),
    );
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "On Lab", "harness": "pi" }));

    // Unlinked from Pi, then a message: refused with why, nothing reaches the node.
    client.done("api_provider.update", json!({ "name": "Lab", "harnesses": ["opencode"], "verify": false }));
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the trip" }));
    let refused = row_once(&mut node, &mut client, &thread, "the refusal", |row| row["last_turn"]["how"] == "failed" && row["state"] != "running").await;
    assert_eq!(refused["queued"][0]["text"], "Plan the trip", "{refused}");
    let events = client.events().iter().map(serde_json::Value::to_string).collect::<Vec<_>>().join("\n");
    assert!(events.contains("Pi runs on an API provider, and has none it can run on"), "{events}");
    no_turn(&mut node, Duration::from_millis(500)).await;

    // Linked again: the queued message's turn starts, on the provider.
    client.done("api_provider.update", json!({ "name": "Lab", "harnesses": ["pi"], "verify": false }));
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.message.text, "Plan the trip");
    assert_eq!(turn.thread.as_str(), thread);
}

/// A node that cannot start a turn says so in its answer to the turn (its
/// harness is not on it: an ACP agent whose adapter was never added, say).
/// The turn ends failed with the node's reason, the thread is not left
/// running, and its message stays queued for when the harness is there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_the_node_cannot_start_ends_failed_and_the_thread_is_never_left_running() {
    let scratch = Scratch::new("node-cannot-start");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("acp.kimi");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;

    let thread = client.created("thread.create", json!({ "title": "Kimi, not added", "harness": "acp.kimi" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the trip" }));
    let turn = a_turn(&mut node).await;
    let why = "the harness acp.kimi is not on this node: it is not installed or not added to the engine";
    node.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some(why.into()), stopped: false, rotated: false })).await;

    let row = row_once(&mut node, &mut client, &thread, "the turn's end", |row| row["last_turn"]["how"] == "failed" && row["state"] != "running").await;
    assert!(row["turn"].is_null(), "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|reason| reason.contains("not on this node")), "{row}");
    assert_eq!(row["queued"][0]["text"], "Plan the trip", "{row}");
    no_turn(&mut node, Duration::from_secs(1)).await;
    let (still, _) = client.thread(&thread);
    assert_ne!(still["state"], "running", "{still}");
}

/// What notices say a turn could not start.
fn could_not_start(client: &mut Client) -> usize {
    let notices = client.get("rows", json!({ "kind": "notice" }));
    notices.as_array().unwrap().iter().filter(|n| n["row"]["text"].as_str().is_some_and(|t| t.contains("could not start"))).count()
}

/// A stop while a turn's files are still being copied onto its node: the
/// node answers the turn as stopped before it began. The turn ends
/// interrupted, as any stopped turn does, its message leaves the queue, and
/// no notice says it could not start; neither the node dialling again nor a
/// new message to the thread ever runs it: only the new message runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_turns_files_are_copied_ends_it_and_its_message_never_runs_again() {
    use pill_proto::wire::STOPPED_BEFORE_BEGAN;
    let scratch = Scratch::new("stopped-staging");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let turn = a_turn(&mut node).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let stop = tokio::time::timeout(QUICK, node.until("the stop", |frame| match frame {
        HubFrame::Interrupt(order) => Some(order.clone()),
        _ => None,
    }))
    .await
    .expect("the stop in time");
    node.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some(STOPPED_BEFORE_BEGAN.into()), stopped: true, rotated: false })).await;
    node.send(&NodeFrame::Applied(Applied { id: stop.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;

    let row = row_once(&mut node, &mut client, &thread, "the turn's end", |row| row["last_turn"]["how"] == "interrupted" && row["state"] != "running").await;
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "the stopped message left the queue: {row}");
    assert_eq!(could_not_start(&mut client), 0);

    // The node dials again: nothing runs.
    node.close().await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    no_turn(&mut node, Duration::from_secs(2)).await;
    // A new message: it alone runs.
    client.done("thread.send", json!({ "thread": thread, "text": "Never mind, look at this" }));
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, "Never mind, look at this");
    assert_eq!(could_not_start(&mut client), 0, "no notice says the stopped turn could not start");
}

/// A thread archived while its turn's files are copied: the node answers
/// the turn as stopped, and no notice says it could not start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_archived_while_its_turns_files_are_copied_says_nothing_could_not_start() {
    use pill_proto::wire::STOPPED_BEFORE_BEGAN;
    let scratch = Scratch::new("archived-staging");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let turn = a_turn(&mut node).await;
    client.done("thread.archive", json!({ "thread": thread }));
    tokio::time::timeout(QUICK, node.until("the archive", |frame| matches!(frame, HubFrame::ArchiveThread(_)).then_some(()))).await.expect("the archive in time");
    node.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some(STOPPED_BEFORE_BEGAN.into()), stopped: true, rotated: false })).await;
    let row = row_once(&mut node, &mut client, &thread, "the thread, archived", |row| row["state"] == "archived").await;
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{row}");
    no_turn(&mut node, Duration::from_secs(1)).await;
    assert_eq!(could_not_start(&mut client), 0, "no notice says it could not start");
}

/// Welcomed as a node that takes the hub's entries into its transcripts.
async fn welcomed_taking_entries(address: &str, node: &str, key: &str) -> StandIn {
    match StandIn::hello_full(address, node, key, None, false, &["durable_steer", pill_proto::wire::THREAD_ENTRY_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// Answers `turn`'s start as stopped before it began.
fn stopped_start(turn: &StartTurn) -> NodeFrame {
    NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some(pill_proto::wire::STOPPED_BEFORE_BEGAN.into()), stopped: true, rotated: false })
}

/// Answers a stop as done.
fn stop_done(stop: &pill_proto::wire::ThreadOrder) -> NodeFrame {
    NodeFrame::Applied(Applied { id: stop.id.clone(), ok: true, error: None, stopped: false, rotated: false })
}

/// The next stop of `thread` the hub sends, answering what asks to be on
/// the way. The turn `again` (sent again on a new line) may come too.
async fn a_stop(node: &mut StandIn, thread: &str, again: &str) -> pill_proto::wire::ThreadOrder {
    tokio::time::timeout(
        QUICK,
        node.until("the stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread.as_str() == thread => Some(order.clone()),
            HubFrame::StartTurn(turn) if turn.id != again => panic!("a turn was sent where none may go: {}", turn.message.text),
            _ => None,
        }),
    )
    .await
    .expect("the stop in time")
}

/// [`row_once`], where the turn `again` (sent again on a new line, its
/// answer given already) may still come.
async fn row_once_but(node: &mut StandIn, client: &mut Client, thread: &str, again: &str, what: &str, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let deadline = Instant::now() + QUICK;
    loop {
        match node.next(Duration::from_millis(250)).await {
            Ok(HubFrame::StartTurn(turn)) if turn.id == again => {}
            Ok(HubFrame::StartTurn(turn)) => panic!("a turn was sent where none may go: {}", turn.message.text),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) if why.contains("no frame in time") => {}
            Err(why) => panic!("the line closed: {why}"),
        }
        let (row, _) = client.thread(thread);
        if done(&row) {
            return row;
        }
        assert!(Instant::now() < deadline, "waited {QUICK:?} for {what}: {row}");
    }
}

/// What the end of a stopped turn left: ended interrupted, its message out
/// of the queue, no notice that it could not start; the node dialling
/// again runs nothing.
async fn stopped_for_good(node: StandIn, client: &mut Client, thread: &str, again: &str, address: &str, laptop: &str, key: &str) {
    let mut node = node;
    let row = row_once_but(&mut node, client, thread, again, "the turn's end", |row| row["last_turn"]["how"] == "interrupted" && row["state"] != "running").await;
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "the stopped message left the queue: {row}");
    assert_eq!(could_not_start(client), 0, "no notice says the stopped turn could not start");
    node.close().await;
    let (mut node, _) = StandIn::welcomed(address, laptop, key).await;
    no_turn(&mut node, Duration::from_secs(2)).await;
    let (row, _) = client.thread(thread);
    assert_ne!(row["state"], "running", "{row}");
    assert_eq!(could_not_start(client), 0);
}

/// Residual 1 (b): Stop is pressed while the node copying a turn's files is
/// cut off. It comes back still copying, so it shows no turn yet: the stop
/// is still the turn's, and is sent to it again rather than dropped. The
/// copying ends at it, and the message never runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_pressed_while_the_copying_node_is_away_reaches_it_once_it_is_back() {
    let scratch = Scratch::new("stopped-away-staging");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let turn = a_turn(&mut node).await;
    // Cut off while the files copy; Stop is pressed meanwhile.
    node.close().await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    // Back, still copying: no turn of the thread is live there.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let stop = a_stop(&mut node, &thread, &turn.id).await;
    // The copying ends at the stop: the start is answered as stopped, then
    // the stop is done. Both answers come after the hub settled the turn.
    node.send(&stopped_start(&turn)).await;
    node.send(&stop_done(&stop)).await;
    stopped_for_good(node, &mut client, &thread, &turn.id, &hub.address(), &laptop, &key).await;
}

/// Residual 1 (a): the node took the stop while it copied, and the line
/// dropped before it answered either. Back, it is sent the stop again, and
/// answers each from what it did: the stop first, then the start, stopped.
/// The stop's answer coming first takes nothing from it: the message never
/// runs, and no notice says it could not start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_the_copying_node_took_before_its_line_dropped_still_stops_the_message() {
    let scratch = Scratch::new("stopped-dropped-staging");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let turn = a_turn(&mut node).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let stop = a_stop(&mut node, &thread, &turn.id).await;
    node.close().await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let again = a_stop(&mut node, &thread, &turn.id).await;
    assert_eq!(again.id, stop.id, "the same stop, sent again");
    node.send(&stop_done(&stop)).await;
    node.send(&stopped_start(&turn)).await;
    stopped_for_good(node, &mut client, &thread, &turn.id, &hub.address(), &laptop, &key).await;
}

/// Residual 1, after a hub restart: the stop kept on disk is sent again,
/// and the turn it was for is known as stopped, so the node answering the
/// stop before the start (stopped) never runs the message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_files_copy_sticks_across_a_hub_restart() {
    let scratch = Scratch::new("stopped-restart-staging");
    let mut hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let turn = a_turn(&mut node).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let stop = a_stop(&mut node, &thread, &turn.id).await;
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let again = a_stop(&mut node, &thread, &turn.id).await;
    assert_eq!(again.id, stop.id, "the stop kept on disk, sent again");
    node.send(&stop_done(&stop)).await;
    node.send(&stopped_start(&turn)).await;
    stopped_for_good(node, &mut client, &thread, &turn.id, &hub.address(), &laptop, &key).await;
}

/// Residual 2: a message stopped while its files copy left the queue, and
/// no turn wrote it: it is said into its thread as the member sent it, so
/// it can be sent again or edited, as after any other stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_stopped_while_its_files_copy_stays_in_its_thread() {
    use pill_proto::transcript::{EntryBody, MessageFrom};
    let scratch = Scratch::new("stopped-staging-stays");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let mut node = welcomed_taking_entries(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let turn = a_turn(&mut node).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let stop = a_stop(&mut node, &thread, &turn.id).await;
    node.send(&stopped_start(&turn)).await;
    node.send(&stop_done(&stop)).await;
    let said = tokio::time::timeout(
        QUICK,
        node.until("the stopped message, said", |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread.as_str() == thread => Some(order.clone()),
            _ => None,
        }),
    )
    .await
    .expect("the stopped message in time");
    assert_eq!(said.key, format!("stopped:{}", turn.message.id));
    assert!(!said.open);
    match &said.entry {
        EntryBody::Message { from, text, .. } => {
            assert!(matches!(from, MessageFrom::Member { .. }), "{from:?}");
            assert_eq!(text, "Look at this video");
        }
        other => panic!("not the message: {other:?}"),
    }
    let row = row_once(&mut node, &mut client, &thread, "the turn's end", |row| row["last_turn"]["how"] == "interrupted" && row["state"] != "running").await;
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{row}");
    assert_eq!(could_not_start(&mut client), 0);
}

/// itm_01MAC0G2Z1G1C885W7JHTN0JJD: a message stopped as its node takes it up
/// is said into its thread once, and waits in no queue, however the node
/// answers its start: refused by the engine the stop reached first, never
/// answered at all, or taken and dropped before the turn began.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_stopped_as_its_node_takes_it_up_stays_in_its_thread_and_in_no_queue() {
    use pill_proto::transcript::EntryBody;
    let scratch = Scratch::new("stopped-pickup-stays");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let mut node = welcomed_taking_entries(&hub.address(), &laptop, &key).await;
    for answer in ["refused", "never", "taken"] {
        let text = format!("Look at this ({answer})");
        let thread = client.created("thread.create", json!({ "title": answer, "harness": "a-harness" }));
        client.done("thread.send", json!({ "thread": thread, "text": text }));
        let turn = a_turn(&mut node).await;
        if answer == "taken" {
            node.applied(&turn.id).await;
            row_once(&mut node, &mut client, &thread, "the message taken", |row| row["queued"].as_array().is_none_or(|queued| queued.is_empty())).await;
        }
        client.done("thread.interrupt", json!({ "thread": thread }));
        let stop = a_stop(&mut node, &thread, &turn.id).await;
        if answer == "refused" {
            node.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some("the run was refused".into()), stopped: false, rotated: false })).await;
        }
        node.send(&stop_done(&stop)).await;
        let mut said = Vec::new();
        let deadline = Instant::now() + QUICK;
        // Past the look the stop's answer arms (a second), for a second one.
        let mut settled: Option<Instant> = None;
        while settled.is_none_or(|at| at.elapsed() < Duration::from_secs(2)) {
            assert!(Instant::now() < deadline, "{answer}: said in time: {said:?}");
            match node.next(Duration::from_millis(250)).await {
                Ok(HubFrame::StartTurn(again)) => panic!("{answer}: the stopped message was sent again: {}", again.id),
                Ok(HubFrame::ThreadEntry(order)) if order.thread.as_str() == thread => {
                    settled.get_or_insert_with(Instant::now);
                    said.push(order);
                }
                Ok(_) => {}
                Err(why) if why.contains("no frame in time") => {}
                Err(why) => panic!("the line: {why}"),
            }
        }
        assert_eq!(said.len(), 1, "{answer}: said once: {said:?}");
        assert_eq!(said[0].key, format!("stopped:{}", turn.message.id), "{answer}");
        assert!(matches!(&said[0].entry, EntryBody::Message { text: words, .. } if *words == text), "{answer}: {:?}", said[0].entry);
        let (row, _) = client.thread(&thread);
        assert_eq!(row["last_turn"]["how"], "interrupted", "{answer}: {row}");
        assert!(row["turn"].is_null() && row["state"] != "running", "{answer}: {row}");
        assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{answer}: {row}");
        assert_eq!(could_not_start(&mut client), 0, "{answer}");
    }
}

/// Step 3 Minor 2: the hub's carry-on, taken by its node and stopped before
/// the turn began. Its node writes it with its thread's jobs still going,
/// which the queue never held: written so, it is there already, and is not
/// said a second time. Not written, it is said once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_carry_on_its_node_wrote_with_its_jobs_is_not_said_again() {
    use pill_proto::command::{Command, ThreadText};
    use pill_proto::transcript::{EntryBody, MessageFrom};
    let scratch = Scratch::new("stopped-carry-on-jobs");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(now_ms()));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = pill_hub::Hub::start(config, clock).await.unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    client.harness("a-harness");
    let (laptop, key) = ("nod_01JD0000000000000000000001", "the-key-of-node-1");
    client.done("node.pair", json!({ "id": laptop, "name": "My laptop", "public_key": pill_hub::keys::digest(key) }));
    let mut node = welcomed_taking_entries(&format!("ws://{}", hub.node_address()), laptop, key).await;
    for written in [true, false] {
        let thread = client.created("thread.create", json!({ "title": format!("Written {written}"), "harness": "a-harness" }));
        let id = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": "Start" }));
        let first = a_turn(&mut node).await;
        node.applied(&first.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
        node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(pill_proto::wire::TurnOutcome::Completed)))).await;
        row_once(&mut node, &mut client, &thread, "its first turn over", |row| row["last_turn"]["how"] == "completed" && row["state"] != "running").await;
        client.created("job.start", json!({ "thread": thread, "command": "make docs", "notify_on_end": false }));

        let carry_on = hub.config.carry_on.clone();
        let say = ThreadText { thread: id.clone(), text: carry_on.clone(), mentions: Vec::new(), execution_target: None, draft: None };
        hub.record.hub(format!("carry-on-{written}"), Command::ThreadSend(say)).await.unwrap();
        let turn = a_turn(&mut node).await;
        assert!(turn.message.text.starts_with(&carry_on) && turn.message.text.contains("make docs"), "handed with its jobs: {:?}", turn.message.text);
        node.applied(&turn.id).await;
        row_once(&mut node, &mut client, &thread, "the carry-on taken", |row| row["queued"].as_array().is_none_or(|queued| queued.is_empty())).await;
        if written {
            let from = MessageFrom::Thread { thread: id.clone() };
            let entry = EntryBody::Message { from, text: turn.message.text.clone(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None };
            let mut piece = mark_piece(&id, 3, started());
            (piece.block, piece.entry, piece.turn) = (3, Some(entry), None);
            node.send(&NodeFrame::Entry(piece)).await;
            node.until("the piece, acknowledged", |frame| matches!(frame, HubFrame::Ack(ack) if ack.thread == id && ack.seq >= 3).then_some(())).await;
        }
        client.done("thread.interrupt", json!({ "thread": thread }));
        let stop = a_stop(&mut node, &thread, &turn.id).await;
        node.send(&stop_done(&stop)).await;
        let mut said = Vec::new();
        let deadline = Instant::now() + QUICK;
        // A second more once the turn is over.
        let mut over: Option<Instant> = None;
        while over.is_none_or(|at| at.elapsed() < Duration::from_secs(1)) {
            assert!(Instant::now() < deadline, "written: {written}: never over");
            match node.next(Duration::from_millis(250)).await {
                Ok(HubFrame::StartTurn(again)) => panic!("written: {written}: sent again: {}", again.id),
                Ok(HubFrame::ThreadEntry(order)) if order.thread == id && order.key.starts_with("stopped:") => said.push(order.key),
                Ok(_) => {}
                Err(why) if why.contains("no frame in time") => {}
                Err(why) => panic!("the line: {why}"),
            }
            if over.is_none() && client.thread(&thread).0["last_turn"]["how"] == "interrupted" {
                over = Some(Instant::now());
            }
        }
        let want = if written { Vec::new() } else { vec![format!("stopped:{}", turn.message.id)] };
        assert_eq!(said, want, "written: {written}");
    }
    node.close().await;
    hub.stop().await;
}

/// Review 2 Minor 1: the record refuses a stopped turn's end, its message out
/// of the queue already. The turn still runs, and stopped again it ends with
/// nothing more taken: the message moved ahead of its own is the next turn's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_turns_end_told_again_takes_no_second_message() {
    let scratch = Scratch::new("stopped-end-refused");
    let refuse = scratch.dir.join("refuse-turn-end");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TEST_REFUSE_TURN_END", refuse.to_str().unwrap())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    // Waiting for a machine, its turn told to none: what it is to run is
    // known to the hub alone.
    let thread = client.created("thread.create", json!({ "title": "Waits", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    row_once(&mut node, &mut client, &thread, "the first message taken", |row| row["queued"].as_array().is_none_or(|queued| queued.is_empty())).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let stop = a_stop(&mut node, &thread, &first.id).await;
    node.send(&stop_done(&stop)).await;
    row_once(&mut node, &mut client, &thread, "the first turn over", |row| row["state"] != "running").await;
    node.close().await;

    client.done("thread.send", json!({ "thread": thread, "text": "Stopped" }));
    let turn = wait("its turn, waiting", QUICK, || client.thread(&thread).0["turn"].as_str().map(str::to_owned));
    tokio::time::sleep(Duration::from_secs(1)).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Next" }));
    let next = client.thread(&thread).0["queued"][1]["id"].as_str().expect("the next message").to_owned();
    client.done("thread.queued_move", json!({ "thread": thread, "message": next, "to": 0 }));
    let texts = |row: &serde_json::Value| row["queued"].as_array().cloned().unwrap_or_default().iter().filter_map(|message| message["text"].as_str().map(str::to_owned)).collect::<Vec<_>>();
    std::fs::write(&refuse, "interrupted").unwrap();
    client.done("thread.interrupt", json!({ "thread": thread }));
    wait("the stopped message out", QUICK, || (texts(&client.thread(&thread).0) == ["Next"]).then_some(()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(client.thread(&thread).0["turn"].as_str(), Some(turn.as_str()), "its end was refused");

    std::fs::remove_file(&refuse).unwrap();
    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = wait("the stopped turn over", QUICK, || {
        let row = client.thread(&thread).0;
        (row["last_turn"]["turn"].as_str() == Some(turn.as_str())).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert_eq!(texts(&row), ["Next"], "{row}");
}

/// Residual 3: a start cut short by a stop the hub sent itself, for
/// something else of the thread's (a turn its node began by itself, say),
/// failed at nothing: no notice says it could not start, and its message,
/// still queued, runs in a turn of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_the_hubs_own_stop_cut_short_runs_again_with_no_notice() {
    let scratch = Scratch::new("hub-stop-staging");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let turn = a_turn(&mut node).await;
    // No member or agent asked for a stop.
    node.send(&stopped_start(&turn)).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Look at this video");
    assert_ne!(again.id, turn.id, "a turn of its own");
    assert_eq!(could_not_start(&mut client), 0, "nothing failed");
}

/// Step 3 P2-1: Stop is pressed while the node copying a turn's files is
/// cut off, and what dials back is a node that restarted: it never had the
/// turn, so it will never answer its start, only the stop sent again. The
/// hub settles the stop itself as the node comes back: the stop goes once
/// more (so a copy still running would end), the turn ends interrupted,
/// the member's message is said into the thread as sent and leaves the
/// queue, and its start is never sent again, the stop's answer looking at
/// nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_for_a_start_a_restarted_node_never_answers_settles_once_it_is_back() {
    use pill_proto::transcript::{EntryBody, MessageFrom};
    let scratch = Scratch::new("stopped-restarted-node-staging");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let mut node = welcomed_taking_entries(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let turn = a_turn(&mut node).await;
    // Never answered: the node goes down with the start still copying, and
    // Stop is pressed meanwhile.
    node.close().await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    // A fresh process dials back, holding no turn.
    let mut node = welcomed_taking_entries(&hub.address(), &laptop, &key).await;
    let mut stop = None;
    let mut said = None;
    let deadline = Instant::now() + QUICK;
    while stop.is_none() || said.is_none() {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "the stop and the stopped message in time: stop {stop:?}, said {said:?}");
        match node.next(left).await {
            Ok(HubFrame::StartTurn(again)) => panic!("the stopped start was sent again: {} ({})", again.message.text, again.id),
            Ok(HubFrame::Interrupt(order)) if order.thread.as_str() == thread => {
                node.send(&stop_done(&order)).await;
                stop = Some(order);
            }
            Ok(HubFrame::ThreadEntry(order)) if order.thread.as_str() == thread => said = Some(order),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) => panic!("the line: {why}"),
        }
    }
    let said = said.unwrap();
    assert_eq!(said.key, format!("stopped:{}", turn.message.id));
    match &said.entry {
        EntryBody::Message { from, text, .. } => {
            assert!(matches!(from, MessageFrom::Member { .. }), "{from:?}");
            assert_eq!(text, "Look at this video");
        }
        other => panic!("not the message: {other:?}"),
    }
    // Past the look a stop's answer could arm (a second): no start again.
    no_turn(&mut node, Duration::from_secs(3)).await;
    let (row, _) = client.thread(&thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert_ne!(row["state"], "running", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "the stopped message left the queue: {row}");
    assert_eq!(could_not_start(&mut client), 0, "no notice says it could not start");
    // A late answer to the start (the old process's, say) changes nothing.
    node.send(&stopped_start(&turn)).await;
    no_turn(&mut node, Duration::from_secs(1)).await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["state"], "running", "{row}");
    assert_eq!(could_not_start(&mut client), 0);
}

/// Step 3 Minor #3: the answer to an earlier turn's start, stopped, comes
/// again after a later turn has begun (sent again on a new line): the turn
/// running now is left as it is, neither ended nor refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_stopped_answer_for_an_earlier_turn_leaves_the_running_turn_alone() {
    let scratch = Scratch::new("stopped-late-earlier-turn");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Two turns", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 2, false, "Done with the first"))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, ended(pill_proto::wire::TurnOutcome::Completed)))).await;
    row_once(&mut node, &mut client, &thread, "the first turn's end", |row| row["state"] != "running" && row["last_turn"]["how"] == "completed").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let second = a_turn(&mut node).await;
    assert_eq!(second.message.text, "Second");
    node.applied(&second.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, started()))).await;
    let running = row_once(&mut node, &mut client, &thread, "the second turn, running", |row| row["state"] == "running" && row["turn"].is_string()).await;
    // The first's start answered again, as stopped.
    node.send(&stopped_start(&first)).await;
    no_turn(&mut node, Duration::from_secs(2)).await;
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "running", "the second turn runs on: {row}");
    assert_eq!(row["turn"], running["turn"], "the same turn: {row}");
    assert_eq!(could_not_start(&mut client), 0, "nothing was refused");
}

/// Review 2 residual 1: a start answered as failed (not stopped) for an
/// earlier turn, after a later turn has begun (sent again on a new line,
/// or answered late): the turn running now is neither ended nor refused,
/// and no notice says it could not start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_failed_answer_for_an_earlier_turn_leaves_the_running_turn_alone() {
    let scratch = Scratch::new("failed-late-earlier-turn");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Two turns", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, ended(pill_proto::wire::TurnOutcome::Completed)))).await;
    row_once(&mut node, &mut client, &thread, "the first turn's end", |row| row["state"] != "running" && row["last_turn"]["how"] == "completed").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let second = a_turn(&mut node).await;
    assert_eq!(second.message.text, "Second");
    node.applied(&second.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, started()))).await;
    let running = row_once(&mut node, &mut client, &thread, "the second turn, running", |row| row["state"] == "running" && row["turn"].is_string()).await;
    // The first's start answered again, as failed.
    node.send(&failed_start(&first)).await;
    no_turn(&mut node, Duration::from_secs(2)).await;
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "running", "the second turn runs on: {row}");
    assert_eq!(row["turn"], running["turn"], "the same turn: {row}");
    assert_eq!(could_not_start(&mut client), 0, "nothing was refused");
    // It ends as its own node says.
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, ended(pill_proto::wire::TurnOutcome::Completed)))).await;
    let row = row_once(&mut node, &mut client, &thread, "the second turn's end", |row| row["state"] != "running").await;
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// Step 3 P2-1: Stop is pressed while the node copying a turn's files is
/// away, with nothing queued behind it. The node comes back without the
/// turn: the stop settles it there and then and the thread runs nothing.
/// A late failure answered for the stopped start (the old process's, cut
/// off with the line) fails nothing: the turn stays ended interrupted, no
/// notice says it could not start, and the next message runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_failure_for_a_start_stopped_as_its_node_came_back_says_nothing_could_not_start() {
    let scratch = Scratch::new("stopped-away-late-failure");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let first = a_turn(&mut node).await;
    // Cut off while the files copy; Stop is pressed meanwhile.
    node.close().await;
    node_away(&mut client);
    client.done("thread.interrupt", json!({ "thread": thread }));
    // A fresh process dials back, holding no turn: the stop goes once more.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let stop = a_stop(&mut node, &thread, "").await;
    node.send(&stop_done(&stop)).await;
    let settled = row_once(&mut node, &mut client, &thread, "the stopped turn's end", |row| row["state"] != "running" && row["last_turn"]["how"] == "interrupted").await;
    assert!(settled["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{settled}");
    no_turn(&mut node, Duration::from_secs(2)).await;

    // The old process's late answer: its start failed, not stopped.
    node.send(&failed_start(&first)).await;
    no_turn(&mut node, Duration::from_secs(2)).await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["state"], "running", "{row}");
    assert_eq!(row["last_turn"]["how"], "interrupted", "still ended as the member stopped it: {row}");
    assert_eq!(row["last_turn"]["turn"], settled["last_turn"]["turn"], "no other turn ended: {row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{row}");
    assert_eq!(could_not_start(&mut client), 0, "no notice says the stopped turn could not start");
    // A new message runs, refused for nothing.
    client.done("thread.send", json!({ "thread": thread, "text": "Never mind, look at this" }));
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, "Never mind, look at this");
    run_well(&mut node, &tid, &next, 1).await;
    let row = row_once(&mut node, &mut client, &thread, "the next turn's end", |row| row["state"] != "running").await;
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert_eq!(could_not_start(&mut client), 0);
}

/// The same late failure once the later turn is over too, and the thread
/// runs nothing: the stopped start's message waits nowhere, and the last
/// turn is another. Nothing fails: the last turn stays as it ended, no
/// notice says anything could not start, and the next message runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_failure_for_a_stopped_start_after_a_later_turn_ended_says_nothing_could_not_start() {
    let scratch = Scratch::new("stopped-late-failure-idle");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let first = a_turn(&mut node).await;
    node.close().await;
    node_away(&mut client);
    client.done("thread.interrupt", json!({ "thread": thread }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let stop = a_stop(&mut node, &thread, "").await;
    node.send(&stop_done(&stop)).await;
    row_once(&mut node, &mut client, &thread, "the stopped turn's end", |row| row["state"] != "running" && row["last_turn"]["how"] == "interrupted").await;
    // A later message runs to its end.
    client.done("thread.send", json!({ "thread": thread, "text": "Then the photos" }));
    let second = a_turn(&mut node).await;
    assert_eq!(second.message.text, "Then the photos");
    run_well(&mut node, &tid, &second, 1).await;
    let over = row_once(&mut node, &mut client, &thread, "the second turn's end", |row| row["state"] != "running" && row["last_turn"]["how"] == "completed").await;

    // Only now the stopped start's answer: failed, not stopped.
    node.send(&failed_start(&first)).await;
    no_turn(&mut node, Duration::from_secs(2)).await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["state"], "running", "{row}");
    assert_eq!(row["last_turn"], over["last_turn"], "the last turn stays as it ended: {row}");
    assert_eq!(could_not_start(&mut client), 0, "no notice says the stopped turn could not start");
    client.done("thread.send", json!({ "thread": thread, "text": "And the sound" }));
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, "And the sound");
}

/// Step 3 Minor #2: a late failure (not stopped) answered on a run again's
/// frame for an earlier turn, while a later held turn's run again is
/// handed and its turn runs. That run again (in flight, held) is left as
/// it is: it is neither put back nor ended, no notice says it could not
/// start, and it runs to its end once its node takes it, run once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_failure_on_an_earlier_run_agains_frame_leaves_the_running_run_again_alone() {
    let scratch = Scratch::new("failed-late-earlier-run-again");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_MS", "400"), ("PILL_HUB_RETRY_LEAST_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    // Held at a limit, run again, and run to its end.
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let first = a_turn(&mut node).await;
    run_to(&mut node, &tid, &first, 1, failed_with("429 Too Many Requests")).await;
    let earlier = a_turn(&mut node).await;
    assert_eq!(earlier.message.text, "Count the files");
    assert_ne!(earlier.message.id, first.message.id, "a run again of its own");
    run_well(&mut node, &tid, &earlier, 3).await;
    row_once(&mut node, &mut client, &thread, "the run again's end", |row| row["state"] != "running" && row["last_turn"]["how"] == "completed").await;
    // A second message, held at a limit too: its run again is handed.
    client.done("thread.send", json!({ "thread": thread, "text": "Count the folders" }));
    let second = a_turn(&mut node).await;
    assert_eq!(second.message.text, "Count the folders");
    run_to(&mut node, &tid, &second, 5, failed_with("429 Too Many Requests")).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Count the folders");
    assert_ne!(again.id, earlier.id);
    let running = row_once(&mut node, &mut client, &thread, "the second run again's turn, running", |row| row["state"] == "running" && row["turn"].is_string()).await;
    assert!(!earlier.id.contains(running["turn"].as_str().unwrap()), "the earlier frame names an earlier turn: {} / {running}", earlier.id);

    // The earlier run again's start answered late, as failed.
    node.send(&failed_start(&earlier)).await;
    no_turn(&mut node, Duration::from_secs(2)).await;
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "running", "the run again's turn runs on: {row}");
    assert_eq!(row["turn"], running["turn"], "the same turn: {row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "nothing put back: {row}");
    assert_eq!(could_not_start(&mut client), 0, "nothing was refused");
    // Its node takes the run again handed: it runs to its end, once.
    run_well(&mut node, &tid, &again, 7).await;
    let row = row_once(&mut node, &mut client, &thread, "the second run again's end", |row| row["state"] != "running").await;
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node, Duration::from_secs(2)).await;
    let (row, _) = client.thread(&thread);
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "run once, never left queued: {row}");
    assert_eq!(could_not_start(&mut client), 0);
}

/// Answers `turn`'s start as failed (refused by the node), not stopped.
fn failed_start(turn: &StartTurn) -> NodeFrame {
    NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some("the node refused it".into()), stopped: false, rotated: false })
}

/// Welcomed as a node that says it speaks `features`.
async fn welcomed_speaking(address: &str, node: &str, key: &str, features: &[&str]) -> StandIn {
    match StandIn::hello_full(address, node, key, None, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// Waits until the hub holds its only node as away.
fn node_away(client: &mut Client) {
    wait("the node, away", QUICK, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
}

/// Runs `turn` of `thread` on the node to its end, from `seq`: taken,
/// begun, and ended well.
async fn run_well(node: &mut StandIn, thread: &pill_proto::ThreadId, turn: &StartTurn, seq: u64) {
    run_to(node, thread, turn, seq, ended(pill_proto::wire::TurnOutcome::Completed)).await;
}

/// Runs `turn` of `thread` on the node from `seq` to `end`, written
/// nothing of its own.
async fn run_to(node: &mut StandIn, thread: &pill_proto::ThreadId, turn: &StartTurn, seq: u64, end: pill_proto::wire::TurnMark) {
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 1)).await;
}

/// Review 2 residual 2 (c): Stop is pressed while the node copying a
/// turn's files is away, and a second message waits behind it. The node
/// comes back without the turn: the stop settles it there and then, the
/// second message runs next, and a late failure answered for the stopped
/// turn's start leaves that second turn running.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_settled_as_its_node_comes_back_runs_the_next_message_and_a_late_failure_leaves_it_alone() {
    let scratch = Scratch::new("stopped-away-next-message");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let first = a_turn(&mut node).await;
    // Cut off while the files copy; a second message, then Stop.
    node.close().await;
    node_away(&mut client);
    client.done("thread.send", json!({ "thread": thread, "text": "Then the photos" }));
    client.done("thread.interrupt", json!({ "thread": thread }));
    // A fresh process dials back, holding no turn: the stop goes once
    // more, and the second message runs next.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let mut stop = None;
    let second = loop {
        match node.next(QUICK).await {
            Ok(HubFrame::Interrupt(order)) if order.thread.as_str() == thread => {
                node.send(&stop_done(&order)).await;
                stop = Some(order);
            }
            Ok(HubFrame::StartTurn(turn)) if turn.message.text == "Then the photos" => break turn,
            Ok(HubFrame::StartTurn(turn)) => panic!("a turn was sent where none may go: {} ({})", turn.message.text, turn.id),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) => panic!("the stop and the next message: {why}"),
        }
    };
    assert!(stop.is_some(), "the stop went once more before the next turn");
    assert_ne!(second.id, first.id);
    let (row, _) = client.thread(&thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "the stopped turn ended interrupted: {row}");
    node.applied(&second.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    let running = row_once(&mut node, &mut client, &thread, "the second turn, running", |row| row["state"] == "running" && row["turn"].is_string()).await;
    assert!(running["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{running}");

    // The old process's late answer: its start failed.
    node.send(&failed_start(&first)).await;
    no_turn(&mut node, Duration::from_secs(2)).await;
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "running", "the second turn runs on: {row}");
    assert_eq!(row["turn"], running["turn"], "the same turn: {row}");
    assert_eq!(could_not_start(&mut client), 0, "nothing was refused");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, ended(pill_proto::wire::TurnOutcome::Completed)))).await;
    let row = row_once(&mut node, &mut client, &thread, "the second turn's end", |row| row["state"] != "running").await;
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// Review 2 residual 2 (b), steers kept unsent: Stop is pressed while the
/// node copying a turn's files is away, with a steer kept beside it. Back,
/// the stop settles the turn first, and the steer is folded into the
/// thread's next message (never into the stopped one), which runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_kept_beside_a_stop_settled_as_its_node_comes_back_runs_next() {
    let scratch = Scratch::new("stopped-away-steer-unsent");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let first = a_turn(&mut node).await;
    node.close().await;
    node_away(&mut client);
    client.done("thread.steer", json!({ "thread": thread, "text": "And the subtitles" }));
    client.done("thread.interrupt", json!({ "thread": thread }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let mut stop = None;
    let next = loop {
        match node.next(QUICK).await {
            Ok(HubFrame::Interrupt(order)) if order.thread.as_str() == thread => {
                node.send(&stop_done(&order)).await;
                stop = Some(order);
            }
            Ok(HubFrame::Steer(steer)) if steer.thread.as_str() == thread => panic!("a steer kept unsent was sent to no running turn: {}", steer.message.text),
            Ok(HubFrame::StartTurn(turn)) if turn.thread.as_str() == thread => break turn,
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) => panic!("the stop and the next turn: {why}"),
        }
    };
    assert!(stop.is_some(), "the stop went once more before the next turn");
    assert_ne!(next.id, first.id);
    assert!(next.message.text.contains("And the subtitles"), "the steer, folded into the next message: {}", next.message.text);
    assert!(!next.message.text.contains("Look at this video"), "never joined to the stopped message: {}", next.message.text);
    let (row, _) = client.thread(&thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert_eq!(could_not_start(&mut client), 0);
}

/// Review 2 residual 2 (b), durable steers sent: a member's steer went out
/// into a turn whose files were still copying, the node was cut off, and a
/// second was kept unsent behind it with the stop. Back on a node that
/// reads `only_running`, both go again only for a running turn, the stop
/// settles the stopped turn, and both, handed back once it ended, are
/// folded into the thread's next messages and run: none lost, and neither
/// joined to the stopped message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn durable_steers_sent_again_beside_a_stop_settled_as_its_node_comes_back_are_folded_after_it() {
    const SENT_AGAIN: &[&str] = &["durable_steer", pill_proto::wire::STEER_ONLY_RUNNING_FEATURE];
    let scratch = Scratch::new("stopped-away-steer-durable");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let mut node = welcomed_speaking(&hub.address(), &laptop, &key, SENT_AGAIN).await;
    let thread = client.created("thread.create", json!({ "title": "The video", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Look at this video" }));
    let first = a_turn(&mut node).await;
    // Steered into the turn handed, never answered.
    client.done("thread.steer", json!({ "thread": thread, "text": "Also the audio" }));
    let sent = tokio::time::timeout(
        QUICK,
        node.until("the first steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread.as_str() == thread => Some(steer.clone()),
            _ => None,
        }),
    )
    .await
    .expect("the first steer in time");
    assert!(sent.message.text.contains("Also the audio"), "{}", sent.message.text);
    node.close().await;
    node_away(&mut client);
    client.done("thread.steer", json!({ "thread": thread, "text": "And the subtitles" }));
    client.done("thread.interrupt", json!({ "thread": thread }));

    let mut node = welcomed_speaking(&hub.address(), &laptop, &key, SENT_AGAIN).await;
    let mut stop = None;
    let mut again = Vec::new();
    while stop.is_none() || again.len() < 2 {
        match node.next(QUICK).await {
            Ok(HubFrame::Interrupt(order)) if order.thread.as_str() == thread => {
                node.send(&stop_done(&order)).await;
                stop = Some(order);
            }
            Ok(HubFrame::Steer(steer)) if steer.thread.as_str() == thread => {
                assert!(steer.only_running, "sent again only for a running turn: {}", steer.message.text);
                again.push(steer);
            }
            Ok(HubFrame::StartTurn(turn)) => panic!("a turn was sent before the steers were handed back: {} ({})", turn.message.text, turn.id),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) => panic!("the stop and both steers, sent again: stop {stop:?}, steers {again:?}: {why}"),
        }
    }
    assert_eq!(again[0].id, sent.id, "the steer sent before, again under its frame id, first");
    assert!(again[1].message.text.contains("And the subtitles"), "the one kept unsent, right behind it: {}", again[1].message.text);
    // The stopped turn settled as the node came back.
    let (row, _) = client.thread(&thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    // No turn runs on the node: both are handed back, in order.
    for steer in &again {
        node.send(&NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn it was sent into ended before it could be given".into()), stopped: false, rotated: false })).await;
    }
    // Each runs: none lost, never the stopped message.
    let mut said = String::new();
    let mut seq = 1;
    while !(said.contains("Also the audio") && said.contains("And the subtitles")) {
        let turn = a_turn(&mut node).await;
        assert_ne!(turn.id, first.id);
        assert!(!turn.message.text.contains("Look at this video"), "the stopped message never runs: {}", turn.message.text);
        said.push_str(&turn.message.text);
        said.push('\n');
        run_well(&mut node, &tid, &turn, seq).await;
        seq += 2;
        assert!(seq < 10, "the steers ran in time: {said}");
    }
    assert!(said.find("Also the audio") <= said.find("And the subtitles"), "in the order they were sent: {said}");
    assert_eq!(could_not_start(&mut client), 0);
}

/// Review 2 residual 2 (a): a turn held at a limit is run again, and the
/// hub's own stop (none asked by a member or an agent) cuts that run
/// again's start short. Its message goes back at the head of the queue,
/// not refused and with no notice: it runs again at once, with no new
/// message sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turns_run_again_cut_short_by_the_hubs_own_stop_runs_again_unrefused() {
    let scratch = Scratch::new("held-run-again-quiet");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_MS", "400"), ("PILL_HUB_RETRY_LEAST_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let first = a_turn(&mut node).await;
    run_to(&mut node, &tid, &first, 1, failed_with("429 Too Many Requests")).await;
    // Held, then run again with its own message.
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Count the files");
    assert_ne!(again.message.id, first.message.id);
    // Cut short by a stop of the hub's own.
    node.send(&stopped_start(&again)).await;
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, "Count the files", "its message, back at the head");
    assert_ne!(next.id, again.id, "a turn of its own");
    assert_eq!(could_not_start(&mut client), 0, "nothing failed");
    run_well(&mut node, &tid, &next, 3).await;
    let row = row_once(&mut node, &mut client, &thread, "the turn's end", |row| row["state"] != "running").await;
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "run once, never left queued: {row}");
}

/// Review 2 residual 2 (a), with a count: a message put back once already
/// after a failed turn (`failed-`, counted) is held at a limit and its run
/// again cut short by the hub's own stop. Put back at the head, it keeps
/// its count: it runs again at once (not refused, no notice), and failing
/// again it is let go as one put back already, so the message behind it
/// runs next. Put back with no count, it would be kept and refused again,
/// holding up the message behind it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_run_again_cut_short_by_the_hubs_own_stop_keeps_its_put_back_count() {
    let scratch = Scratch::new("held-run-again-quiet-count");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_MS", "400"), ("PILL_HUB_RETRY_LEAST_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, key) = hub.pair("My laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    let broken = || failed_with("invalid configuration: an unknown option was given");
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    // Fails before its harness wrote anything: put back, counted, refused.
    let first = a_turn(&mut node).await;
    run_to(&mut node, &tid, &first, 1, broken()).await;
    let refused = row_once(&mut node, &mut client, &thread, "the failed turn's end", |row| row["state"] != "running").await;
    assert!(refused["queued"][0]["id"].as_str().is_some_and(|id| id.starts_with("failed-")), "{refused}");
    // Something changes (a new message): the one put back runs first.
    client.done("thread.send", json!({ "thread": thread, "text": "And the folders" }));
    let second = a_turn(&mut node).await;
    assert_eq!(second.message.text, "Count the files");
    run_to(&mut node, &tid, &second, 3, failed_with("429 Too Many Requests")).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Count the files", "run again with its own message");
    // Cut short by a stop of the hub's own: back at the head, not refused.
    node.send(&stopped_start(&again)).await;
    let third = a_turn(&mut node).await;
    assert_eq!(third.message.text, "Count the files", "back at the head, ahead of the message behind it");
    assert_eq!(could_not_start(&mut client), 0, "nothing said it could not start");
    // Failing again: let go as one put back already.
    run_to(&mut node, &tid, &third, 5, broken()).await;
    let fourth = a_turn(&mut node).await;
    assert_eq!(fourth.message.text, "And the folders", "the message behind it runs next");
    let notices = client.get("rows", json!({ "kind": "notice" })).to_string();
    assert!(notices.contains("a message failed before the harness could answer it"), "let go with its count kept: {notices}");
    assert_eq!(could_not_start(&mut client), 0);
}

fn failed_with(error: &str) -> pill_proto::wire::TurnMark {
    pill_proto::wire::TurnMark::Ended { outcome: pill_proto::wire::TurnOutcome::Failed, error: Some(error.into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

/// A harness and an account serving `everyday`, a node welcomed, and a
/// default model that runs nowhere yet (its harness is only offered): no
/// other is put in its place, so what a thread made now names neither model
/// nor harness. `everyday` is there from the start, so only what a test
/// changes starts a refused message. Last, the node's id and key, to welcome
/// it again.
async fn naming_nothing(name: &str) -> (Scratch, HubProcess, Client, StandIn, String, String) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done(
        "model.add",
        json!({ "name": "everyday", "names": { "harnesses": [{ "harness": "a-harness", "name": "everyday" }], "providers": [] }, "efforts": [], "accounts": [] }),
    );
    client.done(
        "account.add",
        json!({ "name": "mine", "provider": "a-provider", "kind": "key", "format": "messages", "address": "https://models.invalid", "credential": "a-key", "models": { "everyday": "everyday" } }),
    );
    client.done("harness.add", json!({ "name": "offered-harness", "version": "1", "available": true }));
    client.done(
        "model.add",
        json!({ "name": "offered", "names": { "harnesses": [{ "harness": "offered-harness", "name": "offered" }], "providers": [] }, "efforts": [], "accounts": [] }),
    );
    client.done("workspace.set_default_model", json!({ "model": "offered", "harness": "offered-harness" }));
    let (laptop, key) = hub.pair("My laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    (scratch, hub, client, node, laptop, key)
}

/// A turn refused for having no harness to start in (nothing names it a
/// model either, or the one it is on decides none) keeps its message queued.
async fn refused_for_no_harness(node: &mut StandIn, client: &mut Client, thread: &str) {
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the trip" }));
    let refused = row_once(node, client, thread, "the refusal", |row| row["last_turn"]["how"] == "failed" && row["state"] != "running").await;
    assert!(refused["last_turn"]["reason"].as_str().is_some_and(|why| why == "there is no model to run it on. Connect a harness or pick a model" || why.starts_with("no harness is named for this thread: ")), "{refused}");
    assert_eq!(refused["queued"][0]["text"], "Plan the trip", "{refused}");
    no_turn(node, Duration::from_millis(500)).await;
}

/// B68: a thread made before the workspace had a default model that runs,
/// its turn refused for want of a harness, starts its queued message as soon
/// as one is set, on that model, with no new message sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_for_no_harness_runs_once_a_default_model_is_set() {
    let (_scratch, _hub, mut client, mut node, ..) = naming_nothing("refused-default-model").await;
    let thread = client.created("thread.create", json!({ "title": "Made before a default" }));
    let (row, _) = client.thread(&thread);
    assert!(row["model"].is_null() && row["harness"].is_null(), "{row}");
    refused_for_no_harness(&mut node, &mut client, &thread).await;

    client.done("workspace.set_default_model", json!({ "model": "everyday", "harness": "a-harness" }));
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.message.text, "Plan the trip");
    assert_eq!(turn.thread.as_str(), thread);
    let (row, _) = client.thread(&thread);
    assert_eq!((row["model"].as_str(), row["harness"].as_str()), (Some("everyday"), Some("a-harness")), "{row}");
}

/// B68: a thread under a role that named no model, its turn refused for
/// want of a harness, starts its queued message as soon as its role is
/// given one, with no new message sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_for_no_harness_runs_once_its_role_names_one() {
    let (_scratch, _hub, mut client, mut node, ..) = naming_nothing("refused-role-update").await;
    let (role, thread) = under_a_hive_naming_nothing(&mut client);
    refused_for_no_harness(&mut node, &mut client, &thread).await;

    client.done("role.update", json!({ "role": role, "model": "everyday", "harness": "a-harness" }));
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.message.text, "Plan the trip");
    assert_eq!(turn.thread.as_str(), thread);
}

/// B68 Review 1 P1-1: the same, with the role given a harness alone and no
/// model: the role's harness is the thread's, and its queued message
/// reaches the node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_for_no_harness_runs_once_its_role_names_a_harness_alone() {
    let (_scratch, _hub, mut client, mut node, ..) = naming_nothing("refused-role-harness").await;
    let (role, thread) = under_a_hive_naming_nothing(&mut client);
    refused_for_no_harness(&mut node, &mut client, &thread).await;

    client.done("role.update", json!({ "role": role, "harness": "a-harness" }));
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.message.text, "Plan the trip");
    assert_eq!(turn.thread.as_str(), thread);
}

/// B68 Review 2 R2-P1: a turn that starts in its role's harness with no
/// model, while its node is away, is sent when the node is welcomed again.
/// That send reads what the turn runs on from the thread's row, so the row
/// must keep the role's harness: else it is refused again, for no harness.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_in_its_roles_harness_alone_is_sent_again_in_it_once_its_node_is_back() {
    let (_scratch, hub, mut client, mut node, laptop, key) = naming_nothing("refused-role-harness-again").await;
    let (role, thread) = under_a_hive_naming_nothing(&mut client);
    refused_for_no_harness(&mut node, &mut client, &thread).await;

    // The node goes away; the role is given a harness alone. The turn
    // starts in the record, with nowhere to send it yet.
    node.close().await;
    wait("the node, away", QUICK, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
    client.done("role.update", json!({ "role": role, "harness": "a-harness" }));
    let started = wait("the turn, started with nowhere to go", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] == "running").then_some(row)
    });
    assert_eq!(started["harness"].as_str(), Some("a-harness"), "the row keeps its role's harness: {started}");
    assert!(started["model"].is_null(), "{started}");

    // Back: the turn is sent again from the row, in the role's harness.
    let (mut back, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    let turn = a_turn(&mut back).await;
    assert_eq!(turn.message.text, "Plan the trip");
    assert_eq!(turn.thread.as_str(), thread);
}

/// A project whose Hive role is made to name nothing (as an older record's
/// could), and a discussion with it, naming nothing: the role and the
/// thread.
fn under_a_hive_naming_nothing(client: &mut Client) -> (String, String) {
    let project = client.created("project.create", json!({ "name": "Spring launch" }));
    let roles = client.get("rows", json!({ "kind": "role" }));
    let role = roles
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["row"]["scope"]["project"] == project.as_str() && row["row"]["project_role"] == "hive")
        .and_then(|row| row["row"]["id"].as_str())
        .expect("the project's Hive role")
        .to_owned();
    client.done("role.update", json!({ "role": role, "clear": ["model", "harness"] }));
    let thread = client.created("thread.create", json!({ "title": "Under a role naming nothing", "project": project }));
    let (row, _) = client.thread(&thread);
    assert_eq!(row["role"].as_str(), Some(role.as_str()), "{row}");
    assert!(row["model"].is_null() && row["harness"].is_null(), "{row}");
    (role, thread)
}

/// How many turns of `thread` have ended.
fn turns_ended(client: &mut Client, thread: &str) -> usize {
    events_of(&client.events(), "thread.turn_ended", thread).len()
}

/// A thread put on a model two harnesses run, naming neither, under a role
/// that names one, with a message refused for it once: the role, the thread
/// and its queued message.
async fn refused_on_a_shared_model(node: &mut StandIn, client: &mut Client) -> (String, String, String) {
    client.harness("b-harness");
    let (role, _) = under_a_hive_naming_nothing(client);
    client.done("role.update", json!({ "role": role, "harness": "a-harness" }));
    let project = client.get("rows", json!({ "kind": "role" })).as_array().unwrap().iter().find(|row| row["row"]["id"] == role.as_str()).and_then(|row| row["row"]["scope"]["project"].as_str()).unwrap().to_owned();
    // Named before the record knows it, as a model's name may be: which
    // harness runs it is then nobody's word.
    let thread = client.created("thread.create", json!({ "title": "On a shared model", "project": project, "model": "shared" }));
    client.done(
        "model.add",
        json!({ "name": "shared", "names": { "harnesses": [{ "harness": "a-harness", "name": "shared" }, { "harness": "b-harness", "name": "shared" }], "providers": [] }, "efforts": [], "accounts": [] }),
    );
    // Served, so it is up: a thread waits for a model that is not, and is
    // refused nothing.
    client.done(
        "account.add",
        json!({ "name": "shared-key", "provider": "a-provider", "kind": "key", "format": "messages", "address": "https://models.invalid", "credential": "another-key", "models": { "shared": "shared" } }),
    );
    let (row, _) = client.thread(&thread);
    assert_eq!((row["chosen"].as_bool(), row["model"].as_str(), row["role"].as_str()), (Some(true), Some("shared"), Some(role.as_str())), "{row}");
    assert!(row["harness"].is_null(), "{row}");
    refused_for_no_harness(node, client, &thread).await;
    let (row, _) = client.thread(&thread);
    let why = row["last_turn"]["reason"].as_str().unwrap_or_default().to_owned();
    assert!(why.contains("it chose model `shared` without a harness (overriding its role's harness `a-harness`)"), "{why}");
    assert!(!why.contains("its role names none"), "{why}");
    assert_eq!(turns_ended(client, &thread), 1, "{row}");
    let message = row["queued"][0]["id"].as_str().expect("its message, queued").to_owned();
    (role, thread, message)
}

/// itm_01MAWSQ01DA4VTDCDK8C6AED66: a thread on a model of its own that
/// decides no harness is refused once, saying so, and never again for a node
/// that connects, its role (which it does not run on), another model or an
/// account that changes nothing of it: each used to fail it again, without
/// end. Its queued message given a harness, it runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_for_no_harness_fails_once_however_many_nodes_connect() {
    let (_scratch, hub, mut client, mut node, laptop, key) = naming_nothing("refused-once").await;
    let (role, thread, message) = refused_on_a_shared_model(&mut node, &mut client).await;
    let (first, _) = client.thread(&thread);

    // Another machine connects, twice, and its own again.
    let (desktop, desktop_key) = hub.pair("My desktop");
    let (mut other, _) = StandIn::welcomed(&hub.address(), &desktop, &desktop_key).await;
    no_turn(&mut other, Duration::from_millis(700)).await;
    other.close().await;
    let (mut other, _) = StandIn::welcomed(&hub.address(), &desktop, &desktop_key).await;
    no_turn(&mut other, Duration::from_millis(700)).await;
    node.close().await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), &laptop, &key).await;
    no_turn(&mut node, Duration::from_millis(700)).await;
    assert_eq!(turns_ended(&mut client, &thread), 1, "a node connecting names it no harness");

    // What it does not run on changes.
    client.done("role.update", json!({ "role": role, "model": "everyday", "harness": "a-harness" }));
    client.done("model.update", json!({ "model": "everyday", "efforts": ["low", "high"] }));
    client.done("workspace.set_default_model", json!({ "model": "everyday", "harness": "a-harness" }));
    client.done("account.warm_up", json!({ "account": "mine", "on": true }));
    no_turn(&mut node, Duration::from_millis(700)).await;
    no_turn(&mut other, Duration::from_millis(300)).await;
    let (row, _) = client.thread(&thread);
    assert_eq!(turns_ended(&mut client, &thread), 1, "{row}");
    assert_eq!(row["last_turn"]["turn"], first["last_turn"]["turn"], "{row}");
    assert_eq!(row["queued"][0]["id"], message.as_str(), "{row}");
    assert_eq!(could_not_start(&mut client), 1);

    // Its message told where to run: it does, at once.
    other.close().await;
    wait("the other machine, away", QUICK, || {
        let nodes = client.get("nodes", json!({}));
        nodes["nodes"].as_array().unwrap().iter().any(|node| node["id"] == desktop.as_str() && node["connected"] == false).then_some(())
    });
    client.done("thread.queued_edit", json!({ "thread": thread, "message": message, "text": "Plan the trip", "execution_target": { "harness": "a-harness" } }));
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.message.text, "Plan the trip");
    assert_eq!(turn.thread.as_str(), thread);
    assert_eq!(turns_ended(&mut client, &thread), 1, "never failed again");
}

/// The same thread, its model left to one harness alone: its queued message
/// runs at once, with nothing sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_for_no_harness_runs_once_its_own_model_decides_one() {
    let (_scratch, _hub, mut client, mut node, ..) = naming_nothing("refused-model-decides").await;
    let (_, thread, _) = refused_on_a_shared_model(&mut node, &mut client).await;
    client.done("model.update", json!({ "model": "shared", "names": { "harnesses": [{ "harness": "b-harness", "name": "shared" }], "providers": [] } }));
    let turn = a_turn(&mut node).await;
    assert_eq!((turn.thread.as_str(), turn.message.text.as_str()), (thread.as_str(), "Plan the trip"));
    assert_eq!(turns_ended(&mut client, &thread), 1);
}

/// The same thread, handed to a harness (as one is picked for it on its
/// screen): its queued message runs at once, with nothing sent. No node
/// coming back tries it again any more, so this must.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_for_no_harness_runs_once_its_thread_is_handed_to_one() {
    let (_scratch, _hub, mut client, mut node, ..) = naming_nothing("refused-handed-off").await;
    let (_, thread, _) = refused_on_a_shared_model(&mut node, &mut client).await;
    client.done("thread.handoff", json!({ "thread": thread, "harness": "b-harness" }));
    let turn = a_turn(&mut node).await;
    assert_eq!((turn.thread.as_str(), turn.message.text.as_str()), (thread.as_str(), "Plan the trip"));
    assert_eq!(turns_ended(&mut client, &thread), 1);
}
