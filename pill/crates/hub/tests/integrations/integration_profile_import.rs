//! A profile set up from another built-in's connected profile
//! (`integration.profile_import`), and a removed profile's wipe held ahead of
//! the one made again in its place, end to end against the hub itself with
//! paired machines on their lines.
//!
//! - An app password is copied by the machine that keeps both profiles: the
//!   order names variables alone, and no value reaches the hub.
//! - An OAuth client's secret the hub keeps is handed to the new profile's
//!   machine, whichever it is; it is in no answer and no error.
//! - Anything the manifest does not name, another account's profile, one on
//!   another machine and a machine from before are refused, nothing sent.
//!
//! Run with `cargo test -p pill-hub --test integrations integration_profile_import::`.

use std::sync::Arc;
use std::time::Duration;

use crate::common::*;
use pill_hub::remote_mcp::{token_key, RemoteMcpTokenStore, RemoteMcpTokens};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_PROFILE_SECRET_COPY_FEATURE};
use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::NodeId;
use serde_json::{json, Value};

const CLIENT: &str = "1234567890-abc123.apps.googleusercontent.com";
const SECRET: &str = "GOCSPX-never-said-0123456789";
const NEW: &[&str] = &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_PROFILE_SECRET_COPY_FEATURE];
const OLD: &[&str] = &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
const IN_TIME: Duration = Duration::from_secs(20);

type Asked = tokio::task::JoinHandle<Result<Value, String>>;

struct World {
    scratch: Scratch,
    hub: Hub,
    owner: String,
    member: Client,
}

impl World {
    async fn open(name: &str) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(now_ms()));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        // Calendar & Contacts is connected only where the hub offers it.
        config.features_override = Some(pill_hub::integrations::VDIRSYNCER_SIGN_IN.into());
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock).await.unwrap();
        let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        World { scratch, hub, owner, member }
    }

    async fn machine(&mut self, id: &str, name: &str, features: &[&str]) -> (String, StandIn) {
        let id = NodeId::parse(id).unwrap();
        let key = format!("the-key-of-{name}");
        self.member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(&key) }));
        match StandIn::hello_full(&format!("ws://{}", self.hub.node_address()), id.as_str(), &key, None, false, features).await {
            Greeted::Welcomed(node, _) => (id.to_string(), node),
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        }
    }

    /// A command of the owner's from a line of its own, answered while the
    /// machines are.
    fn ask(&self, name: &'static str, args: Value) -> Asked {
        let mut client = Client::connect(&self.hub.config.socket, json!({ "kind": "member", "member": self.owner, "key": self.hub.keys.local_key() }));
        tokio::task::spawn_blocking(move || client.cmd(name, args).map_err(|why| why.to_string()))
    }

    fn profile(&mut self, integration: &str, slug: &str, provider: Option<&str>, fields: Value, node: Option<&str>) -> String {
        let mut args = json!({ "integration_id": integration, "name": slug, "slug": slug, "fields": fields });
        if let Some(provider) = provider {
            args["provider"] = json!(provider);
        }
        if let Some(node) = node {
            args["node"] = json!(node);
        }
        self.member.created("integration.profile_add", args)
    }

    /// The sign-in the hub keeps for `profile`, its client's secret with it.
    fn signed_in(&self, integration: &str, profile: &str, client: &str) {
        let tokens: RemoteMcpTokens = serde_json::from_value(json!({ "access_token": "ya29.kept", "client_id": client, "client_secret": SECRET, "auth_method": "client_secret_post" })).unwrap();
        RemoteMcpTokenStore::new(self.hub.keys.clone()).save(&token_key(integration, Some(profile)), &tokens, now_ms()).unwrap();
    }
}

async fn order(node: &mut StandIn, what: &str) -> IntegrationOrder {
    let order = node.until(what, |frame| match frame {
        HubFrame::Integration(order) => Some(order.clone()),
        _ => None,
    });
    tokio::time::timeout(IN_TIME, order).await.unwrap_or_else(|_| panic!("{what} never came"))
}

async fn answer(node: &mut StandIn, order: &IntegrationOrder, result: IntegrationResult) {
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
}

async fn no_order(node: &mut StandIn, after: &str) {
    let order = tokio::time::timeout(Duration::from_millis(500), node.until("an order", |frame| matches!(frame, HubFrame::Integration(_)).then_some(()))).await;
    assert!(order.is_err(), "the machine was sent an order after {after}");
}

async fn said(asked: Asked) -> Result<Value, String> {
    tokio::time::timeout(IN_TIME, asked).await.expect("answered in time").unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_password_is_copied_by_the_machine_that_keeps_both_profiles() {
    let mut w = World::open("profile-import-copy").await;
    let (studio, mut on_studio) = w.machine("nod_01JD0000000000000000000071", "studio", NEW).await;
    let (laptop, mut on_laptop) = w.machine("nod_01JD0000000000000000000072", "laptop", OLD).await;
    for id in ["emails", "vdirsyncer"] {
        w.member.done("integration.connect", json!({ "integration_id": id, "default_node": studio }));
    }
    let mail = w.profile("emails", "mail", Some("icloud"), json!({ "email": "me@icloud.com" }), None);
    let calendar = w.profile("vdirsyncer", "home", Some("icloud"), json!({ "email": "me@icloud.com" }), None);

    let asked = w.ask("integration.profile_import", json!({ "integration_id": "vdirsyncer", "profile_id": calendar, "provider": "icloud", "source_profile_id": mail }));
    let copy = order(&mut on_studio, "the copy").await;
    assert_eq!(
        copy.op,
        IntegrationOp::ProfileSecretCopy {
            from_integration: "emails".into(),
            from_profile: "mail".into(),
            to_integration: "vdirsyncer".into(),
            to_profile: "home".into(),
            map: [("VDIRSYNCER_PASSWORD".to_owned(), "HIMALAYA_PASSWORD".to_owned())].into(),
        }
    );
    answer(&mut on_studio, &copy, IntegrationResult::SecretsSaved { saved: vec!["VDIRSYNCER_PASSWORD".into()] }).await;
    assert_eq!(said(asked).await.unwrap()["output"], json!({ "kind": "integration_secrets_saved", "ok": true, "saved_keys": ["password"] }));

    // The machine's own refusal is said.
    let asked = w.ask("integration.profile_import", json!({ "integration_id": "vdirsyncer", "profile_id": "home", "source_profile_id": mail }));
    let copy = order(&mut on_studio, "the copy again").await;
    answer(&mut on_studio, &copy, IntegrationResult::Refused { reason: "that profile's sign-in is not kept on this machine".into() }).await;
    assert!(said(asked).await.unwrap_err().contains("not kept on this machine"));

    // Refused with nothing sent: another account, another way, a machine
    // that does not keep it, no source, a source that is gone.
    let other = w.profile("emails", "other", Some("icloud"), json!({ "email": "you@icloud.com" }), None);
    let fast = w.profile("emails", "fast", Some("fastmail"), json!({ "email": "me@icloud.com" }), None);
    let away = w.profile("emails", "away", Some("icloud"), json!({ "email": "me@icloud.com" }), Some(laptop.as_str()));
    for (source, says) in [(json!(other), "another account"), (json!(fast), "is not set up from"), (json!(away), "kept on laptop"), (json!(null), "source_profile_id"), (json!("ipf_01JD0000000000000000000099"), "is gone")] {
        let refused = said(w.ask("integration.profile_import", json!({ "integration_id": "vdirsyncer", "profile_id": calendar, "source_profile_id": source }))).await.unwrap_err();
        assert!(refused.contains(says), "{source}: {refused}");
    }
    let refused = said(w.ask("integration.profile_import", json!({ "integration_id": "emails", "profile_id": mail, "source_profile_id": calendar }))).await.unwrap_err();
    assert!(refused.contains("is not set up from"), "{refused}");
    no_order(&mut on_studio, "the refusals").await;

    // Both on a machine from before: told to update it, nothing sent.
    let there = w.profile("vdirsyncer", "there", Some("icloud"), json!({ "email": "me@icloud.com" }), Some(laptop.as_str()));
    let refused = said(w.ask("integration.profile_import", json!({ "integration_id": "vdirsyncer", "profile_id": there, "source_profile_id": away }))).await.unwrap_err();
    assert!(refused.contains("update Pill on that machine"), "{refused}");
    no_order(&mut on_laptop, "a copy it does not know").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_oauth_client_the_hub_keeps_is_handed_to_any_machine_and_never_said() {
    let mut w = World::open("profile-import-client").await;
    let (studio, mut on_studio) = w.machine("nod_01JD0000000000000000000073", "studio", NEW).await;
    // From before the copy: the hub's own secret needs nothing new of it.
    let (laptop, mut on_laptop) = w.machine("nod_01JD0000000000000000000074", "laptop", OLD).await;
    for (id, node) in [("google-workspace", &studio), ("emails", &studio), ("vdirsyncer", &laptop)] {
        w.member.done("integration.connect", json!({ "integration_id": id, "default_node": node }));
    }
    let workspace = w.profile("google-workspace", "work", None, json!({ "client_id": CLIENT }), None);
    let gmail = w.profile("emails", "gmail", Some("google_oauth"), json!({ "email": "me@gmail.com", "client_id": CLIENT }), None);
    let google = w.profile("vdirsyncer", "google", Some("google"), json!({ "client_id": CLIENT }), None);
    let args = |source: &str| json!({ "integration_id": "vdirsyncer", "profile_id": google, "provider": "google", "source_profile_id": source });

    // Signed out: there is nothing to hand over.
    let refused = said(w.ask("integration.profile_import", args(&workspace))).await.unwrap_err();
    assert!(refused.contains("signed out"), "{refused}");

    for (integration, source) in [("google-workspace", &workspace), ("emails", &gmail)] {
        w.signed_in(integration, source, CLIENT);
        let asked = w.ask("integration.profile_import", args(source));
        let set = order(&mut on_laptop, "the secret").await;
        let IntegrationOp::ProfileSecretSet { integration_id, profile, secrets, .. } = &set.op else { panic!("{:?}", set.op) };
        assert_eq!((integration_id.as_str(), profile.as_str()), ("vdirsyncer", "google"));
        assert_eq!(secrets.0, [("VDIRSYNCER_GOOGLE_CLIENT_SECRET".to_owned(), SECRET.to_owned())].into(), "the client's secret alone, never a token");
        assert!(!format!("{:?}", set.op).contains(SECRET));
        answer(&mut on_laptop, &set, IntegrationResult::SecretsSaved { saved: vec!["VDIRSYNCER_GOOGLE_CLIENT_SECRET".into()] }).await;
        let done = said(asked).await.unwrap();
        assert_eq!(done["output"], json!({ "kind": "integration_secrets_saved", "ok": true, "saved_keys": ["client_secret"] }));
        assert!(!done.to_string().contains(SECRET), "never in the answer");
    }

    // A machine that says it back in its refusal: scrubbed.
    let asked = w.ask("integration.profile_import", args(&workspace));
    let set = order(&mut on_laptop, "the secret again").await;
    answer(&mut on_laptop, &set, IntegrationResult::Refused { reason: format!("could not write {SECRET}") }).await;
    let refused = said(asked).await.unwrap_err();
    assert!(refused.contains("could not write") && !refused.contains(SECRET), "{refused}");

    // The kept sign-in is another client's than the profile now names.
    w.signed_in("google-workspace", &workspace, "999-other.apps.googleusercontent.com");
    let refused = said(w.ask("integration.profile_import", args(&workspace))).await.unwrap_err();
    assert!(refused.contains("signed out") && !refused.contains(SECRET), "{refused}");
    no_order(&mut on_laptop, "another client's secret").await;
    no_order(&mut on_studio, "what the hub does by itself").await;
    assert_eq!(files_holding(&w.scratch.dir, SECRET), Vec::<std::path::PathBuf>::new(), "sealed wherever it is kept");
}

/// Every file under `dir` that holds `needle`, as bytes.
fn files_holding(dir: &std::path::Path, needle: &str) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => found.extend(files_holding(&path, needle)),
            Ok(kind) if kind.is_file() && std::fs::read(&path).is_ok_and(|bytes| bytes.windows(needle.len()).any(|window| window == needle.as_bytes())) => found.push(path),
            _ => {}
        }
    }
    found
}

/// `#58929` Minor 2: a profile removed and made again under the same slug at
/// once. Its first secret waits for the old one's wipe to be over, though
/// the removal and the add were both answered before; another profile's does
/// not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_made_again_is_never_ahead_of_the_old_ones_wipe() {
    let mut w = World::open("profile-import-wipe").await;
    let (studio, mut on_studio) = w.machine("nod_01JD0000000000000000000075", "studio", NEW).await;
    w.member.done("integration.connect", json!({ "integration_id": "vdirsyncer", "default_node": studio }));
    let mail = json!({ "email": "me@icloud.com" });
    let old = w.profile("vdirsyncer", "home", Some("icloud"), mail.clone(), None);
    w.profile("vdirsyncer", "work", Some("icloud"), mail.clone(), None);
    w.member.done("integration.profile_remove", json!({ "profile": old }));
    let wipe = order(&mut on_studio, "the wipe").await;
    assert_eq!(wipe.op, IntegrationOp::ProfileWipe { integration_id: "vdirsyncer".into(), profile: "home".into() });

    let again = w.profile("vdirsyncer", "home", Some("icloud"), mail, None);
    let set = |profile: &str| json!({ "integration_id": "vdirsyncer", "profile_id": profile, "secrets": { "password": "abcd-efgh-ijkl-mnop" } });
    let waiting = w.ask("integration.profile_secret_set", set(&again));
    no_order(&mut on_studio, "a secret for the profile still being wiped").await;
    // Another profile's goes at once.
    let other = w.ask("integration.profile_secret_set", set("work"));
    let sent = order(&mut on_studio, "the other profile's secret").await;
    assert!(matches!(&sent.op, IntegrationOp::ProfileSecretSet { profile, .. } if profile == "work"), "{:?}", sent.op);
    answer(&mut on_studio, &sent, IntegrationResult::SecretsSaved { saved: vec!["VDIRSYNCER_PASSWORD".into()] }).await;
    said(other).await.unwrap();

    answer(&mut on_studio, &wipe, IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true, left: None }).await;
    let sent = order(&mut on_studio, "the secret, once the wipe is over").await;
    assert!(matches!(&sent.op, IntegrationOp::ProfileSecretSet { profile, .. } if profile == "home"), "{:?}", sent.op);
    answer(&mut on_studio, &sent, IntegrationResult::SecretsSaved { saved: vec!["VDIRSYNCER_PASSWORD".into()] }).await;
    said(waiting).await.unwrap();
}

/// A copy asked for as either of its profiles is made again under a removed
/// one's slug: it waits for that one's wipe, whichever side it is, so it never
/// reads the removed one's password nor loses the new one's to the wipe.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_waits_for_the_wipe_of_either_profile() {
    let mut w = World::open("profile-import-copy-wipe").await;
    let (studio, mut on_studio) = w.machine("nod_01JD0000000000000000000076", "studio", NEW).await;
    for id in ["emails", "vdirsyncer"] {
        w.member.done("integration.connect", json!({ "integration_id": id, "default_node": studio }));
    }
    let fields = json!({ "email": "me@icloud.com" });
    let mut mail = w.profile("emails", "mail", Some("icloud"), fields.clone(), None);
    let mut calendar = w.profile("vdirsyncer", "home", Some("icloud"), fields.clone(), None);
    for (integration, slug) in [("emails", "mail"), ("vdirsyncer", "home")] {
        let old = if integration == "emails" { &mut mail } else { &mut calendar };
        w.member.done("integration.profile_remove", json!({ "profile": old }));
        let wipe = order(&mut on_studio, "the wipe").await;
        assert_eq!(wipe.op, IntegrationOp::ProfileWipe { integration_id: integration.into(), profile: slug.into() });
        *old = w.profile(integration, slug, Some("icloud"), fields.clone(), None);
        let asked = w.ask("integration.profile_import", json!({ "integration_id": "vdirsyncer", "profile_id": calendar, "source_profile_id": mail }));
        no_order(&mut on_studio, "a copy beside the wipe").await;
        answer(&mut on_studio, &wipe, IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true, left: None }).await;
        let copy = order(&mut on_studio, "the copy, once the wipe is over").await;
        assert!(matches!(&copy.op, IntegrationOp::ProfileSecretCopy { from_profile, to_profile, .. } if from_profile == "mail" && to_profile == "home"), "{integration}: {:?}", copy.op);
        answer(&mut on_studio, &copy, IntegrationResult::SecretsSaved { saved: vec!["VDIRSYNCER_PASSWORD".into()] }).await;
        said(asked).await.unwrap();
    }
}
