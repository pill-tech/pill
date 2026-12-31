//! A channel added by a setup screen (`setting_up`): closed to everyone but
//! the member until setup finishes, sending only to him, moved to another
//! plugin freely while it is set up (and never once it carried messages or
//! reaches a contact), and removed cleanly whatever was held on it.
//!
//! Run with `cargo test -p pill-record --test channels channel_setup::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

const LINQ: &str = "dev.pill.linq";
const SENDBLUE: &str = "dev.pill.sendblue";
const TELEGRAM: &str = "dev.pill.telegram";
const OWNER: &str = "+15550100";

fn built_in(id: &str, name: &str, addresses: &[&str]) -> PluginInstall {
    PluginInstall {
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", id.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{id}"),
        permissions: PluginPermissions { network: vec!["api.example.com".into()], public_webhook: false, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: addresses.iter().map(|kind| (*kind).to_owned()).collect(), ..PluginOffers::default() },
    }
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

fn row(w: &World, name: &str) -> Channel {
    w.store.find::<Channel>(name).unwrap().unwrap()
}

fn update(channel: &str) -> ChannelUpdate {
    ChannelUpdate { channel: channel.into(), settings: None, secrets: None, place: None, clear_place: false, assistant: None, own_address: None, member_address: None, setting_up: None, plugin: None }
}

fn received(channel: &str, from: &str, text: &str) -> Command {
    Command::HubChannelReceived(ChannelReceived::text(channel, at("phone", from), text, 1))
}

fn send(channel: &str, to: Option<&str>) -> Command {
    Command::ChannelSend(ChannelSend { channel: Some(channel.into()), to: to.map(str::to_owned), messages: vec!["Hello".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() })
}

/// Sendblue, Linq and Telegram installed; the member's line `New line` on
/// Sendblue, being set up, his assistant line, paired to his number.
fn setting_up() -> World {
    setting_up_in(World::new())
}

fn setting_up_in(mut w: World) -> World {
    w.hub(Command::HubPluginBuiltIn(built_in(SENDBLUE, "iMessage (Sendblue)", &["phone", "email", "group_id"]))).unwrap();
    w.hub(Command::HubPluginBuiltIn(built_in(LINQ, "iMessage (Linq)", &["phone", "email", "group_id"]))).unwrap();
    w.hub(Command::HubPluginBuiltIn(built_in(TELEGRAM, "Telegram", &["user_id", "group_id"]))).unwrap();
    let add = ChannelAdd {
        name: "New line".into(),
        plugin: Some(SENDBLUE.into()),
        assistant: true,
        member_address: Some(at("phone", OWNER)),
        setting_up: true,
        ..ChannelAdd::default()
    };
    w.ok(w.member(), Command::ChannelAdd(add));
    w
}

#[test]
fn a_channel_being_set_up_says_so_until_setup_finishes() {
    let mut w = setting_up();
    assert!(row(&w, "New line").setting_up);
    // Written only while it is: an older reader sees no new field.
    let written = serde_json::to_value(row(&w, "New line")).unwrap();
    assert_eq!(written["setting_up"], true);
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
    assert!(!row(&w, "New line").setting_up);
    assert!(serde_json::to_value(row(&w, "New line")).unwrap().get("setting_up").is_none());
    // A channel added the old way is not being set up.
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "Old way".into(), plugin: Some(LINQ.into()), ..ChannelAdd::default() }));
    assert!(!row(&w, "Old way").setting_up);
}

#[test]
fn a_channel_being_set_up_moves_to_another_plugin_and_starts_its_addresses_and_health_over() {
    let mut w = setting_up();
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { own_address: Some(at("phone", "+15550199")), ..update("New line") }));
    w.hub(Command::HubHealthChecked(HealthChecked {
        of: Needs::Channel { channel: "New line".into() },
        state: HealthState::SignedOut,
        reason: "Sendblue refused the key".into(),
        next_check_at: None,
        tier: None,
        error_kind: Some("auth_failed".into()),
    }))
    .unwrap();
    let needs = Needs::Channel { channel: "New line".into() };
    let health = w.store.find::<Health>(&needs.key()).unwrap().expect("a health row");
    assert_eq!(health.error_kind.as_deref(), Some("auth_failed"));
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some(LINQ.into()), ..update("New line") }));
    let moved = row(&w, "New line");
    assert_eq!((moved.plugin.as_deref(), moved.kind.as_str()), (Some(LINQ), LINQ));
    assert_eq!((moved.own_address, moved.member_address), (None, None), "the old plugin's addresses start over");
    assert!(w.store.find::<Health>(&needs.key()).unwrap().is_none(), "the old plugin's health is gone");
    assert!(moved.setting_up, "still being set up");
    // Addresses given with the move are judged by the new plugin: a
    // Telegram user id is never a phone line's.
    let refused = w.refused(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some(TELEGRAM.into()), member_address: Some(at("phone", OWNER)), ..update("New line") }));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(row(&w, "New line").plugin.as_deref(), Some(LINQ), "refused whole");
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some(TELEGRAM.into()), member_address: Some(at("user_id", "100001")), ..update("New line") }));
    assert_eq!(row(&w, "New line").member_address, Some(at("user_id", "100001")));
    // A plugin that is not installed is never moved to.
    let refused = w.refused(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some("dev.example.none".into()), ..update("New line") }));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
}

#[test]
fn a_finished_channel_moves_only_before_anything_went_in_or_out_and_no_contact_is_reached_on_it() {
    let mut w = setting_up();
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
    // Nothing in or out yet, no contact: it may move.
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some(LINQ.into()), ..update("New line") }));
    // A contact reached on it: never.
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { member_address: Some(at("phone", OWNER)), ..update("New line") }));
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd { id: None, name: "Dana".into(), addresses: vec![Address { channel: "New line".into(), address: "+15550111".into(), kind: Some("phone".into()) }], place: None, projects: Vec::new() }),
    );
    let refused = w.refused(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some(SENDBLUE.into()), ..update("New line") }));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("add a new channel")), "{refused:?}");
    // A message carried: never either.
    let mut w = setting_up();
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
    w.hub(received("New line", OWNER, "hi")).unwrap();
    assert!(row(&w, "New line").traffic.inbound > 0);
    let refused = w.refused(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some(LINQ.into()), ..update("New line") }));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert_eq!(row(&w, "New line").plugin.as_deref(), Some(SENDBLUE));
    // The same plugin named again is no move.
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some(SENDBLUE.into()), ..update("New line") }));
}

/// Whether a stranger's message on a line has the member told: noted for the
/// next notice, or asked of the hub now. Never put to his assistant thread.
fn told(w: &World, applied: &Applied, before: &Thread) -> bool {
    let workspace = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    let after = w.store.find::<Thread>(before.id.as_str()).unwrap().unwrap();
    assert_eq!(after.queued.len(), before.queued.len(), "his assistant thread hears nothing of it");
    !workspace.assistant.unnotified.is_empty() || !events_of(&applied.events, EventKind::AssistantSendersWaiting).is_empty()
}

#[test]
fn a_channel_being_set_up_holds_every_stranger_silently_and_lets_the_owner_through() {
    let mut w = setting_up();
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    let before = w.store.find::<Thread>(assistant.as_str()).unwrap().unwrap();
    // A stranger: held in Requests, and the member is never told.
    let held = w.hub(received("New line", "+15550222", "who is this?")).unwrap();
    assert_eq!(events_of(&held.events, EventKind::AssistantRequestHeld).len(), 1);
    assert!(!told(&w, &held, &before), "never told while the line is being set up");
    // A pre-approval never lets them in while it is.
    let requests = w.store.all::<AssistantRequest>().unwrap();
    assert!(requests.iter().all(|r| r.line == "New line" && r.state == RequestState::Waiting), "{requests:?}");
    // The owner writes: his assistant thread, as ever.
    let mine = w.hub(received("New line", OWNER, "hello?")).unwrap();
    assert_eq!(events_of(&mine.events, EventKind::ChannelReceived).len(), 1);
    // The same stranger on a finished line: the member is told.
    let mut w = setting_up();
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    let before = w.store.find::<Thread>(assistant.as_str()).unwrap().unwrap();
    let held = w.hub(received("New line", "+15550222", "who is this?")).unwrap();
    assert!(told(&w, &held, &before), "a finished line tells him, as its policy says");
}

#[test]
fn a_channel_being_set_up_sends_only_to_the_owner_from_his_assistant_thread_or_his_hand() {
    let mut w = setting_up();
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    // Setup's hello: the member, and his assistant, to him.
    w.ok(w.member(), send("New line", Some("member")));
    w.ok(World::agent(&assistant), send("New line", Some("member")));
    // Any other thread: refused, in words.
    let other = w.thread(None, "Elsewhere");
    let refused = w.refused(World::agent(&other), send("New line", Some("member")));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("still being set up")), "{refused:?}");
    // To anyone else: refused, the member's own hand too.
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd { id: None, name: "Dana".into(), addresses: vec![Address { channel: "New line".into(), address: "+15550111".into(), kind: Some("phone".into()) }], place: None, projects: Vec::new() }),
    );
    let refused = w.refused(w.member(), send("New line", Some("Dana")));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("still being set up")), "{refused:?}");
    // Finished, it sends as ever.
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
    w.ok(World::agent(&assistant), send("New line", Some("member")));
}

#[test]
fn a_channel_being_set_up_is_always_removed_with_what_was_held_on_it() {
    let mut w = setting_up();
    w.hub(received("New line", "+15550222", "who is this?")).unwrap();
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd { id: None, name: "Dana".into(), addresses: vec![Address { channel: "New line".into(), address: "+15550111".into(), kind: Some("phone".into()) }], place: None, projects: Vec::new() }),
    );
    assert_eq!(w.store.all::<AssistantRequest>().unwrap().len(), 1);
    w.ok(w.member(), Command::ChannelRemove(OnChannel { channel: "New line".into() }));
    assert!(w.store.find::<Channel>("New line").unwrap().is_none());
    assert!(w.store.all::<AssistantRequest>().unwrap().is_empty(), "held only while it was being set up: gone with it");
    // A finished line a contact is reached on is still refused.
    let mut w = setting_up();
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd { id: None, name: "Dana".into(), addresses: vec![Address { channel: "New line".into(), address: "+15550111".into(), kind: Some("phone".into()) }], place: None, projects: Vec::new() }),
    );
    let refused = w.refused(w.member(), Command::ChannelRemove(OnChannel { channel: "New line".into() }));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
}

#[test]
fn a_channel_check_is_never_applied_by_the_record() {
    let mut w = setting_up();
    let before = w.store.revision();
    let refused = w.refused(w.member(), Command::ChannelCheck(ChannelCheck { plugin: SENDBLUE.into(), ..ChannelCheck::default() }));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(w.store.revision(), before, "nothing written");
}

#[test]
fn a_channel_set_up_is_never_set_back_to_being_set_up() {
    let mut w = setting_up();
    // Said again while it is: nothing changes.
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(true), ..update("New line") }));
    assert!(row(&w, "New line").setting_up);
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
    // Back to being set up would open its switch and its removal: refused.
    let refused = w.refused(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(true), ..update("New line") }));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("set up already")), "{refused:?}");
    assert!(!row(&w, "New line").setting_up);
    // Finished, it may be said finished again.
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
}

#[test]
fn a_channel_removed_while_set_up_leaves_no_address_pre_approval_or_request_behind() {
    let mut w = setting_up();
    let guests = w.place("Guests", 4);
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd { id: None, name: "Dana".into(), addresses: vec![Address { channel: "New line".into(), address: "+15550111".into(), kind: Some("phone".into()) }], place: None, projects: Vec::new() }),
    );
    w.ok(
        w.member(),
        Command::AssistantContactPreapprove(PreapprovalCreate {
            id: None,
            line: "New line".into(),
            handle: None,
            name_hint: Some("Sara".into()),
            note: None,
            expires_at: None,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(guests.clone())),
        }),
    );
    w.hub(received("New line", "+15550222", "who is this?")).unwrap();
    assert!(!w.store.all::<Preapproval>().unwrap().is_empty() && !w.store.all::<AssistantRequest>().unwrap().is_empty());
    w.ok(w.member(), Command::ChannelRemove(OnChannel { channel: "New line".into() }));
    let left = |w: &World| -> usize {
        let contacts = w.store.all::<Contact>().unwrap();
        contacts.iter().filter(|c| c.addresses.iter().any(|at| at.channel == "New line") || c.channels.iter().any(|own| own.channel == "New line")).count()
            + w.store.all::<Preapproval>().unwrap().iter().filter(|p| p.line == "New line").count()
            + w.store.all::<AssistantRequest>().unwrap().iter().filter(|r| r.line == "New line").count()
            + w.store.all::<ChannelRule>().unwrap().iter().filter(|r| r.channel == "New line").count()
    };
    assert_eq!(left(&w), 0, "nothing of it is left to hand the next channel of that name");
    // A channel of that name added again starts with nothing.
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "New line".into(), plugin: Some(LINQ.into()), ..ChannelAdd::default() }));
    assert_eq!(left(&w), 0);
}

#[test]
fn a_switch_keeps_none_of_the_old_plugins_keys_or_settings_and_keeps_the_records_own() {
    let mut w = setting_up();
    let mut settings = ChannelSettings { fresh_after: Some(3_600_000), ..ChannelSettings::default() };
    settings.adapter.insert("base_url".into(), "https://api.sendblue.com".into());
    let secrets = vec![SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key".into(), value: None }];
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { settings: Some(settings), secrets: Some(secrets), ..update("New line") }));
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some(LINQ.into()), ..update("New line") }));
    let moved = row(&w, "New line");
    assert!(moved.secrets.is_empty() && moved.settings.adapter.is_empty(), "{:?} {:?}", moved.secrets, moved.settings);
    assert_eq!(moved.settings.fresh_after, Some(3_600_000), "the record's own setting stays");
    // What the same update gives is the new plugin's.
    let secrets = vec![SecretName { name: "api_token".into(), secret_ref: "linq/token".into(), value: None }];
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { plugin: Some(SENDBLUE.into()), secrets: Some(secrets.clone()), ..update("New line") }));
    assert_eq!(row(&w, "New line").secrets, secrets);
}

#[test]
fn nothing_held_or_skipped_on_a_channel_being_set_up_is_counted_and_the_owners_hello_is() {
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(built_in(SENDBLUE, "iMessage (Sendblue)", &["phone", "email", "group_id"]))).unwrap();
    // Not paired yet: the owner's own address is not known to it.
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "New line".into(), plugin: Some(SENDBLUE.into()), assistant: true, setting_up: true, ..ChannelAdd::default() }));
    w.hub(received("New line", "+15550222", "who is this?")).unwrap();
    w.hub(received("New line", OWNER, "is this on?")).unwrap();
    let mut reaction = ChannelReceived::text("New line", at("phone", "+15550222"), "", 1);
    reaction.event = InboundEvent::Reaction;
    let _ = w.hub(Command::HubChannelReceived(reaction));
    assert_eq!(row(&w, "New line").traffic.inbound, 0, "held strangers, a skipped reaction and the owner before he claimed it: none counted");
    // Claimed: his hello is the first one counted.
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { member_address: Some(at("phone", OWNER)), ..update("New line") }));
    w.hub(received("New line", OWNER, "hello")).unwrap();
    assert_eq!(row(&w, "New line").traffic.inbound, 1);
}

/// `#16565` N1: a line still being set up is never the member's default
/// while a finished one reaches him, though setup's hello made it the line
/// he last wrote on. His assistant thread still answers there (setup's
/// hello both ways); with no finished line, it is still the one, and only
/// his assistant thread or his own hand sends on it.
#[test]
fn a_channel_being_set_up_is_never_the_members_default_while_a_finished_one_reaches_him() {
    let to_member = || Command::ChannelSend(ChannelSend { channel: None, to: Some("member".into()), messages: vec!["Done".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() });
    let line_of = |applied: &Applied| match &applied.output {
        Output::ChannelSent { channel, .. } => channel.clone(),
        other => panic!("not sent: {other:?}"),
    };
    // Only the line being set up: it is his, and a thread of work is told it is being set up.
    let mut w = setting_up();
    w.hub(received("New line", OWNER, "hello")).unwrap();
    let elsewhere = w.thread(None, "Elsewhere");
    let refused = w.refused(World::agent(&elsewhere), to_member());
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("still being set up")), "{refused:?}");
    // A finished line added after it: a thread of work writes him there.
    let mut w = setting_up();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "Telegram".into(), plugin: Some(TELEGRAM.into()), assistant: true, member_address: Some(at("user_id", "1001")), ..ChannelAdd::default() }),
    );
    w.hub(received("New line", OWNER, "hello")).unwrap();
    assert!(row(&w, "New line").traffic.last_owner_in.is_some(), "the premise: setup's hello is the last he wrote");
    let elsewhere = w.thread(None, "Elsewhere");
    assert_eq!(line_of(&w.ok(World::agent(&elsewhere), to_member())), "Telegram");
    // His assistant thread answers his hello on the line being set up.
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    assert_eq!(line_of(&w.ok(World::agent(&assistant), to_member())), "New line");
    // Finished: it is his default again, by his last message.
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
    assert_eq!(line_of(&w.ok(World::agent(&elsewhere), to_member())), "New line");
}

/// `#28486` P2-1: a paused finished line never pushes out a line being set
/// up. The member and his assistant thread write him on the line being set
/// up; any other thread is told it is being set up, never that the paused
/// line is off.
#[test]
fn a_paused_finished_line_never_pushes_out_a_channel_being_set_up() {
    let to_member = || Command::ChannelSend(ChannelSend { channel: None, to: Some("member".into()), messages: vec!["Done".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() });
    let line_of = |applied: &Applied| match &applied.output {
        Output::ChannelSent { channel, .. } => channel.clone(),
        other => panic!("not sent: {other:?}"),
    };
    let mut w = setting_up();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "Telegram".into(), plugin: Some(TELEGRAM.into()), assistant: true, member_address: Some(at("user_id", "1001")), ..ChannelAdd::default() }),
    );
    w.ok(w.member(), Command::AssistantLineUpdate(LineUpdate { line: "Telegram".into(), debounce: None, unknown: None, paused: Some(true) }));
    assert!(row(&w, "Telegram").line.paused, "the premise: the finished line is paused");
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    assert!(w.store.find::<Thread>(assistant.as_str()).unwrap().unwrap().reply_on.is_none(), "the premise: no line it answers on");
    assert_eq!(line_of(&w.ok(w.member(), to_member())), "New line");
    assert_eq!(line_of(&w.ok(World::agent(&assistant), to_member())), "New line");
    let elsewhere = w.thread(None, "Elsewhere");
    let refused = w.refused(World::agent(&elsewhere), to_member());
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("New line is still being set up")), "{refused:?}");
    assert!(!format!("{refused:?}").contains("Telegram"), "never the paused line: {refused:?}");
}

/// `#28486` M1: the member's location, of several lines that do it, is on
/// a finished one before a line still being set up, though setup's hello
/// made that the line he last wrote on.
#[test]
fn the_members_location_is_on_a_finished_line_before_one_being_set_up() {
    let mut w = setting_up();
    for (id, name) in [(SENDBLUE, "iMessage (Sendblue)"), (LINQ, "iMessage (Linq)")] {
        let mut locating = built_in(id, name, &["phone", "email", "group_id"]);
        locating.offers.direct_features.extend(["location_read".to_owned(), "location_request".to_owned()]);
        w.hub(Command::HubPluginBuiltIn(locating)).unwrap();
    }
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "Old line".into(), plugin: Some(LINQ.into()), assistant: true, member_address: Some(at("phone", "+15550199")), ..ChannelAdd::default() }),
    );
    w.hub(received("New line", OWNER, "hello")).unwrap();
    assert!(row(&w, "New line").traffic.last_owner_in.is_some() && row(&w, "Old line").traffic.last_owner_in.is_none(), "the premise: setup's hello is the last he wrote");
    let worker = w.thread(None, "Elsewhere");
    let read = w.store.channel_location_target(&World::agent(&worker), w.now, None, Some("member")).unwrap();
    assert_eq!(read.0, "Old line");
    let asked = w.ok(World::agent(&worker), Command::ChannelLocationRequest(ChannelLocationRequest { channel: None, to: Some("member".into()) }));
    assert!(matches!(&asked.output, Output::ChannelLocationRequested { channel, contact: None, .. } if channel == "Old line"), "{:?}", asked.output);
}

/// `itm_01MA5W4W8HC4V8G7N72EVXDW56` M2: a request to share a location on a
/// line still being set up goes as a send does: only to the owner, by the
/// member or from his assistant thread; any other thread, or anyone else,
/// is refused in words. Finished, it goes as ever.
#[test]
fn a_channel_being_set_up_requests_a_location_only_from_the_owner_by_his_assistant_thread_or_his_hand() {
    let request = |channel: Option<&str>, to: &str| Command::ChannelLocationRequest(ChannelLocationRequest { channel: channel.map(str::to_owned), to: Some(to.into()) });
    let mut w = setting_up();
    let mut locating = built_in(SENDBLUE, "iMessage (Sendblue)", &["phone", "email", "group_id"]);
    locating.offers.direct_features.extend(["location_read".to_owned(), "location_request".to_owned()]);
    w.hub(Command::HubPluginBuiltIn(locating)).unwrap();
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    // Setup's own: the member, and his assistant, ask him.
    w.ok(w.member(), request(Some("New line"), "member"));
    w.ok(World::agent(&assistant), request(Some("New line"), "member"));
    // Any other thread: refused, the line named or picked for him.
    let other = w.thread(None, "Elsewhere");
    for channel in [Some("New line"), None] {
        let refused = w.refused(World::agent(&other), request(channel, "member"));
        assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("New line is still being set up")), "{channel:?}: {refused:?}");
    }
    // Anyone else: refused, the member's own hand too.
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd { id: None, name: "Dana".into(), addresses: vec![Address { channel: "New line".into(), address: "+15550111".into(), kind: Some("phone".into()) }], place: None, projects: Vec::new() }),
    );
    let refused = w.refused(w.member(), request(Some("New line"), "Dana"));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("still being set up")), "{refused:?}");
    // Finished, any thread asks him there.
    w.ok(w.member(), Command::ChannelUpdate(ChannelUpdate { setting_up: Some(false), ..update("New line") }));
    let asked = w.ok(World::agent(&other), request(Some("New line"), "member"));
    assert!(matches!(&asked.output, Output::ChannelLocationRequested { channel, contact: None, .. } if channel == "New line"), "{:?}", asked.output);
}

/// `#8067` P2-1: the owner's assistant thread a record left behind a
/// sealed wall (from before moves and seals refused it) sends no setup
/// hello on a line still being set up, even one whose reach names its
/// project: it speaks for him no more. The member still does.
#[test]
fn a_sealed_owners_assistant_thread_sends_nothing_on_a_channel_being_set_up() {
    let dir = std::env::temp_dir().join(format!("pill-channel-setup-sealed-assistant-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = setting_up_in(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    w.ok(World::agent(&assistant), send("New line", Some("member")));

    // Moved behind a sealed wall while it was open, then sealed on disk;
    // the line kept for its project, so nothing but setup refuses it.
    let vault = w.project("Vault");
    let walled: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Walled".into(), sealed: false })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(walled.clone()) }));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: assistant.clone(), project: Some(vault.clone()) }));
    let line = Reach { projects: ProjectReach::Only { projects: vec![vault] }, ..Reach::nowhere() };
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Channel { channel: "New line".into() }, reach: Some(line), force: true, inherit: false }));
    let raw = rusqlite::Connection::open(&path).unwrap();
    let changed = raw.execute("UPDATE r_compartment SET body = json_set(body, '$.sealed', json('true')) WHERE id = ?1", [walled.as_str()]).unwrap();
    assert_eq!(changed, 1, "the premise: sealed on disk");
    drop(raw);

    let refused = w.refused(World::agent(&assistant), send("New line", Some("member")));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("still being set up")), "{refused:?}");
    w.ok(w.member(), send("New line", Some("member")));
}
