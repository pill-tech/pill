//! The plugin host with a stand-in record: webhooks through the one public
//! address, verified before a plugin sees them; what a plugin may not send
//! refused before it is asked; a plugin that dies started again; and a
//! reply shaped by the channel's style.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_plugin::host::{Host, Options};
use pill_plugin::manifest::{Address, PartKind};
use pill_plugin::protocol::{HealthState, Part, Send, Target};
use pill_plugin::style::{effective, presets_for, Preset, Style};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn quick() -> Options {
    Options {
        built_in_programs: vec![programs()],
        pace_per_char: Duration::ZERO,
        pace_least: Duration::from_millis(5),
        pace_most: Duration::from_millis(5),
        ..Options::default()
    }
}

/// A raw HTTP POST and its whole answer.
async fn post_raw(addr: std::net::SocketAddr, path: &str, headers: &[(&str, &str)], body: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let mut request = format!("POST {path} HTTP/1.1\r\nhost: hub\r\ncontent-length: {}\r\nconnection: close\r\n", body.len());
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}

/// A raw HTTP POST and its status and body.
async fn post(addr: std::net::SocketAddr, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
    let answer = post_raw(addr, path, headers, body).await;
    let status = answer.split_whitespace().nth(1).and_then(|code| code.parse().ok()).unwrap_or(0);
    let body = answer.split_once("\r\n\r\n").map(|(_, body)| body.to_owned()).unwrap_or_default();
    (status, body)
}

/// The webhook address is served before the channels have started. A
/// webhook that comes meanwhile is asked for again (503, `Retry-After`):
/// a 404, which many providers take as final, is only for a channel there
/// is not, or one that takes no webhooks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_webhook_for_a_channel_not_running_yet_is_asked_for_again() {
    let data = scratch("hooks-not-yet");
    let book = Arc::new(StandInBook::default());
    book.secret_is("line webhook", "the-webhook-secret");
    let mut line = spec("line", &fixture("webhook-channel"), &data);
    line.secrets = vec![("webhook".into(), "line webhook".into())];
    *book.channels.lock().unwrap() = vec![line, spec("imessage", &pill_dir().join("plugins/sendblue"), &data)];
    let host = Host::new(book.clone(), quick());
    let (listener, addr) = pill_plugin::hooks::listen("127.0.0.1:0").await.unwrap();
    let serving = tokio::spawn(pill_plugin::hooks::serve(listener, host.clone()));

    let body = json!({ "type": "message", "from": "@me", "text": "Hello", "id": "m1" }).to_string();
    let proof = format!("sha256={}", pill_plugin::hex(&pill_plugin::hooks::hmac_sha256(b"the-webhook-secret", body.as_bytes())));
    let signed = [("x-example-signature", proof.as_str())];

    let early = post_raw(addr, "/hooks/line", &signed, &body).await;
    assert!(early.starts_with("HTTP/1.1 503 ") && early.to_ascii_lowercase().contains("\r\nretry-after: 5\r\n"), "{early}");
    assert_eq!(post(addr, "/hooks/nobody", &signed, &body).await.0, 404, "no such channel");
    assert_eq!(post(addr, "/hooks/imessage", &signed, &body).await.0, 404, "it takes no webhooks, running or not");

    // Started, the same webhook is taken.
    let line = book.channels.lock().unwrap()[0].clone();
    host.start(line).await.unwrap();
    assert_eq!(post(addr, "/hooks/line", &signed, &body).await.0, 200);
    for _ in 0..100 {
        if !book.received().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(book.received().len(), 1, "taken once, the one refused before never: {:?}", book.received());

    // Stopped but still in the record: again later. Out of it: gone.
    host.stop("line").await;
    assert_eq!(post(addr, "/hooks/line", &signed, &body).await.0, 503);
    book.channels.lock().unwrap().clear();
    assert_eq!(post(addr, "/hooks/line", &signed, &body).await.0, 404);
    serving.abort();
}

/// Anyone may reach the webhook address: a caller who sends a head or a
/// body slowly, or nothing at all, is let go once their time is up, and
/// holds a place meanwhile, so the next is answered then and never before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_webhook_caller_is_let_go_and_the_next_one_answered() {
    let host = Host::new(Arc::new(StandInBook::default()), quick());
    let (listener, addr) = pill_plugin::hooks::listen("127.0.0.1:0").await.unwrap();
    let wait = Duration::from_millis(400);
    let limits = pill_plugin::hooks::Limits { connections: 1, head: wait, body: wait, answer: Duration::from_secs(5) };
    let serving = tokio::spawn(pill_plugin::hooks::serve_within(listener, host, limits));

    for (sent, answered) in [("", ""), ("POST /hooks/line HTTP/1.1\r\nhost: h", ""), ("POST /hooks/line HTTP/1.1\r\nhost: hub\r\ncontent-length: 9\r\n\r\n{", "HTTP/1.1 408 ")] {
        let mut slow = tokio::net::TcpStream::connect(addr).await.unwrap();
        slow.write_all(sent.as_bytes()).await.unwrap();
        // Taken first: the only place is theirs.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let began = std::time::Instant::now();
        let next = tokio::time::timeout(Duration::from_secs(5), post(addr, "/hooks/nobody", &[], "{}")).await.expect("the next is answered");
        assert_eq!(next.0, 404, "{sent:?}");
        assert!(began.elapsed() >= Duration::from_millis(200), "not while the place was taken: {sent:?}, {:?}", began.elapsed());
        let mut said = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), slow.read_to_end(&mut said)).await.expect("the slow one was closed").unwrap();
        assert!(String::from_utf8_lossy(&said).starts_with(answered), "{sent:?}: {}", String::from_utf8_lossy(&said));
    }
    serving.abort();
}

/// Sendblue takes no webhooks: it keeps its own outbound stream open, so
/// the hub's webhook address answers nothing for its channel, with a proof
/// or without, and nothing posted there reaches the plugin.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_webhook_never_reaches_the_sendblue_channel_which_takes_none() {
    let data = scratch("hooks");
    let sendblue = StandInSendblue::start();
    let book = Arc::new(StandInBook::default());
    book.secret_is("sendblue key id", KEY_ID);
    book.secret_is("sendblue secret", SECRET);
    book.secret_is("sendblue webhook", "the-webhook-secret");
    let (listener, addr) = pill_plugin::hooks::listen("127.0.0.1:0").await.unwrap();
    *book.hook_base.lock().unwrap() = Some(format!("http://{addr}"));
    let mut channel = spec("imessage", &pill_dir().join("plugins/sendblue"), &data);
    channel.approved = allow(channel.approved, "127.0.0.1");
    channel.settings = json!({ "base_url": sendblue.url() });
    // A secret named `webhook`, left from before: passed on, never used.
    channel.secrets = vec![("api_key_id".into(), "sendblue key id".into()), ("api_secret".into(), "sendblue secret".into()), ("webhook".into(), "sendblue webhook".into())];
    book.channels.lock().unwrap().push(channel);
    let host = Host::new(book.clone(), quick());
    let started = host.start_all().await;
    assert!(matches!(&started[0].1, Ok(health) if health.state == HealthState::Ok), "{started:?}");
    let serving = tokio::spawn(pill_plugin::hooks::serve(listener, host.clone()));

    let message = json!({ "content": "Book the venue", "is_outbound": false, "number": "+15550000001", "message_handle": "in-1", "message_type": "message" }).to_string();
    assert_eq!(post(addr, "/hooks/imessage", &[("sb-signing-secret", "the-webhook-secret")], &message).await.0, 404);
    assert_eq!(post(addr, "/hooks/imessage", &[], &message).await.0, 404);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(book.received().is_empty());
    assert_eq!(sendblue.listed(), 0, "nor is a webhook a poke to backfill");
    serving.abort();
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_plugin_did_not_declare_or_its_audience_does_not_reach_is_refused_before_it_is_asked() {
    let data = scratch("refusals");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), quick());
    let mut speaker = spec("speaker", &fixture("speaker"), &data);
    speaker.own_address = own(Address::Device, "living-room");
    host.start(speaker).await.unwrap();
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    let speak = |to: &str| Send { to: Target { kind: Address::Device, address: to.into() }, parts: vec![Part { text: Some("Dinner is ready.".into()), ..Part::of(PartKind::Speech) }], voice: Some("bright".into()), conversation: None, reply_to: None, idempotency_key: None, buttons: Vec::new() };

    // A speaker reaches the member's own room only, and only speaks.
    host.send("speaker", speak("living-room")).await.unwrap();
    let elsewhere = host.send("speaker", speak("kitchen")).await.unwrap_err();
    assert!(elsewhere.message.contains("only the member's own line"), "{elsewhere}");
    let text = Send { to: Target { kind: Address::Device, address: "living-room".into() }, parts: vec![Part::text("hi")], voice: None, conversation: None, reply_to: None, idempotency_key: None, buttons: Vec::new() };
    assert!(host.send("speaker", text).await.unwrap_err().message.contains("does not send text"));
    assert!(!host.resolve("speaker", Target { kind: Address::Device, address: "kitchen".into() }).await.unwrap().reachable);
    let spoken = std::fs::read_to_string(data.join("speaker/spoken.jsonl")).unwrap();
    assert_eq!(spoken.lines().count(), 1, "only the allowed one reached the plugin: {spoken}");
    assert!(spoken.contains("\"voice\":\"bright\""));

    // A username channel takes usernames only, of their form.
    let to = |kind: Address, address: &str| Send { to: Target { kind, address: address.into() }, parts: vec![Part::text("hello")], voice: None, conversation: None, reply_to: None, idempotency_key: None, buttons: Vec::new() };
    assert!(host.send("texter", to(Address::Phone, "+15550000001")).await.unwrap_err().message.contains("uses no phone addresses"));
    assert!(host.send("texter", to(Address::Username, "not a username")).await.unwrap_err().message.contains("is not a username address"));
    let unreachable = host.resolve("texter", Target { kind: Address::Phone, address: "+15550000001".into() }).await.unwrap();
    assert!(!unreachable.reachable && unreachable.reason.unwrap().contains("uses no phone"));
    // Over its length, or a voice it does not have.
    let long = Send { to: Target { kind: Address::Username, address: "@someone".into() }, parts: vec![Part::text("x".repeat(41))], voice: None, conversation: None, reply_to: None, idempotency_key: None, buttons: Vec::new() };
    assert!(host.send("texter", long).await.unwrap_err().message.contains("over"));
    let voiced = Send { voice: Some("warm".into()), ..to(Address::Username, "@someone") };
    assert!(host.send("texter", voiced).await.unwrap_err().message.contains("has no voices"));
    host.send("texter", to(Address::Username, "@someone")).await.unwrap();
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_is_asked_how_it_is_on_a_cadence_and_each_answer_is_passed_on_with_the_next() {
    let data = scratch("cadence");
    let book = Arc::new(StandInBook::default());
    let every = Duration::from_millis(200);
    let host = Host::new(book.clone(), Options { check_every: Some(every), ..quick() });
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    // The same answer, ok each time, is passed on each time: the record
    // keeps when it was last checked.
    until("three checks", || (book.health().len() >= 3).then_some(())).await;
    assert!(book.health().iter().all(|(channel, health)| channel == "texter" && health.state == HealthState::Ok), "{:?}", book.health());
    // Each with how long until the next ask: never more than the cadence.
    let next = book.next_checks();
    assert!(next.iter().all(|(_, next)| next.is_some_and(|next| next <= every)), "{next:?}");
    // Stopped, it is asked nothing more.
    host.stop("texter").await;
    let stopped = book.health().len();
    tokio::time::sleep(every * 4).await;
    assert_eq!(book.health().len(), stopped, "{:?}", book.health());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_health_ask_holds_up_nothing_the_plugin_says_and_one_runs_at_a_time() {
    let data = scratch("slow-health");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), Options { check_every: Some(Duration::from_millis(100)), ..quick() });
    let mut channel = spec("texter", &fixture("texter"), &data);
    channel.settings = json!({ "slow_health_ms": 4000 });
    host.start(channel).await.unwrap();
    // The first ask was quick; the second, on the cadence, takes 4 s.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let to = Send { to: Target { kind: Address::Username, address: "@someone".into() }, parts: vec![Part::text("degrade")], voice: None, conversation: None, reply_to: None, idempotency_key: None, buttons: Vec::new() };
    let sent = std::time::Instant::now();
    host.send("texter", to).await.unwrap();
    // What it says by itself is read while that ask still waits.
    until("its own word", || book.health().into_iter().find(|(_, health)| health.state == HealthState::Degraded)).await;
    assert!(sent.elapsed() < Duration::from_secs(2), "held up {:?} behind the ask", sent.elapsed());
    assert_eq!(book.health().len(), 2, "the slow ask has not answered yet: {:?}", book.health());
    // Its answer comes, and the next ask after it: never two at once.
    until("the slow answer", || (book.health().len() >= 3).then_some(())).await;
    let most = std::fs::read_to_string(data.join("texter").join("health-most")).unwrap();
    assert_eq!(most.trim(), "1", "asks in flight at once");
    // Stopped mid-ask: nothing more is said of it.
    tokio::time::sleep(Duration::from_millis(300)).await;
    host.stop("texter").await;
    let stopped = book.health().len();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(book.health().len(), stopped, "{:?}", book.health());
}

/// B49: a text holding U+2028 or U+2029 reaches a plugin whole, though it
/// splits its input with `node:readline` as the old template did (the
/// texter does), which ends a line at each: the host escapes them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_text_with_line_separators_reaches_a_readline_plugin_whole() {
    let data = scratch("separators");
    let host = Host::new(Arc::new(StandInBook::default()), quick());
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    let text = "one\u{2028}two\u{2029}three \u{e9}\u{1f600}";
    let send = Send { to: Target { kind: Address::Username, address: "@someone".into() }, parts: vec![Part::text(text)], voice: None, conversation: None, reply_to: None, idempotency_key: None, buttons: Vec::new() };
    host.send("texter", send).await.unwrap();
    let sent = std::fs::read_to_string(data.join("texter").join("sent.jsonl")).unwrap();
    let sent: Vec<Value> = sent.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(sent, [json!({ "to": "@someone", "kind": "text", "text": text })]);
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_send_has_the_plugin_asked_how_it_is_at_once() {
    let data = scratch("failed-send");
    let book = Arc::new(StandInBook::default());
    // Its next ask is far off: only a failed send brings it forward.
    let every = Duration::from_secs(600);
    let host = Host::new(book.clone(), Options { check_every: Some(every), ..quick() });
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    assert_eq!(book.health().len(), 1, "asked once, at start: {:?}", book.health());
    let to = |text: &str| Send { to: Target { kind: Address::Username, address: "@someone".into() }, parts: vec![Part::text(text)], voice: None, conversation: None, reply_to: None, idempotency_key: None, buttons: Vec::new() };
    host.send("texter", to("this goes")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(book.health().len(), 1, "a send that went asks nothing: {:?}", book.health());
    let refused = host.send("texter", to("fail")).await.unwrap_err();
    assert!(refused.message.contains("would not take it"), "{refused:?}");
    until("asked again", || (book.health().len() == 2).then_some(())).await;
    // And the ask after it is counted from that one.
    let next = book.next_checks();
    assert!(next[1].1.is_some_and(|next| next > every - Duration::from_secs(5) && next <= every), "{next:?}");
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_cadence_a_plugin_is_asked_only_when_told_and_no_next_ask_is_said() {
    let data = scratch("no-cadence");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), Options { check_every: None, ..quick() });
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(book.health().len(), 1, "{:?}", book.health());
    // Asked by hand: passed on, the same answer too.
    host.health("texter").await.unwrap();
    assert_eq!(book.health().len(), 2, "{:?}", book.health());
    assert!(book.next_checks().iter().all(|(_, next)| next.is_none()), "{:?}", book.next_checks());
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_that_dies_is_said_to_be_failing_and_started_again() {
    let data = scratch("restart");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), quick());
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    let first = host.process("texter").unwrap();
    first.kill();
    let failing = until("failing", || book.health().into_iter().find(|(_, health)| health.state == HealthState::Failing)).await;
    assert!(failing.1.reason.unwrap().contains("the plugin stopped"));
    let again = until("started again", || host.process("texter").filter(|now| !Arc::ptr_eq(now, &first))).await;
    assert!(!again.is_gone());
    until("ok again", || (host.last_health("texter").map(|health| health.state) == Some(HealthState::Ok)).then_some(())).await;
    let to = Send { to: Target { kind: Address::Username, address: "@someone".into() }, parts: vec![Part::text("still here")], voice: None, conversation: None, reply_to: None, idempotency_key: None, buttons: Vec::new() };
    host.send("texter", to).await.unwrap();
    // Stopped, it stays stopped.
    host.stop("texter").await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(host.process("texter").is_none());
}

fn sent(data: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(data.join("texter/sent.jsonl")).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn texts(sent: &[Value]) -> Vec<String> {
    sent.iter().filter(|line| line["kind"] == "text").map(|line| line["text"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_takes_the_shape_its_style_allows() {
    let data = scratch("styles");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), quick());
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    let to = Target { kind: Address::Username, address: "@someone".into() };
    let three: Vec<String> = ["hey", "got your note", "on it now"].iter().map(|text| text.to_string()).collect();

    // Texting: several, in order, typing shown before each after the first.
    host.reply("texter", to.clone(), &three, &Style::preset(Preset::Texting), None).await.unwrap();
    let lines = sent(&data);
    let kinds: Vec<&str> = lines.iter().map(|line| line["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["text", "typing", "text", "typing", "text"]);
    assert_eq!(texts(&lines), three);

    // Casual and direct: one message.
    for preset in [Preset::Casual, Preset::Direct] {
        std::fs::remove_file(data.join("texter/sent.jsonl")).unwrap();
        host.reply("texter", to.clone(), &three, &Style::preset(preset), None).await.unwrap();
        let lines = sent(&data);
        assert_eq!(texts(&lines), vec!["hey\n\ngot your note\n\non it now".to_owned()], "{preset:?}");
        assert!(lines.iter().all(|line| line["kind"] == "text"), "no typing for one message");
    }

    // Custom on a text channel: one message, as its own words say.
    std::fs::remove_file(data.join("texter/sent.jsonl")).unwrap();
    host.reply("texter", to.clone(), &three, &Style::custom("Short, and sign off with a wave."), None).await.unwrap();
    assert_eq!(texts(&sent(&data)).len(), 1);

    // Texting is capped: no more than six, the rest in the last.
    std::fs::remove_file(data.join("texter/sent.jsonl")).unwrap();
    let ten: Vec<String> = (1..=10).map(|n| format!("m{n}")).collect();
    host.reply("texter", to.clone(), &ten, &Style::preset(Preset::Texting), None).await.unwrap();
    let got = texts(&sent(&data));
    assert_eq!(got.len(), 6, "{got:?}");
    assert_eq!(got[5], "m6\nm7\nm8\nm9\nm10");
    // One too long for the channel is cut where it must be.
    std::fs::remove_file(data.join("texter/sent.jsonl")).unwrap();
    let long = vec!["this message is a good deal longer than forty characters".to_owned()];
    host.reply("texter", to.clone(), &long, &Style::preset(Preset::Direct), None).await.unwrap();
    let got = texts(&sent(&data));
    assert!(got.len() == 2 && got.iter().all(|text| text.chars().count() <= 40), "{got:?}");
    host.stop_all().await;
}

/// Typing that stalls between messages is given up at `typing_wait`, never
/// waited out, and not tried again in that reply: the reply goes in order,
/// one wait the most it costs, however many messages it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stalled_typing_never_holds_a_reply() {
    let data = scratch("typing-stall");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), Options { typing_wait: Duration::from_millis(300), ..quick() });
    let mut channel = spec("texter", &fixture("texter"), &data);
    channel.settings = json!({ "slow_typing_ms": 10_000 });
    host.start(channel).await.unwrap();
    let to = Target { kind: Address::Username, address: "@someone".into() };
    let four: Vec<String> = ["hey", "got your note", "on it now", "back soon"].iter().map(|text| text.to_string()).collect();
    let began = std::time::Instant::now();
    host.reply("texter", to, &four, &Style::preset(Preset::Texting), None).await.unwrap();
    let took = began.elapsed();
    // One typing given up at 300 ms; three would be 900 ms.
    assert!(took >= Duration::from_millis(300), "{took:?}");
    assert!(took < Duration::from_millis(850), "the reply waited {took:?} on typing that stalls for 10 s");
    let lines = sent(&data);
    let kinds: Vec<&str> = lines.iter().map(|line| line["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["text", "typing", "text", "text", "text"], "typing given up once is not tried again in the reply");
    assert_eq!(texts(&lines), four);
    host.stop_all().await;
}

/// The pauses of one reply together stay within `pace_total`, however
/// many messages it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replys_pauses_stay_within_their_total() {
    let data = scratch("pace-total");
    let book = Arc::new(StandInBook::default());
    let options = Options { pace_least: Duration::from_millis(600), pace_most: Duration::from_millis(600), pace_total: Duration::from_millis(700), ..quick() };
    let host = Host::new(book.clone(), options);
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    let to = Target { kind: Address::Username, address: "@someone".into() };
    let four: Vec<String> = ["one", "two", "three", "four"].iter().map(|text| text.to_string()).collect();
    let began = std::time::Instant::now();
    host.reply("texter", to, &four, &Style::preset(Preset::Texting), None).await.unwrap();
    let took = began.elapsed();
    // Three pauses of 600 ms would be 1.8 s; the total holds them to 0.7 s.
    assert!(took >= Duration::from_millis(700), "{took:?}");
    assert!(took < Duration::from_millis(1500), "{took:?}");
    assert_eq!(texts(&sent(&data)), four);
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_speaker_takes_every_preset_as_sendblue_does_and_a_contacts_override_wins() {
    let data = scratch("speaker-style");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), quick());
    let mut speaker = spec("speaker", &fixture("speaker"), &data);
    speaker.own_address = own(Address::Device, "living-room");
    host.start(speaker).await.unwrap();
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    let room = Target { kind: Address::Device, address: "living-room".into() };
    let said = vec!["Dinner is ready.".to_owned(), "Come down soon.".to_owned()];

    // The same four presets on a speaker as on Sendblue: none is hidden or
    // refused by what a plugin sends.
    let speaker_manifest = pill_plugin::manifest::Package::open(&fixture("speaker")).unwrap().manifest;
    let sendblue_manifest = pill_plugin::manifest::Package::open(&pill_dir().join("plugins/sendblue")).unwrap().manifest;
    assert_eq!(presets_for(&speaker_manifest), presets_for(&sendblue_manifest));
    assert_eq!(presets_for(&speaker_manifest), vec![Preset::Texting, Preset::Casual, Preset::Direct, Preset::Custom]);
    let spoken = |data: &std::path::Path| -> Vec<Value> {
        std::fs::read_to_string(data.join("speaker/spoken.jsonl")).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    };
    let calm = Style::custom("Speak slowly and warmly, in short sentences.");
    for (style, count) in [(Style::preset(Preset::Texting), 2), (Style::preset(Preset::Casual), 1), (Style::preset(Preset::Direct), 1), (calm.clone(), 1)] {
        let _ = std::fs::remove_file(data.join("speaker/spoken.jsonl"));
        host.reply("speaker", room.clone(), &said, &style, Some("warm".into())).await.unwrap_or_else(|err| panic!("{style:?}: {err}"));
        let got = spoken(&data);
        assert_eq!(got.len(), count, "{style:?}: {got:?}");
        assert!(got.iter().all(|line| line["voice"] == "warm"), "the voice holds where the plugin lists voices");
    }
    assert_eq!(spoken(&data)[0]["text"], "Dinner is ready.\n\nCome down soon.");
    assert!(pill_plugin::style::instructions(&calm).contains("Speak slowly and warmly"));
    // Custom without its words is the one thing refused.
    assert!(host.reply("speaker", room.clone(), &said, &Style { preset: Preset::Custom, instructions: None }, None).await.is_err());
    // A voice is not passed to a plugin that lists none.
    let to = Target { kind: Address::Username, address: "@someone".into() };
    host.reply("texter", to.clone(), &said, &Style::preset(Preset::Direct), Some("warm".into())).await.unwrap();
    std::fs::remove_file(data.join("texter/sent.jsonl")).unwrap();

    // The channel texts; this contact is written to casually, in one.
    let channel = Style::preset(Preset::Texting);
    let contact = Style::preset(Preset::Casual);
    host.reply("texter", to.clone(), &said, &effective(Some(&contact), Some(&channel)), None).await.unwrap();
    assert_eq!(texts(&sent(&data)).len(), 1, "the contact's override won");
    std::fs::remove_file(data.join("texter/sent.jsonl")).unwrap();
    host.reply("texter", to, &said, &effective(None, Some(&channel)), None).await.unwrap();
    assert_eq!(texts(&sent(&data)).len(), 2, "without one, the channel's style");
    host.stop_all().await;
}

/// The texter fixture, copied, whose `configure` never answers: it beats
/// (a dot a few times a second in `beats`) until its process is gone.
fn hung_texter(dir: &std::path::Path, beats: &std::path::Path) -> std::path::PathBuf {
    let from = fixture("texter");
    let to = dir.join("hung-texter");
    std::fs::create_dir_all(&to).unwrap();
    for file in ["icon.svg", "pill-plugin.json"] {
        std::fs::copy(from.join(file), to.join(file)).unwrap();
    }
    let main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let configure = "  configure: async (params) => ((config = params), {}),\n";
    assert!(main.contains(configure), "the fixture's configure moved: change this test with it");
    let hung = format!("  configure: () => (setInterval(() => appendFileSync({}, \".\"), 50), new Promise(() => {{}})),\n", serde_json::to_string(&beats.display().to_string()).unwrap());
    std::fs::write(to.join("main.mjs"), main.replacen(configure, &hung, 1)).unwrap();
    to
}

/// A channel whose plugin hangs as it starts holds only itself: started
/// beside it, a sound channel is running (and said so) well before the
/// hung one's wait is over; the hung one is said not started once it is,
/// and its plugin is stopped, not left running. The answers keep the
/// record's order.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_that_hangs_as_it_starts_holds_only_its_own_channel() {
    let data = scratch("hung-start");
    // In its own folder, the one place it writes.
    let beats = data.join("hung/beats");
    let hung = hung_texter(&data, &beats);
    let book = Arc::new(StandInBook::default());
    // The hung one first: started one after another, it would hold the other.
    book.channels.lock().unwrap().push(spec("hung", &hung, &data));
    book.channels.lock().unwrap().push(spec("texter", &fixture("texter"), &data));
    let wait = Duration::from_millis(2_000);
    let host = Host::new(book.clone(), Options { start_wait: wait, check_every: None, ..quick() });

    let began = std::time::Instant::now();
    let mut ended = Vec::new();
    let started = host
        .start_all_with(|one| {
            ended.push((one.channel.to_owned(), one.result.is_ok(), one.done, one.total, began.elapsed()));
        })
        .await;
    let took = began.elapsed();

    assert_eq!(started.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["hung", "texter"], "{started:?}");
    assert!(matches!(&started[1].1, Ok(health) if health.state == HealthState::Ok), "{started:?}");
    let why = started[0].1.as_ref().unwrap_err();
    assert!(why.contains("did not start within"), "{why}");
    assert_eq!(ended.len(), 2, "{ended:?}");
    let (first, ok, done, total, at) = &ended[0];
    assert_eq!((first.as_str(), *ok, *done, *total), ("texter", true, 1, 2), "the sound one ends first: {ended:?}");
    assert!(*at < wait, "the sound one was held by the hung one: {ended:?}");
    assert_eq!((ended[1].0.as_str(), ended[1].1, ended[1].2), ("hung", false, 2), "{ended:?}");
    assert!(took >= wait && took < wait + Duration::from_secs(5), "bound by the hung one's wait alone: {took:?}");
    assert_eq!(host.running(), ["texter"], "only the sound one runs");

    // The hung plugin was beating, and is stopped: it beats no more.
    assert!(std::fs::metadata(&beats).map(|m| m.len()).unwrap_or(0) > 0, "the hung plugin ran");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let after = std::fs::metadata(&beats).unwrap().len();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(std::fs::metadata(&beats).unwrap().len(), after, "the hung plugin's process was left running");
    host.stop_all().await;
}

/// The texter fixture, copied, whose first `health` answer takes
/// `first_ms`; it configures at once.
fn slow_first_health_texter(dir: &std::path::Path, first_ms: u64) -> std::path::PathBuf {
    let from = fixture("texter");
    let to = dir.join("slow-first-health");
    std::fs::create_dir_all(&to).unwrap();
    for file in ["icon.svg", "pill-plugin.json"] {
        std::fs::copy(from.join(file), to.join(file)).unwrap();
    }
    let main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let slow = "    if (slow && asks > 1) await new Promise((done) => setTimeout(done, slow));\n";
    assert!(main.contains(slow), "the fixture's health moved: change this test with it");
    let first = format!("{slow}    if (asks === 1) await new Promise((done) => setTimeout(done, {first_ms}));\n");
    std::fs::write(to.join("main.mjs"), main.replacen(slow, &first, 1)).unwrap();
    to
}

/// A plugin that configures at once and is slow to first say how it is
/// (past its start's wait) is never stopped for it: the start ends within
/// its wait, the channel said started with its first check in flight (the
/// record not told so); the plugin runs on, its answer lands when it
/// comes, and from then on it is watched (what it says unasked reaches the
/// record). The channel beside it is not held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_slow_to_first_say_how_it_is_is_never_stopped_for_it() {
    let data = scratch("slow-first-health");
    let slow = slow_first_health_texter(&data, 2_500);
    let book = Arc::new(StandInBook::default());
    book.channels.lock().unwrap().push(spec("slow", &slow, &data));
    book.channels.lock().unwrap().push(spec("texter", &fixture("texter"), &data));
    let wait = Duration::from_millis(1_000);
    let host = Host::new(book.clone(), Options { start_wait: wait, check_every: None, ..quick() });

    let began = std::time::Instant::now();
    let started = host.start_all_with(|_| {}).await;
    let took = began.elapsed();
    assert!(took < wait + Duration::from_millis(900), "the start ended within its wait: {took:?}");
    let in_flight = started[0].1.as_ref().unwrap_or_else(|why| panic!("said not started: {why}"));
    assert_eq!((in_flight.state, in_flight.reason.as_deref()), (HealthState::Degraded, Some("initial health check still in flight")), "{started:?}");
    assert!(matches!(&started[1].1, Ok(health) if health.state == HealthState::Ok), "{started:?}");
    assert_eq!(host.running(), ["slow", "texter"], "never stopped");
    assert!(book.health().iter().all(|(channel, _)| channel != "slow"), "the record is not told of a check still in flight: {:?}", book.health());

    // Its answer lands, within the ask's own wait.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !book.health().iter().any(|(channel, health)| channel == "slow" && health.state == HealthState::Ok) {
        assert!(std::time::Instant::now() < deadline, "its first answer never landed: {:?}", book.health());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(host.running(), ["slow", "texter"]);

    // Watched: what it says unasked is passed on.
    let text = Send { to: Target { kind: Address::Username, address: "@someone".into() }, parts: vec![Part::text("degrade")], voice: None, conversation: None, reply_to: None, idempotency_key: None, buttons: Vec::new() };
    host.send("slow", text).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !book.health().iter().any(|(channel, health)| channel == "slow" && health.reason.as_deref() == Some("told to")) {
        assert!(std::time::Instant::now() < deadline, "what it said unasked was never read: {:?}", book.health());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    host.stop_all().await;
}
