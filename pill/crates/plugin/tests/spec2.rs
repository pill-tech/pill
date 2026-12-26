//! Plugin protocol spec 2 at the host: what comes in is checked against
//! what the plugin declared (conversations, events, files by reference
//! only), repeats are passed on once, typing, status and membership reach
//! the book, `fetch_media` writes only into the host's file and never past
//! the cap, sends carry idempotency keys and only the spec-2 fields the
//! conversation allows, and a spec-1 plugin still works as before.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_plugin::host::{admit, allowed_file, prepared, HookRefused, Host, Options, Reply};
use pill_plugin::manifest::{Address, ConversationKind, Package, PartKind};
use pill_plugin::protocol::{ConversationIn, ConversationRef, InboundEvent, Part, Received, Send, Target, Transport};
use pill_plugin::style::{Preset, Style};
use serde_json::{json, Value};

fn spec2() -> pill_plugin::manifest::Manifest {
    Package::open(&fixture("spec2")).unwrap().manifest
}

fn texter() -> pill_plugin::manifest::Manifest {
    Package::open(&fixture("texter")).unwrap().manifest
}

fn phone(n: &str) -> Target {
    Target { kind: Address::Phone, address: n.into() }
}

fn group(key: &str) -> ConversationIn {
    ConversationIn { kind: ConversationKind::Group, key: Some(key.into()), name: Some("Team".into()), participants: vec![phone("+15550000001"), Target { kind: Address::Email, address: "x@y.z".into() }] }
}

fn file(kind: PartKind, media_ref: &str) -> Part {
    Part { media_ref: Some(media_ref.into()), url: Some("https://cdn.invalid/a.png".into()), mime: Some("image/png".into()), ..Part::of(kind) }
}

#[test]
fn a_group_message_passes_with_its_key_and_its_known_participants() {
    let received = Received { conversation: Some(group("group:g-1")), ..Received::of(phone("+15550000001"), vec![Part::text("hi all")], 5) };
    let admitted = admit(&spec2(), 2, received).expect("a group message is never dropped");
    let conversation = admitted.conversation.unwrap();
    assert_eq!(conversation.key.as_deref(), Some("group:g-1"));
    assert_eq!(conversation.participants, vec![phone("+15550000001")], "an address kind it does not use is left out");
}

#[test]
fn a_group_with_no_key_or_on_a_direct_only_plugin_is_not_passed_on() {
    let keyless = ConversationIn { key: None, ..group("x") };
    assert!(admit(&spec2(), 2, Received { conversation: Some(keyless), ..Received::of(phone("+15550000001"), vec![Part::text("hi")], 5) }).is_none());
    let mut direct_only = spec2();
    direct_only.capabilities.conversations = vec![ConversationKind::Direct];
    direct_only.capabilities.features.group.clear();
    assert!(admit(&direct_only, 2, Received { conversation: Some(group("group:g-1")), ..Received::of(phone("+15550000001"), vec![Part::text("hi")], 5) }).is_none());
}

#[test]
fn a_spec2_file_goes_by_reference_and_never_by_an_address() {
    let received = Received::of(phone("+15550000001"), vec![file(PartKind::Image, "ref-1"), Part { url: Some("https://evil.invalid/x".into()), ..Part::of(PartKind::File) }], 5);
    let admitted = admit(&spec2(), 2, received).unwrap();
    assert_eq!(admitted.parts.len(), 1, "a file with only an address is dropped");
    assert_eq!(admitted.parts[0].media_ref.as_deref(), Some("ref-1"));
    assert_eq!(admitted.parts[0].url, None, "the address is never passed on");
}

#[test]
fn a_reaction_passes_without_parts_and_a_message_needs_some() {
    let reaction = Received { event: InboundEvent::Reaction, ..Received::of(phone("+15550000001"), vec![], 5) };
    assert_eq!(admit(&spec2(), 2, reaction).unwrap().event, InboundEvent::Reaction);
    assert!(admit(&spec2(), 2, Received::of(phone("+15550000001"), vec![], 5)).is_none());
    // A kind it does not receive is dropped, then a message with nothing.
    assert!(admit(&spec2(), 2, Received::of(phone("+15550000001"), vec![Part::of(PartKind::Location)], 5)).is_none());
}

#[test]
fn a_spec1_plugin_knows_no_conversations_events_or_transports() {
    let mut texter = texter();
    texter.capabilities.receive = vec![PartKind::Text];
    let received = Received {
        conversation: Some(group("g-1")),
        event: InboundEvent::Edit,
        transport: Some(Transport::Basic),
        reply_to: Some("x".into()),
        ..Received::of(Target { kind: Address::Username, address: "@someone".into() }, vec![Part::text("hi")], 5)
    };
    let admitted = admit(&texter, 1, received).unwrap();
    assert_eq!((admitted.conversation, admitted.event, admitted.transport, admitted.reply_to), (None, InboundEvent::Message, None, None));
}

/// A handle the plugin vouches for passes on as one short word; spec 1
/// knows none.
#[test]
fn a_vouched_handle_passes_on_as_one_short_word() {
    let with = |handle: &str| Received { from_handle: Some(handle.into()), ..Received::of(phone("+15550000001"), vec![Part::text("hi")], 5) };
    assert_eq!(admit(&spec2(), 2, with(" @maya_k ")).unwrap().from_handle.as_deref(), Some("@maya_k"));
    let long = format!("@{}", "m".repeat(64));
    for bad in ["", "   ", "@maya k", "@maya\u{7}k", long.as_str()] {
        assert_eq!(admit(&spec2(), 2, with(bad)).unwrap().from_handle, None, "{bad:?}");
    }
    let mut texter = texter();
    texter.capabilities.receive = vec![PartKind::Text];
    let spec1 = Received { from_handle: Some("@maya_k".into()), ..Received::of(Target { kind: Address::Username, address: "@maya_k".into() }, vec![Part::text("hi")], 5) };
    assert_eq!(admit(&texter, 1, spec1).unwrap().from_handle, None);
}

#[test]
fn a_send_is_shaped_for_the_version_and_the_conversation() {
    let to = phone("+15550000002");
    let send = Send { reply_to: Some("in-1".into()), idempotency_key: Some("k".into()), conversation: Some(ConversationRef { kind: ConversationKind::Direct, key: to.address.clone() }), ..Send::to(to.clone(), vec![Part::text("hi")]) };
    let shaped = prepared(&spec2(), 2, None, send.clone()).unwrap();
    assert_eq!((shaped.reply_to.as_deref(), shaped.idempotency_key.as_deref()), (Some("in-1"), Some("k")));
    // Spec 1 gets none of it.
    let mut as_one = spec2();
    as_one.capabilities.limits.text_length = Some(50);
    let shaped = prepared(&as_one, 1, None, send.clone()).unwrap();
    assert_eq!((shaped.reply_to, shaped.idempotency_key, shaped.conversation), (None, None, None));
    // Threading where the conversation has none is dropped, not refused.
    let mut no_threads = spec2();
    no_threads.capabilities.features.direct.retain(|feature| *feature != pill_plugin::manifest::Feature::ReplyTo);
    assert_eq!(prepared(&no_threads, 2, None, send).unwrap().reply_to, None);
    // Typing works 1:1 only on this plugin.
    let typing_in_group = Send {
        conversation: Some(ConversationRef { kind: ConversationKind::Group, key: "group:g-1".into() }),
        ..Send::to(Target { kind: Address::GroupId, address: "group:g-1".into() }, vec![Part::of(PartKind::Typing)])
    };
    let refused = prepared(&spec2(), 2, None, typing_in_group).unwrap_err();
    assert!(refused.message.contains("typing in group"), "{refused}");
}

#[test]
fn a_file_is_checked_against_size_type_and_transport() {
    let dir = scratch("spec2-files");
    let small = dir.join("small.png");
    std::fs::write(&small, [0u8; 100]).unwrap();
    let big = dir.join("big.png");
    std::fs::write(&big, [0u8; 2000]).unwrap();
    let part = |path: &std::path::Path, mime: &str, kind: PartKind| Part { path: Some(path.display().to_string()), mime: Some(mime.into()), name: Some("f".into()), ..Part::of(kind) };
    let manifest = spec2();
    assert!(allowed_file(&manifest, None, &part(&small, "image/png", PartKind::Image)).is_ok());
    assert!(allowed_file(&manifest, None, &part(&big, "image/png", PartKind::Image)).unwrap_err().message.contains("over"));
    assert!(allowed_file(&manifest, None, &part(&small, "model/gltf-binary", PartKind::File)).unwrap_err().message.contains("does not carry"));
    let pdf = allowed_file(&manifest, Some(Transport::Basic), &part(&small, "application/pdf", PartKind::File)).unwrap_err();
    assert!(pdf.message.contains("SMS"), "{pdf}");
    assert!(allowed_file(&manifest, Some(Transport::Basic), &part(&small, "image/png", PartKind::Image)).is_ok());
    #[cfg(unix)]
    {
        let link = dir.join("link.png");
        std::os::unix::fs::symlink(&small, &link).unwrap();
        assert!(allowed_file(&manifest, None, &part(&link, "image/png", PartKind::Image)).unwrap_err().message.contains("not a plain file"));
    }
}

fn quick() -> Options {
    Options { built_in_programs: vec![programs()], pace_per_char: Duration::ZERO, pace_least: Duration::from_millis(1), pace_most: Duration::from_millis(1), check_every: None, ..Options::default() }
}

async fn started(name: &str, settings: Value) -> (Arc<StandInBook>, Arc<Host>, std::path::PathBuf) {
    let data = scratch(name);
    let book = Arc::new(StandInBook::default());
    book.secret_is("proof", "the-proof");
    let mut channel = spec("line", &fixture("spec2"), &data);
    channel.secrets = vec![("webhook".into(), "proof".into())];
    channel.settings = settings;
    let folder = channel.data_dir.clone();
    let host = Host::new(book.clone(), quick());
    host.start(channel).await.unwrap();
    (book, host, folder)
}

async fn emit(host: &Host, notes: Value) {
    let body = json!({ "emit": notes }).to_string();
    host.webhook("line", vec![("x-proof".into(), "the-proof".into())], body.as_bytes()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_comes_in_reaches_the_book_once_with_its_conversation() {
    let (book, host, folder) = started("spec2-in", json!({})).await;
    let message = json!({ "method": "received", "params": {
        "from": { "kind": "phone", "address": "+15550000001" }, "at": 10, "id": "h-1",
        "conversation": { "kind": "group", "key": "group:g-1", "name": "Team", "participants": [{ "kind": "phone", "address": "+15550000001" }] },
        "parts": [{ "kind": "text", "text": "hi" }, { "kind": "image", "media_ref": "png", "mime": "image/heic", "name": "IMG.HEIC" }],
        "transport": "rich" } });
    // The same message twice (a retried webhook): passed on once.
    emit(&host, json!([message.clone(), message])).await;
    emit(&host, json!([
        { "method": "typing", "params": { "from": { "kind": "phone", "address": "+15550000001" }, "on": true, "at": 11 } },
        { "method": "status", "params": { "id": "out-1", "state": "delivered" } },
        { "method": "membership", "params": { "conversation": { "kind": "group", "key": "group:g-1" }, "participants": [{ "kind": "phone", "address": "+15550000003" }] } },
        { "method": "received", "params": { "from": { "kind": "phone", "address": "+15550000001" }, "at": 12, "id": "h-2", "event": "reaction", "parts": [{ "kind": "reaction", "emoji": "👍", "to": "out-1" }] } }
    ]))
    .await;
    until("the reaction", || (book.received().len() >= 2).then_some(())).await;
    until("membership", || (!book.membership.lock().unwrap().is_empty()).then_some(())).await;
    let received = book.received();
    assert_eq!(received.len(), 2, "{received:?}");
    let first = &received[0].1;
    assert_eq!(first.conversation.as_ref().unwrap().key.as_deref(), Some("group:g-1"));
    assert_eq!(first.parts[1].media_ref.as_deref(), Some("png"));
    assert_eq!(received[1].1.event, InboundEvent::Reaction);
    assert_eq!(book.typing.lock().unwrap()[0].1.at, 11);
    assert_eq!(book.status.lock().unwrap()[0].1.id, "out-1");
    assert_eq!(book.membership.lock().unwrap()[0].1.participants[0].address, "+15550000003");
    // The webhook's proof was the host's to check: never passed on.
    let hooks = std::fs::read_to_string(folder.join("hooks.jsonl")).unwrap();
    assert!(!hooks.is_empty() && !hooks.contains("the-proof") && !hooks.to_ascii_lowercase().contains("x-proof"), "{hooks}");
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fetch_media_writes_only_into_the_hosts_file_and_never_past_the_cap() {
    let (_book, host, folder) = started("spec2-fetch", json!({})).await;
    let dest = folder.join("tmp").join("media-1");
    std::fs::write(&dest, b"").unwrap();
    let fetched = host.fetch_media("line", "png", &dest, 10_000).await.unwrap();
    assert_eq!(fetched.mime.as_deref(), Some("image/png"));
    assert_eq!(fetched.size, std::fs::metadata(&dest).unwrap().len(), "the size is what is on disk");
    // Past the cap (the plugin's own 1000 bytes, under the hub's 10 000):
    // refused, and the file is gone.
    let over = folder.join("tmp").join("media-2");
    std::fs::write(&over, b"").unwrap();
    let refused = host.fetch_media("line", "bytes:1500", &over, 10_000).await.unwrap_err();
    assert!(refused.message.contains("larger than 1000"), "{refused}");
    assert!(!over.exists());
    assert!(host.fetch_media("line", " ", &dest, 10).await.is_err(), "a reference that is empty is not asked for");
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spec1_plugin_is_never_asked_to_fetch() {
    let data = scratch("spec2-old");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), quick());
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    assert_eq!(host.version("texter"), Some(1));
    let refused = host.fetch_media("texter", "https://files.invalid/a.png", &data.join("x"), 100).await.unwrap_err();
    assert!(refused.message.contains("protocol 1"), "{refused}");
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_carries_a_key_per_message_and_files_after_the_words() {
    let (_book, host, folder) = started("spec2-reply", json!({})).await;
    let photo = folder.join("photo.png");
    std::fs::write(&photo, [7u8; 64]).unwrap();
    let messages = vec!["one".to_owned(), "two".to_owned()];
    let style = Style::preset(Preset::Texting);
    let to = phone("+15550000002");
    let reply = Reply {
        conversation: Some(ConversationRef { kind: ConversationKind::Direct, key: to.address.clone() }),
        files: vec![Part { path: Some(photo.display().to_string()), mime: Some("image/png".into()), name: Some("photo.png".into()), ..Part::of(PartKind::Image) }],
        reply_to: Some("in-9".into()),
        key: Some("send-1".into()),
        ..Reply::new(to, &messages, &style)
    };
    let ids = host.reply_full("line", reply).await.unwrap();
    assert_eq!(ids, vec!["out-send-1:0", "out-send-1:1", "out-send-1:f0"]);
    let sent: Vec<Value> = std::fs::read_to_string(folder.join("sent.jsonl")).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let words: Vec<&Value> = sent.iter().filter(|send| send["parts"][0]["kind"] != "typing").collect();
    assert_eq!(words.len(), 3);
    assert_eq!(words[0]["reply_to"], "in-9", "the first answers the message");
    assert!(words[1].get("reply_to").is_none(), "the rest are not threaded");
    // The plugin is handed a copy, under the file's own name, gone after.
    let handed = Path::new(words[2]["parts"][0]["path"].as_str().unwrap());
    assert!(handed != photo && handed.file_name() == photo.file_name() && !handed.exists(), "{}", handed.display());
    assert!(sent.iter().any(|send| send["parts"][0]["kind"] == "typing"), "typing between messages 1:1");
    // A file over the line's size is refused before anything goes.
    let big = folder.join("big.png");
    std::fs::write(&big, [0u8; 5000]).unwrap();
    let before = std::fs::read_to_string(folder.join("sent.jsonl")).unwrap().lines().count();
    let refused = host
        .reply_full("line", Reply { files: vec![Part { path: Some(big.display().to_string()), mime: Some("image/png".into()), ..Part::of(PartKind::Image) }], ..Reply::new(phone("+15550000002"), &messages, &style) })
        .await
        .unwrap_err();
    assert!(refused.error.message.contains("over"), "{}", refused.error);
    assert_eq!(std::fs::read_to_string(folder.join("sent.jsonl")).unwrap().lines().count(), before, "nothing went");
    // Over SMS: no typing between messages.
    let before = std::fs::read_to_string(folder.join("sent.jsonl")).unwrap().lines().count();
    host.reply_full("line", Reply { transport: Some(Transport::Basic), ..Reply::new(phone("+15550000002"), &messages, &style) }).await.unwrap();
    let after: Vec<Value> = std::fs::read_to_string(folder.join("sent.jsonl")).unwrap().lines().skip(before).map(|line| serde_json::from_str(line).unwrap()).collect();
    assert!(after.iter().all(|send| send["parts"][0]["kind"] != "typing"), "{after:?}");
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_stops_at_a_message_that_may_not_have_arrived() {
    let (_book, host, folder) = started("spec2-uncertain", json!({})).await;
    let style = Style::preset(Preset::Texting);
    let words_sent = || -> Vec<String> {
        std::fs::read_to_string(folder.join("sent.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|send| send["parts"][0]["kind"] != "typing")
            .filter_map(|send| send["idempotency_key"].as_str().map(str::to_owned))
            .collect()
    };
    // The second message is uncertain: the first counts as sent, the
    // second and third as not, and the third is never sent at all.
    let messages = vec!["one".to_owned(), "unsure".to_owned(), "three".to_owned()];
    let failed = host.reply_full("line", Reply { key: Some("send-u".into()), ..Reply::new(phone("+15550000002"), &messages, &style) }).await.unwrap_err();
    assert!(failed.uncertain, "{:?}", failed.error);
    assert_eq!(failed.error.code, pill_plugin::protocol::code::UNCERTAIN);
    assert_eq!(failed.sent, vec!["out-send-u:0"], "only what the provider surely took");
    assert_eq!(failed.unsent, vec!["unsure".to_owned(), "three".to_owned()]);
    assert_eq!(words_sent(), vec!["send-u:0", "send-u:1"], "nothing after the uncertain one");
    // Sent again whole with the same key: each message keeps its own key.
    let again = host.reply_full("line", Reply { key: Some("send-u".into()), ..Reply::new(phone("+15550000002"), &messages, &style) }).await.unwrap_err();
    assert_eq!(again.sent, vec!["out-send-u:0"]);
    assert_eq!(words_sent(), vec!["send-u:0", "send-u:1", "send-u:0", "send-u:1"]);
    // A refusal is not uncertain.
    let refused = host.reply_full("line", Reply::new(phone("+15550000002"), &Vec::<String>::new(), &style)).await.unwrap_err();
    assert!(!refused.uncertain);
    host.stop_all().await;
}

/// A required webhook secret that is not set: every webhook is refused,
/// none reaches the plugin, and none is a poke to backfill.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_required_webhook_secret_not_set_refuses_every_webhook_and_pokes_nothing() {
    let data = scratch("spec2-no-proof");
    let book = Arc::new(StandInBook::default());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let missed = json!([{ "from": { "kind": "phone", "address": "+15550000001" }, "at": now, "id": "b-1", "parts": [{ "kind": "text", "text": "missed" }] }]);
    let mut channel = spec("line", &fixture("spec2"), &data);
    channel.settings = json!({ "backfill": missed });
    let folder = channel.data_dir.clone();
    let host = Host::new(book.clone(), quick());
    host.start(channel).await.unwrap();
    let body = json!({ "emit": [] }).to_string();
    assert_eq!(host.webhook("line", vec![], body.as_bytes()).await, Err(HookRefused::Unverified));
    assert_eq!(host.webhook("line", vec![("x-proof".into(), String::new())], body.as_bytes()).await, Err(HookRefused::Unverified));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!folder.join("hooks.jsonl").exists(), "a webhook reached the plugin");
    assert!(book.received().is_empty(), "a refused webhook started a backfill");
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn backfill_passes_what_was_missed_in_order_and_once() {
    let missed = json!([
        { "from": { "kind": "phone", "address": "+15550000001" }, "at": 300, "id": "b-2", "parts": [{ "kind": "text", "text": "second" }] },
        { "from": { "kind": "phone", "address": "+15550000001" }, "at": 200, "id": "b-1", "parts": [{ "kind": "text", "text": "first" }] },
        { "from": { "kind": "phone", "address": "+15550000001" }, "at": 50, "id": "b-0", "parts": [{ "kind": "text", "text": "too old" }] }
    ]);
    let (book, host, _) = started("spec2-backfill", json!({ "backfill": missed })).await;
    assert_eq!(host.backfill("line", 100).await.unwrap(), 2);
    assert_eq!(host.backfill("line", 100).await.unwrap(), 2, "asked again, it answers again");
    let texts: Vec<String> = book.received().iter().map(|(_, one)| one.parts[0].text.clone().unwrap()).collect();
    assert_eq!(texts, vec!["first", "second"], "in order, each once");
    host.stop_all().await;
}

/// Spec 2's `set_profile_photo`, where the manifest says `profile_photo`:
/// the staged file is read by the plugin; a skip is no error and its reason
/// one line; a failure is an error that never asks the plugin how it is
/// sooner; a spec-1 plugin is never asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_photo_is_set_skipped_or_cleared_and_never_touches_health() {
    use pill_plugin::protocol::{ProfilePhotoResult, SetProfilePhoto};
    let (book, host, folder) = started("spec2-photo", json!({})).await;
    assert!(host.sets_profile_photo("line"));
    let staged = folder.join("tmp").join("profile-abc.jpg");
    std::fs::write(&staged, [0xff, 0xd8, 0xff, 0x01]).unwrap();
    let photo = |name: &str| SetProfilePhoto {
        path: Some(staged.to_string_lossy().into_owned()),
        media_type: Some("image/jpeg".into()),
        sha256: Some(format!("sha256:{}", "ab".repeat(32))),
        assistant_name: Some(name.into()),
    };
    let checks_before = book.next_checks().len();
    let applied = host.set_profile_photo("line", photo("Jarvis")).await.unwrap();
    assert_eq!(applied, ProfilePhotoResult::applied(), "a reason beside an applied one is dropped");
    let skipped = host.set_profile_photo("line", photo("Skip")).await.unwrap();
    assert_eq!(skipped, ProfilePhotoResult::skipped("a shared line can't"), "one line, no control characters");
    let failed = host.set_profile_photo("line", photo("Fail")).await.unwrap_err();
    assert!(failed.message.contains("the provider is down"), "{failed:?}");
    let cleared = host.set_profile_photo("line", SetProfilePhoto { assistant_name: Some("Jarvis".into()), ..SetProfilePhoto::default() }).await.unwrap();
    assert!(cleared.applied);
    let calls: Vec<Value> = std::fs::read_to_string(folder.join("photos.jsonl")).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(calls.len(), 4);
    assert_eq!((calls[0]["bytes"].as_str(), calls[0]["media_type"].as_str()), (Some("ffd8ff01"), Some("image/jpeg")));
    assert!(calls[3].get("path").is_none() && calls[3]["bytes"].is_null(), "a clear names no file: {}", calls[3]);
    assert_eq!(book.next_checks().len(), checks_before, "the channel was never asked how it is because of a photo");
    host.stop_all().await;

    // A spec-1 plugin is never asked.
    let data = scratch("spec2-photo-old");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), quick());
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    assert!(!host.sets_profile_photo("texter"));
    let refused = host.set_profile_photo("texter", SetProfilePhoto::default()).await.unwrap_err();
    assert!(refused.message.contains("sets no profile photo"), "{refused}");
    assert!(!host.sets_profile_photo("nowhere"));
    host.stop_all().await;
}
