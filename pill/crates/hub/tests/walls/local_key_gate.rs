//! What the hub's local key alone may do once a device is paired, on a real
//! hub: pairing, letting a screen in, opening the hub to the outside, a
//! machine's remote commands and the answer to an ask are a signed-in
//! device's (`socket`); with none paired, a first launch goes on as before.
//! And the way back in when every device is lost, `pill-hub reset-devices`,
//! which does nothing while the hub runs.
//!
//! Run with `cargo test -p pill-hub --test walls local_key_gate::`.

use crate::common;

use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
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

    let said = json!({ "member": client.get("rows", json!({ "kind": "member" }))[0]["row"]["id"], "words": "Deploys go ahead", "at": now_ms() });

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
