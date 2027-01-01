//! The Inbox notice that the key a device signs in with was replaced: which of
//! the member's devices put it away.

use crate::common;
use crate::new_device::{command, from_device, pair, putting_away, reviewers_screen, revoke, shown};

use common::*;
use pill_proto::*;
use pill_record::RecordStore;
use serde_json::json;

/// The hub's notice of `device`'s key replaced, as `tell_replaced` keys it:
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
                assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("only the member whose device signed in")), "{name} by {by:?}, signed out {gone}: {refused:?}");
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
