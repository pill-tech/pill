//! A text read aloud, asked through the feed's own `handle()`: the rows are
//! told it is answered once the answer is queued on its line and not before,
//! however full the line, so what they push of it then comes after it.
//!
//! Run with `cargo test -p pill-sync --test read_aloud`.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_proto::client::{ClientFrame, FeedFrame, GetRequest, TtsChunk, TtsEnd, Wanted};

/// What does not pack: letters in no order.
fn noise(len: usize) -> String {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    std::iter::repeat_with(|| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        char::from(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[(x % 64) as usize])
    })
    .take(len)
    .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_is_told_answered_once_its_answer_is_queued_however_full_the_line() {
    // Sockets that hold little: a client that does not read fills its line.
    let hub = Hub::over(Record::in_memory(), Store::default(), Tokens::default(), quick(), Some(16 << 10)).await;
    let told: Arc<Mutex<Vec<(u64, u64, bool)>>> = Arc::default();
    // The end of a session with nothing to say: pushed as soon as it may be.
    let (feed, seen) = (hub.feed.clone(), told.clone());
    hub.record.on_answered(move |line, req, sent| {
        seen.lock().unwrap().push((line, req, sent));
        feed.to_lines(&[line], &FeedFrame::TtsEnd(TtsEnd { session_id: format!("s-{req}") }), false);
    });
    let mut client = Client::dial_with(hub.addr, hello("owner"), Some(16 << 10)).await;
    client.catch_up().await;
    let speak = |req: u64| ClientFrame::Get(GetRequest { req, what: Wanted::TtsSpeak { rate: None, session_id: format!("s-{req}"), text: "***".into(), voice: None } });

    for (req, fills) in [(1u64, false), (2, true)] {
        if fills {
            let line = told.lock().unwrap()[0].0;
            let filler = FeedFrame::TtsChunk(TtsChunk { session_id: "before".into(), seq: 0, audio_base64: noise(256 << 10), mime_type: "audio/pcm".into(), sample_rate: 24_000, channels: 1 });
            for _ in 0..64 {
                hub.feed.to_lines(&[line], &filler, false);
            }
        }
        client.send(speak(req)).await;
        if fills {
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert_eq!(told.lock().unwrap().len(), 1, "told answered while its answer waits for room");
        }
        let mut heard = Vec::new();
        while heard.len() < 2 {
            match client.next(Duration::from_secs(20)).await.expect("the line stays open") {
                FeedFrame::TtsStarted(started) => heard.push(format!("started {}", started.session_id)),
                FeedFrame::TtsEnd(end) => heard.push(format!("end {}", end.session_id)),
                _ => {}
            }
        }
        assert_eq!(heard, [format!("started s-{req}"), format!("end s-{req}")]);
    }
    let told = told.lock().unwrap().clone();
    assert_eq!(told, [(told[0].0, 1, true), (told[0].0, 2, true)]);
}
