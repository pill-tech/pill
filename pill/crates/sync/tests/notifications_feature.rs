//! Notifications go only to, and are heard only from, a line that
//! negotiated `notifications_v1`: a notification or its dismissal for the
//! member reaches his line that has the feature and never his line that
//! does not, which stays open; what a line says of its focus and its push
//! registration, and its unfocus as it closes, reaches the hub only from a
//! line with the feature, and is let go without closing any other.
//!
//! Run with `cargo test -p pill-sync --test notifications_feature`.

mod common;

use std::time::{Duration, Instant};

use common::*;
use pill_proto::client::{ClientFrame, FeedFrame, Hello, Ping};
use pill_proto::notifications::{ClientNotification, Focus, NotifyDismiss, PushProvider, PushSecret, RegisterPush, NOTIFICATIONS_FEATURE, NOTIFICATION_CHANNELS_FEATURE};
use pill_sync::DeviceNotice;
use tokio_tungstenite::tungstenite::Message;

/// What the hub's devices were told by the line of `token`'s device.
fn told_by(hub: &Hub, token: &str) -> Vec<(u64, DeviceNotice)> {
    let device = Tokens::device(token);
    hub.tokens.notices().into_iter().filter(|(_, d, _, _)| d.as_deref() == Some(device.as_str())).map(|(_, _, line, notice)| (line, notice)).collect()
}

fn notification() -> ClientNotification {
    ClientNotification {
        v: 1,
        id: "ntf_00000000000000000000000001".into(),
        kind: "inbox_notice".into(),
        title: "Inbox".into(),
        body: "The build is green.".into(),
        project_id: None,
        project_name: None,
        deep_link: Some("pill://inbox/ntc_01JD0000000000000000000001".into()),
        collapse_id: Some("notice:ntc_01JD0000000000000000000001".into()),
        badge: None,
        sound: Some("default".into()),
        quick_approve: None,
        quick_reply: None,
        channel: None,
    }
}

fn registration() -> RegisterPush {
    RegisterPush {
        provider: PushProvider::Apns,
        environment: None,
        device_token: PushSecret("a1b2c3d4".repeat(8)),
        push_public_key: PushSecret("A".repeat(43)),
        topic: None,
    }
}

/// Closes a line and waits until the feed has let it go (and said, for a
/// line with the feature, that it is no longer in use).
async fn hang_up(hub: &Hub, mut client: Client) {
    let before = hub.feed.stats().connected;
    client.send_raw(Message::Close(None)).await;
    drop(client);
    let end = Instant::now() + Duration::from_secs(10);
    while hub.feed.stats().connected >= before {
        assert!(Instant::now() < end, "the line was never let go");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

/// The welcome says `notification_channels_v1` to an app that said it, beside
/// `notifications_v1`; an app from before it is told only what it said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_welcome_says_in_app_and_push_are_apart_to_an_app_that_knows_it() {
    let hub = Hub::start(quick()).await;
    let both = vec![NOTIFICATIONS_FEATURE.to_owned(), NOTIFICATION_CHANNELS_FEATURE.to_owned()];
    let mut app = Client::dial(hub.addr, Hello { token: "owner".into(), features: both.clone(), ..Hello::default() }).await;
    app.catch_up().await;
    let mut said = app.welcomed.as_ref().map(|w| w.features.clone()).expect("a welcome");
    said.sort();
    let mut want = both;
    want.sort();
    assert_eq!(said, want);
    let mut older = Client::dial(hub.addr, Hello { token: "owner".into(), features: vec![NOTIFICATIONS_FEATURE.into()], ..Hello::default() }).await;
    older.catch_up().await;
    assert_eq!(older.welcomed.as_ref().map(|w| w.features.clone()), Some(vec![NOTIFICATIONS_FEATURE.to_owned()]));
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_a_line_with_notifications_v1_is_sent_them_and_heard_about_them() {
    let hub = Hub::start(quick()).await;
    let owner = hub.record.owner.clone();
    hub.tokens.pair("plain", &owner);
    let mut capable = Client::dial(hub.addr, Hello { token: "owner".into(), features: vec![NOTIFICATIONS_FEATURE.into()], ..Hello::default() }).await;
    capable.catch_up().await;
    assert_eq!(capable.welcomed.as_ref().map(|w| w.features.clone()), Some(vec![NOTIFICATIONS_FEATURE.to_owned()]), "the premise: negotiated");
    let mut plain = Client::dial(hub.addr, hello("plain")).await;
    plain.catch_up().await;
    assert!(plain.welcomed.as_ref().is_some_and(|w| w.features.is_empty()), "the premise: not negotiated");

    // Out: a notification and its dismissal reach the line with the
    // feature alone.
    let sent = hub.feed.to_member_with(&owner, NOTIFICATIONS_FEATURE, &|_| true, &FeedFrame::Notify(notification()));
    assert_eq!(sent, vec![Some(Tokens::device("owner"))]);
    let dismissal = NotifyDismiss { collapse_id: "notice:ntc_01JD0000000000000000000001".into(), badge: 0 };
    let sent = hub.feed.to_member_with(&owner, NOTIFICATIONS_FEATURE, &|_| true, &FeedFrame::NotifyDismiss(dismissal));
    assert_eq!(sent, vec![Some(Tokens::device("owner"))]);
    assert!(
        capable.until(Duration::from_secs(10), |c| c.by_kind.contains_key("notify") && c.by_kind.contains_key("notify_dismiss")).await,
        "the line with the feature was sent both: {:?}",
        capable.by_kind
    );
    // A frame for every line of his after both: the line without the
    // feature reads it having read neither, and is still open.
    assert_eq!(hub.feed.to_member(&owner, &FeedFrame::Pong(Ping { n: 77 })), 2);
    assert!(plain.until(Duration::from_secs(10), |c| c.pongs.contains(&77)).await, "the line without the feature was cut: {:?}", plain.bye);
    assert!(!plain.by_kind.contains_key("notify") && !plain.by_kind.contains_key("notify_dismiss"), "{:?}", plain.by_kind);
    assert!(!plain.closed && plain.bye.is_none(), "{:?}", plain.bye);

    // In: what the line without the feature says is let go, the line kept.
    plain.send(ClientFrame::Focus(Focus { focused: true, surface: Some("inbox".into()) })).await;
    plain.send(ClientFrame::RegisterPush(registration())).await;
    plain.send(ClientFrame::UnregisterPush).await;
    plain.settle().await;
    assert!(hub.tokens.notices().is_empty(), "{:?}", hub.tokens.notices());
    assert!(!plain.closed && plain.bye.is_none(), "{:?}", plain.bye);

    // What the line with the feature says reaches the hub, in order.
    capable.send(ClientFrame::Focus(Focus { focused: true, surface: Some("inbox".into()) })).await;
    capable.send(ClientFrame::RegisterPush(registration())).await;
    capable.send(ClientFrame::UnregisterPush).await;
    capable.settle().await;
    let told = told_by(&hub, "owner");
    let said: Vec<DeviceNotice> = told.iter().map(|(_, notice)| notice.clone()).collect();
    assert_eq!(said, vec![DeviceNotice::Focus(Focus { focused: true, surface: Some("inbox".into()) }), DeviceNotice::RegisterPush(registration()), DeviceNotice::UnregisterPush]);
    let line = told[0].0;
    assert!(told.iter().all(|(l, _)| *l == line), "one line: {told:?}");
    assert!(hub.tokens.notices().iter().all(|(member, _, _, _)| member == &owner));

    // Closing: the line without the feature says nothing; the one with it
    // is no longer in use.
    hang_up(&hub, plain).await;
    assert_eq!(hub.tokens.notices().len(), 3, "{:?}", hub.tokens.notices());
    hang_up(&hub, capable).await;
    let told = told_by(&hub, "owner");
    assert_eq!(told.len(), 4, "{told:?}");
    assert_eq!(told[3], (line, DeviceNotice::Focus(Focus { focused: false, surface: None })));
    assert!(told_by(&hub, "plain").is_empty());
    hub.stop();
}
