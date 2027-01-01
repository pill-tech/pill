//! Secrets pasted in Settings: an account's key, a channel's secrets, a Git
//! token and a sandbox provider's key. Each is taken out of its command by
//! the hub, kept in its key store under a name the hub picks, and only that
//! name reaches the record. A command that is refused lets go of the secret
//! it brought (one it was put over is kept as it was), and a thread never
//! sends a secret's value.
//!
//! The client's feed hands the hub a command already read
//! (`WayIn::apply`); a tool or the socket sends its arguments
//! (`WayIn::send`). Both are covered.
//!
//! Run with `cargo test -p pill-hub --test asks pasted_secrets::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Actor, Applied, Command, Envelope, MemberId, Rejected, ThreadId};
use pill_record::RecordStore as _;
use serde_json::{json, Value};

const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";

struct Hubbed {
    hub: Hub,
    owner: MemberId,
    data: std::path::PathBuf,
    _scratch: Scratch,
}

async fn start_hub(name: &str) -> Hubbed {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    Hubbed { hub, owner, data, _scratch: scratch }
}

impl Hubbed {
    fn member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    /// As the client's feed sends it: the command read already.
    async fn feed(&self, id: &str, name: &str, args: Value) -> Result<Applied, Rejected> {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        self.hub.way.apply(Envelope::new(id.to_owned(), self.member(), command)).await
    }

    /// As a tool or the socket sends it: its arguments.
    async fn send(&self, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.hub.way.send(self.member(), None, name, args, vec![]).await
    }

    fn names(&self) -> Vec<String> {
        self.hub.keys.secret_names().into_iter().map(|(name, _)| name).collect()
    }

    fn version(&self, name: &str) -> Option<u64> {
        self.hub.keys.secret_names().into_iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// Everything the record holds, rows and events, as text.
    async fn record_text(&self) -> String {
        let events = self.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
        let channels = self.hub.record.read(|store| store.all::<pill_proto::Channel>()).await.unwrap();
        let git = self.hub.record.read(|store| store.all::<pill_proto::GitAccount>()).await.unwrap();
        let ws = self.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap();
        // And the record's own files, byte for byte: never in the log of
        // commands either.
        let mut files = String::new();
        for entry in std::fs::read_dir(&self.data).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("record") && entry.path().is_file() {
                files.push_str(&String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()));
            }
        }
        format!("{}{}{}{}{files}", serde_json::to_string(&events).unwrap(), serde_json::to_string(&channels).unwrap(), serde_json::to_string(&git).unwrap(), serde_json::to_string(&ws).unwrap())
    }

    async fn channel(&self, name: &str) -> pill_proto::Channel {
        let name = name.to_owned();
        self.hub.record.read(move |store| store.find::<pill_proto::Channel>(&name)).await.unwrap().expect("the channel")
    }

    async fn git_accounts(&self) -> Vec<pill_proto::GitAccount> {
        self.hub.record.read(|store| store.all::<pill_proto::GitAccount>()).await.unwrap()
    }
}

fn secret_ref<'a>(row: &'a pill_proto::Channel, auth: &str) -> &'a str {
    row.secrets.iter().find(|s| s.name == auth).map(|s| s.secret_ref.as_str()).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channels_pasted_secrets_are_kept_by_the_hub_and_only_their_names_written() {
    let h = start_hub("pasted-channel").await;
    let (token, webhook) = ("chan-token-0123456789", "chan-webhook-9876543210");
    h.feed("cmd-chan-1", "channel.add", json!({ "name": "Old Line", "kind": "legacy", "secrets": [{ "name": "token", "value": token }, { "name": "webhook", "value": webhook }] }))
        .await
        .expect("added");
    let row = h.channel("Old Line").await;
    assert_eq!((secret_ref(&row, "token"), secret_ref(&row, "webhook")), ("channel:old-line:token", "channel:old-line:webhook"), "{row:?}");
    let names = h.names();
    assert!(names.contains(&"channel:old-line:token".to_owned()) && names.contains(&"channel:old-line:webhook".to_owned()), "{names:?}");
    let text = h.record_text().await;
    assert!(!text.contains(token) && !text.contains(webhook), "never written");

    // Pasted again on edit: the same kept secret, a newer version. A name
    // left as it was keeps its secret.
    let before = h.version("channel:old-line:token").unwrap();
    h.send("channel.update", json!({ "channel": "Old Line", "secrets": [{ "name": "token", "value": "chan-token-new-000" }, { "name": "webhook", "secret_ref": "channel:old-line:webhook" }] }))
        .await
        .expect("updated");
    assert!(h.version("channel:old-line:token").unwrap() > before);
    let row = h.channel("Old Line").await;
    assert_eq!((secret_ref(&row, "token"), secret_ref(&row, "webhook")), ("channel:old-line:token", "channel:old-line:webhook"));
    assert!(!h.record_text().await.contains("chan-token-new-000"));

    // Refused by the record (a secret named twice): what was kept before
    // stays as it was, and nothing new is left behind.
    let before = h.version("channel:old-line:token").unwrap();
    let names_before = h.names();
    let refused = h.feed("cmd-chan-3", "channel.update", json!({ "channel": "Old Line", "secrets": [{ "name": "token", "value": "chan-token-refused" }, { "name": "token", "secret_ref": "x" }] })).await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(h.version("channel:old-line:token").unwrap() > before, "put back as a newer version of the old value");
    assert_eq!(h.names(), names_before, "nothing left behind");
    let refused = h.feed("cmd-chan-4", "channel.add", json!({ "name": "Second", "kind": "legacy", "place": "plc_01ARZ3NDEKTSV4RRFFQ69G5FAV", "secrets": [{ "name": "token", "value": "second-token" }] })).await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(!h.names().iter().any(|n| n.starts_with("channel:second")), "{:?}", h.names());

    // A secret's value where its name goes is refused, without saying it.
    let pasted_as_name = "sk live 0123456789\n";
    let refused = h.send("channel.update", json!({ "channel": "Old Line", "secrets": [{ "name": "token", "secret_ref": pasted_as_name }] })).await.expect_err("not a name");
    assert!(!format!("{refused:?}").contains("0123456789"), "{refused:?}");

    // A thread never sends a secret's value.
    let thread = Actor::Thread { thread: ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap() };
    let refused = h.hub.way.send(thread, None, "channel.add", json!({ "name": "Third", "kind": "legacy", "secrets": [{ "name": "token", "value": "thread-token" }] }), vec![]).await;
    assert!(matches!(refused, Err(Rejected::MembersOnly { .. })), "{refused:?}");
    assert!(!h.names().iter().any(|n| n.starts_with("channel:third")));
    h.hub.stop().await;
}

/// An optional sign-in left blank, as Sendblue's webhook secret may be: the
/// channel is added without it, never refused for an empty name, and left
/// blank on edit the one it keeps stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channel_sign_in_left_blank_is_not_given() {
    let h = start_hub("blank-sign-in").await;
    h.feed("cmd-blank-1", "channel.add", json!({ "name": "Texts", "kind": "legacy", "secrets": [{ "name": "token", "value": "blank-token-0123456789" }, { "name": "webhook", "value": "  " }] }))
        .await
        .expect("added without the blank one");
    let row = h.channel("Texts").await;
    assert_eq!(row.secrets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["token"], "{row:?}");
    assert!(!h.names().iter().any(|n| n == "channel:texts:webhook"), "{:?}", h.names());

    // Given later on its page: kept, beside the one it had.
    h.send("channel.update", json!({ "channel": "Texts", "secrets": [{ "name": "token", "value": "" }, { "name": "webhook", "value": "blank-webhook-9876543210" }] }))
        .await
        .expect("updated");
    let row = h.channel("Texts").await;
    assert_eq!((secret_ref(&row, "token"), secret_ref(&row, "webhook")), ("channel:texts:token", "channel:texts:webhook"), "{row:?}");
    assert!(!h.record_text().await.contains("blank-webhook-9876543210"));
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pasted_git_token_is_kept_under_a_git_name_for_its_account_alone() {
    let h = start_hub("pasted-git").await;
    let token = "ghp_pasted0123456789";
    h.feed("cmd-git-1", "git_account.add", json!({ "forge": "github", "login": "Ana", "sign_in": { "kind": "app", "how": "token" }, "token": token }))
        .await
        .expect("added");
    let rows = h.git_accounts().await;
    let pill_proto::GitSignIn::App { secret_ref, .. } = &rows[0].sign_in else { panic!("{rows:?}") };
    assert_eq!(secret_ref, "git:github.com:ana");
    assert!(h.names().contains(&"git:github.com:ana".to_owned()));
    assert!(!h.record_text().await.contains(token), "never written");

    // The same login again: refused, and the secret kept for it let go.
    let names = h.names();
    let refused = h.feed("cmd-git-2", "git_account.add", json!({ "forge": "github", "login": "ana", "sign_in": { "kind": "app" }, "token": "ghp_second" })).await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(h.names(), names, "nothing left behind");

    // A new token on update replaces the account's own Git secret.
    let id = rows[0].id.to_string();
    let before = h.version("git:github.com:ana").unwrap();
    h.send("git_account.update", json!({ "git_account": id, "token": "ghp_rotated" })).await.expect("updated");
    assert!(h.version("git:github.com:ana").unwrap() > before);
    let rows = h.git_accounts().await;
    assert!(matches!(&rows[0].sign_in, pill_proto::GitSignIn::App { secret_ref, .. } if secret_ref == "git:github.com:ana"), "{rows:?}");
    assert!(!h.record_text().await.contains("ghp_rotated"));

    // A thread never sends one, however the change says it signs in.
    let names = h.names();
    for args in [json!({ "git_account": id, "token": "ghp_threads" }), json!({ "git_account": id, "sign_in": { "kind": "app", "how": "token" }, "token": "ghp_threads" })] {
        let thread = Actor::Thread { thread: ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap() };
        let refused = h.hub.way.send(thread, None, "git_account.update", args, vec![]).await;
        assert!(matches!(refused, Err(Rejected::MembersOnly { .. })), "{refused:?}");
    }
    assert_eq!(h.names(), names);

    // A token is for a sign-in through pill.dev, never a CLI's.
    let refused = h.feed("cmd-git-4", "git_account.add", json!({ "forge": "gitlab", "login": "bo", "sign_in": { "kind": "cli", "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, "token": "glpat-x" })).await;
    assert!(refused.is_err());
    assert!(!h.names().iter().any(|n| n.contains("gitlab")));
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pasted_sandbox_key_is_let_go_when_the_provider_is_refused() {
    let h = start_hub("pasted-sandbox").await;
    // A key that is not a key's form is refused before it is kept.
    let refused = h.feed("cmd-sb-1", "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "key": "bt live 01234567" })).await;
    let refused = refused.expect_err("not a key's form");
    assert!(format!("{refused:?}").contains("no spaces"), "{refused:?}");
    let refused = h.feed("cmd-sb-2", "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "key": "short" })).await.expect_err("too short");
    assert!(format!("{refused:?}").contains("16 to 512"), "{refused:?}");
    assert!(!h.names().iter().any(|n| n.starts_with("sandbox:")), "{:?}", h.names());
    // A thread never sends one.
    let key = "boat-key-pasted-0123";
    let thread = Actor::Thread { thread: ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap() };
    let refused = h.hub.way.send(thread, None, "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "key": key }), vec![]).await;
    assert!(matches!(refused, Err(Rejected::MembersOnly { .. })), "{refused:?}");
    h.hub.stop().await;
}

/// boat.dev set up with a pasted key, before its plugin is installed: the
/// key's form is checked and it is added. A new key is kept under a fresh
/// name, so the key in use is never written over before the change is
/// taken; the provider then names the new one (a real change, with its
/// event) and the old one goes. Refused, the old key stays as it was.
/// Removed, the key goes with it; a key the member kept never does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_providers_key_rotates_to_a_fresh_name_and_goes_with_it() {
    let h = start_hub("pasted-sandbox-rotate").await;
    let key = "boat-key-pasted-0123";
    h.feed("cmd-sbr-1", "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "key": key, "use_for_heavy_jobs": true })).await.expect("added on its key's form");
    let workspace = || async { h.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap() };
    let boat = workspace().await.sandbox_providers[0].clone();
    assert_eq!((boat.credential.as_deref(), boat.use_for_heavy_jobs), (Some("sandbox:boat.dev"), true));
    assert!(h.names().contains(&"sandbox:boat.dev".to_owned()), "{:?}", h.names());
    assert!(!h.record_text().await.contains(key), "never written");

    // A new key: kept under a fresh name, the provider moved to it as a
    // real change, and the old key dropped once the record took it.
    let rotated = h.feed("cmd-sbr-2", "sandbox_provider.update", json!({ "provider": boat.id, "key": "boat-key-rotated-4567" })).await.expect("rotated");
    assert_eq!(rotated.output, pill_proto::Output::Done, "a rotated key is a change: {:?}", rotated.output);
    let updated: Vec<&pill_proto::Event> = rotated.events.iter().filter(|e| e.kind == pill_proto::EventKind::SandboxProviderUpdated).collect();
    assert_eq!(updated.len(), 1, "{:?}", rotated.events);
    assert_eq!(updated[0].detail["changed"], json!(["credential"]));
    let ws = workspace().await;
    assert_eq!(ws.sandbox_providers.len(), 1);
    assert_eq!(ws.sandbox_providers[0].id, boat.id, "updated in place, not removed and added");
    let second = ws.sandbox_providers[0].credential.clone().unwrap();
    assert_eq!(second, "sandbox:boat.dev-2");
    assert!(h.names().contains(&second), "{:?}", h.names());
    assert!(!h.names().contains(&"sandbox:boat.dev".to_owned()), "the old key is dropped on commit: {:?}", h.names());
    assert!(!h.record_text().await.contains("boat-key-rotated-4567"));

    // A key not of a key's form: refused before anything is kept.
    let names_before = h.names();
    let refused = h.feed("cmd-sbr-3", "sandbox_provider.update", json!({ "provider": boat.id, "key": "bad key" })).await.expect_err("not a key");
    assert!(format!("{refused:?}").contains("no spaces"), "{refused:?}");
    assert_eq!(h.names(), names_before, "a refused key changes nothing");
    // A key the record refuses (with a name it refuses): the fresh secret
    // is let go, and the key in use stays as it was.
    let version = h.version(&second).unwrap();
    let refused = h.feed("cmd-sbr-3b", "sandbox_provider.update", json!({ "provider": boat.id, "name": "   ", "key": "boat-key-refused-7777" })).await;
    assert!(refused.is_err(), "{refused:?}");
    let ws = workspace().await;
    assert_eq!(ws.sandbox_providers[0].credential.as_deref(), Some(second.as_str()));
    assert_eq!(h.version(&second), Some(version), "the key in use is never written over");
    assert_eq!(h.names(), names_before, "nothing left behind");

    // Moved to a key the member named: the hub's own goes.
    h.hub.keys.put_secret("my-boat-key", "boat-key-member-89ab", 1).unwrap();
    h.feed("cmd-sbr-4", "sandbox_provider.update", json!({ "provider": boat.id, "credential": "my-boat-key" })).await.expect("renamed");
    assert!(!h.names().contains(&second), "the old key is dropped: {:?}", h.names());
    // A key of the hub's again, then removed: its key goes, the member's stays.
    h.feed("cmd-sbr-5", "sandbox_provider.update", json!({ "provider": boat.id, "key": "boat-key-fresh-cdef01" })).await.expect("a key of the hub's again");
    let kept = workspace().await.sandbox_providers.iter().find(|p| p.id == boat.id).unwrap().credential.clone().unwrap();
    assert!(kept.starts_with("sandbox:"), "{kept}");
    h.feed("cmd-sbr-6", "sandbox_provider.remove", json!({ "provider": boat.id })).await.expect("removed");
    assert!(!h.names().contains(&kept), "removed, its key goes: {:?}", h.names());
    assert!(h.names().contains(&"my-boat-key".to_owned()), "a key the member named is never dropped");
    h.hub.stop().await;
}

/// A secret the member kept is never dropped by the hub's cleanup, nor
/// written over by a pasted key, even under a name like the ones the hub
/// picks (`sandbox:mine`, `channel:mine:token`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_kept_secret_with_a_hub_like_name_or_an_accounts_is_never_dropped() {
    let h = start_hub("pasted-member-owned").await;
    h.hub.keys.put_secret("sandbox:mine", "member-sandbox-key-0123", 1).unwrap();
    h.hub.keys.put_secret("channel:mine:token", "member-channel-token-0123", 1).unwrap();
    // A provider on the member's `sandbox:mine`, then moved off it and removed.
    h.feed("cmd-mo-1", "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "sandbox:mine" })).await.expect("added");
    let id = h.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers[0].id.clone();
    h.feed("cmd-mo-2", "sandbox_provider.update", json!({ "provider": id, "key": "boat-key-hub-kept-4567" })).await.expect("rotated");
    assert!(h.names().contains(&"sandbox:mine".to_owned()), "the member's own key stays: {:?}", h.names());
    h.feed("cmd-mo-3", "sandbox_provider.update", json!({ "provider": id, "credential": "sandbox:mine" })).await.expect("back on the member's");
    h.feed("cmd-mo-4", "sandbox_provider.remove", json!({ "provider": id })).await.expect("removed");
    assert!(h.names().contains(&"sandbox:mine".to_owned()), "never dropped: {:?}", h.names());
    assert!(!h.names().iter().any(|n| n.starts_with("sandbox:boat.dev")), "the hub's own went: {:?}", h.names());
    // A channel on the member's `channel:mine:token`, removed.
    h.feed("cmd-mo-5", "channel.add", json!({ "name": "Mine", "kind": "legacy", "secrets": [{ "name": "token", "secret_ref": "channel:mine:token" }] })).await.expect("added");
    // A pasted token for it on update goes under a fresh name: the member's is never written over.
    h.feed("cmd-mo-6", "channel.update", json!({ "channel": "Mine", "secrets": [{ "name": "token", "value": "hub-kept-token-0123" }] })).await.expect("updated");
    assert!(h.names().contains(&"channel:mine:token".to_owned()), "{:?}", h.names());
    assert_eq!(h.hub.keys.secret_names().iter().find(|(n, _)| n == "channel:mine:token").map(|(_, v)| *v), Some(1), "never written over");
    h.feed("cmd-mo-7", "channel.remove", json!({ "channel": "Mine" })).await.expect("removed");
    assert!(h.names().contains(&"channel:mine:token".to_owned()), "never dropped: {:?}", h.names());
    h.hub.stop().await;
}

/// A channel's or a Git account's secrets go when it is removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_channels_and_git_accounts_secrets_go_with_them() {
    let h = start_hub("pasted-removed").await;
    h.feed("cmd-rm-1", "channel.add", json!({ "name": "Old Line", "kind": "legacy", "secrets": [{ "name": "token", "value": "chan-token-0123456789" }] })).await.expect("added");
    assert!(h.names().contains(&"channel:old-line:token".to_owned()));
    h.feed("cmd-rm-2", "channel.remove", json!({ "channel": "Old Line" })).await.expect("removed");
    assert!(!h.names().iter().any(|n| n.starts_with("channel:old-line")), "{:?}", h.names());

    h.feed("cmd-rm-3", "git_account.add", json!({ "forge": "github", "login": "Ana", "sign_in": { "kind": "app", "how": "token" }, "token": "ghp_pasted0123456789" })).await.expect("added");
    let id = h.git_accounts().await[0].id.to_string();
    assert!(h.names().contains(&"git:github.com:ana".to_owned()));
    h.feed("cmd-rm-4", "git_account.remove", json!({ "git_account": id })).await.expect("removed");
    assert!(!h.names().iter().any(|n| n.starts_with("git:")), "{:?}", h.names());
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_accounts_pasted_key_from_the_feed_is_never_written_and_a_refused_one_is_let_go() {
    let h = start_hub("pasted-account").await;
    // Nothing listens at this address: the key is tried, not taken, and
    // nothing is kept or written.
    let key = "sk-feed-0123456789";
    let refused = h.feed("cmd-acc-1", "account.add", json!({ "name": "Lab", "kind": "key", "provider": "openai", "format": "openai", "address": "http://127.0.0.1:9/v1", "models": { "gpt-x": "" }, "key": key })).await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(!h.names().iter().any(|n| n == "account:Lab"), "{:?}", h.names());
    assert!(!h.record_text().await.contains(key));
    h.hub.stop().await;
}
