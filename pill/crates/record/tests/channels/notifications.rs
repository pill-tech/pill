//! Notifications as the record keeps them: a member's own choices on his
//! member row (`member.set_notification_prefs`, a patch, his alone), a
//! project's *Can notify you* (`project.set_notifications`), a device's push
//! registration (`device.set_push_meta` for the member's switch,
//! `hub.device_push` for the hub's registration: never a token or a key),
//! and a test asked for (`notifications.test`).
//!
//! Run with `cargo test -p pill-record --test channels notifications::`.

use crate::common;

use std::collections::BTreeMap;

use common::*;
use pill_proto::notifications::*;
use pill_proto::*;
use serde_json::json;

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn me(w: &World) -> Member {
    w.store.find::<Member>(w.owner.as_str()).unwrap().expect("the owner's row")
}

fn phone(w: &mut World) -> DeviceId {
    let id = DeviceId::parse("dev_01JD0000000000000000000015").unwrap();
    w.ok(w.member(), command("device.pair", json!({ "id": id, "name": "A phone", "public_key": format!("sha256:{}", "ab".repeat(32)) })));
    id
}

fn meta(key: &str) -> DevicePushMeta {
    DevicePushMeta { provider: PushProvider::Apns, environment: PushEnvironment::Production, push_key_id: key.into(), registered_at: START, enabled: true }
}

#[test]
fn a_member_sets_his_own_choices_as_a_patch_and_back_to_none() {
    let mut w = World::new();
    assert_eq!(me(&w).notification_prefs, None, "every default");
    let done = w.ok(w.member(), command("member.set_notification_prefs", json!({ "categories": { "task_done": true } })));
    assert_eq!(events_of(&done.events, EventKind::MemberNotificationPrefsSet).len(), 1);
    w.ok(
        w.member(),
        command("member.set_notification_prefs", json!({ "quiet_hours": { "start_minute": 1320, "end_minute": 420, "timezone": "Asia/Dubai", "allow_blocking_asks": true } })),
    );
    let kept = me(&w).notification_prefs.unwrap();
    assert!(kept.category_on(NotificationCategory::TaskDone), "the first patch is kept");
    assert_eq!(kept.quiet_hours.as_ref().unwrap().start_minute, 1320);
    // The same again changes nothing and writes nothing.
    let same = w.ok(w.member(), command("member.set_notification_prefs", json!({ "categories": { "task_done": true } })));
    assert!(events_of(&same.events, EventKind::MemberNotificationPrefsSet).is_empty());
    // Refused: a minute past the day, an unknown category.
    assert!(matches!(w.refused(w.member(), command("member.set_notification_prefs", json!({ "quiet_hours": { "start_minute": 1440, "end_minute": 0 } }))), Rejected::Invalid { .. }));
    assert!(serde_json::from_value::<Command>(json!({ "name": "member.set_notification_prefs", "args": { "categories": { "calendar": true } } })).is_err());
    // A zone the time zone database does not know is refused, not read as UTC.
    assert!(matches!(
        w.refused(w.member(), command("member.set_notification_prefs", json!({ "quiet_hours": { "start_minute": 1320, "end_minute": 420, "timezone": "Asia/Dubia" } }))),
        Rejected::Invalid { .. }
    ));
    // Back to the defaults: nothing kept.
    w.ok(
        w.member(),
        command("member.set_notification_prefs", json!({ "categories": { "task_done": false }, "quiet_hours": { "enabled": false, "start_minute": 0, "end_minute": 0 } })),
    );
    assert_eq!(me(&w).notification_prefs, None);
}

#[test]
fn only_a_member_sets_notification_choices_never_a_thread() {
    let mut w = World::new();
    let thread = w.thread(None, "Worker");
    let project = w.project("Atlas");
    for (name, args) in [
        ("member.set_notification_prefs", json!({ "enabled": false })),
        ("project.set_notifications", json!({ "project": project, "can_notify": false })),
        ("notifications.test", json!({})),
    ] {
        // A thread's tool since TP-3: an idle thread (no word of the
        // member's) asks him, never applies it (on his direct word it
        // would, `15a35edd89`).
        let applied = w.ok(World::agent(&thread), command(name, args));
        assert!(matches!(applied.output, Output::Raised { .. }), "{name}: {:?}", applied.output);
    }
    // Asked, so nothing kept until the member says yes.
    assert_eq!(me(&w).notification_prefs, None, "the member's choices are untouched");
    let atlas = w.store.find::<Project>(project.as_str()).unwrap().unwrap();
    assert_eq!(atlas.settings.notifications, None, "Atlas's *Can notify you* is untouched");
}

#[test]
fn a_project_can_notify_until_the_member_says_not() {
    let mut w = World::new();
    let project = w.project("Atlas");
    let row = |w: &World| w.store.find::<Project>(project.as_str()).unwrap().unwrap();
    assert_eq!(row(&w).settings.notifications, None);
    let done = w.ok(w.member(), command("project.set_notifications", json!({ "project": project, "agent_pings_enabled": false })));
    assert_eq!(events_of(&done.events, EventKind::ProjectNotificationsSet).len(), 1);
    assert_eq!(row(&w).settings.notifications, Some(ProjectNotificationPolicy { can_notify: true, agent_pings_enabled: false }));
    w.ok(w.member(), command("project.set_notifications", json!({ "project": project, "can_notify": false })));
    assert_eq!(row(&w).settings.notifications, Some(ProjectNotificationPolicy { can_notify: false, agent_pings_enabled: false }));
    w.ok(w.member(), command("project.set_notifications", json!({ "project": project, "can_notify": true, "agent_pings_enabled": true })));
    assert_eq!(row(&w).settings.notifications, None, "both on again: nothing kept");
    // A project's settings written before it read with none.
    let settings: ProjectSettings = serde_json::from_value(json!({})).unwrap();
    assert_eq!(settings.notifications, None);
}

/// The assistant's In-app chat is Home's alone: a project's override of it
/// is refused whole, the member's choices left as they were.
#[test]
fn a_project_never_overrides_the_assistants_chat() {
    let mut w = World::new();
    let project = w.project("Atlas");
    w.ok(w.member(), command("member.set_notification_prefs", json!({ "categories": { "task_done": true } })));
    let before = me(&w).notification_prefs;
    let refused = w.refused(
        w.member(),
        command("member.set_notification_prefs", json!({ "enabled": false, "project_overrides": { project.as_str(): { "categories": { "agent_pings": false, "in_app_assistant": false } } } })),
    );
    assert!(matches!(&refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(me(&w).notification_prefs, before, "nothing of it kept");
    // The project's other choices are its own as ever.
    w.ok(w.member(), command("member.set_notification_prefs", json!({ "project_overrides": { project.as_str(): { "categories": { "agent_pings": false } } } })));
    assert_eq!(me(&w).notification_prefs.unwrap().project_overrides.len(), 1);
}

#[test]
fn the_hub_keeps_a_registration_the_member_switches_it_and_no_token_is_ever_kept() {
    let mut w = World::new();
    let device = phone(&mut w);
    let row = |w: &World| w.store.find::<Device>(device.as_str()).unwrap().unwrap();
    // The member never says what a registration is.
    assert!(matches!(
        w.refused(w.member(), Command::DeviceSetPushMeta(DeviceSetPushMeta { device: device.clone(), meta: Some(meta("0123456789abcdef")), enabled: None, clear: false })),
        Rejected::Invalid { .. }
    ));
    // Nor does it switch a registration that is not there.
    assert!(matches!(w.refused(w.member(), Command::DeviceSetPushMeta(DeviceSetPushMeta { device: device.clone(), meta: None, enabled: Some(false), clear: false })), Rejected::Invalid { .. }));
    // A key id that is no digest's is refused.
    assert!(w.hub(Command::HubDevicePush(DeviceSetPushMeta { device: device.clone(), meta: Some(meta("not-hex")), enabled: None, clear: false })).is_err());
    let kept = w.hub(Command::HubDevicePush(DeviceSetPushMeta { device: device.clone(), meta: Some(meta("0123456789abcdef")), enabled: None, clear: false })).unwrap();
    let said = &events_of(&kept.events, EventKind::DevicePushMetaSet)[0].detail;
    assert_eq!(said, &json!({ "provider": "apns", "environment": "production", "enabled": true }), "what it is, never a token or a key");
    assert_eq!(row(&w).push, Some(meta("0123456789abcdef")));
    // The member turns its pushes off, then lets it go.
    w.ok(w.member(), Command::DeviceSetPushMeta(DeviceSetPushMeta { device: device.clone(), meta: None, enabled: Some(false), clear: false }));
    assert!(!row(&w).push.unwrap().enabled);
    w.ok(w.member(), Command::DeviceSetPushMeta(DeviceSetPushMeta { device: device.clone(), meta: None, enabled: None, clear: true }));
    assert_eq!(row(&w).push, None);
    // Only a member is refused the hub's own.
    assert!(matches!(
        w.refused(w.member(), Command::HubDevicePush(DeviceSetPushMeta { device: device.clone(), meta: Some(meta("0123456789abcdef")), enabled: None, clear: false })),
        Rejected::HubOnly { .. }
    ));
    // A revoked device registers for nothing.
    w.ok(w.member(), command("device.revoke", json!({ "device": device })));
    assert!(w.hub(Command::HubDevicePush(DeviceSetPushMeta { device: device.clone(), meta: Some(meta("0123456789abcdef")), enabled: None, clear: false })).is_err());
    // A device row an older hub wrote reads with none.
    let old: Device = serde_json::from_value(json!({ "id": device, "name": "A phone", "public_key": "sha256:00", "rev": 1, "created_rev": 1 })).unwrap();
    assert_eq!(old.push, None);
}

#[test]
fn a_test_is_asked_by_the_member_for_his_own_devices() {
    let mut w = World::new();
    let done = w.ok(w.member(), command("notifications.test", json!({})));
    let asked = events_of(&done.events, EventKind::NotificationsTestAsked);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].row.id, w.owner.as_str());
}

#[test]
fn the_choices_sync_with_the_member_row_whole() {
    let mut w = World::new();
    let device = phone(&mut w);
    w.ok(
        w.member(),
        command(
            "member.set_notification_prefs",
            json!({ "device_overrides": { device.as_str(): { "categories": { "thread_done": false } } }, "suppress_when_focused_elsewhere": false }),
        ),
    );
    let wire = serde_json::to_value(me(&w)).unwrap();
    assert_eq!(wire["notification_prefs"]["device_overrides"][device.as_str()], json!({ "categories": { "thread_done": false } }));
    assert_eq!(wire["notification_prefs"]["suppress_when_focused_elsewhere"], json!(false));
    let kept = me(&w).notification_prefs.unwrap();
    assert_eq!(kept.device_overrides[&device].categories, BTreeMap::from([(NotificationCategory::ThreadDone, false)]));
}

/// In-app and push apart: each channel's choices kept on the member and on
/// a device, emptied blocks let go, the Off preset a device's switch alone,
/// and what a member sends strict.
#[test]
fn in_app_and_push_are_kept_apart_and_let_go_when_emptied() {
    let mut w = World::new();
    let dev = phone(&mut w);
    let off = serde_json::to_value(DevicePreset::Off.choices().unwrap()).unwrap();
    w.ok(
        w.member(),
        command(
            "member.set_notification_prefs",
            json!({
                "in_app": { "categories": { "inbox_asks_blocking": true, "agent_pings": false } },
                "push": { "categories": { "inbox_asks_nonblocking": true } },
                "device_overrides": { dev.as_str(): off }
            }),
        ),
    );
    let kept = me(&w).notification_prefs.unwrap();
    assert!(!kept.category_on_for(None, None, NotificationChannel::InApp, NotificationCategory::AgentPings));
    assert!(kept.category_on_for(None, None, NotificationChannel::Push, NotificationCategory::InboxAsksNonBlocking));
    assert!(!kept.category_on_for(None, None, NotificationChannel::InApp, NotificationCategory::InboxAsksNonBlocking), "push's choice alone");
    assert_eq!(kept.device_overrides[&dev], DeviceNotificationPrefs { enabled: Some(false), ..Default::default() });
    // Merged: one category let go, the other kept.
    w.ok(w.member(), command("member.set_notification_prefs", json!({ "in_app": { "categories": { "agent_pings": null } } })));
    let kept = me(&w).notification_prefs.unwrap();
    assert_eq!(kept.in_app.as_ref().unwrap().categories, BTreeMap::from([(NotificationCategory::InboxAsksBlocking, true)]));
    // Every block let go and the device's choices too: nothing kept.
    w.ok(w.member(), command("member.set_notification_prefs", json!({ "in_app": null, "push": { "categories": { "inbox_asks_nonblocking": null } }, "device_overrides": { dev.as_str(): null } })));
    assert_eq!(me(&w).notification_prefs, None, "every default again");
    // Strict: an unknown field of a channel is refused.
    assert!(serde_json::from_value::<Command>(json!({ "name": "member.set_notification_prefs", "args": { "push": { "style": "banner" } } })).is_err());
}
