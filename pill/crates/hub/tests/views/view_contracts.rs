//! Typed Data Contracts end to end on a real hub (Foundations F2): a View's
//! slot filled from a writable provider, then a read-only one ordered
//! otherwise, then Pill's own store kept current by the project's agent,
//! then the first provider again, with the View's bundle the same bytes
//! throughout; a read held in flight across a rebind never answers a stale
//! row. Leases are the member's alone, bound to the version the host
//! mounted, and let go on archive, a new version, a rebind or close. A
//! View's generic bridge never reaches the typed port or the agents' rows;
//! a Home View's own store is its member's alone; a project's Kept-in-Pill
//! rows its own threads' alone.
//!
//! Run with `cargo test -p pill-hub --test views view_contracts::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::view_contracts::synthetic::{ContractProvider, Fixture};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::view_contracts::contract_spec;
use pill_proto::*;
use serde_json::{json, Value};

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

fn thread_in(project: &ProjectId, title: &str) -> ThreadCreate {
    serde_json::from_value(json!({ "project": project, "title": title })).unwrap()
}

fn as_thread(hub: &Hub, thread: &ThreadId, t0: i64) -> Client {
    let token = hub.tokens.for_thread(thread, t0).unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait("the thread's token to be good", Duration::from_secs(10), || (client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"] == true).then_some(()));
    client
}

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "{name}: {answer}");
    answer["result"].clone()
}

fn read_refused(client: &mut Client, name: &str, args: Value) -> String {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], false, "{name} was not refused: {answer}");
    answer.to_string()
}

fn command(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "command", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "{name}: {answer}");
    answer
}

fn command_refused(client: &mut Client, name: &str, args: Value) -> String {
    let answer = client.ask(json!({ "do": "command", "name": name, "args": args }));
    assert_eq!(answer["ok"], false, "{name} was not refused: {answer}");
    answer.to_string()
}

fn id_in(answer: &Value, prefix: &str) -> String {
    let said = answer.to_string();
    said.split(prefix).nth(1).map(|rest| format!("{prefix}{}", &rest[..26])).unwrap_or_else(|| panic!("no {prefix} in {said}"))
}

const VIEW: &str = "<main class=\"u-page\"><h2>Tasks</h2><div id=\"rows\"></div></main><script>pill.ready();</script>";
const VIEW_2: &str = "<main class=\"u-page\"><h2>Tasks</h2><p class=\"u-muted\">Open</p><div id=\"rows\"></div></main><script>pill.ready();</script>";

/// As little of a device's line to the feed as a test needs.
struct Line {
    line: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
}

impl Line {
    async fn dial(address: std::net::SocketAddr, token: &str) -> Line {
        use futures_util::SinkExt;
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut line = Line { line };
        let hello: pill_proto::client::ClientFrame = serde_json::from_value(json!({ "t": "hello", "token": token })).unwrap();
        let bytes = pill_sync::codec::encode(&hello, pill_sync::codec::Packing::default()).to_vec();
        line.line.send(tokio_tungstenite::tungstenite::Message::Binary(bytes)).await.expect("the hello is sent");
        line.until("the welcome", |frame| matches!(frame, pill_proto::client::FeedFrame::Welcome(_)).then_some(())).await;
        line
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&pill_proto::client::FeedFrame) -> Option<T>) -> T {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        loop {
            let next = tokio::time::timeout(Duration::from_secs(20), self.line.next()).await.unwrap_or_else(|_| panic!("{what} in time"));
            let frame = match next {
                Some(Ok(Message::Binary(bytes))) => pill_sync::codec::decode::<pill_proto::client::FeedFrame>(&bytes, 64 << 20).expect("a frame of the feed's"),
                Some(Ok(_)) => continue,
                other => panic!("the line closed while waiting for {what}: {other:?}"),
            };
            if let Some(found) = wanted(&frame) {
                return found;
            }
        }
    }

    /// The next change of a View's contract slot of this kind.
    async fn contract_changed(&mut self, kind: pill_proto::view_contracts::ViewContractChange) -> pill_proto::client::ViewContractChanged {
        self.until("a View's slot changed", |frame| match frame {
            pill_proto::client::FeedFrame::ViewContractChanged(changed) if changed.kind == kind => Some(changed.clone()),
            _ => None,
        })
        .await
    }
}

struct World {
    _scratch: Scratch,
    hub: Hub,
    t0: i64,
    ana: Client,
    bea: Client,
    owner: MemberId,
    bea_id: MemberId,
    launch: ProjectId,
    vault: ProjectId,
    worker: Client,
    vault_worker: Client,
    address: std::net::SocketAddr,
}

async fn world(name: &str) -> World {
    let t0 = 1_900_000_000_000;
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let bea_id: MemberId = IdGen::new().id(2);
    {
        let row = Member { id: bea_id.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![bea_id.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    }
    let hub = Hub::start(config, clock).await.unwrap();
    let address = hub.clients.as_ref().expect("listening for clients").address();
    let mut ana = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let bea = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": bea_id.to_string(), "key": hub.keys.local_key() }));
    ana.harness("a-harness");
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&ana.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let vault = ProjectId::parse(&ana.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Keeps the tasks"))).await);
    let vault_worker: ThreadId = made(&apply(&hub, "vault-worker", me.clone(), Command::ThreadCreate(thread_in(&vault, "Keeps the books"))).await);
    let worker = as_thread(&hub, &worker, t0);
    let vault_worker = as_thread(&hub, &vault_worker, t0);
    World { _scratch: scratch, hub, t0, ana, bea, owner, bea_id, launch, vault, worker, vault_worker, address }
}

fn slot(name: &str, contract: &str, mode: &str) -> Value {
    json!({ "slot": name, "contract": contract, "mode": mode })
}

fn publish(client: &mut Client, args: Value) -> SidebarPageId {
    SidebarPageId::parse(&id_in(&command(client, "sidebar_page.upsert", args), "spg_")).unwrap()
}

async fn page_row(hub: &Hub, page: &SidebarPageId) -> SidebarPage {
    let page = page.clone();
    hub.record.read(move |store| store.find::<SidebarPage>(page.as_str())).await.unwrap().unwrap()
}

/// The choice token of a slot's source, by its label.
fn choice(listed: &Value, slot: &str, label: &str) -> String {
    let slot = listed["slots"].as_array().unwrap().iter().find(|s| s["slot"] == slot).unwrap_or_else(|| panic!("no slot {slot}: {listed}"));
    slot["choices"].as_array().unwrap().iter().find(|c| c["label"] == label).unwrap_or_else(|| panic!("no choice {label}: {slot}"))["choice"].as_str().unwrap().to_owned()
}

fn ids(answer: &Value) -> Vec<String> {
    answer["data"]["items"].as_array().unwrap_or_else(|| panic!("no items: {answer}")).iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect()
}

fn lease(client: &mut Client, page: &SidebarPageId, version: u32) -> String {
    read(client, "view_contract.open", json!({ "page": page, "version": version }))["lease"].as_str().unwrap().to_owned()
}

fn list(client: &mut Client, lease: &str, input: Value) -> Value {
    read(client, "view_contract.read", json!({ "lease": lease, "slot": "tasks", "op": "list", "input": input }))
}

fn write(client: &mut Client, lease: &str, input: Value, key: &str, expected_rev: &str) -> Value {
    write_op(client, lease, "tasks", "set_state", input, key, expected_rev)
}

/// A write as the host makes one (F3): never `view_contract.write`, which
/// answers `confirmation_required` whatever it is given; prepared, its
/// before and after confirmed on the host's own sheet, then committed.
fn write_op(client: &mut Client, lease: &str, slot: &str, op: &str, input: Value, key: &str, expected_rev: &str) -> Value {
    let args = json!({ "lease": lease, "slot": slot, "op": op, "input": input, "key": key, "expected_rev": expected_rev });
    assert_eq!(read(client, "view_contract.write", args.clone()), json!({ "ok": false, "code": "confirmation_required" }), "an unconfirmed write never runs");
    let prepared = read(client, "view_contract.prepare", args);
    if prepared["ok"] != true {
        return prepared;
    }
    if prepared["already_settled"] == true {
        return prepared["result"].clone();
    }
    assert_eq!(prepared["decision"], "host_confirm", "{prepared}");
    assert!(prepared["after"].is_object() && prepared["intent"].as_str().is_some_and(|i| i.starts_with("vci_")), "{prepared}");
    read(client, "view_contract.commit", json!({ "lease": lease, "intent": prepared["intent"], "decision": "approve" }))
}

fn code(answer: &Value) -> &str {
    assert_eq!(answer["ok"], false, "not refused: {answer}");
    answer["code"].as_str().unwrap()
}

/// The two-provider swap proof: `Writable A -> Read-only B -> Kept in Pill
/// -> A`, the View's bundle the same bytes throughout, and a read of A held
/// in flight across the rebind to B answered with no row of A's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_view_swaps_two_providers_and_pills_own_store_with_its_bundle_unchanged() {
    let mut w = world("view-contracts-swap").await;
    let work = contract_spec("work.items@1").unwrap();
    let a = Arc::new(Fixture::new(work, "Provider A", true, false));
    let b = Arc::new(Fixture::new(work, "Provider B", false, true));
    for (id, title) in [("a1", "Draft brief"), ("a2", "Book venue"), ("a3", "Send invites")] {
        a.seed(id, json!({ "title": title, "state": "open" }));
    }
    for (id, title) in [("b1", "Audit"), ("b2", "Close books"), ("b3", "File taxes")] {
        b.seed(id, json!({ "title": title, "state": "in_progress" }));
    }
    let contracts = w.hub.way.view_contracts();
    contracts.register_synthetic("syn-a", Arc::new(a.clone()) as Arc<dyn ContractProvider>);
    contracts.register_synthetic("syn-b", Arc::new(b.clone()) as Arc<dyn ContractProvider>);

    // The project's agent publishes a View with one read-write slot.
    let page = publish(&mut w.worker, json!({ "slug": "tasks", "title": "Tasks", "html": VIEW, "contracts": [slot("tasks", "work.items@1", "read_write")] }));
    let before = page_row(&w.hub, &page).await;
    assert_eq!(before.contracts.len(), 1);
    let token = "a-token-for-anas-laptop";
    w.ana.created("device.pair", json!({ "name": "Ana's laptop", "public_key": pill_hub::keys::digest(token) }));
    let mut line = Line::dial(w.address, token).await;

    // Unbound: setup, never a silent fallback to Pill's own store.
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    let tasks = &listed["slots"][0];
    assert_eq!((tasks["bound"].clone(), tasks["contract"].as_str(), tasks["fallback"].as_str()), (Value::Null, Some("work.items@1"), Some("project_store")), "{listed}");
    let labels: Vec<&str> = tasks["choices"].as_array().unwrap().iter().map(|c| c["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Kept in Pill", "Provider A", "Provider B"]);
    let b_modes = tasks["choices"][2]["modes"].clone();
    assert_eq!(b_modes, json!(["read_only"]), "a read-only provider fills the slot read-only alone");
    assert!(!listed.to_string().contains("syn-"), "a provider's handle never leaves the hub: {listed}");
    let unbound = lease(&mut w.ana, &page, before.version);
    assert_eq!(code(&list(&mut w.ana, &unbound, json!({}))), "unavailable");

    // 1. Writable A.
    let bound = read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice(&listed, "tasks", "Provider A"), "mode": "read_write" }));
    assert_eq!((bound["bound"]["label"].as_str(), bound["bound"]["mode"].as_str()), (Some("Provider A"), Some("read_write")), "{bound}");
    let reset = line.contract_changed(pill_proto::view_contracts::ViewContractChange::Reset).await;
    assert_eq!((&reset.page, reset.slot.as_str(), reset.generation), (&page, "tasks", 1));
    assert_eq!(code(&list(&mut w.ana, &unbound, json!({}))), "unavailable", "the lease opened before the bind is let go");
    let la = lease(&mut w.ana, &page, before.version);
    let first = list(&mut w.ana, &la, json!({ "limit": 2 }));
    assert_eq!(ids(&first), ["a1", "a2"]);
    let cursor = first["data"]["next"].as_str().unwrap().to_owned();
    assert_ne!(cursor.split('.').next(), Some("a2"), "a cursor is opaque: {cursor}");
    assert_eq!(ids(&list(&mut w.ana, &la, json!({ "limit": 2, "cursor": cursor }))), ["a3"]);
    // A cursor for another limit is another query: refused.
    assert_eq!(code(&list(&mut w.ana, &la, json!({ "limit": 3, "cursor": cursor }))), "invalid");
    let wrote = write(&mut w.ana, &la, json!({ "id": "a1", "state": "done" }), "k-1", "1");
    assert_eq!((wrote["ok"].clone(), wrote["data"]["state"].clone(), wrote["rev"].clone()), (json!(true), json!("done"), json!("2")), "{wrote}");
    assert_eq!(write(&mut w.ana, &la, json!({ "id": "a1", "state": "done" }), "k-1", "1"), wrote, "the same key and input answer as before");
    assert_eq!(code(&write(&mut w.ana, &la, json!({ "id": "a1", "state": "blocked" }), "k-1", "1")), "conflict", "the same key, another input");
    assert_eq!(code(&write(&mut w.ana, &la, json!({ "id": "a1", "state": "blocked" }), "k-2", "1")), "conflict", "a stale revision");
    assert_eq!(code(&write(&mut w.ana, &la, json!({ "id": "a1", "state": "later" }), "k-3", "2")), "invalid");
    assert_eq!(code(&read(&mut w.ana, "view_contract.read", json!({ "lease": la, "slot": "tasks", "op": "set_state", "input": {} }))), "unsupported", "a write is never a read");

    // 2. A read of A held in flight while the slot is bound to B: dropped.
    a.set_delay(Duration::from_millis(1500));
    let socket = w.hub.config.socket.clone();
    let (owner, key, held_lease) = (w.owner.to_string(), w.hub.keys.local_key().to_string(), la.clone());
    let in_flight = std::thread::spawn(move || {
        let mut late = Client::connect(&socket, json!({ "kind": "member", "member": owner, "key": key }));
        let answer = late.ask(json!({ "do": "read", "name": "view_contract.read", "args": { "lease": held_lease, "slot": "tasks", "op": "list", "input": {} } }));
        answer["result"].clone()
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    let bound = read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice(&listed, "tasks", "Provider B"), "mode": "read_only" }));
    assert_eq!((bound["bound"]["label"].as_str(), bound["bound"]["mode"].as_str(), bound["bound"]["generation"].as_u64()), (Some("Provider B"), Some("read_only"), Some(2)));
    let late = tokio::task::spawn_blocking(move || in_flight.join().unwrap()).await.unwrap();
    assert_eq!(late, json!({ "ok": false, "code": "unavailable", "lease_gone": true }), "A's late answer is dropped, never a stale row");
    a.set_delay(Duration::ZERO);
    // B read-write is refused; B read-only reads its rows by id, though B
    // gives them in reverse, and refuses writes.
    let rw = w.ana.ask(json!({ "do": "read", "name": "view_contract.bind", "args": { "page": page, "slot": "tasks", "choice": choice(&listed, "tasks", "Provider B"), "mode": "read_write" } }));
    assert_eq!(rw["ok"], false, "{rw}");
    let lb = lease(&mut w.ana, &page, before.version);
    let opened = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": before.version }));
    assert_eq!(opened["slots"][0]["mode"], "read_only", "{opened}");
    assert_eq!(ids(&list(&mut w.ana, &lb, json!({}))), ["b1", "b2", "b3"]);
    assert_eq!(code(&write(&mut w.ana, &lb, json!({ "id": "b1", "state": "done" }), "k-4", "1")), "denied");
    assert_eq!(code(&list(&mut w.ana, &lb, json!({ "cursor": cursor }))), "invalid", "a cursor of another binding generation");

    // 3. Kept in Pill: the project's agent keeps it current; nothing of B's.
    read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice(&listed, "tasks", "Kept in Pill"), "mode": "read_write" }));
    let lk = lease(&mut w.ana, &page, before.version);
    assert!(ids(&list(&mut w.ana, &lk, json!({}))).is_empty(), "no failover from B: Pill's own store starts empty");
    let kept = read(&mut w.worker, "sidebar_page.contract_store_upsert", json!({ "contract": "work.items@1", "id": "k1", "data": { "title": "Ship the site", "state": "open" } }));
    assert_eq!(kept["row"]["rev"], "1", "{kept}");
    // Told to list again under Pill's own store's binding (generation 3),
    // past any frame of A's own write.
    let told = loop {
        let told = line.contract_changed(pill_proto::view_contracts::ViewContractChange::Invalidate).await;
        if told.generation == 3 {
            break told;
        }
    };
    assert_eq!((&told.page, told.slot.as_str()), (&page, "tasks"));
    let rows = list(&mut w.ana, &lk, json!({}));
    assert_eq!((ids(&rows), rows["data"]["items"][0]["title"].clone()), (vec!["k1".to_owned()], json!("Ship the site")));
    let wrote = write(&mut w.ana, &lk, json!({ "id": "k1", "state": "done" }), "k-5", "1");
    assert_eq!(wrote["data"]["state"], "done", "{wrote}");
    let seen = read(&mut w.worker, "sidebar_page.contract_store_list", json!({ "contract": "work.items@1" }));
    assert_eq!((seen["items"][0]["state"].clone(), seen["items"][0]["rev"].clone()), (json!("done"), json!("2")), "the agent reads the View's write: {seen}");
    let stale = w.worker.ask(json!({ "do": "read", "name": "sidebar_page.contract_store_upsert", "args": { "contract": "work.items@1", "id": "k1", "expected_rev": "1", "data": { "title": "Ship", "state": "open" } } }));
    assert!(stale["ok"] == false && stale.to_string().contains("conflict"), "{stale}");
    let bad = w.worker.ask(json!({ "do": "read", "name": "sidebar_page.contract_store_upsert", "args": { "contract": "work.items@1", "data": { "title": "Ship", "state": "open", "secret": 1 } } }));
    assert_eq!(bad["ok"], false, "a field the contract has not: {bad}");

    // 4. A again: its rows, A's write kept.
    read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice(&listed, "tasks", "Provider A"), "mode": "read_write" }));
    let la2 = lease(&mut w.ana, &page, before.version);
    let rows = list(&mut w.ana, &la2, json!({}));
    assert_eq!(ids(&rows), ["a1", "a2", "a3"]);
    assert_eq!((rows["data"]["items"][0]["state"].clone(), rows["data"]["items"][0]["rev"].clone()), (json!("done"), json!("2")));
    // The key A's first write used is A's at that binding alone: on the
    // binding made again it runs afresh (a1 is at rev 2 now: `conflict`),
    // never replays the old answer.
    assert_eq!(code(&write(&mut w.ana, &la2, json!({ "id": "a1", "state": "done" }), "k-1", "1")), "conflict");
    for old in [&la, &lb, &lk] {
        assert_eq!(code(&list(&mut w.ana, old, json!({}))), "unavailable", "every earlier lease let go");
    }

    // The View itself never changed: the same version and bundle bytes.
    let after = page_row(&w.hub, &page).await;
    assert_eq!((after.version, after.bundle_sha256.clone(), after.contracts.clone()), (before.version, before.bundle_sha256.clone(), before.contracts.clone()));
    let html = read(&mut w.ana, "sidebar_page.read", json!({ "page": page, "html": true }))["html"].as_str().unwrap().to_owned();
    use sha2::Digest;
    assert_eq!(format!("sha256:{}", sha2::Sha256::digest(html.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()), before.bundle_sha256);
    drop(w);
}

/// Leases and the typed port are the member's alone, bound to the version
/// mounted; the generic bridge never reaches them; walls hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_typed_port_is_the_hosts_alone_held_to_its_mount_and_its_walls() {
    let mut w = world("view-contracts-walls").await;
    let work = contract_spec("work.items@1").unwrap();
    let a = Arc::new(Fixture::new(work, "Provider A", true, false));
    for id in ["a1", "a2", "a3", "a4", "a5"] {
        a.seed(id, json!({ "title": "Row", "state": "open" }));
    }
    w.hub.way.view_contracts().register_synthetic("syn-a", Arc::new(a.clone()) as Arc<dyn ContractProvider>);
    let notes = json!({ "slot": "notes", "contract": "storage.kv@1", "mode": "read_write", "optional": true });
    let page = publish(&mut w.worker, json!({ "slug": "tasks", "title": "Tasks", "html": VIEW, "contracts": [slot("tasks", "work.items@1", "read_write"), notes] }));
    let v1 = page_row(&w.hub, &page).await.version;
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice(&listed, "tasks", "Provider A"), "mode": "read_write" }));
    let la = lease(&mut w.ana, &page, v1);
    // An unbound optional slot answers `unavailable` without the lease
    // being gone: its bound sibling reads on under the same lease.
    let unbound = read(&mut w.ana, "view_contract.read", json!({ "lease": la, "slot": "notes", "op": "list" }));
    assert_eq!(unbound, json!({ "ok": false, "code": "unavailable" }), "no lease_gone for a slot left unbound");
    assert_eq!(list(&mut w.ana, &la, json!({}))["ok"], true);
    let undeclared = read(&mut w.ana, "view_contract.read", json!({ "lease": la, "slot": "nothing", "op": "list" }));
    assert!(undeclared.get("lease_gone").is_none(), "{undeclared}");
    let foreign = read(&mut w.ana, "view_contract.read", json!({ "lease": "vcl_00000000000000000000000000000000", "slot": "tasks", "op": "list" }));
    assert_eq!(foreign["lease_gone"], true, "{foreign}");

    // A thread never makes the host's reads, nor reaches them by its tools.
    let why = read_refused(&mut w.worker, "view_contract.open", json!({ "page": page, "version": v1 }));
    assert!(why.contains("member's app's alone") || why.contains("not one of this thread's tools"), "{why}");
    read_refused(&mut w.worker, "view_contract.read", json!({ "lease": la, "slot": "tasks", "op": "list" }));
    // The generic bridge refuses them and the agents' rows, as the member.
    for tool in ["view_contract.read", "view_contract_open", "sidebar_page.contract_store_list", "sidebar_page_contract_store_upsert"] {
        let why = read_refused(&mut w.ana, "sidebar_page.call", json!({ "page": page, "tool": tool, "args": { "lease": la, "contract": "work.items@1" } }));
        assert!(why.contains("does not make") || why.contains("no read or command"), "{tool}: {why}");
    }
    // Another member's lease: as one not there.
    let bea_listed = read(&mut w.bea, "view_contract.bindings_list", json!({ "page": page }));
    assert_eq!(bea_listed["slots"][0]["bound"], Value::Null, "Bea's bindings are her own: {bea_listed}");
    assert_eq!(code(&list(&mut w.bea, &la, json!({}))), "unavailable");
    let lb = lease(&mut w.bea, &page, v1);
    assert_eq!(code(&list(&mut w.bea, &lb, json!({}))), "unavailable", "Bea's slot unbound");
    read(&mut w.bea, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice(&bea_listed, "tasks", "Provider A"), "mode": "read_only" }));
    let lb = lease(&mut w.bea, &page, v1);
    let mine = list(&mut w.ana, &la, json!({ "limit": 1 }));
    let cursor = mine["data"]["next"].as_str().unwrap().to_owned();
    assert_eq!(code(&list(&mut w.bea, &lb, json!({ "limit": 1, "cursor": cursor }))), "invalid", "Ana's cursor is no cursor of Bea's");

    // Caps: input over 64 KiB, more than four reads in flight.
    let huge = json!({ "limit": 1, "cursor": "x".repeat(70 * 1024) });
    assert_eq!(code(&list(&mut w.ana, &la, huge)), "invalid");
    a.set_delay(Duration::from_millis(1200));
    let socket = w.hub.config.socket.clone();
    let (owner, key) = (w.owner.to_string(), w.hub.keys.local_key().to_string());
    let reads: Vec<_> = (0..6)
        .map(|_| {
            let (socket, owner, key, la) = (socket.clone(), owner.clone(), key.clone(), la.clone());
            std::thread::spawn(move || {
                let mut c = Client::connect(&socket, json!({ "kind": "member", "member": owner, "key": key }));
                c.ask(json!({ "do": "read", "name": "view_contract.read", "args": { "lease": la, "slot": "tasks", "op": "list", "input": {} } }))["result"].clone()
            })
        })
        .collect();
    let answers = tokio::task::spawn_blocking(move || reads.into_iter().map(|r| r.join().unwrap()).collect::<Vec<Value>>()).await.unwrap();
    let limited = answers.iter().filter(|a| a["code"] == "rate_limited").count();
    assert!(limited >= 2 && answers.iter().filter(|a| a["ok"] == true).count() <= 4, "{answers:?}");
    assert!(answers.iter().filter(|a| a["code"] == "rate_limited").all(|a| a["retry_after_ms"].as_u64().is_some()));
    a.set_delay(Duration::ZERO);

    // The workspace asking before commands: no write.
    // A change of the workspace's approvals lets every lease go (P2-7).
    command(&mut w.ana, "workspace.set_asks_first", json!({ "asks_first": "commands" }));
    assert_eq!(list(&mut w.ana, &la, json!({}))["lease_gone"], true, "the approvals moved: opened again");
    let la = lease(&mut w.ana, &page, v1);
    assert_eq!(code(&write(&mut w.ana, &la, json!({ "id": "a1", "state": "done" }), "k-ask", "1")), "denied");
    command(&mut w.ana, "workspace.set_asks_first", json!({ "asks_first": "nothing" }));
    let la = lease(&mut w.ana, &page, v1);
    assert_eq!(write(&mut w.ana, &la, json!({ "id": "a1", "state": "done" }), "k-ok", "1")["ok"], true);

    // Bound to the version mounted: an older one is refused, and a new
    // version lets the lease go (a dirty mount is never relabelled live).
    // A rename leaves the lease be (M7).
    command(&mut w.ana, "sidebar_page.update_meta", json!({ "page": page, "title": "Open tasks" }));
    assert_eq!(list(&mut w.ana, &la, json!({}))["ok"], true, "a rename revokes nothing");
    command(&mut w.worker, "sidebar_page.upsert", json!({ "page": page, "html": VIEW_2, "contracts": [slot("tasks", "work.items@1", "read_write"), notes] }));
    let v2 = page_row(&w.hub, &page).await.version;
    assert!(v2 > v1);
    let gone = list(&mut w.ana, &la, json!({}));
    assert_eq!((code(&gone), gone["lease_gone"].clone()), ("unavailable", json!(true)), "a new version lets the lease go");
    let why = read_refused(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v1 }));
    assert!(why.contains("not the View's live version"), "{why}");
    // Its bundle changed: the binding asks to be made again, never carried.
    let l2 = lease(&mut w.ana, &page, v2);
    assert_eq!(code(&list(&mut w.ana, &l2, json!({}))), "unavailable");
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    assert_eq!(listed["slots"][0]["bound"], Value::Null, "{listed}");
    read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice(&listed, "tasks", "Provider A"), "mode": "read_write" }));
    let l2 = lease(&mut w.ana, &page, v2);
    assert_eq!(list(&mut w.ana, &l2, json!({}))["ok"], true);
    // Closed, then archived: let go.
    read(&mut w.ana, "view_contract.close", json!({ "lease": l2 }));
    assert_eq!(code(&list(&mut w.ana, &l2, json!({}))), "unavailable");
    let l3 = lease(&mut w.ana, &page, v2);
    command(&mut w.ana, "sidebar_page.archive", json!({ "page": page }));
    assert_eq!(code(&list(&mut w.ana, &l3, json!({}))), "unavailable");
    read_refused(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v2 }));

    // A project's Kept-in-Pill rows are its own threads' alone.
    read(&mut w.worker, "sidebar_page.contract_store_upsert", json!({ "contract": "security.findings@1", "id": "f1", "data": { "title": "Open port", "severity": "high", "state": "new" } }));
    let theirs = read(&mut w.vault_worker, "sidebar_page.contract_store_list", json!({ "contract": "security.findings@1" }));
    assert!(theirs["items"].as_array().unwrap().is_empty(), "another project's rows: {theirs}");
    let across = read_refused(&mut w.vault_worker, "sidebar_page.contract_store_list", json!({ "project": w.launch, "contract": "security.findings@1" }));
    let missing = read_refused(&mut w.vault_worker, "sidebar_page.contract_store_list", json!({ "project": "prj_01JD0000000000000000000099", "contract": "security.findings@1" }));
    assert_eq!(across.replace(w.launch.as_str(), "X"), missing.replace("prj_01JD0000000000000000000099", "X"), "across the wall reads as not there");
    let why = read_refused(&mut w.ana, "sidebar_page.contract_store_list", json!({ "project": w.launch, "contract": "security.findings@1" }));
    assert!(why.contains("agents"), "{why}");
    // A thread that only reads lists its project's rows and writes none.
    let reader_role = w.ana.created("role.create", json!({ "scope": { "kind": "project", "project": w.launch }, "name": "Reader", "reads_only": true, "harness": "a-harness" }));
    let mut create: ThreadCreate = serde_json::from_value(json!({ "title": "Reads the findings", "project": w.launch, "role": reader_role })).unwrap();
    create.origin = Some(ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let reader: ThreadId = made(&apply(&w.hub, "reader", Actor::Hub, Command::ThreadCreate(create)).await);
    // Its token is waited on with a read a reader has (it has no `hub.status`).
    let token = w.hub.tokens.for_thread(&reader, w.t0).unwrap();
    let mut reader = Client::connect(&w.hub.config.socket, json!({ "kind": "thread", "token": token }));
    let ask = json!({ "do": "read", "name": "sidebar_page.contract_store_list", "args": { "contract": "security.findings@1" } });
    wait("the reader's token to be good", Duration::from_secs(10), || (reader.ask(ask.clone())["ok"] == true).then_some(()));
    let seen = read(&mut reader, "sidebar_page.contract_store_list", json!({ "contract": "security.findings@1" }));
    assert_eq!(seen["items"][0]["id"], "f1", "{seen}");
    let why = read_refused(&mut reader, "sidebar_page.contract_store_upsert", json!({ "contract": "security.findings@1", "data": { "title": "x", "severity": "low", "state": "new" } }));
    assert!(why.contains("only reads") || why.contains("not one of this thread's tools"), "{why}");
    // A sealed project's rows: its own threads' alone, the others refused
    // as for a project not there.
    let me = Actor::Member { member: w.owner.clone() };
    let sealed: CompartmentId = made(&apply(&w.hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&w.hub, "seal", me, Command::ProjectSetCompartment(ProjectSetCompartment { project: w.vault.clone(), compartment: Some(sealed) })).await;
    read(&mut w.vault_worker, "sidebar_page.contract_store_upsert", json!({ "contract": "accounting.ledger@1", "id": "l1", "data": { "posted_on": "2026-12-01", "account_ref": "acct:1", "amount_minor": "-1250", "currency": "EUR" } }));
    let across = read_refused(&mut w.worker, "sidebar_page.contract_store_list", json!({ "project": w.vault, "contract": "accounting.ledger@1" }));
    let missing = read_refused(&mut w.worker, "sidebar_page.contract_store_list", json!({ "project": "prj_01JD0000000000000000000099", "contract": "accounting.ledger@1" }));
    assert_eq!(across.replace(w.vault.as_str(), "X"), missing.replace("prj_01JD0000000000000000000099", "X"), "a sealed project reads as one not there");
    assert!(read(&mut w.worker, "sidebar_page.contract_store_list", json!({ "contract": "accounting.ledger@1" }))["items"].as_array().unwrap().is_empty());
    drop(w);
}

/// A View's own Kept-in-Pill rows (Step 4, P2-3): a member's own store, and
/// the instance-scoped contracts (`storage.kv@1`, `storage.table@1`) in a
/// project's, are each View's alone; a project's shared domain rows are
/// every View's and its agents'. A View moved to another sidebar lets go of
/// its bindings there (M6), and a move back brings none back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn kept_rows_are_each_views_own_for_its_instance_and_a_move_unbinds() {
    let mut w = world("view-contracts-instance").await;
    let slots = json!([
        { "slot": "prefs", "contract": "storage.kv@1", "mode": "read_write" },
        { "slot": "mine", "contract": "storage.kv@1", "mode": "read_write", "fallback": "member_store" },
        { "slot": "tasks", "contract": "work.items@1", "mode": "read_write" },
    ]);
    let one = publish(&mut w.worker, json!({ "slug": "one", "title": "One", "html": VIEW, "contracts": slots }));
    let two = publish(&mut w.worker, json!({ "slug": "two", "title": "Two", "html": VIEW_2, "contracts": slots }));
    let open = |client: &mut Client, page: &SidebarPageId, version: u32| {
        let listed = read(client, "view_contract.bindings_list", json!({ "page": page }));
        for slot in ["prefs", "mine", "tasks"] {
            read(client, "view_contract.bind", json!({ "page": page, "slot": slot, "choice": choice(&listed, slot, "Kept in Pill"), "mode": "read_write" }));
        }
        let listed = read(client, "view_contract.bindings_list", json!({ "page": page }));
        let bound = &listed["slots"][0]["bound"];
        assert!(bound["choice"].as_str().is_some_and(|c| c.starts_with("ch_")), "the bound source's opaque choice: {listed}");
        assert_eq!(bound["choice"], listed["slots"][0]["choices"][0]["choice"], "the same token as its choice");
        read(client, "view_contract.open", json!({ "page": page, "version": version }))["lease"].as_str().unwrap().to_owned()
    };
    let v1 = page_row(&w.hub, &one).await.version;
    let v2 = page_row(&w.hub, &two).await.version;
    let l1 = open(&mut w.ana, &one, v1);
    let l2 = open(&mut w.ana, &two, v2);
    let put = |client: &mut Client, lease: &str, slot: &str, value: &str| {
        let made = write_op(client, lease, slot, "put", json!({ "id": "theme", "key": "theme", "value": value }), &format!("k-{slot}"), "0");
        assert_eq!(made["ok"], true, "{made}");
    };
    let ids_of = |client: &mut Client, lease: &str, slot: &str| -> Vec<Value> {
        read(client, "view_contract.read", json!({ "lease": lease, "slot": slot, "op": "list" }))["data"]["items"].as_array().unwrap().iter().map(|row| row["value"].clone()).collect()
    };
    put(&mut w.ana, &l1, "prefs", "dark");
    put(&mut w.ana, &l1, "mine", "compact");
    assert!(ids_of(&mut w.ana, &l2, "prefs").is_empty(), "View two never reads View one's instance rows");
    assert!(ids_of(&mut w.ana, &l2, "mine").is_empty(), "nor its member store");
    assert_eq!(ids_of(&mut w.ana, &l1, "prefs"), [json!("dark")]);
    // A project's domain rows are shared: the agent's row reaches both.
    read(&mut w.worker, "sidebar_page.contract_store_upsert", json!({ "contract": "work.items@1", "id": "t1", "data": { "title": "Ship", "state": "open" } }));
    for lease in [&l1, &l2] {
        assert_eq!(read(&mut w.ana, "view_contract.read", json!({ "lease": lease, "slot": "tasks", "op": "list" }))["data"]["items"][0]["id"], "t1");
    }
    // The agent reaches a View's instance rows only by naming its namespace.
    assert!(read(&mut w.worker, "sidebar_page.contract_store_list", json!({ "contract": "storage.kv@1" }))["items"].as_array().unwrap().is_empty());
    let named = read(&mut w.worker, "sidebar_page.contract_store_list", json!({ "contract": "storage.kv@1", "namespace": one.as_str().to_ascii_lowercase() }));
    assert_eq!(named["items"][0]["value"], "dark", "{named}");
    // Moved to Home's sidebar: its leases go, its bindings under the
    // project are let go; moved back, nothing is bound.
    command(&mut w.ana, "sidebar_page.update_meta", json!({ "page": two, "home": true }));
    let gone = read(&mut w.ana, "view_contract.read", json!({ "lease": l2, "slot": "tasks", "op": "list" }));
    assert_eq!(gone["lease_gone"], true, "{gone}");
    command(&mut w.ana, "sidebar_page.update_meta", json!({ "page": two, "project": w.launch }));
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": two }));
    assert!(listed["slots"].as_array().unwrap().iter().all(|slot| slot["bound"].is_null()), "a move back brings no grant back: {listed}");
    let _ = (&w.bea, &w.bea_id, &w.vault);
    drop(w);
}

/// A Home View's own store is its member's alone, and Home has no project
/// store.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_home_views_kept_rows_are_its_members_alone() {
    let mut w = world("view-contracts-home").await;
    let why = command_refused(&mut w.ana, "sidebar_page.upsert", json!({ "home": true, "slug": "prefs", "title": "Prefs", "html": VIEW, "contracts": [{ "slot": "prefs", "contract": "storage.kv@1", "mode": "read_write", "fallback": "project_store" }] }));
    assert!(why.contains("member_store"), "{why}");
    let kv = json!([{ "slot": "prefs", "contract": "storage.kv@1", "mode": "read_write" }]);
    // Home's sidebar is the workspace's: both members see the View, and each
    // binds and keeps its rows in their own store.
    let home = publish(&mut w.ana, json!({ "home": true, "slug": "prefs", "title": "Prefs", "html": VIEW, "contracts": kv }));
    let version = page_row(&w.hub, &home).await.version;
    let put = |client: &mut Client, value: Value| {
        let listed = read(client, "view_contract.bindings_list", json!({ "page": home }));
        assert_eq!(listed["slots"][0]["fallback"], "member_store", "{listed}");
        let labels: Vec<&str> = listed["slots"][0]["choices"].as_array().unwrap().iter().map(|c| c["label"].as_str().unwrap()).collect();
        assert_eq!(labels, ["Kept in Pill"], "{listed}");
        read(client, "view_contract.bind", json!({ "page": home, "slot": "prefs", "choice": choice(&listed, "prefs", "Kept in Pill"), "mode": "read_write" }));
        let opened = read(client, "view_contract.open", json!({ "page": home, "version": version }));
        let lease = opened["lease"].as_str().unwrap().to_owned();
        let before = read(client, "view_contract.read", json!({ "lease": lease, "slot": "prefs", "op": "list" }));
        assert!(before["data"]["items"].as_array().unwrap().is_empty(), "nothing of another member's: {before}");
        let made = write_op(client, &lease, "prefs", "put", json!({ "id": "theme", "key": "theme", "value": value }), "k", "0");
        assert_eq!(made["ok"], true, "{made}");
        read(client, "view_contract.read", json!({ "lease": lease, "slot": "prefs", "op": "list" }))
    };
    let ana_rows = put(&mut w.ana, json!("dark"));
    let bea_rows = put(&mut w.bea, json!("light"));
    assert_eq!(ana_rows["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(bea_rows["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!((ana_rows["data"]["items"][0]["value"].clone(), bea_rows["data"]["items"][0]["value"].clone()), (json!("dark"), json!("light")), "each member's own");
    // No agent reads a member's own store: its project's is another.
    let none = read(&mut w.worker, "sidebar_page.contract_store_list", json!({ "contract": "storage.kv@1", "project": w.launch }));
    assert!(none["items"].as_array().unwrap().is_empty(), "{none}");
    let _ = (&w.bea_id, &w.vault);
    drop(w);
}

impl Line {
    /// `count` changes of `page`'s slots of this kind (one a slot of one
    /// lease let go): the highest `seq` among them.
    async fn changed_for(&mut self, kind: pill_proto::view_contracts::ViewContractChange, page: &SidebarPageId, count: usize) -> u64 {
        let mut seen = Vec::new();
        while seen.len() < count {
            let seq = self
                .until("a View's slot changed", |frame| match frame {
                    pill_proto::client::FeedFrame::ViewContractChanged(changed) if changed.kind == kind && &changed.page == page => Some(changed.seq),
                    _ => None,
                })
                .await;
            seen.push(seq);
        }
        seen.into_iter().max().unwrap_or_default()
    }
}

/// The hub's private `view_contracts.db`, read beside the hub.
fn private_store(hub: &Hub) -> pill_hub::view_contracts::store::Store {
    pill_hub::view_contracts::store::Store::at(&hub.config.data)
}

fn shelf(scope_key: String, contract: &str, namespace: &str) -> pill_hub::view_contracts::store::Shelf {
    pill_hub::view_contracts::store::Shelf { scope_key, contract: contract.into(), namespace: namespace.into() }
}

/// M-C: a View archived keeps its own kept rows (put back, it serves them
/// again); deleted, its own rows go from every store (its project's
/// instance rows and every member's own), its leases told `unavailable`;
/// every other View's own rows and the project's shared domain rows stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_a_view_purges_its_own_kept_rows_and_archiving_keeps_them() {
    let mut w = world("view-contracts-purge").await;
    let slots = json!([
        { "slot": "prefs", "contract": "storage.kv@1", "mode": "read_write" },
        { "slot": "grid", "contract": "storage.table@1", "mode": "read_write" },
        { "slot": "mine", "contract": "storage.kv@1", "mode": "read_write", "fallback": "member_store" },
        { "slot": "tasks", "contract": "work.items@1", "mode": "read_write" },
    ]);
    let v1 = publish(&mut w.worker, json!({ "slug": "one", "title": "One", "html": VIEW, "contracts": slots }));
    let v2 = publish(&mut w.worker, json!({ "slug": "two", "title": "Two", "html": VIEW_2, "contracts": slots }));
    let h1 = publish(&mut w.ana, json!({ "home": true, "slug": "prefs", "title": "Prefs", "html": VIEW, "contracts": [{ "slot": "prefs", "contract": "storage.kv@1", "mode": "read_write" }] }));
    let token = "a-token-for-anas-laptop";
    w.ana.created("device.pair", json!({ "name": "Ana's laptop", "public_key": pill_hub::keys::digest(token) }));
    let mut line = Line::dial(w.address, token).await;

    let bind_all = |client: &mut Client, page: &SidebarPageId| {
        let listed = read(client, "view_contract.bindings_list", json!({ "page": page }));
        for slot in listed["slots"].as_array().unwrap().iter().map(|s| s["slot"].as_str().unwrap().to_owned()).collect::<Vec<_>>() {
            read(client, "view_contract.bind", json!({ "page": page, "slot": slot, "choice": choice(&listed, &slot, "Kept in Pill"), "mode": "read_write" }));
        }
    };
    let put = |client: &mut Client, lease: &str, slot: &str, op: &str, input: Value| {
        let made = write_op(client, lease, slot, op, input, &format!("k-{slot}-{lease}"), "0");
        assert_eq!(made["ok"], true, "{slot}: {made}");
    };
    for (page, value) in [(&v1, "dark"), (&v2, "light")] {
        bind_all(&mut w.ana, page);
        let version = page_row(&w.hub, page).await.version;
        let l = lease(&mut w.ana, page, version);
        put(&mut w.ana, &l, "prefs", "put", json!({ "id": "theme", "key": "theme", "value": value }));
        put(&mut w.ana, &l, "grid", "patch", json!({ "id": "r1", "cells": { "a": 1, "b": value } }));
        put(&mut w.ana, &l, "mine", "put", json!({ "id": "density", "key": "density", "value": value }));
        read(&mut w.ana, "view_contract.close", json!({ "lease": l }));
    }
    bind_all(&mut w.ana, &h1);
    let hv = page_row(&w.hub, &h1).await.version;
    let lh = lease(&mut w.ana, &h1, hv);
    put(&mut w.ana, &lh, "prefs", "put", json!({ "id": "theme", "key": "theme", "value": "home" }));
    // The project's shared domain rows, kept by its agent.
    read(&mut w.worker, "sidebar_page.contract_store_upsert", json!({ "contract": "work.items@1", "id": "t1", "data": { "title": "Ship", "state": "open" } }));

    let (launch, owner) = (w.launch.clone(), w.owner.clone());
    let agent_rows = |client: &mut Client, contract: &str, page: &SidebarPageId| -> usize {
        read(client, "sidebar_page.contract_store_list", json!({ "contract": contract, "namespace": page.as_str().to_ascii_lowercase() }))["items"].as_array().unwrap().len()
    };
    let store = private_store(&w.hub);
    let member_rows = |page: &SidebarPageId, home: bool| -> usize {
        let scope = if home { format!("member:{owner}") } else { format!("member:{owner}@project:{launch}") };
        store.rows(&shelf(scope, "storage.kv@1", &page.as_str().to_ascii_lowercase()), None, 50).unwrap().0.len()
    };
    let shared_rows = |client: &mut Client| read(client, "sidebar_page.contract_store_list", json!({ "contract": "work.items@1" }))["items"].as_array().unwrap().len();
    for page in [&v1, &v2] {
        assert_eq!((agent_rows(&mut w.worker, "storage.kv@1", page), agent_rows(&mut w.worker, "storage.table@1", page), member_rows(page, false)), (1, 1, 1), "{page} kept");
    }
    assert_eq!((member_rows(&h1, true), shared_rows(&mut w.worker)), (1, 1));

    // Archived, then put back: its leases told `unavailable`, its rows kept,
    // and its bindings serve them again.
    let v1_version = page_row(&w.hub, &v1).await.version;
    let l1 = lease(&mut w.ana, &v1, v1_version);
    command(&mut w.ana, "sidebar_page.archive", json!({ "page": v1 }));
    line.changed_for(pill_proto::view_contracts::ViewContractChange::Unavailable, &v1, 4).await;
    assert_eq!(list(&mut w.ana, &l1, json!({}))["lease_gone"], true);
    command(&mut w.ana, "sidebar_page.unarchive", json!({ "page": v1 }));
    assert_eq!((agent_rows(&mut w.worker, "storage.kv@1", &v1), agent_rows(&mut w.worker, "storage.table@1", &v1), member_rows(&v1, false)), (1, 1, 1), "archive -> unarchive keeps its rows");
    let l1 = lease(&mut w.ana, &v1, v1_version);
    let again = read(&mut w.ana, "view_contract.read", json!({ "lease": l1, "slot": "prefs", "op": "list" }));
    assert_eq!(again["data"]["items"][0]["value"], "dark", "served again once put back: {again}");

    // Deleted: told `unavailable`, its own rows gone from every store.
    command(&mut w.ana, "sidebar_page.delete", json!({ "page": v1 }));
    line.changed_for(pill_proto::view_contracts::ViewContractChange::Unavailable, &v1, 4).await;
    assert_eq!(list(&mut w.ana, &l1, json!({}))["lease_gone"], true);
    command(&mut w.ana, "sidebar_page.delete", json!({ "page": h1 }));
    line.changed_for(pill_proto::view_contracts::ViewContractChange::Unavailable, &h1, 1).await;
    assert_eq!(code(&read(&mut w.ana, "view_contract.read", json!({ "lease": lh, "slot": "prefs", "op": "list" }))), "unavailable");
    assert_eq!((agent_rows(&mut w.worker, "storage.kv@1", &v1), agent_rows(&mut w.worker, "storage.table@1", &v1), member_rows(&v1, false)), (0, 0, 0), "deleted: its own rows purged");
    assert_eq!(member_rows(&h1, true), 0, "a deleted Home View's own rows purged");
    // Every other View's own rows and the project's shared rows stay.
    assert_eq!((agent_rows(&mut w.worker, "storage.kv@1", &v2), agent_rows(&mut w.worker, "storage.table@1", &v2), member_rows(&v2, false)), (1, 1, 1), "View two's rows kept");
    assert_eq!(shared_rows(&mut w.worker), 1, "the project's shared rows kept");
    let v2_version = page_row(&w.hub, &v2).await.version;
    let l2 = lease(&mut w.ana, &v2, v2_version);
    assert_eq!(read(&mut w.ana, "view_contract.read", json!({ "lease": l2, "slot": "prefs", "op": "list" }))["data"]["items"][0]["value"], "light");
    let _ = (&w.bea, &w.bea_id, &w.vault, &w.vault_worker, w.t0);
    drop(w);
}

/// M-D: a View moved `A -> B -> A` so quickly that the record says it is
/// back on `A` before the first move's hook runs: `A`'s bindings are let go
/// all the same and its member's device told `reset`, and a move back
/// brings no grant back. A rename keeps the binding and the lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_quick_move_away_and_back_unbinds_the_sidebar_it_left() {
    let mut w = world("view-contracts-move-back").await;
    let page = publish(&mut w.worker, json!({ "slug": "tasks", "title": "Tasks", "html": VIEW, "contracts": [slot("tasks", "work.items@1", "read_write")] }));
    let version = page_row(&w.hub, &page).await.version;
    let token = "a-token-for-anas-laptop";
    w.ana.created("device.pair", json!({ "name": "Ana's laptop", "public_key": pill_hub::keys::digest(token) }));
    let mut line = Line::dial(w.address, token).await;
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice(&listed, "tasks", "Kept in Pill"), "mode": "read_write" }));
    line.changed_for(pill_proto::view_contracts::ViewContractChange::Reset, &page, 1).await;
    let l = lease(&mut w.ana, &page, version);
    assert_eq!(list(&mut w.ana, &l, json!({}))["ok"], true);
    let key = pill_hub::view_contracts::store::BindingKey { scope_key: format!("project:{}", w.launch), member: w.owner.to_string(), view: page.to_string(), slot: "tasks".into() };
    let store = private_store(&w.hub);
    assert_eq!(store.binding(&key).unwrap().unwrap().generation, 1);

    let contracts = w.hub.way.view_contracts().clone();
    let me = Actor::Member { member: w.owner.clone() };
    let meta = |args: Value| Command::SidebarPageUpdateMeta(serde_json::from_value(args).unwrap());
    // A rename, its hook run: nothing moved, nothing let go.
    let renamed = apply(&w.hub, "rename", me.clone(), meta(json!({ "page": page, "title": "Open tasks" }))).await;
    contracts.after_events(&w.hub.record, Some(w.hub.way.lines()), &renamed.events, w.t0).await;
    assert_eq!(list(&mut w.ana, &l, json!({}))["ok"], true, "a rename keeps the lease");
    assert_eq!(store.binding(&key).unwrap().unwrap().kind, pill_hub::view_contracts::store::ProviderKind::KeptInPill, "a rename keeps the binding");

    // Away to the vault and back, both taken by the record before either
    // move's hook runs: the record says it sits on the launch again.
    let away = apply(&w.hub, "away", me.clone(), meta(json!({ "page": page, "project": w.vault }))).await;
    let back = apply(&w.hub, "back", me, meta(json!({ "page": page, "project": w.launch }))).await;
    assert_eq!(page_row(&w.hub, &page).await.project.as_ref(), Some(&w.launch));
    contracts.after_events(&w.hub.record, Some(w.hub.way.lines()), &away.events, w.t0 + 1).await;
    let reset = line.contract_changed(pill_proto::view_contracts::ViewContractChange::Reset).await;
    assert_eq!((&reset.page, reset.slot.as_str()), (&page, "tasks"));
    let gone = list(&mut w.ana, &l, json!({}));
    assert_eq!((code(&gone), gone["lease_gone"].clone()), ("unavailable", json!(true)), "the lease let go");
    let unbound = store.binding(&key).unwrap().unwrap();
    assert_eq!((unbound.kind, unbound.generation), (pill_hub::view_contracts::store::ProviderKind::Unbound, 2), "the sidebar it left is let go, though it sits there again");
    contracts.after_events(&w.hub.record, Some(w.hub.way.lines()), &back.events, w.t0 + 2).await;
    assert_eq!(store.binding(&key).unwrap().unwrap().generation, 2, "nothing more to let go");
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    assert!(listed["slots"][0]["bound"].is_null(), "a move back brings no grant back: {listed}");
    let l = lease(&mut w.ana, &page, version);
    assert_eq!(code(&list(&mut w.ana, &l, json!({}))), "unavailable");
    let _ = (&w.bea, &w.bea_id, &w.vault_worker);
    drop(w);
}

const STOCK_SLOTS: &[pill_hub::stock_views::ViewContractSlotSpec] =
    &[pill_hub::stock_views::ViewContractSlotSpec { slot: "tasks", contract: "work.items@1", mode: ViewContractMode::ReadWrite, optional: false, fallback: None }];

const STOCK_TASKS: pill_hub::stock_views::StockViewSpec = pill_hub::stock_views::StockViewSpec {
    template_id: "work.tasks",
    template_version: "1.0.0",
    kit: 2,
    title: "Tasks",
    icon: "check-square",
    scope: pill_hub::stock_views::StockViewScope::Project,
    layout: SidebarPageLayout::Wide,
    contracts: STOCK_SLOTS,
    html: VIEW,
    bundle_sha256: "",
    sample_json: "[]",
};

static STOCK_R1: &[pill_hub::stock_views::StockViewSpec] = &[STOCK_TASKS];
static STOCK_R2: &[pill_hub::stock_views::StockViewSpec] = &[pill_hub::stock_views::StockViewSpec { template_version: "1.1.0", html: VIEW_2, ..STOCK_TASKS }];

/// M5: the hub's own publish of a stock View runs the hook every command
/// does: an upgrade of a bound stock View tells its member's device to open
/// again (`reset`) and lets the lease go, so a read on the old lease fails
/// closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_upgrade_of_a_stock_view_lets_its_leases_go_and_tells_the_device() {
    let mut w = world("view-contracts-stock").await;
    assert_eq!(pill_hub::stock_views::validate_stock_views(STOCK_R1), Ok(()));
    assert_eq!(pill_hub::stock_views::validate_stock_views(STOCK_R2), Ok(()));
    let pages_dir = w.hub.config.data.join("sidebar_pages");
    let r1 = pill_hub::sidebar_pages::SidebarPages::new(pages_dir.clone()).with_stock_views(STOCK_R1);
    let contracts = w.hub.way.view_contracts().clone();
    let made = pill_hub::stock_views::publish(&w.hub.record, &r1, &contracts, Some(w.hub.way.lines()), STOCK_TASKS.upsert(Some(w.launch.clone()), "tasks").unwrap()).await.unwrap();
    let page = match &made.output {
        Output::SidebarPage { id, .. } => id.clone(),
        other => panic!("{other:?}"),
    };
    let before = page_row(&w.hub, &page).await;
    assert_eq!(before.origin.as_ref().map(|o| o.state), Some(SidebarPageOriginState::BuiltIn));

    let token = "a-token-for-anas-laptop";
    w.ana.created("device.pair", json!({ "name": "Ana's laptop", "public_key": pill_hub::keys::digest(token) }));
    let mut line = Line::dial(w.address, token).await;
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice(&listed, "tasks", "Kept in Pill"), "mode": "read_write" }));
    line.changed_for(pill_proto::view_contracts::ViewContractChange::Reset, &page, 1).await;
    read(&mut w.worker, "sidebar_page.contract_store_upsert", json!({ "contract": "work.items@1", "id": "t1", "data": { "title": "Ship", "state": "open" } }));
    let l = lease(&mut w.ana, &page, before.version);
    assert_eq!(ids(&list(&mut w.ana, &l, json!({}))), ["t1"]);
    assert_eq!(contracts.lease_count(), 1);

    // The hub's upgrade, straight through `stock_views::publish`.
    let r2 = pill_hub::sidebar_pages::SidebarPages::new(pages_dir).with_stock_views(STOCK_R2);
    pill_hub::stock_views::publish(&w.hub.record, &r2, &contracts, Some(w.hub.way.lines()), STOCK_R2[0].upgrade(page.clone())).await.unwrap();
    let after = page_row(&w.hub, &page).await;
    assert!(after.version > before.version && after.bundle_sha256 != before.bundle_sha256);
    let reset = line.contract_changed(pill_proto::view_contracts::ViewContractChange::Reset).await;
    assert_eq!((&reset.page, reset.slot.as_str()), (&page, "tasks"), "told at once, never on the next read");
    assert_eq!(contracts.lease_count(), 0, "the lease let go");
    let gone = list(&mut w.ana, &l, json!({}));
    assert_eq!((code(&gone), gone["lease_gone"].clone()), ("unavailable", json!(true)), "the old lease fails closed");
    // The new version mounts on its own bundle, its binding to be made again.
    let html = read(&mut w.ana, "sidebar_page.read", json!({ "page": page, "html": true }))["html"].as_str().unwrap().to_owned();
    assert_eq!(html, VIEW_2);
    let _ = (&w.bea, &w.bea_id, &w.vault, &w.vault_worker, w.t0);
    drop(w);
}
