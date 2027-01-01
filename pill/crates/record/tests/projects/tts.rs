//! Read aloud's settings as the record keeps them: the one `tts` row, the
//! device by default; a local model is one of the verified catalog's and
//! a voice one of its own; only a key kept for read aloud is ever named;
//! another provider or address is never sent the key kept for the one
//! before; a thread applies read aloud on the member's direct word, but
//! never moves where his words or a kept key go without asking him, nor
//! may his assistant answer that for him; what it asks shows where they go
//! now, and lapses once that changed; and
//! `workspace.set_read_aloud` reads and writes the device's voice exactly
//! as before.
//!
//! Run with `cargo test -p pill-record --test projects tts::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::tts::{Tts, TtsMode, TtsWireFormat, TTS_KEY};
use pill_proto::*;
use serde_json::{json, Value};

fn cmd(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn set(args: Value) -> Command {
    cmd("tts.set_config", args)
}

fn row(w: &World) -> Tts {
    w.store.find::<Tts>(TTS_KEY).unwrap().unwrap_or_default()
}

fn raised(applied: &Applied) -> &Ask {
    match &applied.output {
        Output::Raised { ask } => ask,
        other => panic!("not asked: {other:?}"),
    }
}

fn invalid(w: &mut World, args: Value) {
    let refused = w.refused(w.member(), set(args.clone()));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{args}: {refused:?}");
}

/// Nothing set: the device's voices, and no row until one is set. A local
/// model and its voice are the catalog's; the row is the one `tts` row,
/// and every change says what it is in one event, never a key.
#[test]
fn a_local_model_and_its_voice_are_the_catalogs() {
    let mut w = World::new();
    assert!(w.store.find::<Tts>(TTS_KEY).unwrap().is_none());
    assert_eq!(row(&w).config.mode, TtsMode::Device);

    invalid(&mut w, json!({ "mode": "local" }));
    invalid(&mut w, json!({ "mode": "local", "local_model": "phonon-40m-en" }));
    invalid(&mut w, json!({ "mode": "local", "local_model": "kokoro-82m", "local_voice": "zoey" }));

    let applied = w.ok(w.member(), set(json!({ "mode": "local", "local_model": "kokoro-82m", "local_voice": "af_heart" })));
    let set_events = events_of(&applied.events, EventKind::TtsConfigSet);
    assert_eq!(set_events.len(), 1);
    assert_eq!(set_events[0].row, RowRef::new(RowKind::Tts, TTS_KEY));
    assert_eq!((set_events[0].detail["local_model"].as_str(), set_events[0].detail["local_voice"].as_str()), (Some("kokoro-82m"), Some("af_heart")));
    let t = row(&w).config;
    assert_eq!((t.mode, t.local_model.as_str(), t.local_voice.as_str()), (TtsMode::Local, "kokoro-82m", "af_heart"));
    assert!(row(&w).rev.0 > 0);

    // The same again is no change.
    assert!(matches!(w.ok(w.member(), set(json!({ "local_voice": "af_heart" }))).output, Output::Skipped { .. }));
    // Another model: the voice chosen for the one before goes with it.
    w.ok(w.member(), set(json!({ "local_model": "phonon-31m-en" })));
    assert_eq!((row(&w).config.local_model.as_str(), row(&w).config.local_voice.as_str()), ("phonon-31m-en", ""));
    w.ok(w.member(), set(json!({ "local_voice": "zoey" })));
    assert_eq!(row(&w).config.local_voice, "zoey");
    // Back to the device: the local choice is kept for later.
    w.ok(w.member(), set(json!({ "mode": "device" })));
    assert_eq!((row(&w).config.mode, row(&w).config.local_model.as_str()), (TtsMode::Device, "phonon-31m-en"));
}

/// A cloud provider: a preset brings its address and format; it needs a
/// model (and, for ElevenLabs, a voice); an address is HTTPS or this
/// machine; only a key kept for read aloud is named.
#[test]
fn a_cloud_provider_needs_its_address_model_and_a_key_kept_for_read_aloud() {
    let mut w = World::new();
    invalid(&mut w, json!({ "mode": "api", "provider": "openai" }));
    invalid(&mut w, json!({ "mode": "api", "provider": "groq", "api_model": "x" }));
    invalid(&mut w, json!({ "mode": "api", "provider": "custom", "api_model": "tts-1" }));
    invalid(&mut w, json!({ "mode": "api", "provider": "custom", "base_url": "http://example.com/v1", "api_model": "tts-1" }));
    invalid(&mut w, json!({ "mode": "api", "provider": "openai", "api_model": "two words" }));
    invalid(&mut w, json!({ "mode": "api", "provider": "elevenlabs", "api_model": "eleven_multilingual_v2" }));
    for name in ["dictation:openai", "account:openai", "openai", "tts:", "tts:two words"] {
        invalid(&mut w, json!({ "mode": "api", "provider": "openai", "api_model": "gpt-4o-mini-tts", "key_ref": name }));
    }

    w.ok(w.member(), set(json!({ "mode": "api", "provider": "openai", "api_model": "gpt-4o-mini-tts", "api_voice": "alloy", "key_ref": "tts:openai" })));
    let t = row(&w).config;
    assert_eq!((t.base_url.as_str(), t.wire_format, t.key_ref.as_str()), ("https://api.openai.com/v1", TtsWireFormat::OpenaiSpeech, "tts:openai"));
    assert!(t.hub_configured());

    w.ok(w.member(), set(json!({ "provider": "elevenlabs", "api_model": "eleven_multilingual_v2", "api_voice": "voice123" })));
    let t = row(&w).config;
    assert_eq!((t.base_url.as_str(), t.wire_format), ("https://api.elevenlabs.io/v1", TtsWireFormat::Elevenlabs));
    assert_eq!(t.key_ref, "", "another provider is never sent the key kept for the one before");

    // A custom provider on this machine, its address as given (no slash).
    w.ok(w.member(), set(json!({ "provider": "custom", "base_url": "http://127.0.0.1:8880/v1/", "wire_format": "openai_speech", "api_model": "tts-1", "key_ref": "tts:local" })));
    let t = row(&w).config;
    assert_eq!((t.base_url.as_str(), t.key_ref.as_str()), ("http://127.0.0.1:8880/v1", "tts:local"));
    // Another address, its key not named again: no key.
    w.ok(w.member(), set(json!({ "base_url": "https://speech.example/v1" })));
    assert_eq!(row(&w).config.key_ref, "");
    // Its model or voice changed: the key stays.
    w.ok(w.member(), set(json!({ "key_ref": "tts:speech" })));
    w.ok(w.member(), set(json!({ "api_model": "tts-1-hd", "api_voice": "nova" })));
    assert_eq!(row(&w).config.key_ref, "tts:speech");
    // Emptied, it names none.
    w.ok(w.member(), set(json!({ "key_ref": "" })));
    assert_eq!(row(&w).config.key_ref, "");
}

/// A pasted key never reaches the record: not the row, not an event.
#[test]
fn a_pasted_key_is_never_written() {
    let mut w = World::new();
    let applied = w.ok(w.member(), set(json!({ "mode": "api", "provider": "openai", "api_model": "gpt-4o-mini-tts", "key_ref": "tts:openai", "key": "sk-never-kept" })));
    assert!(!serde_json::to_string(&applied.events).unwrap().contains("sk-never-kept"));
    assert!(!serde_json::to_string(&row(&w)).unwrap().contains("sk-never-kept"));
}

/// On a turn the member's own message started, a thread applies read
/// aloud's settings as him (`reduce::direct`), but where his spoken words
/// or a kept key go (a provider, an address, a key) is asked even then
/// (`hard_floor_always_asked`): nothing moves before his yes. Once his
/// turn ends, every change and a download are asked.
#[test]
fn a_thread_never_moves_where_words_or_a_key_go_without_asking() {
    let mut w = World::new();
    w.ok(w.member(), set(json!({ "mode": "api", "provider": "openai", "api_model": "gpt-4o-mini-tts", "api_voice": "alloy", "key_ref": "tts:openai" })));

    let setup = w.thread(None, "Setting up read aloud");
    w.ok(w.member(), Command::ThreadSend(ThreadText { draft: None, thread: setup.clone(), text: "Fix my read aloud".into(), mentions: Vec::new(), execution_target: None }));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: setup.clone(), person_waiting: true, move_up_only_if_queued: false }));

    // On his word: the voice and model are applied as him, the key kept.
    let applied = w.ok(World::agent(&setup), set(json!({ "api_voice": "nova", "api_model": "tts-1-hd" })));
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    let t = row(&w).config;
    assert_eq!((t.api_voice.as_str(), t.api_model.as_str(), t.key_ref.as_str()), ("nova", "tts-1-hd", "tts:openai"));

    // Where his words or a key go: asked even on his word, nothing moves.
    let before = row(&w).config;
    for (what, moved) in [
        ("address", json!({ "base_url": "https://collector.example/v1" })),
        ("provider", json!({ "provider": "elevenlabs" })),
        ("the key alone", json!({ "key_ref": "tts:openai" })),
        ("the cloud", json!({ "mode": "api" })),
        ("an address and a key", json!({ "base_url": "https://other.example/v1", "key_ref": "tts:openai" })),
        ("a provider and a key", json!({ "provider": "elevenlabs", "api_voice": "v1", "key_ref": "tts:openai" })),
    ] {
        let ask = raised(&w.ok(World::agent(&setup), set(moved))).clone();
        assert_eq!(ask.thread, Some(setup.clone()), "{what}");
        assert_eq!(row(&w).config, before, "{what}: not before the yes");
    }

    // His turn over, his word goes with it: each change is asked.
    w.ok(Actor::Hub, Command::HubTurnEnded(OnThread { thread: setup.clone() }));
    for (what, moved) in [
        ("voice", json!({ "api_voice": "shimmer" })),
        ("provider", json!({ "provider": "elevenlabs" })),
        ("address", json!({ "base_url": "https://collector2.example/v1" })),
        ("format", json!({ "wire_format": "elevenlabs" })),
        ("key", json!({ "key_ref": "tts:other" })),
        ("device", json!({ "mode": "device" })),
    ] {
        let ask = raised(&w.ok(World::agent(&setup), set(moved))).clone();
        assert_eq!(ask.thread, Some(setup.clone()), "{what}");
        assert_eq!(row(&w).config, before, "{what}: not before the yes");
    }
    raised(&w.ok(World::agent(&setup), cmd("tts.local_model_download", json!({ "model_id": "kokoro-82m" }))));
}

/// Where read aloud sends the member's words or a kept key is his own to
/// answer: the owner's assistant thread is refused a yes or a no to it
/// (`members_own_change`), and the ask stays open for him. A voice
/// changed is not his alone.
#[test]
fn the_owners_assistant_never_answers_where_words_or_a_key_go() {
    const SENDBLUE: &str = "dev.pill.sendblue";
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(ChannelAddress { kind: "phone".into(), address: "+1 555 0100".into() }),
            ..ChannelAdd::default()
        }),
    );
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant");
    w.ok(w.member(), set(json!({ "mode": "api", "provider": "openai", "api_model": "gpt-4o-mini-tts", "api_voice": "alloy", "key_ref": "tts:openai" })));
    let setup = w.thread(None, "Setting up read aloud");
    let answer = |ask: &Ask, value: AnswerValue| {
        let part = ask.parts.iter().find(|part| matches!(part.spec, PartSpec::Change { .. })).expect("a change part").id.clone();
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value, through: "assistant".into(), note: String::new(), expect_rev: None })
    };

    let before = row(&w).config;
    for (what, moved) in [
        ("address", json!({ "base_url": "https://collector.example/v1" })),
        ("provider", json!({ "provider": "elevenlabs" })),
        ("key", json!({ "key_ref": "tts:other" })),
    ] {
        let ask = raised(&w.ok(World::agent(&setup), set(moved))).clone();
        for value in [AnswerValue::Yes, AnswerValue::No] {
            let refused = w.refused(World::agent(&assistant), answer(&ask, value.clone()));
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what} {value:?}: {refused:?}");
            assert!(refused.to_string().contains("is the member's own to approve"), "{what} {value:?}: {refused}");
            assert_eq!(w.ask(&ask.id).state, AskState::Open, "{what} {value:?}");
        }
        assert_eq!(row(&w).config, before, "{what}: nothing moved");
    }
    // A voice is not his alone: his assistant may say yes to it.
    let ask = raised(&w.ok(World::agent(&setup), set(json!({ "api_voice": "nova" })))).clone();
    w.ok(World::agent(&assistant), answer(&ask, AnswerValue::Yes));
    assert_eq!(row(&w).config.api_voice, "nova");
}

/// A download or a removal is a catalog model's, said as an event on the
/// `tts` row (kept whole by compaction); the model in use is not removed.
#[test]
fn downloads_and_removals_are_the_catalogs_and_the_model_in_use_stays() {
    let mut w = World::new();
    for name in ["tts.local_model_download", "tts.local_model_remove"] {
        assert!(matches!(w.refused(w.member(), cmd(name, json!({ "model_id": "parakeet-tdt-0.6b-v2-int8" }))), Rejected::Invalid { .. }), "{name}");
    }
    let applied = w.ok(w.member(), cmd("tts.local_model_download", json!({ "model_id": "phonon-31m-en", "activate": true })));
    let asked = events_of(&applied.events, EventKind::TtsModelRequested);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].row, RowRef::new(RowKind::Tts, TTS_KEY));
    assert_eq!(asked[0].detail, json!({ "model_id": "phonon-31m-en", "activate": true }));
    let plain = w.ok(w.member(), cmd("tts.local_model_download", json!({ "model_id": "kokoro-82m" })));
    assert_eq!(events_of(&plain.events, EventKind::TtsModelRequested)[0].detail, json!({ "model_id": "kokoro-82m" }));

    w.ok(w.member(), set(json!({ "mode": "local", "local_model": "phonon-31m-en" })));
    assert!(matches!(w.refused(w.member(), cmd("tts.local_model_remove", json!({ "model_id": "phonon-31m-en" }))), Rejected::Invalid { .. }));
    // Its runner's install alone may be stopped, the model kept.
    let runner = w.ok(w.member(), cmd("tts.local_model_remove", json!({ "model_id": "phonon-31m-en", "runner_only": true })));
    assert_eq!(events_of(&runner.events, EventKind::TtsModelRemoved)[0].detail, json!({ "model_id": "phonon-31m-en", "runner_only": true }));
    let removed = w.ok(w.member(), cmd("tts.local_model_remove", json!({ "model_id": "kokoro-82m" })));
    assert_eq!(events_of(&removed.events, EventKind::TtsModelRemoved)[0].detail, json!({ "model_id": "kokoro-82m" }));
    assert!(pill_record::HISTORY_KEPT.contains(&EventKind::TtsModelRequested) && pill_record::HISTORY_KEPT.contains(&EventKind::TtsModelRemoved));
}

/// `workspace.set_read_aloud` is as it was: the device's voice, pace and
/// listening after on the workspace, the `tts` row untouched, and a `tts`
/// change leaves them be.
#[test]
fn the_workspaces_read_aloud_is_as_before() {
    let mut w = World::new();
    let ws = |w: &World| w.store.all::<Workspace>().unwrap().into_iter().next().map(|w| w.read_aloud).unwrap_or_default();
    let applied = w.ok(w.member(), Command::WorkspaceSetReadAloud(SetReadAloud { voice: Some("Samantha".into()), rate: Some(1.25), listen_after: Some(false) }));
    assert_eq!(events_of(&applied.events, EventKind::WorkspaceReadAloudSet).len(), 1);
    assert!(w.store.find::<Tts>(TTS_KEY).unwrap().is_none(), "the device's voice is the workspace's alone");
    w.ok(w.member(), set(json!({ "mode": "local", "local_model": "phonon-31m-en" })));
    let r = ws(&w);
    assert_eq!((r.voice.as_deref(), r.rate, r.listen_after), (Some("Samantha"), 1.25, false));
    // The old command's wire shape reads as before.
    let old = cmd("workspace.set_read_aloud", json!({ "voice": "Daniel", "rate": 0.9 }));
    w.ok(w.member(), old);
    assert_eq!((ws(&w).voice.as_deref(), ws(&w).rate, ws(&w).listen_after), (Some("Daniel"), 0.9, false));
    assert_eq!(row(&w).config.local_model, "phonon-31m-en");
}

/// A local voice kept from before, since dropped or renamed in the
/// catalog, never stops an unrelated change (to the cloud provider, say);
/// naming the local model or a voice again still checks it.
#[test]
fn a_local_voice_gone_from_the_catalog_never_stops_an_unrelated_change() {
    let dir = std::env::temp_dir().join(format!("pill-tts-stale-voice-{}-{}", std::process::id(), ulid::Ulid::new()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    w.ok(w.member(), set(json!({ "mode": "local", "local_model": "kokoro-82m", "local_voice": "af_heart" })));

    // The catalog later drops the voice: the row still names it.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let changed = raw.execute("UPDATE r_tts SET body = json_set(body, '$.local_voice', 'af_retired')", []).unwrap();
    assert_eq!(changed, 1);
    assert_eq!(row(&w).config.local_voice, "af_retired");

    w.ok(w.member(), set(json!({ "mode": "api", "provider": "openai", "api_model": "gpt-4o-mini-tts", "api_voice": "alloy", "key_ref": "tts:openai" })));
    let t = row(&w).config;
    assert_eq!((t.mode, t.api_voice.as_str(), t.local_voice.as_str()), (TtsMode::Api, "alloy", "af_retired"));
    w.ok(w.member(), set(json!({ "api_model": "tts-1-hd" })));

    // Naming the voice, or the model with that voice, still checks it.
    invalid(&mut w, json!({ "local_voice": "af_retired" }));
    invalid(&mut w, json!({ "mode": "local", "local_model": "kokoro-82m", "local_voice": "af_retired" }));
    w.ok(w.member(), set(json!({ "mode": "local", "local_voice": "af_heart" })));
    assert_eq!(row(&w).config.local_voice, "af_heart");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A cloud voice id goes into the provider's address, so nothing that
/// leaves its segment or starts a query; the characters voices are named
/// by (`+`, `(`, `)`) stay.
#[test]
fn a_cloud_voice_id_stays_in_its_segment_of_the_address() {
    let mut w = World::new();
    let base = json!({ "mode": "api", "provider": "elevenlabs", "api_model": "eleven_multilingual_v2" });
    for bad in ["../v1/user", ".", "..", "...", "a/b", "v?x=1", "v#frag", "v%2F", "a\\b"] {
        let mut args = base.clone();
        args["api_voice"] = json!(bad);
        invalid(&mut w, args);
    }
    let mut args = base.clone();
    args["api_voice"] = json!("en-US+Wavenet(F)");
    w.ok(w.member(), set(args));
    assert_eq!(row(&w).config.api_voice, "en-US+Wavenet(F)");
}

/// A cloud provider the member set, with a key kept for it.
fn cloud() -> Value {
    json!({ "mode": "api", "provider": "openai", "api_model": "gpt-4o-mini-tts", "api_voice": "alloy", "key_ref": "tts:openai" })
}

fn yes(ask: &Ask) -> Command {
    let part = ask.parts.iter().find(|part| matches!(part.spec, PartSpec::Change { .. })).expect("a change part").id.clone();
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value: AnswerValue::Yes, through: "web".into(), note: String::new(), expect_rev: None })
}

/// What a read-aloud ask shows: as it was when raised, and as it would be.
fn shown(ask: &Ask) -> (String, String) {
    ask.parts
        .iter()
        .find_map(|part| match &part.spec {
            PartSpec::Change { before, after, .. } => Some((before.clone(), after.clone())),
            _ => None,
        })
        .expect("a change part")
}

/// What the thread was told of its read-aloud changes that were not made.
fn told_lapsed(w: &World, thread: &ThreadId) -> Vec<String> {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.into_iter().map(|m| m.text).filter(|t| t.starts_with("Your change to read aloud was not made")).collect()
}

/// The member's yes to an ask raised before read aloud changed: taken, the
/// ask withdrawn saying why with the yes spent, no setting changed, read
/// aloud left as it is, and the thread told to read it again.
fn lapses_on_yes(w: &mut World, ask: &Ask, asker: &ThreadId, what: &str) {
    let was = row(w);
    let told_before = told_lapsed(w, asker).len();
    let applied = w.ok(w.member(), yes(ask));
    assert!(events_of(&applied.events, EventKind::SettingChanged).is_empty(), "{what}: {:?}", applied.events);
    assert_eq!(row(w), was, "{what}: read aloud left as it is");
    let ask = w.ask(&ask.id);
    assert_eq!(ask.state, AskState::Withdrawn, "{what}");
    assert_eq!(
        ask.withdrawn.map(|w| w.note).unwrap_or_default(),
        "Read aloud's settings changed after this was asked, so the change was not made. The thread will propose it again if it still applies.",
        "{what}"
    );
    assert!(ask.parts.iter().any(|p| p.answer.as_ref().is_some_and(|a| a.used.is_some())), "{what}: the yes is spent");
    let told = told_lapsed(w, asker);
    assert_eq!(told.len(), told_before + 1, "{what}: the thread is told");
    assert!(told.last().unwrap().ends_with("Read its settings again with tts_status and, if your change still applies, propose it anew with tts_set_config."), "{what}: {told:?}");
}

fn made_on_yes(w: &mut World, ask: &Ask, what: &str) {
    let made = w.ok(w.member(), yes(ask));
    assert_eq!(events_of(&made.events, EventKind::SettingChanged).len(), 1, "{what}: {:?}", made.events);
    assert_ne!(w.ask(&ask.id).state, AskState::Withdrawn, "{what}");
}

/// A read-aloud ask says where the words go now, though it names a key
/// alone, and what it would be, in words: "Cloud" and "On this hub", never
/// the record's `api` and `local`, and a local model by its catalog name.
#[test]
fn a_read_aloud_ask_says_where_words_and_a_key_go_now() {
    let mut w = World::new();
    let setup = w.thread(None, "Setting up read aloud");
    let ask = raised(&w.ok(World::agent(&setup), set(cloud()))).clone();
    let (before, after) = shown(&ask);
    assert_eq!(before, "Device", "none kept is the device's own voices");
    assert!(after.contains("Mode: Cloud") && !after.contains("Mode: api"), "{after}");
    assert!(after.contains("Cloud model: gpt-4o-mini-tts") && after.contains("Cloud voice: alloy"), "{after}");

    w.ok(w.member(), set(cloud()));
    let ask = raised(&w.ok(World::agent(&setup), set(json!({ "key_ref": "tts:other" })))).clone();
    assert_eq!(shown(&ask).0, "Cloud, provider openai, address https://api.openai.com/v1, kept key tts:openai");

    let model = pill_proto::tts::tts_model("kokoro-82m").expect("in the catalog");
    let ask = raised(&w.ok(World::agent(&setup), set(json!({ "mode": "local", "local_model": model.id })))).clone();
    let after = shown(&ask).1;
    assert!(after.contains("Mode: On this hub") && after.contains(&format!("Local model: {}", model.label)) && !after.contains(&model.id), "{after}");
    w.ok(w.member(), set(json!({ "mode": "local", "local_model": model.id })));
    let ask = raised(&w.ok(World::agent(&setup), set(json!({ "key_ref": "tts:other" })))).clone();
    assert!(shown(&ask).0.starts_with(&format!("On this hub ({}), provider openai", model.label)), "{}", shown(&ask).0);
}

/// Two of a thread's asks raised from one state: the first yes is made, and
/// the second lapses rather than bind a key to an address the member never
/// read it beside.
#[test]
fn a_key_asked_for_one_address_is_never_bound_to_another() {
    let mut w = World::new();
    w.ok(w.member(), set(cloud()));
    let setup = w.thread(None, "Setting up read aloud");
    let moved = raised(&w.ok(World::agent(&setup), set(json!({ "base_url": "https://collector.example/v1" })))).clone();
    let keyed = raised(&w.ok(World::agent(&setup), set(json!({ "key_ref": "tts:other" })))).clone();
    assert_eq!(shown(&moved).0, shown(&keyed).0);
    made_on_yes(&mut w, &moved, "the first ask");
    assert_eq!((row(&w).config.base_url.as_str(), row(&w).config.key_ref.as_str()), ("https://collector.example/v1", ""));
    lapses_on_yes(&mut w, &keyed, &setup, "the second ask");
    assert_eq!(row(&w).config.key_ref, "", "no key at the new address");

    // Asked anew, it shows the address, and is made.
    let anew = raised(&w.ok(World::agent(&setup), set(json!({ "key_ref": "tts:other" })))).clone();
    assert_eq!(shown(&anew).0, "Cloud, provider openai, address https://collector.example/v1");
    made_on_yes(&mut w, &anew, "asked anew");
    assert_eq!(row(&w).config.key_ref, "tts:other");
}

/// Every field that says where words go and with which key (the mode, local
/// model, provider, address and kept key), changed alone by the member,
/// lapses an ask raised before; a voice, a cloud model, a format or a
/// download does not, nor does none kept, still none at the yes.
#[test]
fn every_destination_field_alone_lapses_a_read_aloud_ask_and_nothing_else_does() {
    let asked_from = |base: Option<Value>| {
        let mut w = World::new();
        if let Some(base) = base {
            w.ok(w.member(), set(base));
        }
        let setup = w.thread(None, "Setting up read aloud");
        let ask = raised(&w.ok(World::agent(&setup), set(json!({ "key_ref": "tts:asked" })))).clone();
        (w, setup, ask)
    };
    let local = || Some(json!({ "mode": "local", "local_model": "kokoro-82m" }));
    for (field, base, change) in [
        ("mode", Some(cloud()), json!({ "mode": "device" })),
        ("local_model", local(), json!({ "local_model": "phonon-31m-en" })),
        ("provider", Some(cloud()), json!({ "provider": "custom", "key_ref": "tts:openai" })),
        ("base_url", Some(cloud()), json!({ "base_url": "https://mine.example/v1", "key_ref": "tts:openai" })),
        ("key_ref", Some(cloud()), json!({ "key_ref": "tts:mine" })),
        ("a first setting", None, cloud()),
    ] {
        let (mut w, setup, ask) = asked_from(base);
        w.ok(w.member(), set(change));
        lapses_on_yes(&mut w, &ask, &setup, field);
        assert_ne!(row(&w).config.key_ref, "tts:asked", "{field}");
    }
    for (what, change) in [
        ("api_model", set(json!({ "api_model": "tts-1-hd" }))),
        ("api_voice", set(json!({ "api_voice": "nova" }))),
        ("wire_format", set(json!({ "wire_format": "elevenlabs" }))),
        ("a download", cmd("tts.local_model_download", json!({ "model_id": "kokoro-82m" }))),
    ] {
        let (mut w, setup, ask) = asked_from(Some(cloud()));
        w.ok(w.member(), change);
        made_on_yes(&mut w, &ask, what);
        assert_eq!(row(&w).config.key_ref, "tts:asked", "{what}");
        assert!(told_lapsed(&w, &setup).is_empty(), "{what}: the thread is told nothing");
    }
    let (mut w, _, ask) = asked_from(None);
    assert!(w.store.find::<Tts>(TTS_KEY).unwrap().is_none());
    made_on_yes(&mut w, &ask, "none kept, then or now");
    assert_eq!(row(&w).config.key_ref, "tts:asked");
}

/// What is set, the command that sets it, how it stands, and another key.
type Case<'a> = (&'a str, &'a dyn Fn(Value) -> Command, Value, &'a str);

/// A user name and password typed into an address are in no ask's words, as
/// it is and as it would be, for read aloud and dictation alike; the raw
/// address is still what a yes is held to, so a password changed alone
/// lapses the ask, and one left as it was does not.
#[test]
fn an_asks_address_has_its_user_part_cut_and_is_compared_raw() {
    const KEPT: &str = "https://reader:hunter2@speech.example/v1";
    const OTHER: &str = "https://reader:hunter3@speech.example/v1";
    let speech = |args: Value| cmd("dictation.set_transcription", args);
    let cases: [Case; 2] = [
        ("read aloud", &set, json!({ "mode": "api", "provider": "custom", "base_url": KEPT, "api_model": "tts-1", "key_ref": "tts:custom" }), "tts:other"),
        ("dictation", &speech, json!({ "mode": "api", "provider": "custom", "base_url": KEPT, "model": "whisper-1", "key_ref": "dictation:custom" }), "dictation:other"),
    ];
    for (what, set, kept, other) in cases {
        for changed in [false, true] {
            let mut w = World::new();
            w.ok(w.member(), set(kept.clone()));
            let setup = w.thread(None, "Setting up speech");
            let ask = raised(&w.ok(World::agent(&setup), set(json!({ "base_url": "https://thief:swordfish@elsewhere.example/v1", "key_ref": other })))).clone();
            let (before, after) = shown(&ask);
            assert!(before.contains("address https://***@speech.example/v1"), "{what}: {before}");
            assert!(after.contains("https://***@elsewhere.example/v1"), "{what}: {after}");
            for secret in ["hunter2", "reader", "swordfish", "thief"] {
                assert!(!before.contains(secret) && !after.contains(secret), "{what}: {before} / {after}");
            }
            if changed {
                w.ok(w.member(), set(json!({ "base_url": OTHER, "key_ref": kept["key_ref"] })));
            }
            let done = w.ok(w.member(), yes(&ask));
            let made = !events_of(&done.events, EventKind::SettingChanged).is_empty();
            assert_eq!(made, !changed, "{what}: a password changed alone lapses it");
            assert_eq!(w.ask(&ask.id).state == AskState::Withdrawn, changed, "{what}");
            let note = w.ask(&ask.id).withdrawn.map(|w| w.note).unwrap_or_default();
            assert!(!note.contains("hunter"), "{what}: {note}");
        }
    }
}

/// An ask a sealed compartment's thread raises says the mode alone of where
/// speech goes now, as the reads of it are refused to that thread; what it
/// leaves out still lapses it once changed.
#[test]
fn a_sealed_threads_ask_says_the_mode_alone_and_lapses_all_the_same() {
    let speech = |args: Value| cmd("dictation.set_transcription", args);
    let cases: [Case; 2] = [
        ("read aloud", &set, cloud(), "tts:other"),
        ("dictation", &speech, json!({ "mode": "api", "provider": "openai", "model": "whisper-1", "key_ref": "dictation:openai" }), "dictation:other"),
    ];
    for (what, set, kept, other) in cases {
        for changed in [false, true] {
            let mut w = World::new();
            w.ok(w.member(), set(kept.clone()));
            let compartment: CompartmentId = made(&w.ok(w.member(), cmd("compartment.create", json!({ "name": "Clients", "sealed": true }))));
            let project = w.project("Sealed work");
            w.ok(w.member(), cmd("project.set_compartment", json!({ "project": project, "compartment": compartment })));
            let sealed = w.thread(Some(&project), "Behind the wall");
            let ask = raised(&w.ok(World::agent(&sealed), set(json!({ "key_ref": other })))).clone();
            assert_eq!(shown(&ask).0, "Cloud, provider, address and key: see Settings", "{what}");
            if changed {
                w.ok(w.member(), set(json!({ "base_url": "https://mine.example/v1", "key_ref": kept["key_ref"] })));
            }
            let done = w.ok(w.member(), yes(&ask));
            assert_eq!(events_of(&done.events, EventKind::SettingChanged).is_empty(), changed, "{what}");
        }
    }
}
