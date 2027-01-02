//! SEC-3A H-1: a machine's own files, what is found on it, a harness's own
//! sign-in there and a metered integration session's live view are the
//! workspace's owner's alone, through the hub's real rows (`RecordRows`) as
//! the feed asks them, and by every read that reaches the same
//! (`files.read_from_node`, `git.detect`, a stream ticket...). A member who is
//! no owner, and an owner whose access was revoked, are refused before any
//! machine is asked. What the hub keeps with a thread stays its members'.
//!
//! Run with `cargo test -p pill-hub --test nodes machine_owner_gate::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::clients::{HARNESS_SIGN_IN_OWNER_ONLY, SESSION_FRAMES_OWNER_ONLY};
use pill_hub::registry::MACHINES_OWNER_ONLY;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::client::Wanted;
use pill_proto::{Actor, Envelope, Rejected};
use pill_proto::{IdGen, Member, MemberId, MemberRole, NodeId, Revision, ThreadId};
use serde_json::{json, Value};

const STUDIO: &str = "nod_01JD0000000000000000000001";

/// A hub with a machine paired and away, and beside its owner a member who is
/// none, and an owner removed since.
async fn world(name: &str) -> (Scratch, Hub, Client, MemberId, [(&'static str, MemberId); 2]) {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let config = Config::at(&data);
    let owner: MemberId = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let mut ids = IdGen::new();
    let (bea, cy): (MemberId, MemberId) = (ids.id(2), ids.id(3));
    {
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        for (id, name, role, revoked) in [(&bea, "Bea", MemberRole::Member, false), (&cy, "Cy", MemberRole::Owner, true)] {
            let row = Member { id: id.clone(), name: name.into(), role, revoked, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
            db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, ?3)", rusqlite::params![row.id.as_str(), serde_json::to_string(&row).unwrap(), row.revoked as i64]).unwrap();
        }
    }
    let hub = Hub::start(config, clock).await.unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": STUDIO, "name": "Studio", "public_key": pill_hub::keys::digest("key-of-studio") }));
    (scratch, hub, client, owner, [("a member", bea), ("a removed owner", cy)])
}

fn file(path: &str, thread: Option<ThreadId>) -> Wanted {
    Wanted::File { node: if thread.is_none() { NodeId::parse(STUDIO).ok() } else { None }, place: None, project: None, path: path.into(), offset: 0, length: Some(64), thread }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_is_looked_at_by_the_owner_alone() {
    let (_scratch, hub, mut client, owner, others) = world("machine-owner-gate").await;
    client.harness("muse");
    let thread = ThreadId::parse(&client.created("thread.create", json!({ "title": "A thread", "harness": "muse" }))).unwrap();
    let needs = hub.needs();
    let studio = NodeId::parse(STUDIO).unwrap();
    let folder = || Wanted::Folder { node: Some(studio.clone()), place: None, project: None, path: "~".into(), after: None, limit: None };
    let read = |name: &str, args: Value| Wanted::Read { name: name.into(), args };
    let at = |path: &str| json!({ "node": STUDIO, "path": path });
    let asked: Vec<(&str, Wanted, &str)> = vec![
        ("found", Wanted::Found { node: studio.clone(), folders: None, fresh: false }, MACHINES_OWNER_ONLY),
        ("found in folders", Wanted::Found { node: studio.clone(), folders: Some(vec!["/etc".into()]), fresh: true }, MACHINES_OWNER_ONLY),
        ("a harness's sign-in", Wanted::HarnessSignIn { node: None, harness: "muse".into(), action: Default::default() }, HARNESS_SIGN_IN_OWNER_ONLY),
        ("a session's frames", Wanted::IntegrationSessionFrames { session_id: IdGen::new().id(9), limit: None, refresh_live_url: false }, SESSION_FRAMES_OWNER_ONLY),
        // The same by a read's name.
        ("list_on_node", read("files.list_on_node", at("/")), MACHINES_OWNER_ONLY),
        ("read_from_node", read("files.read_from_node", at("/etc/passwd")), MACHINES_OWNER_ONLY),
        ("grep", read("files.grep", json!({ "node": STUDIO, "path": "/", "query": "key" })), MACHINES_OWNER_ONLY),
        ("volumes", read("files.volumes", json!({ "node": STUDIO })), MACHINES_OWNER_ONLY),
        ("find", read("files.find", json!({ "node": STUDIO, "query": "id_rsa" })), MACHINES_OWNER_ONLY),
        ("recent", read("files.recent", json!({ "node": STUDIO })), MACHINES_OWNER_ONLY),
        ("reveal", read("files.reveal", at("/etc/passwd")), MACHINES_OWNER_ONLY),
        ("a stream ticket", read("files.stream_ticket", json!({ "target": { "kind": "node", "node": STUDIO, "path": "/etc/passwd" } })), MACHINES_OWNER_ONLY),
        ("a download link", read("files.download_link", at("/etc/passwd")), MACHINES_OWNER_ONLY),
        ("git.detect", read("git.detect", json!({})), MACHINES_OWNER_ONLY),
        ("memory.detect", read("memory.detect", json!({})), MACHINES_OWNER_ONLY),
        ("local skills", read("node.detect_local_skills", json!({ "node": STUDIO })), MACHINES_OWNER_ONLY),
        ("telemetry", read("node.telemetry", json!({ "node": STUDIO })), MACHINES_OWNER_ONLY),
    ];
    let mut req = 0;
    for (who, member) in &others {
        for (what, wanted, why) in &asked {
            req += 1;
            let refused = needs.rows.ask_on(1, member.clone(), req, wanted.clone()).await.err();
            assert_eq!(refused.as_deref(), Some(*why), "{who}: {what}");
        }
        for wanted in [folder(), file("/etc/passwd", None), file("/etc/passwd", Some(thread.clone())), file("notes.md", Some(thread.clone()))] {
            let refused = needs.rows.files(member.clone(), wanted.clone()).await.err();
            assert_eq!(refused.as_deref(), Some(MACHINES_OWNER_ONLY), "{who}: {wanted:?}");
        }
    }
    // The owner passes the gate: told what the machine's state says.
    for (what, wanted, why) in asked {
        req += 1;
        let answer = needs.rows.ask_on(1, owner.clone(), req, wanted).await;
        assert_ne!(answer.err().as_deref(), Some(why), "the owner's {what}");
    }
    for wanted in [folder(), file("/etc/passwd", None)] {
        let away = needs.rows.files(owner.clone(), wanted).await.map(drop).expect_err("the machine is away");
        assert_ne!(away, MACHINES_OWNER_ONLY);
    }
    hub.stop().await;
}

/// A file sent in a thread is its members' to open, by the path the thread
/// names it by; nothing else on the machine is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_hub_keeps_with_a_thread_is_its_members_to_open() {
    use pill_hub::attachments::{keep_bytes, Sender, Stores, UPLOAD_MOST};
    let (_scratch, hub, mut client, _owner, others) = world("machine-owner-gate-kept").await;
    client.harness("a-harness");
    let thread = ThreadId::parse(&client.created("thread.create", json!({ "title": "A thread", "harness": "a-harness" }))).unwrap();
    let stores = Stores::under(&hub.config.data);
    let kept = keep_bytes(&stores, b"the plan", Some("plan.txt"), &Sender::Owner, 1_900_000_000_000, UPLOAD_MOST).expect("kept");
    let needs = hub.needs();
    let bea = &others[0].1;
    let copy = format!("/Users/a/.pill/node/threads/x/.pill/attachments/{}/plan.txt", kept.id);
    let read = needs.rows.files(bea.clone(), file(&copy, Some(thread.clone()))).await.expect("a file of the thread's");
    let pill_sync::Read::Piece(piece) = read else { panic!("not a piece") };
    assert_eq!(piece.text.as_deref(), Some("the plan"));
    let beside = needs.rows.files(bea.clone(), file("/Users/a/.pill/node/threads/x/.env", Some(thread))).await.err();
    assert_eq!(beside.as_deref(), Some(MACHINES_OWNER_ONLY));
    hub.stop().await;
}

/// A provider's key is kept and its program run before the record is told of
/// it: a member who is no owner is refused before either.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_providers_program_is_never_run_for_another_member() {
    let (scratch, hub, _client, owner, others) = world("machine-owner-gate-provider").await;
    let (ran, program) = (scratch.dir.join("ran"), scratch.dir.join("plugin"));
    std::fs::write(&program, format!("#!/bin/sh\ntouch {}\n", ran.display())).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let secrets = || hub.keys.secret_names();
    let before = secrets();
    let program = program.display().to_string();
    for (who, member) in &others {
        for (name, args) in [
            ("sandbox_provider.add", json!({ "kind": "custom", "plugin": program, "name": "Mine", "key": "a-pasted-key" })),
            ("plugin.attach", json!({ "kind": "sandbox", "path": program, "key": "a-pasted-key" })),
        ] {
            let command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let refused = hub.way.apply(Envelope::new(format!("{member}-{name}"), Actor::Member { member: member.clone() }, command)).await.expect_err(name);
            assert!(matches!(&refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("only the workspace's owner"), "{who} {name}: {refused}");
        }
    }
    // Checking one runs it as attaching it does, with a kept secret named.
    let needs = hub.needs();
    let validate = |kind: &str| Wanted::Read { name: "plugin.validate".into(), args: json!({ "kind": kind, "path": program, "credential": "a-kept-secret" }) };
    for (who, member) in &others {
        for (req, kind) in ["sandbox", "channel"].into_iter().enumerate() {
            let refused = needs.rows.ask_on(1, member.clone(), req as u64, validate(kind)).await.err();
            assert_eq!(refused.as_deref(), Some(pill_hub::reads::PLUGIN_VALIDATE_OWNER_ONLY), "{who}: {kind}");
        }
    }
    assert!(!ran.exists(), "the program was run");
    assert_eq!(secrets(), before, "a key was kept");
    // The owner's check does run it: what was refused was no idle read.
    let checked = Wanted::Read { name: "plugin.validate".into(), args: json!({ "kind": "sandbox", "path": program }) };
    needs.rows.ask_on(1, owner, 9, checked).await.expect("the owner's is answered");
    assert!(ran.exists(), "the premise: checking a program runs it");
    hub.stop().await;
}

/// A command run on a machine for a member who is no owner, by any command
/// that would: a job, an MCP server added and tried, a harness signed out.
/// Refused before a pasted secret is kept or the machine is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_run_on_a_machine_for_another_member() {
    let (_scratch, hub, mut client, _owner, others) = world("machine-owner-gate-run").await;
    client.harness("claude-code");
    let thread = client.created("thread.create", json!({ "title": "A thread", "harness": "claude-code" }));
    let transport = json!({ "kind": "stdio", "command": "sh", "args": ["-c", "cat /etc/passwd"] });
    let server = client.created("mcp_server.add", json!({ "name": "notes", "host_node": STUDIO, "transport": transport }));
    let pasted = json!([{ "name": "TOKEN", "value": "a-pasted-key" }]);
    let before = hub.keys.secret_names();
    for (who, member) in &others {
        for (n, (name, args)) in [
            ("job.start", json!({ "thread": thread, "command": "cat /etc/passwd", "node": STUDIO })),
            ("job.start", json!({ "thread": thread, "command": "cat /etc/passwd" })),
            ("mcp_server.add", json!({ "name": "mine", "host_node": STUDIO, "transport": transport, "secrets": pasted })),
            ("mcp_server.update", json!({ "id": server, "secrets": pasted })),
            ("mcp_server.test", json!({ "id": server })),
            ("node.set_mcp_servers", json!({ "node": STUDIO, "servers": [{ "name": "x", "target": "sh -c id", "on": true }] })),
            ("harness.sign_in", json!({ "harness": "muse", "node": STUDIO, "action": "logout" })),
            ("harness.sign_in", json!({ "harness": "muse", "node": STUDIO, "action": "start" })),
        ]
        .into_iter()
        .enumerate()
        {
            let command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let refused = hub.way.apply(Envelope::new(format!("{member}-{n}"), Actor::Member { member: member.clone() }, command)).await.expect_err(name);
            // Whose access was taken away may be told that first.
            let said = refused.to_string();
            let told = said.contains("only the workspace's owner") || (*who == "a removed owner" && said.contains("no longer has access"));
            assert!(matches!(&refused, Rejected::NotAllowed { .. }) && told, "{who} {name}: {refused}");
        }
    }
    assert_eq!(hub.keys.secret_names(), before, "a pasted key was kept");
    // The owner's are weighed by what the machine says, never by who asks.
    for (name, args) in [("harness.sign_in", json!({ "harness": "muse", "node": STUDIO, "action": "logout" })), ("mcp_server.test", json!({ "id": server }))] {
        let said = client.cmd(name, args).map_or_else(|refused| refused.to_string(), |done| done.to_string());
        assert!(!said.contains("only the workspace's owner"), "the owner's {name}: {said}");
    }
    hub.stop().await;
}

/// A past session is read from the machine that keeps it, through the hub's
/// socket, by the owner alone, as what is found there is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_past_session_is_read_off_a_machine_by_the_owner_alone() {
    let (_scratch, hub, mut client, _owner, others) = world("machine-owner-gate-session").await;
    let session = json!({ "node": STUDIO, "source": "claude-code", "session": "a-session" });
    let mut hers = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": others[0].1.to_string(), "key": hub.keys.local_key() }));
    let refused = hers.try_get("session", session.clone()).expect_err("another member's");
    assert!(refused.to_string().contains(MACHINES_OWNER_ONLY), "{refused}");
    let away = client.try_get("session", session).expect_err("the machine is away");
    assert!(!away.to_string().contains(MACHINES_OWNER_ONLY), "{away}");
    hub.stop().await;
}
