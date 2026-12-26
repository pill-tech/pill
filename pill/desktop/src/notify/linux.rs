//! Linux: the freedesktop notification service over one persistent
//! session-bus connection for notifications, and logind and the screensaver
//! (each on a connection of its own) for the screen's lock and sleep.
//!
//! The notification connection is made once and kept (made again if the bus
//! goes). Before anything is shown on it, it subscribes to `ActionInvoked`
//! and `NotificationClosed` from the service's owner alone, and to the
//! service changing owner; one task hears each for the connection's life: no
//! connection or thread per notification, and no signal missed between a
//! show and its subscription. Every call has a time limit, and `live` (what
//! is on screen) is never locked across one. A new connection, or a service
//! that went away (a crash, `--replace`), forgets what the old one showed:
//! its ids mean nothing to the next.
//!
//! A show is entered in `live` before anything is awaited, and is sent only
//! if it is still its key's newest once the connection is there, so a
//! dismissal or a newer show that comes in the meantime wins.
//!
//! Presence degrades quietly: without a system bus or logind, or without a
//! screensaver on the session bus, that source is simply never on.
//!
//! The backend reaches the app through `Host`, so the smoke test at the end
//! drives it over a real session bus without a window.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use futures_util::StreamExt;
use tauri::{AppHandle, Manager, Runtime};
use zbus::message::Type as MessageType;
use zbus::{Connection, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant, Variant};

use super::live::{LinuxLive, Signal};
use super::presence::Source;
use super::{after_request, lock, permission_for, presence_change, tapped, xdg_body, Backend, Notice, Notifier, Permission, Tap};

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const DBUS: &str = "org.freedesktop.DBus";

const LOGIN1: &str = "org.freedesktop.login1";
const LOGIN1_PATH: &str = "/org/freedesktop/login1";
const LOGIN1_MANAGER: &str = "org.freedesktop.login1.Manager";
const LOGIN1_SESSION: &str = "org.freedesktop.login1.Session";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const SCREENSAVER: &str = "org.freedesktop.ScreenSaver";
const GNOME_SCREENSAVER: &str = "org.gnome.ScreenSaver";

/// A notification shown, changed or closed.
const CALL: Duration = Duration::from_secs(5);
/// Connecting, and asking what the server or logind is.
const PROBE: Duration = Duration::from_secs(3);
/// Between tries to hear presence again once a bus went.
const RETRY: Duration = Duration::from_secs(10);
const RETRIES: u32 = 5;

#[derive(Default)]
pub struct State {
    /// The one session-bus connection notifications go over.
    bus: tokio::sync::Mutex<Option<Connection>>,
    live: Mutex<LinuxLive>,
    /// Whether the server reads the body as markup; `None` until it said.
    markup: Mutex<Option<bool>>,
}

/// What the backend needs of the app: its state, and where taps and
/// presence go.
pub trait Host: Clone + Send + Sync + 'static {
    fn notify_state(&self) -> &State;
    fn tap(&self, tap: Tap);
    fn presence(&self, source: Source, on: bool);
}

impl<R: Runtime> Host for AppHandle<R> {
    fn notify_state(&self) -> &State {
        &<Self as Manager<R>>::state::<Notifier>(self).inner().os
    }

    fn tap(&self, tap: Tap) {
        tapped(self, tap);
    }

    fn presence(&self, source: Source, on: bool) {
        presence_change(self, source, on);
    }
}

fn live<H: Host>(host: &H) -> MutexGuard<'_, LinuxLive> {
    lock(&host.notify_state().live)
}

/// What the old server showed means nothing to a new one (or to the same one
/// on a new connection): its ids, its signals and its capabilities go.
fn forget_server<H: Host>(host: &H) {
    live(host).reset_server();
    *lock(&host.notify_state().markup) = None;
}

/// `work`, or an error once `limit` has passed.
async fn within<T, E: std::fmt::Display>(limit: Duration, work: impl Future<Output = Result<T, E>>) -> Result<T, String> {
    match tokio::time::timeout(limit, work).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err("no answer in time".into()),
    }
}

/// A method call, its reply read as `T`, within `limit`.
async fn call<T, B>(conn: &Connection, limit: Duration, destination: &str, path: &str, interface: &str, method: &str, body: &B) -> Result<T, String>
where
    T: serde::de::DeserializeOwned + zbus::Type,
    B: serde::Serialize + zbus::DynamicType,
{
    within(limit, async {
        let reply: Message = conn.call_method(Some(destination), path, Some(interface), method, body).await?;
        reply.body().deserialize::<T>()
    })
    .await
}

/// A stream of the signals `rule` matches, subscribed (AddMatch answered)
/// when it returns.
async fn subscribe(conn: &Connection, rule: Result<MatchRule<'_>, zbus::Error>) -> Result<MessageStream, String> {
    let rule = rule.map_err(|e| e.to_string())?;
    within(CALL, MessageStream::for_match_rule(rule, conn, None)).await
}

pub fn init<H: Host>(host: &H) {
    let watcher = host.clone();
    tauri::async_runtime::spawn(async move { keep_hearing(&watcher, logind).await });
    let watcher = host.clone();
    tauri::async_runtime::spawn(async move { keep_hearing(&watcher, screensaver).await });
}

/// The session-bus connection notifications go over, made (and subscribed)
/// if there is none or the one there was has closed.
async fn connection<H: Host>(host: &H) -> Result<Connection, String> {
    let mut bus = host.notify_state().bus.lock().await;
    if let Some(conn) = bus.as_ref().filter(|c| !c.is_closed()) {
        return Ok(conn.clone());
    }
    *bus = None;
    let conn = within(PROBE, Connection::session()).await.map_err(|e| format!("the session bus: {e}"))?;
    // From the service's owner alone: no other peer can click for it.
    let signals = MatchRule::builder().msg_type(MessageType::Signal).sender(NOTIFICATIONS).interface(NOTIFICATIONS).path(NOTIFICATIONS_PATH).build();
    let signals = subscribe(&conn, signals).await.map_err(|e| format!("the notification signals: {e}"))?;
    let owners = MatchRule::builder().msg_type(MessageType::Signal).sender(DBUS).interface(DBUS).member("NameOwnerChanged").arg(0, NOTIFICATIONS).build();
    let owners = subscribe(&conn, owners).await.map_err(|e| format!("the notification service's owner: {e}"))?;
    forget_server(host);
    tauri::async_runtime::spawn(hear_notifications(host.clone(), signals));
    tauri::async_runtime::spawn(hear_owner(host.clone(), owners));
    *bus = Some(conn.clone());
    Ok(conn)
}

/// Clicks and closes, for the connection's life.
async fn hear_notifications<H: Host>(host: H, signals: MessageStream) {
    let mut signals = std::pin::pin!(signals);
    while let Some(message) = signals.next().await {
        let Ok(message) = message else { continue };
        let signal = {
            let header = message.header();
            match header.member().map(|m| m.as_str()) {
                Some("ActionInvoked") => message.body().deserialize::<(u32, String)>().ok().map(|(xdg_id, action)| Signal::Action { xdg_id, action }),
                Some("NotificationClosed") => message.body().deserialize::<(u32, u32)>().ok().map(|(xdg_id, _reason)| Signal::Closed { xdg_id }),
                _ => None,
            }
        };
        let Some(signal) = signal else { continue };
        let tap = live(&host).signal(signal);
        if let Some(tap) = tap {
            host.tap(tap);
        }
    }
}

/// The service went away (or another took its place): forget the old one.
async fn hear_owner<H: Host>(host: H, owners: MessageStream) {
    let mut owners = std::pin::pin!(owners);
    while let Some(message) = owners.next().await {
        let Ok(message) = message else { continue };
        // (name, old owner, new owner). A service appearing where there was
        // none (activated by the first Notify) has nothing to forget.
        if let Ok((_, old, _)) = message.body().deserialize::<(String, String, String)>() {
            if !old.is_empty() {
                forget_server(&host);
            }
        }
    }
}

/// Whether the server reads the body as markup: asked once per server.
async fn markup<H: Host>(host: &H, conn: &Connection) -> Option<bool> {
    let known = *lock(&host.notify_state().markup);
    if known.is_some() {
        return known;
    }
    let caps: Vec<String> = call(conn, PROBE, NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "GetCapabilities", &()).await.ok()?;
    let markup = caps.iter().any(|c| c == "body-markup");
    *lock(&host.notify_state().markup) = Some(markup);
    Some(markup)
}

pub async fn probe<H: Host>(host: &H) -> Permission {
    let server = match connection(host).await {
        Ok(conn) => call::<(String, String, String, String), _>(&conn, PROBE, NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "GetServerInformation", &()).await.is_ok(),
        Err(_) => false,
    };
    permission_for(Backend::Xdg { server })
}

/// Nothing to ask on Linux: what the server says.
pub async fn request_permission<H: Host>(host: &H) -> Permission {
    after_request(probe(host).await)
}

async fn notify(conn: &Connection, notice: &Notice, body: &str, replaces: u32) -> Result<u32, String> {
    let mut hints: HashMap<&str, Variant<'_>> = HashMap::new();
    // Ties the notification to the app's launcher entry (Pill.desktop).
    hints.insert("desktop-entry", Variant::Str("Pill".into()));
    if notice.sound {
        hints.insert("sound-name", Variant::Str("message-new-instant".into()));
    } else {
        hints.insert("suppress-sound", Variant::Bool(true));
    }
    // "default" is what a click on the notification itself invokes; -1 is
    // the server's own timeout.
    let actions = ["default", "Open"];
    let args = ("Pill", replaces, "", notice.title.as_str(), body, &actions[..], hints, -1i32);
    call(conn, CALL, NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "Notify", &args).await
}

async fn close(conn: &Connection, xdg_id: u32) {
    let _ = within(CALL, conn.call_method(Some(NOTIFICATIONS), NOTIFICATIONS_PATH, Some(NOTIFICATIONS), "CloseNotification", &(xdg_id,))).await;
}

pub async fn show<H: Host>(host: &H, notice: Notice) -> Result<(), String> {
    // Entered before anything is awaited: a dismissal or a newer show of the
    // key from here on wins over this one.
    let begun = live(host).begin(&notice.key, Tap { id: notice.id.clone(), deep_link: notice.deep_link.clone() });
    let sent = send(host, &notice, begun.gen).await;
    if sent.is_err() {
        live(host).fail(&notice.key, begun.gen);
    }
    sent.map_err(|e| format!("the notification: {e}"))
}

async fn send<H: Host>(host: &H, notice: &Notice, gen: u64) -> Result<(), String> {
    let mut conn = connection(host).await?;
    for attempt in 0..2 {
        let body = xdg_body(&notice.body, markup(host, &conn).await);
        // Dismissed or shown again while connecting: nothing to send. What
        // it replaces is read now, since a new server forgets the old id.
        let Some(replaces) = live(host).current(&notice.key, gen) else { return Ok(()) };
        match notify(&conn, notice, &body, replaces.unwrap_or(0)).await {
            Ok(xdg_id) => {
                let done = live(host).complete(&notice.key, gen, xdg_id);
                for tap in done.taps {
                    host.tap(tap);
                }
                for id in done.close {
                    close(&conn, id).await;
                }
                return Ok(());
            }
            // The bus went: once more on a new connection.
            Err(_) if attempt == 0 && conn.is_closed() => conn = connection(host).await?,
            Err(error) => return Err(error),
        }
    }
    Err("the session bus went away".into())
}

pub async fn dismiss<H: Host>(host: &H, key: &str) {
    let ids = live(host).dismiss(key);
    if ids.is_empty() {
        return;
    }
    let Ok(conn) = connection(host).await else { return };
    for id in ids {
        close(&conn, id).await;
    }
}

/// Every notification of the app's taken back.
pub async fn dismiss_all<H: Host>(host: &H) {
    let keys = live(host).keys();
    for key in keys {
        dismiss(host, &key).await;
    }
}

/// How a presence watcher ended.
enum Heard {
    /// Its bus or service is not there: nothing to hear.
    Absent,
    /// It heard until its bus went.
    Ended,
}

/// Runs a presence watcher, and runs it again a few times if its bus goes.
async fn keep_hearing<H, F, Fut>(host: &H, watch: F)
where
    H: Host,
    F: Fn(H) -> Fut,
    Fut: Future<Output = Heard>,
{
    for _ in 0..RETRIES {
        match watch(host.clone()).await {
            Heard::Absent => return,
            Heard::Ended => tokio::time::sleep(RETRY).await,
        }
    }
}

/// This process's logind session: by its pid, else `XDG_SESSION_ID`, else the
/// session logind reads as this caller's (`session/auto`).
async fn session_path(conn: &Connection) -> Option<String> {
    let by_pid: Result<OwnedObjectPath, String> = call(conn, PROBE, LOGIN1, LOGIN1_PATH, LOGIN1_MANAGER, "GetSessionByPID", &(std::process::id(),)).await;
    if let Ok(path) = by_pid {
        return Some(path.as_str().to_string());
    }
    let id = match std::env::var("XDG_SESSION_ID") {
        Ok(id) if !id.is_empty() => id,
        _ => {
            let id: OwnedVariant = call(conn, PROBE, LOGIN1, "/org/freedesktop/login1/session/auto", PROPERTIES, "Get", &(LOGIN1_SESSION, "Id")).await.ok()?;
            String::try_from(id).ok()?
        }
    };
    let path: OwnedObjectPath = call(conn, PROBE, LOGIN1, LOGIN1_PATH, LOGIN1_MANAGER, "GetSession", &(id.as_str(),)).await.ok()?;
    Some(path.as_str().to_string())
}

async fn locked_hint(conn: &Connection, session: &str) -> Option<bool> {
    let value: OwnedVariant = call(conn, PROBE, LOGIN1, session, PROPERTIES, "Get", &(LOGIN1_SESSION, "LockedHint")).await.ok()?;
    bool::try_from(value).ok()
}

/// logind: the session's lock (`LockedHint`, `Lock`/`Unlock`) and the
/// machine's sleep (`PrepareForSleep`).
async fn logind<H: Host>(host: H) -> Heard {
    let Ok(conn) = within(PROBE, Connection::system()).await else { return Heard::Absent };
    // Subscribed before the lock is read, so a change in between is heard.
    let rule = MatchRule::builder().msg_type(MessageType::Signal).sender(LOGIN1).path_namespace(LOGIN1_PATH).build();
    let Ok(signals) = subscribe(&conn, rule).await else { return Heard::Absent };
    let session = session_path(&conn).await;
    if let Some(session) = &session {
        if let Some(locked) = locked_hint(&conn, session).await {
            host.presence(Source::ScreenLock, locked);
        }
    }
    let mut signals = std::pin::pin!(signals);
    while let Some(message) = signals.next().await {
        let Ok(message) = message else { continue };
        let change = {
            let header = message.header();
            let ours = header.path().map(|p| p.as_str()) == session.as_deref();
            match (header.interface().map(|i| i.as_str()), header.member().map(|m| m.as_str())) {
                (Some(LOGIN1_MANAGER), Some("PrepareForSleep")) => message.body().deserialize::<bool>().ok().map(|going| Some((Source::System, going))),
                (Some(LOGIN1_SESSION), Some("Lock")) if ours => Some(Some((Source::ScreenLock, true))),
                (Some(LOGIN1_SESSION), Some("Unlock")) if ours => Some(Some((Source::ScreenLock, false))),
                (Some(PROPERTIES), Some("PropertiesChanged")) if ours => {
                    match message.body().deserialize::<(String, HashMap<String, OwnedVariant>, Vec<String>)>() {
                        Ok((interface, mut changed, invalidated)) if interface == LOGIN1_SESSION => match changed.remove("LockedHint") {
                            Some(value) => bool::try_from(value).ok().map(|locked| Some((Source::ScreenLock, locked))),
                            // Said to have changed without its value: read again.
                            None if invalidated.iter().any(|n| n == "LockedHint") => Some(None),
                            None => None,
                        },
                        _ => None,
                    }
                }
                _ => None,
            }
        };
        match change {
            Some(Some((source, on))) => host.presence(source, on),
            Some(None) => {
                if let Some(locked) = locked_hint(&conn, session.as_deref().unwrap_or_default()).await {
                    host.presence(Source::ScreenLock, locked);
                }
            }
            None => {}
        }
    }
    Heard::Ended
}

/// The session bus's screensavers, each its own source (so one going off
/// does not take back the other, or logind's lock), each heard from its
/// owner alone.
async fn screensaver<H: Host>(host: H) -> Heard {
    let Ok(conn) = within(PROBE, Connection::session()).await else { return Heard::Absent };
    let rule = |name: &'static str| MatchRule::builder().msg_type(MessageType::Signal).sender(name).interface(name).member("ActiveChanged").build();
    let Ok(freedesktop) = subscribe(&conn, rule(SCREENSAVER)).await else { return Heard::Absent };
    let Ok(gnome) = subscribe(&conn, rule(GNOME_SCREENSAVER)).await else { return Heard::Absent };
    let mut signals = std::pin::pin!(futures_util::stream::select(freedesktop, gnome));
    while let Some(message) = signals.next().await {
        let Ok(message) = message else { continue };
        let source = match message.header().interface().map(|i| i.as_str()) {
            Some(SCREENSAVER) => Source::ScreenSaver,
            Some(GNOME_SCREENSAVER) => Source::GnomeScreenSaver,
            _ => continue,
        };
        if let Ok(active) = message.body().deserialize::<bool>() {
            host.presence(source, active);
        }
    }
    Heard::Ended
}

/// Against a real session bus, with a notification service and screensavers
/// of its own:
///
/// ```sh
/// dbus-run-session -- cargo test --locked -- --ignored over_a_real_session_bus
/// ```
#[cfg(test)]
mod smoke {
    use std::sync::Arc;
    use std::time::Instant;

    use super::*;

    #[derive(Default)]
    struct Inner {
        state: State,
        taps: Mutex<Vec<Tap>>,
        presence: Mutex<Vec<(Source, bool)>>,
    }

    #[derive(Clone, Default)]
    struct TestHost(Arc<Inner>);

    impl Host for TestHost {
        fn notify_state(&self) -> &State {
            &self.0.state
        }

        fn tap(&self, tap: Tap) {
            lock(&self.0.taps).push(tap);
        }

        fn presence(&self, source: Source, on: bool) {
            lock(&self.0.presence).push((source, on));
        }
    }

    impl TestHost {
        fn taps(&self) -> Vec<String> {
            lock(&self.0.taps).iter().map(|t| t.id.clone()).collect()
        }

        fn presence_seen(&self) -> Vec<(Source, bool)> {
            lock(&self.0.presence).clone()
        }
    }

    #[derive(Debug, Clone)]
    struct Sent {
        replaces: u32,
        id: u32,
        body: String,
        actions: Vec<String>,
        hints: Vec<String>,
        timeout: i32,
    }

    #[derive(Default)]
    struct Log {
        sent: Vec<Sent>,
        closed: Vec<u32>,
    }

    /// A freedesktop notification service on the session bus: ids from 1.
    struct Server {
        conn: Connection,
        log: Arc<Mutex<Log>>,
    }

    impl Server {
        async fn start() -> Server {
            let conn = Connection::session().await.unwrap();
            let calls = MessageStream::from(&conn);
            conn.request_name(NOTIFICATIONS).await.unwrap();
            let log: Arc<Mutex<Log>> = Arc::default();
            tauri::async_runtime::spawn(serve(conn.clone(), calls, log.clone()));
            Server { conn, log }
        }

        async fn emit<B: serde::Serialize + zbus::DynamicType>(&self, signal: &str, body: &B) {
            self.conn.emit_signal(None::<&str>, NOTIFICATIONS_PATH, NOTIFICATIONS, signal, body).await.unwrap();
        }

        fn sent(&self) -> Vec<Sent> {
            lock(&self.log).sent.clone()
        }

        fn closed(&self) -> Vec<u32> {
            lock(&self.log).closed.clone()
        }
    }

    async fn serve(conn: Connection, calls: MessageStream, log: Arc<Mutex<Log>>) {
        let mut calls = std::pin::pin!(calls);
        let mut next = 0u32;
        while let Some(Ok(message)) = calls.next().await {
            let header = message.header();
            if header.message_type() != MessageType::MethodCall || header.interface().map(|i| i.as_str()) != Some(NOTIFICATIONS) {
                continue;
            }
            let _ = match header.member().map(|m| m.as_str()) {
                Some("GetServerInformation") => conn.reply(&header, &("mock", "pill", "1.0", "1.2")).await,
                Some("GetCapabilities") => conn.reply(&header, &vec!["body", "body-markup", "actions"]).await,
                Some("Notify") => {
                    type Args = (String, u32, String, String, String, Vec<String>, HashMap<String, OwnedVariant>, i32);
                    let (_app, replaces, _icon, _summary, body, actions, hints, timeout): Args = message.body().deserialize().unwrap();
                    let id = if replaces != 0 {
                        replaces
                    } else {
                        next += 1;
                        next
                    };
                    let mut hints: Vec<String> = hints.into_keys().collect();
                    hints.sort();
                    lock(&log).sent.push(Sent { replaces, id, body, actions, hints, timeout });
                    conn.reply(&header, &id).await
                }
                Some("CloseNotification") => {
                    let id: u32 = message.body().deserialize().unwrap();
                    lock(&log).closed.push(id);
                    let _ = conn.reply(&header, &()).await;
                    conn.emit_signal(None::<&str>, NOTIFICATIONS_PATH, NOTIFICATIONS, "NotificationClosed", &(id, 3u32)).await
                }
                _ => Ok(()),
            };
        }
    }

    fn notice(id: &str, key: &str, body: &str, sound: bool) -> Notice {
        Notice { id: id.into(), title: format!("title {id}"), body: body.into(), deep_link: Some(format!("pill://ask/{id}")), key: key.into(), sound, badge: None, reply: None }
    }

    async fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out waiting for {what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    #[test]
    #[ignore = "needs a session bus: dbus-run-session -- cargo test -- --ignored over_a_real_session_bus"]
    fn notifications_and_presence_over_a_real_session_bus() {
        tauri::async_runtime::block_on(async {
            let host = TestHost::default();
            let a = Server::start().await;
            assert_eq!(probe(&host).await, Permission::Granted);

            // Shown with the body escaped (the server reads markup), the
            // launcher entry, a sound, the click action and its own timeout.
            show(&host, notice("n1", "k1", "<b>&", true)).await.unwrap();
            let first = a.sent()[0].clone();
            assert_eq!((first.replaces, first.id, first.body.as_str(), first.timeout), (0, 1, "&lt;b&gt;&amp;", -1));
            assert_eq!(first.actions, ["default", "Open"]);
            assert_eq!(first.hints, ["desktop-entry", "sound-name"]);
            a.emit("ActionInvoked", &(1u32, "default")).await;
            until("the first click", || host.taps() == ["n1"]).await;

            // A second show of a key takes the first one's place.
            show(&host, notice("n2", "k2", "", false)).await.unwrap();
            show(&host, notice("n3", "k2", "", true)).await.unwrap();
            let sent = a.sent();
            assert_eq!(sent[1].hints, ["desktop-entry", "suppress-sound"]);
            assert_eq!((sent[2].replaces, sent[2].id), (2, 2));
            a.emit("ActionInvoked", &(2u32, "default")).await;
            until("the replacement's click", || host.taps() == ["n1", "n3"]).await;

            // Dismissed: closed on the server.
            show(&host, notice("n4", "k4", "", true)).await.unwrap();
            dismiss(&host, "k4").await;
            assert_eq!(a.closed(), [3]);

            // Closed by the person: its click is no longer kept.
            show(&host, notice("n5", "k5", "", true)).await.unwrap();
            a.emit("NotificationClosed", &(4u32, 2u32)).await;
            until("the close", || live(&host).tracked("k5").is_none()).await;
            a.emit("ActionInvoked", &(4u32, "default")).await;
            settle().await;
            assert_eq!(host.taps(), ["n1", "n3"]);

            // A click forged by another peer is not heard; the server's is.
            show(&host, notice("n6", "k6", "", true)).await.unwrap();
            let forger = Connection::session().await.unwrap();
            forger.emit_signal(None::<&str>, NOTIFICATIONS_PATH, NOTIFICATIONS, "ActionInvoked", &(5u32, "default")).await.unwrap();
            settle().await;
            assert_eq!(host.taps(), ["n1", "n3"]);
            a.emit("ActionInvoked", &(5u32, "default")).await;
            until("the server's click", || host.taps() == ["n1", "n3", "n6"]).await;

            // The server restarts: what it showed is forgotten, and its ids
            // (from 1 again) are never asked to be replaced.
            show(&host, notice("n7", "k7", "", true)).await.unwrap();
            assert_eq!(live(&host).tracked("k7").map(|(_, id)| id), Some(Some(6)));
            a.conn.release_name(NOTIFICATIONS).await.unwrap();
            until("the old server to be forgotten", || live(&host).tracked("k7").is_none()).await;
            let b = Server::start().await;
            show(&host, notice("n8", "k7", "", true)).await.unwrap();
            let sent = b.sent();
            assert_eq!((sent[0].replaces, sent[0].id), (0, 1));
            b.emit("ActionInvoked", &(1u32, "default")).await;
            until("the new server's click", || host.taps() == ["n1", "n3", "n6", "n8"]).await;

            // Screensavers: each its own source, each from its owner alone.
            let freedesktop = Connection::session().await.unwrap();
            freedesktop.request_name(SCREENSAVER).await.unwrap();
            let gnome = Connection::session().await.unwrap();
            gnome.request_name(GNOME_SCREENSAVER).await.unwrap();
            let watcher = host.clone();
            tauri::async_runtime::spawn(async move { screensaver(watcher).await });
            let emit = |conn: &Connection, name: &'static str, active: bool| {
                let conn = conn.clone();
                async move {
                    let path = format!("/{}", name.replace('.', "/"));
                    conn.emit_signal(None::<&str>, path.as_str(), name, "ActiveChanged", &active).await.unwrap();
                }
            };
            // Until the watcher has subscribed.
            let start = Instant::now();
            while host.presence_seen().is_empty() {
                assert!(start.elapsed() < Duration::from_secs(5), "the screensaver was not heard");
                emit(&freedesktop, SCREENSAVER, true).await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(host.presence_seen().iter().all(|p| *p == (Source::ScreenSaver, true)));
            let heard = host.presence_seen().len();
            emit(&forger, SCREENSAVER, false).await;
            emit(&forger, GNOME_SCREENSAVER, true).await;
            settle().await;
            assert_eq!(host.presence_seen().len(), heard, "a forged ActiveChanged was heard");
            emit(&gnome, GNOME_SCREENSAVER, true).await;
            emit(&freedesktop, SCREENSAVER, false).await;
            until("both screensavers", || host.presence_seen()[heard..] == [(Source::GnomeScreenSaver, true), (Source::ScreenSaver, false)]).await;
        });
    }
}
