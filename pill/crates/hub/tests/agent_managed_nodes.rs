//! Agent-Managed nodes on a real hub (`architecture/agent-managed-cloud-
//! nodes`, Wave AMN-2): a thread's `agent_node_attach` is asked of the
//! member first (in words, never an id) unless the integration profile
//! allows it; the member's yes gives him the one-use join command and
//! cloud-init; the node that joins with it is the project's Agent-Managed
//! node, offered in no target picker and listed under its integration;
//! only its project's threads start there; over SSH the hub puts in its
//! `pill-node`, opens the tunnel and starts the node with the token on its
//! stdin (a loopback stand-in for `ssh` runs each remote command here); and
//! detached, its tunnel is closed and the member reminded of its server.
//!
//! Run with `cargo test -p pill-hub --test agent_managed_nodes`.
//!
//! Unix only: its stand-in programs are `/bin/sh` scripts.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{Carries, Hello, HubFrame, NodeFrame, WIRE_VERSION};
use pill_proto::{IdGen, NodeId, ThreadId};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

const QUICK: Duration = Duration::from_secs(15);
const CLOUD: &str = "hetzner-cloud";

fn program(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn as_thread(hub: &Hub, thread: &str, now: i64) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), now)
}

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, Value> {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    if answer["ok"] == true {
        Ok(answer["result"].clone())
    } else {
        Err(answer)
    }
}

fn raised(result: &Value) -> (String, String) {
    let ask = &result["output"]["ask"];
    let id = ask["id"].as_str().unwrap_or_else(|| panic!("no ask was raised: {result}")).to_owned();
    let part = ask["parts"][0]["id"].as_str().unwrap().to_owned();
    (id, part)
}

/// Every target `places.targets` offers, as text.
fn offered(targets: &Value) -> Vec<String> {
    targets["groups"].as_array().unwrap().iter().flat_map(|g| g["targets"].as_array().unwrap().iter().map(|t| t["target"].as_str().unwrap().to_owned())).collect()
}

/// A node's first frame: it shows a join token.
fn hello(node: &NodeId, key: String, token: &str, machine: &str, os: &str) -> NodeFrame {
    NodeFrame::Hello(Hello {
        microvm: None,
        computer_use: None,
        capacity: None,
        sandbox: None,
        jobs: Vec::new(),
        binary_version: None,
        protocol_version: None,
        capabilities: Vec::new(),
        arch: None,
        update: None,
        tool_catalogs: Vec::new(),
        boot_id: None,
        threads_dir: None,
        home: None,
        wire: WIRE_VERSION,
        min_version: None,
        max_version: None,
        features: Vec::new(),
        node: node.clone(),
        key,
        engine: "stand-in".into(),
        version: "0".into(),
        carries: Carries::default(),
        live: None,
        sends_bodies: false,
        join: Some(token.to_owned()),
        machine: Some(machine.to_owned()),
        os: Some(os.to_owned()),
    })
}

/// A machine dials with a join token: welcomed, or the reason it was not.
async fn join(address: &str, token: &str, machine: &str, os: &str) -> Result<NodeId, String> {
    let (mut socket, _) = tokio_tungstenite::connect_async(address).await.expect("the hub's port");
    let node: NodeId = IdGen::new().id(now_ms());
    let key = format!("{}{}", "k".repeat(24), node.as_str().chars().rev().take(16).collect::<String>());
    socket.send(Message::Text(serde_json::to_string(&hello(&node, key, token, machine, os)).unwrap())).await.unwrap();
    loop {
        match tokio::time::timeout(QUICK, socket.next()).await.expect("an answer to the hello") {
            Some(Ok(Message::Text(text))) => match serde_json::from_str::<HubFrame>(&text) {
                Ok(HubFrame::Welcome(_)) => return Ok(node),
                other => panic!("the first frame is not a welcome: {other:?}"),
            },
            Some(Ok(Message::Close(frame))) => return Err(frame.map(|f| f.reason.to_string()).unwrap_or_default()),
            Some(Ok(_)) => continue,
            Some(Err(err)) => return Err(err.to_string()),
            None => return Err(String::new()),
        }
    }
}

/// Whether a process is gone (or a zombie nobody waits for).
fn gone(pid: &str) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat.split_whitespace().nth(2) == Some("Z"),
        Err(_) => true,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agent_managed_nodes_are_asked_first_kept_to_their_project_tunnelled_and_detached() {
    let scratch = Scratch::new("agent-managed-nodes");
    let data = scratch.dir.join("hub");
    let remote = scratch.dir.join("server");
    let tools = scratch.dir.join("tools");
    for dir in [&data, &remote, &tools] {
        std::fs::create_dir_all(dir).unwrap();
    }
    // A loopback `ssh`: a tunnel listens on the ports it forwards (its pid
    // kept), as the server's sshd would; anything else runs its remote
    // command here, as the server's shell would. The node's start fails on
    // 203.0.113.9; 203.0.113.11 lets no key in; and no server has the host
    // key `WrongPinnedKey`, so a dial held to it fails as sshd's would.
    let ssh = tools.join("ssh");
    let tunnel_pid = scratch.dir.join("tunnel.pid");
    let dialled = scratch.dir.join("dialled.log");
    program(&ssh, &format!(
        concat!(
            "#!/bin/sh\n",
            "echo \"$*\" >> '{dialled}'\n",
            "for a in \"$@\"; do last=\"$a\"; done\n",
            "kh=$(printf '%s\\n' \"$@\" | sed -n 's/^UserKnownHostsFile=\"\\(.*\\)\"$/\\1/p')\n",
            "case \" $* \" in *\" StrictHostKeyChecking=yes \"*) if [ -n \"$kh\" ] && grep -q WrongPinnedKey \"$kh\" 2>/dev/null; then echo 'Host key verification failed.' >&2; exit 255; fi;; esac\n",
            "case \" $* \" in *\" 203.0.113.11 \"*) echo 'root@203.0.113.11: Permission denied (publickey).' >&2; exit 255;; esac\n",
            "case \" $* \" in *\" -N \"*)\n",
            "  echo $$ > '{pid}'\n",
            "  ports=$(printf '%s\\n' \"$@\" | sed -n 's/^127\\.0\\.0\\.1:\\([0-9][0-9]*\\):.*/\\1/p')\n",
            "  if command -v python3 >/dev/null 2>&1; then\n",
            "    exec python3 -c 'import socket,sys,time\n",
            "held=[]\n",
            "for p in sys.argv[1:]:\n",
            "    s=socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind((\"127.0.0.1\", int(p))); s.listen(); held.append(s)\n",
            "time.sleep(600)' $ports\n",
            "  fi\n",
            "  exec sleep 600;;\n",
            "esac\n",
            "case \"$last\" in *join-token*) case \" $* \" in *\" 203.0.113.9 \"*) echo 'pill-node: cannot start: no such file /home/x' >&2; exit 1;; esac;; esac\n",
            "exec sh -c \"$last\"\n"
        ),
        dialled = dialled.display(),
        pid = tunnel_pid.display()
    ));
    // The `pill-node` the hub puts in: it says its version, and its join
    // keeps the token it was given on its stdin.
    let node_bin = tools.join("pill-node");
    let caught = scratch.dir.join("join.token");
    let join_args = scratch.dir.join("join.args");
    program(&node_bin, &format!(
        "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'pill-node 0.0.0-test (engine unknown.0)'; exit 0;;\n  join) echo \"$*\" > '{args}'; cat > '{token}.tmp'; mv '{token}.tmp' '{token}'; exit 0;;\nesac\nexit 0\n",
        args = join_args.display(),
        token = caught.display()
    ));
    // A key of each project's own, told apart by where it is kept.
    let keygen = tools.join("ssh-keygen");
    program(&keygen, "#!/bin/sh\nfor a in \"$@\"; do f=\"$a\"; done\necho private > \"$f\"\necho \"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5$(printf '%s' \"$f\" | cksum | cut -d' ' -f1) pill-hub\" > \"$f.pub\"\n");
    // Set before the hub starts, read by it and the programs it runs; no
    // other test runs in this binary.
    std::env::set_var("PILL_HUB_SSH", &ssh);
    std::env::set_var("PILL_HUB_SSH_KEYGEN", &keygen);
    std::env::set_var("PILL_SANDBOX_HOME", remote.join(".pill"));
    std::env::set_var("PILL_SANDBOX_NO_LINK", "1");

    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.sandbox_node_bin = Some(node_bin.clone());
    // The machines reach models at an address of the hub's own (its
    // tailnet one, say); an Agent-Managed server through its tunnel alone.
    config.models_address = Some("http://100.64.0.9:7802".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let nodes_at = format!("ws://{}", hub.node_address());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let shop = member.created("project.create", json!({ "name": "Shop" }));
    let other = member.created("project.create", json!({ "name": "Other" }));
    member.done("integration.connect", json!({ "integration_id": CLOUD }));
    let profile = member.created("integration.profile_add", json!({ "integration_id": CLOUD, "name": "Work" }));
    // A new profile starts unchecked: signed in, as a check that passed would.
    common::signed_in(&hub, &profile).await;
    let ops = member.created("thread.create", json!({ "title": "Ops", "project": shop, "harness": "a-harness" }));
    let elsewhere = member.created("thread.create", json!({ "title": "Elsewhere", "project": other, "harness": "a-harness" }));
    let mut agent = as_thread(&hub, &ops, t0);
    let mut stranger = as_thread(&hub, &elsewhere, t0);
    let catalog_name = pill_hub::integrations::catalog().get(CLOUD).map(|e| e.name().to_owned()).unwrap_or_else(|| CLOUD.to_owned());

    // --- Ask first: the thread is given no token; the member, on his yes,
    // the join command and cloud-init, once.
    let sent = agent.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": "Staging web", "transport": "outbound_join", "host_display": "web-1.lan", "external_id": "4711", "purpose": "Serve the staging site" }));
    assert!(sent["output"].get("token").is_none() && sent["output"].get("join").is_none(), "{sent}");
    let (ask, part) = raised(&sent);
    let asked = member.ask_row(&ask);
    let words = asked.to_string();
    assert!(asked["title"].as_str().unwrap().contains("Staging web"), "{asked}");
    for said in [catalog_name.as_str(), "Work profile", "web-1.lan", "Shop project", "join command", "staging site"] {
        assert!(words.contains(said), "{said} in {words}");
    }
    assert!(!asked["title"].as_str().unwrap().contains("_01"), "{asked}");
    let answered = member.done("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } }));
    let token = answered["output"]["token"].as_str().unwrap_or_else(|| panic!("the member got no token: {answered}")).to_owned();
    assert!(token.starts_with("pj_"), "{answered}");
    assert!(answered["output"]["join"].as_str().unwrap().contains("pill-node join --join-stdin --hub "), "{answered}");
    assert!(answered["output"]["install"].as_str().unwrap().starts_with("#cloud-config"), "{answered}");
    let thread_view = read(&mut agent, "record.rows", json!({ "collection": "asks", "id": ask })).unwrap();
    assert!(!thread_view.to_string().contains(&token), "the token reached the thread");

    // The node that joins with it is the Shop project's, by its label.
    let web = join(&nodes_at, &token, "ubuntu-4gb", "Ubuntu 24.04").await.expect("the server joins");
    let row = member.get("row", json!({ "kind": "node", "id": web }))["row"].clone();
    assert_eq!(row["name"], "Staging web", "{row}");
    assert_eq!(row["agent_managed"]["owner_project"], shop.as_str(), "{row}");
    assert_eq!(row["agent_managed"]["owner_thread"], ops.as_str(), "{row}");
    assert_eq!(row["agent_managed"]["integration_name"], catalog_name.as_str(), "{row}");
    assert!(join(&nodes_at, &token, "again", "Ubuntu 24.04").await.is_err(), "one machine, once");

    // --- Offered in no target picker; listed under its integration.
    let target = format!("node:{web}");
    for (who, targets) in [("member", member.get("read", json!({ "name": "places.targets", "args": {} }))), ("agent", read(&mut agent, "places.targets", json!({})).unwrap())] {
        assert!(!offered(&targets).contains(&target), "{who}: {targets}");
    }
    let places = member.get("read", json!({ "name": "places.list", "args": {} }));
    assert!(places["machines"].as_array().unwrap().iter().all(|m| m["id"] != web.as_str()), "never a machine: {places}");
    let groups = places["agent_managed_sandboxes"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{places}");
    assert_eq!((groups[0]["integration_id"].as_str(), groups[0]["active_count"].as_u64()), (Some(CLOUD), Some(1)));
    assert_eq!(groups[0]["nodes"][0]["id"], web.as_str());
    assert_eq!(groups[0]["nodes"][0]["transport"], "outbound_join");
    let theirs = read(&mut stranger, "places.list", json!({})).unwrap();
    assert!(theirs["agent_managed_sandboxes"].as_array().unwrap().is_empty(), "another project's thread is shown none: {theirs}");
    member.cmd("workspace.set_target", json!({ "target": target })).expect_err("never where new runs start");
    member.cmd("project.set_target", json!({ "project": shop, "target": target })).expect_err("never a project's");

    // --- Only its project's threads start there, naming it.
    let patched = agent.done("thread.create", json!({ "title": "Keep it patched", "project": shop, "harness": "a-harness", "target": target }));
    let patched = patched["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("{patched}")).to_owned();
    assert_eq!(member.get("row", json!({ "kind": "thread", "id": patched }))["row"]["target"], target.as_str());
    let refused = stranger.cmd("thread.create", json!({ "title": "Borrow it", "project": other, "harness": "a-harness", "target": target })).unwrap_err();
    assert_eq!(refused["rejected"]["why"], "not_found", "another project's server is not there for it: {refused}");
    assert!(!refused.to_string().contains("Agent-Managed") && !refused.to_string().contains("Staging web"), "{refused}");
    let refused = member.cmd("thread.create", json!({ "title": "Borrow it", "project": other, "harness": "a-harness", "target": target })).unwrap_err();
    assert!(refused.to_string().contains("Agent-Managed"), "{refused}");

    // --- Allowed on its profile, an attach over SSH runs unasked, but only
    // for work the profile is given to: another project's thread naming it
    // is asked of the member.
    member.done("integration.profile_update", json!({ "profile": profile, "allow_agent_managed_nodes": true }));
    member.done("integration.set_access", json!({ "place": { "kind": "project", "project": shop }, "integration_id": CLOUD, "all_profiles": true, "max_capability_tier": "standard" }));
    let theirs = stranger.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": "Not theirs", "ssh": { "host": "203.0.113.8" } }));
    raised(&theirs);
    // A label is a server's own: never a machine's, a place's or another
    // server's name (case and spaces aside).
    let taken = agent.cmd("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": "staging WEB", "ssh": { "host": "203.0.113.8" } })).unwrap_err();
    assert!(taken.to_string().contains("label of its own"), "{taken}");
    // The hub keeps a gateway on its loopback: each tunnel leads there too.
    let gateway_base = "http://127.0.0.1:7999";
    hub.sandbox_links.set_tunnel(Ok(gateway_base.to_owned()));
    // Each project's own key: the Shop's is never the Other's, and the
    // member is shown none.
    let shop_key = read(&mut agent, "agent_node.list", json!({})).unwrap()["hub_ssh_public_key"].as_str().unwrap_or_else(|| panic!("no key")).to_owned();
    let other_key = read(&mut stranger, "agent_node.list", json!({})).unwrap()["hub_ssh_public_key"].as_str().unwrap().to_owned();
    assert!(shop_key.starts_with("ssh-ed25519 ") && shop_key != other_key, "{shop_key} / {other_key}");
    assert!(member.get("read", json!({ "name": "agent_node.list", "args": {} })).get("hub_ssh_public_key").is_none());
    assert!(data.join("agent_managed").join(&shop).join("id_ed25519").is_file());

    // The hub puts in its pill-node, opens the tunnel (and waits until the
    // server listens on it), holds the server to the host key given, and
    // starts the node with the token on its stdin, never told to the
    // thread.
    let pinned = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPinnedHostKeyOfTheServer web-1";
    let sent = agent.done("agent_node.attach", json!({
        "integration_id": CLOUD, "profile": "work", "label": "Build box", "external_id": "4712",
        "ssh": { "host": "203.0.113.8", "user": "root", "host_key": pinned }
    }));
    assert_eq!(sent["output"]["kind"], "enrollment", "unasked: {sent}");
    assert!(sent["output"].get("token").is_none(), "the token goes to the server alone: {sent}");
    let enrollment = sent["output"]["enrollment"].as_str().unwrap().to_owned();
    let tunnelled = wait("the server's node to be started", Duration::from_secs(90), || std::fs::read_to_string(&caught).ok().filter(|t| !t.trim().is_empty()));
    let tunnelled = tunnelled.trim().to_owned();
    assert!(tunnelled.starts_with("pj_"), "{tunnelled}");
    let args = std::fs::read_to_string(&join_args).unwrap();
    assert!(args.starts_with("join --join-stdin --hub ws://127.0.0.1:"), "joins back through the tunnel: {args}");
    assert!(remote.join(".pill/bin/pill-node").is_file(), "its pill-node was put in");
    assert!(!remote.join(".pill/agent-managed/join-token").exists(), "the token's file is gone");
    let known = data.join("agent_managed/known_hosts").join(&enrollment);
    assert_eq!(std::fs::read_to_string(&known).unwrap().trim(), format!("{enrollment} ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPinnedHostKeyOfTheServer"), "held to the key given, under its alias");
    let said = std::fs::read_to_string(&dialled).unwrap();
    for wanted in ["-F /dev/null", "BatchMode=yes", "StrictHostKeyChecking=yes", &format!("HostKeyAlias={enrollment}"), "ForwardAgent=no", "ControlMaster=no", "-R 127.0.0.1:"] {
        assert!(said.contains(wanted), "{wanted} in {said}");
    }
    let shop_key_path = data.join("agent_managed").join(&shop).join("id_ed25519");
    let shop_identity = format!("IdentityFile=\"{}\"", shop_key_path.display());
    assert!(said.matches("IdentityFile=").count() > 0 && said.matches("IdentityFile=").count() == said.matches(shop_identity.as_str()).count(), "every dial with the Shop's key alone: {said}");
    assert!(!said.contains(&tunnelled), "the token is in no process's arguments");
    let pid = std::fs::read_to_string(&tunnel_pid).unwrap().trim().to_owned();
    assert!(!gone(&pid), "the tunnel is open");
    let listed = wait("the attach to say its node is joining", Duration::from_secs(10), || {
        let listed = read(&mut agent, "agent_node.list", json!({})).unwrap();
        listed["attaching"].as_array().unwrap().iter().any(|a| a["label"] == "Build box" && a["stage"] == "joining").then_some(listed)
    });
    assert!(listed["hub_ssh_public_key"].as_str().is_some(), "{listed}");
    // Its tunnel drops before its node joined: a round opens it again, so
    // the node can still join through it.
    let _ = std::process::Command::new("kill").arg(&pid).status();
    wait("the dropped tunnel to end", Duration::from_secs(10), || gone(&pid).then_some(()));
    hub.places.agent_nodes.tick().await;
    let pid = wait("the tunnel to be opened again", Duration::from_secs(10), || std::fs::read_to_string(&tunnel_pid).ok().map(|p| p.trim().to_owned()).filter(|p| *p != pid && !gone(p)));
    let (build, mut line) = join_and_hold(&nodes_at, &tunnelled, "build-box", "Ubuntu 24.04").await;
    let row = member.get("row", json!({ "kind": "node", "id": build }))["row"].clone();
    assert_eq!(row["agent_managed"]["transport"], "ssh_tunnel", "{row}");
    assert_eq!(row["agent_managed"]["host_display"], "203.0.113.8", "{row}");

    // A round: the tunnel is kept by its node now, its attach done; the
    // hub keeps a gateway on its loopback, so the tunnel leads to it too,
    // and the node is told to reach models there.
    hub.places.agent_nodes.tick().await;
    let kept = hub.places.agent_nodes.kept();
    assert_eq!(kept.get(&enrollment.parse::<pill_proto::EnrollmentId>().unwrap()).and_then(|spec| spec.node.clone()).map(|n| n.to_string()), Some(build.to_string()), "kept by its node");
    let listed = read(&mut agent, "agent_node.list", json!({})).unwrap();
    assert!(listed["attaching"].as_array().unwrap().iter().all(|a| a["label"] != "Build box"), "its attach is done: {listed}");
    let said = std::fs::read_to_string(&dialled).unwrap();
    let tunnel_line = said.lines().rfind(|line| line.contains(" -N ")).unwrap().to_owned();
    assert_eq!(tunnel_line.matches("-R ").count(), 2, "the tunnel leads to the gateway too: {tunnel_line}");
    assert!(tunnel_line.contains(":127.0.0.1:7999 "), "{tunnel_line}");
    let gateway_port = tunnel_line.split("-R 127.0.0.1:").nth(2).and_then(|rest| rest.split(':').next()).unwrap().to_owned();
    let address = format!("http://127.0.0.1:{gateway_port}");
    let told = settings_told(&mut line, Duration::from_secs(10), |settings| settings.address.as_deref() == Some(address.as_str())).await;
    assert!(told, "the node is told to reach models through its tunnel ({address})");
    assert!(!gone(&pid), "the tunnel opened before it joined still holds");
    // The hub's gateway goes: the node is told the hub's own address
    // again, and its tunnel is opened anew without the way to the gateway,
    // whose port another program may take.
    hub.sandbox_links.set_tunnel(Err("the gateway stopped".into()));
    hub.places.agent_nodes.tick().await;
    let told = settings_told(&mut line, Duration::from_secs(10), |settings| settings.address.as_deref() != Some(address.as_str())).await;
    assert!(told, "the node is told to reach models by the hub's own address");
    assert!(gone(&pid), "the tunnel still leads to the port of a gateway that is gone");
    let pid = wait("the tunnel to be opened anew without the gateway", Duration::from_secs(10), || std::fs::read_to_string(&tunnel_pid).ok().map(|p| p.trim().to_owned()).filter(|p| *p != pid && !gone(p)));
    let said = std::fs::read_to_string(&dialled).unwrap();
    let tunnel_line = said.lines().rfind(|line| line.contains(" -N ")).unwrap().to_owned();
    assert_eq!(tunnel_line.matches("-R ").count(), 1, "it leads to the hub alone: {tunnel_line}");
    // So it stays, round after round.
    hub.places.agent_nodes.tick().await;
    assert!(!gone(&pid), "opened anew again for nothing");
    // It drops meanwhile: opened again with no gateway to lead to.
    let _ = std::process::Command::new("kill").arg(&pid).status();
    wait("the dropped tunnel to end", Duration::from_secs(10), || gone(&pid).then_some(()));
    hub.places.agent_nodes.tick().await;
    let pid = wait("the tunnel to be opened again", Duration::from_secs(10), || std::fs::read_to_string(&tunnel_pid).ok().map(|p| p.trim().to_owned()).filter(|p| *p != pid && !gone(p)));
    let said = std::fs::read_to_string(&dialled).unwrap();
    let tunnel_line = said.lines().rfind(|line| line.contains(" -N ")).unwrap().to_owned();
    assert_eq!(tunnel_line.matches("-R ").count(), 1, "no gateway to lead to: {tunnel_line}");
    // The gateway comes back: the tunnel is opened anew, leading to it too,
    // and the node told the tunnel's address again.
    hub.sandbox_links.set_tunnel(Ok(gateway_base.to_owned()));
    hub.places.agent_nodes.tick().await;
    let pid = wait("the tunnel to be opened anew with the gateway", Duration::from_secs(10), || std::fs::read_to_string(&tunnel_pid).ok().map(|p| p.trim().to_owned()).filter(|p| *p != pid && !gone(p)));
    let said = std::fs::read_to_string(&dialled).unwrap();
    let tunnel_line = said.lines().rfind(|line| line.contains(" -N ")).unwrap().to_owned();
    assert_eq!(tunnel_line.matches("-R ").count(), 2, "the tunnel leads to the gateway again: {tunnel_line}");
    assert!(tunnel_line.contains(&format!("-R 127.0.0.1:{gateway_port}:127.0.0.1:7999 ")), "on the port it was told: {tunnel_line}");
    let told = settings_told(&mut line, Duration::from_secs(10), |settings| settings.address.as_deref() == Some(address.as_str())).await;
    assert!(told, "the tunnel's address again ({address})");
    drop(line);

    // A day and more on, another token's pruning leaves the tunnel: it is
    // kept by its node while its row is attached.
    let later = clock.advance(25 * 3_600_000);
    agent = as_thread(&hub, &ops, later);
    stranger = as_thread(&hub, &elsewhere, later);
    member.done("node.join_token", json!({}));
    hub.places.agent_nodes.tick().await;
    assert!(!gone(&pid), "still open a day after");
    assert!(hub.places.agent_nodes.kept().values().any(|spec| spec.node.as_ref().map(|n| n.to_string()) == Some(build.to_string())));

    let listed = read(&mut agent, "agent_node.list", json!({})).unwrap();
    let ids: Vec<&str> = listed["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_str()).collect();
    assert!(ids.contains(&web.as_str()) && ids.contains(&build.as_str()), "{listed}");
    assert!(read(&mut stranger, "agent_node.list", json!({})).unwrap()["nodes"].as_array().unwrap().is_empty(), "another project's are not its");

    // --- Another project naming the Shop's server: its attach fails as one
    // at a server that did not let its key in, word for word, so it learns
    // nothing of whose server it is.
    member.done("integration.set_access", json!({ "place": { "kind": "project", "project": other }, "integration_id": CLOUD, "all_profiles": true, "max_capability_tier": "standard" }));
    let mut whys = Vec::new();
    for (label, host) in [("Their box", "203.0.113.8"), ("Refusing box", "203.0.113.11")] {
        let sent = stranger.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": label, "ssh": { "host": host } }));
        assert_eq!(sent["output"]["kind"], "enrollment", "unasked: {sent}");
        let failed = wait("the attach to fail", Duration::from_secs(60), || {
            let listed = read(&mut stranger, "agent_node.list", json!({})).unwrap();
            listed["attaching"].as_array().unwrap().iter().find(|a| a["label"] == label && a["stage"] == "failed").cloned()
        });
        whys.push(failed["why"].as_str().unwrap().to_owned());
    }
    assert_eq!(whys[0], whys[1], "another project's server reads as one that refused the key: {whys:?}");
    assert!(whys[0].starts_with("pill-node could not be put on the server: the server did not let the project's key in"), "{whys:?}");
    // Named again inside the minute: not dialled at all, and told so in
    // the same words for any server (OpenSSH's penalties for failed logins
    // never shut the hub out of the Shop's server).
    let before = std::fs::read_to_string(&dialled).unwrap().lines().count();
    let mut soon = Vec::new();
    for (label, host) in [("Their box again", "203.0.113.8"), ("Refusing box again", "203.0.113.11")] {
        let sent = stranger.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": label, "ssh": { "host": host } }));
        assert_eq!(sent["output"]["kind"], "enrollment", "unasked: {sent}");
        let failed = wait("the attach to fail", Duration::from_secs(30), || {
            let listed = read(&mut stranger, "agent_node.list", json!({})).unwrap();
            listed["attaching"].as_array().unwrap().iter().find(|a| a["label"] == label && a["stage"] == "failed").cloned()
        });
        soon.push(failed["why"].as_str().unwrap().to_owned());
    }
    assert_eq!(soon[0], soon[1], "{soon:?}");
    assert!(soon[0].contains("less than a minute ago"), "{soon:?}");
    assert_eq!(std::fs::read_to_string(&dialled).unwrap().lines().count(), before, "neither server dialled again");
    // A minute on, they are dialled again.
    let later = clock.advance(61_000);
    agent = as_thread(&hub, &ops, later);
    stranger = as_thread(&hub, &elsewhere, later);
    // Held to a host key neither server has: the Shop's is dialled as any
    // server is, so the two read the same again (the host key's words).
    let wrong = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIWrongPinnedKey";
    let mut pinned = Vec::new();
    for (label, host) in [("Their pinned box", "203.0.113.8"), ("Refusing pinned box", "203.0.113.11")] {
        let sent = stranger.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": label, "ssh": { "host": host, "host_key": wrong } }));
        assert_eq!(sent["output"]["kind"], "enrollment", "unasked: {sent}");
        let failed = wait("the attach to fail", Duration::from_secs(60), || {
            let listed = read(&mut stranger, "agent_node.list", json!({})).unwrap();
            listed["attaching"].as_array().unwrap().iter().find(|a| a["label"] == label && a["stage"] == "failed").cloned()
        });
        pinned.push(failed["why"].as_str().unwrap().to_owned());
    }
    assert_eq!(pinned[0], pinned[1], "another project's server reads as any other held to a wrong host key: {pinned:?}");
    assert!(pinned[0].starts_with("pill-node could not be put on the server: the server's host key is not the one it is held to"), "{pinned:?}");
    assert!(!gone(&pid), "the Shop's tunnel is left alone");

    // --- Detached: by its project's thread alone; revoked; its tunnel
    // closed and its host key forgotten; the reminder names the server.
    let refused = stranger.cmd("agent_node.detach", json!({ "node": build })).unwrap_err();
    assert!(!refused.to_string().contains("Build box"), "told nothing of it: {refused}");
    let done = agent.done("agent_node.detach", json!({ "node": build }));
    let reminder = done["output"]["reminder"].as_str().unwrap_or_else(|| panic!("{done}"));
    assert!(reminder.contains("4712") && reminder.contains("still running"), "{reminder}");
    assert_eq!(member.get("row", json!({ "kind": "node", "id": build }))["row"]["revoked"], true);
    wait("the tunnel to close", Duration::from_secs(10), || gone(&pid).then_some(()));
    // Its server tidied (its node's own process ended, its boot line
    // gone), then its host key forgotten.
    wait("its host key to be forgotten", Duration::from_secs(40), || (!known.exists()).then_some(()));
    assert!(!remote.join(".pill/agent-managed/start").exists(), "its start script is gone");
    let groups = member.get("read", json!({ "name": "places.list", "args": {} }))["agent_managed_sandboxes"].clone();
    assert_eq!(groups[0]["active_count"], 1, "{groups}");
    member.done("node.detach_agent_managed", json!({ "node": web }));
    let groups = member.get("read", json!({ "name": "places.list", "args": {} }))["agent_managed_sandboxes"].clone();
    assert!(groups.as_array().unwrap().is_empty(), "an integration with none active is not listed: {groups}");

    // --- A node that cannot start: its attach says so, in words of its
    // kind alone, and stays listed as failed; its server is tidied (its
    // start was run), then its host key forgotten.
    let start = remote.join(".pill/agent-managed/start");
    std::fs::write(&start, "left behind").unwrap();
    let failing = agent.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": "Broken box", "ssh": { "host": "203.0.113.9" } }));
    assert_eq!(failing["output"]["kind"], "enrollment", "{failing}");
    let failed = wait("the attach to fail", Duration::from_secs(90), || {
        let listed = read(&mut agent, "agent_node.list", json!({})).unwrap();
        listed["attaching"].as_array().unwrap().iter().find(|a| a["label"] == "Broken box" && a["stage"] == "failed").cloned()
    });
    let why = failed["why"].as_str().unwrap_or_default();
    assert!(why.starts_with("its node could not be started"), "{failed}");
    assert!(!why.contains("no such file"), "only the kind of the failure is told: {why}");
    let broken = failing["output"]["enrollment"].as_str().unwrap().to_owned();
    wait("its server to be tidied", Duration::from_secs(40), || (!start.exists()).then_some(()));
    wait("a failed attach to leave no host key behind", Duration::from_secs(40), || (!data.join("agent_managed/known_hosts").join(&broken).exists()).then_some(()));

    // A host the hub cannot dial: told the same, whether its name is
    // unknown or it is private, never which.
    let mut whys = Vec::new();
    for (label, host) in [("Nowhere box", "no-such-server.invalid"), ("Inside box", "10.0.0.5")] {
        let sent = agent.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": label, "ssh": { "host": host } }));
        assert_eq!(sent["output"]["kind"], "enrollment", "{sent}");
        let failed = wait("the attach to fail", Duration::from_secs(30), || {
            let listed = read(&mut agent, "agent_node.list", json!({})).unwrap();
            listed["attaching"].as_array().unwrap().iter().find(|a| a["label"] == label && a["stage"] == "failed").cloned()
        });
        whys.push(failed["why"].as_str().unwrap().to_owned());
    }
    assert_eq!(whys[0], whys[1], "{whys:?}");
    assert!(!whys[0].contains("10.0.0.5") && !whys[0].contains("invalid") && !whys[0].contains("could not be resolved"), "{whys:?}");

    // A server whose node never joins: once its token expired, its tunnel
    // goes and its attach says so.
    std::fs::remove_file(&caught).unwrap();
    let idle = agent.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": "Idle box", "ssh": { "host": "203.0.113.10" } }));
    assert_eq!(idle["output"]["kind"], "enrollment", "{idle}");
    wait("the idle server's node to be started", Duration::from_secs(90), || std::fs::read_to_string(&caught).ok().filter(|t| !t.trim().is_empty()));
    wait("the attach to say its node is joining", Duration::from_secs(10), || {
        let listed = read(&mut agent, "agent_node.list", json!({})).unwrap();
        listed["attaching"].as_array().unwrap().iter().any(|a| a["label"] == "Idle box" && a["stage"] == "joining").then_some(())
    });
    let idle_pid = std::fs::read_to_string(&tunnel_pid).unwrap().trim().to_owned();
    assert!(!gone(&idle_pid));
    assert!(start.exists(), "its start script was written");
    let later = clock.advance(16 * 60_000);
    agent = as_thread(&hub, &ops, later);
    hub.places.agent_nodes.tick().await;
    let listed = read(&mut agent, "agent_node.list", json!({})).unwrap();
    let never = listed["attaching"].as_array().unwrap().iter().find(|a| a["label"] == "Idle box").cloned().unwrap_or_else(|| panic!("its attach is still told: {listed}"));
    assert_eq!(never["stage"], "failed", "{never}");
    assert!(never["why"].as_str().unwrap().contains("never joined"), "{never}");
    wait("the idle tunnel to close", Duration::from_secs(10), || gone(&idle_pid).then_some(()));
    // Its node was started: its server is tidied, then its host key
    // forgotten.
    let idle_known = data.join("agent_managed/known_hosts").join(idle["output"]["enrollment"].as_str().unwrap());
    wait("the idle server to be tidied", Duration::from_secs(40), || (!start.exists()).then_some(()));
    wait("the idle server's host key to be forgotten", Duration::from_secs(40), || (!idle_known.exists()).then_some(()));

    // --- Detached as soon as it joined (before a round may note its node
    // on its tunnel): its tunnel closed, its server tidied all the same.
    std::fs::remove_file(&caught).unwrap();
    let quick = agent.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": "Brief box", "ssh": { "host": "203.0.113.12" } }));
    assert_eq!(quick["output"]["kind"], "enrollment", "{quick}");
    let quick_known = data.join("agent_managed/known_hosts").join(quick["output"]["enrollment"].as_str().unwrap());
    let quick_token = wait("the brief server's node to be started", Duration::from_secs(90), || std::fs::read_to_string(&caught).ok().filter(|t| !t.trim().is_empty()));
    wait("the attach to say its node is joining", Duration::from_secs(10), || {
        let listed = read(&mut agent, "agent_node.list", json!({})).unwrap();
        listed["attaching"].as_array().unwrap().iter().any(|a| a["label"] == "Brief box" && a["stage"] == "joining").then_some(())
    });
    assert!(start.exists(), "its start script was written");
    let quick_pid = std::fs::read_to_string(&tunnel_pid).unwrap().trim().to_owned();
    let (brief, brief_line) = join_and_hold(&nodes_at, quick_token.trim(), "brief-box", "Ubuntu 24.04").await;
    agent.done("agent_node.detach", json!({ "node": brief }));
    drop(brief_line);
    wait("the brief tunnel to close", Duration::from_secs(10), || gone(&quick_pid).then_some(()));
    wait("the brief server to be tidied", Duration::from_secs(40), || (!start.exists()).then_some(()));
    wait("the brief server's host key to be forgotten", Duration::from_secs(40), || (!quick_known.exists()).then_some(()));
    assert!(hub.places.agent_nodes.kept().is_empty(), "no tunnel kept: {:?}", hub.places.agent_nodes.kept().keys().collect::<Vec<_>>());

    // --- A gateway of the hub's own that is to come up and has not said it
    // listens (another hub's, whose program never does, stands in).
    let sleeping = tools.join("pill-gateway");
    program(&sleeping, "#!/bin/sh\nexec sleep 300\n");
    let mut starting = Config::at(scratch.dir.join("hub-starting"));
    starting.gateway = Some(sleeping);
    starting.models_listen = "127.0.0.1:0".into();
    std::fs::create_dir_all(&starting.data).unwrap();
    pill_hub::record::init(&starting.record_path(), "Another", "Its owner", clock.as_ref()).unwrap();
    let starting = Hub::start(starting, clock.clone()).await.unwrap();
    let kept_gateway = starting.gateway.as_ref().expect("it keeps a gateway");
    let starting_at = kept_gateway.tunnel_address().expect("it is to listen on loopback");
    hub.sandbox_links.set_kept_gateway(kept_gateway);
    hub.sandbox_links.set_tunnel(Err("the gateway has not said it listens".into()));
    assert!(hub.sandbox_links.gateway_expected());
    // With no tunnel kept, a round does not wait for it.
    let began = std::time::Instant::now();
    hub.places.agent_nodes.tick().await;
    assert!(began.elapsed() < Duration::from_secs(5), "a round with no tunnel to open waited {:?} for the gateway", began.elapsed());
    // An attach waits for it: its tunnel leads there from the first.
    std::fs::remove_file(&caught).unwrap();
    let tunnels = |host: &str| -> Vec<String> { std::fs::read_to_string(&dialled).unwrap().lines().filter(|line| line.contains(" -N ") && line.contains(host)).map(str::to_owned).collect() };
    let late = agent.done("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": "Late box", "ssh": { "host": "203.0.113.13" } }));
    assert_eq!(late["output"]["kind"], "enrollment", "{late}");
    wait("the attach to come to its tunnel", Duration::from_secs(90), || {
        let listed = read(&mut agent, "agent_node.list", json!({})).unwrap();
        listed["attaching"].as_array().unwrap().iter().any(|a| a["label"] == "Late box" && a["stage"] == "tunneling").then_some(())
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(tunnels("203.0.113.13"), Vec::<String>::new(), "its tunnel was opened before the gateway was up");
    hub.sandbox_links.set_tunnel(Ok(format!("http://{starting_at}")));
    let late_token = wait("the late server's node to be started", Duration::from_secs(90), || std::fs::read_to_string(&caught).ok().filter(|t| !t.trim().is_empty()));
    // More than one where a port it asked for was taken by another program
    // on this machine: each is asked to lead there.
    let opened = tunnels("203.0.113.13");
    assert!(!opened.is_empty() && opened.iter().all(|line| line.matches("-R ").count() == 2 && line.contains(&format!(":{starting_at} "))), "{opened:?}");
    // Before its node joins, the gateway goes: the tunnel is opened anew
    // without it, and with it again once it is back, each time once. Another
    // program may have the port meanwhile.
    wait("the late server's tunnel to be kept", Duration::from_secs(10), || (!hub.places.agent_nodes.kept().is_empty()).then_some(()));
    let unjoined_pid = std::fs::read_to_string(&tunnel_pid).unwrap().trim().to_owned();
    hub.sandbox_links.set_tunnel(Err("the gateway has not said it listens".into()));
    hub.places.agent_nodes.tick().await;
    assert!(gone(&unjoined_pid), "an unjoined server's tunnel still leads to the port of a gateway that is not up");
    let without = tunnels("203.0.113.13").split_off(opened.len());
    assert!(without.len() == 1 && without[0].matches("-R ").count() == 1, "{without:?}");
    hub.sandbox_links.set_tunnel(Ok(format!("http://{starting_at}")));
    for _ in 0..2 {
        hub.places.agent_nodes.tick().await;
        let with = tunnels("203.0.113.13").split_off(opened.len() + 1);
        assert!(with.len() == 1 && with[0].matches("-R ").count() == 2 && with[0].contains(&format!(":{starting_at} ")), "{with:?}");
    }
    let opened = tunnels("203.0.113.13");
    let (late, late_line) = join_and_hold(&nodes_at, late_token.trim(), "late-box", "Ubuntu 24.04").await;
    hub.places.agent_nodes.tick().await;
    assert_eq!(tunnels("203.0.113.13").len(), opened.len(), "it leads there already");
    let late_pid = std::fs::read_to_string(&tunnel_pid).unwrap().trim().to_owned();
    // It goes, and is not back in the time a round waits for it, though it
    // is still to come: the tunnel leads there no more.
    hub.sandbox_links.set_tunnel(Err("the gateway has not said it listens".into()));
    hub.places.agent_nodes.tick().await;
    assert!(gone(&late_pid), "the tunnel still leads to the port of a gateway that is not up");
    let since = tunnels("203.0.113.13").split_off(opened.len());
    assert!(since.len() == 1 && since[0].matches("-R ").count() == 1, "{since:?}");
    agent.done("agent_node.detach", json!({ "node": late }));
    drop(late_line);
    starting.stop().await;

    for name in ["PILL_HUB_SSH", "PILL_HUB_SSH_KEYGEN", "PILL_SANDBOX_HOME", "PILL_SANDBOX_NO_LINK"] {
        std::env::remove_var(name);
    }
}

/// A machine dials with a join token and stays: its id and its line.
async fn join_and_hold(address: &str, token: &str, machine: &str, os: &str) -> (NodeId, Line) {
    let (mut socket, _) = tokio_tungstenite::connect_async(address).await.expect("the hub's port");
    let node: NodeId = IdGen::new().id(now_ms());
    let key = format!("{}{}", "k".repeat(24), node.as_str().chars().rev().take(16).collect::<String>());
    socket.send(Message::Text(serde_json::to_string(&hello(&node, key, token, machine, os)).unwrap())).await.unwrap();
    loop {
        match tokio::time::timeout(QUICK, socket.next()).await.expect("an answer to the hello") {
            Some(Ok(Message::Text(text))) => match serde_json::from_str::<HubFrame>(&text) {
                Ok(HubFrame::Welcome(_)) => return (node, socket),
                other => panic!("the first frame is not a welcome: {other:?}"),
            },
            Some(Ok(_)) => continue,
            other => panic!("no welcome: {other:?}"),
        }
    }
}

type Line = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Whether the hub sends the line settings that `fits` within `within`.
async fn settings_told(line: &mut Line, within: Duration, fits: impl Fn(&pill_proto::wire::Settings) -> bool) -> bool {
    let until = tokio::time::Instant::now() + within;
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(until, line.next()).await {
        let text = match message {
            Message::Text(text) => text.to_string(),
            Message::Binary(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            _ => continue,
        };
        if let Ok(HubFrame::Settings(settings)) = serde_json::from_str::<HubFrame>(&text) {
            if fits(&settings) {
                return true;
            }
        }
    }
    false
}
