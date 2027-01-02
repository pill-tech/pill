//! Hive Check-In v2, Slice 2, through the hub: a project's Hive reads its
//! check-in state (`project.check_in_state`: the digest, the ledger, the
//! scorecards and the live sandbox queue) and keeps its ledger
//! (`project.set_check_in_ledger`), its own project's alone and never past
//! a sealed compartment; a scorecard is the hub's alone to record, and the
//! runner keeps one for each project check-in turn as it ends, with the
//! calls the turn made.
//!
//! Run with `cargo nextest run -p pill-hub --test hive check_in_scorecard::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Clock, Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolResult, TurnOutcome};
use pill_proto::*;
use serde_json::{json, Value};

const NODE_KEY: &str = "the-key-this-node-was-given";
const MINUTE: i64 = 60_000;
const SENDBLUE: &str = "dev.pill.sendblue";

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, Value> {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    if answer["ok"] == true {
        Ok(answer["result"].clone())
    } else {
        Err(answer)
    }
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

/// The owner's iMessage line with his assistant on it: his assistant
/// thread, outside every project.
async fn owners_assistant(hub: &Hub, owner: &MemberId) -> ThreadId {
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    apply(hub, "plugin", Actor::Hub, Command::HubPluginBuiltIn(plugin)).await;
    let line = ChannelAdd {
        name: "imessage".into(),
        plugin: Some(SENDBLUE.into()),
        assistant: true,
        member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
        ..ChannelAdd::default()
    };
    apply(hub, "line", Actor::Member { member: owner.clone() }, Command::ChannelAdd(line)).await;
    hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap()
}

fn ask_about(thread: &ThreadId, item: Option<&str>, title: &str) -> Command {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: item.map(|i| ItemId::parse(i).unwrap()),
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn raised(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("raising gave {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hive_reads_its_check_in_state_and_keeps_its_ledger_within_its_compartment() {
    let scratch = Scratch::new("check-in-scorecard");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let sealed_project = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": sealed_project, "compartment": sealed }));
    let talk = member.created("thread.create", json!({ "project": launch, "title": "Hive" }));
    let filed = member.done("item.file", json!({ "project": launch, "title": "Print the kit", "closes_on": { "kind": "manual" } }));
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("filed: {filed}")).to_owned();
    let talk_id = ThreadId::parse(&talk).unwrap();
    // Filing it opened a hidden worker of the Hive's to place it: from filing,
    // before any turn starts, `Placer::Starting` hides the item from the
    // check-in, and once the hub starts that turn (which, with no machine to
    // run it, never ends) `Placer::Active` keeps it hidden
    // (`Placers::being_placed`). Archiving the worker clears both: the item
    // is the check-in's.
    let worker = read(&mut member, "record.rows", json!({ "collection": "items", "id": item, "view": "full" })).unwrap()["rows"][0]["placing"].as_str().map(str::to_owned);
    let worker = worker.unwrap_or_else(|| panic!("filing {item} opened a worker to place it"));
    member.done("thread.archive", json!({ "thread": worker }));
    let mut hive = connect_thread(&hub, &talk_id, t0);

    // Its own project's state, named or not, within the digest's bytes with
    // the live sandbox queue's line last; never a sealed project's.
    let state = read(&mut hive, "project.check_in_state", json!({})).unwrap();
    assert_eq!(state["project"], launch.as_str(), "{state}");
    let markdown = state["digest_markdown"].as_str().unwrap();
    assert!(markdown.starts_with(pill_record::DIGEST_HEAD), "{markdown}");
    assert!(markdown.len() <= pill_record::DIGEST_MOST_BYTES, "{}", markdown.len());
    assert!(markdown.lines().last().is_some_and(|l| l.starts_with("  Sandbox queue: total ")), "{markdown}");
    assert!(state["sandbox_queue"]["max"].is_number(), "{state}");
    assert!(state["digest"]["roles"].is_array() && state["scorecards"].is_array(), "{state}");
    assert!(read(&mut hive, "project.check_in_state", json!({ "project": launch })).is_ok());
    let unseen = read(&mut hive, "project.check_in_state", json!({ "project": sealed_project })).expect_err("a sealed project's state was read");
    assert!(unseen.to_string().contains("there is no such thing this caller may see"), "{unseen}");

    // Its ledger: a hold with its reason and recheck condition, shown next.
    let held = hive.cmd(
        "project.set_check_in_ledger",
        json!({ "upsert_holds": [{ "item": item, "reason": "waiting on proofs", "recheck_condition": "the proofs are back" }], "commitments": ["Ship the kit by Friday"] }),
    );
    assert!(held.is_ok(), "{held:?}");
    let state = read(&mut hive, "project.check_in_state", json!({})).unwrap();
    assert_eq!(state["ledger"]["holds"][0]["item"], item.as_str(), "{state}");
    assert_eq!(state["ledger"]["holds"][0]["remaining_check_ins"], 2, "{state}");
    // Held, tagged once; its reason said in the Held section alone.
    let markdown = state["digest_markdown"].as_str().unwrap();
    assert!(markdown.contains(&format!("`{item}` (no outcome; any role; held_for_hive) [HELD]")) && !markdown.contains("[HELD:"), "{markdown}");
    assert!(markdown.contains(&format!("Held: `{item}` because waiting on proofs")), "{markdown}");
    assert_eq!((state["digest"]["ready_count"].as_u64(), state["digest"]["ready_held_count"].as_u64(), state["digest"]["ready_actionable_count"].as_u64()), (Some(1), Some(1), Some(0)), "{state}");
    // Asked for no page: none said beside the digest.
    for key in ["ready_total_matching", "ready_offset", "ready_limit", "ready_has_more"] {
        assert!(state.get(key).is_none(), "{key} on a plain read: {state}");
    }
    let paged = read(&mut hive, "project.check_in_state", json!({ "ready_limit": 24 })).unwrap();
    assert_eq!((paged["ready_total_matching"].as_u64(), paged["ready_offset"].as_u64(), paged["ready_limit"].as_u64(), paged["ready_has_more"].as_bool()), (Some(1), Some(0), Some(24), Some(false)), "{paged}");
    // Paged: the placeable ones alone (none), a role holding none, a page
    // past the last; every other count the whole digest's.
    for asked in [json!({ "actionable_only": true }), json!({ "role": "workhorse" }), json!({ "ready_offset": 1, "ready_limit": 60 })] {
        let paged = read(&mut hive, "project.check_in_state", asked.clone()).unwrap();
        assert_eq!(paged["digest"]["ready"].as_array().map(Vec::len), Some(0), "{asked}: {paged}");
        assert_eq!(paged["digest"]["ready_count"], 1, "{asked}: {paged}");
        assert_eq!(paged["ready_has_more"], false, "{asked}: {paged}");
    }
    let paged = read(&mut hive, "project.check_in_state", json!({ "ready_offset": 1, "ready_limit": 60 })).unwrap();
    assert_eq!((paged["ready_total_matching"].as_u64(), paged["ready_limit"].as_u64()), (Some(1), Some(50)), "{paged}");
    // A role the project does not have is refused, naming its own roles;
    // a role of its own holding nothing is an empty page that says so.
    let unknown = read(&mut hive, "project.check_in_state", json!({ "role": "nobody" })).expect_err("a role the project does not have");
    assert!(unknown.to_string().contains("no role `nobody` in this project; its roles: ") && unknown.to_string().contains("workhorse"), "{unknown}");
    let paged = read(&mut hive, "project.check_in_state", json!({ "role": "workhorse" })).unwrap();
    let markdown = paged["digest_markdown"].as_str().unwrap();
    assert!(markdown.contains(&format!("  {}: none [filtered: 0 of 1 ready match; from 0]", pill_record::READY_LINE)), "{markdown}");
    let bad = read(&mut hive, "project.check_in_state", json!({ "ready_limit": "many" })).expect_err("a limit that is no number");
    assert!(bad.to_string().contains("ready_limit"), "{bad}");
    // The same words again renew nothing and are skipped, said so (Wave
    // 5C); an empty reason is refused.
    let same = hive.done("project.set_check_in_ledger", json!({ "upsert_holds": [{ "item": item, "reason": "waiting on proofs", "recheck_condition": "the proofs are back" }] }));
    assert_eq!(same["output"]["kind"], "ledger_set", "{same}");
    assert_eq!(same["output"]["skipped"], json!([{ "item": item, "why": "same_words" }]), "{same}");
    assert!(same["output"].get("adjusted").is_none(), "{same}");
    let empty = hive.cmd("project.set_check_in_ledger", json!({ "upsert_holds": [{ "item": item, "reason": " ", "recheck_condition": "x" }] })).expect_err("an empty reason");
    assert_eq!(empty["rejected"]["why"], "invalid", "{empty}");
    // A sealed project's ledger is no project at all to it.
    let walled = hive.cmd("project.set_check_in_ledger", json!({ "project": sealed_project, "commitments": [] })).expect_err("a sealed project's ledger");
    assert_eq!(walled["rejected"]["why"], "not_found", "{walled}");

    // An ask the owner's assistant raised about the project's item is the
    // project's by place, but its work never sees the assistant's
    // conversations: the state neither names nor counts it. The Hive's own
    // ask it does.
    let assistant = owners_assistant(&hub, &owner).await;
    let theirs = raised(&apply(&hub, "theirs", Actor::Thread { thread: assistant.clone() }, ask_about(&assistant, Some(&item), "Book the private dinner?")).await);
    let ours = raised(&apply(&hub, "ours", Actor::Thread { thread: talk_id.clone() }, ask_about(&talk_id, None, "May we print?")).await);
    let state = read(&mut hive, "project.check_in_state", json!({})).unwrap();
    let markdown = state["digest_markdown"].as_str().unwrap();
    assert!(!markdown.contains(theirs.as_str()) && !state["digest"].to_string().contains(theirs.as_str()), "{state}");
    assert!(markdown.contains(ours.as_str()), "{markdown}");
    assert_eq!(state["digest"]["member_asks_count"], 1, "{state}");

    // A key the ledger does not know is refused, naming the ones it does
    // (a misnamed field once read as a call naming nothing); a call naming
    // no field is refused too. The ledger stays as it was.
    let ledger_now = |state: &Value| state["ledger"].clone();
    let before = ledger_now(&read(&mut hive, "project.check_in_state", json!({})).unwrap());
    let unknown = hive.cmd("project.set_check_in_ledger", json!({ "awaited_asks": [{ "ask": ours }] })).expect_err("an unknown key");
    assert!(unknown.to_string().contains("awaited_asks") && unknown.to_string().contains("pending_asks"), "{unknown}");
    let nothing = hive.cmd("project.set_check_in_ledger", json!({})).expect_err("a call naming no field");
    assert_eq!(nothing["rejected"]["why"], "invalid", "{nothing}");
    assert!(nothing.to_string().contains("efficiency_marks"), "{nothing}");
    assert_eq!(ledger_now(&read(&mut hive, "project.check_in_state", json!({})).unwrap()), before, "left as it was");
    // Named right, it is tracked.
    hive.done("project.set_check_in_ledger", json!({ "pending_asks": [{ "ask": ours, "note": "the printer waits on it" }] }));
    let state = read(&mut hive, "project.check_in_state", json!({})).unwrap();
    assert_eq!(state["ledger"]["pending_asks"][0]["ask"], ours.as_str(), "{state}");

    // The policy's keys the same way: an unknown one refused, naming the
    // ones it has, even beside one it knows; a call naming none refused; a
    // sealed project's is no project at all, whatever the call names.
    let launch_id = ProjectId::parse(&launch).unwrap();
    let policy = policy_of(&hub, &launch_id).await;
    for args in [json!({ "lanes": { "print": 1 } }), json!({ "nudge_idle_mins": 30, "lanes": { "print": 1 } })] {
        let unknown = hive.cmd("project.set_check_in_policy", args).expect_err("an unknown key");
        assert!(unknown.to_string().contains("lanes") && unknown.to_string().contains("lane_limits"), "{unknown}");
    }
    let nothing = hive.cmd("project.set_check_in_policy", json!({})).expect_err("a call naming no field");
    assert_eq!(nothing["rejected"]["why"], "invalid", "{nothing}");
    assert!(nothing.to_string().contains("empty_micro_backoff_mins"), "{nothing}");
    for args in [json!({ "project": sealed_project }), json!({ "project": sealed_project, "nudge_idle_mins": 30 })] {
        let walled = hive.cmd("project.set_check_in_policy", args).expect_err("a sealed project's policy");
        assert_eq!(walled["rejected"]["why"], "not_found", "{walled}");
    }
    assert_eq!(policy_of(&hub, &launch_id).await, policy, "left as it was");

    // Let go of in the ledger and handed on with a note, the item is noted,
    // not placeable: counted apart, said on the ready line, and left out of
    // a page of the placeable ones alone.
    hive.done("project.set_check_in_ledger", json!({ "remove_holds": [item] }));
    hive.done("item.hold", json!({ "item": item, "holder": { "kind": "agent" }, "note": "in review", "auto_dispatch": false }));
    let state = read(&mut hive, "project.check_in_state", json!({})).unwrap();
    let count = |key: &str| state["digest"][key].as_u64();
    assert_eq!((count("ready_count"), count("ready_actionable_count"), count("ready_noted_count"), count("ready_held_count")), (Some(1), Some(0), Some(1), Some(0)), "{state}");
    let markdown = state["digest_markdown"].as_str().unwrap();
    assert!(markdown.contains("[HOLD NOTE: in review] (noted: 1 of 1 ready, after the placeable)"), "{markdown}");
    let paged = read(&mut hive, "project.check_in_state", json!({ "actionable_only": true })).unwrap();
    assert_eq!((paged["digest"]["ready"].as_array().map(Vec::len), paged["digest"]["ready_noted_count"].as_u64()), (Some(0), Some(1)), "{paged}");

    // A scorecard is the hub's alone.
    let scored = json!({ "project": launch, "thread": talk, "started_at": t0, "start_rev": 0, "tool_calls": 1, "read_calls": 1, "free_slots_before": 0, "outcome": "completed" });
    assert!(member.cmd("hub.check_in_scored", scored.clone()).is_err());
    assert!(hive.cmd("hub.check_in_scored", scored).is_err());
}

/// Past a thread's page cap a state leaves off its lists and ledger rows
/// and says which `section` reads them: each section read alone is whole,
/// its own fields and nothing else, however much the rest of the state
/// holds, and held to the same walls.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_section_read_alone_is_whole_past_the_page_cap() {
    const PAGE: usize = 3_800;
    let scratch = Scratch::new("check-in-sections");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let sealed_project = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": sealed_project, "compartment": sealed }));
    let talk = ThreadId::parse(&member.created("thread.create", json!({ "project": launch, "title": "Hive" }))).unwrap();
    let workhorse = {
        let launch = ProjectId::parse(&launch).unwrap();
        hub.record
            .read(move |store| Ok(store.all::<Role>()?.into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && r.scope == Scope::Project { project: launch.clone() }).unwrap().id))
            .await
            .unwrap()
    };
    let mut file = |title: String| -> String {
        let filed = member.done("item.file", json!({ "project": launch, "title": title, "holder": { "kind": "agent", "role": workhorse }, "auto_dispatch": false }));
        filed["output"]["item"].as_str().unwrap_or_else(|| panic!("filed: {filed}")).to_owned()
    };
    let held: Vec<String> = (0..3).map(|n| file(format!("Held kit {n}"))).collect();
    let mut lapsed: Vec<String> = (0..5).map(|n| file(format!("Lapsed kit {n}"))).collect();
    let mut hive = connect_thread(&hub, &talk, t0);
    let worker = ThreadId::parse(&hive.created("thread.create", json!({ "project": launch, "title": "Lapser", "role": workhorse }))).unwrap();
    let mut worker = connect_thread(&hub, &worker, t0);
    for item in &lapsed {
        worker.done("item.claim", json!({ "item": item, "lease": 5 * MINUTE }));
    }
    clock.advance(6 * MINUTE);
    // Each claim lapses, and what the hub opened to place an item is let go
    // of, so that every one is the check-in's.
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let recovery = read(&mut hive, "project.check_in_state", json!({ "section": "needs_recovery" })).unwrap();
        let ready = read(&mut hive, "project.check_in_state", json!({ "section": "ready" })).unwrap();
        if recovery["needs_recovery_count"] == 5 && ready["ready_count"] == 8 {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "never the check-in's: {recovery} {ready}");
        for item in held.iter().chain(&lapsed) {
            let row = read(&mut member, "record.rows", json!({ "collection": "items", "id": item, "view": "full" })).unwrap()["rows"][0].clone();
            if let Some(placing) = row["placing"].as_str() {
                let _ = member.cmd("thread.archive", json!({ "thread": placing }));
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let words = |what: &str, n: usize, most: usize| -> String { format!("{what} {n} {}", "x".repeat(most)).chars().take(most).collect() };
    let commitments: Vec<String> = (0..16).map(|n| words("commitment", n, 200)).collect();
    let mut asks = Vec::new();
    for n in 0..4 {
        asks.push(raised(&apply(&hub, &format!("ask-{n}"), Actor::Thread { thread: talk.clone() }, ask_about(&talk, None, &format!("May we print kit {n}?"))).await));
    }
    let holds: Vec<Value> = held.iter().enumerate().map(|(n, item)| json!({ "item": item, "reason": words("reason", n, 240), "recheck_condition": words("recheck", n, 240) })).collect();
    let pending: Vec<Value> = asks.iter().enumerate().map(|(n, ask)| json!({ "ask": ask, "note": words("note", n, 160) })).collect();
    let marks: Vec<Value> = (0..8).map(|n| json!({ "key": format!("queue-{n}"), "status": "investigating", "note": words("mark", n, 120) })).collect();
    hive.done("project.set_check_in_ledger", json!({ "commitments": commitments, "upsert_holds": holds, "pending_asks": pending, "efficiency_marks": marks }));

    // The whole state: held to the page, it leaves off the items to recover
    // and most of the ledger, and says where each is read.
    let size = |answer: &Value| serde_json::to_vec(answer).unwrap().len();
    let keys = |answer: &Value| -> Vec<String> {
        let mut keys: Vec<String> = answer.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let state = read(&mut hive, "project.check_in_state", json!({})).unwrap();
    assert!(size(&state) <= PAGE, "{} B", size(&state));
    assert_eq!(state["more"]["digest.needs_recovery"], 5, "{state}");
    assert!(state["digest"]["needs_recovery"].as_array().is_none_or(Vec::is_empty) && state["digest"]["needs_recovery_count"] == 5, "{state}");
    assert!(state["more"]["ledger.commitments"].as_u64() > Some(0), "{state}");
    let note = state["note"].as_str().unwrap();
    assert!(note.contains("never write them back whole; call with section: \"ledger\" for the full ledger"), "{note}");
    assert!(note.ends_with("; use section (ledger|needs_recovery|stalled|ready|roles) for full lists"), "{note}");

    // The ledger alone: every row, no word cut. The paging arguments mean
    // nothing to it, not even a role there is none of.
    let ledger = read(&mut hive, "project.check_in_state", json!({ "section": "ledger", "role": "nobody", "actionable_only": true, "ready_limit": 5, "ready_offset": 9 })).unwrap();
    assert_eq!(keys(&ledger), ["ledger", "project"], "{ledger}");
    assert!(size(&ledger) > PAGE, "past the page: {} B", size(&ledger));
    assert_eq!((&ledger["project"], &ledger["ledger"]["commitments"]), (&json!(launch), &json!(commitments)));
    for (list, of, key, sent) in [("holds", "item", "reason", &holds), ("holds", "item", "recheck_condition", &holds), ("pending_asks", "ask", "note", &pending), ("efficiency_marks", "key", "note", &marks)] {
        let told: Vec<(&Value, &Value)> = ledger["ledger"][list].as_array().unwrap().iter().map(|row| (&row[of], &row[key])).collect();
        assert_eq!(told, sent.iter().map(|row| (&row[of], &row[key])).collect::<Vec<_>>(), "{list}");
    }
    assert_eq!(read(&mut member, "project.check_in_state", json!({ "project": launch, "section": "ledger" })).unwrap(), ledger, "the member is told the same");

    let recovery = read(&mut hive, "project.check_in_state", json!({ "section": "needs_recovery" })).unwrap();
    assert_eq!(keys(&recovery), ["needs_recovery", "needs_recovery_count", "project"], "{recovery}");
    let mut named: Vec<String> = recovery["needs_recovery"].as_array().unwrap().iter().map(|row| row["item"].as_str().unwrap().to_owned()).collect();
    named.sort();
    lapsed.sort();
    assert_eq!((&named, &recovery["needs_recovery_count"]), (&lapsed, &json!(5)), "{recovery}");

    let stalled = read(&mut hive, "project.check_in_state", json!({ "section": "stalled" })).unwrap();
    assert_eq!(keys(&stalled), ["failed_count", "nudge_after_ms", "project", "stalled", "stalled_count", "stuck", "stuck_count"], "{stalled}");
    let roles = read(&mut hive, "project.check_in_state", json!({ "section": "roles" })).unwrap();
    assert_eq!(keys(&roles), ["free_slots", "lanes", "project", "roles"], "{roles}");
    let room = roles["roles"].as_array().unwrap().iter().find(|role| role["role"] == json!(workhorse)).unwrap_or_else(|| panic!("the workhorse's room: {roles}"));
    assert_eq!((&room["ready"], &room["actionable"]), (&json!(8), &json!(5)), "three are held: {roles}");

    // The ready items alone, paged as asked: 24 unless told.
    let mut ready_of = |mut asked: Value| {
        asked["section"] = json!("ready");
        read(&mut hive, "project.check_in_state", asked)
    };
    let ready = ready_of(json!({})).unwrap();
    assert_eq!(
        keys(&ready),
        ["project", "ready", "ready_actionable_count", "ready_conflicted_count", "ready_count", "ready_has_more", "ready_held_count", "ready_limit", "ready_noted_count", "ready_offset", "ready_total_matching"],
        "{ready}"
    );
    let page = |answer: &Value| ["ready_total_matching", "ready_offset", "ready_limit"].map(|key| answer[key].as_u64().unwrap());
    assert_eq!((ready["ready"].as_array().unwrap().len(), page(&ready), &ready["ready_has_more"]), (8, [8, 0, 24], &json!(false)), "{ready}");
    assert_eq!((&ready["ready_actionable_count"], &ready["ready_held_count"]), (&json!(5), &json!(3)), "{ready}");
    let ready = ready_of(json!({ "role": "workhorse", "actionable_only": true, "ready_limit": 2, "ready_offset": 1 })).unwrap();
    assert_eq!((ready["ready"].as_array().unwrap().len(), page(&ready), &ready["ready_has_more"]), (2, [5, 1, 2], &json!(true)), "{ready}");
    assert_eq!(ready["ready_count"], 8, "every other count is of them all: {ready}");
    let unknown = ready_of(json!({ "role": "nobody" })).expect_err("a role the project does not have");
    assert!(unknown.to_string().contains("no role `nobody` in this project; its roles: "), "{unknown}");

    // The whole state paged by role, held to the page beside so full a
    // ledger: each answer says how many ready items it still names, and
    // paging on by its own fields names every one once.
    let mut all: Vec<String> = held.iter().chain(&lapsed).cloned().collect();
    for n in 0..24 {
        let title = format!("Kit {n:02}: bound the read that spills to disk, and say in its answer how to page on from there");
        let filed = member.done("item.file", json!({ "project": launch, "title": title, "holder": { "kind": "agent", "role": workhorse }, "auto_dispatch": false }));
        all.push(filed["output"]["item"].as_str().unwrap_or_else(|| panic!("filed: {filed}")).to_owned());
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let ready = read(&mut hive, "project.check_in_state", json!({ "section": "ready" })).unwrap();
        if ready["ready_count"] == all.len() {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "never the check-in's: {ready}");
        for item in &all {
            let row = read(&mut member, "record.rows", json!({ "collection": "items", "id": item, "view": "full" })).unwrap()["rows"][0].clone();
            if let Some(placing) = row["placing"].as_str() {
                let _ = member.cmd("thread.archive", json!({ "thread": placing }));
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (mut offset, mut seen, mut cut) = (0, Vec::new(), 0);
    loop {
        let state = read(&mut hive, "project.check_in_state", json!({ "role": "workhorse", "ready_limit": 24, "ready_offset": offset })).unwrap();
        assert!(size(&state) <= PAGE, "{} B", size(&state));
        let markdown = state["digest_markdown"].as_str().unwrap_or_default();
        let line = markdown.lines().find(|line| line.trim_start().starts_with(pill_record::READY_LINE)).unwrap_or_default();
        let listed = state["digest"]["ready"].to_string();
        let named: Vec<&String> = all.iter().filter(|id| line.contains(&format!("`{id}` (")) || listed.contains(id.as_str())).collect();
        assert!(!named.is_empty(), "a page always moves on: {state}");
        assert_eq!((&state["ready_total_matching"], &state["ready_offset"]), (&json!(all.len()), &json!(offset)), "{state}");
        seen.extend(named.iter().map(|id| (*id).clone()));
        if state["ready_has_more"] == false {
            break;
        }
        assert_eq!(state["ready_limit"], named.len(), "{state}");
        cut += usize::from(named.len() < 24);
        offset += named.len();
    }
    assert!(cut > 0, "a page was cut");
    seen.sort();
    all.sort();
    assert_eq!(seen, all, "each once, none skipped");

    // A word that names no section is refused; so is a sealed project's.
    let unknown = read(&mut hive, "project.check_in_state", json!({ "section": "scorecards" })).expect_err("no such section");
    assert!(unknown.to_string().contains("section") && unknown.to_string().contains("needs_recovery"), "{unknown}");
    for section in ["ledger", "needs_recovery", "stalled", "ready", "roles"] {
        let unseen = read(&mut hive, "project.check_in_state", json!({ "project": sealed_project, "section": section })).expect_err("a sealed project's section was read");
        assert!(unseen.to_string().contains("there is no such thing this caller may see"), "{section}: {unseen}");
    }
}

fn result_of(frame: &HubFrame) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }
}

/// Calls a tool as a thread; the answer must be no refusal.
async fn tool(node: &mut StandIn, call: &str, thread: &ThreadId, name: &str, arguments: Value) -> Value {
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: name.into(), arguments, at: now_ms() })).await;
    let result = node.until("the tool's result", result_of).await;
    assert_eq!(result.error, None, "{name}: {result:?}");
    serde_json::from_str(&result.content).expect("a tool answers JSON")
}

/// Calls a tool as a thread; the answer must be a refusal: its words.
async fn tool_refused(node: &mut StandIn, call: &str, thread: &ThreadId, name: &str, arguments: Value) -> String {
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: name.into(), arguments, at: now_ms() })).await;
    let result = node.until("the tool's result", result_of).await;
    result.error.unwrap_or_else(|| panic!("{name} was not refused: {}", result.content))
}

/// The project's check-in ledger as the record keeps it.
async fn ledger_of(hub: &Hub, project: &ProjectId) -> CheckInLedger {
    let id = project.clone();
    hub.record.read(move |store| Ok(store.find::<Project>(id.as_str())?.expect("the project").check_in_ledger)).await.unwrap()
}

/// The project's check-in policy as the record keeps it.
async fn policy_of(hub: &Hub, project: &ProjectId) -> CheckInPolicy {
    let id = project.clone();
    hub.record.read(move |store| Ok(store.find::<Project>(id.as_str())?.expect("the project").check_in_policy)).await.unwrap()
}

/// The next turn the hub hands the node, for a project check-in.
async fn check_in_turn(hub: &Hub, node: &mut StandIn) -> StartTurn {
    loop {
        let turn: StartTurn = node
            .until("a turn", |frame| match frame {
                HubFrame::StartTurn(turn) => Some(turn.clone()),
                _ => None,
            })
            .await;
        let id = turn.thread.clone();
        let row = hub.record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.expect("the thread"))).await.unwrap();
        if row.origin.is_hidden_hub() && matches!(row.origin.hub_scope(), None | Some(ReactionScope::Project { .. })) {
            return turn;
        }
    }
}

/// The project's scorecards once there are `n`.
async fn scorecards(hub: &Hub, project: &ProjectId, n: usize) -> Vec<CheckInScorecard> {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let id = project.clone();
        let cards = hub.record.read(move |store| Ok(store.find::<Project>(id.as_str())?.expect("the project").check_in_scorecards)).await.unwrap();
        if cards.len() >= n {
            return cards;
        }
        assert!(std::time::Instant::now() < deadline, "{} scorecards, waiting for {n}", cards.len());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The runner end to end: a project's check-in turn is counted from its
/// handover (the sandbox queue in its opening context), each call it makes
/// through the hub's tools counted (reads apart), and as it ends its
/// scorecard is kept with those counts and how it ended: completed, and a
/// later one failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_in_turn_is_scored_with_the_calls_it_made_as_it_ends() {
    let scratch = Scratch::new("check-in-scored-e2e");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    member.harness("a-harness");
    let (project, _) = member.project_with("Spring launch", json!({ "harness": "a-harness" }));
    let project_id = ProjectId::parse(&project).unwrap();
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    // Open work for the schedule's check-in to look at.
    member.done("board.task_create", json!({ "project": project, "channel": "ops/queue", "text": "Post the weekly note" }));

    clock.advance(11 * MINUTE);
    let turn = check_in_turn(&hub, &mut node).await;
    let check_in = turn.thread.clone();
    let context = turn.message.context.clone().unwrap_or_default();
    assert!(context.contains("Sandbox queue: total "), "the check-in hears the sandbox queue: {context}");
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&check_in, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &check_in, 1)).await;
    let state = tool(&mut node, "c1", &check_in, "project_check_in_state", json!({})).await;
    assert!(state["digest_markdown"].as_str().is_some_and(|d| d.starts_with(pill_record::DIGEST_HEAD)), "{state}");
    tool(&mut node, "c2", &check_in, "project_check_in_state", json!({})).await;
    tool(&mut node, "c3", &check_in, "project_set_check_in_ledger", json!({ "commitments": ["Post the weekly note today"] })).await;
    // Through a tool call too: a key the ledger does not know, and a call
    // naming no field, are refused and change nothing; a tracked ask named
    // right, with an idempotency key (taken out before the ledger reads its
    // arguments), is kept. Refused calls are counted all the same.
    let before = ledger_of(&hub, &project_id).await;
    assert_eq!(before.commitments, ["Post the weekly note today"]);
    let talk = member.created("thread.create", json!({ "project": project, "title": "Hive" }));
    let ask = raised(&apply(&hub, "ours", Actor::Thread { thread: ThreadId::parse(&talk).unwrap() }, ask_about(&ThreadId::parse(&talk).unwrap(), None, "May we post?")).await);
    let unknown = tool_refused(&mut node, "c4", &check_in, "project_set_check_in_ledger", json!({ "awaited_asks": [{ "ask": ask }] })).await;
    assert!(unknown.contains("awaited_asks") && unknown.contains("pending_asks"), "{unknown}");
    let nothing = tool_refused(&mut node, "c5", &check_in, "project_set_check_in_ledger", json!({})).await;
    assert!(nothing.contains("name at least one ledger field") && nothing.contains("efficiency_marks"), "{nothing}");
    assert_eq!(ledger_of(&hub, &project_id).await, before, "left as it was");
    tool(&mut node, "c6", &check_in, "project_set_check_in_ledger", json!({ "pending_asks": [{ "ask": ask, "note": "the post waits on it" }], "idempotency_key": "track-post" })).await;
    let after = ledger_of(&hub, &project_id).await;
    assert_eq!((after.pending_asks.len(), after.pending_asks[0].ask.as_str()), (1, ask.as_str()), "{after:?}");
    assert_eq!(after.commitments, before.commitments, "kept");
    // The policy's tool the same: an unknown key, beside a known one too,
    // and a call naming no field change nothing.
    let policy = policy_of(&hub, &project_id).await;
    let unknown = tool_refused(&mut node, "c7", &check_in, "project_set_check_in_policy", json!({ "nudge_idle_mins": 30, "reclaim_mins": 60 })).await;
    assert!(unknown.contains("reclaim_mins") && unknown.contains("reclaim_idle_mins"), "{unknown}");
    let nothing = tool_refused(&mut node, "c8", &check_in, "project_set_check_in_policy", json!({})).await;
    assert!(nothing.contains("name at least one field of the policy to set") && nothing.contains("empty_micro_backoff_mins"), "{nothing}");
    assert_eq!(policy_of(&hub, &project_id).await, policy, "left as it was");
    tool(&mut node, "c9", &check_in, "project_set_check_in_policy", json!({ "nudge_idle_mins": 30, "idempotency_key": "nudge-sooner" })).await;
    assert_eq!(policy_of(&hub, &project_id).await, CheckInPolicy { nudge_idle_mins: Some(30), ..policy });
    node.send(&NodeFrame::Entry(mark_piece(&check_in, 2, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &check_in, 2)).await;

    let cards = scorecards(&hub, &project_id, 1).await;
    let card = &cards[0];
    assert_eq!((&card.thread, card.tool_calls, card.read_calls, card.outcome.as_str()), (&check_in, 9, 2, "completed"), "{card:?}");
    assert_eq!((card.free_slots_before, card.free_slots_after), (0, 0), "{card:?}");

    // The next check-in fails: scored as failed, with no calls.
    clock.advance(11 * MINUTE);
    let turn = check_in_turn(&hub, &mut node).await;
    let next = turn.thread.clone();
    assert_ne!(next, check_in, "a fresh check-in");
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&next, 1, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&next, 2, ended(TurnOutcome::Failed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &next, 2)).await;
    let cards = scorecards(&hub, &project_id, 2).await;
    let card = cards.last().unwrap();
    assert_eq!((&card.thread, card.tool_calls, card.read_calls, card.outcome.as_str()), (&next, 0, 0, "failed"), "{card:?}");
}

/// A role with a limit, through the runner: its free slots as the check-in
/// began and as it was scored are both said, and differ by the worker the
/// check-in placed, its one dispatch (made before the revision its turn
/// ended at, so counted).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_in_that_places_a_worker_is_scored_with_the_slot_it_took() {
    let scratch = Scratch::new("check-in-scored-slots");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    member.harness("a-harness");
    let (project, _) = member.project_with("Spring launch", json!({ "harness": "a-harness" }));
    let project_id = ProjectId::parse(&project).unwrap();
    let of = project_id.clone();
    let workhorse = hub
        .record
        .read(move |store| Ok(store.all::<Role>()?.into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && r.scope == Scope::Project { project: of.clone() }).expect("its workhorse").id))
        .await
        .unwrap();
    member.done("role.update", json!({ "role": workhorse, "harness": "a-harness", "at_once": 3 }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    // Open work for the schedule's check-in to look at.
    member.done("board.task_create", json!({ "project": project, "channel": "ops/queue", "text": "Post the weekly note" }));

    clock.advance(11 * MINUTE);
    let turn = check_in_turn(&hub, &mut node).await;
    let check_in = turn.thread.clone();
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&check_in, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &check_in, 1)).await;
    // Filed by the check-in itself, held back from the hub: no placement
    // until it starts the worker.
    let filed = tool(&mut node, "c1", &check_in, "item_file", json!({ "project": project, "title": "Print the kit", "closes_on": { "kind": "manual" }, "holder": { "kind": "agent", "role": workhorse }, "auto_dispatch": false })).await;
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("filed: {filed}")).to_owned();
    tool(&mut node, "c2", &check_in, "thread_create", json!({ "project": project, "role": workhorse, "title": "Printer", "claim_item": item, "first_message": "Print the kit." })).await;
    // Its worker takes a slot as its first turn is wanted.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let (of, now) = (project_id.clone(), clock.now());
        if hub.record.read(move |store| store.check_in_free_slots(&of, now)).await.unwrap() == 2 {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the worker never took its slot");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    node.send(&NodeFrame::Entry(mark_piece(&check_in, 2, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &check_in, 2)).await;

    let cards = scorecards(&hub, &project_id, 1).await;
    let card = &cards[0];
    assert_eq!((&card.thread, card.outcome.as_str()), (&check_in, "completed"), "{card:?}");
    assert_eq!((card.free_slots_before, card.free_slots_after, card.dispatches), (3, 2, 1), "{card:?}");
}

/// The member makes a connection for `reach`, and the hub finds it broken.
async fn broken_connection(hub: &Hub, owner: &MemberId, id: &str, name: &str, reach: Reach) -> ConnectionId {
    let make = ConnectionMake {
        id: None,
        name: name.into(),
        reader: "blob:reader-1".into(),
        reader_text: None,
        runs_on: RunsOn::Kind { kind: "any".into() },
        declares: Declares { reads: vec![Readable { what: "inbox".into(), options: Vec::new() }], ..Declares::default() },
        credential: None,
        kind: None,
        backend: ConnectionBackend::Reader,
        summary: None,
        use_when: None,
        reach: Some(reach),
    };
    let made = apply(hub, id, Actor::Member { member: owner.clone() }, Command::ConnectionMake(make)).await;
    let connection: ConnectionId = match &made.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("making it gave {other:?}"),
    };
    let of = connection.clone();
    let version = hub.record.read(move |store| Ok(store.find::<Connection>(of.as_str())?.unwrap().reader.versions.last().map_or(0, |v| v.number))).await.unwrap();
    let checked = ConnectionChecked { connection: connection.clone(), version, state: ConnectionState::Broken, reason: Some(format!("{name} crashed")) };
    apply(hub, &format!("{id}-checked"), Actor::Hub, Command::HubConnectionChecked(checked)).await;
    connection
}

/// Another open project's Hive may read a project's check-in state, but
/// of its connections needing attention only those that reach it too, as
/// a read of connections tells them: never one the read project alone
/// reaches. The member, reached by them all, is told of both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_projects_hive_is_never_told_of_a_connection_only_the_read_project_reaches() {
    let scratch = Scratch::new("check-in-connections-reach");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let other = member.created("project.create", json!({ "name": "Autumn launch" }));
    let theirs = member.created("thread.create", json!({ "project": other, "title": "Hive" }));
    let mut their_hive = connect_thread(&hub, &ThreadId::parse(&theirs).unwrap(), t0);
    let launch_only = Reach { projects: ProjectReach::Only { projects: vec![ProjectId::parse(&launch).unwrap()] }, ..Reach::nowhere() };
    let own = broken_connection(&hub, &owner, "own", "Launch mail", launch_only).await;
    let shared = broken_connection(&hub, &owner, "shared", "Shared contacts", Reach::everywhere()).await;

    // The member reads both on the launch's state.
    let state = read(&mut member, "project.check_in_state", json!({ "project": launch })).unwrap();
    let said = state.to_string();
    assert!(said.contains(own.as_str()) && said.contains(shared.as_str()), "{said}");

    // The other project's Hive reads the launch's state: the shared one
    // alone, the launch's own never, in its JSON and its words alike.
    let state = read(&mut their_hive, "project.check_in_state", json!({ "project": launch })).expect("an open project's state is read");
    assert_eq!(state["project"], launch.as_str(), "{state}");
    let connections: Vec<&str> = state["digest"]["connections"].as_array().map(|c| c.iter().filter_map(|c| c["id"].as_str()).collect()).unwrap_or_default();
    assert_eq!(connections, [shared.as_str()], "{state}");
    let said = state.to_string();
    assert!(!said.contains(own.as_str()) && !said.contains("Launch mail"), "{said}");
}

/// CB-4 Step 4b (Review 2 P2-C): the project's compact `rules` page is
/// inlined in the check-in state only for a caller `wiki_read` gives it to
/// (`wiki::scope_to_read`): the member and the project's own Hive read it
/// whole, in JSON and words; another project's Hive and a thread outside
/// every project read the same state without it, in either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rules_page_is_inlined_only_for_a_caller_that_may_read_the_projects_wiki() {
    let scratch = Scratch::new("check-in-rules-sight");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let other = member.created("project.create", json!({ "name": "Autumn launch" }));
    let ours = member.created("thread.create", json!({ "project": launch, "title": "Hive" }));
    let theirs = member.created("thread.create", json!({ "project": other, "title": "Hive" }));
    let home = member.created("thread.create", json!({ "project": other, "title": "Errands" }));
    member.done("thread.move", json!({ "thread": home, "project": null }));
    const LABEL: &str = "Rules (wiki `rules`";

    let told = |state: &Value| (state["digest"].get("rules_page").cloned(), state["digest_markdown"].as_str().unwrap_or_else(|| panic!("{state}")).to_owned());
    // The member and the project's own Hive: the page whole, both ways.
    for (who, client) in [("the member", &mut member), ("its own Hive", &mut connect_thread(&hub, &ThreadId::parse(&ours).unwrap(), t0))] {
        let state = read(client, "project.check_in_state", json!({ "project": launch })).unwrap_or_else(|why| panic!("{who}: {why}"));
        let (page, words) = told(&state);
        let page = page.unwrap_or_else(|| panic!("{who} is told the rules page: {state}"));
        assert!(page["body"].as_str().is_some_and(|body| !body.is_empty()), "{who}: {page}");
        assert!(words.contains(LABEL), "{who}: {words}");
    }
    // Another project's Hive and a thread outside every project read the
    // launch's state, never its rules.
    for (who, thread) in [("another project's Hive", &theirs), ("a Home thread", &home)] {
        let mut client = connect_thread(&hub, &ThreadId::parse(thread).unwrap(), t0);
        let state = read(&mut client, "project.check_in_state", json!({ "project": launch })).unwrap_or_else(|why| panic!("{who} reads the launch's state: {why}"));
        assert_eq!(state["project"], launch.as_str(), "{who}: {state}");
        let (page, words) = told(&state);
        assert_eq!(page, None, "{who}: {state}");
        assert!(!words.contains(LABEL), "{who}: {words}");
    }
}

/// Hive cache churn (wave A): a project's worker may read its own
/// project's check-in state for a read-only diagnosis (deferred in its
/// tools, found with `tool_find`), held to its own sight: a sealed
/// project's is no project at all to it. The ledger and policy stay the
/// Hive's: a worker is refused both, before the record and by it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_reads_its_projects_check_in_state_but_never_writes_its_ledger() {
    let scratch = Scratch::new("check-in-worker-read");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let sealed_project = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": sealed_project, "compartment": sealed }));
    let talk = ThreadId::parse(&member.created("thread.create", json!({ "project": launch, "title": "Hive" }))).unwrap();
    let workhorse = {
        let launch = ProjectId::parse(&launch).unwrap();
        hub.record
            .read(move |store| Ok(store.all::<Role>()?.into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && r.scope == Scope::Project { project: launch.clone() }).unwrap().id))
            .await
            .unwrap()
    };
    let mut hive = connect_thread(&hub, &talk, t0);
    let worker_id = ThreadId::parse(&hive.created("thread.create", json!({ "project": launch, "title": "Diagnose the check-ins", "role": workhorse }))).unwrap();
    let mut worker = connect_thread(&hub, &worker_id, t0);

    // Its own project's state, named or not: the digest as the Hive reads it.
    let state = read(&mut worker, "project.check_in_state", json!({})).expect("a worker reads its own project's state");
    assert_eq!(state["project"], launch.as_str(), "{state}");
    assert!(state["digest_markdown"].as_str().is_some_and(|d| d.starts_with(pill_record::DIGEST_HEAD)), "{state}");
    assert!(read(&mut worker, "project.check_in_state", json!({ "project": launch })).is_ok());
    // A sealed project's: no such thing to it.
    let unseen = read(&mut worker, "project.check_in_state", json!({ "project": sealed_project })).expect_err("a sealed project's state was read");
    assert!(unseen.to_string().contains("there is no such thing this caller may see"), "{unseen}");

    // The ledger and the policy stay the Hive's.
    for (name, args) in [("project.set_check_in_ledger", json!({ "commitments": ["Ship it"] })), ("project.set_check_in_policy", json!({ "micro_check_ins": false }))] {
        assert!(worker.cmd(name, args.clone()).is_err(), "{name}: a worker is not offered it");
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        let by_record = hub.record.apply(Envelope::new(format!("worker-{name}"), Actor::Thread { thread: worker_id.clone() }, command)).await;
        assert!(matches!(by_record, Err(Rejected::NotAllowed { .. })), "{name}: {by_record:?}");
    }
    let kept = {
        let launch = ProjectId::parse(&launch).unwrap();
        hub.record.read(move |store| Ok(store.find::<Project>(launch.as_str())?.unwrap().check_in_ledger.commitments)).await.unwrap()
    };
    assert!(kept.is_empty(), "nothing refused was kept: {kept:?}");
}

/// The Hive's two check-in writes say in their schemas that no other key is
/// taken, within what each may cost to send.
#[test]
fn the_ledger_and_policy_tools_refuse_unknown_keys_within_their_budget() {
    let all: Vec<_> = pill_hub::tools::offered(None).into_iter().map(|(tool, _)| tool).collect();
    for (name, most) in [("project_set_check_in_ledger", 2_048), ("project_set_check_in_policy", 2_624)] {
        let tool = all.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("no tool {name}"));
        assert_eq!(tool.input["additionalProperties"], false, "{name}: {}", tool.input);
        let sent = serde_json::to_vec(&json!({ "name": tool.name, "description": tool.description, "input": tool.input })).unwrap().len();
        eprintln!("CHECK-IN-WRITE {name}: {sent} B");
        assert!(sent <= most, "{name}: {sent} B over {most}");
    }
}

/// The sandbox queue a check-in reads and is told names only the providers
/// its project's work reaches, each side of a sealed wall; the member reads
/// every one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_in_is_told_only_of_the_sandbox_providers_its_work_reaches() {
    let scratch = Scratch::new("check-in-reach");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let shop = member.created("project.create", json!({ "name": "Shop" }));
    let vault = member.created("project.create", json!({ "name": "Client A" }));
    let wall = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": wall }));
    let only = |project: &str| json!({ "projects": { "kind": "only", "projects": [project] }, "threads": { "kind": "none" } });
    let everywhere = json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } });
    let mut ids = Vec::new();
    for (name, reach) in [("Harbor", everywhere), ("Crypt", only(&vault))] {
        let plugin = scratch.dir.join(format!("plugin-{name}"));
        std::fs::write(&plugin, "#!/bin/sh\necho '{\"api\":1,\"name\":\"Mock\",\"fields\":{}}'\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&plugin, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
        member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin.display().to_string(), "name": name, "fields": {}, "use_for_heavy_jobs": true }));
        let ws = hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap();
        let id = ws.sandbox_providers.into_iter().find(|p| p.name == name).unwrap().id;
        member.done("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": id }, "reach": reach, "force": true }));
        // Room enough on the open side to show in any total of the two.
        member.done("sandbox_provider.update", json!({ "provider": id, "max_jobs": if name == "Harbor" { 64 } else { 20 } }));
        ids.push(id.to_string());
    }
    let (harbor, crypt) = (("Harbor", ids[0].as_str()), ("Crypt", ids[1].as_str()));
    let says = |said: &str, (name, id): (&str, &str)| (said.contains(name), said.contains(id));
    for (project, reached, hidden, most) in [(&shop, harbor, crypt, 64), (&vault, crypt, harbor, 20)] {
        let thread = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Hive" }))).unwrap();
        let mut hive = connect_thread(&hub, &thread, t0);
        let state = read(&mut hive, "project.check_in_state", json!({})).unwrap();
        let queue = state["sandbox_queue"].to_string();
        assert_eq!((says(&queue, reached), says(&queue, hidden)), ((true, true), (false, false)), "{queue}");
        assert_eq!(state["sandbox_queue"]["max"], most, "never the hidden one's room too: {queue}");
        // `places.list` says its jobs of the same one alone.
        let jobs = read(&mut hive, "places.list", json!({})).unwrap()["sandbox_jobs"].clone();
        let listed: Vec<&str> = jobs["providers"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
        assert_eq!(listed, [reached.1], "{jobs}");
        assert_eq!([&jobs["max"], &jobs["hub_max"], &jobs["providers_max"]], [&json!(most); 3], "{jobs}");
        let whole = state.to_string();
        assert_eq!(says(&whole, hidden), (false, false), "{whole}");
        assert!(state["digest_markdown"].as_str().unwrap().contains(reached.0), "{state}");
        // As its check-in's turn is told it.
        let line = hub.tools.sandbox_queue_line(&project.parse().unwrap(), &thread).await.expect("the queue");
        assert!(line.contains(reached.0) && !line.contains(hidden.0), "{line}");
        // The member's own read of the same project: every one.
        let queue = read(&mut member, "project.check_in_state", json!({ "project": project })).unwrap()["sandbox_queue"].to_string();
        assert!(queue.contains("Harbor") && queue.contains("Crypt"), "{queue}");
    }
    let jobs = read(&mut member, "places.list", json!({})).unwrap()["sandbox_jobs"].clone();
    assert_eq!((jobs["providers"].as_array().unwrap().len(), &jobs["max"]), (2, &json!(84)), "the member's: every one: {jobs}");
    // A thread the record does not have is told nothing.
    let stranger = ThreadId::parse("thr_01JD0000000000000000000099").unwrap();
    assert_eq!(hub.tools.sandbox_queue_line(&shop.parse().unwrap(), &stranger).await, None);
}
