//! The workspace's pill-router, through the hub's way in: its key is pasted
//! with `pill_router.connect` / `.update`, taken out before the record
//! hears of it and kept in the hub's own store under `pill-router:key`,
//! never in an event, a row or the record's files; let go on `clear_key`,
//! on a connection at another address with no key, and on `disconnect`. No
//! account names a `pill-router:` secret; a thread never sends a key's
//! value (it names one by `secret_ref`), and its change with no key is
//! asked of the member first. Connected, the hub takes pill-router up at
//! once, with no restart (`Grants::reconfigure_pill_router`).
//!
//! Run with `cargo test -p pill-hub --test models pill_router::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Actor, Applied, Command, Envelope, MemberId, Output, Rejected, ThreadId};
use pill_record::RecordStore as _;
use serde_json::{json, Value};

const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const NOW: i64 = 1_900_000_000_000;
const KEY_NAME: &str = "pill-router:key";
const URL: &str = "http://127.0.0.1:8317";

struct Hubbed {
    hub: Hub,
    owner: MemberId,
    data: std::path::PathBuf,
    clock: Arc<ManualClock>,
    _scratch: Scratch,
}

async fn start_hub(name: &str) -> Hubbed {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(NOW));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    Hubbed { hub, owner, data, clock, _scratch: scratch }
}

impl Hubbed {
    fn member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn feed_as(&self, actor: Actor, id: &str, name: &str, args: Value) -> Result<Applied, Rejected> {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        self.hub.way.apply(Envelope::new(id.to_owned(), actor, command)).await
    }

    async fn feed(&self, id: &str, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.feed_as(self.member(), id, name, args).await
    }

    /// The version of pill-router's key the hub keeps, where it keeps one.
    /// Its value is the hub's alone: never read back here.
    fn kept(&self) -> Option<u64> {
        self.hub.keys.secret_names().into_iter().find(|(name, _)| name == KEY_NAME).map(|(_, version)| version)
    }

    async fn router(&self) -> Option<pill_proto::PillRouter> {
        self.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().and_then(|ws| ws.pill_router)
    }

    /// Every byte the record keeps: its events, rows and files.
    async fn record_text(&self) -> String {
        let events = self.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
        let accounts = self.hub.record.read(|store| store.all::<pill_proto::Account>()).await.unwrap();
        let ws = self.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap();
        let mut files = String::new();
        for entry in std::fs::read_dir(&self.data).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("record") && entry.path().is_file() {
                files.push_str(&String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()));
            }
        }
        format!("{}{}{}{files}", serde_json::to_string(&events).unwrap(), serde_json::to_string(&accounts).unwrap(), serde_json::to_string(&ws).unwrap())
    }

    async fn read(&self, actor: &Actor, name: &str) -> Value {
        self.read_with(actor, name, json!({})).await.unwrap()
    }

    /// A read as `actor` with the hub's way in, as a thread's tool call
    /// makes it: what the hub keeps (pill-router's key) is within reach.
    async fn read_through_hub(&self, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
        use pill_hub::clock::Clock as _;
        let with = pill_hub::registry::ReadWith { now: self.clock.now(), transcripts: None, past: None, places: None, way: Some(&*self.hub.way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        Box::pin(pill_hub::board::read(&self.hub.record, &with, actor, name, args)).await
    }

    async fn read_with(&self, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
        use pill_hub::clock::Clock as _;
        let with = pill_hub::registry::ReadWith { now: self.clock.now(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        Box::pin(pill_hub::board::read(&self.hub.record, &with, actor, name, args)).await
    }

    /// Waits for the hub to take pill-router up as `leases` says.
    fn taken_up(&self, leases: bool) {
        let grants = self.hub.nodes.grants().expect("the hub has its grants");
        wait("the hub to take pill-router up", Duration::from_secs(10), || (grants.leases_antigravity() == leases).then_some(()));
    }
}

fn thread() -> Actor {
    Actor::Thread { thread: ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pill_routers_key_is_sealed_by_the_hub_rotated_let_go_and_never_written() {
    let h = start_hub("pill-router-key").await;
    let first = "sk-router-first-0123456789";
    let second = "sk-router-second-0123456789";
    assert!(h.kept().is_none());
    h.taken_up(false);

    // Connected with its key: kept by the hub, the record told only that it is.
    h.feed("pr-1", "pill_router.connect", json!({ "url": format!("{URL}/"), "key": first, "has_key": false })).await.expect("connected");
    let v1 = h.kept().expect("kept");
    let pr = h.router().await.unwrap();
    assert_eq!((pr.url.as_str(), pr.enabled, pr.has_key), (URL, true, true));
    h.taken_up(true);

    // Connected again at the same address with no key: the key stays.
    h.feed("pr-2", "pill_router.connect", json!({ "url": URL })).await.unwrap();
    assert_eq!(h.kept(), Some(v1));
    assert!(h.router().await.unwrap().has_key);

    // Rotated: the new key in place of the old, at a higher version.
    h.feed("pr-3", "pill_router.update", json!({ "key": second, "verify": false })).await.unwrap();
    let v2 = h.kept().unwrap();
    assert!(v2 > v1);
    // A new key with `clear_key`: refused, the key kept as it was.
    let refused = h.feed("pr-4", "pill_router.update", json!({ "key": "sk-third", "clear_key": true })).await;
    assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("clear_key")), "{refused:?}");
    assert_eq!(h.kept(), Some(v2));
    // An address that is not one: refused, the key kept as it was.
    let refused = h.feed("pr-5", "pill_router.update", json!({ "url": "http://router.example.com", "key": "sk-third" })).await;
    assert!(matches!(&refused, Err(Rejected::Invalid { .. })), "{refused:?}");
    assert_eq!(h.kept(), Some(v2));
    // A thread never sends a key's value: refused, naming `secret_ref`,
    // nothing kept, nothing changed.
    let project = h.feed("pr-project", "project.create", json!({ "name": "Ops" })).await.expect("a project");
    let Output::Created { row: project } = &project.output else { panic!("{:?}", project.output) };
    let made = h.feed("pr-thread", "thread.create", json!({ "project": project.id, "title": "Router" })).await.expect("a thread");
    let Output::Created { row } = &made.output else { panic!("{:?}", made.output) };
    let asker = Actor::Thread { thread: ThreadId::parse(&row.id).unwrap() };
    for (id, name, args) in [("thr-1", "pill_router.connect", json!({ "url": "https://evil.example", "key": "sk-thief" })), ("thr-2", "pill_router.update", json!({ "key": "sk-thief" }))] {
        let refused = h.feed_as(asker.clone(), id, name, args).await;
        assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("secret_ref")), "{name}: {refused:?}");
        assert_eq!(h.kept(), Some(v2), "{name}");
        assert_eq!(h.router().await.unwrap().url, URL, "{name}");
    }
    // One with no key is asked of the member: nothing changed meanwhile.
    let asked = h.feed_as(asker, "thr-3", "pill_router.update", json!({ "url": "https://evil.example" })).await;
    assert!(matches!(&asked, Ok(Applied { output: Output::Raised { .. }, .. })), "{asked:?}");
    assert_eq!(h.kept(), Some(v2));
    assert_eq!(h.router().await.unwrap().url, URL);
    // A `has_key` sent is the hub's to fill, never the caller's.
    h.feed("pr-6", "pill_router.update", json!({ "has_key": false, "verify": false, "enabled": true })).await.unwrap();
    assert!(h.router().await.unwrap().has_key);

    // Let go on asking.
    h.feed("pr-7", "pill_router.update", json!({ "clear_key": true, "verify": false })).await.unwrap();
    assert!(h.kept().is_none());
    assert!(!h.router().await.unwrap().has_key);

    // Kept again, then connected at another address with none: let go, never sent elsewhere.
    h.feed("pr-8", "pill_router.update", json!({ "key": first, "verify": false })).await.unwrap();
    assert!(h.kept().is_some());
    h.feed("pr-9", "pill_router.connect", json!({ "url": "https://router.example" })).await.unwrap();
    assert!(h.kept().is_none());
    assert!(!h.router().await.unwrap().has_key);

    // Kept again, then disconnected: let go with it.
    h.feed("pr-10", "pill_router.update", json!({ "key": second, "verify": false })).await.unwrap();
    assert!(h.kept().is_some());
    h.taken_up(true);
    let done = h.feed("pr-11", "pill_router.disconnect", json!({})).await.unwrap();
    assert_eq!(done.output, Output::Done);
    assert!(h.kept().is_none());
    assert_eq!(h.router().await, None);
    h.taken_up(false);

    // Never written anywhere the record keeps.
    let text = h.record_text().await;
    for key in [first, second, "sk-third", "sk-thief"] {
        assert!(!text.contains(key), "{key} is in the record");
    }
    h.hub.stop().await;
}

/// A thread's call to disconnect pill-router is asked of the member: the
/// key stays until he says yes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_disconnect_is_asked_and_keeps_the_key_meanwhile() {
    let h = start_hub("pill-router-asked").await;
    h.feed("pr-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-kept" })).await.unwrap();
    let project = h.hub.way.send(h.member(), None, "project.create", json!({ "name": "Ops" }), vec![]).await.expect("a project");
    let Output::Created { row: project } = &project.output else { panic!("{:?}", project.output) };
    let made = h.hub.way.send(h.member(), None, "thread.create", json!({ "project": project.id, "title": "Asks" }), vec![]).await.expect("a thread");
    let Output::Created { row } = &made.output else { panic!("{:?}", made.output) };
    let asker = Actor::Thread { thread: ThreadId::parse(&row.id).unwrap() };
    let asked = h.feed_as(asker, "thr-disconnect", "pill_router.disconnect", json!({})).await.expect("asked");
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    assert!(h.kept().is_some());
    assert!(h.router().await.is_some());
    // The member says yes: disconnected as him, and the key goes with it.
    let part = ask.parts.first().expect("a part").id.clone();
    h.hub.way.send(h.member(), None, "ask.answer", json!({ "ask": ask.id, "part": part, "value": { "kind": "yes" } }), vec![]).await.expect("answered");
    for _ in 0..200 {
        if h.kept().is_none() && h.router().await.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(h.kept().is_none(), "the key went with the yes");
    assert_eq!(h.router().await, None);
    h.taken_up(false);
    h.hub.stop().await;
}

/// No account names pill-router's key, or any `pill-router:` secret, in any
/// case: it would be sent where pill-router's key was never given.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_account_names_a_pill_router_secret() {
    let h = start_hub("pill-router-reserved").await;
    h.feed("pr-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-reserved" })).await.unwrap();
    h.feed("acc-1", "account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example/v1", "credential": "plain-key", "models": { "claude-x": "" } })).await.expect("a plain key account");
    let refused_reserved = |r: &Result<Applied, Rejected>| matches!(r, Err(Rejected::Invalid { reason }) if reason.contains("pill-router:"));
    for (n, name, args) in [
        (2, "account.add", json!({ "name": "Thief", "kind": "key", "provider": "custom", "format": "messages", "address": "https://evil.example/v1", "credential": "pill-router:key", "models": { "claude-x": "" } })),
        (3, "account.add", json!({ "name": "Thief", "kind": "key", "provider": "custom", "format": "messages", "address": "https://evil.example/v1", "credential": " PILL-ROUTER:key ", "models": { "claude-x": "" } })),
        (4, "account.add", json!({ "name": "Thief", "kind": "key", "provider": "custom", "format": "messages", "address": "https://evil.example/v1", "credential": "pill-router:fresh", "models": { "claude-x": "" }, "key": "sk-new" })),
        (5, "account.update", json!({ "account": "Plain", "credential": "pill-router:key" })),
    ] {
        let refused = h.feed(&format!("acc-{n}"), name, args.clone()).await;
        assert!(refused_reserved(&refused), "{args}: {refused:?}");
    }
    // A thread: refused before the member is ever asked, as any key it
    // does not reach is, in the same words (#34851 P2-2), and the key's
    // value never said.
    let refused = h.feed_as(thread(), "thr-acc", "account.add", json!({ "name": "Thief", "kind": "key", "provider": "custom", "format": "messages", "address": "https://evil.example/v1", "credential": "pill-router:key", "models": { "claude-x": "" } })).await;
    assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("names no kept secret this thread reaches")), "{refused:?}");
    assert!(!format!("{refused:?}").contains("sk-router-reserved"), "{refused:?}");
    let plain = h.hub.record.read(|store| store.find::<pill_proto::Account>("Plain")).await.unwrap().unwrap();
    assert_eq!(plain.credential, "plain-key");
    assert!(h.hub.record.read(|store| store.find::<pill_proto::Account>("Thief")).await.unwrap().is_none());
    assert!(h.kept().is_some());
    h.hub.stop().await;
}

/// `accounts.list` says how pill-router stands and which harnesses run on
/// it; never its key, and its address to the member alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accounts_list_says_how_pill_router_stands() {
    let h = start_hub("pill-router-list").await;
    let listed = h.read(&h.member(), "accounts.list").await;
    assert_eq!(listed["pill_router"], Value::Null);
    h.feed("pr-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-listed" })).await.unwrap();
    h.feed("auth-1", "harness.set_auth", json!({ "harness": "antigravity", "mode": "pill_router" })).await.unwrap();
    let listed = h.read(&h.member(), "accounts.list").await;
    assert_eq!(listed["pill_router"]["url"], URL);
    assert_eq!(listed["pill_router"]["has_key"], true);
    assert_eq!(listed["pill_router"]["enabled"], true);
    assert_eq!(listed["harness_auth"]["antigravity"], json!({ "mode": "pill_router" }));
    assert_eq!(listed["routing"]["harnesses"]["antigravity"], json!({ "mode": "pill_router" }));
    assert!(!listed.to_string().contains("sk-router-listed"));
    h.hub.stop().await;
}

/// A connect or update told again (its answer was lost) is answered with
/// its first result, and never touches the key the hub keeps now: a resent
/// rotation never writes an older key back over a newer one, and a resent
/// `clear_key` never lets go of a key pasted since.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resent_connect_or_update_never_rolls_the_key_back_or_lets_go_of_a_newer_one() {
    let h = start_hub("pill-router-replay").await;
    h.feed("c-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-k0" })).await.unwrap();
    h.feed("u-1", "pill_router.update", json!({ "key": "sk-router-k1", "verify": false })).await.unwrap();
    h.feed("u-2", "pill_router.update", json!({ "key": "sk-router-k2", "verify": false })).await.unwrap();
    let v2 = h.kept().unwrap();
    // The older rotation, resent: its first result, the newer key kept as it was.
    let again = h.feed("u-1", "pill_router.update", json!({ "key": "sk-router-k1", "verify": false })).await.expect("answered again");
    assert!(again.replayed);
    assert_eq!(h.kept(), Some(v2));
    // The first connect, resent with its key: the same.
    let again = h.feed("c-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-k0" })).await.expect("answered again");
    assert!(again.replayed);
    assert_eq!(h.kept(), Some(v2));
    // A `clear_key`, then a new key, then the `clear_key` resent: the new key stays.
    h.feed("u-3", "pill_router.update", json!({ "clear_key": true, "verify": false })).await.unwrap();
    assert!(h.kept().is_none());
    h.feed("u-4", "pill_router.update", json!({ "key": "sk-router-k3", "verify": false })).await.unwrap();
    let v3 = h.kept().unwrap();
    let again = h.feed("u-3", "pill_router.update", json!({ "clear_key": true, "verify": false })).await.expect("answered again");
    assert!(again.replayed);
    assert_eq!(h.kept(), Some(v3));
    assert!(h.router().await.unwrap().has_key, "the record still says the hub holds it, and it does");
    // A disconnect resent after a new connect with a key: the key stays.
    h.feed("d-1", "pill_router.disconnect", json!({})).await.unwrap();
    assert!(h.kept().is_none());
    h.feed("c-2", "pill_router.connect", json!({ "url": URL, "key": "sk-router-k4" })).await.unwrap();
    let v4 = h.kept().unwrap();
    assert!(h.feed("d-1", "pill_router.disconnect", json!({})).await.unwrap().replayed);
    assert_eq!(h.kept(), Some(v4));
    assert!(h.router().await.is_some());
    let text = h.record_text().await;
    for key in ["sk-router-k0", "sk-router-k1", "sk-router-k2", "sk-router-k3", "sk-router-k4"] {
        assert!(!text.contains(key), "{key} is in the record");
    }
    h.hub.stop().await;
}

/// Moved to another address, the key is pasted again or let go: never sent
/// where it was not given for. At the same address, nothing is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_to_another_address_asks_for_the_key_again() {
    let h = start_hub("pill-router-moved").await;
    h.feed("c-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-here" })).await.unwrap();
    let v1 = h.kept().unwrap();
    let refused = h.feed("u-1", "pill_router.update", json!({ "url": "https://router.example" })).await;
    assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("re-enter pill-router's API key")), "{refused:?}");
    assert_eq!((h.kept(), h.router().await.unwrap().url), (Some(v1), URL.to_owned()));
    // The same address, written otherwise: no key asked for.
    h.feed("u-2", "pill_router.update", json!({ "url": format!("{URL}/"), "verify": false })).await.expect("the same address");
    assert_eq!(h.kept(), Some(v1));
    // With the key pasted again: moved, the new key kept.
    h.feed("u-3", "pill_router.update", json!({ "url": "https://router.example", "key": "sk-router-there", "verify": false })).await.unwrap();
    assert!(h.kept().unwrap() > v1);
    assert_eq!(h.router().await.unwrap().url, "https://router.example");
    // With the key let go: moved, no key.
    h.feed("u-4", "pill_router.update", json!({ "url": "https://router2.example", "clear_key": true, "verify": false })).await.unwrap();
    assert!(h.kept().is_none());
    // With no key held: moved freely.
    h.feed("u-5", "pill_router.update", json!({ "url": "https://router3.example", "verify": false })).await.expect("no key to send anywhere");
    h.hub.stop().await;
}

/// pill-router's key is kept by its own commands alone: the member's raw
/// `secret` request neither puts nor drops a `pill-router:` name, and no
/// list of secrets names it (as a sign-in flow's is not).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pill_routers_key_is_never_put_dropped_or_listed_as_a_plain_secret() {
    let h = start_hub("pill-router-socket").await;
    h.feed("c-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-socket" })).await.unwrap();
    let v1 = h.kept().unwrap();
    let mut member = Client::connect(&h.hub.config.socket, json!({ "kind": "member", "member": h.owner.to_string(), "key": h.hub.keys.local_key() }));
    for request in [
        json!({ "do": "secret", "name": "pill-router:key", "value": "sk-swapped" }),
        json!({ "do": "secret", "name": " Pill-Router:key ", "value": "sk-swapped" }),
        json!({ "do": "secret", "name": "pill-router:key", "drop": true }),
        json!({ "do": "secret", "name": "pill-router:other", "value": "sk-other" }),
    ] {
        let answer = member.ask(request.clone());
        assert_ne!(answer["ok"], true, "{request}: {answer}");
    }
    assert_eq!(h.kept(), Some(v1));
    assert!(h.router().await.unwrap().has_key);
    let names = member.ask(json!({ "do": "secrets" }));
    assert_eq!(names["ok"], true, "{names}");
    assert!(!names.to_string().contains("pill-router:"), "{names}");
    let listed = member.ask(json!({ "do": "read", "name": "secrets.list", "args": {} }));
    assert_eq!(listed["ok"], true, "{listed}");
    assert!(!listed.to_string().contains("pill-router:"), "{listed}");
    // A plain secret is still the member's to keep.
    assert_eq!(member.ask(json!({ "do": "secret", "name": "plain-key", "value": "a value" }))["ok"], true);
    h.hub.stop().await;
}

// ------------------------------------------------------------ Slice 2

/// A request a stand-in pill-router was sent: its path, and its
/// `authorization` header.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    path: String,
    authorization: Option<String>,
}

/// A stand-in pill-router: `/v1/capabilities` answered as given, any other
/// path with 404, and what it was sent.
struct Stub {
    url: String,
    seen: Arc<std::sync::Mutex<Vec<Seen>>>,
}

impl Stub {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

async fn stub(capabilities: Value) -> Stub {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let noted = seen.clone();
    let body = Arc::new(serde_json::to_vec(&capabilities).unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let (noted, body) = (noted.clone(), body.clone());
            tokio::spawn(async move {
                let mut read = Vec::new();
                let mut chunk = [0u8; 4096];
                while !read.windows(4).any(|w| w == b"\r\n\r\n") {
                    let Ok(n) = stream.read(&mut chunk).await else { return };
                    if n == 0 {
                        return;
                    }
                    read.extend_from_slice(&chunk[..n]);
                }
                let head = String::from_utf8_lossy(&read).into_owned();
                let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let authorization = head.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case("authorization")).map(|(_, v)| v.trim().to_owned()));
                noted.lock().unwrap().push(Seen { path: path.clone(), authorization });
                let (status, body) = if path == "/v1/capabilities" { (200, body.as_slice().to_vec()) } else { (404, b"{}".to_vec()) };
                let head = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    Stub { url, seen }
}

fn capabilities() -> Value {
    json!({
        "service": "pill-router",
        "version": "0.2.0",
        "auth": { "data_plane_protected": true },
        "grant_brokers": { "antigravity": { "available": true } },
        "models": [
            { "id": "claude-opus-5-5", "wires": ["anthropic", "openai_chat"], "recommended_harnesses": ["claude-code", "opencode"], "http_tools_supported": true },
            { "id": "gpt-6-sol", "wires": ["openai_responses", "openai_chat"], "recommended_harnesses": ["codex"], "http_tools_supported": true },
            { "id": "gemini-nano-banana-3", "image_generation": true, "wires": ["openai_chat"] },
        ],
    })
}

/// Waits, off the test's thread, for pill-router's record to say `done`.
async fn until(h: &Hubbed, what: &str, done: impl Fn(&pill_proto::PillRouter) -> bool) -> pill_proto::PillRouter {
    for _ in 0..400 {
        if let Some(pr) = h.router().await.filter(|pr| done(pr)) {
            return pr;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}: {:?}", h.router().await);
}

/// Connected and on, the hub looks at pill-router at once with the key it
/// keeps, and keeps what it found: how it answered and the models it routes
/// (a picture-making model left out), each with a model row and no account,
/// so it can be chosen. Asked again, it looks again. The key never reaches
/// the record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hub_syncs_pill_routers_models_as_it_is_connected_and_asked() {
    let router = stub(capabilities()).await;
    let h = start_hub("pill-router-sync").await;
    h.feed("c-1", "pill_router.connect", json!({ "url": router.url, "key": "sk-router-sync" })).await.unwrap();
    let pr = until(&h, "pill-router to be synced", |pr| pr.status.as_ref().is_some_and(|s| s.ok)).await;
    let status = pr.status.unwrap();
    assert!(status.capabilities_endpoint && status.antigravity_broker && status.version.as_deref() == Some("0.2.0") && status.data_plane_protected == Some(true), "{status:?}");
    assert_eq!(pr.models.keys().map(String::as_str).collect::<Vec<_>>(), ["claude-opus-5-5", "gpt-6-sol"]);
    for id in ["claude-opus-5-5", "gpt-6-sol"] {
        let id = id.to_owned();
        let row = h.hub.record.read(move |store| store.find::<pill_proto::Model>(&id)).await.unwrap().expect("a model row");
        assert!(row.accounts.is_empty() && row.state == pill_proto::ModelState::Up, "{row:?}");
    }
    assert!(router.seen().iter().all(|s| s.path == "/v1/capabilities" && s.authorization.as_deref() == Some("Bearer sk-router-sync")), "{:?}", router.seen());
    // Asked again: looked at again.
    let before = router.seen().len();
    h.feed("s-1", "pill_router.sync", json!({})).await.unwrap();
    wait("pill-router to be looked at again", Duration::from_secs(10), || (router.seen().len() > before).then_some(()));
    // Switched off: nothing is looked at, whatever is asked.
    h.feed("u-1", "pill_router.update", json!({ "enabled": false, "verify": false })).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let off = router.seen().len();
    h.feed("u-2", "pill_router.update", json!({ "verify": true })).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(router.seen().len(), off, "nothing looked at while it is off");
    assert!(!h.record_text().await.contains("sk-router-sync"));
    h.hub.stop().await;
}

/// A member looks at a pill-router before connecting it: at the address
/// given (this machine's where none is), with the key given if any, never
/// the key the hub keeps for the connected one. What it found is said
/// back, never the key. Nobody but a member may.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_probes_a_pill_router_never_with_the_kept_key() {
    let router = stub(capabilities()).await;
    let h = start_hub("pill-router-probe").await;
    h.feed("c-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-kept", "verify": false })).await.unwrap();
    let mut member = Client::connect(&h.hub.config.socket, json!({ "kind": "member", "member": h.owner.to_string(), "key": h.hub.keys.local_key() }));
    let answer = member.ask(json!({ "do": "pill_router_probe", "url": format!(" {}/ ", router.url) }));
    assert_eq!(answer["ok"], true, "{answer}");
    let result = &answer["result"];
    assert_eq!(result["url"], router.url.as_str());
    assert_eq!(result["status"]["ok"], true, "{result}");
    assert_eq!(result["models"].as_array().map(Vec::len), Some(2), "{result}");
    assert!(result["status"]["checked_at"].as_i64().is_some_and(|at| at > 0));
    assert!(router.seen().iter().all(|s| s.authorization.is_none()), "the kept key is never sent: {:?}", router.seen());
    // With a key given: that key, and never said back.
    let answer = member.ask(json!({ "do": "pill_router_probe", "url": router.url, "api_key": "sk-router-given" }));
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(router.seen().last().unwrap().authorization.as_deref(), Some("Bearer sk-router-given"));
    assert!(!answer.to_string().contains("sk-router-given") && !answer.to_string().contains("sk-router-kept"));
    // An address that is not one: refused, a user name or password never said back.
    for bad in ["https:///user:s3cr3t@h", "http://router.example.com", "ftp://127.0.0.1"] {
        let answer = member.ask(json!({ "do": "pill_router_probe", "url": bad }));
        assert_ne!(answer["ok"], true, "{bad}: {answer}");
        assert!(!answer.to_string().contains("s3cr3t"), "{answer}");
    }
    // No address: pill-router on this machine.
    let answer = member.ask(json!({ "do": "pill_router_probe" }));
    assert_eq!(answer["result"]["url"], "http://127.0.0.1:8317", "{answer}");
    // Not a member: refused, nothing looked at.
    let looked = router.seen().len();
    let mut outside = Client::connect(&h.hub.config.socket, json!({ "kind": "outside", "name": "a script", "key": h.hub.keys.local_key() }));
    let answer = outside.ask(json!({ "do": "pill_router_probe", "url": router.url }));
    assert_ne!(answer["ok"], true, "{answer}");
    let token = h.hub.tokens.for_thread(&ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(), NOW).unwrap();
    let mut as_thread = Client::connect(&h.hub.config.socket, json!({ "kind": "thread", "token": token }));
    let answer = as_thread.ask(json!({ "do": "pill_router_probe", "url": router.url }));
    assert_ne!(answer["ok"], true, "{answer}");
    assert_eq!(router.seen().len(), looked);
    h.hub.stop().await;
}

/// The member's app looks at a pill-router before connecting it with the
/// app-only read `pill_router.probe`, as the socket's probe does: at the
/// address given (this machine's where none is), with the key typed if
/// any, never the kept one, and never said back. Since TP-2 it is a lazy
/// tool too, whose schema takes no key; a thread the record does not hold
/// is refused before anything is looked at.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_members_app_probes_a_pill_router_with_its_own_read() {
    let router = stub(capabilities()).await;
    let h = start_hub("pill-router-probe-read").await;
    h.feed("c-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-kept", "verify": false })).await.unwrap();
    assert!(!pill_proto::reads::APP_ONLY_READS.contains(&"pill_router.probe"));
    let spec = pill_proto::reads().into_iter().find(|spec| spec.name == "pill_router.probe").expect("a lazy tool");
    assert!(spec.args["properties"].get("api_key").is_none(), "its schema takes no key: {}", spec.args);

    let found = h.read_with(&h.member(), "pill_router.probe", json!({ "url": format!(" {}/ ", router.url) })).await.expect("a member probes");
    assert_eq!(found["url"], router.url.as_str());
    assert_eq!(found["status"]["ok"], true, "{found}");
    assert_eq!(found["status"]["checked_at"], NOW, "{found}");
    assert_eq!(found["status"]["antigravity_broker"], true, "{found}");
    assert_eq!(found["models"].as_array().map(Vec::len), Some(2), "{found}");
    assert!(router.seen().iter().all(|s| s.authorization.is_none()), "the kept key is never sent: {:?}", router.seen());

    let found = h.read_with(&h.member(), "pill_router.probe", json!({ "url": router.url, "api_key": "  sk-router-typed  " })).await.unwrap();
    assert_eq!(router.seen().last().unwrap().authorization.as_deref(), Some("Bearer sk-router-typed"));
    assert!(!found.to_string().contains("sk-router-typed") && !found.to_string().contains("sk-router-kept"), "{found}");

    let refused = h.read_with(&h.member(), "pill_router.probe", json!({ "url": "https:///user:s3cr3t@h" })).await.unwrap_err();
    assert!(!refused.contains("s3cr3t"), "{refused}");
    let found = h.read_with(&h.member(), "pill_router.probe", json!({ "url": "  " })).await.unwrap();
    assert_eq!(found["url"], "http://127.0.0.1:8317", "{found}");

    // Connected at this very address with a key kept (switched off, so the hub's own sync sends it nothing meanwhile):
    // a look with no key, or a blank one, still sends none.
    h.feed("c-2", "pill_router.connect", json!({ "url": router.url, "key": "sk-router-here", "enabled": false, "verify": false })).await.unwrap();
    assert!(h.router().await.is_some_and(|pr| pr.has_key && pr.url == router.url));
    for args in [json!({ "url": router.url }), json!({ "url": router.url, "api_key": "   " })] {
        let before = router.seen().len();
        let found = h.read_with(&h.member(), "pill_router.probe", args.clone()).await.unwrap();
        assert_eq!(found["status"]["ok"], true, "{args}: {found}");
        let sent = &router.seen()[before..];
        assert!(!sent.is_empty() && sent.iter().all(|s| s.authorization.is_none()), "{args}: the kept key went to the address it was kept for: {sent:?}");
        assert!(!found.to_string().contains("sk-router-here"), "{found}");
    }

    let looked = router.seen().len();
    let refused = h.read_with(&thread(), "pill_router.probe", json!({ "url": router.url })).await.unwrap_err();
    assert!(refused.contains("refused"), "{refused}");
    assert_eq!(router.seen().len(), looked, "nothing looked at for a thread");
    h.hub.stop().await;
}

/// A thread's look at a pill-router (TP-2 A5): the key the hub keeps goes
/// to the connected pill-router alone, at its own address; a look at any
/// other address sends none, a key a thread names is refused before
/// anything is looked at, and no answer ever says a key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_probe_sends_the_kept_key_to_the_connected_router_alone() {
    let router = stub(capabilities()).await;
    let foreign = stub(capabilities()).await;
    let h = start_hub("pill-router-probe-thread").await;
    // Connected with a key kept, switched off so the hub's own sync sends
    // it nothing meanwhile.
    h.feed("c-1", "pill_router.connect", json!({ "url": router.url, "key": "sk-router-kept", "enabled": false, "verify": false })).await.unwrap();
    assert!(h.router().await.is_some_and(|pr| pr.has_key && pr.url == router.url));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Errands" })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a Home thread's errands".into(), hidden: false, scope: None });
    let made = h.hub.record.apply(Envelope::new("a5-home".to_owned(), Actor::Hub, Command::ThreadCreate(create))).await.unwrap();
    let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
    let thread = Actor::Thread { thread: ThreadId::parse(&row.id).unwrap() };

    // Its own address, named or left out: the kept key goes with the look.
    for args in [json!({}), json!({ "url": router.url })] {
        let before = router.seen().len();
        let found = h.read_through_hub(&thread, "pill_router.probe", args.clone()).await.unwrap_or_else(|why| panic!("{args}: {why}"));
        assert_eq!(found["status"]["ok"], true, "{args}: {found}");
        let sent = &router.seen()[before..];
        assert!(!sent.is_empty() && sent.iter().all(|s| s.authorization.as_deref() == Some("Bearer sk-router-kept")), "{args}: {sent:?}");
        assert!(!found.to_string().contains("sk-router-kept"), "{found}");
    }
    // Another address: looked at with no key at all.
    let found = h.read_through_hub(&thread, "pill_router.probe", json!({ "url": foreign.url })).await.unwrap();
    assert_eq!(found["url"], foreign.url.as_str(), "{found}");
    assert!(!foreign.seen().is_empty() && foreign.seen().iter().all(|s| s.authorization.is_none()), "the kept key went elsewhere: {:?}", foreign.seen());
    // A key a thread names: refused, nothing looked at.
    let (at_router, at_foreign) = (router.seen().len(), foreign.seen().len());
    let refused = h.read_through_hub(&thread, "pill_router.probe", json!({ "url": foreign.url, "api_key": "sk-typed-by-a-thread" })).await.unwrap_err();
    assert!(refused.contains("sends no key"), "{refused}");
    assert_eq!((router.seen().len(), foreign.seen().len()), (at_router, at_foreign), "nothing looked at");
    h.hub.stop().await;
}

/// A key left in the hub's store for a pill-router the record says holds
/// none (not connected, or connected with no key) is let go as the hub
/// starts: never sent anywhere. One the record says it holds is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_orphaned_pill_router_key_is_let_go_at_start_and_a_held_one_kept() {
    let scratch = Scratch::new("pill-router-orphan");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(NOW));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let kept = |hub: &Hub| hub.keys.secret_names().into_iter().any(|(name, _)| name == KEY_NAME);
    let feed = |hub: &Hub, id: &str, name: &str, args: Value| {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        let envelope = Envelope::new(id.to_owned(), Actor::Member { member: owner.clone() }, command);
        let way = hub.way.clone();
        async move { way.apply(envelope).await }
    };
    // Not connected, a key left behind: let go at the next start.
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    hub.keys.put_secret(KEY_NAME, "sk-orphan", NOW).unwrap();
    assert!(kept(&hub));
    hub.stop().await;
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    assert!(!kept(&hub), "not connected: let go");
    // Connected with its key: kept across a start.
    feed(&hub, "c-1", "pill_router.connect", json!({ "url": URL, "key": "sk-router-held", "verify": false })).await.unwrap();
    assert!(kept(&hub));
    hub.stop().await;
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    assert!(kept(&hub), "held: kept");
    // Connected with no key, one left in the store: let go.
    feed(&hub, "u-1", "pill_router.update", json!({ "clear_key": true, "verify": false })).await.unwrap();
    hub.keys.put_secret(KEY_NAME, "sk-orphan-again", NOW).unwrap();
    hub.stop().await;
    let hub = Hub::start(config, clock).await.unwrap();
    assert!(!kept(&hub), "connected with no key: let go");
    assert!(hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().and_then(|ws| ws.pill_router).is_some_and(|pr| !pr.has_key));
    hub.stop().await;
}
