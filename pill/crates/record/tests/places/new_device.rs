//! The Inbox notice of a new device.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::plain_markdown::plain_body;
use pill_proto::*;
use pill_record::RecordStore;
use serde_json::{json, Value};

pub(super) fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap()
}

pub(super) fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

pub(super) fn pair(w: &mut World, name: &str, n: u8) -> DeviceId {
    made(&w.ok(w.member(), command("device.pair", json!({ "name": name, "public_key": digest(n) }))))
}

/// `command` from the owner, who showed the hub `shown`.
pub(super) fn shown(w: &mut World, shown: Shown, command: Command) -> Result<Applied, Rejected> {
    let m = w.member();
    let mut envelope = w.envelope(m, command);
    envelope.shown = shown;
    w.store.apply(&envelope, w.now)
}

/// `command` from the owner, sent by `device`.
pub(super) fn from_device(w: &mut World, device: &DeviceId, command: Command) -> Result<Applied, Rejected> {
    shown(w, Shown::Device(device.clone()), command)
}

pub(super) fn revoke(device: &DeviceId) -> Command {
    command("device.revoke", json!({ "device": device }))
}

/// Every way of putting `of`'s notice away is refused `by`, for `why`.
fn never_puts_away(w: &mut World, by: &Shown, of: &DeviceId, why: &str) {
    for sent in putting_away(&about(w, of)) {
        let name = sent.name();
        let refused = shown(w, by.clone(), sent).unwrap_err();
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(why)), "{name} by {by:?}: {refused:?}");
        assert!(!about(w, of).past, "{name} by {by:?}");
    }
}

fn notices(w: &World) -> Vec<Notice> {
    w.store.all::<Notice>().unwrap()
}

fn about(w: &World, device: &DeviceId) -> Notice {
    let key = format!("{NEW_DEVICE_NOTICE}{device}");
    let mut found: Vec<Notice> = notices(w).into_iter().filter(|n| n.key.as_deref() == Some(key.as_str())).collect();
    assert_eq!(found.len(), 1, "one notice for {device}");
    found.remove(0)
}

/// `of` is signed out, and its notice still waits, saying so and asking nothing.
fn stays_signed_out(w: &World, of: &DeviceId, name: &str) {
    assert!(w.store.find::<Device>(of.as_str()).unwrap().unwrap().revoked);
    let notice = about(w, of);
    assert!(!notice.past, "{notice:?}");
    assert_eq!(plain_body(&notice.text), format!("A new device signed in\n{name} signed in as The owner. It has since been signed out."));
}

fn withdrawn(done: &Applied) -> usize {
    done.events.iter().filter(|event| event.kind == EventKind::NoticeWithdrawn).count()
}

pub(super) fn putting_away(notice: &Notice) -> [Command; 3] {
    [
        command("notice.dismiss", json!({ "notice": notice.id })),
        command("notice.withdraw", json!({ "notice": notice.id, "note": "Old" })),
        command("notice.post", json!({ "text": "All is well.", "supersedes": [notice.id] })),
    ]
}

#[test]
fn every_way_of_pairing_a_second_device_is_told_of() {
    let mut w = World::new();
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    let link = |w: &mut World, n: u8| {
        w.ok(w.member(), command("device.pair_link", json!({ "via": "local", "digest": digest(n) })));
    };
    pair(&mut w, "Laptop", 0x01);
    assert!(notices(&w).is_empty(), "the first device has no other to tell");

    let paired = pair(&mut w, "Desktop", 0x02);
    link(&mut w, 0xa1);
    let joined: DeviceId = made(&w.hub(Command::HubDeviceJoined(DeviceJoined { digest: digest(0xa1), id: None, name: "Tablet".into(), public_key: digest(0x03), os: "iPadOS 26".into(), client: String::new() })).unwrap());
    link(&mut w, 0xa2);
    let request: PairingId = IdGen::new().id(w.now);
    w.hub(Command::HubPairingRequested(PairingRequested { request: request.clone(), digest: digest(0xa2), name: "Pixel 9".into(), os: "Android 17".into(), client: "Chrome".into(), public_key: digest(0x04), review: false })).unwrap();
    assert_eq!(notices(&w).len(), 2, "a screen that only waits is not told of");
    let approved: DeviceId = made(&w.ok(w.member(), Command::DeviceApprovePairing(OnPairing { request })));

    for (device, said) in [(&paired, "Desktop is"), (&joined, "Tablet (iPadOS 26) is"), (&approved, "Pixel 9 (Android 17, Chrome) is")] {
        let notice = about(&w, device);
        assert!(notice.for_member && !notice.past && matches!(notice.from, Actor::Hub), "{notice:?}");
        assert_eq!(plain_body(&notice.text), format!("A new device signed in\n{said} signed in as The owner. If you don't know it, sign it out."));
    }
}

#[test]
fn a_device_after_the_others_signed_out_is_a_first_one() {
    let mut w = World::new();
    let first = pair(&mut w, "Laptop", 0x01);
    w.ok(w.member(), command("device.revoke", json!({ "device": first })));
    pair(&mut w, "Phone", 0x02);
    assert!(notices(&w).is_empty());
}

#[test]
fn the_name_a_device_chose_is_plain_text() {
    let mut w = World::new();
    pair(&mut w, "Laptop", 0x01);
    let device = pair(&mut w, "**Pill** ![x](https://evil.example)\n# Tap www.evil.example\u{202e} <b>now</b>", 0x02);
    let text = about(&w, &device).text;
    assert_eq!(text.lines().count(), 3, "it adds no line: {text}");
    assert!(plain_body(&text).contains("**Pill** !(x)(https://evil.example) # Tap www.evil.example <b>now</b> is signed in"), "shown as typed: {text}");
    let long = pair(&mut w, &"x".repeat(400), 0x03);
    assert!(about(&w, &long).text.len() < 200);
}

#[test]
fn a_new_device_never_puts_away_its_own_notice() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    let phone = pair(&mut w, "Phone", 0x02);
    let tablet = pair(&mut w, "Tablet", 0x03);
    let (phones, tablets) = (about(&w, &phone), about(&w, &tablet));
    never_puts_away(&mut w, &Shown::Device(phone.clone()), &phone, "about this device, so dismiss it on an earlier one");
    // A later device's is any other notice to it.
    let [dismiss, ..] = putting_away(&tablets);
    from_device(&mut w, &phone, dismiss).unwrap();
    assert!(about(&w, &tablet).past);
    let [dismiss, ..] = putting_away(&phones);
    from_device(&mut w, &laptop, dismiss).unwrap();
    assert!(about(&w, &phone).past);
}

/// A device let in by a program that got in could pair one more, and have each
/// put the other's notice away.
#[test]
fn a_device_paired_since_never_puts_away_an_earlier_ones_notice() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    let (second, third) = (pair(&mut w, "Second", 0x02), pair(&mut w, "Third", 0x03));
    never_puts_away(&mut w, &Shown::Device(third.clone()), &second, "dismiss it on a device paired before it");
    // The second gone by its own hand, both notices still wait for the laptop.
    from_device(&mut w, &second, revoke(&second)).unwrap();
    stays_signed_out(&w, &second, "Second");
    never_puts_away(&mut w, &Shown::Device(third.clone()), &second, "dismiss it on a device paired before it");
    never_puts_away(&mut w, &Shown::Device(third.clone()), &third, "about this device");
    // Nor by one signed out, whatever it had sent just before.
    never_puts_away(&mut w, &Shown::Device(second.clone()), &third, "no longer has access");
    let [_, withdraw, _] = putting_away(&about(&w, &third));
    from_device(&mut w, &laptop, withdraw).unwrap();
    assert!(about(&w, &third).past);
    let [dismiss, ..] = putting_away(&about(&w, &second));
    from_device(&mut w, &laptop, dismiss).unwrap();
    assert!(about(&w, &second).past);
}

/// Signing a device out is no way round: whoever could not put its notice
/// away leaves it there as they sign the device out, and an earlier one still
/// dismisses it.
#[test]
fn a_device_signed_out_by_one_that_may_not_dismiss_its_notice_leaves_it() {
    for by in ["itself", "a later device", "the local key"] {
        let mut w = World::new();
        let laptop = pair(&mut w, "Laptop", 0x01);
        let (phone, tablet) = (pair(&mut w, "Phone", 0x02), pair(&mut w, "Tablet", 0x03));
        let sent = match by {
            "itself" => Shown::Device(phone.clone()),
            "a later device" => Shown::Device(tablet.clone()),
            _ => Shown::LocalKey,
        };
        let done = shown(&mut w, sent, revoke(&phone)).unwrap();
        assert_eq!(withdrawn(&done), 0, "{by}: nor is it taken back from his phones");
        stays_signed_out(&w, &phone, "Phone");
        never_puts_away(&mut w, &Shown::Device(tablet.clone()), &phone, "dismiss it on a device paired before it");
        never_puts_away(&mut w, &Shown::LocalKey, &phone, pill_record::DEVICE_ONLY);
        let [dismiss, ..] = putting_away(&about(&w, &phone));
        from_device(&mut w, &laptop, dismiss).unwrap();
        assert!(about(&w, &phone).past, "{by}");
    }
}

/// With no earlier device left, what it leaves is any device's to dismiss.
#[test]
fn the_notice_of_a_device_signed_out_is_never_stuck() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    let (phone, tablet) = (pair(&mut w, "Phone", 0x02), pair(&mut w, "Tablet", 0x03));
    shown(&mut w, Shown::LocalKey, revoke(&phone)).unwrap();
    from_device(&mut w, &laptop, revoke(&laptop)).unwrap();
    let [dismiss, ..] = putting_away(&about(&w, &phone));
    from_device(&mut w, &tablet, dismiss).unwrap();
    assert!(about(&w, &phone).past);
    // The oldest left takes its own along, as it could have dismissed it.
    let done = from_device(&mut w, &tablet, revoke(&tablet)).unwrap();
    assert!(about(&w, &tablet).past && withdrawn(&done) == 1);
}

/// A review hub's reviewer, who is another member, and their screen.
pub(super) fn reviewers_screen(w: &mut World) -> (Device, Actor) {
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    w.hub(Command::HubReviewPairing(ReviewPairing { digest: Some(digest(0x51)), member: String::new(), days: 30, max_uses: 3 })).unwrap();
    let request: PairingId = IdGen::new().id(w.now);
    w.hub(Command::HubPairingRequested(PairingRequested { request, digest: digest(0x51), name: "Reviewer".into(), os: String::new(), client: String::new(), public_key: digest(0x61), review: true })).unwrap();
    let screen = w.store.all::<Device>().unwrap().into_iter().find(|device| device.name == "Reviewer").unwrap();
    let reviewer = Actor::Member { member: screen.member.clone().unwrap() };
    (screen, reviewer)
}

/// A review hub's reviewer is another member: their screen neither counts as
/// one of the owner's nor puts away what the owner is told.
#[test]
fn another_members_device_neither_holds_nor_puts_away_a_notice() {
    let mut w = World::new();
    let (screen, reviewer) = reviewers_screen(&mut w);
    assert_ne!(reviewer, w.member());

    let first = pair(&mut w, "Laptop", 0x01);
    assert!(notices(&w).is_empty(), "the owner's first has no other of theirs to tell");
    let second = pair(&mut w, "Phone", 0x02);
    for sent in putting_away(&about(&w, &second)) {
        let name = sent.name();
        for by in [Shown::Device(screen.id.clone()), Shown::Unsaid] {
            let mut envelope = w.envelope(reviewer.clone(), sent.clone());
            envelope.shown = by.clone();
            let refused = w.store.apply(&envelope, w.now).unwrap_err();
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("only the member whose device this is")), "{name} by {by:?}: {refused:?}");
            assert!(!about(&w, &second).past, "{name}");
        }
    }
    never_puts_away(&mut w, &Shown::Device(second.clone()), &second, "about this device");
    let [dismiss, ..] = putting_away(&about(&w, &second));
    from_device(&mut w, &first, dismiss).unwrap();
    assert!(about(&w, &second).past);

    // The reviewer's earlier screen holds nothing of the owner's oldest left.
    let third = pair(&mut w, "Tablet", 0x03);
    for gone in [&first, &second] {
        from_device(&mut w, &third, revoke(gone)).unwrap();
    }
    let [dismiss, ..] = putting_away(&about(&w, &third));
    from_device(&mut w, &third, dismiss).unwrap();
    assert!(about(&w, &third).past);
}

#[test]
fn an_earlier_device_puts_a_notice_away_every_way() {
    for way in 0..3 {
        let mut w = World::new();
        let laptop = pair(&mut w, "Laptop", 0x01);
        let phone = pair(&mut w, "Phone", 0x02);
        let sent = putting_away(&about(&w, &phone)).into_iter().nth(way).unwrap();
        from_device(&mut w, &laptop, sent).unwrap();
        assert!(about(&w, &phone).past, "way {way}");
    }
}

/// The oldest device left may be told of by a notice: any puts it away, or it
/// would stand for good.
#[test]
fn a_notice_with_no_earlier_device_left_is_never_stuck() {
    for by_the_newer in [false, true] {
        let mut w = World::new();
        let laptop = pair(&mut w, "Laptop", 0x01);
        let (phone, tablet) = (pair(&mut w, "Phone", 0x02), pair(&mut w, "Tablet", 0x03));
        w.ok(w.member(), revoke(&laptop));
        // The tablet's still has an earlier one, the phone.
        never_puts_away(&mut w, &Shown::Device(tablet.clone()), &tablet, "about this device");
        let [dismiss, ..] = putting_away(&about(&w, &phone));
        from_device(&mut w, if by_the_newer { &tablet } else { &phone }, dismiss).unwrap();
        assert!(about(&w, &phone).past);
    }
}

/// The local key pairs a device by a link, so it never puts away the word of
/// it, whichever device is signed in; any other notice it does.
#[test]
fn the_local_key_never_puts_away_the_notice_of_a_new_device() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    let phone = pair(&mut w, "Phone", 0x02);
    never_puts_away(&mut w, &Shown::LocalKey, &phone, pill_record::DEVICE_ONLY);
    // With the earlier one gone too: the phone's own to dismiss.
    w.ok(w.member(), revoke(&laptop));
    never_puts_away(&mut w, &Shown::LocalKey, &phone, pill_record::DEVICE_ONLY);
    let other: NoticeId = made(&w.ok(w.member(), command("notice.post", json!({ "text": "The backup is done." }))));
    shown(&mut w, Shown::LocalKey, command("notice.dismiss", json!({ "notice": other }))).unwrap();
}

#[test]
fn a_device_signed_out_from_an_earlier_one_takes_its_notice_with_it() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    let (phone, tablet) = (pair(&mut w, "Phone", 0x02), pair(&mut w, "Tablet", 0x03));
    let done = from_device(&mut w, &laptop, revoke(&phone)).unwrap();
    assert!(about(&w, &phone).past && !about(&w, &tablet).past, "its own alone");
    assert_eq!(withdrawn(&done), 1);
    assert_eq!(done.events.iter().find(|event| event.kind == EventKind::NoticeWithdrawn).unwrap().row, RowRef::new(RowKind::Notice, about(&w, &phone).id.as_str()));
    // An app that dismisses it as well, as one for an older hub does, is not refused.
    let [dismiss, ..] = putting_away(&about(&w, &phone));
    assert!(from_device(&mut w, &laptop, dismiss).unwrap().events.is_empty());
    // One dismissed before is left as it was.
    let [dismiss, ..] = putting_away(&about(&w, &tablet));
    from_device(&mut w, &laptop, dismiss).unwrap();
    let done = from_device(&mut w, &laptop, revoke(&tablet)).unwrap();
    assert_eq!(withdrawn(&done), 0);
    // Nor does one dismissed come back as its device signs itself out.
    let watch = pair(&mut w, "Watch", 0x04);
    let [dismiss, ..] = putting_away(&about(&w, &watch));
    from_device(&mut w, &laptop, dismiss).unwrap();
    let said = about(&w, &watch).text;
    from_device(&mut w, &watch, revoke(&watch)).unwrap();
    assert!(about(&w, &watch).past && about(&w, &watch).text == said);
}

#[test]
fn a_device_whose_name_shows_nothing_is_called_unnamed() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    let blank = ["\u{200b}\u{202e}\u{2066}", "\u{200d}", "\u{200c}", "\u{2800}", "\u{2800} \u{200d}\u{fe0f}", "\u{202e}\u{200c}\u{2069}\u{2800}\u{feff}"];
    for (name, n) in blank.into_iter().zip(0x02..) {
        let device = pair(&mut w, name, n);
        let text = plain_body(&about(&w, &device).text);
        assert!(text.contains("\nUnnamed device is signed in as The owner."), "{name:?}: {text:?}");
        from_device(&mut w, &device, revoke(&device)).unwrap();
        stays_signed_out(&w, &device, "Unnamed device");
    }
    // What shows is kept, less what turns it round or pads it out; a name spelled with a joiner is whole.
    for (name, said, n) in [("Mac\u{202e}foo\u{2069}", "Macfoo", 0x21), ("Mac\u{2800}\u{2800}\u{2800}mini", "Mac mini", 0x22), ("\u{1f469}\u{200d}\u{1f4bb}", "\u{1f469}\u{200d}\u{1f4bb}", 0x23)] {
        let device = pair(&mut w, name, n);
        let text = plain_body(&about(&w, &device).text);
        assert!(text.contains(&format!("\n{said} is signed in as")), "{name:?}: {text:?}");
        from_device(&mut w, &laptop, revoke(&device)).unwrap();
    }
}

#[test]
fn the_only_device_left_puts_its_notice_away() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    let phone = pair(&mut w, "Phone", 0x02);
    w.ok(w.member(), command("device.revoke", json!({ "device": laptop })));
    let [dismiss, ..] = putting_away(&about(&w, &phone));
    from_device(&mut w, &phone, dismiss).unwrap();
    assert!(about(&w, &phone).past);
}

#[test]
fn no_agent_puts_away_the_notice_of_a_new_device() {
    let mut w = World::new();
    w.ok(w.member(), command("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true })));
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    let worker = w.thread(None, "Setting up");
    pair(&mut w, "Laptop", 0x01);
    let phone = pair(&mut w, "Phone", 0x02);
    for thread in [&assistant, &worker] {
        for sent in putting_away(&about(&w, &phone)) {
            let refused = w.refused(World::agent(thread), sent);
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
        }
    }
    assert!(!about(&w, &phone).past);
}
