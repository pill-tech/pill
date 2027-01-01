//! Read aloud as the hub serves it, while it is hidden
//! (`pill_proto::tts::HUB_TTS_FEATURE`): a hub told nothing offers no thread
//! its tools and takes none of its commands from one, however they are sent;
//! the member's own are his; a hub told to offer it does.
//!
//! Run with `cargo test -p pill-hub --test media tts::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::tts::HUB_TTS_FEATURE;
use pill_proto::wire::{HubFrame, NodeFrame};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(20);
const T0: i64 = 1_900_000_000_000;
const NOT_OFFERED: &str = "does not offer hub-served Read aloud";

/// A hub told `features` (`PILL_HUB_FEATURES`), and a thread of the member's
/// own at its turn on his message.
struct Home {
    _scratch: Scratch,
    hub: pill_hub::Hub,
    client: Client,
    node: StandIn,
    thread: String,
    calls: usize,
}

impl Home {
    async fn start(name: &str, features: Option<&str>) -> Home {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = std::sync::Arc::new(pill_hub::ManualClock::at(T0));
        let mut config = pill_hub::Config::at(&data);
        config.tick_ms = 50;
        config.features_override = features.map(str::to_owned);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = pill_hub::Hub::start(config, clock).await.unwrap();
        let machine: pill_proto::NodeId = pill_proto::IdGen::new().id(1);
        let key = "the-key-this-node-was-given";
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        client.done("node.pair", json!({ "id": machine, "name": "Studio", "public_key": pill_hub::keys::digest(key) }));
        client.harness("a-harness");
        let mut node = match StandIn::hello_os(&format!("ws://{}", hub.node_address()), machine.as_str(), key, &[], "Ubuntu 24.04").await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        wait("its system on its row", QUICK, || (client.get("row", json!({ "kind": "node", "id": machine }))["row"]["os"] == "Ubuntu 24.04").then_some(()));
        let thread = client.created("thread.create", json!({ "title": "Read to me", "harness": "a-harness" }));
        let id = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
        let turn = node
            .until("its turn", |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.clone()),
                _ => None,
            })
            .await;
        node.applied(&turn.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
        node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;
        Home { _scratch: scratch, hub, client, node, thread, calls: 0 }
    }

    async fn call(&mut self, tool: &str, arguments: Value) -> Result<String, String> {
        self.calls += 1;
        let call = format!("c{}", self.calls);
        self.node.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: call.clone(), thread: thread_id(&self.thread), tool: tool.into(), arguments, at: now_ms() })).await;
        let result = self
            .node
            .until("the tool's result", |frame| match frame {
                HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
                _ => None,
            })
            .await;
        result.error.map_or(Ok(result.content), Err)
    }

    fn voice(&mut self) -> Value {
        self.client.get("row", json!({ "kind": "tts", "id": "tts" }))["row"]["api_voice"].clone()
    }
}

/// Told nothing, no tool of it is found, and each is refused however a
/// thread sends it, so the member is never asked. His own command is his.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_read_aloud_offers_no_thread_its_tools() {
    let mut home = Home::start("tts-dark", None).await;
    assert!(!home.hub.way.offers_feature(HUB_TTS_FEATURE));
    let found = home.call("tool_find", json!({ "query": "download a voice model to read replies aloud" })).await.unwrap();
    assert!(pill_hub::tools::TTS_TOOLS.iter().all(|tool| !found.contains(tool)), "{found}");
    let (voice, model) = (json!({ "api_voice": "nova" }), json!({ "model_id": "kokoro-82m" }));
    let each = [("tts.set_config", &voice), ("tts.local_model_download", &model), ("tts.local_model_remove", &model)];
    for (command, args) in each {
        let tool = command.replace('.', "_");
        for (called, args) in [(tool.as_str(), args.clone()), ("tool_run", json!({ "name": tool, "args": args }))] {
            let refused = home.call(called, args).await.unwrap_err();
            assert!(refused.contains(NOT_OFFERED), "{called} {tool}: {refused}");
        }
    }
    let mut socket = connect_thread(&home.hub, &thread_id(&home.thread), T0);
    for (command, args) in each {
        let refused = socket.cmd(command, args.clone()).unwrap_err();
        assert!(refused.to_string().contains(NOT_OFFERED), "{command}: {refused}");
    }
    assert_ne!(home.voice(), "nova");
    home.client.done("tts.set_config", voice);
    assert_eq!(home.voice(), "nova");
    home.hub.stop().await;
}

/// A key pasted with a change is refused until the hub keeps read aloud's
/// keys, from the member's own line and from a thread's, whether the hub
/// offers read aloud or not: nothing of the change is applied, and the
/// refusal never says the key. Without the key, it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pasted_key_is_refused_never_dropped() {
    for features in [None, Some(HUB_TTS_FEATURE)] {
        let mut home = Home::start("tts-key", features).await;
        let change = json!({ "mode": "api", "provider": "openai", "api_model": "tts-1", "api_voice": "nova", "key_ref": "tts:openai" });
        let mut keyed = change.clone();
        keyed["key"] = json!("sk-pasted-0123");
        let refused = home.client.cmd("tts.set_config", keyed.clone()).unwrap_err().to_string();
        assert!(refused.contains("keeps no key for read aloud yet") && !refused.contains("sk-pasted"), "{features:?}: {refused}");
        assert_ne!(home.voice(), "nova", "{features:?}: nothing applied");
        let mut socket = connect_thread(&home.hub, &thread_id(&home.thread), T0);
        let refused = socket.cmd("tts.set_config", keyed).unwrap_err().to_string();
        assert!(!refused.contains("sk-pasted"), "{features:?}: {refused}");
        assert!(refused.contains(if features.is_some() { "keeps no key for read aloud yet" } else { NOT_OFFERED }), "{features:?}: {refused}");
        assert_ne!(home.voice(), "nova", "{features:?}: nothing applied");
        home.client.done("tts.set_config", change);
        assert_eq!(home.voice(), "nova");
        home.hub.stop().await;
    }
}

/// Told to offer it by name, its tools are found and a thread's command is
/// taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_told_to_offer_read_aloud_offers_its_tools() {
    let mut home = Home::start("tts-lit", Some(HUB_TTS_FEATURE)).await;
    assert!(home.hub.way.offers_feature(HUB_TTS_FEATURE));
    let found = home.call("tool_find", json!({ "query": "download a voice model to read replies aloud" })).await.unwrap();
    assert!(found.contains("tts_local_model_download"), "{found}");
    let mut socket = connect_thread(&home.hub, &thread_id(&home.thread), T0);
    socket.cmd("tts.set_config", json!({ "api_voice": "nova" })).unwrap();
    home.hub.stop().await;
}
