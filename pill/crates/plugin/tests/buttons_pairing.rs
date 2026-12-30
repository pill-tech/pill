//! Spec 2's buttons, edits, deletes and pairing at the host: buttons only
//! where the conversation has them and within their limits, edits and
//! deletes checked and paced as a send is, `pair_finish` read as
//! `{paired}` or with what pairing found out (the member's address
//! checked, a bad own address dropped), and a `self_only` channel that
//! writes to the member's address it was taught, changed in place without
//! its plugin started again.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_plugin::host::{allowed_buttons, allowed_delete, allowed_edit, allowed_send, paired_from, prepared, Host, Options, BUTTONS_MOST, BUTTON_ID_MOST, BUTTON_LABEL_MOST, PAIRED_LABEL_MOST, PAIRING_CODE_MOST};
use pill_plugin::manifest::{Address, Audience, ConversationKind, Feature, Manifest, Package, PartKind};
use pill_plugin::protocol::{code, Button, ConversationRef, Delete, Edit, Paired, Part, Send, Target};
use serde_json::{json, Value};

fn manifest(name: &str) -> Manifest {
    Package::open(&fixture(name)).unwrap().manifest
}

fn user(id: &str) -> Target {
    Target { kind: Address::UserId, address: id.into() }
}

fn phone(n: &str) -> Target {
    Target { kind: Address::Phone, address: n.into() }
}

fn button(id: &str, label: &str) -> Button {
    Button { id: id.into(), label: label.into() }
}

fn with_buttons(to: Target, buttons: Vec<Button>) -> Send {
    Send { buttons, ..Send::to(to, vec![Part::text("Yes or no?")]) }
}

fn edit(to: Target, id: &str, text: &str) -> Edit {
    Edit { to, conversation: None, id: id.into(), text: text.into(), buttons: Vec::new() }
}

fn delete(to: Target, id: &str) -> Delete {
    Delete { to, conversation: None, id: id.into() }
}

/// The spec 2 stand-in with buttons 1:1 only.
fn spec2_with_buttons() -> Manifest {
    let mut manifest = manifest("spec2");
    manifest.capabilities.features.direct.push(Feature::Buttons);
    manifest
}

#[test]
fn the_new_features_are_named_as_the_schema_names_them_and_a_spec1_plugin_has_none() {
    for (feature, name) in [(Feature::Buttons, "buttons"), (Feature::Edit, "edit"), (Feature::Delete, "delete")] {
        assert_eq!(feature.as_str(), name);
        assert_eq!(serde_json::to_value(feature).unwrap(), json!(name));
        assert_eq!(serde_json::from_value::<Feature>(json!(name)).unwrap(), feature);
        assert!(Feature::ALL.contains(&feature));
    }
    let chat = manifest("chat");
    assert!(chat.check(Some(&fixture("chat"))).is_empty(), "{:?}", chat.check(Some(&fixture("chat"))));
    for feature in [Feature::Buttons, Feature::Edit, Feature::Delete] {
        assert!(chat.capabilities.has(ConversationKind::Direct, feature));
        assert!(!manifest("texter").capabilities.has(ConversationKind::Direct, feature), "a spec-1 plugin names no {}", feature.as_str());
    }
    // A feature named twice is still refused.
    let mut twice = chat.clone();
    twice.capabilities.features.direct.push(Feature::Edit);
    assert!(twice.check(None).iter().any(|wrong| wrong.contains("lists a feature twice")));
}

#[test]
fn buttons_edits_and_deletes_are_spec_2s_and_buttons_and_edits_need_text() {
    let chat = manifest("chat");
    // Named by a spec-1 manifest: each refused.
    let old = Manifest { spec: 1, ..chat.clone() };
    let wrong = old.check(None);
    for feature in ["buttons", "edit", "delete"] {
        assert!(wrong.iter().any(|wrong| wrong.contains(&format!("names {feature}, which needs spec 2"))), "{feature}: {wrong:?}");
    }
    // A spec-2 one that sends no text: buttons and edits refused, a
    // delete is still one.
    let mut wordless = chat.clone();
    wordless.capabilities.send = vec![PartKind::Image];
    let wrong = wordless.check(None);
    for feature in ["buttons", "edit"] {
        assert!(wrong.iter().any(|wrong| wrong.contains(&format!("names {feature}, which needs text in capabilities.send"))), "{feature}: {wrong:?}");
    }
    assert!(!wrong.iter().any(|wrong| wrong.contains("names delete")), "{wrong:?}");
    let mut deletes_only = wordless.clone();
    deletes_only.capabilities.features.direct = vec![Feature::Delete];
    assert!(!deletes_only.check(None).iter().any(|wrong| wrong.contains("names delete")));
}

#[test]
fn buttons_go_only_where_the_conversation_has_them() {
    let chat = manifest("chat");
    let me = user("1001");
    allowed_send(&chat, Some(&me), &with_buttons(me.clone(), vec![button("yes", "Yes"), button("no", "No")])).unwrap();
    // Not declared: refused.
    let mut plain = chat.clone();
    plain.capabilities.features.direct.retain(|feature| *feature != Feature::Buttons);
    let refused = allowed_send(&plain, Some(&me), &with_buttons(me.clone(), vec![button("yes", "Yes")])).unwrap_err();
    assert!(refused.message.contains("does not do buttons in direct"), "{refused}");
    // 1:1 only on this one: a group's send with buttons is refused, a 1:1 is not.
    let spec2 = spec2_with_buttons();
    allowed_send(&spec2, None, &with_buttons(phone("+15550000002"), vec![button("yes", "Yes")])).unwrap();
    let to_group = Send {
        conversation: Some(ConversationRef { kind: ConversationKind::Group, key: "group:g-1".into() }),
        ..with_buttons(Target { kind: Address::GroupId, address: "group:g-1".into() }, vec![button("yes", "Yes")])
    };
    let refused = allowed_send(&spec2, None, &to_group).unwrap_err();
    assert!(refused.message.contains("buttons in group"), "{refused}");
    // A group's key alone, with no conversation named, is a group too.
    let refused = allowed_send(&spec2, None, &Send { conversation: None, ..to_group }).unwrap_err();
    assert!(refused.message.contains("buttons in group"), "{refused}");
    // Buttons go on a message, never on typing, a read receipt or a
    // reaction alone.
    let mut reacts = spec2.clone();
    reacts.capabilities.send.push(PartKind::Reaction);
    let reaction = Part { to: Some("m-1".into()), emoji: Some("👍".into()), ..Part::of(PartKind::Reaction) };
    let receipt = Part { to: Some("m-1".into()), ..Part::of(PartKind::ReadReceipt) };
    for alone in [Part::of(PartKind::Typing), receipt, reaction] {
        let kind = alone.kind;
        let send = Send { buttons: vec![button("yes", "Yes")], ..Send::to(phone("+15550000002"), vec![alone]) };
        let refused = allowed_send(&reacts, None, &send).unwrap_err();
        assert!(refused.message.contains("go on a message"), "{}: {refused}", kind.as_str());
    }
    // No buttons is no check at all, even where there are none.
    allowed_send(&plain, Some(&me), &Send::to(me.clone(), vec![Part::text("hi")])).unwrap();
}

#[test]
fn each_button_has_an_id_and_a_label_within_their_lengths_and_no_id_twice() {
    let chat = manifest("chat");
    let check = |buttons: Vec<Button>| allowed_buttons(&chat, ConversationKind::Direct, &buttons);
    let refused = |buttons: Vec<Button>| check(buttons).unwrap_err().message;
    assert!(refused(vec![button("", "Yes")]).contains("no id"));
    assert!(refused(vec![button("   ", "Yes")]).contains("no id"));
    assert!(refused(vec![button("yes", "")]).contains("no label"));
    assert!(refused(vec![button("yes", " \t ")]).contains("no label"));
    assert!(refused(vec![button("yes", "Yes"), button("yes", "Sure")]).contains("two buttons are yes"));
    assert!(refused(vec![button("yes", "Yes"), button(" yes ", "Sure")]).contains("two buttons are yes"), "ids are told apart trimmed");
    assert!(refused(vec![button("a\nb", "Yes")]).contains("control character"));
    // A label is on one line too: a tap comes back as it.
    assert!(refused(vec![button("yes", "A\nB")]).contains("label has a control character"));
    assert!(refused(vec![button("yes", "Yes\u{0}")]).contains("label has a control character"));
    assert!(refused(vec![button("yes", "Y\u{1b}es")]).contains("label has a control character"));
    // No label twice, trimmed and case aside (Unicode too): a tap names
    // one button.
    assert!(refused(vec![button("a", "Yes"), button("b", "yes")]).contains("two buttons say yes"));
    assert!(refused(vec![button("a", "Yes"), button("b", "  YES ")]).contains("two buttons say YES"));
    assert!(refused(vec![button("a", "Été"), button("b", "éTÉ")]).contains("two buttons say"));
    check(vec![button("a", "Yes"), button("b", "Yes!")]).unwrap();
    // Lengths: ids in bytes, labels in characters.
    check(vec![button(&"i".repeat(BUTTON_ID_MOST), &"l".repeat(BUTTON_LABEL_MOST))]).unwrap();
    assert!(refused(vec![button(&"i".repeat(BUTTON_ID_MOST + 1), "Yes")]).contains("over 64 bytes"));
    // 32 × é is 64 bytes: in; 33 is 66: out.
    check(vec![button(&"é".repeat(BUTTON_ID_MOST / 2), "Yes")]).unwrap();
    assert!(refused(vec![button(&"é".repeat(BUTTON_ID_MOST / 2 + 1), "Yes")]).contains("over 64 bytes"));
    // Measured as sent: trimmed.
    check(vec![button(&format!("  {}  ", "i".repeat(BUTTON_ID_MOST)), &format!(" {} ", "l".repeat(BUTTON_LABEL_MOST)))]).unwrap();
    check(vec![button("yes", &"é".repeat(BUTTON_LABEL_MOST))]).unwrap();
    assert!(refused(vec![button("yes", &"é".repeat(BUTTON_LABEL_MOST + 1))]).contains("over 64 characters"));
    // At most sixteen.
    let many = |n: usize| (0..n).map(|i| button(&format!("b{i}"), &format!("B{i}"))).collect::<Vec<_>>();
    check(many(BUTTONS_MOST)).unwrap();
    assert!(refused(many(BUTTONS_MOST + 1)).contains("17 buttons is over the 16"));
}

#[test]
fn a_spec1_plugin_gets_no_buttons() {
    let spec2 = spec2_with_buttons();
    let send = with_buttons(phone("+15550000002"), vec![button("yes", "Yes")]);
    assert_eq!(prepared(&spec2, 2, None, send.clone()).unwrap().buttons, send.buttons);
    assert!(prepared(&spec2, 1, None, send).unwrap().buttons.is_empty());
    // Sent as checked: trimmed.
    let padded = with_buttons(phone("+15550000002"), vec![button(" yes ", "\tYes ")]);
    assert_eq!(prepared(&spec2, 2, None, padded).unwrap().buttons, vec![button("yes", "Yes")]);
    // Written without them, as a spec-1 send always was.
    let written = serde_json::to_value(Send::to(phone("+15550000002"), vec![Part::text("hi")])).unwrap();
    assert!(written.get("buttons").is_none(), "{written}");
}

#[test]
fn an_edit_is_checked_as_a_send_is() {
    let chat = manifest("chat");
    let me = user("1001");
    allowed_edit(&chat, Some(&me), &edit(me.clone(), "m-1", "Changed.")).unwrap();
    allowed_edit(&chat, Some(&me), &Edit { buttons: vec![button("ok", "OK")], ..edit(me.clone(), "m-1", "Changed.") }).unwrap();
    let refused = |own: Option<&Target>, edit: Edit| allowed_edit(&chat, own, &edit).unwrap_err().message;
    assert!(refused(Some(&me), edit(me.clone(), " ", "Changed.")).contains("names no message"));
    assert!(refused(Some(&me), edit(me.clone(), "m-1", "  ")).contains("no words"));
    assert!(refused(Some(&me), edit(me.clone(), "m-1", &"x".repeat(51))).contains("51 characters is over"));
    assert!(refused(Some(&me), edit(user("not-a-number"), "m-1", "Changed.")).contains("user_id"));
    assert!(refused(Some(&me), edit(user("1002"), "m-1", "Changed.")).contains("only the member's own line"));
    assert!(refused(None, edit(me.clone(), "m-1", "Changed.")).contains("no member address yet"));
    assert!(refused(Some(&me), Edit { buttons: vec![button("ok", "OK"), button("ok", "Sure")], ..edit(me.clone(), "m-1", "Changed.") }).contains("two buttons"));
    let mut no_edits = chat.clone();
    no_edits.capabilities.features.direct.retain(|feature| *feature != Feature::Edit);
    assert!(allowed_edit(&no_edits, Some(&me), &edit(me.clone(), "m-1", "Changed.")).unwrap_err().message.contains("does not edit messages in direct"));
    // New buttons only where the conversation has them.
    let mut no_buttons = chat.clone();
    no_buttons.capabilities.features.direct.retain(|feature| *feature != Feature::Buttons);
    let with = Edit { buttons: vec![button("ok", "OK")], ..edit(me.clone(), "m-1", "Changed.") };
    assert!(allowed_edit(&no_buttons, Some(&me), &with).unwrap_err().message.contains("does not do buttons"));
}

#[test]
fn a_delete_is_checked_as_a_send_is() {
    let chat = manifest("chat");
    let me = user("1001");
    allowed_delete(&chat, Some(&me), &delete(me.clone(), "m-1")).unwrap();
    let refused = |own: Option<&Target>, delete: Delete| allowed_delete(&chat, own, &delete).unwrap_err().message;
    assert!(refused(Some(&me), delete(me.clone(), "")).contains("names no message"));
    assert!(refused(Some(&me), delete(user("1002"), "m-1")).contains("only the member's own line"));
    assert!(refused(None, delete(me.clone(), "m-1")).contains("no member address yet"));
    assert!(refused(Some(&me), delete(user("x"), "m-1")).contains("user_id"));
    let mut no_deletes = chat.clone();
    no_deletes.capabilities.features.direct.retain(|feature| *feature != Feature::Delete);
    assert!(allowed_delete(&no_deletes, Some(&me), &delete(me.clone(), "m-1")).unwrap_err().message.contains("does not delete messages in direct"));
}

#[test]
fn edits_and_deletes_follow_the_conversation_and_the_audience() {
    // A contacts channel with edits and deletes 1:1: nothing to a group,
    // whatever conversation it names.
    let mut contacts = manifest("spec2");
    contacts.capabilities.audience = Audience::Contacts;
    contacts.capabilities.conversations = vec![ConversationKind::Direct];
    contacts.capabilities.features.group.clear();
    contacts.capabilities.features.direct.extend([Feature::Edit, Feature::Delete]);
    let group = Target { kind: Address::GroupId, address: "group:g-1".into() };
    let direct = Some(ConversationRef { kind: ConversationKind::Direct, key: "group:g-1".into() });
    let refused = allowed_edit(&contacts, None, &Edit { conversation: direct.clone(), ..edit(group.clone(), "m-1", "Changed.") }).unwrap_err();
    assert!(refused.message.contains("never a 1:1"), "{refused}");
    let refused = allowed_delete(&contacts, None, &Delete { conversation: direct, ..delete(group.clone(), "m-1") }).unwrap_err();
    assert!(refused.message.contains("never a 1:1"), "{refused}");
    assert!(allowed_edit(&contacts, None, &edit(group.clone(), "m-1", "Changed.")).unwrap_err().message.contains("carries no group conversations"));
    allowed_edit(&contacts, None, &edit(phone("+15550000002"), "m-1", "Changed.")).unwrap();
    allowed_delete(&contacts, None, &delete(phone("+15550000002"), "m-1")).unwrap();
    // Groups with edits but no deletes there.
    let mut groups = manifest("spec2");
    groups.capabilities.features.group.push(Feature::Edit);
    allowed_edit(&groups, None, &edit(group.clone(), "m-1", "Changed.")).unwrap();
    assert!(allowed_delete(&groups, None, &delete(group, "m-1")).unwrap_err().message.contains("does not delete messages in group"));
}

#[test]
fn a_groups_address_named_as_a_1to1_never_gets_what_only_a_1to1_has() {
    // Buttons, edits and deletes 1:1 only, on a channel that carries groups.
    let mut spec2 = spec2_with_buttons();
    spec2.capabilities.features.direct.extend([Feature::Edit, Feature::Delete]);
    let group = Target { kind: Address::GroupId, address: "group:g-1".into() };
    let as_direct = Some(ConversationRef { kind: ConversationKind::Direct, key: "group:g-1".into() });
    let send = Send { conversation: as_direct.clone(), ..with_buttons(group.clone(), vec![button("yes", "Yes")]) };
    assert!(allowed_send(&spec2, None, &send).unwrap_err().message.contains("never a 1:1"));
    let plain = Send { conversation: as_direct.clone(), ..Send::to(group.clone(), vec![Part::text("hi")]) };
    assert!(prepared(&spec2, 2, None, plain).unwrap_err().message.contains("never a 1:1"));
    assert!(allowed_edit(&spec2, None, &Edit { conversation: as_direct.clone(), ..edit(group.clone(), "m-1", "Changed.") }).unwrap_err().message.contains("never a 1:1"));
    assert!(allowed_delete(&spec2, None, &Delete { conversation: as_direct, ..delete(group.clone(), "m-1") }).unwrap_err().message.contains("never a 1:1"));
    // Named as the group it is, or not named: a group's, so none of them.
    let as_group = Some(ConversationRef { kind: ConversationKind::Group, key: "group:g-1".into() });
    assert!(allowed_edit(&spec2, None, &Edit { conversation: as_group, ..edit(group.clone(), "m-1", "Changed.") }).unwrap_err().message.contains("does not edit messages in group"));
    assert!(allowed_delete(&spec2, None, &delete(group.clone(), "m-1")).unwrap_err().message.contains("does not delete messages in group"));
    // A group's plain words still go.
    allowed_send(&spec2, None, &Send::to(group, vec![Part::text("hi")])).unwrap();
}

#[test]
fn pair_finish_reads_the_old_answer_and_the_new_one_and_checks_each_address() {
    let chat = manifest("chat");
    assert_eq!(paired_from(&chat, json!({ "paired": true })).unwrap(), Paired { paired: true, ..Paired::default() });
    assert_eq!(paired_from(&chat, json!({ "paired": false })).unwrap(), Paired::default());
    assert_eq!(paired_from(&chat, json!({})).unwrap(), Paired::default(), "nothing said is not paired");
    assert_eq!(paired_from(&chat, Value::Null).unwrap(), Paired::default(), "not an object is not paired");
    assert_eq!(paired_from(&chat, json!(true)).unwrap(), Paired::default());
    let full = paired_from(
        &chat,
        json!({ "paired": true, "member_address": { "kind": "user_id", "address": "1001" }, "own_address": { "kind": "user_id", "address": "777" }, "label": "Sam Example\n(@sam)" }),
    )
    .unwrap();
    assert_eq!(full, Paired { paired: true, member_address: Some(user("1001")), own_address: Some(user("777")), label: Some("Sam Example(@sam)".into()), ..Paired::default() });
    // Not paired, a void link says why, on one line, and nothing else; an
    // answer that is not paired and not void says nothing either.
    let voided = paired_from(&chat, json!({ "paired": false, "voided": true, "reason": "used in a\ngroup", "member_address": { "kind": "user_id", "address": "1001" }, "chat_url": "javascript:x" })).unwrap();
    assert_eq!(voided, Paired { voided: true, reason: Some("used in agroup".into()), ..Paired::default() });
    assert_eq!(paired_from(&chat, json!({ "paired": false, "reason": "why" })).unwrap(), Paired::default());
    // Written back without what it does not have.
    assert_eq!(serde_json::to_value(Paired { paired: true, ..Paired::default() }).unwrap(), json!({ "paired": true }));
    // A bogus address from a buggy plugin is refused, never kept.
    let wrong = |answer: Value| paired_from(&chat, answer).unwrap_err().message;
    assert!(wrong(json!({ "paired": true, "member_address": { "kind": "user_id", "address": "@someone" } })).contains("member's address"));
    assert!(wrong(json!({ "paired": true, "member_address": { "kind": "phone", "address": "+15550000001" } })).contains("member's address"));
    assert!(wrong(json!({ "paired": "yes" })).contains("not one"));
    // An own address that is not one of its (a bot's @username where it
    // uses user ids) is dropped; the member it found is kept.
    let bot = paired_from(&chat, json!({ "paired": true, "member_address": { "kind": "user_id", "address": "1001" }, "own_address": { "kind": "username", "address": "@pill_bot" } })).unwrap();
    assert_eq!(bot, Paired { paired: true, member_address: Some(user("1001")), ..Paired::default() });
    let bot = paired_from(&chat, json!({ "paired": true, "own_address": { "kind": "user_id", "address": "nope" } })).unwrap();
    assert_eq!(bot, Paired { paired: true, ..Paired::default() });
    // Not paired: it found nothing, whatever it says, bogus or not.
    let not = json!({ "paired": false, "member_address": { "kind": "user_id", "address": "@someone" }, "own_address": { "kind": "user_id", "address": "777" }, "label": "Sam" });
    assert_eq!(paired_from(&chat, not).unwrap(), Paired::default());
    // A member is a person, never a group.
    let spec2 = manifest("spec2");
    assert!(paired_from(&spec2, json!({ "paired": true, "member_address": { "kind": "group_id", "address": "group:g-1" } })).unwrap_err().message.contains("never a group"));
    // A blank label is none; a long one is cut, with no control characters.
    assert_eq!(paired_from(&chat, json!({ "paired": true, "label": " \n " })).unwrap().label, None);
    let long = format!("Sam\u{7}\u{1b}{}", "x".repeat(300));
    let label = paired_from(&chat, json!({ "paired": true, "label": long })).unwrap().label.unwrap();
    assert_eq!(label.chars().count(), PAIRED_LABEL_MOST);
    assert!(label.starts_with("Samxxx") && !label.chars().any(char::is_control), "{label:?}");
}

fn quick() -> Options {
    Options { built_in_programs: vec![programs()], pace_per_char: Duration::ZERO, pace_least: Duration::from_millis(1), pace_most: Duration::from_millis(1), check_every: None, ..Options::default() }
}

fn calls(folder: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(folder.join("calls.jsonl")).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_self_only_channel_writes_to_the_member_pairing_found_and_follows_a_new_one_without_starting_again() {
    let data = scratch("chat-member");
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), quick());
    let channel = spec("chat", &fixture("chat"), &data);
    let folder = channel.data_dir.clone();
    host.start(channel.clone()).await.unwrap();
    let text = |to: &str| Send::to(user(to), vec![Part::text("hello")]);

    // No member yet, and no line of its own: nothing goes.
    let refused = host.send("chat", text("1001")).await.unwrap_err();
    assert!(refused.message.contains("no member address yet"), "{refused}");
    assert!(!host.resolve("chat", user("1001")).await.unwrap().reachable);
    assert!(host.edit("chat", edit(user("1001"), "m-1", "Changed.")).await.is_err());
    assert!(calls(&folder).is_empty(), "nothing reached the plugin");

    // Pairing: a link with a code beside it, then the member it found.
    let pairing = host.pair_start("chat").await.unwrap();
    assert_eq!((pairing.kind.as_str(), pairing.code.as_deref()), ("link", Some("/start t-1")));
    assert_eq!(host.pair_finish("chat").await.unwrap(), Paired { paired: true, ..Paired::default() }, "the old answer still reads");
    assert_eq!(host.member_address("chat"), None);
    std::fs::write(folder.join("paired.json"), json!({ "paired": true, "member_address": { "kind": "user_id", "address": "1001" }, "label": "Sam Example (@sam)" }).to_string()).unwrap();
    let paired = host.pair_finish("chat").await.unwrap();
    assert_eq!((paired.member_address.clone(), paired.label.as_deref()), (Some(user("1001")), Some("Sam Example (@sam)")));
    // Only given back: the caller keeps it first, then teaches it.
    assert_eq!(host.member_address("chat"), None);
    host.set_member_address("chat", paired.member_address).unwrap();
    assert_eq!(host.member_address("chat"), Some(user("1001")));
    let process = host.process("chat").unwrap();

    // Now it writes there, with buttons, and edits and deletes there.
    let id = host.send("chat", with_buttons(user("1001"), vec![button(" yes ", "Yes "), button("no", "\tNo")])).await.unwrap();
    assert!(host.resolve("chat", user("1001")).await.unwrap().reachable);
    assert!(host.send("chat", text("1002")).await.unwrap_err().message.contains("only the member's own line"));
    host.edit("chat", Edit { buttons: vec![button(" done", "Done  ")], ..edit(user("1001"), &id, "Changed.") }).await.unwrap();
    host.delete("chat", delete(user("1001"), &id)).await.unwrap();
    assert!(host.delete("chat", delete(user("1002"), &id)).await.unwrap_err().message.contains("only the member's own line"));
    let seen = calls(&folder);
    let methods: Vec<&str> = seen.iter().map(|call| call["method"].as_str().unwrap()).collect();
    assert_eq!(methods, vec!["send", "edit", "delete"]);
    // Ids and labels go trimmed, as they were checked.
    assert_eq!(seen[0]["params"]["buttons"], json!([{ "id": "yes", "label": "Yes" }, { "id": "no", "label": "No" }]));
    assert_eq!((seen[1]["params"]["id"].as_str(), seen[1]["params"]["text"].as_str()), (Some(id.as_str()), Some("Changed.")));
    assert_eq!(seen[1]["params"]["buttons"], json!([{ "id": "done", "label": "Done" }]));
    assert_eq!(seen[2]["params"], json!({ "to": { "kind": "user_id", "address": "1001" }, "id": id }));

    // The member's id changes: the new one at once, the old one no more,
    // and the plugin was never started again.
    host.set_member_address("chat", Some(user("2002"))).unwrap();
    assert!(host.send("chat", text("1001")).await.unwrap_err().message.contains("only the member's own line"));
    host.send("chat", text("2002")).await.unwrap();
    assert!(host.resolve("chat", user("2002")).await.unwrap().reachable);
    assert!(Arc::ptr_eq(&process, &host.process("chat").unwrap()), "the plugin was started again");
    // One that is not an address of its, or a group's, is refused and the
    // one it had kept.
    assert!(host.set_member_address("chat", Some(user("abc"))).is_err());
    assert!(host.set_member_address("chat", Some(Target { kind: Address::GroupId, address: "1".into() })).is_err());
    assert_eq!(host.member_address("chat"), Some(user("2002")));
    // A bogus one from pairing is refused too, and changes nothing.
    std::fs::write(folder.join("paired.json"), json!({ "paired": true, "member_address": { "kind": "user_id", "address": "@evil" } }).to_string()).unwrap();
    assert!(host.pair_finish("chat").await.is_err());
    assert_eq!(host.member_address("chat"), Some(user("2002")));
    // Not paired: what it says it found is not kept.
    std::fs::write(folder.join("paired.json"), json!({ "paired": false, "member_address": { "kind": "user_id", "address": "3003" } }).to_string()).unwrap();
    assert!(!host.pair_finish("chat").await.unwrap().paired);
    assert_eq!(host.member_address("chat"), Some(user("2002")));
    // A plugin that does not know `pair_cancel` has nothing to void: done.
    host.pair_cancel("chat").await.unwrap();

    // Started again (as after a crash): the member is kept.
    host.start(channel).await.unwrap();
    assert_eq!(host.member_address("chat"), Some(user("2002")));
    host.send("chat", text("2002")).await.unwrap();

    // Forgotten: nothing goes again.
    host.set_member_address("chat", None).unwrap();
    assert!(host.send("chat", text("2002")).await.unwrap_err().message.contains("no member address yet"));

    // Stopped: it is gone, and none is set on a channel not running.
    host.set_member_address("chat", Some(user("2002"))).unwrap();
    host.stop("chat").await;
    assert_eq!(host.member_address("chat"), None);
    assert!(host.set_member_address("chat", Some(user("2002"))).is_err());
    assert_eq!(host.member_address("chat"), None);
    // Nor does anything go on it: it passes, never a refusal for good.
    let stopped = host.send("chat", text("2002")).await.unwrap_err();
    assert!(stopped.code == code::NOT_RUNNING && !stopped.is_final(), "{stopped:?}");
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_member_address_comes_before_the_channels_own_line() {
    let data = scratch("chat-own");
    let host = Host::new(Arc::new(StandInBook::default()), quick());
    let mut channel = spec("chat", &fixture("chat"), &data);
    channel.own_address = Some(user("1001"));
    host.start(channel).await.unwrap();
    // Its own line, while it has no member.
    host.send("chat", Send::to(user("1001"), vec![Part::text("hi")])).await.unwrap();
    host.set_member_address("chat", Some(user("2002"))).unwrap();
    assert!(host.send("chat", Send::to(user("1001"), vec![Part::text("hi")])).await.is_err());
    host.send("chat", Send::to(user("2002"), vec![Part::text("hi")])).await.unwrap();
    // Forgotten: its own line again.
    host.set_member_address("chat", None).unwrap();
    host.send("chat", Send::to(user("1001"), vec![Part::text("hi")])).await.unwrap();
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spec1_plugin_is_never_asked_to_edit_or_delete() {
    let data = scratch("chat-spec1");
    let host = Host::new(Arc::new(StandInBook::default()), quick());
    host.start(spec("texter", &fixture("texter"), &data)).await.unwrap();
    let to = Target { kind: Address::Username, address: "@someone".into() };
    assert!(host.edit("texter", edit(to.clone(), "m-1", "Changed.")).await.unwrap_err().message.contains("protocol 1"));
    assert!(host.delete("texter", delete(to.clone(), "m-1")).await.unwrap_err().message.contains("protocol 1"));
    assert!(host.send("texter", with_buttons(to, vec![button("yes", "Yes")])).await.unwrap_err().message.contains("does not do buttons"));
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_conformance_test_sends_buttons_and_edits_and_deletes_where_declared() {
    let report = pill_plugin::conformance::run(&fixture("chat"), pill_plugin::conformance::Options::default()).await;
    eprint!("{}", report.text());
    assert!(report.passed(), "{:?}", report.failed());
    let names: Vec<&str> = report.checks.iter().map(|check| check.name.as_str()).collect();
    for wanted in ["sends buttons", "edits a message", "deletes a message", "starts pairing"] {
        assert!(names.contains(&wanted), "{wanted} was not checked: {names:?}");
    }
    let pairing = report.checks.iter().find(|check| check.name == "starts pairing").unwrap();
    assert!(pairing.detail.contains("with a code beside it"), "{pairing:?}");
}

/// A plugin's name is held to what the hub attaches one under, said in plain
/// text where it fails, and the rest is checked all the same. The hub, which
/// checks the name itself (it may attach one under another), asks for none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_conformance_test_refuses_a_name_the_hub_would() {
    use pill_plugin::conformance::{run, Options};
    const CHECK: &str = "its name is plain text";
    for (at, (name, why)) in [("Chat\u{202E}ti\nforged", "Chat\\u{202e}ti\\u{a}forged: the plugin's name holds a control or invisible character"), ("\u{200D}", "\\u{200d}: the plugin's name shows nothing"), ("\u{2800}", "\\u{2800}: the plugin's name shows nothing")].into_iter().enumerate() {
        let dir = scratch(&format!("conformance-name-{at}"));
        let package = chat_copy(&dir, |m| m["name"] = json!(name));
        let report = run(&package, Options::default()).await;
        assert_eq!(report.failed(), [CHECK], "{}", report.text());
        assert!(!report.passed());
        let check = report.checks.iter().find(|check| check.name == CHECK).unwrap();
        assert!(check.detail.contains(why), "{check:?}");
        assert!(!report.text().contains(['\u{202E}', '\u{200D}', '\u{2800}']) && report.text().contains("starts and takes configure"), "{}", report.text());
        let report = run(&package, Options { name_checked: true, ..Options::default() }).await;
        assert!(report.passed() && !report.checks.iter().any(|check| check.name == CHECK), "{}", report.text());
        let _ = std::fs::remove_dir_all(&dir);
    }
    let report = run(&fixture("chat"), Options::default()).await;
    assert!(report.checks.iter().any(|check| check.name == CHECK && check.ok), "{}", report.text());
}

/// The `chat` fixture copied into `dir`, its manifest changed by `change`.
fn chat_copy(dir: &std::path::Path, change: impl FnOnce(&mut Value)) -> std::path::PathBuf {
    let package = dir.join("package");
    std::fs::create_dir_all(&package).unwrap();
    for entry in std::fs::read_dir(fixture("chat")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), package.join(entry.file_name())).unwrap();
    }
    rewrite(&package, change);
    package
}

fn rewrite(package: &std::path::Path, change: impl FnOnce(&mut Value)) {
    let path = package.join("pill-plugin.json");
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    change(&mut manifest);
    std::fs::write(&path, manifest.to_string()).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn started_again_with_a_manifest_that_no_longer_takes_the_member_its_address_is_forgotten() {
    let data = scratch("chat-new-manifest");
    let package = chat_copy(&data, |_| {});
    let host = Host::new(Arc::new(StandInBook::default()), quick());
    let channel = spec("chat", &package, &data);
    host.start(channel.clone()).await.unwrap();
    host.set_member_address("chat", Some(user("1001"))).unwrap();
    host.send("chat", Send::to(user("1001"), vec![Part::text("hi")])).await.unwrap();
    // Its user ids are five digits and more now: 1001 is not one.
    rewrite(&package, |manifest| {
        manifest["capabilities"]["addresses"] = json!([{ "kind": "user_id", "pattern": "[1-9][0-9]{4,14}", "example": "10001" }]);
    });
    host.start(channel).await.unwrap();
    assert_eq!(host.member_address("chat"), None);
    // 1001 is not one of its addresses now; one that is reaches no member.
    assert!(host.send("chat", Send::to(user("1001"), vec![Part::text("hi")])).await.unwrap_err().message.contains("is not a user_id address"));
    let refused = host.send("chat", Send::to(user("10001"), vec![Part::text("hi")])).await.unwrap_err();
    assert!(refused.message.contains("has no member address yet: pair it or set its line"), "{refused}");
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn edits_and_deletes_count_toward_the_channels_messages_a_minute() {
    let data = scratch("chat-paced");
    let package = chat_copy(&data, |manifest| {
        manifest["capabilities"]["limits"] = json!({ "text_length": 50, "per_minute": 3, "burst_per_second": 1 });
    });
    let host = Host::new(Arc::new(StandInBook::default()), quick());
    host.start(spec("chat", &package, &data)).await.unwrap();
    host.set_member_address("chat", Some(user("1001"))).unwrap();
    let started = std::time::Instant::now();
    let id = host.send("chat", Send::to(user("1001"), vec![Part::text("hi")])).await.unwrap();
    host.edit("chat", edit(user("1001"), &id, "Changed.")).await.unwrap();
    host.delete("chat", delete(user("1001"), &id)).await.unwrap();
    // One a second: the edit and the delete each waited for theirs.
    assert!(started.elapsed() >= Duration::from_millis(1900), "{:?}", started.elapsed());
    // Three in the minute: a fourth of any of them is refused.
    for refused in [
        host.send("chat", Send::to(user("1001"), vec![Part::text("hi")])).await.unwrap_err(),
        host.edit("chat", edit(user("1001"), &id, "Again.")).await.unwrap_err(),
        host.delete("chat", delete(user("1001"), &id)).await.unwrap_err(),
    ] {
        assert!(refused.message.contains("at most 3 messages a minute"), "{refused}");
        // It passes, and says when: never a refusal for good.
        assert!(refused.code == code::RATE_LIMITED && !refused.is_final(), "{refused:?}");
        let wait = refused.data.as_ref().and_then(|data| data["retry_after_ms"].as_u64()).expect("when to try again");
        assert!((1..=60_000).contains(&wait), "{wait}");
    }
    assert_eq!(calls(&data.join("chat")).len(), 3);
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_edit_or_delete_is_passed_back_and_has_the_plugin_asked_how_it_is_at_once() {
    let data = scratch("chat-refused");
    let book = Arc::new(StandInBook::default());
    // Its next ask is far off: only a failure brings it forward.
    let every = Duration::from_secs(600);
    let host = Host::new(book.clone(), Options { check_every: Some(every), ..quick() });
    host.start(spec("chat", &fixture("chat"), &data)).await.unwrap();
    host.set_member_address("chat", Some(user("1001"))).unwrap();
    assert_eq!(book.health().len(), 1, "asked once, at start: {:?}", book.health());
    host.edit("chat", edit(user("1001"), "m-1", "Changed.")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(book.health().len(), 1, "an edit that went asks nothing: {:?}", book.health());

    let refused = host.edit("chat", edit(user("1001"), "m-1", "fail")).await.unwrap_err();
    assert!(refused.message.contains("would not edit it"), "{refused}");
    until("asked again after the edit", || (book.health().len() == 2).then_some(())).await;
    let refused = host.delete("chat", delete(user("1001"), "fail")).await.unwrap_err();
    assert!(refused.message.contains("would not delete it"), "{refused}");
    until("asked again after the delete", || (book.health().len() == 3).then_some(())).await;
    host.stop_all().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pairing_code_is_shown_short_on_one_line_and_a_blank_one_is_none() {
    let data = scratch("chat-code");
    let host = Host::new(Arc::new(StandInBook::default()), quick());
    let channel = spec("chat", &fixture("chat"), &data);
    let folder = channel.data_dir.clone();
    host.start(channel).await.unwrap();
    let show = |code: &str| json!({ "show": { "kind": "link", "value": "https://bot.invalid/start?token=t-2", "code": code } }).to_string();

    std::fs::write(folder.join("pairing.json"), show(" \n\t ")).unwrap();
    assert_eq!(host.pair_start("chat").await.unwrap().code, None, "blank");
    std::fs::write(folder.join("pairing.json"), show("\u{7}\n\u{1b}")).unwrap();
    assert_eq!(host.pair_start("chat").await.unwrap().code, None, "nothing but control characters");
    std::fs::write(folder.join("pairing.json"), show("/start\u{7} t-2\n")).unwrap();
    assert_eq!(host.pair_start("chat").await.unwrap().code.as_deref(), Some("/start t-2"));
    std::fs::write(folder.join("pairing.json"), show(&format!("/start {}", "t".repeat(400)))).unwrap();
    assert_eq!(host.pair_start("chat").await.unwrap().code.unwrap().chars().count(), PAIRING_CODE_MOST);
    host.stop_all().await;
}

/// A reply's buttons go on the last message it goes out as, never the
/// ones before; buttons it may not carry are refused before anything goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replys_buttons_go_on_its_last_message_alone() {
    use pill_plugin::host::Reply;
    use pill_plugin::style::{Preset, Style};
    let data = scratch("chat-reply-buttons");
    let host = Host::new(Arc::new(StandInBook::default()), quick());
    let channel = spec("chat", &fixture("chat"), &data);
    let folder = channel.data_dir.clone();
    host.start(channel).await.unwrap();
    host.set_member_address("chat", Some(user("1001"))).unwrap();
    let style = Style::preset(Preset::Texting);
    let messages = vec!["One.".to_owned(), "Two?".to_owned()];
    let ids = host.reply_full("chat", Reply { buttons: vec![button("c0", "Yes"), button("c1", "No")], ..Reply::new(user("1001"), &messages, &style) }).await.unwrap();
    assert_eq!(ids.len(), 2);
    let sends: Vec<Value> = calls(&folder).into_iter().filter(|call| call["method"] == "send").collect();
    assert_eq!(sends.len(), 2, "{sends:?}");
    assert!(sends[0]["params"].get("buttons").is_none(), "{:?}", sends[0]);
    assert_eq!(sends[1]["params"]["buttons"], json!([{ "id": "c0", "label": "Yes" }, { "id": "c1", "label": "No" }]));
    let twice = host.reply_full("chat", Reply { buttons: vec![button("c0", "Yes"), button("c1", "yes")], ..Reply::new(user("1001"), &messages, &style) }).await.unwrap_err();
    assert!(twice.sent.is_empty() && twice.error.message.contains("two buttons say"), "{:?}", twice.error);
    assert_eq!(calls(&folder).into_iter().filter(|call| call["method"] == "send").count(), 2, "nothing more went");
    host.stop_all().await;
}
