//! A frame that is well-formed JSON but whose ids do not read (a device
//! holding `thr_bad`) is answered, not taken as a broken line: a read is told
//! it failed, a command is refused, a change of what is on screen is dropped,
//! and every other read and command on the line goes on. A message that is
//! not a frame at all still closes the line.

mod common;

use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_proto::client::{binary_message, ByeWhy, ClientFrame, FeedFrame, GetRequest, Hello, Ping, Wanted, BINARY_BYTES_FEATURE};
use pill_proto::command::*;
use pill_proto::*;
use pill_sync::codec::{pack, UNREAD_REASON_MOST};
use pill_sync::Packing;
use tokio_tungstenite::tungstenite::Message;

async fn raw(client: &mut Client, json: &str) {
    client.send_raw(Message::Binary(pack(json.as_bytes(), Packing::default()).to_vec())).await;
}

/// The line still answers: a ping comes back.
async fn still_open(client: &mut Client, n: u64) {
    client.send(ClientFrame::Ping(Ping { n })).await;
    assert!(
        client.until(Duration::from_secs(5), |c| c.pongs.contains(&n)).await,
        "the line did not answer ping {n} (bye: {:?}, closed: {})",
        client.bye,
        client.closed
    );
    assert!(client.bye.is_none() && !client.closed, "the line closed: {:?}", client.bye);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_with_a_bad_id_fails_alone_and_the_line_stays_open() {
    let hub = Hub::start(quick()).await;
    let thread = hub.record.thread(None, "Kept");
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    // The hub's copy follows the record a batch behind, and the good read
    // below is answered from it.
    client.reach(hub.record.rev()).await;

    for (req, json) in [
        (11, r#"{"t":"get","req":11,"what":"threads","threads":["thr_bad"]}"#.to_owned()),
        (12, r#"{"t":"get","req":12,"what":"items","items":["itm_bad"]}"#.to_owned()),
        // A good id and a bad one: the frame does not read, so it fails whole.
        (13, format!(r#"{{"t":"get","req":13,"what":"threads","threads":["{thread}","thr_ZZZZZZZZZZZZZZZZZZZZZZZZZZ"]}}"#)),
        (14, r#"{"t":"get","req":14,"what":"closed_items","project":"prj_bad"}"#.to_owned()),
        (15, r#"{"t":"page","req":15,"thread":"thr_bad","before":10,"limit":5}"#.to_owned()),
        (16, r#"{"t":"detail","req":16,"thread":"itm_01M9D36J8FN91HZWKXSJH465TX","seq":1}"#.to_owned()),
    ] {
        raw(&mut client, &json).await;
        assert!(client.until(Duration::from_secs(5), |c| c.replies.contains_key(&req)).await, "no answer to {req} (bye: {:?})", client.bye);
        let Some(FeedFrame::Failed(failed)) = client.replies.get(&req) else { panic!("{req}: {:?}", client.replies.get(&req)) };
        assert!(!failed.reason.is_empty() && failed.reason.len() <= UNREAD_REASON_MOST, "{req}: {}", failed.reason);
        assert_eq!(failed.thread, None);
    }
    still_open(&mut client, 1).await;

    // A good read on the same line is answered as ever.
    client.send(ClientFrame::Get(GetRequest { req: 20, what: Wanted::Threads { threads: vec![thread.clone()] } })).await;
    assert!(client.until(Duration::from_secs(5), |c| c.replies.contains_key(&20)).await, "no answer to the good get");
    let Some(FeedFrame::Got(got)) = client.replies.get(&20) else { panic!("{:?}", client.replies.get(&20)) };
    assert_eq!(got.rows.len(), 1);

    // Live changes still come.
    hub.record.rename(&thread, "Renamed");
    client.reach(hub.record.rev()).await;
    assert!(client.bye.is_none() && !client.closed);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_command_that_does_not_read_is_refused_as_invalid_and_the_line_stays_open() {
    let hub = Hub::start(quick()).await;
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;

    raw(&mut client, r#"{"t":"cmd","id":"c-bad","name":"thread.rename","args":{},"expect":"nope"}"#).await;
    assert!(client.until(Duration::from_secs(5), |c| !c.answers.is_empty()).await, "no answer (bye: {:?})", client.bye);
    let FeedFrame::Refused(refused) = &client.answers[0] else { panic!("{:?}", client.answers[0]) };
    assert_eq!(refused.id, "c-bad");
    assert!(matches!(&refused.rejected, Rejected::Invalid { reason } if !reason.is_empty() && reason.len() <= UNREAD_REASON_MOST), "{:?}", refused.rejected);
    still_open(&mut client, 2).await;

    // A good command after it is applied.
    let made = hub.record.thread(None, "Before");
    client
        .command("c-good", &Command::ThreadRename(ThreadRename { thread: made.clone(), title: "After".into() }))
        .await;
    assert!(client.until(Duration::from_secs(5), |c| c.answers.len() >= 2).await, "no answer to the good command");
    assert!(matches!(&client.answers[1], FeedFrame::Done(_)), "{:?}", client.answers[1]);
    hub.stop();
}

/// A command of the vault's whose arguments do not read is never told why,
/// as that may quote a secret in them; one this hub does not know (a newer
/// app's) is told that instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unknown_vault_command_is_told_so_and_a_known_one_misread_is_not_quoted() {
    let hub = Hub::start(quick()).await;
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    let typed = "typed-in-the-field";
    for (at, (name, unknown)) in [
        ("vault.password_from_the_future", true),
        ("vault.from_the_future", true),
        ("secret.from_the_future", true),
        ("vault.password_enable", false),
        ("vault.settings_lock", false),
        ("secret.save", false),
        ("ask.answer", false),
    ]
    .into_iter()
    .enumerate()
    {
        raw(&mut client, &format!(r#"{{"t":"cmd","id":"c-{at}","name":"{name}","args":"{typed}"}}"#)).await;
        assert!(client.until(Duration::from_secs(5), |c| c.answers.len() > at).await, "no answer to {name} (bye: {:?})", client.bye);
        let FeedFrame::Refused(refused) = &client.answers[at] else { panic!("{name}: {:?}", client.answers[at]) };
        let Rejected::Invalid { reason } = &refused.rejected else { panic!("{name}: {:?}", refused.rejected) };
        assert_eq!(reason == &format!("`{name}`: unknown command"), unknown, "{reason}");
        assert_eq!(reason.contains("its arguments do not read"), !unknown, "{reason}");
        assert!(!refused.reason.contains(typed) && !reason.contains(typed), "{name}: {reason}");
    }
    still_open(&mut client, 5).await;
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_on_screen_with_a_bad_id_is_dropped_and_changes_nothing() {
    let hub = Hub::start(quick()).await;
    let thread = hub.record.thread(None, "Watched");
    hub.store.fill(&thread, 3, 1);
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;

    for json in [
        r#"{"t":"open","thread":"thr_bad","have":0}"#,
        r#"{"t":"close","thread":"thr_bad"}"#,
        r#"{"t":"view","project":"prj_bad"}"#,
        r#"{"t":"board","project":"prj_bad"}"#,
    ] {
        raw(&mut client, json).await;
    }
    let before = client.frames;
    still_open(&mut client, 3).await;
    // Nothing but the pong came for them.
    assert_eq!(client.failed.len(), 0, "{:?}", client.failed);
    assert!(client.answers.is_empty(), "{:?}", client.answers);
    assert!(client.frames > before);

    // A good open on the same line is served.
    client.open(&thread, 0).await;
    client.reach_piece(&thread, hub.store.last(&thread)).await;
    assert!(client.bye.is_none() && !client.closed);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bad_id_of_any_length_is_never_echoed_whole() {
    let hub = Hub::start(quick()).await;
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    let long = format!("thr_{}", "é".repeat(100_000));
    raw(&mut client, &format!(r#"{{"t":"get","req":5,"what":"threads","threads":["{long}"]}}"#)).await;
    assert!(client.until(Duration::from_secs(5), |c| c.replies.contains_key(&5)).await, "no answer (bye: {:?})", client.bye);
    let Some(FeedFrame::Failed(failed)) = client.replies.get(&5) else { panic!("{:?}", client.replies.get(&5)) };
    assert!(failed.reason.len() <= UNREAD_REASON_MOST, "{} bytes", failed.reason.len());
    raw(&mut client, &format!(r#"{{"t":"cmd","id":"c-long","name":"x","args":{{}},"expect":"{long}"}}"#)).await;
    assert!(client.until(Duration::from_secs(5), |c| !c.answers.is_empty()).await, "no answer (bye: {:?})", client.bye);
    let FeedFrame::Refused(refused) = &client.answers[0] else { panic!("{:?}", client.answers[0]) };
    assert!(refused.reason.len() <= UNREAD_REASON_MOST, "{} bytes", refused.reason.len());
    still_open(&mut client, 4).await;
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_command_with_bytes_that_does_not_read_is_refused_but_other_bytes_close_the_line() {
    let hub = Hub::start(quick()).await;
    let said = Hello { token: "owner".into(), features: vec![BINARY_BYTES_FEATURE.into()], ..Hello::default() };
    let mut client = Client::dial(hub.addr, said.clone()).await;
    client.catch_up().await;
    let command = binary_message(br#"{"t":"cmd","id":"c-bin","name":"attachment.upload","args":{},"expect":"nope"}"#, b"bytes");
    client.send_raw(Message::Binary(command)).await;
    assert!(client.until(Duration::from_secs(5), |c| !c.answers.is_empty()).await, "no answer (bye: {:?})", client.bye);
    let FeedFrame::Refused(refused) = &client.answers[0] else { panic!("{:?}", client.answers[0]) };
    assert_eq!(refused.id, "c-bin");
    still_open(&mut client, 5).await;

    // A read never carries bytes, readable or not.
    let get = binary_message(br#"{"t":"get","req":9,"what":"threads","threads":["thr_bad"]}"#, b"bytes");
    client.send_raw(Message::Binary(get)).await;
    client.read_for(Duration::from_secs(2)).await;
    assert_eq!(client.bye.as_ref().map(|bye| bye.why), Some(ByeWhy::Protocol), "{:?}", client.bye);
    assert!(client.closed);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_frame_that_does_not_read_is_counted_and_the_line_stays_open() {
    let hub = Hub::start(quick()).await;
    let thread = hub.record.thread(None, "Kept");
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    assert_eq!(hub.feed.stats().unread_frames, 0);

    // A read: answered `failed`.
    raw(&mut client, r#"{"t":"get","req":31,"what":"threads","threads":["thr_bad"]}"#).await;
    assert!(client.until(Duration::from_secs(5), |c| c.replies.contains_key(&31)).await, "no answer (bye: {:?})", client.bye);
    assert!(matches!(client.replies.get(&31), Some(FeedFrame::Failed(_))), "{:?}", client.replies.get(&31));
    still_open(&mut client, 31).await;
    assert_eq!(hub.feed.stats().unread_frames, 1);

    // A command: refused as invalid.
    raw(&mut client, r#"{"t":"cmd","id":"c-count","name":"thread.rename","args":{},"expect":"nope"}"#).await;
    assert!(client.until(Duration::from_secs(5), |c| !c.answers.is_empty()).await, "no answer (bye: {:?})", client.bye);
    let FeedFrame::Refused(refused) = &client.answers[0] else { panic!("{:?}", client.answers[0]) };
    assert!(matches!(refused.rejected, Rejected::Invalid { .. }), "{:?}", refused.rejected);
    still_open(&mut client, 32).await;
    assert_eq!(hub.feed.stats().unread_frames, 2);

    // What is on screen: dropped, unanswered, still counted.
    for json in [
        r#"{"t":"open","thread":"thr_bad","have":0}"#,
        r#"{"t":"close","thread":"thr_bad"}"#,
        r#"{"t":"view","project":"prj_bad"}"#,
        r#"{"t":"board","project":"prj_bad"}"#,
    ] {
        raw(&mut client, json).await;
    }
    still_open(&mut client, 33).await;
    assert_eq!(hub.feed.stats().unread_frames, 6);
    assert_eq!(client.answers.len(), 1, "{:?}", client.answers);

    // Good frames are not counted.
    client.send(ClientFrame::Get(GetRequest { req: 34, what: Wanted::Threads { threads: vec![thread] } })).await;
    assert!(client.until(Duration::from_secs(5), |c| c.replies.contains_key(&34)).await, "no answer to the good get");
    assert!(matches!(client.replies.get(&34), Some(FeedFrame::Got(_))), "{:?}", client.replies.get(&34));
    still_open(&mut client, 34).await;
    assert_eq!(hub.feed.stats().unread_frames, 6);
    assert!(client.bye.is_none() && !client.closed);

    // A message that is no frame closes the line and is not one of them.
    client.send_raw(Message::Binary(pack(b"{not json", Packing::default()).to_vec())).await;
    client.read_for(Duration::from_secs(2)).await;
    assert_eq!(client.bye.as_ref().map(|bye| bye.why), Some(ByeWhy::Protocol), "{:?}", client.bye);
    assert_eq!(hub.feed.stats().unread_frames, 6);
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_that_is_no_frame_still_closes_the_line() {
    let hub = Hub::start(quick()).await;
    let broken: Vec<Message> = vec![
        Message::Binary(pack(b"{not json", Packing::default()).to_vec()),
        Message::Binary(pack(br#"["get",1]"#, Packing::default()).to_vec()),
        Message::Binary(pack(br#"{"req":3,"threads":["thr_bad"]}"#, Packing::default()).to_vec()),
        Message::Binary(pack(br#"{"t":"get","req":0,"what":"threads","threads":["thr_bad"]}"#, Packing::default()).to_vec()),
        Message::Binary(pack(br#"{"t":"get","what":"threads","threads":["thr_bad"]}"#, Packing::default()).to_vec()),
        Message::Binary(pack(br#"{"t":"cmd","id":"","name":"x","expect":"nope"}"#, Packing::default()).to_vec()),
        Message::Binary(pack(br#"{"t":"ping","n":"x"}"#, Packing::default()).to_vec()),
        Message::Binary(vec![9, 0, b'{', b'}']),
        Message::Binary(binary_message(br#"{"t":"cmd","id":"c1","name":"x","args":{}}"#, b"xx")),
        Message::Text("{\"t\":\"ping\",\"n\":1}".into()),
    ];
    for (n, message) in broken.into_iter().enumerate() {
        let mut client = Client::dial(hub.addr, hello("owner")).await;
        client.catch_up().await;
        client.send_raw(message).await;
        client.read_for(Duration::from_secs(2)).await;
        assert_eq!(client.bye.as_ref().map(|bye| bye.why), Some(ByeWhy::Protocol), "message {n}: {:?}", client.bye);
        assert!(client.closed, "message {n}: the line stayed open");
    }

    // A hello that does not read closes it too, before any welcome: the
    // helper's own hello would read, so this one is sent on a bare socket.
    let stream = tokio::net::TcpStream::connect(hub.addr).await.unwrap();
    let (mut bare, _) = tokio_tungstenite::client_async(format!("ws://{}/", hub.addr), stream).await.unwrap();
    bare.send(Message::Binary(pack(br#"{"t":"hello","token":7}"#, Packing::default()).to_vec())).await.unwrap();
    let mut said = None;
    while let Ok(Some(Ok(message))) = tokio::time::timeout(Duration::from_secs(2), bare.next()).await {
        if let Message::Binary(bytes) = message {
            if let Ok(FeedFrame::Bye(bye)) = pill_sync::codec::decode::<FeedFrame>(&bytes, 1 << 20) {
                said = Some(bye.why);
            }
        }
    }
    assert_eq!(said, Some(ByeWhy::Protocol), "a hello that does not read is a broken line");
    hub.stop();
}
