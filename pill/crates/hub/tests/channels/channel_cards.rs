//! Cards on a line, end to end (PC-4 P2-B): a thread sends a card it made
//! by its id in `channel_send`'s `attachments`, and the hub sends it as a
//! native app card or as its `pill.link`, as the line and whoever it goes
//! to can show it; refuses a card kept in Pill, turned off, or not the
//! thread's own, with nothing sent; falls back to the link when the line
//! refuses the native card; stops at one that may or may not have gone,
//! with no link sent after it; and changes a native card in place when it
//! is updated, or shared again or turned off in the app. A change made, or a card
//! turned off, while the line is stopped goes to it by itself once it is back.
//!
//! The hub runs with cards on (`PILL_FEATURES=pill_link_cards`), so the
//! thread is told of them; `cards_tools` runs one with them off.
//!
//! The plugin is the legacy webhook fixture
//! (`crates/plugin/tests/fixtures/webhook-channel`), copied: it declares
//! `card` among what it sends and a card app of its own (its settings'
//! defaults), does not start while its `down` setting is `yes` (a line
//! stopped until its settings change), writes down every send with the id it answered in its data
//! folder, refuses a card whose caption says `REFUSE`, and answers one
//! whose caption says `UNCERTAIN` as maybe gone; the next change in place is
//! maybe gone too, once, where a file `unsure` is in its data folder. It needs `node` on the
//! machine, as `channel_send`'s test does.
//!
//! Run with `cargo test -p pill-hub --test channels channel_cards::`.

use crate::common;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use pill_plugin::manifest::Package;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolResult};
use pill_proto::{PluginSource, ThreadId};
use serde_json::{json, Value};

pub(crate) const SECRET: &str = "a-webhook-secret";
pub(crate) const LINE: &str = "Example line";
pub(crate) const ORIGIN: &str = "https://cards.example";

/// The fixture, copied, as a line that sends app cards.
pub(crate) fn package(dir: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let to = dir.join("card-channel");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(from.join("icon.svg"), to.join("icon.svg")).unwrap();
    let main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let patched = main
        .replacen(
            "      } else if (part.kind === \"image\" || part.kind === \"file\") {",
            "      } else if (part.kind === \"card\") {\n        const caption = part.card?.layout?.caption ?? \"\";\n        if (part.card?.update_of && caption.includes(\"STUCK\")) { appendFileSync(`${config.data_dir}/refused.jsonl`, JSON.stringify({ to, update_of: part.card.update_of }) + \"\\n\"); throw new Failure(1005, \"that card can no longer be changed\"); }\n        if (part.card?.update_of && existsSync(`${config.data_dir}/unsure`)) { rmSync(`${config.data_dir}/unsure`); appendFileSync(`${config.data_dir}/unsure.jsonl`, JSON.stringify({ key: idempotency_key, update_of: part.card.update_of }) + \"\\n\"); return { id: \"\", state: \"uncertain\" }; }\n        if (caption.includes(\"REFUSE\")) throw new Failure(-32601, \"this line cannot show that card\");\n        if (caption.includes(\"UNCERTAIN\")) return { id: \"\", state: \"uncertain\" };\n      } else if (part.kind === \"image\" || part.kind === \"file\") {",
            1,
        )
        .replacen(
            "    const id = `example-${Date.now()}`;",
            "    const id = `example-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;\n    appendFileSync(`${config.data_dir}/sent.jsonl`, JSON.stringify({ to, parts, id, key: idempotency_key }) + \"\\n\");",
            1,
        )
        .replacen("import { createWriteStream,", "import { appendFileSync, existsSync, rmSync, createWriteStream,", 1);
    let patched = patched.replacen("    config = params;", "    if (params.settings?.down === \"yes\") throw new Failure(1004, \"down for now\");\n    config = params;", 1);
    assert_eq!(patched.matches("down for now").count(), 1, "and may be kept from starting");
    assert_eq!(patched.matches("part.kind === \"card\"").count(), 1, "the fixture's send was patched for cards");
    assert_eq!(patched.matches("sent.jsonl").count(), 1, "the fixture's send writes down what went");
    assert_eq!(patched.matches("refused.jsonl").count(), 1, "and the changes it refuses");
    std::fs::write(to.join("main.mjs"), patched).unwrap();
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    manifest["id"] = json!("dev.example.cards");
    manifest["capabilities"]["send"].as_array_mut().unwrap().push(json!("card"));
    let settings = manifest["settings"].as_array_mut().unwrap();
    for (name, default) in [("card_app", "custom"), ("card_app_name", "Example Cards"), ("card_extension_bundle_id", "dev.example.cards.MessagesExtension"), ("card_team_id", "ABCDE12345"), ("down", "no")] {
        settings.push(json!({ "name": name, "label": name, "kind": "text", "default": default }));
    }
    for field in manifest["auth"].as_array_mut().unwrap() {
        if field["kind"] == "webhook_secret" {
            field["verify"] = json!({ "header": "x-secret", "scheme": "equals" });
        }
    }
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    to
}

pub(crate) fn post(address: &str, path: &str, secret: &str, body: &Value) -> u16 {
    let body = body.to_string();
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nx-secret: {secret}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer.split_whitespace().nth(1).and_then(|code| code.parse().ok()).unwrap_or(0)
}

/// One part that went out: to whom, the part, and the id it was answered with.
#[derive(Clone, Debug)]
pub(crate) struct Went {
    pub(crate) to: String,
    pub(crate) part: Value,
    pub(crate) id: String,
    pub(crate) key: Value,
}

pub(crate) fn went(data: &Path) -> Vec<Went> {
    let Ok(folders) = std::fs::read_dir(data.join("channels")) else { return Vec::new() };
    let mut out = Vec::new();
    for folder in folders.flatten() {
        let Ok(lines) = std::fs::read_to_string(folder.path().join("sent.jsonl")) else { continue };
        for line in lines.lines() {
            let sent: Value = serde_json::from_str(line).unwrap();
            for part in sent["parts"].as_array().cloned().unwrap_or_default() {
                if part["kind"] == "typing" {
                    continue;
                }
                out.push(Went { to: sent["to"]["address"].as_str().unwrap_or_default().to_owned(), part, id: sent["id"].as_str().unwrap_or_default().to_owned(), key: sent["key"].clone() });
            }
        }
    }
    out
}

/// The in-place changes the plugin refused for good, in order.
fn refused_updates(data: &Path) -> Vec<Value> {
    noted(data, "refused.jsonl")
}

fn noted(data: &Path, file: &str) -> Vec<Value> {
    let Ok(folders) = std::fs::read_dir(data.join("channels")) else { return Vec::new() };
    folders.flatten().filter_map(|folder| std::fs::read_to_string(folder.path().join(file)).ok()).flat_map(|lines| lines.lines().map(|line| serde_json::from_str(line).unwrap()).collect::<Vec<Value>>()).collect()
}

fn cards_to(data: &Path, to: &str) -> Vec<Went> {
    went(data).into_iter().filter(|one| one.to == to && one.part["kind"] == "card").collect()
}

pub(crate) fn texts_to(data: &Path, to: &str) -> Vec<String> {
    went(data).into_iter().filter(|one| one.to == to && one.part["kind"] == "text").map(|one| one.part["text"].as_str().unwrap_or_default().to_owned()).collect()
}

pub(crate) fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

pub(crate) fn result_of(frame: &HubFrame) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }
}

/// A tool call as the thread's harness makes it, and its result.
pub(crate) async fn tool(node: &mut StandIn, call: &str, thread: &ThreadId, name: &str, arguments: Value) -> ToolResult {
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: name.into(), arguments, at: now_ms() })).await;
    node.until("the tool's result", result_of).await
}

/// A card made by the thread: its id.
async fn card(node: &mut StandIn, call: &str, thread: &ThreadId, args: Value) -> String {
    let made = tool(node, call, thread, "card_create", args).await;
    assert_eq!(made.error, None, "{made:?}");
    let content: Value = serde_json::from_str(&made.content).unwrap();
    content["card"]["id"].as_str().unwrap_or_else(|| panic!("a card: {content}")).to_owned()
}

fn page(title: &str, caption: &str) -> Value {
    json!({ "title": title, "html": "<p>A page</p>", "caption": caption, "visibility": "public_link" })
}

/// A send to a contact from the owner's assistant: asked of him the first
/// time, `always` for that contact after.
pub(crate) async fn to_contact(node: &mut StandIn, client: &mut Client, call: &str, thread: &ThreadId, args: Value) -> ToolResult {
    let first = tool(node, call, thread, "channel_send", args.clone()).await;
    let content: Value = serde_json::from_str(&first.content).unwrap_or_default();
    if content["output"]["kind"] != "raised" {
        return first;
    }
    let ask = content["output"]["ask"]["id"].as_str().unwrap().to_owned();
    client.done("ask.answer", json!({ "ask": ask, "part": "send", "value": { "kind": "always", "limits": {} }, "through": "the app" }));
    tool(node, &format!("{call}-again"), thread, "channel_send", args).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_card_goes_on_a_line_as_an_app_card_or_its_link_and_changes_in_place() {
    let scratch = Scratch::new("channel-cards");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_HARNESS", "a-harness"), ("PILL_LINK_CARDS_ORIGIN", ORIGIN), ("PILL_FEATURES", "pill_link_cards")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    client.get("secret", json!({ "name": "example/token", "value": "a-token" }));
    client.get("secret", json!({ "name": "example/webhook", "value": SECRET }));
    // Public cards answer at the cards origin once the relay is on.
    client.done("workspace.set_connection", json!({ "relay": true, "relay_url": "http://127.0.0.1:1" }));
    // The Assistant shares public cards without asking.
    client.done("card.set_public_links", json!({ "project": null, "allow": true }));

    let dir = package(&scratch.dir);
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
    // Dana, not known to have the card app; Eve, who has it.
    client.created("contact.add", json!({ "name": "Dana", "addresses": [{ "channel": LINE, "address": "@dana", "kind": "username" }] }));
    let eve = client.created("contact.add", json!({ "name": "Eve", "addresses": [{ "channel": LINE, "address": "@eve", "kind": "username" }] }));
    client.done("contact_channel.cards_set", json!({ "contact": eve, "channel": LINE, "cards_app_installed": true }));

    // He writes on his line: his assistant thread's turn.
    let hooks = wait("the webhook listener", SOON, || std::fs::read_to_string(hub.data.join(pill_hub::HOOKS_ADDRESS_FILE)).ok());
    let path = "/hooks/Example%20line";
    wait("the channel, running", SOON, || (post(&hooks, path, "not-it", &json!({})) == 401).then_some(()));
    let message = json!({ "type": "message", "from": "@owner", "text": "Show me the plan", "id": "m1" });
    wait("his message, taken", SOON, || (post(&hooks, path, SECRET, &message) == 200).then_some(()));
    let turn = node.until("his message as a turn", turn_of).await;
    let id = turn.thread.clone();
    node.applied(&turn.id).await;
    // Cards are on: he is told of them, and how to place one it makes.
    let rules = turn.opening.as_ref().map(|opening| opening.rules.join("\n")).unwrap_or_default();
    assert!(rules.contains("Cards: `card_create` for metrics") && rules.contains("make a public card (`card_create`) and send its `crd_...` id"), "{rules}");
    assert!(!rules.contains("Spectrum") && !rules.contains("AppDrop"), "{rules}");
    let shown = tool(&mut node, "k0", &id, "card_create", json!({ "title": "Trend", "template": "stat", "data": { "value": 1 } })).await;
    let shown: Value = serde_json::from_str(&shown.content).unwrap();
    assert!(shown["show"].as_str().is_some_and(|show| show.contains(&format!("[[pill:card:{}]]", shown["card"]["id"].as_str().unwrap()))), "{shown}");

    // Refused, with nothing sent: a card kept in Pill, one turned off, and
    // one that is not the thread's own.
    let inside = card(&mut node, "k1", &id, json!({ "title": "Notes", "template": "list", "data": { "items": ["a"] } })).await;
    let off = card(&mut node, "k2", &id, page("Old plan", "Old plan")).await;
    let revoked = tool(&mut node, "k3", &id, "card_revoke", json!({ "card": off })).await;
    assert_eq!(revoked.error, None, "{revoked:?}");
    for (call, named, why) in [("r1", inside.as_str(), "kept in Pill"), ("r2", off.as_str(), "turned off"), ("r3", "crd_01JD0000000000000000000099", "names no card of yours")] {
        let refused = tool(&mut node, call, &id, "channel_send", json!({ "messages": ["Here"], "attachments": [named] })).await;
        assert!(refused.error.as_deref().is_some_and(|said| said.contains(why)), "{call}: {refused:?}");
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(went(&hub.data).is_empty(), "nothing went out: {:?}", went(&hub.data));

    // To him, on the line he set its app up for: his words, then the card,
    // native, at its public page with its picture.
    let plan = card(&mut node, "k4", &id, page("Plan", "Plan B")).await;
    let sent = tool(&mut node, "s1", &id, "channel_send", json!({ "messages": ["Here it is"], "attachments": [plan] })).await;
    assert_eq!(sent.error, None, "{sent:?}");
    assert_eq!(texts_to(&hub.data, "@owner"), ["Here it is"]);
    let native = cards_to(&hub.data, "@owner");
    assert_eq!(native.len(), 1, "{native:?}");
    let shown = &native[0].part["card"];
    assert!(shown["url"].as_str().unwrap().starts_with(&format!("{ORIGIN}/c/")), "{shown}");
    assert_eq!(shown["layout"]["caption"], "Plan B");
    assert_eq!(shown["layout"]["image_url"], json!(format!("{}/og.png", shown["url"].as_str().unwrap())));
    assert_eq!((shown["id"].as_str(), shown["live"].as_bool()), (Some(plan.as_str()), Some(true)));
    let url = shown["url"].as_str().unwrap().to_owned();

    // Dana, not known to have the app: its link, a message of its own.
    let to_dana = to_contact(&mut node, &mut client, "s2", &id, json!({ "to": "Dana", "attachments": [plan] })).await;
    assert_eq!(to_dana.error, None, "{to_dana:?}");
    assert_eq!(texts_to(&hub.data, "@dana"), std::slice::from_ref(&url));
    assert!(cards_to(&hub.data, "@dana").is_empty());
    // Eve, who has it: native.
    let to_eve = to_contact(&mut node, &mut client, "s3", &id, json!({ "to": "Eve", "attachments": [plan] })).await;
    assert_eq!(to_eve.error, None, "{to_eve:?}");
    assert_eq!(cards_to(&hub.data, "@eve").len(), 1);
    // Eve asks for links from now on: hers is a link too.
    client.done("contact_channel.cards_set", json!({ "contact": eve, "channel": LINE, "cards_mode": "plain_link", "cards_app_installed": true }));
    let link_to_eve = tool(&mut node, "s4", &id, "channel_send", json!({ "to": "Eve", "attachments": [plan] })).await;
    assert_eq!(link_to_eve.error, None, "{link_to_eve:?}");
    assert_eq!(texts_to(&hub.data, "@eve"), std::slice::from_ref(&url));
    assert_eq!(cards_to(&hub.data, "@eve").len(), 1, "no second native card");

    // The line refuses a native card: its link goes instead.
    let refused = card(&mut node, "k5", &id, page("Refused", "REFUSE this")).await;
    let fell_back = tool(&mut node, "s5", &id, "channel_send", json!({ "attachments": [refused] })).await;
    assert_eq!(fell_back.error, None, "{fell_back:?}");
    let link = texts_to(&hub.data, "@owner");
    assert!(link.last().is_some_and(|text| text.starts_with(&format!("{ORIGIN}/c/")) && *text != url), "{link:?}");
    assert_eq!(cards_to(&hub.data, "@owner").len(), 1, "the refused card did not go");

    // One that may or may not have gone stops the send: no link after it.
    let maybe = card(&mut node, "k6", &id, page("Maybe", "UNCERTAIN one")).await;
    let before = went(&hub.data).len();
    let stopped = tool(&mut node, "s6", &id, "channel_send", json!({ "attachments": [maybe] })).await;
    assert!(stopped.error.as_deref().is_some_and(|said| said.contains("may or may not")), "{stopped:?}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(went(&hub.data).len(), before, "no fallback after an uncertain card");

    // Changed: each native card it went out as changes in place, once,
    // with the newest words; the links stay as they are.
    let first_to_owner = native[0].id.clone();
    let first_to_eve = cards_to(&hub.data, "@eve")[0].id.clone();
    let changed = tool(&mut node, "u1", &id, "card_update", json!({ "card": plan, "caption": "Plan C" })).await;
    assert_eq!(changed.error, None, "{changed:?}");
    let changed = tool(&mut node, "u2", &id, "card_update", json!({ "card": plan, "caption": "Plan D" })).await;
    assert_eq!(changed.error, None, "{changed:?}");
    let in_place = |data: &Path| went(data).into_iter().filter(|one| one.part["kind"] == "card" && !one.part["card"]["update_of"].is_null()).collect::<Vec<Went>>();
    wait("the updates in place", Duration::from_secs(20), || (in_place(&hub.data).len() >= 2).then_some(()));
    // Gathered: no later update of an older version follows.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let updates = in_place(&hub.data);
    assert_eq!(updates.len(), 2, "the two changes went as one update to each: {updates:?}");
    let mut targets: Vec<String> = updates.iter().map(|one| one.part["card"]["update_of"].as_str().unwrap().to_owned()).collect();
    targets.sort();
    let mut wanted = vec![first_to_owner, first_to_eve];
    wanted.sort();
    assert_eq!(targets, wanted);
    assert!(updates.iter().all(|one| one.part["card"]["layout"]["caption"] == "Plan D"), "the newest words: {updates:?}");
    assert_eq!(texts_to(&hub.data, "@dana"), std::slice::from_ref(&url), "a link stays as it was");

    // #49876: a change made while the line is stopped is not a refusal for
    // good: the hub tries it, keeps the sends, and it goes to both once the
    // line is back, with no other change of the card (PC-4 Minor-2).
    client.done("channel.update", json!({ "channel": LINE, "settings": { "down": "yes" } }));
    wait("the line, stopped", SOON, || hub.log_text().contains(&format!("channel {LINE} did not start")).then_some(()));
    let away = tool(&mut node, "d1", &id, "card_update", json!({ "card": plan, "caption": "Plan while away" })).await;
    assert_eq!(away.error, None, "{away:?}");
    wait("the updates tried while it is stopped", Duration::from_secs(20), || {
        (hub.log_text().matches(&format!("was not updated in place: channel {LINE} is not running")).count() >= 2).then_some(())
    });
    assert_eq!(in_place(&hub.data).len(), 2, "nothing went while it was stopped");
    client.done("channel.update", json!({ "channel": LINE, "settings": { "down": "no" } }));
    wait("the line, back", SOON, || (post(&hooks, path, "not-it", &json!({})) == 401).then_some(()));
    wait("the change it missed", Duration::from_secs(20), || (in_place(&hub.data).len() >= 4).then_some(()));
    let missed = in_place(&hub.data).split_off(2);
    let mut targets: Vec<String> = missed.iter().map(|one| one.part["card"]["update_of"].as_str().unwrap().to_owned()).collect();
    targets.sort();
    assert_eq!(targets, wanted, "each card it went out as, once");
    assert!(missed.iter().all(|one| one.part["card"]["layout"]["caption"] == "Plan while away"), "{missed:?}");
    let back = tool(&mut node, "d2", &id, "card_update", json!({ "card": plan, "caption": "Plan again" })).await;
    assert_eq!(back.error, None, "{back:?}");
    wait("the updates once it is back", Duration::from_secs(20), || (in_place(&hub.data).len() >= 6).then_some(()));
    let again = in_place(&hub.data).split_off(4);
    let mut targets: Vec<String> = again.iter().map(|one| one.part["card"]["update_of"].as_str().unwrap().to_owned()).collect();
    targets.sort();
    assert_eq!(targets, wanted, "each card it went out as, none forgotten");
    assert!(again.iter().all(|one| one.part["card"]["layout"]["caption"] == "Plan again"), "{again:?}");
    assert!(!hub.log_text().contains("can no longer be changed in place"), "none was given up on");

    // m3: a change the line refuses for good is not tried again, and no
    // link goes in its place.
    let texts_before = (texts_to(&hub.data, "@owner").len(), texts_to(&hub.data, "@eve").len());
    let stuck = tool(&mut node, "u3", &id, "card_update", json!({ "card": plan, "caption": "STUCK now" })).await;
    assert_eq!(stuck.error, None, "the card itself changes: {stuck:?}");
    wait("the refused changes", Duration::from_secs(20), || (refused_updates(&hub.data).len() >= 2).then_some(()));
    let later = tool(&mut node, "u4", &id, "card_update", json!({ "card": plan, "caption": "Plan E" })).await;
    assert_eq!(later.error, None, "{later:?}");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(refused_updates(&hub.data).len(), 2, "never tried again: {:?}", refused_updates(&hub.data));
    assert_eq!(in_place(&hub.data).len(), 6, "no update went after the refusal");
    assert_eq!((texts_to(&hub.data, "@owner").len(), texts_to(&hub.data, "@eve").len()), texts_before, "no link in its place");

    // Turned off in the app: the native card says so in place.
    let menu = card(&mut node, "k7", &id, page("Menu", "Menu")).await;
    let sent = tool(&mut node, "s7", &id, "channel_send", json!({ "attachments": [menu] })).await;
    assert_eq!(sent.error, None, "{sent:?}");
    let bubble = cards_to(&hub.data, "@owner").pop().unwrap();
    // Shared again in the app with its preview hidden: the native card's
    // words go too.
    client.get("read", json!({ "name": "cards.share", "args": { "card": menu, "hide_preview_metadata": true } }));
    let hidden = wait("the card, its preview hidden in place", Duration::from_secs(20), || in_place(&hub.data).into_iter().find(|one| one.part["card"]["update_of"] == json!(bubble.id)));
    assert_eq!(hidden.part["card"]["layout"]["caption"], pill_hub::cards::http::LOCKED_TITLE);
    client.get("read", json!({ "name": "cards.revoke", "args": { "card": menu } }));
    let ended = wait("the card, ended in place", Duration::from_secs(20), || in_place(&hub.data).into_iter().filter(|one| one.part["card"]["update_of"] == json!(bubble.id)).nth(1));
    assert_eq!(ended.part["card"]["layout"]["caption"], pill_hub::cards::channel::ENDED_CAPTION);

    // PC-4 Minor-2: turned off while the line is stopped, a card has no next
    // change to go with: the line is told by itself once it is back, once.
    let gone = card(&mut node, "k8", &id, page("Gone", "Gone")).await;
    let sent = tool(&mut node, "s8", &id, "channel_send", json!({ "attachments": [gone] })).await;
    assert_eq!(sent.error, None, "{sent:?}");
    let bubble = cards_to(&hub.data, "@owner").pop().unwrap();
    let of_bubble = |data: &Path| in_place(data).into_iter().filter(|one| one.part["card"]["update_of"] == json!(bubble.id)).collect::<Vec<Went>>();
    let stops = hub.log_text().matches(&format!("channel {LINE} did not start")).count();
    client.done("channel.update", json!({ "channel": LINE, "settings": { "down": "yes" } }));
    wait("the line, stopped again", SOON, || (hub.log_text().matches(&format!("channel {LINE} did not start")).count() > stops).then_some(()));
    let revoked = tool(&mut node, "d3", &id, "card_revoke", json!({ "card": gone })).await;
    assert_eq!(revoked.error, None, "{revoked:?}");
    wait("the end tried while it is stopped", Duration::from_secs(20), || hub.log_text().contains(&format!("{gone} on {LINE} was not updated in place")).then_some(()));
    assert!(of_bubble(&hub.data).is_empty(), "nothing went while it was stopped");
    client.done("channel.update", json!({ "channel": LINE, "settings": { "down": "no" } }));
    let ended = wait("the card, ended once the line is back", Duration::from_secs(20), || of_bubble(&hub.data).pop());
    assert_eq!(ended.part["card"]["layout"]["caption"], pill_hub::cards::channel::ENDED_CAPTION);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(of_bubble(&hub.data).len(), 1, "told once");

    // #59956 Minor 2: turned off on a line that stays up, its end maybe gone:
    // not taken as shown, and sent again with the same key, till it is.
    let unsure = card(&mut node, "k9", &id, page("Unsure", "Unsure")).await;
    let sent = tool(&mut node, "s9", &id, "channel_send", json!({ "attachments": [unsure] })).await;
    assert_eq!(sent.error, None, "{sent:?}");
    let bubble = cards_to(&hub.data, "@owner").pop().unwrap();
    let of_bubble = |data: &Path| in_place(data).into_iter().filter(|one| one.part["card"]["update_of"] == json!(bubble.id)).collect::<Vec<Went>>();
    for folder in std::fs::read_dir(hub.data.join("channels")).unwrap().flatten() {
        if folder.path().join("sent.jsonl").exists() {
            std::fs::write(folder.path().join("unsure"), "").unwrap();
        }
    }
    let revoked = tool(&mut node, "d4", &id, "card_revoke", json!({ "card": unsure })).await;
    assert_eq!(revoked.error, None, "{revoked:?}");
    let maybe = wait("its end, maybe gone", Duration::from_secs(20), || noted(&hub.data, "unsure.jsonl").pop());
    assert_eq!(maybe["update_of"], json!(bubble.id));
    assert!(of_bubble(&hub.data).is_empty());
    let ended = wait("its end, sent again", Duration::from_secs(60), || of_bubble(&hub.data).pop());
    assert_eq!(ended.part["card"]["layout"]["caption"], pill_hub::cards::channel::ENDED_CAPTION);
    assert!(maybe["key"].is_string() && ended.key == maybe["key"], "the same key: {maybe} {ended:?}");
}
