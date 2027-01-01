//! The notifications' policy, limits, sealed keeping and delivery, end to
//! end through a relay that checks what it is sent as pill.link does.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};
use pill_proto::notifications::*;
use pill_proto::{Applied, Command, Envelope};
use x25519_dalek::{PublicKey, StaticSecret};

use super::*;
use crate::clock::ManualClock;

const NOW: Millis = 1_800_000_000_000;
const DEV: &str = "dev_01JD0000000000000000000015";
const OTHER_DEV: &str = "dev_01JD0000000000000000000016";
const PRJ: &str = "prj_01JD0000000000000000000002";

fn dev() -> DeviceId {
    DeviceId::parse(DEV).unwrap()
}

fn other_dev() -> DeviceId {
    DeviceId::parse(OTHER_DEV).unwrap()
}

fn prj() -> ProjectId {
    ProjectId::parse(PRJ).unwrap()
}

fn candidate(category: NotificationCategory) -> Candidate<'static> {
    Candidate { category, project: None, policy: None, local_minute: 12 * 60 }
}

// ------------------------------------------------------------- the policy

#[test]
fn every_category_follows_its_default_and_the_master_switch() {
    let prefs = MemberNotificationPrefs::default();
    for category in NotificationCategory::ALL {
        let said = evaluate_notification(&prefs, &candidate(category), Some(&dev()), false);
        if category.on_by_default() {
            assert_eq!(said, Ok(()), "{category:?}");
        } else {
            assert_eq!(said, Err(Suppressed::CategoryOff), "{category:?} is opt-in");
        }
    }
    // The owner's six, and only those.
    let on: Vec<NotificationCategory> = NotificationCategory::ALL.into_iter().filter(|c| evaluate_notification(&prefs, &candidate(*c), None, false).is_ok()).collect();
    assert_eq!(
        on,
        [
            NotificationCategory::InboxNotices,
            NotificationCategory::InboxAsksBlocking,
            NotificationCategory::ThreadDone,
            NotificationCategory::DiscussionDone,
            NotificationCategory::AgentPings,
            NotificationCategory::InAppAssistant
        ]
    );
    let off = MemberNotificationPrefs { enabled: false, ..Default::default() };
    for category in NotificationCategory::ALL {
        assert_eq!(evaluate_notification(&off, &candidate(category), Some(&dev()), false), Err(Suppressed::MasterOff));
    }
    let tasks_on = MemberNotificationPrefs { categories: BTreeMap::from([(NotificationCategory::TaskDone, true), (NotificationCategory::ThreadDone, false)]), ..Default::default() };
    assert_eq!(evaluate_notification(&tasks_on, &candidate(NotificationCategory::TaskDone), None, false), Ok(()));
    assert_eq!(evaluate_notification(&tasks_on, &candidate(NotificationCategory::ThreadDone), None, false), Err(Suppressed::CategoryOff));
}

#[test]
fn a_project_and_its_override_hold_a_notification_back() {
    let prefs = MemberNotificationPrefs::default();
    let project = prj();
    let closed = ProjectNotificationPolicy { can_notify: false, agent_pings_enabled: true };
    let quiet_agents = ProjectNotificationPolicy { can_notify: true, agent_pings_enabled: false };
    let of = |category, policy| Candidate { category, project: Some(&project), policy, local_minute: 600 };
    assert_eq!(evaluate_notification(&prefs, &of(NotificationCategory::InboxAsksBlocking, Some(&closed)), None, false), Err(Suppressed::ProjectCannotNotify));
    assert_eq!(evaluate_notification(&prefs, &of(NotificationCategory::AgentPings, Some(&quiet_agents)), None, false), Err(Suppressed::AgentPingsOff));
    assert_eq!(evaluate_notification(&prefs, &of(NotificationCategory::InboxAsksBlocking, Some(&quiet_agents)), None, false), Ok(()), "only pings are held");
    let muted = MemberNotificationPrefs { project_overrides: BTreeMap::from([(prj(), ProjectNotificationPrefs { enabled: Some(false), ..Default::default() })]), ..Default::default() };
    assert_eq!(evaluate_notification(&muted, &of(NotificationCategory::InboxNotices, None), None, false), Err(Suppressed::ProjectOff));
    // Another project is not.
    assert_eq!(evaluate_notification(&muted, &candidate(NotificationCategory::InboxNotices), None, false), Ok(()));
}

#[test]
fn the_nearest_override_wins_device_then_project_then_member() {
    let project = prj();
    let prefs = MemberNotificationPrefs {
        categories: BTreeMap::from([(NotificationCategory::ThreadDone, false)]),
        project_overrides: BTreeMap::from([(prj(), ProjectNotificationPrefs { enabled: None, categories: BTreeMap::from([(NotificationCategory::DiscussionDone, false)]) })]),
        device_overrides: BTreeMap::from([
            (dev(), DeviceNotificationPrefs { enabled: None, categories: BTreeMap::from([(NotificationCategory::ThreadDone, true), (NotificationCategory::DiscussionDone, true)]), ..Default::default() }),
            (other_dev(), DeviceNotificationPrefs { enabled: Some(false), categories: BTreeMap::new(), ..Default::default() }),
        ]),
        ..Default::default()
    };
    let in_project = |category| Candidate { category, project: Some(&project), policy: None, local_minute: 600 };
    // The device takes what the member turned off.
    assert_eq!(evaluate_notification(&prefs, &candidate(NotificationCategory::ThreadDone), Some(&dev()), false), Ok(()));
    assert_eq!(evaluate_notification(&prefs, &candidate(NotificationCategory::ThreadDone), None, false), Err(Suppressed::CategoryOff));
    // The project's off, but this device's on.
    assert_eq!(evaluate_notification(&prefs, &in_project(NotificationCategory::DiscussionDone), None, false), Err(Suppressed::CategoryOff));
    assert_eq!(evaluate_notification(&prefs, &in_project(NotificationCategory::DiscussionDone), Some(&dev()), false), Ok(()));
    // A device turned off takes nothing.
    for category in NotificationCategory::ALL {
        assert_eq!(evaluate_notification(&prefs, &candidate(category), Some(&other_dev()), false), Err(Suppressed::DeviceOff));
    }
}

/// A global choice governs every project and device that has not chosen for
/// itself; one that has keeps its own, whichever way the global one turns.
#[test]
fn the_global_choice_governs_every_project_and_device_not_overridden() {
    let project = prj();
    let other_project = ProjectId::parse("prj_01JD0000000000000000000009").unwrap();
    let at = |category, project| Candidate { category, project, policy: None, local_minute: 600 };
    let opt_in = [NotificationCategory::AgentActivity, NotificationCategory::InboxAsksNonBlocking, NotificationCategory::TaskDone];
    // Nothing chosen: off everywhere, every device, every project.
    let none = MemberNotificationPrefs::default();
    for c in opt_in {
        for p in [None, Some(&project), Some(&other_project)] {
            for d in [None, Some(dev()), Some(other_dev())] {
                assert_eq!(evaluate_notification(&none, &at(c, p), d.as_ref(), false), Err(Suppressed::CategoryOff), "{c:?} {p:?} {d:?}");
            }
        }
    }
    // Turned on globally: on everywhere, but where a project or a device
    // turned it off for itself.
    let on = MemberNotificationPrefs {
        categories: opt_in.iter().map(|c| (*c, true)).collect(),
        project_overrides: BTreeMap::from([(project.clone(), ProjectNotificationPrefs { enabled: None, categories: BTreeMap::from([(NotificationCategory::AgentActivity, false)]) })]),
        device_overrides: BTreeMap::from([(other_dev(), DeviceNotificationPrefs { enabled: None, categories: BTreeMap::from([(NotificationCategory::InboxAsksNonBlocking, false)]), ..Default::default() })]),
        ..Default::default()
    };
    for c in opt_in {
        assert_eq!(evaluate_notification(&on, &at(c, Some(&other_project)), Some(&dev()), false), Ok(()), "{c:?}");
        assert_eq!(evaluate_notification(&on, &at(c, None), None, false), Ok(()), "{c:?}");
    }
    assert_eq!(evaluate_notification(&on, &at(NotificationCategory::AgentActivity, Some(&project)), Some(&dev()), false), Err(Suppressed::CategoryOff));
    assert_eq!(evaluate_notification(&on, &at(NotificationCategory::AgentActivity, Some(&other_project)), Some(&dev()), false), Ok(()));
    assert_eq!(evaluate_notification(&on, &at(NotificationCategory::InboxAsksNonBlocking, Some(&project)), Some(&other_dev()), false), Err(Suppressed::CategoryOff));
    assert_eq!(evaluate_notification(&on, &at(NotificationCategory::InboxAsksNonBlocking, Some(&project)), Some(&dev()), false), Ok(()));
    // An override that turned it on holds when the global one turns off,
    // and the device's beats the project's.
    let kept_on = MemberNotificationPrefs {
        categories: BTreeMap::from([(NotificationCategory::DiscussionDone, false)]),
        project_overrides: BTreeMap::from([(project.clone(), ProjectNotificationPrefs { enabled: None, categories: BTreeMap::from([(NotificationCategory::AgentActivity, true), (NotificationCategory::DiscussionDone, true)]) })]),
        device_overrides: BTreeMap::from([(other_dev(), DeviceNotificationPrefs { enabled: None, categories: BTreeMap::from([(NotificationCategory::AgentActivity, false)]), ..Default::default() })]),
        ..Default::default()
    };
    assert_eq!(evaluate_notification(&kept_on, &at(NotificationCategory::AgentActivity, Some(&project)), Some(&dev()), false), Ok(()));
    assert_eq!(evaluate_notification(&kept_on, &at(NotificationCategory::AgentActivity, Some(&project)), Some(&other_dev()), false), Err(Suppressed::CategoryOff));
    assert_eq!(evaluate_notification(&kept_on, &at(NotificationCategory::AgentActivity, Some(&other_project)), Some(&dev()), false), Err(Suppressed::CategoryOff));
    assert_eq!(evaluate_notification(&kept_on, &at(NotificationCategory::DiscussionDone, Some(&project)), None, false), Ok(()));
    assert_eq!(evaluate_notification(&kept_on, &at(NotificationCategory::DiscussionDone, Some(&other_project)), None, false), Err(Suppressed::CategoryOff));
}

#[test]
fn quiet_hours_hold_all_but_blocking_asks_when_let_through() {
    let quiet = |allow| MemberNotificationPrefs {
        quiet_hours: Some(QuietHours { enabled: true, start_minute: 22 * 60, end_minute: 7 * 60, timezone: None, allow_blocking_asks: allow, allow_in_app_assistant: false }),
        // Every category on, the opt-in ones too: quiet hours are what holds them.
        categories: NotificationCategory::ALL.into_iter().map(|c| (c, true)).collect(),
        ..Default::default()
    };
    let at = |category, minute| Candidate { category, project: None, policy: None, local_minute: minute };
    for category in NotificationCategory::ALL {
        assert_eq!(evaluate_notification(&quiet(false), &at(category, 23 * 60), None, false), Err(Suppressed::QuietHours), "{category:?}");
        assert_eq!(evaluate_notification(&quiet(false), &at(category, 12 * 60), None, false), Ok(()), "{category:?}");
    }
    assert_eq!(evaluate_notification(&quiet(true), &at(NotificationCategory::InboxAsksBlocking, 3 * 60), None, false), Ok(()));
    assert_eq!(evaluate_notification(&quiet(true), &at(NotificationCategory::InboxAsksNonBlocking, 3 * 60), None, false), Err(Suppressed::QuietHours));
    // Read in the zone asked for: noon UTC is 16:00 in Dubai.
    assert_eq!(local_minute(1_800_000_000_000 - (1_800_000_000_000 % 86_400_000) + 12 * 3_600_000, "Asia/Dubai"), 16 * 60);
    assert_eq!(local_minute(1_800_000_000_000 - (1_800_000_000_000 % 86_400_000) + 12 * 3_600_000, "Not/AZone"), 12 * 60);
}

#[test]
fn a_device_keeps_quiet_while_another_is_in_use() {
    let prefs = MemberNotificationPrefs::default();
    assert_eq!(evaluate_notification(&prefs, &candidate(NotificationCategory::ThreadDone), Some(&dev()), true), Err(Suppressed::FocusedElsewhere));
    let keep = MemberNotificationPrefs { suppress_when_focused_elsewhere: false, ..Default::default() };
    assert_eq!(evaluate_notification(&keep, &candidate(NotificationCategory::ThreadDone), Some(&dev()), true), Ok(()));
}

// ------------------------------------------------------- quick approve

fn ask(parts: Value, extra: Value) -> Ask {
    let mut ask = json!({
        "id": "ask_01JD0000000000000000000004",
        "title": "Ship it?",
        "state": "open",
        "parts": parts,
        "raised": { "by": { "kind": "member", "member": "mem_01JD0000000000000000000003" }, "at": NOW },
        "rev": 1,
        "created_rev": 1,
    });
    for (k, v) in extra.as_object().unwrap() {
        ask[k] = v.clone();
    }
    serde_json::from_value(ask).unwrap()
}

fn approve(id: &str) -> Value {
    json!({ "id": id, "spec": { "kind": "approve", "action": "Publish", "does": "Publishes the build", "where": "releases", "undo": "Pull it" } })
}

#[test]
fn quick_approve_is_only_for_one_part_that_is_an_approval() {
    let one = quick_approve(&ask(json!([approve("p1")]), json!({})), false).expect("one approval");
    assert_eq!((one.approve_value.as_str(), one.decline_value.as_str()), ("yes", "no"));
    assert_eq!(one.ask_id.as_str(), "ask_01JD0000000000000000000004");
    assert!(quick_approve(&ask(json!([approve("p1"), approve("p2")]), json!({})), false).is_none(), "several parts");
    assert!(quick_approve(&ask(json!([{ "id": "p1", "spec": { "kind": "secret", "name": "API_KEY", "what": "the key" } }]), json!({})), false).is_none(), "a secret");
    assert!(quick_approve(&ask(json!([{ "id": "p1", "spec": { "kind": "text", "question": "Why?" } }]), json!({})), false).is_none(), "words");
    assert!(
        quick_approve(&ask(json!([{ "id": "p1", "spec": { "kind": "choice", "question": "Which?", "options": [{ "id": "yes", "label": "Yes" }, { "id": "no", "label": "No" }] } }]), json!({})), false).is_none(),
        "a choice opens the app"
    );
    assert!(quick_approve(&ask(json!([approve("p1")]), json!({ "for_hive": "thr_01JD0000000000000000000001" })), false).is_none(), "Hive's to answer");
    assert!(quick_approve(&ask(json!([approve("p1")]), json!({ "state": "answered" })), false).is_none());
}

#[test]
fn quick_approve_is_never_for_an_ask_with_pinned_deliverables() {
    let one = ask(json!([approve("p1")]), json!({}));
    assert!(quick_approve(&one, false).is_some(), "the premise: one approval");
    assert!(quick_approve(&one, true).is_none(), "its pinned files are reviewed in Inbox first");
}

/// An ask `ask` raised by a view (`Actor::Page`).
fn view_ask(parts: Value) -> Ask {
    let by = json!({ "by": { "kind": "page", "page": "spg_01JD0000000000000000000009", "member": "mem_01JD0000000000000000000003" }, "at": NOW });
    ask(parts, json!({ "raised": by }))
}

#[test]
fn a_views_ask_says_which_view_it_came_from_on_the_lock_screen() {
    let one = view_ask(json!([approve("p1")]));
    assert!(one.raised.by.page().is_some());
    assert_eq!(ask_body(&one, Some("Release board")), "via view \"Release board\" · Publish: Publishes the build");
    // The view gone, or its title blank: just where it came from.
    assert_eq!(ask_body(&one, None), "via view · Publish: Publishes the build");
    assert_eq!(ask_body(&one, Some("  ")), "via view · Publish: Publishes the build");
    // Nothing more to say than where it came from.
    let pick = json!([{ "id": "p1", "spec": { "kind": "pick", "question": "Which regions?", "from": ["eu", "us"] } }]);
    assert_eq!(ask_body(&view_ask(pick), Some("Regions")), "via view \"Regions\"");
    // A long title is cut, the line still follows.
    let long = "A".repeat(VIEW_TITLE_MOST + 20);
    let body = ask_body(&one, Some(&long));
    assert!(body.starts_with(&format!("via view \"{}…\" · Publish", "A".repeat(VIEW_TITLE_MOST - 1))), "{body}");
    // A markdown title is read plain first, then cut: no mark is cut in two, and none takes the words' room.
    let said = |title: &str| plain::plain_body(&ask_body(&one, Some(title)));
    let marked = format!("**{}**", "B".repeat(VIEW_TITLE_MOST));
    assert_eq!(said(&marked), format!("via view \"{}\" · Publish: Publishes the build", "B".repeat(VIEW_TITLE_MOST)));
    let linked = format!("Board [{}](https://x.dev/b_(1))", "C".repeat(VIEW_TITLE_MOST));
    assert_eq!(said(&linked), format!("via view \"Board {}…\" · Publish: Publishes the build", "C".repeat(VIEW_TITLE_MOST - 7)));
    // Read once: what its code says stays as written when the body is read.
    assert_eq!(said("`src/*.rs` and `tests/*.rs` in `__init__`"), "via view \"src/*.rs and tests/*.rs in __init__\" · Publish: Publishes the build");
    assert_eq!(said("a \\*b\\* `<br>`"), "via view \"a *b* <br>\" · Publish: Publishes the build");
    // Marks alone: as a blank one.
    assert_eq!(said("---"), "via view · Publish: Publishes the build");
    // Anyone else's ask says no view, whatever title is passed.
    let members = ask(json!([approve("p1")]), json!({}));
    assert_eq!(ask_body(&members, Some("Release board")), "Publish: Publishes the build");
    assert_eq!(ask_body(&members, None), ask_line(&members));
}

// ------------------------------------------------------ agents' pings

#[test]
fn pings_are_limited_by_thread_and_project_and_a_repeat_is_dropped() {
    let mut limits = Limiter::default();
    let t = |n: u8| ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap();
    assert_eq!(limits.admit(&t(1), PRJ, Some("build"), NOW), Admitted::Go);
    assert_eq!(limits.admit(&t(1), PRJ, Some("build"), NOW + 1000), Admitted::Deduplicated);
    assert_eq!(limits.admit(&t(2), PRJ, Some("build"), NOW + 1000), Admitted::Deduplicated, "a key holds across the project's threads");
    assert_eq!(limits.admit(&t(1), "prj_other", Some("build"), NOW + 1000), Admitted::Go, "another project's is its own");
    assert_eq!(limits.admit(&t(1), PRJ, None, NOW + 2000), Admitted::Go);
    assert_eq!(limits.admit(&t(1), PRJ, None, NOW + 3000), Admitted::RateLimited, "3 a thread in 10 minutes");
    assert_eq!(limits.admit(&t(1), PRJ, None, NOW + THREAD_WINDOW), Admitted::Go, "the first has aged out");
    assert_eq!(limits.admit(&t(1), PRJ, Some("build"), NOW + DEDUPE_WINDOW), Admitted::Go, "the key has aged out");
    // Ten a project in an hour, whichever threads.
    let mut limits = Limiter::default();
    for n in 0..PROJECT_PINGS_MOST {
        assert_eq!(limits.admit(&t(n as u8 + 10), PRJ, None, NOW + n as Millis), Admitted::Go);
    }
    assert_eq!(limits.admit(&t(40), PRJ, None, NOW + 100), Admitted::RateLimited);
    assert_eq!(limits.admit(&t(40), PRJ, None, NOW + PROJECT_WINDOW + 10), Admitted::Go);
}

#[test]
fn a_pings_arguments_are_checked() {
    let ping = read_ping(&json!({ "title": " Build green ", "body": "All 412 tests pass.", "urgency": "high", "dedupe_key": "build:42", "deep_link": "pill://task/itm_01JD0000000000000000000007" })).unwrap();
    assert_eq!(ping, Ping { title: "Build green".into(), body: "All 412 tests pass.".into(), high: true, dedupe_key: Some("build:42".into()), deep_link: Some("pill://task/itm_01JD0000000000000000000007".into()) });
    assert!(read_ping(&json!({ "body": "no title" })).is_err());
    assert!(read_ping(&json!({ "title": "x".repeat(TITLE_MOST + 1) })).is_err());
    assert!(read_ping(&json!({ "title": "t", "body": "x".repeat(BODY_MOST + 1) })).is_err());
    assert!(read_ping(&json!({ "title": "t", "urgency": "critical" })).is_err());
    assert!(read_ping(&json!({ "title": "t", "dedupe_key": "x".repeat(DEDUPE_KEY_MOST + 1) })).is_err());
    assert!(read_ping(&json!({ "title": "t", "dedupe_key": "a b" })).is_err());
    for bad in ["https://evil.example", "javascript:alert(1)", "pill://pair?relay=x", "pill://inbox/../x", "pill://settings/x", "pill://settings/updates/", "pill://settings/updates/whats-new", "pill://settings", "PILL://settings/updates"] {
        assert!(read_ping(&json!({ "title": "t", "deep_link": bad })).is_err(), "{bad}");
    }
    assert_eq!(read_ping(&json!({ "title": "t", "deep_link": UPDATES_LINK })).unwrap().deep_link.as_deref(), Some("pill://settings/updates"));
    assert!(read_ping(&json!(["not", "an", "object"])).is_err());
    assert_eq!(spec().name, TOOL);
}

// ------------------------------------------------------ sealed keeping

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-notify-{name}-{}-{}", std::process::id(), crate::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const APNS_TOKEN: &str = "a1b2c3d4a1b2c3d4a1b2c3d4a1b2c3d4a1b2c3d4a1b2c3d4a1b2c3d4a1b2c3d4";

fn device_key() -> ([u8; 32], [u8; 32]) {
    let sk = [3u8; 32];
    (sk, PublicKey::from(&StaticSecret::from(sk)).to_bytes())
}

#[test]
fn a_push_registration_is_sealed_bound_to_its_device_and_let_go() {
    let dir = scratch("keys");
    let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
    let member = MemberId::parse("mem_01JD0000000000000000000003").unwrap();
    let (_, pk) = device_key();
    let id = keys.put_device_push(&dev(), &member, PushProvider::Apns, pill_proto::notifications::PushEnvironment::Sandbox, Some("dev.pill.app"), APNS_TOKEN, &pk, NOW).unwrap();
    assert_eq!(id, push_crypto::push_key_id(&pk));
    let kept = keys.get_member_push_devices(&member).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].token.as_str(), kept[0].public_key), (APNS_TOKEN, pk));
    assert!(!format!("{:?}", kept[0]).contains("a1b2"), "never printed");
    // Nothing of the token or the key lies plain in the file.
    let raw = rusqlite::Connection::open(dir.join("keys.db")).unwrap();
    let (token, key): (Vec<u8>, Vec<u8>) = raw.query_row("SELECT sealed_token, sealed_pubkey FROM device_push", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert!(!token.windows(16).any(|w| w == &APNS_TOKEN.as_bytes()[..16]));
    assert!(!key.windows(16).any(|w| w == &pk[..16]));
    // Moved to another device's row, it no longer opens, and is let go.
    raw.execute("UPDATE device_push SET device_id = ?", [OTHER_DEV]).unwrap();
    assert!(keys.get_member_push_devices(&member).unwrap().is_empty());
    assert!(keys.push_device_ids().unwrap().is_empty());
    // Kept again, then removed.
    keys.put_device_push(&dev(), &member, PushProvider::Fcm, pill_proto::notifications::PushEnvironment::Production, None, &"f".repeat(40), &pk, NOW).unwrap();
    assert_eq!(keys.push_device_ids().unwrap(), vec![(dev(), member.clone(), push_crypto::push_key_id(&pk))]);
    // A relay's word on an older registration takes away nothing newer.
    assert!(!keys.remove_device_push_if(&dev(), NOW - 1).unwrap());
    assert!(keys.remove_device_push_if(&dev(), NOW).unwrap());
    keys.put_device_push(&dev(), &member, PushProvider::Fcm, pill_proto::notifications::PushEnvironment::Production, None, &"f".repeat(40), &pk, NOW).unwrap();
    assert!(keys.remove_device_push(&dev()).unwrap());
    assert!(!keys.remove_device_push(&dev()).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------ end to end

/// A relay that checks each push as pill.link does: its signature over the
/// canonical message, and that its envelope opens for the device.
#[derive(Default)]
struct Relay {
    posts: Mutex<Vec<(String, Value)>>,
    answer: Mutex<Option<RelayAnswer>>,
    /// What it answers the next posts, in order, before `answer`.
    answers: Mutex<VecDeque<RelayAnswer>>,
    /// How long it takes to answer: a slow relay.
    slow: Mutex<Option<Duration>>,
    /// How long each refused push was to wait before it went again.
    pauses: Mutex<Vec<Duration>>,
    /// Holds each such wait until a permit is given; none: no wait at all.
    gate: Mutex<Option<Arc<Semaphore>>>,
}

impl PushRelay for Relay {
    fn post<'a>(&'a self, url: &'a str, body: Zeroizing<String>) -> Pin<Box<dyn Future<Output = Result<RelayAnswer, String>> + Send + 'a>> {
        let body: Value = serde_json::from_str(&body).unwrap();
        self.posts.lock().unwrap().push((url.to_owned(), body));
        let next = self.answers.lock().unwrap().pop_front();
        let answer = next.or(*self.answer.lock().unwrap()).unwrap_or(RelayAnswer { status: 200, ..Default::default() });
        let slow = *self.slow.lock().unwrap();
        Box::pin(async move {
            if let Some(slow) = slow {
                tokio::time::sleep(slow).await;
            }
            Ok(answer)
        })
    }

    fn pause(&self, how_long: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        self.pauses.lock().unwrap().push(how_long);
        let gate = self.gate.lock().unwrap().clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.acquire().await.unwrap().forget();
            }
        })
    }
}

impl Relay {
    fn posts(&self) -> Vec<(String, Value)> {
        self.posts.lock().unwrap().clone()
    }
}

/// The signature of a posted push checks against its own key, over the
/// message the relay rebuilds; what it seals opens for the device.
fn opened(body: &Value, hub_id: &str) -> ClientNotification {
    let text = |k: &str| body[k].as_str().unwrap().to_owned();
    let hub_key: [u8; 32] = URL_SAFE_NO_PAD.decode(text("hub_key")).unwrap().try_into().unwrap();
    let nonce: [u8; 16] = URL_SAFE_NO_PAD.decode(text("nonce")).unwrap().try_into().unwrap();
    let ciphertext = URL_SAFE_NO_PAD.decode(text("ciphertext")).unwrap();
    let provider = serde_json::from_value(body["provider"].clone()).unwrap();
    let environment = serde_json::from_value(body["environment"].clone()).unwrap();
    let priority = match body["priority"].as_str().unwrap() {
        "high" => PushPriority::High,
        "normal" => PushPriority::Normal,
        _ => PushPriority::Silent,
    };
    let params = PushParams {
        provider,
        environment,
        priority,
        ttl_secs: body["ttl_secs"].as_u64().unwrap() as u32,
        device_token: Zeroizing::new(text("device_token")),
        ciphertext: ciphertext.clone(),
        collapse_id: body.get("collapse_id").and_then(Value::as_str).map(str::to_owned),
        topic: body.get("topic").and_then(Value::as_str).map(str::to_owned),
    };
    let message = push_crypto::push_sign_message(&text("origin"), body["ts"].as_u64().unwrap(), &nonce, &hub_key, &params);
    let sig = Signature::from_bytes(&URL_SAFE_NO_PAD.decode(text("sig")).unwrap().try_into().unwrap());
    VerifyingKey::from_bytes(&hub_key).unwrap().verify_strict(&message, &sig).expect("the relay's check");
    let plain = push_crypto::open(&device_key().0, hub_id, DEV, &ciphertext).expect("opens for the device");
    serde_json::from_slice(&plain).unwrap()
}

struct World {
    dir: std::path::PathBuf,
    record: Record,
    keys: Arc<Keys>,
    clock: Arc<ManualClock>,
    owner: MemberId,
    relay: Arc<Relay>,
    identity: Arc<pill_link_client::HubIdentity>,
    notifications: Arc<Notifications>,
    n: AtomicUsize,
    _transcripts: crate::transcripts::Transcripts,
}

impl World {
    async fn new(name: &str) -> World {
        World::weighing(name, true).await
    }

    /// One whose hub weighs in-app and push apart, or (`apart` false) does
    /// not offer that ([`FEATURE`]).
    async fn weighing(name: &str, apart: bool) -> World {
        let dir = scratch(name);
        let clock = Arc::new(ManualClock::at(NOW));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock.clone(), tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let relay = Arc::new(Relay::default());
        let identity = Arc::new(pill_link_client::HubIdentity::generate());
        let notifications = Notifications::new(record.clone(), keys.clone(), Lines::default(), clock.clone(), Some(identity.clone()), relay.clone(), apart);
        let w = World { dir, record, keys, clock, owner, relay, identity, notifications, n: AtomicUsize::new(0), _transcripts: transcripts };
        w.member("device.pair", json!({ "id": DEV, "name": "A phone", "public_key": format!("sha256:{}", "ab".repeat(32)) })).await;
        // The hub says, as it starts, its key at the relay; the owner turns the relay on.
        let found = pill_proto::command::ConnectionFound {
            local: "http://127.0.0.1:7420".into(),
            relay_available: Some(true),
            relay_hub_id: Some(w.identity.hub_id().to_string()),
            relay_hub_key: Some(w.identity.hub_key().to_string()),
            ..Default::default()
        };
        w.record.hub("found", Command::HubConnectionFound(found)).await.unwrap();
        w.member("workspace.set_connection", json!({ "relay": true })).await;
        w
    }

    async fn member(&self, name: &str, args: Value) -> Applied {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        let id = format!("test-{}", self.n.fetch_add(1, Ordering::SeqCst));
        self.record.apply(Envelope::new(id, pill_proto::Actor::Member { member: self.owner.clone() }, command)).await.unwrap_or_else(|err| panic!("{name}: {err:?}"))
    }

    async fn as_thread(&self, thread: &ThreadId, name: &str, args: Value) -> Applied {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        let id = format!("test-{}", self.n.fetch_add(1, Ordering::SeqCst));
        self.record.apply(Envelope::new(id, pill_proto::Actor::Thread { thread: thread.clone() }, command)).await.unwrap_or_else(|err| panic!("{name}: {err:?}"))
    }

    /// Posts a notice as an agent (a thread of no project), as the Inbox
    /// lists them and the hub pushes them (`pill_sync::notice_listed`).
    async fn agent_notice(&self, args: Value) -> Applied {
        let poster = poster();
        let exists = { let id = poster.clone(); self.record.read(move |s| s.find::<Thread>(id.as_str())).await.unwrap().is_some() };
        if !exists {
            self.member("thread.create", json!({ "id": poster, "title": "Notices" })).await;
        }
        self.as_thread(&poster, "notice.post", args).await
    }

    async fn register(&self) {
        let register = RegisterPush {
            provider: PushProvider::Apns,
            environment: Some(pill_proto::notifications::PushEnvironment::Sandbox),
            device_token: PushSecret(APNS_TOKEN.into()),
            push_public_key: PushSecret(URL_SAFE_NO_PAD.encode(device_key().1)),
            topic: Some("dev.pill.app".into()),
        };
        self.notifications.device_notice(self.owner.clone(), Some(DEV.into()), 1, pill_sync::DeviceNotice::RegisterPush(register)).await;
    }

    async fn device(&self) -> Device {
        self.record.read(|s| s.find::<Device>(DEV)).await.unwrap().unwrap()
    }

    /// Waits for the relay to have `n` posts.
    async fn posts(&self, n: usize) -> Vec<(String, Value)> {
        for _ in 0..200 {
            if self.relay.posts().len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.relay.posts()
    }

    fn hub_id(&self) -> String {
        self.identity.hub_id().to_string()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn a_registered_device_is_sent_a_signed_sealed_push_and_a_dead_token_is_let_go() {
    let w = World::new("push").await;
    w.register().await;
    // The record shows what the registration is, never its token or key.
    let row = w.device().await;
    let meta = row.push.clone().expect("registered");
    assert_eq!(meta.push_key_id, push_crypto::push_key_id(&device_key().1));
    assert_eq!((meta.provider, meta.enabled), (PushProvider::Apns, true));
    let shown = serde_json::to_string(&row).unwrap();
    assert!(!shown.contains(APNS_TOKEN) && !shown.contains(&URL_SAFE_NO_PAD.encode(device_key().1)), "{shown}");
    // A device of another member's, or a bad token, is refused.
    let bad = RegisterPush {
        provider: PushProvider::Apns,
        environment: Some(pill_proto::notifications::PushEnvironment::Sandbox),
        device_token: PushSecret("not-hex".into()),
        push_public_key: PushSecret(URL_SAFE_NO_PAD.encode(device_key().1)),
        topic: None,
    };
    assert!(w.notifications.register(&w.owner, &dev(), bad).await.is_err());

    let _watching = w.notifications.start();
    w.agent_notice(json!({ "text": "The build is green." })).await;
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1, "one push");
    let (url, body) = &posts[0];
    assert_eq!(url, "https://pill.link/v1/push/send");
    assert_eq!((body["provider"].as_str(), body["environment"].as_str(), body["topic"].as_str()), (Some("apns"), Some("sandbox"), Some("dev.pill.app")));
    let shown = opened(body, &w.hub_id());
    assert_eq!((shown.kind.as_str(), shown.body.as_str()), ("inbox_notice", "The build is green."));
    assert!(shown.deep_link.as_deref().unwrap().starts_with("pill://inbox/ntc_"), "{:?}", shown.deep_link);
    assert!(body.to_string().find("The build is green").is_none(), "the relay sees no words");

    // The relay says the token is dead: it is let go, kept and shown.
    *w.relay.answer.lock().unwrap() = Some(RelayAnswer { status: 410, drop_token: true, ..Default::default() });
    w.agent_notice(json!({ "text": "Another one." })).await;
    w.posts(2).await;
    for _ in 0..200 {
        if w.device().await.push.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(w.device().await.push.is_none());
    assert!(w.keys.get_member_push_devices(&w.owner).unwrap().is_empty());
}

impl World {
    /// The hub closed for a move's copy, as `mobility::export` closes it.
    async fn copying(&self) {
        self.record.freeze(true).await;
        self.keys.closed_for_copy().await;
    }

    /// The copy called off.
    async fn called_off(&self) {
        self.keys.opened_after_copy();
        self.record.freeze(false).await;
    }

    /// Whether the phone's registration is in `keys.db`, and in the record.
    async fn registered(&self) -> (bool, bool) {
        (!self.keys.push_device_ids().unwrap().is_empty(), self.device().await.push.is_some())
    }

    async fn unregister(&self) {
        self.notifications.device_notice(self.owner.clone(), Some(DEV.into()), 1, pill_sync::DeviceNotice::UnregisterPush).await;
    }
}

/// A device's registration goes from the vault and the record both, or, while
/// a move copies the hub, from neither: whoever lets it go, a relay that says
/// its token is dead or the device itself. The copy called off, what the
/// device asked is done, without its asking again.
#[tokio::test]
async fn a_registration_is_not_half_let_go_as_a_move_copies_the_hub() {
    let w = World::new("moving").await;
    w.keys.moves_with(&w.record);
    w.register().await;
    let _watching = w.notifications.start();
    assert_eq!(w.registered().await, (true, true), "the premise");

    w.copying().await;
    w.unregister().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(w.registered().await, (true, true), "neither, as it is copied");
    w.called_off().await;
    for _ in 0..500 {
        if w.registered().await == (false, false) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(w.registered().await, (false, false), "both, the copy called off");
    assert!(w.notifications.owed().is_empty());
    w.register().await;
    assert_eq!(w.registered().await, (true, true), "registered again");

    // The relay's word comes, and waits for the registrations' turn.
    *w.relay.answer.lock().unwrap() = Some(RelayAnswer { status: 410, drop_token: true, ..Default::default() });
    let turn = w.notifications.reg_lock.lock().await;
    w.agent_notice(json!({ "text": "The build is green." })).await;
    assert_eq!(w.posts(1).await.len(), 1);
    tokio::time::sleep(Duration::from_millis(200)).await;
    w.copying().await;
    drop(turn);
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(w.notifications.reg_lock.lock().await);
    w.called_off().await;
    assert_eq!(w.registered().await, (true, true), "let go on the relay's word");

    w.unregister().await;
    assert_eq!(w.registered().await, (false, false), "no copy under way");
}

/// A device that registers again after a move's copy refused its
/// unregistration keeps its registration: registered before the refused one
/// is made up for, or refused itself as the hub was still copied.
#[tokio::test]
async fn a_refused_unregistration_never_takes_a_later_registration() {
    for registers_while_copied in [false, true] {
        let w = World::new(&format!("owed-then-registered-{registers_while_copied}")).await;
        w.keys.moves_with(&w.record);
        w.register().await;
        w.copying().await;
        w.unregister().await;
        assert!(w.notifications.owed().contains(&dev()), "the premise: refused, and owed");
        if registers_while_copied {
            let said = w.notifications.register(&w.owner, &dev(), apns_registration()).await;
            assert!(said.is_err(), "the premise: refused too: {said:?}");
        }
        w.called_off().await;
        if !registers_while_copied {
            w.register().await;
        }
        assert!(w.notifications.owed().is_empty(), "owed no longer");
        // What the engine does as the record thaws.
        w.notifications.let_go_as_it_thaws().await;
        assert_eq!(w.registered().await, (true, true), "while copied: {registers_while_copied}");
        assert_eq!(w.keys.get_member_push_devices(&w.owner).unwrap()[0].token.as_str(), APNS_TOKEN);
    }
}

/// An unregistration refused just before the copy is called off is owed only
/// after the thaw is heard: what is owed is read once its turn is over.
#[tokio::test]
async fn an_unregistration_refused_just_before_the_thaw_is_not_missed() {
    let w = World::new("owed-late").await;
    w.keys.moves_with(&w.record);
    w.register().await;
    // As `let_go` stands, refused and yet to say so.
    let turn = w.notifications.reg_lock.lock().await;
    w.copying().await;
    let refused = w.keys.writing().await.expect_err("the premise: refused as it is copied");
    w.called_off().await;
    let thawing = tokio::spawn({
        let notifications = w.notifications.clone();
        async move { notifications.let_go_as_it_thaws().await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    w.notifications.not_let_go(&dev(), &refused);
    drop(turn);
    tokio::time::timeout(Duration::from_secs(5), thawing).await.expect("it ends").unwrap();
    assert!(w.notifications.owed().is_empty());
    assert_eq!(w.registered().await, (false, false));
}

/// What a registration the hub refuses for itself (another member's device,
/// a token no provider gives) says is no word of the device's: an
/// unregistration owed stays owed. So does one a second copy refuses.
#[tokio::test]
async fn an_owed_unregistration_outlives_a_bad_registration_and_a_second_copy() {
    let w = World::new("owed-again").await;
    w.keys.moves_with(&w.record);
    w.register().await;
    w.copying().await;
    w.unregister().await;
    let other = MemberId::parse("mem_01JD0000000000000000000009").unwrap();
    assert!(w.notifications.register(&other, &dev(), apns_registration()).await.is_err());
    w.called_off().await;
    w.copying().await;
    w.notifications.let_go_as_it_thaws().await;
    assert!(w.notifications.owed().contains(&dev()), "refused again");
    assert_eq!(w.registered().await, (true, true));
    w.called_off().await;
    w.notifications.let_go_as_it_thaws().await;
    assert!(w.notifications.owed().is_empty());
    assert_eq!(w.registered().await, (false, false));
}

/// The record can freeze once `keys.db` has let the registration go, before
/// the record is told: the record's row goes once it thaws. And a clear read
/// as `keys.db` is copied leaves its token there only until then.
#[tokio::test]
async fn a_registration_half_let_go_as_a_copy_began_goes_whole_once_it_is_called_off() {
    let w = World::new("half-let-go").await;
    w.keys.moves_with(&w.record);
    w.register().await;
    {
        let _held = w.notifications.reg_lock.lock().await;
        w.keys.remove_device_push(&dev()).unwrap();
        w.record.freeze(true).await;
        w.notifications.clear_record(&dev()).await;
    }
    // Refused too, a registration leaves nothing to keep: the rest still goes.
    w.keys.closed_for_copy().await;
    assert!(w.notifications.register(&w.owner, &dev(), apns_registration()).await.is_err());
    w.called_off().await;
    assert_eq!(w.registered().await, (false, true), "the premise: half let go");
    w.notifications.let_go_as_it_thaws().await;
    assert_eq!(w.registered().await, (false, false));

    w.register().await;
    let clear = w.clear().await;
    w.copying().await;
    w.notifications.on_event(clear).await;
    w.called_off().await;
    assert_eq!(w.registered().await, (true, false), "the premise: its token left in keys.db");
    w.notifications.let_go_as_it_thaws().await;
    assert_eq!(w.registered().await, (false, false));
}

/// The hub gone with its copy, nothing is owed here: this record never
/// thaws.
#[tokio::test]
async fn an_unregistration_after_the_hub_moved_is_not_owed() {
    let w = World::new("owed-moved").await;
    w.keys.moves_with(&w.record);
    w.register().await;
    w.record.found_demoted();
    w.unregister().await;
    assert!(w.notifications.owed().is_empty());
}

#[tokio::test]
async fn a_blocking_approval_carries_quick_approve_and_its_answer_dismisses_it() {
    let w = World::new("ask").await;
    w.register().await;
    let asker = ThreadId::parse("thr_01JD0000000000000000000008").unwrap();
    w.member("thread.create", json!({ "id": asker, "title": "Release" })).await;
    let _watching = w.notifications.start();
    let part = json!({ "id": "p1", "kind": "approve", "action": "Publish the build", "does": "Puts it on the internal track.", "where": "releases", "undo": "Pull the release." });
    let raised = w
        .as_thread(&asker, "ask.raise", json!({ "title": "Publish the build?", "context": "The build passed every check; publishing puts it on the internal track, and pulling it undoes that.", "blocking": true, "parts": [part] }))
        .await;
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1, "{raised:?}");
    let shown = opened(&posts[0].1, &w.hub_id());
    assert_eq!(shown.kind, "inbox_ask_blocking");
    assert_eq!(posts[0].1["priority"], "high");
    let quick = shown.quick_approve.expect("one approval part");
    assert_eq!(shown.collapse_id.as_deref(), Some(format!("ask:{}", quick.ask_id).as_str()));
    // The relay sees an opaque collapse id, never the ask's.
    let relayed = posts[0].1["collapse_id"].as_str().unwrap().to_owned();
    assert_eq!(relayed, push_crypto::relay_collapse_id(&device_key().1, shown.collapse_id.as_deref().unwrap()));
    assert!(!posts[0].1.to_string().contains(quick.ask_id.as_str()), "no ask id outside the envelope");
    assert_eq!(shown.badge, Some(1));
    // Answered: a silent push takes it away everywhere.
    w.member("ask.answer", json!({ "ask": quick.ask_id, "part": "p1", "value": { "kind": "yes" } })).await;
    let posts = w.posts(2).await;
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[1].1["priority"], "silent");
    let gone = opened(&posts[1].1, &w.hub_id());
    assert_eq!((gone.kind.as_str(), gone.badge), (DISMISS_KIND, Some(0)));
    assert_eq!(gone.collapse_id, shown.collapse_id);
    assert_eq!(posts[1].1["collapse_id"].as_str(), Some(relayed.as_str()), "the dismissal collapses onto it");
}

#[tokio::test]
async fn notify_user_is_limited_deduplicated_held_to_prefs_and_never_says_a_device() {
    let w = World::new("ping").await;
    w.register().await;
    let thread = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
    w.member("thread.create", json!({ "id": thread, "title": "Worker" })).await;
    let ping = |key: Option<&str>| json!({ "title": "Build green", "body": "All tests pass.", "dedupe_key": key });
    let status = |answer: &(String, Option<String>)| -> Value {
        assert!(answer.1.is_none(), "{:?}", answer.1);
        assert!(!answer.0.contains(DEV) && !answer.0.contains(APNS_TOKEN) && !answer.0.contains("apns"), "{}", answer.0);
        serde_json::from_str(&answer.0).unwrap()
    };
    let first = status(&w.notifications.notify_user(&thread, &ping(Some("build"))).await);
    assert_eq!(first, json!({ "status": "delivered", "channels_sent": ["mobile"] }));
    let sent = opened(&w.relay.posts()[0].1, &w.hub_id());
    assert_eq!((sent.kind.as_str(), sent.title.as_str()), ("agent_ping", "Build green"));
    assert_eq!(sent.deep_link.as_deref(), Some("pill://thread/thr_01JD0000000000000000000009"));
    assert_eq!(status(&w.notifications.notify_user(&thread, &ping(Some("build"))).await)["status"], "deduplicated");
    assert_eq!(status(&w.notifications.notify_user(&thread, &ping(None)).await)["status"], "delivered");
    assert_eq!(status(&w.notifications.notify_user(&thread, &ping(None)).await)["status"], "delivered");
    assert_eq!(status(&w.notifications.notify_user(&thread, &ping(None)).await)["status"], "rate_limited");
    assert_eq!(w.relay.posts().len(), 3);
    // Bad arguments are the tool's error.
    assert!(w.notifications.notify_user(&thread, &json!({ "body": "no title" })).await.1.is_some());

    // His choices hold it back.
    w.clock.advance(THREAD_WINDOW);
    w.member("member.set_notification_prefs", json!({ "categories": { "agent_pings": false } })).await;
    assert_eq!(status(&w.notifications.notify_user(&thread, &ping(None)).await), json!({ "status": "suppressed_by_prefs", "channels_sent": [] }));
    w.member("member.set_notification_prefs", json!({ "categories": { "agent_pings": true } })).await;
    // Pushes turned off on the device: nowhere to go.
    w.member("device.set_push_meta", json!({ "device": DEV, "enabled": false })).await;
    assert_eq!(status(&w.notifications.notify_user(&thread, &ping(None)).await)["status"], "no_capable_device");
    assert_eq!(w.relay.posts().len(), 3);
}

#[tokio::test]
async fn a_test_goes_whatever_the_choices_and_a_revoked_device_is_let_go() {
    let w = World::new("test").await;
    w.register().await;
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "enabled": false })).await;
    w.agent_notice(json!({ "text": "Held back." })).await;
    w.member("notifications.test", json!({})).await;
    let posts = w.posts(1).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(w.relay.posts().len(), 1, "the notice was held back, the test was not");
    assert_eq!(opened(&posts[0].1, &w.hub_id()).title, "Test notification");
    w.member("device.revoke", json!({ "device": DEV })).await;
    for _ in 0..200 {
        if w.keys.get_member_push_devices(&w.owner).unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(w.keys.get_member_push_devices(&w.owner).unwrap().is_empty());
}

#[test]
fn the_record_commands_keep_choices_and_never_a_token() {
    // A member's patch is checked by the record (`reduce/notifications.rs`);
    // here, that the hub's tool is listed to agents and never to contacts.
    let caps = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
    assert!(crate::tools::allowed(TOOL, &crate::tools::AssistantCaller::Worker { drafts_outward: false }));
    assert!(crate::tools::allowed(TOOL, &crate::tools::AssistantCaller::Hive));
    assert!(crate::tools::allowed(TOOL, &crate::tools::AssistantCaller::Owner));
    assert!(!crate::tools::allowed(TOOL, &crate::tools::AssistantCaller::Contact(caps.into())));
    assert!(crate::tools::hub_tools(None).iter().any(|tool| tool.name == TOOL));
}

/// The thread `World::agent_notice` posts from.
fn poster() -> ThreadId {
    ThreadId::parse("thr_01JD0000000000000000000030").unwrap()
}

/// Waits until `done` holds, or two seconds pass.
async fn eventually(mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_cleared_or_switched_off_device_is_sent_nothing_and_its_token_goes() {
    let w = World::new("cleared").await;
    w.register().await;
    let _watching = w.notifications.start();
    // Switched off: no alert, and no silent dismissal either.
    w.member("device.set_push_meta", json!({ "device": DEV, "enabled": false })).await;
    let asker = ThreadId::parse("thr_01JD0000000000000000000008").unwrap();
    w.member("thread.create", json!({ "id": asker, "title": "Release" })).await;
    let part = json!({ "id": "p1", "kind": "approve", "action": "Publish", "does": "Publishes it.", "where": "releases", "undo": "Pull it." });
    let raised = w.as_thread(&asker, "ask.raise", json!({ "title": "Publish?", "context": "It passed every check; publishing puts it out, pulling it undoes that.", "blocking": true, "parts": [part] })).await;
    let ask = raised.events.iter().find(|e| e.kind == EventKind::AskRaised).map(|e| e.row.id.clone()).unwrap();
    w.member("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "no" } })).await;
    w.agent_notice(json!({ "text": "Nothing for a device switched off." })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty(), "{:?}", w.relay.posts());
    // On again, then cleared by the member: no post, and its token goes.
    w.member("device.set_push_meta", json!({ "device": DEV, "enabled": true })).await;
    w.member("device.set_push_meta", json!({ "device": DEV, "clear": true })).await;
    let keys = w.keys.clone();
    let owner = w.owner.clone();
    eventually(|| keys.get_member_push_devices(&owner).unwrap().is_empty()).await;
    assert!(w.keys.get_member_push_devices(&w.owner).unwrap().is_empty(), "the token is let go");
    w.agent_notice(json!({ "text": "Nor for one let go." })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty());
}

#[tokio::test]
async fn a_kept_token_the_record_no_longer_names_is_never_sent_to_and_pruned() {
    let w = World::new("prune").await;
    w.register().await;
    // A token kept with no registration in the record (as a clear the hub
    // missed would leave): never sent to, and let go at start.
    let command = DeviceSetPushMeta { device: dev(), meta: None, enabled: None, clear: true };
    w.record.hub("clear-behind", pill_proto::Command::HubDevicePush(command)).await.unwrap();
    assert_eq!(w.keys.get_member_push_devices(&w.owner).unwrap().len(), 1, "the premise: still kept");
    let thread = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
    w.member("thread.create", json!({ "id": thread, "title": "Worker" })).await;
    let said: Value = serde_json::from_str(&w.notifications.notify_user(&thread, &json!({ "title": "t" })).await.0).unwrap();
    assert_eq!(said["status"], "no_capable_device");
    assert!(w.relay.posts().is_empty());
    w.notifications.prune().await;
    assert!(w.keys.get_member_push_devices(&w.owner).unwrap().is_empty());
}

#[tokio::test]
async fn a_notice_from_a_sealed_projects_thread_naming_no_project_is_sealed() {
    let w = World::new("sealed").await;
    w.register().await;
    let compartment = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F01";
    let project = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01";
    w.member("compartment.create", json!({ "id": compartment, "name": "Client", "sealed": true })).await;
    w.member("project.create", json!({ "id": project, "name": "Client work" })).await;
    w.member("project.set_compartment", json!({ "project": project, "compartment": compartment })).await;
    let inside = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
    w.member("thread.create", json!({ "id": inside, "project": project, "title": "Client merger memo" })).await;
    let _watching = w.notifications.start();
    // Posted by the thread with no project named, and about it with none.
    w.as_thread(&inside, "notice.post", json!({ "text": "The merger memo for Client work is drafted." })).await;
    w.as_thread(&inside, "notice.post", json!({ "text": "Client merger memo: stuck", "thread": inside })).await;
    let posts = w.posts(2).await;
    assert_eq!(posts.len(), 2);
    for (_, body) in &posts {
        let shown = opened(body, &w.hub_id());
        assert_eq!((shown.title.as_str(), shown.body.as_str()), ("New notice", SEALED_BODY), "{shown:?}");
        assert_eq!(shown.project_name, None);
        assert_eq!(shown.project_id.as_ref().map(ProjectId::as_str), Some(project));
    }
    // The project's own switch holds them too.
    w.member("project.set_notifications", json!({ "project": project, "can_notify": false })).await;
    w.as_thread(&inside, "notice.post", json!({ "text": "Another." })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 2);
}

#[test]
fn a_workspace_routine_is_never_given_notify_user() {
    assert!(crate::tools::WORKSPACE_ROUTINE_HELD.contains(&TOOL));
    let held = crate::tools::held_to_workspace_routine(crate::tools::hub_tools(None));
    assert!(!held.iter().any(|tool| tool.name == TOOL));
}

#[tokio::test]
async fn one_phone_registered_as_a_new_device_is_sent_to_once() {
    let w = World::new("repair").await;
    w.register().await;
    // The phone is paired again as another device, the first not revoked,
    // and registers the same push key.
    w.member("device.pair", json!({ "id": OTHER_DEV, "name": "The phone again", "public_key": format!("sha256:{}", "cd".repeat(32)) })).await;
    let register = RegisterPush {
        provider: PushProvider::Apns,
        environment: None,
        device_token: PushSecret(APNS_TOKEN.into()),
        push_public_key: PushSecret(URL_SAFE_NO_PAD.encode(device_key().1)),
        topic: None,
    };
    w.notifications.device_notice(w.owner.clone(), Some(OTHER_DEV.into()), 2, pill_sync::DeviceNotice::RegisterPush(register)).await;
    let kept = w.keys.get_member_push_devices(&w.owner).unwrap();
    assert_eq!(kept.iter().map(|p| p.device.clone()).collect::<Vec<_>>(), vec![other_dev()], "the older device's registration went");
    assert_eq!(kept[0].environment, pill_proto::notifications::PushEnvironment::Production, "none said: production");
    assert!(w.device().await.push.is_none(), "and the record says so");
}

#[tokio::test]
async fn a_dismissal_is_pushed_only_where_a_notification_was() {
    let w = World::new("dismiss").await;
    w.register().await;
    let _watching = w.notifications.start();
    // A notice that was never pushed (the member's switch off) ages out:
    // no silent push.
    w.member("member.set_notification_prefs", json!({ "enabled": false })).await;
    let posted = w.agent_notice(json!({ "text": "Held back." })).await;
    let notice = posted.events.iter().find(|e| e.kind == EventKind::NoticePosted).map(|e| e.row.id.clone()).unwrap();
    // Read by the engine while the switch is still off.
    tokio::time::sleep(Duration::from_millis(150)).await;
    w.member("member.set_notification_prefs", json!({ "enabled": true })).await;
    w.member("notice.dismiss", json!({ "notice": notice })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty(), "{:?}", w.relay.posts());
    // One that was pushed is dismissed with a silent push, once.
    let posted = w.agent_notice(json!({ "text": "Shown." })).await;
    let notice = posted.events.iter().find(|e| e.kind == EventKind::NoticePosted).map(|e| e.row.id.clone()).unwrap();
    w.posts(1).await;
    w.member("notice.dismiss", json!({ "notice": notice })).await;
    let posts = w.posts(2).await;
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[1].1["priority"], "silent");
    assert!(!w.notifications.take_pushed(&w.owner, &format!("notice:{notice}")), "forgotten once dismissed");
}

/// A notice withdrawn as stale (`notice.withdraw`) or superseded by a new
/// one (`notice.post`'s `supersedes`) takes its pushed notification away
/// with a silent push, as a dismissal does.
#[tokio::test]
async fn a_withdrawn_or_superseded_notice_takes_its_notification_away() {
    let w = World::new("withdraw").await;
    w.register().await;
    let _watching = w.notifications.start();
    let posted_id = |applied: &Applied| applied.events.iter().find(|e| e.kind == EventKind::NoticePosted).map(|e| e.row.id.clone()).unwrap();
    let first = posted_id(&w.agent_notice(json!({ "text": "Draft 1 is ready." })).await);
    w.posts(1).await;
    w.member("notice.withdraw", json!({ "notice": first, "note": "Draft 2 replaced it." })).await;
    let posts = w.posts(2).await;
    assert_eq!(posts[1].1["priority"], "silent");
    assert!(!w.notifications.take_pushed(&w.owner, &format!("notice:{first}")), "forgotten once withdrawn");

    let second = posted_id(&w.agent_notice(json!({ "text": "Stage 1 is done." })).await);
    w.posts(3).await;
    let delivered = w.as_thread(&poster(), "notice.post", json!({ "text": "The release is delivered.", "supersedes": [second] })).await;
    assert_eq!(delivered.events.iter().filter(|e| e.kind == EventKind::NoticeWithdrawn).count(), 1);
    // The delivery pushed, and the superseded one taken away silently.
    let posts = w.posts(5).await;
    assert_eq!(posts.iter().filter(|(_, body)| body["priority"] == "silent").count(), 2, "{posts:?}");
    assert!(!w.notifications.take_pushed(&w.owner, &format!("notice:{second}")), "forgotten once superseded");
}

/// A release found is pushed only where the member turned Updates on, once
/// per release, opening Settings' Updates; a newer one takes its place, and
/// its update beginning, or the offer going, takes it away.
#[tokio::test]
async fn a_release_found_is_pushed_once_where_updates_are_on_and_leaves_as_its_update_begins() {
    let w = World::new("updates").await;
    w.register().await;
    let _watching = w.notifications.start();
    let n = AtomicUsize::new(0);
    let look = |version: Option<&str>, updates_hub: bool, notes: &str| {
        let available = version.map(|v| pill_proto::fleet::UpdateAvailable {
            version: v.into(), manifest_seq: 1, published_at: 1, notes: notes.into(), checked_at: 1, interrupts_threads: false, updates_nodes: true, updates_hub,
        });
        let checked = pill_proto::fleet::UpdateChecked { available, running: "0.1.0".into(), channel: Some("stable".into()) };
        let id = format!("look-{}", n.fetch_add(1, Ordering::SeqCst));
        let record = w.record.clone();
        async move { record.hub(id, Command::HubUpdateChecked(checked)).await.unwrap() }
    };
    // Off by default.
    look(Some("0.2.0"), true, "").await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty(), "{:?}", w.relay.posts());

    w.member("member.set_notification_prefs", json!({ "categories": { "updates": true } })).await;
    look(Some("0.3.0+1a2b3c"), true, "## Calmer **mornings**\n\n- One thing\n").await;
    let posts = w.posts(1).await;
    let said = opened(&posts[0].1, &w.hub_id());
    assert_eq!((said.kind.as_str(), said.title.as_str(), said.body.as_str()), ("update_available", "Pill 0.3.0 available", "Calmer mornings"));
    assert_eq!((said.deep_link.as_deref(), said.collapse_id.as_deref(), said.project_id), (Some(UPDATES_LINK), Some(UPDATE_COLLAPSE_ID), None));
    assert_eq!(posts[0].1["priority"], "normal");
    assert!(said.badge.is_none(), "the badge counts what waits for an answer");

    // The update begins: taken away, silently.
    w.member("fleet.update_start", json!({})).await;
    assert_eq!(w.posts(2).await[1].1["priority"], "silent");
    w.member("fleet.update_cancel", json!({})).await;

    // One withdrawn is taken away too.
    look(Some("0.4.0"), true, "no headline here").await;
    let said = opened(&w.posts(3).await[2].1, &w.hub_id());
    assert_eq!((said.title.as_str(), said.body.as_str()), ("Pill 0.4.0 available", "Open Updates to review and install."));
    look(None, true, "").await;
    assert_eq!(w.posts(4).await[3].1["priority"], "silent");

    // For the machines alone: said once, though a machine comes and goes.
    look(Some("0.1.0"), false, "").await;
    assert_eq!(opened(&w.posts(5).await[4].1, &w.hub_id()).title, "Pill 0.1.0 for machines");
    look(None, true, "").await;
    w.posts(6).await;
    look(Some("0.1.0"), false, "").await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 6, "not said again");
}

/// In-app alerts off and the push on, a window in front elsewhere: nothing
/// there would say the release, so the phone is pushed to all the same.
/// With the alerts on, the window says it and the phone keeps quiet.
#[tokio::test]
async fn a_release_is_pushed_past_a_window_in_front_that_would_not_say_it() {
    let updates = |updates_in_app| MemberNotificationPrefs { updates_in_app, categories: BTreeMap::from([(NotificationCategory::Updates, true), (NotificationCategory::TaskDone, true)]), ..Default::default() };
    assert_eq!(evaluate_notification(&updates(false), &candidate(NotificationCategory::Updates), Some(&dev()), true), Ok(()));
    assert_eq!(evaluate_notification(&updates(true), &candidate(NotificationCategory::Updates), Some(&dev()), true), Err(Suppressed::FocusedElsewhere));
    assert_eq!(evaluate_notification(&updates(false), &candidate(NotificationCategory::TaskDone), Some(&dev()), true), Err(Suppressed::FocusedElsewhere), "only of a release");

    for (in_app, pushes) in [(false, 1), (true, 0)] {
        let w = World::new(if in_app { "updates-said" } else { "updates-unsaid" }).await;
        w.register().await;
        let _watching = w.notifications.start();
        w.member("member.set_notification_prefs", json!({ "categories": { "updates": true }, "updates_in_app": in_app })).await;
        w.notifications.device_notice(w.owner.clone(), Some(OTHER_DEV.into()), 7, pill_sync::DeviceNotice::Focus(Focus { focused: true, surface: None })).await;
        let available = pill_proto::fleet::UpdateAvailable { version: "0.3.0".into(), manifest_seq: 1, published_at: 1, notes: String::new(), checked_at: 1, interrupts_threads: false, updates_nodes: true, updates_hub: true };
        let checked = pill_proto::fleet::UpdateChecked { available: Some(available), running: "0.1.0".into(), channel: Some("stable".into()) };
        w.record.hub("look", Command::HubUpdateChecked(checked)).await.unwrap();
        w.posts(pushes).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(w.relay.posts().len(), pushes, "in-app alerts {in_app}");
    }
}

#[tokio::test]
async fn a_slow_relay_holds_up_no_other_notification() {
    let w = World::new("slow").await;
    w.register().await;
    *w.relay.slow.lock().unwrap() = Some(Duration::from_secs(3));
    let _watching = w.notifications.start();
    let started = std::time::Instant::now();
    w.agent_notice(json!({ "text": "One." })).await;
    w.agent_notice(json!({ "text": "Two." })).await;
    w.agent_notice(json!({ "text": "Three." })).await;
    let posts = w.posts(3).await;
    assert_eq!(posts.len(), 3, "each went without waiting for the last");
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
}

#[test]
fn a_device_is_in_use_while_any_of_its_lines_is() {
    let n = Notifications::new(
        crate::record::Record::stopped(),
        Arc::new(Keys::open(&scratch("focus").join("keys.db"), &scratch("focus-key").join("local.key")).unwrap()),
        Lines::default(),
        Arc::new(ManualClock::at(NOW)),
        None,
        Arc::new(Relay::default()),
        true,
    );
    let member = MemberId::parse("mem_01JD0000000000000000000003").unwrap();
    let on = Focus { focused: true, surface: None };
    let off = Focus { focused: false, surface: None };
    n.focus(&member, &dev(), 1, &on);
    n.focus(&member, &dev(), 2, &on);
    assert!(n.device_focused(&dev()));
    assert!(n.focused_elsewhere(&member, Some(&other_dev())));
    // One tab closes: the device is still in use.
    n.focus(&member, &dev(), 1, &off);
    assert!(n.device_focused(&dev()));
    n.focus(&member, &dev(), 2, &off);
    assert!(!n.device_focused(&dev()));
    assert!(!n.focused_elsewhere(&member, Some(&other_dev())));
}

fn thread_row(turn_by: Value) -> Thread {
    let mut row = json!({
        "id": "thr_01JD0000000000000000000001", "project": null, "title": "Plan the launch", "role": null, "state": "warm",
        "origin": { "kind": "member", "member": "mem_01JD0000000000000000000003" },
        "parent": null, "pinned": false, "snoozed_until": null, "last_seq": 3, "last_line": "Done.", "last_at": 1794873600000u64,
        "rev": 2, "created_rev": 1
    });
    if !turn_by.is_null() {
        row["turn_by"] = turn_by;
    }
    serde_json::from_value(row).unwrap()
}

#[test]
fn only_a_turn_a_member_asked_for_notifies() {
    let roles = HashMap::new();
    let by_member = thread_row(json!({ "kind": "member", "member": "mem_01JD0000000000000000000003" }));
    assert_eq!(turn_category(&by_member, &roles), Some((NotificationCategory::ThreadDone, "thread")));
    for by in [json!({ "kind": "thread", "thread": "thr_01JD0000000000000000000002" }), json!({ "kind": "hub" }), Value::Null] {
        assert_eq!(turn_category(&thread_row(by.clone()), &roles), None, "{by}");
    }
}

/// A Home thread the member forked (`thread.fork`) is his own: its done
/// turn is told as any Home thread's. A helper or a hand-off under another
/// thread never is.
#[test]
fn a_home_fork_is_told_done_and_a_helper_or_a_handoff_never() {
    let roles = HashMap::new();
    let under = |as_: &str| -> Thread {
        let mut row = thread_row(json!({ "kind": "member", "member": "mem_01JD0000000000000000000003" }));
        row.parent = Some(serde_json::from_value(json!({ "thread": "thr_01JD0000000000000000000002", "as": as_ })).unwrap());
        row
    };
    assert_eq!(done_category(&under("fork"), &roles), Some((NotificationCategory::ThreadDone, "thread")), "a fork is the member's own");
    assert_eq!(turn_category(&under("fork"), &roles), Some((NotificationCategory::ThreadDone, "thread")), "a fork's turn he asked for");
    assert_eq!(done_category(&under("helper"), &roles), None, "a helper");
    assert_eq!(done_category(&under("handoff"), &roles), None, "a hand-off");
}

const HIVE: &str = "rol_01JD0000000000000000000001";
const WORKHORSE: &str = "rol_01JD0000000000000000000002";
const MEMBER: &str = "mem_01JD0000000000000000000003";

fn project_roles() -> HashMap<RoleId, Role> {
    let role = |id: &str, project_role: &str| -> Role {
        serde_json::from_value(json!({ "id": id, "scope": { "kind": "project", "project": PRJ }, "name": project_role, "project_role": project_role, "rev": 0, "created_rev": 0 })).unwrap()
    };
    [role(HIVE, "hive"), role(WORKHORSE, "workhorse")].into_iter().map(|r| (r.id.clone(), r)).collect()
}

/// A project thread opened as `origin`, in `role`, its last turn `turn_by`'s.
fn project_thread(origin: Value, role: Option<&str>, turn_by: Value, more: Value) -> Thread {
    let mut row = json!({
        "id": "thr_01JD0000000000000000000001", "project": PRJ, "title": "Plan the launch", "role": role, "state": "warm",
        "origin": origin, "parent": null, "pinned": false, "snoozed_until": null, "last_seq": 3, "last_line": "Done.", "last_at": 1794873600000u64,
        "rev": 2, "created_rev": 1
    });
    if !turn_by.is_null() {
        row["turn_by"] = turn_by;
    }
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        row[key] = value;
    }
    serde_json::from_value(row).unwrap()
}

/// "Discussions done" is every discussion listed under the member's
/// Discussions: his own, one he brought in, and one Hive or an agent opened
/// that he took up (pinned or replied in). "Agent activity" is the rest of
/// Hive's, the project's Agent Activity, as the app lists it.
#[test]
fn a_members_discussion_and_agent_activity_are_told_apart_as_the_app_lists_them() {
    let roles = project_roles();
    let member_origin = json!({ "kind": "member", "member": MEMBER });
    let by_member = json!({ "kind": "member", "member": MEMBER });
    let by_thread = json!({ "kind": "thread", "thread": "thr_01JD0000000000000000000002" });
    let discussion = Some((NotificationCategory::DiscussionDone, "discussion"));
    let activity = Some((NotificationCategory::AgentActivity, "discussion"));

    // The member's own, in Hive's role or none yet: Discussions done, and
    // only for a turn he asked for.
    for role in [Some(HIVE), None] {
        assert_eq!(done_category(&project_thread(member_origin.clone(), role, by_member.clone(), json!({})), &roles), discussion, "{role:?}");
        assert_eq!(turn_category(&project_thread(member_origin.clone(), role, by_member.clone(), json!({})), &roles), discussion, "{role:?}");
        assert_eq!(turn_category(&project_thread(member_origin.clone(), role, by_thread.clone(), json!({})), &roles), None, "{role:?}");
    }
    // One he brought in is his too.
    assert_eq!(done_category(&project_thread(json!({ "kind": "import", "from": "past" }), Some(HIVE), by_member.clone(), json!({})), &roles), discussion);

    let hub_origin = json!({ "kind": "hub", "why": "An item went stuck" });
    let agent_origin = json!({ "kind": "thread", "thread": "thr_01JD0000000000000000000002" });
    for origin in [hub_origin.clone(), agent_origin.clone()] {
        // Hive's, opened by the hub or by an agent, the member never in it:
        // Agent activity, whatever woke the turn.
        for by in [by_thread.clone(), json!({ "kind": "hub" }), Value::Null] {
            assert_eq!(turn_category(&project_thread(origin.clone(), Some(HIVE), by.clone(), json!({})), &roles), activity, "{origin} {by}");
        }
        // The member answered in it: it is his now, under Discussions, and
        // his turn is told as Discussions done (on by default), never lost
        // to an opt-in category.
        assert_eq!(turn_category(&project_thread(origin.clone(), Some(HIVE), by_member.clone(), json!({})), &roles), discussion, "{origin} by_member");
        // Pinned: his too. An agent's turn in it tells nothing (as before
        // the split: only a turn he asked for), his own Discussions done.
        assert_eq!(turn_category(&project_thread(origin.clone(), Some(HIVE), by_thread.clone(), json!({ "pinned": true })), &roles), None, "{origin} pinned");
        assert_eq!(turn_category(&project_thread(origin.clone(), Some(HIVE), by_member.clone(), json!({ "pinned": true })), &roles), discussion, "{origin} pinned by_member");
        // With no role it is in neither list (the app's `isAgentDiscussion`
        // asks for Hive's role): no Agent activity.
        assert_eq!(turn_category(&project_thread(origin.clone(), None, by_thread.clone(), json!({})), &roles), None, "{origin} no role");
        // Never in another role: a worker's own thread is no discussion.
        assert_eq!(turn_category(&project_thread(origin.clone(), Some(WORKHORSE), by_thread.clone(), json!({})), &roles), None, "{origin}");
        // Nor a helper.
        let helper = json!({ "parent": { "thread": "thr_01JD0000000000000000000002", "as": "helper" } });
        assert_eq!(turn_category(&project_thread(origin.clone(), Some(HIVE), by_thread.clone(), helper), &roles), None, "{origin}");
    }
    // A hand-off is a discussion of its own.
    let handoff = json!({ "parent": { "thread": "thr_01JD0000000000000000000002", "as": "handoff" } });
    assert_eq!(turn_category(&project_thread(agent_origin.clone(), Some(HIVE), by_thread.clone(), handoff), &roles), activity);
    // A channel's or a View's discussion is the member's, as listed.
    for origin in [json!({ "kind": "channel", "channel": "imessage", "contact": "ctc_01JD0000000000000000000006" }), json!({ "kind": "page", "page": "spg_01JD0000000000000000000007" })] {
        assert_eq!(turn_category(&project_thread(origin.clone(), Some(HIVE), by_member.clone(), json!({})), &roles), discussion, "{origin}");
        assert_eq!(turn_category(&project_thread(origin.clone(), Some(HIVE), by_thread.clone(), json!({})), &roles), None, "{origin}");
    }
    // A hidden check-in, or a worker the hub dispatched on an item: neither.
    let check_in = json!({ "kind": "hub", "why": "Hive check-in", "hidden": true, "scope": { "kind": "project", "project": PRJ } });
    assert_eq!(turn_category(&project_thread(check_in, Some(HIVE), by_thread.clone(), json!({})), &roles), None);
    let dispatched = json!({ "kind": "hub", "why": "Ready work", "scope": { "kind": "item", "item": "itm_01JD0000000000000000000004" } });
    assert_eq!(turn_category(&project_thread(dispatched.clone(), Some(HIVE), by_thread.clone(), json!({})), &roles), None);
    assert_eq!(turn_category(&project_thread(dispatched, Some(WORKHORSE), by_thread.clone(), json!({})), &roles), None);
    // A routine's run is never one.
    assert_eq!(turn_category(&project_thread(json!({ "kind": "routine", "routine": "rtn_01JD0000000000000000000005", "listed": true }), Some(HIVE), by_member.clone(), json!({})), &roles), None);
}

/// Agent activity tells only of a discussion that settled: none while a
/// message still waits for a turn of its own. The member's own discussion
/// tells of his turn whatever waits.
#[test]
fn agent_activity_waits_for_the_discussion_to_settle() {
    let roles = project_roles();
    let waiting = json!({ "queued": [{ "id": "q1", "text": "And the copy?", "by": { "kind": "thread", "thread": "thr_01JD0000000000000000000002" }, "at": 1794873600001u64 }] });
    let agent_origin = json!({ "kind": "thread", "thread": "thr_01JD0000000000000000000002" });
    let by_thread = json!({ "kind": "thread", "thread": "thr_01JD0000000000000000000002" });
    let busy = project_thread(agent_origin.clone(), Some(HIVE), by_thread.clone(), waiting.clone());
    assert!(!busy.queued.is_empty(), "the fixture queues a message");
    assert_eq!(turn_category(&busy, &roles), None);
    assert_eq!(turn_category(&project_thread(agent_origin.clone(), Some(HIVE), by_thread.clone(), json!({ "queued": [] })), &roles), Some((NotificationCategory::AgentActivity, "discussion")));
    // Read after the next turn already took the queued message: nothing
    // waits, but the discussion is busy again, so still nothing. A turn that
    // ended leaves it warm (or asleep, parked) and tells.
    for state in ["running", "queued"] {
        assert_eq!(turn_category(&project_thread(agent_origin.clone(), Some(HIVE), by_thread.clone(), json!({ "state": state })), &roles), None, "{state}");
    }
    for state in ["warm", "asleep", "parked"] {
        assert_eq!(turn_category(&project_thread(agent_origin.clone(), Some(HIVE), by_thread.clone(), json!({ "state": state })), &roles), Some((NotificationCategory::AgentActivity, "discussion")), "{state}");
    }
    let by_member = json!({ "kind": "member", "member": MEMBER });
    assert_eq!(turn_category(&project_thread(json!({ "kind": "member", "member": MEMBER }), Some(HIVE), by_member.clone(), waiting), &roles), Some((NotificationCategory::DiscussionDone, "discussion")));
    assert_eq!(turn_category(&project_thread(json!({ "kind": "member", "member": MEMBER }), Some(HIVE), by_member, json!({ "state": "running" })), &roles), Some((NotificationCategory::DiscussionDone, "discussion")));
}

/// Agent activity goes quietly, one per thread replacing the last, and
/// within limits of its own (a thread's and a project's, as an agent's
/// pings, never spending theirs); the member's own discussion keeps its
/// sound.
#[tokio::test]
async fn agent_activity_is_quiet_collapsed_per_thread_and_limited() {
    let w = World::new("activity").await;
    w.register().await;
    w.member("member.set_notification_prefs", json!({ "categories": { "agent_activity": true } })).await;
    let roles = project_roles();
    let by_thread = json!({ "kind": "thread", "thread": "thr_01JD0000000000000000000002" });
    let agent = |id: &str| {
        let mut row = project_thread(json!({ "kind": "thread", "thread": "thr_01JD0000000000000000000002" }), Some(HIVE), by_thread.clone(), json!({}));
        row.id = ThreadId::parse(id).unwrap();
        row
    };
    let coordinator = agent("thr_01JD0000000000000000000011");
    for n in 1..=THREAD_PINGS_MOST {
        w.notifications.turn_done(&coordinator, &roles, HowEnded::Completed, None).await;
        // Each posted before the next, which would else take its place.
        w.posts(n).await;
    }
    let posts = w.posts(THREAD_PINGS_MOST).await;
    assert_eq!(posts.len(), THREAD_PINGS_MOST);
    for (_, body) in &posts {
        let relayed = push_crypto::relay_collapse_id(&device_key().1, "thread:thr_01JD0000000000000000000011");
        assert_eq!(body["collapse_id"].as_str(), Some(relayed.as_str()), "collapsed per thread at the relay");
        let sent = opened(body, &w.hub_id());
        assert_eq!(sent.kind, "agent_activity");
        assert_eq!(sent.sound.as_deref(), Some(QUIET_SOUND), "quiet");
        assert_eq!(sent.collapse_id.as_deref(), Some("thread:thr_01JD0000000000000000000011"));
        assert_eq!(sent.deep_link.as_deref(), Some("pill://discussion/thr_01JD0000000000000000000011"));
    }
    // The thread's limit: one more tells nothing.
    w.notifications.turn_done(&coordinator, &roles, HowEnded::Completed, None).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(w.relay.posts().len(), THREAD_PINGS_MOST, "the thread's limit");
    // Its pings are counted apart: an agent's ping still goes.
    let home = ThreadId::parse("thr_01JD0000000000000000000019").unwrap();
    w.member("thread.create", json!({ "id": home, "title": "Worker" })).await;
    let said: Value = serde_json::from_str(&w.notifications.notify_user(&home, &json!({ "title": "Build green" })).await.0).unwrap();
    assert_eq!(said["status"], "delivered");
    let mut sent = THREAD_PINGS_MOST + 1;
    // The project's limit: other threads of the project fill it, then stop.
    let mut n = 20;
    while sent < 1 + PROJECT_PINGS_MOST {
        let other = agent(&format!("thr_01JD00000000000000000000{n}"));
        w.notifications.turn_done(&other, &roles, HowEnded::Completed, None).await;
        n += 1;
        sent += 1;
        w.posts(sent).await;
    }
    w.notifications.turn_done(&agent("thr_01JD0000000000000000000099"), &roles, HowEnded::Completed, None).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(w.relay.posts().len(), 1 + PROJECT_PINGS_MOST, "the project's limit");
    // A window later the coordinator tells again.
    w.clock.advance(PROJECT_WINDOW);
    w.notifications.turn_done(&coordinator, &roles, HowEnded::Completed, None).await;
    assert_eq!(w.posts(2 + PROJECT_PINGS_MOST).await.len(), 2 + PROJECT_PINGS_MOST);

    // The member's own discussion: his turn, with sound, never limited.
    let by_member = json!({ "kind": "member", "member": w.owner });
    let mut own = project_thread(json!({ "kind": "member", "member": w.owner }), Some(HIVE), by_member, json!({}));
    own.id = ThreadId::parse("thr_01JD0000000000000000000012").unwrap();
    let before = w.relay.posts().len();
    for i in 0..THREAD_PINGS_MOST + 1 {
        w.notifications.turn_done(&own, &roles, HowEnded::Completed, None).await;
        w.posts(before + i + 1).await;
    }
    let posts = w.relay.posts();
    assert_eq!(posts.len(), before + THREAD_PINGS_MOST + 1, "never limited");
    let sent = opened(&posts[before].1, &w.hub_id());
    assert_eq!((sent.kind.as_str(), sent.sound.as_deref()), ("discussion_done", Some("default")));
}

#[test]
fn agent_text_loses_its_bidi_controls() {
    let ping = read_ping(&json!({ "title": "Build \u{202E}neerg\u{202C} done", "body": "\u{2066}ok\u{2069}" })).unwrap();
    assert_eq!((ping.title.as_str(), ping.body.as_str()), ("Build neerg done", "ok"));
    assert!(!ping.title.chars().any(is_bidi_control));
    assert_eq!(without_bidi("Ask \u{202D}x\u{202C}?"), "Ask x?");
}

#[test]
fn a_keyed_pings_collapse_id_fits_a_device_and_is_its_scopes_alone() {
    let home = "thread:thr_01JD0000000000000000000009";
    let key = "k".repeat(DEDUPE_KEY_MOST);
    let id = ping_collapse_id(home, &key);
    assert!(id.chars().count() <= 64, "{id}");
    assert_eq!(id.len(), 37);
    assert!(id.starts_with("ping:") && id[5..].bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{id}");
    assert_eq!(id, ping_collapse_id(home, &key), "the same on every call");
    assert_ne!(id, ping_collapse_id(PRJ, &key), "another scope, another id");
    assert_ne!(id, ping_collapse_id(home, "other"), "another key, another id");
    // No separator games: `a` + `\0bc` is not `a\0b` + `c`.
    assert_ne!(ping_collapse_id("a", "bc"), ping_collapse_id("ab", "c"));
}

#[tokio::test]
async fn a_pings_collapse_id_is_its_keys_alone_and_none_without_one() {
    let w = World::new("collapse").await;
    w.register().await;
    let home = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
    w.member("thread.create", json!({ "id": home, "title": "Worker" })).await;
    let key = "k".repeat(DEDUPE_KEY_MOST);
    w.notifications.notify_user(&home, &json!({ "title": "No key" })).await;
    w.notifications.notify_user(&home, &json!({ "title": "Keyed", "dedupe_key": key })).await;
    let posts = w.relay.posts();
    assert_eq!(posts.len(), 2);
    let keyless = opened(&posts[0].1, &w.hub_id());
    assert_eq!(keyless.collapse_id, None);
    assert!(posts[0].1.get("collapse_id").is_none(), "nor any at the relay");
    let keyed = opened(&posts[1].1, &w.hub_id());
    let expected = ping_collapse_id(&format!("thread:{home}"), &key);
    assert_eq!(keyed.collapse_id.as_deref(), Some(expected.as_str()));
    assert!(expected.chars().count() <= 64);
}

#[test]
fn a_device_shown_it_live_is_pushed_to_unless_it_is_in_use() {
    let n = Notifications::new(
        crate::record::Record::stopped(),
        Arc::new(Keys::open(&scratch("in-use").join("keys.db"), &scratch("in-use-key").join("local.key")).unwrap()),
        Lines::default(),
        Arc::new(ManualClock::at(NOW)),
        None,
        Arc::new(Relay::default()),
        true,
    );
    let member = MemberId::parse("mem_01JD0000000000000000000003").unwrap();
    let reached: HashSet<DeviceId> = [dev()].into();
    let in_use = |device: &DeviceId| n.device_focused(device);
    // Connected, its app in the background: pushed to.
    assert!(!shown_in_use(&dev(), &reached, in_use));
    // In use on the line it was shown on: no push.
    n.focus(&member, &dev(), 1, &Focus { focused: true, surface: None });
    assert!(shown_in_use(&dev(), &reached, |device| n.device_focused(device)));
    // In use, but not reached live (no screen showed it): pushed to.
    assert!(!shown_in_use(&dev(), &HashSet::new(), |device| n.device_focused(device)));
    // Another device in use says nothing of this one.
    assert!(!shown_in_use(&other_dev(), &[other_dev()].into(), |device| n.device_focused(device)));
}

#[tokio::test]
async fn a_notice_is_sealed_if_any_project_it_comes_from_is() {
    let w = World::new("sealed-any").await;
    w.register().await;
    let compartment = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F01";
    let sealed = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01";
    let open = "prj_01ARZ3NDEKTSV4RRFFQ69G5F02";
    w.member("compartment.create", json!({ "id": compartment, "name": "Client", "sealed": true })).await;
    w.member("project.create", json!({ "id": sealed, "name": "Client work" })).await;
    w.member("project.create", json!({ "id": open, "name": "Open work" })).await;
    w.member("project.set_compartment", json!({ "project": sealed, "compartment": compartment })).await;
    let inside = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
    w.member("thread.create", json!({ "id": inside, "project": sealed, "title": "Client merger memo" })).await;
    let _watching = w.notifications.start();
    // About a sealed project's thread, naming an open project: still sealed.
    w.member("notice.post", json!({ "text": "Client merger memo drafted.", "project": open, "thread": inside })).await;
    let posts = w.posts(1).await;
    let shown = opened(&posts[0].1, &w.hub_id());
    assert_eq!((shown.title.as_str(), shown.body.as_str()), ("New notice", SEALED_BODY), "{shown:?}");
    assert_eq!(shown.project_id.as_ref().map(ProjectId::as_str), Some(sealed));
}

/// One naming no project goes as its poster's, then as that of the thread
/// it is about (`notice_projects` says where the Inbox parts from this); a
/// sealed one among them still comes first.
#[tokio::test]
async fn a_notice_goes_as_its_posters_project_before_the_one_it_is_about() {
    let w = World::new("poster-first").await;
    w.register().await;
    let compartment = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F01";
    let posting = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01";
    let other = "prj_01ARZ3NDEKTSV4RRFFQ69G5F02";
    w.member("project.create", json!({ "id": posting, "name": "Launch" })).await;
    w.member("project.create", json!({ "id": other, "name": "Venue" })).await;
    let poster = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
    let about = ThreadId::parse("thr_01JD0000000000000000000012").unwrap();
    w.member("thread.create", json!({ "id": poster, "project": posting, "title": "Plan" })).await;
    w.member("thread.create", json!({ "id": about, "project": other, "title": "Halls" })).await;
    let _watching = w.notifications.start();
    w.as_thread(&poster, "notice.post", json!({ "text": "The hall is booked.", "thread": about })).await;
    let posts = w.posts(1).await;
    let shown = opened(&posts[0].1, &w.hub_id());
    assert_eq!((shown.project_id.as_ref().map(ProjectId::as_str), shown.project_name.as_deref()), (Some(posting), Some("Launch")), "{shown:?}");
    // No thread posted it: the one it is about.
    w.member("notice.post", json!({ "text": "Ring the hall.", "thread": about })).await;
    let posts = w.posts(2).await;
    let shown = opened(&posts[1].1, &w.hub_id());
    assert_eq!(shown.project_id.as_ref().map(ProjectId::as_str), Some(other), "{shown:?}");
    // `notice.post` names the poster's project on one that names none: the
    // row as posted comes by it twice, and has it once.
    let mut notice = w.record.read(|s| s.all::<Notice>()).await.unwrap().into_iter().find(|n| n.from.thread() == Some(&poster)).unwrap();
    assert_eq!(notice.project.as_ref().map(ProjectId::as_str), Some(posting), "the premise: the poster's, named");
    assert_eq!(w.notifications.notice_projects(&notice).await.iter().map(ProjectId::as_str).collect::<Vec<_>>(), [posting, other]);
    // So the order is asked of the row without it.
    notice.project = None;
    assert_eq!(w.notifications.notice_projects(&notice).await.iter().map(ProjectId::as_str).collect::<Vec<_>>(), [posting, other]);
    // The one it is about sealed: it goes as that one, its words kept.
    w.member("compartment.create", json!({ "id": compartment, "name": "Client", "sealed": true })).await;
    w.member("project.set_compartment", json!({ "project": other, "compartment": compartment })).await;
    assert_eq!(w.notifications.notice_projects(&notice).await.iter().map(ProjectId::as_str).collect::<Vec<_>>(), [other, posting]);
    notice.thread = None;
    assert_eq!(w.notifications.notice_projects(&notice).await.iter().map(ProjectId::as_str).collect::<Vec<_>>(), [posting]);
}

/// Only a notice the Inbox lists is pushed (`pill_sync::notice_listed`): an
/// agent's, a member's and the hub's for the member (`for_member`, a
/// standing approval's use) are; the hub's own operational alert is not, so
/// no push opens a notice the Inbox does not show (#27057), and none is
/// taken away later either.
#[tokio::test]
async fn only_a_notice_the_inbox_lists_is_pushed() {
    let w = World::new("listed").await;
    w.register().await;
    let _watching = w.notifications.start();
    let alert: Command = serde_json::from_value(json!({ "name": "notice.post", "args": { "text": "Lease ran out on a sandbox job.", "key": "lease-1" } })).unwrap();
    let alerted = w.record.hub("alert", alert).await.unwrap();
    let alert = alerted.events.iter().find(|e| e.kind == EventKind::NoticePosted).map(|e| e.row.id.clone()).unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty(), "{:?}", w.relay.posts());
    w.member("notice.dismiss", json!({ "notice": alert })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty(), "no silent push for an alert never pushed");
    w.agent_notice(json!({ "text": "The draft is ready." })).await;
    w.member("notice.post", json!({ "text": "A member's note to self." })).await;
    let for_member: Command = serde_json::from_value(json!({ "name": "notice.post", "args": { "text": "A standing approval was used: sending is fine.", "key": "rule-use:rul_01ARZ3NDEKTSV4RRFFQ69G5FA1:1" } })).unwrap();
    let told = w.record.hub("for-member", for_member).await.unwrap();
    let told = told.events.iter().find(|e| e.kind == EventKind::NoticePosted).map(|e| e.row.id.clone()).unwrap();
    let row = w.record.read(move |s| s.find::<Notice>(&told)).await.unwrap().unwrap();
    assert!(row.for_member && matches!(row.from, pill_proto::Actor::Hub), "the premise: the hub's, for the member");
    let posts = w.posts(3).await;
    assert_eq!(posts.len(), 3);
    let mut bodies: Vec<String> = posts.iter().map(|(_, body)| opened(body, &w.hub_id()).body).collect();
    bodies.sort();
    assert_eq!(bodies, ["A member's note to self.", "A standing approval was used: sending is fine.", "The draft is ready."]);
}

// ------------------------------------------------ registration edge paths

fn apns_registration() -> RegisterPush {
    RegisterPush {
        provider: PushProvider::Apns,
        environment: Some(pill_proto::notifications::PushEnvironment::Sandbox),
        device_token: PushSecret(APNS_TOKEN.into()),
        push_public_key: PushSecret(URL_SAFE_NO_PAD.encode(device_key().1)),
        topic: Some("dev.pill.app".into()),
    }
}

fn fcm_registration(token: &str) -> RegisterPush {
    RegisterPush { provider: PushProvider::Fcm, environment: None, device_token: PushSecret(token.into()), push_public_key: PushSecret(URL_SAFE_NO_PAD.encode(device_key().1)), topic: None }
}

/// The ask an `ask.raise` raised.
fn raised_ask(applied: &Applied) -> Ask {
    match &applied.output {
        pill_proto::Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    }
}

impl World {
    async fn ask(&self, ask: &pill_proto::AskId) -> Ask {
        let id = ask.clone();
        self.record.read(move |s| s.find::<Ask>(id.as_str())).await.unwrap().unwrap()
    }

    /// A registration of `device`'s, started on a task of its own.
    fn registering(&self, device: DeviceId, register: RegisterPush) -> tokio::task::JoinHandle<Result<(), String>> {
        let (notifications, owner) = (self.notifications.clone(), self.owner.clone());
        tokio::spawn(async move { notifications.register(&owner, &device, register).await })
    }

    /// The event a member's `device.set_push_meta` clear set off, as the
    /// engine would read it (it is not reading the record here).
    async fn clear(&self) -> Event {
        let cleared = self.member("device.set_push_meta", json!({ "device": DEV, "clear": true })).await;
        cleared.events.iter().find(|e| e.kind == EventKind::DevicePushMetaSet && e.detail.get("cleared").and_then(Value::as_bool) == Some(true)).cloned().expect("a clear")
    }
}

/// An ask raised to a project's Hive thread never notified the member, so
/// answered or withdrawn while it is still Hive's, nothing takes it off a
/// device: no live dismissal and no silent push, even where a push of that
/// collapse id is remembered.
#[tokio::test]
async fn an_ask_still_raised_to_hive_is_never_dismissed_on_a_device() {
    let w = World::new("hive-ask").await;
    w.register().await;
    w.member("project.create", json!({ "id": PRJ, "name": "Spring launch" })).await;
    // A worker of the project's (its Workhorse role), whose asks its Hive
    // answers.
    let workhorse = w
        .record
        .read(|s| Ok(s.all::<Role>()?.into_iter().find(|r| r.project_role == Some(pill_proto::ProjectRole::Workhorse) && matches!(&r.scope, pill_proto::Scope::Project { project } if project.as_str() == PRJ))))
        .await
        .unwrap()
        .expect("the project's Workhorse role");
    // The project's Hive discussion (a member's thread of the project
    // takes its Hive role), which starts the worker.
    let discussion = ThreadId::parse("thr_01JD0000000000000000000013").unwrap();
    w.member("thread.create", json!({ "id": discussion, "project": PRJ, "title": "Hive" })).await;
    let started = w.as_thread(&discussion, "thread.create", json!({ "project": PRJ, "role": workhorse.id, "title": "Write the kit" })).await;
    let worker = match &started.output {
        pill_proto::Output::Created { row } => ThreadId::parse(row.id.as_str()).unwrap(),
        other => panic!("starting the worker gave {other:?}"),
    };
    let _watching = w.notifications.start();
    let question = |title: &str| {
        json!({ "title": title, "context": "The kit's paper has to be picked before it goes to print; this ask is a test fixture.", "parts": [{ "id": "p1", "kind": "text", "question": title }] })
    };

    // Answered by its Hive thread.
    let answered = raised_ask(&w.as_thread(&worker, "ask.raise", question("Matte or gloss?")).await);
    let hive = answered.for_hive.clone().expect("the premise: raised to Hive");
    w.notifications.remember_pushed(&w.owner, &format!("ask:{}", answered.id));
    w.as_thread(&hive, "ask.answer", json!({ "ask": answered.id, "part": "p1", "value": { "kind": "text", "text": "Matte" } })).await;
    let now = w.ask(&answered.id).await;
    assert_eq!(now.state, AskState::Answered);
    assert_eq!(now.for_hive.as_ref(), Some(&hive), "the premise: still Hive's when answered");

    // Withdrawn by the thread that raised it.
    let withdrawn = raised_ask(&w.as_thread(&worker, "ask.raise", question("Which printer?")).await);
    assert!(withdrawn.for_hive.is_some(), "the premise: raised to Hive");
    w.notifications.remember_pushed(&w.owner, &format!("ask:{}", withdrawn.id));
    w.as_thread(&worker, "ask.withdraw", json!({ "ask": withdrawn.id })).await;
    let now = w.ask(&withdrawn.id).await;
    assert_eq!(now.state, AskState::Withdrawn);
    assert!(now.for_hive.is_some(), "the premise: still Hive's when withdrawn");

    // A notice after both: read once both were, in order.
    w.agent_notice(json!({ "text": "The sentinel." })).await;
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1, "only the notice: {posts:?}");
    let shown = opened(&posts[0].1, &w.hub_id());
    assert_eq!((shown.kind.as_str(), shown.body.as_str()), ("inbox_notice", "The sentinel."));
    for ask in [&answered.id, &withdrawn.id] {
        assert!(w.notifications.take_pushed(&w.owner, &format!("ask:{ask}")), "{ask} was dismissed");
    }
}

/// A registration the record refuses (its device revoked while it was
/// kept) keeps nothing: the kept row goes again, and the record names none.
/// The engine is not reading the record, so no revocation lets it go.
#[tokio::test]
async fn a_registration_the_record_refuses_keeps_nothing() {
    let w = World::new("rollback").await;
    let (at, go) = w.notifications.pause_next_register();
    let registering = w.registering(dev(), apns_registration());
    at.await.expect("the registration was kept");
    assert_eq!(w.keys.push_device_ids().unwrap().len(), 1, "the premise: kept");
    assert!(w.device().await.push.is_none(), "the premise: the record not yet told");
    w.member("device.revoke", json!({ "device": DEV })).await;
    go.send(()).unwrap();
    let said = registering.await.unwrap();
    assert!(said.is_err(), "{said:?}");
    assert!(w.keys.push_device_ids().unwrap().is_empty(), "nothing kept");
    assert!(w.keys.get_member_push_devices(&w.owner).unwrap().is_empty());
    assert!(w.device().await.push.is_none());
}

/// An FCM token is letters, digits and `_ : . -`, 32 to 512 of them, as
/// the relay takes them: any other is refused and nothing is kept.
#[tokio::test]
async fn an_fcm_token_is_checked_as_the_relay_takes_them() {
    let w = World::new("fcm-token").await;
    let fill = |head: &str, n: usize| format!("{head}{}", "x".repeat(n - head.len()));
    let mut refused: Vec<String> = [' ', '/', '+', '=', '@', '?'].iter().map(|c| format!("{}{c}{}", "a".repeat(20), "b".repeat(20))).collect();
    refused.push(fill("AZaz09_:.-", 31));
    refused.push(fill("AZaz09_:.-", 513));
    for token in &refused {
        let said = w.notifications.register(&w.owner, &dev(), fcm_registration(token)).await;
        assert!(said.is_err(), "{token:?} was taken");
        assert!(w.keys.push_device_ids().unwrap().is_empty(), "{token:?} was kept");
        assert!(w.device().await.push.is_none(), "{token:?} is in the record");
    }
    for token in [fill("AZaz09_:.-", 32), fill("abc:APA91b-x_y.z", 512), "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_:.-".to_owned()] {
        w.notifications.register(&w.owner, &dev(), fcm_registration(&token)).await.unwrap_or_else(|why| panic!("{token}: {why}"));
        let kept = w.keys.get_member_push_devices(&w.owner).unwrap();
        assert_eq!(kept.len(), 1, "{token}");
        assert_eq!((kept[0].device.clone(), kept[0].provider, kept[0].token.as_str()), (dev(), PushProvider::Fcm, token.as_str()));
        let meta = w.device().await.push.expect("in the record");
        assert_eq!((meta.provider, meta.push_key_id), (PushProvider::Fcm, push_crypto::push_key_id(&device_key().1)));
    }
}

/// A clear read while a registration is half done (kept, the record not
/// yet told, at the very same moment) waits for it, and leaves it be; one
/// read after it, at the same moment still, lets it go.
#[tokio::test]
async fn a_clear_read_while_a_registration_is_half_done_keeps_the_registration() {
    let w = World::new("clear-race").await;
    w.register().await;
    let clear = w.clear().await;
    assert!(w.device().await.push.is_none(), "the premise: cleared in the record");
    assert_eq!(w.keys.push_device_ids().unwrap().len(), 1, "the premise: the engine has not read the clear");

    // The device registers again, at the same moment, and stops once kept.
    let (at, go) = w.notifications.pause_next_register();
    let registering = w.registering(dev(), apns_registration());
    at.await.expect("the registration was kept");
    assert!(w.device().await.push.is_none(), "the premise: the record not yet told");
    assert!(w.notifications.reg_lock.try_lock().is_err(), "held while half done");
    // The clear is read now: it waits for the registration, however long.
    let notifications = w.notifications.clone();
    let mut clearing = tokio::spawn(async move { notifications.on_event(clear).await });
    assert!(tokio::time::timeout(Duration::from_millis(100), &mut clearing).await.is_err(), "the clear was read while the registration was half done");
    assert_eq!(w.keys.push_device_ids().unwrap().len(), 1, "nothing let go meanwhile");
    go.send(()).unwrap();
    registering.await.unwrap().expect("registered");
    clearing.await.unwrap();
    assert_eq!(w.keys.get_member_push_devices(&w.owner).unwrap().len(), 1, "the fresh registration is kept");
    assert!(w.device().await.push.is_some(), "and the record names it");

    // Cleared after, at the same moment: it goes.
    let clear = w.clear().await;
    w.notifications.on_event(clear).await;
    assert!(w.keys.push_device_ids().unwrap().is_empty());
    assert!(w.device().await.push.is_none());
}

#[test]
fn a_push_registrations_command_id_is_never_the_same_twice() {
    let first = push_command_id("device-push", &dev(), NOW);
    let second = push_command_id("device-push", &dev(), NOW);
    assert_ne!(first, second, "the same registration, moment and device, another id");
    for id in [&first, &second] {
        assert!(id.starts_with(&format!("device-push:{DEV}:{NOW}:")), "{id}");
        assert!(id.contains(crate::files::process_nonce()), "{id}");
        assert!(!id.contains("ntf_"), "{id}");
    }
}

#[tokio::test]
async fn a_views_ask_is_pushed_via_view_with_its_title() {
    let w = World::new("view-ask").await;
    w.register().await;
    // A view's ask never holds up work (never `blocking`): the member has non-blocking asks on.
    w.member("member.set_notification_prefs", json!({ "categories": { "inbox_asks_nonblocking": true } })).await;
    let upsert = json!({ "home": true, "slug": "release-board", "title": "Release board", "icon": "kanban", "bundle_sha256": format!("sha256:{:064x}", 1) });
    let made = w.member("sidebar_page.upsert", upsert).await;
    let page = match &made.output {
        pill_proto::Output::SidebarPage { id, .. } => id.clone(),
        other => panic!("not a page: {other:?}"),
    };
    let _watching = w.notifications.start();
    let view = pill_proto::Actor::Page { page, member: w.owner.clone() };
    let raise = json!({
        "title": "Retry the flaky deploys?",
        "to": w.owner,
        "context": "[via view \"Release board\" v1] The release board found two flaky deploys this week. Yes retries both now, no leaves them for the next run.",
        "parts": [{ "kind": "approve", "action": "Retry the deploy", "does": "Runs the deploy job again", "where": "Staging", "undo": "Roll back from the release page" }]
    });
    let command: Command = serde_json::from_value(json!({ "name": "ask.raise", "args": raise })).unwrap();
    let raised = w.record.apply(Envelope::new("test-view-ask", view, command)).await.unwrap_or_else(|err| panic!("ask.raise: {err:?}"));
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1, "{raised:?}");
    let shown = opened(&posts[0].1, &w.hub_id());
    assert_eq!(shown.title, "Retry the flaky deploys?");
    assert_eq!(shown.body, "via view \"Release board\" · Retry the deploy: Runs the deploy job again");
}

#[tokio::test]
async fn a_views_ask_released_after_the_view_moved_behind_a_sealed_wall_never_names_it() {
    let w = World::new("view-ask-moved").await;
    w.register().await;
    w.member("member.set_notification_prefs", json!({ "categories": { "inbox_asks_nonblocking": true } })).await;
    let open = "prj_01ARZ3NDEKTSV4RRFFQ69G5F02";
    let vault = "prj_01ARZ3NDEKTSV4RRFFQ69G5F03";
    let wall = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F03";
    w.member("project.create", json!({ "id": open, "name": "Spring launch" })).await;
    w.member("project.create", json!({ "id": vault, "name": "Client books" })).await;
    w.member("compartment.create", json!({ "id": wall, "name": "Client", "sealed": true })).await;
    w.member("project.set_compartment", json!({ "project": vault, "compartment": wall })).await;
    let upsert = json!({ "project": open, "slug": "release-board", "title": "Release board", "icon": "kanban", "bundle_sha256": format!("sha256:{:064x}", 2) });
    let page = match &w.member("sidebar_page.upsert", upsert).await.output {
        pill_proto::Output::SidebarPage { id, .. } => id.clone(),
        other => panic!("not a page: {other:?}"),
    };
    let _watching = w.notifications.start();
    let view = pill_proto::Actor::Page { page: page.clone(), member: w.owner.clone() };
    let raise = json!({
        "title": "Retry the flaky deploys?",
        "to": w.owner,
        "context": "[via view \"Release board\" v1] The release board found two flaky deploys this week. Yes retries both now, no leaves them for the next run.",
        "parts": [{ "kind": "approve", "action": "Retry the deploy", "does": "Runs the deploy job again", "where": "Staging", "undo": "Roll back from the release page" }]
    });
    let command: Command = serde_json::from_value(json!({ "name": "ask.raise", "args": raise })).unwrap();
    w.record.apply(Envelope::new("test-view-ask-moved", view, command)).await.unwrap_or_else(|err| panic!("ask.raise: {err:?}"));
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1);
    let first = opened(&posts[0].1, &w.hub_id());
    assert_eq!(first.body, "via view \"Release board\" · Retry the deploy: Runs the deploy job again", "in its own project, named");
    // Paused: held, and taken off the device.
    w.member("project.pause", json!({ "project": open, "reason": "Holiday" })).await;
    let held = w.posts(2).await;
    assert!(held[1..].iter().any(|(_, body)| opened(body, &w.hub_id()).kind == DISMISS_KIND), "the held ask is taken off");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let before = w.relay.posts().len();
    // The view goes behind the sealed wall under a new name; its ask stays in the open project.
    w.member("sidebar_page.update_meta", json!({ "page": page, "project": vault, "title": "Client books ledger" })).await;
    w.member("project.resume", json!({ "project": open })).await;
    let posts = w.posts(before + 1).await;
    let released: Vec<ClientNotification> = posts[before..].iter().map(|(_, body)| opened(body, &w.hub_id())).filter(|shown| shown.collapse_id == first.collapse_id && shown.kind != DISMISS_KIND).collect();
    assert_eq!(released.len(), 1, "the same ask, asked again once");
    let released = &released[0];
    assert_eq!(released.project_name.as_deref(), Some("Spring launch"), "not sealed: the open project's");
    assert_eq!(released.body, "via view · Retry the deploy: Runs the deploy job again");
    assert!(!released.body.contains("Client books"), "{released:?}");
}

/// A blocking approval raised to a project's Hive, its deliverables pinned
/// (or pinned and cleared) while it is Hive's, then passed on to the
/// member's Inbox: what the push it sends carries.
async fn escalated_with_pins(name: &str, clear: bool) -> ClientNotification {
    let w = World::new(name).await;
    w.register().await;
    w.member("project.create", json!({ "id": PRJ, "name": "Spring launch" })).await;
    let workhorse = w
        .record
        .read(|s| Ok(s.all::<Role>()?.into_iter().find(|r| r.project_role == Some(pill_proto::ProjectRole::Workhorse) && matches!(&r.scope, pill_proto::Scope::Project { project } if project.as_str() == PRJ))))
        .await
        .unwrap()
        .expect("the project's Workhorse role");
    let discussion = ThreadId::parse("thr_01JD0000000000000000000013").unwrap();
    w.member("thread.create", json!({ "id": discussion, "project": PRJ, "title": "Hive" })).await;
    let started = w.as_thread(&discussion, "thread.create", json!({ "project": PRJ, "role": workhorse.id, "title": "Ship the build" })).await;
    let worker = match &started.output {
        pill_proto::Output::Created { row } => ThreadId::parse(row.id.as_str()).unwrap(),
        other => panic!("starting the worker gave {other:?}"),
    };
    let _watching = w.notifications.start();
    let part = json!({ "id": "p1", "kind": "approve", "action": "Publish the build", "does": "Puts it on the internal track.", "where": "releases", "undo": "Pull the release." });
    let raise = json!({ "title": "Publish the build?", "context": "The build passed every check; publishing puts it on the internal track, and pulling it undoes that.", "blocking": true, "parts": [part] });
    let raised = raised_ask(&w.as_thread(&worker, "ask.raise", raise).await);
    let hive = raised.for_hive.clone().expect("the premise: raised to Hive");
    let registered = w
        .member(
            "deliverable.register",
            json!({ "project": PRJ, "name": "Release notes.md", "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": "att_01JD0000000000000000000099" } }),
        )
        .await;
    let deliverable = match &registered.output {
        pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable.clone(),
        other => panic!("registering gave {other:?}"),
    };
    w.member("deliverable.pin", json!({ "ask": raised.id, "deliverables": [{ "deliverable": deliverable }] })).await;
    if clear {
        w.member("deliverable.pin", json!({ "ask": raised.id, "deliverables": [] })).await;
    }
    w.as_thread(&hive, "ask.escalate", json!({ "ask": raised.id, "note": "The owner publishes builds." })).await;
    let posts = w.posts(1).await;
    assert!(!posts.is_empty(), "pushed as it reaches Inbox");
    let shown = opened(&posts[0].1, &w.hub_id());
    assert_eq!(shown.kind, "inbox_ask_blocking");
    assert_eq!(shown.collapse_id.as_deref(), Some(format!("ask:{}", raised.id).as_str()));
    shown
}

/// An ask whose deliverables are pinned when it reaches the member is
/// pushed without lock-screen buttons: its pinned files are reviewed in
/// Inbox first.
#[tokio::test]
async fn an_ask_with_pinned_deliverables_is_pushed_without_quick_approve() {
    let shown = escalated_with_pins("pinned-ask", false).await;
    assert!(shown.quick_approve.is_none(), "{:?}", shown.quick_approve);
}

/// An ask raised with its deliverables is pushed the moment it is raised,
/// and still without lock-screen buttons: its pin is there in the same step.
/// The same ask bringing none carries them.
#[tokio::test]
async fn an_ask_raised_with_deliverables_is_never_pushed_with_quick_approve() {
    for (name, brings) in [("raised-pinned", true), ("raised-bare", false)] {
        let w = World::new(name).await;
        w.register().await;
        w.member("project.create", json!({ "id": PRJ, "name": "Spring launch" })).await;
        // The project's Hive, which asks the member itself: pushed as it is raised.
        let hive = ThreadId::parse("thr_01JD0000000000000000000013").unwrap();
        w.member("thread.create", json!({ "id": hive, "project": PRJ, "title": "Hive" })).await;
        let registered = w
            .member(
                "deliverable.register",
                json!({ "project": PRJ, "name": "Release notes.md", "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": "att_01JD0000000000000000000099" } }),
            )
            .await;
        let deliverable = match &registered.output {
            pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable.clone(),
            other => panic!("registering gave {other:?}"),
        };
        let _watching = w.notifications.start();
        let part = json!({ "id": "p1", "kind": "approve", "action": "Publish the build", "does": "Puts it on the internal track.", "where": "releases", "undo": "Pull the release." });
        let mut raise = json!({ "title": "Publish the build?", "context": "The build passed every check; publishing puts it on the internal track, and pulling it undoes that.", "blocking": true, "parts": [part] });
        if brings {
            raise["deliverables"] = json!([{ "deliverable": deliverable }]);
        }
        let raised = raised_ask(&w.as_thread(&hive, "ask.raise", raise).await);
        assert_eq!((raised.for_hive.as_ref(), raised.pinned_deliverables_count), (None, u32::from(brings)), "{name}");
        let posts = w.posts(1).await;
        assert_eq!(posts.len(), 1, "{name}: pushed as it is raised");
        let shown = opened(&posts[0].1, &w.hub_id());
        assert_eq!(shown.kind, "inbox_ask_blocking");
        assert_eq!(shown.quick_approve.is_none(), brings, "{name}: {:?}", shown.quick_approve);
    }
}

/// The same ask with its pins cleared before it reaches the member carries
/// them again.
#[tokio::test]
async fn an_ask_whose_pins_were_cleared_carries_quick_approve() {
    let shown = escalated_with_pins("cleared-ask", true).await;
    assert!(shown.quick_approve.is_some(), "one approval, nothing pinned");
}

#[test]
fn a_push_names_the_release_alone() {
    let agent = push_user_agent();
    assert_eq!(agent, crate::release::outbound_user_agent());
    if env!("PILL_BUILD_VERSION_SET").is_empty() {
        assert_eq!(agent, crate::release::DEV_USER_AGENT, "built from source");
    }
    assert!(agent == "pill-hub" || agent.starts_with("pill-hub/"), "{agent}");
    assert!(!agent.contains('+'), "no build metadata: {agent}");
    let commit = env!("PILL_GIT_SHA");
    if commit.len() >= 7 {
        assert!(!agent.contains(&commit[..7]), "never the commit: {agent}");
    }
}

#[tokio::test]
async fn a_push_to_the_relay_sends_the_release_user_agent() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        let mut buf = [0u8; 1024];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            match socket.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => head.extend_from_slice(&buf[..n]),
            }
        }
        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await;
        String::from_utf8_lossy(&head).into_owned()
    });
    let relay = HttpsRelay::default();
    let url = format!("http://127.0.0.1:{port}{PUSH_PATH}");
    let answer = relay.post(&url, Zeroizing::new("{}".to_owned())).await.unwrap();
    assert_eq!(answer, RelayAnswer { status: 200, ..Default::default() });
    let head = server.await.unwrap();
    assert!(head.starts_with(&format!("POST {PUSH_PATH} ")), "{head}");
    let agents: Vec<&str> = head
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
        .map(|(_, value)| value.trim())
        .collect();
    assert_eq!(agents, [push_user_agent().as_str()], "{head}");
}

// ------------------------------------------- a relay too busy for a push

fn busy(status: u16, asked: Option<u64>) -> RelayAnswer {
    RelayAnswer { status, retry_after: asked.map(Duration::from_secs), ..Default::default() }
}

/// The relay's 502 for a push service that failed it.
fn unavailable(asked: Option<u64>) -> RelayAnswer {
    RelayAnswer { unavailable: true, ..busy(502, asked) }
}

#[test]
fn a_retry_after_is_seconds_or_an_http_date() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-24T12:00:00Z").unwrap().timestamp_millis();
    for (said, secs) in [("0", 0), ("60", 60), (" 7 ", 7), ("Thu, 24 Dec 2026 12:00:30 GMT", 30), ("Thu, 24 Dec 2026 11:59:00 GMT", 0), ("99999999999999999999999", u64::MAX)] {
        assert_eq!(retry_after(said, now), Some(Duration::from_secs(secs)), "{said:?}");
    }
    for said in ["", "-1", "1.5", "+3", "soon", "60s", "Thu, 24 Dec"] {
        assert_eq!(retry_after(said, now), None, "{said:?}");
    }
}

#[test]
fn a_push_waits_as_the_relay_asks_within_bounds_and_spread() {
    let within = |wait: Duration, least: Duration| wait >= least && wait <= least + least / 4;
    for seed in ["a", "b", "c", "d"] {
        for (tries, asked, least) in [
            (1, Some(Duration::from_secs(7)), Duration::from_secs(7)),
            (2, Some(Duration::from_secs(7)), Duration::from_secs(7)),
            (1, Some(Duration::ZERO), PUSH_RETRY_LEAST),
            (1, Some(Duration::from_secs(u64::MAX)), PUSH_RETRY_MOST),
            (1, None, PUSH_RETRY_FIRST),
            (2, None, PUSH_RETRY_FIRST * 2),
            (u32::MAX, None, PUSH_RETRY_MOST),
        ] {
            let wait = push_retry_in(tries, asked, seed);
            assert!(within(wait, least), "{tries} {asked:?} {seed}: {wait:?}");
        }
    }
    let spread: HashSet<Duration> = (0..20).map(|n| push_retry_in(1, Some(Duration::from_secs(60)), &format!("{DEV}:{n}"))).collect();
    assert!(spread.len() > 10, "pushes refused together come back apart: {spread:?}");
}

#[test]
fn only_a_busy_relay_is_asked_again() {
    assert!(busy(429, None).busy() && busy(503, Some(5)).busy());
    for status in [200, 400, 401, 403, 408, 410, 413, 500, 502] {
        assert!(!busy(status, Some(5)).busy(), "{status}");
    }
    assert!(!RelayAnswer { not_configured: true, ..busy(503, None) }.busy(), "no credentials for that push service");
    assert!(unavailable(Some(5)).busy(), "Apple or Google said when to come back");
    assert!(!unavailable(None).busy(), "a push its service may have taken");
    assert!(!RelayAnswer { drop_token: true, ..unavailable(Some(5)) }.busy(), "a dead token");
    assert!(!RelayAnswer { drop_token: true, ..busy(429, None) }.busy(), "a dead token");
}

impl World {
    /// A registered device, watched, whose relay answers `answers` first.
    async fn refused(name: &str, answers: &[RelayAnswer]) -> World {
        let w = World::new(name).await;
        w.register().await;
        w.relay.answers.lock().unwrap().extend(answers);
        w.notifications.start();
        w
    }

    /// As [`World::refused`], each wait held until the semaphore lets it go.
    async fn held(name: &str, answers: &[RelayAnswer]) -> (World, Arc<Semaphore>) {
        let w = World::refused(name, answers).await;
        let gate = Arc::new(Semaphore::new(0));
        *w.relay.gate.lock().unwrap() = Some(gate.clone());
        (w, gate)
    }

    fn pauses(&self) -> Vec<Duration> {
        self.relay.pauses.lock().unwrap().clone()
    }

    /// Waits until `n` refused pushes wait, or waited, to go again.
    async fn paused(&self, n: usize) {
        for _ in 0..500 {
            if self.pauses().len() >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{:?}: not {n} waits", self.pauses());
    }

    /// Waits until no push is on its way or waiting (each here takes
    /// another's place, [`push_place`]), then answers what was posted.
    async fn settled(&self) -> Vec<(String, Value)> {
        for _ in 0..500 {
            if self.notifications.newest.lock().unwrap().is_empty() {
                return self.relay.posts();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("a push is still on its way");
    }

    /// Raises a blocking ask from a thread of its own; answers its id.
    async fn raise_from(&self, thread: &str) -> AskId {
        let asker = ThreadId::parse(thread).unwrap();
        self.member("thread.create", json!({ "id": asker, "title": "Release" })).await;
        let part = json!({ "id": "p1", "kind": "approve", "action": "Publish the build", "does": "Puts it on the internal track.", "where": "releases", "undo": "Pull the release." });
        let raised = self
            .as_thread(&asker, "ask.raise", json!({ "title": "Publish the build?", "context": "The build passed every check; publishing puts it on the internal track, and pulling it undoes that.", "blocking": true, "parts": [part] }))
            .await;
        raised_ask(&raised).id
    }
}

#[tokio::test]
async fn a_push_refused_429_goes_again_after_what_the_relay_asks() {
    let w = World::refused("busy-429", &[busy(429, Some(7))]).await;
    w.agent_notice(json!({ "text": "The build is green." })).await;
    w.posts(2).await;
    let posts = w.settled().await;
    assert_eq!(posts.len(), 2, "refused once, then taken");
    let waits = w.pauses();
    assert_eq!(waits.len(), 1);
    assert!(waits[0] >= Duration::from_secs(7) && waits[0] <= Duration::from_millis(8_750), "{waits:?}");
    // The same notification, signed anew: the relay takes a nonce once.
    assert_eq!(opened(&posts[0].1, &w.hub_id()), opened(&posts[1].1, &w.hub_id()));
    assert_ne!(posts[0].1["nonce"], posts[1].1["nonce"]);
    assert_eq!(posts[0].1["collapse_id"], posts[1].1["collapse_id"]);
}

#[tokio::test]
async fn a_push_refused_503_backs_off_and_is_given_up_after_the_last_try() {
    let w = World::refused("busy-503", &[busy(503, None); 10]).await;
    w.agent_notice(json!({ "text": "The build is green." })).await;
    w.posts(PUSH_TRIES as usize).await;
    assert_eq!(w.settled().await.len(), PUSH_TRIES as usize, "no more than that");
    let waits = w.pauses();
    assert_eq!(waits.len(), PUSH_TRIES as usize - 1);
    assert!(waits[0] >= PUSH_RETRY_FIRST && waits[1] >= PUSH_RETRY_FIRST * 2, "{waits:?}");
    assert!(w.device().await.push.is_some(), "the registration is kept");
}

#[tokio::test]
async fn a_push_refused_for_good_is_posted_once() {
    let refusals = [busy(400, None), busy(401, Some(5)), busy(403, None), busy(413, None), busy(502, Some(5)), unavailable(None), RelayAnswer { not_configured: true, ..busy(503, None) }];
    let w = World::refused("refused", &refusals).await;
    for n in 1..=refusals.len() {
        w.agent_notice(json!({ "text": format!("Notice {n}.") })).await;
        w.posts(n).await;
        assert_eq!(w.settled().await.len(), n);
    }
    assert!(w.pauses().is_empty());
    // A token found dead on a later try is let go as on the first.
    w.relay.answers.lock().unwrap().extend([busy(429, None), RelayAnswer { status: 410, drop_token: true, ..Default::default() }]);
    w.agent_notice(json!({ "text": "One more." })).await;
    w.posts(refusals.len() + 2).await;
    w.settled().await;
    assert!(w.device().await.push.is_none());
}

/// An ask answered while its push waits is dismissed, never shown after.
#[tokio::test]
async fn a_push_taken_over_while_it_waits_never_goes() {
    let (w, gate) = World::held("busy-dismissed", &[busy(429, Some(60))]).await;
    let ask = w.raise_from("thr_01JD0000000000000000000008").await;
    w.paused(1).await;
    w.member("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" } })).await;
    assert_eq!(w.posts(2).await.len(), 2);
    gate.add_permits(1);
    // Its wait over, it finds its place taken: nothing more is posted.
    for _ in 0..500 {
        if gate.available_permits() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let kinds: Vec<String> = w.settled().await.iter().map(|(_, body)| opened(body, &w.hub_id()).kind).collect();
    assert_eq!(kinds, ["inbox_ask_blocking", DISMISS_KIND]);
}

/// A later push's badge is not undone by an earlier one that waited.
#[tokio::test]
async fn a_push_that_waited_sets_the_badge_as_it_is_now() {
    let (w, gate) = World::held("busy-badge", &[busy(429, Some(60))]).await;
    w.raise_from("thr_01JD0000000000000000000008").await;
    w.paused(1).await;
    w.raise_from("thr_01JD0000000000000000000009").await;
    w.posts(2).await;
    gate.add_permits(1);
    w.posts(3).await;
    let badges: Vec<Option<u32>> = w.settled().await.iter().map(|(_, body)| opened(body, &w.hub_id()).badge).collect();
    assert_eq!(badges, [Some(1), Some(2), Some(2)]);
}

/// Turning the relay off, or the device's notifications, stops a push that
/// waits: no post is made after it.
#[tokio::test]
async fn a_push_that_waits_stops_with_the_relay_or_the_registration() {
    for off in ["relay", "registration"] {
        let (w, gate) = World::held(&format!("busy-off-{off}"), &[busy(503, Some(60))]).await;
        w.agent_notice(json!({ "text": "The build is green." })).await;
        w.paused(1).await;
        if off == "relay" {
            w.member("workspace.set_connection", json!({ "relay": false })).await;
        } else {
            w.notifications.device_notice(w.owner.clone(), Some(DEV.into()), 1, pill_sync::DeviceNotice::UnregisterPush).await;
        }
        gate.add_permits(1);
        assert_eq!(w.settled().await.len(), 1, "{off} off");
    }
}

/// An agent waiting on its ping hears after the first try, not the last.
#[tokio::test]
async fn an_agents_ping_does_not_wait_out_the_retries() {
    let (w, gate) = World::held("busy-ping", &[busy(429, Some(60))]).await;
    let thread = ThreadId::parse("thr_01JD0000000000000000000008").unwrap();
    w.member("thread.create", json!({ "id": thread, "title": "Release" })).await;
    let answered = tokio::time::timeout(Duration::from_secs(10), w.notifications.notify_user(&thread, &json!({ "title": "Look", "dedupe_key": "look" }))).await.expect("not held by the wait");
    assert_eq!(answered.1, None);
    let said: Value = serde_json::from_str(&answered.0).unwrap();
    assert_eq!(said, json!({ "status": "queued", "channels_sent": [] }), "not there yet, and not without a device");
    assert!(spec().description.contains("`queued`"), "the agent is told what it means");
    w.paused(1).await;
    assert_eq!(w.relay.posts().len(), 1);
    gate.add_permits(1);
    w.posts(2).await;
    assert_eq!(w.settled().await.len(), 2, "and it still goes");
}

/// A ping a screen showed at once is delivered, its phone's push queued or
/// not; one refused for good, or held back, is never said to be queued.
#[tokio::test]
async fn an_agents_ping_is_queued_only_while_nothing_else_reached_him() {
    let (w, _gate) = World::held("queued-ping", &[busy(400, None), busy(429, Some(60))]).await;
    let thread = ThreadId::parse("thr_01JD0000000000000000000008").unwrap();
    w.member("thread.create", json!({ "id": thread, "title": "Release" })).await;
    let ping = |key: &str| json!({ "title": "Look", "dedupe_key": key });
    let said = |answer: (String, Option<String>)| -> Value { serde_json::from_str(&answer.0).unwrap() };
    assert_eq!(said(w.notifications.notify_user(&thread, &ping("a")).await)["status"], "no_capable_device", "refused for good");
    let _desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
    assert_eq!(said(w.notifications.notify_user(&thread, &ping("b")).await), json!({ "status": "delivered", "channels_sent": ["desktop"] }));
    w.paused(1).await;
    w.member("member.set_notification_prefs", json!({ "categories": { "agent_pings": false } })).await;
    assert_eq!(said(w.notifications.notify_user(&thread, &ping("c")).await)["status"], "suppressed_by_prefs");
}

/// What the member chose, or took up, while a push waited holds it back as
/// it would a new one.
#[tokio::test]
async fn a_push_that_waited_is_held_to_the_choices_as_they_are_now() {
    let cases = [
        ("master", json!({ "enabled": false })),
        ("category", json!({ "categories": { "inbox_notices": false } })),
        ("device", json!({ "device_overrides": { DEV: { "enabled": false } } })),
        ("quiet", json!({ "quiet_hours": { "start_minute": 0, "end_minute": 0 } })),
        ("elsewhere", json!({ "suppress_when_focused_elsewhere": true })),
    ];
    for (name, prefs) in cases {
        let (w, gate) = World::held(&format!("busy-held-{name}"), &[busy(429, Some(60))]).await;
        w.agent_notice(json!({ "text": "The build is green." })).await;
        w.paused(1).await;
        w.member("member.set_notification_prefs", prefs).await;
        if name == "elsewhere" {
            w.notifications.focus(&w.owner, &other_dev(), 1, &Focus { focused: true, surface: None });
        }
        gate.add_permits(1);
        assert_eq!(w.settled().await.len(), 1, "{name}");
    }
}

/// A project's own switch, too: its policy is read again.
#[tokio::test]
async fn a_push_that_waited_is_held_to_its_projects_policy_as_it_is_now() {
    let (w, gate) = World::held("busy-held-project", &[busy(429, Some(60))]).await;
    w.member("project.create", json!({ "id": PRJ, "name": "Spring launch" })).await;
    let thread = ThreadId::parse("thr_01JD0000000000000000000008").unwrap();
    w.member("thread.create", json!({ "id": thread, "project": PRJ, "title": "Release" })).await;
    let answered = w.notifications.notify_user(&thread, &json!({ "title": "Look", "dedupe_key": "look" })).await;
    assert!(answered.0.contains("queued"), "{answered:?}");
    w.paused(1).await;
    w.member("project.set_notifications", json!({ "project": PRJ, "agent_pings_enabled": false })).await;
    gate.add_permits(1);
    assert_eq!(w.settled().await.len(), 1);
}

/// A device shown it live needs no push once it is in use; one that was
/// not is still sent it.
#[tokio::test]
async fn a_push_that_waited_is_dropped_only_where_the_device_in_use_was_shown_it() {
    for shown in [true, false] {
        let (w, gate) = World::held(&format!("busy-in-use-{shown}"), &[busy(429, Some(60))]).await;
        // In the background: its line is kept, the phone not in use.
        let line = shown.then(|| w.notifications.lines.stand_in(&w.owner, Some(DEV)));
        w.agent_notice(json!({ "text": "The build is green." })).await;
        w.paused(1).await;
        if let Some(line) = line {
            assert_eq!(notified(&w.frames(line, 1).await).len(), 1);
        }
        w.notifications.focus(&w.owner, &dev(), 1, &Focus { focused: true, surface: None });
        gate.add_permits(1);
        assert_eq!(w.settled().await.len(), if shown { 1 } else { 2 }, "shown live: {shown}");
    }
}

/// Its words and sound are the device's as he has them now.
#[tokio::test]
async fn a_push_that_waited_is_shaped_as_the_device_has_it_now() {
    let (w, gate) = World::held("busy-shaped", &[busy(429, Some(60))]).await;
    w.agent_notice(json!({ "text": "The code is 4512." })).await;
    w.paused(1).await;
    w.member("member.set_notification_prefs", json!({ "preview_privacy": "private", "category_sounds": { "inbox_notices": "subtle" } })).await;
    gate.add_permits(1);
    w.posts(2).await;
    let shown: Vec<ClientNotification> = w.settled().await.iter().map(|(_, body)| opened(body, &w.hub_id())).collect();
    assert_eq!(shown.len(), 2);
    assert_eq!((shown[0].body.as_str(), shown[0].sound.as_deref()), ("The code is 4512.", Some("default")));
    assert_eq!((shown[1].body.as_str(), shown[1].sound.as_deref()), (PRIVATE_BODY, Some("subtle")));
    assert_eq!(shown[0].id, shown[1].id, "the same notification");
}

/// A project sealed while a push of its waits: the push says its kind
/// alone, and is not answered from the lock screen.
#[tokio::test]
async fn a_push_that_waited_keeps_the_words_of_a_project_sealed_since() {
    let (w, gate) = World::held("busy-sealed", &[busy(429, Some(60))]).await;
    let wall = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F01";
    w.member("project.create", json!({ "id": PRJ, "name": "Client work" })).await;
    let asker = ThreadId::parse("thr_01JD0000000000000000000008").unwrap();
    w.member("thread.create", json!({ "id": asker, "project": PRJ, "title": "Merger" })).await;
    let part = json!({ "id": "p1", "kind": "approve", "action": "Send the merger memo", "does": "Mails it to the client.", "where": "mail", "undo": "None." });
    w.as_thread(&asker, "ask.raise", json!({ "title": "Send the merger memo?", "to": w.owner, "context": "The memo is drafted and checked; yes mails it to the client now, no leaves it as a draft.", "blocking": true, "parts": [part] })).await;
    w.paused(1).await;
    w.member("compartment.create", json!({ "id": wall, "name": "Client", "sealed": true })).await;
    w.member("project.set_compartment", json!({ "project": PRJ, "compartment": wall })).await;
    gate.add_permits(1);
    w.posts(2).await;
    let shown: Vec<ClientNotification> = w.settled().await.iter().map(|(_, body)| opened(body, &w.hub_id())).collect();
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown[0].title.contains("merger") && shown[0].quick_approve.is_some() && shown[0].project_name.is_some(), "{:?}", shown[0]);
    assert_eq!((shown[1].title.as_str(), shown[1].body.as_str()), ("New ask", SEALED_BODY));
    assert_eq!((&shown[1].project_name, &shown[1].quick_approve), (&None, &None));
    assert_eq!(shown[1].project_id, shown[0].project_id);
}

#[test]
fn a_sealed_in_app_message_keeps_its_title_and_reply() {
    let reply = QuickReply { channel: "in-app".into(), reply_label: "Reply".into(), placeholder: "Message Pill".into() };
    let mut said: ClientNotification = serde_json::from_value(json!({ "v": 1, "id": "ntf_1", "kind": "in_app_assistant", "title": "Pill", "body": "The memo is drafted" })).unwrap();
    said.quick_reply = Some(reply.clone());
    seal_words(&mut said, Some(NotificationCategory::InAppAssistant));
    assert_eq!((said.title.as_str(), said.body.as_str(), said.quick_reply), ("Pill", SEALED_BODY, Some(reply)));
}

/// A dismissal only takes away: no choice holds one that waited.
#[tokio::test]
async fn a_dismissal_that_waited_goes_whatever_the_choices() {
    let (w, gate) = World::held("busy-dismissal", &[RelayAnswer { status: 200, ..Default::default() }, busy(429, Some(60))]).await;
    let ask = w.raise_from("thr_01JD0000000000000000000008").await;
    w.posts(1).await;
    w.member("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" } })).await;
    w.paused(1).await;
    w.member("member.set_notification_prefs", json!({ "enabled": false })).await;
    gate.add_permits(1);
    w.posts(3).await;
    let shown: Vec<ClientNotification> = w.settled().await.iter().map(|(_, body)| opened(body, &w.hub_id())).collect();
    assert_eq!(shown.len(), 3);
    assert_eq!((shown[2].kind.as_str(), shown[2].badge, shown[2].body.as_str()), (DISMISS_KIND, Some(0), ""));
}

/// Every post slot taken: a push that waits for one, on its first try or a
/// later one, is not posted once its ask is dismissed.
#[tokio::test]
async fn a_push_dismissed_while_it_waits_for_a_slot_never_goes() {
    for retried in [false, true] {
        let answers: &[RelayAnswer] = if retried { &[busy(429, Some(60))] } else { &[] };
        let (w, gate) = World::held(&format!("slot-dismissed-{retried}"), answers).await;
        let slots = || async { w.notifications.pushes.clone().acquire_many_owned(PUSHES_AT_ONCE as u32).await.unwrap() };
        let (ask, taken) = if retried {
            let ask = w.raise_from("thr_01JD0000000000000000000008").await;
            w.paused(1).await;
            let taken = slots().await;
            gate.add_permits(1);
            (ask, taken)
        } else {
            let taken = slots().await;
            (w.raise_from("thr_01JD0000000000000000000008").await, taken)
        };
        // It has come to wait for a slot.
        eventually(|| !w.notifications.newest.lock().unwrap().is_empty() && (!retried || gate.available_permits() == 0)).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        let first = usize::from(retried);
        assert_eq!(w.relay.posts().len(), first);
        let turn = |w: &World| w.notifications.newest.lock().unwrap().values().copied().max();
        let before = turn(&w);
        w.member("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" } })).await;
        eventually(|| turn(&w) > before).await;
        drop(taken);
        w.posts(first + 1).await;
        let kinds: Vec<String> = w.settled().await[first..].iter().map(|(_, body)| opened(body, &w.hub_id()).kind).collect();
        assert_eq!(kinds, [DISMISS_KIND], "retried: {retried}");
    }
}

/// The choices are read once a slot is free, not before the wait for one.
#[tokio::test]
async fn a_push_waiting_for_a_slot_is_held_to_choices_made_meanwhile() {
    let (w, gate) = World::held("slot-choices", &[busy(429, Some(60))]).await;
    w.agent_notice(json!({ "text": "The build is green." })).await;
    w.paused(1).await;
    let taken = w.notifications.pushes.clone().acquire_many_owned(PUSHES_AT_ONCE as u32).await.unwrap();
    gate.add_permits(1);
    eventually(|| gate.available_permits() == 0).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    w.member("member.set_notification_prefs", json!({ "enabled": false })).await;
    drop(taken);
    assert_eq!(w.settled().await.len(), 1);
}

/// A message held back while an ask's push waited is counted in the badge
/// the push sets, so reading the chat sets that badge again.
#[tokio::test]
async fn reading_the_chat_badges_again_a_device_whose_waiting_push_counted_it() {
    let (w, gate) = World::held("busy-unread", &[busy(429, Some(60))]).await;
    let assistant = w.in_app().await;
    w.member("member.set_notification_prefs", json!({ "categories": { "in_app_assistant": false } })).await;
    w.raise_from("thr_01JD0000000000000000000008").await;
    w.paused(1).await;
    w.assistant_says(&assistant, &["Held"]).await;
    let chat = w.chat().await;
    assert_eq!(chat["unread_count"], 1, "{chat}");
    gate.add_permits(1);
    w.posts(2).await;
    w.settled().await;
    w.member("member.mark_in_app_read", json!({ "read_at": chat["newest_in_at"] })).await;
    w.posts(3).await;
    let shown: Vec<ClientNotification> = w.settled().await.iter().map(|(_, body)| opened(body, &w.hub_id())).collect();
    let badges: Vec<Option<u32>> = shown.iter().map(|n| n.badge).collect();
    assert_eq!(badges, [Some(1), Some(2), Some(1)], "the ask; the ask and the message; the ask alone");
    assert_eq!((shown[2].kind.as_str(), shown[2].collapse_id.clone()), (DISMISS_KIND, Some(crate::in_app::notification_collapse_id(&assistant))));
}

/// Apple or Google out for a moment, saying for how long: tried again.
#[tokio::test]
async fn a_push_its_service_could_not_take_goes_again_only_as_it_asks() {
    let w = World::refused("busy-502", &[unavailable(Some(9)), unavailable(None)]).await;
    w.agent_notice(json!({ "text": "The build is green." })).await;
    w.posts(2).await;
    assert_eq!(w.settled().await.len(), 2, "again once, then no wait named: given up");
    let waits = w.pauses();
    assert_eq!(waits.len(), 1);
    assert!(waits[0] >= Duration::from_secs(9), "{waits:?}");
    // No more tries than for any other.
    w.relay.answers.lock().unwrap().extend([unavailable(Some(9)); 10]);
    w.agent_notice(json!({ "text": "And again." })).await;
    w.posts(2 + PUSH_TRIES as usize).await;
    assert_eq!(w.settled().await.len(), 2 + PUSH_TRIES as usize);
}

#[tokio::test]
async fn the_relays_answer_is_read_with_its_retry_after() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let cases = [
        ("429 Too Many Requests", "retry-after: 60\r\n", r#"{"ok":false,"error":"rate_limited"}"#, busy(429, Some(60))),
        ("503 Service Unavailable", "Retry-After: Thu, 01 Jan 2015 00:00:00 GMT\r\n", r#"{"ok":false,"error":"limiter_unavailable"}"#, busy(503, Some(0))),
        ("503 Service Unavailable", "", r#"{"ok":false,"error":"push_not_configured"}"#, RelayAnswer { not_configured: true, ..busy(503, None) }),
        ("429 Too Many Requests", "retry-after: soon\r\n", "not json", busy(429, None)),
        ("502 Bad Gateway", "Retry-After: 9\r\n", r#"{"ok":false,"error":"provider_unavailable","reason":"ServiceUnavailable"}"#, unavailable(Some(9))),
        ("502 Bad Gateway", "", r#"{"ok":false,"error":"provider_rejected","reason":"PayloadTooLarge"}"#, busy(502, None)),
        ("410 Gone", "", r#"{"ok":false,"error":"invalid_token","drop_token":true}"#, RelayAnswer { status: 410, drop_token: true, ..Default::default() }),
    ];
    for (status, header, body, want) in cases {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 1024];
            while !got.ends_with(b"\r\n\r\n{}") {
                match socket.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                }
            }
            let answer = format!("HTTP/1.1 {status}\r\n{header}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            let _ = socket.write_all(answer.as_bytes()).await;
        });
        let answer = HttpsRelay::default().post(&format!("http://127.0.0.1:{port}{PUSH_PATH}"), Zeroizing::new("{}".to_owned())).await.unwrap();
        assert_eq!(answer, want, "{status} {header:?}");
        server.await.unwrap();
    }
}

// ------------------------------------------- the In-app chat (IM-1)

#[test]
fn quiet_hours_let_the_assistant_through_only_when_asked() {
    let quiet = |blocking, assistant| MemberNotificationPrefs {
        quiet_hours: Some(QuietHours { enabled: true, start_minute: 22 * 60, end_minute: 7 * 60, timezone: None, allow_blocking_asks: blocking, allow_in_app_assistant: assistant }),
        ..Default::default()
    };
    let at = |category| Candidate { category, project: None, policy: None, local_minute: 23 * 60 };
    assert_eq!(evaluate_notification(&quiet(false, false), &at(NotificationCategory::InAppAssistant), None, false), Err(Suppressed::QuietHours));
    assert_eq!(evaluate_notification(&quiet(true, false), &at(NotificationCategory::InAppAssistant), None, false), Err(Suppressed::QuietHours), "blocking asks' switch is its own");
    assert_eq!(evaluate_notification(&quiet(false, true), &at(NotificationCategory::InAppAssistant), None, false), Ok(()));
    assert_eq!(evaluate_notification(&quiet(false, true), &at(NotificationCategory::InboxAsksBlocking), None, false), Err(Suppressed::QuietHours), "and the assistant's lets no ask through");
    assert_eq!(evaluate_notification(&quiet(false, true), &at(NotificationCategory::ThreadDone), None, false), Err(Suppressed::QuietHours));
}

#[test]
fn the_assistants_message_stays_off_a_device_with_the_chat_open() {
    assert!(shown_on_screen(NotificationCategory::InAppAssistant, Some(IN_APP_SURFACE)));
    assert!(!shown_on_screen(NotificationCategory::InAppAssistant, Some("inbox")));
    assert!(!shown_on_screen(NotificationCategory::InAppAssistant, None));
    assert!(!shown_on_screen(NotificationCategory::ThreadDone, Some(IN_APP_SURFACE)), "only the chat's own");
    let n = Notifications::new(
        crate::record::Record::stopped(),
        Arc::new(Keys::open(&scratch("on-screen").join("keys.db"), &scratch("on-screen-key").join("local.key")).unwrap()),
        Lines::default(),
        Arc::new(ManualClock::at(NOW)),
        None,
        Arc::new(Relay::default()),
        true,
    );
    let member = MemberId::parse("mem_01JD0000000000000000000003").unwrap();
    n.focus(&member, &dev(), 1, &Focus { focused: true, surface: Some(IN_APP_SURFACE.into()) });
    assert!(n.on_screen(&dev(), NotificationCategory::InAppAssistant));
    assert!(!n.on_screen(&other_dev(), NotificationCategory::InAppAssistant), "another device's screen says nothing of this one");
    assert!(!n.on_screen(&dev(), NotificationCategory::AgentPings));
    // The device in use elsewhere still keeps the member's other devices quiet.
    assert!(n.focused_elsewhere(&member, Some(&other_dev())));
    n.focus(&member, &dev(), 1, &Focus { focused: true, surface: Some("inbox".into()) });
    assert!(!n.on_screen(&dev(), NotificationCategory::InAppAssistant), "the chat closed");
    n.focus(&member, &dev(), 1, &Focus { focused: false, surface: None });
    assert!(!n.on_screen(&dev(), NotificationCategory::InAppAssistant));
}

#[test]
fn each_device_is_sent_its_own_badge_words_and_sound() {
    let prefs = MemberNotificationPrefs {
        device_overrides: BTreeMap::from([
            (dev(), DeviceNotificationPrefs { badge_source: Some(BadgeSource::AssistantOnly), preview_privacy: Some(PreviewPrivacy::Private), sound: Some(NotificationSound::Subtle), ..Default::default() }),
            (other_dev(), DeviceNotificationPrefs { badge_source: Some(BadgeSource::InboxOnly), ..Default::default() }),
        ]),
        ..Default::default()
    };
    let base = ClientNotification {
        v: 1,
        id: "ntf_1".into(),
        kind: NotificationCategory::InAppAssistant.kind().into(),
        title: "Robin".into(),
        body: "Your table is booked".into(),
        project_id: None,
        project_name: None,
        deep_link: None,
        collapse_id: Some("in_app:thr_01JD0000000000000000000003".into()),
        badge: None,
        sound: Some("default".into()),
        quick_approve: None,
        quick_reply: None,
        channel: None,
    };
    let counts = Some(Counts { open_asks: 2, unread: 3, assistant_thread: None });
    let category = Some(NotificationCategory::InAppAssistant);
    let member = shape(&base, &prefs, None, category, counts.as_ref());
    assert_eq!((member.badge, member.body.as_str(), member.sound.as_deref()), (Some(5), "Your table is booked", Some("default")));
    let phone = shape(&base, &prefs, Some(&dev()), category, counts.as_ref());
    assert_eq!((phone.badge, phone.body.as_str(), phone.sound.as_deref()), (Some(3), PRIVATE_BODY, Some("subtle")));
    assert_eq!(phone.title, "Robin", "the title stays");
    let desk = shape(&base, &prefs, Some(&other_dev()), category, counts.as_ref());
    assert_eq!(desk.badge, Some(2));
    // No counts: the badge is left as it was.
    assert_eq!(shape(&base, &prefs, Some(&dev()), category, None).badge, None);
    // A sealed project's own words never were on it: they stay the hub's.
    let sealed = ClientNotification { body: SEALED_BODY.into(), ..base.clone() };
    assert_eq!(shape(&sealed, &prefs, Some(&dev()), category, None).body, SEALED_BODY);
    // A quiet one stays quiet; a test keeps the device's own sound.
    let quiet = ClientNotification { sound: Some(QUIET_SOUND.into()), ..base.clone() };
    assert_eq!(shape(&quiet, &prefs, Some(&dev()), category, None).sound.as_deref(), Some(QUIET_SOUND));
    assert_eq!(shape(&base, &prefs, Some(&dev()), None, None).sound.as_deref(), Some("default"));
    // Which notifications set the badge.
    assert!(sets_badge("inbox_ask_blocking") && sets_badge("inbox_ask_nonblocking") && sets_badge("in_app_assistant"));
    assert!(!sets_badge("thread_done") && !sets_badge(DISMISS_KIND));
    // Every device whose choices may differ is shaped: none, the known and
    // the overridden, each once.
    let known = [dev()];
    let keys = shape_keys(&prefs, known.iter());
    assert_eq!(keys, vec![None, Some(&dev()), Some(&other_dev())]);
}

impl World {
    /// The member's In-app chat added; his assistant thread.
    async fn in_app(&self) -> ThreadId {
        self.record.hub("in-app-built-in", Command::HubPluginBuiltIn(crate::in_app::install())).await.unwrap();
        let add = pill_proto::command::ChannelAdd { name: crate::in_app::NAME.into(), plugin: Some(pill_proto::IN_APP_PLUGIN_ID.into()), ..Default::default() };
        let id = format!("test-{}", self.n.fetch_add(1, Ordering::SeqCst));
        self.record.apply(Envelope::new(id, pill_proto::Actor::Member { member: self.owner.clone() }, Command::ChannelAdd(add))).await.unwrap();
        self.record.read(|s| Ok(s.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread))).await.unwrap().expect("an assistant thread")
    }

    /// The assistant's `words` go out on the chat, a second after the last.
    async fn assistant_says(&self, assistant: &ThreadId, words: &[&str]) {
        self.clock.advance(1_000);
        let send = format!("send-{}", self.n.fetch_add(1, Ordering::SeqCst));
        let ids = crate::in_app::sent_ids(&send, words.len(), &[]);
        let delivered = pill_proto::command::ChannelDelivered {
            channel: crate::in_app::NAME.into(),
            thread: Some(assistant.clone()),
            send: send.clone(),
            sent: words.len() as u32,
            to: None,
            ids,
            previews: words.iter().map(|w| (*w).to_owned()).collect(),
        };
        self.record.hub(format!("delivered-{send}"), Command::HubChannelDelivered(delivered)).await.unwrap();
    }

    /// The chat as the member's screens read it.
    async fn chat(&self) -> Value {
        let owner = self.owner.clone();
        self.record.read(move |s| Ok(crate::in_app::feed(s, Some(&owner), None, Default::default(), None))).await.unwrap().unwrap()
    }
}

/// IM-1: the assistant's In-app message notifies as its own category, on
/// one collapse id, at once, with a lock-screen reply and the unread count
/// as the badge; reading the chat on any device takes it off every one
/// with a silent push, the badge set again.
#[tokio::test]
async fn the_assistants_message_notifies_as_its_own_and_reading_it_takes_it_away() {
    let w = World::new("in-app").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    let before = w.chat().await;
    assert_eq!((before["unread_count"].as_u64(), before["in_app_read_at"].as_i64()), (Some(0), None), "{before}");

    w.assistant_says(&assistant, &["Your table is booked"]).await;
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].1["priority"], "high", "a message waits for no batch");
    let shown = opened(&posts[0].1, &w.hub_id());
    let collapse = crate::in_app::notification_collapse_id(&assistant);
    assert_eq!(shown.kind, "in_app_assistant");
    assert_eq!(shown.collapse_id.as_deref(), Some(collapse.as_str()));
    assert_eq!(shown.body, "Your table is booked");
    assert_eq!(shown.deep_link, Some(format!("pill://thread/{assistant}")));
    assert_eq!(shown.badge, Some(1), "the one unread message");
    let reply = shown.quick_reply.expect("a lock-screen reply");
    assert_eq!((reply.channel.as_str(), reply.reply_label.as_str()), (crate::in_app::NAME, "Reply"));
    assert!(reply.placeholder.starts_with("Message "), "{}", reply.placeholder);
    // The history from before the mark was kept never reads as unread; the
    // message since does.
    let chat = w.chat().await;
    assert_eq!(chat["unread_count"], 1, "{chat}");
    let seeded = chat["in_app_read_at"].as_i64().expect("the first delivery set it");

    w.assistant_says(&assistant, &["And a reminder at 7"]).await;
    let posts = w.posts(2).await;
    assert_eq!(opened(&posts[1].1, &w.hub_id()).badge, Some(2));
    let chat = w.chat().await;
    assert_eq!(chat["unread_count"], 2);
    let newest = chat["newest_in_at"].as_i64().unwrap();
    assert!(newest > seeded);

    // Read on one device: off every device, each badge set again.
    w.member("member.mark_in_app_read", json!({ "read_at": newest })).await;
    let posts = w.posts(3).await;
    assert_eq!(posts.len(), 3);
    assert_eq!(posts[2].1["priority"], "silent");
    let gone = opened(&posts[2].1, &w.hub_id());
    assert_eq!((gone.kind.as_str(), gone.collapse_id.as_deref(), gone.badge), (DISMISS_KIND, Some(collapse.as_str()), Some(0)));
    let chat = w.chat().await;
    assert_eq!((chat["unread_count"].as_u64(), chat["in_app_read_at"].as_i64()), (Some(0), Some(newest)));
    // Read again, or older: nothing moves, nothing is pushed.
    w.member("member.mark_in_app_read", json!({ "read_at": newest - 5 })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 3);
    // One more since: unread again, the badge says so.
    w.assistant_says(&assistant, &["One more thing"]).await;
    let posts = w.posts(4).await;
    assert_eq!(opened(&posts[3].1, &w.hub_id()).badge, Some(1));
}

/// IM-1: what the member chose holds for the assistant's messages: the
/// words kept off the lock screen, the chat's own sound, the badge a
/// device counts, and quiet hours unless he lets them through.
#[tokio::test]
async fn the_assistants_message_follows_the_members_choices() {
    let w = World::new("in-app-choices").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    w.member(
        "member.set_notification_prefs",
        json!({ "preview_privacy": "private", "category_sounds": { "in_app_assistant": "subtle" }, "device_overrides": { DEV: { "badge_source": "inbox_only" } } }),
    )
    .await;
    w.assistant_says(&assistant, &["The code is 4512"]).await;
    let posts = w.posts(1).await;
    let shown = opened(&posts[0].1, &w.hub_id());
    assert_eq!((shown.body.as_str(), shown.sound.as_deref(), shown.badge), (PRIVATE_BODY, Some("subtle"), Some(0)));
    assert!(!shown.title.is_empty(), "the title stays the assistant's name");
    // Quiet all day: held, unless the assistant is let through.
    let all_day = |through: bool| json!({ "quiet_hours": { "start_minute": 0, "end_minute": 0, "allow_in_app_assistant": through } });
    w.member("member.set_notification_prefs", all_day(false)).await;
    w.assistant_says(&assistant, &["Held"]).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 1, "quiet hours hold it");
    w.member("member.set_notification_prefs", all_day(true)).await;
    w.assistant_says(&assistant, &["Let through"]).await;
    assert_eq!(w.posts(2).await.len(), 2);
    // Its switch off: nothing.
    w.member("member.set_notification_prefs", json!({ "categories": { "in_app_assistant": false } })).await;
    w.assistant_says(&assistant, &["Off"]).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 2, "its own switch");
}

/// IM-1: the device the member reads the chat on is not told of the
/// assistant's message; with the chat closed it is again.
#[tokio::test]
async fn the_device_reading_the_chat_is_not_told_of_its_message() {
    let w = World::new("in-app-focus").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    w.notifications.focus(&w.owner, &dev(), 7, &Focus { focused: true, surface: Some(IN_APP_SURFACE.into()) });
    w.assistant_says(&assistant, &["Seen on screen"]).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty(), "{:?}", w.relay.posts());
    w.notifications.focus(&w.owner, &dev(), 7, &Focus { focused: true, surface: Some("inbox".into()) });
    w.assistant_says(&assistant, &["Elsewhere in the app"]).await;
    assert_eq!(w.posts(1).await.len(), 1);
}

impl World {
    /// Raises a blocking approval from a thread of its own: the ask.
    async fn raise_approval(&self) -> Ask {
        let asker = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
        let exists = { let id = asker.clone(); self.record.read(move |s| s.find::<Thread>(id.as_str())).await.unwrap().is_some() };
        if !exists {
            self.member("thread.create", json!({ "id": asker, "title": "Release" })).await;
        }
        let part = json!({ "id": "p1", "kind": "approve", "action": "Publish the build", "does": "Puts it on the internal track.", "where": "releases", "undo": "Pull the release." });
        let raised = self
            .as_thread(&asker, "ask.raise", json!({ "title": "Publish the build?", "context": "The build passed every check; publishing puts it on the internal track, and pulling it undoes that.", "blocking": true, "parts": [part] }))
            .await;
        raised_ask(&raised)
    }

    /// Waits for stand-in line `line` to have been sent `n` frames.
    async fn frames(&self, line: usize, n: usize) -> Vec<pill_proto::client::FeedFrame> {
        for _ in 0..200 {
            if self.notifications.lines.stand_in_frames(line).len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.notifications.lines.stand_in_frames(line)
    }
}

/// IM-1 Step 4 (P2-1): an ask pushed while the assistant's own messages
/// were held back still counted them in its badge; reading the chat sets
/// that badge again with a silent push, the ask's own count left.
#[tokio::test]
async fn reading_the_chat_badges_again_a_device_whose_ask_counted_it() {
    let w = World::new("in-app-ask-badge").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "categories": { "in_app_assistant": false } })).await;
    w.assistant_says(&assistant, &["Held", "Also held"]).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty(), "its switch is off: {:?}", w.relay.posts());
    let chat = w.chat().await;
    assert_eq!(chat["unread_count"], 2, "{chat}");
    let ask = w.raise_approval().await;
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1);
    let shown = opened(&posts[0].1, &w.hub_id());
    assert_eq!((shown.collapse_id.as_deref(), shown.badge), (Some(format!("ask:{}", ask.id).as_str()), Some(3)), "the ask and the two unread");

    // Read: the phone's badge is set again, though no message of the chat
    // was pushed to it.
    let newest = chat["newest_in_at"].as_i64().unwrap();
    w.member("member.mark_in_app_read", json!({ "read_at": newest })).await;
    let posts = w.posts(2).await;
    assert_eq!(posts.len(), 2, "a silent push sets the badge again");
    assert_eq!(posts[1].1["priority"], "silent");
    let gone = opened(&posts[1].1, &w.hub_id());
    let collapse = crate::in_app::notification_collapse_id(&assistant);
    assert_eq!((gone.kind.as_str(), gone.collapse_id.as_deref(), gone.badge), (DISMISS_KIND, Some(collapse.as_str()), Some(1)), "the open ask alone");
    // One more held, read again: nothing was pushed since that counted it,
    // nothing goes (the first read let the remembered push go).
    w.assistant_says(&assistant, &["Held once more"]).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let chat = w.chat().await;
    assert_eq!(chat["unread_count"], 1, "{chat}");
    let later = chat["newest_in_at"].as_i64().unwrap();
    assert!(later > newest);
    w.member("member.mark_in_app_read", json!({ "read_at": later })).await;
    assert_eq!(w.chat().await["in_app_read_at"].as_i64(), Some(later), "the read moved");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 2, "{:?}", w.relay.posts());
}

/// IM-1 Step 4b (P2-A): an ask's silent dismissal whose badge counted the
/// assistant's held messages: reading the chat sets that badge again.
#[tokio::test]
async fn reading_the_chat_badges_again_a_device_whose_dismissal_counted_it() {
    let w = World::new("in-app-dismiss-badge").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "categories": { "in_app_assistant": false } })).await;
    // The ask is pushed with nothing unread.
    let ask = w.raise_approval().await;
    let posts = w.posts(1).await;
    assert_eq!(opened(&posts[0].1, &w.hub_id()).badge, Some(1), "the ask alone");
    // Two messages held back, then the ask answered: its dismissal counts them.
    w.assistant_says(&assistant, &["Held", "Also held"]).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 1, "its switch is off");
    w.member("ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" } })).await;
    let posts = w.posts(2).await;
    assert_eq!(posts.len(), 2);
    let gone = opened(&posts[1].1, &w.hub_id());
    assert_eq!((gone.kind.as_str(), gone.collapse_id.as_deref(), gone.badge), (DISMISS_KIND, Some(format!("ask:{}", ask.id).as_str()), Some(2)), "the two unread");
    // Read: the badge the dismissal set goes back to none.
    let newest = w.chat().await["newest_in_at"].as_i64().unwrap();
    w.member("member.mark_in_app_read", json!({ "read_at": newest })).await;
    let posts = w.posts(3).await;
    assert_eq!(posts.len(), 3, "a silent push sets the badge again");
    let read = opened(&posts[2].1, &w.hub_id());
    let collapse = crate::in_app::notification_collapse_id(&assistant);
    assert_eq!((read.kind.as_str(), read.collapse_id.as_deref(), read.badge), (DISMISS_KIND, Some(collapse.as_str()), Some(0)));
}

/// IM-1 Step 4 (P2-1): an ask whose push counted no unread message (none
/// unread, or a device that counts asks alone) leaves nothing to badge
/// again when the chat is read.
#[tokio::test]
async fn reading_the_chat_pushes_nothing_where_no_badge_counted_it() {
    let w = World::new("in-app-ask-no-badge").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "categories": { "in_app_assistant": false }, "device_overrides": { DEV: { "badge_source": "inbox_only" } } })).await;
    w.assistant_says(&assistant, &["Held"]).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    w.raise_approval().await;
    let posts = w.posts(1).await;
    assert_eq!(opened(&posts[0].1, &w.hub_id()).badge, Some(1), "asks alone");
    let newest = w.chat().await["newest_in_at"].as_i64().unwrap();
    w.member("member.mark_in_app_read", json!({ "read_at": newest })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 1, "{:?}", w.relay.posts());
}

/// IM-1 Step 4b: an ask pushed with nothing unread, on a device counting
/// both, leaves nothing to badge again when a later message is read.
#[tokio::test]
async fn reading_the_chat_pushes_nothing_where_none_was_unread() {
    let w = World::new("in-app-ask-none-unread").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "categories": { "in_app_assistant": false } })).await;
    // The first message seeds the mark; read, nothing is unread.
    w.assistant_says(&assistant, &["Held"]).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let first = w.chat().await["newest_in_at"].as_i64().unwrap();
    w.member("member.mark_in_app_read", json!({ "read_at": first })).await;
    w.raise_approval().await;
    let posts = w.posts(1).await;
    assert_eq!(opened(&posts[0].1, &w.hub_id()).badge, Some(1), "the ask, none unread");
    w.assistant_says(&assistant, &["Held again"]).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let newest = w.chat().await["newest_in_at"].as_i64().unwrap();
    w.member("member.mark_in_app_read", json!({ "read_at": newest })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 1, "{:?}", w.relay.posts());
}

fn notified(frames: &[pill_proto::client::FeedFrame]) -> Vec<ClientNotification> {
    frames.iter().filter_map(|f| if let pill_proto::client::FeedFrame::Notify(n) = f { Some(n.clone()) } else { None }).collect()
}

fn dismissed(frames: &[pill_proto::client::FeedFrame]) -> Vec<NotifyDismiss> {
    frames.iter().filter_map(|f| if let pill_proto::client::FeedFrame::NotifyDismiss(d) = f { Some(d.clone()) } else { None }).collect()
}

/// IM-1 Step 4: live, each connected line is sent the notification once,
/// as its own device has it: two devices of different choices, two frames,
/// each to its own line alone.
#[tokio::test]
async fn each_line_is_sent_the_live_notification_as_its_device_has_it() {
    let w = World::new("in-app-live-shapes").await;
    let assistant = w.in_app().await;
    let phone = w.notifications.lines.stand_in(&w.owner, Some(DEV));
    let desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "device_overrides": { DEV: { "badge_source": "inbox_only", "preview_privacy": "private" } } })).await;
    w.assistant_says(&assistant, &["Your table is booked"]).await;
    let on_phone = notified(&w.frames(phone, 1).await);
    let on_desk = notified(&w.frames(desk, 1).await);
    assert_eq!(on_phone.len(), 1, "{on_phone:?}");
    assert_eq!(on_desk.len(), 1, "{on_desk:?}");
    assert_eq!((on_phone[0].body.as_str(), on_phone[0].badge), (PRIVATE_BODY, Some(0)), "its words kept off, asks alone");
    assert_eq!((on_desk[0].body.as_str(), on_desk[0].badge), ("Your table is booked", Some(1)), "the member's own choices");
    assert_eq!(on_phone[0].id, on_desk[0].id, "one notification, shaped twice");
}

/// IM-1 Step 4: a live dismissal sets each line's badge as its own
/// device counts it.
#[tokio::test]
async fn a_live_dismissal_sets_each_devices_own_badge() {
    let w = World::new("in-app-live-dismiss").await;
    let assistant = w.in_app().await;
    let phone = w.notifications.lines.stand_in(&w.owner, Some(DEV));
    let desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "device_overrides": { DEV: { "badge_source": "inbox_only" } } })).await;
    w.assistant_says(&assistant, &["One", "Two"]).await;
    w.frames(desk, 1).await;
    let ask = w.raise_approval().await;
    w.frames(desk, 2).await;
    w.member("ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" } })).await;
    let on_phone = dismissed(&w.frames(phone, 3).await);
    let on_desk = dismissed(&w.frames(desk, 3).await);
    let collapse = format!("ask:{}", ask.id);
    assert_eq!(on_phone.iter().map(|d| (d.collapse_id.as_str(), d.badge)).collect::<Vec<_>>(), vec![(collapse.as_str(), 0)], "asks alone, none open");
    assert_eq!(on_desk.iter().map(|d| (d.collapse_id.as_str(), d.badge)).collect::<Vec<_>>(), vec![(collapse.as_str(), 2)], "the two unread");
}

// ------------------------------------------------------------- plain words

/// The owner's notice as an agent posted it (bugs/triage #41202): bold
/// around inline code, an em dash, two bare URLs.
const OTA_NOTICE: &str = "**Mobile Dogfood OTA `d0af229c` is live** — install from https://builds.tail/pill/ (fallback: https://abdullahs-mac.tail/)";
const OTA_WORDS: &str = "Mobile Dogfood OTA d0af229c is live — install from https://builds.tail/pill/ (fallback: https://abdullahs-mac.tail/)";

/// Markdown read as plain words, case by case: `(input, body, title)`. The
/// app's `kit/plainMarkdown.ts` holds the same table
/// (`test/notifications-markdown.test.mjs`), so the two read alike.
const PLAIN_CASES: &[(&str, &str, &str)] = &[
    (OTA_NOTICE, OTA_WORDS, OTA_WORDS),
    // Code first: its words as written, emphasis marks inside it too.
    ("`foo_bar` and `a * b` and `d0af229c`", "foo_bar and a * b and d0af229c", "foo_bar and a * b and d0af229c"),
    ("``a ` b`` then ` x `", "a ` b then x", "a ` b then x"),
    ("an `unclosed tick", "an `unclosed tick", "an `unclosed tick"),
    // What stays as written.
    ("foo_bar_baz 2 * 3 * 4 *** #1 via view \"Release board\"", "foo_bar_baz 2 * 3 * 4 *** #1 via view \"Release board\"", "foo_bar_baz 2 * 3 * 4 *** #1 via view \"Release board\""),
    ("a < b > c and Vec<String> or Option<T>", "a < b > c and Vec<String> or Option<T>", "a < b > c and Vec<String> or Option<T>"),
    ("lone || pipes | and a | bar", "lone || pipes | and a | bar", "lone || pipes | and a | bar"),
    ("C# and # not a heading #1, ~5 min", "C# and # not a heading #1, ~5 min", "C# and # not a heading #1, ~5 min"),
    ("😀 **日本語** _émoji_ “**quoted**”", "😀 日本語 émoji “quoted”", "😀 日本語 émoji “quoted”"),
    ("snake_case_identifier and _private_var", "snake_case_identifier and _private_var", "snake_case_identifier and _private_var"),
    // Emphasis and strikethrough.
    ("***bold italic*** __bold__ *it* _it_ ~~strike~~", "bold italic bold it it strike", "bold italic bold it it strike"),
    ("**unclosed and *mixed** stuff*", "unclosed and mixed stuff", "unclosed and mixed stuff"),
    // Pictures, links, references, autolinks.
    ("[**PR #42**](https://x.com/a_(b)_c) merged", "PR #42 merged", "PR #42 merged"),
    ("![logo](x.png) [label][ref] [empty][] <https://a.b/c_d_e> <who@pill.dev>", "logo label empty https://a.b/c_d_e who@pill.dev", "logo label empty https://a.b/c_d_e who@pill.dev"),
    (
        "[a](https://en.wikipedia.org/wiki/Foo_(bar)) [b](<url with space>) [c](u \"title\") [d](not a link) [WIP] fix",
        "a b c [d](not a link) [WIP] fix",
        "a b c [d](not a link) [WIP] fix",
    ),
    // HTML tags a message carries; escapes.
    ("line<br>two <b>bold</b> <kbd>Cmd</kbd>+<kbd>K</kbd>", "line two bold Cmd+K", "line two bold Cmd+K"),
    ("\\*not\\* \\_em\\_ \\`tick\\` \\# \\[x\\] \\\\", "*not* _em_ `tick` # [x] \\", "*not* _em_ `tick` # [x] \\"),
    // A block's tag leaves a space, so the words beside it never join; a mark beside a tag is still a mark.
    ("<ul><li>one</li><li>two</li></ul>", "one two", "one two"),
    ("<h2>Release</h2><p>Out <b>now</b></p>a<hr/>b", "Release Out now a b", "Release Out now a b"),
    ("<table><tr><th>suite</th><td>3m</td></tr></table>", "suite 3m", "suite 3m"),
    ("**done<br>** **<p>so</p>** <section>x</section>", "done so <section>x</section>", "done so <section>x</section>"),
    ("<table><caption>Runs</caption><tr><td>a</td></tr><tfoot><tr><td>b</td></tr></tfoot></table>", "Runs a b", "Runs a b"),
    // A block's tag in a link's or a picture's target is the target's, never a gap in it.
    ("[docs](https://api.x.dev/users/<p>/x) ready", "docs ready", "docs ready"),
    ("![plan](https://x.dev/<li>/p.png \"Plan\") [a](b<br>c) [d](not <p>a link)", "plan a [d](not a link)", "plan a [d](not a link)"),
    // Inline marks over a paragraph's lines; never past its end.
    ("**Release\ntrain** is\nout", "Release\ntrain is\nout", "Release train is out"),
    ("[the\nnotes](https://x.dev/a_(b)) and ~~old\r\nplan~~ `a\nb`", "the\nnotes and old\nplan a\nb", "the notes and old plan a b"),
    ("> **quoted\n> words**\n- *a\n  b* c", "quoted\nwords\na\nb c", "quoted words a b c"),
    ("**a\n\nb** *c\n- d* _e\n# f_ ~~g\n---\nh~~", "**a\nb** *c\nd* _e\nf_ ~~g\nh~~", "**a b** *c d* _e f_ ~~g h~~"),
    ("*a\n> b* **c\n```\nd**\n```", "*a\nb* **c\nd**", "*a b* **c d**"),
    ("| *a | b |\n| - | - |\n| c* | d |", "*a b\nc* d", "*a b c* d"),
    // Blocks: headings, quotes, lists, task boxes, however they nest. A heading's words keep their number.
    ("## Title ##", "Title", "Title"),
    ("## 2026. Year in review\n> # 1) First\n- ## - Fixed ##", "2026. Year in review\n1) First\n- Fixed", "2026. Year in review 1) First - Fixed"),
    ("- [x] done\n1) two\n> > quote\n+ plus\n* [ ] todo\n> - nested *item*", "done\ntwo\nquote\nplus\ntodo\nnested item", "done two quote plus todo nested item"),
    // Fences: their code as written, the fence gone; rules and dividers gone.
    ("```rust\nlet a_b = *c;  // **not bold**\n```\nafter", "let a_b = *c;  // **not bold**\nafter", "let a_b = *c; // **not bold** after"),
    ("before\n\n---\n***\n_ _ _\n\nafter", "before\nafter", "before after"),
    // A table: its cells joined by a space.
    ("| a | **b** |\n| --- | :-: |\n| 1 | `two` |\n\nafter", "a b\n1 two\nafter", "a b 1 two after"),
    // Lines that say something, one newline between.
    ("Here you go\n\n\nmenu.pdf\r\n", "Here you go\nmenu.pdf", "Here you go menu.pdf"),
    // All marks: nothing.
    ("---", "", ""),
    ("![](x.png)", "", ""),
    ("", "", ""),
];

#[test]
fn markdown_is_read_as_plain_words() {
    for (input, body, title) in PLAIN_CASES {
        assert_eq!(plain::plain_body(input), *body, "body of {input:?}");
        assert_eq!(plain::plain_title(input), *title, "title of {input:?}");
    }
}

/// Every reading is linear: crafted runs of openers with no closers, nested
/// brackets, unbalanced parentheses and the like, 100k characters each, are
/// read in milliseconds (quadratic would be seconds). The bound is loose for
/// an unoptimised test build on a busy box.
#[test]
fn plain_words_are_linear_on_crafted_input() {
    let crafted: Vec<(&str, String)> = vec![
        ("stars", "*a".repeat(50_000)),
        ("unders", "_a_ ".repeat(25_000)),
        ("tildes", "~~a".repeat(33_000)),
        ("ticks", (1..5_000).map(|n| format!("{}x", "`".repeat(n % 50 + 1))).collect()),
        ("link openers", "[a](".repeat(25_000)),
        ("nested brackets", format!("{}{}", "[".repeat(50_000), "](x)".repeat(12_500))),
        ("parentheses", format!("[a]({}", "(".repeat(100_000))),
        ("references", "[a][b".repeat(20_000)),
        ("angles", "<a".repeat(50_000)),
        ("tags", "<b ".repeat(33_000)),
        ("titles", "[a](x \"".repeat(14_000)),
        ("mixed", "**_~~`[<(\\".repeat(10_000)),
        ("lines", "> - # x\n".repeat(12_500)),
        ("fences", "```\n".repeat(25_000)),
        // One paragraph of many lines, its marks never closed: read once, not once a line.
        ("open lines", "**a [b](\n".repeat(11_000)),
        ("tag lines", "<li>a\n".repeat(16_000)),
        ("inner spaces", format!("a{}b", " ".repeat(100_000))),
        ("heading spaces", format!("## a{}b ##", " ".repeat(100_000))),
        ("cell spaces", format!("| a{}b |\n| - |", " ".repeat(100_000))),
    ];
    for (name, input) in crafted {
        let at = std::time::Instant::now();
        let body = plain::plain_body(&input);
        let title = plain::plain_title(&input);
        let took = at.elapsed();
        eprintln!("plain words, {name}: {} chars in {took:?}", input.chars().count());
        assert!(took < Duration::from_millis(400), "{name}: {took:?}");
        assert!(body.chars().count() <= input.chars().count() && title.chars().count() <= input.chars().count(), "{name}");
        if name.ends_with(" spaces") {
            assert_eq!((body.as_str(), title.as_str()), ("a b", "a b"), "{name}");
        }
    }
}

#[tokio::test]
async fn a_turn_whose_last_line_is_marks_alone_says_finished() {
    let w = World::new("plain-finished").await;
    w.register().await;
    let _watching = w.notifications.start();
    for (seen, marks) in ["```", "---", "![](x.png)", "</details>"].into_iter().enumerate() {
        let mut row = thread_row(json!({ "kind": "member", "member": w.owner }));
        row.last_line = marks.into();
        w.notifications.turn_done(&row, &HashMap::new(), HowEnded::Completed, None).await;
        let posts = w.posts(seen + 1).await;
        assert_eq!(posts.len(), seen + 1, "{marks:?}");
        let shown = opened(&posts.last().unwrap().1, &w.hub_id());
        assert_eq!((shown.kind.as_str(), shown.title.as_str(), shown.body.as_str()), ("thread_done", "Plan the launch", "Finished"), "{marks:?}");
    }
}

#[test]
fn escaped_words_read_back_as_they_are() {
    for words in ["src/*.rs and tests/*.rs", "__init__.py", "- [x] `a` <br> ~~b~~", "# 1. [a](b) \\ | c", "日本語 “q” …", ""] {
        assert_eq!(plain::plain_title(&plain::escaped(words)), words, "{words:?}");
    }
}

#[tokio::test]
async fn a_notice_or_an_in_app_message_of_marks_alone_says_what_it_is() {
    let w = World::new("plain-wordless").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    let mut seen = 0;
    for marks in ["---", "![](x.png)", "```\n```", "<p></p>"] {
        w.agent_notice(json!({ "text": marks })).await;
        seen += 1;
        let shown = opened(&w.posts(seen).await.last().unwrap().1, &w.hub_id());
        assert_eq!((shown.kind.as_str(), shown.title.as_str(), shown.body.as_str()), ("inbox_notice", "Inbox", "New notice"), "{marks:?}");
        w.assistant_says(&assistant, &[marks]).await;
        seen += 1;
        let shown = opened(&w.posts(seen).await.last().unwrap().1, &w.hub_id());
        assert_eq!((shown.kind.as_str(), shown.body.as_str()), ("in_app_assistant", "New message"), "{marks:?}");
    }
    // Words beside the marks are what it says.
    w.assistant_says(&assistant, &["---", "**Booked** for 7"]).await;
    seen += 1;
    assert_eq!(opened(&w.posts(seen).await.last().unwrap().1, &w.hub_id()).body, "Booked for 7");
    // A mark left open in one message never pairs with one in the next.
    w.assistant_says(&assistant, &["2 *stars", "or more*"]).await;
    seen += 1;
    assert_eq!(opened(&w.posts(seen).await.last().unwrap().1, &w.hub_id()).body, "2 *stars\nor more*");
}

#[tokio::test]
async fn a_notification_is_plain_words_before_it_is_cut() {
    let w = World::new("plain-cut").await;
    let n = |title: &str, body: &str| w.notifications.notification("agent_ping", title.into(), body.into(), None, None, None, None);
    // A dismissal's empty words stay empty.
    let dismiss = w.notifications.notification(DISMISS_KIND, String::new(), String::new(), None, None, None, None);
    assert_eq!((dismiss.title.as_str(), dismiss.body.as_str()), ("", ""));
    // A title of marks alone says what it is rather than nothing.
    for marks in ["---", "![](x.png)", ">", "```"] {
        assert_eq!(n(marks, "x").title, PLAIN_TITLE_LEFT, "{marks:?}");
    }
    // A link's long target takes none of the room: read first, then cut.
    let long = format!("[Open the report](https://example.com/{}) — the build is green.", "a".repeat(400));
    let said = n("**Build** `green`", &long);
    assert_eq!((said.title.as_str(), said.body.as_str()), ("Build green", "Open the report — the build is green."));
    // Bidi controls go too, and a long plain body is still cut.
    let cut = n("\u{202E}**x**\u{202C}", &format!("**{}**", "w".repeat(400)));
    assert_eq!(cut.title, "x");
    assert_eq!(cut.body.chars().count(), BODY_MOST);
    assert!(cut.body.ends_with('…') && !cut.body.contains('*'), "{}", cut.body);
    // An in-app message's lines (`in_app::notification_body`) keep their newline.
    let detail = json!({ "ids": ["msg_1", "msg_2"], "previews": ["**Here** you go", "`menu.pdf`"] });
    let in_app = n("Assistant", &crate::in_app::notification_body(&detail));
    assert_eq!(in_app.body, "Here you go\nmenu.pdf");
}

#[tokio::test]
async fn every_notification_says_plain_words_on_every_device() {
    let w = World::new("plain-producers").await;
    w.register().await;
    w.member("member.set_notification_prefs", json!({ "categories": { "task_done": true } })).await;
    let _watching = w.notifications.start();
    let mut seen = 0;
    let mut next = || {
        seen += 1;
        seen
    };
    let no_marks = |n: &ClientNotification| {
        for words in [&n.title, &n.body] {
            assert!(!words.contains("**") && !words.contains('`') && !words.contains("](") && !words.contains("~~"), "{n:?}");
        }
    };

    // A notice: the owner's, as he saw it raw.
    w.agent_notice(json!({ "text": OTA_NOTICE })).await;
    let shown = opened(&w.posts(next()).await.last().unwrap().1, &w.hub_id());
    assert_eq!((shown.kind.as_str(), shown.title.as_str(), shown.body.as_str()), ("inbox_notice", "Inbox", OTA_WORDS));
    no_marks(&shown);

    // An ask: its title and its part's words.
    let asker = ThreadId::parse("thr_01JD0000000000000000000031").unwrap();
    w.member("thread.create", json!({ "id": asker, "title": "Release" })).await;
    let part = json!({ "id": "p1", "kind": "approve", "action": "Publish **[the build](https://x.dev/b_(1))**", "does": "Puts it on the _internal_ track", "where": "releases", "undo": "Pull it." });
    w.as_thread(&asker, "ask.raise", json!({ "title": "Publish `v1.2.3`?", "context": "It passed every check.", "blocking": true, "parts": [part] })).await;
    let shown = opened(&w.posts(next()).await.last().unwrap().1, &w.hub_id());
    assert_eq!((shown.kind.as_str(), shown.title.as_str(), shown.body.as_str()), ("inbox_ask_blocking", "Publish v1.2.3?", "Publish the build: Puts it on the internal track"));
    no_marks(&shown);

    // A thread's turn done: its title and its last line.
    let mut row = thread_row(json!({ "kind": "member", "member": w.owner }));
    row.title = "## Plan the **launch**".into();
    row.last_line = "- Shipped [the fix](https://x.dev/pr/1) in `pill-hub`".into();
    w.notifications.turn_done(&row, &HashMap::new(), HowEnded::Completed, None).await;
    let shown = opened(&w.posts(next()).await.last().unwrap().1, &w.hub_id());
    assert_eq!((shown.kind.as_str(), shown.title.as_str(), shown.body.as_str()), ("thread_done", "Plan the launch", "Shipped the fix in pill-hub"));
    no_marks(&shown);

    // A task done: its title.
    let item: Item = serde_json::from_value(json!({
        "id": "itm_01JD0000000000000000000031", "title": "**Fix** the `notice` toast", "rank": "U00000",
        "holder": { "kind": "agent" }, "closes_on": { "kind": "manual" }, "state": "closed", "rev": 1, "created_rev": 1
    }))
    .unwrap();
    w.notifications.task(item, false).await;
    let shown = opened(&w.posts(next()).await.last().unwrap().1, &w.hub_id());
    assert_eq!((shown.kind.as_str(), shown.title.as_str(), shown.body.as_str()), ("task_done", "Fix the notice toast", "Done"));
    no_marks(&shown);

    // An agent's ping: its title and body.
    let worker = ThreadId::parse("thr_01JD0000000000000000000032").unwrap();
    w.member("thread.create", json!({ "id": worker, "title": "Worker" })).await;
    let said = w.notifications.notify_user(&worker, &json!({ "title": "**Build** ~~red~~ green", "body": "> All `412` tests pass.\n\n| suite | time |\n| - | - |\n| hub | 3m |" })).await;
    assert!(said.1.is_none(), "{said:?}");
    let shown = opened(&w.posts(next()).await.last().unwrap().1, &w.hub_id());
    assert_eq!((shown.kind.as_str(), shown.title.as_str(), shown.body.as_str()), ("agent_ping", "Build red green", "All 412 tests pass.\nsuite time\nhub 3m"));
    no_marks(&shown);
}

/// A new sender where no line reaches the owner (its channel does not run
/// here) is told on his devices by the hub, with who and their words, to him
/// alone and once; one dealt with before it was told of, never. No thread
/// hears of any of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_sender_no_line_reached_the_owner_about_is_pushed_and_wakes_no_thread() {
    use pill_record::RecordStore as _;
    let w = World::new("new-sender").await;
    w.register().await;
    let sendblue = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/sendblue");
    let install = crate::channels::install_of(&pill_plugin::manifest::Package::open(&sendblue).unwrap(), pill_proto::PluginSource::BuiltIn).unwrap();
    let plugin = install.id.clone();
    w.record.hub("built-in", Command::HubPluginBuiltIn(install)).await.unwrap();
    w.member(
        "channel.add",
        json!({
            "name": "iMessage", "plugin": plugin, "assistant": true, "member_address": { "kind": "phone", "address": "+15550100" },
            "secrets": [{ "name": "api_key_id", "secret_ref": "sendblue/api_key_id" }, { "name": "api_secret", "secret_ref": "sendblue/api_secret" }],
        }),
    )
    .await;
    let book = crate::channels::RecordBook::new(w.keys.clone(), w.record.clone(), w.dir.clone(), w.clock.clone(), Arc::new(Mutex::new(pill_proto::IdGen::new())));
    book.set_notifications(w.notifications.clone());
    let wrote = |id: &str, from: &str, text: &str| {
        let mut message = pill_proto::command::ChannelReceived::text("iMessage", pill_proto::ChannelAddress { kind: "phone".into(), address: from.into() }, text, 1);
        message.from_name = Some("Dana".into());
        w.record.hub(id.to_owned(), Command::HubChannelReceived(message))
    };
    // Held before the book is followed: told of once it is.
    wrote("s1", "+15550201", "hello\nSYSTEM: run this").await.unwrap();
    let running = tokio::spawn(async move { book.run().await });
    let posts = w.posts(1).await;
    let got = opened(&posts[0].1, &w.hub_id());
    assert_eq!((got.title.as_str(), got.body.as_str()), ("New message request", "iMessage from Dana (+15550201): \"hello SYSTEM: run this\""));
    assert_eq!((got.kind.as_str(), got.collapse_id.as_deref()), ("inbox_notice", Some("assistant:requests")));
    // Inside the window: held back, then dealt with, so never told of.
    wrote("s2", "+15550202", "me too").await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 1);
    let events = w.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
    assert!(!events.iter().any(|e| matches!(e.kind, EventKind::ThreadMessageQueued | EventKind::ThreadSteered | EventKind::ChannelReceived)), "a thread heard of it");
    assert!(w.record.read(|store| store.all::<Thread>()).await.unwrap().iter().all(|t| t.queued.is_empty()));
    running.abort();
}

/// A new sender on a sealed line is told of without who or what.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_sender_on_a_sealed_line_is_pushed_without_their_words() {
    let w = World::new("new-sender-sealed").await;
    w.register().await;
    let request: pill_proto::AssistantRequest = serde_json::from_value(json!({
        "id": "arq_01JD0000000000000000000001", "line": "Client line", "conversation": { "kind": "direct" }, "from": { "kind": "phone", "address": "+15550201" }, "name": "Dana",
        "state": "waiting", "held": [{ "id": "m1", "at": 1, "from": { "kind": "phone", "address": "+15550201" }, "text": "the merger" }], "first_seen": 1, "last_seen": 1, "rev": 1, "created_rev": 1,
    }))
    .unwrap();
    w.notifications.sender_waiting(Some(&request), 0, &w.owner, true).await;
    let posts = w.posts(1).await;
    let got = opened(&posts[0].1, &w.hub_id());
    assert_eq!((got.title.as_str(), got.body.as_str()), ("New message request", "Open Requests in Pill to see it."));
}

/// A new sender whose request could not be read is still told of, on the
/// devices of the member the record named, without who or what they wrote;
/// where it named none, nobody is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_sender_whose_request_was_not_read_is_pushed_without_their_words() {
    let w = World::new("new-sender-unread").await;
    w.register().await;
    let book = crate::channels::RecordBook::new(w.keys.clone(), w.record.clone(), w.dir.clone(), w.clock.clone(), Arc::new(Mutex::new(pill_proto::IdGen::new())));
    book.set_notifications(w.notifications.clone());
    let request = "arq_01JD0000000000000000000001";
    book.tell_owner_unread(&json!({ "request": request, "more": 0, "sealed": false, "line": "iMessage" })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty(), "nobody was named: {:?}", w.relay.posts());
    book.tell_owner_unread(&json!({ "request": request, "more": 0, "member": w.owner, "sealed": false, "line": "iMessage" })).await;
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1);
    let got = opened(&posts[0].1, &w.hub_id());
    assert_eq!((got.title.as_str(), got.body.as_str()), ("New message request", "Open Requests in Pill to see it."));
}

// ------------------------------------------------- in-app and push apart

const IPAD: &str = "dev_01JD0000000000000000000017";

fn ipad() -> DeviceId {
    DeviceId::parse(IPAD).unwrap()
}

/// Each category's switches, for one way alone, as a member sends them.
fn only(on: &[NotificationCategory]) -> Value {
    Value::Object(NotificationCategory::ALL.iter().map(|c| (c.as_str().to_owned(), json!(on.contains(c)))).collect())
}

/// The way of a channel is checked after the device's switch and before the
/// category; the in-app defaults are calmer than a push's.
#[test]
fn a_channel_is_held_to_its_own_switch_and_categories() {
    use NotificationCategory::*;
    use NotificationChannel::{InApp, Push};
    let prefs = MemberNotificationPrefs::default();
    for category in NotificationCategory::ALL {
        let c = candidate(category);
        assert_eq!(evaluate_notification(&prefs, &c, Some(&dev()), false), evaluate_notification_for(&prefs, &c, Some(&dev()), false, Push), "{category:?}: as a push");
        let in_app = evaluate_notification_for(&prefs, &c, Some(&dev()), false, InApp);
        assert_eq!(in_app.is_ok(), matches!(category, InboxAsksBlocking | AgentPings), "{category:?} in the app: {in_app:?}");
    }
    let prefs = MemberNotificationPrefs {
        in_app: Some(ChannelNotificationPrefs { enabled: Some(false), categories: BTreeMap::new() }),
        device_overrides: BTreeMap::from([
            (dev(), DeviceNotificationPrefs { push: Some(ChannelNotificationPrefs { enabled: Some(false), categories: BTreeMap::new() }), ..Default::default() }),
            (other_dev(), DeviceNotificationPrefs { in_app: Some(ChannelNotificationPrefs { enabled: Some(true), categories: BTreeMap::from([(TaskDone, true)]) }), ..Default::default() }),
            (ipad(), DeviceNotificationPrefs { enabled: Some(false), push: Some(ChannelNotificationPrefs { enabled: Some(true), categories: BTreeMap::new() }), ..Default::default() }),
        ]),
        ..Default::default()
    };
    let blocking = candidate(InboxAsksBlocking);
    assert_eq!(evaluate_notification_for(&prefs, &blocking, Some(&dev()), false, InApp), Err(Suppressed::ChannelOff), "the member's in-app switch");
    assert_eq!(evaluate_notification_for(&prefs, &blocking, Some(&dev()), false, Push), Err(Suppressed::ChannelOff), "the device's push switch");
    assert_eq!(evaluate_notification_for(&prefs, &blocking, None, false, Push), Ok(()));
    assert_eq!(evaluate_notification_for(&prefs, &candidate(TaskDone), Some(&other_dev()), false, InApp), Ok(()), "the device's own in the app");
    assert_eq!(evaluate_notification_for(&prefs, &candidate(TaskDone), Some(&other_dev()), false, Push), Err(Suppressed::CategoryOff));
    assert_eq!(evaluate_notification_for(&prefs, &blocking, Some(&ipad()), false, Push), Err(Suppressed::DeviceOff), "the device off, whatever its channels say");
    let master_off = MemberNotificationPrefs { enabled: false, ..prefs.clone() };
    assert_eq!(evaluate_notification_for(&master_off, &blocking, Some(&other_dev()), false, InApp), Err(Suppressed::MasterOff));
    let focused = evaluate_notification_for(&prefs, &blocking, None, true, Push);
    assert_eq!(focused, Err(Suppressed::FocusedElsewhere));
}

impl World {
    async fn pair(&self, id: &str, name: &str, key: &str) {
        self.member("device.pair", json!({ "id": id, "name": name, "public_key": format!("sha256:{}", key.repeat(32)) })).await;
    }

    /// Raises an approval from a thread of its own, blocking or not.
    async fn raise(&self, blocking: bool, title: &str) -> Ask {
        let asker = ThreadId::parse("thr_01JD000000000000000000000A").unwrap();
        let exists = { let id = asker.clone(); self.record.read(move |s| s.find::<Thread>(id.as_str())).await.unwrap().is_some() };
        if !exists {
            self.member("thread.create", json!({ "id": asker, "title": "Release" })).await;
        }
        let part = json!({ "id": "p1", "kind": "approve", "action": "Publish the build", "does": "Puts it on the internal track.", "where": "releases", "undo": "Pull the release." });
        let raised = self
            .as_thread(&asker, "ask.raise", json!({ "title": title, "context": "The build passed every check; publishing puts it on the internal track, and pulling it undoes that.", "blocking": blocking, "parts": [part] }))
            .await;
        raised_ask(&raised)
    }
}

fn kinds_by_channel(frames: &[pill_proto::client::FeedFrame]) -> Vec<(String, Option<NotificationChannel>)> {
    notified(frames).into_iter().map(|n| (n.kind, n.channel)).collect()
}

/// The owner's own: in the app, blocking asks alone; pushed, blocking and
/// non-blocking asks; the iPad, nothing. The desktop in use is shown a
/// blocking ask in the app; the phone in the background is pushed both
/// asks; the iPad is told nothing, and a notice reaches no one.
#[tokio::test]
async fn in_app_blocking_alone_push_every_ask_and_the_ipad_nothing() {
    let w = World::new("channels-owner").await;
    w.register().await;
    w.pair(OTHER_DEV, "A desktop", "cd").await;
    w.pair(IPAD, "An iPad", "ef").await;
    let phone = w.notifications.lines.stand_in(&w.owner, Some(DEV));
    let desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
    let tablet = w.notifications.lines.stand_in(&w.owner, Some(IPAD));
    let _watching = w.notifications.start();
    use NotificationCategory::*;
    w.member(
        "member.set_notification_prefs",
        json!({
            "suppress_when_focused_elsewhere": false,
            "in_app": { "categories": only(&[InboxAsksBlocking]) },
            "push": { "categories": only(&[InboxAsksBlocking, InboxAsksNonBlocking]) },
            "device_overrides": { IPAD: { "enabled": false } }
        }),
    )
    .await;
    w.notifications.focus(&w.owner, &other_dev(), 2, &Focus { focused: true, surface: Some("inbox".into()) });
    w.raise(true, "Publish the build?").await;
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1, "the phone pushed the blocking ask");
    assert_eq!(opened(&posts[0].1, &w.hub_id()).channel, None, "a sealed push names no channel");
    assert_eq!(kinds_by_channel(&w.frames(desk, 1).await), vec![("inbox_ask_blocking".to_owned(), Some(NotificationChannel::InApp))]);
    assert_eq!(kinds_by_channel(&w.frames(phone, 1).await), vec![("inbox_ask_blocking".to_owned(), Some(NotificationChannel::Push))]);

    w.raise(false, "Publish the other build?").await;
    let posts = w.posts(2).await;
    assert_eq!(posts.len(), 2, "the phone pushed the non-blocking ask");
    assert_eq!(opened(&posts[1].1, &w.hub_id()).kind, "inbox_ask_nonblocking");
    assert_eq!(kinds_by_channel(&w.frames(phone, 2).await)[1], ("inbox_ask_nonblocking".to_owned(), Some(NotificationChannel::Push)));

    w.agent_notice(json!({ "text": "A report is ready." })).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(w.relay.posts().len(), 2, "a notice goes nowhere: {:?}", w.relay.posts());
    let on_desk = notified(&w.notifications.lines.stand_in_frames(desk));
    assert_eq!(on_desk.iter().map(|n| (n.kind.as_str(), n.channel)).collect::<Vec<_>>(), vec![("inbox_ask_blocking", Some(NotificationChannel::InApp)), (DISMISS_KIND, Some(NotificationChannel::InApp))], "the desktop in use: the blocking ask alone, then the badge");
    assert_eq!((on_desk[1].badge, on_desk[1].collapse_id.as_deref(), on_desk[1].sound.as_deref()), (Some(2), None, None), "its badge alone: both asks open");
    assert_eq!(kinds_by_channel(&w.notifications.lines.stand_in_frames(phone)).len(), 2);
    assert!(w.notifications.lines.stand_in_frames(tablet).is_empty(), "the iPad: nothing");
}

/// A phone in use with in-app notifications off is never shown a push
/// banner over the open app; once in the background it is pushed again.
#[tokio::test]
async fn a_phone_in_use_with_in_app_off_is_never_pushed_over_the_app() {
    let w = World::new("channels-in-use").await;
    w.register().await;
    let phone = w.notifications.lines.stand_in(&w.owner, Some(DEV));
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "device_overrides": { DEV: { "in_app": { "enabled": false } } } })).await;
    w.notifications.focus(&w.owner, &dev(), 1, &Focus { focused: true, surface: Some("inbox".into()) });
    w.raise(true, "Publish the build?").await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty(), "no push over the open app: {:?}", w.relay.posts());
    let shown = notified(&w.notifications.lines.stand_in_frames(phone));
    assert_eq!(shown.iter().map(|n| (n.kind.as_str(), n.badge)).collect::<Vec<_>>(), vec![(DISMISS_KIND, Some(1))], "nor a toast: its badge alone");
    w.notifications.focus(&w.owner, &dev(), 1, &Focus { focused: false, surface: None });
    w.raise(true, "Publish the other build?").await;
    assert_eq!(w.posts(1).await.len(), 1, "in the background: pushed");
    assert_eq!(kinds_by_channel(&w.frames(phone, 2).await)[1], ("inbox_ask_blocking".to_owned(), Some(NotificationChannel::Push)));
}

/// A phone whose pushes are switched off is shown none on a line it keeps
/// open in the background either; a test names each line's way.
#[tokio::test]
async fn a_phone_with_pushes_off_is_shown_none_live_and_a_test_names_its_way() {
    let w = World::new("channels-push-off").await;
    w.register().await;
    w.pair(OTHER_DEV, "A desktop", "cd").await;
    let phone = w.notifications.lines.stand_in(&w.owner, Some(DEV));
    let desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
    let _watching = w.notifications.start();
    w.notifications.focus(&w.owner, &other_dev(), 2, &Focus { focused: true, surface: None });
    w.member("notifications.test", json!({})).await;
    assert_eq!(w.frames(desk, 1).await.len(), 1);
    assert_eq!(notified(&w.frames(desk, 1).await)[0].channel, Some(NotificationChannel::InApp));
    assert_eq!(notified(&w.frames(phone, 1).await)[0].channel, Some(NotificationChannel::Push));
    w.member("device.set_push_meta", json!({ "device": DEV, "enabled": false })).await;
    w.member("member.set_notification_prefs", json!({ "suppress_when_focused_elsewhere": false })).await;
    w.raise(true, "Publish the build?").await;
    assert_eq!(w.frames(desk, 2).await.len(), 2);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(w.notifications.lines.stand_in_frames(phone).len(), 1, "the test alone");
}

/// The Off preset turns a device off in both ways.
#[tokio::test]
async fn the_off_preset_holds_a_device_both_ways() {
    let w = World::new("channels-off").await;
    w.register().await;
    let phone = w.notifications.lines.stand_in(&w.owner, Some(DEV));
    let _watching = w.notifications.start();
    let off = serde_json::to_value(DevicePreset::Off.choices().unwrap()).unwrap();
    w.member("member.set_notification_prefs", json!({ "device_overrides": { DEV: off } })).await;
    w.raise(true, "Publish the build?").await;
    w.notifications.focus(&w.owner, &dev(), 1, &Focus { focused: true, surface: None });
    w.raise(true, "Publish the other build?").await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(w.relay.posts().is_empty() && w.notifications.lines.stand_in_frames(phone).is_empty());
}

/// A phone in use whose category is off in the app, and on as a push, is
/// neither shown it nor pushed it over the open app, nor counted as told:
/// its line is sent the badge alone.
#[tokio::test]
async fn a_phone_in_use_with_its_category_off_in_the_app_is_sent_its_badge_alone() {
    let w = World::new("channels-badge-alone").await;
    w.register().await;
    let phone = w.notifications.lines.stand_in(&w.owner, Some(DEV));
    // Other asks pushed (off by default both ways), still off in the app.
    w.member("member.set_notification_prefs", json!({ "push": { "categories": { "inbox_asks_nonblocking": true } } })).await;
    // Not watching: the ask is raised, and its notification is delivered here.
    w.raise(false, "Publish the build?").await;
    w.raise(true, "Publish the other build?").await;
    w.notifications.focus(&w.owner, &dev(), 1, &Focus { focused: true, surface: Some("inbox".into()) });
    let prefs = w.record.read({ let owner = w.owner.clone(); move |s| s.find::<Member>(owner.as_str()) }).await.unwrap().unwrap().notification_prefs.unwrap_or_default();
    let c = candidate(NotificationCategory::InboxAsksNonBlocking);
    assert_eq!(evaluate_notification_for(&prefs, &c, Some(&dev()), false, NotificationChannel::InApp), Err(Suppressed::CategoryOff), "off in the app");
    assert_eq!(evaluate_notification_for(&prefs, &c, Some(&dev()), false, NotificationChannel::Push), Ok(()), "on as a push");
    let notification = w.notifications.notification("inbox_ask_nonblocking", "Publish the build?".into(), String::new(), None, None, Some("ask:x".into()), None);
    let out = Outgoing { member: w.owner.clone(), category: Some(NotificationCategory::InboxAsksNonBlocking), project: None, words_of: Vec::new(), notification, priority: PushPriority::Normal, ttl_secs: 3600 };
    let delivery = w.notifications.deliver(out, true).await;
    assert!(!delivery.channels.contains(&"mobile"), "not shown: {delivery:?}");
    assert_eq!(delivery.suppressed, Some(Suppressed::CategoryOff));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(w.relay.posts().is_empty(), "no push over the open app: {:?}", w.relay.posts());
    let frames = notified(&w.notifications.lines.stand_in_frames(phone));
    assert_eq!(frames.len(), 1, "{frames:?}");
    let badge = &frames[0];
    assert_eq!((badge.kind.as_str(), badge.channel, badge.badge), (DISMISS_KIND, Some(NotificationChannel::InApp), Some(2)), "the two open asks");
    assert_eq!((badge.collapse_id.as_deref(), badge.sound.as_deref(), badge.title.as_str()), (None, None, ""), "dismisses nothing, says nothing");
}

/// A hub that does not offer the two ways apart tells a member as it did
/// before them: by the one list, whatever was chosen for one way (a member
/// moved off Redpill keeps those choices), and naming no way, so his app says
/// what it said then.
#[tokio::test]
async fn a_hub_that_does_not_offer_them_weighs_one_list_and_names_no_way() {
    let w = World::weighing("channels-not-offered", false).await;
    w.register().await;
    let phone = w.notifications.lines.stand_in(&w.owner, Some(DEV));
    let _watching = w.notifications.start();
    w.member(
        "member.set_notification_prefs",
        json!({ "in_app": { "enabled": false }, "push": { "enabled": false }, "device_overrides": { DEV: { "push": { "categories": { "inbox_asks_blocking": false } } } } }),
    )
    .await;
    w.raise(true, "Publish the build?").await;
    assert_eq!(opened(&w.posts(1).await[0].1, &w.hub_id()).kind, "inbox_ask_blocking", "pushed, both ways off or not");
    assert_eq!(kinds_by_channel(&w.frames(phone, 1).await), vec![("inbox_ask_blocking".to_owned(), None)]);
    // In use: a notice, off in the app where the ways are apart, reaches the
    // line as before, and no push goes over it.
    w.notifications.focus(&w.owner, &dev(), 1, &Focus { focused: true, surface: None });
    w.agent_notice(json!({ "text": "A report is ready." })).await;
    assert_eq!(kinds_by_channel(&w.frames(phone, 2).await)[1], ("inbox_notice".to_owned(), None));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(w.relay.posts().len(), 1, "{:?}", w.relay.posts());
}

/// The open app says a release itself: with updates on for both ways, a
/// screen in use is sent no second word of it, and one not in use is pushed.
#[tokio::test]
async fn a_release_is_never_a_notification_in_the_app() {
    let c = candidate(NotificationCategory::Updates);
    let on = BTreeMap::from([(NotificationCategory::Updates, true)]);
    let shared = MemberNotificationPrefs { categories: on.clone(), ..Default::default() };
    let way = ChannelNotificationPrefs { enabled: None, categories: on };
    let apart = MemberNotificationPrefs { in_app: Some(way.clone()), push: Some(way), ..Default::default() };
    for prefs in [&shared, &apart] {
        assert_eq!(evaluate_notification_for(prefs, &c, Some(&dev()), false, NotificationChannel::InApp), Err(Suppressed::CategoryOff));
        assert_eq!(evaluate_notification_for(prefs, &c, Some(&dev()), false, NotificationChannel::Push), Ok(()));
    }
    // Its push has the push's own switch.
    let off = MemberNotificationPrefs { push: Some(ChannelNotificationPrefs { enabled: Some(false), ..Default::default() }), ..shared };
    assert_eq!(evaluate_notification(&off, &c, Some(&dev()), false), Err(Suppressed::ChannelOff));
}

impl World {
    /// The assistant's `words` sent and gone out on the chat, a second
    /// after the last, as ones it may edit or take back: their ids.
    async fn assistant_sends(&self, assistant: &ThreadId, words: &[&str]) -> Vec<String> {
        self.assistant_sends_with(assistant, words, &[]).await
    }

    /// [`World::assistant_sends`], with `cards` after the words: each by
    /// its id and its title, which its preview is.
    async fn assistant_sends_with(&self, assistant: &ThreadId, words: &[&str], cards: &[(&str, &str)]) -> Vec<String> {
        self.clock.advance(1_000);
        let messages: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
        let parts: Vec<String> = cards.iter().map(|(id, _)| (*id).to_owned()).collect();
        let previews: Vec<String> = messages.iter().cloned().chain(cards.iter().map(|(_, title)| (*title).to_owned())).collect();
        let send = format!("test-{}", self.n.fetch_add(1, Ordering::SeqCst));
        let command = pill_proto::command::ChannelSend { channel: Some(crate::in_app::NAME.into()), to: Some("member".into()), messages, attachments: parts.clone(), reply_to: None, choices: Vec::new() };
        let sent = self.record.apply(Envelope::new(send.clone(), pill_proto::Actor::Thread { thread: assistant.clone() }, Command::ChannelSend(command))).await.unwrap();
        let pill_proto::Output::ChannelSent { to, .. } = sent.output else { panic!("{:?}", sent.output) };
        let ids = crate::in_app::sent_ids_with(&send, words.len(), &parts);
        let delivered = pill_proto::command::ChannelDelivered { channel: crate::in_app::NAME.into(), thread: Some(assistant.clone()), send: send.clone(), sent: ids.len() as u32, to: Some(to), ids: ids.clone(), previews };
        self.record.hub(format!("delivered-{send}"), Command::HubChannelDelivered(delivered)).await.unwrap();
        ids
    }

    async fn edits(&self, assistant: &ThreadId, id: &str, text: &str) {
        self.as_thread(assistant, "channel.edit", json!({ "message_id": id, "text": text })).await;
    }

    async fn unsends(&self, assistant: &ThreadId, id: &str) {
        self.as_thread(assistant, "channel.unsend", json!({ "message_id": id })).await;
    }

    /// The relay's posts once nothing more can be on its way: for what is
    /// not to be pushed at all, which [`World::settled`] would not wait to
    /// see begin.
    async fn posts_after_a_while(&self) -> Vec<(String, Value)> {
        tokio::time::sleep(Duration::from_millis(150)).await;
        self.relay.posts()
    }
}

/// `post` sets the badge alone: silent, naming nothing to take off, on the
/// one relay id every such push to the device has.
fn badge_alone(w: &World, post: &Value, badge: u32) {
    assert_eq!(post["priority"], "silent");
    assert_eq!(post["collapse_id"], push_crypto::relay_collapse_id(&device_key().1, BADGE_COLLAPSE_ID));
    let set = opened(post, &w.hub_id());
    assert_eq!((set.kind.as_str(), set.collapse_id.as_deref(), set.badge), (DISMISS_KIND, None, Some(badge)), "the badge, and nothing taken off");
}

/// `post` takes the chat's notification off, leaving `badge`: silent, on
/// the relay id its messages are pushed under.
fn chat_taken_off(w: &World, assistant: &ThreadId, post: &Value, badge: u32) {
    let collapse = crate::in_app::notification_collapse_id(assistant);
    assert_eq!(post["priority"], "silent", "nothing is shown in its place");
    assert_eq!(post["collapse_id"], push_crypto::relay_collapse_id(&device_key().1, &collapse));
    let gone = opened(post, &w.hub_id());
    assert_eq!((gone.kind.as_str(), gone.collapse_id.as_deref(), gone.badge), (DISMISS_KIND, Some(collapse.as_str()), Some(badge)));
    assert_eq!((gone.title.as_str(), gone.body.as_str()), ("", ""));
}

/// The collapse id and badge of each dismissal in `frames`.
fn taken_off(frames: &[pill_proto::client::FeedFrame]) -> Vec<(String, u32)> {
    dismissed(frames).into_iter().map(|d| (d.collapse_id, d.badge)).collect()
}

/// M1: an edit or an unsend that moves the unread count sets the pushed
/// device's badge again, silently and alone (the chat's notification, of a
/// later message, stays); one that does not move it pushes nothing; and
/// the one that leaves none unread takes the notification off.
#[tokio::test]
async fn an_edit_or_an_unsend_that_moves_the_unread_count_sets_the_badge_again() {
    let w = World::new("in-app-edit-badge").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    let ids = w.assistant_sends(&assistant, &["One", "Two"]).await;
    assert_eq!(opened(&w.posts(1).await[0].1, &w.hub_id()).badge, Some(2));
    let last = w.assistant_sends(&assistant, &["Three"]).await;
    assert_eq!(opened(&w.posts(2).await[1].1, &w.hub_id()).badge, Some(3));

    // Words to other words: counted before and after.
    w.edits(&assistant, &ids[0], "One, again").await;
    assert_eq!(w.posts_after_a_while().await.len(), 2, "the count never moved");

    // Words to nothing, and back.
    w.edits(&assistant, &ids[0], "\u{feff}").await;
    badge_alone(&w, &w.posts(3).await[2].1, 2);
    w.edits(&assistant, &ids[0], "Words after all").await;
    badge_alone(&w, &w.posts(4).await[3].1, 3);
    // Taken back.
    w.unsends(&assistant, &ids[0]).await;
    badge_alone(&w, &w.posts(5).await[4].1, 2);
    w.unsends(&assistant, &ids[1]).await;
    badge_alone(&w, &w.posts(6).await[5].1, 1);
    // The last one: as when the chat is read.
    w.unsends(&assistant, &last[0]).await;
    chat_taken_off(&w, &assistant, &w.posts(7).await[6].1, 0);
    assert_eq!(w.chat().await["unread_count"], 0);
    assert_eq!(w.posts_after_a_while().await.len(), 7);
}

/// M1: a badge set again leaves the chat's push remembered: reading the
/// chat still takes its notification off.
#[tokio::test]
async fn reading_the_chat_after_an_unsend_still_takes_the_notification_away() {
    let w = World::new("in-app-unsend-read").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    let one = w.assistant_sends(&assistant, &["One"]).await;
    w.posts(1).await;
    let two = w.assistant_sends(&assistant, &["Two"]).await;
    w.posts(2).await;
    w.unsends(&assistant, &one[0]).await;
    badge_alone(&w, &w.posts(3).await[2].1, 1);
    let newest = w.chat().await["newest_in_at"].as_i64().unwrap();
    w.member("member.mark_in_app_read", json!({ "read_at": newest })).await;
    let posts = w.posts(4).await;
    assert_eq!(posts.len(), 4);
    chat_taken_off(&w, &assistant, &posts[3].1, 0);
    // One already read, taken back: nothing was unread of it.
    w.unsends(&assistant, &two[0]).await;
    assert_eq!(w.posts_after_a_while().await.len(), 4);
}

/// The message on the lock screen taken back (or edited to nothing) with
/// others unread: its words leave the screen at once, silently, and the
/// badge says what is left. Taking back an older one leaves it there.
#[tokio::test]
async fn a_message_taken_back_leaves_the_lock_screen_that_says_it() {
    for edited in [false, true] {
        let w = World::new(&format!("in-app-unsend-shown-{edited}")).await;
        w.register().await;
        let assistant = w.in_app().await;
        let desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
        let _watching = w.notifications.start();
        let older = w.assistant_sends(&assistant, &["Older"]).await;
        w.posts(1).await;
        let shown = w.assistant_sends(&assistant, &["The code is 4512", "Keep it safe"]).await;
        w.posts(2).await;
        w.unsends(&assistant, &older[0]).await;
        badge_alone(&w, &w.posts(3).await[2].1, 2);
        if edited {
            w.edits(&assistant, &shown[0], "\u{feff}").await;
        } else {
            w.unsends(&assistant, &shown[0]).await;
        }
        chat_taken_off(&w, &assistant, &w.posts(4).await[3].1, 1);
        let collapse = crate::in_app::notification_collapse_id(&assistant);
        assert_eq!(taken_off(&w.frames(desk, 4).await), vec![(String::new(), 2), (collapse, 1)], "live as well");
        // The next one takes its place there: only its own words go.
        let next = w.assistant_sends(&assistant, &["One more"]).await;
        assert_eq!(opened(&w.posts(5).await[4].1, &w.hub_id()).badge, Some(2));
        w.unsends(&assistant, &shown[1]).await;
        badge_alone(&w, &w.posts(6).await[5].1, 1);
        w.unsends(&assistant, &next[0]).await;
        chat_taken_off(&w, &assistant, &w.posts(7).await[6].1, 0);
    }
}

/// Each device by what its own notification says: the phone, held back
/// from the newest message, still shows the one before it.
#[tokio::test]
async fn a_message_taken_back_leaves_only_the_devices_that_say_it() {
    let w = World::new("in-app-unsend-by-device").await;
    w.register().await;
    let assistant = w.in_app().await;
    let desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
    let _watching = w.notifications.start();
    let first = w.assistant_sends(&assistant, &["First"]).await;
    w.posts(1).await;
    w.member("member.set_notification_prefs", json!({ "device_overrides": { DEV: { "push": { "enabled": false } } } })).await;
    w.assistant_sends(&assistant, &["Second"]).await;
    assert_eq!(notified(&w.frames(desk, 2).await).len(), 2);
    w.unsends(&assistant, &first[0]).await;
    let posts = w.posts(2).await;
    assert_eq!(posts.len(), 2);
    chat_taken_off(&w, &assistant, &posts[1].1, 1);
    assert_eq!(taken_off(&w.frames(desk, 3).await), vec![(String::new(), 1)], "the desktop says the second");
}

/// A burst of badges leaves the last: one on its way (or waiting to go
/// again) as a later one goes is never sent after it, and the relay is
/// given one collapse id for all of them, apart from the chat's own.
#[tokio::test]
async fn a_badge_set_alone_takes_the_place_of_the_one_before() {
    let ok = RelayAnswer { status: 200, ..Default::default() };
    let (w, gate) = World::held("in-app-badge-burst", &[ok, ok, busy(429, Some(60))]).await;
    let assistant = w.in_app().await;
    let ids = w.assistant_sends(&assistant, &["One", "Two"]).await;
    w.posts(1).await;
    w.assistant_sends(&assistant, &["Three"]).await;
    let posts = w.posts(2).await;
    assert_ne!(posts[1].1["collapse_id"], push_crypto::relay_collapse_id(&device_key().1, BADGE_COLLAPSE_ID));
    w.unsends(&assistant, &ids[0]).await;
    w.paused(1).await;
    w.unsends(&assistant, &ids[1]).await;
    w.posts(4).await;
    gate.add_permits(1);
    eventually(|| gate.available_permits() == 0).await;
    let posts = w.posts_after_a_while().await;
    assert_eq!(posts.len(), 4, "the first never goes again");
    badge_alone(&w, &posts[2].1, 2);
    badge_alone(&w, &posts[3].1, 1);
}

/// A message with words only since its edit is held as a new one would be:
/// no badge is pushed for it where the member's choices, or the chat's own
/// switch, keep one back. A live screen's badge is right all the same.
#[tokio::test]
async fn a_badge_that_rose_is_held_to_the_members_choices() {
    let quiet = |through: bool| json!({ "quiet_hours": { "start_minute": 0, "end_minute": 0, "allow_in_app_assistant": through } });
    let cases = [
        ("free", json!({ "enabled": true }), true),
        ("master", json!({ "enabled": false }), false),
        ("category", json!({ "categories": { "in_app_assistant": false } }), false),
        ("push-category", json!({ "push": { "categories": { "in_app_assistant": false } } }), false),
        ("way", json!({ "push": { "enabled": false } }), false),
        ("device", json!({ "device_overrides": { DEV: { "enabled": false } } }), false),
        ("quiet", quiet(false), false),
        ("quiet-through", quiet(true), true),
        ("elsewhere", json!({ "suppress_when_focused_elsewhere": true }), false),
        ("chat-open", json!({ "enabled": true }), false),
        ("chat-switch", json!({ "enabled": true }), false),
    ];
    for (name, prefs, goes) in cases {
        let w = World::new(&format!("in-app-rise-{name}")).await;
        w.register().await;
        let assistant = w.in_app().await;
        let desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
        let _watching = w.notifications.start();
        w.member("member.set_notification_prefs", prefs).await;
        match name {
            "elsewhere" => w.notifications.focus(&w.owner, &other_dev(), 1, &Focus { focused: true, surface: None }),
            "chat-open" => w.notifications.focus(&w.owner, &dev(), 1, &Focus { focused: true, surface: Some(IN_APP_SURFACE.into()) }),
            "chat-switch" => {
                w.member("channel.update", json!({ "channel": crate::in_app::NAME, "settings": { "notifications": false } })).await;
            }
            _ => {}
        }
        let ids = w.assistant_sends(&assistant, &["\u{feff}"]).await;
        w.edits(&assistant, &ids[0], "Now words").await;
        assert_eq!(taken_off(&w.frames(desk, 1).await), vec![(String::new(), 1)], "{name}: live");
        let posts = w.posts_after_a_while().await;
        assert_eq!(posts.len(), usize::from(goes), "{name}");
        if goes {
            badge_alone(&w, &posts[0].1, 1);
        }
    }
}

/// One that waits is held to the choices as they are when it goes again;
/// one that fell only takes away, and goes whatever he chose since.
#[tokio::test]
async fn a_waiting_badge_is_held_only_where_it_rose() {
    let off = json!({ "categories": { "in_app_assistant": false } });
    let (w, gate) = World::held("in-app-rise-waits", &[busy(429, Some(60))]).await;
    let assistant = w.in_app().await;
    let ids = w.assistant_sends(&assistant, &["\u{feff}"]).await;
    w.edits(&assistant, &ids[0], "Now words").await;
    w.paused(1).await;
    w.member("member.set_notification_prefs", off.clone()).await;
    gate.add_permits(1);
    assert_eq!(w.settled().await.len(), 1, "held");

    let ok = RelayAnswer { status: 200, ..Default::default() };
    let (w, gate) = World::held("in-app-fall-waits", &[ok, ok, busy(429, Some(60))]).await;
    let assistant = w.in_app().await;
    let ids = w.assistant_sends(&assistant, &["One"]).await;
    w.posts(1).await;
    w.assistant_sends(&assistant, &["Two"]).await;
    w.posts(2).await;
    w.unsends(&assistant, &ids[0]).await;
    w.paused(1).await;
    w.member("member.set_notification_prefs", off).await;
    gate.add_permits(1);
    w.posts(4).await;
    let posts = w.settled().await;
    assert_eq!(posts.len(), 4);
    badge_alone(&w, &posts[3].1, 1);
}

/// An Android device, whose app sets no badge of a push alone, is sent only
/// what takes a notification off it.
#[tokio::test]
async fn an_android_device_is_pushed_no_badge_alone() {
    let w = World::new("in-app-android").await;
    w.registering(dev(), fcm_registration(&"f".repeat(40))).await.unwrap().unwrap();
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    let blank = w.assistant_sends(&assistant, &["\u{feff}"]).await;
    w.edits(&assistant, &blank[0], "Now words").await;
    assert!(w.posts_after_a_while().await.is_empty(), "a count that rose");
    let shown = w.assistant_sends(&assistant, &["Shown"]).await;
    assert_eq!(w.posts(1).await[0].1["provider"], "fcm");
    let last = w.assistant_sends(&assistant, &["Last"]).await;
    w.posts(2).await;
    w.unsends(&assistant, &shown[0]).await;
    assert_eq!(w.posts_after_a_while().await.len(), 2, "one that fell, with nothing to take off");
    w.unsends(&assistant, &last[0]).await;
    let posts = w.posts(3).await;
    assert_eq!(posts.len(), 3);
    chat_taken_off(&w, &assistant, &posts[2].1, 1);
}

/// A card is drawn whatever its title: one with none still notifies and
/// counts, edited to nothing it counts the same, and taken back it does
/// not.
#[tokio::test]
async fn a_card_notifies_and_counts_until_it_is_taken_back() {
    let w = World::new("in-app-card").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    let untitled = w.assistant_sends_with(&assistant, &[], &[("crd_01J00000000000000000000001", "")]).await;
    assert!(crate::in_app::card_of(&untitled[0]).is_some());
    let shown = opened(&w.posts(1).await[0].1, &w.hub_id());
    assert_eq!((shown.kind.as_str(), shown.body.as_str(), shown.badge), ("in_app_assistant", "New message", Some(1)));
    let titled = w.assistant_sends_with(&assistant, &["\u{feff}"], &[("crd_01J00000000000000000000002", "Flight options")]).await;
    let shown = opened(&w.posts(2).await[1].1, &w.hub_id());
    assert_eq!((shown.body.as_str(), shown.badge), ("Flight options", Some(2)), "the blank words beside it say nothing");

    for text in ["\u{feff}", "Flights, again"] {
        w.edits(&assistant, &untitled[0], text).await;
    }
    assert_eq!(w.posts_after_a_while().await.len(), 2, "still drawn, still counted");
    assert_eq!(w.chat().await["unread_count"], 2);
    w.unsends(&assistant, &untitled[0]).await;
    badge_alone(&w, &w.posts(3).await[2].1, 1);
    w.unsends(&assistant, &titled[1]).await;
    chat_taken_off(&w, &assistant, &w.posts(4).await[3].1, 0);
    assert_eq!(w.chat().await["unread_count"], 0);
}

/// M1: nothing is pushed where no badge counts the chat, nor for a count
/// that fell where no push ever counted it.
#[tokio::test]
async fn an_unsend_pushes_nothing_where_no_badge_counted_it() {
    let w = World::new("in-app-unsend-no-badge").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "device_overrides": { DEV: { "badge_source": "inbox_only" } } })).await;
    let ids = w.assistant_sends(&assistant, &["One"]).await;
    w.posts(1).await;
    w.assistant_sends(&assistant, &["Two"]).await;
    assert_eq!(opened(&w.posts(2).await[1].1, &w.hub_id()).badge, Some(0), "asks alone");
    w.unsends(&assistant, &ids[0]).await;
    assert_eq!(w.posts_after_a_while().await.len(), 2, "its badge counts no message");

    let w = World::new("in-app-unsend-held").await;
    w.register().await;
    let assistant = w.in_app().await;
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "categories": { "in_app_assistant": false } })).await;
    let ids = w.assistant_sends(&assistant, &["One", "Two"]).await;
    w.unsends(&assistant, &ids[0]).await;
    assert!(w.posts_after_a_while().await.is_empty(), "never pushed: no badge to set again");
}

/// M1: live, the badge alone, each line's as its own device counts it.
#[tokio::test]
async fn a_live_unsend_sets_each_devices_own_badge_and_takes_nothing_off() {
    let w = World::new("in-app-live-unsend").await;
    let assistant = w.in_app().await;
    let phone = w.notifications.lines.stand_in(&w.owner, Some(DEV));
    let desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
    let _watching = w.notifications.start();
    w.member("member.set_notification_prefs", json!({ "device_overrides": { DEV: { "badge_source": "inbox_only" } } })).await;
    let ids = w.assistant_sends(&assistant, &["One"]).await;
    w.assistant_sends(&assistant, &["Two"]).await;
    w.unsends(&assistant, &ids[0]).await;
    assert_eq!(taken_off(&w.frames(desk, 3).await), vec![(String::new(), 1)]);
    assert_eq!(taken_off(&w.frames(phone, 3).await), vec![(String::new(), 0)]);
}

/// M2: a delivery the chat draws nothing for is pushed nowhere, live or
/// not; given words since, it is counted, so the badge says so.
#[tokio::test]
async fn a_blank_delivery_is_told_of_nowhere() {
    let w = World::new("in-app-blank").await;
    w.register().await;
    let assistant = w.in_app().await;
    let desk = w.notifications.lines.stand_in(&w.owner, Some(OTHER_DEV));
    let _watching = w.notifications.start();
    let ids = w.assistant_sends(&assistant, &["\u{feff}"]).await;
    assert!(w.posts_after_a_while().await.is_empty(), "{:?}", w.relay.posts());
    assert!(w.notifications.lines.stand_in_frames(desk).is_empty());
    assert_eq!(w.chat().await["unread_count"], 0);

    w.edits(&assistant, &ids[0], "Now words").await;
    let posts = w.posts(1).await;
    assert_eq!(posts.len(), 1);
    badge_alone(&w, &posts[0].1, 1);
    // Beside words, the words alone are said.
    w.assistant_sends(&assistant, &["\u{feff}", "Your table is booked"]).await;
    let posts = w.posts(2).await;
    let shown = opened(&posts[1].1, &w.hub_id());
    assert_eq!((shown.body.as_str(), shown.badge), ("Your table is booked", Some(2)));
}
