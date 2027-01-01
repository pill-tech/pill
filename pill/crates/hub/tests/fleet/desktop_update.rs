//! The desktop app's own update, told to every screen of the hub it runs, and
//! the owner's restart into it from another device.
//!
//! A real hub and a stand-in for the app's control server
//! (`desktop/src/control.rs`, whose own tests hold it to its side): it holds
//! every request to the token and the `Host` the app would, says where the
//! update stands and answers a restart as it is told to.
//!
//! What is shown: a screen is told as the update moves, and never a word of
//! it once the app is gone or the hub was started again; the restart is a
//! paired device's of the owner's alone; every refusal of the app's is said in
//! words; and one that goes ahead answers the screen that asked, then tells
//! every screen the hub is updating.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{connect_thread, Client, HubProcess, Scratch};
use futures_util::{SinkExt, StreamExt};
use pill_hub::desktop_control::Access;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::client::{Bye, ByeWhy, ClientFrame, FeedFrame};
use pill_proto::fleet::{DesktopUpdatePhase, DesktopUpdateState, HubDesktopUpdate};
use pill_proto::{Actor, AnyRow, Change, Command, IdGen, Member, MemberId, MemberRole, Revision, ThreadId, Workspace, WORKSPACE_KEY};
use pill_sync::codec::{decode, encode, Packing};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

const TOKEN: &str = "5f1d0c8e9a7b6c5d4e3f2a1b0c9d8e7f5f1d0c8e9a7b6c5d4e3f2a1b0c9d8e7f";
const SOON: Duration = Duration::from_secs(20);
/// What the owner alone asks of the app, from a device of his.
const PRESSES: [&str; 3] = ["fleet.desktop_restart", "fleet.desktop_update", "fleet.desktop_cancel_restart"];

fn stands(phase: &str, more: Value) -> Value {
    let mut said = json!({
        "phase": phase, "running_version": "1.0.2", "available_version": "1.0.3", "release_notes": "Calmer mornings", "downloaded_bytes": null,
        "total_bytes": 300, "install_mode": "self_update", "can_restart": phase == "ready", "unproven": false, "held": false, "held_reason": null,
        "fault": null, "manual_url": null, "updated_at_ms": 7,
    });
    said.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
    said
}

/// The desktop app's control server, stood in for.
struct App {
    port: u16,
    says: watch::Sender<Value>,
    /// What it is asked is answered with; with `200` a restart goes to `restarting` first.
    restart: Arc<Mutex<(u16, Value)>>,
    /// What else it was asked, in order: the path's end and what was asked.
    heard: Arc<Mutex<Vec<(String, Value)>>>,
    asked: Arc<AtomicUsize>,
    serving: tokio::task::JoinHandle<()>,
}

impl App {
    async fn open(first: Value) -> App {
        App::open_on(0, first).await
    }

    async fn open_on(port: u16, first: Value) -> App {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let says = watch::channel(first).0;
        let restart = Arc::new(Mutex::new((200, json!({ "ok": true, "version": "1.0.3" }))));
        let asked = Arc::new(AtomicUsize::new(0));
        let heard: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let serving = tokio::spawn({
            let (says, restart, asked, heard) = (says.clone(), restart.clone(), asked.clone(), heard.clone());
            async move {
                // Dropped with it: every line it has open ends as the app does.
                let mut lines = tokio::task::JoinSet::new();
                loop {
                    let (socket, _) = listener.accept().await.unwrap();
                    lines.spawn(App::answer(socket, port, says.clone(), restart.clone(), asked.clone(), heard.clone()));
                }
            }
        });
        App { port, says, restart, asked, heard, serving }
    }

    async fn answer(mut socket: tokio::net::TcpStream, port: u16, says: watch::Sender<Value>, restart: Arc<Mutex<(u16, Value)>>, asked: Arc<AtomicUsize>, heard: Arc<Mutex<Vec<(String, Value)>>>) {
        let mut head = Vec::new();
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let mut chunk = [0u8; 512];
            match socket.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => head.extend_from_slice(&chunk[..n]),
            }
        }
        let head = String::from_utf8(head).unwrap();
        assert!(head.contains(&format!("\r\nHost: 127.0.0.1:{port}\r\n")), "{head}");
        assert!(head.contains(&format!("\r\nAuthorization: Bearer {TOKEN}\r\n")), "the token it was given");
        assert!(!head.to_lowercase().contains("\r\norigin:"), "{head}");
        if head.starts_with("GET /updater/events ") {
            let mut says = says.subscribe();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\n\r\n").await.unwrap();
            loop {
                let line = format!("{}\n\n", *says.borrow_and_update());
                if socket.write_all(line.as_bytes()).await.is_err() || says.changed().await.is_err() {
                    return;
                }
            }
        }
        let path = head.strip_prefix("POST /updater/").unwrap_or_else(|| panic!("{head}")).split(' ').next().unwrap().to_owned();
        if path != "restart" {
            // What it does then, as the app would.
            let asks = head.split_once("\r\n\r\n").map(|(_, asks)| asks).filter(|asks| !asks.is_empty());
            let asks = asks.map_or(Value::Null, |asks| serde_json::from_str(asks).unwrap());
            heard.lock().unwrap().push((path.clone(), asks.clone()));
            let (status, body) = restart.lock().unwrap().clone();
            // Asked, and gone without a word.
            if status == 0 {
                return;
            }
            if status == 200 {
                match path.as_str() {
                    "download" if asks["auto_restart"] == true => drop(says.send_replace(stands("ready", json!({ "restart_at": 1_900_000_030_000_i64 })))),
                    "download" => drop(says.send_replace(stands("ready", json!({})))),
                    "schedule_restart" => drop(says.send_replace(stands("ready", json!({ "restart_at": 1_900_000_030_000_i64, "restart_auto": asks["auto"] })))),
                    "cancel_restart" => drop(says.send_replace(stands("ready", json!({})))),
                    other => panic!("asked {other}"),
                }
            }
            let body = body.to_string();
            let _ = socket.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await;
            return;
        }
        asked.fetch_add(1, Ordering::SeqCst);
        let (status, body) = restart.lock().unwrap().clone();
        if status == 200 {
            says.send_replace(stands("restarting", json!({})));
        }
        let body = body.to_string();
        let _ = socket.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await;
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    async fn quit(self) {
        self.serving.abort();
        let _ = self.serving.await;
    }
}

/// A screen of a paired device, and where it was last told the update stands.
struct Screen {
    line: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    /// None: no workspace row yet.
    told: Option<Option<DesktopUpdateState>>,
    sent: u32,
}

impl Screen {
    async fn on(address: &str, token: &str) -> Screen {
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut screen = Screen { line, told: None, sent: 0 };
        screen.say(json!({ "t": "hello", "token": token })).await;
        screen
    }

    async fn say(&mut self, frame: Value) {
        let frame: ClientFrame = serde_json::from_value(frame).expect("a client's frame");
        self.line.send(Message::Binary(encode(&frame, Packing::default()).to_vec())).await.expect("sent");
    }

    /// The next frame, a workspace row in it noted.
    async fn next(&mut self, what: &str) -> FeedFrame {
        loop {
            let frame = match tokio::time::timeout(SOON, self.line.next()).await.unwrap_or_else(|_| panic!("no {what} in time; last told {:?}", self.told)) {
                Some(Ok(Message::Binary(bytes))) => decode::<FeedFrame>(&bytes, 64 << 20).expect("a feed frame"),
                Some(Ok(Message::Close(_)) | Err(_)) | None => panic!("the line closed waiting for {what}"),
                Some(Ok(_)) => continue,
            };
            if let FeedFrame::Rows(rows) = &frame {
                for change in &rows.changes {
                    if let Change::Put { row: AnyRow::Workspace(workspace) } = change {
                        self.told = Some(workspace.desktop_update.clone());
                    }
                }
            }
            return frame;
        }
    }

    /// Reads on until it was told the update stands so: soon, however much else it is told.
    async fn until(&mut self, what: &str, so: impl Fn(Option<&DesktopUpdateState>) -> bool) {
        let by = tokio::time::Instant::now() + SOON;
        while !self.told.as_ref().is_some_and(|told| so(told.as_ref())) {
            assert!(tokio::time::Instant::now() < by, "never told {what}; last told {:?}", self.told);
            self.next(what).await;
        }
    }

    async fn phase(&mut self, phase: DesktopUpdatePhase) {
        self.until(&format!("{phase:?}"), |now| now.is_some_and(|now| now.phase == phase)).await;
    }

    async fn cmd(&mut self, name: &str) -> Result<(), String> {
        self.sent += 1;
        let id = format!("screen-{}-{}", common::now_ms(), self.sent);
        self.say(json!({ "t": "cmd", "id": id, "name": name, "args": {} })).await;
        loop {
            match self.next(name).await {
                FeedFrame::Done(done) if done.id == id => return Ok(()),
                FeedFrame::Refused(refused) if refused.id == id => return Err(serde_json::to_string(&refused).unwrap()),
                FeedFrame::Bye(bye) => panic!("told goodbye before the answer: {bye:?}"),
                _ => {}
            }
        }
    }

    async fn bye(&mut self) -> Bye {
        loop {
            if let FeedFrame::Bye(bye) = self.next("goodbye").await {
                return bye;
            }
        }
    }
}

/// A hub `app` runs, with a phone paired: its feed's address and the phone's token.
async fn hub_of(scratch: &Scratch, app: Option<&App>, before: impl FnOnce(&Config)) -> (Hub, MemberId, String, String) {
    let (hub, owner) = hub_alone(scratch, app, before).await;
    let (address, token) = paired(scratch, &hub, &owner);
    (hub, owner, address, token)
}

/// A phone paired with `hub`: its feed's address and the phone's token.
fn paired(scratch: &Scratch, hub: &Hub, owner: &MemberId) -> (String, String) {
    let token = "a-token-of-his-phone".to_owned();
    // The first device: the local key may put its token in.
    owner_of(hub, owner).done("device.pair", json!({ "name": "A phone", "public_key": pill_hub::keys::digest(&token) }));
    let address = std::fs::read_to_string(scratch.dir.join("hub").join(pill_hub::CLIENTS_ADDRESS_FILE)).expect("the feed's address").trim().to_owned();
    (address, token)
}

/// A hub `app` runs, no device paired with it yet.
async fn hub_alone(scratch: &Scratch, app: Option<&App>, before: impl FnOnce(&Config)) -> (Hub, MemberId) {
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.clients = Some("127.0.0.1:0".into());
    config.desktop_control = app.map(|app| Access::new(&app.url(), TOKEN).unwrap());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    before(&config);
    let hub = Hub::start(config, clock).await.unwrap();
    (hub, owner)
}

fn owner_of(hub: &Hub, member: &MemberId) -> Client {
    Client::connect(&hub.config.socket, json!({ "kind": "member", "member": member.to_string(), "key": hub.keys.local_key() }))
}

async fn kept(hub: &Hub) -> Option<DesktopUpdateState> {
    hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().desktop_update
}

/// Every screen is told as the update moves, a download's progress live in
/// what is read and never written; and once the app is gone, nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_screen_is_told_where_the_desktop_apps_update_stands() {
    let scratch = Scratch::new("desktop-told");
    let app = App::open(stands("idle", json!({ "available_version": null }))).await;
    let (hub, owner, address, token) = hub_of(&scratch, Some(&app), |_| {}).await;
    let mut phone = Screen::on(&address, &token).await;
    phone.until("nothing", |now| now.is_none()).await;

    app.says.send_replace(stands("downloading", json!({ "downloaded_bytes": 10 })));
    phone.phase(DesktopUpdatePhase::Downloading).await;
    // Bytes alone write nothing; a read has them as they are.
    let rev = hub.record.revision();
    app.says.send_replace(stands("downloading", json!({ "downloaded_bytes": 250, "updated_at_ms": 8 })));
    let mut member = owner_of(&hub, &owner);
    common::wait("the bytes that came", SOON, || {
        let status = member.get("read", json!({ "name": "fleet.status", "args": {} }));
        (status["desktop_update"]["downloaded_bytes"] == 250).then_some(())
    });
    assert_eq!(hub.record.revision(), rev, "a download's bytes write nothing");
    let row = member.get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }));
    assert_eq!(row["row"]["desktop_update"]["downloaded_bytes"], 250, "{row}");

    app.says.send_replace(stands("ready", json!({})));
    phone.phase(DesktopUpdatePhase::Ready).await;
    let now = phone.told.clone().flatten().unwrap();
    assert_eq!((now.available_version.as_deref(), now.can_restart, now.release_notes.as_deref()), (Some("1.0.3"), true, Some("Calmer mornings")));
    app.says.send_replace(stands("ready", json!({ "can_restart": false, "unproven": true })));
    phone.until("settling", |now| now.is_some_and(|now| now.unproven && !now.can_restart)).await;

    // The app gone: nothing is said of its update, to a screen there or one that comes.
    app.quit().await;
    phone.until("nothing", |now| now.is_none()).await;
    let mut late = Screen::on(&address, &token).await;
    late.until("nothing", |now| now.is_none()).await;
    assert_eq!(kept(&hub).await, None);
    drop((phone, late));
    hub.stop().await;
}

/// What a run of the hub before this one left in the record is told to
/// nobody, not in the first rows a screen is sent: neither where no app says
/// anything, nor before one does. And an app that stands where it stood is
/// heard of all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_kept_from_before_is_ever_told() {
    let left: DesktopUpdateState = serde_json::from_value(stands("ready", json!({}))).unwrap();
    let leave = |config: &Config| {
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        let body: String = db.query_row("SELECT body FROM r_workspace", [], |row| row.get(0)).unwrap();
        let mut body: Value = serde_json::from_str(&body).unwrap();
        body["desktop_update"] = serde_json::to_value(&left).unwrap();
        db.execute("UPDATE r_workspace SET body = ?1", [body.to_string()]).unwrap();
    };

    let scratch = Scratch::new("desktop-left-server");
    let (hub, owner, address, token) = hub_of(&scratch, None, leave).await;
    let mut phone = Screen::on(&address, &token).await;
    while phone.told.is_none() {
        phone.next("the workspace").await;
    }
    assert_eq!(phone.told, Some(None), "the first it is told");
    assert!(owner_of(&hub, &owner).get("row", json!({ "kind": "workspace", "id": WORKSPACE_KEY }))["row"].get("desktop_update").is_none());
    for _ in 0..400 {
        if kept(&hub).await.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(kept(&hub).await, None, "and let go of");
    drop(phone);
    hub.stop().await;

    let scratch = Scratch::new("desktop-left-app");
    let app = App::open(stands("ready", json!({}))).await;
    let (hub, _, address, token) = hub_of(&scratch, Some(&app), leave).await;
    Screen::on(&address, &token).await.phase(DesktopUpdatePhase::Ready).await;
    hub.stop().await;
    app.quit().await;
}

/// A hub killed while an update waited, started again by itself: silent of
/// it until its app says so again. And the app's address and token are no
/// program's the hub starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_again_waits_for_its_app_to_say() {
    let scratch = Scratch::new("desktop-again");
    let app = App::open(stands("ready", json!({}))).await;
    let port = app.port;
    let env = [
        ("PILL_HUB_CLIENTS", "127.0.0.1:0"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_TAILSCALE_URL", "off"), ("PILL_HUB_DESKTOP_MANAGED", "1"),
        ("PILL_DESKTOP_CONTROL_URL", &app.url()), ("PILL_DESKTOP_CONTROL_TOKEN", TOKEN),
    ];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let token = hub.cli(&["device", "A phone"])["token"].as_str().unwrap().to_owned();
    let address = |hub: &HubProcess| hub.client().get("status", json!({}))["clients_address"].as_str().unwrap().to_owned();
    Screen::on(&address(&hub), &token).await.phase(DesktopUpdatePhase::Ready).await;
    assert_eq!(hub.client().get("read", json!({ "name": "fleet.status", "args": {} }))["desktop_managed"], true);

    hub.kill();
    app.quit().await;
    hub.start_again();
    let mut phone = Screen::on(&address(&hub), &token).await;
    while phone.told.is_none() {
        phone.next("the workspace").await;
    }
    assert_eq!(phone.told, Some(None));
    let app = App::open_on(port, stands("ready", json!({}))).await;
    phone.phase(DesktopUpdatePhase::Ready).await;
    assert!(!hub.log_text().contains(TOKEN));
    hub.stop();
    app.quit().await;
}

/// The restart, the update and its cancel are the owner's alone, from a paired device of his: not a
/// thread's, which is asked of nobody either, not another member's, not the
/// local key's; and no hub without a desktop app has one to do.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_owner_restarts_the_desktop_app() {
    let scratch = Scratch::new("desktop-owner");
    let app = App::open(stands("ready", json!({}))).await;
    let (hub, owner) = hub_alone(&scratch, Some(&app), |_| {}).await;
    // The harness is added first: with a device paired, the local key adds none.
    let mut local = owner_of(&hub, &owner);
    local.harness("a-harness");
    let thread = ThreadId::parse(&local.created("thread.create", json!({ "title": "Tidy up", "harness": "a-harness" }))).unwrap();
    let (address, token) = paired(&scratch, &hub, &owner);
    let mut phone = Screen::on(&address, &token).await;
    phone.phase(DesktopUpdatePhase::Ready).await;

    // Another member's, on a hub whose key alone is no bar yet: no device is paired.
    let alone = Scratch::new("desktop-other");
    let bea: MemberId = IdGen::new().id(2);
    let (others, _) = hub_alone(&alone, Some(&app), |config| {
        let row = Member { id: bea.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![bea.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    })
    .await;
    for name in PRESSES {
        let refused = owner_of(&others, &bea).cmd(name, json!({})).expect_err("another member's");
        assert!(refused.to_string().contains("only the workspace's owner"), "{name}: {refused}");
    }
    others.stop().await;

    let asks = local.get("rows", json!({ "kind": "ask" }));
    for name in PRESSES {
        let refused = local.cmd(name, json!({})).expect_err("the local key's");
        assert!(refused.to_string().contains("a device is already paired"), "{name}: {refused}");
        let refused = connect_thread(&hub, &thread, 1_900_000_000_000).cmd(name, json!({})).expect_err("a thread's");
        assert!(refused.to_string().contains(&format!("`{}` is not one of this thread's tools", name.replace('.', "_"))), "{name}: {refused}");
    }
    // Nor past its tools: a demo's seat speaks as the thread straight to the hub's commands.
    std::env::set_var("PILL_HUB_DEMO_SEATS", "1");
    for name in PRESSES {
        let refused = Client::connect(&hub.config.socket, json!({ "kind": "seat", "thread": thread.to_string(), "key": hub.keys.local_key() })).cmd(name, json!({})).expect_err("a thread's seat");
        assert_eq!(refused["rejected"]["why"], "members_only", "{name}: {refused}");
    }
    assert_eq!(local.get("rows", json!({ "kind": "ask" })), asks, "nor is he asked");
    // The record never does it by itself.
    for (n, command) in [Command::FleetDesktopRestart(Default::default()), Command::FleetDesktopUpdate(Default::default()), Command::FleetDesktopCancelRestart(Default::default())].into_iter().enumerate() {
        let own = pill_proto::Envelope::new(format!("by-the-record-{n}"), Actor::Member { member: owner.clone() }, command);
        assert!(hub.record.apply(own).await.is_err());
    }
    // Nor does anyone but the hub say where the update stands.
    let said = local.cmd("hub.desktop_update", serde_json::to_value(HubDesktopUpdate { update: None }).unwrap()).expect_err("the hub's own");
    assert_eq!(said["rejected"]["why"], "hub_only", "{said}");
    assert_eq!((app.asked.load(Ordering::SeqCst), app.heard.lock().unwrap().len()), (0, 0), "the app was asked nothing");

    // Why it does not go, each in its own words; the app is as it was, and so is the line.
    for (code, words) in [
        ("settling", "still settling"),
        ("busy", "already under way"),
        ("held", "being moved"),
        ("not_ready", "no update is ready"),
        ("unsupported", "does not install its own updates"),
        ("verify_failed", "could not be verified"),
    ] {
        *app.restart.lock().unwrap() = (409, json!({ "ok": false, "code": code, "error": "x" }));
        let why = phone.cmd("fleet.desktop_restart").await.expect_err(code);
        assert!(why.contains(words) && why.contains("invalid"), "{code}: {why}");
    }
    app.quit().await;
    let why = phone.cmd("fleet.desktop_restart").await.expect_err("nobody to ask");
    assert!(why.contains("did not answer"), "{why}");
    drop(phone);
    hub.stop().await;

    let scratch = Scratch::new("desktop-none");
    let (hub, _, address, token) = hub_of(&scratch, None, |_| {}).await;
    let mut phone = Screen::on(&address, &token).await;
    for name in PRESSES {
        let why = phone.cmd(name).await.expect_err("no desktop app");
        assert!(why.contains("not run by the desktop app"), "{name}: {why}");
    }
    drop(phone);
    hub.stop().await;
}

/// The owner restarts it from his phone: the phone is answered, then every
/// screen is told the hub is updating, and to what.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_from_a_phone_tells_every_screen_the_hub_is_updating() {
    let scratch = Scratch::new("desktop-restart");
    let app = App::open(stands("ready", json!({}))).await;
    let (hub, _, address, token) = hub_of(&scratch, Some(&app), |_| {}).await;
    let (mut phone, mut other) = (Screen::on(&address, &token).await, Screen::on(&address, &token).await);
    phone.phase(DesktopUpdatePhase::Ready).await;
    other.phase(DesktopUpdatePhase::Ready).await;
    phone.cmd("fleet.desktop_restart").await.expect("done, and said so before the line ends");
    for screen in [&mut phone, &mut other] {
        let bye = screen.bye().await;
        assert_eq!((bye.why, bye.to.as_deref()), (ByeWhy::Updating, Some("1.0.3")), "{}", bye.reason);
    }
    assert_eq!(app.asked.load(Ordering::SeqCst), 1);
    hub.stop().await;
    app.quit().await;
}

/// The owner updates it from his phone: it comes and counts down to a restart,
/// which every screen is told the moment of, and which any of his calls off. A
/// restart to come is no write of its own each second.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_update_from_a_phone_counts_down_on_every_screen_until_it_is_called_off() {
    let scratch = Scratch::new("desktop-update");
    let app = App::open(stands("available", json!({ "can_restart": false }))).await;
    let (hub, _, address, token) = hub_of(&scratch, Some(&app), |_| {}).await;
    let (mut phone, mut other) = (Screen::on(&address, &token).await, Screen::on(&address, &token).await);
    phone.phase(DesktopUpdatePhase::Available).await;
    phone.cmd("fleet.desktop_update").await.expect("taken");
    for screen in [&mut phone, &mut other] {
        screen.until("the countdown", |now| now.is_some_and(|now| now.restart_at == Some(1_900_000_030_000))).await;
    }
    let rev = hub.record.revision();
    app.says.send_replace(stands("ready", json!({ "restart_at": 1_900_000_030_000_i64, "updated_at_ms": 9 })));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(hub.record.revision(), rev, "said again, it writes nothing");
    other.cmd("fleet.desktop_cancel_restart").await.expect("called off");
    for screen in [&mut phone, &mut other] {
        screen.until("no countdown", |now| now.is_some_and(|now| now.phase == DesktopUpdatePhase::Ready && now.restart_at.is_none())).await;
    }
    assert_eq!(*app.heard.lock().unwrap(), [("download".to_owned(), json!({ "auto_restart": true })), ("cancel_restart".to_owned(), Value::Null)]);
    for (code, words) in [("no_update", "there is no update to download"), ("busy", "already under way"), ("unsupported", "does not install its own updates")] {
        *app.restart.lock().unwrap() = (409, json!({ "ok": false, "code": code, "error": "x" }));
        let why = phone.cmd("fleet.desktop_update").await.expect_err(code);
        assert!(why.contains(words) && why.contains("Not updated"), "{code}: {why}");
    }
    assert_eq!(app.asked.load(Ordering::SeqCst), 0, "no restart was asked for");
    drop((phone, other));
    hub.stop().await;
    app.quit().await;
}

/// Auto-update takes what the app found and has it count down, once; turned
/// off meanwhile, it takes that back. Off, with downloads alone ahead of time,
/// it has the app download, with no window of it open to ask, and no more: what
/// is ready waits for a person.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn auto_update_restarts_the_desktop_app_only_while_it_is_on() {
    let scratch = Scratch::new("desktop-auto");
    let app = App::open(stands("ready", json!({}))).await;
    let (hub, owner, address, token) = hub_of(&scratch, Some(&app), |_| {}).await;
    let mut phone = Screen::on(&address, &token).await;
    phone.phase(DesktopUpdatePhase::Ready).await;
    let mut member = owner_of(&hub, &owner);
    member.done("workspace.set_auto_update", json!({ "auto_update": "off", "auto_download": true }));
    app.says.send_replace(stands("available", json!({ "can_restart": false })));
    // Taken at once: a screen may never be told it was there to take.
    common::wait("the download", SOON, || (!app.heard.lock().unwrap().is_empty()).then_some(()));
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(*app.heard.lock().unwrap(), [("download".to_owned(), json!({ "auto_restart": false }))], "had ahead of time alone, it waits");
    assert!(kept(&hub).await.is_some_and(|now| now.phase == DesktopUpdatePhase::Ready && now.restart_at.is_none()));

    member.done("workspace.set_auto_update", json!({ "auto_update": "all" }));
    phone.until("the countdown", |now| now.is_some_and(|now| now.restart_at.is_some() && now.restart_auto)).await;
    let began = [("download".to_owned(), json!({ "auto_restart": false })), ("schedule_restart".to_owned(), json!({ "delay_ms": 30_000, "auto": true }))];
    assert_eq!(*app.heard.lock().unwrap(), began);
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(app.heard.lock().unwrap().len(), 2, "each asked once");
    member.done("workspace.set_auto_update", json!({ "auto_update": "off" }));
    phone.until("no countdown", |now| now.is_some_and(|now| now.restart_at.is_none())).await;
    assert_eq!(app.heard.lock().unwrap()[2], ("cancel_restart".to_owned(), json!({ "auto": true })));
    drop(phone);
    hub.stop().await;
    app.quit().await;
}

/// What auto-update takes back is asked for until the app says it did: an app
/// that does not answer once is not left to restart over what may not stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_countdown_not_taken_back_is_asked_for_again() {
    let scratch = Scratch::new("desktop-take-back");
    let app = App::open(stands("ready", json!({}))).await;
    let (hub, owner, address, token) = hub_of(&scratch, Some(&app), |_| {}).await;
    let mut phone = Screen::on(&address, &token).await;
    let mut member = owner_of(&hub, &owner);
    member.done("workspace.set_auto_update", json!({ "auto_update": "all" }));
    phone.until("the countdown", |now| now.is_some_and(|now| now.restart_at.is_some())).await;
    let answers = app.restart.lock().unwrap().clone();
    *app.restart.lock().unwrap() = (0, json!({}));
    member.done("workspace.set_auto_update", json!({ "auto_update": "off" }));
    let takes_back = || app.heard.lock().unwrap().iter().filter(|(path, asks)| path == "cancel_restart" && *asks == json!({ "auto": true })).count();
    common::wait("asked again", SOON, || (takes_back() >= 2).then_some(()));
    *app.restart.lock().unwrap() = answers;
    phone.until("no countdown", |now| now.is_some_and(|now| now.restart_at.is_none())).await;
    let asked = takes_back();
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(takes_back(), asked, "taken back, it is asked no more");
    drop(phone);
    hub.stop().await;
    app.quit().await;
}

/// A hub started while the app counts down goes by the app's word of whose
/// countdown it is: auto-update's it takes back where it may not restart now,
/// a person's it leaves alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_during_a_countdown_knows_whose_it_is() {
    let scratch = Scratch::new("desktop-take-back-late");
    let counting = |auto: bool| stands("ready", json!({ "restart_at": 1_900_000_030_000_i64, "restart_auto": auto }));
    let app = App::open(counting(false)).await;
    // Busy with a press of Restart: asked again only a while later.
    let answers = app.restart.lock().unwrap().clone();
    *app.restart.lock().unwrap() = (409, json!({ "ok": false, "code": "busy", "error": "x" }));
    let (hub, _, address, token) = hub_of(&scratch, Some(&app), |_| {}).await;
    let mut phone = Screen::on(&address, &token).await;
    phone.until("the countdown", |now| now.is_some_and(|now| now.restart_at.is_some())).await;
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert!(app.heard.lock().unwrap().is_empty(), "a person's own");
    app.says.send_replace(counting(true));
    common::wait("asked", SOON, || (!app.heard.lock().unwrap().is_empty()).then_some(()));
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(*app.heard.lock().unwrap(), [("cancel_restart".to_owned(), json!({ "auto": true }))]);
    *app.restart.lock().unwrap() = answers;
    phone.until("no countdown", |now| now.is_some_and(|now| now.restart_at.is_none())).await;
    drop(phone);
    hub.stop().await;
    app.quit().await;
}

/// Restarted on its own computer, every other screen is told the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_on_the_computer_itself_tells_every_screen_too() {
    let scratch = Scratch::new("desktop-restart-there");
    let app = App::open(stands("ready", json!({}))).await;
    let (hub, _, address, token) = hub_of(&scratch, Some(&app), |_| {}).await;
    let mut phone = Screen::on(&address, &token).await;
    phone.phase(DesktopUpdatePhase::Ready).await;
    app.says.send_replace(stands("restarting", json!({})));
    let bye = phone.bye().await;
    assert_eq!((bye.why, bye.to.as_deref()), (ByeWhy::Updating, Some("1.0.3")));
    assert_eq!(app.asked.load(Ordering::SeqCst), 0);
    hub.stop().await;
    app.quit().await;
}
