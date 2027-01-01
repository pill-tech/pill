//! A shadow hub (`Config::shadow`, Memory's benchmark on a copy of a
//! workspace's folder): the record is opened (its schema steps and the
//! curated tier brought in step run), and so are its keys, transcripts and
//! the way in; nothing else is begun. A copy carries the live hub's keys,
//! channels and routines, so with a channel, a routine and a relay key in
//! the folder, a shadow starts no channel, routine or relay, listens for
//! no node, client, webhook or command.
//!
//! The channel is the template package (plugins/template-channel), so the
//! hub started first shows it runs where the hub is not a shadow. It needs
//! `node` on the machine, as the plugin crate's tests do.
//!
//! Run with `cargo test -p pill-hub --test link shadow_hub::`.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_plugin::manifest::Package;
use pill_proto::PluginSource;
use serde_json::{json, Value};

/// The template channel, copied, its webhook proved by an `x-secret`
/// header.
fn package(dir: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-channel");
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
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    to
}

/// What a hub that stopped midway leaves in `data` of a transfer: a key's
/// folder just made, and a file from hours ago.
fn leave_a_transfer(data: &Path) -> [PathBuf; 2] {
    let (key, old) = (data.join("git-handoffs/cache/prj_a/.pill-askpass-left/key"), data.join("git-handoffs/tmp/fetch-left"));
    for file in [&key, &old] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "x").unwrap();
    }
    std::fs::File::options().write(true).open(&old).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(3 * 60 * 60)).unwrap();
    [key, old]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shadow_hub_opens_the_record_and_starts_no_channel_routine_relay_listener_or_sweep() {
    let scratch = Scratch::new("shadow-hub");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = now_ms();
    let clock = Arc::new(ManualClock::at(t0));

    // The live hub: a channel and a routine of its own.
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.hooks = Some("127.0.0.1:0".into());
    config.hooks_url = Some("https://hub.example".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    // What an older hub left: removed by a hub's start, never by a shadow's.
    let retired = data.join("craft/sheets/1.2.3/index.html");
    let leave_retired = || {
        std::fs::create_dir_all(retired.parent().unwrap()).unwrap();
        std::fs::write(&retired, "an app").unwrap();
    };
    leave_retired();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    wait("the older hub's apps, removed", SOON, || (!data.join("craft").exists()).then_some(()));
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    hub.keys.put_secret("example/token", "a-token", t0).unwrap();
    hub.keys.put_secret("example/webhook", "a-webhook-secret", t0).unwrap();
    let dir = package(&scratch.dir);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    member.done("plugin.install", serde_json::to_value(&install).unwrap());
    member.done(
        "channel.add",
        json!({
            "name": "Example line",
            "plugin": "dev.example.channel",
            "assistant": true,
            "member_address": { "kind": "username", "address": "@me" },
            "secrets": [{ "name": "token", "secret_ref": "example/token" }, { "name": "webhook", "secret_ref": "example/webhook" }]
        }),
    );
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Morning", "harness": "a-harness" }));
    member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "Morning nudge",
            "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Anything stuck?", "thread": thread }
        }),
    );
    let channels = hub.channels.clone();
    wait("the channel, running on the live hub", SOON, || (!channels.running().is_empty()).then_some(()));
    assert!(hub.routines.running(), "routines run on the live hub");
    assert!(hub.places.relay.get().is_some(), "the relay's task runs on the live hub");
    assert!(data.join(pill_hub::NODES_ADDRESS_FILE).exists() && data.join(pill_hub::HOOKS_ADDRESS_FILE).exists());
    hub.stop().await;

    // What the live hub wrote of its listeners, let go: a shadow writes none.
    for file in [pill_hub::NODES_ADDRESS_FILE, pill_hub::HOOKS_ADDRESS_FILE] {
        std::fs::remove_file(data.join(file)).unwrap();
    }

    leave_retired();
    // As the live hub's are while a transfer of its own is under way.
    let transfer = leave_a_transfer(&data);

    // The shadow, on the same folder.
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.hooks = Some("127.0.0.1:0".into());
    config.shadow = true;
    let shadow = Hub::start(config, clock.clone()).await.expect("a shadow starts with channel, routine and relay rows in its folder");
    // Its record is open and read: the rows are all there.
    let (channel_rows, routine_rows) = shadow
        .record
        .read(|store| Ok::<_, pill_record::StoreError>((store.all::<pill_proto::Channel>()?.len(), store.all::<pill_proto::Routine>()?.len())))
        .await
        .unwrap();
    assert_eq!((channel_rows, routine_rows), (1, 1));
    // Given a moment, nothing has been begun.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(shadow.channels.running().is_empty(), "no channel runs from a shadow: {:?}", shadow.channels.running());
    assert!(!shadow.routines.running(), "no routine runs from a shadow");
    assert!(shadow.places.relay.get().is_none(), "no relay runs from a shadow");
    assert!(shadow.clients.is_none() && shadow.local.is_none() && shadow.gateway.is_none() && shadow.hooks_address.is_none());
    for file in [pill_hub::NODES_ADDRESS_FILE, pill_hub::HOOKS_ADDRESS_FILE, pill_hub::CLIENTS_ADDRESS_FILE] {
        assert!(!data.join(file).exists(), "{file}: a shadow listens for nothing");
    }
    assert!(!shadow.config.socket.exists(), "a shadow takes no commands on a socket");
    assert!(retired.exists() && transfer.iter().all(|file| file.exists()), "a shadow changes no file of the folder");
    shadow.stop().await;
}
