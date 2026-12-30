//! The hub's skills, through a live hub and stand-in nodes
//! (`architecture/centralized-skills-and-mcp`, Slice 2): a turn is given
//! the skills its thread and node pass, in slug order, only on a node that
//! takes them; the node it went to reads their files a piece at a time,
//! and nothing else (no other node, no hash of a skill not given, no file
//! of a skill switched off since); a node's own skill folders are listed
//! through the hub, each said with whether the hub keeps its slug.
//!
//! Run with `cargo test -p pill-hub --test plugins hub_skills::`.

use crate::common;

use common::mcp::*;
use common::*;
use pill_hub::hub_skills::NOT_GIVEN;
use pill_hub::pictures::base64_encode;
use pill_proto::wire::{HubFrame, NodeFrame, HUB_SKILLS_FEATURE};
use pill_proto::{LocalSkillDetected, LocalSkillsDetected, SKILL_BLOB_PIECE_MOST};
use serde_json::{json, Value};

const SKILL_MD: &str = "---\nname: notes\ndescription: Writes tidy notes.\n---\n# Notes\n";

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, String> {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    if answer["ok"] == true {
        Ok(answer["result"].clone())
    } else {
        Err(answer["error"].as_str().map(str::to_owned).unwrap_or_else(|| answer.to_string()))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_is_given_its_skills_and_only_its_node_reads_their_files() {
    let scratch = Scratch::new("hub-skills");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESS", "a-harness")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (a_id, a_key) = hub.pair("machine a");
    let (b_id, b_key) = hub.pair("machine b");
    let (old_id, old_key) = hub.pair("an older machine");
    let docs = client.created("project.create", json!({ "name": "Docs" }));
    let other = client.created("project.create", json!({ "name": "Other" }));

    // Bigger than a piece, so it is read in two.
    let big: Vec<u8> = (0..(SKILL_BLOB_PIECE_MOST as usize + 4096)).map(|n| (n % 253) as u8).collect();
    let script = b"#!/bin/sh\necho tidy\n";
    let notes = client.created("skill.create", json!({
        "slug": "notes", "name": "Notes",
        "files": [
            { "path": "SKILL.md", "utf8": SKILL_MD },
            { "path": "scripts/tidy.sh", "base64": base64_encode(script), "executable": true },
            { "path": "references/data.bin", "base64": base64_encode(&big) },
        ],
    }));
    client.created("skill.create", json!({
        "slug": "docs-only", "name": "Docs only",
        "access": { "audience": { "kind": "scoped", "projects": [docs] } },
        "files": [{ "path": "SKILL.md", "utf8": "# Docs\n" }],
    }));
    client.created("skill.create", json!({
        "slug": "other-only", "name": "Other only",
        "access": { "audience": { "kind": "scoped", "projects": [other] } },
        "files": [{ "path": "SKILL.md", "utf8": "# Other\n" }],
    }));
    client.created("skill.create", json!({
        "slug": "b-only", "name": "On b only",
        "access": { "runtime": { "kind": "scoped", "nodes": { "kind": "specific", "nodes": [b_id] } } },
        "files": [{ "path": "SKILL.md", "utf8": "# B\n" }],
    }));
    let secret_md = "# Not given here\n";
    client.created("skill.create", json!({
        "slug": "vms-only", "name": "VMs only",
        "access": { "runtime": { "kind": "scoped", "vms": true } },
        "files": [{ "path": "SKILL.md", "utf8": secret_md }],
    }));

    // A Docs thread's turn on machine a: what passes, in slug order.
    let thread = client.created("thread.create", json!({ "title": "Write the docs", "project": docs, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let mut a = speaking(&hub, &a_id, &a_key, true).await;
    let turn = take_turn(&mut a).await;
    let slugs: Vec<&str> = turn.skills.iter().map(|skill| skill.slug.as_str()).collect();
    assert_eq!(slugs, ["docs-only", "notes"], "another project's, another node's and a VM's are never given");
    let given = turn.skills.iter().find(|skill| skill.slug == "notes").unwrap();
    assert_eq!(given.id.as_str(), notes);
    pill_proto::resolved_skill_check(given).expect("a whole bundle, its hash its files'");
    let data = given.files.iter().find(|file| file.path == "references/data.bin").unwrap().clone();
    let tidy = given.files.iter().find(|file| file.path == "scripts/tidy.sh").unwrap().clone();
    assert!(tidy.executable);

    // Read by the node it went to: the big file in two pieces, whole.
    let first = piece(&mut a, 1, &data.sha256, 0).await;
    assert_eq!((first.error.as_deref(), first.length, first.size), (None, SKILL_BLOB_PIECE_MOST, big.len() as u64), "{:?}", first.error);
    let rest = piece(&mut a, 2, &data.sha256, SKILL_BLOB_PIECE_MOST).await;
    let mut whole = bytes(&first);
    whole.extend(bytes(&rest));
    assert_eq!(whole, big);
    assert_eq!(bytes(&piece(&mut a, 3, &tidy.sha256, 0).await), script);
    // Or the whole skill, in one archive of exactly its files.
    let whole = given.bundle_hash.clone();
    let mut archive = Vec::new();
    loop {
        let piece = bundle_piece(&mut a, archive.len() as u32, &whole, archive.len() as u64).await;
        assert_eq!((piece.error.as_deref(), piece.bundle_hash.as_str()), (None, whole.as_str()));
        archive.extend(pill_proto::sandbox_tunnel::b64_decode(&piece.base64).unwrap());
        if archive.len() as u64 >= piece.size {
            break;
        }
    }
    let mut unpacked = Vec::new();
    for entry in tar::Archive::new(flate2::read::GzDecoder::new(archive.as_slice())).entries().unwrap() {
        let mut entry = entry.unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
        let path = String::from_utf8(entry.path_bytes().into_owned()).unwrap();
        unpacked.push(pill_proto::SkillFileEntry { path, sha256: pill_proto::sha256_hex(&bytes), size: bytes.len() as u64, executable: entry.header().mode().unwrap() & 0o111 != 0 });
    }
    assert_eq!(pill_proto::skill_bundle_hash(&unpacked), whole);
    assert_eq!(unpacked.len(), given.files.len());

    // A skill kept but never given to it, a hash no skill holds, no hash at
    // all: refused, in the same words.
    let never = pill_proto::sha256_hex(secret_md.as_bytes());
    for (n, sha) in [(4, never.clone()), (5, "0".repeat(64)), (6, "../../etc/passwd".to_owned())] {
        let refused = piece(&mut a, n, &sha, 0).await;
        assert_eq!((refused.error.as_deref(), refused.base64.as_str()), (Some(NOT_GIVEN), ""), "{sha}");
    }
    // Nor a whole skill never given to it, though the hub keeps it.
    let never = pill_proto::skill_bundle_hash(&[pill_proto::SkillFileEntry { path: "SKILL.md".into(), sha256: never, size: secret_md.len() as u64, executable: false }]);
    for (n, hash) in [(1004, never), (1005, format!("sha256:{}", "0".repeat(64))), (1006, "../../etc/passwd".to_owned())] {
        let refused = bundle_piece(&mut a, n, &hash, 0).await;
        assert_eq!((refused.error.as_deref(), refused.base64.as_str(), refused.size), (Some(NOT_GIVEN), "", 0), "{hash}");
    }

    // Another machine, which takes the hub's skills but holds no thread
    // given it: refused.
    let mut b = speaking(&hub, &b_id, &b_key, true).await;
    let refused = piece(&mut b, 7, &data.sha256, 0).await;
    assert_eq!(refused.error.as_deref(), Some(NOT_GIVEN));
    assert_eq!(bundle_piece(&mut b, 1007, &whole, 0).await.error.as_deref(), Some(NOT_GIVEN), "nor whole, kept packed for the other as it is");

    // Switched off since the turn was sent: no longer served.
    client.done("skill.update", json!({ "id": notes, "on": false }));
    assert_eq!(piece(&mut a, 8, &tidy.sha256, 0).await.error.as_deref(), Some(NOT_GIVEN));
    assert_eq!(bundle_piece(&mut a, 1008, &whole, 0).await.error.as_deref(), Some(NOT_GIVEN));
    client.done("skill.update", json!({ "id": notes, "on": true }));
    assert_eq!(piece(&mut a, 9, &tidy.sha256, 0).await.error, None, "on again: the turn's grant still holds");
    assert_eq!(bundle_piece(&mut a, 1009, &whole, 0).await.error, None);

    // The thread archived: no longer served.
    client.done("thread.archive", json!({ "thread": thread }));
    assert_eq!(piece(&mut a, 10, &tidy.sha256, 0).await.error.as_deref(), Some(NOT_GIVEN));
    assert_eq!(bundle_piece(&mut a, 1010, &whole, 0).await.error.as_deref(), Some(NOT_GIVEN));
    a.close().await;
    b.close().await;

    // A machine from before the hub's skills: its turns are given none.
    let older = client.created("thread.create", json!({ "title": "Elsewhere", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": older, "text": "Start" }));
    let mut old = speaking(&hub, &old_id, &old_key, false).await;
    let turn = take_turn(&mut old).await;
    assert!(turn.skills.is_empty(), "{:?}", turn.skills);
    let refused = piece(&mut old, 11, &tidy.sha256, 0).await;
    assert_eq!(refused.error.as_deref(), Some(NOT_GIVEN));

    // Its own skill folders: refused for a machine that does not list them.
    let error = read(&mut client, "node.detect_local_skills", json!({ "node": old_id })).unwrap_err();
    assert!(error.contains("update this machine"), "{error}");
    old.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_nodes_own_skill_folders_are_listed_through_the_hub_with_what_it_keeps() {
    let scratch = Scratch::new("hub-skills-detect");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESS", "a-harness")]);
    let mut client = hub.client();
    let (id, key) = hub.pair("the machine");
    client.created("skill.create", json!({ "slug": "notes", "name": "Notes", "files": [{ "path": "SKILL.md", "utf8": SKILL_MD }] }));
    let mut node = speaking(&hub, &id, &key, true).await;
    shown_connected(&mut client, &id);

    let mut asking = hub.client();
    let at = id.clone();
    let asked = tokio::task::spawn_blocking(move || read(&mut asking, "node.detect_local_skills", json!({ "node": at })));
    let order = node.until("the order to list its skill folders", |frame| if let HubFrame::DetectLocalSkills(order) = frame { Some(order.clone()) } else { None }).await;
    let found = |slug: &str| LocalSkillDetected { slug: slug.into(), path: format!("/home/a/.claude/skills/{slug}"), file_count: 2, total_bytes: 64, has_skill_md: true, already_on_hub: true };
    // What the node says of the hub is never taken: the hub says it.
    node.send(&NodeFrame::LocalSkillsDetected(LocalSkillsDetected { id: order.id.clone(), skills: vec![found("notes"), found("mine")], error: None })).await;
    let listed = asked.await.unwrap().unwrap();
    assert_eq!(listed["node"], json!(id));
    let skills = listed["skills"].as_array().unwrap();
    assert_eq!(skills.len(), 2, "{listed}");
    assert_eq!((skills[0]["slug"].as_str(), skills[0]["already_on_hub"].as_bool()), (Some("notes"), Some(true)));
    assert_eq!((skills[1]["slug"].as_str(), skills[1]["already_on_hub"].as_bool()), (Some("mine"), Some(false)));
    assert_eq!(skills[1]["path"], "/home/a/.claude/skills/mine");

    // What the node could not read: said as the read's error.
    let mut asking = hub.client();
    let at = id.clone();
    let asked = tokio::task::spawn_blocking(move || read(&mut asking, "node.detect_local_skills", json!({ "node": at })));
    let order = node.until("the order again", |frame| if let HubFrame::DetectLocalSkills(order) = frame { Some(order.clone()) } else { None }).await;
    node.send(&NodeFrame::LocalSkillsDetected(LocalSkillsDetected { id: order.id, skills: Vec::new(), error: Some("its home could not be read".into()) })).await;
    assert_eq!(asked.await.unwrap().unwrap_err(), "its home could not be read");
    node.close().await;
}

/// An Isolated VM's turn (Slice 2): it is given the skills its runtime
/// scope lets into VMs, and never one because its host node is named (a VM
/// is held to `vms` alone); the same node's own turns get the node's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_isolated_vms_turn_is_given_only_what_vms_may_have() {
    use pill_proto::vm::{VmDriverKind, VmReport, VmSettings};
    let scratch = Scratch::new("hub-skills-vm");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HARNESS", "a-harness")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("the machine");
    let skill = |client: &mut Client, slug: &str, runtime: Value| {
        client.created("skill.create", json!({ "slug": slug, "name": slug, "access": { "runtime": runtime }, "files": [{ "path": "SKILL.md", "utf8": format!("# {slug}\n") }] }));
    };
    skill(&mut client, "host-named", json!({ "kind": "scoped", "nodes": { "kind": "specific", "nodes": [mac_id] } }));
    skill(&mut client, "all-nodes", json!({ "kind": "scoped", "nodes": { "kind": "all" } }));
    skill(&mut client, "vms-only", json!({ "kind": "scoped", "vms": true }));
    skill(&mut client, "everywhere", json!({ "kind": "all" }));
    let mut mac = match StandIn::hello_full(&hub.address(), &mac_id, &mac_key, None, false, &["durable_steer", "microvm", HUB_SKILLS_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    mac.send(&NodeFrame::Vm(VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() })).await;
    wait("the VM in places", SOON, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        places["machines"].as_array().unwrap().iter().any(|m| m["id"] == mac_id.as_str() && m["microvm"]["available"] == true).then_some(())
    });

    let isolated = client.created("thread.create", json!({ "title": "In its VM", "harness": "a-harness", "target": format!("vm:{mac_id}") }));
    client.done("thread.send", json!({ "thread": isolated, "text": "Go" }));
    let turn = take_turn(&mut mac).await;
    assert!(turn.isolated.is_some(), "the turn runs in the machine's VM");
    let slugs: Vec<&str> = turn.skills.iter().map(|skill| skill.slug.as_str()).collect();
    assert_eq!(slugs, ["everywhere", "vms-only"], "never by its host node's say");

    let on_host = client.created("thread.create", json!({ "title": "On the machine", "harness": "a-harness", "target": format!("node:{mac_id}") }));
    client.done("thread.send", json!({ "thread": on_host, "text": "Go" }));
    let turn = take_turn(&mut mac).await;
    assert!(turn.isolated.is_none());
    let slugs: Vec<&str> = turn.skills.iter().map(|skill| skill.slug.as_str()).collect();
    assert_eq!(slugs, ["all-nodes", "everywhere", "host-named"], "the machine's own turns get the node's, never a VM's alone");
    mac.close().await;
}
