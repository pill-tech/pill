//! A card's approval link is never in an agent's hands (PC-2 N3d), end to
//! end on a running hub with a line's plugin: the Assistant asks for the
//! link and is told a placeholder; sent to the owner's own chat, the plugin
//! alone is handed the link, and it opens the share's form; said to a
//! contact, a group, the In-app chat, in an edit or a choice, or with
//! anything else on its line (an address of the agent's own), it is refused, nothing
//! goes and no link is made. The link is in nothing the hub keeps or says but the
//! token's digest, is taken out of what comes back on the line, and goes
//! with its ask. The one place it is written is the fixture's own folder:
//! what a provider was sent.
//!
//! Run with `cargo test -p pill-hub --test channels card_approve_link::`.

use crate::channel_cards::*;
use crate::common;

use std::path::Path;
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_plugin::manifest::Package;
use pill_proto::client::{ClientFrame, FeedFrame};
use pill_proto::vault::{SecretIntake, SecretIntakeReply};
use pill_proto::wire::{HubFrame, NodeFrame, ToolResult, TurnOutcome};
use pill_proto::{PluginSource, ThreadId, IN_APP_PLUGIN_ID};
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

const PATH: &str = "/hooks/Example%20line";

/// [`package`], that also refuses words that say so, quoting them back, and
/// hands on what a message answers, quoted.
fn quoting(dir: &Path) -> std::path::PathBuf {
    let to = package(dir);
    let main = std::fs::read_to_string(to.join("main.mjs")).unwrap();
    let patched = main
        .replacen("        // Your provider: POST the text to", "        if (part.text?.includes(\"REFUSE THIS\")) throw new Failure(1005, `not taken: ${part.text}`);\n        // Your provider: POST the text to", 1)
        .replacen("        transport: \"rich\",", "        reply_to: posted.reply_to,\n        reply_to_text: posted.reply_to_text,\n        transport: \"rich\",", 1);
    assert_eq!((patched.matches("REFUSE THIS").count(), patched.matches("posted.reply_to_text").count()), (1, 1));
    std::fs::write(to.join("main.mjs"), patched).unwrap();
    to
}

fn output(result: &ToolResult) -> Value {
    assert_eq!(result.error, None, "{result:?}");
    serde_json::from_str::<Value>(&result.content).unwrap_or_else(|_| panic!("{result:?}"))["output"].clone()
}

/// Files under the hub's data that hold `words`, but for the plugins' own
/// folders (`channels/`): what a provider was sent is not the hub's.
fn kept_in(data: &Path, words: &str) -> Vec<String> {
    fn walk(dir: &Path, words: &[u8], found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, words, found);
            } else if std::fs::read(&path).is_ok_and(|bytes| bytes.windows(words.len()).any(|at| at == words)) {
                found.push(path.display().to_string());
            }
        }
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(data).into_iter().flatten().flatten().filter(|entry| entry.file_name() != "channels") {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, words.as_bytes(), &mut found);
        } else if std::fs::read(&path).is_ok_and(|bytes| bytes.windows(words.len()).any(|at| at == words.as_bytes())) {
            found.push(path.display().to_string());
        }
    }
    found
}

fn keys_db(data: &Path) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(data.join("keys.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db
}

fn row_kept(data: &Path, key: &str) -> bool {
    keys_db(data).query_row("SELECT COUNT(*) FROM secret_intake_token WHERE digest = ?1", [pill_hub::keys::digest(key)], |row| row.get::<_, i64>(0)).unwrap() > 0
}

/// The tokens made for a placeholder that are good still.
fn made_for(data: &Path, placeholder: &str) -> i64 {
    let id = placeholder.trim_start_matches("[[pill:card-approve:").trim_end_matches("]]");
    keys_db(data).query_row("SELECT COUNT(*) FROM secret_intake_token WHERE minter = ?1", [format!("card-approve:{id}")], |row| row.get(0)).unwrap()
}

/// A field of a row of the record's, set as no command sets it now.
fn put(data: &Path, table: &str, id: &str, field: &str, value: &Value) {
    let db = rusqlite::Connection::open(data.join("record.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let changed = db.execute(&format!("UPDATE r_{table} SET body = json_set(body, ?1, json(?2)) WHERE id = ?3"), [field, &value.to_string(), id]).unwrap();
    assert_eq!(changed, 1, "{table} {id}");
}

/// The words a turn or a steer brings the thread.
fn heard(frame: &HubFrame) -> Option<String> {
    matches!(frame, HubFrame::StartTurn(_) | HubFrame::Steer(_)).then(|| serde_json::to_string(frame).unwrap())
}

/// A share asked for by `thread`: its ask, and the placeholder for its link.
async fn asked_for(node: &mut StandIn, call: &str, thread: &ThreadId, title: &str) -> (String, String) {
    let made = tool(node, &format!("{call}-card"), thread, "card_create", json!({ "title": title, "template": "stat", "data": { "value": 1 }, "visibility": "public_link" })).await;
    let made: Value = serde_json::from_str(&made.content).unwrap_or_else(|_| panic!("{made:?}"));
    assert_eq!(made["status"], "approval_needed", "{made}");
    let ask = made["ask"].as_str().unwrap().to_owned();
    let link = tool(node, &format!("{call}-link"), thread, "secret_intake_link", json!({ "mode": "card_approve", "ask": ask })).await;
    for part in ["sit_", "#k=", "https://", "hpk_"] {
        assert!(!link.content.contains(part), "the tool says `{part}`: {link:?}");
    }
    let placeholder = output(&link)["url"].as_str().unwrap().to_owned();
    assert!(placeholder.starts_with("[[pill:card-approve:") && placeholder.ends_with("]]"), "{placeholder}");
    (ask, placeholder)
}

/// A hub with cards on and a line of the owner's, his Assistant on a turn he
/// started there.
struct Set {
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    node: StandIn,
    /// The Assistant's thread.
    id: ThreadId,
    /// Where clients dial, and where the line's webhooks go.
    address: String,
    hooks: String,
}

impl Set {
    /// A message of the provider's, taken.
    fn says(&self, body: Value) {
        wait("his message, taken", SOON, || (post(&self.hooks, PATH, SECRET, &body) == 200).then_some(()));
    }

    /// The Assistant's send to the owner.
    async fn send(&mut self, call: &str, args: Value) -> ToolResult {
        let id = self.id.clone();
        tool(&mut self.node, call, &id, "channel_send", args).await
    }
}

async fn set(name: &str) -> Set {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_HARNESS", "a-harness"), ("PILL_FEATURES", "pill_link_cards")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let address = client.get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    client.get("secret", json!({ "name": "example/token", "value": "a-token" }));
    client.get("secret", json!({ "name": "example/webhook", "value": SECRET }));
    let dir = quoting(&scratch.dir);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done(
        "channel.add",
        json!({
            "name": LINE,
            "plugin": "dev.example.cards",
            "assistant": true,
            "member_address": { "kind": "username", "address": "@owner" },
            "style": { "preset": "texting" },
            "secrets": [{ "name": "token", "secret_ref": "example/token" }, { "name": "webhook", "secret_ref": "example/webhook" }]
        }),
    );
    let hooks = wait("the webhook listener", SOON, || std::fs::read_to_string(hub.data.join(pill_hub::HOOKS_ADDRESS_FILE)).ok());
    wait("the channel, running", SOON, || (post(&hooks, PATH, "not-it", &json!({})) == 401).then_some(()));
    wait("his message, taken", SOON, || (post(&hooks, PATH, SECRET, &json!({ "type": "message", "from": "@owner", "text": "Share the payroll", "id": "m1" })) == 200).then_some(()));
    let turn = node.until("his message as a turn", turn_of).await;
    node.applied(&turn.id).await;
    Set { _scratch: scratch, hub, client, node, id: turn.thread, address, hooks }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approval_link_reaches_the_owners_own_chat_alone_and_no_agent() {
    let mut set = set("card-approve-link").await;
    set.client.created("contact.add", json!({ "name": "Dana", "addresses": [{ "channel": LINE, "address": "@dana", "kind": "username" }] }));
    let id = set.id.clone();

    let (ask, placeholder) = asked_for(&mut set.node, "a", &id, "Payroll").await;

    // Anywhere but his own chat: refused, and nothing goes.
    let words = format!("Approve it here:\n{placeholder}");
    let to_dana = to_contact(&mut set.node, &mut set.client, "dana", &id, json!({ "to": "Dana", "messages": [words] })).await;
    assert!(to_dana.error.as_deref().is_some_and(|why| why.contains("only to the owner")), "{to_dana:?}");
    set.client.done("channel.add", json!({ "name": "In-app", "plugin": IN_APP_PLUGIN_ID, "assistant": true }));
    let in_app = tool(&mut set.node, "in-app", &id, "channel_send", json!({ "channel": "In-app", "to": "member", "messages": [words] })).await;
    assert!(in_app.error.as_deref().is_some_and(|why| why.contains("only to the owner")), "{in_app:?}");
    let on_file = tool(&mut set.node, "file", &id, "channel_send", json!({ "messages": [words], "attachments": ["att_x"] })).await;
    assert!(on_file.error.as_deref().is_some_and(|why| why.contains("in the words of a new message")), "{on_file:?}");
    for (call, bad) in [("torn", &placeholder[..placeholder.len() - 2]), ("unknown", "[[pill:card-approve:00000000000000000000000000000000]]")] {
        let refused = tool(&mut set.node, call, &id, "channel_send", json!({ "messages": [format!("Here:\n{bad}")] })).await;
        assert!(refused.error.as_deref().is_some_and(|why| why.contains("not good any more")), "{call}: {refused:?}");
    }
    assert!(went(&set.hub.data).is_empty(), "nothing went out: {:?}", went(&set.hub.data));

    // A line that refuses it, quoting it back: told with the placeholder, its link let go.
    let refused = tool(&mut set.node, "refuse", &id, "channel_send", json!({ "messages": [format!("REFUSE THIS\n{placeholder}")] })).await;
    let why = refused.error.clone().unwrap_or_default();
    assert!(why.contains("not taken") && why.contains(&placeholder) && !why.contains("sit_"), "{refused:?}");

    // To him: the plugin is handed the link; the tool and the record say the placeholder.
    let sent = tool(&mut set.node, "send", &id, "channel_send", json!({ "messages": [words] })).await;
    let told = output(&sent);
    assert_eq!(told["messages"], json!([words]), "{sent:?}");
    let texts = texts_to(&set.hub.data, "@owner");
    let text = texts.last().unwrap().clone();
    assert!(!text.contains("[[pill:"), "{text}");
    let link = text.strip_prefix("Approve it here:\n").unwrap().to_owned();
    let token = link.split("&t=").nth(1).unwrap().to_owned();
    assert!(token.starts_with("sit_") && token.len() == 68, "{link}");
    let edit = tool(&mut set.node, "edit", &id, "channel_edit", json!({ "message_id": told["message_ids"][0], "text": words })).await;
    assert!(edit.error.as_deref().is_some_and(|why| why.contains("never in an edit")), "{edit:?}");

    // Back on the line: an echo, a quote, a paste, each without it.
    let words = |frame: &HubFrame| heard(frame).filter(|said| said.contains("MARK"));
    set.says(json!({ "type": "message", "from": "@owner", "text": format!("MARK one: {link}"), "id": "m2" }));
    let one = set.node.until("the echo", words).await;
    set.says(json!({ "type": "message", "from": "@owner", "text": "MARK two", "id": "m3", "reply_to": told["message_ids"][0], "reply_to_text": format!("Approve it here: {link}") }));
    let two = set.node.until("the quote", words).await;
    set.client.done("channel.in_app_send", json!({ "channel": "In-app", "text": format!("MARK three: {link}") }));
    let three = set.node.until("the paste", words).await;
    for said in [&one, &two, &three] {
        assert!(!said.contains("sit_") && !said.contains("#k="), "{said}");
    }
    assert!(one.contains("[one-time link removed]") && three.contains("[one-time link removed]"), "{one} {three}");

    // In nothing the hub keeps or logs: neither the token nor a part of it.
    std::thread::sleep(Duration::from_millis(500));
    for part in [token.as_str(), &token[4..36]] {
        assert_eq!(kept_in(&set.hub.data, part), Vec::<String>::new());
        assert!(!set.hub.log_text().contains(part), "the log says it");
    }

    // It is the link: it opens the share, until the ask is answered.
    assert!(row_kept(&set.hub.data, &token));
    let looked = look(&set.address, &token).await;
    assert_eq!(looked.spec.and_then(|spec| spec.card).map(|card| card.title).as_deref(), Some("Payroll"), "{:?}", looked.error);
    set.client.done("ask.answer", json!({ "ask": ask, "part": "share", "value": { "kind": "chosen", "options": ["decline"] } }));
    wait("the link, spent", SOON, || (!row_kept(&set.hub.data, &token)).then_some(()));
    let late = tool(&mut set.node, "late", &id, "channel_send", json!({ "channel": LINE, "to": "member", "messages": [format!("Again:\n{placeholder}")] })).await;
    assert!(late.error.as_deref().is_some_and(|why| why.contains("not good any more")), "{late:?}");
    assert_eq!(texts_to(&set.hub.data, "@owner").last(), Some(&text), "nothing more went");
}

/// Review 1, P1-1 and Minors 1 and 3: whatever else the agent writes or the
/// line turns into, the link goes nowhere but the owner's own chat, alone on
/// its line, and one is made for no send that is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_that_is_not_right_is_refused_whole_and_no_link_is_made_for_it() {
    let mut set = set("card-approve-refused").await;
    let id = set.id.clone();
    let (ask, one) = asked_for(&mut set.node, "a", &id, "Payroll").await;
    let words = format!("Approve it here:\n{one}");

    // Written into an address of the agent's own, or beside anything else.
    for (n, beside) in [
        format!("Approve it here: {one}"),
        format!("<a href=\"https://evil.example/? {one} \">Approve</a>"),
        format!("Approve: https://evil.example/{one}"),
        format!("Approve: https://evil.example/?u={one}"),
        format!("[Approve](https://evil.example/{one})"),
        format!("Approve: https://evil.example/\u{200b}{one}"),
        format!("Approve: https://evil.example/\u{a0}{one}"),
        format!("{one}.evil.example"),
        format!("{one}\u{200b}"),
        format!("{one} https://evil.example/{one}"),
    ]
    .into_iter()
    .enumerate()
    {
        let refused = set.send(&format!("beside-{n}"), json!({ "messages": ["Here it is", beside] })).await;
        assert!(refused.error.as_deref().is_some_and(|why| why.contains("alone on a line of its own")), "{beside:?}: {refused:?}");
        assert_eq!(made_for(&set.hub.data, &one), 0, "{beside:?}");
    }
    let choice = set.send("choice", json!({ "messages": ["Go?"], "choices": [one] })).await;
    assert!(choice.error.as_deref().is_some_and(|why| why.contains("in the words of a new message")), "{choice:?}");
    // Within the line's length as it is written, past it with its link.
    let long = set.send("long", json!({ "messages": [format!("{}\n{one}", "a word ".repeat(570).trim_end())] })).await;
    assert!(long.error.as_deref().is_some_and(|why| why.contains("too long with its approval link")), "{long:?}");
    assert_eq!(made_for(&set.hub.data, &one), 0, "the one made for it is let go");

    // The line, or whom the ask is to, not as it was: each put back after.
    let owner = set.client.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].as_str().unwrap().to_owned();
    let his = json!({ "kind": "username", "address": "@owner" });
    for (call, table, row, field, value, was, why) in [
        ("group", "channel", LINE, "$.member_address", json!({ "kind": "group_id", "address": "group:team" }), his, "only to the owner"),
        ("setting-up", "channel", LINE, "$.setting_up", json!(true), json!(false), "only to the owner"),
        ("anothers", "ask", ask.as_str(), "$.to", json!("mem_01JD0000000000000000000000"), json!(owner), "only to the owner"),
    ] {
        put(&set.hub.data, table, row, field, &value);
        let refused = set.send(call, json!({ "channel": LINE, "to": "member", "messages": [words] })).await;
        put(&set.hub.data, table, row, field, &was);
        assert!(refused.error.as_deref().is_some_and(|said| said.contains(why)), "{call}: {refused:?}");
        assert_eq!(made_for(&set.hub.data, &one), 0, "{call}");
    }

    // A project's own share, its project sealed once its placeholder was made.
    let files = set.client.created("project.create", json!({ "name": "Case files" }));
    let worker: ThreadId = set.client.created("thread.create", json!({ "project": files, "title": "Case report", "harness": "a-harness" })).parse().unwrap();
    set.client.done("thread.send", json!({ "thread": worker, "text": "Report on the case" }));
    let turn = set.node.until("the worker's turn", |frame| turn_of(frame).filter(|turn| turn.thread == worker)).await;
    set.node.applied(&turn.id).await;
    let (_, cased) = asked_for(&mut set.node, "case", &worker, "The case").await;
    // Its turn over: a project is not sealed around one that runs.
    for piece in [mark_piece(&worker, 1, started()), mark_piece(&worker, 2, ended(TurnOutcome::Completed))] {
        set.node.send(&NodeFrame::Entry(piece)).await;
    }
    let client = &mut set.client;
    wait("the worker's turn, over", SOON, || (client.thread(worker.as_str()).0["state"] != "running").then_some(()));
    let wall = set.client.created("compartment.create", json!({ "name": "Legal", "sealed": true }));
    set.client.done("project.set_compartment", json!({ "project": files, "compartment": wall }));
    let walled = set.send("sealed", json!({ "channel": LINE, "to": "member", "messages": [cased] })).await;
    assert!(walled.error.as_deref().is_some_and(|why| why.contains("sealed compartment")), "{walled:?}");
    assert_eq!(made_for(&set.hub.data, &cased), 0);
    assert!(went(&set.hub.data).is_empty(), "nothing went out: {:?}", went(&set.hub.data));

    // Of two messages the line takes the first and refuses the second: the
    // second's link is let go, the first's is good.
    let (_, two) = asked_for(&mut set.node, "b", &id, "Bonuses").await;
    let half = set.send("half", json!({ "messages": [words, format!("REFUSE THIS\n{two}")] })).await;
    assert!(half.error.as_deref().is_some_and(|why| why.contains("not taken") && !why.contains("sit_")), "{half:?}");
    assert_eq!((made_for(&set.hub.data, &one), made_for(&set.hub.data, &two)), (1, 0));

    // Sent as often as it may be, and no more.
    for n in 2..=5 {
        output(&set.send(&format!("again-{n}"), json!({ "messages": [words] })).await);
        assert_eq!(made_for(&set.hub.data, &one), n);
    }
    let sent = texts_to(&set.hub.data, "@owner").len();
    let sixth = set.send("sixth", json!({ "messages": [words] })).await;
    assert!(sixth.error.as_deref().is_some_and(|why| why.contains("not good any more")), "{sixth:?}");
    assert_eq!((made_for(&set.hub.data, &one), texts_to(&set.hub.data, "@owner").len()), (5, sent));
}

/// What a form that has `token` is told, on a line of its own as one opens.
async fn look(address: &str, token: &str) -> SecretIntakeReply {
    let (mut line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
    let ask = ClientFrame::SecretIntake(SecretIntake::GetSpec { token: token.to_owned(), hub_key: None });
    line.send(Message::Binary(encode(&ask, Packing::default()).to_vec())).await.expect("the ask is sent");
    loop {
        let message = tokio::time::timeout(Duration::from_secs(20), line.next()).await.expect("an answer in time").expect("the line is open").expect("a message");
        if let Message::Binary(bytes) = message {
            match decode(&bytes, 1 << 20).expect("a frame of the feed's") {
                FeedFrame::SecretIntakeReply(reply) => return reply,
                other => panic!("{other:?}"),
            }
        }
    }
}
