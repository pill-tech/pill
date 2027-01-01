//! The Inbox notice that the key a device signs in with was replaced: which of
//! the member's devices put it away.

use crate::common;
use crate::new_device::{command, digest, from_device, pair, putting_away, reviewers_screen, revoke, shown};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
use serde_json::json;

/// The hub's notice of `device`'s key replaced, as `replaced_notice` keys it:
/// one of its own each time.
fn told(w: &mut World, device: &str) -> NoticeId {
    let key = format!("{DEVICE_KEY_NOTICE}{device}:k1:{}:{:04x}", w.now, w.store.all::<Notice>().unwrap().len());
    made(&w.ok(Actor::Hub, command("notice.post", json!({ "text": "A device's sign-in key was replaced", "key": key }))))
}

fn notice(w: &World, id: &NoticeId) -> Notice {
    w.store.find::<Notice>(id.as_str()).unwrap().unwrap()
}

/// Every way of putting `id` away is refused `by`, for `why`.
fn never_puts_away(w: &mut World, by: &Shown, id: &NoticeId, why: &str) {
    for sent in putting_away(&notice(w, id)) {
        let name = sent.name();
        let refused = shown(w, by.clone(), sent).unwrap_err();
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(why)), "{name} by {by:?}: {refused:?}");
        assert!(!notice(w, id).past, "{name} by {by:?}");
    }
}

/// Every way of putting a notice of `of`'s key away is `by`'s.
fn puts_away_every_way(w: &mut World, by: &DeviceId, of: &DeviceId) {
    for way in 0..3 {
        let id = told(w, of.as_str());
        let sent = putting_away(&notice(w, &id)).into_iter().nth(way).unwrap();
        from_device(w, by, sent).unwrap();
        assert!(notice(w, &id).past, "way {way}");
    }
}

const ITS_OWN: &str = "about this device's own key";
const PAIRED_SINCE: &str = "this device was paired after this notice";

/// Whoever replaced its key may be the one who signs in as it. So too where it
/// is the oldest, with only a later one to put the notice away.
#[test]
fn a_device_never_puts_away_the_notice_of_its_own_key() {
    for oldest in [true, false] {
        let mut w = World::new();
        let (laptop, phone) = (pair(&mut w, "Laptop", 0x01), pair(&mut w, "Phone", 0x02));
        let (about, other) = if oldest { (laptop, phone) } else { (phone, laptop) };
        let id = told(&mut w, about.as_str());
        never_puts_away(&mut w, &Shown::Device(about.clone()), &id, ITS_OWN);
        never_puts_away(&mut w, &Shown::LocalKey, &id, pill_record::DEVICE_ONLY);
        puts_away_every_way(&mut w, &other, &about);
    }
}

/// It could have let one in to do it.
#[test]
fn a_device_paired_since_never_puts_away_the_notice_of_a_key() {
    let mut w = World::new();
    let (laptop, phone) = (pair(&mut w, "Laptop", 0x01), pair(&mut w, "Phone", 0x02));
    let id = told(&mut w, phone.as_str());
    let tablet = pair(&mut w, "Tablet", 0x03);
    never_puts_away(&mut w, &Shown::Device(tablet.clone()), &id, PAIRED_SINCE);
    // One told of after it was paired is its to put away.
    puts_away_every_way(&mut w, &tablet, &phone);
    // Nor with the device it is about signed out, by its own hand or not.
    from_device(&mut w, &phone, revoke(&phone)).unwrap();
    assert!(!notice(&w, &id).past);
    never_puts_away(&mut w, &Shown::Device(tablet), &id, PAIRED_SINCE);
    never_puts_away(&mut w, &Shown::Device(phone), &id, "no longer has access");
    let [dismiss, ..] = putting_away(&notice(&w, &id));
    from_device(&mut w, &laptop, dismiss).unwrap();
    assert!(notice(&w, &id).past);
}

/// `name` paired from `by`.
fn pair_from(w: &mut World, by: &DeviceId, name: &str, n: u8) -> DeviceId {
    made(&from_device(w, by, command("device.pair", json!({ "name": name, "public_key": digest(n) }))).unwrap())
}

fn paired_by(w: &World, device: &DeviceId) -> Option<DeviceId> {
    w.store.find::<Device>(device.as_str()).unwrap().unwrap().paired_by
}

const LET_IN: &str = "let in by the one this notice is about";

/// Whoever has its token could let one in first, and replace its key after:
/// that one is no more to be trusted with the notice, nor one it let in, the
/// one between signed out or not.
#[test]
fn a_device_it_let_in_never_puts_away_the_notice_of_its_key() {
    let mut w = World::new();
    let (laptop, phone) = (pair(&mut w, "Laptop", 0x01), pair(&mut w, "Phone", 0x02));
    let second = pair_from(&mut w, &phone, "Second", 0x03);
    let third = pair_from(&mut w, &second, "Third", 0x04);
    let id = told(&mut w, phone.as_str());
    for by in [&second, &third] {
        never_puts_away(&mut w, &Shown::Device(by.clone()), &id, LET_IN);
    }
    never_puts_away(&mut w, &Shown::Device(phone.clone()), &id, ITS_OWN);
    from_device(&mut w, &phone, revoke(&second)).unwrap();
    never_puts_away(&mut w, &Shown::Device(third.clone()), &id, LET_IN);
    puts_away_every_way(&mut w, &laptop, &phone);
    // The one it let in puts away another's, and the phone one of theirs.
    puts_away_every_way(&mut w, &third, &laptop);
    puts_away_every_way(&mut w, &phone, &third);
}

/// Where all the others were let in by it, they still may, and it may not:
/// leaving them out alone would have left the notice to the very device it is
/// about.
#[test]
fn with_only_devices_it_let_in_the_notice_is_theirs_and_never_its_own() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    let phone = pair_from(&mut w, &laptop, "Phone", 0x02);
    let id = told(&mut w, laptop.as_str());
    let since = pair(&mut w, "Tablet", 0x03);
    never_puts_away(&mut w, &Shown::Device(laptop.clone()), &id, ITS_OWN);
    never_puts_away(&mut w, &Shown::Device(since), &id, PAIRED_SINCE);
    let [dismiss, ..] = putting_away(&notice(&w, &id));
    from_device(&mut w, &phone, dismiss).unwrap();
    assert!(notice(&w, &id).past);
}

/// By hand, by a link, or by a yes to a screen that waits, which is the
/// answering device's, or where none answered, the link's maker's.
#[test]
fn a_device_keeps_which_one_let_it_in() {
    let mut w = World::new();
    w.hub(Command::HubConnectionFound(ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() })).unwrap();
    let (laptop, phone) = (pair(&mut w, "Laptop", 0x01), pair(&mut w, "Phone", 0x02));
    assert_eq!(paired_by(&w, &laptop), None, "by no device");
    let by_hand = pair_from(&mut w, &laptop, "Desktop", 0x03);
    assert_eq!(paired_by(&w, &by_hand), Some(laptop.clone()));

    let link = |w: &mut World, n: u8| from_device(w, &laptop, command("device.pair_link", json!({ "via": "local", "digest": digest(n) }))).unwrap();
    link(&mut w, 0xa1);
    let joined: DeviceId = made(&w.hub(Command::HubDeviceJoined(DeviceJoined { digest: digest(0xa1), id: None, name: "Tablet".into(), public_key: digest(0x04), os: String::new(), client: String::new() })).unwrap());
    assert_eq!(paired_by(&w, &joined), Some(laptop.clone()));
    for (n, answered, by) in [(0xa2, Shown::Device(phone.clone()), &phone), (0xa3, Shown::Unsaid, &laptop)] {
        link(&mut w, n);
        let request: PairingId = IdGen::new().id(w.now);
        w.hub(Command::HubPairingRequested(PairingRequested { request: request.clone(), digest: digest(n), name: "Pixel 9".into(), os: String::new(), client: String::new(), public_key: digest(n + 0x10), review: false })).unwrap();
        let approved: DeviceId = made(&shown(&mut w, answered, Command::DeviceApprovePairing(OnPairing { request })).unwrap());
        assert_eq!(paired_by(&w, &approved).as_ref(), Some(by));
    }
}

/// With no other device of the time left, any puts it away, or it would stand
/// for good.
#[test]
fn the_notice_of_a_key_is_never_stuck() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    puts_away_every_way(&mut w, &laptop, &laptop);

    let phone = pair(&mut w, "Phone", 0x02);
    let (by_itself, by_a_newer, once_gone) = (told(&mut w, phone.as_str()), told(&mut w, phone.as_str()), told(&mut w, phone.as_str()));
    let tablet = pair(&mut w, "Tablet", 0x03);
    never_puts_away(&mut w, &Shown::Device(phone.clone()), &by_itself, ITS_OWN);
    from_device(&mut w, &laptop, revoke(&laptop)).unwrap();
    for (by, id) in [(&phone, &by_itself), (&tablet, &by_a_newer)] {
        let [dismiss, ..] = putting_away(&notice(&w, id));
        from_device(&mut w, by, dismiss).unwrap();
        assert!(notice(&w, id).past);
    }
    from_device(&mut w, &tablet, revoke(&phone)).unwrap();
    let [dismiss, ..] = putting_away(&notice(&w, &once_gone));
    from_device(&mut w, &tablet, dismiss).unwrap();
    assert!(notice(&w, &once_gone).past);
}

/// Another member neither puts it away, the device signed out or not, nor has
/// a screen of theirs count as one of the owner's.
#[test]
fn another_member_never_puts_away_the_notice_of_a_key() {
    let mut w = World::new();
    let (screen, reviewer) = reviewers_screen(&mut w);
    assert_ne!(reviewer, w.member());
    let (laptop, phone) = (pair(&mut w, "Laptop", 0x01), pair(&mut w, "Phone", 0x02));
    let id = told(&mut w, phone.as_str());
    for gone in [false, true] {
        if gone {
            from_device(&mut w, &laptop, revoke(&phone)).unwrap();
        }
        for sent in putting_away(&notice(&w, &id)) {
            let name = sent.name();
            for by in [Shown::Device(screen.id.clone()), Shown::Unsaid] {
                let mut envelope = w.envelope(reviewer.clone(), sent.clone());
                envelope.shown = by.clone();
                let refused = w.store.apply(&envelope, w.now).unwrap_err();
                assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("only the member whose device this is")), "{name} by {by:?}, signed out {gone}: {refused:?}");
                assert!(!notice(&w, &id).past, "{name}");
            }
        }
    }
    // Only the reviewer's screen is there beside it: the laptop's own to put away.
    puts_away_every_way(&mut w, &laptop, &laptop);
}

/// A key that names no device of the record keeps none of the member's from
/// it.
#[test]
fn a_notice_of_a_key_that_names_no_device_is_the_members_to_put_away() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", 0x01);
    pair(&mut w, "Phone", 0x02);
    for key in ["device-key:", "device-key::", "device-key::::", "device-key:dev_x", "device-key:dev_x:k1:1:00"] {
        let id: NoticeId = made(&w.ok(Actor::Hub, command("notice.post", json!({ "text": "A device's sign-in key was replaced", "key": key }))));
        let [dismiss, ..] = putting_away(&notice(&w, &id));
        from_device(&mut w, &laptop, dismiss).unwrap();
        assert!(notice(&w, &id).past, "{key}");
    }
}
