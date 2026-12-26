//! Sign-ins the hub runs itself, end to end, against a stand-in of the
//! provider's token endpoint (the hub's own descriptor of Claude, pointed
//! at it from the hub's data folder):
//!
//! - In the browser, with PKCE: `account.sign_in` gives the address to
//!   open; what Claude's page shows (`code#state`) is pasted back; the hub
//!   checks the state, trades the code with its verifier, and keeps the
//!   tokens in its own store. A paste of another sign-in's state is refused.
//! - With a code (RFC 8628): `account.sign_in` with `shape: device_code`
//!   gives the page and the code to enter; the hub polls until the person
//!   approves, and the sign-in ends done with nothing pasted. Called off
//!   (`account.cancel_sign_in`), the hub stops polling and lets go of the
//!   flow.
//!
//! In every case no token, verifier or device code is in the record.
//!
//! One test: the hub's descriptors are the process's, so this binary
//! points them at one stand-in once.
//!
//! Run with `cargo test -p pill-hub --test oauth_flows`.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Account, AccountState, Actor, Applied, Command, Envelope, MemberId, Rejected, SignIn, SignInState};
use pill_record::RecordStore as _;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const NOW: i64 = 1_900_000_000_000;

/// The stand-in: Claude's token endpoint and a device-code endpoint.
#[derive(Default)]
struct Seen {
    /// Each body the token endpoint was sent.
    bodies: Vec<String>,
    /// Polls for each device code.
    polls: HashMap<String, usize>,
}

async fn stand_in() -> (String, Arc<Mutex<Seen>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Seen::default()));
    let kept = seen.clone();
    tokio::spawn(async move {
        let mut devices = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let mut got = Vec::new();
            let mut buf = [0u8; 8192];
            let (head, body) = loop {
                let n = socket.read(&mut buf).await.unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                if let Some(at) = text.find("\r\n\r\n") {
                    let length = text[..at].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    if got.len() >= at + 4 + length || n == 0 {
                        break (text[..at].to_owned(), text[at + 4..].to_owned());
                    }
                }
                if n == 0 {
                    break (text.clone(), String::new());
                }
            };
            let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
            let (status, answer) = if path.starts_with("/device") {
                devices += 1;
                // One device code for each sign-in started.
                (200, json!({ "device_code": format!("device-secret-{devices}"), "user_code": format!("WXYZ-{devices:04}"), "verification_uri": "https://claude.example/device", "verification_uri_complete": format!("https://claude.example/device?code=WXYZ-{devices:04}"), "interval": 1, "expires_in": 600 }).to_string())
            } else if body.contains("grant-type%3Adevice_code") {
                let code = body.split('&').find_map(|p| p.strip_prefix("device_code=")).unwrap_or_default().to_owned();
                let mut seen = kept.lock().unwrap();
                let polls = seen.polls.entry(code.clone()).or_insert(0);
                *polls += 1;
                // The first is approved on its second poll; the others never are.
                if code == "device-secret-1" && *polls >= 2 {
                    (200, json!({ "access_token": "device-access-token", "refresh_token": "device-refresh-token", "expires_in": 3600 }).to_string())
                } else {
                    (400, json!({ "error": "authorization_pending" }).to_string())
                }
            } else {
                kept.lock().unwrap().bodies.push(body.clone());
                (200, json!({ "access_token": "browser-access-token", "refresh_token": "browser-refresh-token", "expires_in": 28800, "token_type": "Bearer" }).to_string())
            };
            let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
            let _ = socket.write_all(reply.as_bytes()).await;
        }
    });
    (url, seen)
}

struct Hubbed {
    hub: Hub,
    owner: MemberId,
    data: std::path::PathBuf,
    _scratch: Scratch,
}

impl Hubbed {
    async fn feed(&self, id: &str, name: &str, args: Value) -> Result<Applied, Rejected> {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        self.hub.way.apply(Envelope::new(id.to_owned(), Actor::Member { member: self.owner.clone() }, command)).await
    }

    async fn account(&self, name: &str) -> Account {
        let name = name.to_owned();
        self.hub.record.read(move |store| store.find::<Account>(&name)).await.unwrap().expect("the account")
    }

    async fn sign_in(&self, name: &str) -> Option<SignIn> {
        let name = name.to_owned();
        self.hub.record.read(move |store| store.find::<SignIn>(&name)).await.unwrap()
    }

    /// Whether a secret is kept under `name`: its value is the hub's alone.
    fn has(&self, name: &str) -> bool {
        self.hub.keys.secret_names().iter().any(|(n, _)| n == name)
    }

    async fn record_text(&self) -> String {
        let events = self.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
        let accounts = self.hub.record.read(|store| store.all::<Account>()).await.unwrap();
        let sign_ins = self.hub.record.read(|store| store.all::<SignIn>()).await.unwrap();
        let mut files = String::new();
        for entry in std::fs::read_dir(&self.data).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("record") && entry.path().is_file() {
                files.push_str(&String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()));
            }
        }
        format!("{}{}{}{files}", serde_json::to_string(&events).unwrap(), serde_json::to_string(&accounts).unwrap(), serde_json::to_string(&sign_ins).unwrap())
    }

    /// Waits, a little at a time, for a sign-in to reach `state`.
    async fn until(&self, name: &str, state: SignInState, within: Duration) -> SignIn {
        let by = std::time::Instant::now() + within;
        loop {
            if let Some(row) = self.sign_in(name).await.filter(|r| r.state == state) {
                return row;
            }
            assert!(std::time::Instant::now() < by, "{name} never reached {state:?}: {:?}", self.sign_in(name).await);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

fn query(url: &str) -> HashMap<String, String> {
    url.split_once('?')
        .unwrap()
        .1
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.replace("%3A", ":").replace("%2F", "/").replace("%20", " ").replace('+', " ")))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hub_runs_claudes_browser_and_device_code_sign_ins_and_keeps_every_token_out_of_the_record() {
    // The stand-in is on this machine: the hub is told it may renew there,
    // as an operator would name a local stand-in. Set before the hub reads
    // it, in this binary's one test.
    std::env::set_var("PILL_HUB_TOKEN_HOSTS", "127.0.0.1");
    let (url, seen) = stand_in().await;
    let scratch = Scratch::new("oauth-flows");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(data.join("providers")).unwrap();
    // The hub's own descriptor of Claude, its token endpoint the stand-in's,
    // with a device-code sign-in at the stand-in too.
    let mut claude: Value = serde_json::from_str(include_str!("../../../providers/claude.json")).unwrap();
    claude["oauth"]["token_url"] = json!(format!("{url}/v1/oauth/token"));
    claude["oauth"]["extra_token_hosts"] = json!([]);
    claude["oauth"]["device"] = json!({ "authorization_url": format!("{url}/device/code") });
    std::fs::write(data.join("providers").join("claude.json"), claude.to_string()).unwrap();
    let clock = Arc::new(ManualClock::at(NOW));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let h = Hubbed { hub, owner, data, _scratch: scratch };

    // ---------------------------------------------------- in the browser
    h.feed("add-1", "account.add", json!({ "name": "Claude Max", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "claude-x": "" } })).await.expect("added");
    let started = h.feed("start-1", "account.sign_in", json!({ "account": "Claude Max" })).await.expect("started");
    let pill_proto::Output::SignInLink { link, code, .. } = started.output.clone() else { panic!("{:?}", started.output) };
    assert!(link.starts_with("https://claude.ai/oauth/authorize?") && code.is_none(), "{link}");
    let q = query(&link);
    assert_eq!(q["redirect_uri"], "https://console.anthropic.com/oauth/code/callback");
    assert_eq!(q["code_challenge_method"], "S256");
    let state = q["state"].clone();
    assert!(h.has("signin:Claude Max"), "the flow, kept by the hub");

    // Another sign-in's state: refused, and nothing is sent to the provider.
    let refused = h.feed("finish-0", "account.finish_sign_in", json!({ "account": "Claude Max", "pasted": "the-code#someone-elses-state" })).await;
    assert!(refused.as_ref().is_err_and(|r| r.to_string().contains("state")), "{refused:?}");
    assert!(seen.lock().unwrap().bodies.is_empty());

    // An address on this machine, cut off before what it brings back: never
    // sent to the provider as a code nor kept as a token, whatever is given
    // beside it, and the sign-in waits on.
    for (n, cut) in ["localhost:1455/auth/callback", "127.0.0.1:51121/", "[::1]:1455/auth/callback"].into_iter().enumerate() {
        let refused = h.feed(&format!("finish-cut-{n}"), "account.finish_sign_in", json!({ "account": "Claude Max", "pasted": cut })).await;
        assert!(refused.as_ref().is_err_and(|r| r.to_string().contains("paste the whole address")), "{cut}: {refused:?}");
        let refused = h.feed(&format!("finish-cut-{n}-r"), "account.finish_sign_in", json!({ "account": "Claude Max", "pasted": cut, "refresh_token": "a-refresh-token" })).await;
        assert!(refused.as_ref().is_err_and(|r| r.to_string().contains("not a token")), "{cut}: {refused:?}");
    }
    assert!(seen.lock().unwrap().bodies.is_empty() && !h.has("account:Claude Max"));
    assert_eq!(h.sign_in("Claude Max").await.unwrap().state, SignInState::Waiting);

    // What Claude's page shows, pasted back.
    h.feed("finish-1", "account.finish_sign_in", json!({ "account": "Claude Max", "pasted": format!("the-code#{state}") })).await.expect("finished");
    assert_eq!(h.sign_in("Claude Max").await.unwrap().state, SignInState::Done);
    let row = h.account("Claude Max").await;
    assert_eq!((row.state, row.credential.as_str()), (AccountState::Ok, "account:Claude Max"));
    assert!(h.has("account:Claude Max"), "the sign-in, kept by the hub");
    assert!(!h.has("signin:Claude Max"), "the flow is let go");
    let traded: Value = serde_json::from_str(&seen.lock().unwrap().bodies[0]).expect("Claude's trade is JSON");
    assert_eq!((traded["grant_type"].as_str(), traded["code"].as_str(), traded["state"].as_str()), (Some("authorization_code"), Some("the-code"), Some(state.as_str())));
    // The verifier went to the provider alone, and matches the challenge.
    let verifier = traded["code_verifier"].as_str().expect("its PKCE verifier").to_owned();
    assert_eq!(pill_hub::oauth::challenge(&verifier), q["code_challenge"]);

    // ----------------------------------------------------- with a code
    // One Claude account at a time: the first goes before the next is added.
    h.feed("remove-1", "account.remove", json!({ "account": "Claude Max" })).await.expect("removed");
    h.feed("add-2", "account.add", json!({ "name": "Claude Team", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "claude-x": "" } })).await.expect("added");
    let started = h.feed("start-2", "account.sign_in", json!({ "account": "Claude Team", "shape": "device_code" })).await.expect("started");
    let pill_proto::Output::SignInLink { link, code, .. } = started.output.clone() else { panic!("{:?}", started.output) };
    assert_eq!((link.as_str(), code.as_deref()), ("https://claude.example/device?code=WXYZ-0001", Some("WXYZ-0001")));
    // Nothing to paste: the hub polls, and the person approves.
    h.until("Claude Team", SignInState::Done, Duration::from_secs(20)).await;
    let row = h.account("Claude Team").await;
    assert_eq!((row.state, row.credential.as_str()), (AccountState::Ok, "account:Claude Team"));
    assert!(h.has("account:Claude Team") && !h.has("signin:Claude Team"));
    assert!(seen.lock().unwrap().polls["device-secret-1"] >= 2);

    // Started and called off: the polling stops, the flow goes.
    h.feed("remove-2", "account.remove", json!({ "account": "Claude Team" })).await.expect("removed");
    h.feed("add-3", "account.add", json!({ "name": "Claude Spare", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "claude-x": "" } })).await.expect("added");
    h.feed("start-3", "account.sign_in", json!({ "account": "Claude Spare", "shape": "device_code" })).await.expect("started");
    assert!(h.has("signin:Claude Spare"));
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    h.feed("cancel-3", "account.cancel_sign_in", json!({ "account": "Claude Spare" })).await.expect("called off");
    let row = h.sign_in("Claude Spare").await.unwrap();
    assert_eq!((row.state, row.cause.as_deref()), (SignInState::Failed, Some("the sign-in was called off")));
    assert!(!h.has("signin:Claude Spare"));
    assert!(seen.lock().unwrap().polls.get("device-secret-2").copied().unwrap_or(0) >= 1, "it was being polled");
    // A poll already on its way may land; none after it.
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let polled = seen.lock().unwrap().polls.get("device-secret-2").copied().unwrap_or(0);
    tokio::time::sleep(Duration::from_millis(5_000)).await;
    assert_eq!(seen.lock().unwrap().polls.get("device-secret-2").copied().unwrap_or(0), polled, "no more polls once called off");
    assert_eq!(h.account("Claude Spare").await.state, AccountState::SignIn);
    // Called off again: nothing to do.
    assert!(matches!(h.feed("cancel-4", "account.cancel_sign_in", json!({ "account": "Claude Spare" })).await.unwrap().output, pill_proto::Output::Skipped { .. }));

    // Not one token, verifier or device code in the record.
    let text = h.record_text().await;
    for secret in ["browser-access-token", "browser-refresh-token", "device-access-token", "device-refresh-token", "device-secret-1", "device-secret-2", verifier.as_str()] {
        assert!(!text.contains(secret), "{secret} is in the record");
    }
    h.hub.stop().await;
}
