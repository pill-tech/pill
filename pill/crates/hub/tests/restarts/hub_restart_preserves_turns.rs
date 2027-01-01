//! A hub that restarts (a SIGHUP; a swap to its new release drains the
//! same way) leaves this machine's node running: the node is told the hub
//! is restarting before the hub lets go of it, takes the end of its
//! lifeline as a restart's, and dials the hub that comes back. The turn it
//! runs goes on, uncut, every piece of it reaching the new hub in order;
//! a call of the hub's tools made while no hub was up is answered by the
//! hub that came back. That hub finds the node's folder held, leaves the
//! node running, and its own stop stops it.
//!
//! Run with `PILL_NODE_BIN=<pill-node> cargo test -p pill-hub --test
//! hub_restart_preserves_turns -- --ignored`.
//!
//! Unix only: a restart is asked for with a `SIGHUP`, which Windows has no like of.
#![cfg(unix)]

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::*;
use pill_proto::wire::TurnOutcome;
use serde_json::{Value, json};

/// Whether a process is there, and not only a zombie no one reaped (the
/// node outlives the hub that started it, and is reaped by whoever adopts
/// it).
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    if pid == 0 || unsafe { libc::kill(pid as i32, 0) } != 0 {
        return false;
    }
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        // The state follows the name, which is in parentheses.
        Ok(stat) => stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().next()).is_none_or(|state| state != "Z"),
        Err(_) => true,
    }
}

/// This machine's node as the hub has it: its id, its process (none when
/// another process started it), whether it is held elsewhere, and whether
/// it is connected.
fn local_of(client: &mut Client) -> Option<(String, Option<u32>, bool, bool)> {
    let nodes = client.get("nodes", json!({}));
    let local = &nodes["local"];
    let id = local["id"].as_str()?.to_owned();
    let connected = nodes["nodes"].as_array()?.iter().any(|row| row["id"] == id.as_str() && row["connected"] == true);
    Some((id, local["pid"].as_u64().map(|pid| pid as u32), local["held_elsewhere"] == true, connected))
}

fn working(client: &mut Client, thread: &str) {
    wait("the agent's command, running", SOON, || {
        let lines = joined(&client.list(thread));
        lines.last().is_some_and(|line| line.starts_with("action:") && line.ends_with(":Running")).then_some(())
    });
}

fn notices_from(client: &mut Client, thread: &str) -> Vec<Value> {
    let rows = client.get("rows", json!({ "kind": "notice" })).as_array().cloned().unwrap_or_default();
    rows.into_iter().map(|row| row["row"].clone()).filter(|notice| notice["from"] == json!({ "kind": "thread", "thread": thread })).collect()
}

/// Where a thread's tool server is on a node whose folder is `data`, and
/// the thread's key for it.
fn tool_server_at(data: &Path, thread: &str) -> Option<(String, String)> {
    let db = rusqlite::Connection::open_with_flags(data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let at: String = db.query_row("SELECT value FROM meta WHERE key = 'tools_at'", [], |row| row.get(0)).ok()?;
    let key = db.query_row("SELECT tools_key FROM threads WHERE thread = ?1", [thread], |row| row.get::<_, Option<String>>(0)).ok().flatten()?;
    Some((at, key))
}

/// A harness's side of the tool protocol, through the node's relay
/// (`pill-node tools`), as a harness starts it.
struct Harness {
    _child: tokio::process::Child,
    input: tokio::process::ChildStdin,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
    next: u64,
}

impl Harness {
    async fn start(program: &Path, data: &Path, thread: &str) -> Harness {
        use tokio::io::AsyncBufReadExt;
        let deadline = Instant::now() + Duration::from_secs(20);
        let (at, key) = loop {
            match tool_server_at(data, thread) {
                Some(found) => break found,
                None if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(50)).await,
                None => panic!("the node made no tool server for {thread}"),
            }
        };
        let mut command = tokio::process::Command::new(program);
        for (name, _) in std::env::vars() {
            if name.starts_with("ZERON_") || name.starts_with("PILL_") {
                command.env_remove(name);
            }
        }
        // A lowered stack is for this test's threads, not the node's.
        command.env_remove("RUST_MIN_STACK");
        let mut child = command
            .arg("tools")
            .env("PILL_TOOLS_AT", at)
            .env("PILL_TOOLS_KEY", key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("the node's tool server starts");
        let input = child.stdin.take().expect("its input");
        let lines = tokio::io::BufReader::new(child.stdout.take().expect("its output")).lines();
        let mut harness = Harness { _child: child, input, lines, next: 0 };
        let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "a-stand-in-harness", "version": "0" } });
        harness.request("initialize", hello).await.expect("the node's tool server answers a hello");
        harness.write(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await;
        harness
    }

    async fn write(&mut self, message: Value) {
        use tokio::io::AsyncWriteExt;
        let mut line = serde_json::to_vec(&message).expect("a message as JSON");
        line.push(b'\n');
        self.input.write_all(&line).await.expect("the tool server takes a line");
        self.input.flush().await.expect("the tool server takes a line");
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.write(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await;
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
            let line = tokio::time::timeout(left, self.lines.next_line())
                .await
                .map_err(|_| format!("the tool server said nothing about `{method}`"))?
                .map_err(|err| err.to_string())?
                .ok_or("the tool server ended")?;
            let message: Value = serde_json::from_str(&line).map_err(|err| format!("{err}: {line}"))?;
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            return match message.get("error") {
                Some(error) => Err(error.to_string()),
                None => Ok(message["result"].clone()),
            };
        }
    }

    /// One call: the text the tool returned, or the text of its error.
    async fn call(&mut self, tool: &str, arguments: Value) -> Result<String, String> {
        let result = self.request("tools/call", json!({ "name": tool, "arguments": arguments })).await?;
        let text = result["content"][0]["text"].as_str().unwrap_or_default().to_owned();
        if result["isError"].as_bool().unwrap_or(false) { Err(text) } else { Ok(text) }
    }
}

fn created(text: &str) {
    let result: Value = serde_json::from_str(text).unwrap_or_else(|err| panic!("{err}: {text}"));
    assert_eq!(result["output"]["kind"], "created", "{result}");
}

#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn a_hub_restart_keeps_its_nodes_turn_running_and_answers_a_call_made_meanwhile() {
    let scratch = Scratch::new("restart-keeps-turns");
    let program: PathBuf = node_program();
    let port = free_port().to_string();
    let env = [
        ("PILL_HUB_LOCAL_NODE", program.to_str().unwrap()),
        ("PILL_HUB_LOCAL_NODE_NAME", "the box"),
        ("PILL_ENGINE_PORT", port.as_str()),
        ("PILL_HEARTBEAT_MS", "300"),
        ("PILL_NODE_RESTART_GRACE_MS", "60000"),
        // The turn's command runs through the restart and well after it.
        ("ZERON_MOCK_LONG_TOOL", "1"),
        ("ZERON_MOCK_TOOL_SECS", "25"),
        FULL_SURFACE,
    ];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness(STAND_IN);
    let (local, pid) = wait("this machine's node, welcomed", SOON, || match local_of(&mut client)? {
        (id, Some(pid), false, true) => Some((id, pid)),
        _ => None,
    });

    // A turn runs on this machine's node: its command is under way.
    let project = client.project_with("Runs through restarts", json!({ "harness": STAND_IN, "asks_first": "nothing", "at_once": 100 })).0;
    let thread = client.created("thread.create", json!({ "title": "Long work", "harness": STAND_IN, "project": project }));
    client.done("thread.send", json!({ "thread": thread, "text": "Start the long work" }));
    working(&mut client, &thread);
    let before = client.list(&thread);
    assert_whole(&before);

    // Its harness calls the hub's tools through the node.
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime");
    let node_data = hub.data.join("local-node").join("data");
    let mut harness = rt.block_on(Harness::start(&program, &node_data, &thread));
    created(&rt.block_on(harness.call("notice_post", json!({ "text": "Before the restart.", "key": "before" }))).expect("the hub did it"));

    // The hub restarts. Its node is not stopped.
    drop(client);
    let drained = hub.stop_timed(&[libc::SIGHUP], Duration::ZERO, Duration::from_secs(60)).expect("the hub drained and exited");
    eprintln!("the hub drained for a restart in {drained:?}");
    assert!(alive(pid), "the node runs on through the restart");
    let log = hub.log_tail();
    assert!(log.contains("left running for the hub that comes back"), "{log}");
    assert!(!log.contains("this machine's node stopped"), "{log}");

    // A call made while no hub is up waits for the one that comes back.
    let during = rt.spawn(async move {
        let said = harness.call("notice_post", json!({ "text": "During the restart.", "key": "during" })).await;
        (said, harness)
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(alive(pid), "the end of its lifeline did not stop it");
    let back = Instant::now();
    hub.start_again();
    let (said, mut harness) = rt.block_on(during).expect("the call's task");
    created(&said.expect("the hub that came back answered the call made meanwhile"));
    eprintln!("the call made meanwhile was answered {:?} after the hub was started again", back.elapsed());

    // The same node, the same process, connected to the new hub, which
    // found its folder held and left it running.
    let mut client = hub.client();
    wait("this machine's node, back", SOON, || match local_of(&mut client)? {
        (id, None, true, true) if id == local => Some(()),
        _ => None,
    });
    assert!(alive(pid));
    created(&rt.block_on(harness.call("notice_post", json!({ "text": "After the restart.", "key": "after" }))).expect("the hub did it"));

    // The turn was never cut: it ends as it would have, every piece of it
    // in order, the ones before the restart and the ones after.
    let view = client.at_rest(&thread, 0, Duration::from_secs(120));
    assert_eq!(view["outcome"], "completed", "{view}");
    let list = client.list(&thread);
    assert_whole(&list);
    assert!(list.len() > before.len(), "the turn went on after the restart: {:?}", joined(&list));
    assert_eq!(outcomes(&list), [TurnOutcome::Completed], "one turn, never interrupted: {:?}", joined(&list));
    let texts: Vec<Value> = notices_from(&mut client, &thread).into_iter().map(|notice| notice["text"].clone()).collect();
    for said in ["Before the restart.", "During the restart.", "After the restart."] {
        assert_eq!(texts.iter().filter(|text| *text == said).count(), 1, "{said} once: {texts:?}");
    }
    let node_log = std::fs::read_to_string(hub.data.join("local-node").join("node.log")).unwrap_or_default();
    assert!(node_log.contains("this node runs on and dials it again"), "the node heard the restart");

    // The new hub's stop stops the node it did not start.
    drop(harness);
    drop(client);
    let stopping = Instant::now();
    hub.stop();
    wait("the node, ended", Duration::from_secs(30), || (!alive(pid)).then_some(()));
    eprintln!("the node had ended {:?} after the new hub was told to stop", stopping.elapsed());
    let log = hub.log_tail();
    assert!(!log.contains("did not connect to hear it") && !log.contains("did not end its connection"), "the stop waited for a node already gone: {log}");
    assert!(stopping.elapsed() < Duration::from_secs(7), "the stop of a node it did not start took {:?}", stopping.elapsed());
}

/// Sends the hub a SIGHUP, waits for it to drain and exit, and starts it
/// again on the same folder.
fn restart(hub: &mut HubProcess) {
    let drained = hub.stop_timed(&[libc::SIGHUP], Duration::ZERO, Duration::from_secs(60)).expect("the hub drained and exited");
    eprintln!("the hub drained for a restart in {drained:?}");
    hub.start_again();
}

/// Two restarts in a row (Hub1 -> Hub2 -> Hub3): the node a restart left
/// running is left running again by the hub that adopted it, and the turn
/// it runs goes on through both. Then that hub is killed outright (no word
/// to the node): the node, which no hub keeps now, waits its restart grace
/// for one to come back, and stops; its failed dials never put that off.
#[test]
#[ignore = "needs the node's program: set PILL_NODE_BIN"]
fn an_adopted_node_runs_on_through_a_second_restart_and_stops_a_grace_after_its_hub_is_killed() {
    let scratch = Scratch::new("restart-twice-then-kill");
    let program: PathBuf = node_program();
    let port = free_port().to_string();
    // Longer than a restarted hub takes to listen on a busy machine (6 s seen):
    // a node whose grace runs out first stops, as it should, and never is back.
    const GRACE_MS: u64 = 20_000;
    let grace = GRACE_MS.to_string();
    let env = [
        ("PILL_HUB_LOCAL_NODE", program.to_str().unwrap()),
        ("PILL_ENGINE_PORT", port.as_str()),
        ("PILL_HEARTBEAT_MS", "300"),
        ("PILL_NODE_RESTART_GRACE_MS", grace.as_str()),
        ("ZERON_MOCK_LONG_TOOL", "1"),
        ("ZERON_MOCK_TOOL_SECS", "20"),
    ];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness(STAND_IN);
    let (local, pid) = wait("this machine's node, welcomed", SOON, || match local_of(&mut client)? {
        (id, Some(pid), false, true) => Some((id, pid)),
        _ => None,
    });
    let project = client.project_with("Runs through restarts", json!({ "harness": STAND_IN, "asks_first": "nothing", "at_once": 100 })).0;
    let thread = client.created("thread.create", json!({ "title": "Long work", "harness": STAND_IN, "project": project }));
    client.done("thread.send", json!({ "thread": thread, "text": "Start the long work" }));
    working(&mut client, &thread);
    drop(client);

    // Hub1 -> Hub2 -> Hub3: the same node, the same process, each time.
    for n in 2..=3 {
        restart(&mut hub);
        let mut client = hub.client();
        wait(&format!("this machine's node, back on hub {n}"), SOON, || match local_of(&mut client)? {
            (id, None, true, true) if id == local => Some(()),
            _ => None,
        });
        assert!(alive(pid), "the node runs on through restart {n}");
    }
    let log = hub.log_tail();
    assert!(log.contains("started before by another hub, is left running"), "the second restart said it left a node it did not start: {log}");

    // The turn went on through both, uncut.
    let mut client = hub.client();
    let view = client.at_rest(&thread, 0, Duration::from_secs(120));
    assert_eq!(view["outcome"], "completed", "{view}");
    let list = client.list(&thread);
    assert_whole(&list);
    assert_eq!(outcomes(&list), [TurnOutcome::Completed], "one turn, never interrupted: {:?}", joined(&list));
    drop(client);

    // Hub3 killed outright: no word to the node, which dials in vain.
    let killed = Instant::now();
    hub.kill();
    std::thread::sleep(Duration::from_millis(GRACE_MS / 2));
    assert!(alive(pid), "within its grace the node waits for a hub to come back");
    wait("the node, ended a grace after its hub was killed", Duration::from_millis(GRACE_MS + 20_000), || (!alive(pid)).then_some(()));
    let took = killed.elapsed();
    eprintln!("the node ended {took:?} after its hub was killed (grace {GRACE_MS} ms)");
    assert!(took >= Duration::from_millis(GRACE_MS), "it ended before its grace ran out: {took:?}");
}
