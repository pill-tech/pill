//! The parts of the app a real hub says it offers its screens
//! (`pill_proto::features`), read from the welcome on a paired device's own
//! line: a Stable build and a Redpill build each say their track's and
//! never an unfinished one; `PILL_HUB_FEATURES` (or `PILL_FEATURES`) turns
//! parts on by name, and a word of it that names none is said in the hub's
//! log, never to a client.

use crate::common;

use std::time::Duration;

use common::{HubProcess, Scratch};
use futures_util::{SinkExt, StreamExt};
use pill_proto::client::{ClientFrame, FeedFrame, Welcome, CLIENT_FEATURES};
use pill_proto::features::{FeatureStage, FEATURE_PREFIX, PRODUCT_FEATURES};
use pill_sync::codec::{decode, encode, Packing};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

/// The welcome a hub started with `env` gives a device whose hello names
/// `features`, and all the hub has logged by then.
async fn welcomed(name: &str, env: &[(&str, &str)], features: &[&str]) -> (Welcome, String) {
    let scratch = Scratch::new(name);
    let mut all = vec![("PILL_HUB_CLIENTS", "127.0.0.1:0")];
    all.extend_from_slice(env);
    let hub = HubProcess::start(&scratch.dir, &all);
    let address = hub.client().get("status", json!({}))["clients_address"].as_str().expect("where clients dial").to_owned();
    let paired = hub.cli(&["device", "A phone"]);
    let token = paired["token"].as_str().expect("the device's token");
    let (mut line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
    let hello: ClientFrame = serde_json::from_value(json!({ "t": "hello", "token": token, "features": features })).unwrap();
    line.send(Message::Binary(encode(&hello, Packing::default()).to_vec())).await.expect("the hello is sent");
    loop {
        let message = tokio::time::timeout(Duration::from_secs(20), line.next()).await.expect("the welcome in time").expect("the line is open").expect("a message");
        if let Message::Binary(bytes) = message {
            match decode(&bytes, 64 << 20).expect("a frame of the feed's") {
                FeedFrame::Welcome(welcome) => return (welcome, hub.log_text()),
                FeedFrame::Bye(bye) => panic!("refused: {bye:?}"),
                _ => {}
            }
        }
    }
}

/// Lived with on Redpill, and on every hub since.
const GRADUATED: [&str; 47] = [
    "inbox_history", "background_compaction", "view_data_contracts", "capsules", "sent_folder_machines", "macos_native_permissions", "telegram_in_app_login", "media_renders",
    "folder_access_policy", "deliverables_full_list", "vault_lease", "git_forges_pr_card", "composer_superpowers", "onboarding_flow",
    "sandbox_capacity_limits", "views_ux_v2", "vault_password", "integration_dev_clis_native_login", "integration_subscriptions", "routines_ux_v2",
    "settings_search_ask_agent", "deliverable_thread_stepper", "ask_dismiss_attachments", "update_controls_v2", "roles_ux_v2",
    "docx_track_changes_ui", "inbox_row_chooser", "composer_ux_v2", "deliverables_library_v2",
    "sent_paste_chips", "agent_vault_writes", "local_signin_adopt",
    "appearance_customization", "token_efficiency_settings_ui", "discussions_answers_only", "vault_sync_ui", "disk_retention_ui",
    "integration_vdirsyncer", "integration_profile_import", "deliverable_archive_browser", "oauth_loopback_capture",
    "cross_project_settings_propose", "synced_snippets", "synced_drafts", "spotlight_exclusions_ui", "linux_appimage_integration",
    "sidebar_view_badges",
];

/// `feat:<id>` for each feature at one of `stages`, in the table's order.
fn at(stages: &[FeatureStage]) -> Vec<String> {
    PRODUCT_FEATURES.iter().filter(|f| stages.contains(&f.stage)).map(|f| format!("{FEATURE_PREFIX}{}", f.id)).collect()
}

fn offered(welcome: &Welcome) -> Vec<String> {
    welcome.features.iter().filter(|f| f.starts_with(FEATURE_PREFIX)).cloned().collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stable_hub_offers_only_what_is_stable_even_to_a_client_that_names_more() {
    // The app names the frames' features; one that named a part of the app
    // too gets nothing by it.
    let mut named = CLIENT_FEATURES.to_vec();
    named.extend(["feat:inbox_history", "feat:terminal"]);
    let (welcome, log) = welcomed("gates-stable", &[("PILL_APP_VERSION", "0.1.1+abc123")], &named).await;
    assert_eq!(welcome.app_version.as_deref(), Some("0.1.1+abc123"));
    assert_eq!(offered(&welcome), at(&[FeatureStage::Stable]));
    // The one way in of Google Cloud and Firebase, on every hub.
    assert!(offered(&welcome).contains(&"feat:integration_code_sign_in".to_owned()), "{:?}", welcome.features);
    assert!(!welcome.features.iter().any(|f| f == "feat:pill_link_cards"), "cards are Redpill's alone");
    assert!(!welcome.features.iter().any(|f| f == "feat:outward_email_cal_drafts"), "no draft's card, and no send held for one");
    assert!(!welcome.features.iter().any(|f| f == "feat:terminal"), "named by the client, and Redpill's alone all the same");
    assert!(!welcome.features.iter().any(|f| f == "feat:vault_sync_dashlane"), "password manager sync brings no Dashlane");
    assert!(CLIENT_FEATURES.iter().all(|wire| welcome.features.iter().any(|f| f == wire)), "what both have is still said: {:?}", welcome.features);
    assert!(!log.contains("PILL_FEATURES"), "{log}");
    for graduated in GRADUATED {
        assert!(offered(&welcome).contains(&format!("{FEATURE_PREFIX}{graduated}")), "{graduated}: {:?}", welcome.features);
    }
}

/// `-<id>` turns a part off on a hub of either track, and nothing else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_told_to_leave_a_stable_part_out_offers_the_rest() {
    let off = GRADUATED.map(|id| format!("-{id}")).join(",");
    let gone = GRADUATED.map(|id| format!("{FEATURE_PREFIX}{id}"));
    let but = |one: &[String]| -> Vec<String> { at(&[FeatureStage::Stable]).into_iter().filter(|said| !one.contains(said)).collect() };
    for (name, version, told, left) in [
        ("gates-off-stable", "0.1.1+abc123", off.as_str(), but(&gone)),
        ("gates-off-redpill", "0.1.1-redpill.49+abc123", off.as_str(), [but(&gone), at(&[FeatureStage::Redpill])].concat()),
        ("gates-off-one", "0.1.1+abc123", "-inbox_history", but(&gone[..1])),
    ] {
        let (welcome, log) = welcomed(name, &[("PILL_APP_VERSION", version), ("PILL_HUB_FEATURES", told)], &[]).await;
        let mut said = offered(&welcome);
        let mut left = left;
        said.sort();
        left.sort();
        assert_eq!(said, left, "{name}");
        assert!(!log.contains("names what is no feature"), "{name}: {log}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_redpill_hub_offers_what_is_soaking_and_never_what_is_unfinished() {
    let redpill = at(&[FeatureStage::Redpill, FeatureStage::Stable]);
    for (name, env) in [
        ("gates-redpill-build", vec![("PILL_APP_VERSION", "0.1.1-redpill.46+abc123")]),
        ("gates-redpill-switch", vec![("PILL_APP_VERSION", "0.1.1+abc123"), ("PILL_HUB_REDPILL", "1")]),
    ] {
        let (welcome, _) = welcomed(name, &env, &[]).await;
        assert_eq!(offered(&welcome), redpill, "{name}");
        assert!(welcome.features.iter().any(|f| f == "feat:pill_link_cards"), "{name}: cards are lived with on Redpill");
        // Lived with on Redpill alone until real accounts have used it.
        assert!(welcome.features.iter().any(|f| f == "feat:outward_email_cal_drafts"), "{name}");
        assert!(welcome.features.iter().any(|f| f == "feat:terminal"), "{name}");
        for unfinished in at(&[FeatureStage::Hidden]) {
            assert!(!welcome.features.contains(&unfinished), "{name} offers {unfinished}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_told_by_name_offers_unfinished_parts_and_logs_a_name_it_does_not_know() {
    let env = [("PILL_APP_VERSION", "0.1.1+abc123"), ("PILL_FEATURES", "none,inbox_history,feat:web_deploy_release,no_such_part")];
    let (welcome, log) = welcomed("gates-told", &env, &[]).await;
    assert_eq!(welcome.features, ["feat:inbox_history", "feat:web_deploy_release"]);
    let warned: Vec<&str> = log.lines().filter(|line| line.contains("PILL_FEATURES")).collect();
    assert_eq!(warned.len(), 1, "said once: {log}");
    assert!(warned[0].contains("no_such_part") && !warned[0].contains("inbox_history"), "{}", warned[0]);
}

/// The Vault password is said on every hub but one told to leave it out by
/// name; its own setting says it there all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_vault_password_is_said_on_every_track_unless_left_out_by_name() {
    let (stable, redpill) = (("PILL_APP_VERSION", "0.1.1+abc123"), ("PILL_APP_VERSION", "0.1.1-redpill.46+abc123"));
    for (name, env, says) in [
        ("gates-vp-stable", vec![stable], true),
        ("gates-vp-stable-out", vec![stable, ("PILL_HUB_FEATURES", "-vault_password")], false),
        ("gates-vp-stable-set", vec![stable, ("PILL_HUB_FEATURES", "-vault_password"), ("PILL_HUB_VAULT_PASSWORD", "1")], true),
        ("gates-vp-stable-named", vec![stable, ("PILL_HUB_FEATURES", "none,vault_password")], true),
        ("gates-vp-redpill", vec![redpill], true),
        ("gates-vp-redpill-out", vec![redpill, ("PILL_HUB_FEATURES", "-vault_password")], false),
    ] {
        let (welcome, _) = welcomed(name, &env, &[]).await;
        assert_eq!(offered(&welcome).iter().filter(|said| *said == "feat:vault_password").count(), usize::from(says), "{name}: {:?}", welcome.features);
    }
}

/// Agents' vault writes are said on every hub but one told to leave them out
/// by name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agent_vault_writes_are_said_on_every_track_unless_left_out_by_name() {
    let (stable, redpill) = (("PILL_APP_VERSION", "0.1.1+abc123"), ("PILL_APP_VERSION", "0.1.1-redpill.46+abc123"));
    for (name, env, says) in [
        ("gates-avw-stable", vec![stable], true),
        ("gates-avw-stable-out", vec![stable, ("PILL_HUB_FEATURES", "-agent_vault_writes")], false),
        ("gates-avw-stable-named", vec![stable, ("PILL_HUB_FEATURES", "none,agent_vault_writes")], true),
        ("gates-avw-redpill", vec![redpill], true),
        ("gates-avw-redpill-out", vec![redpill, ("PILL_HUB_FEATURES", "-agent_vault_writes")], false),
    ] {
        let (welcome, _) = welcomed(name, &env, &[]).await;
        assert_eq!(offered(&welcome).iter().filter(|said| *said == "feat:agent_vault_writes").count(), usize::from(says), "{name}: {:?}", welcome.features);
    }
}

/// The hub's own name for the setting is read too, and first; blank, it is
/// as if it were not set.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hubs_own_name_for_the_setting_is_read_first() {
    let stable = ("PILL_APP_VERSION", "0.1.1+abc123");
    for (name, env, offers) in [
        ("gates-hub-name", vec![stable, ("PILL_HUB_FEATURES", "none,terminal")], "feat:terminal"),
        ("gates-both-names", vec![stable, ("PILL_HUB_FEATURES", "none,terminal"), ("PILL_FEATURES", "none,inbox_history")], "feat:terminal"),
        ("gates-blank-name", vec![stable, ("PILL_HUB_FEATURES", " "), ("PILL_FEATURES", "none,inbox_history")], "feat:inbox_history"),
    ] {
        let (welcome, _) = welcomed(name, &env, &[]).await;
        assert_eq!(welcome.features, [offers], "{name}");
    }
}

/// `pill_proto` reads a Redpill build's version by itself (the release crate
/// stays out of its dependencies): exactly as the release crate does.
#[test]
fn a_redpill_build_is_read_as_the_release_crate_reads_it() {
    let mut redpill = 0;
    for version in [
        "0.1.1-redpill.1", "0.1.1-redpill.45", "0.1.1-redpill.46+abc123", "v0.1.1-redpill.2", " 1.7.0-redpill.10 ", "0.1.1-redpill.18446744073709551615",
        "0.1.1-redpill.18446744073709551616", "0.1.1-redpill.0", "0.1.1-redpill.00", "0.1.1-redpill.01", "0.1.1-redpill", "0.1.1-redpill.", "0.1.1-redpill.x",
        "0.1.1-redpill.1a", "0.1.1-redpill.-1", "0.1.1-redpill.1.2", "0.1.1-rc.redpill.1", "0.1.1-Redpill.1", "0.1.1-REDPILL.1", "0.1.1-redpill1", "0.1.1-rc.1",
        "0.1.1+redpill.1", "0.1.1", "0.1.1+abc123", "1.0.0", "0.1.0-0123456789ab", "0.1-redpill.1", "redpill.1", "vv0.1.1-redpill.1", "", "nonsense",
    ] {
        let released = pill_release::Version::parse(version).ok().is_some_and(|v| v.redpill_build().is_some());
        assert_eq!(pill_proto::features::is_redpill_version(version), released, "{version:?}");
        redpill += usize::from(released);
    }
    assert!(redpill >= 4, "the list holds Redpill builds: {redpill}");
}
