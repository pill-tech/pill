//! A large request is read as it arrives: the model is found in its first
//! part, the rest is passed on as it comes, and the limit is on the whole.
//!
//! What is passed on is not held, so such a request can be sent to an
//! account once. These tests set what the gateway holds to 16 KiB, so that
//! a request of a few hundred is a large one.

mod common;

use std::time::{Duration, Instant};

use common::*;
use pill_gateway::hub::{Ended, Why};
use pill_gateway::Config;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

const HOLD: usize = 16 * 1024;

fn holding_little(config: &mut Config) {
    config.hold_request_bytes = HOLD;
}

/// A request of about `size` bytes that names its model first and says
/// `"stream": true` last.
fn large_body(size: usize) -> String {
    format!(
        r#"{{"model":"{MODEL}","max_tokens":64,"messages":[{{"role":"user","content":"{}"}}],"stream":true}}"#,
        "a question that is nobody's business. ".repeat(size / 38)
    )
}

/// What the provider should have received for `body`: the same bytes, with
/// the model's name as account `account` calls it.
fn as_sent_to(account: &str, body: &str) -> String {
    body.replacen(
        &format!("\"{MODEL}\""),
        &format!("\"{MODEL}-at-{account}\""),
        1,
    )
}

#[test]
fn a_large_request_is_passed_on_while_it_is_still_arriving() {
    let provider = Standin::start(|_, _| messages_stream());
    let world = World::start(
        vec![account("a", "messages", provider.addr)],
        holding_little,
    );
    let token = world.thread(1);
    let body = large_body(600 * 1024);

    // Twice: once saying how long it is, once sent in chunks. Twelve pieces
    // 40 ms apart: it takes most of half a second to arrive.
    for (turn, says_length) in [true, false].into_iter().enumerate() {
        let slowly = Slowly::new(body.as_bytes(), body.len() / 12 + 1, 40, says_length);
        let sent = slowly.sent.clone();
        let reply = run(ask_with(world.addr, "/v1/messages", &token, slowly));
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert!(!reply.broken);
        assert!(reply.text().contains("message_stop"));

        let seen = provider.seen();
        assert_eq!(seen.len(), turn + 1);
        let seen = &seen[turn];
        // The provider had the request's head long before the caller had
        // sent its last piece: the request was not waited for.
        let sent = sent.lock().unwrap().clone();
        assert_eq!(sent.len(), 12);
        let last_sent = *sent.last().unwrap();
        assert!(
            seen.began + Duration::from_millis(250) < last_sent,
            "the provider's request began {:?} before the caller's last piece",
            last_sent.saturating_duration_since(seen.began)
        );
        // Every byte went on as it came, but for the model's name.
        assert!(
            String::from_utf8_lossy(&seen.body) == as_sent_to("a", &body),
            "the body the provider received is not the body sent"
        );
        // Told how long the whole is, the gateway tells the provider, with
        // the change of name counted; not told, it sends chunks too.
        let length = seen.header("content-length").map(str::to_owned);
        if says_length {
            assert_eq!(length, Some((body.len() + "-at-a".len()).to_string()));
        } else {
            assert_eq!(length, None);
            assert_eq!(seen.header("transfer-encoding"), Some("chunked"));
        }
        assert_eq!(seen.header("x-api-key"), Some(key_of("a").as_str()));
    }

    let records = world.records(2);
    assert_eq!(records.len(), 2);
    for record in &records {
        assert_eq!((record.status, record.ended), (200, Ended::Done));
        assert_eq!(record.attempts, 1);
        // All of it was counted, and the field at its very end was read.
        assert_eq!(record.bytes_in, body.len() as u64);
        assert!(record.streamed);
    }
}

#[test]
fn a_request_no_larger_than_is_held_is_read_whole_before_it_is_sent() {
    let provider = Standin::start(|_, _| messages_stream());
    let world = World::start(
        vec![account("a", "messages", provider.addr)],
        holding_little,
    );
    let token = world.thread(1);
    let body = large_body(8 * 1024);
    let slowly = Slowly::new(body.as_bytes(), body.len() / 6 + 1, 40, true);
    let sent = slowly.sent.clone();
    let reply = run(ask_with(world.addr, "/v1/messages", &token, slowly));
    assert_eq!(reply.status, 200);
    let seen = provider.seen();
    let last_sent = *sent.lock().unwrap().last().unwrap();
    assert!(seen[0].began >= last_sent);
    assert!(String::from_utf8_lossy(&seen[0].body) == as_sent_to("a", &body));
}

/// Writes a request to a raw connection: its head, then its body in pieces
/// `gap_ms` apart, for as long as the other side takes them.
async fn write_slowly(
    mut stream: tokio::net::tcp::OwnedWriteHalf,
    head: String,
    pieces: Vec<Vec<u8>>,
    gap_ms: u64,
) {
    if stream.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    for piece in pieces {
        if stream.write_all(&piece).await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(gap_ms)).await;
    }
    // The connection is kept open: the caller is still there.
    tokio::time::sleep(Duration::from_secs(30)).await;
}

fn head_of(path: &str, token: &str, framing: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nhost: gateway.test\r\nauthorization: Bearer {token}\r\ncontent-type: application/json\r\n{framing}\r\n\r\n"
    )
}

/// `body` as HTTP chunks of `size` bytes, the last chunk included.
fn in_chunks(body: &[u8], size: usize) -> Vec<Vec<u8>> {
    let mut chunks: Vec<Vec<u8>> = body
        .chunks(size)
        .map(|piece| {
            let mut chunk = format!("{:x}\r\n", piece.len()).into_bytes();
            chunk.extend_from_slice(piece);
            chunk.extend_from_slice(b"\r\n");
            chunk
        })
        .collect();
    chunks.push(b"0\r\n\r\n".to_vec());
    chunks
}

#[test]
fn the_limit_on_the_whole_holds_for_a_request_passed_on_as_it_arrives() {
    let provider = Standin::start(|_, _| messages_stream());
    let world = World::start(vec![account("a", "messages", provider.addr)], |config| {
        holding_little(config);
        config.max_request_bytes = 200 * 1024;
    });
    let token = world.thread(1);
    let body = large_body(300 * 1024);

    run(async {
        // A request that says it is too long is refused before any of its
        // body is read, and nothing of it reaches a provider.
        let began = Instant::now();
        let slowly = Slowly::new(body.as_bytes(), 20 * 1024, 20, true);
        let reply = ask_with(world.addr, "/v1/messages", &token, slowly).await;
        assert_eq!(reply.status, 413, "{}", reply.text());
        assert_eq!(reply.header("x-pill-origin"), Some("gateway"));
        assert_eq!(reply.json()["error"]["code"], "too_large");
        assert!(reply.head_after < Duration::from_millis(200));
        assert!(began.elapsed() < Duration::from_secs(2));
        assert!(provider.seen().is_empty() && provider.short().is_empty());

        // One that does not say is passed on until it is over the limit.
        // Then the caller is told, and the provider's request is broken
        // off: it never gets a whole one.
        let stream = TcpStream::connect(world.addr).await.unwrap();
        let (mut reading, writing) = stream.into_split();
        let head = head_of("/v1/messages", &token, "transfer-encoding: chunked");
        let chunks = in_chunks(body.as_bytes(), 20 * 1024);
        let writer = tokio::spawn(write_slowly(writing, head, chunks, 10));
        let (status, said) = read_answer(&mut reading, 5_000).await;
        writer.abort();
        assert_eq!(status, 413, "{said}");
        assert!(said.contains("\"too_large\""), "{said}");
        assert!(said.contains("\"origin\":\"gateway\""), "{said}");
        assert!(within(2_000, || provider.short().len() == 1).await);
        assert!(provider.seen().is_empty());
        let reached = provider.short()[0];
        assert!(
            reached > HOLD && reached < 230 * 1024,
            "{reached} bytes reached the provider"
        );
    });

    let records = world.records(2);
    assert_eq!(records.len(), 2);
    for record in &records {
        assert_eq!((record.status, record.ended), (413, Ended::Refused));
    }
    // Nothing is held against the account for it.
    assert!(world.hub.accounts.learnings().is_empty());
}

#[test]
fn a_large_request_that_names_its_model_twice_is_cut_off_before_its_end() {
    let provider = Standin::start(|_, _| messages_stream());
    let world = World::start(
        vec![account("a", "messages", provider.addr)],
        holding_little,
    );
    let token = world.thread(1);
    // The second naming comes last, long after the first part was read and
    // the rest begun to be passed on.
    let good = large_body(200 * 1024);
    let body = format!(
        "{},\"model\":\"another-one\"}}",
        good.strip_suffix('}').unwrap()
    );
    let slowly = Slowly::new(body.as_bytes(), 40 * 1024, 20, true);
    let reply = run(ask_with(world.addr, "/v1/messages", &token, slowly));
    assert_eq!(reply.status, 400, "{}", reply.text());
    assert_eq!(reply.header("x-pill-origin"), Some("gateway"));
    assert!(reply.text().contains("names its model twice"));
    // The provider was sent most of it, and never the end.
    assert!(run(within(2_000, || provider.short().len() == 1)));
    assert!(provider.seen().is_empty());
    let record = &world.records(1)[0];
    assert_eq!((record.status, record.ended), (400, Ended::Refused));
    assert_eq!(record.model.as_deref(), Some(MODEL));
    assert!(world.hub.accounts.learnings().is_empty());
}

#[test]
fn a_caller_that_stops_sending_a_large_request_is_given_up_on() {
    let provider = Standin::start(|_, _| messages_stream());
    // A request is given 1.5 s to arrive.
    let world = World::start(vec![account("a", "messages", provider.addr)], |config| {
        holding_little(config);
        short_waits(config, 2_000);
    });
    let token = world.thread(1);
    let body = large_body(300 * 1024);
    let (status, said, took) = run(async {
        let stream = TcpStream::connect(world.addr).await.unwrap();
        let (mut reading, writing) = stream.into_split();
        let head = head_of(
            "/v1/messages",
            &token,
            &format!("content-length: {}", body.len()),
        );
        // A third of it, and then nothing more.
        let part = body.as_bytes()[..100 * 1024].to_vec();
        let began = Instant::now();
        let writer = tokio::spawn(write_slowly(writing, head, vec![part], 0));
        let (status, said) = read_answer(&mut reading, 5_000).await;
        writer.abort();
        (status, said, began.elapsed())
    });
    assert_eq!(status, 400, "{said}");
    assert!(said.contains("did not arrive within"), "{said}");
    assert!(
        took >= Duration::from_millis(1_400) && took < Duration::from_millis(2_300),
        "{took:?}"
    );
    // The provider's request was broken off with it.
    assert!(run(within(2_000, || provider.short().len() == 1)));
    assert!(provider.seen().is_empty());
    let record = &world.records(1)[0];
    assert_eq!(record.ended, Ended::CallerStalled);
    assert!(world.hub.accounts.learnings().is_empty());
    assert_eq!(world.gateway.snapshot().closed_at_deadline, 0);
}

#[test]
fn a_large_request_an_account_puts_off_is_not_sent_twice() {
    // Account "a" serves a first request and then says "try later", for a
    // long time. "b" serves.
    let a = Standin::start(|_, number| match number {
        0 => messages_stream(),
        _ => vec![Step::Whole(
            429,
            vec![
                ("content-type", "application/json".into()),
                ("retry-after", "600".into()),
            ],
            br#"{"type":"error","error":{"type":"rate_limit_error","message":"later"}}"#.to_vec(),
        )],
    });
    let b = Standin::start(|_, _| messages_stream());
    let world = World::start(
        vec![
            account("a", "messages", a.addr),
            account("b", "messages", b.addr),
        ],
        holding_little,
    );
    let token = world.thread(1);
    let body = large_body(200 * 1024);
    run(async {
        // The thread is on "a".
        assert_eq!(ask_messages(world.addr, &token, true).await.status, 200);
        assert_eq!(a.seen().len(), 1);

        // A large request, which "a" puts off. It was passed on as it
        // arrived and is not held, so it is not sent to "b": the caller is
        // asked to send it again, by the gateway and not in "a"'s words.
        let slowly = Slowly::new(body.as_bytes(), 50 * 1024, 5, true);
        let reply = ask_with(world.addr, "/v1/messages", &token, slowly).await;
        assert_eq!(reply.status, 503, "{}", reply.text());
        assert_eq!(reply.header("x-pill-origin"), Some("gateway"));
        assert_eq!(reply.json()["error"]["code"], "send_again");
        assert_eq!(reply.json()["error"]["type"], "overloaded_error");
        assert_eq!(reply.header("retry-after"), Some("1"));
        assert!(reply.text().contains("send it again"));
        assert_eq!((a.seen().len(), b.seen().len()), (2, 0));

        // Sent again, it goes to "b": what "a" said was learned.
        let slowly = Slowly::new(body.as_bytes(), 50 * 1024, 5, true);
        let reply = ask_with(world.addr, "/v1/messages", &token, slowly).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert_eq!((a.seen().len(), b.seen().len()), (2, 1));
        assert!(String::from_utf8_lossy(&b.seen()[0].body) == as_sent_to("b", &body));
    });
    let records = world.records(3);
    assert_eq!(records.len(), 3);
    let asked_again = records.iter().find(|r| r.status == 503).unwrap();
    assert_eq!(asked_again.ended, Ended::Refused);
    assert_eq!(asked_again.attempts, 1);
    assert_eq!(asked_again.moved_from, None);
    let moved = records.iter().find(|r| r.moved_from.is_some()).unwrap();
    assert_eq!((moved.status, moved.account.as_deref()), (200, Some("b")));
    let bindings = world.hub.accounts.bindings();
    assert_eq!(bindings.len(), 2);
    assert!(matches!(bindings[1].why, Why::Locked { .. }));
}

#[test]
fn a_large_request_whose_account_cannot_be_reached_still_goes_to_another() {
    // Nothing listens where account "a" is said to be: its port held, so
    // no other test can take it.
    let nowhere = Held::port();
    let b = Standin::start(|_, _| messages_stream());
    let world = World::start(
        vec![
            account("a", "messages", nowhere.addr()),
            account("b", "messages", b.addr),
        ],
        |config| {
            holding_little(config);
            // One failure is enough to know an address is not answering.
            config.rules.down_after = 1;
        },
    );
    let token = world.thread(1);
    let body = large_body(200 * 1024);
    // A new thread goes to "a" first. Nothing of the request had been
    // passed on when "a" could not be reached, so all of it can go to "b".
    let slowly = Slowly::new(body.as_bytes(), 50 * 1024, 5, true);
    let reply = run(ask_with(world.addr, "/v1/messages", &token, slowly));
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(b.seen().len(), 1);
    assert!(String::from_utf8_lossy(&b.seen()[0].body) == as_sent_to("b", &body));
    let record = &world.records(1)[0];
    assert_eq!((record.attempts, record.account.as_deref()), (2, Some("b")));
    assert_eq!(record.bytes_in, body.len() as u64);
}

/// More than a socket holds unread at either end, so a caller that is not
/// read from cannot have sent it all.
const UNREAD: usize = 3 * 1024 * 1024;

/// A caller that sends all of a large request before it reads anything still
/// reads the gateway's refusal, given before any of the body was read, and
/// never a connection reset under it.
#[test]
fn a_refusal_before_the_body_is_read_reaches_a_caller_still_sending() {
    let world = World::start(vec![], |config| config.max_request_bytes = UNREAD / 2);
    let ended = world.thread(1);
    world.hub.threads.end(&thread_id(1));
    let open = world.thread(2);
    let body = vec![b'x'; UNREAD];
    run(async {
        for (token, refused, code) in [
            ("nobodys-token", 401, "unknown_token"),
            (open.as_str(), 413, "too_large"),
            (ended.as_str(), 401, "thread_ended"),
        ] {
            for _ in 0..5 {
                let mut stream = TcpStream::connect(world.addr).await.unwrap();
                let head = head_of("/v1/messages", token, &format!("content-length: {UNREAD}"));
                stream.write_all(head.as_bytes()).await.unwrap();
                stream
                    .write_all(&body)
                    .await
                    .unwrap_or_else(|err| panic!("{code}: the body, sent: {err}"));
                let (status, said) = read_answer(&mut stream, 5_000).await;
                assert_eq!(status, refused, "{said}");
                assert!(said.contains(&format!("\"{code}\"")), "{said}");
            }
        }
    });
}

/// A caller that is refused and then neither sends the rest nor closes, or
/// never stops sending, holds its socket for a moment only.
#[test]
fn a_refused_caller_that_stalls_or_never_stops_is_closed_on() {
    let world = World::start(vec![], |_| {});
    let sockets = || {
        world
            .gateway
            .snapshot()
            .workers
            .iter()
            .map(|worker| worker.sockets)
            .sum::<usize>()
    };
    run(async {
        let head = head_of(
            "/v1/messages",
            "nobodys-token",
            "content-length: 1000000000",
        );
        let mut stalled = TcpStream::connect(world.addr).await.unwrap();
        stalled.write_all(head.as_bytes()).await.unwrap();
        stalled.write_all(&[b'x'; 1024]).await.unwrap();
        assert_eq!(read_answer(&mut stalled, 5_000).await.0, 401);
        assert!(
            within(3_000, || sockets() == 0).await,
            "the stalled caller's socket is let go"
        );

        let mut endless = TcpStream::connect(world.addr).await.unwrap();
        endless.write_all(head.as_bytes()).await.unwrap();
        let piece = vec![b'x'; 64 * 1024];
        let cut_off = tokio::time::timeout(Duration::from_secs(5), async {
            while endless.write_all(&piece).await.is_ok() {}
        })
        .await;
        assert!(cut_off.is_ok(), "one that never stops is cut off");
        assert!(within(3_000, || sockets() == 0).await);
    });
}
