//! Read aloud as the hub serves it, while it is hidden
//! (`pill_proto::tts::HUB_TTS_FEATURE`): a hub told nothing offers no thread
//! its tools and takes none of its commands from one, however they are sent;
//! the member's own are his; a hub told to offer it does.
//!
//! And what it does where it is offered: a provider's key kept by the hub, a
//! text spoken by a stand-in runner or provider over a client's own line and
//! to no other, called off and gone with its line, its models and runners
//! downloaded and moved with the hub.
//!
//! Run with `cargo test -p pill-hub --test media tts::`.

use crate::common;

use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_proto::client::{ClientFrame, FeedFrame, TtsChunk};
use pill_proto::tts::{HUB_TTS_FEATURE, TTS_CHUNK_MOST};
use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{Actor, MemberId};
use pill_record::RecordStore as _;
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use crate::dictation::{json_answer, start_hub, Answer, Standin};

const QUICK: Duration = Duration::from_secs(20);
const T0: i64 = 1_900_000_000_000;
const NOT_OFFERED: &str = "does not offer hub-served Read aloud";

/// A hub told `features` (`PILL_HUB_FEATURES`), and a thread of the member's
/// own at its turn on his message.
struct Home {
    _scratch: Scratch,
    hub: pill_hub::Hub,
    owner: MemberId,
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
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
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
        Home { _scratch: scratch, hub, owner, client, node, thread, calls: 0 }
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

/// A key the member pastes is kept by the hub under `tts:`, from a tool's
/// call and from a client's line, whether the hub offers read aloud or not:
/// in no event, row, answer or log. A thread's is refused, and never says
/// it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pasted_key_is_the_hubs_to_keep_and_the_members_alone_to_paste() {
    const KEY: &str = "sk-pasted-0123";
    for features in [None, Some(HUB_TTS_FEATURE)] {
        let mut home = Home::start("tts-key", features).await;
        let change = json!({ "mode": "api", "provider": "openai", "api_model": "tts-1", "api_voice": "nova", "key": KEY });
        let mut socket = connect_thread(&home.hub, &thread_id(&home.thread), T0);
        let refused = socket.cmd("tts.set_config", change.clone()).unwrap_err().to_string();
        // Where it is not offered a thread's command is refused before that.
        let why = if features.is_some() { "never sends a key's value" } else { NOT_OFFERED };
        assert!(refused.contains(why) && !refused.contains("sk-pasted"), "{features:?}: {refused}");
        assert_ne!(home.voice(), "nova", "{features:?}: nothing applied");
        assert!(home.hub.keys.test_secret("tts:openai").is_none());

        home.client.done("tts.set_config", change);
        assert_eq!(home.voice(), "nova");
        assert_eq!(home.hub.keys.test_secret("tts:openai").unwrap().0, KEY);
        let row = home.client.get("row", json!({ "kind": "tts", "id": "tts" }))["row"].clone();
        assert_eq!(row["key_ref"], "tts:openai");
        let owner = Actor::Member { member: home.owner.clone() };
        let typed: pill_proto::Command = serde_json::from_value(json!({ "name": "tts.set_config", "args": { "provider": "custom", "base_url": "https://speech.example/v1", "key": "sk-pasted-line" } })).unwrap();
        home.hub.way.apply(pill_proto::Envelope::new("from-the-line", owner, typed.clone())).await.unwrap();
        assert_eq!(home.hub.keys.test_secret("tts:custom").unwrap().0, "sk-pasted-line");
        assert_eq!(home.hub.keys.test_secret("tts:openai").unwrap().0, KEY, "the other's stays");
        let thread = Actor::Thread { thread: thread_id(&home.thread) };
        assert!(home.hub.way.apply(pill_proto::Envelope::new("from-a-thread", thread, typed)).await.is_err());
        let kept = home.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
        assert!(!serde_json::to_string(&kept).unwrap().contains("sk-pasted"), "a pasted key in the events");
        home.hub.stop().await;
    }
}

/// A change refused gives back the key kept before it, or lets a new one
/// go; a name not kept, or not read aloud's, is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_change_keeps_the_key_that_was_kept() {
    let h = start_hub("tts-key-back").await;
    let secret = |name: &str| h.hub.keys.test_secret(name).map(|(value, _)| value);
    h.done("tts.set_config", json!({ "mode": "api", "provider": "openai", "api_model": "tts-1", "key": "sk-first" })).await;
    assert_eq!(secret("tts:openai").as_deref(), Some("sk-first"));
    for refused in [
        json!({ "base_url": "http://example.com/v1", "key_ref": "tts:openai", "key": "sk-second" }),
        json!({ "provider": "elevenlabs", "base_url": "http://example.com/v1", "key": "sk-eleven" }),
        json!({ "key_ref": "tts:never-kept" }),
        json!({ "key_ref": "dictation:openai" }),
        json!({ "key_ref": "api:openai", "key": "sk-third" }),
        json!({ "mode": "local", "local_model": "kokoro-82m", "key": "sk-fourth" }),
    ] {
        assert!(h.send("tts.set_config", refused.clone()).await.is_err(), "{refused}");
        assert_eq!(secret("tts:openai").as_deref(), Some("sk-first"), "{refused}");
        assert_eq!(h.hub.keys.secret_names().iter().filter(|(name, _)| name.starts_with("tts:")).count(), 1, "{refused}");
    }
    h.hub.stop().await;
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

/// Told nothing, its status is no thread's to read; told to offer it, it is,
/// saying what each model is and never a key, with a password in the
/// provider's address cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_how_read_aloud_stands_where_it_is_offered() {
    for features in [None, Some(HUB_TTS_FEATURE)] {
        let mut home = Home::start("tts-status", features).await;
        home.client.done("tts.set_config", json!({ "mode": "api", "provider": "custom", "base_url": "https://me:hunter2@speech.example/v1", "api_model": "tts-1", "key": "sk-status-1" }));
        for (tool, args) in [("tts_status", json!({})), ("tool_run", json!({ "name": "tts_status", "args": {} }))] {
            let said = home.call(tool, args).await;
            let Some(_) = features else {
                assert!(said.unwrap_err().contains(NOT_OFFERED), "{tool}");
                continue;
            };
            let said = said.unwrap();
            assert!(!said.contains("sk-status-1") && !said.contains("hunter2"), "{said}");
            let status: Value = serde_json::from_str(&said).unwrap();
            assert_eq!((&status["configured"], &status["key_present"], &status["config"]["key_ref"]), (&json!(true), &json!(true), &json!("tts:custom")), "{said}");
            assert_eq!(status["catalog"].as_array().unwrap().len(), 3);
        }
        home.hub.stop().await;
    }
}

/// How dictation stands is a thread's to read with the password in the
/// provider's address cut, as read aloud's is; the member reads it whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_how_dictation_stands_without_the_password_in_its_address() {
    const ADDRESS: &str = "https://me:hunter2@speech.example/v1";
    let mut home = Home::start("dictation-status-address", None).await;
    home.client.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": ADDRESS, "wire_format": "audio_transcriptions", "model": "whisper-1" }));
    let said = home.call("dictation_status", json!({})).await.unwrap();
    assert!(!said.contains("hunter2"), "{said}");
    let status: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(status["transcription"]["base_url"], "https://***@speech.example/v1", "{said}");
    let with = pill_hub::registry::ReadWith { now: 0, transcripts: None, past: None, places: Some(&home.hub.places), way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let own = Box::pin(pill_hub::board::read(&home.hub.record, &with, &Actor::Member { member: home.owner.clone() }, "dictation.status", json!({}))).await.unwrap();
    assert_eq!(own["transcription"]["base_url"], ADDRESS);
    home.hub.stop().await;
}

// ------------------------------------------------------- over a line

/// As little of a client as a test needs: it dials the feed, says hello,
/// and reads what it is sent. Once it is paired, settings are changed from it
/// and no longer from the hub's own machine.
struct Phone {
    token: String,
    calls: u64,
    line: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
}

impl Phone {
    /// The member's first device, paired.
    async fn dial(hub: &HubProcess) -> Phone {
        let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
        Phone::dial_as(hub, token).await
    }

    /// Another line of the same device's.
    #[cfg(unix)]
    async fn beside(&self, hub: &HubProcess) -> Phone {
        Phone::dial_as(hub, self.token.clone()).await
    }

    async fn dial_as(hub: &HubProcess, token: String) -> Phone {
        let address = hub.client().get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut phone = Phone { token, calls: 0, line };
        phone.say(json!({ "t": "hello", "token": phone.token })).await;
        phone
    }

    /// A command of the member's from this device, done.
    async fn done(&mut self, name: &str, args: Value) {
        self.calls += 1;
        self.say(json!({ "t": "cmd", "id": format!("phone-{}", self.calls), "name": name, "args": args })).await;
        loop {
            match self.frame().await {
                FeedFrame::Done(_) => return,
                FeedFrame::Refused(refused) => panic!("`{name}` was refused: {refused:?}"),
                _ => continue,
            }
        }
    }

    async fn say(&mut self, frame: Value) {
        let frame: ClientFrame = serde_json::from_value(frame).expect("a client's frame");
        self.line.send(Message::Binary(encode(&frame, Packing::default()).to_vec())).await.expect("the frame is sent");
    }

    async fn speak(&mut self, req: u64, session: &str, text: &str, more: Value) {
        let mut ask = json!({ "t": "get", "req": req, "what": "tts_speak", "session_id": session, "text": text });
        ask.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
        self.say(ask).await;
    }

    async fn frame(&mut self) -> FeedFrame {
        loop {
            match tokio::time::timeout(QUICK, self.line.next()).await.expect("a frame in time").expect("the line stays open") {
                Ok(Message::Binary(bytes)) => return decode(&bytes, 64 << 20).expect("a frame of the feed's"),
                Ok(_) => continue,
                Err(err) => panic!("the line broke: {err}"),
            }
        }
    }

    /// The next frame of read aloud's, or an answer to a request of it.
    async fn next(&mut self) -> FeedFrame {
        loop {
            match self.frame().await {
                frame @ (FeedFrame::TtsStarted(_) | FeedFrame::TtsChunk(_) | FeedFrame::TtsEnd(_) | FeedFrame::TtsError(_) | FeedFrame::TtsStatus(_) | FeedFrame::Failed(_) | FeedFrame::Got(_)) => return frame,
                _ => continue,
            }
        }
    }

    /// A session's audio, to its end: what each piece held, or why it ended.
    async fn hear(&mut self, session: &str) -> Result<Vec<(TtsChunk, Vec<u8>)>, String> {
        let mut heard = Vec::new();
        loop {
            match self.next().await {
                FeedFrame::TtsStarted(_) => {}
                FeedFrame::TtsChunk(chunk) => {
                    assert_eq!((chunk.session_id.as_str(), chunk.seq as usize), (session, heard.len()), "in order, with no gap");
                    let audio = pill_hub::pictures::base64_decode(&chunk.audio_base64).unwrap();
                    assert!(audio.len() <= TTS_CHUNK_MOST && audio.len().is_multiple_of(2) && !audio.is_empty(), "{}", audio.len());
                    heard.push((chunk, audio));
                }
                FeedFrame::TtsEnd(end) => {
                    assert_eq!(end.session_id, session);
                    return Ok(heard);
                }
                FeedFrame::TtsError(error) => return Err(error.error),
                other => panic!("{other:?}"),
            }
        }
    }

    /// That nothing of read aloud's comes for a while: a request answered
    /// with nothing before it.
    #[cfg(unix)]
    async fn hears_nothing(&mut self, req: u64) {
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.say(json!({ "t": "get", "req": req, "what": "tts_cancel", "session_id": "nothing-of-mine" })).await;
        match self.next().await {
            FeedFrame::Got(got) if got.req == req => {}
            other => panic!("{other:?}"),
        }
    }
}

/// A 16-bit WAV of `samples`.
fn wav(rate: u32, samples: &[u8]) -> Vec<u8> {
    let mut made = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    made.extend(rate.to_le_bytes());
    made.extend((rate * 2).to_le_bytes());
    made.extend(b"\x02\0\x10\0data");
    made.extend((samples.len() as u32).to_le_bytes());
    made.extend(samples);
    made
}

/// Kokoro as a download leaves it, its weights a stand-in's.
fn kokoro_on_disk(data: &std::path::Path) {
    let dir = pill_hub::tts::models_dir(data).join("kokoro-82m");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("voices.bin"), b"voices").unwrap();
    std::fs::write(dir.join("model.json"), json!({ "id": "kokoro-82m", "runtime": "sherpa_onnx_tts", "files": [{ "name": "voices.bin", "sha256": crate::dictation::sha(b"voices"), "bytes": 6 }], "installed_at": 1 }).to_string()).unwrap();
}

const SPOKEN: &str = "Quixotic marmalade overture.";

/// A hub that offers read aloud, its local model run by `script` (with
/// `$T`, a folder of the test's).
#[cfg(unix)]
fn speaking_hub(scratch: &Scratch, script: &str) -> HubProcess {
    let path = scratch.dir.join("speak.sh");
    std::fs::write(&path, format!("T='{}'\n{script}\n", scratch.dir.display())).unwrap();
    let command = format!("sh '{}'", path.display());
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_FEATURES", HUB_TTS_FEATURE), ("PILL_LOCAL_TTS_CMD", &command), ("PILL_LOCAL_TTS_THREADS", "3")]);
    kokoro_on_disk(&hub.data);
    hub.client().done("tts.set_config", json!({ "mode": "local", "local_model": "kokoro-82m", "local_voice": "bf_emma" }));
    hub
}

/// A local runner's audio reaches the line that asked, whole, in order, no
/// piece over the bound, and no other line of the same member; it is told
/// the voice and the pace, and given the words on its stdin alone. They are
/// in no log, nor is what it printed of them.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_local_voice_is_heard_on_the_line_that_asked_and_on_no_other() {
    let scratch = Scratch::new("tts-local");
    let samples: Vec<u8> = (0..700_001u32).flat_map(|n| ((n % 30_011) as i16).to_le_bytes()).collect();
    std::fs::write(scratch.dir.join("out.wav"), wav(44_100, &samples)).unwrap();
    let hub = speaking_hub(&scratch, r#"cat > "$T/said.$$"; echo "$PILL_TTS_VOICE $PILL_TTS_SID $PILL_TTS_RATE $PILL_TTS_THREADS $PILL_TTS_RUNTIME $*" >> "$T/told"; echo "The text is: $(cat "$T/said.$$")" >&2; printf 'Progress=0.5\n'; cat "$T/out.wav"; printf 'Progress=1.0\n'"#);
    let mut phone = Phone::dial(&hub).await;
    let mut laptop = phone.beside(&hub).await;

    phone.speak(1, "s-1", SPOKEN, json!({})).await;
    let heard = phone.hear("s-1").await.unwrap();
    assert!(heard.len() >= 6, "{} pieces", heard.len());
    assert!(heard.iter().all(|(chunk, _)| (chunk.sample_rate, chunk.channels, chunk.mime_type.as_str()) == (44_100, 1, "audio/pcm")));
    assert!(heard.iter().flat_map(|(_, audio)| audio).copied().eq(samples.iter().copied()), "every sample, in order");
    phone.speak(2, "s-2", SPOKEN, json!({ "voice": "am_puck", "rate": 1.5 })).await;
    phone.hear("s-2").await.unwrap();
    laptop.hears_nothing(3).await;

    let told = std::fs::read_to_string(scratch.dir.join("told")).unwrap();
    assert_eq!(told, "bf_emma 21 1 3 sherpa_onnx_tts \nam_puck 18 1.5 3 sherpa_onnx_tts \n");
    let said = std::fs::read_dir(&scratch.dir).unwrap().map(|e| e.unwrap().path()).find(|p| p.to_string_lossy().contains("said.")).unwrap();
    assert_eq!(std::fs::read_to_string(said).unwrap(), SPOKEN);
    let log = hub.log_text();
    assert!(!log.contains("Quixotic") && !log.contains("marmalade"), "{log}");
    assert!(log.contains("tts: latency session=s-1 engine=sherpa_onnx_tts model=kokoro-82m pieces=1 bytes=1400002 "), "{log}");
}

/// What cannot be spoken is refused before anything runs: a voice the
/// catalog does not have (a runner would speak it as another), a pace or a
/// text out of bounds, an id that is none.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_model_cannot_speak_is_refused_before_it_runs() {
    let scratch = Scratch::new("tts-refused");
    let hub = speaking_hub(&scratch, r#"touch "$T/ran"; exit 7"#);
    let mut phone = Phone::dial(&hub).await;
    let long = "a ".repeat(20_000);
    for (n, (text, more, why)) in [(SPOKEN, json!({ "voice": "99" }), "not a voice"), (SPOKEN, json!({ "voice": "voice_1" }), "not a voice"), (SPOKEN, json!({ "rate": 9.0 }), "a pace is"), (" ", json!({}), "has words"), (long.as_str(), json!({}), "at most 32768")].into_iter().enumerate() {
        phone.speak(n as u64, "s", text, more).await;
        match phone.next().await {
            FeedFrame::TtsError(error) => assert!(error.req == Some(n as u64) && error.error.contains(why), "{error:?}"),
            other => panic!("{other:?}"),
        }
    }
    phone.speak(10, "not an id", SPOKEN, json!({})).await;
    assert!(matches!(phone.next().await, FeedFrame::Failed(failed) if failed.req == 10));
    assert!(!scratch.dir.join("ran").exists());
    // One that runs and fails says so, without its words.
    phone.speak(11, "s", SPOKEN, json!({})).await;
    let why = phone.hear("s").await.unwrap_err();
    assert!(why.contains("runner failed") && !why.contains("Quixotic"), "{why}");
    // Nothing to say is no error, and runs nothing more.
    std::fs::remove_file(scratch.dir.join("ran")).unwrap();
    phone.speak(12, "s", "***", json!({})).await;
    assert!(phone.hear("s").await.unwrap().is_empty());
    assert!(!scratch.dir.join("ran").exists());
}

#[cfg(unix)]
fn runs(pid: i32) -> bool {
    // A zombie waiting to be reaped runs no more.
    std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or_else(|_| cfg!(not(target_os = "linux")) && unsafe { libc::kill(pid, 0) } == 0, |stat| !stat.contains(") Z"))
}

/// Called off, or its line gone, a session's runner and what it started are
/// killed at once, nothing more of it comes, and the next has its turn.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_called_off_or_whose_line_closes_is_killed_at_once() {
    let scratch = Scratch::new("tts-cancel");
    std::fs::write(scratch.dir.join("out.wav"), wav(24_000, &[1; 400])).unwrap();
    let hub = speaking_hub(&scratch, r#"if grep -q slowly; then sleep 300 & echo "$! $$" > "$T/pids.tmp"; mv "$T/pids.tmp" "$T/pids"; wait; fi; cat "$T/out.wav""#);
    let pids = scratch.dir.join("pids");
    let started = || wait("its runner, started", QUICK, || Some(std::fs::read_to_string(&pids).ok()?.split_whitespace().map(|pid| pid.parse().unwrap()).collect::<Vec<i32>>()));
    let mut laptop = Phone::dial(&hub).await;
    for closes in [false, true] {
        let mut phone = laptop.beside(&hub).await;
        phone.speak(1, "slow", "Say this slowly.", json!({})).await;
        assert!(matches!(phone.next().await, FeedFrame::TtsStarted(_)));
        let running = started();
        assert!(running.len() == 2 && running.iter().all(|pid| runs(*pid)), "{running:?}");
        // Another line cannot call it off.
        laptop.say(json!({ "t": "get", "req": 2, "what": "tts_cancel", "session_id": "slow" })).await;
        assert!(matches!(laptop.next().await, FeedFrame::Got(_)));
        assert!(running.iter().all(|pid| runs(*pid)));
        if closes {
            drop(phone);
        } else {
            phone.say(json!({ "t": "get", "req": 3, "what": "tts_cancel", "session_id": "slow" })).await;
            assert!(matches!(phone.next().await, FeedFrame::Got(got) if got.req == 3));
            phone.hears_nothing(4).await;
        }
        wait("its runner and its child, killed", Duration::from_secs(5), || running.iter().all(|pid| !runs(*pid)).then_some(()));
        std::fs::remove_file(&pids).unwrap();
        laptop.speak(5, "next", "Quickly.", json!({})).await;
        assert_eq!(laptop.hear("next").await.unwrap().len(), 1);
    }
    wait("how each ended, said", QUICK, || (hub.log_text().matches("session=slow engine=sherpa_onnx_tts model=kokoro-82m pieces=1 bytes=0 first_ms=none").count() == 2).then_some(()));
    assert!(hub.log_text().contains("outcome=cancelled"));
}

/// A new session of a line ends the one before it, whatever its id: its
/// runner and what that started are killed at once, no word of it comes, and
/// only the new one is heard. Another line's goes on, and an ask refused for
/// what it says ends nothing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_session_of_a_line_ends_the_one_before_it_and_no_other_lines() {
    let scratch = Scratch::new("tts-supersede");
    std::fs::write(scratch.dir.join("out.wav"), wav(24_000, &[1; 400])).unwrap();
    let hub = speaking_hub(&scratch, r#"if grep -q slowly; then sleep 300 & echo "$! $$" > "$T/pids.tmp"; mv "$T/pids.tmp" "$T/pids"; wait; fi; cat "$T/out.wav""#);
    let pids = scratch.dir.join("pids");
    let mut phone = Phone::dial(&hub).await;
    for (n, second) in ["second", "first"].into_iter().enumerate() {
        let mut laptop = phone.beside(&hub).await;
        phone.speak(1, "first", "Say this slowly.", json!({})).await;
        assert!(matches!(phone.next().await, FeedFrame::TtsStarted(started) if started.req == 1));
        let running = wait("its runner, started", QUICK, || Some(std::fs::read_to_string(&pids).ok()?.split_whitespace().map(|pid| pid.parse().unwrap()).collect::<Vec<i32>>()));
        // Another line's session, live and waiting its turn behind it.
        laptop.speak(2, "theirs", "Theirs.", json!({})).await;
        assert!(matches!(laptop.next().await, FeedFrame::TtsStarted(_)));
        // None of these may be spoken, so none ends it.
        for (session, text, more) in [("other", SPOKEN, json!({ "rate": 9.0 })), ("first", " ", json!({}))] {
            phone.speak(3, session, text, more).await;
            assert!(matches!(phone.next().await, FeedFrame::TtsError(error) if error.req == Some(3)));
        }
        phone.speak(4, "not an id", SPOKEN, json!({})).await;
        assert!(matches!(phone.next().await, FeedFrame::Failed(failed) if failed.req == 4));
        assert!(running.len() == 2 && running.iter().all(|pid| runs(*pid)), "{running:?}");

        phone.speak(5, second, SPOKEN, json!({})).await;
        assert!(matches!(phone.next().await, FeedFrame::TtsStarted(started) if started.req == 5), "nothing of the one before");
        wait("the first's runner and its child, killed", Duration::from_secs(5), || running.iter().all(|pid| !runs(*pid)).then_some(()));
        assert_eq!(phone.hear(second).await.unwrap().len(), 1);
        phone.hears_nothing(6).await;
        assert_eq!(laptop.hear("theirs").await.unwrap().len(), 1);
        wait("how the first ended, said", QUICK, || (hub.log_text().matches("session=first engine=sherpa_onnx_tts model=kokoro-82m pieces=1 bytes=0 first_ms=none").count() == n + 1).then_some(()));
        std::fs::remove_file(&pids).unwrap();
    }
    // Asked for one right behind another, only the last is heard; each
    // before it is answered, and no more.
    for n in 0..20u64 {
        phone.speak(100 + n, if n % 2 == 0 { "even" } else { "same" }, SPOKEN, json!({})).await;
    }
    phone.speak(200, "last", SPOKEN, json!({})).await;
    let (mut answered, mut heard) = (std::collections::BTreeSet::new(), 0);
    loop {
        match phone.next().await {
            FeedFrame::TtsStarted(started) => assert!(answered.insert(started.req), "{started:?}"),
            FeedFrame::TtsError(error) => assert!(answered.insert(error.req.expect("an answer, not an end")), "{error:?}"),
            FeedFrame::TtsChunk(chunk) if chunk.session_id == "last" => heard += 1,
            FeedFrame::TtsEnd(end) if end.session_id == "last" => break,
            // One may have been whole before the next was asked for.
            FeedFrame::TtsChunk(_) | FeedFrame::TtsEnd(_) => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(heard, 1);
    while answered.len() < 21 {
        match phone.next().await {
            FeedFrame::TtsStarted(started) => assert!(started.req != 200 && answered.insert(started.req), "{started:?}"),
            FeedFrame::TtsError(error) => assert!(answered.insert(error.req.expect("an answer, not an end")), "{error:?}"),
            other => panic!("{other:?}"),
        }
    }
    phone.hears_nothing(300).await;
}

/// A session's end never comes before its start, however soon it ends: of a
/// text with nothing to say in it, or whose runner does not start.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_starts_before_it_ends_however_soon_it_does() {
    let scratch = Scratch::new("tts-started-first");
    let hub = speaking_hub(&scratch, "exit 7");
    let mut phone = Phone::dial(&hub).await;
    for n in 0..100u64 {
        let text = if n % 2 == 0 { "***" } else { SPOKEN };
        phone.speak(n, "s", text, json!({})).await;
        assert!(matches!(phone.next().await, FeedFrame::TtsStarted(started) if started.req == n));
        match phone.next().await {
            FeedFrame::TtsEnd(_) if n % 2 == 0 => {}
            FeedFrame::TtsError(error) if n % 2 == 1 && error.req.is_none() => {}
            other => panic!("{other:?}"),
        }
    }
}

/// One called off right behind its own ask is never spoken, whichever the
/// hub comes to first.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_called_off_as_it_is_asked_for_is_never_heard() {
    let scratch = Scratch::new("tts-cancel-race");
    std::fs::write(scratch.dir.join("out.wav"), wav(24_000, &[1; 400])).unwrap();
    let hub = speaking_hub(&scratch, r#"cat > /dev/null; sleep 0.3; cat "$T/out.wav""#);
    let mut phone = Phone::dial(&hub).await;
    for n in 0..10u64 {
        let session = format!("s-{n}");
        phone.speak(n * 2, &session, SPOKEN, json!({})).await;
        phone.say(json!({ "t": "get", "req": n * 2 + 1, "what": "tts_cancel", "session_id": session })).await;
        let answers = [phone.next().await, phone.next().await];
        assert!(answers.iter().all(|frame| matches!(frame, FeedFrame::Got(_) | FeedFrame::TtsStarted(_) | FeedFrame::TtsError(_))), "{answers:?}");
    }
    phone.hears_nothing(100).await;
    phone.speak(101, "last", SPOKEN, json!({})).await;
    assert_eq!(phone.hear("last").await.unwrap().len(), 1);
    // Asked for again under the same id, it is heard whole: the end of the
    // one called off takes nothing of it.
    for n in 0..5u64 {
        phone.speak(200 + n * 3, "again", SPOKEN, json!({})).await;
        assert!(matches!(phone.next().await, FeedFrame::TtsStarted(_)));
        phone.say(json!({ "t": "get", "req": 201 + n * 3, "what": "tts_cancel", "session_id": "again" })).await;
        assert!(matches!(phone.next().await, FeedFrame::Got(_)));
        phone.speak(202 + n * 3, "again", SPOKEN, json!({})).await;
        assert_eq!(phone.hear("again").await.unwrap().len(), 1);
    }
}

/// However many lines ask, one synthesis runs at a time, a piece of each
/// in turn: a long text holds no other up to its end.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_local_synthesis_runs_at_a_time_and_texts_take_turns() {
    let scratch = Scratch::new("tts-turns");
    std::fs::write(scratch.dir.join("out.wav"), wav(24_000, &[1; 400])).unwrap();
    let hub = speaking_hub(&scratch, r#"mkdir "$T/one" || { echo two >> "$T/two"; exit 9; }; head -c 5 >> "$T/order"; echo >> "$T/order"; sleep 0.1; cat "$T/out.wav"; rmdir "$T/one""#);
    let mut phone = Phone::dial(&hub).await;
    let mut laptop = phone.beside(&hub).await;
    let long = "Long text that goes on and on for a good while here. ".repeat(60);
    phone.speak(1, "long", &long, json!({})).await;
    assert!(matches!(phone.next().await, FeedFrame::TtsStarted(_)));
    laptop.speak(1, "short", "Short one.", json!({})).await;
    assert_eq!(laptop.hear("short").await.unwrap().len(), 1);
    assert!(phone.hear("long").await.unwrap().len() >= 4);
    assert!(!scratch.dir.join("two").exists());
    let order = std::fs::read_to_string(scratch.dir.join("order")).unwrap();
    assert_ne!(order.lines().last(), Some("Short"), "{order}");
}

/// A hub that does not offer it speaks nothing and says so, its status too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_it_speaks_to_no_client() {
    let scratch = Scratch::new("tts-dark-line");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_LOCAL_TTS_CMD", "true")]);
    kokoro_on_disk(&hub.data);
    hub.client().done("tts.set_config", json!({ "mode": "local", "local_model": "kokoro-82m" }));
    let mut phone = Phone::dial(&hub).await;
    for what in [json!({ "what": "tts_status" }), json!({ "what": "tts_speak", "session_id": "s", "text": SPOKEN }), json!({ "what": "tts_cancel", "session_id": "s" }), json!({ "what": "read", "name": "tts.status", "args": {} })] {
        let mut ask = json!({ "t": "get", "req": 1 });
        ask.as_object_mut().unwrap().extend(what.as_object().cloned().unwrap());
        phone.say(ask).await;
        match phone.next().await {
            FeedFrame::Failed(failed) => assert!(failed.reason.contains(NOT_OFFERED), "{what}: {}", failed.reason),
            other => panic!("{what}: {other:?}"),
        }
    }
    assert!(!hub.log_text().contains("tts: latency"));
}

// ------------------------------------------------------------ providers

/// Each cloud format is asked as its provider takes it, with the kept key
/// and a voice that stays one segment of the address; its audio is heard
/// whole. The words and the key are in no log and no error, whatever the
/// provider says, and follow no redirect.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_cloud_format_is_heard_and_words_and_key_go_nowhere_else() {
    const KEY: &str = "sk-cloud-0123456789";
    let samples: Vec<u8> = (0..300_000u32).flat_map(|n| ((n % 20_011) as i16).to_le_bytes()).collect();
    let elsewhere = Standin::start(|_| json_answer(200, json!({})));
    let (audio, away) = (samples.clone(), format!("{}/stolen", elsewhere.url()));
    let provider = Standin::start(move |seen| {
        let body = seen.json();
        let typed = |kind: &str, body: Vec<u8>| Answer { status: 200, headers: vec![("content-type".into(), kind.into())], body, wait: Duration::ZERO };
        match seen.path.as_str() {
            "/v1/audio/speech" if body["model"] == "moved" => Answer { status: 307, headers: vec![("location".into(), away.clone())], body: vec![], wait: Duration::ZERO },
            "/v1/audio/speech" if body["model"] == "echo" => json_answer(400, json!({ "error": { "message": format!("no: {} for {}", body["input"].as_str().unwrap(), seen.header("authorization").unwrap()) } })),
            "/v1/audio/speech" if body["model"] == "mp3" => typed("audio/mpeg", b"ID3 not a wav".to_vec()),
            "/v1/audio/speech" if seen.header("authorization") == Some(&format!("Bearer {KEY}")) && body["voice"] == "nova" && body["input"] == SPOKEN => {
                // Begun before its size was known.
                let mut wav = wav(24_000, &audio);
                wav[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
                typed("audio/wav", wav)
            }
            "/v1/text-to-speech/en%2BWavenet%28F%29/stream?output_format=pcm_24000" if seen.header("xi-api-key") == Some(KEY) && body["text"] == SPOKEN && body["model_id"] == "eleven_v3" => typed("audio/pcm", audio.clone()),
            _ => json_answer(401, json!({ "error": { "message": "no such voice" } })),
        }
    });
    let scratch = Scratch::new("tts-cloud");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_FEATURES", HUB_TTS_FEATURE)]);
    let mut phone = Phone::dial(&hub).await;
    let address = format!("{}/v1", provider.url());
    phone.done("tts.set_config", json!({ "mode": "api", "provider": "openai", "base_url": address, "api_model": "tts-1", "api_voice": "nova", "key": KEY })).await;
    phone.say(json!({ "t": "get", "req": 1, "what": "tts_status" })).await;
    match phone.next().await {
        FeedFrame::TtsStatus(got) => assert!(got.status.configured && got.status.key_present),
        other => panic!("{other:?}"),
    }
    let whole = |heard: Vec<(TtsChunk, Vec<u8>)>| heard.into_iter().flat_map(|(chunk, audio)| {
        assert_eq!((chunk.sample_rate, chunk.channels), (24_000, 1));
        audio
    }).collect::<Vec<u8>>();
    phone.speak(2, "open", SPOKEN, json!({})).await;
    assert!(whole(phone.hear("open").await.unwrap()) == samples);

    phone.done("tts.set_config", json!({ "provider": "elevenlabs", "base_url": address, "api_model": "eleven_v3", "api_voice": "other", "key_ref": "tts:openai" })).await;
    phone.speak(3, "eleven", SPOKEN, json!({ "voice": "en+Wavenet(F)" })).await;
    assert!(whole(phone.hear("eleven").await.unwrap()) == samples);
    phone.speak(4, "odd", SPOKEN, json!({ "voice": "../../v1/user" })).await;
    assert!(phone.hear("odd").await.unwrap_err().contains("not a voice"));
    phone.speak(5, "unknown", SPOKEN, json!({})).await;
    assert!(phone.hear("unknown").await.unwrap_err().ends_with("refused it (401): no such voice"));

    phone.done("tts.set_config", json!({ "provider": "openai", "base_url": address, "wire_format": "openai_speech", "key_ref": "tts:openai" })).await;
    for (req, model, why) in [(6, "moved", "(307)"), (7, "echo", "refused it (400)"), (8, "mp3", "no audio the hub reads")] {
        phone.done("tts.set_config", json!({ "api_model": model })).await;
        phone.speak(req, model, SPOKEN, json!({})).await;
        let said = phone.hear(model).await.unwrap_err();
        assert!(said.contains(why) && !said.contains("marmalade") && !said.contains("sk-cloud"), "{said}");
    }
    assert!(elsewhere.seen("/").is_empty(), "a redirect was followed");
    // A key no longer kept: said, and nothing is sent without it.
    let asked = provider.seen("/").len();
    phone.done("tts.set_config", json!({ "key_ref": "" })).await;
    phone.speak(9, "keyless", SPOKEN, json!({})).await;
    let _ = phone.hear("keyless").await;
    assert!(provider.seen("/").iter().skip(asked).all(|seen| seen.header("authorization").is_none()));
    let log = hub.log_text();
    assert!(!log.contains("marmalade") && !log.contains("sk-cloud"), "{log}");
    assert!(log.contains("engine=openai_speech model=tts-1 pieces=1 bytes=600000 ") && log.contains("engine=elevenlabs model=eleven_v3"), "{log}");
}

// ------------------------------------------------- downloads and a move

#[cfg(unix)]
mod downloads {
    use super::*;
    use crate::dictation::{raw_entry, sha, Hubbed, MASTER};
    use pill_hub::tts::{models_dir, Tts};
    use pill_hub::tts_runners::{runner_dir, Host};
    use pill_proto::dictation::{ArchiveFormat, LocalModelState, RunnerState};
    use pill_proto::tts::*;
    use std::io::Write as _;
    use std::sync::Arc;

    fn tar_gz(entries: &[(&str, tar::EntryType, Option<&str>, &[u8])]) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for (name, kind, link, data) in entries {
            raw_entry(&mut b, name, *kind, *link, 0o644, data);
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&b.into_inner().unwrap()).unwrap();
        gz.finish().unwrap()
    }

    /// Stand-ins for a runner, and for a model of two files, one of them
    /// taken out of an archive, served by `files`.
    struct Served {
        files: Standin,
        runner: Vec<u8>,
        rules: Vec<u8>,
        linked: Vec<u8>,
    }

    const RULES: &[u8] = b"stand-in rules";
    const WEIGHTS: &[u8] = b"stand-in weights";

    fn served() -> Served {
        // Speaks only the pinned runner's own flags, its words last.
        let script = b"#!/bin/sh\nfor a in \"$@\"; do last=\"$a\"; done\ncase \"$*\" in --help) exit 0;; *--kokoro-model=*model.int8.onnx*--sid=3*--output-filename=/dev/stdout*) ;; *) exit 2;; esac\n[ \"$last\" = ' -5 degrees.' ] || exit 3\nprintf 'RIFF\\0\\0\\0\\0WAVEfmt \\020\\0\\0\\0\\001\\0\\001\\0\\300\\135\\0\\0\\200\\273\\0\\0\\002\\0\\020\\0data\\004\\0\\0\\0abcd'\n";
        let runner = tar_gz(&[("rel/bin/sherpa-onnx-offline-tts", tar::EntryType::Regular, None, script), ("rel/../escaped", tar::EntryType::Regular, None, b"evil")]);
        let rules = tar_gz(&[("tn/english_tn.fst", tar::EntryType::Regular, None, RULES), ("../english_tn.fst", tar::EntryType::Regular, None, b"evil"), ("tn/other", tar::EntryType::Regular, None, b"not wanted")]);
        let linked = tar_gz(&[("tn/english_tn.fst", tar::EntryType::Symlink, Some("/etc/passwd"), b"")]);
        let (a, b, c) = (runner.clone(), rules.clone(), linked.clone());
        let files = Standin::start(move |seen| {
            let whole = |body: &[u8]| Answer { status: 200, headers: vec![], body: body.to_vec(), wait: Duration::ZERO };
            match seen.path.as_str() {
                "/runner" => whole(&a),
                "/rules" => whole(&b),
                "/linked" => whole(&c),
                "/weights" => whole(WEIGHTS),
                _ => json_answer(404, json!({})),
            }
        });
        Served { files, runner, rules, linked }
    }

    impl Served {
        fn kokoro(&self) -> TtsLocalModel {
            let at = self.files.url();
            TtsLocalModel {
                files: vec![
                    TtsModelFile { name: "model.int8.onnx".into(), url: format!("{at}/weights"), sha256: sha(WEIGHTS), bytes: WEIGHTS.len() as u64, unpack: None },
                    TtsModelFile { name: "voices.bin".into(), url: format!("{at}/weights"), sha256: sha(WEIGHTS), bytes: WEIGHTS.len() as u64, unpack: None },
                    self.unpacked("/rules", &self.rules, sha(RULES)),
                ],
                ..tts_model("kokoro-82m").unwrap()
            }
        }
        fn unpacked(&self, path: &str, archive: &[u8], sum: String) -> TtsModelFile {
            let unpack = TtsUnpack { format: ArchiveFormat::TarGz, path: "tn/english_tn.fst".into(), sha256: sum, bytes: RULES.len() as u64 };
            TtsModelFile { name: "english_tn.fst".into(), url: format!("{}{path}", self.files.url()), sha256: sha(archive), bytes: archive.len() as u64, unpack: Some(unpack) }
        }
        fn pin(&self, sum: String) -> TtsRunnerArchive {
            TtsRunnerArchive {
                runtime: TtsRuntime::SherpaOnnxTts,
                os: std::env::consts::OS.into(),
                arch: std::env::consts::ARCH.into(),
                version: "test".into(),
                url: format!("{}/runner", self.files.url()),
                sha256: sum,
                bytes: self.runner.len() as u64,
                format: ArchiveFormat::TarGz,
                root: "rel".into(),
                binary: "bin/sherpa-onnx-offline-tts".into(),
                extra_binaries: vec![],
                libs: vec![],
                min_glibc: String::new(),
                min_macos: String::new(),
                cpu_level: String::new(),
            }
        }
        fn tts(&self, h: &Hubbed, catalog: Vec<TtsLocalModel>, pin: TtsRunnerArchive, host: Host) -> Arc<Tts> {
            Tts::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], catalog, vec![pin], host, None)
        }
    }

    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).map(|dir| dir.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        names.sort();
        names
    }

    async fn item(tts: &Tts, id: &str) -> TtsCatalogItem {
        tts.status().await.unwrap().catalog.into_iter().find(|item| item.id == id).unwrap()
    }

    /// A model the member asks for comes with its runner, each checked, its
    /// archived file taken out alone, and is used once both are there; it
    /// speaks with the runner's own flags. In use it stays; then it goes.
    /// Nothing of dictation's is touched.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_model_comes_with_its_runner_is_used_and_goes() {
        let h = start_hub("tts-download").await;
        let served = served();
        let tts = served.tts(&h, vec![served.kokoro()], served.pin(sha(&served.runner)), Host::default());
        let before = item(&tts, "kokoro-82m").await;
        assert_eq!((before.state, before.runner), (LocalModelState::NotInstalled, RunnerState::AutoInstallable));
        let following = tts.clone().follow().await;
        h.done("tts.local_model_download", json!({ "model_id": "kokoro-82m", "activate": true })).await;
        let used = || async { tts.row().await.unwrap().config.mode == TtsMode::Local };
        for _ in 0..400 {
            if used().await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let now = item(&tts, "kokoro-82m").await;
        assert!(now.active && now.state == LocalModelState::Installed && now.runner == RunnerState::Available, "{now:?}");
        let dir = models_dir(&h.data).join("kokoro-82m");
        assert_eq!(names(&dir), ["english_tn.fst", "model.int8.onnx", "model.json", "voices.bin"]);
        assert_eq!(std::fs::read(dir.join("english_tn.fst")).unwrap(), RULES);
        assert_eq!(names(&runner_dir(&h.data, TtsRuntime::SherpaOnnxTts)), ["bin", "runner.json"]);
        assert!(!h.data.join("dictation").join("runners").join("sherpa_onnx_tts").exists());

        // Spoken by the runner installed, to a line of the test's own.
        let lines = Heard::default();
        tts.set_lines(lines.clone());
        let ask = async |req: u64, text: &str| {
            tts.arrived(7, req, "s", text, None);
            let answer = tts.speak(pill_hub::tts::Speak { line: 7, req, session_id: "s".into(), text: text.into(), voice: Some("af_heart".into()), rate: None }).await.unwrap();
            assert!(matches!(answer, FeedFrame::TtsStarted(_)), "{answer:?}");
        };
        ask(1, "-5 degrees").await;
        tts.answered(7, 1, true);
        wait("it is spoken", QUICK, || (tts.speaking() == 0 && lines.0.lock().unwrap().len() == 2).then_some(()));
        let heard = lines.0.lock().unwrap().clone();
        assert!(matches!(&heard[0], (7, FeedFrame::TtsChunk(chunk)) if chunk.audio_base64 == "YWJjZA==" && chunk.sample_rate == 24_000), "{heard:?}");
        assert!(matches!(&heard[1], (7, FeedFrame::TtsEnd(_))), "{heard:?}");

        // Nothing of a session is sent until its answer is on its way, not
        // even the end of one with nothing to say, or whose runner is gone;
        // and nothing ever where the line ended first.
        let binary = runner_dir(&h.data, TtsRuntime::SherpaOnnxTts).join("bin").join("sherpa-onnx-offline-tts");
        let aside = h.data.join("runner-aside");
        for (req, text, sent, gone) in [(2, "***", true, false), (3, "Hello.", true, true), (4, "***", false, false)] {
            lines.0.lock().unwrap().clear();
            ask(req, text).await;
            if gone {
                std::fs::rename(&binary, &aside).unwrap();
            }
            tts.answered(7, req + 100, true);
            tokio::time::sleep(Duration::from_millis(150)).await;
            assert!(tts.speaking() == 1 && lines.0.lock().unwrap().is_empty(), "{text}: {:?}", lines.0.lock().unwrap());
            tts.answered(7, req, sent);
            wait("it ends", QUICK, || (tts.speaking() == 0).then_some(()));
            let told = lines.0.lock().unwrap().clone();
            match told.as_slice() {
                [(7, FeedFrame::TtsEnd(_))] if sent && !gone => {}
                [(7, FeedFrame::TtsError(error))] if gone => assert!(error.req.is_none() && error.error.contains("runner is gone"), "{error:?}"),
                [] if !sent => {}
                other => panic!("{text}: {other:?}"),
            }
            if gone {
                std::fs::rename(&aside, &binary).unwrap();
            }
        }

        assert!(h.send("tts.local_model_remove", json!({ "model_id": "kokoro-82m" })).await.is_err(), "in use");
        h.done("tts.set_config", json!({ "mode": "device" })).await;
        h.done("tts.local_model_remove", json!({ "model_id": "kokoro-82m" })).await;
        wait("its folder, gone", QUICK, || (!dir.exists()).then_some(()));
        following.abort();
        h.hub.stop().await;
    }

    /// Lines of a test's own: every frame, by its line.
    #[derive(Clone, Default)]
    struct Heard(Arc<std::sync::Mutex<Vec<(u64, FeedFrame)>>>);

    impl pill_hub::terminals::ToLines for Heard {
        fn to_lines(&self, lines: &[u64], frame: &FeedFrame, _bounded: bool) -> Vec<(u64, pill_sync::LinePush)> {
            self.0.lock().unwrap().extend(lines.iter().map(|line| (*line, frame.clone())));
            lines.iter().map(|line| (*line, pill_sync::LinePush::Sent)).collect()
        }
        fn to_line_wait<'a>(&'a self, line: u64, frame: &'a FeedFrame, _wait: Duration, still: &'a (dyn Fn() -> bool + Send + Sync)) -> pill_hub::terminals::Pushing<'a> {
            Box::pin(async move {
                if !still() {
                    return pill_sync::LinePush::Withdrawn;
                }
                self.0.lock().unwrap().push((line, frame.clone()));
                pill_sync::LinePush::Sent
            })
        }
    }

    /// The pinned runners and models themselves, fetched, installed and heard
    /// through the hub: some 750 MB, so only when asked for.
    ///
    /// `PILL_TEST_LIVE_TTS=1 cargo test -p pill-hub --test media the_real_voices -- --nocapture`
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_real_voices_speak() {
        if std::env::var_os("PILL_TEST_LIVE_TTS").is_none() {
            return;
        }
        let h = start_hub("tts-live").await;
        let tts = Tts::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], tts_local_catalog(), tts_runner_catalog(), Host::here(), None);
        let lines = Heard::default();
        tts.set_lines(lines.clone());
        const ENGLISH: &str = "-5 degrees today. That's $3, and it is nearly done! Is everything ready?";
        /// The voice, what it says, and its pace.
        type Said = (&'static str, &'static str, f32);
        let spoken: [(&str, &[Said]); 3] = [
            ("phonon-31m-en", &[("default", ENGLISH, 1.0), ("maeve", ENGLISH, 1.3), ("hugh", ENGLISH, 0.8)]),
            ("supertonic-3", &[("voice_1", ENGLISH, 1.0), ("voice_10", "مرحبا بالعالم", 1.0), ("voice_3", "Bonjour tout le monde", 2.0)]),
            ("kokoro-82m", &[("af_heart", ENGLISH, 1.0), ("bf_emma", ENGLISH, 1.5), ("zf_xiaobei", "你好，世界。今天是5月3日。", 1.0)]),
        ];
        for (id, voices) in spoken {
            tts.start_download(id, None).unwrap();
            assert!(tts.settled(Duration::from_secs(1_500)).await);
            let installed = item(&tts, id).await;
            assert_eq!((installed.state, installed.runner), (LocalModelState::Installed, RunnerState::Available), "{installed:?}");
            h.done("tts.set_config", json!({ "mode": "local", "local_model": id })).await;
            for (n, (voice, text, rate)) in voices.iter().enumerate() {
                lines.0.lock().unwrap().clear();
                let session = format!("{id}-{n}");
                tts.arrived(1, n as u64, &session, text, Some(*rate));
                tts.speak(pill_hub::tts::Speak { line: 1, req: n as u64, session_id: session.clone(), text: (*text).into(), voice: Some((*voice).into()), rate: Some(*rate) }).await.unwrap();
                tts.answered(1, n as u64, true);
                wait("it is spoken", Duration::from_secs(300), || (tts.speaking() == 0).then_some(()));
                let heard = lines.0.lock().unwrap().clone();
                assert!(matches!(heard.last(), Some((1, FeedFrame::TtsEnd(_)))), "{session}: {:?}", heard.last());
                let rate_of = tts_model(id).unwrap().sample_rate;
                let bytes: usize = heard.iter().filter_map(|(_, frame)| if let FeedFrame::TtsChunk(chunk) = frame { assert_eq!(chunk.sample_rate, rate_of, "{session}"); Some(chunk.audio_base64.len() / 4 * 3) } else { None }).sum();
                let seconds = bytes as f64 / f64::from(rate_of * 2);
                eprintln!("{session} {voice} at {rate}: {seconds:.2} s of audio");
                assert!((0.4..30.0).contains(&seconds), "{session}: {seconds} s");
            }
        }
        h.hub.stop().await;
    }

    /// An archive's member that is not the one pinned, or a link, and a
    /// runner whose sum differs: nothing of any is kept, and why is said.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_does_not_match_its_pin_is_never_kept() {
        let h = start_hub("tts-pins").await;
        let served = served();
        for (file, why) in [(served.unpacked("/rules", &served.rules, "0".repeat(64)), "did not match its pinned checksum"), (served.unpacked("/linked", &served.linked, sha(RULES)), "not a plain file"), (served.unpacked("/rules", RULES, sha(RULES)), "larger than its pinned size")] {
            let mut model = served.kokoro();
            model.files[2] = file;
            let tts = served.tts(&h, vec![model], served.pin("0".repeat(64)), Host::default());
            tts.start_download("kokoro-82m", None).unwrap();
            assert!(tts.settled(QUICK).await);
            let item = item(&tts, "kokoro-82m").await;
            assert_eq!((item.state, item.runner), (LocalModelState::Failed, RunnerState::Failed), "{item:?}");
            assert!(item.error.as_deref().unwrap().contains(why), "{item:?}");
            assert!(item.runner_error.as_deref().unwrap().contains("did not match its pinned checksum"), "{item:?}");
            assert!(names(&models_dir(&h.data).join("kokoro-82m")).is_empty());
            assert!(names(&pill_hub::tts_runners::runners_dir(&h.data)).is_empty());
        }
        h.hub.stop().await;
    }

    /// A machine that cannot run a model's runner says why, and fetches
    /// neither.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_machine_that_cannot_run_it_says_why_and_fetches_nothing() {
        let h = start_hub("tts-unsupported").await;
        let served = served();
        let pin = TtsRunnerArchive { cpu_level: "x86-64-v3".into(), ..served.pin(sha(&served.runner)) };
        let tts = served.tts(&h, vec![served.kokoro()], pin, Host { glibc: Some((2, 39)), macos: Some((26, 0)), x86_64_v3: false });
        let said = item(&tts, "kokoro-82m").await;
        assert_eq!(said.runner, RunnerState::Missing);
        assert!(said.runner_error.as_deref().unwrap().contains("x86-64-v3"), "{said:?}");
        assert!(tts.start_download("kokoro-82m", None).unwrap_err().contains("x86-64-v3"));
        let said = item(&tts, "kokoro-82m").await;
        assert!(said.state == LocalModelState::Failed && said.error.is_some(), "{said:?}");
        assert!(served.files.seen("/").is_empty());
        h.hub.stop().await;
    }

    /// A move of the hub carries its voice models, each file's sum checked,
    /// its settings and its key, and neither a download not finished nor the
    /// runners, which are the other machine's own to install.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_move_of_the_hub_carries_its_voices_and_not_its_runners() {
        let h = start_hub("tts-move-from").await;
        let owner = Actor::Member { member: h.owner.clone() };
        kokoro_on_disk(&h.data);
        let dir = models_dir(&h.data).join("kokoro-82m");
        std::fs::write(dir.join("model.int8.onnx.3.partial"), b"not finished").unwrap();
        let runner = runner_dir(&h.data, TtsRuntime::SherpaOnnxTts);
        std::fs::create_dir_all(&runner).unwrap();
        std::fs::write(runner.join("runner.json"), b"{}").unwrap();
        h.done("tts.set_config", json!({ "mode": "api", "provider": "openai", "api_model": "tts-1", "key": "sk-moved" })).await;
        h.done("tts.set_config", json!({ "mode": "local", "local_model": "kokoro-82m" })).await;
        let moving = h.done("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } })).await;
        let token = serde_json::to_value(&moving.output).unwrap()["token"].as_str().unwrap().to_owned();
        let snapshot = h._scratch.dir.join("snapshot");
        pill_hub::mobility::export(&h.hub.record, &h.hub.keys, None, &h.data, &snapshot, &owner, Duration::from_secs(5)).await.unwrap();
        let Hubbed { hub, _scratch: scratch, .. } = h;
        hub.stop().await;
        let files: Vec<String> = pill_hub::mobility::verify(&snapshot).unwrap().iter().map(|p| p.display().to_string()).filter(|p| p.starts_with("tts/")).collect();
        assert_eq!(files.iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>(), ["tts/models/kokoro-82m/model.json", "tts/models/kokoro-82m/voices.bin"]);
        // One changed on the way is never taken.
        let voices = snapshot.join("tts/models/kokoro-82m/voices.bin");
        std::fs::write(&voices, b"voicez").unwrap();
        assert!(pill_hub::mobility::verify(&snapshot).is_err());
        std::fs::write(&voices, b"voices").unwrap();
        let there = scratch.dir.join("new").join("hub");
        pill_hub::mobility::import(&snapshot, &there, &token, pill_hub::mobility::Mode::Standalone).unwrap();
        let mut config = pill_hub::Config::at(&there);
        config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
        let moved = pill_hub::Hub::start(config, Arc::new(pill_hub::ManualClock::at(T0))).await.unwrap();
        let status = moved.places.tts.status().await.unwrap();
        assert!(status.configured && status.config.local_model == "kokoro-82m" && status.runners.is_empty(), "{status:?}");
        assert_eq!(moved.keys.test_secret("tts:openai").unwrap().0, "sk-moved");
        moved.stop().await;
    }
}
