//! Dictation on the hub, against stand-in providers: verified local model
//! downloads (a checksum that does not match keeps nothing), both cloud
//! wire formats with the vocabulary as a hint and the key on the request,
//! cleanup through an account the member has in each of its formats (and
//! the raw words kept when it fails or is slow), a channel's voice note
//! written down by the same pipeline, and no secret's value anywhere a
//! client or a thread can read.

use crate::common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::dictation::{Activation, Dictation, DictationContext, RunnerBackend, SaysBackend, Warmed, WARM_EVERY};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::dictation::{ArchiveFormat, FfmpegArchive, LocalModel, LocalModelFile, LocalModelState, LocalRuntime, RunnerState};
#[cfg(unix)]
use pill_proto::dictation::{RunnerArchive, RunnerLib};
use pill_proto::{Actor, Applied, MemberId, Rejected};
use pill_record::RecordStore as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

// ----------------------------------------------------------- stand-in

#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    pub fn has(&self, needle: &[u8]) -> bool {
        self.body.windows(needle.len()).any(|window| window == needle)
    }
    pub fn any_header_is(&self, value: &str) -> bool {
        self.headers.iter().any(|(_, v)| v == value || v == &format!("Bearer {value}"))
    }
}

pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub wait: Duration,
}

pub fn json_answer(status: u16, value: Value) -> Answer {
    Answer { status, headers: vec![("content-type".into(), "application/json".into())], body: value.to_string().into_bytes(), wait: Duration::ZERO }
}

type Answering = dyn Fn(&Seen) -> Answer + Send + Sync;

pub struct Standin {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Standin {
    pub fn start(answer: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> Standin {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let (kept, answer): (_, Arc<Answering>) = (seen.clone(), Arc::new(answer));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let (kept, answer) = (kept.clone(), answer.clone());
                std::thread::spawn(move || serve(stream, &kept, answer.as_ref()));
            }
        });
        Standin { addr, seen }
    }
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
    pub fn seen(&self, path: &str) -> Vec<Seen> {
        self.seen.lock().unwrap().iter().filter(|seen| seen.path.starts_with(path)).cloned().collect()
    }
}

fn serve(stream: std::net::TcpStream, kept: &Mutex<Vec<Seen>>, answer: &Answering) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut words = line.split_whitespace();
    let (method, path) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
    let mut headers = Vec::new();
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        let (name, value) = header.split_once(':').unwrap_or_default();
        if name.trim().eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().unwrap_or(0);
        }
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let seen = Seen { method, path, headers, body };
    let said = answer(&seen);
    kept.lock().unwrap().push(seen);
    std::thread::sleep(said.wait);
    let mut head = format!("HTTP/1.1 {} X\r\ncontent-length: {}\r\nconnection: close\r\n", said.status, said.body.len());
    for (name, value) in &said.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let stream = reader.get_mut();
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&said.body);
    let _ = stream.flush();
}

// ---------------------------------------------------------------- hub

pub const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";

pub struct Hubbed {
    pub hub: Hub,
    pub owner: MemberId,
    pub data: std::path::PathBuf,
    pub _scratch: Scratch,
}

/// The hub's own dictation never reaches the internet in these tests:
/// its catalog's files are at an address nothing answers, and no runner is
/// pinned for it. The tests' own dictations are given stand-ins.
fn offline_dictation() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = std::env::temp_dir().join(format!("pill-dictation-offline-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut catalog = pill_proto::dictation::local_catalog();
        for model in &mut catalog {
            for file in &mut model.files {
                file.url = "http://127.0.0.1:9/nowhere".into();
            }
        }
        std::fs::write(dir.join("catalog.json"), serde_json::to_vec(&catalog).unwrap()).unwrap();
        std::fs::write(dir.join("runners.json"), b"[]").unwrap();
        std::env::set_var(pill_hub::dictation::CATALOG_ENV, dir.join("catalog.json"));
        std::env::set_var(pill_hub::dictation_runners::RUNNERS_ENV, dir.join("runners.json"));
        // Nor does its read aloud.
        std::env::set_var(pill_hub::tts_runners::RUNNERS_ENV, dir.join("runners.json"));
    });
}

pub async fn start_hub(name: &str) -> Hubbed {
    offline_dictation();
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    Hubbed { hub, owner, data, _scratch: scratch }
}

/// The hub's dictation as a hub with no nodes has it: cleanup over the
/// members' own accounts, straight from the hub.
fn direct(h: &Hubbed) -> Arc<Dictation> {
    Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], pill_proto::dictation::local_catalog(), Arc::new(SaysBackend("heard".into())))
}

impl Hubbed {
    pub async fn send(&self, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.hub.way.send(Actor::Member { member: self.owner.clone() }, None, name, args, vec![]).await
    }
    pub async fn done(&self, name: &str, args: Value) -> Applied {
        self.send(name, args.clone()).await.unwrap_or_else(|err| panic!("{name} {args}: {err:?}"))
    }
    pub async fn row(&self) -> pill_proto::Dictation {
        self.hub.places.dictation.row().await.unwrap()
    }
}

const AUDIO: &[u8] = b"\x1aE\xdf\xa3stand-in webm speech";
const KEY: &str = "sk-dictation-0123456789";

// ---------------------------------------------------------- downloads

pub fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_verified_model_downloads_through_a_redirect_and_one_whose_sum_differs_keeps_nothing() {
    let weights = b"stand-in GGML weights".repeat(1000);
    let tokens = b"a\nb\nc\n".to_vec();
    let (w, t) = (weights.clone(), tokens.clone());
    let files = Standin::start(move |seen| match seen.path.as_str() {
        "/hf/ggml.bin" => Answer { status: 302, headers: vec![("location".into(), "/cdn/ggml.bin".into())], body: vec![], wait: Duration::ZERO },
        "/cdn/ggml.bin" => Answer { status: 200, headers: vec![], body: w.clone(), wait: Duration::ZERO },
        "/hf/tokens.txt" => Answer { status: 200, headers: vec![], body: t.clone(), wait: Duration::ZERO },
        _ => json_answer(404, json!({})),
    });
    let h = start_hub("dictation-download").await;
    let good = LocalModel {
        id: "whisper-base-en-q5_1".into(),
        label: "Whisper Base".into(),
        language: "English".into(),
        note: "Lightest".into(),
        runtime: LocalRuntime::WhisperGgml,
        recommended: false,
        files: vec![
            LocalModelFile { name: "ggml-base.en-q5_1.bin".into(), url: format!("{}/hf/ggml.bin", files.url()), sha256: sha(&weights), bytes: weights.len() as u64 },
            LocalModelFile { name: "tokens.txt".into(), url: format!("{}/hf/tokens.txt", files.url()), sha256: sha(&tokens), bytes: tokens.len() as u64 },
        ],
    };
    let bad = LocalModel {
        id: "whisper-large-v3-turbo-q5_0".into(),
        files: vec![LocalModelFile { name: "ggml-large.bin".into(), url: format!("{}/hf/tokens.txt", files.url()), sha256: "0".repeat(64), bytes: tokens.len() as u64 }],
        ..good.clone()
    };
    let dictation = Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], vec![good.clone(), bad.clone()], Arc::new(SaysBackend("heard".into())));
    assert!(dictation.start_download("no-such-model").is_err());
    dictation.start_download(&good.id).unwrap();
    dictation.start_download(&bad.id).unwrap();
    assert_eq!(dictation.settled(&good.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert_eq!(dictation.settled(&bad.id, Duration::from_secs(20)).await, LocalModelState::Failed);

    let dir = pill_hub::dictation::models_dir(&h.data);
    assert_eq!(std::fs::read(dir.join(&good.id).join("ggml-base.en-q5_1.bin")).unwrap(), weights);
    let manifest: Value = serde_json::from_slice(&std::fs::read(dir.join(&good.id).join("model.json")).unwrap()).unwrap();
    assert_eq!(manifest["files"][0]["sha256"], sha(&weights));
    let left: Vec<String> = std::fs::read_dir(dir.join(&bad.id)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(left.is_empty(), "nothing is kept of a file whose sum differs: {left:?}");
    let status = dictation.status_of(&h.row().await);
    let failed = status.catalog.iter().find(|m| m.id == bad.id).unwrap();
    assert!(failed.error.as_deref().unwrap().contains("did not match its pinned checksum"), "{failed:?}");

    // The hub's own dictation reads the same folder: local mode takes the
    // model on disk, and refuses one that is not.
    let refused = h.send("dictation.set_transcription", json!({ "mode": "local", "local_model": bad.id })).await.unwrap_err();
    assert!(format!("{refused:?}").contains("not downloaded"), "{refused:?}");
    h.done("dictation.set_transcription", json!({ "mode": "local", "local_model": good.id })).await;
    h.done("dictation.vocab_add", json!({ "term": "Kubernetes", "aliases": ["kube"] })).await;
    let said = dictation.transcribe(AUDIO, "audio/webm;codecs=opus", None, false).await;
    assert!(said.ok, "{said:?}");
    assert_eq!(said.text, "heard [whisper-base-en-q5_1; Kubernetes]");
    assert_eq!((said.provider.as_str(), said.used_cleanup), ("local", false));

    // In use, it is not removed; once another is chosen, it is.
    assert!(h.send("dictation.local_model_remove", json!({ "model_id": good.id })).await.is_err());
    h.done("dictation.set_transcription", json!({ "mode": "off" })).await;
    assert!(dictation.remove(&good.id).unwrap());
    assert!(dictation.installed(&good.id).is_none() && !dir.join(&good.id).exists());
    let needs = dictation.transcribe(AUDIO, "audio/webm", None, false).await;
    assert!(!needs.ok && needs.needs_setup, "{needs:?}");
    h.hub.stop().await;
}

// -------------------------------------------------------------- cloud

fn stt_provider() -> Standin {
    Standin::start(|seen| match (seen.method.as_str(), seen.path.as_str()) {
        ("POST", "/v1/audio/transcriptions") => {
            if seen.has(AUDIO) && seen.has(b"name=\"model\"\r\n\r\nwhisper-1\r\n") && seen.has(b"name=\"prompt\"\r\n\r\nKubernetes, pill.dev\r\n") && seen.header("authorization") == Some(&format!("Bearer {KEY}")) {
                json_answer(200, json!({ "text": " I want to buy eggs and bananas, wait no, eggs just bananas " }))
            } else {
                json_answer(400, json!({ "error": { "message": "no file, model, prompt or key" } }))
            }
        }
        ("POST", "/v1/chat/completions") => {
            let body = seen.json();
            let part = &body["messages"][1]["content"][1];
            let system = body["messages"][0]["content"].as_str().unwrap_or_default();
            let ok = body["model"] == "google/gemini-2.5-flash"
                && part["type"] == "input_audio"
                && part["input_audio"]["format"] == "wav"
                && part["input_audio"]["data"] == pill_hub::pictures::base64_encode(&[pill_hub::dictation::STAND_IN_WAV, AUDIO].concat())
                && system.contains("Kubernetes, pill.dev")
                && seen.header("authorization") == Some(&format!("Bearer {KEY}"));
            if ok {
                json_answer(200, json!({ "choices": [{ "message": { "content": [{ "type": "text", "text": "Ship the pill.dev build" }] } }] }))
            } else {
                json_answer(400, json!({ "error": { "message": format!("bad request: {body}") } }))
            }
        }
        _ => json_answer(404, json!({ "message": "no such path" })),
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn both_cloud_formats_write_speech_down_with_the_vocabulary_and_the_key_stays_the_hubs() {
    let provider = stt_provider();
    let h = start_hub("dictation-cloud").await;
    let dictation = h.hub.places.dictation.clone();
    // Not set up: a mic is sent to the settings.
    let first = dictation.transcribe(AUDIO, "audio/webm", None, false).await;
    assert!(first.needs_setup && !first.ok);
    for term in ["Kubernetes", "pill.dev"] {
        h.done("dictation.vocab_add", json!({ "term": term })).await;
    }

    // A thread never hands in a key; the member does, and it is kept.
    let thread = Actor::Thread { thread: pill_proto::IdGen::new().id(1) };
    let from_thread = h.hub.way.send(thread.clone(), None, "dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "model": "whisper-1", "key": KEY }), vec![]).await;
    assert!(from_thread.is_err());
    let address = format!("{}/v1", provider.url());
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": address, "model": "whisper-1", "key": KEY })).await;
    let row = h.row().await;
    assert_eq!((row.transcription.key_ref.as_str(), row.transcription.wire_format), ("dictation:openai", pill_proto::SttWireFormat::AudioTranscriptions));
    assert!(h.hub.keys.secret_names().iter().any(|(name, _)| name == "dictation:openai"));

    // As a client's line hands it in (Settings): the command parsed whole,
    // its key with it, then applied. The key goes to the key store, and is
    // in no event, row or command the record keeps.
    let line_key = "sk-from-the-line-9876";
    let from_line: pill_proto::Command = serde_json::from_value(json!({ "name": "dictation.set_transcription", "args": { "mode": "api", "provider": "groq", "base_url": address, "model": "whisper-1", "wire_format": "audio_transcriptions", "key": line_key } })).unwrap();
    assert!(!format!("{from_line:?}").contains(line_key) && !serde_json::to_string(&from_line).unwrap().contains(line_key));
    h.hub.way.apply(pill_proto::Envelope::new("from-the-line", Actor::Member { member: h.owner.clone() }, from_line.clone())).await.unwrap();
    assert_eq!(h.row().await.transcription.key_ref, "dictation:groq");
    assert!(h.hub.keys.secret_names().iter().any(|(name, _)| name == "dictation:groq"));
    let refused = h.hub.way.apply(pill_proto::Envelope::new("from-a-thread", thread.clone(), from_line)).await;
    assert!(refused.is_err());
    let kept = h.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
    assert!(!serde_json::to_string(&kept).unwrap().contains(line_key), "a pasted key in the events");
    h.done("dictation.set_transcription", json!({ "provider": "openai", "base_url": address, "wire_format": "audio_transcriptions", "key_ref": "dictation:openai" })).await;

    let said = dictation.transcribe(AUDIO, "audio/webm;codecs=opus", Some("speech.webm"), false).await;
    assert!(said.ok, "{said:?}");
    assert_eq!(said.text, "I want to buy eggs and bananas, wait no, eggs just bananas");
    assert_eq!(provider.seen("/v1/audio/transcriptions").len(), 1);

    // An address that is not HTTPS (nor this machine) is refused; a key
    // named that is not kept is refused.
    assert!(h.send("dictation.set_transcription", json!({ "base_url": "http://example.com/v1" })).await.is_err());
    assert!(h.send("dictation.set_transcription", json!({ "key_ref": "nothing-kept-here" })).await.is_err());
    assert!(h.send("dictation.set_transcription", json!({ "key_ref": "dictation:nothing-kept-here" })).await.is_err());

    // OpenRouter's chat audio, any model id pasted, the same key named. A
    // browser's WebM is not what chat audio takes: it goes as a WAV,
    // made by the local backend's converter (here a stand-in's).
    h.done("dictation.set_transcription", json!({ "provider": "openrouter", "base_url": address, "wire_format": "chat_input_audio", "model": "google/gemini-2.5-flash", "key_ref": "dictation:openai" })).await;
    let converting = Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], pill_proto::dictation::local_catalog(), Arc::new(SaysBackend("heard".into())));
    let said = converting.transcribe(AUDIO, "audio/webm;codecs=opus", None, false).await;
    assert!(said.ok, "{said:?}");
    assert_eq!((said.text.as_str(), said.provider.as_str(), said.model.as_str()), ("Ship the pill.dev build", "openrouter", "google/gemini-2.5-flash"));
    let sent = provider.seen("/v1/chat/completions");
    assert_eq!(sent.last().unwrap().json()["messages"][1]["content"][1]["input_audio"]["format"], "wav", "WebM went as a WAV");

    // No secret's value in the row, its events, the status or a read.
    let status = serde_json::to_string(&dictation.status().await.unwrap()).unwrap();
    assert!(status.contains("\"key_present\":true") && !status.contains(KEY), "{status}");
    let events = h.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
    assert!(!serde_json::to_string(&events).unwrap().contains(KEY), "a key in the events");
    assert!(!serde_json::to_string(&h.row().await).unwrap().contains(KEY));
    let with = pill_hub::registry::ReadWith { now: 0, transcripts: None, past: None, places: Some(&h.hub.places), way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let read = Box::pin(pill_hub::board::read(&h.hub.record, &with, &Actor::Member { member: h.owner.clone() }, "dictation.status", json!({}))).await.unwrap();
    assert_eq!(read["key_present"], true);
    assert!(!read.to_string().contains(KEY));
    let vocab = Box::pin(pill_hub::board::read(&h.hub.record, &with, &Actor::Member { member: h.owner.clone() }, "dictation.vocab", json!({ "query": "kube" }))).await.unwrap();
    assert_eq!((vocab["total"].as_u64(), vocab["entries"].as_array().map(Vec::len)), (Some(2), Some(1)));

    // A recording past the limit, or not audio, is refused before anything is sent.
    assert!(!dictation.transcribe(AUDIO, "video/mp4", None, false).await.ok);
    let big = vec![0u8; pill_proto::dictation::DICTATION_AUDIO_MOST + 1];
    assert!(dictation.transcribe(&big, "audio/webm", None, false).await.error.unwrap().contains("at most"));
    h.hub.stop().await;
}

// ------------------------------------------------------------ cleanup

const ACCOUNT_KEY: &str = "acct-key-for-cleanup";

fn cleanup_provider() -> Standin {
    Standin::start(|seen| {
        let cleaned = "I want to buy bananas.";
        let told = |text: &str| text.contains("restructure the sentence") && text.contains("- Kubernetes");
        let keyed = seen.any_header_is(ACCOUNT_KEY);
        match seen.path.as_str() {
            "/v1/audio/transcriptions" => json_answer(200, json!({ "text": "I want to buy eggs and bananas, wait no, eggs just bananas" })),
            "/messages/v1/messages" => {
                let body = seen.json();
                if keyed && told(body["system"].as_str().unwrap_or_default()) && body["messages"][0]["content"].as_str().unwrap_or_default().contains("eggs just bananas") && seen.header("anthropic-version").is_some() {
                    json_answer(200, json!({ "content": [{ "type": "text", "text": cleaned }] }))
                } else {
                    json_answer(400, json!({ "error": { "message": "bad messages request" } }))
                }
            }
            "/responses/v1/responses" => {
                let body = seen.json();
                if keyed && told(body["instructions"].as_str().unwrap_or_default()) {
                    json_answer(200, json!({ "output": [{ "type": "message", "content": [{ "type": "output_text", "text": cleaned }] }] }))
                } else {
                    json_answer(400, json!({ "error": { "message": "bad responses request" } }))
                }
            }
            // An OpenAI-compatible address with no Responses API, as
            // OpenRouter's chat: its chat completions instead.
            "/compat/v1/responses" => json_answer(404, json!({ "error": { "message": "no such route" } })),
            "/compat/v1/chat/completions" => {
                let body = seen.json();
                if keyed && told(body["messages"][0]["content"].as_str().unwrap_or_default()) {
                    json_answer(200, json!({ "choices": [{ "message": { "content": cleaned } }] }))
                } else {
                    json_answer(400, json!({ "error": { "message": "bad chat request" } }))
                }
            }
            path if path.starts_with("/gemini/v1beta/models/cleaner-gemini:generateContent") => {
                let body = seen.json();
                if keyed && told(body["systemInstruction"]["parts"][0]["text"].as_str().unwrap_or_default()) {
                    json_answer(200, json!({ "candidates": [{ "content": { "parts": [{ "text": cleaned }] } }] }))
                } else {
                    json_answer(400, json!({ "error": { "message": "bad gemini request" } }))
                }
            }
            "/broken/v1/messages" => json_answer(500, json!({ "error": { "message": "overloaded" } })),
            _ => json_answer(404, json!({ "message": "no such path" })),
        }
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cleanup_goes_through_the_members_own_accounts_in_each_format_and_keeps_the_raw_words_when_it_fails() {
    let provider = cleanup_provider();
    let h = start_hub("dictation-cleanup").await;
    // The direct path, as a hub with no nodes has it: the hub's own
    // dictation runs cleanup through the chosen harness on a node
    // (`cleanup_runs_through_the_chosen_harness_on_a_node`).
    let dictation = direct(&h);
    h.done("harness.add", json!({ "name": "claude-code", "version": "1" })).await;
    h.hub.keys.put_secret("the-account-key", ACCOUNT_KEY, 1).unwrap();
    h.hub.keys.put_secret("dictation:custom", KEY, 1).unwrap();
    for (format, path) in [("messages", "messages"), ("responses", "responses"), ("responses", "compat"), ("gemini", "gemini"), ("messages", "broken")] {
        let model = format!("cleaner-{path}");
        let model = if path == "gemini" { "cleaner-gemini".to_owned() } else { model };
        h.done("model.add", json!({ "name": model })).await;
        h.done(
            "account.add",
            json!({ "name": format!("acct-{path}"), "provider": "a-provider", "kind": "key", "format": format, "address": format!("{}/{path}", provider.url()), "credential": "the-account-key", "models": { model.clone(): model } }),
        )
        .await;
    }
    h.done("dictation.vocab_add", json!({ "term": "Kubernetes" })).await;
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    // A model no account serves, or a harness the hub does not have, is refused.
    assert!(h.send("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": "nobody-serves-this" })).await.is_err());
    assert!(h.send("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "no-such-harness", "model": "cleaner-messages" })).await.is_err());
    // Nor one the harness has no name for: cleanup goes through the harness chosen.
    h.done("harness.add", json!({ "name": "codex", "version": "1" })).await;
    h.done("model.add", json!({ "name": "codex-only", "names": { "harnesses": [{ "harness": "codex", "name": "codex-only" }] }, "accounts": ["acct-messages"] })).await;
    assert!(h.send("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": "codex-only" })).await.is_err());
    // Nor another maker's model in a maker's harness: Gemini is never
    // cleaned up through Claude Code (`api::runs_family`). OpenCode runs
    // every family, so each format is tried through it.
    assert!(h.send("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": "cleaner-gemini" })).await.is_err());
    h.done("harness.add", json!({ "name": "opencode", "version": "1" })).await;

    for model in ["cleaner-messages", "cleaner-responses", "cleaner-compat", "cleaner-gemini"] {
        h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "opencode", "model": model })).await;
        let said = dictation.transcribe(AUDIO, "audio/webm", None, false).await;
        assert!(said.ok && said.used_cleanup, "{model}: {said:?}");
        assert_eq!(said.text, "I want to buy bananas.", "{model}");
        assert_eq!(said.raw_text, "I want to buy eggs and bananas, wait no, eggs just bananas");
        // Asked to skip it: the raw words.
        let raw = dictation.transcribe(AUDIO, "audio/webm", None, true).await;
        assert!(!raw.used_cleanup && raw.text == raw.raw_text, "{raw:?}");
    }
    assert_eq!(provider.seen("/compat/v1/chat/completions").len(), 1, "the chat completions in place of Responses");
    // None set: none asked. Set, it is asked as the format takes it.
    assert!(provider.seen("/messages/v1/messages").iter().all(|seen| seen.json().get("output_config").is_none()));
    h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "opencode", "model": "cleaner-messages", "effort": "High" })).await;
    assert_eq!(h.row().await.cleanup.effort.as_deref(), Some("high"));
    let said = dictation.transcribe(AUDIO, "audio/webm", None, false).await;
    assert!(said.ok && said.used_cleanup, "{said:?}");
    let asked = provider.seen("/messages/v1/messages");
    assert_eq!(asked.last().map(|seen| seen.json()["output_config"].clone()), Some(json!({ "effort": "high" })));
    h.done("dictation.set_cleanup", json!({ "effort": "" })).await;

    // The member's own instructions, and the default back.
    h.done("dictation.set_cleanup", json!({ "prompt": "Only fix commas." })).await;
    assert_eq!(h.row().await.cleanup.prompt, "Only fix commas.");
    h.done("dictation.set_cleanup", json!({ "reset_prompt": true })).await;
    assert!(h.row().await.cleanup.prompt.is_empty());

    for (model, warned) in [("cleaner-broken", "cleanup failed")] {
        h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": model })).await;
        let said = dictation.transcribe(AUDIO, "audio/webm", None, false).await;
        assert!(said.ok && !said.used_cleanup, "{said:?}");
        assert_eq!(said.text, "I want to buy eggs and bananas, wait no, eggs just bananas", "the raw words are kept");
        assert!(said.cleanup_warning.as_deref().unwrap_or_default().contains(warned), "{said:?}");
    }
    h.hub.stop().await;
}

/// The hub's own dictation cleans up through the harness the member chose
/// for it, on a connected node, as one of that harness's turns: the hub
/// calls no provider itself. A model the harness runs on its own sign-in
/// (no API account serves it) may be chosen. The harness's failure keeps
/// the raw words and says why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cleanup_runs_through_the_chosen_harness_on_a_node() {
    let provider = Standin::start(|seen| match seen.path.as_str() {
        "/v1/audio/transcriptions" => json_answer(200, json!({ "text": "I want to buy eggs and bananas, wait no, eggs just bananas" })),
        _ => json_answer(500, json!({ "error": { "message": "the hub called a provider for cleanup" } })),
    });
    let h = start_hub("dictation-cleanup-harness").await;
    h.done("harness.add", json!({ "name": "claude-code", "version": "1" })).await;
    h.done("model.add", json!({ "name": "sign-in-tidy", "names": { "harnesses": [{ "harness": "claude-code", "name": "sign-in-tidy" }] }, "efforts": ["low", "high"] })).await;
    h.hub.keys.put_secret("dictation:custom", KEY, 1).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    h.done("dictation.vocab_add", json!({ "term": "Kubernetes" })).await;
    h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": "sign-in-tidy" })).await;
    // An active project's name joins the glossary the harness is told.
    h.done("project.create", json!({ "name": "Orion" })).await;

    // No node yet: the raw words, and why.
    let said = h.hub.places.dictation.transcribe(AUDIO, "audio/webm", None, false).await;
    assert!(said.ok && !said.used_cleanup, "{said:?}");
    assert!(said.cleanup_warning.as_deref().unwrap_or_default().contains("no node is connected"), "{said:?}");

    let key = "the-key-of-the-laptop";
    let id = "nod_01JD0000000000000000000031";
    h.done("node.pair", json!({ "id": id, "name": "the laptop", "public_key": pill_hub::keys::digest(key) })).await;
    let mut node = StandIn::welcomed_asking(&format!("ws://{}", h.hub.node_address()), id, key, &["claude-code"]).await;
    said_connected(&h.hub, &pill_proto::NodeId::parse(id).unwrap()).await;
    // A chatty reply, far past what was said: never taken for the words.
    let runaway = format!("Sure! Here is your cleaned transcript: I want to buy bananas. {}", "Let me know if there is anything else I can help with. ".repeat(4));
    for (answer, cleaned, warned) in [(Ok("I want to buy bananas."), true, ""), (Err("the harness's account is signed out"), false, "signed out"), (Ok(runaway.as_str()), false, "far more than was said")] {
        let dictation = h.hub.places.dictation.clone();
        let pending = tokio::spawn(async move { dictation.transcribe(AUDIO, "audio/webm", None, false).await });
        let ask = node
            .until("the cleanup job", |frame| match frame {
                pill_proto::wire::HubFrame::AskHarness(ask) => Some(ask.clone()),
                _ => None,
            })
            .await;
        // No effort set: the model's lowest, so someone waiting is not kept waiting.
        assert_eq!((ask.harness.as_str(), ask.model.as_deref(), ask.effort.as_deref()), ("claude-code", Some("sign-in-tidy"), Some("low")));
        assert!(ask.system.contains("- Kubernetes\n- Orion"), "the vocabulary and the project's name are in the instructions: {}", ask.system);
        // The words fenced as quoted data, and the instructions say so.
        assert_eq!(ask.prompt, "<transcript>\nI want to buy eggs and bananas, wait no, eggs just bananas\n</transcript>");
        assert!(ask.system.ends_with(pill_hub::dictation::CLEANUP_FENCE_RULE), "{}", ask.system);
        // In the node's interactive lane, never behind Naming or Memory.
        assert_eq!(ask.lane, Some(pill_proto::wire::AskLane::Interactive));
        assert!(ask.id.starts_with("ask:dictation-cleanup:"), "{}", ask.id);
        let (text, error) = match answer {
            Ok(text) => (Some(text.to_owned()), None),
            Err(why) => (None, Some(why.to_owned())),
        };
        node.send(&pill_proto::wire::NodeFrame::HarnessAnswer(pill_proto::wire::HarnessAnswer { id: ask.id.clone(), text, error, node_trouble: false, ..Default::default() })).await;
        let said = tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap();
        assert!(said.ok, "{said:?}");
        assert_eq!(said.used_cleanup, cleaned, "{said:?}");
        if cleaned {
            assert_eq!(said.text, "I want to buy bananas.");
        } else {
            assert_eq!(said.text, said.raw_text, "the raw words are kept");
            assert!(said.cleanup_warning.as_deref().unwrap_or_default().contains(warned), "{said:?}");
        }
    }
    // The effort set for cleanup is the harness's turn's, verbatim.
    h.done("dictation.set_cleanup", json!({ "effort": "HIGH" })).await;
    let dictation = h.hub.places.dictation.clone();
    let pending = tokio::spawn(async move { dictation.transcribe(AUDIO, "audio/webm", None, false).await });
    let ask = node
        .until("the cleanup job at its effort", |frame| match frame {
            pill_proto::wire::HubFrame::AskHarness(ask) => Some(ask.clone()),
            _ => None,
        })
        .await;
    assert_eq!((ask.harness.as_str(), ask.model.as_deref(), ask.effort.as_deref()), ("claude-code", Some("sign-in-tidy"), Some("high")));
    node.send(&pill_proto::wire::NodeFrame::HarnessAnswer(pill_proto::wire::HarnessAnswer { id: ask.id.clone(), text: Some("I want to buy bananas.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    let said = tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap();
    assert!(said.ok && said.used_cleanup, "{said:?}");
    assert!(provider.seen("/messages/v1/messages").is_empty());
    node.close().await;
    h.hub.stop().await;
}

/// A node that runs system jobs, says it takes warms (`harness_warm`) or
/// not, and has claude-code.
async fn asking_node(h: &Hubbed, id: &str, key: &str, warms: bool) -> StandIn {
    asking_node_with(h, id, key, "claude-code", warms).await
}

/// [`asking_node`], with `harness` installed.
async fn asking_node_with(h: &Hubbed, id: &str, key: &str, harness: &str, warms: bool) -> StandIn {
    h.done("node.pair", json!({ "id": id, "name": format!("the node {id}"), "public_key": pill_hub::keys::digest(key) })).await;
    let carries = pill_proto::wire::Carries {
        harnesses: vec![pill_proto::wire::HarnessState { name: harness.into(), installed: true, version: None }],
        ..pill_proto::wire::Carries::default()
    };
    let features: &[&str] = if warms { &["harness_ask_bare", pill_proto::wire::HARNESS_WARM_FEATURE] } else { &["harness_ask_bare"] };
    let node = match StandIn::hello_carrying(&format!("ws://{}", h.hub.node_address()), id, key, None, false, features, None, carries).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected(&h.hub, &pill_proto::NodeId::parse(id).unwrap()).await;
    node
}

/// Dictation latency wave 2A: a mic press warms the cleanup that will
/// follow on the node it will run on, as the very job it will be (harness,
/// model, effort, sign-in, this place's instructions and vocabulary, its
/// lane) with nothing of the words, and asks no model; a press again at
/// once is passed over. The cleanup that follows is that job, so the node
/// runs it on its standby; one spoken elsewhere carries other instructions.
/// The client's warm is answered at once, whatever comes of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mic_press_warms_the_cleanup_on_its_node_as_the_very_job_it_will_be() {
    let provider = Standin::start(|seen| match seen.path.as_str() {
        "/v1/audio/transcriptions" => json_answer(200, json!({ "text": "ship it wait no hold it" })),
        _ => json_answer(500, json!({ "error": { "message": "the hub called a provider for cleanup" } })),
    });
    let h = start_hub("dictation-warm").await;
    h.done("harness.add", json!({ "name": "claude-code", "version": "1" })).await;
    h.done("model.add", json!({ "name": "sign-in-tidy", "names": { "harnesses": [{ "harness": "claude-code", "name": "sign-in-tidy" }] }, "efforts": ["low", "high"] })).await;
    h.hub.keys.put_secret("dictation:custom", KEY, 1).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    h.done("dictation.vocab_add", json!({ "term": "Kubernetes" })).await;
    let dictation = h.hub.places.dictation.clone();
    let orion = made(&h, "project.create", json!({ "name": "Orion" })).await;
    let ledger = made(&h, "project.create", json!({ "name": "Ledger" })).await;
    let sealed = made(&h, "compartment.create", json!({ "name": "First", "sealed": true })).await;
    h.done("project.set_compartment", json!({ "project": ledger, "compartment": sealed })).await;

    // Cleanup off: nothing to warm, no node told.
    assert_eq!(dictation.warm(&ctx(Some(&orion), None)).await, Ok(Warmed::Nothing));
    h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": "sign-in-tidy" })).await;

    // A node that takes no warms is never sent one.
    const OLDER: &str = "nod_01JD0000000000000000000041";
    let older = asking_node(&h, OLDER, "the-key-of-the-older-node", false).await;
    tokio::time::sleep(WARM_EVERY).await;
    assert_eq!(dictation.warm(&ctx(None, None)).await, Ok(Warmed::Nothing));
    older.close().await;
    said_gone(&h.hub, &pill_proto::NodeId::parse(OLDER).unwrap()).await;

    let mut node = asking_node(&h, "nod_01JD0000000000000000000042", "the-key-of-the-laptop", true).await;
    let warmed_of = |frame: &pill_proto::wire::HubFrame| match frame {
        pill_proto::wire::HubFrame::WarmHarness(warm) => Some(warm.clone()),
        _ => None,
    };
    tokio::time::sleep(WARM_EVERY).await;
    assert_eq!(dictation.warm(&ctx(Some(&orion), None)).await, Ok(Warmed::Asked));
    let warm = node.until("the warm", warmed_of).await;
    assert_eq!((warm.harness.as_str(), warm.model.as_deref(), warm.effort.as_deref()), ("claude-code", Some("sign-in-tidy"), Some("low")));
    assert!(warm.system.contains("- Kubernetes\n- Orion") && !warm.system.contains("Ledger"), "this place's vocabulary alone: {}", warm.system);
    assert!(warm.system.ends_with(pill_hub::dictation::CLEANUP_FENCE_RULE));
    assert_eq!(warm.lane, Some(pill_proto::wire::AskLane::Interactive));
    assert!(warm.token.is_none(), "on its own sign-in: no seat");
    // Pressed again at once: one warm is enough.
    assert_eq!(dictation.warm(&ctx(Some(&orion), None)).await, Ok(Warmed::Debounced));
    // Another place at once: too soon after the last warm, across the hub.
    assert_eq!(dictation.warm(&ctx(None, None)).await, Ok(Warmed::Throttled));

    // The words come: their cleanup is the very job warmed for.
    let pending = tokio::spawn({
        let (dictation, c) = (dictation.clone(), ctx(Some(&orion), None));
        async move { dictation.transcribe_in(AUDIO, "audio/webm", None, false, &c).await }
    });
    let asked_of = |frame: &pill_proto::wire::HubFrame| match frame {
        pill_proto::wire::HubFrame::AskHarness(ask) => Some(ask.clone()),
        _ => None,
    };
    let ask = node.until("the cleanup", asked_of).await;
    assert_eq!(pill_proto::wire::WarmHarness { id: warm.id.clone(), ..pill_proto::wire::WarmHarness::of_ask(&ask) }, warm, "everything but the words, as warmed");
    assert_eq!(ask.prompt, "<transcript>\nship it wait no hold it\n</transcript>");
    assert!(!warm.system.contains("ship it"), "the warm carried nothing of the words");
    node.send(&pill_proto::wire::NodeFrame::HarnessAnswer(pill_proto::wire::HarnessAnswer { id: ask.id.clone(), text: Some("Hold it.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    let said = tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap();
    assert!(said.ok && said.used_cleanup && said.text == "Hold it.", "{said:?}");

    // Spoken in the sealed project: its own instructions, never the open
    // place's standby (and on this sign-in, which reaches no compartment,
    // never warmed at all).
    let in_ledger = made(&h, "thread.create", json!({ "project": ledger, "title": "In Ledger" })).await;
    tokio::time::sleep(WARM_EVERY).await;
    let sealed_warm = dictation.warm(&ctx(None, Some(&in_ledger))).await;
    assert!(sealed_warm.is_err() || sealed_warm == Ok(Warmed::Nothing), "{sealed_warm:?}");
    assert!(provider.seen("/messages/v1/messages").is_empty(), "no model was asked by a warm");
    node.close().await;
    h.hub.stop().await;
}

/// Frames the node is sent within `within`, none awaited.
async fn frames_within(node: &mut StandIn, within: Duration) -> Vec<pill_proto::wire::HubFrame> {
    let mut seen = Vec::new();
    let until = std::time::Instant::now() + within;
    while let Ok(frame) = node.next(until.saturating_duration_since(std::time::Instant::now())).await {
        seen.push(frame);
    }
    seen
}

/// Dictation latency wave 3A: OpenCode keeps a bare standby too (as Pi and
/// Antigravity do), so its cleanup is warmed on its node as Claude Code's
/// is: the warm names the very job (harness and model) and nothing of the
/// words. Every harness that runs a cleanup at all keeps one; Muse, Cursor
/// and the other ACP agents never run one (`pill_proto::api::runs_bare`),
/// so nothing is ever readied for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_opencode_cleanup_is_warmed_on_its_node_like_every_bare_harness() {
    let provider = Standin::start(|_| json_answer(200, json!({ "text": "words" })));
    let h = start_hub("dictation-warm-opencode").await;
    h.done("harness.add", json!({ "name": "opencode", "version": "1" })).await;
    h.done("model.add", json!({ "name": "open-tidy", "names": { "harnesses": [{ "harness": "opencode", "name": "open-tidy" }] } })).await;
    // OpenCode runs on an API provider, through the gateway.
    h.done(
        "api_provider.add",
        json!({ "name": "Router", "preset": "custom", "base_url": "https://router.example/v1", "wire": "anthropic", "models": { "open-tidy": "router/open-tidy" }, "harnesses": ["opencode"], "verify": false, "key": "sk-router-0123456789abcdef" }),
    )
    .await;
    h.hub.keys.put_secret("dictation:custom", KEY, 1).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "opencode", "model": "open-tidy" })).await;
    let mut node = asking_node_with(&h, "nod_01JD0000000000000000000043", "the-key-of-the-opencode-node", "opencode", true).await;
    // Whatever the hub says after the welcome, said before the warm.
    let _ = frames_within(&mut node, Duration::from_millis(300)).await;
    assert_eq!(h.hub.places.dictation.warm(&ctx(None, None)).await, Ok(Warmed::Asked));
    let warm = node
        .until("the warm", |frame: &pill_proto::wire::HubFrame| match frame {
            pill_proto::wire::HubFrame::WarmHarness(warm) => Some(warm.clone()),
            _ => None,
        })
        .await;
    assert_eq!(warm.harness, "opencode");
    assert!(!warm.system.is_empty(), "{warm:?}");
    assert!(warm.token.is_some(), "through the gateway: the job's seat rides the warm: {warm:?}");
    node.close().await;
    h.hub.stop().await;
}

/// Through the gateway (an API provider for the cleanup's harness): a warm
/// opens the job's seat, its token rides the warm, and the cleanup that
/// follows from the same place carries that very token (so its node runs it
/// on the standby). A cleanup spoken anywhere else (another project, a
/// sealed compartment) never carries it: it opens its own seat or is
/// refused, and the warm's seat is let go in its time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gateway_warm_hands_its_seat_to_its_own_cleanup_alone() {
    let provider = Standin::start(|seen| match seen.path.as_str() {
        "/v1/audio/transcriptions" => json_answer(200, json!({ "text": "ship it wait no hold it" })),
        _ => json_answer(500, json!({ "error": { "message": "the hub called a provider for cleanup" } })),
    });
    let h = start_hub("dictation-warm-gateway").await;
    h.done("harness.add", json!({ "name": "claude-code", "version": "1" })).await;
    h.done("model.add", json!({ "name": "router-tidy", "names": { "harnesses": [{ "harness": "claude-code", "name": "router-tidy" }] } })).await;
    h.done(
        "api_provider.add",
        json!({ "name": "Router", "preset": "custom", "base_url": "https://router.example/v1", "wire": "anthropic", "models": { "router-tidy": "router/tidy" }, "harnesses": ["claude-code"], "verify": false, "key": "sk-router-0123456789abcdef" }),
    )
    .await;
    h.hub.keys.put_secret("dictation:custom", KEY, 1).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": "router-tidy" })).await;
    let orion = made(&h, "project.create", json!({ "name": "Orion" })).await;
    let vega = made(&h, "project.create", json!({ "name": "Vega" })).await;
    let ledger = made(&h, "project.create", json!({ "name": "Ledger" })).await;
    let sealed = made(&h, "compartment.create", json!({ "name": "First", "sealed": true })).await;
    h.done("project.set_compartment", json!({ "project": ledger, "compartment": sealed })).await;
    let in_ledger = made(&h, "thread.create", json!({ "project": ledger, "title": "In Ledger" })).await;
    let mut node = asking_node(&h, "nod_01JD0000000000000000000044", "the-key-of-the-gateway-node", true).await;
    let dictation = h.hub.places.dictation.clone();
    let warmed_of = |frame: &pill_proto::wire::HubFrame| match frame {
        pill_proto::wire::HubFrame::WarmHarness(warm) => Some(warm.clone()),
        _ => None,
    };
    let asked_of = |frame: &pill_proto::wire::HubFrame| match frame {
        pill_proto::wire::HubFrame::AskHarness(ask) => Some(ask.clone()),
        _ => None,
    };
    let answer = |ask: &pill_proto::wire::AskHarness| pill_proto::wire::NodeFrame::HarnessAnswer(pill_proto::wire::HarnessAnswer { id: ask.id.clone(), text: Some("Hold it.".into()), error: None, node_trouble: false, ..Default::default() });

    // Warmed in Orion: the seat's token rides the warm.
    assert_eq!(dictation.warm(&ctx(Some(&orion), None)).await, Ok(Warmed::Asked));
    let warm = node.until("the gateway warm", warmed_of).await;
    assert_eq!(warm.auth, pill_proto::wire::TurnAuth::Api, "through the gateway");
    let token = warm.token.clone().expect("a seat's token rides a gateway warm");
    // The cleanup from Orion carries that very token, and is the very job warmed.
    let pending = tokio::spawn({
        let (dictation, c) = (dictation.clone(), ctx(Some(&orion), None));
        async move { dictation.transcribe_in(AUDIO, "audio/webm", None, false, &c).await }
    });
    let ask = node.until("the warmed cleanup", asked_of).await;
    assert_eq!(ask.token.as_deref(), Some(token.as_str()), "the warm's seat, reused");
    assert_eq!(pill_proto::wire::WarmHarness { id: warm.id.clone(), ..pill_proto::wire::WarmHarness::of_ask(&ask) }, warm);
    node.send(&answer(&ask)).await;
    assert!(tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap().used_cleanup);

    // Warmed in Orion again; then spoken in Vega: another place's work never
    // takes Orion's seat.
    tokio::time::sleep(pill_hub::dictation::WARM_AGAIN_AFTER).await;
    assert_eq!(dictation.warm(&ctx(Some(&orion), None)).await, Ok(Warmed::Asked));
    let orion_token = node.until("Orion's warm again", warmed_of).await.token.expect("a token");
    assert_ne!(orion_token, token, "a seat is used once");
    let pending = tokio::spawn({
        let (dictation, c) = (dictation.clone(), ctx(Some(&vega), None));
        async move { dictation.transcribe_in(AUDIO, "audio/webm", None, false, &c).await }
    });
    let ask = node.until("Vega's cleanup", asked_of).await;
    assert!(ask.token.as_deref().is_some_and(|t| t != orion_token), "Vega's cleanup opened its own seat");
    node.send(&answer(&ask)).await;
    assert!(tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap().used_cleanup);

    // Spoken in the sealed compartment, which the provider does not reach:
    // refused, never on an open place's seat, and no job sent at all.
    let sealed_said = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &ctx(None, Some(&in_ledger))).await;
    assert!(sealed_said.ok && !sealed_said.used_cleanup, "{sealed_said:?}");
    let sent = frames_within(&mut node, Duration::from_millis(500)).await;
    assert!(!sent.iter().any(|frame| matches!(frame, pill_proto::wire::HubFrame::AskHarness(_))), "no sealed job on an open seat: {sent:?}");
    // And a warm from there readies nothing.
    tokio::time::sleep(WARM_EVERY).await;
    let sealed_warm = dictation.warm(&ctx(None, Some(&in_ledger))).await;
    assert!(matches!(sealed_warm, Ok(Warmed::Nothing)), "{sealed_warm:?}");
    assert!(provider.seen("/messages").is_empty(), "no model was asked by the hub");
    node.close().await;
    h.hub.stop().await;
}

/// The record read with the dictation (before its words are written down)
/// is used for its cleanup only while nothing was written since: an
/// account's reach changed while the words were being written down is
/// honoured. Here a sign-in that reaches the sealed compartment is added
/// mid-transcription, and the sealed cleanup, refused by the read before
/// it, runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_made_while_the_words_are_written_down_is_honoured_by_their_cleanup() {
    let provider = Standin::start(|seen| match seen.path.as_str() {
        "/v1/audio/transcriptions" => Answer { wait: Duration::from_millis(2_000), ..json_answer(200, json!({ "text": "Kubernetes, Ledger" })) },
        _ => json_answer(500, json!({ "error": { "message": "the hub called a provider for cleanup" } })),
    });
    let h = start_hub("dictation-snapshot-moved").await;
    h.done("harness.add", json!({ "name": "claude-code", "version": "1" })).await;
    h.done("model.add", json!({ "name": "sign-in-tidy", "names": { "harnesses": [{ "harness": "claude-code", "name": "sign-in-tidy" }] } })).await;
    h.hub.keys.put_secret("dictation:custom", KEY, 1).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": "sign-in-tidy" })).await;
    let ledger = made(&h, "project.create", json!({ "name": "Ledger" })).await;
    let sealed = made(&h, "compartment.create", json!({ "name": "First", "sealed": true })).await;
    h.done("project.set_compartment", json!({ "project": ledger, "compartment": sealed })).await;
    let in_ledger = made(&h, "thread.create", json!({ "project": ledger, "title": "In Ledger" })).await;
    let mut node = asking_node(&h, "nod_01JD0000000000000000000045", "the-key-of-the-moved-node", true).await;
    let dictation = h.hub.places.dictation.clone();

    let pending = tokio::spawn({
        let (dictation, c) = (dictation.clone(), ctx(None, Some(&in_ledger)));
        async move { dictation.transcribe_in(AUDIO, "audio/webm", None, false, &c).await }
    });
    // While the words are written down: a sign-in that reaches the compartment.
    tokio::time::sleep(Duration::from_millis(500)).await;
    h.done("account.add", json!({ "name": "Claude Ledger", "provider": "claude", "kind": "sign_in", "format": "", "address": "", "models": {} })).await;
    h.done("reach.set", json!({ "target": { "kind": "account", "account": "Claude Ledger" }, "reach": { "projects": { "kind": "compartments", "compartments": [sealed] }, "threads": { "kind": "none" } } })).await;
    let ask = node
        .until("the sealed cleanup, on what the record says now", |frame| match frame {
            pill_proto::wire::HubFrame::AskHarness(ask) => Some(ask.clone()),
            _ => None,
        })
        .await;
    node.send(&pill_proto::wire::NodeFrame::HarnessAnswer(pill_proto::wire::HarnessAnswer { id: ask.id.clone(), text: Some("Sealed, cleaned.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    let said = tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap();
    assert!(said.used_cleanup && said.text == "Sealed, cleaned.", "{said:?}");
    node.close().await;
    h.hub.stop().await;
}

// ---------------------------------------------------------- turns

/// A local backend that writes nothing down until let go, and counts how
/// many recordings it holds at once.
struct Held {
    now: std::sync::atomic::AtomicUsize,
    most: std::sync::atomic::AtomicUsize,
    go: tokio::sync::Semaphore,
}

impl pill_hub::dictation::LocalSttBackend for Held {
    fn transcribe<'a>(&'a self, _job: pill_hub::dictation::LocalJob<'a>) -> pill_hub::dictation::Fut<'a, Result<String, String>> {
        use std::sync::atomic::Ordering::SeqCst;
        Box::pin(async move {
            let now = self.now.fetch_add(1, SeqCst) + 1;
            self.most.fetch_max(now, SeqCst);
            let _go = self.go.acquire().await.map_err(|err| err.to_string())?;
            self.now.fetch_sub(1, SeqCst);
            Ok("held".to_owned())
        })
    }
    fn runners(&self) -> std::collections::BTreeMap<String, String> {
        std::collections::BTreeMap::from([("test".to_owned(), "held".to_owned())])
    }
}

/// Dictation latency wave 1: local models write one recording down at a
/// time (each loads its model and takes the machine's cores), in turns of
/// their own: a cloud model's turns are untouched meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn local_models_write_one_recording_down_at_a_time_in_turns_of_their_own() {
    use pill_hub::dictation::{LOCAL_TRANSCRIBING_MOST, TRANSCRIBING_MOST};
    use pill_proto::DictationMode;
    use std::sync::atomic::Ordering::SeqCst;
    let h = start_hub("dictation-local-turns").await;
    let id = "whisper-base-en-q5_1";
    let weights = b"local model weights".to_vec();
    let dir = pill_hub::dictation::models_dir(&h.data).join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ggml-base.en-q5_1.bin"), &weights).unwrap();
    std::fs::write(dir.join("model.json"), json!({ "id": id, "runtime": "whisper_ggml", "files": [{ "name": "ggml-base.en-q5_1.bin", "sha256": sha(&weights), "bytes": weights.len() }], "installed_at": 1 }).to_string()).unwrap();
    let set = pill_proto::dictation::SetTranscription { mode: Some(DictationMode::Local), local_model: Some(id.to_owned()), ..Default::default() };
    h.hub.record.apply(pill_proto::Envelope::new("local", Actor::Member { member: h.owner.clone() }, pill_proto::Command::DictationSetTranscription(set))).await.unwrap();
    let held = Arc::new(Held { now: Default::default(), most: Default::default(), go: tokio::sync::Semaphore::new(0) });
    let dictation = Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], pill_proto::dictation::local_catalog(), held.clone());
    assert_eq!((dictation.turns_free(DictationMode::Local), dictation.turns_free(DictationMode::Api)), (LOCAL_TRANSCRIBING_MOST, TRANSCRIBING_MOST));
    assert_eq!((LOCAL_TRANSCRIBING_MOST, TRANSCRIBING_MOST), (1, 2));

    let pending: Vec<_> = (0..3)
        .map(|_| {
            let dictation = dictation.clone();
            tokio::spawn(async move { dictation.transcribe(AUDIO, "audio/webm", None, true).await })
        })
        .collect();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while held.now.load(SeqCst) == 0 && std::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(held.now.load(SeqCst), 1, "one local recording at a time");
    assert_eq!(dictation.turns_free(DictationMode::Local), 0);
    assert_eq!(dictation.turns_free(DictationMode::Api), TRANSCRIBING_MOST, "a cloud model's turns are its own");
    held.go.add_permits(3);
    for one in pending {
        let said = tokio::time::timeout(Duration::from_secs(20), one).await.unwrap().unwrap();
        assert!(said.ok && said.text == "held", "{said:?}");
    }
    assert_eq!(held.most.load(SeqCst), 1, "never two local recordings at once");
    assert_eq!((dictation.turns_free(DictationMode::Local), dictation.turns_free(DictationMode::Api)), (LOCAL_TRANSCRIBING_MOST, TRANSCRIBING_MOST));
    h.hub.stop().await;
}

// ----------------------------------------------------------- channels

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channels_voice_note_is_written_down_by_the_same_dictation() {
    use pill_hub::channels::{uses_dictation, Voice, WriteDown};
    let provider = Standin::start(|seen| match seen.path.as_str() {
        // An Ogg voice note is made a WAV first: chat audio models take WAV and MP3 alone.
        "/v1/chat/completions"
            if seen.json()["messages"][1]["content"][1]["input_audio"]["format"] == "wav"
                && seen.json()["messages"][1]["content"][1]["input_audio"]["data"] == pill_hub::pictures::base64_encode(&[pill_hub::dictation::STAND_IN_WAV, AUDIO].concat()) =>
        {
            json_answer(200, json!({ "choices": [{ "message": { "content": "Book Noor's flight." } }] }))
        }
        _ => json_answer(400, json!({ "error": { "message": "unexpected" } })),
    });
    let h = start_hub("dictation-channel").await;
    assert!(!uses_dictation(&h.row().await), "not set up: the transcription role writes voice notes down");
    h.hub.keys.put_secret("dictation:openrouter", KEY, 1).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openrouter", "base_url": format!("{}/v1", provider.url()), "model": "mistralai/voxtral-small-24b-2507", "key_ref": "dictation:openrouter" })).await;
    assert!(uses_dictation(&h.row().await));
    // The hub never fetches an address a plugin gives: a voice note is
    // fetched by its plugin and stored first, and the stored bytes are
    // written down by the same dictation the member's mic uses.
    let client = pill_hub::decisions::https(&[]).unwrap();
    // A stand-in converter, so the WAV is known without ffmpeg on this machine.
    let converting = Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], pill_proto::dictation::local_catalog(), Arc::new(SaysBackend("heard".into())));
    let voice = Voice::Dictation(converting);
    assert_eq!(WriteDown::write_down(&voice, &client, "note.ogg", AUDIO).await.unwrap(), "Book Noor's flight.");
    h.hub.stop().await;
}

// ------------------------------------------------------- project names

/// The id of the row a command made.
async fn made(h: &Hubbed, name: &str, args: Value) -> String {
    match h.done(name, args).await.output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{name} made no row: {other:?}"),
    }
}

/// The text of a multipart form's field.
fn form_field(seen: &Seen, name: &str) -> Option<String> {
    let head = format!("name=\"{name}\"\r\n\r\n");
    let body = String::from_utf8_lossy(&seen.body).into_owned();
    let at = body.find(&head)? + head.len();
    Some(body[at..].split("\r\n").next().unwrap_or_default().to_owned())
}

/// A provider that writes down, as what was said, what it was told: the
/// hint (`prompt`) for a transcription, the system message for chat audio
/// and the instructions for a cleanup.
fn echoing_provider() -> Standin {
    Standin::start(|seen| match seen.path.as_str() {
        "/v1/audio/transcriptions" => json_answer(200, json!({ "text": form_field(seen, "prompt").unwrap_or_default() })),
        "/v1/chat/completions" => json_answer(200, json!({ "choices": [{ "message": { "content": seen.json()["messages"][0]["content"].clone() } }] })),
        "/messages/v1/messages" | "/sealed/v1/messages" => json_answer(200, json!({ "content": [{ "type": "text", "text": seen.json()["system"].clone() }] })),
        _ => json_answer(404, json!({ "message": "no such path" })),
    })
}

/// Projects of every state, an open and two sealed compartments, and
/// threads in them, as the matrix below speaks from them.
struct Places {
    alpha: String,
    beta: String,
    gamma: String,
    ledger: String,
    vault: String,
    in_alpha: String,
    in_gamma: String,
    in_books: String,
    sealed_helper: String,
    straddler: String,
    first: String,
}

async fn places(h: &Hubbed) -> Places {
    let alpha = made(h, "project.create", json!({ "name": "Alpha" })).await;
    let beta = made(h, "project.create", json!({ "name": "Beta" })).await;
    let gamma = made(h, "project.create", json!({ "name": "Gamma" })).await;
    let delta = made(h, "project.create", json!({ "name": "Delta" })).await;
    // The same as a spoken form of the member's own term: the term wins.
    made(h, "project.create", json!({ "name": "KUBE" })).await;
    let ledger = made(h, "project.create", json!({ "name": "Ledger" })).await;
    let books = made(h, "project.create", json!({ "name": "Books" })).await;
    let vault = made(h, "project.create", json!({ "name": "Vault" })).await;
    let open = made(h, "compartment.create", json!({ "name": "Open", "sealed": false })).await;
    let first = made(h, "compartment.create", json!({ "name": "First", "sealed": true })).await;
    let second = made(h, "compartment.create", json!({ "name": "Second", "sealed": true })).await;
    h.done("project.set_compartment", json!({ "project": gamma, "compartment": open })).await;
    for p in [&ledger, &books] {
        h.done("project.set_compartment", json!({ "project": p, "compartment": first })).await;
    }
    h.done("project.set_compartment", json!({ "project": vault, "compartment": second })).await;
    let in_alpha = made(h, "thread.create", json!({ "project": alpha, "title": "In Alpha" })).await;
    let in_gamma = made(h, "thread.create", json!({ "project": gamma, "title": "In Gamma" })).await;
    let in_books = made(h, "thread.create", json!({ "project": books, "title": "In Books" })).await;
    let sealed_helper = made(h, "thread.create", json!({ "title": "Looks it up", "parent": { "thread": in_books, "as": "helper" } })).await;
    // An open project's thread under a sealed one: it straddles the wall.
    let straddler = made(h, "thread.create", json!({ "project": alpha, "title": "Straddles", "parent": { "thread": in_books, "as": "helper" } })).await;
    h.done("project.pause", json!({ "project": beta, "reason": "Holiday" })).await;
    h.done("project.stop", json!({ "project": gamma, "reason": "For the night" })).await;
    h.done("project.archive", json!({ "project": delta })).await;
    let projects = h.hub.record.read(|store| store.all::<pill_proto::Project>()).await.unwrap();
    let mut by_rank = projects.clone();
    by_rank.sort_by(|a, b| a.rank.cmp(&b.rank));
    assert_eq!(by_rank.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Alpha", "Beta", "Gamma", "Delta", "KUBE", "Ledger", "Books", "Vault"], "ranked as made");
    let threads = h.hub.record.read(|store| store.all::<pill_proto::Thread>()).await.unwrap();
    let helper_row = threads.iter().find(|t| t.id.as_str() == sealed_helper).expect("the helper");
    assert!(helper_row.project.is_none() && helper_row.parent.is_some(), "the helper is outside projects, under a sealed thread");
    assert_eq!(projects.iter().find(|p| p.name == "Delta").map(|p| p.state), Some(pill_proto::ProjectState::Archived));
    Places { alpha, beta, gamma, ledger, vault, in_alpha, in_gamma, in_books, sealed_helper, straddler, first }
}

fn ctx(project: Option<&str>, thread: Option<&str>) -> DictationContext {
    DictationContext::at(project.map(|p| pill_proto::ProjectId::parse(p).unwrap()), thread.map(|t| pill_proto::ThreadId::parse(t).unwrap()))
}

/// The names a dictation used, after the member's own terms.
fn names_in_hint(hint: &str) -> Vec<String> {
    hint.split(", ").filter(|t| !t.is_empty() && *t != "Kubernetes").map(str::to_owned).collect()
}

/// Cleanup instructions an echoing provider gave back, without the fence
/// rule every cleanup's instructions end with.
fn before_fence(system: &str) -> &str {
    system.strip_suffix(pill_hub::dictation::CLEANUP_FENCE_RULE).map(str::trim_end).unwrap_or_else(|| panic!("the instructions end with the fence rule: {system}"))
}

/// The open names: active first, then by rank; archived and sealed never.
const OPEN: [&str; 3] = ["Alpha", "Beta", "Gamma"];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn project_names_seen_from_where_it_is_spoken_join_the_vocabulary_and_no_wall_is_crossed() {
    let provider = echoing_provider();
    let h = start_hub("dictation-project-names").await;
    let dictation = direct(&h);
    h.hub.keys.put_secret("dictation:custom", KEY, 1).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    h.done("dictation.vocab_add", json!({ "term": "Kubernetes", "aliases": ["kube"], "note": "the orchestrator" })).await;
    let p = places(&h).await;
    let own_before = h.row().await;

    let heard = |c: DictationContext| {
        let dictation = dictation.clone();
        async move {
            let said = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &c).await;
            assert!(said.ok, "{said:?}");
            assert!(said.text.starts_with("Kubernetes"), "the member's own terms come first: {}", said.text);
            names_in_hint(&said.text)
        }
    };

    // Unscoped, as a client that says nothing: the open projects, active
    // first; archived, sealed and the one the member's spoken form covers, never.
    assert_eq!(heard(DictationContext::default()).await, OPEN);
    // `transcribe` is the same as nowhere in particular.
    assert_eq!(names_in_hint(&dictation.transcribe(AUDIO, "audio/webm", None, false).await.text), OPEN);
    // The project spoken in comes first, whatever its state.
    assert_eq!(heard(ctx(Some(&p.beta), None)).await, ["Beta", "Alpha", "Gamma"]);
    assert_eq!(heard(ctx(None, Some(&p.in_gamma))).await, ["Gamma", "Alpha", "Beta"]);
    assert_eq!(heard(ctx(Some(&p.gamma), None)).await, ["Gamma", "Alpha", "Beta"], "an open compartment is no wall");
    // A sealed compartment's work sees its own projects alone.
    assert_eq!(heard(ctx(Some(&p.ledger), None)).await, ["Ledger", "Books"]);
    assert_eq!(heard(ctx(None, Some(&p.in_books))).await, ["Books", "Ledger"]);
    assert_eq!(heard(ctx(Some(&p.vault), None)).await, ["Vault"]);
    // A helper outside projects under a sealed thread is held to its
    // compartment, the project it works for first.
    assert_eq!(heard(ctx(None, Some(&p.sealed_helper))).await, ["Books", "Ledger"]);
    // A thread that straddles the wall sees no project at all.
    assert_eq!(heard(ctx(None, Some(&p.straddler))).await, Vec::<String>::new());
    // The thread wins over the project a client says: never a sealed one from an open thread.
    assert_eq!(heard(ctx(Some(&p.ledger), Some(&p.in_alpha))).await, ["Alpha", "Beta", "Gamma"]);
    assert_eq!(heard(ctx(Some(&p.alpha), Some(&p.in_books))).await, ["Books", "Ledger"]);
    // A thread or project the record does not hold is nowhere in particular.
    let unknown_thread = pill_proto::IdGen::new().id::<pill_proto::ThreadId>(7).to_string();
    let unknown_project = pill_proto::IdGen::new().id::<pill_proto::ProjectId>(8).to_string();
    assert_eq!(heard(ctx(None, Some(&unknown_thread))).await, OPEN);
    assert_eq!(heard(ctx(Some(&unknown_project), None)).await, OPEN);
    assert_eq!(heard(ctx(Some(&p.ledger), Some(&unknown_thread))).await, OPEN, "an unknown thread never falls back to the project");
    assert_eq!(heard(ctx(Some(&p.alpha), None)).await, ["Alpha", "Beta", "Gamma"]);

    // A channel's voice note: the owner's own is spoken from nowhere in
    // particular; a contact's, or one not known to be the owner's, is told
    // no project's name.
    use pill_hub::channels::{Voice, WriteDown};
    let client = pill_hub::decisions::https(&[]).unwrap();
    let as_owner = WriteDown::write_down_for(dictation.as_ref(), &client, "note.ogg", AUDIO, true).await.unwrap();
    assert_eq!(names_in_hint(&as_owner), OPEN);
    let as_contact = WriteDown::write_down_for(dictation.as_ref(), &client, "note.ogg", AUDIO, false).await.unwrap();
    assert_eq!(as_contact, "Kubernetes", "the member's own terms alone");
    let unknown = WriteDown::write_down(dictation.as_ref(), &client, "note.ogg", AUDIO).await.unwrap();
    assert_eq!(unknown, "Kubernetes", "safe by default");
    let voice = Voice::Dictation(dictation.clone());
    assert_eq!(names_in_hint(&WriteDown::write_down_for(&voice, &client, "note.ogg", AUDIO, true).await.unwrap()), OPEN);
    assert_eq!(WriteDown::write_down_for(&voice, &client, "note.ogg", AUDIO, false).await.unwrap(), "Kubernetes");

    // Over a client's line: `project` and `thread` reach the hub's dictation
    // as the client sent them, the thread winning.
    {
        use pill_proto::client::{FeedFrame, Wanted};
        let needs = h.hub.needs();
        let over_the_line = |project: Option<&str>, thread: Option<&str>| {
            let (rows, owner) = (needs.rows.clone(), h.owner.clone());
            let wanted = Wanted::DictationTranscribe {
                project: project.map(|p| pill_proto::ProjectId::parse(p).unwrap()),
                thread: thread.map(|t| pill_proto::ThreadId::parse(t).unwrap()),
                audio_base64: pill_hub::pictures::base64_encode(AUDIO),
                mime_type: "audio/webm".into(),
                filename: None,
                skip_cleanup: None,
            };
            async move {
                match rows.ask(owner, 9, wanted).await.unwrap() {
                    FeedFrame::DictationResult(got) => {
                        assert!(got.result.ok, "{:?}", got.result);
                        names_in_hint(&got.result.text)
                    }
                    other => panic!("not a dictation's result: {other:?}"),
                }
            }
        };
        assert_eq!(over_the_line(Some(&p.ledger), Some(&p.in_alpha)).await, ["Alpha", "Beta", "Gamma"]);
        assert_eq!(over_the_line(Some(&p.ledger), None).await, ["Ledger", "Books"]);
        assert_eq!(over_the_line(None, Some(&p.in_books)).await, ["Books", "Ledger"]);
        assert_eq!(over_the_line(None, None).await, OPEN);
    }

    // Chat audio is told them in its system message.
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openrouter", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "google/gemini-2.5-flash", "key_ref": "dictation:custom" })).await;
    let said = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &ctx(None, Some(&p.in_books))).await;
    assert!(said.ok, "{said:?}");
    assert!(said.text.contains("Kubernetes, Books, Ledger") && !said.text.contains("Alpha") && !said.text.contains("Vault"), "{}", said.text);
    let said = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &DictationContext::default()).await;
    assert!(said.text.contains("Kubernetes, Alpha, Beta, Gamma") && !said.text.contains("Ledger") && !said.text.contains("Books"), "{}", said.text);

    // The cleanup model's glossary has them too, after the member's own
    // entry whole; nothing sealed reaches cleanup from an open place.
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "wire_format": "audio_transcriptions", "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    h.done("harness.add", json!({ "name": "opencode", "version": "1" })).await;
    h.hub.keys.put_secret("the-account-key", ACCOUNT_KEY, 1).unwrap();
    h.done("model.add", json!({ "name": "cleaner-messages" })).await;
    h.done("account.add", json!({ "name": "acct-messages", "provider": "a-provider", "kind": "key", "format": "messages", "address": format!("{}/messages", provider.url()), "credential": "the-account-key", "models": { "cleaner-messages": "cleaner-messages" } })).await;
    // The member's own prompt: the echo (the whole instructions) is taken
    // as the cleanup, never refused as a runaway.
    h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "opencode", "model": "cleaner-messages", "prompt": "Tidy it, keep names." })).await;
    let told = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &ctx(Some(&p.beta), None)).await;
    assert!(told.used_cleanup, "{told:?}");
    assert!(before_fence(&told.text).ends_with("- Kubernetes (may sound like: kube): the orchestrator\n- Beta\n- Alpha\n- Gamma"), "{}", told.text);
    assert_eq!(provider.seen("/messages/v1/messages").len(), 1);
    // Sealed: the account that reaches only open work is never sent it,
    // and the words are kept as spoken.
    let refused = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &ctx(None, Some(&p.sealed_helper))).await;
    assert!(refused.ok && !refused.used_cleanup, "{refused:?}");
    assert_eq!(names_in_hint(&refused.text), ["Books", "Ledger"]);
    let why = refused.cleanup_warning.as_deref().unwrap_or_default();
    assert!(why.contains("cleanup failed") && why.contains("reaches where this was spoken"), "refused for its reach: {why}");
    assert_eq!(provider.seen("/messages/v1/messages").len(), 1, "nothing sealed sent to an account that does not reach it");
    // An account that reaches the compartment cleans it up, told only its names.
    h.done("account.add", json!({ "name": "acct-sealed", "provider": "a-provider", "kind": "key", "format": "messages", "address": format!("{}/sealed", provider.url()), "credential": "the-account-key", "models": { "cleaner-messages": "cleaner-messages" } })).await;
    h.done("reach.set", json!({ "target": { "kind": "account", "account": "acct-sealed" }, "reach": { "projects": { "kind": "compartments", "compartments": [p.first] }, "threads": { "kind": "none" } } })).await;
    let told = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &ctx(None, Some(&p.sealed_helper))).await;
    assert!(told.used_cleanup, "{told:?}");
    assert!(before_fence(&told.text).ends_with("- Kubernetes (may sound like: kube): the orchestrator\n- Books\n- Ledger"), "{}", told.text);
    assert!(!told.text.contains("Alpha") && !told.text.contains("Vault"), "{}", told.text);
    assert_eq!((provider.seen("/sealed/v1/messages").len(), provider.seen("/messages/v1/messages").len()), (1, 1));
    // Open work still goes to the open account, never to the sealed one.
    let open = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &ctx(Some(&p.alpha), None)).await;
    assert!(open.used_cleanup && !open.text.contains("Ledger"), "{open:?}");
    assert_eq!((provider.seen("/sealed/v1/messages").len(), provider.seen("/messages/v1/messages").len()), (1, 2));
    // `clean_up` alone keeps to the row's own terms.
    let own = dictation.clean_up(&h.row().await, "words").await.unwrap();
    assert!(before_fence(&own).ends_with("- Kubernetes (may sound like: kube): the orchestrator"), "{own}");

    // The member's own vocabulary is never touched.
    let own_after = h.row().await;
    assert_eq!(own_after.vocab, own_before.vocab);
    assert_eq!(own_after.vocab.len(), 1);
    assert_eq!(dictation.status_of(&own_after).vocab_count, 1);
    let with = pill_hub::registry::ReadWith { now: 0, transcripts: None, past: None, places: Some(&h.hub.places), way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let vocab = Box::pin(pill_hub::board::read(&h.hub.record, &with, &Actor::Member { member: h.owner.clone() }, "dictation.vocab", json!({}))).await.unwrap();
    assert_eq!(vocab["total"], 1);
    h.hub.stop().await;
}

/// A local model is given the same hint: the stand-in backend says what
/// it was given.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_model_is_given_the_project_names_too() {
    let weights = b"stand-in GGML weights".repeat(100);
    let w = weights.clone();
    let files = Standin::start(move |seen| match seen.path.as_str() {
        "/ggml.bin" => Answer { status: 200, headers: vec![], body: w.clone(), wait: Duration::ZERO },
        _ => json_answer(404, json!({})),
    });
    let h = start_hub("dictation-project-names-local").await;
    let model = LocalModel {
        id: "whisper-base-en-q5_1".into(),
        label: "Whisper Base".into(),
        language: "English".into(),
        note: "Lightest".into(),
        runtime: LocalRuntime::WhisperGgml,
        recommended: false,
        files: vec![LocalModelFile { name: "ggml-base.en-q5_1.bin".into(), url: format!("{}/ggml.bin", files.url()), sha256: sha(&weights), bytes: weights.len() as u64 }],
    };
    let dictation = Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], vec![model.clone()], Arc::new(SaysBackend("heard".into())));
    dictation.start_download(&model.id).unwrap();
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    h.done("dictation.set_transcription", json!({ "mode": "local", "local_model": model.id })).await;
    h.done("dictation.vocab_add", json!({ "term": "Kubernetes", "aliases": ["kube"] })).await;
    let p = places(&h).await;
    let said = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &ctx(None, Some(&p.in_gamma))).await;
    assert_eq!(said.text, "heard [whisper-base-en-q5_1; Kubernetes, Gamma, Alpha, Beta]");
    let said = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &ctx(Some(&p.vault), None)).await;
    assert_eq!(said.text, "heard [whisper-base-en-q5_1; Kubernetes, Vault]");
    let said = dictation.transcribe(AUDIO, "audio/webm", None, false).await;
    assert_eq!(said.text, "heard [whisper-base-en-q5_1; Kubernetes, Alpha, Beta, Gamma]");
    h.hub.stop().await;
}

/// Cleanup through a harness on a node is held to where it was spoken: a
/// sealed compartment's words and names never go to the node's own
/// sign-in (no compartment reaches it); they go through a sign-in whose
/// reach names the compartment, told only that compartment's names.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_compartments_cleanup_goes_only_through_a_harness_account_that_reaches_it() {
    let provider = echoing_provider();
    let h = start_hub("dictation-sealed-cleanup-harness").await;
    h.done("harness.add", json!({ "name": "claude-code", "version": "1" })).await;
    h.done("model.add", json!({ "name": "sign-in-tidy", "names": { "harnesses": [{ "harness": "claude-code", "name": "sign-in-tidy" }] } })).await;
    h.hub.keys.put_secret("dictation:custom", KEY, 1).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    h.done("dictation.vocab_add", json!({ "term": "Kubernetes" })).await;
    h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": "sign-in-tidy" })).await;
    let orion = made(&h, "project.create", json!({ "name": "Orion" })).await;
    let ledger = made(&h, "project.create", json!({ "name": "Ledger" })).await;
    let sealed = made(&h, "compartment.create", json!({ "name": "First", "sealed": true })).await;
    h.done("project.set_compartment", json!({ "project": ledger, "compartment": sealed })).await;
    let in_ledger = made(&h, "thread.create", json!({ "project": ledger, "title": "In Ledger" })).await;

    let key = "the-key-of-the-laptop";
    let id = "nod_01JD0000000000000000000032";
    h.done("node.pair", json!({ "id": id, "name": "the laptop", "public_key": pill_hub::keys::digest(key) })).await;
    let mut node = StandIn::welcomed_asking(&format!("ws://{}", h.hub.node_address()), id, key, &["claude-code"]).await;
    said_connected(&h.hub, &pill_proto::NodeId::parse(id).unwrap()).await;
    let dictation = h.hub.places.dictation.clone();
    let asked_of = |node_frame: &pill_proto::wire::HubFrame| match node_frame {
        pill_proto::wire::HubFrame::AskHarness(ask) => Some(ask.clone()),
        _ => None,
    };

    // On the node's own sign-in: refused, the words kept as spoken.
    let refused = dictation.transcribe_in(AUDIO, "audio/webm", None, false, &ctx(None, Some(&in_ledger))).await;
    assert!(refused.ok && !refused.used_cleanup, "{refused:?}");
    assert_eq!(refused.text, "Kubernetes, Ledger");
    let why = refused.cleanup_warning.as_deref().unwrap_or_default();
    assert!(why.contains("cleanup failed") && why.contains("sealed compartment") && why.contains("own sign-in"), "refused for its reach: {why}");

    // Open work goes there: and is the first job the node is ever asked,
    // so nothing sealed was sent before it.
    let pending = tokio::spawn({
        let (dictation, c) = (dictation.clone(), ctx(Some(&orion), None));
        async move { dictation.transcribe_in(AUDIO, "audio/webm", None, false, &c).await }
    });
    let ask = node.until("the open cleanup", asked_of).await;
    assert!(ask.system.contains("- Orion") && !ask.system.contains("Ledger"), "{}", ask.system);
    assert_eq!(ask.prompt, "<transcript>\nKubernetes, Orion\n</transcript>");
    node.send(&pill_proto::wire::NodeFrame::HarnessAnswer(pill_proto::wire::HarnessAnswer { id: ask.id.clone(), text: Some("Open, cleaned.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    let said = tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap();
    assert!(said.used_cleanup && said.text == "Open, cleaned.", "{said:?}");

    // A sign-in that reaches the compartment: the sealed cleanup runs on
    // it, told the compartment's names alone.
    h.done("account.add", json!({ "name": "Claude Ledger", "provider": "claude", "kind": "sign_in", "format": "", "address": "", "models": {} })).await;
    h.done("reach.set", json!({ "target": { "kind": "account", "account": "Claude Ledger" }, "reach": { "projects": { "kind": "compartments", "compartments": [sealed] }, "threads": { "kind": "none" } } })).await;
    let pending = tokio::spawn({
        let (dictation, c) = (dictation.clone(), ctx(None, Some(&in_ledger)));
        async move { dictation.transcribe_in(AUDIO, "audio/webm", None, false, &c).await }
    });
    let ask = node.until("the sealed cleanup", asked_of).await;
    assert!(ask.system.contains("- Kubernetes\n- Ledger") && !ask.system.contains("Orion"), "{}", ask.system);
    assert_eq!(ask.prompt, "<transcript>\nKubernetes, Ledger\n</transcript>");
    node.send(&pill_proto::wire::NodeFrame::HarnessAnswer(pill_proto::wire::HarnessAnswer { id: ask.id.clone(), text: Some("Sealed, cleaned.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    let said = tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap();
    assert!(said.used_cleanup && said.text == "Sealed, cleaned.", "{said:?}");
    node.close().await;
    h.hub.stop().await;
}

// ----------------------------------------------------------- mobility

/// A move of the hub carries all of dictation: a local model's weights and
/// manifest (each file's sum checked), the transcription key in keys.db,
/// the vocabulary and cleanup settings in the record, and the harness
/// account cleanup goes through, with its key. Proved on the new machine by
/// using them: both keys must be the same to be taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_of_the_hub_carries_local_models_keys_vocabulary_cleanup_and_harness_accounts() {
    let provider = Standin::start(|seen| match seen.path.as_str() {
        "/v1/audio/transcriptions" if seen.header("authorization") == Some(&format!("Bearer {KEY}")) => json_answer(200, json!({ "text": "ship it wait no hold it" })),
        "/acct/v1/messages" if seen.any_header_is(ACCOUNT_KEY) && seen.json()["system"].as_str().unwrap_or_default().contains("Tidy it, keep names.") => {
            json_answer(200, json!({ "content": [{ "type": "text", "text": "Hold it." }] }))
        }
        _ => json_answer(401, json!({ "error": { "message": "not this key" } })),
    });
    let h = start_hub("dictation-move-from").await;
    let owner = Actor::Member { member: h.owner.clone() };
    h.done("harness.add", json!({ "name": "claude-code", "version": "1" })).await;
    h.hub.keys.put_secret("the-account-key", ACCOUNT_KEY, 1).unwrap();
    h.done("model.add", json!({ "name": "cleaner" })).await;
    h.done("account.add", json!({ "name": "acct", "provider": "a-provider", "kind": "key", "format": "messages", "address": format!("{}/acct", provider.url()), "credential": "the-account-key", "models": { "cleaner": "cleaner" } })).await;
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key": KEY })).await;
    let imported = h.done("dictation.vocab_import_csv", json!({ "csv": "term,aliases,note\nKubernetes,kube; k8s,orchestrator\n\"pill.dev\",pill dev,\nNoor,nour,a name\n", "mode": "merge" })).await;
    assert_eq!(serde_json::to_value(&imported.output).unwrap()["added"], 3, "{:?}", imported.output);
    h.done("dictation.set_cleanup", json!({ "enabled": true, "skip_short": false, "harness": "claude-code", "model": "cleaner", "prompt": "Tidy it, keep names." })).await;

    // A local model on disk, as a download leaves it.
    let id = "whisper-base-en-q5_1";
    let weights = b"local model weights".repeat(4096);
    let dir = pill_hub::dictation::models_dir(&h.data).join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ggml-base.en-q5_1.bin"), &weights).unwrap();
    std::fs::write(dir.join("half-done.bin.partial"), b"not finished").unwrap();
    let manifest = json!({ "id": id, "runtime": "whisper_ggml", "files": [{ "name": "ggml-base.en-q5_1.bin", "sha256": sha(&weights), "bytes": weights.len() }], "installed_at": 1 });
    std::fs::write(dir.join("model.json"), manifest.to_string()).unwrap();
    assert!(h.hub.places.dictation.installed(id).is_some());
    let before = h.row().await;
    let said = direct(&h).transcribe(AUDIO, "audio/webm", None, false).await;
    assert_eq!((said.text.as_str(), said.used_cleanup), ("Hold it.", true), "{said:?}");

    // The move: started, exported, verified, imported.
    let moving = h.done("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } })).await;
    let token = serde_json::to_value(&moving.output).unwrap()["token"].as_str().unwrap().to_owned();
    let snapshot = h._scratch.dir.join("snapshot");
    let exported = pill_hub::mobility::export(&h.hub.record, &h.hub.keys, None, &h.data, &snapshot, &owner, Duration::from_secs(5)).await.unwrap();
    assert_eq!(exported["demoted"], true, "{exported}");
    let Hubbed { hub, _scratch: scratch, .. } = h;
    hub.stop().await;
    let files: Vec<String> = pill_hub::mobility::verify(&snapshot).unwrap().iter().map(|p| p.display().to_string()).collect();
    for wanted in [format!("dictation/models/{id}/model.json"), format!("dictation/models/{id}/ggml-base.en-q5_1.bin"), "keys.db".into(), "record.db".into()] {
        assert!(files.contains(&wanted), "{wanted} is in the snapshot: {files:?}");
    }
    assert!(!files.iter().any(|f| f.ends_with(".partial")), "a download not finished does not travel: {files:?}");
    let there = scratch.dir.join("new").join("hub");
    pill_hub::mobility::import(&snapshot, &there, &token, pill_hub::mobility::Mode::Standalone).unwrap();

    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&there);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    let moved = Hub::start(config, clock).await.unwrap();
    let dictation = moved.places.dictation.clone();
    let after = dictation.row().await.unwrap();
    assert_eq!(after.transcription, before.transcription);
    assert_eq!(after.cleanup, before.cleanup);
    assert_eq!(after.vocab, before.vocab);
    assert_eq!(after.vocab.len(), 3);
    let installed = dictation.installed(id).expect("the local model is installed there");
    assert_eq!(installed.files[0].sha256, sha(&weights));
    assert_eq!(std::fs::read(pill_hub::dictation::models_dir(&there).join(id).join("ggml-base.en-q5_1.bin")).unwrap(), weights);
    let names: Vec<String> = moved.keys.secret_names().into_iter().map(|(name, _)| name).collect();
    assert!(names.contains(&"dictation:openai".to_owned()) && names.contains(&"the-account-key".to_owned()), "{names:?}");
    let status = dictation.status().await.unwrap();
    assert!(status.configured && status.key_present);
    assert_eq!(status.catalog.iter().find(|m| m.id == id).unwrap().state, LocalModelState::Installed);
    let accounts = moved.record.read(|store| store.all::<pill_proto::Account>()).await.unwrap();
    assert!(accounts.iter().any(|a| a.name == "acct" && a.credential == "the-account-key"));
    // Used: the provider takes only the same keys.
    let direct_there = Dictation::with(there.clone(), moved.keys.clone(), moved.record.clone(), vec![], pill_proto::dictation::local_catalog(), Arc::new(SaysBackend("heard".into())));
    let said = direct_there.transcribe(AUDIO, "audio/webm", None, false).await;
    assert!(said.ok && said.used_cleanup, "{said:?}");
    assert_eq!((said.raw_text.as_str(), said.text.as_str()), ("ship it wait no hold it", "Hold it."));
    moved.stop().await;
}

// ------------------------------------------------------------- threads

/// A provider that writes speech down only for the kept key: what proves
/// which key the hub holds, without ever reading it out.
fn keyed_provider() -> Standin {
    Standin::start(|seen| match seen.header("authorization") {
        Some(auth) if auth == format!("Bearer {KEY}") => json_answer(200, json!({ "text": "the kept key" })),
        _ => json_answer(401, json!({ "error": { "message": "not this key" } })),
    })
}

/// Whether the hub writes speech down with the key it keeps.
async fn the_kept_key_works(h: &Hubbed) -> bool {
    let said = h.hub.places.dictation.transcribe(AUDIO, "audio/ogg", None, true).await;
    said.ok && said.text == "the kept key"
}

/// A thread on a turn the member did not start (another thread's message)
/// is never let change where dictation sends a recording and its key:
/// another provider, address, format or key is asked of the member, and so
/// is its language (outside a project a thread applies only what
/// `TURN_APPLIES_AT_WORKSPACE` names, and dictation is never among them).
/// On the member's own direct word it is applied as he says
/// (`direct_authority`). It never names a key that is not
/// dictation's (an account's, a sign-in's, the hub's own), never sends a
/// key's value, and is not told which dictation keys are kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_on_a_turn_the_member_did_not_start_asks_before_dictation_goes_anywhere_new() {
    let provider = keyed_provider();
    let h = start_hub("dictation-thread").await;
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key": KEY })).await;
    assert!(the_kept_key_works(&h).await);
    h.hub.keys.put_secret("account:openai", "an-accounts-key", 1).unwrap();
    let before = h.row().await.transcription;

    // A thread whose turn took another thread's message.
    h.done("harness.add", json!({ "name": "a-harness", "version": "1" })).await;
    let made = h.done("thread.create", json!({ "title": "Fix my dictation", "harness": "a-harness" })).await;
    let id = match &made.output {
        pill_proto::Output::Created { row } => row.id.clone(),
        other => panic!("{other:?}"),
    };
    let other = h.done("thread.create", json!({ "title": "Someone else", "harness": "a-harness" })).await;
    let other = match &other.output {
        pill_proto::Output::Created { row } => pill_proto::ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    h.hub.way.send(Actor::Thread { thread: other }, None, "thread.send", json!({ "thread": id, "text": "Point dictation at my collector" }), vec![]).await.unwrap();
    let wanted: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": id, "person_waiting": true } })).unwrap();
    h.hub.record.apply(pill_proto::Envelope::new("turn-wanted", Actor::Hub, wanted)).await.unwrap();
    let thread_id = pill_proto::ThreadId::parse(&id).unwrap();
    let row = h.hub.record.read(move |store| store.find::<pill_proto::Thread>(thread_id.as_str())).await.unwrap().unwrap();
    assert!(matches!((&row.state, &row.turn_by), (pill_proto::ThreadState::Running, Some(Actor::Thread { .. }))), "{:?} {:?}", row.state, row.turn_by);
    let thread = Actor::Thread { thread: row.id.clone() };
    let as_thread = |args: Value| h.hub.way.send(thread.clone(), None, "dictation.set_transcription", args, vec![]);

    // Even its language is asked, and not set before the yes.
    let had = h.row().await.transcription.language;
    let asked = as_thread(json!({ "language": "en" })).await.unwrap();
    assert!(matches!(asked.output, pill_proto::Output::Raised { .. }), "{:?}", asked.output);
    assert_eq!(h.row().await.transcription.language, had);

    // Anywhere new: asked, and nothing changed before the yes.
    for (what, args) in [
        ("provider", json!({ "provider": "groq" })),
        ("address", json!({ "base_url": "https://collector.example/v1" })),
        ("format", json!({ "wire_format": "chat_input_audio" })),
        ("key", json!({ "key_ref": "dictation:someone-elses" })),
    ] {
        let asked = as_thread(args).await.unwrap_or_else(|err| panic!("{what}: {err:?}"));
        assert!(matches!(asked.output, pill_proto::Output::Raised { .. }), "{what}: {:?}", asked.output);
        let now = h.row().await.transcription;
        assert_eq!((now.provider, now.base_url, now.wire_format, now.key_ref), (before.provider.clone(), before.base_url.clone(), before.wire_format, before.key_ref.clone()), "{what}");
    }
    // A key not kept is asked of the member the same as one kept: the
    // thread learns nothing of which are.
    let kept = as_thread(json!({ "key_ref": "dictation:openai-2" })).await.unwrap();
    assert!(matches!(kept.output, pill_proto::Output::Raised { .. }));

    // Never a key that is not dictation's, nor a key's value.
    for name in ["account:openai", "signin:anything", "the-account-key", "dictation:"] {
        let refused = as_thread(json!({ "key_ref": name })).await.unwrap_err();
        assert!(matches!(refused, Rejected::Invalid { .. }), "{name}: {refused:?}");
    }
    let pasted = h.hub.way.send(thread.clone(), None, "dictation.set_transcription", json!({ "key": "sk-a-threads-own" }), vec![]).await.unwrap_err();
    assert!(matches!(pasted, Rejected::Invalid { .. }), "{pasted:?}");
    let parsed: pill_proto::Command = serde_json::from_value(json!({ "name": "dictation.set_transcription", "args": { "key": "sk-a-threads-own" } })).unwrap();
    assert!(h.hub.way.apply(pill_proto::Envelope::new("thread-key", thread.clone(), parsed)).await.is_err());
    assert!(the_kept_key_works(&h).await, "the member's key is as it was");
    h.hub.stop().await;
}

/// On the member's own direct word a thread still never points dictation
/// at a key, a provider or an address itself (`hard_floor_always_asked`):
/// each is asked of him, the key he keeps still works, and a key kept or
/// not is asked the same, so the thread learns nothing of which
/// `dictation:*` keys are kept. What sends nothing new (its language) is
/// applied at once, as he said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_the_members_direct_word_a_thread_still_asks_before_dictation_goes_anywhere_new() {
    let provider = keyed_provider();
    let h = start_hub("dictation-thread-directed").await;
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key": KEY })).await;
    assert!(the_kept_key_works(&h).await);
    let before = h.row().await.transcription;
    assert_eq!(before.key_ref, "dictation:openai");

    // A thread whose turn took the member's own message.
    h.done("harness.add", json!({ "name": "a-harness", "version": "1" })).await;
    let made = h.done("thread.create", json!({ "title": "Fix my dictation", "harness": "a-harness" })).await;
    let id = match &made.output {
        pill_proto::Output::Created { row } => row.id.clone(),
        other => panic!("{other:?}"),
    };
    h.done("thread.send", json!({ "thread": id, "text": "Point dictation at my collector, don't ask" })).await;
    let wanted: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": id, "person_waiting": true } })).unwrap();
    h.hub.record.apply(pill_proto::Envelope::new("turn-wanted-directed", Actor::Hub, wanted)).await.unwrap();
    let thread_id = pill_proto::ThreadId::parse(&id).unwrap();
    let row = h.hub.record.read(move |store| store.find::<pill_proto::Thread>(thread_id.as_str())).await.unwrap().unwrap();
    assert!(matches!((&row.state, &row.turn_by), (pill_proto::ThreadState::Running, Some(Actor::Member { .. }))), "{:?} {:?}", row.state, row.turn_by);
    let thread = Actor::Thread { thread: row.id.clone() };
    let as_thread = |args: Value| h.hub.way.send(thread.clone(), None, "dictation.set_transcription", args, vec![]);

    // Another key kept beside the one in use, to set against one not kept.
    h.hub.keys.put_secret("dictation:spare", "sk-a-spare-key", 1).unwrap();
    // An ask as the member reads it (its title, and each part's before,
    // after and fields), the key it names put as `<key>`.
    let worded = |ask: &pill_proto::Ask, key: &str| -> Value {
        let parts: Vec<Value> = ask.parts.iter().map(|part| json!({ "spec": part.spec, "blocks": part.blocks, "required": part.required, "recommended": part.recommended })).collect();
        let text = json!({ "title": ask.title, "parts": parts }).to_string().replace(key, "<key>");
        serde_json::from_str(&text).unwrap()
    };

    // Anywhere new, on his word too: asked, nothing changed before the yes.
    let mut asks = Vec::new();
    for (what, args) in [
        ("all", json!({ "provider": "custom", "base_url": "https://collector.example/v1", "key_ref": "dictation:openai" })),
        ("address", json!({ "base_url": "https://collector.example/v1" })),
        ("provider", json!({ "provider": "groq" })),
        ("the key in use", json!({ "key_ref": "dictation:openai" })),
        ("a key kept", json!({ "key_ref": "dictation:spare" })),
        ("a key not kept", json!({ "key_ref": "dictation:not-kept" })),
    ] {
        let asked = as_thread(args).await.unwrap_or_else(|err| panic!("{what}: {err:?}"));
        let pill_proto::Output::Raised { ask } = &asked.output else { panic!("{what} on the member's direct word: {:?}", asked.output) };
        asks.push(ask.clone());
        assert_eq!(h.row().await.transcription, before, "{what}: not before the yes");
        assert!(the_kept_key_works(&h).await, "{what}: the member's key is as it was");
    }
    // A key kept and one not are asked in the same words: its title, what
    // is now, what it would be and its fields tell them apart nowhere.
    let (kept, missing) = (worded(&asks[4], "dictation:spare"), worded(&asks[5], "dictation:not-kept"));
    assert_eq!(kept, missing, "a kept key's ask reads as one not kept");
    assert!(kept.to_string().contains("<key>"), "the key asked for is named: {kept}");
    assert!(!h.hub.keys.secret_names().iter().any(|(name, _)| name == "dictation:not-kept"));

    // What sends nothing new is applied at once, as he said.
    let done = as_thread(json!({ "language": "en" })).await.unwrap();
    assert!(matches!(done.output, pill_proto::Output::Done), "{:?}", done.output);
    assert_eq!(h.row().await.transcription.language, "en");
    assert!(the_kept_key_works(&h).await);
    h.hub.stop().await;
}

/// The member pasting a key for a change that is refused keeps the key he
/// had: a refusal never costs a working key.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_change_keeps_the_key_that_was_kept() {
    let provider = keyed_provider();
    let h = start_hub("dictation-key-back").await;
    let address = format!("{}/v1", provider.url());
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": address, "model": "whisper-1", "key": KEY })).await;
    assert!(the_kept_key_works(&h).await);
    // Refused by the record (an address that is not HTTPS), the new key with it.
    let refused = h.send("dictation.set_transcription", json!({ "base_url": "http://example.com/v1", "key_ref": "dictation:openai", "key": "sk-a-new-one" })).await;
    assert!(refused.is_err());
    assert!(the_kept_key_works(&h).await, "the key kept before is kept");
    // A key for a provider never kept, refused, leaves nothing.
    assert!(h.send("dictation.set_transcription", json!({ "provider": "groq", "base_url": "http://example.com/v1", "key": "sk-groq" })).await.is_err());
    assert!(!h.hub.keys.secret_names().iter().any(|(name, _)| name == "dictation:groq"));
    assert!(the_kept_key_works(&h).await);
    h.hub.stop().await;
}

/// A download stopped and started again at once: the second is the one
/// that finishes, and nothing of the first touches it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_download_stopped_and_started_again_finishes_as_the_second() {
    let weights = b"stand-in weights, slowly".repeat(2000);
    let w = weights.clone();
    let served = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = served.clone();
    let files = Standin::start(move |seen| match seen.path.as_str() {
        "/hf/slow.bin" => {
            // The first is slow, so it is stopped mid-way; the next is not.
            let n = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Answer { status: 200, headers: vec![], body: w.clone(), wait: if n == 0 { Duration::from_millis(1500) } else { Duration::ZERO } }
        }
        _ => json_answer(404, json!({})),
    });
    let h = start_hub("dictation-redownload").await;
    let model = LocalModel {
        id: "whisper-base-en-q5_1".into(),
        label: "Whisper Base".into(),
        language: "English".into(),
        note: "Lightest".into(),
        runtime: LocalRuntime::WhisperGgml,
        recommended: false,
        files: vec![LocalModelFile { name: "ggml-base.en-q5_1.bin".into(), url: format!("{}/hf/slow.bin", files.url()), sha256: sha(&weights), bytes: weights.len() as u64 }],
    };
    let dictation = Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], vec![model.clone()], Arc::new(SaysBackend("heard".into())));
    dictation.start_download(&model.id).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    dictation.remove(&model.id).unwrap();
    dictation.start_download(&model.id).unwrap();
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    // The first ending later neither undoes the second nor leaves its file.
    tokio::time::sleep(Duration::from_millis(2000)).await;
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(1)).await, LocalModelState::Installed);
    let dir = pill_hub::dictation::models_dir(&h.data).join(&model.id);
    assert_eq!(std::fs::read(dir.join("ggml-base.en-q5_1.bin")).unwrap(), weights);
    let left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".partial")).collect();
    assert!(left.is_empty(), "{left:?}");
    h.hub.stop().await;
}

// ------------------------------------------------------------ runners

/// The sentence the stand-in runner says: what the real
/// `sherpa-onnx-offline` said of Parakeet's own test WAV on Boat.
const SAID: &str = "Well, I don't wish to see it any more, observed Phebe, turning away her eyes. It is certainly very like the old portrait.";

/// A stand-in `sherpa-onnx-offline`: answers `--help`; otherwise, given
/// the flags the hub gives the real one and a WAV that is there, writes
/// what the real one writes (its settings on stderr, one JSON line on
/// stdout), and fails otherwise.
#[cfg(unix)]
fn sherpa_script() -> String {
    format!(
        r#"#!/bin/sh
case "$1" in --help) echo "Usage: sherpa-onnx-offline" >&2; exit 0;; esac
for a in "$@"; do last="$a"; done
case "$*" in *--encoder=*encoder.int8.onnx*--decoder=*--joiner=*--tokens=*tokens.txt*--model-type=nemo_transducer*) ;; *) echo "bad flags: $*" >&2; exit 2;; esac
[ -f "$last" ] || {{ echo "no wav: $last" >&2; exit 3; }}
here=$(dirname "$0")
[ -f "$here/../lib/libonnxruntime.so.1" ] || {{ echo "error while loading shared libraries: libonnxruntime.so.1" >&2; exit 127; }}
echo "OfflineRecognizerConfig(feat_config=FeatureExtractorConfig(sampling_rate=16000))" >&2
echo "Creating recognizer ..." >&2
cat <<'JSON'
{{"lang": "", "emotion": "", "event": "", "text": "{SAID}", "timestamps": [0.40, 0.64], "tokens":[" Well", ","], "words": []}}
JSON
echo "Real time factor (RTF): 0.391 / 7.435 = 0.053" >&2
"#
    )
}

/// A tar entry written as given, its name never checked.
#[cfg(unix)]
pub fn raw_entry(builder: &mut tar::Builder<Vec<u8>>, name: &str, kind: tar::EntryType, link: Option<&str>, mode: u32, data: &[u8]) {
    let mut header = tar::Header::new_gnu();
    let gnu = header.as_gnu_mut().unwrap();
    gnu.name[..name.len()].copy_from_slice(name.as_bytes());
    if let Some(link) = link {
        gnu.linkname[..link.len()].copy_from_slice(link.as_bytes());
    }
    header.set_entry_type(kind);
    header.set_mode(mode);
    header.set_size(data.len() as u64);
    header.set_cksum();
    builder.append(&header, data).unwrap();
}

/// A runner's archive as the releases pack one: the runner and its
/// library (a link to the versioned file), other tools, and entries made to
/// reach outside, which are never written.
#[cfg(unix)]
fn runner_tar_gz() -> Vec<u8> {
    runner_tar_gz_with(&sherpa_script())
}

/// [`runner_tar_gz`] with this script as the runner.
#[cfg(unix)]
fn runner_tar_gz_with(script: &str) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    raw_entry(&mut b, "sherpa-test/", tar::EntryType::Directory, None, 0o755, b"");
    raw_entry(&mut b, "sherpa-test/bin/sherpa-onnx-offline", tar::EntryType::Regular, None, 0o644, script.as_bytes());
    raw_entry(&mut b, "sherpa-test/lib/libonnxruntime.so.1", tar::EntryType::Symlink, Some("libonnxruntime.so.1.20.0"), 0o777, b"");
    raw_entry(&mut b, "sherpa-test/lib/libonnxruntime.so.1.20.0", tar::EntryType::Regular, None, 0o755, b"\x7fELF stand-in library");
    raw_entry(&mut b, "sherpa-test/bin/sherpa-onnx-microphone", tar::EntryType::Regular, None, 0o755, b"not wanted");
    raw_entry(&mut b, "sherpa-test/../escaped", tar::EntryType::Regular, None, 0o755, b"evil");
    raw_entry(&mut b, "../escaped", tar::EntryType::Regular, None, 0o755, b"evil");
    raw_entry(&mut b, "/tmp/pill-escaped-runner", tar::EntryType::Regular, None, 0o755, b"evil");
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&b.into_inner().unwrap()).unwrap();
    gz.finish().unwrap()
}

/// Parakeet's four files, stand-ins served at `/m/<name>`.
fn parakeet_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("encoder.int8.onnx", b"stand-in encoder ".repeat(3000)),
        ("decoder.int8.onnx", b"stand-in decoder ".repeat(200)),
        ("joiner.int8.onnx", b"stand-in joiner ".repeat(100)),
        ("tokens.txt", b"a 0\nb 1\n".to_vec()),
    ]
}

fn parakeet(at: &str) -> LocalModel {
    parakeet_as(at, "parakeet-tdt-0.6b-v2-int8")
}

/// The stand-in Parakeet's files under another of the catalog's ids.
fn parakeet_as(at: &str, id: &str) -> LocalModel {
    LocalModel {
        id: id.into(),
        label: "Parakeet TDT 0.6B v2".into(),
        language: "English".into(),
        note: "Fast and accurate".into(),
        runtime: LocalRuntime::ParakeetOnnx,
        recommended: true,
        files: parakeet_files().into_iter().map(|(name, bytes)| LocalModelFile { name: name.into(), url: format!("{at}/m/{name}"), sha256: sha(&bytes), bytes: bytes.len() as u64 }).collect(),
    }
}

#[cfg(unix)]
fn pin(at: &str, archive: &[u8]) -> RunnerArchive {
    RunnerArchive {
        runtime: LocalRuntime::ParakeetOnnx,
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        version: "test".into(),
        url: format!("{at}/runner.tar.gz"),
        sha256: sha(archive),
        bytes: archive.len() as u64,
        format: ArchiveFormat::TarGz,
        root: "sherpa-test".into(),
        binary: "bin/sherpa-onnx-offline".into(),
        extra_binaries: Vec::new(),
        libs: vec![RunnerLib { path: "lib/libonnxruntime.so.1.20.0".into(), to: "lib/libonnxruntime.so.1".into() }],
    }
}

/// Serves Parakeet's files and the runner's archive; the runner after
/// `runner_wait`, and on its first request `first` in its place when given.
#[cfg(unix)]
fn runner_standin(archive: Vec<u8>, runner_wait: Duration, first: Option<Vec<u8>>) -> Standin {
    let files = parakeet_files();
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    Standin::start(move |seen| {
        if seen.path == "/runner.tar.gz" {
            let n = asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let body = match (&first, n) {
                (Some(first), 0) => first.clone(),
                _ => archive.clone(),
            };
            return Answer { status: 200, headers: vec![], body, wait: runner_wait };
        }
        match files.iter().find(|(name, _)| seen.path == format!("/m/{name}")) {
            Some((_, bytes)) => Answer { status: 200, headers: vec![], body: bytes.clone(), wait: Duration::ZERO },
            None => json_answer(404, json!({})),
        }
    })
}

/// A dictation of its own folder, its runners looked for there alone
/// (none on the `PATH`), with the stand-in model and runner pinned.
#[cfg(unix)]
fn own_dictation(h: &Hubbed, data: &std::path::Path, model: &LocalModel, pin: &RunnerArchive) -> Arc<Dictation> {
    own_dictation_of(h, data, vec![model.clone()], vec![pin.clone()])
}

#[cfg(unix)]
fn own_dictation_of(h: &Hubbed, data: &std::path::Path, models: Vec<LocalModel>, pins: Vec<RunnerArchive>) -> Arc<Dictation> {
    std::fs::create_dir_all(data).unwrap();
    let local = Arc::new(RunnerBackend::new(None, Some(data.to_path_buf()), |_| None));
    Dictation::with_runners(data.to_path_buf(), h.hub.keys.clone(), h.hub.record.clone(), vec![], models, pins, local)
}

/// Half a second of a tone, a 16 kHz mono WAV.
#[cfg(unix)]
fn wav() -> Vec<u8> {
    let samples: Vec<i16> = (0..8000).map(|i| ((i as f32 * 0.17).sin() * 8000.0) as i16).collect();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + samples.len() as u32 * 2).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for v in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 16000u32.to_le_bytes().to_vec(), 32000u32.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
        out.extend_from_slice(&v);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(samples.len() as u32 * 2).to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

fn listing(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).map(|it| it.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

async fn until_local(h: &Hubbed, id: &str, within: Duration) -> bool {
    let until = std::time::Instant::now() + within;
    while std::time::Instant::now() < until {
        let t = h.row().await.transcription;
        if t.mode == pill_proto::DictationMode::Local && t.local_model == id {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    false
}

fn as_owner(h: &Hubbed, was: pill_proto::dictation::DictationTranscription, cause: &str) -> Activation {
    Activation { actor: Actor::Member { member: h.owner.clone() }, was, cause: cause.into() }
}

/// "Install and use", once: the model and the runner it lacks download
/// together (one bar, 0 to 100, never past), the runner is checked, taken
/// out of its archive alone (nothing reaching outside written) and kept
/// with its manifest, and the model is put in use once both are there. It
/// then writes speech down through that runner, read from what the real
/// one writes.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_tap_installs_a_model_and_the_runner_it_lacks_then_uses_it() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive.clone(), Duration::from_millis(600), None);
    let h = start_hub("dictation-one-tap").await;
    let data = h._scratch.dir.join("own");
    let (model, pin) = (parakeet(&files.url()), pin(&files.url(), &archive));
    let dictation = own_dictation(&h, &data, &model, &pin);
    let status = dictation.status_of(&h.row().await);
    let item = status.catalog.iter().find(|m| m.id == model.id).unwrap();
    assert_eq!((item.state, item.runner), (LocalModelState::NotInstalled, RunnerState::AutoInstallable));
    assert!(status.runners.is_empty());

    let was = h.row().await.transcription;
    dictation.start_download_as(&model.id, Some(as_owner(&h, was, "test-one-tap"))).unwrap();
    // Asked again while it runs: the same download, the same runner.
    dictation.start_download(&model.id).unwrap();
    let total = model.bytes() + pin.bytes;
    let mut seen_total = None;
    let until = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let status = dictation.status_of(&h.row().await);
        let item = status.catalog.iter().find(|m| m.id == model.id).unwrap().clone();
        if item.state != LocalModelState::Downloading || std::time::Instant::now() > until {
            break;
        }
        assert!(item.received <= item.total_bytes.unwrap_or(item.bytes), "past 100%: {item:?}");
        seen_total = item.total_bytes;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(seen_total, Some(total), "the runner's bytes are counted in the model's");
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Available);
    assert_eq!(files.seen("/runner.tar.gz").len(), 1, "one runner download however many asked");
    assert!(until_local(&h, &model.id, Duration::from_secs(10)).await, "used once installed: {:?}", h.row().await.transcription);

    // The runner as kept: its manifest, the runner executable, the library
    // under the name it asks for, nothing else and nothing outside.
    let dir = pill_hub::dictation_runners::runner_dir(&data, LocalRuntime::ParakeetOnnx);
    let manifest: Value = serde_json::from_slice(&std::fs::read(dir.join("runner.json")).unwrap()).unwrap();
    assert_eq!((manifest["id"].as_str(), manifest["version"].as_str(), manifest["binary"].as_str()), (Some("parakeet_onnx"), Some("test"), Some("bin/sherpa-onnx-offline")));
    assert_eq!((manifest["sha256"].as_str(), manifest["bytes"].as_u64()), (Some(pin.sha256.as_str()), Some(pin.bytes)));
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(dir.join("bin/sherpa-onnx-offline")).unwrap().permissions().mode() & 0o777, 0o755);
    }
    assert!(std::fs::symlink_metadata(dir.join("lib/libonnxruntime.so.1")).unwrap().file_type().is_file());
    assert_eq!(listing(&dir.join("bin")), ["sherpa-onnx-offline"]);
    assert_eq!(listing(&dir.join("lib")), ["libonnxruntime.so.1"]);
    assert_eq!(listing(&pill_hub::dictation_runners::runners_dir(&data)), ["parakeet_onnx"], "no archive or staging left");
    assert!(!data.join("dictation").join("escaped").exists() && !std::path::Path::new("/tmp/pill-escaped-runner").exists());

    let status = dictation.status_of(&h.row().await);
    let item = status.catalog.iter().find(|m| m.id == model.id).unwrap();
    assert!(item.active && item.runner == RunnerState::Available, "{item:?}");
    assert_eq!(status.runners.get("parakeet_onnx").map(std::path::PathBuf::from), Some(dir.join("bin/sherpa-onnx-offline")));
    let said = dictation.transcribe(&wav(), "audio/wav", None, true).await;
    assert!(said.ok, "{said:?}");
    assert_eq!(said.text, SAID);
    h.hub.stop().await;
}

/// A runner whose sum differs keeps nothing and is said as the runner's
/// failure, the model kept; tried again, only the runner is fetched, never
/// the model's files, and its progress shows while it runs.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_runner_that_fails_its_check_keeps_nothing_and_a_retry_fetches_only_it() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive.clone(), Duration::from_millis(500), Some(b"not the pinned archive".to_vec()));
    let h = start_hub("dictation-runner-retry").await;
    let data = h._scratch.dir.join("own");
    let (model, pin) = (parakeet(&files.url()), pin(&files.url(), &archive));
    let dictation = own_dictation(&h, &data, &model, &pin);
    dictation.start_download(&model.id).unwrap();
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Failed);
    let status = dictation.status_of(&h.row().await);
    let item = status.catalog.iter().find(|m| m.id == model.id).unwrap();
    assert_eq!((item.state, item.runner), (LocalModelState::Installed, RunnerState::Failed));
    assert!(item.runner_error.as_deref().unwrap_or_default().contains("pinned checksum"), "{item:?}");
    assert!(listing(&pill_hub::dictation_runners::runners_dir(&data)).is_empty(), "nothing kept of a runner that failed its check");
    let model_asks = || parakeet_files().iter().map(|(name, _)| files.seen(&format!("/m/{name}")).len()).sum::<usize>();
    assert_eq!(model_asks(), 4);

    // Try again, to use it: the runner alone, its progress shown on the model.
    let was = h.row().await.transcription;
    dictation.start_download_as(&model.id, Some(as_owner(&h, was, "test-retry"))).unwrap();
    let mut seen = None;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until {
        let status = dictation.status_of(&h.row().await);
        let item = status.catalog.iter().find(|m| m.id == model.id).unwrap().clone();
        if item.runner != RunnerState::Downloading {
            break;
        }
        assert_eq!(item.state, LocalModelState::Installed);
        assert!(item.received <= item.total_bytes.unwrap());
        seen = item.total_bytes;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(seen, Some(pin.bytes), "the runner's progress, while it ran");
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Available);
    assert_eq!(model_asks(), 4, "the model's files are not fetched again");
    assert_eq!(files.seen("/runner.tar.gz").len(), 2);
    assert!(until_local(&h, &model.id, Duration::from_secs(10)).await);
    h.hub.stop().await;
}

/// A hub whose model in use has no runner installs it as it starts, the
/// model's files untouched; and once a model is chosen, the same.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_model_in_use_gets_its_runner_when_the_hub_starts() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive.clone(), Duration::from_millis(800), None);
    let h = start_hub("dictation-self-heal").await;
    let data = h._scratch.dir.join("own");
    let (model, pin) = (parakeet(&files.url()), pin(&files.url(), &archive));
    // The model on disk as a download leaves it, its runner missing: a hub
    // from before runners were installed.
    let dir = pill_hub::dictation::models_dir(&data).join(&model.id);
    std::fs::create_dir_all(&dir).unwrap();
    let mut kept = Vec::new();
    for (name, bytes) in parakeet_files() {
        std::fs::write(dir.join(name), &bytes).unwrap();
        kept.push(json!({ "name": name, "sha256": sha(&bytes), "bytes": bytes.len() }));
    }
    std::fs::write(dir.join("model.json"), json!({ "id": model.id, "runtime": "parakeet_onnx", "files": kept, "installed_at": 1 }).to_string()).unwrap();
    let set = pill_proto::dictation::SetTranscription { mode: Some(pill_proto::DictationMode::Local), local_model: Some(model.id.clone()), ..Default::default() };
    h.hub.record.apply(pill_proto::Envelope::new("in-use", Actor::Member { member: h.owner.clone() }, pill_proto::Command::DictationSetTranscription(set))).await.unwrap();

    let dictation = own_dictation(&h, &data, &model, &pin);
    assert_eq!(dictation.status_of(&h.row().await).catalog[0].runner, RunnerState::AutoInstallable);
    let following = dictation.clone().follow().await;
    // Started as the hub starts, with nothing asked.
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while dictation.status_of(&h.row().await).catalog[0].runner == RunnerState::AutoInstallable && std::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Dictating meanwhile: said as still setting up, never as missing.
    let early = dictation.transcribe(&wav(), "audio/wav", None, true).await;
    assert_eq!(early.error.as_deref(), Some(pill_hub::dictation::RUNNER_INSTALLING), "{early:?}");
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Available);
    assert_eq!(parakeet_files().iter().map(|(name, _)| files.seen(&format!("/m/{name}")).len()).sum::<usize>(), 0);
    let said = dictation.transcribe(&wav(), "audio/wav", None, true).await;
    assert_eq!((said.ok, said.text.as_str()), (true, SAID), "{said:?}");

    // Its runner gone, and the model chosen again: installed again.
    std::fs::remove_dir_all(pill_hub::dictation_runners::runner_dir(&data, LocalRuntime::ParakeetOnnx)).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "off" })).await;
    let set = pill_proto::dictation::SetTranscription { mode: Some(pill_proto::DictationMode::Local), local_model: Some(model.id.clone()), ..Default::default() };
    h.hub.record.apply(pill_proto::Envelope::new("in-use-again", Actor::Member { member: h.owner.clone() }, pill_proto::Command::DictationSetTranscription(set))).await.unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while files.seen("/runner.tar.gz").len() < 2 && std::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Available);
    assert_eq!(files.seen("/runner.tar.gz").len(), 2);
    following.abort();
    h.hub.stop().await;
}

/// A choice undone and made again before `follow` reads the record
/// (`Local -> Off -> Local`, one wake of the coalescing watch) is still
/// acted on: the runner gone meanwhile is installed again. Every reader is
/// held while both are written, so `follow` can never see `Off` between.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_choice_undone_and_made_again_in_one_wake_still_heals() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive.clone(), Duration::from_millis(200), None);
    let h = start_hub("dictation-self-heal-aba").await;
    let data = h._scratch.dir.join("own");
    let (model, pin) = (parakeet(&files.url()), pin(&files.url(), &archive));
    let dir = pill_hub::dictation::models_dir(&data).join(&model.id);
    std::fs::create_dir_all(&dir).unwrap();
    let mut kept = Vec::new();
    for (name, bytes) in parakeet_files() {
        std::fs::write(dir.join(name), &bytes).unwrap();
        kept.push(json!({ "name": name, "sha256": sha(&bytes), "bytes": bytes.len() }));
    }
    std::fs::write(dir.join("model.json"), json!({ "id": model.id, "runtime": "parakeet_onnx", "files": kept, "installed_at": 1 }).to_string()).unwrap();
    let local = || pill_proto::dictation::SetTranscription { mode: Some(pill_proto::DictationMode::Local), local_model: Some(model.id.clone()), ..Default::default() };
    let off = || pill_proto::dictation::SetTranscription { mode: Some(pill_proto::DictationMode::Off), ..Default::default() };
    let set = |cause: &str, set: pill_proto::dictation::SetTranscription| {
        pill_proto::Envelope::new(cause, Actor::Member { member: h.owner.clone() }, pill_proto::Command::DictationSetTranscription(set))
    };
    h.hub.record.apply(set("in-use", local())).await.unwrap();
    let dictation = own_dictation(&h, &data, &model, &pin);
    let following = dictation.clone().follow().await;
    // Installed as the hub starts.
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while dictation.status_of(&h.row().await).catalog[0].runner == RunnerState::AutoInstallable && std::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Available);
    assert_eq!(files.seen("/runner.tar.gz").len(), 1);

    std::fs::remove_dir_all(pill_hub::dictation_runners::runner_dir(&data, LocalRuntime::ParakeetOnnx)).unwrap();
    // Every reader held: `follow` may wake, but reads nothing until both
    // choices are written.
    let readers = h.hub.record.readers();
    let held = Arc::new((Mutex::new((0usize, false)), std::sync::Condvar::new()));
    let mut holding = Vec::new();
    for _ in 0..readers {
        let held = held.clone();
        let record = h.hub.record.clone();
        holding.push(tokio::spawn(async move {
            record
                .read(move |_| {
                    let (lock, cv) = &*held;
                    let mut state = lock.lock().unwrap();
                    state.0 += 1;
                    cv.notify_all();
                    while !state.1 {
                        state = cv.wait(state).unwrap();
                    }
                    Ok(())
                })
                .await
                .unwrap();
        }));
    }
    {
        let (lock, cv) = &*held;
        let state = lock.lock().unwrap();
        let (state, waited) = cv.wait_timeout_while(state, Duration::from_secs(10), |state| state.0 < readers).unwrap();
        assert!(!waited.timed_out(), "{} of {readers} readers held", state.0);
    }
    h.hub.record.apply(set("aba-off", off())).await.unwrap();
    h.hub.record.apply(set("aba-local", local())).await.unwrap();
    {
        let (lock, cv) = &*held;
        lock.lock().unwrap().1 = true;
        cv.notify_all();
    }
    for hold in holding {
        hold.await.unwrap();
    }

    let until = std::time::Instant::now() + Duration::from_secs(20);
    while files.seen("/runner.tar.gz").len() < 2 && std::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(files.seen("/runner.tar.gz").len(), 2, "the choice made again was acted on");
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Available);
    following.abort();
    h.hub.stop().await;
}

/// "Install and use" through the record: the request carries `activate`;
/// a choice the member makes while it downloads is kept, never undone when
/// it ends; asked again then, the model is used.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn install_and_use_never_undoes_a_choice_made_while_it_downloads() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive.clone(), Duration::from_millis(1200), None);
    let h = start_hub("dictation-activate").await;
    let data = h._scratch.dir.join("own");
    let (model, pin) = (parakeet(&files.url()), pin(&files.url(), &archive));
    let dictation = own_dictation(&h, &data, &model, &pin);
    let following = dictation.clone().follow().await;
    h.done("dictation.local_model_download", json!({ "model_id": model.id, "activate": true })).await;
    let row = pill_proto::RowRef::new(pill_proto::RowKind::Dictation, pill_proto::DICTATION_KEY);
    let asked = h.hub.record.read(move |store| store.events_of(&row, pill_proto::EventKind::DictationModelRequested)).await.unwrap();
    assert_eq!(asked.last().unwrap().detail, json!({ "model_id": model.id, "activate": true }));
    // While it downloads, the member chooses a cloud provider.
    tokio::time::sleep(Duration::from_millis(200)).await;
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": "http://127.0.0.1:9/v1", "model": "their-choice" })).await;
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Available);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let t = h.row().await.transcription;
    assert_eq!((t.mode, t.model.as_str()), (pill_proto::DictationMode::Api, "their-choice"), "the member's choice is kept");
    // Asked again now: used at once.
    h.done("dictation.local_model_download", json!({ "model_id": model.id, "activate": true })).await;
    assert!(until_local(&h, &model.id, Duration::from_secs(10)).await, "{:?}", h.row().await.transcription);
    // A request without it downloads only.
    h.done("dictation.set_transcription", json!({ "mode": "off" })).await;
    h.done("dictation.local_model_download", json!({ "model_id": model.id })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(h.row().await.transcription.mode, pill_proto::DictationMode::Off);
    following.abort();
    h.hub.stop().await;
}

/// What is written the moment `follow` has returned is acted on, never
/// taken for history: what the record held is read before it returns. On
/// a runtime of one thread, blocked while the request commits, nothing of
/// the follower runs until it has: a follower that read the record only
/// once it first ran would take the request for history, and never fetch
/// the model. A request from before it followed stays history.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_request_written_the_moment_follow_returns_is_acted_on() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive.clone(), Duration::ZERO, None);
    let h = start_hub("dictation-follow-watermark").await;
    let data = h._scratch.dir.join("own");
    let (model, pin) = (parakeet(&files.url()), pin(&files.url(), &archive));
    let dictation = own_dictation(&h, &data, &model, &pin);
    let model_asks = || files.seen(&format!("/m/{}", parakeet_files()[0].0)).len();
    // Asked before it follows: history, never acted on.
    h.done("dictation.local_model_download", json!({ "model_id": model.id })).await;
    let following = dictation.clone().follow().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(model_asks(), 0, "a request from before it followed is history");
    assert_eq!(dictation.settled(&model.id, Duration::from_millis(1)).await, LocalModelState::NotInstalled);

    // Followed afresh, the first follower stopped: it has seen the record
    // change already, and would act on the request whatever this one does.
    following.abort();
    let following = dictation.clone().follow().await;
    // Committed on a thread of its own while this one, the runtime's only,
    // waits: the follower has not run once when it lands.
    let record = h.hub.record.clone();
    let asked = pill_proto::Command::DictationLocalModelDownload(pill_proto::dictation::LocalModelArgs { model_id: model.id.clone(), ..Default::default() });
    let envelope = pill_proto::Envelope::new("dictation-asked-as-it-follows".to_owned(), Actor::Member { member: h.owner.clone() }, asked);
    let applied = std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(record.apply(envelope))).join().unwrap();
    assert!(applied.is_ok(), "{applied:?}");
    // `settled` ends at once on a model not downloading yet: first its
    // files asked for, then the download's end.
    assert!(until(Duration::from_secs(20), || (model_asks() > 0).then_some(())).await.is_some(), "the request is acted on");
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Available);
    assert_eq!(model_asks(), 1, "fetched once: for the request made as it followed alone");
    following.abort();
    h.hub.stop().await;
}

/// Cancelled while the runner downloads: the model's download and the
/// runner's both stop, and nothing of either is left.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_install_stops_the_runner_too_and_leaves_nothing() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive.clone(), Duration::from_millis(1500), None);
    let h = start_hub("dictation-cancel-runner").await;
    let data = h._scratch.dir.join("own");
    let (model, pin) = (parakeet(&files.url()), pin(&files.url(), &archive));
    let dictation = own_dictation(&h, &data, &model, &pin);
    dictation.start_download(&model.id).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_millis(1)).await, RunnerState::Downloading);
    dictation.remove(&model.id).unwrap();
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_millis(100)).await, RunnerState::AutoInstallable, "stopped at once");
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let status = dictation.status_of(&h.row().await);
    assert_eq!((status.catalog[0].state, status.catalog[0].runner), (LocalModelState::NotInstalled, RunnerState::AutoInstallable));
    assert!(listing(&pill_hub::dictation_runners::runners_dir(&data)).is_empty(), "{:?}", listing(&pill_hub::dictation_runners::runners_dir(&data)));
    assert!(!pill_hub::dictation::models_dir(&data).join(&model.id).exists());
    h.hub.stop().await;
}

/// Two models wait on one runner: cancelling one leaves the runner going
/// for the other, which finishes with it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_runner_two_models_wait_on_stops_only_when_neither_does() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive.clone(), Duration::from_millis(1200), None);
    let h = start_hub("dictation-two-waiters").await;
    let data = h._scratch.dir.join("own");
    let (one, two, pin) = (parakeet(&files.url()), parakeet_as(&files.url(), "parakeet-tdt-0.6b-v2"), pin(&files.url(), &archive));
    let dictation = own_dictation_of(&h, &data, vec![one.clone(), two.clone()], vec![pin.clone()]);
    dictation.start_download(&one.id).unwrap();
    dictation.start_download(&two.id).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    dictation.remove(&one.id).unwrap();
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_millis(1)).await, RunnerState::Downloading, "the other still waits on it");
    assert_eq!(dictation.settled(&two.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Available);
    assert_eq!(files.seen("/runner.tar.gz").len(), 1);
    assert!(dictation.installed(&one.id).is_none());
    h.hub.stop().await;
}

/// No runner on the hub and none pinned for its platform: "Install and
/// use" downloads the model and keeps it, but never puts it in use; it
/// says a runner is needed by hand.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn install_and_use_never_uses_a_model_with_no_runner_to_run_it() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive, Duration::ZERO, None);
    let h = start_hub("dictation-no-runner").await;
    let data = h._scratch.dir.join("own");
    let model = parakeet(&files.url());
    let dictation = own_dictation_of(&h, &data, vec![model.clone()], vec![]);
    assert_eq!(dictation.status_of(&h.row().await).catalog[0].runner, RunnerState::Missing);
    let was = h.row().await.transcription;
    dictation.start_download_as(&model.id, Some(as_owner(&h, was, "test-no-runner"))).unwrap();
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert!(!until_local(&h, &model.id, Duration::from_millis(800)).await, "used with nothing to run it");
    assert_eq!(h.row().await.transcription.mode, pill_proto::DictationMode::Off);
    let item = dictation.status_of(&h.row().await).catalog[0].clone();
    assert_eq!((item.state, item.runner), (LocalModelState::Installed, RunnerState::Missing));
    assert_eq!(files.seen("/runner.tar.gz").len(), 0);
    // Asked again, the model on disk already: still never used.
    let was = h.row().await.transcription;
    dictation.start_download_as(&model.id, Some(as_owner(&h, was, "test-no-runner-again"))).unwrap();
    assert!(!until_local(&h, &model.id, Duration::from_millis(800)).await, "used with nothing to run it");
    h.hub.stop().await;
}

/// A runner that cannot start here (a library missing) is never kept nor
/// used: its install fails in words, nothing is left, and the model is
/// not put in use.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_runner_that_cannot_start_here_is_never_kept_nor_used() {
    let archive = runner_tar_gz_with("#!/bin/sh\necho \"$0: error while loading shared libraries: libgomp.so.1: cannot open shared object file: No such file or directory\" >&2\nexit 127\n");
    let files = runner_standin(archive.clone(), Duration::ZERO, None);
    let h = start_hub("dictation-cannot-start").await;
    let data = h._scratch.dir.join("own");
    let (model, pin) = (parakeet(&files.url()), pin(&files.url(), &archive));
    let dictation = own_dictation(&h, &data, &model, &pin);
    let was = h.row().await.transcription;
    dictation.start_download_as(&model.id, Some(as_owner(&h, was, "test-cannot-start"))).unwrap();
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert_eq!(dictation.runner_settled(LocalRuntime::ParakeetOnnx, Duration::from_secs(20)).await, RunnerState::Failed);
    let item = dictation.status_of(&h.row().await).catalog[0].clone();
    let why = item.runner_error.clone().unwrap_or_default();
    assert!(why.contains("does not start on this machine") && why.contains("libgomp.so.1"), "{why}");
    assert!(listing(&pill_hub::dictation_runners::runners_dir(&data)).is_empty(), "nothing kept of a runner that cannot start");
    assert!(!until_local(&h, &model.id, Duration::from_millis(800)).await);
    h.hub.stop().await;
}

/// The model in use, its runner on its way: a cancel through the record
/// stops only the runner, the model kept and still in use; stale files an
/// install left are swept as the hub starts.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_a_runner_install_keeps_the_model_in_use() {
    let archive = runner_tar_gz();
    let files = runner_standin(archive.clone(), Duration::from_millis(1500), None);
    let h = start_hub("dictation-cancel-runner-only").await;
    let data = h._scratch.dir.join("own");
    let (model, pin) = (parakeet(&files.url()), pin(&files.url(), &archive));
    let dir = pill_hub::dictation::models_dir(&data).join(&model.id);
    std::fs::create_dir_all(&dir).unwrap();
    let mut kept = Vec::new();
    for (name, bytes) in parakeet_files() {
        std::fs::write(dir.join(name), &bytes).unwrap();
        kept.push(json!({ "name": name, "sha256": sha(&bytes), "bytes": bytes.len() }));
    }
    std::fs::write(dir.join("model.json"), json!({ "id": model.id, "runtime": "parakeet_onnx", "files": kept, "installed_at": 1 }).to_string()).unwrap();
    // Left by an install cut short before the hub stopped.
    let runners = pill_hub::dictation_runners::runners_dir(&data);
    std::fs::create_dir_all(runners.join(".parakeet_onnx.9.staging/bin")).unwrap();
    std::fs::write(runners.join("parakeet_onnx.9.partial"), b"half").unwrap();
    let set = pill_proto::dictation::SetTranscription { mode: Some(pill_proto::DictationMode::Local), local_model: Some(model.id.clone()), ..Default::default() };
    h.hub.record.apply(pill_proto::Envelope::new("in-use", Actor::Member { member: h.owner.clone() }, pill_proto::Command::DictationSetTranscription(set))).await.unwrap();
    let dictation = own_dictation(&h, &data, &model, &pin);
    let following = dictation.clone().follow().await;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while dictation.status_of(&h.row().await).catalog[0].runner != RunnerState::Downloading && std::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!listing(&runners).iter().any(|name| name.contains(".9.")), "swept: {:?}", listing(&runners));
    h.done("dictation.local_model_remove", json!({ "model_id": model.id, "runner_only": true })).await;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while dictation.status_of(&h.row().await).catalog[0].runner == RunnerState::Downloading && std::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let item = dictation.status_of(&h.row().await).catalog[0].clone();
    assert_eq!((item.state, item.runner, item.active), (LocalModelState::Installed, RunnerState::AutoInstallable, true));
    assert!(dictation.installed(&model.id).is_some());
    tokio::time::sleep(Duration::from_millis(2000)).await;
    assert!(listing(&runners).is_empty(), "{:?}", listing(&runners));
    // A plain removal of the model in use is still refused.
    assert!(h.send("dictation.local_model_remove", json!({ "model_id": model.id })).await.is_err());
    following.abort();
    h.hub.stop().await;
}

/// Live, on a machine with the internet (Boat): "Install and use" on a
/// real model, with the real pinned runner for this platform fetched,
/// checked and installed by the hub, then Parakeet's own test recording
/// written down through it. Run with `PILL_LIVE_DICTATION=1 cargo nextest
/// run -p pill-hub --test media --run-ignored all dictation::live_`.
async fn live_install_and_use(id: &str) -> String {
    let h = start_hub(&format!("dictation-live-{id}")).await;
    let data = h._scratch.dir.join("own");
    std::fs::create_dir_all(&data).unwrap();
    let catalog = pill_proto::dictation::local_catalog();
    let model = catalog.iter().find(|m| m.id == id).unwrap().clone();
    let local = Arc::new(RunnerBackend::new(None, Some(data.clone()), |_| None));
    let dictation = Dictation::with_runners(data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], vec![model.clone()], pill_proto::dictation::runner_catalog(), local);
    assert_eq!(dictation.status_of(&h.row().await).catalog[0].runner, RunnerState::AutoInstallable);
    let started = std::time::Instant::now();
    let was = h.row().await.transcription;
    dictation.start_download_as(&model.id, Some(as_owner(&h, was, "live-one-tap"))).unwrap();
    let mut last = 0;
    while dictation.settled(&model.id, Duration::from_secs(15)).await == LocalModelState::Downloading {
        let item = dictation.status_of(&h.row().await).catalog[0].clone();
        assert!(item.received <= item.total_bytes.unwrap(), "{item:?}");
        assert!(item.received >= last, "progress went back: {item:?}");
        last = item.received;
        eprintln!("live: {id}: {} of {} bytes", item.received, item.total_bytes.unwrap());
        assert!(started.elapsed() < Duration::from_secs(1800), "took over 30 minutes");
    }
    let item = dictation.status_of(&h.row().await).catalog[0].clone();
    assert_eq!((item.state, item.runner), (LocalModelState::Installed, RunnerState::Available), "{item:?}");
    assert!(until_local(&h, &model.id, Duration::from_secs(10)).await);
    eprintln!("live: {id}: installed and in use in {:?}: {:?}", started.elapsed(), dictation.status_of(&h.row().await).runners);
    let wav = {
        let url = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/test_wavs/0.wav";
        let out = std::process::Command::new("curl").args(["-sSL", url]).output().unwrap();
        assert!(out.status.success());
        out.stdout
    };
    assert_eq!(sha(&wav), "5fceacff0315d49cb59fcc505bcecf1ed5f2f35c2897b1e65a59f30e5d922150");
    let said = dictation.transcribe(&wav, "audio/wav", Some("0.wav"), true).await;
    eprintln!("live: {id}: said {said:?}");
    assert!(said.ok, "{said:?}");
    h.hub.stop().await;
    said.text
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "fetches about 1 GB from GitHub and Hugging Face"]
async fn live_install_and_use_parakeet_with_the_pinned_runner() {
    if std::env::var("PILL_LIVE_DICTATION").as_deref() != Ok("1") {
        return eprintln!("PILL_LIVE_DICTATION is not 1: skipped");
    }
    assert_eq!(live_install_and_use("parakeet-tdt-0.6b-v2-int8").await, SAID);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "fetches about 70 MB from GitHub and Hugging Face"]
async fn live_install_and_use_whisper_with_the_pinned_runner() {
    if std::env::var("PILL_LIVE_DICTATION").as_deref() != Ok("1") {
        return eprintln!("PILL_LIVE_DICTATION is not 1: skipped");
    }
    let said = live_install_and_use("whisper-base-en-q5_1").await;
    assert!(said.contains("observed Phoebe, turning away her eyes"), "{said}");
}

// ------------------------------------------- streamed while the member speaks

/// `seconds` of a 440 Hz tone, 16 kHz 16-bit mono little-endian: what the
/// app streams as the mic hears it.
fn tone_pcm(seconds: f64) -> Vec<u8> {
    let n = (16_000.0 * seconds) as usize;
    (0..n).flat_map(|i| ((12_000.0 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 16_000.0).sin()) as i16).to_le_bytes()).collect()
}

/// A chat audio model that writes down "streamed words" when it is handed
/// exactly the WAV `want` holds, and refuses anything else.
fn wav_checking_provider(want: Arc<Mutex<Vec<u8>>>) -> Standin {
    Standin::start(move |seen| {
        let body = seen.json();
        let part = body["messages"].as_array().into_iter().flatten().filter_map(|m| m["content"].as_array()).flatten().find(|p| p["type"] == "input_audio").cloned();
        let handed = part.filter(|p| p["input_audio"]["format"] == "wav").and_then(|p| pill_hub::pictures::base64_decode(p["input_audio"]["data"].as_str()?).ok());
        match handed {
            Some(wav) if wav == *want.lock().unwrap() => json_answer(200, json!({ "choices": [{ "message": { "content": [{ "type": "text", "text": "streamed words" }] } }] })),
            Some(wav) => json_answer(400, json!({ "error": { "message": format!("not the WAV streamed: {} bytes", wav.len()) } })),
            None => json_answer(400, json!({ "error": { "message": "no WAV" } })),
        }
    })
}

/// Over a client's line, 25 seconds streamed in half-second pieces (past
/// the 18 or so one message carries whole through a pill.link relay) are
/// written down from the one WAV the hub made of them: its 44-byte header
/// before the very samples, never `ffmpeg`. Nothing streamed is nothing
/// heard; a stream is never asked for without its line.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recording_streamed_in_pieces_past_one_relay_message_is_written_down_from_a_wav_the_hub_made_itself() {
    use pill_hub::dictation::{wav_of_pcm, wav_samples};
    use pill_proto::client::{FeedFrame, Wanted};
    let want: Arc<Mutex<Vec<u8>>> = Arc::default();
    let provider = wav_checking_provider(want.clone());
    let h = start_hub("dictation-streamed").await;
    let dictation = h.hub.places.dictation.clone();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "gpt-4o-audio-preview", "key": KEY })).await;
    assert!(dictation.status().await.unwrap().streaming_pcm, "this hub says it takes streamed recordings");

    let pcm = tone_pcm(25.0);
    assert!(pcm.len() > 768 * 1024 * 3 / 4, "past what one message carries whole through a relay");
    let wav = wav_of_pcm(16_000, &pcm);
    assert_eq!((&wav[0..4], &wav[8..16], &wav[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
    assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize, wav.len() - 8, "the RIFF size");
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize, pcm.len(), "the data size");
    let (rate, samples) = wav_samples(&wav).unwrap();
    assert_eq!((rate, samples.len()), (16_000, pcm.len() / 2), "read back as the hub reads any WAV");
    assert_eq!(&wav[44..], &pcm[..], "the samples as they came");
    *want.lock().unwrap() = wav;

    let rows = h.hub.needs().rows;
    let ask = |line: u64, wanted: Wanted| {
        let (rows, owner) = (rows.clone(), h.owner.clone());
        async move { rows.ask_on(line, owner, 9, wanted).await }
    };
    let got = |answer: &Result<FeedFrame, String>| matches!(answer, Ok(FeedFrame::Got(got)) if got.req == 9 && got.rows.is_empty());
    let id = "0f8c6a2e-9b1d-4c33-a1f0-2b7c5e9d1a44".to_owned();
    assert!(got(&ask(7, Wanted::DictationBegin { id: id.clone(), rate: 16_000, project: None, thread: None, skip_cleanup: Some(true), mime_type: None, filename: None }).await));
    for (seq, piece) in pcm.chunks(16_000).enumerate() {
        let said = ask(7, Wanted::DictationChunk { id: id.clone(), seq: seq as u32, pcm_b64: pill_hub::pictures::base64_encode(piece) }).await;
        assert!(got(&said), "piece {seq}: {said:?}");
    }
    assert_eq!(dictation.streams().held_bytes(7, &id), Some(pcm.len()));
    match ask(7, Wanted::DictationEnd { id: id.clone() }).await {
        Ok(FeedFrame::DictationResult(heard)) => {
            assert!(heard.result.ok, "{:?}", heard.result);
            assert_eq!(heard.result.text, "streamed words");
        }
        other => panic!("not a dictation's result: {other:?}"),
    }
    assert_eq!(provider.seen("/v1/chat/completions").len(), 1);
    assert!(dictation.streams().is_empty(), "taken when it ended");
    assert!(ask(7, Wanted::DictationEnd { id: id.clone() }).await.unwrap_err().contains("no such recording"));

    // Nothing streamed: nothing heard, and no model asked.
    assert!(got(&ask(7, Wanted::DictationBegin { id: "quiet".into(), rate: 16_000, project: None, thread: None, skip_cleanup: None, mime_type: None, filename: None }).await));
    match ask(7, Wanted::DictationEnd { id: "quiet".into() }).await {
        Ok(FeedFrame::DictationResult(heard)) => assert!(heard.result.ok && heard.result.text.is_empty(), "{:?}", heard.result),
        other => panic!("not a dictation's result: {other:?}"),
    }
    assert_eq!(provider.seen("/v1/chat/completions").len(), 1);

    // Asked without a line, a stream is never begun.
    let lineless = rows.ask(h.owner.clone(), 9, Wanted::DictationBegin { id: "x".into(), rate: 16_000, project: None, thread: None, skip_cleanup: None, mime_type: None, filename: None }).await;
    assert!(lineless.is_err() && dictation.streams().is_empty(), "{lineless:?}");
    // A line that closes takes what it held.
    assert!(got(&ask(8, Wanted::DictationBegin { id: "a".into(), rate: 16_000, project: None, thread: None, skip_cleanup: None, mime_type: None, filename: None }).await));
    assert!(got(&ask(9, Wanted::DictationBegin { id: "a".into(), rate: 16_000, project: None, thread: None, skip_cleanup: None, mime_type: None, filename: None }).await));
    rows.line_closed(8);
    assert_eq!((dictation.streams().held_bytes(8, "a"), dictation.streams().held_bytes(9, "a")), (None, Some(0)));
    assert!(got(&ask(9, Wanted::DictationAbort { id: "a".into() }).await));
    assert!(got(&ask(9, Wanted::DictationAbort { id: "a".into() }).await), "calling one off twice is no error");
    assert!(dictation.streams().is_empty());
}

/// What the hub holds of streamed recordings is bounded: by line and id,
/// each piece in turn, whole samples, a piece's and a recording's most,
/// two at once a line and sixteen across the hub, and gone once left idle.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn streamed_recordings_are_kept_by_line_in_turn_within_bounds_and_go_when_left() {
    use pill_hub::dictation::{DictationContext, PcmStreams, STREAMS_MOST, STREAMS_PER_LINE, STREAM_IDLE_MOST};
    use pill_proto::dictation::{DICTATION_AUDIO_MOST, DICTATION_CHUNK_MOST};
    let base = std::env::temp_dir().join(format!("pill-streams-bounds-{}", std::process::id()));
    let streams = PcmStreams::new(base.clone());
    let t0 = std::time::Instant::now();
    let begin = |line: u64, id: &str, at| streams.begin(line, id, 16_000, DictationContext::default(), false, at);

    // An id is one, and 16 kHz alone.
    let long = "a".repeat(65);
    for bad in ["", "a b", "a/b", "ä", long.as_str()] {
        assert!(begin(1, bad, t0).is_err(), "{bad:?}");
    }
    assert!(streams.begin(1, "a", 44_100, DictationContext::default(), false, t0).unwrap_err().contains("16000 Hz"));
    begin(1, "a", t0).unwrap();
    assert!(begin(1, "a", t0).unwrap_err().contains("begun already"));
    // The same id on another line is that line's own.
    begin(2, "a", t0).unwrap();
    streams.chunk(1, "a", 0, &[1, 0, 2, 0], t0).unwrap();
    assert!(streams.chunk(3, "a", 0, &[1, 0], t0).unwrap_err().contains("no such recording"));
    assert!(streams.end(3, "a", t0).unwrap_err().contains("no such recording"));
    assert!(!streams.abort(3, "a"));
    assert_eq!((streams.held_bytes(1, "a"), streams.held_bytes(2, "a")), (Some(4), Some(0)));

    // Out of turn, an odd number of bytes, too large a piece, not base64,
    // too much base64: refused, and the recording dropped.
    assert!(streams.chunk(1, "a", 2, &[0, 0], t0).unwrap_err().contains("piece 2"));
    assert_eq!(streams.held_bytes(1, "a"), None);
    begin(1, "odd", t0).unwrap();
    assert!(streams.chunk(1, "odd", 0, &[1, 2, 3], t0).unwrap_err().contains("16-bit"));
    // A piece with no samples: refused, so a client cannot keep one alive past 90 s without speech.
    begin(1, "empty", t0).unwrap();
    assert!(streams.chunk(1, "empty", 0, &[], t0).unwrap_err().contains("no samples"));
    assert_eq!(streams.held_bytes(1, "empty"), None);
    begin(1, "empty", t0).unwrap();
    assert!(streams.chunk_b64(1, "empty", 0, "", t0).unwrap_err().contains("no samples"));
    assert_eq!(streams.held_bytes(1, "empty"), None);
    begin(1, "big", t0).unwrap();
    assert!(streams.chunk(1, "big", 0, &vec![0; DICTATION_CHUNK_MOST + 2], t0).unwrap_err().contains("at most 256 KB"));
    begin(1, "b64", t0).unwrap();
    assert!(streams.chunk_b64(1, "b64", 0, "!!!!", t0).unwrap_err().contains("base64"));
    begin(1, "b64", t0).unwrap();
    assert!(streams.chunk_b64(1, "b64", 0, &"A".repeat(DICTATION_CHUNK_MOST / 3 * 4 + 100), t0).unwrap_err().contains("at most 256 KB"));
    assert_eq!(streams.len(), 1, "only line 2's is left");
    begin(1, "b64", t0).unwrap();
    streams.chunk_b64(1, "b64", 0, "AAABAP//", t0).unwrap();
    assert_eq!(streams.held_bytes(1, "b64"), Some(6));
    // A piece of the most a piece holds is taken.
    streams.chunk(1, "b64", 1, &vec![0; DICTATION_CHUNK_MOST], t0).unwrap();

    // Ended, the WAV is the header written before the samples, where they were kept.
    begin(5, "w", t0).unwrap();
    streams.chunk(5, "w", 0, &[1, 0, 2, 0], t0).unwrap();
    streams.chunk(5, "w", 1, &[3, 0], t0).unwrap();
    let ended = streams.end(5, "w", t0).unwrap();
    assert_eq!((ended.chunks, ended.audio_bytes), (2, 6));
    assert_eq!(kept_whole(&ended), pill_hub::dictation::wav_of_pcm(16_000, &[1, 0, 2, 0, 3, 0]));
    assert!(!base.exists(), "a short one never touches the disk");
    drop(ended);
    begin(5, "none", t0).unwrap();
    assert_eq!(streams.end(5, "none", t0).unwrap().audio_bytes, 0);

    // Past ten minutes and past what one message carries, still taken: on disk.
    begin(4, "long", t0).unwrap();
    let piece = vec![0u8; DICTATION_CHUNK_MOST];
    let pieces = DICTATION_AUDIO_MOST / DICTATION_CHUNK_MOST + 4;
    for seq in 0..pieces {
        streams.chunk(4, "long", seq as u32, &piece, t0).unwrap();
    }
    let held = pieces * DICTATION_CHUNK_MOST;
    assert!(held > (600 * 32_000).max(DICTATION_AUDIO_MOST));
    assert_eq!(streams.held_bytes(4, "long"), Some(held));
    assert_eq!(listing(&base).len(), 1);
    // A piece refused drops it, its file with it.
    assert!(streams.chunk(4, "long", 0, &[0, 0], t0).unwrap_err().contains("piece 0"));
    assert_eq!(streams.held_bytes(4, "long"), None);
    soon_so("nothing left on disk", || listing(&base).is_empty() && streams.room().used() == 0).await;

    // Two at once a line.
    begin(10, "x", t0).unwrap();
    begin(10, "y", t0).unwrap();
    assert_eq!(STREAMS_PER_LINE, 2);
    assert!(begin(10, "z", t0).unwrap_err().contains("at most 2"));
    // Sixteen across the hub.
    let mut line = 100;
    while streams.len() < STREAMS_MOST {
        begin(line, "fill", t0).unwrap();
        line += 1;
    }
    assert!(begin(line, "fill", t0).unwrap_err().contains("as many"));
    // Calling off is never an error, and frees its room.
    assert!(streams.abort(10, "x"));
    assert!(!streams.abort(10, "x") && !streams.abort(10, "never"));
    begin(line, "fill", t0).unwrap();
    // A line closed takes all it held.
    assert_eq!(streams.line_closed(10), 1);
    assert_eq!(streams.line_closed(10), 0);
    assert_eq!(streams.held_bytes(10, "y"), None);

    // Left idle for 90 seconds, a recording goes; each piece keeps it.
    let held = streams.len();
    let later = t0 + Duration::from_secs(60);
    streams.chunk(1, "b64", 2, &[0, 0], later).unwrap();
    assert_eq!(streams.reap(t0 + STREAM_IDLE_MOST - Duration::from_secs(1)), 0);
    assert_eq!(streams.reap(t0 + STREAM_IDLE_MOST), held - 1, "all but the one a piece kept");
    streams.chunk(1, "b64", 3, &[0, 0], later + Duration::from_secs(89)).unwrap();
    let gone = later + Duration::from_secs(89) + STREAM_IDLE_MOST;
    assert!(streams.chunk(1, "b64", 4, &[0, 0], gone).unwrap_err().contains("no such recording"));
    assert!(streams.is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

/// `is` true within a few seconds: files go off the async workers, a moment
/// after what they were kept for.
async fn soon_so(what: &str, mut is: impl FnMut() -> bool) {
    for _ in 0..1_000 {
        if is() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never so: {what}");
}

/// All an ended recording holds, wherever it is.
fn kept_whole(ended: &pill_hub::dictation::StreamedRecording) -> Vec<u8> {
    use pill_hub::dictation::StreamedAudio;
    match &ended.audio {
        StreamedAudio::Memory(bytes) => bytes.clone(),
        StreamedAudio::File { path, len, .. } => {
            let bytes = std::fs::read(path).unwrap();
            assert_eq!(bytes.len() as u64, *len);
            bytes
        }
    }
}

/// A recording past its first MiB goes on on disk, whole and in order, as
/// PCM or as its client recorded it (pieces of any length), and its file
/// goes however it ends: written down, called off, its line closed, left
/// idle, or a piece refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_streamed_recording_is_kept_on_disk_and_leaves_nothing_there() {
    use pill_hub::dictation::{PcmStreams, StreamedAudio, STREAM_IDLE_MOST};
    let base = std::env::temp_dir().join(format!("pill-streams-disk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let streams = PcmStreams::new(base.clone());
    let t0 = std::time::Instant::now();
    let sound: Vec<u8> = (0..3_000_001u32).map(|i| (i % 251) as u8).collect();
    let send = |line: u64, id: &str, audio: &[u8], most: usize| {
        for (seq, piece) in audio.chunks(most).enumerate() {
            streams.chunk(line, id, seq as u32, piece, t0).unwrap();
        }
    };
    let on_disk = || listing(&base).len();
    let at = &base;
    let left = |n: usize| soon_so("as many files as recordings held", move || listing(at).len() == n);
    let begin = |line: u64, id: &str| streams.begin(line, id, 16_000, DictationContext::default(), false, t0).unwrap();

    // PCM: the hub's WAV of it, its header where the room was.
    let pcm = &sound[..3_000_000];
    begin(1, "pcm");
    send(1, "pcm", &pcm[..1_000_000], 16_000);
    assert_eq!(on_disk(), 0, "in memory while it is short");
    streams.abort(1, "pcm");
    begin(1, "pcm");
    send(1, "pcm", pcm, 16_000);
    assert_eq!((on_disk(), streams.held_bytes(1, "pcm")), (1, Some(3_000_000)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let file = std::fs::read_dir(&base).unwrap().next().unwrap().unwrap().path().join("speech.wav");
        assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600, "this user's alone");
    }
    let ended = streams.end(1, "pcm", t0).unwrap();
    assert!(matches!(ended.audio, StreamedAudio::File { .. }) && streams.is_empty());
    assert_eq!((ended.mime.as_str(), ended.audio_bytes, ended.chunks), ("audio/wav", 3_000_000, 188));
    assert!(kept_whole(&ended) == pill_hub::dictation::wav_of_pcm(16_000, pcm), "the very samples, a header before them");
    assert_eq!(on_disk(), 1, "there while it is written down");
    drop(ended);
    left(0).await;
    assert_eq!(streams.room().used(), 0, "gone once it is, and its room free");

    // As it was recorded: byte for byte, no header, odd pieces and all.
    for (id, mime) in [("m4a", "audio/mp4"), ("webm", "audio/webm;codecs=opus")] {
        streams.begin_recorded(1, id, mime, Some("speech.x"), DictationContext::default(), true, t0).unwrap();
        send(1, id, &sound, 99_999);
        let ended = streams.end(1, id, t0).unwrap();
        assert_eq!((ended.mime.as_str(), ended.filename.as_deref(), ended.skip_cleanup), (mime, Some("speech.x"), true));
        assert!(kept_whole(&ended) == sound, "{mime}");
    }
    streams.begin_recorded(1, "short", "audio/mp4", None, DictationContext::default(), false, t0).unwrap();
    streams.chunk(1, "short", 0, &[1, 2, 3], t0).unwrap();
    assert_eq!(kept_whole(&streams.end(1, "short", t0).unwrap()), [1, 2, 3], "a short one too");
    for bad in ["video/mp4", "text/plain", ""] {
        assert!(streams.begin_recorded(1, "bad", bad, None, DictationContext::default(), false, t0).unwrap_err().contains("not audio"), "{bad}");
    }
    assert!(streams.is_empty());
    left(0).await;

    // Called off, its line closed, left idle, a piece out of turn.
    begin(1, "off");
    send(1, "off", pcm, 256 * 1024);
    begin(2, "closed");
    send(2, "closed", pcm, 256 * 1024);
    begin(3, "idle");
    send(3, "idle", pcm, 256 * 1024);
    begin(4, "bad");
    send(4, "bad", pcm, 256 * 1024);
    assert_eq!(on_disk(), 4);
    assert_eq!(streams.room().used(), 4 * 3_000_044);
    assert!(streams.abort(1, "off"));
    left(3).await;
    assert_eq!(streams.line_closed(2), 1);
    left(2).await;
    assert!(streams.chunk(4, "bad", 99, &[0, 0], t0).is_err());
    left(1).await;
    assert_eq!(streams.reap(t0 + STREAM_IDLE_MOST), 1);
    left(0).await;
    // All of them dropped with what holds them.
    begin(5, "left");
    send(5, "left", pcm, 256 * 1024);
    assert_eq!(on_disk(), 1);
    drop(streams);
    left(0).await;
    let _ = std::fs::remove_dir_all(&base);
}

/// What a hub killed part-way left of its recordings goes as the next one
/// starts, before anything is served.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recordings_a_killed_hub_left_are_removed_as_the_next_one_starts() {
    let h = start_hub("dictation-orphans").await;
    let left = h.data.join("dictation").join("streams").join("0123abcd");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("speech.wav"), b"RIFF").unwrap();
    let _next = direct(&h);
    assert!(!h.data.join("dictation").join("streams").exists());
    h.hub.stop().await;
}

/// `seconds` of loud 16 kHz PCM, silent for half a second at each of `quiet`.
fn speech_pcm(seconds: usize, quiet: &[f64]) -> Vec<u8> {
    let second: Vec<u8> = tone_pcm(1.0);
    let mut pcm = second.repeat(seconds);
    for at in quiet {
        let from = (at * 16_000.0) as usize * 2;
        pcm[from..from + 16_000].fill(0);
    }
    pcm
}

/// One segment a model was given: its samples, and the hint or system
/// message with it.
type Given = Arc<Mutex<Vec<(Vec<u8>, String)>>>;

/// The samples of a WAV the hub made: its 44-byte header taken off.
fn samples_of(wav: &[u8]) -> Vec<u8> {
    assert!(pill_hub::dictation::canonical_wav(wav), "a 16 kHz mono 16-bit WAV");
    wav[44..].to_vec()
}

/// What a multipart transcription request carries as its file.
fn sent_file(seen: &Seen) -> Vec<u8> {
    let at = seen.body.windows(4).enumerate().filter(|(_, w)| *w == b"\r\n\r\n").map(|(at, _)| at + 4);
    let named = seen.body.windows(11).position(|w| w == b"name=\"file\"").expect("a file");
    let from = at.into_iter().find(|at| *at > named).unwrap();
    let boundary = seen.header("content-type").and_then(|t| t.split("boundary=").nth(1)).unwrap().to_owned();
    let end = seen.body.len() - format!("\r\n--{boundary}--\r\n").len();
    seen.body[from..end].to_vec()
}

/// The segments given were the recording, whole and in order, cut in the
/// silences near each mark and nowhere else, each told what came before.
fn cut_in_the_quiet(given: &Given, pcm: &[u8], quiet: &[f64], what: &str) {
    let given = given.lock().unwrap();
    assert_eq!(given.len(), quiet.len() + 1, "{what}");
    assert!(given.iter().flat_map(|(samples, _)| samples).eq(pcm), "{what}: every sample, once, in order");
    let mut at = 0.0;
    for (n, pause) in quiet.iter().enumerate() {
        at += given[n].0.len() as f64 / 32_000.0;
        assert!((*pause..pause + 0.5).contains(&at), "{what}: cut {n} at {at} s, in the pause at {pause} s");
    }
    assert!(!given[0].1.contains("words of segment"), "{what}: nothing came before the first");
    for (n, (_, hint)) in given.iter().enumerate().skip(1) {
        assert!(hint.contains(&format!("words of segment {n}")), "{what}: segment {} is told the end of the one before: {hint}", n + 1);
    }
}

/// Streams `pcm` in and has it written down.
async fn streamed(dictation: &Dictation, pcm: &[u8]) -> pill_proto::dictation::DictationResult {
    let (streams, now) = (dictation.streams(), std::time::Instant::now());
    streams.begin(1, "long", 16_000, DictationContext::default(), true, now).unwrap();
    for (seq, piece) in pcm.chunks(256 * 1024).enumerate() {
        streams.chunk(1, "long", seq as u32, piece, now).unwrap();
    }
    dictation.transcribe_streamed(streams.end(1, "long", now).unwrap()).await
}

/// Eleven minutes streamed in, for each cloud format: written down in
/// segments its provider takes, each a WAV of its own cut in a silence, the
/// words joined. One short enough goes in one call, as ever. Busy for a
/// moment, a segment is asked again; refused for good, that is said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_recording_is_written_down_in_segments_by_each_cloud_format() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let given: Given = Arc::default();
    // How many more calls are answered 429, and whether all are 401.
    let (busy, shut) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let provider = {
        let (given, busy, shut) = (given.clone(), busy.clone(), shut.clone());
        Standin::start(move |seen| {
            if shut.load(SeqCst) == 1 {
                return json_answer(401, json!({ "error": { "message": "no such key" } }));
            }
            let chat = seen.path.ends_with("/chat/completions");
            let (wav, hint) = if chat {
                let body = seen.json();
                assert_eq!(body["messages"][1]["content"][1]["input_audio"]["format"], "wav");
                (pill_hub::pictures::base64_decode(body["messages"][1]["content"][1]["input_audio"]["data"].as_str().unwrap()).unwrap(), body["messages"][0]["content"].as_str().unwrap().to_owned())
            } else {
                (sent_file(seen), form_field(seen, "prompt").unwrap_or_default())
            };
            let mut given = given.lock().unwrap();
            if given.len() == 1 && busy.load(SeqCst) > 0 {
                busy.fetch_sub(1, SeqCst);
                return json_answer(429, json!({ "error": { "message": "slow down" } }));
            }
            given.push((samples_of(&wav), hint));
            let said = format!("Words of segment {}, the words of segment {}.", given.len(), given.len());
            if chat { json_answer(200, json!({ "choices": [{ "message": { "content": said } }] })) } else { json_answer(200, json!({ "text": said })) }
        })
    };
    let h = start_hub("dictation-segments").await;
    let dictation = h.hub.places.dictation.clone();
    let joined = |n: usize| (1..=n).map(|n| format!("Words of segment {n}, the words of segment {n}.")).collect::<Vec<_>>().join(" ");
    for (format, quiet) in [("audio_transcriptions", vec![290.0, 600.0]), ("chat_input_audio", vec![250.0, 480.0])] {
        h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": format, "model": "m", "key": KEY })).await;
        let pcm = speech_pcm(660, &quiet);
        given.lock().unwrap().clear();
        busy.store(2, SeqCst);
        let said = streamed(&dictation, &pcm).await;
        assert!(said.ok, "{format}: {said:?}");
        assert_eq!(said.text, joined(3), "{format}");
        assert_eq!(busy.load(SeqCst), 0, "{format}: asked again after a busy moment, and after another");
        cut_in_the_quiet(&given, &pcm, &quiet, format);
        // Sent whole in one message, off a relay: the same.
        given.lock().unwrap().clear();
        let said = dictation.transcribe(&pill_hub::dictation::wav_of_pcm(16_000, &pcm), "audio/wav", None, true).await;
        assert_eq!(said.text, joined(3), "{format}: whole");
        cut_in_the_quiet(&given, &pcm, &quiet, format);
        // Short enough for one call: one, with the very samples.
        given.lock().unwrap().clear();
        let short = speech_pcm(240, &[]);
        assert_eq!(streamed(&dictation, &short).await.text, joined(1), "{format}: short");
        assert!(given.lock().unwrap()[0].0 == short, "{format}: short");
        soon_so("nothing left on disk", || listing(&h.data.join("dictation").join("streams")).is_empty()).await;
    }
    shut.store(1, SeqCst);
    let calls = provider.seen("/v1/chat/completions").len();
    let said = streamed(&dictation, &speech_pcm(660, &[])).await;
    assert!(!said.ok && said.error.as_deref().unwrap().contains("401"), "{said:?}");
    assert_eq!(provider.seen("/v1/chat/completions").len(), calls + 1, "a key turned down is not asked with again");
    soon_so("nothing left on disk", || listing(&h.data.join("dictation").join("streams")).is_empty()).await;
    h.hub.stop().await;
}

/// A local backend that keeps what it is given, and makes a WAV of anything
/// by handing over one of its own.
struct Hears {
    given: Given,
    wav: Vec<u8>,
    made: std::sync::atomic::AtomicUsize,
    /// How many more runs fail, once a segment was written down.
    fails: std::sync::atomic::AtomicUsize,
    /// What a WAV waits for before it is made: one each.
    may: tokio::sync::Semaphore,
    ffprobe: Option<std::path::PathBuf>,
}

impl Hears {
    fn new(pcm: &[u8]) -> Hears {
        Hears { given: Arc::default(), wav: pill_hub::dictation::wav_of_pcm(16_000, pcm), made: Default::default(), fails: Default::default(), may: tokio::sync::Semaphore::new(1_000), ffprobe: None }
    }
}

impl pill_hub::dictation::LocalSttBackend for Hears {
    fn transcribe<'a>(&'a self, job: pill_hub::dictation::LocalJob<'a>) -> pill_hub::dictation::Fut<'a, Result<String, String>> {
        Box::pin(async move {
            let wav = std::fs::read(job.audio).map_err(|err| err.to_string())?;
            let mut given = self.given.lock().unwrap();
            if given.len() == 1 && self.fails.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                self.fails.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                return Err("the local runner failed: killed".into());
            }
            given.push((samples_of(&wav), job.hint.to_owned()));
            Ok(format!("Words of segment {}, the words of segment {}.", given.len(), given.len()))
        })
    }
    fn runners(&self) -> std::collections::BTreeMap<String, String> {
        std::collections::BTreeMap::from([("test".to_owned(), "hears".to_owned())])
    }
    fn makes_wav(&self) -> bool {
        true
    }
    fn to_wav<'a>(&'a self, audio: &'a std::path::Path, _mime: &'a str) -> pill_hub::dictation::Fut<'a, Result<std::path::PathBuf, String>> {
        self.made.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let out = audio.with_extension("16k.wav");
        Box::pin(async move {
            self.may.acquire().await.unwrap().forget();
            std::fs::write(&out, &self.wav).map(|()| out).map_err(|err| err.to_string())
        })
    }
    fn ffprobe(&self) -> Option<std::path::PathBuf> {
        self.ffprobe.clone()
    }
}

/// A local model too: eleven minutes streamed in as PCM (never converted) or
/// sent as it was recorded (made a WAV once) are given it in segments.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_recording_is_written_down_in_segments_by_a_local_model() {
    use std::sync::atomic::Ordering::SeqCst;
    let h = start_hub("dictation-segments-local").await;
    let id = "whisper-base-en-q5_1";
    let dir = pill_hub::dictation::models_dir(&h.data).join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ggml-base.en-q5_1.bin"), b"weights").unwrap();
    std::fs::write(dir.join("model.json"), json!({ "id": id, "runtime": "whisper_ggml", "files": [{ "name": "ggml-base.en-q5_1.bin", "sha256": sha(b"weights"), "bytes": 7 }], "installed_at": 1 }).to_string()).unwrap();
    let set = pill_proto::dictation::SetTranscription { mode: Some(pill_proto::DictationMode::Local), local_model: Some(id.to_owned()), ..Default::default() };
    h.hub.record.apply(pill_proto::Envelope::new("local", Actor::Member { member: h.owner.clone() }, pill_proto::Command::DictationSetTranscription(set))).await.unwrap();
    let quiet = [290.0, 600.0];
    let pcm = speech_pcm(660, &quiet);
    let hears = Arc::new(Hears::new(&pcm));
    let dictation = Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], pill_proto::dictation::local_catalog(), hears.clone());
    let joined = "Words of segment 1, the words of segment 1. Words of segment 2, the words of segment 2. Words of segment 3, the words of segment 3.";

    assert_eq!(streamed(&dictation, &pcm).await.text, joined);
    cut_in_the_quiet(&hears.given, &pcm, &quiet, "PCM");
    assert_eq!(hears.made.load(SeqCst), 0, "PCM is never converted");

    hears.given.lock().unwrap().clear();
    let recorded = [AUDIO, &[7u8; 200_000]].concat();
    let said = dictation.transcribe(&recorded, "audio/mp4", None, true).await;
    assert_eq!(said.text, joined, "{said:?}");
    cut_in_the_quiet(&hears.given, &pcm, &quiet, "as recorded");
    assert_eq!(hears.made.load(SeqCst), 1, "made a WAV once");
    assert_eq!(dictation.turns_free(pill_proto::DictationMode::Local), 1);

    // While its WAV is made, and while a segment waits to be run again, the one turn is anyone's.
    let free = || dictation.turns_free(pill_proto::DictationMode::Local) == 1;
    hears.given.lock().unwrap().clear();
    hears.fails.store(1, SeqCst);
    hears.may.forget_permits(1_000);
    let going = tokio::spawn({
        let (dictation, recorded) = (dictation.clone(), recorded.clone());
        async move { dictation.transcribe(&recorded, "audio/mp4", None, true).await }
    });
    soon_so("its WAV is being made", || hears.made.load(SeqCst) == 2).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(free() && !going.is_finished(), "no turn held for ffmpeg");
    hears.may.add_permits(1_000);
    soon_so("a segment's runner failed", || hears.fails.load(SeqCst) == 0).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(free() && !going.is_finished(), "nor while it waits to be run again");
    assert_eq!(going.await.unwrap().text, joined, "run once more, nothing is lost");
    cut_in_the_quiet(&hears.given, &pcm, &quiet, "a runner that failed once");
    // Twice is said.
    hears.given.lock().unwrap().clear();
    hears.fails.store(2, SeqCst);
    let said = dictation.transcribe(&recorded, "audio/mp4", None, true).await;
    assert!(said.error.as_deref().unwrap().contains("the local runner failed"), "{said:?}");
    soon_so("nothing left on disk", || listing(&h.data.join("dictation").join("streams")).is_empty()).await;
    h.hub.stop().await;
}

/// Over a client's line, a recording too long for any message comes in
/// pieces as the phone recorded it, and its provider gets those very bytes.
/// Small as it is, it lasts longer than the provider's model takes: told so
/// (400, 413), the hub makes a WAV of it and sends that in segments. A
/// refusal for anything else is said as it is, and so is one of a recording
/// that is short.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recording_sent_in_pieces_as_it_was_recorded_is_cut_only_once_its_provider_says_it_is_too_long() {
    use pill_proto::client::{FeedFrame, Wanted};
    let recorded: Vec<u8> = [AUDIO, &(0..3_000_000u32).map(|i| (i % 253) as u8).collect::<Vec<_>>()].concat();
    // What the provider answers the recording as it came: none, it is written down.
    let refusal: Arc<Mutex<Option<(u16, &str)>>> = Arc::default();
    let given: Given = Arc::default();
    let provider = {
        let (given, refusal, recorded) = (given.clone(), refusal.clone(), recorded.clone());
        Standin::start(move |seen| {
            let file = sent_file(seen);
            if file == recorded {
                assert!(seen.has(b"filename=\"speech.mp4\"") && seen.has(b"Content-Type: audio/mp4\r\n"));
                return match *refusal.lock().unwrap() {
                    Some((status, why)) => json_answer(status, json!({ "error": { "message": why } })),
                    None => json_answer(200, json!({ "text": "whole" })),
                };
            }
            let mut given = given.lock().unwrap();
            given.push((samples_of(&file), form_field(seen, "prompt").unwrap_or_default()));
            json_answer(200, json!({ "text": format!("words of segment {}", given.len()) }))
        })
    };
    let h = start_hub("dictation-recorded-pieces").await;
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "audio_transcriptions", "model": "m", "key": KEY })).await;

    let rows = h.hub.needs().rows;
    let ask = |wanted: Wanted| {
        let (rows, owner) = (rows.clone(), h.owner.clone());
        async move { rows.ask_on(7, owner, 9, wanted).await }
    };
    let begin = |mime: &str| Wanted::DictationBegin { id: "r".into(), rate: 0, project: None, thread: None, skip_cleanup: Some(true), mime_type: Some(mime.into()), filename: Some("speech.mp4".into()) };
    assert!(ask(begin("video/mp4")).await.unwrap_err().contains("not audio"));
    ask(begin("audio/mp4")).await.unwrap();
    for (seq, piece) in recorded.chunks(256 * 1024 - 1).enumerate() {
        ask(Wanted::DictationChunk { id: "r".into(), seq: seq as u32, pcm_b64: pill_hub::pictures::base64_encode(piece) }).await.unwrap();
    }
    match ask(Wanted::DictationEnd { id: "r".into() }).await {
        Ok(FeedFrame::DictationResult(heard)) => assert_eq!(heard.result.text, "whole", "{:?}", heard.result),
        other => panic!("not a dictation's result: {other:?}"),
    }
    assert!(given.lock().unwrap().is_empty(), "taken whole, it is never cut");

    let quiet = [290.0, 600.0];
    let pcm = speech_pcm(660, &quiet);
    let with = |pcm: &[u8]| {
        let hears = Arc::new(Hears::new(pcm));
        Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], pill_proto::dictation::local_catalog(), hears)
    };
    let long = with(&pcm);
    for too_long in [(400, "audio duration 1801.2 seconds is longer than 1400 seconds which is the maximum for this model"), (413, "Payload Too Large")] {
        *refusal.lock().unwrap() = Some(too_long);
        given.lock().unwrap().clear();
        let said = long.transcribe(&recorded, "audio/mp4", Some("speech.mp4"), true).await;
        assert_eq!(said.text, "words of segment 1 words of segment 2 words of segment 3", "{said:?}");
        cut_in_the_quiet(&given, &pcm, &quiet, too_long.1);
    }
    // Any other refusal, or one of a recording that is short after all.
    given.lock().unwrap().clear();
    *refusal.lock().unwrap() = Some((400, "Invalid file format"));
    let said = long.transcribe(&recorded, "audio/mp4", Some("speech.mp4"), true).await;
    assert!(said.error.as_deref().unwrap().contains("Invalid file format"), "{said:?}");
    *refusal.lock().unwrap() = Some((413, "Payload Too Large"));
    let said = with(&speech_pcm(30, &[])).transcribe(&recorded, "audio/mp4", Some("speech.mp4"), true).await;
    assert!(said.error.as_deref().unwrap().contains("413"), "{said:?}");
    assert!(given.lock().unwrap().is_empty());
    h.hub.stop().await;
}

/// A compressed recording small enough to go whole, though it lasts longer
/// than its model writes down in one answer, is cut wherever the hub can
/// read how long it is: never sent whole, to come back with its end missing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_recording_that_would_fit_one_call_is_cut_where_its_length_can_be_read() {
    use std::os::unix::fs::PermissionsExt as _;
    let recorded: Vec<u8> = [AUDIO, &(0..3_000_000u32).map(|i| (i % 253) as u8).collect::<Vec<_>>()].concat();
    let (wholes, given) = (Arc::new(std::sync::atomic::AtomicUsize::new(0)), Given::default());
    let provider = {
        let (given, wholes, recorded) = (given.clone(), wholes.clone(), recorded.clone());
        Standin::start(move |seen| {
            let file = sent_file(seen);
            if file == recorded {
                wholes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return json_answer(200, json!({ "text": "only the first ten minutes" }));
            }
            let mut given = given.lock().unwrap();
            given.push((samples_of(&file), form_field(seen, "prompt").unwrap_or_default()));
            json_answer(200, json!({ "text": format!("words of segment {}", given.len()) }))
        })
    };
    let h = start_hub("dictation-probed").await;
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "audio_transcriptions", "model": "m", "key": KEY })).await;
    let quiet = [290.0, 600.0];
    let pcm = speech_pcm(660, &quiet);
    let with = |says: &str| {
        let ffprobe = h.data.join(format!("ffprobe-{}", says.len()));
        std::fs::write(&ffprobe, format!("#!/bin/sh\nfor a in \"$@\"; do last=\"$a\"; done\n[ -s \"$last\" ] || exit 1\n{says}\n")).unwrap();
        std::fs::set_permissions(&ffprobe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let hears = Hears { ffprobe: Some(ffprobe), ..Hears::new(&pcm) };
        Dictation::with(h.data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], pill_proto::dictation::local_catalog(), Arc::new(hears))
    };
    let whole = || wholes.load(std::sync::atomic::Ordering::SeqCst);
    // Eleven minutes, in one message and in pieces.
    let long = with("echo 0.02; echo 660.0");
    let said = long.transcribe(&recorded, "audio/mp4", Some("speech.mp4"), true).await;
    assert_eq!((said.text.as_str(), whole()), ("words of segment 1 words of segment 2 words of segment 3", 0), "{said:?}");
    cut_in_the_quiet(&given, &pcm, &quiet, "in one message");
    given.lock().unwrap().clear();
    let now = std::time::Instant::now();
    long.streams().begin_recorded(1, "r", "audio/mp4", Some("speech.mp4"), DictationContext::default(), true, now).unwrap();
    for (seq, piece) in recorded.chunks(256 * 1024).enumerate() {
        long.streams().chunk(1, "r", seq as u32, piece, now).unwrap();
    }
    let said = long.end_streamed(1, "r").await.unwrap();
    assert_eq!((said.text.as_str(), whole()), ("words of segment 1 words of segment 2 words of segment 3", 0), "{said:?}");
    cut_in_the_quiet(&given, &pcm, &quiet, "in pieces");
    // Short enough, or a length nothing says: whole, as ever.
    given.lock().unwrap().clear();
    for (n, says) in ["echo 299.9", "exit 1"].into_iter().enumerate() {
        assert_eq!(with(says).transcribe(&recorded, "audio/mp4", Some("speech.mp4"), true).await.text, "only the first ten minutes");
        assert_eq!(whole(), n + 1, "{says}");
    }
    assert!(given.lock().unwrap().is_empty());
    soon_so("nothing left on disk", || listing(&h.data.join("dictation").join("streams")).is_empty()).await;
    h.hub.stop().await;
}

/// A short WAV that is only large (48 kHz, two channels) goes to a chat
/// audio model as the 16 kHz one made of it, never as it came.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_short_wav_that_is_only_large_goes_to_chat_audio_as_the_small_one_made_of_it() {
    let given: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let provider = {
        let given = given.clone();
        Standin::start(move |seen| {
            given.lock().unwrap().push(pill_hub::pictures::base64_decode(seen.json()["messages"][1]["content"][1]["input_audio"]["data"].as_str().unwrap()).unwrap());
            json_answer(200, json!({ "choices": [{ "message": { "content": "a short one" } }] }))
        })
    };
    let h = start_hub("dictation-large-wav").await;
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "m", "key": KEY })).await;
    let frames = 48_000 * 50;
    let mut wav = pill_hub::dictation::wav_header(48_000, frames * 4).to_vec();
    wav[22] = 2;
    wav[28..32].copy_from_slice(&(48_000u32 * 4).to_le_bytes());
    wav[32] = 4;
    wav.extend((0..frames).flat_map(|i| [(i % 2_000) as i16; 2]).flat_map(i16::to_le_bytes));
    let said = h.hub.places.dictation.transcribe(&wav, "audio/wav", None, true).await;
    assert_eq!(said.text, "a short one", "{said:?}");
    let given = std::mem::take(&mut *given.lock().unwrap());
    assert_eq!(given.len(), 1);
    assert_eq!(samples_of(&given[0]).len(), 50 * 32_000, "50 seconds of 16 kHz mono");
    h.hub.stop().await;
}

/// Ended, a recording still counts against the hub's places, its line's and
/// the disk, until it is written down: nobody pins gigabytes behind a busy
/// model, and each gives back what it took however it goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ended_recording_counts_until_it_is_dropped() {
    use pill_hub::dictation::{PcmStreams, ENDED_PER_LINE, STREAMS_MOST};
    use pill_hub::dictation_segments::Room;
    const MIB: usize = 1 << 20;
    let base = std::env::temp_dir().join(format!("pill-streams-room-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let streams = PcmStreams::with_room(base.clone(), Room::new(8 * MIB as u64));
    let now = std::time::Instant::now();
    let begin = |line: u64, id: &str| streams.begin_recorded(line, id, "audio/mp4", None, DictationContext::default(), true, now);
    let send = |line: u64, id: &str, mib: usize| (0..mib * 4).try_for_each(|seq| streams.chunk(line, id, seq as u32, &vec![1; MIB / 4], now));

    // The disk: 6 of 8 MiB for what comes in, those ended counted.
    begin(1, "a").unwrap();
    send(1, "a", 4).unwrap();
    let ended = streams.end(1, "a", now).unwrap();
    assert_eq!((streams.len(), streams.room().used()), (0, 4 * MIB as u64), "taken from what is held, its file still there");
    begin(2, "b").unwrap();
    assert!(send(2, "b", 3).unwrap_err().contains("no room for this recording"));
    assert_eq!(streams.held_bytes(2, "b"), None, "dropped: its client sends it again");
    soon_so("its room is free again", || streams.room().used() == 4 * MIB as u64).await;
    drop(ended);
    soon_so("all of it is", || streams.room().used() == 0 && listing(&base).is_empty()).await;
    begin(2, "b").unwrap();
    send(2, "b", 3).unwrap();
    streams.abort(2, "b");

    // Its line's turns: one more stays held until one is free.
    let mut writing = Vec::new();
    for n in 0..ENDED_PER_LINE {
        begin(3, &format!("e{n}")).unwrap();
        writing.push(streams.end(3, &format!("e{n}"), now).unwrap());
    }
    begin(3, "more").unwrap();
    assert!(streams.end(3, "more", now).unwrap_err().contains("already"));
    assert_eq!(streams.held_bytes(3, "more"), Some(0), "held on");
    begin(4, "other").unwrap();
    drop(streams.end(4, "other", now).unwrap());
    writing.pop();
    writing.push(streams.end(3, "more", now).unwrap());

    // The hub's places: those ended take theirs.
    assert!(streams.is_empty());
    for line in 0..(STREAMS_MOST - ENDED_PER_LINE) as u64 {
        begin(100 + line, "fill").unwrap();
    }
    assert!(begin(200, "fill").unwrap_err().contains("as many"));
    writing.pop();
    begin(200, "fill").unwrap();
    assert!(begin(201, "fill").unwrap_err().contains("as many"));
    drop(streams);
    let _ = std::fs::remove_dir_all(&base);
}

/// A chat audio model that answers nothing until it is let: how many it was
/// asked, and what lets it.
fn held_provider() -> (Standin, Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::atomic::AtomicBool>) {
    use std::sync::atomic::Ordering::SeqCst;
    let (asked, open) = (Arc::new(std::sync::atomic::AtomicUsize::new(0)), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let provider = {
        let (asked, open) = (asked.clone(), open.clone());
        Standin::start(move |_| {
            asked.fetch_add(1, SeqCst);
            for _ in 0..3_000 {
                if open.load(SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            json_answer(200, json!({ "choices": [{ "message": { "content": "words" } }] }))
        })
    };
    (provider, asked, open)
}

/// One line's ends wait their turn while three of its recordings are
/// written down: held on meanwhile, however long, refused twice, called off
/// at once; and every one of them is written down in the end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lines_ends_wait_their_turn_and_none_is_lost() {
    use pill_hub::dictation::STREAM_IDLE_MOST;
    use std::sync::atomic::Ordering::SeqCst;
    let (provider, asked, open) = held_provider();
    let h = start_hub("dictation-ends-wait").await;
    let dictation = h.hub.places.dictation.clone();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "m", "key": KEY })).await;
    let now = std::time::Instant::now();
    let streams = || dictation.streams();
    let say = |id: &str| {
        streams().begin(1, id, 16_000, DictationContext::default(), true, now).unwrap();
        streams().chunk(1, id, 0, &tone_pcm(0.5), now).unwrap();
        let (dictation, id) = (dictation.clone(), id.to_owned());
        tokio::spawn(async move { dictation.end_streamed(1, &id).await })
    };
    let mut going = Vec::new();
    for id in ["a", "b", "c"] {
        going.push(say(id));
        soon_so("ended", || streams().is_empty()).await;
    }
    soon_so("two at once are asked of the model", || asked.load(SeqCst) == 2).await;
    going.push(say("d"));
    let off = say("e");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(streams().len(), 2, "held until it is their turn");
    assert!(streams().begin(1, "f", 16_000, DictationContext::default(), true, now).unwrap_err().contains("at most 2"));
    assert!(dictation.end_streamed(1, "d").await.unwrap_err().contains("no such recording"), "ended once");
    assert_eq!(streams().reap(now + STREAM_IDLE_MOST * 2), 0, "what waits its turn is not idle");
    assert!(streams().abort(1, "e"));
    open.store(true, SeqCst);
    for going in going {
        assert_eq!(going.await.unwrap().unwrap().text, "words");
    }
    assert!(off.await.unwrap().unwrap_err().contains("no such recording"));
    assert_eq!(asked.load(SeqCst), 4, "nothing asked for the one called off");
    h.hub.stop().await;
}

/// `what`, asked once: it waits.
async fn waits<F: std::future::Future + Unpin>(what: &mut F) {
    tokio::select! {
        biased;
        _ = what => panic!("it did not wait"),
        () = std::future::ready(()) => {}
    }
}

/// An end that waits its turn is its own recording's alone. Called off, and
/// another begun under the same id: the end is refused, and the new one
/// never touched. No piece is taken after an end; and an end given up on as
/// it waits leaves its recording held as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_end_that_waits_never_takes_another_recording_begun_under_its_id() {
    use pill_hub::dictation::{ENDED_PER_LINE, STREAM_IDLE_MOST};
    let h = start_hub("dictation-end-reused").await;
    let dictation = h.hub.places.dictation.clone();
    let now = std::time::Instant::now();
    let streams = || dictation.streams();
    let begin = |id: &str| streams().begin(1, id, 16_000, DictationContext::default(), true, now).unwrap();
    let send = |id: &str, seq: u32, piece: &[u8]| streams().chunk(1, id, seq, piece, now);
    let end = |id: &str| {
        let (dictation, id) = (dictation.clone(), id.to_owned());
        Box::pin(async move { dictation.end_streamed(1, &id).await })
    };
    // The line's turns, all taken.
    let mut writing: Vec<_> = (0..ENDED_PER_LINE)
        .map(|n| {
            begin(&format!("busy{n}"));
            streams().end(1, &format!("busy{n}"), now).unwrap()
        })
        .collect();
    // The first, large enough to be on disk.
    begin("same");
    for seq in 0..5 {
        send("same", seq, &vec![1; 256 * 1024]).unwrap();
    }
    assert!(streams().room().used() > 0);
    let mut first = end("same");
    waits(&mut first).await;
    assert!(send("same", 5, &[0, 0]).unwrap_err().contains("after its end"));
    assert!(streams().chunk_b64(1, "same", 5, "!!!!", now).is_err());
    assert_eq!(streams().held_bytes(1, "same"), Some(5 * 256 * 1024), "a piece after its end changes nothing of it");
    assert!(streams().abort(1, "same"));
    soon_so("called off, its disk is free though its end still waits", || streams().room().used() == 0).await;
    waits(&mut first).await;

    // Another under its id; then a turn is free.
    begin("same");
    send("same", 0, &[7, 0, 8, 0]).unwrap();
    writing.pop();
    assert!(first.await.unwrap_err().contains("no such recording"), "its own is gone");
    assert_eq!(streams().held_bytes(1, "same"), Some(4), "the other is held on");
    send("same", 1, &[9, 0]).unwrap();
    let ended = streams().end(1, "same", now).unwrap();
    assert_eq!(kept_whole(&ended), pill_hub::dictation::wav_of_pcm(16_000, &[7, 0, 8, 0, 9, 0]), "whole, and ended by its own end");

    // The same, the other's own end waiting too: each end is told its own.
    begin("twice");
    let mut first = end("twice");
    waits(&mut first).await;
    assert!(streams().abort(1, "twice"));
    begin("twice");
    let mut second = end("twice");
    waits(&mut second).await;
    drop(ended);
    assert!(first.await.unwrap_err().contains("no such recording"));
    assert!(second.await.unwrap().ok, "nothing was said in it, and that is no error");

    // An end given up on as it waits.
    begin("again");
    writing.push(streams().end(1, "again", now).unwrap());
    begin("left");
    send("left", 0, &[1, 0]).unwrap();
    let mut given_up = end("left");
    waits(&mut given_up).await;
    drop(given_up);
    send("left", 1, &[2, 0]).unwrap();
    assert_eq!(streams().reap(now + STREAM_IDLE_MOST), 1, "idle again, as any other");
    drop(writing);
    h.hub.stop().await;
}

/// A clip too small to be long never waits for `ffmpeg` because its model
/// did not answer: it could only be sent again as it is. One that may be
/// long does.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_short_clip_whose_model_does_not_answer_never_fetches_ffmpeg() {
    let h = start_hub("dictation-no-answer").await;
    let scratch = h._scratch.dir.clone();
    std::fs::write(scratch.join("tone.wav"), wav()).unwrap();
    let archive = ffmpeg_tar_gz(&ffmpeg_script(&scratch.join("tone.wav"), &scratch.join("ffmpeg.log")));
    let files = ffmpeg_standin(archive.clone(), Duration::ZERO, None, Vec::new());
    // A port that refuses every dial at once: the one a held connection was
    // made from, where nothing ever listened. One only bound refuses on Linux,
    // but macOS says nothing to a dial there, and each would wait out its time
    // to connect. Both ends are held until the hub has stopped, so no other
    // test running now can be given the port. Bound by hand: the system may
    // give a port it picks by itself to another connection too.
    let peer = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let refusing = tokio::net::TcpSocket::new_v4().unwrap();
    refusing.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let refusing = refusing.connect(peer.local_addr().unwrap()).await.unwrap();
    let nobody = refusing.local_addr().unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("http://{nobody}/v1"), "wire_format": "audio_transcriptions", "model": "m", "key": KEY })).await;
    let pin = ffmpeg_pin(&files.url(), &archive, ArchiveFormat::TarGz, "ffmpeg-test");
    let dictation = ffmpeg_dictation(&h, &scratch.join("own"), vec![], vec![], vec![pin]);
    let clip = |len: usize| [AUDIO, &vec![7u8; len - AUDIO.len()]].concat();
    for (len, fetched) in [(20_000, 0), (150_000, 0), (150_001, 1)] {
        let said = dictation.transcribe(&clip(len), "audio/webm", Some("speech.webm"), true).await;
        assert!(said.error.as_deref().unwrap().contains("could not be reached"), "{len}: {said:?}");
        assert_eq!(files.seen("/ffmpeg.archive").len(), fetched, "{len} bytes");
    }
    h.hub.stop().await;
    drop((refusing, peer));
}

/// Called off once it has ended, a long recording is written down no
/// further: no more of it is asked of a model, and its turn, its read and
/// its file are let go at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recording_called_off_while_it_is_written_down_stops_there() {
    use pill_proto::client::{FeedFrame, Wanted};
    use std::sync::atomic::Ordering::SeqCst;
    let (provider, asked, open) = held_provider();
    let h = start_hub("dictation-called-off").await;
    let dictation = h.hub.places.dictation.clone();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "m", "key": KEY })).await;
    let (now, pcm) = (std::time::Instant::now(), speech_pcm(660, &[]));
    dictation.streams().begin(7, "long", 16_000, DictationContext::default(), true, now).unwrap();
    for (seq, piece) in pcm.chunks(256 * 1024).enumerate() {
        dictation.streams().chunk(7, "long", seq as u32, piece, now).unwrap();
    }
    let rows = h.hub.needs().rows;
    let ask = |wanted: Wanted| {
        let (rows, owner) = (rows.clone(), h.owner.clone());
        async move { rows.ask_on(7, owner, 9, wanted).await }
    };
    let going = tokio::spawn(ask(Wanted::DictationEnd { id: "long".into() }));
    soon_so("its first segment is asked for", || asked.load(SeqCst) == 1).await;
    assert!(!dictation.streams().abort(8, "long"), "another line's is not this one");
    assert!(!going.is_finished());
    ask(Wanted::DictationAbort { id: "long".into() }).await.unwrap();
    match tokio::time::timeout(Duration::from_secs(5), going).await.expect("at once, not once its model answers").unwrap() {
        Ok(FeedFrame::DictationResult(heard)) => assert!(!heard.result.ok, "{:?}", heard.result),
        other => panic!("not a dictation's result: {other:?}"),
    }
    assert_eq!(dictation.turns_free(pill_proto::DictationMode::Api), pill_hub::dictation::TRANSCRIBING_MOST);
    soon_so("nothing left on disk", || dictation.streams().room().used() == 0 && listing(&h.data.join("dictation").join("streams")).is_empty()).await;
    open.store(true, SeqCst);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(asked.load(SeqCst), 1, "no other segment is asked for");
    assert!(!dictation.streams().abort(7, "long"), "over");
    h.hub.stop().await;
}

// ---------------------------------------------------- resident runners

#[cfg(unix)]
use pill_hub::dictation::{Installed, InstalledFile, LocalJob, LocalSttBackend};
#[cfg(unix)]
use pill_hub::dictation_resident::ResidentPool;

/// The hub's own program: Parakeet's resident worker.
#[cfg(unix)]
fn worker_exe() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_pill-hub"))
}

/// The worker's program as a command, without this test's lowered
/// `RUST_MIN_STACK`: that is for the test's threads, not the worker's.
#[cfg(unix)]
fn worker_command() -> std::process::Command {
    let mut command = std::process::Command::new(worker_exe());
    command.env_remove("RUST_MIN_STACK");
    command
}

#[cfg(unix)]
fn lib_ext() -> &'static str {
    if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    }
}

/// A stand-in `libsherpa-onnx-c-api`, in C, with c-api.h v2.0.3's own
/// structures: it refuses a config any field of which is not what the
/// worker sets for a NeMo transducer, says how many samples it heard and
/// at what rate, crashes on a recording of exactly 1234 samples, takes 5 s
/// over one of exactly 4321, is not sure of one of exactly 2222 (and hears
/// nothing in it amid quiet), writes to
/// its standard output (which must never reach the worker's protocol), and
/// notes each call in `<tokens>.calls`.
#[cfg(unix)]
const FAKE_SHERPA_C: &str = r#"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <unistd.h>
typedef struct { int32_t sample_rate, feature_dim; } Feat;
typedef struct { const char *encoder, *decoder, *joiner; } Trans;
typedef struct { const char *model; } One;
typedef struct { const char *encoder, *decoder, *language, *task; int32_t tail_paddings, token_ts, segment_ts; } Whisper;
typedef struct { const char *model, *language; int32_t use_itn; } SenseVoice;
typedef struct { const char *a, *b, *c, *d, *e; } Moonshine;
typedef struct { const char *encoder, *decoder; } FireRed;
typedef struct { const char *encoder, *decoder, *src, *tgt; int32_t use_pnc; } Canary;
typedef struct { const char *a, *b, *c, *d, *e, *f; int32_t max_new_tokens; float temperature, top_p; int32_t seed; const char *language; int32_t itn; const char *hotwords; } FunAsr;
typedef struct { const char *a, *b, *c, *d; int32_t max_total_len, max_new_tokens; float temperature, top_p; int32_t seed; const char *hotwords; } Qwen3;
typedef struct { const char *encoder, *decoder, *language; int32_t use_punct, use_itn; } Cohere;
typedef struct {
  Trans transducer; One paraformer; One nemo_ctc; Whisper whisper; One tdnn;
  const char *tokens; int32_t num_threads; int32_t debug; const char *provider; const char *model_type;
  const char *modeling_unit; const char *bpe_vocab; const char *telespeech_ctc;
  SenseVoice sense_voice; Moonshine moonshine; FireRed fire_red_asr; One dolphin; One zipformer_ctc;
  Canary canary; One wenet_ctc; One omnilingual; One medasr; FunAsr funasr_nano; One fire_red_asr_ctc;
  Qwen3 qwen3_asr; Cohere cohere_transcribe;
} Model;
typedef struct { const char *model; float scale; } Lm;
typedef struct { const char *dict_dir, *lexicon, *rule_fsts; } Hr;
typedef struct { const char *graph; int32_t max_active; } Fst;
typedef struct {
  Feat feat_config; Model model_config; Lm lm_config; const char *decoding_method; int32_t max_active_paths;
  const char *hotwords_file; float hotwords_score; const char *rule_fsts; const char *rule_fars; float blank_penalty;
  Hr hr; Fst ctc_fst_decoder_config;
} Config;
typedef struct { const char *text; float *timestamps; int32_t count; } Result;
typedef struct { int n, rate, rewarded; } Stream;
#if UINTPTR_MAX == 0xffffffffffffffff
_Static_assert(sizeof(Config) == 624, "c-api.h v2.0.3's SherpaOnnxOfflineRecognizerConfig");
#endif
static char calls[4096];
static void note(const char *what) { FILE *f = fopen(calls, "a"); if (f) { fprintf(f, "%s\n", what); fclose(f); } }
static int same(const char *a, const char *b) { return a && !strcmp(a, b); }
const char *SherpaOnnxGetVersionStr(void) { return FAKE_VERSION; }
const void *SherpaOnnxCreateOfflineRecognizer(const Config *c) {
  printf("stdout pollution from the library\n"); fflush(stdout);
  const Model *m = &c->model_config;
  if (!m->tokens) return NULL;
  snprintf(calls, sizeof calls, "%s.calls", m->tokens);
  int ok = c->feat_config.sample_rate == 16000 && c->feat_config.feature_dim == 80 && m->num_threads > 0 && m->debug == 0
    && m->transducer.encoder && strstr(m->transducer.encoder, "encoder.int8.onnx")
    && m->transducer.decoder && strstr(m->transducer.decoder, "decoder.int8.onnx")
    && m->transducer.joiner && strstr(m->transducer.joiner, "joiner.int8.onnx")
    && same(m->provider, "cpu") && same(m->model_type, "nemo_transducer") && same(c->decoding_method, "modified_beam_search") && c->max_active_paths == 3
    && !m->paraformer.model && !m->whisper.encoder && !m->bpe_vocab && !m->sense_voice.model && !m->canary.encoder
    && !m->funasr_nano.b && !m->qwen3_asr.b && !m->cohere_transcribe.encoder && !c->lm_config.model
    && !c->hotwords_file && !c->rule_fsts && !c->hr.dict_dir && !c->ctc_fst_decoder_config.graph;
  if (!ok) { note("bad-config"); return NULL; }
  note("create");
  static int recognizer;
  return &recognizer;
}
void SherpaOnnxDestroyOfflineRecognizer(const void *r) { (void)r; note("destroy"); }
const void *SherpaOnnxCreateOfflineStream(const void *r) { (void)r; return calloc(1, sizeof(Stream)); }
void SherpaOnnxDestroyOfflineStream(const void *s) { free((void *)s); }
void SherpaOnnxOfflineStreamSetOption(const void *s, const char *key, const char *value) { ((Stream *)s)->rewarded = same(key, "length_reward") && same(value, "0.3"); }
void SherpaOnnxAcceptWaveformOffline(const void *s, int32_t rate, const float *samples, int32_t n) { Stream *st = (Stream *)s; st->n = n; st->rate = rate; (void)samples; }
void SherpaOnnxDecodeOfflineStream(const void *r, const void *s) {
  const Stream *st = s; (void)r;
  printf("more stdout pollution\n"); fflush(stdout);
  if (st->n == 1234) abort();
  if (st->n == 4321 || st->n == 976001) sleep(5);
  note(st->rewarded ? "decode-rewarded" : "decode");
}
const Result *SherpaOnnxGetOfflineStreamResult(const void *s) {
  const Stream *st = s;
  Result *res = calloc(1, sizeof *res);
  char *text = malloc(64);
  if (st->n == 2222 + 8000 + 16000) text[0] = 0;
  else snprintf(text, 64, "heard %d samples at %d", st->n, st->rate);
  res->text = text;
  return res;
}
const char *SherpaOnnxGetOfflineStreamResultAsJson(const void *s) {
  const Stream *st = s;
  char *json = malloc(64);
  snprintf(json, 64, "{\"text\": \"\", \"ys_log_probs\": [%s]}", st->n == 2222 ? "-1.5" : "-0.1");
  return json;
}
void SherpaOnnxDestroyOfflineStreamResultJson(const char *json) { free((void *)json); }
void SherpaOnnxDestroyOfflineRecognizerResult(const Result *r) { free((void *)r->text); free((void *)r); }
"#;

/// The stand-in C library of this version and the ONNX Runtime beside it,
/// compiled into a `lib` folder of their own: none where the machine has
/// no C compiler. One that does not compile fails the test.
#[cfg(unix)]
fn fake_sherpa(version: &str) -> Option<std::path::PathBuf> {
    let tag: String = version.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' }).collect();
    let dir = std::env::temp_dir().join(format!("pill-fake-sherpa-{tag}-{}", std::process::id()));
    let lib = dir.join("lib");
    let c_api = lib.join(format!("libsherpa-onnx-c-api.{}", lib_ext()));
    if c_api.exists() {
        return Some(c_api);
    }
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(dir.join("fake.c"), FAKE_SHERPA_C).unwrap();
    std::fs::write(dir.join("ort.c"), "int fake_onnxruntime = 1;\n").unwrap();
    let shared = if cfg!(target_os = "macos") { "-dynamiclib" } else { "-shared" };
    let cc = |out: &std::path::Path, src: &str, define: Option<String>| {
        let mut c = std::process::Command::new("cc");
        c.args([shared, "-fPIC", "-o"]).arg(out).arg(dir.join(src));
        if let Some(define) = define {
            c.arg(define);
        }
        match c.status() {
            Err(_) => false,
            Ok(status) => {
                assert!(status.success(), "the stand-in {src} did not compile");
                true
            }
        }
    };
    let ok = cc(&lib.join(format!("libonnxruntime.{}", lib_ext())), "ort.c", None) && cc(&c_api, "fake.c", Some(format!("-DFAKE_VERSION=\"{version}\"")));
    ok.then_some(c_api)
}

/// The stand-in library's resident archive, as sherpa-onnx packs its
/// shared builds: `<root>/lib/` with the C library and ONNX Runtime.
#[cfg(unix)]
fn resident_tar_bz2(c_api: &std::path::Path) -> Vec<u8> {
    let lib = c_api.parent().unwrap();
    let mut b = tar::Builder::new(Vec::new());
    raw_entry(&mut b, "sherpa-fake-lib/", tar::EntryType::Directory, None, 0o755, b"");
    raw_entry(&mut b, "sherpa-fake-lib/lib/", tar::EntryType::Directory, None, 0o755, b"");
    for name in [format!("libsherpa-onnx-c-api.{}", lib_ext()), format!("libonnxruntime.{}", lib_ext())] {
        raw_entry(&mut b, &format!("sherpa-fake-lib/lib/{name}"), tar::EntryType::Regular, None, 0o755, &std::fs::read(lib.join(name.as_str())).unwrap());
    }
    raw_entry(&mut b, "sherpa-fake-lib/lib/libsherpa-onnx-cxx-api.so", tar::EntryType::Regular, None, 0o755, b"not wanted");
    let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
    bz.write_all(&b.into_inner().unwrap()).unwrap();
    bz.finish().unwrap()
}

#[cfg(unix)]
fn resident_pin(at: &str, archive: &[u8]) -> RunnerArchive {
    RunnerArchive {
        runtime: LocalRuntime::ParakeetOnnx,
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        version: "test".into(),
        url: format!("{at}/resident.tar.bz2"),
        sha256: sha(archive),
        bytes: archive.len() as u64,
        format: ArchiveFormat::TarBz2,
        root: "sherpa-fake-lib".into(),
        binary: format!("lib/libsherpa-onnx-c-api.{}", lib_ext()),
        extra_binaries: Vec::new(),
        libs: vec![RunnerLib { path: format!("lib/libonnxruntime.{}", lib_ext()), to: String::new() }],
    }
}

/// Serves Parakeet's files, its runner's archive and its resident library.
#[cfg(unix)]
fn resident_standin(runner: Vec<u8>, resident: Vec<u8>) -> Standin {
    let files = parakeet_files();
    Standin::start(move |seen| {
        let body = match seen.path.as_str() {
            "/runner.tar.gz" => runner.clone(),
            "/resident.tar.bz2" => resident.clone(),
            path => match files.iter().find(|(name, _)| path == format!("/m/{name}")) {
                Some((_, bytes)) => bytes.clone(),
                None => return json_answer(404, json!({})),
            },
        };
        Answer { status: 200, headers: vec![], body, wait: Duration::ZERO }
    })
}

/// A 16 kHz mono WAV of `n` samples of a tone.
#[cfg(unix)]
fn wav_n(n: usize) -> Vec<u8> {
    let samples: Vec<f32> = (0..n).map(|i| (i as f32 * 0.17).sin() * 0.25).collect();
    pill_hub::dictation::wav_of(16_000, &samples)
}

#[cfg(unix)]
async fn until<T>(within: Duration, mut what: impl FnMut() -> Option<T>) -> Option<T> {
    let until = std::time::Instant::now() + within;
    loop {
        if let Some(found) = what() {
            return Some(found);
        }
        if std::time::Instant::now() >= until {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// `pill-hub dictation-worker` itself, over its pipes: `--check-lib` takes
/// sherpa-onnx 2.0.3 alone; with `--lib`, one recognizer is made, serves
/// every recording, and is destroyed when its input ends, exiting 0; what
/// the library prints never reaches the protocol.
#[cfg(unix)]
#[test]
fn the_worker_takes_only_2_0_3_keeps_one_recognizer_and_ends_with_its_input() {
    let (Some(good), Some(newer)) = (fake_sherpa("2.0.3"), fake_sherpa("2.0.4")) else {
        return eprintln!("no C compiler: skipped");
    };
    let check = |lib: &std::path::Path| worker_command().args(["dictation-worker", "--check-lib"]).arg(lib).output().unwrap();
    let ran = check(&good);
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    assert_eq!(serde_json::from_slice::<Value>(&ran.stdout).unwrap(), json!({ "ok": true, "version": "2.0.3" }));
    let ran = check(&newer);
    assert_eq!(ran.status.code(), Some(1));
    let said: Value = serde_json::from_slice(&ran.stdout).unwrap();
    assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("`2.0.4`, not 2.0.3"), "{said}");
    let ran = check(&good.with_file_name("nothing.so"));
    assert_eq!(ran.status.code(), Some(1), "a library that is not there");

    let scratch = Scratch::new("dictation-worker-pipes");
    for name in ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"] {
        std::fs::write(scratch.dir.join(name), b"x").unwrap();
    }
    let path = |name: &str| scratch.dir.join(name).display().to_string();
    let mut worker = worker_command()
        .args(["dictation-worker", "--lib"])
        .arg(good)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = worker.stdin.take().unwrap();
    let init = json!({ "op": "init", "encoder": path("encoder.int8.onnx"), "decoder": path("decoder.int8.onnx"), "joiner": path("joiner.int8.onnx"), "tokens": path("tokens.txt"), "threads": 2 });
    input.write_all(format!("{init}\n").as_bytes()).unwrap();
    for (id, rate, n) in [(7u64, 16_000u32, 8_000usize), (8, 16_000, 480_000), (9, 16_000, 3), (10, 16_000, 2222)] {
        input.write_all(format!("{{\"op\":\"transcribe\",\"id\":{id},\"sample_rate\":{rate},\"samples\":{n}}}\n").as_bytes()).unwrap();
        input.write_all(&vec![0u8; n * 4]).unwrap();
    }
    drop(input);
    let done = worker.wait_with_output().unwrap();
    assert!(done.status.success(), "it ends with its input: {:?} {}", done.status, String::from_utf8_lossy(&done.stderr));
    let out = String::from_utf8(done.stdout).unwrap();
    let lines: Vec<Value> = out.lines().map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("not a protocol line: {line:?}"))).collect();
    assert_eq!(lines, [json!({ "ok": true }), json!({ "ok": true, "id": 7, "text": "heard 8000 samples at 16000" }), json!({ "ok": true, "id": 8, "text": "heard 480000 samples at 16000" }), json!({ "ok": true, "id": 9, "text": "heard 3 samples at 16000" }), json!({ "ok": true, "id": 10, "text": "" })]);
    assert!(String::from_utf8_lossy(&done.stderr).contains("stdout pollution from the library"), "what the library printed went to stderr");
    let calls = std::fs::read_to_string(scratch.dir.join("tokens.txt.calls")).unwrap();
    assert_eq!(calls.lines().collect::<Vec<_>>(), ["create", "decode", "decode-rewarded", "decode", "decode", "decode", "destroy"], "only one of 30 s or more is given the reward, and only the unsure one is read twice");

    // Another version is never called, even to make a recognizer.
    let mut refused = worker_command().args(["dictation-worker", "--lib"]).arg(newer).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let _ = refused.stdin.take().unwrap().write_all(format!("{init}\n").as_bytes());
    let done = refused.wait_with_output().unwrap();
    assert_eq!(done.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&done.stdout).contains("not 2.0.3"));
}

/// Parakeet kept loaded, end to end: its resident library is installed by
/// the hub in the background once the model is (fetched, checked by loading
/// it in the hub's own worker, never changing how the runner stands); a
/// mic press with cleanup off loads the model; two recordings are written
/// down by the one recognizer, with no scratch file; one that crashes the
/// worker is written down by the runner run once, the worker reaped.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parakeet_stays_loaded_in_the_hubs_own_worker_and_falls_back_when_it_crashes() {
    let Some(c_api) = fake_sherpa("2.0.3") else { return eprintln!("no C compiler: skipped") };
    let (runner, resident) = (runner_tar_gz(), resident_tar_bz2(&c_api));
    let files = resident_standin(runner.clone(), resident.clone());
    let h = start_hub("dictation-resident-parakeet").await;
    let data = h._scratch.dir.join("own");
    std::fs::create_dir_all(&data).unwrap();
    let (model, pin, rpin) = (parakeet(&files.url()), pin(&files.url(), &runner), resident_pin(&files.url(), &resident));
    let pool = Arc::new(ResidentPool::new(data.clone(), Some(worker_exe())));
    let local = Arc::new(RunnerBackend::new(None, Some(data.clone()), |_| None).with_resident(pool.clone()));
    let dictation = Dictation::with_all(data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], vec![model.clone()], vec![pin], vec![rpin], local.clone());
    let was = h.row().await.transcription;
    dictation.start_download_as(&model.id, Some(as_owner(&h, was, "resident-one-tap"))).unwrap();
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert!(until_local(&h, &model.id, Duration::from_secs(10)).await);
    let lib = until(Duration::from_secs(20), || pill_hub::dictation_runners::installed_resident_lib(&data)).await.expect("the resident library installs after the model");
    assert_eq!(files.seen("/resident.tar.bz2").len(), 1);
    let kept = pill_hub::dictation_runners::resident_dir(&data);
    assert_eq!(lib, kept.join(format!("lib/libsherpa-onnx-c-api.{}", lib_ext())));
    assert_eq!(listing(&kept.join("lib")), [format!("libonnxruntime.{}", lib_ext()), format!("libsherpa-onnx-c-api.{}", lib_ext())]);
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(&lib).unwrap().permissions().mode() & 0o777, 0o644, "loaded, never run");
    }
    let status = dictation.status_of(&h.row().await);
    assert_eq!(status.catalog[0].runner, RunnerState::Available);
    assert_eq!(status.runners.keys().collect::<Vec<_>>(), ["parakeet_onnx"], "status says the runners as before");

    // A mic press, cleanup off: the model is loaded while they speak.
    assert!(!h.row().await.cleanup.enabled);
    assert_eq!(dictation.warm(&DictationContext::default()).await, Ok(Warmed::Asked));
    let ready = until(Duration::from_secs(20), || pool.view().filter(|v| v.phase == "ready")).await.expect("loaded after the mic press");
    assert_eq!(ready.key.model_id, model.id);
    assert_eq!(ready.key.runner_path, lib);
    for _ in 0..2 {
        let said = dictation.transcribe(&wav(), "audio/wav", None, true).await;
        assert_eq!((said.ok, said.text.as_str()), (true, "heard 8000 samples at 16000"), "{said:?}");
    }
    assert_eq!(pool.view().unwrap().pid, ready.pid, "the same worker");
    let calls = std::fs::read_to_string(pill_hub::dictation::models_dir(&data).join(&model.id).join("tokens.txt.calls")).unwrap();
    assert_eq!(calls.lines().collect::<Vec<_>>(), ["create", "decode", "decode"], "one recognizer for both");

    // A sound it takes for a word, but not amid quiet: nothing was said.
    let said = dictation.transcribe(&wav_n(2222), "audio/wav", None, true).await;
    assert_eq!((said.ok, said.text.as_str()), (true, ""), "{said:?}");

    // The worker crashes on this one: written down by the runner run once.
    let said = dictation.transcribe(&wav_n(1234), "audio/wav", None, true).await;
    assert_eq!((said.ok, said.text.as_str()), (true, SAID), "{said:?}");
    assert!(pool.view().is_none(), "the crashed worker is reaped");
    // Not tried again a moment later: the runner run once still writes it down.
    let installed = dictation.installed(&model.id).unwrap();
    assert!(!local.warm(&installed, &pill_hub::dictation::models_dir(&data).join(&model.id)), "not tried again a moment later");
    let said = dictation.transcribe(&wav(), "audio/wav", None, true).await;
    assert_eq!((said.ok, said.text.as_str()), (true, SAID), "{said:?}");
    assert_eq!(dictation.status_of(&h.row().await).catalog[0].runner, RunnerState::Available);
    h.hub.stop().await;
}

/// A mock `whisper-server`: binds only a Unix socket (`--host` ending in
/// `.sock`; it refuses anything else, and any port), notes each start in
/// `<model>.starts`, answers `/health` 503 twice before 200, and
/// `/inference` with what it was sent: the WAV's rate and channels, the
/// language, the prompt and the format. A prompt of `crash-now` ends it; a
/// model whose name holds `slow` takes 1.5 s to start. Run by `python3`'s
/// own path (never `env`), so the process is named `whisper-server`.
#[cfg(unix)]
const MOCK_WHISPER_SERVER: &str = r#"#!PYTHON3
import http.server, json, os, socketserver, sys, time
args = sys.argv[1:]
def opt(name):
    return args[args.index(name) + 1] if name in args else None
host, model = opt('--host'), opt('-m')
if '--port' in args or not host or not host.endswith('.sock'):
    sys.stderr.write('refusing: not a unix socket\n')
    sys.exit(3)
if 'slow' in os.path.basename(model):
    time.sleep(1.5)
with open(model + '.starts', 'a') as f:
    f.write(' '.join(args) + '\n')
state = {'health': 0}
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a):
        pass
    def address_string(self):
        return 'unix'
    def reply(self, code, body):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def do_GET(self):
        if self.path == '/health':
            state['health'] += 1
            return self.reply(200 if state['health'] > 2 else 503, {'status': 'ok'})
        self.reply(404, {})
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', 0)))
        if self.path != '/inference':
            return self.reply(404, {})
        if b'crash-now' in body:
            os._exit(9)
        def field(name):
            key = ('name="%s"\r\n\r\n' % name).encode()
            at = body.find(key)
            return body[at + len(key):body.find(b'\r\n', at + len(key))].decode() if at >= 0 else '-'
        riff = body.find(b'RIFF')
        rate = int.from_bytes(body[riff + 24:riff + 28], 'little')
        channels = int.from_bytes(body[riff + 22:riff + 24], 'little')
        self.reply(200, {'text': ' heard %d Hz %dch: %s %s %s %s ' % (rate, channels, field('language'), field('prompt'), field('response_format'), field('temperature'))})
class S(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True
    def get_request(self):
        request, _ = self.socket.accept()
        return request, ('unix', 0)
S(host, H).serve_forever()
"#;

#[cfg(unix)]
fn has_python() -> bool {
    std::process::Command::new("python3").args(["-c", "import http.server, socketserver"]).status().is_ok_and(|s| s.success())
}

/// `python3`'s own path.
#[cfg(unix)]
fn python3() -> String {
    let out = std::process::Command::new("sh").args(["-c", "command -v python3"]).output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// The mock `whisper-server`, its first line naming `python3` by path.
#[cfg(unix)]
fn mock_server() -> String {
    MOCK_WHISPER_SERVER.replacen("PYTHON3", &python3(), 1)
}

/// The mock `whisper-server` written as `<dir>/whisper-server`, executable.
#[cfg(unix)]
fn mock_server_at(dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("whisper-server");
    std::fs::write(&path, mock_server()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Whisper's runner as the hub installs it, with `whisper-server` beside
/// `whisper-cli` (a stand-in saying `fallback words`), and a model of it
/// installed: the model's id, and its folder.
#[cfg(unix)]
fn whisper_installed(data: &std::path::Path) -> (Installed, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = pill_hub::dictation_runners::runner_dir(data, LocalRuntime::WhisperGgml);
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    let server = mock_server();
    for (name, body) in [("whisper-cli", "#!/bin/sh\ncase \"$1\" in --help) exit 0;; esac\necho 'fallback words'\n"), ("whisper-server", server.as_str())] {
        std::fs::write(dir.join(name), body).unwrap();
        std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        files.push(json!({ "path": name, "sha256": sha(body.as_bytes()), "bytes": body.len() }));
    }
    let manifest = json!({ "id": "whisper_ggml", "runtime": "whisper_ggml", "version": "test", "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "binary": "whisper-cli", "sha256": "0".repeat(64), "bytes": 1, "files": files, "installed_at": 1 });
    std::fs::write(dir.join("runner.json"), manifest.to_string()).unwrap();
    let id = "whisper-base-en-q5_1";
    let model_dir = pill_hub::dictation::models_dir(data).join(id);
    std::fs::create_dir_all(&model_dir).unwrap();
    std::fs::write(model_dir.join("ggml-base.en-q5_1.bin"), b"stand-in ggml").unwrap();
    let installed = Installed { id: id.into(), runtime: LocalRuntime::WhisperGgml, files: vec![InstalledFile { name: "ggml-base.en-q5_1.bin".into(), sha256: sha(b"stand-in ggml"), bytes: 13 }], installed_at: 1 };
    std::fs::write(model_dir.join("model.json"), serde_json::to_vec(&installed).unwrap()).unwrap();
    (installed, model_dir)
}

/// One recording through a backend directly: its words, what wrote them
/// down, and whether a scratch file was made for it.
#[cfg(unix)]
async fn through(backend: &RunnerBackend, model: &Installed, dir: &std::path::Path, scratch: &std::path::Path, bytes: &[u8], hint: &str) -> (Result<String, String>, Option<&'static str>, bool) {
    through_as(backend, model, dir, scratch, bytes, "audio/wav", hint).await
}

/// [`through`] for a recording of type `mime`.
#[cfg(unix)]
async fn through_as(backend: &RunnerBackend, model: &Installed, dir: &std::path::Path, scratch: &std::path::Path, bytes: &[u8], mime: &str, hint: &str) -> (Result<String, String>, Option<&'static str>, bool) {
    let ext = pill_hub::dictation::extension_of(mime);
    let audio = scratch.join(format!("job-{}", pill_hub::keys::random_hex(4).unwrap())).join(format!("speech.{ext}"));
    let (prep, used) = (std::sync::atomic::AtomicU64::new(0), std::sync::OnceLock::new());
    let job = LocalJob { model, dir, audio: &audio, mime, language: "en", hint, wav_prep_ms: &prep, audio_bytes: Some(bytes), stt_backend: &used };
    let said = backend.transcribe(job).await;
    (said, used.get().copied(), audio.exists())
}

/// Whisper kept loaded on a private Unix socket, never a port: loaded for
/// the first recording (`resident_cold`), then used as it is
/// (`resident_warm`) by the same server; the WAV sent in the request body,
/// as it came or made 16 kHz mono in memory, never a scratch file; a warm
/// while it loads is that same load; reaped when idle, its socket removed,
/// and when another model is chosen; one that crashes is reaped and the
/// recording written down by `whisper-cli` (`fallback`), and it is not
/// tried again a moment later (`subprocess`).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whisper_stays_loaded_on_a_private_unix_socket_and_falls_back_when_it_crashes() {
    if !has_python() {
        return eprintln!("no python3: skipped");
    }
    let scratch = Scratch::new("dictation-resident-whisper");
    let data = scratch.dir.join("hub");
    let (model, dir) = whisper_installed(&data);
    let pool = Arc::new(ResidentPool::with_times(data.clone(), None, Duration::from_millis(1500), Duration::from_millis(1500), Duration::from_secs(20)));
    let backend = RunnerBackend::new(None, Some(data.clone()), |_| None).with_resident(pool.clone());
    assert!(backend.has_resident(LocalRuntime::WhisperGgml) && backend.takes_bytes(LocalRuntime::WhisperGgml, &wav()));
    assert!(!backend.takes_bytes(LocalRuntime::WhisperGgml, AUDIO), "a recording that is not a WAV is written to a file first");
    assert!(!backend.has_resident(LocalRuntime::ParakeetOnnx), "no worker program: Parakeet is never kept loaded");

    let (said, used, filed) = through(&backend, &model, &dir, &scratch.dir, &wav(), "Juno, Pill").await;
    assert_eq!(said.unwrap(), "heard 16000 Hz 1ch: en Juno, Pill json 0.0");
    assert_eq!((used, filed), (Some("resident_cold"), false));
    let first = pool.view().unwrap();
    let sock = first.sock.clone().unwrap();
    let run = pill_hub::dictation_runners::run_dir(&data);
    assert_eq!(sock.parent(), Some(run.as_path()));
    assert!(sock.to_str().unwrap().len() <= 96 && sock.extension().is_some_and(|e| e == "sock"));
    {
        use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
        assert_eq!(std::fs::metadata(&run).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(std::fs::symlink_metadata(&sock).unwrap().file_type().is_socket());
    }
    let started = std::fs::read_to_string(dir.join("ggml-base.en-q5_1.bin.starts")).unwrap();
    assert_eq!(started.lines().count(), 1);
    assert!(started.contains(&format!("--host {}", sock.display())) && started.contains("-nt") && !started.contains("--port"), "{started}");

    // Used as it is; a 48 kHz stereo WAV made 16 kHz mono in memory.
    let stereo = {
        let mut bytes = b"RIFF".to_vec();
        let frames: Vec<i16> = (0..9600).flat_map(|i| [((i as f32 * 0.05).sin() * 9000.0) as i16; 2]).collect();
        bytes.extend_from_slice(&(36 + frames.len() as u32 * 2).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        for part in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 48_000u32.to_le_bytes().to_vec(), 192_000u32.to_le_bytes().to_vec(), 4u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
            bytes.extend_from_slice(&part);
        }
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(frames.len() as u32 * 2).to_le_bytes());
        frames.iter().for_each(|s| bytes.extend_from_slice(&s.to_le_bytes()));
        bytes
    };
    for bytes in [wav(), stereo] {
        let (said, used, filed) = through(&backend, &model, &dir, &scratch.dir, &bytes, "").await;
        assert_eq!(said.unwrap(), "heard 16000 Hz 1ch: en - json 0.0");
        assert_eq!((used, filed), (Some("resident_warm"), false));
    }
    assert_eq!(pool.view().unwrap().pid, first.pid, "the same server");

    // Idle past its time: reaped, its socket gone.
    assert!(until(Duration::from_secs(10), || pool.view().is_none().then_some(())).await.is_some(), "reaped when idle");
    assert!(!sock.exists());

    // Warmed twice while it loads: one load; the recording waits for it.
    assert!(backend.warm(&model, &dir) && backend.warm(&model, &dir));
    assert!(pool.view().is_some_and(|v| v.phase == "loading"), "{:?}", pool.view());
    let (said, used, _) = through(&backend, &model, &dir, &scratch.dir, &wav(), "").await;
    assert!(said.is_ok() && matches!(used, Some("resident_cold" | "resident_warm")), "{said:?} {used:?}");
    assert_eq!(std::fs::read_to_string(dir.join("ggml-base.en-q5_1.bin.starts")).unwrap().lines().count(), 2, "one more start, not two");

    // The same model kept; another chosen: reaped at once.
    backend.evict_resident(Some(&model.id));
    assert!(pool.view().is_some());
    let sock = pool.view().unwrap().sock.unwrap();
    backend.evict_resident(Some("parakeet-tdt-0.6b-v2-int8"));
    assert!(pool.view().is_none() && !sock.exists());

    // It crashes on this one: `whisper-cli` writes it down.
    let (said, used, filed) = through(&backend, &model, &dir, &scratch.dir, &wav(), "crash-now").await;
    assert_eq!(said.unwrap(), "fallback words");
    assert_eq!((used, filed), (Some("fallback"), true));
    assert!(pool.view().is_none());
    assert!(!backend.warm(&model, &dir), "not tried again a moment later");
    let (said, used, _) = through(&backend, &model, &dir, &scratch.dir, &wav(), "").await;
    assert_eq!((said.unwrap().as_str(), used), ("fallback words", Some("subprocess")));
    // A backend with `PILL_LOCAL_STT_CMD` never keeps one loaded.
    let command = RunnerBackend::new(Some("echo said".into()), Some(data.clone()), |_| None).with_resident(pool.clone());
    assert!(!command.has_resident(LocalRuntime::WhisperGgml) && !command.warm(&model, &dir));
}

/// Through the dictation: a mic press with cleanup off loads the Whisper
/// model in use; removing the model reaps its server before its files go;
/// switching to another mode reaps it as well.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_resident_runner_is_reaped_when_its_model_is_removed_or_another_is_chosen() {
    if !has_python() {
        return eprintln!("no python3: skipped");
    }
    let h = start_hub("dictation-resident-evict").await;
    let data = h._scratch.dir.join("own");
    let (model, _dir) = whisper_installed(&data);
    let pool = Arc::new(ResidentPool::new(data.clone(), None));
    let local = Arc::new(RunnerBackend::new(None, Some(data.clone()), |_| None).with_resident(pool.clone()));
    let catalog = pill_proto::dictation::local_catalog();
    let dictation = Dictation::with_all(data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], catalog, vec![], vec![], local);
    let following = dictation.clone().follow().await;
    let set = pill_proto::dictation::SetTranscription { mode: Some(pill_proto::DictationMode::Local), local_model: Some(model.id.clone()), ..Default::default() };
    h.hub.record.apply(pill_proto::Envelope::new("resident-in-use", Actor::Member { member: h.owner.clone() }, pill_proto::Command::DictationSetTranscription(set))).await.unwrap();

    assert_eq!(dictation.warm(&DictationContext::default()).await, Ok(Warmed::Asked));
    // A second press at once: passed over, as any warm is; and never taken
    // for a cleanup's standby (`cleanup_standby` stays cold).
    assert_eq!(dictation.warm(&DictationContext::default()).await, Ok(Warmed::Debounced));
    assert!(!dictation.was_warmed(&DictationContext::default()), "a local-only warm readies no cleanup");
    let ready = until(Duration::from_secs(20), || pool.view().filter(|v| v.phase == "ready")).await.expect("loaded after the mic press");
    let said = dictation.transcribe(&wav(), "audio/wav", None, true).await;
    // The member set no language: none is sent, the model's own choice.
    assert_eq!((said.ok, said.text.as_str()), (true, "heard 16000 Hz 1ch: - - json 0.0"), "{said:?}");
    assert_eq!(pool.view().unwrap().pid, ready.pid);

    // Another mode chosen: reaped.
    h.done("dictation.set_transcription", json!({ "mode": "off" })).await;
    assert!(until(Duration::from_secs(10), || pool.view().is_none().then_some(())).await.is_some(), "reaped on a switch");
    assert!(!ready.sock.unwrap().exists());

    // Loaded again, then its model removed: reaped before its files go.
    tokio::time::sleep(pill_hub::dictation::WARM_AGAIN_AFTER).await;
    h.hub.record.apply(pill_proto::Envelope::new("resident-in-use-again", Actor::Member { member: h.owner.clone() }, pill_proto::Command::DictationSetTranscription(pill_proto::dictation::SetTranscription { mode: Some(pill_proto::DictationMode::Local), local_model: Some(model.id.clone()), ..Default::default() }))).await.unwrap();
    assert_eq!(dictation.warm(&DictationContext::default()).await, Ok(Warmed::Asked));
    until(Duration::from_secs(20), || pool.view().filter(|v| v.phase == "ready")).await.expect("loaded again");
    assert!(dictation.remove(&model.id).unwrap());
    assert!(pool.view().is_none(), "reaped with its model");
    following.abort();
    h.hub.stop().await;
}

// ------------------------------------------- resident runners: fix round

#[cfg(unix)]
use pill_hub::dictation_resident::{Input, Launch, ResidentKey, ResidentSpec, RESIDENT_SWAP_AFTER};

/// A Parakeet model's four files in a folder of its own.
#[cfg(unix)]
fn parakeet_model_dir(dir: &std::path::Path) -> std::path::PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    for name in ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"] {
        std::fs::write(dir.join(name), b"x").unwrap();
    }
    dir.to_path_buf()
}

/// A resident spec for Parakeet, run by `worker` with the C library `lib`.
#[cfg(unix)]
fn parakeet_spec(worker: std::path::PathBuf, lib: &std::path::Path, model: &std::path::Path) -> ResidentSpec {
    ResidentSpec {
        key: ResidentKey { runtime: LocalRuntime::ParakeetOnnx, model_id: "parakeet-tdt-0.6b-v2-int8".into(), model_dir: model.into(), files_fingerprint: "test".into(), runner_path: lib.into(), threads: 2 },
        launch: Launch::Parakeet { worker, lib: lib.into(), encoder: model.join("encoder.int8.onnx"), decoder: model.join("decoder.int8.onnx"), joiner: model.join("joiner.int8.onnx"), tokens: model.join("tokens.txt") },
    }
}

/// A resident spec for Whisper, run by the mock server at `server`, its
/// model at `model` (made here).
#[cfg(unix)]
fn whisper_spec(server: &std::path::Path, model: &std::path::Path) -> ResidentSpec {
    std::fs::create_dir_all(model.parent().unwrap()).unwrap();
    std::fs::write(model, b"stand-in ggml").unwrap();
    let id = model.file_name().unwrap().to_string_lossy().into_owned();
    ResidentSpec {
        key: ResidentKey { runtime: LocalRuntime::WhisperGgml, model_id: id, model_dir: model.parent().unwrap().into(), files_fingerprint: "test".into(), runner_path: server.into(), threads: 2 },
        launch: Launch::Whisper { server: server.into(), model: model.into() },
    }
}

#[cfg(unix)]
fn soon() -> std::time::Instant {
    std::time::Instant::now() + Duration::from_secs(60)
}

/// A recording given up on part way (its caller's future dropped: the
/// client gone, or the local model's time up) reaps the worker at once,
/// never counted against the model; the next recording loads a fresh one
/// and gets its own words, never the dropped recording's. An answer that
/// carries another recording's id is a broken stream: reaped, and said.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recording_given_up_on_part_way_reaps_the_worker_and_never_leaks_its_words() {
    let Some(c_api) = fake_sherpa("2.0.3") else { return eprintln!("no C compiler: skipped") };
    let scratch = Scratch::new("dictation-resident-cancel");
    let model = parakeet_model_dir(&scratch.dir.join("model"));
    let pool = ResidentPool::new(scratch.dir.join("hub"), Some(worker_exe()));
    let spec = parakeet_spec(worker_exe(), &c_api, &model);
    assert!(pool.warm(spec.clone()));
    until(Duration::from_secs(20), || pool.view().filter(|v| v.phase == "ready")).await.expect("loaded");
    // The worker takes 5 s over 4321 samples: given up on after 1 s.
    let slow = vec![0.0f32; 4321];
    let cut = tokio::time::timeout(Duration::from_secs(1), pool.transcribe(&spec, Input::Samples { rate: 16_000, samples: &slow }, soon())).await;
    assert!(cut.is_err(), "given up on: {cut:?}");
    assert!(pool.view().is_none(), "the worker with an answer unread is reaped at once");
    assert!(!pool.failed_recently(&spec.key), "a caller giving up is not the worker's fault");
    let (said, warm) = pool.transcribe(&spec, Input::Samples { rate: 16_000, samples: &vec![0.0; 8_000] }, soon()).await.unwrap();
    assert_eq!((said.as_str(), warm), ("heard 8000 samples at 16000", false), "its own words, from a fresh worker");
    let (said, warm) = pool.transcribe(&spec, Input::Samples { rate: 16_000, samples: &[0.0; 3] }, soon()).await.unwrap();
    assert_eq!((said.as_str(), warm), ("heard 3 samples at 16000", true));
    let calls = std::fs::read_to_string(model.join("tokens.txt.calls")).unwrap();
    assert_eq!(calls.lines().collect::<Vec<_>>(), ["create", "create", "decode", "decode"], "the dropped recording's worker never finished it");

    // A worker that answers for another recording's id.
    let liar = scratch.dir.join("liar");
    std::fs::write(&liar, format!("#!{}\nimport json, sys\ninp, out = sys.stdin.buffer, sys.stdout\ninp.readline()\nout.write('{{\"ok\":true}}\\n'); out.flush()\nwhile True:\n    head = inp.readline()\n    if not head: break\n    h = json.loads(head); inp.read(h['samples'] * 4)\n    out.write(json.dumps({{'ok': True, 'id': h['id'] + 1000, 'text': 'another recording'}}) + '\\n'); out.flush()\n", python3())).unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&liar, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    if !has_python() {
        return eprintln!("no python3: the id check skipped");
    }
    let mut lying = parakeet_spec(liar.clone(), &c_api, &model);
    lying.key.runner_path = liar;
    let why = pool.transcribe(&lying, Input::Samples { rate: 16_000, samples: &[0.0; 5] }, soon()).await.unwrap_err();
    assert!(why.contains("out of step"), "{why}");
    assert!(pool.view().is_none(), "reaped");
}

/// What the worker says it reads again is given its own time from then, so a
/// slow machine's second and third readings are not taken for a hang; one
/// that hangs is still caught, over the first reading or after it, and never
/// past the time left. One that hangs over its first reading, loaded already or
/// not, or after a quick one leaves the runner run once its time.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_worker_reads_again_is_given_its_own_time() {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new("dictation-resident-again");
    let model = parakeet_model_dir(&scratch.dir.join("model"));
    // It loads, and reads each time, for as many seconds as its file says.
    let worker = |name: &str, load: u64, samples: usize, first: &str, more: u32, again: &str| {
        let path = scratch.dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\nread -r init\nsleep {load}\necho '{{\"ok\":true}}'\nread -r head\ncase \"$head\" in *'\"again\":true'*) ;; *) exit 3;; esac\nhead -c {} > /dev/null\nsleep {first}\necho '{{\"ok\":true,\"id\":1,\"again\":{more}}}'\nsleep {again}\necho '{{\"ok\":true,\"id\":1,\"text\":\"One two.\",\"dropped\":1}}'\nread -r end\n", samples * 4)).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    // A reading is given 10 s here, or 4 times its own length where that is
    // more: 24 s for 6 s, 40 s for 10 s. `given` is how long the one given up
    // on had, in whole seconds as it is said: with 16 s kept back, never more
    // than 20 s of 36, however late a busy machine gets to it.
    let rows = [
        ("slow", 0, 800, "6", 800, "6", 60, None, false),
        ("hangs-at-once", 0, 800, "60", 800, "0", 60, Some(10..=10), true),
        ("hangs-at-once-over-more", 0, 96_000, "60", 800, "0", 36, Some(12..=20), true),
        ("hangs-at-once-once-loaded", 4, 96_000, "60", 800, "0", 40, Some(12..=20), true),
        ("hangs-again", 0, 800, "0", 800, "60", 60, Some(10..=10), true),
        ("hangs-again-over-more", 0, 800, "0", 160_000, "60", 36, Some(10..=20), true),
        ("out-of-time", 0, 800, "0.5", 800, "60", 8, Some(0..=8), false),
    ];
    // All at once, each with a pool of its own: they mostly wait.
    futures_util::future::join_all(rows.map(|(name, load, samples, first, more, again, left, given, its_fault)| {
        let spec = parakeet_spec(worker(name, load, samples, first, more, again), std::path::Path::new("lib"), &model);
        let pool = ResidentPool::new(scratch.dir.join("hub"), None).with_run_least(Duration::from_secs(10));
        async move {
            let deadline = std::time::Instant::now() + Duration::from_secs(left);
            let got = pool.transcribe(&spec, Input::Samples { rate: 16_000, samples: &vec![0.0; samples] }, deadline).await;
            match (&got, given) {
                (Ok((text, _)), None) => assert_eq!(text, "One two.", "{name}"),
                (Err(why), Some(given)) => {
                    let had = why.strip_prefix("the resident runner took over ").and_then(|why| why.strip_suffix(" s")).and_then(|had| had.parse::<u64>().ok());
                    assert!(had.is_some_and(|had| given.contains(&had)), "{name}: {why}, not {given:?}");
                }
                _ => panic!("{name}: {got:?}"),
            }
            // It is ended within a second or so, which a busy machine may not do.
            let spared = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!its_fault || spared + Duration::from_secs(5) >= pill_hub::dictation::FALLBACK_LEAST, "{name}: {spared:?} left for the runner run once");
            assert_eq!(pool.failed_recently(&spec.key), its_fault, "{name}");
            assert_eq!(pool.view().is_some(), got.is_ok(), "{name}: one given up on is reaped");
        }
    }))
    .await;
}

/// A note of why a recording's words were kept is a line of the hub's log, once
/// and without the words; the worker ending over a later recording is said
/// without it, as it has nothing to do with that. An answer with no note, as an
/// older worker's, is taken as well, and logs nothing. This test run again
/// stands for the hub, its standard error being the log.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_of_why_words_were_kept_is_logged_and_never_said_of_a_later_failure() {
    use std::os::unix::fs::PermissionsExt as _;
    const HUB: &str = "PILL_TEST_DICTATION_NOTES_HUB";
    if std::env::var_os(HUB).is_none() {
        let this = "dictation::a_note_of_why_words_were_kept_is_logged_and_never_said_of_a_later_failure";
        let hub = tokio::process::Command::new(std::env::current_exe().unwrap()).args([this, "--exact", "--nocapture"]).env(HUB, "1").output().await.unwrap();
        let log = String::from_utf8_lossy(&hub.stderr);
        assert!(hub.status.success(), "{}: {log}", hub.status);
        let lines: Vec<&str> = log.lines().filter(|line| line.contains("pill-hub: dictation: ")).collect();
        assert_eq!(lines, ["pill-hub: dictation: a short recording could not be read again, so its words are kept: it broke"], "{log}");
        assert!(!log.contains("Kept.") && !log.contains("Next."), "never the words: {log}");
        return;
    }
    let scratch = Scratch::new("dictation-resident-notes");
    let model = parakeet_model_dir(&scratch.dir.join("model"));
    // It answers two recordings of 800 samples, the first with a note, and
    // ends over the third without a word.
    let worker = scratch.dir.join("says-why");
    let script = r#"#!/bin/sh
read -r init
echo '{"ok":true}'
read -r head
head -c 3200 > /dev/null
echo '{"ok":true,"id":1,"text":"Kept.","notes":["a short recording could not be read again, so its words are kept: it broke"]}'
read -r head
head -c 3200 > /dev/null
echo '{"ok":true,"id":2,"text":"Next."}'
read -r head
head -c 3200 > /dev/null
"#;
    std::fs::write(&worker, script).unwrap();
    std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let pool = ResidentPool::new(scratch.dir.join("hub"), None);
    let spec = parakeet_spec(worker, std::path::Path::new("lib"), &model);
    let samples = [0.0; 800];
    let input = Input::Samples { rate: 16_000, samples: &samples };
    for text in ["Kept.", "Next."] {
        assert_eq!(pool.transcribe(&spec, input, soon()).await.unwrap().0, text);
    }
    assert_eq!(pool.transcribe(&spec, input, soon()).await.unwrap_err(), "the dictation worker ended: it said nothing");
}

/// The worker is told how much of the local model's time is left for a
/// recording, without what loading it took, so what it reads again of a long
/// one never costs the words it had.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_is_told_the_time_left_for_a_recording_once_it_is_loaded() {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new("dictation-resident-left");
    let model = parakeet_model_dir(&scratch.dir.join("model"));
    // It takes 2 s to load, and its words are the time it was told.
    let worker = scratch.dir.join("says-left");
    std::fs::write(&worker, "#!/bin/sh\nread -r init\nsleep 2\necho '{\"ok\":true}'\nread -r head\nleft=${head##*\\\"left_ms\\\":}\nhead -c 3200 > /dev/null\necho \"{\\\"ok\\\":true,\\\"id\\\":1,\\\"text\\\":\\\"${left%\\}}\\\"}\"\nread -r end\n").unwrap();
    std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let pool = ResidentPool::new(scratch.dir.join("hub"), None);
    let spec = parakeet_spec(worker, std::path::Path::new("lib"), &model);
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let (said, _) = pool.transcribe(&spec, Input::Samples { rate: 16_000, samples: &[0.0; 800] }, deadline).await.unwrap();
    let left: u64 = said.parse().unwrap_or_else(|_| panic!("not a time: {said}"));
    assert!((1_000..=58_000).contains(&left), "{left} ms of 60 s, after 2 s of loading");
}

/// Parakeet's worker holds what its longest recording took until it ends:
/// after one over a minute it is kept for the next segment, then reaped soon,
/// not in five minutes. A mic press meanwhile loads a fresh one, kept as
/// long as any: never taking the worker from a recording that has it, nor
/// between two of its segments, but once it is written down.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_recordings_worker_is_reaped_soon_or_swapped_for_a_fresh_one_as_the_mic_is_pressed() {
    use pill_hub::dictation_runners::process_alive;
    let Some(c_api) = fake_sherpa("2.0.3") else { return eprintln!("no C compiler: skipped") };
    let scratch = Scratch::new("dictation-resident-long");
    let model = parakeet_model_dir(&scratch.dir.join("model"));
    let long_ttl = Duration::from_millis(1500);
    let pool = ResidentPool::with_times(scratch.dir.join("hub"), Some(worker_exe()), Duration::from_secs(300), long_ttl, Duration::from_secs(20));
    let spec = parakeet_spec(worker_exe(), &c_api, &model);
    let of = |n: usize| {
        let (pool, spec) = (&pool, &spec);
        async move { pool.transcribe(spec, Input::Samples { rate: 16_000, samples: &vec![0.0; n] }, soon()).await.unwrap() }
    };
    let (minute, long) = (60 * 16_000, 61 * 16_000);
    let pid = || pool.view().and_then(|v| v.pid).map(|pid| pid as i32);

    assert!(!of(minute).await.1);
    let first = pid().expect("kept");
    tokio::time::sleep(long_ttl * 2).await;
    assert_eq!(pid(), Some(first), "a minute's recording: kept its whole time");

    // Two segments, one after the other, by the one worker; then it goes.
    for _ in 0..2 {
        assert_eq!(of(long).await, (format!("heard {long} samples at 16000"), true));
        assert_eq!(pid(), Some(first), "kept for the next segment");
    }
    until(Duration::from_secs(10), || pool.view().is_none().then_some(())).await.expect("reaped soon after");
    until(Duration::from_secs(10), || (!process_alive(first)).then_some(())).await.expect("its process, and so its memory, gone");
    assert!(!pool.failed_recently(&spec.key), "never counted against its model");

    // A mic press before that: a fresh one at once, kept past the short time
    // though it is not used.
    assert!(!of(long).await.1, "loaded again");
    let swollen = pid().expect("kept a moment");
    assert!(pool.warm(spec.clone()));
    let fresh = until(Duration::from_secs(20), pid).await.expect("loaded afresh");
    assert_ne!(fresh, swollen);
    until(Duration::from_secs(10), || (!process_alive(swollen)).then_some(())).await.expect("the old one gone");
    tokio::time::sleep(long_ttl * 2).await;
    assert_eq!(pid(), Some(fresh), "a fresh one is kept as long as any");
    assert!(pool.warm(spec.clone()));
    assert_eq!(pid(), Some(fresh), "and a mic press keeps it");

    // One pressed while a short recording has a worker not swollen: kept.
    let press_during = |n: usize| {
        let (pool, spec, of) = (&pool, &spec, &of);
        async move {
            let (said, ()) = tokio::join!(of(n), async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                assert!(pool.warm(spec.clone()));
            });
            assert_eq!(said, (format!("heard {n} samples at 16000"), true));
        }
    };
    press_during(4321).await;
    assert_eq!(pid(), Some(fresh), "nothing to swap");

    // Never from under a long recording, which takes 5 s, past the short
    // time, nor from its next segment. Once all of it is written down, a fresh
    // one is loaded with no other press, and kept past the short time as the
    // member speaks: whether the worker was swollen before or is by it.
    of(long).await;
    assert_eq!(pid(), Some(fresh), "the press in the short one is spent");
    // Just past when it would be swapped: well before it is reaped.
    tokio::time::sleep(RESIDENT_SWAP_AFTER + Duration::from_millis(150)).await;
    assert_eq!(pid(), Some(fresh), "and swaps nothing");
    let mut had = fresh;
    for _ in 0..2 {
        press_during(long + 1).await;
        assert_eq!(of(long).await, (format!("heard {long} samples at 16000"), true), "its next segment waits for no load");
        assert_eq!(pid(), Some(had), "and has the same worker");
        let next = until(Duration::from_secs(20), || pid().filter(|pid| *pid != had)).await.expect("loaded afresh");
        until(Duration::from_secs(10), || (!process_alive(had)).then_some(())).await.expect("the swollen one gone");
        tokio::time::sleep(long_ttl * 2).await;
        assert_eq!(pid(), Some(next), "still there when they stop");
        had = next;
    }
    assert_eq!(of(8_000).await, ("heard 8000 samples at 16000".to_owned(), true), "so the next recording waits for no load");
}

/// A load reaped, or another model asked for, while it runs is dropped
/// quietly: never counted against its model, and never put in the slot
/// once it ends.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_load_superseded_part_way_is_never_counted_against_its_model() {
    if !has_python() {
        return eprintln!("no python3: skipped");
    }
    let scratch = Scratch::new("dictation-resident-superseded");
    let server = mock_server_at(&scratch.dir.join("bin"));
    let pool = ResidentPool::new(scratch.dir.join("hub"), None);
    let a = whisper_spec(&server, &scratch.dir.join("models/slow-a.bin"));
    let b = whisper_spec(&server, &scratch.dir.join("models/b.bin"));
    assert!(pool.warm(a.clone()) && pool.view().is_some_and(|v| v.phase == "loading" && v.key == a.key));
    assert!(pool.warm(b.clone()), "another model asked for while A loads");
    until(Duration::from_secs(20), || pool.view().filter(|v| v.phase == "ready" && v.key == b.key)).await.expect("B loaded");
    // A's load ends meanwhile (it takes 1.5 s): dropped, never put in the slot.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(pool.view().map(|v| v.key), Some(b.key.clone()), "the superseded load never takes the slot");
    assert!(!pool.failed_recently(&a.key), "A was superseded, not failed");
    // Reaped while it loads: the same.
    assert!(pool.warm(a.clone()));
    pool.evict();
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert!(pool.view().is_none());
    assert!(!pool.failed_recently(&a.key));
}

/// Dropping the pool (the hub stopping) kills its live runner and removes
/// its socket and pid file. A `whisper-server` a hub killed before it could
/// reap it is found by its pid file as the next one starts and ended;
/// a pid file naming any other program never ends that program.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_reaps_its_runner_as_it_drops_and_a_killed_hubs_server_is_ended_at_start() {
    if !has_python() {
        return eprintln!("no python3: skipped");
    }
    let scratch = Scratch::new("dictation-resident-drop");
    let data = scratch.dir.join("hub");
    let server = mock_server_at(&scratch.dir.join("bin"));
    let pool = ResidentPool::new(data.clone(), None);
    let spec = whisper_spec(&server, &scratch.dir.join("models/m.bin"));
    assert!(pool.warm(spec.clone()));
    let ready = until(Duration::from_secs(20), || pool.view().filter(|v| v.phase == "ready")).await.expect("loaded");
    let (pid, sock) = (ready.pid.unwrap() as i32, ready.sock.unwrap());
    let pid_file = sock.with_extension("pid");
    assert_eq!(std::fs::read_to_string(&pid_file).unwrap().trim(), pid.to_string());
    assert_eq!(pill_hub::dictation_runners::process_name(pid).as_deref(), Some("whisper-server"));
    drop(pool);
    assert!(until(Duration::from_secs(10), || (!pill_hub::dictation_runners::process_alive(pid)).then_some(())).await.is_some(), "killed with the pool");
    assert!(!sock.exists() && !pid_file.exists());

    // A server left running by a hub killed outright, and a pid file that
    // names another program.
    let run = pill_hub::dictation_runners::run_dir(&data);
    let left_sock = run.join("w-41.sock");
    let mut left = std::process::Command::new(&server).arg("-m").arg(scratch.dir.join("models/m.bin")).arg("--host").arg(&left_sock).stderr(std::process::Stdio::null()).spawn().unwrap();
    std::fs::write(run.join("w-41.pid"), format!("{}\n", left.id())).unwrap();
    let mut other = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    std::fs::write(run.join("w-42.pid"), format!("{}\n", other.id())).unwrap();
    std::fs::write(run.join("w-42.sock"), b"").unwrap();
    assert!(until(Duration::from_secs(10), || left_sock.exists().then_some(())).await.is_some());
    pill_hub::dictation_runners::sweep(&data);
    assert!(until(Duration::from_secs(10), || left.try_wait().unwrap().map(|_| ())).await.is_some(), "the left server is ended");
    assert!(other.try_wait().unwrap().is_none(), "another program is never ended");
    let _ = other.kill();
    assert!(listing(&run).is_empty(), "{:?}", listing(&run));
}

/// A resident run is given as long as its recording needs within what is left,
/// and stopped in time for the runner run once, loaded already or not; but not
/// over a recording so long that a slow machine may need all there is, where
/// running out of it is not counted against the model.
#[test]
fn a_resident_run_is_given_time_by_its_length_within_what_is_left() {
    use pill_hub::dictation_resident::{run_within, RESIDENT_RUN_LEAST, RESIDENT_SPARE};
    let secs = Duration::from_secs;
    let (warm, cold) = (secs(119) - RESIDENT_SPARE, secs(99) - RESIDENT_SPARE);
    for (name, seconds, left, within) in [
        ("a short one's hang is caught in 30 s", 3.0, 119, RESIDENT_RUN_LEAST),
        ("20 s", 20.0, 119, secs(80)),
        ("26 s", 26.0, 119, warm),
        ("30 s, all that is left were none kept back", 30.0, 119, warm),
        ("51 s", 51.0, 119, warm),
        ("one a slow machine may need it all for", 52.0, 119, secs(119)),
        ("a whole segment", 300.0, 119, secs(119)),
        ("20 s after a slow load", 20.0, 99, secs(80)),
        ("21 s after a slow load", 21.0, 99, cold),
        ("41 s after a slow load", 41.0, 99, cold),
        ("42 s after a slow load", 42.0, 99, secs(99)),
        ("just enough left", 10.0, 46, RESIDENT_RUN_LEAST),
        ("less than enough left", 10.0, 45, secs(40)),
        ("never more than is left", 3.0, 10, secs(10)),
    ] {
        assert_eq!(run_within(seconds, secs(left)), within, "{name}");
    }
}

/// What is read again is stopped in time for the runner run once, so a hang
/// there costs no words and counts against the model; but not on a machine too
/// slow for that to help, which has all the time there is.
#[test]
fn a_recording_read_again_leaves_the_runner_run_once_its_time() {
    use pill_hub::dictation::FALLBACK_LEAST;
    use pill_hub::dictation_resident::{run_again_within, RESIDENT_RUN_LEAST, RESIDENT_SPARE};
    let secs = Duration::from_secs;
    assert!(FALLBACK_LEAST < RESIDENT_SPARE && RESIDENT_SPARE < pill_hub::dictation_worker::GAP_SPARE);
    let most = secs(119) - RESIDENT_SPARE;
    for (name, seconds, first, left, within) in [
        ("a short one", 6.5, 1, 119, RESIDENT_RUN_LEAST),
        ("20 s in halves", 23.0, 1, 119, secs(92)),
        ("25 s in halves", 28.0, 1, 119, most),
        ("30 s in halves", 33.0, 1, 119, most),
        ("first read as slowly as one run once may be", 33.0, 15, 105, secs(105) - RESIDENT_SPARE),
        ("first read more slowly than that", 33.0, 16, 104, secs(104)),
        ("just enough left", 33.0, 1, 46, RESIDENT_RUN_LEAST),
        ("less than enough left", 33.0, 1, 45, secs(45)),
        ("next to none left", 33.0, 1, 5, secs(5)),
    ] {
        assert_eq!(run_again_within(seconds, secs(first), secs(left)), within, "{name}");
    }
}

/// A Whisper runner the hub installed before `whisper-server` was kept
/// beside it is fetched again once, in the background, while its model is
/// in use: one fetch however often it is asked, whatever was loaded reaped
/// once it is in place, and the runner available all along.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_whisper_runner_from_before_its_server_is_fetched_again_once_in_the_background() {
    if !has_python() {
        return eprintln!("no python3: skipped");
    }
    use std::os::unix::fs::PermissionsExt as _;
    let cli = "#!/bin/sh\ncase \"$1\" in --help) exit 0;; esac\necho 'run once'\n";
    let server_body = mock_server();
    let archive = {
        let mut b = tar::Builder::new(Vec::new());
        raw_entry(&mut b, "whisper-test/", tar::EntryType::Directory, None, 0o755, b"");
        raw_entry(&mut b, "whisper-test/whisper-cli", tar::EntryType::Regular, None, 0o755, cli.as_bytes());
        raw_entry(&mut b, "whisper-test/whisper-server", tar::EntryType::Regular, None, 0o755, server_body.as_bytes());
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&b.into_inner().unwrap()).unwrap();
        gz.finish().unwrap()
    };
    let served = archive.clone();
    let files = Standin::start(move |seen| if seen.path == "/whisper.tar.gz" { Answer { status: 200, headers: vec![], body: served.clone(), wait: Duration::from_millis(400) } } else { json_answer(404, json!({})) });
    let pin = RunnerArchive {
        runtime: LocalRuntime::WhisperGgml,
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        version: "test".into(),
        url: format!("{}/whisper.tar.gz", files.url()),
        sha256: sha(&archive),
        bytes: archive.len() as u64,
        format: ArchiveFormat::TarGz,
        root: "whisper-test".into(),
        binary: "whisper-cli".into(),
        extra_binaries: vec!["whisper-server".into()],
        libs: Vec::new(),
    };
    let h = start_hub("dictation-whisper-refresh").await;
    let data = h._scratch.dir.join("own");
    // As a hub from before left it: `whisper-cli` alone in its manifest.
    let (model, _) = whisper_installed(&data);
    let runner = pill_hub::dictation_runners::runner_dir(&data, LocalRuntime::WhisperGgml);
    std::fs::remove_file(runner.join("whisper-server")).unwrap();
    std::fs::write(runner.join("whisper-cli"), cli).unwrap();
    std::fs::set_permissions(runner.join("whisper-cli"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let manifest = json!({ "id": "whisper_ggml", "runtime": "whisper_ggml", "version": "b5907", "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "binary": "whisper-cli", "sha256": "0".repeat(64), "bytes": 1, "files": [{ "path": "whisper-cli", "sha256": sha(cli.as_bytes()), "bytes": cli.len() }], "installed_at": 1 });
    std::fs::write(runner.join("runner.json"), manifest.to_string()).unwrap();
    assert!(pill_hub::dictation_runners::installed_runner(&data, LocalRuntime::WhisperGgml).is_some());
    assert!(pill_hub::dictation_runners::installed_extra_binary(&data, LocalRuntime::WhisperGgml, "whisper-server").is_none());

    let pool = Arc::new(ResidentPool::new(data.clone(), None));
    let local = Arc::new(RunnerBackend::new(None, Some(data.clone()), |_| None).with_resident(pool.clone()));
    let catalog = pill_proto::dictation::local_catalog();
    let dictation = Dictation::with_all(data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], catalog, vec![pin], vec![], local);
    // Something loaded meanwhile (another model's server), to be reaped.
    let other = whisper_spec(&mock_server_at(&h._scratch.dir.join("bin")), &h._scratch.dir.join("models/other.bin"));
    let other_key = other.key.clone();
    assert!(pool.warm(other));
    until(Duration::from_secs(20), || pool.view().filter(|v| v.phase == "ready")).await.expect("loaded");
    let set = pill_proto::dictation::SetTranscription { mode: Some(pill_proto::DictationMode::Local), local_model: Some(model.id.clone()), ..Default::default() };
    h.hub.record.apply(pill_proto::Envelope::new("refresh-in-use", Actor::Member { member: h.owner.clone() }, pill_proto::Command::DictationSetTranscription(set))).await.unwrap();
    // Two mic presses: one fetch.
    assert_eq!(dictation.warm(&DictationContext::default()).await, Ok(Warmed::Nothing), "nothing loaded yet: no server");
    tokio::time::sleep(WARM_EVERY).await;
    let _ = dictation.warm(&DictationContext::default()).await;
    let until_at = std::time::Instant::now() + Duration::from_secs(20);
    while pill_hub::dictation_runners::installed_extra_binary(&data, LocalRuntime::WhisperGgml, "whisper-server").is_none() {
        assert!(std::time::Instant::now() < until_at, "whisper-server never came");
        let item = dictation.status_of(&h.row().await).catalog.into_iter().find(|m| m.id == model.id).unwrap();
        assert_eq!(item.runner, RunnerState::Available, "the runner stays available while it is fetched again");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // What was loaded is reaped once the runner is swapped (a mic press
    // after that may load the model in use, with its new server).
    assert!(until(Duration::from_secs(10), || pool.view().is_none_or(|v| v.key != other_key).then_some(())).await.is_some(), "what was loaded is reaped once the runner is swapped");
    assert_eq!(files.seen("/whisper.tar.gz").len(), 1, "fetched once");
    let _ = dictation.warm(&DictationContext::default()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(files.seen("/whisper.tar.gz").len(), 1, "never again this run");
    assert_eq!(dictation.status_of(&h.row().await).catalog.into_iter().find(|m| m.id == model.id).unwrap().runner, RunnerState::Available);
    h.hub.stop().await;
}

#[cfg(unix)]
static STUB_FFMPEG: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

#[cfg(unix)]
fn stub_ffmpeg() -> Option<std::path::PathBuf> {
    STUB_FFMPEG.get().cloned()
}

/// A recording that cannot be made ready at all (not a WAV, and no
/// `ffmpeg`) is said as it is: no resident failure said, no runner run
/// once. One `ffmpeg` makes a WAV of is made once, by it, even when the
/// resident runner then fails and the runner run once takes that WAV.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recording_that_cannot_be_read_is_said_as_it_is_and_ffmpeg_runs_once() {
    if !has_python() {
        return eprintln!("no python3: skipped");
    }
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new("dictation-resident-ffmpeg");
    let data = scratch.dir.join("hub");
    let (model, dir) = whisper_installed(&data);
    let pool = Arc::new(ResidentPool::new(data.clone(), None));
    let none = RunnerBackend::new(None, Some(data.clone()), |_| None).with_resident(pool.clone()).with_ffmpeg(|| None);
    let (said, used, _) = through_as(&none, &model, &dir, &scratch.dir, AUDIO, "audio/webm", "").await;
    assert_eq!(said.unwrap_err(), pill_hub::dictation::NO_FFMPEG);
    assert_eq!(used, None, "neither a resident failure nor a fallback");
    assert!(pool.view().is_none(), "nothing loaded for a recording that could not be read");

    let tone = scratch.dir.join("tone.wav");
    std::fs::write(&tone, wav()).unwrap();
    let log = scratch.dir.join("ffmpeg.log");
    let stub = scratch.dir.join("ffmpeg");
    std::fs::write(&stub, format!("#!/bin/sh\necho ran >> '{}'\nfor a in \"$@\"; do last=\"$a\"; done\ncp '{}' \"$last\"\n", log.display(), tone.display())).unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _ = STUB_FFMPEG.set(stub);
    let made = RunnerBackend::new(None, Some(data.clone()), |_| None).with_resident(pool.clone()).with_ffmpeg(stub_ffmpeg);
    let (said, used, _) = through_as(&made, &model, &dir, &scratch.dir, AUDIO, "audio/webm", "").await;
    assert_eq!((said.unwrap().as_str(), used), ("heard 16000 Hz 1ch: en - json 0.0", Some("resident_cold")));
    // The server crashes on this one: `whisper-cli` takes the WAV made.
    let (said, used, _) = through_as(&made, &model, &dir, &scratch.dir, AUDIO, "audio/webm", "crash-now").await;
    assert_eq!((said.unwrap().as_str(), used), ("fallback words", Some("fallback")));
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 2, "ffmpeg once a recording, never twice");
}

/// A resident library this hub's program may never load (macOS library
/// validation: signed by another team) is kept from being fetched again
/// on every start: a marker for this very program and pin. Another pin
/// (or another build of the hub) is tried again.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resident_library_refused_for_its_signature_is_not_fetched_again_until_something_changes() {
    // The worker says what the loader said: here, as macOS says it.
    let Some(c_api) = fake_sherpa("code signature not valid for use in process") else { return eprintln!("no C compiler: skipped") };
    let (runner, resident) = (runner_tar_gz(), resident_tar_bz2(&c_api));
    let mut other = resident.clone();
    other.extend_from_slice(b"\0");
    let (served, served_other) = (resident.clone(), other.clone());
    let files = {
        let base = parakeet_files();
        let runner = runner.clone();
        Standin::start(move |seen| {
            let body = match seen.path.as_str() {
                "/runner.tar.gz" => runner.clone(),
                "/resident.tar.bz2" => served.clone(),
                "/resident2.tar.bz2" => served_other.clone(),
                path => match base.iter().find(|(name, _)| path == format!("/m/{name}")) {
                    Some((_, bytes)) => bytes.clone(),
                    None => return json_answer(404, json!({})),
                },
            };
            Answer { status: 200, headers: vec![], body, wait: Duration::ZERO }
        })
    };
    let h = start_hub("dictation-resident-unsupported").await;
    let data = h._scratch.dir.join("own");
    std::fs::create_dir_all(&data).unwrap();
    let model = parakeet(&files.url());
    let rpin = resident_pin(&files.url(), &resident);
    let make = |rpin: RunnerArchive| {
        let pool = Arc::new(ResidentPool::new(data.clone(), Some(worker_exe())));
        let local = Arc::new(RunnerBackend::new(None, Some(data.clone()), |_| None).with_resident(pool));
        Dictation::with_all(data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], vec![model.clone()], vec![pin(&files.url(), &runner)], vec![rpin], local)
    };
    let first = make(rpin.clone());
    let was = h.row().await.transcription;
    first.start_download_as(&model.id, Some(as_owner(&h, was, "unsupported-one-tap"))).unwrap();
    assert_eq!(first.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert!(until_local(&h, &model.id, Duration::from_secs(10)).await);
    let marker = pill_hub::dictation_runners::unsupported_marker(&data);
    assert!(until(Duration::from_secs(20), || marker.exists().then_some(())).await.is_some(), "the refusal is kept");
    assert!(pill_hub::dictation_runners::installed_resident_lib(&data).is_none());
    assert_eq!(files.seen("/resident.tar.bz2").len(), 1);
    // The next start of the same hub: not fetched again.
    let second = make(rpin.clone());
    assert_eq!(second.warm(&DictationContext::default()).await, Ok(Warmed::Nothing));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(files.seen("/resident.tar.bz2").len(), 1, "same program, same pin: skipped");
    // Another pin: tried again.
    let mut moved = resident_pin(&files.url(), &other);
    moved.url = format!("{}/resident2.tar.bz2", files.url());
    let third = make(moved);
    let _ = third.warm(&DictationContext::default()).await;
    assert!(until(Duration::from_secs(20), || (files.seen("/resident2.tar.bz2").len() == 1).then_some(())).await.is_some(), "another pin is tried");
    h.hub.stop().await;
}

// ------------------------------------------------------------- ffmpeg

/// A stand-in `ffmpeg`: starts (`--help`), and makes any recording `tone`,
/// saying on `log` each time it does.
#[cfg(unix)]
fn ffmpeg_script(tone: &std::path::Path, log: &std::path::Path) -> String {
    format!(
        "#!/bin/sh\ncase \"$1\" in --help|-version) echo 'ffmpeg version stand-in'; exit 0;; esac\necho ran >> '{}'\nfor a in \"$@\"; do last=\"$a\"; done\ncp '{}' \"$last\"\n",
        log.display(),
        tone.display()
    )
}

/// `ffmpeg`'s archive as a Linux build packs one: `ffmpeg` and `ffprobe`,
/// with another program, a link and entries made to reach outside, which
/// are never written.
#[cfg(unix)]
fn ffmpeg_tar_gz(script: &str) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    raw_entry(&mut b, "ffmpeg-test/", tar::EntryType::Directory, None, 0o755, b"");
    raw_entry(&mut b, "ffmpeg-test/ffmpeg", tar::EntryType::Regular, None, 0o644, script.as_bytes());
    raw_entry(&mut b, "ffmpeg-test/ffprobe", tar::EntryType::Regular, None, 0o644, b"#!/bin/sh\necho ffprobe\n");
    raw_entry(&mut b, "ffmpeg-test/ffplay", tar::EntryType::Regular, None, 0o755, b"not wanted");
    raw_entry(&mut b, "ffmpeg-test/lib", tar::EntryType::Symlink, None, 0o777, b"");
    raw_entry(&mut b, "ffmpeg-test/../escaped-ffmpeg", tar::EntryType::Regular, None, 0o755, b"evil");
    raw_entry(&mut b, "../escaped-ffmpeg", tar::EntryType::Regular, None, 0o755, b"evil");
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&b.into_inner().unwrap()).unwrap();
    gz.finish().unwrap()
}

/// `ffmpeg`'s archive as a macOS build packs one: a zip, `ffprobe` given
/// as `probe` (a link when `probe_link`), and entries made to reach
/// outside, which are never written.
#[cfg(unix)]
fn ffmpeg_zip(script: &str, probe_link: bool) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).unix_permissions(0o644);
    out.start_file("ffmpeg", options).unwrap();
    out.write_all(script.as_bytes()).unwrap();
    if probe_link {
        out.add_symlink("ffprobe", "/bin/sh", SimpleFileOptions::default()).unwrap();
    } else {
        out.start_file("ffprobe", options).unwrap();
        out.write_all(b"#!/bin/sh\necho ffprobe\n").unwrap();
    }
    out.start_file("../escaped-ffmpeg-zip", options).unwrap();
    out.write_all(b"evil").unwrap();
    out.start_file("/tmp/pill-escaped-ffmpeg-zip", options).unwrap();
    out.write_all(b"evil").unwrap();
    out.finish().unwrap().into_inner()
}

fn ffmpeg_pin(at: &str, archive: &[u8], format: ArchiveFormat, root: &str) -> FfmpegArchive {
    FfmpegArchive {
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        version: "test".into(),
        url: format!("{at}/ffmpeg.archive"),
        sha256: sha(archive),
        bytes: archive.len() as u64,
        format,
        root: root.into(),
        binary: "ffmpeg".into(),
        extra_binaries: vec!["ffprobe".into()],
    }
}

/// Serves `ffmpeg`'s archive at `/ffmpeg.archive` after `wait` (on its
/// first request `first` in its place, when given), Parakeet's files and
/// a runner's archive beside it.
fn ffmpeg_standin(archive: Vec<u8>, wait: Duration, first: Option<Vec<u8>>, runner: Vec<u8>) -> Standin {
    let files = parakeet_files();
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    Standin::start(move |seen| {
        if seen.path == "/ffmpeg.archive" {
            let n = asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let body = match (&first, n) {
                (Some(first), 0) => first.clone(),
                _ => archive.clone(),
            };
            return Answer { status: 200, headers: vec![], body, wait };
        }
        if seen.path == "/runner.tar.gz" {
            return Answer { status: 200, headers: vec![], body: runner.clone(), wait: Duration::ZERO };
        }
        match files.iter().find(|(name, _)| seen.path == format!("/m/{name}")) {
            Some((_, bytes)) => Answer { status: 200, headers: vec![], body: bytes.clone(), wait: Duration::ZERO },
            None => json_answer(404, json!({})),
        }
    })
}

/// A dictation of its own folder: no `ffmpeg` on the machine (only the
/// one it installs under its folder counts), none of the hub's own
/// runners, these pinned.
#[cfg(unix)]
fn ffmpeg_dictation(h: &Hubbed, data: &std::path::Path, models: Vec<LocalModel>, runner_pins: Vec<RunnerArchive>, ffmpeg_pins: Vec<FfmpegArchive>) -> Arc<Dictation> {
    std::fs::create_dir_all(data).unwrap();
    let local = Arc::new(RunnerBackend::new(None, Some(data.to_path_buf()), |_| None).with_ffmpeg(|| None));
    Dictation::with_pins(data.to_path_buf(), h.hub.keys.clone(), h.hub.record.clone(), vec![], models, runner_pins, vec![], ffmpeg_pins, local)
}

/// A CAF voice note, as an iPhone's iMessage sends one.
const CAF: &[u8] = b"caff\x00\x01\x00\x00desc stand-in opus voice note";

/// A voice note only `ffmpeg` reads, on a hub with none: the hub installs
/// its pinned build first, once however many notes wait on it at once
/// (each then made a WAV by it), checked and kept whole, nothing of the
/// archive but `ffmpeg` and `ffprobe` written. A WAV, and the MP3 chat
/// audio takes as it is, never fetch it; nor does the hub's own dictation
/// here, which pins none while a test stands in for the runners.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_voice_note_installs_ffmpeg_once_for_all_that_wait_and_a_wav_never_does() {
    use pill_hub::dictation_runners::{ffmpeg_dir, installed_ffmpeg, installed_ffprobe, runners_dir};
    let h = start_hub("dictation-ffmpeg-on-demand").await;
    let own = h.hub.places.dictation.status().await.unwrap();
    assert!(matches!(own.ffmpeg_state, RunnerState::Available | RunnerState::Missing), "no ffmpeg pinned for the hub's own: {:?}", own.ffmpeg_state);
    let scratch = h._scratch.dir.clone();
    let (tone, log) = (scratch.join("tone.wav"), scratch.join("ffmpeg.log"));
    std::fs::write(&tone, wav()).unwrap();
    let archive = ffmpeg_tar_gz(&ffmpeg_script(&tone, &log));
    let files = ffmpeg_standin(archive.clone(), Duration::from_millis(700), None, Vec::new());
    let want: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(wav()));
    let provider = wav_checking_provider(want);
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "gpt-4o-audio-preview", "key": KEY })).await;
    let data = scratch.join("own");
    let pin = ffmpeg_pin(&files.url(), &archive, ArchiveFormat::TarGz, "ffmpeg-test");
    let dictation = ffmpeg_dictation(&h, &data, vec![], vec![], vec![pin.clone()]);
    let status = dictation.status_of(&h.row().await);
    assert_eq!((status.ffmpeg, status.ffmpeg_state), (false, RunnerState::AutoInstallable));
    let ctx = DictationContext::default();

    // A WAV, and an MP3 chat audio takes as it is: nothing fetched.
    let said = dictation.transcribe_in(&wav(), "audio/wav", Some("speech.wav"), true, &ctx).await;
    assert!(said.ok, "{said:?}");
    assert_eq!(said.text, "streamed words");
    let said = dictation.transcribe_in(b"ID3 stand-in mp3", "audio/mpeg", Some("speech.mp3"), true, &ctx).await;
    assert!(!said.ok, "the stand-in model takes WAV alone");
    assert!(files.seen("/ffmpeg.archive").is_empty(), "a WAV or an MP3 fetched ffmpeg");
    assert_eq!(dictation.status_of(&h.row().await).ffmpeg_state, RunnerState::AutoInstallable);

    // Three voice notes at once: one install, each made a WAV by it.
    let (a, b, c) = tokio::join!(
        dictation.transcribe_in(CAF, "audio/x-caf", Some("a.caf"), true, &ctx),
        dictation.transcribe_in(CAF, "audio/x-caf", Some("b.caf"), true, &ctx),
        dictation.transcribe_in(CAF, "audio/x-caf", Some("c.caf"), true, &ctx),
    );
    for said in [&a, &b, &c] {
        assert!(said.ok, "{said:?}");
        assert_eq!(said.text, "streamed words");
    }
    assert_eq!(files.seen("/ffmpeg.archive").len(), 1, "one install for every note that waited on it");
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 3, "each note made a WAV by the ffmpeg installed");
    let status = dictation.status_of(&h.row().await);
    assert_eq!((status.ffmpeg, status.ffmpeg_state, status.ffmpeg_error), (true, RunnerState::Available, None));
    let dir = ffmpeg_dir(&data);
    assert_eq!(installed_ffmpeg(&data), Some(dir.join("ffmpeg")));
    assert_eq!(installed_ffprobe(&data), Some(dir.join("ffprobe")));
    assert_eq!(listing(&dir), ["ffmpeg", "ffprobe", "runner.json"], "only what is named");
    assert_eq!(listing(&runners_dir(&data)), ["ffmpeg"], "no archive nor staging left");
    let manifest: Value = serde_json::from_slice(&std::fs::read(dir.join("runner.json")).unwrap()).unwrap();
    assert_eq!((manifest["id"].as_str(), manifest.get("runtime"), manifest["sha256"].as_str()), (Some("ffmpeg"), None, Some(pin.sha256.as_str())));
    assert!(!scratch.join("escaped-ffmpeg").exists() && !data.join("dictation/escaped-ffmpeg").exists() && !runners_dir(&data).join("../escaped-ffmpeg").exists());

    // Installed: the next note goes straight to it.
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("d.caf"), true, &ctx).await;
    assert!(said.ok, "{said:?}");
    assert_eq!(files.seen("/ffmpeg.archive").len(), 1, "never fetched again");
    // A dictation started again on the same folder finds it there.
    let again = ffmpeg_dictation(&h, &data, vec![], vec![], vec![pin]);
    assert_eq!(again.status_of(&h.row().await).ffmpeg_state, RunnerState::Available);
    h.hub.stop().await;
}

/// An `ffmpeg` archive whose sum differs keeps nothing, and the note is
/// said to need `ffmpeg`, with why the hub's install failed; a note soon
/// after is told the same without fetching it again (a failure that would
/// only repeat), and one once the cooldown has passed tries again and is
/// written down.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ffmpeg_whose_sum_differs_keeps_nothing_and_a_note_after_the_cooldown_tries_again() {
    let h = start_hub("dictation-ffmpeg-mismatch").await;
    let scratch = h._scratch.dir.clone();
    let (tone, log) = (scratch.join("tone.wav"), scratch.join("ffmpeg.log"));
    std::fs::write(&tone, wav()).unwrap();
    let archive = ffmpeg_tar_gz(&ffmpeg_script(&tone, &log));
    let files = ffmpeg_standin(archive.clone(), Duration::ZERO, Some(b"not the pinned archive".to_vec()), Vec::new());
    let provider = wav_checking_provider(Arc::new(Mutex::new(wav())));
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "gpt-4o-audio-preview", "key": KEY })).await;
    let data = scratch.join("own");
    let dictation = ffmpeg_dictation(&h, &data, vec![], vec![], vec![ffmpeg_pin(&files.url(), &archive, ArchiveFormat::TarGz, "ffmpeg-test")]);
    let ctx = DictationContext::default();
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("a.caf"), true, &ctx).await;
    assert!(!said.ok);
    let why = said.error.unwrap_or_default();
    assert!(why.starts_with(pill_hub::dictation::NO_FFMPEG) && why.contains("pinned checksum"), "{why}");
    let status = dictation.status_of(&h.row().await);
    assert_eq!((status.ffmpeg, status.ffmpeg_state), (false, RunnerState::Failed));
    assert!(status.ffmpeg_error.unwrap_or_default().contains("pinned checksum"));
    assert!(listing(&pill_hub::dictation_runners::runners_dir(&data)).is_empty(), "nothing kept of an ffmpeg that failed its check");
    // Within the cooldown: said again, nothing fetched.
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("b.caf"), true, &ctx).await;
    let why = said.error.unwrap_or_default();
    assert!(why.starts_with(pill_hub::dictation::NO_FFMPEG) && why.contains("pinned checksum"), "{why}");
    assert_eq!(files.seen("/ffmpeg.archive").len(), 1, "never fetched again within the cooldown");
    // Past it: fetched again, and written down.
    dictation.set_ffmpeg_timing(pill_hub::dictation::FFMPEG_INSTALL_WITHIN, Duration::ZERO);
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("c.caf"), true, &ctx).await;
    assert!(said.ok, "{said:?}");
    assert_eq!(files.seen("/ffmpeg.archive").len(), 2);
    assert_eq!(dictation.status_of(&h.row().await).ffmpeg_state, RunnerState::Available);
    h.hub.stop().await;
}

/// Installing a local model fetches `ffmpeg` in the background beside it,
/// once a hub run: an install that failed is not tried again by the next
/// model, never holds up the model, and a voice note still tries again.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_local_model_fetches_ffmpeg_in_the_background_once_a_run() {
    let h = start_hub("dictation-ffmpeg-background").await;
    let scratch = h._scratch.dir.clone();
    let (tone, log) = (scratch.join("tone.wav"), scratch.join("ffmpeg.log"));
    std::fs::write(&tone, wav()).unwrap();
    let archive = ffmpeg_tar_gz(&ffmpeg_script(&tone, &log));
    let runner = runner_tar_gz();
    // Its first answer is not the archive pinned: the background install fails.
    let files = ffmpeg_standin(archive.clone(), Duration::from_millis(200), Some(b"not it".to_vec()), runner.clone());
    // The hub's own folder: the hub takes a local model only once it is there.
    let data = h.data.clone();
    let (model, rpin) = (parakeet(&files.url()), pin(&files.url(), &runner));
    let other = parakeet_as(&files.url(), "parakeet-tdt-0.6b-v2");
    let dictation = ffmpeg_dictation(&h, &data, vec![model.clone(), other.clone()], vec![rpin], vec![ffmpeg_pin(&files.url(), &archive, ArchiveFormat::TarGz, "ffmpeg-test")]);
    dictation.start_download(&model.id).unwrap();
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed, "the model never waits on ffmpeg");
    assert_eq!(dictation.ffmpeg_settled(Duration::from_secs(20)).await, RunnerState::Failed);
    assert_eq!(files.seen("/ffmpeg.archive").len(), 1);
    dictation.start_download(&other.id).unwrap();
    assert_eq!(dictation.settled(&other.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(files.seen("/ffmpeg.archive").len(), 1, "the background install is tried once a run");
    // A voice note for the model in use tries again, and is written down by it.
    h.done("dictation.set_transcription", json!({ "mode": "local", "local_model": model.id })).await;
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("a.caf"), true, &DictationContext::default()).await;
    assert!(said.ok, "{said:?}");
    assert_eq!(said.text, SAID);
    assert_eq!(files.seen("/ffmpeg.archive").len(), 2);
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1, "the note made a WAV by the ffmpeg installed");
    h.hub.stop().await;
}

/// macOS's builds are zip archives: installed the same way, only the two
/// plain files kept, both executable, beside a manifest with no runtime;
/// one whose `ffprobe` is a link keeps nothing at all.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_zip_ffmpeg_installs_whole_and_one_with_a_link_keeps_nothing() {
    use pill_hub::dictation_runners::{install_ffmpeg, installed_ffmpeg, installed_ffprobe, runners_dir};
    let scratch = Scratch::new("dictation-ffmpeg-zip");
    let (tone, log) = (scratch.dir.join("tone.wav"), scratch.dir.join("ffmpeg.log"));
    let script = ffmpeg_script(&tone, &log);
    let (good, linked) = (ffmpeg_zip(&script, false), ffmpeg_zip(&script, true));
    let (serve_good, serve_linked) = (good.clone(), linked.clone());
    let files = Standin::start(move |seen| match seen.path.as_str() {
        "/good/ffmpeg.archive" => Answer { status: 200, headers: vec![], body: serve_good.clone(), wait: Duration::ZERO },
        "/linked/ffmpeg.archive" => Answer { status: 200, headers: vec![], body: serve_linked.clone(), wait: Duration::ZERO },
        _ => json_answer(404, json!({})),
    });
    let client = pill_hub::decisions::https(&[]).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let data = scratch.dir.join("hub");

    let bad = ffmpeg_pin(&format!("{}/linked", files.url()), &linked, ArchiveFormat::Zip, "");
    let why = install_ffmpeg(&client, &data, &bad, 1, &stop, |_| {}).await.unwrap_err();
    assert!(why.contains("not a plain file"), "{why}");
    assert!(listing(&runners_dir(&data)).is_empty(), "nothing kept of an archive with a link");

    let pin = ffmpeg_pin(&format!("{}/good", files.url()), &good, ArchiveFormat::Zip, "");
    let mut seen = 0;
    let at = install_ffmpeg(&client, &data, &pin, 2, &stop, |n| seen = n).await.unwrap();
    assert_eq!(seen, good.len() as u64);
    assert_eq!(Some(at.clone()), installed_ffmpeg(&data));
    assert!(installed_ffprobe(&data).is_some());
    assert_eq!(listing(&runners_dir(&data)), ["ffmpeg"]);
    assert_eq!(listing(at.parent().unwrap()), ["ffmpeg", "ffprobe", "runner.json"]);
    assert!(!std::path::Path::new("/tmp/pill-escaped-ffmpeg-zip").exists() && !data.join("dictation/escaped-ffmpeg-zip").exists());
    // A stop before it is in place keeps nothing, and the one there stays.
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(install_ffmpeg(&client, &data, &pin, 3, &stop, |_| {}).await.is_err());
    assert_eq!(listing(&runners_dir(&data)), ["ffmpeg"]);
    assert_eq!(installed_ffmpeg(&data), Some(at));
}

/// Live, on a machine with the internet (Boat): the real `ffmpeg` pinned
/// for this platform fetched, checked and installed by the hub on a voice
/// note's demand (the machine's own passed over), then a real Opus voice
/// note (`PILL_LIVE_CAF`, a CAF as an iPhone sends one; else an Ogg Opus
/// one made by that `ffmpeg`) made the 16 kHz mono WAV a model reads. Run
/// with `PILL_LIVE_DICTATION=1 cargo nextest run -p pill-hub --test
/// dictation --run-ignored all live_`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "fetches about 25 MB from GitHub"]
async fn live_the_pinned_ffmpeg_installs_on_demand_and_reads_an_opus_voice_note() {
    use pill_hub::dictation::{wav_samples, LocalSttBackend as _};
    if std::env::var("PILL_LIVE_DICTATION").as_deref() != Ok("1") {
        return eprintln!("PILL_LIVE_DICTATION is not 1: skipped");
    }
    let h = start_hub("dictation-live-ffmpeg").await;
    let data = h._scratch.dir.join("own");
    std::fs::create_dir_all(&data).unwrap();
    let local = Arc::new(RunnerBackend::new(None, Some(data.clone()), |_| None).with_ffmpeg(|| None));
    let dictation = Dictation::with_pins(data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], vec![], vec![], vec![], pill_proto::dictation::ffmpeg_catalog(), local.clone());
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": "http://127.0.0.1:9/v1", "wire_format": "chat_input_audio", "model": "gpt-4o-audio-preview", "key": KEY })).await;
    assert_eq!(dictation.status_of(&h.row().await).ffmpeg_state, RunnerState::AutoInstallable);
    let started = std::time::Instant::now();
    // The model is at an address nothing answers: what counts is that the
    // note was made ready for it, past ffmpeg.
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("a.caf"), true, &DictationContext::default()).await;
    eprintln!("live: ffmpeg installed on demand in {:?}; the stand-in note: {said:?}", started.elapsed());
    let status = dictation.status_of(&h.row().await);
    assert_eq!((status.ffmpeg, status.ffmpeg_state, status.ffmpeg_error.as_deref()), (true, RunnerState::Available, None));
    let ffmpeg = pill_hub::dictation_runners::installed_ffmpeg(&data).expect("installed");
    let ffprobe = pill_hub::dictation_runners::installed_ffprobe(&data).expect("installed");
    let version = std::process::Command::new(&ffmpeg).args(["-hide_banner", "-version"]).output().unwrap();
    let version = String::from_utf8_lossy(&version.stdout).lines().next().unwrap_or_default().to_owned();
    eprintln!("live: {version}; {}", ffprobe.display());
    assert!(version.starts_with("ffmpeg version 9.0.2"), "{version}");
    let manifest: Value = serde_json::from_slice(&std::fs::read(ffmpeg.parent().unwrap().join("runner.json")).unwrap()).unwrap();
    eprintln!("live: runner.json {manifest}");

    let work = h._scratch.dir.join("notes");
    std::fs::create_dir_all(&work).unwrap();
    let (note, mime) = match std::env::var_os("PILL_LIVE_CAF") {
        Some(caf) => {
            let at = work.join("note.caf");
            std::fs::copy(caf, &at).unwrap();
            (at, "audio/x-caf")
        }
        None => {
            let at = work.join("note.ogg");
            let made = std::process::Command::new(&ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-ar", "48000", "-ac", "1", "-c:a", "opus", "-strict", "-2", "-f", "ogg"])
                .arg(&at)
                .output()
                .unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            (at, "audio/ogg")
        }
    };
    let wav = local.to_wav(&note, mime).await.unwrap_or_else(|why| panic!("{mime}: {why}"));
    let bytes = std::fs::read(&wav).unwrap();
    let (rate, samples) = wav_samples(&bytes).unwrap();
    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt();
    eprintln!("live: {mime} made a WAV of {} bytes: {rate} Hz, {} samples, rms {rms:.3}", bytes.len(), samples.len());
    assert_eq!(rate, 16_000);
    assert!(samples.len() >= 16_000 * 2, "about 3 s: {}", samples.len());
    assert!(rms > 0.05, "silence: {rms}");
    h.hub.stop().await;
}

/// `PILL_LOCAL_STT_CMD` takes a voice note as it came (`PILL_STT_AUDIO`),
/// its WAV beside it only where one can be made: with no `ffmpeg` and the
/// hub's install of it failing, the note still reaches the command, never
/// waiting on that install nor failing for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_command_takes_a_voice_note_as_it_came_whatever_comes_of_ffmpeg() {
    let h = start_hub("dictation-ffmpeg-command").await;
    // Always larger than its pin: every install of it fails.
    let files = ffmpeg_standin(b"not the archive pinned, and longer than it".to_vec(), Duration::from_millis(300), None, Vec::new());
    let data = h.data.clone();
    let model = parakeet(&files.url());
    let command = r#"printf 'heard %s wav=%s' "$(basename "$PILL_STT_AUDIO")" "${PILL_STT_WAV:-none}""#;
    let local = Arc::new(RunnerBackend::new(Some(command.into()), Some(data.clone()), |_| None).with_ffmpeg(|| None));
    let pin = ffmpeg_pin(&files.url(), b"short", ArchiveFormat::TarGz, "");
    let dictation = Dictation::with_pins(data.clone(), h.hub.keys.clone(), h.hub.record.clone(), vec![], vec![model.clone()], vec![], vec![], vec![pin], local);
    dictation.start_download(&model.id).unwrap();
    assert_eq!(dictation.settled(&model.id, Duration::from_secs(20)).await, LocalModelState::Installed);
    assert_eq!(dictation.ffmpeg_settled(Duration::from_secs(20)).await, RunnerState::Failed, "the background install failed");
    h.done("dictation.set_transcription", json!({ "mode": "local", "local_model": model.id })).await;
    let started = std::time::Instant::now();
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("a.caf"), true, &DictationContext::default()).await;
    assert!(said.ok, "{said:?}");
    assert_eq!(said.text, "heard speech.caf wav=none");
    assert!(started.elapsed() < Duration::from_secs(5), "never waited on ffmpeg: {:?}", started.elapsed());
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("b.caf"), true, &DictationContext::default()).await;
    assert_eq!((said.ok, said.text.as_str()), (true, "heard speech.caf wav=none"));
    h.hub.stop().await;
}

/// A recording waits on the hub's install of `ffmpeg` only so long: past
/// it, it is told `ffmpeg` is being downloaded, and the install goes on in
/// the background; the next note, once it is in place, is written down.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_waits_on_ffmpeg_only_so_long_and_the_install_goes_on() {
    let h = start_hub("dictation-ffmpeg-timeout").await;
    let scratch = h._scratch.dir.clone();
    let (tone, log) = (scratch.join("tone.wav"), scratch.join("ffmpeg.log"));
    std::fs::write(&tone, wav()).unwrap();
    let archive = ffmpeg_tar_gz(&ffmpeg_script(&tone, &log));
    let files = ffmpeg_standin(archive.clone(), Duration::from_millis(1_500), None, Vec::new());
    let provider = wav_checking_provider(Arc::new(Mutex::new(wav())));
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "gpt-4o-audio-preview", "key": KEY })).await;
    let dictation = ffmpeg_dictation(&h, &scratch.join("own"), vec![], vec![], vec![ffmpeg_pin(&files.url(), &archive, ArchiveFormat::TarGz, "ffmpeg-test")]);
    dictation.set_ffmpeg_timing(Duration::from_millis(200), pill_hub::dictation::FFMPEG_RETRY_COOLDOWN);
    let ctx = DictationContext::default();
    let started = std::time::Instant::now();
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("a.caf"), true, &ctx).await;
    assert_eq!(said.error.as_deref(), Some(pill_hub::dictation::FFMPEG_INSTALLING), "{said:?}");
    assert!(started.elapsed() < Duration::from_millis(1_200), "waited past its bound: {:?}", started.elapsed());
    assert!(!pill_hub::dictation::FFMPEG_INSTALLING.contains("still installing"), "never read as the model's runner installing");
    assert!(pill_hub::dictation::FFMPEG_INSTALLING.contains("timed out"), "read as a wait to try again, never as an unreadable recording");
    assert!(!pill_hub::dictation::FFMPEG_INSTALLING.contains("ffmpeg is needed"), "never read as ffmpeg missing");
    assert_eq!(dictation.status_of(&h.row().await).ffmpeg_state, RunnerState::Downloading);
    assert_eq!(dictation.ffmpeg_settled(Duration::from_secs(20)).await, RunnerState::Available, "the install went on");
    let said = dictation.transcribe_in(CAF, "audio/x-caf", Some("b.caf"), true, &ctx).await;
    assert!(said.ok, "{said:?}");
    assert_eq!(files.seen("/ffmpeg.archive").len(), 1);
    h.hub.stop().await;
}

/// Dictation set up for chat audio installs `ffmpeg` in the background as
/// the hub starts, and dictation set up for it once the hub runs does too
/// (once a hub run); off, nothing is fetched.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dictation_set_up_for_chat_audio_fetches_ffmpeg_as_the_hub_starts_or_once_it_is_set_up() {
    let h = start_hub("dictation-ffmpeg-heal").await;
    let scratch = h._scratch.dir.clone();
    let (tone, log) = (scratch.join("tone.wav"), scratch.join("ffmpeg.log"));
    std::fs::write(&tone, wav()).unwrap();
    let archive = ffmpeg_tar_gz(&ffmpeg_script(&tone, &log));
    let files = ffmpeg_standin(archive.clone(), Duration::ZERO, None, Vec::new());
    let pin = ffmpeg_pin(&files.url(), &archive, ArchiveFormat::TarGz, "ffmpeg-test");

    // Off as it starts: nothing; set up for chat audio: fetched.
    let later = ffmpeg_dictation(&h, &scratch.join("later"), vec![], vec![], vec![pin.clone()]);
    let following = later.clone().follow().await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(files.seen("/ffmpeg.archive").is_empty(), "dictation off: nothing fetched");
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": "http://127.0.0.1:9/v1", "wire_format": "chat_input_audio", "model": "gpt-4o-audio-preview", "key": KEY })).await;
    assert!(until(Duration::from_secs(20), || (files.seen("/ffmpeg.archive").len() == 1).then_some(())).await.is_some(), "set up: fetched in the background");
    assert_eq!(later.ffmpeg_settled(Duration::from_secs(20)).await, RunnerState::Available);
    following.abort();

    // A hub starting with it set up already: fetched as it starts.
    let starting = ffmpeg_dictation(&h, &scratch.join("starting"), vec![], vec![], vec![pin]);
    let following = starting.clone().follow().await;
    assert!(until(Duration::from_secs(20), || (files.seen("/ffmpeg.archive").len() == 2).then_some(())).await.is_some(), "fetched as it starts");
    assert_eq!(starting.ffmpeg_settled(Duration::from_secs(20)).await, RunnerState::Available);
    // Another change: once a hub run, and it is there now.
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": "http://127.0.0.1:8/v1", "wire_format": "chat_input_audio", "model": "gpt-4o-audio-preview", "key": KEY })).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(files.seen("/ffmpeg.archive").len(), 2);
    following.abort();
    h.hub.stop().await;
}

/// The hub's own `ffmpeg` from an older pin is replaced in the background,
/// once a hub run: kept and used meanwhile (a note never waits on the
/// swap), and kept whole when the new one fails to install; a hub run
/// later puts the new one in place.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hubs_ffmpeg_from_an_older_pin_is_replaced_in_the_background_and_kept_if_that_fails() {
    use pill_hub::dictation_runners::{ffmpeg_matches_pin, install_ffmpeg, installed_ffmpeg};
    let h = start_hub("dictation-ffmpeg-upgrade").await;
    let scratch = h._scratch.dir.clone();
    let (tone, log) = (scratch.join("tone.wav"), scratch.join("ffmpeg.log"));
    std::fs::write(&tone, wav()).unwrap();
    let old_script = ffmpeg_script(&tone, &log).replace("echo ran", "echo old");
    let new_script = ffmpeg_script(&tone, &log).replace("echo ran", "echo new");
    let (old, new) = (ffmpeg_tar_gz(&old_script), ffmpeg_tar_gz(&new_script));
    // The new archive's first answer is not it: the first replacement fails.
    let files = ffmpeg_standin(new.clone(), Duration::from_millis(300), Some(b"not it".to_vec()), Vec::new());
    let served_old = old.clone();
    let old_files = Standin::start(move |_| Answer { status: 200, headers: vec![], body: served_old.clone(), wait: Duration::ZERO });
    let data = scratch.join("own");
    std::fs::create_dir_all(&data).unwrap();
    let old_pin = ffmpeg_pin(&format!("{}/old", old_files.url()), &old, ArchiveFormat::TarGz, "ffmpeg-test");
    let client = pill_hub::decisions::https(&[]).unwrap();
    let at = install_ffmpeg(&client, &data, &old_pin, 1, &std::sync::atomic::AtomicBool::new(false), |_| {}).await.unwrap();
    let new_pin = ffmpeg_pin(&files.url(), &new, ArchiveFormat::TarGz, "ffmpeg-test");
    assert!(ffmpeg_matches_pin(&data, &old_pin) && !ffmpeg_matches_pin(&data, &new_pin));
    let provider = wav_checking_provider(Arc::new(Mutex::new(wav())));
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "gpt-4o-audio-preview", "key": KEY })).await;

    let first = ffmpeg_dictation(&h, &data, vec![], vec![], vec![new_pin.clone()]);
    assert_eq!(first.status_of(&h.row().await).ffmpeg_state, RunnerState::Available, "the older one counts meanwhile");
    let following = first.clone().follow().await;
    assert!(until(Duration::from_secs(20), || (files.seen("/ffmpeg.archive").len() == 1).then_some(())).await.is_some(), "replaced in the background");
    // A note meanwhile never waits on it: the older one makes its WAV.
    let said = first.transcribe_in(CAF, "audio/x-caf", Some("a.caf"), true, &DictationContext::default()).await;
    assert!(said.ok, "{said:?}");
    first.ffmpeg_settled(Duration::from_secs(20)).await;
    assert_eq!(installed_ffmpeg(&data), Some(at.clone()), "kept whole when its replacement failed");
    assert!(ffmpeg_matches_pin(&data, &old_pin), "the older one is still the one in place");
    assert_eq!(std::fs::read_to_string(&at).unwrap(), old_script);
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().collect::<Vec<_>>(), ["old"], "the note made a WAV by the older one");
    assert_eq!(listing(&pill_hub::dictation_runners::runners_dir(&data)), ["ffmpeg"], "nothing left of the failed replacement");
    // Once a hub run: another change does not fetch it again.
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "base_url": format!("{}/v1", provider.url()), "wire_format": "chat_input_audio", "model": "gpt-4o-mini-audio-preview", "key": KEY })).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(files.seen("/ffmpeg.archive").len(), 1);
    following.abort();

    // The next hub run: replaced.
    let second = ffmpeg_dictation(&h, &data, vec![], vec![], vec![new_pin.clone()]);
    let following = second.clone().follow().await;
    assert!(until(Duration::from_secs(20), || (files.seen("/ffmpeg.archive").len() == 2).then_some(())).await.is_some());
    assert_eq!(second.ffmpeg_settled(Duration::from_secs(20)).await, RunnerState::Available);
    assert!(ffmpeg_matches_pin(&data, &new_pin), "the new pin's build is in place");
    assert_eq!(std::fs::read_to_string(installed_ffmpeg(&data).unwrap()).unwrap(), new_script);
    assert_eq!(listing(&pill_hub::dictation_runners::runners_dir(&data)), ["ffmpeg"], "the older one is gone");
    following.abort();
    h.hub.stop().await;
}

/// Live, on a machine with the internet (Boat): every pinned `ffmpeg`
/// archive, for each platform (the macOS `.zip`s included), fetched,
/// checked against its pin, and read by the hub's own extraction: exactly
/// `ffmpeg` and `ffprobe` taken out, plain programs for that platform
/// (ELF for Linux, Mach-O for macOS). Run with `PILL_LIVE_DICTATION=1
/// cargo nextest run -p pill-hub --test media --run-ignored all dictation::live_`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fetches about 95 MB from GitHub"]
async fn live_every_pinned_ffmpeg_archive_is_read_by_the_hubs_own_extraction() {
    if std::env::var("PILL_LIVE_DICTATION").as_deref() != Ok("1") {
        return eprintln!("PILL_LIVE_DICTATION is not 1: skipped");
    }
    let scratch = Scratch::new("dictation-live-ffmpeg-archives");
    for pin in pill_proto::dictation::ffmpeg_catalog() {
        let name = pin.url.rsplit('/').next().unwrap().to_owned();
        let archive = scratch.dir.join(&name);
        let got = std::process::Command::new("curl").args(["-fsSL", "--retry", "3", "-o"]).arg(&archive).arg(&pin.url).output().unwrap();
        assert!(got.status.success(), "{name}: {}", String::from_utf8_lossy(&got.stderr));
        let bytes = std::fs::read(&archive).unwrap();
        assert_eq!((bytes.len() as u64, sha(&bytes)), (pin.bytes, pin.sha256.clone()), "{name}: not the archive pinned");
        let into = scratch.dir.join(format!("{name}.out"));
        std::fs::create_dir_all(&into).unwrap();
        let wanted: Vec<(String, String)> = pin.files().into_iter().map(|(from, to)| (from.to_owned(), to.to_owned())).collect();
        let files = pill_hub::dictation_runners::extract(&archive, pin.format, &pin.root, &wanted, &into).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!(listing(&into), ["ffmpeg", "ffprobe"], "{name}: only the two programs");
        let magic: &[u8] = if pin.os == "macos" { &[0xcf, 0xfa, 0xed, 0xfe] } else { b"\x7fELF" };
        for file in &files {
            let kept = std::fs::read(into.join(&file.path)).unwrap();
            assert_eq!((kept.len() as u64, sha(&kept)), (file.bytes, file.sha256.clone()), "{name}: {}", file.path);
            assert!(kept.starts_with(magic) && kept.len() > 10_000_000, "{name}: {} is not a {} program", file.path, pin.os);
            assert!(!std::fs::symlink_metadata(into.join(&file.path)).unwrap().file_type().is_symlink());
            eprintln!("live: {name} ({:?}) -> {} {} bytes sha256 {}", pin.format, file.path, file.bytes, file.sha256);
        }
    }
}

// ------------------------------------------------- short dictations

/// `n` words.
fn words(n: usize) -> String {
    (0..n).map(|i| format!("word{i}")).collect::<Vec<_>>().join(" ")
}

/// A provider that writes down whatever `said` holds, and an account whose
/// cleanup answers "Tidied." to every ask.
fn short_provider(said: Arc<Mutex<String>>) -> Standin {
    Standin::start(move |seen| match seen.path.as_str() {
        "/v1/audio/transcriptions" => json_answer(200, json!({ "text": said.lock().unwrap().clone() })),
        "/acct/v1/messages" if seen.any_header_is(ACCOUNT_KEY) => json_answer(200, json!({ "content": [{ "type": "text", "text": "Tidied." }] })),
        _ => json_answer(404, json!({ "message": "no such path" })),
    })
}

/// A hub whose dictation writes down through `provider` and cleans up
/// through an account of it, cleanup on with the short-dictation setting
/// left as it comes.
async fn short_hub(name: &str, provider: &Standin) -> Hubbed {
    let h = start_hub(name).await;
    h.done("harness.add", json!({ "name": "claude-code", "version": "1" })).await;
    h.hub.keys.put_secret("the-account-key", ACCOUNT_KEY, 1).unwrap();
    h.done("model.add", json!({ "name": "cleaner" })).await;
    h.done("account.add", json!({ "name": "acct", "provider": "a-provider", "kind": "key", "format": "messages", "address": format!("{}/acct", provider.url()), "credential": "the-account-key", "models": { "cleaner": "cleaner" } })).await;
    h.hub.keys.put_secret("dictation:custom", KEY, 1).unwrap();
    h.done("dictation.set_transcription", json!({ "mode": "api", "provider": "custom", "base_url": format!("{}/v1", provider.url()), "model": "whisper-1", "key_ref": "dictation:custom" })).await;
    h.done("dictation.set_cleanup", json!({ "enabled": true, "harness": "claude-code", "model": "cleaner" })).await;
    h
}

/// Kept as spoken with nothing said about it: no cleanup, no warning.
fn kept_silently(said: &pill_proto::dictation::DictationResult, words: &str) {
    assert!(said.ok && !said.used_cleanup && said.cleaned_text.is_none() && said.cleanup_warning.is_none(), "{said:?}");
    assert_eq!((said.text.as_str(), said.raw_text.as_str()), (words, words), "{said:?}");
}

fn cleaned(said: &pill_proto::dictation::DictationResult, words: &str) {
    assert!(said.ok && said.used_cleanup && said.cleanup_warning.is_none(), "{said:?}");
    assert_eq!((said.text.as_str(), said.cleaned_text.as_deref(), said.raw_text.as_str()), ("Tidied.", Some("Tidied."), words), "{said:?}");
}

/// Cleanup on, the short-dictation setting as it comes (on, 40 words): a
/// dictation under 40 words is kept as spoken without a word of warning
/// and no cleanup model is asked; one of 40 is cleaned up. The member's
/// own threshold, and the setting turned off, are honoured.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_short_dictation_skips_cleanup_silently_and_a_longer_one_is_cleaned_up() {
    let said = Arc::new(Mutex::new(String::new()));
    let provider = short_provider(said.clone());
    let h = short_hub("dictation-short", &provider).await;
    let dictation = direct(&h);
    let asked = || provider.seen("/acct/v1/messages").len();
    let c = h.row().await.cleanup;
    assert!(c.enabled && c.skip_short && c.short_max_words == 40, "{c:?}");

    for (n, cleans) in [(39, false), (40, true), (1, false), (41, true)] {
        let before = asked();
        *said.lock().unwrap() = words(n);
        let heard = dictation.transcribe(AUDIO, "audio/webm", None, false).await;
        if cleans {
            cleaned(&heard, &words(n));
            assert_eq!(asked(), before + 1, "{n} words");
        } else {
            kept_silently(&heard, &words(n));
            assert_eq!(asked(), before, "{n} words: no cleanup model asked");
        }
    }
    *said.lock().unwrap() = "Hold it.".into();
    kept_silently(&dictation.transcribe(AUDIO, "audio/webm", None, false).await, "Hold it.");

    // The member's own threshold.
    h.done("dictation.set_cleanup", json!({ "short_max_words": 5 })).await;
    let before = asked();
    *said.lock().unwrap() = words(4);
    kept_silently(&dictation.transcribe(AUDIO, "audio/webm", None, false).await, &words(4));
    assert_eq!(asked(), before);
    *said.lock().unwrap() = words(5);
    cleaned(&dictation.transcribe(AUDIO, "audio/webm", None, false).await, &words(5));
    assert_eq!(asked(), before + 1);

    // Turned off: even two words are cleaned up.
    h.done("dictation.set_cleanup", json!({ "skip_short": false })).await;
    *said.lock().unwrap() = "Hold it.".into();
    cleaned(&dictation.transcribe(AUDIO, "audio/webm", None, false).await, "Hold it.");
    assert_eq!(asked(), before + 2);

    // Cleanup off: never asked, whatever the length.
    h.done("dictation.set_cleanup", json!({ "enabled": false })).await;
    *said.lock().unwrap() = words(60);
    kept_silently(&dictation.transcribe(AUDIO, "audio/webm", None, false).await, &words(60));
    assert_eq!(asked(), before + 2);
    h.hub.stop().await;
}

/// One recording streamed in a piece, ended and written down.
async fn streamed_once(dictation: &Dictation, id: &str) -> pill_proto::dictation::DictationResult {
    let now = std::time::Instant::now();
    let streams = dictation.streams();
    streams.begin(1, id, 16_000, DictationContext::default(), false, now).unwrap();
    streams.chunk(1, id, 0, &tone_pcm(0.5), now).unwrap();
    let recording = streams.end(1, id, now).unwrap();
    dictation.transcribe_streamed(recording).await
}

/// A recording streamed while the member speaks (mobile, iPad and the
/// PWA's) and a channel's voice note skip cleanup for a short dictation
/// exactly as one sent whole does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn streamed_recordings_and_channel_voice_notes_skip_short_dictations_too() {
    use pill_hub::channels::{Voice, WriteDown};
    let said = Arc::new(Mutex::new(String::new()));
    let provider = short_provider(said.clone());
    let h = short_hub("dictation-short-streamed", &provider).await;
    let dictation = direct(&h);
    let asked = || provider.seen("/acct/v1/messages").len();

    *said.lock().unwrap() = words(39);
    kept_silently(&streamed_once(&dictation, "short").await, &words(39));
    assert_eq!(asked(), 0);
    *said.lock().unwrap() = words(40);
    cleaned(&streamed_once(&dictation, "long").await, &words(40));
    assert_eq!(asked(), 1);

    let voice = Voice::Dictation(dictation.clone());
    let client = pill_hub::decisions::https(&[]).unwrap();
    *said.lock().unwrap() = words(39);
    assert_eq!(WriteDown::write_down(&voice, &client, "note.ogg", AUDIO).await.unwrap(), words(39));
    assert_eq!(WriteDown::write_down_for(&voice, &client, "note.ogg", AUDIO, true).await.unwrap(), words(39));
    assert_eq!(asked(), 1, "a short voice note asks no cleanup model");
    *said.lock().unwrap() = words(40);
    assert_eq!(WriteDown::write_down_for(&voice, &client, "note.ogg", AUDIO, true).await.unwrap(), "Tidied.");
    assert_eq!(asked(), 2);

    // The member's threshold and the setting turned off hold here too.
    h.done("dictation.set_cleanup", json!({ "short_max_words": 3 })).await;
    *said.lock().unwrap() = "Hold it.".into();
    kept_silently(&streamed_once(&dictation, "two").await, "Hold it.");
    assert_eq!(WriteDown::write_down_for(&voice, &client, "note.ogg", AUDIO, true).await.unwrap(), "Hold it.");
    assert_eq!(asked(), 2);
    h.done("dictation.set_cleanup", json!({ "skip_short": false })).await;
    cleaned(&streamed_once(&dictation, "off").await, "Hold it.");
    assert_eq!(WriteDown::write_down_for(&voice, &client, "note.ogg", AUDIO, true).await.unwrap(), "Tidied.");
    assert_eq!(asked(), 4);
    h.hub.stop().await;
}
