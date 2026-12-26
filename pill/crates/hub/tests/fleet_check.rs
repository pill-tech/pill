//! `fleet.check` over a real hub's read dispatch, as the member's app and
//! a thread's `fleet_check` tool call it: who may ask, its arguments, and
//! the answer's shape.
//!
//! Its own test binary: the hub takes where it looks for releases from its
//! environment (`PILL_RELEASE_URL`), set here once, before the one hub
//! starts, with nothing else in this process to see it.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::{connect_thread, Client, Scratch};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::WIRE_VERSION;
use pill_proto::{IdGen, ThreadId};
use pill_release::{Manifest, ProtocolRange};
use serde_json::{json, Value};

const FROM: &str = "0.1.0";
const TO: &str = "0.2.0";

/// A signed stable release of `version`, as the channel's newest on `mirror`.
fn publish(mirror: &Path, version: &str, seq: u64) {
    let now = common::now_ms() as u64 / 1000;
    let manifest = Manifest {
        schema: 1,
        channel: "stable".into(),
        version: version.into(),
        manifest_seq: seq,
        published_at: now,
        expires_at: now + 30 * 86_400,
        root_version: 1,
        commit: "0".repeat(40),
        protocol_range: ProtocolRange { min: 1, max: WIRE_VERSION },
        min_node_version: FROM.into(),
        min_native_version: None,
        interrupts_threads: None,
        node_version: String::new(),
        schema_version: 0,
        notes: format!("{version} for the test"),
        artifacts: vec![],
    };
    let text = manifest.render();
    let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
    std::fs::create_dir_all(mirror.join("channels")).unwrap();
    std::fs::write(mirror.join("channels/stable.json"), &text).unwrap();
    std::fs::write(mirror.join("channels/stable.json.sig"), &sig).unwrap();
}

fn check(client: &mut Client) -> Result<Value, Value> {
    client.try_get("read", json!({ "name": "fleet.check", "args": {} }))
}

/// The member asks, and a thread of theirs does as its `fleet_check` tool
/// would: one look, then the same answer within the debounce, nothing
/// fetched. A thread that does not exist, and arguments that are not
/// `fleet.check`'s, are refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fleet_check_is_read_by_the_member_and_their_threads_and_refused_to_a_thread_that_does_not_exist() {
    let scratch = Scratch::new("fleet-check");
    let mirror = scratch.dir.join("mirror");
    publish(&mirror, TO, 7);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    pill_release::keys::test::seed_trust(&data).unwrap();
    // `Config::at` defaults `release_check_ms` to `Some(0)`, so the hub never
    // looks by itself: every look here is one asked for.
    std::env::set_var("PILL_RELEASE_URL", format!("file://{}", mirror.display()));
    std::env::set_var("PILL_RELEASE_GITHUB", "off");

    let clock = Arc::new(ManualClock::at(common::now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.app_version = FROM.into();
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    // Nothing looked for yet: nothing offered.
    let before = member.get("read", json!({ "name": "fleet.status", "args": {} }));
    assert!(before["available"].is_null() && before["checked_at"].is_null(), "{before}");

    // The member asks: the hub looks now and answers what it found.
    let asked = check(&mut member).expect("the member asks");
    assert_eq!(asked["looked"], true, "{asked}");
    assert_eq!(asked["running"], FROM);
    assert_eq!(asked["channel"], "stable");
    assert_eq!(asked["available"]["version"], TO, "{asked}");
    assert_eq!(asked["available"]["manifest_seq"], 7);
    assert!(asked["checked_at"].is_u64() && asked["check_code"].is_null(), "{asked}");
    // `fleet.status` says the same: one look, one time.
    let after = member.get("read", json!({ "name": "fleet.status", "args": {} }));
    assert_eq!((&after["available"]["version"], &after["checked_at"]), (&json!(TO), &asked["checked_at"]), "{after}");
    // Arguments that are no object of `fleet.check`'s: refused.
    member.try_get("read", json!({ "name": "fleet.check", "args": "now" })).expect_err("no arguments of `fleet.check`'s");

    // A thread of the member's asks, as its tool does: the look just made
    // is its answer, nothing fetched again.
    let project = member.created("project.create", json!({ "name": "Engineering" }));
    let thread = member.created("thread.create", json!({ "title": "Release check", "short_desc": "Looking for a release.", "project": project }));
    let mut client = connect_thread(&hub, &ThreadId::parse(&thread).unwrap(), common::now_ms());
    let theirs = check(&mut client).expect("a thread of the member's asks");
    assert_eq!(theirs["looked"], false, "within the debounce: {theirs}");
    assert_eq!((&theirs["available"]["version"], &theirs["checked_at"]), (&json!(TO), &asked["checked_at"]), "{theirs}");
    for key in ["running", "channel", "available", "checked_at", "check_code", "looked"] {
        assert!(theirs.get(key).is_some(), "`{key}` is answered: {theirs}");
    }

    // A thread that does not exist: refused, and no look made for it.
    let ghost: ThreadId = IdGen::new().id(9);
    let token = hub.tokens.for_thread(&ghost, common::now_ms()).expect("a token");
    let mut ghost = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    let refused = check(&mut ghost).expect_err("a thread that does not exist");
    assert_ne!(refused["ok"], true, "{refused}");
}
