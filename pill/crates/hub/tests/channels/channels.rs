//! The record's channels, run by the hub: a channel row of an installed
//! plugin is started (and stopped when it is removed), its health is the
//! channel's health row, and what it receives lands in the member's
//! assistant thread, with the reply set to go back on that channel.
//!
//! The plugin is the legacy webhook fixture
//! (`crates/plugin/tests/fixtures/webhook-channel`), copied
//! with a webhook proved by the secret itself so the test can post one.
//! It needs `node` on the machine, as the plugin crate's tests do.
//!
//! Run with `cargo test -p pill-hub --test channels channels::`.

use crate::common;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use common::*;
use pill_plugin::manifest::Package;
use pill_proto::PluginSource;
use serde_json::{json, Value};

const SECRET: &str = "a-webhook-secret";

/// The legacy webhook fixture, copied, its webhook proved by an `x-secret` header.
fn package(dir: &Path) -> PathBuf {
    package_with(dir, |_| {})
}

/// [`package`], its manifest changed by `change` first.
fn package_with(dir: &Path, change: impl FnOnce(&mut Value)) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let to = dir.join("example-channel");
    std::fs::create_dir_all(&to).unwrap();
    for file in ["main.mjs", "icon.svg"] {
        std::fs::copy(from.join(file), to.join(file)).unwrap();
    }
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    for field in manifest["auth"].as_array_mut().unwrap() {
        if field["kind"] == "webhook_secret" {
            field["verify"] = json!({ "header": "x-secret", "scheme": "equals" });
        }
    }
    change(&mut manifest);
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    to
}

/// Posts a webhook; the status it was answered with.
fn post(address: &str, path: &str, secret: &str, body: &Value) -> u16 {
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

/// As [`post`], posted again while the answer is 503: on a busy machine the
/// hub may not look a channel that is not running up in time, and says so.
fn post_until_known(address: &str, path: &str, secret: &str, body: &Value) -> u16 {
    wait("an answer other than 503", SOON, || Some(post(address, path, secret, body)).filter(|status| *status != 503))
}

fn rows(client: &mut Client, kind: &str) -> Vec<Value> {
    client.get("rows", json!({ "kind": kind })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).collect()
}

/// The channel's health row, once there is one.
fn channel_health(client: &mut Client) -> Option<Value> {
    rows(client, "health").into_iter().find(|row| row["of"]["kind"] == "channel" && row["of"]["channel"] == "Example line")
}

fn received(client: &mut Client) -> Vec<Value> {
    client.events().into_iter().filter(|event| event["kind"] == "channel.received").collect()
}

#[test]
fn a_channel_in_the_record_runs_and_what_it_receives_reaches_the_assistant_thread() {
    let scratch = Scratch::new("channels");
    // Each channel's plugin is asked how it is every 300 ms.
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_CHANNEL_CHECK_MS", "300")]);
    let mut client = hub.client();
    client.get("secret", json!({ "name": "example/token", "value": "a-token" }));
    client.get("secret", json!({ "name": "example/webhook", "value": SECRET }));

    // Installed from a folder, as the record keeps it; then a channel of
    // it, the member's assistant line, named with a space.
    let dir = package(&scratch.dir);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    assert!(install.manifest_hash.starts_with("sha256:"));
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done(
        "channel.add",
        json!({
            "name": "Example line",
            "plugin": "dev.example.channel",
            "assistant": true,
            "member_address": { "kind": "username", "address": "@me" },
            // Its token named, and none kept under that name yet.
            "secrets": [{ "name": "token", "secret_ref": "example/unset" }, { "name": "webhook", "secret_ref": "example/webhook" }]
        }),
    );

    // Started as the record changed. With no token it says it needs
    // setting up: the channel's health row, signed out, with its reason.
    let health = wait("the channel's health", SOON, || channel_health(&mut client));
    assert_eq!((&health["state"], &health["reason"]), (&json!("signed_out"), &json!("the API token is not set")), "{health}");

    // Its secrets named, it is started again; the webhook address answers.
    client.done(
        "channel.update",
        json!({
            "channel": "Example line",
            "secrets": [
                { "name": "token", "secret_ref": "example/token" },
                { "name": "webhook", "secret_ref": "example/webhook" }
            ]
        }),
    );
    let address = wait("the webhook listener", SOON, || std::fs::read_to_string(hub.data.join("hooks.addr")).ok());
    let path = "/hooks/Example%20line";
    let message = json!({ "type": "message", "from": "@me", "text": "Hello from my phone", "id": "m1" });
    // The member writes from his own address: it lands in his assistant
    // thread, to be answered on the same line. (While it is started again
    // the address answers 503, to post again.)
    wait("the channel, running", SOON, || (post(&address, path, "not-it", &message) == 401).then_some(()));
    // Good again on its second good check in a row. Each check, the same
    // answer too, moves when it was last checked and says when the next
    // is: never later than the cadence.
    let good = wait("the channel, good", SOON, || channel_health(&mut client).filter(|row| row["state"] == "good"));
    let checked = good["checked_at"].as_i64().expect("when it was checked");
    let next = good["next_check_at"].as_i64().unwrap_or_else(|| panic!("when it is checked next: {good}"));
    assert!(next > checked - 5_000 && next <= checked + 300, "{good}");
    // Only changes of state are events: the checks in between are not.
    let changes = |client: &mut Client| client.events().into_iter().filter(|event| event["kind"] == "connection.health_changed" && event["row"]["id"] == "channel:Example line").count();
    let changed = changes(&mut client);
    assert!(changed >= 1, "it was signed out, then good: {changed}");
    let later = wait("a later check", SOON, || channel_health(&mut client).filter(|row| row["checked_at"].as_i64() > Some(checked)));
    assert_eq!(later["state"], "good", "{later}");
    assert!(later["next_check_at"].as_i64() > Some(next), "{later}");
    assert_eq!(changes(&mut client), changed, "a check that finds it as it was is no event");
    wait("the message, taken", SOON, || (post(&address, path, SECRET, &message) == 200).then_some(()));
    let came = wait("the message, in the record", SOON, || received(&mut client).into_iter().next());
    let workspace = rows(&mut client, "workspace").remove(0);
    assert_eq!(came["detail"]["thread"], workspace["assistant_thread"], "{came}");
    let thread = workspace["assistant_thread"].as_str().unwrap().to_owned();
    let row = client.thread(&thread).0;
    // The provider's id of his message is the one a reaction is about.
    assert_eq!(row["reply_on"], json!({ "channel": "Example line", "to": { "kind": "username", "address": "@me" }, "last_id": "m1" }), "{row}");
    assert_eq!((row["queued"][0]["via_id"].as_str(), row["queued"][0]["via_from"]["address"].as_str()), (Some("m1"), Some("@me")), "{row}");

    // The same message again is the same command; a stranger is not
    // answered: held as a request for the owner, with no thread.
    assert_eq!(post(&address, path, SECRET, &message), 200);
    assert_eq!(post(&address, path, SECRET, &json!({ "type": "message", "from": "@stranger", "text": "Hi", "id": "m2" })), 200);
    let held = wait("the stranger, held", SOON, || rows(&mut client, "assistant_request").into_iter().find(|row| row["from"]["address"] == "@stranger"));
    assert_eq!(held["state"], "waiting", "{held}");
    assert_eq!(received(&mut client).len(), 1, "the stranger reaches no thread");

    // Disabled, its adapter stops: nothing comes in, and the address
    // answers that there is no channel. Enabled again, it runs as before
    // and what it receives reaches the thread again.
    client.done("assistant.line.update", json!({ "line": "Example line", "paused": true }));
    wait("the channel, disabled", SOON, || (post(&address, path, SECRET, &message) == 404).then_some(()));
    let again = json!({ "type": "message", "from": "@me", "text": "Back on", "id": "m3" });
    assert_eq!(post_until_known(&address, path, SECRET, &again), 404, "nothing comes in while it is disabled");
    assert_eq!(received(&mut client).len(), 1);
    client.done("assistant.line.update", json!({ "line": "Example line", "paused": false }));
    wait("the channel, enabled again", SOON, || (post(&address, path, SECRET, &again) == 200).then_some(()));
    let resumed = wait("the message after it was enabled", SOON, || received(&mut client).into_iter().nth(1));
    assert_eq!(resumed["detail"]["thread"], workspace["assistant_thread"], "{resumed}");
    assert_eq!(received(&mut client).len(), 2, "one more, once enabled");

    // Removed, the channel stops: its address answers that there is none.
    client.done("channel.remove", json!({ "channel": "Example line" }));
    wait("the channel, stopped", SOON, || (post(&address, path, SECRET, &message) == 404).then_some(()));
}

/// The example line's row given a place, as an older version could: a
/// command to do it is refused. The hub is stopped meanwhile.
fn placed_before(hub: &HubProcess, place: &str) {
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    assert_eq!(db.execute("UPDATE r_channel SET body = json_set(body, '$.place', ?1) WHERE id = 'Example line'", [place]).unwrap(), 1);
}

/// Only the hub runs channels: a channel is refused a place, and one set to
/// a place before that stays stopped, its last health check still good, so
/// the row's place alone says it is stopped. Moved back to the hub, it runs
/// as before.
#[test]
fn a_channel_set_to_a_place_before_stays_stopped_until_it_is_moved_back_to_the_hub() {
    let scratch = Scratch::new("channels-placed");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_CHANNEL_CHECK_MS", "300")]);
    let mut client = hub.client();
    let dir = package(&scratch.dir);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done(
        "channel.add",
        json!({
            "name": "Example line",
            "plugin": "dev.example.channel",
            "assistant": true,
            "member_address": { "kind": "username", "address": "@me" },
            "secrets": [{ "name": "token", "value": "a-token" }, { "name": "webhook", "value": SECRET }]
        }),
    );
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let place = rows(&mut client, "place").into_iter().find(|row| row["name"] == "the laptop").unwrap()["id"].as_str().unwrap().to_owned();
    let hooks = |hub: &HubProcess| wait("the webhook listener", SOON, || std::fs::read_to_string(hub.data.join("hooks.addr")).ok());
    let address = hooks(&hub);
    let path = "/hooks/Example%20line";
    let message = |id: &str| json!({ "type": "message", "from": "@me", "text": "Hello", "id": id });
    wait("the first message, taken", SOON, || (post(&address, path, SECRET, &message("m1")) == 200).then_some(()));
    wait("the first message, in the record", SOON, || received(&mut client).into_iter().next());
    wait("the channel, good", SOON, || channel_health(&mut client).filter(|row| row["state"] == "good"));

    // Refused, it runs on.
    let refused = client.cmd("channel.update", json!({ "channel": "Example line", "place": place })).unwrap_err();
    assert!(refused.to_string().contains("only the hub runs channels"), "{refused}");
    assert_eq!(rows(&mut client, "channel").into_iter().find(|row| row["name"] == "Example line").unwrap()["place"], Value::Null);
    drop(client);

    hub.stop();
    placed_before(&hub, &place);
    let _ = std::fs::remove_file(hub.data.join("hooks.addr"));
    hub.start_again();
    let mut client = hub.client();
    let address = hooks(&hub);
    wait("the channel, stopped", SOON, || (post(&address, path, "not-it", &message("m2")) == 404).then_some(()));
    assert_eq!(post_until_known(&address, path, SECRET, &message("m2")), 404, "nothing comes in");
    assert_eq!(received(&mut client).len(), 1);
    assert_eq!(channel_health(&mut client).map(|row| row["state"].clone()), Some(json!("good")), "its last check says nothing of it");

    client.done("channel.update", json!({ "channel": "Example line", "clear_place": true }));
    wait("the channel, running again", SOON, || (post(&address, path, SECRET, &message("m3")) == 200).then_some(()));
    wait("the message after it was moved back", SOON, || received(&mut client).into_iter().nth(1));
}

/// A channel whose plugin will not start or configure is down in the
/// record, never still good from before it was stopped: turned back on,
/// moved back to the hub, and at the hub's own start. Once it starts it is
/// good again at once, not at the check after next: the cadence here is the
/// usual five minutes, so no check on it lands while the test runs.
#[test]
fn a_channel_that_does_not_start_is_down_in_the_record_until_it_does() {
    let scratch = Scratch::new("channels-unstarted");
    let mut hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    let dir = package(&scratch.dir);
    let main = dir.join("main.mjs");
    let sound = std::fs::read_to_string(&main).unwrap();
    let refusing = sound.replacen("    config = params;\n", "    throw new Failure(1002, \"no line for key-in-the-log\");\n", 1);
    assert_ne!(refusing, sound, "the fixture's configure is where it was");
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done("channel.add", json!({ "name": "Example line", "plugin": "dev.example.channel", "secrets": [{ "name": "token", "value": "a-token" }] }));
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let place = rows(&mut client, "place").into_iter().find(|row| row["name"] == "the laptop").unwrap()["id"].as_str().unwrap().to_owned();
    let is = |client: &mut Client, state: &str| wait(&format!("the channel, {state}"), SOON, || channel_health(client).filter(|row| row["state"] == state));
    let down = |client: &mut Client| {
        let row = is(client, "down");
        assert_eq!((row["reason"].as_str(), row["error_kind"].as_str()), (Some("The channel's plugin could not be started."), Some("plugin_failed")), "{row}");
        assert!(!row.to_string().contains("key-in-the-log"), "what the plugin said is the log's alone: {row}");
    };
    let paused = |client: &mut Client, paused: bool| client.done("assistant.line.update", json!({ "line": "Example line", "paused": paused }));
    is(&mut client, "good");

    // Turned off and on again, its plugin refusing to be configured.
    paused(&mut client, true);
    std::fs::write(&main, &refusing).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    assert_eq!(channel_health(&mut client).unwrap()["state"], "good", "stopped by its member, it is not at fault");
    paused(&mut client, false);
    down(&mut client);
    assert!(hub.log_text().contains("key-in-the-log"), "the hub's log says why");
    // Mended, and turned off and on: good at once.
    paused(&mut client, true);
    std::fs::write(&main, &sound).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    paused(&mut client, false);
    let good = is(&mut client, "good");
    assert_eq!(good["error_kind"], Value::Null, "{good}");
    drop(client);

    // Set to a place by an older version, then moved back to the hub with
    // its program gone.
    hub.stop();
    placed_before(&hub, &place);
    std::fs::remove_file(&main).unwrap();
    hub.start_again();
    let mut client = hub.client();
    assert_eq!(channel_health(&mut client).unwrap()["state"], "good", "kept from before");
    client.done("channel.update", json!({ "channel": "Example line", "clear_place": true }));
    down(&mut client);
    drop(client);

    // The hub started again, the plugin mended: good at once.
    hub.stop();
    std::fs::write(&main, &sound).unwrap();
    hub.start_again();
    let mut client = hub.client();
    is(&mut client, "good");
    drop(client);

    // And started again with it refusing: down.
    hub.stop();
    std::fs::write(&main, &refusing).unwrap();
    hub.start_again();
    let mut client = hub.client();
    down(&mut client);
}

/// A channel at fault for another reason than its start (its key missing or
/// refused) is good again as soon as it starts well with that mended, by a
/// change to it and at the hub's own start alike. The cadence here is the
/// usual five minutes, so no check on it lands while the test runs.
#[test]
fn a_channel_that_starts_well_after_any_fault_is_good_at_once() {
    let scratch = Scratch::new("channels-mended");
    let mut hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.get("secret", json!({ "name": "example/token", "value": "a-token" }));
    let dir = package(&scratch.dir);
    let main = dir.join("main.mjs");
    let sound = std::fs::read_to_string(&main).unwrap();
    let refused = sound.replacen("return { state: \"ok\" };", "return { state: \"needs_setup\", reason: \"the API token was refused\" };", 1);
    assert_ne!(refused, sound, "the fixture's health is where it was");
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done("channel.add", json!({ "name": "Example line", "plugin": "dev.example.channel", "secrets": [{ "name": "token", "secret_ref": "example/unset" }] }));
    let is = |client: &mut Client, state: &str| wait(&format!("the channel, {state}"), SOON, || channel_health(client).filter(|row| row["state"] == state));
    assert_eq!(is(&mut client, "signed_out")["reason"], "the API token is not set");

    // Its key named, it is started again.
    client.done("channel.update", json!({ "channel": "Example line", "secrets": [{ "name": "token", "secret_ref": "example/token" }] }));
    is(&mut client, "good");
    drop(client);

    // At fault as the hub starts, and mended while it is stopped.
    hub.stop();
    std::fs::write(&main, &refused).unwrap();
    hub.start_again();
    let mut client = hub.client();
    assert_eq!(is(&mut client, "signed_out")["reason"], "the API token was refused");
    drop(client);
    hub.stop();
    std::fs::write(&main, &sound).unwrap();
    hub.start_again();
    let mut client = hub.client();
    is(&mut client, "good");
}

/// A burst the hub's debounce holds when a move's export freezes the
/// record is flushed into it first, so the snapshot carries it. A folder
/// that can never take the snapshot is refused before that: the burst stays
/// held. An export that fails after the flush leaves the hub as it was and
/// the debounce open: the next burst is held as before, and goes with the
/// next export.
#[test]
fn a_burst_the_debounce_holds_at_a_move_reaches_the_snapshot_and_the_debounce_stays_open() {
    let scratch = Scratch::new("channels-export");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_CHANNEL_CHECK_MS", "300"), ("PILL_HUB_MOVE_DRAIN_MS", "2000")],
    );
    let mut client = hub.client();
    client.get("secret", json!({ "name": "example/token", "value": "a-token" }));
    client.get("secret", json!({ "name": "example/webhook", "value": SECRET }));
    // Every burst held ten minutes after its last message: nothing it
    // brings is due on its own while the test runs.
    let dir = package_with(&scratch.dir, |manifest| {
        let debounce = &mut manifest["capabilities"]["debounce"];
        debounce["quiet_ms"] = json!(600_000);
        debounce["max_hold_ms"] = json!(600_000);
        debounce["triggers"] = json!([]);
    });
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done(
        "channel.add",
        json!({
            "name": "Example line",
            "plugin": "dev.example.channel",
            "assistant": true,
            "member_address": { "kind": "username", "address": "@me" },
            "secrets": [
                { "name": "token", "secret_ref": "example/token" },
                { "name": "webhook", "secret_ref": "example/webhook" }
            ]
        }),
    );
    // Paused by its member: what reaches the record queues and starts no
    // turn, so no running turn stands in the way of the second export.
    client.done("workspace.pause_hub", json!({}));
    let address = wait("the webhook listener", SOON, || std::fs::read_to_string(hub.data.join("hooks.addr")).ok());
    let path = "/hooks/Example%20line";
    let first = json!({ "type": "message", "from": "@me", "text": "Held a moment", "id": "e1" });
    wait("the channel, running", SOON, || (post(&address, path, "not-it", &first) == 401).then_some(()));
    let second = json!({ "type": "message", "from": "@me", "text": "and its follow-up", "id": "e2" });
    wait("the message, taken", SOON, || (post(&address, path, SECRET, &first) == 200).then_some(()));
    assert_eq!(post(&address, path, SECRET, &second), 200);
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    assert!(received(&mut client).is_empty(), "the debounce holds the burst");

    client.done("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } }));

    // A folder that can never take the snapshot is refused at once, before
    // anything is paused or flushed: the burst stays held. Its parent is a
    // file, not a folder: nothing can be made in it, whoever runs the test
    // (root writes into a read-only folder).
    let locked = scratch.dir.join("locked");
    std::fs::write(&locked, b"a file, not a folder").unwrap();
    let failed = hub.cli(&["snapshot", "export", locked.join("snap").to_str().unwrap()]);
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(std::fs::read(&locked).unwrap(), b"a file, not a folder", "nothing is left behind");
    assert!(received(&mut client).is_empty(), "refused before the flush: the debounce still holds the burst");
    let workspace = rows(&mut client, "workspace").remove(0);
    assert!(workspace["moved_to"].is_null() && workspace["hub_state"] == "paused" && !workspace["hub_move"].is_null(), "as it was, still moving: {workspace}");

    // An export that fails after the flush: the burst is in the record, and
    // the hub is left as it was. A folder stands where the export's marker
    // is renamed into place, so the copy is staged and then dropped,
    // whoever runs the test (root cannot rename a file over a folder).
    let pending_blocker = hub.data.join(pill_hub::mobility::PENDING_EXPORT_FILE);
    std::fs::create_dir(&pending_blocker).unwrap();
    let failed_dest = scratch.dir.join("failed-after-flush");
    let failed_after_flush = hub.cli(&["snapshot", "export", failed_dest.to_str().unwrap()]);
    assert_eq!(failed_after_flush["ok"], false, "{failed_after_flush}");
    assert!(!failed_dest.exists(), "no snapshot is put in place");
    assert!(!hub.data.join(format!("{}.partial", pill_hub::mobility::PENDING_EXPORT_FILE)).exists(), "the half-written marker is removed");
    let staged: Vec<String> = std::fs::read_dir(&scratch.dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with(".failed-after-flush.partial-")).collect();
    assert!(staged.is_empty(), "the staged copy is removed: {staged:?}");
    assert_eq!(received(&mut client).len(), 2, "the held burst, flushed to the record by the export");
    let workspace = rows(&mut client, "workspace").remove(0);
    assert!(workspace["moved_to"].is_null() && workspace["hub_state"] == "paused" && !workspace["hub_move"].is_null(), "as it was, still moving: {workspace}");
    std::fs::remove_dir(&pending_blocker).unwrap();

    // The debounce is still open: the next burst is held, not let through.
    let third = json!({ "type": "message", "from": "@me", "text": "after the first try", "id": "e3" });
    assert_eq!(post(&address, path, SECRET, &third), 200);
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    assert_eq!(received(&mut client).len(), 2, "the debounce holds the next burst, as before the export");

    let thread = workspace["assistant_thread"].as_str().unwrap().to_owned();

    // The export that goes: what the debounce held is in the snapshot.
    let snapshot = scratch.dir.join("snapshot");
    let exported = hub.cli(&["snapshot", "export", snapshot.to_str().unwrap()]);
    assert_eq!(exported["ok"], true, "{exported}");
    let db = rusqlite::Connection::open_with_flags(snapshot.join("record.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut taken = db.prepare("SELECT detail FROM events WHERE kind = 'channel.received' ORDER BY seq").unwrap();
    let taken: Vec<String> = taken.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(taken.len(), 3, "each message once, the last flushed at the export: {taken:?}");
    let reply_on: String = db.query_row("SELECT body FROM r_thread WHERE id = ?1", [&thread], |row| row.get(0)).unwrap();
    let reply_on: Value = serde_json::from_str(&reply_on).unwrap();
    assert_eq!(reply_on["reply_on"]["last_id"], "e3", "the last message held, in the snapshot's thread: {reply_on}");
}

/// A message the hub's debounce still holds when the hub is stopped is
/// written to the record by the drain, before the channels stop: never
/// lost with the task that runs the debounce's timer.
#[test]
fn a_message_the_debounce_still_holds_is_written_when_the_hub_drains() {
    let scratch = Scratch::new("channels-drain");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_CHANNEL_CHECK_MS", "300")]);
    let mut client = hub.client();
    client.get("secret", json!({ "name": "example/token", "value": "a-token" }));
    client.get("secret", json!({ "name": "example/webhook", "value": SECRET }));
    // A plugin that holds every burst ten minutes after its last message:
    // nothing it brings is due before the stop.
    let dir = package_with(&scratch.dir, |manifest| {
        let debounce = &mut manifest["capabilities"]["debounce"];
        debounce["quiet_ms"] = json!(600_000);
        debounce["max_hold_ms"] = json!(600_000);
        debounce["triggers"] = json!([]);
    });
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done(
        "channel.add",
        json!({
            "name": "Example line",
            "plugin": "dev.example.channel",
            "assistant": true,
            "member_address": { "kind": "username", "address": "@me" },
            "secrets": [
                { "name": "token", "secret_ref": "example/token" },
                { "name": "webhook", "secret_ref": "example/webhook" }
            ]
        }),
    );
    let address = wait("the webhook listener", SOON, || std::fs::read_to_string(hub.data.join("hooks.addr")).ok());
    let path = "/hooks/Example%20line";
    let first = json!({ "type": "message", "from": "@me", "text": "Held a moment", "id": "d1" });
    wait("the channel, running", SOON, || (post(&address, path, "not-it", &first) == 401).then_some(()));
    let second = json!({ "type": "message", "from": "@me", "text": "and its follow-up", "id": "d2" });
    wait("the message, taken", SOON, || (post(&address, path, SECRET, &first) == 200).then_some(()));
    assert_eq!(post(&address, path, SECRET, &second), 200);
    // Taken, and held: nothing reaches the record while the burst waits.
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    assert!(received(&mut client).is_empty(), "the debounce holds the burst");
    drop(client);

    // Stopped as a service manager stops it (SIGTERM, a drain), then
    // started again: the burst was written before the channels stopped.
    hub.stop();
    assert!(hub.log_tail().contains("2 message(s) channels brought"), "the drain says what it sent on: {}", hub.log_tail());
    hub.start_again();
    let mut client = hub.client();
    let came = wait("the held burst, in the record", SOON, || {
        let came = received(&mut client);
        (came.len() >= 2).then_some(came)
    });
    assert_eq!(came.len(), 2, "each message once: {came:?}");
    let workspace = rows(&mut client, "workspace").remove(0);
    assert!(came.iter().all(|event| event["detail"]["thread"] == workspace["assistant_thread"]), "{came:?}");
    let thread = workspace["assistant_thread"].as_str().unwrap().to_owned();
    let row = client.thread(&thread).0;
    assert_eq!(row["reply_on"]["last_id"], "d2", "in the order they came: {row}");
}

/// A key pasted again on a running channel is kept under the name it had,
/// a newer version: the plugin is started again and configured with the
/// new key, so the plan the channel shows is the new account's, never the
/// old one's coming back from the plugin still running on the old key.
#[test]
fn a_key_pasted_again_starts_the_plugin_again_on_the_new_account() {
    let scratch = Scratch::new("channels-repasted");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CHANNEL_CHECK_MS", "300")]);
    let mut client = hub.client();
    // The legacy webhook fixture, its plan told by which (synthetic) key it was given.
    let dir = package(&scratch.dir);
    let main = std::fs::read_to_string(dir.join("main.mjs")).unwrap();
    let said = r#"return { state: "ok", tier: config.secrets.token.startsWith("key-paid") ? { id: "ai_agent", label: "AI Agent (dedicated)", source: "api" } : { id: "free", label: "Free", source: "api" } };"#;
    let patched = main.replacen(r#"return { state: "ok" };"#, said, 1);
    assert_ne!(patched, main, "the fixture's health answer is where it was");
    std::fs::write(dir.join("main.mjs"), patched).unwrap();
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done("channel.add", json!({ "name": "Example line", "plugin": "dev.example.channel", "secrets": [{ "name": "token", "value": "key-free-0001" }] }));
    let tier = |client: &mut Client| channel_health(client).and_then(|row| row["tier"]["id"].as_str().map(str::to_owned));
    wait("the first account's plan", SOON, || tier(&mut client).filter(|id| id == "free"));
    let kept_as = |client: &mut Client| rows(client, "channel").into_iter().find(|row| row["name"] == "Example line").map(|row| row["secrets"].clone());
    let before = kept_as(&mut client).unwrap();

    // Pasted again: the same kept name, so only its version tells.
    client.done("channel.update", json!({ "channel": "Example line", "secrets": [{ "name": "token", "value": "key-paid-0002" }] }));
    assert_eq!(kept_as(&mut client).unwrap(), before, "kept under the name it had");
    wait("the new account's plan", SOON, || tier(&mut client).filter(|id| id == "ai_agent"));
    // Checked again and again: it stays the new account's.
    let checked = channel_health(&mut client).unwrap()["checked_at"].as_i64().unwrap();
    let later = wait("later checks", SOON, || channel_health(&mut client).filter(|row| row["checked_at"].as_i64() > Some(checked + 900)));
    assert_eq!(later["tier"]["id"], "ai_agent", "{later}");
}
